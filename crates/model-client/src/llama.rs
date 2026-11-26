//! The OpenAI-compatible adapter for a local `llama-server` process.
//!
//! Owned by the `model-port` subagent (contract §5).
//!
//! Exactly two endpoints exist, as frozen by
//! `jobs/JOB-0005-model-sidecar/contract.md` §4.3:
//!
//! * `POST {base}/v1/chat/completions` — one non-streaming completion. A
//!   [`ModelRequest`] carrying a `json_schema` is sent as the backend's
//!   `response_format: {"type":"json_schema","json_schema":{…}}`, so the
//!   grammar-constrained decoder guarantees the shape instead of us hoping for
//!   it.
//! * `GET {base}/health` — the cheap liveness probe behind
//!   [`ModelPort::health`].
//!
//! The wire mapping itself lives in three pure functions so it can be pinned by
//! tests without a socket: [`build_body`], [`parse_chat_response`] and
//! [`parse_health`]. The socket half is only about *when to give up* — the
//! deadline and the cancel token are raced against each other and deliberately
//! produce different [`ModelError`] variants — and about *which* error a
//! transport failure becomes.
//!
//! `complete` never retries: the retry decision belongs to the caller, which is
//! the only place that knows the tick budget (contract §4.3).

use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::error::ConfigError;
use crate::port::{CancelToken, ModelPort};
use crate::types::{
    FinishReason, Latency, ModelError, ModelHealth, ModelRequest, ModelResponse, Usage,
};

/// The deadline applied when a request carries `timeout_ms == 0`.
///
/// A zero deadline would mean "give up before trying", which is never what a
/// caller wants; this matches the queue default in contract §4.5.
pub const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 20_000;

/// How long `/health` may take before the backend counts as down.
///
/// Short on purpose: a dead port must not hang the UI thread that asked.
pub const HEALTH_TIMEOUT_MS: u64 = 2_000;

/// The connect timeout for every request, so a dead port fails even if the
/// per-call deadline is generous.
const CONNECT_TIMEOUT_MS: u64 = 2_000;

/// First and longest wait between two reads of the cancel flag.
///
/// [`CancelToken`] is a bare atomic with no waker (it is frozen in `port.rs`),
/// so cancellation can only be *observed* by polling it. A 1 → 8 ms backoff
/// keeps a normal call at roughly one wake-up per 8 ms while still noticing a
/// cancel promptly, without spinning a core.
const CANCEL_POLL_MIN_MS: u64 = 1;
const CANCEL_POLL_MAX_MS: u64 = 8;

/// How much of an unwanted body is quoted back in an error message.
const DETAIL_LIMIT: usize = 240;

/// A [`ModelPort`] backed by one `llama-server` HTTP endpoint.
///
/// Construction never fails and never panics: a bad base URL or an HTTP client
/// that could not be built is remembered and reported as
/// [`ModelError::Unavailable`] / [`ModelHealth::down`] on every call, so a
/// misconfiguration degrades the AI instead of crashing the host. Use
/// [`LlamaServerPort::try_new`] to find out immediately.
#[derive(Debug, Clone)]
pub struct LlamaServerPort {
    /// `{base}` in `{base}/v1/chat/completions`, without a trailing slash.
    base_url: String,
    /// Model name substituted when a request leaves `model` empty.
    default_model: String,
    /// Upper bound layered on top of each request's own `timeout_ms`.
    deadline_cap_ms: Option<u64>,
    /// The HTTP client, or the reason it could not be built.
    client: Result<reqwest::Client, String>,
}

impl LlamaServerPort {
    /// Point at `base_url` (for example `http://127.0.0.1:18080`).
    ///
    /// `default_model` is used when a request's [`ModelRequest::model`] is
    /// empty; otherwise the request's model is passed through untouched.
    pub fn new(base_url: impl Into<String>, default_model: impl Into<String>) -> Self {
        let base_url = normalize_base_url(&base_url.into());
        Self {
            base_url,
            default_model: default_model.into(),
            deadline_cap_ms: None,
            client: build_client(),
        }
    }

    /// Like [`LlamaServerPort::new`], but rejects an unusable base URL up front.
    ///
    /// Used by hosts that want to log a bad setting once at startup instead of
    /// discovering it on the first tick.
    pub fn try_new(
        base_url: impl Into<String>,
        default_model: impl Into<String>,
    ) -> Result<Self, ConfigError> {
        let raw = base_url.into();
        validate_base_url(&raw)?;
        Ok(Self::new(raw, default_model))
    }

