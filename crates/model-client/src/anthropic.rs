//! The Anthropic Messages adapter: the second [`ModelPort`] implementation.
//!
//! Owned by the `anthropic` subagent (contract §5). Frozen by
//! `jobs/JOB-0005-model-sidecar/contract.md` §4.8, whose measurements are
//! reproduced here because this provider differs from the local `llama-server`
//! in *contract*, not in implementation detail:
//!
//! * Exactly one endpoint: `POST {base}/v1/messages`, with `x-api-key` and
//!   `anthropic-version: 2023-06-01` (the provider also accepts an
//!   `authorization: Bearer` header, which we deliberately do not use).
//! * The body must carry `thinking: {"type":"disabled"}`. That switch is private
//!   to this provider: the upstream enables a hidden chain of thought by default,
//!   spends the entire `max_tokens` budget on it, and answers **HTTP 200 with an
//!   empty text block and `usage.output_tokens == 0`** (measured 20/20 before the
//!   switch, 12/12 clean JSON after). The field must never enter [`ModelRequest`]
//!   or the `llama-server` body: that endpoint is OpenAI-compatible, and an
//!   unknown field there is either rejected or silently ignored — both wrong.
//! * That failure mode is *invisible*, so it is judged explicitly: `200` plus an
//!   empty (trimmed) text **or** `output_tokens == 0` becomes
//!   [`ModelError::EmptyCompletion`], which is not retryable. Without this check
//!   the AI loop would keep producing empty proposals while every gate stayed
//!   green — the most dangerous shape a bug can have.
//! * Structured output is not dependable on this channel: both `tools` /
//!   `tool_choice` and the OpenAI-style `response_format` came back empty. This
//!   adapter therefore sends no tool definitions and ignores
//!   [`ModelRequest::json_schema`] without failing; strict validation stays in
//!   `world-ai::proposal`, which already treats a reply as untrusted input.
//! * Field tolerance, all measured: `stop_reason` is *missing* on every reply
//!   (not `null`), error bodies have no top-level `type` and an empty `code`, an
//!   unknown model answers **403** (not 404), and `usage` may carry an extra
//!   `billing_usage` object that must be ignored.
//!
//! The wire mapping lives in four pure functions — [`build_body`],
//! [`parse_messages_response`], [`parse_error_body`] and
//! [`error_for_status`] — so the format is pinned by offline tests. The socket
//! half is only about timeouts, cancellation and which error a transport failure
//! becomes, exactly as in [`crate::llama`].
//!
//! Secrets: the key comes from [`API_KEY_ENV_VAR`] and from nowhere else. It is
//! never stored in a log line, an error message, a fixture or a `Debug` dump
//! (see the manual [`std::fmt::Debug`] impl), and configured URLs are stripped of
//! userinfo and query before they are remembered, so no error we produce can echo
//! a credential back.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::llama::{DEFAULT_REQUEST_TIMEOUT_MS, wait_for_cancel};
use crate::port::{CancelToken, ModelPort};
use crate::types::{
    ChatRole, FinishReason, Latency, ModelError, ModelHealth, ModelRequest, ModelResponse, Usage,
};

/// The environment variable the API key is read from.
///
/// The only source. It is never echoed: not in errors, not in health details, not
/// in `Debug`, not in a test fixture.
pub const API_KEY_ENV_VAR: &str = "WORLDCREATION_MODEL_API_KEY";

/// The protocol version header every request must carry.
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

/// The prefix of every [`ModelResponse::config_id`] from this provider.
///
/// The contract writes `config_id = "anthropic-messages@{base_url}"`, so unlike
/// the llama adapter the model is not part of it: the configuration *is* the
/// provider, and the model travels in [`ModelResponse::model_id`].
pub const CONFIG_ID_PREFIX: &str = "anthropic-messages@";

/// How long `/health` may take before the backend counts as down.
///
/// Matches [`crate::llama::HEALTH_TIMEOUT_MS`]'s intent, but this adapter does not
/// probe the network at all (see [`AnthropicMessagesPort::health`]).
pub const HEALTH_TIMEOUT_MS: u64 = 2_000;

