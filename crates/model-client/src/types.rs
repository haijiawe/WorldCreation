//! Wire types shared by every model caller.
//!
//! These are frozen by `jobs/JOB-0005-model-sidecar/contract.md` §4.3: field
//! names and order are part of the seam between `world-ai`, `app-api` and this
//! crate. Add fields at the end; never rename one.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Who is speaking in a chat message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    /// The operator's standing instructions.
    System,
    /// The world asking for a decision.
    User,
    /// A previous model turn.
    Assistant,
}

impl ChatRole {
    /// The lowercase name expected on the wire.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

/// One turn of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Who said it.
    pub role: ChatRole,
    /// What they said. Prompt text is never a structured state field.
    pub content: String,
}

/// Sampling knobs, in fixed-point so nothing here is a float that can drift.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sampling {
    /// Temperature in thousandths (0 = greedy).
    pub temperature_milli: i32,
    /// Nucleus sampling in thousandths of 1.0.
    pub top_p_milli: i32,
    /// Hard cap on generated tokens.
    pub max_tokens: u32,
    /// Sampling seed when the backend honours one.
    pub seed: Option<u64>,
}

impl Sampling {
    /// Greedy, short, reproducible: the right default for a simulation.
    pub const fn greedy(max_tokens: u32) -> Self {
        Self {
            temperature_milli: 0,
            top_p_milli: 1_000,
            max_tokens,
            seed: Some(0),
        }
    }
}

/// A JSON Schema the reply must satisfy, passed through to the backend's
/// grammar-constrained decoder instead of being checked afterwards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonSchemaSpec {
    /// Schema name, echoed back by some backends.
    pub name: String,
    /// The schema itself.
    pub schema: serde_json::Value,
    /// Ask the backend for strict adherence.
    pub strict: bool,
}

/// One request to a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRequest {
    /// Caller-chosen id; echoed back so replies can be matched to plans.
    pub request_id: String,
    /// Model name to send (many local servers ignore it).
    pub model: String,
    /// The conversation.
    pub messages: Vec<ChatMessage>,
    /// Sampling.
    pub sampling: Sampling,
    /// Optional schema for constrained decoding.
    pub json_schema: Option<JsonSchemaSpec>,
    /// Per-call deadline.
    pub timeout_ms: u64,
    /// Lower runs first when the caller queues.
    pub priority: u8,
    /// Free-form tags for logs and audits; never sent to the model.
    pub metadata: BTreeMap<String, String>,
}

/// Token accounting reported by the backend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Prompt tokens.
    pub prompt_tokens: u32,
    /// Generated tokens.
    pub completion_tokens: u32,
}

/// Why generation stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    /// Natural stop or the grammar said the object was complete.
    Stop,
    /// Hit `max_tokens`.
    Length,
    /// The caller cancelled.
    Cancelled,
    /// The deadline passed.
    Timeout,
    /// The backend reported a failure.
    Error,
    /// The backend did not report a reason we model, or reported one we do not
    /// recognise.
    ///
    /// This is **not** a failure and callers must not treat it as one. It exists
    /// because the Anthropic Messages gateway we measured omits `stop_reason`
    /// entirely on every reply (`docs/` records the probe in
    /// `.tmp/ai-probe/REPORT.md`), so mapping "absent" to [`Self::Error`] would
    /// make every successful cloud completion look like a backend error.
    ///
    /// Decide whether a completion is usable from its parsed content (non-empty
    /// text, schema valid), never from this field alone.
    Unknown,
}

/// Where the wall-clock went. Measured outside the tick path only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Latency {
    /// Time from submission to the backend starting work.
    pub enqueue_ms: u64,
    /// Time to first token.
    pub ttft_ms: u64,
    /// Total time.
    pub total_ms: u64,
}

/// A successful reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelResponse {
    /// Matches [`ModelRequest::request_id`].
    pub request_id: String,
    /// The generated text. For structured requests this is the JSON document.
    pub text: String,
    /// Token accounting.
    pub usage: Usage,
    /// Why it stopped.
    pub finish: FinishReason,
    /// Which model actually answered.
    pub model_id: String,
    /// Which configuration answered: `<model>@<base_url>`.
    pub config_id: String,
    /// Timing breakdown.
    pub latency: Latency,
}