    /// Cap every call at `timeout_ms`, on top of the request's own deadline.
    ///
    /// The effective deadline is `min(request.timeout_ms, timeout_ms)`; the
    /// smaller of the two always wins, so this can only ever tighten. A `0`
    /// request deadline means "use [`DEFAULT_REQUEST_TIMEOUT_MS`]" and then the
    /// cap, so `with_timeout(0)` is the only way to ask for "give up at once".
    pub fn with_timeout(mut self, timeout_ms: u64) -> Self {
        self.deadline_cap_ms = Some(timeout_ms);
        self
    }

    /// The base URL this port talks to, without a trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The model name used when a request leaves `model` empty.
    pub fn default_model(&self) -> &str {
        &self.default_model
    }

    /// The deadline actually applied to `requested_ms`, see [`Self::with_timeout`].
    fn effective_timeout_ms(&self, requested_ms: u64) -> u64 {
        let requested = if requested_ms == 0 {
            DEFAULT_REQUEST_TIMEOUT_MS
        } else {
            requested_ms
        };
        match self.deadline_cap_ms {
            Some(cap) => requested.min(cap),
            None => requested,
        }
    }

    /// The HTTP client, or the configuration failure that prevents talking.
    fn client(&self) -> Result<&reqwest::Client, ModelError> {
        self.client
            .as_ref()
            .map_err(|detail| ModelError::Unavailable {
                detail: format!(
                    "the HTTP client for {} could not be built: {detail}",
                    self.base_url
                ),
            })
    }

    /// The model name to actually put on the wire for `req`.
    fn wire_model(&self, req: &ModelRequest) -> String {
        if req.model.trim().is_empty() {
            self.default_model.clone()
        } else {
            req.model.clone()
        }
    }
}

#[async_trait]
impl ModelPort for LlamaServerPort {
    async fn complete(
        &self,
        req: ModelRequest,
        cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError> {
        let client = self.client()?;
        let model = self.wire_model(&req);
        let limit_ms = self.effective_timeout_ms(req.timeout_ms);

        // `build_body` is pure and takes only the request, so the default-model
        // substitution happens on a copy here.
        let mut wire = req.clone();
        wire.model = model.clone();
        let body = build_body(&wire);

        let url = format!("{}/v1/chat/completions", self.base_url);
        let started = Instant::now();

        // Everything that talks to the socket, including reading the reply body,
        // so the deadline covers the whole exchange and not just the connect.
        let call = async {
            let response = client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|err| map_send_error(err, limit_ms))?;
            let status = response.status();
            let text = response
                .text()
                .await
                .map_err(|err| ModelError::BadResponse {
                    detail: format!("the reply body could not be read: {err}"),
                })?;
            if !status.is_success() {
                return Err(ModelError::Http {
                    status: status.as_u16(),
                    detail: truncate(&text, DETAIL_LIMIT),
                });
            }
            let mut parsed = parse_chat_response(&text)?;
            parsed.request_id = req.request_id.clone();
            // `model_id` is whatever the backend says actually answered; if it
            // does not say, the model we asked for is the honest fallback.
            if parsed.model_id.is_empty() {
                parsed.model_id = model.clone();
            }
            // `config_id` identifies the configuration we used: requested model
            // plus endpoint, per contract §4.3.
            parsed.config_id = format!("{model}@{}", self.base_url);
            // Non-streaming: there is no separate first-token moment, so the
            // time to first token is the time to the whole reply. See
            // [`Latency::ttft_ms`].
            let total_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            parsed.latency = Latency {
                enqueue_ms: 0,
                ttft_ms: total_ms,
                total_ms,
            };
            Ok(parsed)
        };

        // `biased` so that when both are ready the cancellation wins: a
        // cancelled call must never be reported as a sick model.
        tokio::select! {
            biased;
            () = wait_for_cancel(&cancel) => Err(ModelError::Cancelled),
            outcome = tokio::time::timeout(Duration::from_millis(limit_ms), call) => match outcome {
                Ok(result) => result,
                Err(_) => Err(ModelError::Timeout { limit_ms }),
            },
        }
    }

    async fn health(&self) -> ModelHealth {
        let client = match &self.client {
            Ok(client) => client,
            Err(detail) => {
                return ModelHealth::down(format!(
                    "{}: the HTTP client could not be built: {detail}",
                    self.base_url
                ));
            }
        };
        let url = format!("{}/health", self.base_url);
        let probe = async {
            let response = client
                .get(&url)
                .send()
                .await
                .map_err(|err| err.to_string())?;
            let status = response.status();
            let body = response.text().await.map_err(|err| err.to_string())?;
            Ok::<(u16, String), String>((status.as_u16(), body))
        };
        match tokio::time::timeout(Duration::from_millis(HEALTH_TIMEOUT_MS), probe).await {
            Err(_) => ModelHealth::down(format!(
                "{url} did not answer within {HEALTH_TIMEOUT_MS} ms"
            )),
            Ok(Err(detail)) => ModelHealth::down(format!("{url} is unreachable: {detail}")),
            Ok(Ok((status, body))) => {
                if (200..300).contains(&status) {
                    parse_health(&body)
                } else {
                    ModelHealth::down(format!(
                        "{url} answered {status}: {}",
                        truncate(&body, DETAIL_LIMIT)
                    ))
                }
            }
        }
    }
}