/// The connect timeout for every request, so a dead host fails even when the
/// per-call deadline is generous.
const CONNECT_TIMEOUT_MS: u64 = 2_000;

/// How much of an unwanted body is quoted back in an error message.
const DETAIL_LIMIT: usize = 240;

/// A [`ModelPort`] backed by one Anthropic Messages endpoint.
///
/// Construction never fails and never panics: an unusable base URL, an
/// unbuildable HTTP client or a missing key is remembered and reported as
/// [`ModelError::Unavailable`] / [`ModelHealth::down`] on every call, so a
/// misconfiguration degrades the AI instead of crashing the host — the same
/// contract as [`crate::llama::LlamaServerPort::new`].
#[derive(Clone)]
pub struct AnthropicMessagesPort {
    /// `{base}` in `{base}/v1/messages`, without credentials, query or a trailing
    /// slash. Every message this type produces is built from this string, so it
    /// is sanitised once, here.
    base_url: String,
    /// Model name substituted when a request leaves `model` empty.
    default_model: String,
    /// Upper bound layered on top of each request's own `timeout_ms`.
    deadline_cap_ms: Option<u64>,
    /// The key read from [`API_KEY_ENV_VAR`] at construction, if any.
    api_key: Option<String>,
    /// The HTTP client, or the reason it could not be built.
    client: Result<reqwest::Client, String>,
    /// Why this port cannot talk at all, when the base URL is unusable.
    setup_error: Option<String>,
}

impl std::fmt::Debug for AnthropicMessagesPort {
    /// Hand-written so the key can never be printed.
    ///
    /// `#[derive(Debug)]` would dump `api_key: Some("sk-…")` into any log line,
    /// panic message or `dbg!` a future author adds. Only whether a key is
    /// present is observable; the value is replaced by a marker.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AnthropicMessagesPort")
            .field("base_url", &self.base_url)
            .field("default_model", &self.default_model)
            .field("deadline_cap_ms", &self.deadline_cap_ms)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("client", &self.client.as_ref().map(|_| "reqwest::Client"))
            .field("setup_error", &self.setup_error)
            .finish()
    }
}

impl AnthropicMessagesPort {
    /// Point at `base_url` (for example `https://api.example.com`).
    ///
    /// `default_model` is used when a request's [`ModelRequest::model`] is empty;
    /// otherwise the request's model is passed through untouched. The API key is
    /// read from [`API_KEY_ENV_VAR`] and never from an argument: there is no code
    /// path that accepts a key from a config file, a command line or a literal.
    pub fn new(base_url: impl Into<String>, default_model: impl Into<String>) -> Self {
        let raw = base_url.into();
        // Sanitise first: even if the URL is unusable, the text we keep (and
        // quote in errors) must not carry a token or a `user:password@`.
        let base_url = sanitize_base_url(&raw);
        let setup_error = validate_base_url(&base_url).err();
        Self {
            base_url,
            default_model: default_model.into(),
            deadline_cap_ms: None,
            api_key: api_key_from_env(),
            client: build_client(),
            setup_error,
        }
    }

    /// Cap every call at `timeout_ms`, on top of the request's own deadline.
    ///
    /// The effective deadline is `min(request.timeout_ms, timeout_ms)`; the
    /// smaller of the two always wins, so this can only ever tighten (see
    /// [`crate::llama::LlamaServerPort::with_timeout`]).
    pub fn with_timeout(mut self, timeout_ms: u64) -> Self {
        self.deadline_cap_ms = Some(timeout_ms);
        self
    }

    /// The base URL this port talks to, stripped of credentials and query.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The model name used when a request leaves `model` empty.
    pub fn default_model(&self) -> &str {
        &self.default_model
    }