/// Every way a model call can fail, with a stable code the UI can branch on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ModelError {
    /// Nothing is listening, or the sidecar died.
    #[error("the model is unavailable: {detail}")]
    Unavailable {
        /// What we saw.
        detail: String,
    },
    /// The deadline passed.
    #[error("the model did not answer within {limit_ms} ms")]
    Timeout {
        /// The deadline that was exceeded.
        limit_ms: u64,
    },
    /// The caller fired the cancel token.
    #[error("the model call was cancelled")]
    Cancelled,
    /// The transport worked but the body was not what the protocol promises.
    #[error("the model returned a malformed response: {detail}")]
    BadResponse {
        /// What was wrong.
        detail: String,
    },
    /// The reply parsed, but its content breaks the schema the caller asked for.
    ///
    /// `model-client` never constructs this: `response_format` is a *request* for
    /// structured output, and a server is free to ignore it (llama.cpp does not
    /// implement `json_schema`, and OpenAI-compatible gateways vary). The only
    /// place that can actually decide "this payload does not mean what we asked
    /// for" is the layer that owns the payload schema — `world-ai`'s
    /// `proposal_from_response`, which validates the parsed JSON against
    /// `BEING_ACTION_SCHEMA_VERSION` before turning it into a proposal. The
    /// variant lives here because the failure travels back through
    /// `ModelError`.
    #[error("the model's answer violates the requested schema: {detail}")]
    SchemaViolation {
        /// Which part failed.
        detail: String,
    },
    /// The backend answered with an error status.
    #[error("the model server answered {status}: {detail}")]
    Http {
        /// HTTP status.
        status: u16,
        /// Body or reason.
        detail: String,
    },
    /// Local I/O failed (socket, process, file).
    ///
    /// Retryable and an availability failure: a socket error or a missing file
    /// usually means the sidecar is restarting or its paths are momentarily gone,
    /// so the right response is "the model is not working right now", not "this
    /// request will never work". Declaring it unavailable-but-unretryable would
    /// pin the caller's state machine to `Failing` forever.
    #[error("model I/O failed: {detail}")]
    Io {
        /// What failed.
        detail: String,
    },
    /// The transport answered `200 OK` with nothing in it.
    ///
    /// Some providers (the Anthropic Messages gateway this crate talks to, see
    /// `anthropic.rs`) return a *successful* HTTP response whose visible text is
    /// empty and whose `output_tokens` is `0` when an upstream chain of thought
    /// ate the whole budget. Treating that as success is a silent bug: the world
    /// keeps ticking on empty proposals while every gate stays green. It is
    /// never retryable — asking again with the same request has been measured to
    /// fail the same way.
    #[error(
        "the model {model_id} returned an empty completion (stop_reason: {finish_reason:?}): the reply carried no text or no output tokens"
    )]
    EmptyCompletion {
        /// Which model answered nothing.
        model_id: String,
        /// The provider's raw `stop_reason`, when it sent one; many omit it.
        finish_reason: Option<String>,
    },
}

impl ModelError {
    /// Stable, greppable code. These are what `last_error` carries.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unavailable { .. } => "MODEL_UNAVAILABLE",
            Self::Timeout { .. } => "MODEL_TIMEOUT",
            Self::Cancelled => "MODEL_CANCELLED",
            Self::BadResponse { .. } => "MODEL_BAD_RESPONSE",
            Self::SchemaViolation { .. } => "MODEL_SCHEMA_VIOLATION",
            Self::Http { .. } => "MODEL_HTTP",
            Self::Io { .. } => "MODEL_IO",
            Self::EmptyCompletion { .. } => "MODEL_EMPTY_COMPLETION",
        }
    }

    /// Whether the caller may sensibly try again with the same request.
    ///
    /// `complete` never retries on its own: the decision (and the backoff) belongs
    /// to the caller, which is the only place that knows the tick budget.
    pub const fn is_retryable(&self) -> bool {
        match self {
            Self::Timeout { .. } | Self::Unavailable { .. } | Self::Io { .. } => true,
            Self::Http { status, .. } => *status >= 500 || *status == 429,
            Self::Cancelled
            | Self::BadResponse { .. }
            | Self::SchemaViolation { .. }
            | Self::EmptyCompletion { .. } => false,
        }
    }

    /// Whether this failure means "the model is not working right now", as
    /// opposed to "this particular request was bad".
    pub const fn is_availability(&self) -> bool {
        matches!(
            self,
            Self::Unavailable { .. }
                | Self::Timeout { .. }
                | Self::Io { .. }
                | Self::Http { status: 503, .. }
        )
    }
}