/// Wait until `cancel` is fired.
///
/// Shared with [`crate::mock::MockModelPort`], whose "pending" step must also
/// react to cancellation without a socket. [`CancelToken`] has no waker — it is
/// a frozen atomic in `port.rs` — so this polls it, with a bounded backoff.
///
/// Requires a Tokio time driver; every `#[tokio::test]` has one.
pub(crate) async fn wait_for_cancel(cancel: &CancelToken) {
    let mut backoff = Duration::from_millis(CANCEL_POLL_MIN_MS);
    while !cancel.is_fired() {
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_millis(CANCEL_POLL_MAX_MS));
    }
}

/// Build the `POST /v1/chat/completions` body for `req`.
///
/// Pure: no clock, no socket, no randomness. Fields that belong to the caller
/// (`request_id`, `timeout_ms`, `priority`, `metadata`) are deliberately *not*
/// sent — they are our bookkeeping, not the model's business.
///
/// Sampling is converted from fixed point (thousandths) to the float the
/// protocol expects, which is the only place this crate touches a float.
pub fn build_body(req: &ModelRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|message| json!({ "role": message.role.as_str(), "content": message.content }))
        .collect();

    let mut body = json!({
        "model": req.model,
        "messages": messages,
        "temperature": f64::from(req.sampling.temperature_milli) / 1_000.0,
        "top_p": f64::from(req.sampling.top_p_milli) / 1_000.0,
        "max_tokens": req.sampling.max_tokens,
        // v1 never streams (contract §3); saying so keeps the reply in one piece.
        "stream": false,
    });

    if let Some(seed) = req.sampling.seed {
        body["seed"] = json!(seed);
    }

    if let Some(spec) = &req.json_schema {
        // The exact shape the real server accepts, verified against
        // `llama-server` 0.4.1-dev: it must be nested under `json_schema`, not
        // flattened into `response_format`.
        body["response_format"] = json!({
            "type": "json_schema",
            "json_schema": {
                "name": spec.name,
                "schema": spec.schema,
                "strict": spec.strict,
            },
        });
    }

    body
}

/// Decode one `POST /v1/chat/completions` reply.
///
/// Three fields cannot be filled here because they are the caller's, not the
/// body's: `request_id` (left empty — the request it belongs to is not in the
/// reply), `config_id` (left empty — the endpoint is not in the reply) and
/// `latency` (left zero — this function has no clock).
/// [`LlamaServerPort::complete`] fills all three.
///
/// Missing `usage` becomes zeros rather than an error: older LM Studio builds
/// omit it, and failing a sane reply over absent bookkeeping would be wrong.
/// An unrecognised `finish_reason` becomes [`FinishReason::Unknown`]: it is never
/// mistaken for a clean stop, but it is also not a backend failure. Callers judge
/// usability from the parsed content.
pub fn parse_chat_response(body: &str) -> Result<ModelResponse, ModelError> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err(ModelError::BadResponse {
            detail: String::from("the reply body was empty"),
        });
    }
    let value: Value = serde_json::from_str(trimmed).map_err(|err| ModelError::BadResponse {
        detail: format!(
            "the reply body is not JSON ({err}): {}",
            truncate(trimmed, DETAIL_LIMIT)
        ),
    })?;

    // A 200 with an error object: the transport is fine, the body is not a
    // completion. Quote the server's own message, it is the actionable part.
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| error.as_str().map(str::to_string))
            .unwrap_or_else(|| truncate(&error.to_string(), DETAIL_LIMIT));
        return Err(ModelError::BadResponse {
            detail: format!("the server returned an error object: {message}"),
        });
    }

    let choices = value
        .get("choices")
        .and_then(Value::as_array)
        .ok_or_else(|| ModelError::BadResponse {
            detail: format!(
                "the reply has no choices array: {}",
                truncate(trimmed, DETAIL_LIMIT)
            ),
        })?;
    let choice = choices.first().ok_or_else(|| ModelError::BadResponse {
        detail: String::from("the reply has an empty choices array"),
    })?;
    let message = choice
        .get("message")
        .filter(|message| message.is_object())
        .ok_or_else(|| ModelError::BadResponse {
            detail: String::from("the first choice has no message object"),
        })?;

    // A constrained decoder can legitimately produce an empty string; a `null`
    // content means the same thing in the wild. Neither is an error.
    let text = match message.get("content") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => {
            return Err(ModelError::BadResponse {
                detail: format!(
                    "message.content is not a string: {}",
                    truncate(&other.to_string(), DETAIL_LIMIT)
                ),
            });
        }
    };

    let finish = match choice.get("finish_reason").and_then(Value::as_str) {
        None | Some("stop") => FinishReason::Stop,
        Some("length") => FinishReason::Length,
        Some(_) => FinishReason::Unknown,
    };

    let usage = value
        .get("usage")
        .map(|usage| Usage {
            prompt_tokens: token_count(usage.get("prompt_tokens")),
            completion_tokens: token_count(usage.get("completion_tokens")),
        })
        .unwrap_or_default();

    let model_id = value
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    Ok(ModelResponse {
        request_id: String::new(),
        text,
        usage,
        finish,
        model_id,
        config_id: String::new(),
        latency: Latency::default(),
    })
}