    /// Whether a non-empty key was found in the environment at construction.
    ///
    /// The boolean is all that is ever exposed: the key itself has no accessor,
    /// on purpose.
    pub fn has_api_key(&self) -> bool {
        self.api_key.is_some()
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

    /// Everything that can stop this port before a socket is touched, in one
    /// place, so `complete` reports the first real reason instead of a timeout.
    fn ready(&self) -> Result<(&reqwest::Client, &str), ModelError> {
        if let Some(why) = &self.setup_error {
            return Err(ModelError::Unavailable {
                detail: format!("{} is not usable: {why}", self.base_url),
            });
        }
        let client = self
            .client
            .as_ref()
            .map_err(|detail| ModelError::Unavailable {
                detail: format!(
                    "the HTTP client for {} could not be built: {detail}",
                    self.base_url
                ),
            })?;
        let key = self
            .api_key
            .as_deref()
            .ok_or_else(|| ModelError::Unavailable {
                detail: format!(
                    "no model API key is configured: set the {API_KEY_ENV_VAR} environment variable"
                ),
            })?;
        Ok((client, key))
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
impl ModelPort for AnthropicMessagesPort {
    async fn complete(
        &self,
        req: ModelRequest,
        cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError> {
        let (client, key) = self.ready()?;
        let model = self.wire_model(&req);
        let limit_ms = self.effective_timeout_ms(req.timeout_ms);

        // `build_body` is pure and only reads the request, so the default-model
        // substitution happens on a copy here (same shape as the llama adapter).
        let mut wire = req.clone();
        wire.model = model.clone();
        let body = build_body(&wire);

        let url = format!("{}/v1/messages", self.base_url);
        let started = Instant::now();

        // Everything that touches the socket, including reading the body, so the
        // deadline covers the whole exchange rather than just the connect.
        let call = async {
            let response = client
                .post(&url)
                .header("x-api-key", key)
                .header("anthropic-version", ANTHROPIC_VERSION)
                // `.json` also sets `content-type: application/json`.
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
                // 401/403/404/5xx are all `Http` here by contract: an unknown
                // model answers 403 on this provider and must not be guessed
                // into a configuration error.
                return Err(error_for_status(status.as_u16(), &text));
            }
            let mut parsed = match parse_messages_response(&text) {
                Ok(parsed) => parsed,
                // The 200-but-empty verdict is made by the parser, which does
                // not know which model we asked for; fill that in from the
                // request, exactly as the success path does.
                Err(ModelError::EmptyCompletion {
                    model_id,
                    finish_reason,
                }) => {
                    return Err(ModelError::EmptyCompletion {
                        model_id: if model_id.is_empty() { model } else { model_id },
                        finish_reason,
                    });
                }
                Err(other) => return Err(other),
            };
            parsed.request_id = req.request_id.clone();
            // `model_id` is the model from the reply when it names one, else the
            // one we asked for.
            if parsed.model_id.is_empty() {
                parsed.model_id = model.clone();
            }
            parsed.config_id = format!("{CONFIG_ID_PREFIX}{}", self.base_url);
            // Non-streaming: there is no separate first-token moment, so ttft is
            // the time to the whole reply (see [`Latency::ttft_ms`]).
            let total_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            parsed.latency = Latency {
                enqueue_ms: 0,
                ttft_ms: total_ms,
                total_ms,
            };
            Ok(parsed)
        };

        // `biased` so a cancelled call is reported as cancelled, never as a sick
        // model, when both become ready in the same poll.
        tokio::select! {
            biased;
            () = wait_for_cancel(&cancel) => Err(ModelError::Cancelled),
            outcome = tokio::time::timeout(Duration::from_millis(limit_ms), call) => match outcome {
                Ok(result) => result,
                Err(_) => Err(ModelError::Timeout { limit_ms }),
            },
        }
    }

    /// A *configuration* check, not a network probe.
    ///
    /// Contract §4.8 defines exactly one endpoint, `POST /v1/messages`, and
    /// calling it to test liveness would spend tokens (and can legitimately come
    /// back as an empty completion). So `ready` means "this port could be used":
    /// usable base URL, buildable client, a key is present. It never claims the
    /// endpoint answered. `HEALTH_TIMEOUT_MS` is kept for shape-compatibility
    /// with the llama adapter's contract, but nothing here waits.
    async fn health(&self) -> ModelHealth {
        if let Some(why) = &self.setup_error {
            return ModelHealth::down(format!("{} is not usable: {why}", self.base_url));
        }
        if let Err(detail) = &self.client {
            return ModelHealth::down(format!(
                "{}: the HTTP client could not be built: {detail}",
                self.base_url
            ));
        }
        if !self.has_api_key() {
            return ModelHealth::down(format!(
                "no model API key is configured: set the {API_KEY_ENV_VAR} environment variable"
            ));
        }
        ModelHealth {
            ready: true,
            model_id: Some(self.default_model.clone()).filter(|model| !model.trim().is_empty()),
            context_tokens: None,
            detail: format!(
                "anthropic-messages: configured for {} (configuration-only health, no probe endpoint in contract §4.8)",
                self.base_url
            ),
        }
    }
}

/// Build the `POST /v1/messages` body for `req`.
///
/// Pure: no clock, no socket, no randomness, no environment. Fields that belong
/// to the caller (`request_id`, `timeout_ms`, `priority`, `metadata`) are
/// deliberately not sent — they are our bookkeeping, not the model's business.
///
/// Mapping, against contract §4.8:
///
/// * `system` messages are lifted into the top-level `system` string, joined by
///   blank lines, because the Messages protocol has no `system` role inside
///   `messages`.
/// * Every other message becomes
///   `{"role":"user"|"assistant","content":[{"type":"text","text":…}]}`.
/// * `thinking: {"type":"disabled"}` is always present. See the module docs: it
///   is the difference between a usable reply and `200` with an empty body.
/// * `temperature`/`top_p` are converted from thousandths to the float the
///   protocol wants and clamped to `0..=1` (Anthropic's range; the DTO allows up
///   to 2.0 for llama.cpp, where a 400 would otherwise wait for us).
/// * `json_schema` is **ignored without failing**, and no `tools`/`tool_choice`
///   is ever sent: structured output is not dependable on this channel.
/// * `sampling.seed` is ignored: the Messages protocol has no seed field.
pub fn build_body(req: &ModelRequest) -> Value {
    let mut system = String::new();
    let mut messages: Vec<Value> = Vec::new();

    for message in &req.messages {
        match message.role {
            ChatRole::System => {
                if !system.is_empty() {
                    system.push_str("\n\n");
                }
                system.push_str(&message.content);
            }
            ChatRole::User | ChatRole::Assistant => messages.push(json!({
                "role": message.role.as_str(),
                "content": [{ "type": "text", "text": message.content }],
            })),
        }
    }

    let mut body = json!({
        "model": req.model,
        "max_tokens": req.sampling.max_tokens,
        "messages": messages,
        // The provider-private switch. Without it the upstream spends the whole
        // `max_tokens` budget on a hidden chain of thought and answers 200 with
        // an empty text block (measured 20/20). Never add this to a shared body:
        // `llama-server` is OpenAI-compatible and rejects or ignores it.
        "thinking": { "type": "disabled" },
        "temperature": fixed_point(req.sampling.temperature_milli),
        "top_p": fixed_point(req.sampling.top_p_milli),
    });

    // The protocol spells a missing system prompt as an absent field, not `""`.
    if !system.trim().is_empty() {
        body["system"] = json!(system);
    }

    body
}

/// Decode one `POST /v1/messages` reply, and judge it.
///
/// Two of [`ModelResponse`]'s fields are the caller's, not the body's, so they are
/// left for [`AnthropicMessagesPort::complete`] to fill: `request_id` (not in the
/// reply) and `config_id` (the endpoint is not in the reply). `latency` is left
/// zero because this function has no clock. `model_id` comes from the reply's
/// `model` when present.
///
/// The empty-completion verdict is made here, because it is a property of the
/// body: `200` plus empty (trimmed) text **or** `output_tokens == 0` is
/// [`ModelError::EmptyCompletion`], carrying the provider's raw `stop_reason`
/// when it sent one. `model_id` is the reply's model, possibly empty — the caller
/// substitutes the requested model.
///
/// Tolerance, all measured on the real endpoint. A missing `stop_reason` is not
/// an error and never panics; `usage.billing_usage` and any other unknown field
/// are ignored; only `content[].text` is the answer (a `thinking` block is not
/// pasted into a proposal).
pub fn parse_messages_response(body: &str) -> Result<ModelResponse, ModelError> {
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

    // A 200 carrying an error object: the transport is fine, the body is not a
    // completion. Quote the provider's own message — it is the actionable part.
    if let Some(error) = value.get("error") {
        return Err(ModelError::BadResponse {
            detail: format!(
                "the server returned an error object: {}",
                error_message(error).unwrap_or_else(|| truncate(&error.to_string(), DETAIL_LIMIT))
            ),
        });
    }

    let content = value
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| ModelError::BadResponse {
            detail: format!(
                "the reply has no content array: {}",
                truncate(trimmed, DETAIL_LIMIT)
            ),
        })?;

    // Only text blocks carry the answer. Anything else (a `thinking` block in
    // particular) is ignored rather than concatenated into a proposal.
    let mut text = String::new();
    for block in content {
        if let Some(part) = block.get("text").and_then(Value::as_str) {
            text.push_str(part);
        }
    }

    // `usage` may carry an extra `billing_usage` object; unknown fields are
    // ignored by construction, only these two names are read.
    let usage = value.get("usage").map(|usage| Usage {
        prompt_tokens: token_count(usage.get("input_tokens")),
        completion_tokens: token_count(usage.get("output_tokens")),
    });

    let stop_reason = value.get("stop_reason").and_then(Value::as_str);
    let finish = match stop_reason {
        Some("end_turn" | "stop_sequence") => FinishReason::Stop,
        Some("max_tokens") => FinishReason::Length,
        // `tool_use` is unreachable (no tools are sent); any other value is one we
        // do not model. Neither is a failure — see `FinishReason::Unknown`.
        Some(_) => FinishReason::Unknown,
        // This gateway omits `stop_reason` on every reply, so this arm is the
        // normal path, not the exceptional one. `Unknown` says exactly that.
        None => FinishReason::Unknown,
    };

    let model_id = value
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let usage = usage.unwrap_or_default();
    if text.trim().is_empty() || usage.completion_tokens == 0 {
        return Err(ModelError::EmptyCompletion {
            model_id,
            finish_reason: stop_reason.map(str::to_string),
        });
    }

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

/// The `detail` of an [`ModelError::Http`] built from a non-2xx reply.
///
/// Contract §4.8: take `error.message`; when there is no usable message, quote
/// the first 240 characters of the raw body. Never invents an interpretation —
/// in particular an unknown-model 403 stays a 403 with the provider's text.
pub fn parse_error_body(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return String::from(
            "the server answered with an error status and an empty body; it sent no message",
        );
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed)
        && let Some(error) = value.get("error")
        && let Some(message) = error_message(error)
    {
        return truncate(&message, DETAIL_LIMIT);
    }
    truncate(trimmed, DETAIL_LIMIT)
}

/// Map a non-2xx reply to the variant the contract allows.
///
/// Every status — 400, 401, 403 (unknown model, measured), 404, 429, 5xx — is
/// [`ModelError::Http`]. A 403 is *not* re-guessed into a configuration error:
/// the provider decides what a token may access, and we only report it.
pub fn error_for_status(status: u16, body: &str) -> ModelError {
    ModelError::Http {
        status,
        detail: parse_error_body(body),
    }
}

/// Read the key from [`API_KEY_ENV_VAR`], trimmed, empty-as-absent.
///
/// The only credential source in this crate.
pub fn api_key_from_env() -> Option<String> {
    std::env::var(API_KEY_ENV_VAR)
        .ok()
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
}

/// The text of an error object, when it has a usable one.
///
/// Handles the three shapes seen in the wild: `{"message":…}` (this provider),
/// a bare string (some gateways return `{"error":"…"}`), and an object without a
/// message (the caller falls back to quoting the raw body).
fn error_message(error: &Value) -> Option<String> {
    error
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| error.as_str())
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(str::to_string)
}

/// Trim whitespace and trailing slashes, so `{base}/v1/...` never doubles up.
fn normalize_base_url(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_string()
}

/// Strip credentials, query and fragment from a configured base URL.
///
/// What this port remembers — and therefore every error message and every
/// `config_id` it builds — comes from here, so a token passed in a query string
/// or a `user:password@` prefix can never be echoed into a log. Deliberately
/// textual: it must also work on a string that does not parse as a URL, where a
/// `Url`-based rewrite would throw away nothing and leave the secret in place.
fn sanitize_base_url(raw: &str) -> String {
    let mut text = normalize_base_url(raw);

    // Query and fragment: a `?token=…` must not survive into an error message.
    if let Some(cut) = text.find(['?', '#']) {
        text.truncate(cut);
    }

    // Userinfo: drop everything before the last `@` of the authority component,
    // and only there — a path segment may legitimately contain `@`.
    if let Some(scheme_end) = text.find("://") {
        let authority_start = scheme_end + 3;
        let authority_end = text[authority_start..]
            .find('/')
            .map_or(text.len(), |offset| authority_start + offset);
        if let Some(at) = text[authority_start..authority_end].rfind('@') {
            text.replace_range(authority_start..authority_start + at + 1, "");
        }
    }

    text.trim_end_matches('/').to_string()
}

/// Reject a base URL that no HTTP client could use.
///
/// The message is deliberately URL-free: the reason alone is safe to print, and
/// the caller prefixes it with the sanitised base URL.
fn validate_base_url(raw: &str) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Err(String::from("the base URL is empty"));
    }
    let parsed = reqwest::Url::parse(raw.trim())
        .map_err(|err| format!("the base URL does not parse as a URL ({err})"))?;
    match parsed.scheme() {
        "http" | "https" => Ok(()),
        other => Err(format!(
            "unsupported scheme {other}, expected http or https"
        )),
    }
}