/// What the health endpoint says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelHealth {
    /// Whether the backend can serve a request right now.
    pub ready: bool,
    /// Which model is loaded, when the backend says.
    pub model_id: Option<String>,
    /// Context window, when the backend says.
    pub context_tokens: Option<u32>,
    /// Human-readable state, always filled.
    pub detail: String,
}

impl ModelHealth {
    /// Not listening or not loaded.
    pub fn down(detail: impl Into<String>) -> Self {
        Self {
            ready: false,
            model_id: None,
            context_tokens: None,
            detail: detail.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two predicates are a three-way partition, not two independent guesses.
    ///
    /// The audit that produced these tests found `Io` declared *available but not
    /// retryable* — a combination that pins the caller's state machine to
    /// `failing` forever — and found `is_retryable` had no test at all, so nothing
    /// would have noticed. The table below is the whole decision, in one place.
    #[test]
    fn the_error_predicates_are_a_decided_table_not_a_guess() {
        let cases: &[(ModelError, bool, bool)] = &[
            (
                ModelError::Unavailable {
                    detail: "connection refused".to_owned(),
                },
                true,
                true,
            ),
            (ModelError::Timeout { limit_ms: 20_000 }, true, true),
            (ModelError::Cancelled, false, false),
            (
                ModelError::BadResponse {
                    detail: "not json".to_owned(),
                },
                false,
                false,
            ),
            (
                ModelError::SchemaViolation {
                    detail: "intent is not registered".to_owned(),
                },
                false,
                false,
            ),
            (
                ModelError::Http {
                    status: 500,
                    detail: "boom".to_owned(),
                },
                true,
                false,
            ),
            (
                ModelError::Http {
                    status: 429,
                    detail: "slow down".to_owned(),
                },
                true,
                false,
            ),
            (
                ModelError::Http {
                    status: 503,
                    detail: "unavailable".to_owned(),
                },
                true,
                true,
            ),
            (
                ModelError::Http {
                    status: 400,
                    detail: "bad request".to_owned(),
                },
                false,
                false,
            ),
            (
                ModelError::Io {
                    detail: "socket reset".to_owned(),
                },
                true,
                true,
            ),
            (
                ModelError::EmptyCompletion {
                    model_id: "some-model".to_owned(),
                    finish_reason: None,
                },
                false,
                false,
            ),
        ];
        for (error, retryable, availability) in cases {
            assert_eq!(error.is_retryable(), *retryable, "{error}");
            assert_eq!(error.is_availability(), *availability, "{error}");
        }
    }

    /// Every variant has its own code, and the codes are the stable, greppable surface.
    #[test]
    fn every_error_variant_has_a_distinct_code() {
        let codes = [
            ModelError::Unavailable {
                detail: String::new(),
            }
            .code(),
            ModelError::Timeout { limit_ms: 1 }.code(),
            ModelError::Cancelled.code(),
            ModelError::BadResponse {
                detail: String::new(),
            }
            .code(),
            ModelError::SchemaViolation {
                detail: String::new(),
            }
            .code(),
            ModelError::Http {
                status: 500,
                detail: String::new(),
            }
            .code(),
            ModelError::Io {
                detail: String::new(),
            }
            .code(),
            ModelError::EmptyCompletion {
                model_id: String::new(),
                finish_reason: None,
            }
            .code(),
        ];
        let mut sorted = codes.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), codes.len(), "codes must be unique: {codes:?}");
        for code in codes {
            assert!(
                code.starts_with("MODEL_"),
                "codes share a prefix so a log filter catches all of them: {code}"
            );
        }
    }
}