/// Judge one `GET /health` body.
///
/// `{"status":"ok"}` is the only "ready" answer. Anything else — a different
/// status, a status-less object, a non-JSON body — is `ready: false` with the
/// reason in `detail`, never a panic: this is the path a dead sidecar takes.
pub fn parse_health(body: &str) -> ModelHealth {
    let trimmed = body.trim();
    let value: Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(err) => {
            return ModelHealth::down(format!(
                "the health body is not JSON ({err}): {}",
                truncate(trimmed, DETAIL_LIMIT)
            ));
        }
    };

    let model_id = value
        .get("model")
        .and_then(Value::as_str)
        .or_else(|| value.get("model_id").and_then(Value::as_str))
        .filter(|model| !model.trim().is_empty())
        .map(str::to_string);
    let context_tokens = value
        .get("n_ctx")
        .and_then(Value::as_u64)
        .or_else(|| value.get("context_tokens").and_then(Value::as_u64))
        .and_then(|tokens| u32::try_from(tokens).ok());

    match value.get("status").and_then(Value::as_str) {
        Some("ok") => ModelHealth {
            ready: true,
            model_id,
            context_tokens,
            detail: String::from("status=ok"),
        },
        Some(other) => ModelHealth {
            ready: false,
            model_id,
            context_tokens,
            detail: format!("the server reports status={other}"),
        },
        None => ModelHealth::down(format!(
            "the health body has no status field: {}",
            truncate(trimmed, DETAIL_LIMIT)
        )),
    }
}

/// Trim whitespace and trailing slashes, so `{base}/v1/...` never doubles up.
fn normalize_base_url(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_string()
}

/// Reject a base URL that no HTTP client could use.
fn validate_base_url(raw: &str) -> Result<(), ConfigError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ConfigError::BadUrl {
            url: String::new(),
            reason: String::from("the base URL is empty"),
        });
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|err| ConfigError::BadUrl {
        url: trimmed.to_string(),
        reason: err.to_string(),
    })?;
    match parsed.scheme() {
        "http" | "https" => Ok(()),
        other => Err(ConfigError::BadUrl {
            url: trimmed.to_string(),
            reason: format!("unsupported scheme {other}, expected http or https"),
        }),
    }
}

/// Build the one HTTP client this port uses.
///
/// Failure is stored, not panicked on: `new` is infallible by contract, and a
/// host that cannot build a TLS backend should lose AI, not crash.
fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(CONNECT_TIMEOUT_MS))
        .build()
        .map_err(|err| err.to_string())
}

/// Turn a `reqwest` failure into the one variant that describes it.
fn map_send_error(err: reqwest::Error, limit_ms: u64) -> ModelError {
    if err.is_connect() {
        // Includes the 2 s connect timeout: nothing is listening, which is
        // "unavailable", not "this request was too slow".
        ModelError::Unavailable {
            detail: format!("could not connect to the model server: {err}"),
        }
    } else if err.is_timeout() {
        ModelError::Timeout { limit_ms }
    } else if err.is_body() || err.is_decode() {
        ModelError::BadResponse {
            detail: err.to_string(),
        }
    } else if err.is_request() {
        ModelError::BadResponse {
            detail: format!("the model server rejected the request: {err}"),
        }
    } else {
        ModelError::Unavailable {
            detail: err.to_string(),
        }
    }
}

/// A `u32` token count from an optional JSON number, clamped instead of failing.
fn token_count(value: Option<&Value>) -> u32 {
    value
        .and_then(Value::as_u64)
        .map_or(0, |count| u32::try_from(count).unwrap_or(u32::MAX))
}

/// Quote at most `limit` characters of an unwanted body, on a character
/// boundary, so an error message stays readable and a huge body never lands in
/// a log line.
fn truncate(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= limit {
        return trimmed.to_string();
    }
    let mut cut: String = trimmed.chars().take(limit).collect();
    cut.push('…');
    cut
}