/// Build the one HTTP client this port uses.
///
/// Failure is stored, not panicked on: `new` is infallible by contract, and a host
/// that cannot build a TLS backend should lose AI, not crash. The crate compiles
/// `reqwest` with `rustls-tls` (webpki roots), so an `https` base URL needs no
/// system certificate store — see README for what was and was not measured.
fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(CONNECT_TIMEOUT_MS))
        .build()
        .map_err(|err| err.to_string())
}

/// Turn a `reqwest` failure into the one variant that describes it.
fn map_send_error(err: reqwest::Error, limit_ms: u64) -> ModelError {
    if err.is_connect() {
        // Includes the connect timeout: nothing is listening, which is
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

/// Fixed-point thousandths → the float the protocol expects, clamped to `0..=1`.
///
/// Anthropic rejects `temperature`/`top_p` above 1, while the DTO allows up to
/// 2000 thousandths because llama.cpp accepts that range. Clamping keeps a greedy
/// request greedy and never turns a whole tick into a 400.
fn fixed_point(milli: i32) -> f64 {
    (f64::from(milli) / 1_000.0).clamp(0.0, 1.0)
}

/// A `u32` token count from an optional JSON number, clamped instead of failing.
fn token_count(value: Option<&Value>) -> u32 {
    value
        .and_then(Value::as_u64)
        .map_or(0, |count| u32::try_from(count).unwrap_or(u32::MAX))
}

/// Quote at most `limit` characters of an unwanted body, on a character boundary,
/// so an error message stays readable and a huge body never lands in a log line.
fn truncate(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= limit {
        return trimmed.to_string();
    }
    let mut cut: String = trimmed.chars().take(limit).collect();
    cut.push('…');
    cut
}
