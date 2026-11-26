//! Narrative replies: the model's prose, validated before anything can store it.
//!
//! # What this module decides
//!
//! A narrative request asks one being, in one call, for two things: the intent it wants to act
//! on, and one sentence of prose describing the moment. The intent is not new machinery — it goes
//! through the same [`crate::proposal`] path and the same
//! [`world_domain::PROPOSAL_KIND_BEING_ACTION`] envelope as a plain proposal, so the simulation
//! remains the only thing that decides whether the being acts. This module only adds the second
//! half of the reply and decides whether it is *well formed*.
//!
//! Well formed is checked here, before a proposal is built and long before anything is stored:
//! a reply that is not a JSON object with a string `intent` and a non-empty, bounded, plain-text
//! `text` is refused as a whole. Refusing the whole reply is deliberate — a reply whose prose is
//! unusable is a reply whose intent was produced by a model that did not follow the instruction,
//! and the deterministic fallback decision is the better answer for that tick.
//!
//! # What this module must never do
//!
//! * It does not store prose. Storage lives in `world-store`'s side channel, because this crate
//!   must stay I/O-free (`docs/dependency-rules.json`).
//! * It does not put prose into a proposal payload. The payload is a frozen 24-byte-ish
//!   `BeingActionPayload`; prose in there would change `postcard(WorldState)` and therefore
//!   `state_hash`, and the same seed would stop replaying. Prose travels beside the proposal, not
//!   inside it.
//! * It does not trust the backend's stop reason. A reply is usable when it parses and passes the
//!   checks here, never because a backend said it stopped naturally.

use model_client::{ChatMessage, ChatRole, JsonSchemaSpec, ModelRequest, Sampling};
use serde_json::Value;
use world_domain::BeingIntent;

use crate::context::ContextView;
use crate::proposal::{AiProposalError, parse_reply_intent};

/// Longest prose, in UTF-8 bytes, this build will accept.
///
/// One sentence of scene-setting. The cap exists so a runaway generation cannot become a
/// megabyte of text in the side channel, and so the size limit is a property of the schema rather
/// than of whoever remembers to check. Roughly 4–8 printed sentences in English, which is far
/// more than one sentence needs; the point is a hard bound, not a tight fit.
pub const NARRATIVE_MAX_BYTES: usize = 1_024;

/// Token budget for a narrative reply.
///
/// Larger than [`PROPOSAL_MAX_TOKENS`] because the answer now contains a sentence, and small
/// enough that a model which starts rambling is cut off rather than paid for.
pub const NARRATIVE_MAX_TOKENS: u32 = 160;

/// Name the backend echoes for the constrained-decoding schema.
pub const NARRATIVE_SCHEMA_NAME: &str = "being_narrative";

/// A usable narrative reply: which intent, and the sentence that describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NarrativeReply {
    /// The intent the being chose. Still only a proposal: the simulation decides.
    pub intent: BeingIntent,
    /// The prose, trimmed of surrounding whitespace.
    pub text: String,
}

impl NarrativeReply {
    /// Length of the prose in UTF-8 bytes — the number [`NARRATIVE_MAX_BYTES`] bounds.
    #[must_use]
    pub fn text_bytes(&self) -> usize {
        self.text.len()
    }
}

/// Why a narrative reply was refused.
#[derive(Debug, thiserror::Error)]
pub enum NarrativeError {
    /// The reply was not a JSON object, or a required field had the wrong type.
    #[error("narrative reply is not a JSON object with a string intent and text: {reason}")]
    Schema {
        /// What was wrong, in terms of the shape rather than the content.
        reason: String,
    },
    /// The prose was empty once trimmed.
    #[error("narrative reply carried no prose")]
    Empty,
    /// The prose exceeded [`NARRATIVE_MAX_BYTES`].
    #[error("narrative prose is {bytes} bytes, over the {limit}-byte limit")]
    TooLarge {
        /// Actual size.
        bytes: usize,
        /// Configured limit.
        limit: usize,
    },
    /// The prose contained a control character that is not a newline or a tab.
    ///
    /// Prose is text a person reads. NUL is not storable in a SQLite `TEXT` column without
    /// truncation, and the rest of C0 is not something a chronicle should carry, so the reply is
    /// refused rather than silently cleaned: cleaning would make two different model outputs
    /// store the same bytes.
    #[error("narrative prose contains the control character {code:#04x}")]
    ControlCharacter {
        /// The offending code point.
        code: u32,
    },
    /// The intent half of the reply was unusable.
    #[error(transparent)]
    Intent(#[from] AiProposalError),
}

impl NarrativeError {
    /// A stable, greppable code for logs, counters and error assertions.
    ///
    /// The two new codes are this module's; everything else is delegated to
    /// [`AiProposalError::code`] so a bad `intent` keeps the spelling it already had.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Schema { .. } | Self::Empty | Self::ControlCharacter { .. } => {
                "NARRATIVE_SCHEMA_INVALID"
            }
            Self::TooLarge { .. } => "NARRATIVE_TOO_LARGE",
            Self::Intent(error) => error.code(),
        }
    }
}

/// Parses a narrative reply and checks it against this build's schema.
///
/// The checks, in order: it is a JSON object; `text` is a string; the trimmed prose is not empty;
/// it is at most [`NARRATIVE_MAX_BYTES`]; it contains no control characters; and `intent` names a
/// known intent (through [`parse_reply_intent`], so the accepted spellings are exactly the ones a
/// plain proposal accepts, and unknown extra fields stay tolerated).
///
/// # Errors
///
/// Returns the [`NarrativeError`] describing the first check that failed. Never returns a cleaned
/// or truncated reply: a refusal is a refusal.
pub fn parse_narrative_reply(text: &str) -> Result<NarrativeReply, NarrativeError> {
    let value: Value = serde_json::from_str(text).map_err(|error| NarrativeError::Schema {
        reason: format!("not JSON: {error}"),
    })?;
    let Value::Object(fields) = &value else {
        return Err(NarrativeError::Schema {
            reason: format!("expected a JSON object, got {}", kind_of(&value)),
        });
    };
    let Some(raw) = fields.get("text") else {
        return Err(NarrativeError::Schema {
            reason: "missing the \"text\" field".to_owned(),
        });
    };
    let Value::String(raw) = raw else {
        return Err(NarrativeError::Schema {
            reason: format!("\"text\" must be a string, got {}", kind_of(raw)),
        });
    };

    let prose = raw.trim();
    if prose.is_empty() {
        return Err(NarrativeError::Empty);
    }
    if prose.len() > NARRATIVE_MAX_BYTES {
        return Err(NarrativeError::TooLarge {
            bytes: prose.len(),
            limit: NARRATIVE_MAX_BYTES,
        });
    }
    if let Some(character) = prose
        .chars()
        .find(|character| character.is_control() && *character != '\n' && *character != '\t')
    {
        return Err(NarrativeError::ControlCharacter {
            code: u32::from(character),
        });
    }

    Ok(NarrativeReply {
        intent: parse_reply_intent(text)?,
        text: prose.to_owned(),
    })
}

/// The inference request for a narrative reply.
///
/// Same view, same metadata keys and the same greedy sampling as [`ContextView::to_request`], but
/// a prompt that asks for two fields, and a `json_schema` so a backend that supports constrained
/// decoding (the local `llama-server`) cannot emit anything else. A backend that ignores
/// `json_schema` still gets the whole reply validated by [`parse_narrative_reply`], which is why
/// this is safe to send everywhere.
#[must_use]
pub fn narrative_request(
    view: &ContextView,
    request_id: &str,
    model: &str,
    timeout_ms: u64,
    priority: u8,
) -> ModelRequest {
    let mut request = view.to_request(request_id, model, timeout_ms, priority);
    request.sampling = Sampling::greedy(NARRATIVE_MAX_TOKENS);
    request.messages = vec![
        ChatMessage {
            role: ChatRole::System,
            content: system_prompt(view),
        },
        ChatMessage {
            role: ChatRole::User,
            content: user_prompt(view),
        },
    ];
    request.json_schema = Some(JsonSchemaSpec {
        name: NARRATIVE_SCHEMA_NAME.to_owned(),
        schema: reply_schema(),
        strict: true,
    });
    request
}

/// The JSON Schema a narrative reply must satisfy.
///
/// Both fields are required and no others are described; `additionalProperties` stays open because
/// the parser tolerates extra fields (as [`parse_reply_intent`] always has), and a schema that
/// forbids them would refuse replies the parser would otherwise accept.
#[must_use]
pub fn reply_schema() -> Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "intent": { "type": "string" },
            "text": { "type": "string", "minLength": 1, "maxLength": NARRATIVE_MAX_BYTES },
        },
        "required": ["intent", "text"],
    })
}

/// The standing instruction, including the exact allowed intent spellings.
fn system_prompt(view: &ContextView) -> String {
    let names = view.allowed_intent_names();
    let allowed = if names.is_empty() {
        "none (no action is currently allowed)".to_owned()
    } else {
        names.join(", ")
    };
    format!(
        "You are the mind of a being in a simulated world. Decide what the being tries to do this \
         tick, and describe the moment in the being's own voice.\n\
         Reply with exactly one JSON object and nothing else: \
         {{\"intent\": \"<intent>\", \"text\": \"<one sentence, at most {NARRATIVE_MAX_BYTES} characters>\"}}.\n\
         Allowed intents, spelled exactly: {allowed}.\n\
         The \"text\" is one plain sentence of prose, first person, present tense. \
         Do not add other fields, explanations, code fences or trailing text."
    )
}

/// The state description. Contains no internal entity identifiers.
fn user_prompt(view: &ContextView) -> String {
    let state = serde_json::json!({
        "tick": view.tick.get(),
        "hour": view.subject.hour,
        "day_of_year": view.subject.day_of_year,
        "nearby_beings": view.subject.nearby_beings,
        "allowed_intents": view.allowed_intent_names(),
        "being": {
            "name": view.subject.name,
            "location": view.subject.location_name,
            "hunger_bp": view.subject.hunger_bp,
            "energy_bp": view.subject.energy_bp,
            "alive": view.subject.alive,
        },
    });
    format!(
        "The world around the being right now:\n{state}\n\
         Answer with one JSON object holding \"intent\" and \"text\"."
    )
}

/// Names a JSON value's kind for an error message, without echoing its content.
fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind, Tick, WorldId};

    use super::*;
    use crate::context::ContextBeingView;

    fn view() -> ContextView {
        ContextView {
            world_id: WorldId::from_bytes([0x11; 16]),
            tick: Tick::new(42),
            revision: 7,
            subject_state_hash: [0x22; 32],
            subject: ContextBeingView {
                being_id: EntityId::from_parts(EntityKind::Being, 1).expect("(Being, 1) is valid"),
                name: "Ayla".to_owned(),
                location_name: "River Camp".to_owned(),
                hunger_bp: 7_400,
                energy_bp: 3_100,
                alive: true,
                hour: 6,
                day_of_year: 12,
                nearby_beings: 2,
            },
            legal_intents: BeingIntent::ALL.to_vec(),
        }
    }

    #[test]
    fn a_combined_reply_parses_into_intent_and_prose() {
        let reply = parse_narrative_reply(
            r#"{"intent": "forage", "text": "  I kneel by the water and gather berries.  "}"#,
        )
        .expect("a well-formed reply must parse");
        assert_eq!(reply.intent, BeingIntent::Forage);
        assert_eq!(reply.text, "I kneel by the water and gather berries.");
        assert_eq!(reply.text_bytes(), reply.text.len());
    }

    #[test]
    fn prose_may_span_lines_and_keep_its_unicode() {
        let reply =
            parse_narrative_reply("{\"intent\": \"rest\", \"text\": \"I sit down.\\n夜晚来了。\"}")
                .expect("newlines and non-ASCII prose are fine");
        assert_eq!(reply.text, "I sit down.\n夜晚来了。");
    }

    #[test]
    fn a_reply_that_is_not_an_object_is_a_schema_error() {
        let error = parse_narrative_reply("[1, 2, 3]").expect_err("an array is not a reply");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
        assert!(
            error
                .to_string()
                .contains("expected a JSON object, got an array")
        );
    }

    #[test]
    fn malformed_json_is_a_schema_error() {
        let error = parse_narrative_reply("intent: forage").expect_err("not JSON");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
    }

    #[test]
    fn a_missing_text_field_is_a_schema_error() {
        let error = parse_narrative_reply(r#"{"intent": "forage"}"#).expect_err("text is required");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
        assert!(error.to_string().contains("missing"));
    }

    #[test]
    fn a_non_string_text_field_is_a_schema_error() {
        let error = parse_narrative_reply(r#"{"intent": "forage", "text": 12}"#)
            .expect_err("text must be a string");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
        assert!(error.to_string().contains("got a number"));
    }

    #[test]
    fn empty_or_whitespace_prose_is_refused() {
        let error = parse_narrative_reply(r#"{"intent": "forage", "text": "   "}"#)
            .expect_err("blank prose is not prose");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
    }

    #[test]
    fn prose_over_the_cap_is_refused_with_its_size() {
        let long = "a".repeat(NARRATIVE_MAX_BYTES + 1);
        let reply = format!("{{\"intent\": \"forage\", \"text\": \"{long}\"}}");
        let error = parse_narrative_reply(&reply).expect_err("over the cap");
        assert_eq!(error.code(), "NARRATIVE_TOO_LARGE", "{error}");
        match error {
            NarrativeError::TooLarge { bytes, limit } => {
                assert_eq!(bytes, NARRATIVE_MAX_BYTES + 1);
                assert_eq!(limit, NARRATIVE_MAX_BYTES);
            }
            other => panic!("expected TooLarge, got {other:?}"),
        }
    }

    #[test]
    fn prose_exactly_at_the_cap_is_accepted() {
        let exact = "a".repeat(NARRATIVE_MAX_BYTES);
        let reply = format!("{{\"intent\": \"forage\", \"text\": \"{exact}\"}}");
        let parsed = parse_narrative_reply(&reply).expect("the cap is inclusive");
        assert_eq!(parsed.text_bytes(), NARRATIVE_MAX_BYTES);
    }

    #[test]
    fn control_characters_are_refused_by_their_code_point() {
        let error = parse_narrative_reply("{\"intent\": \"idle\", \"text\": \"a\\u0000b\"}")
            .expect_err("NUL is not prose");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
        match error {
            NarrativeError::ControlCharacter { code } => assert_eq!(code, 0),
            other => panic!("expected ControlCharacter, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_intent_keeps_the_proposal_code() {
        let error = parse_narrative_reply(r#"{"intent": "dance", "text": "I twirl."}"#)
            .expect_err("unknown intent");
        assert_eq!(error.code(), "AI_UNKNOWN_INTENT", "{error}");
    }

    #[test]
    fn extra_fields_stay_tolerated() {
        let reply = parse_narrative_reply(
            r#"{"intent": "idle", "text": "I watch the horizon.", "mood": "calm"}"#,
        )
        .expect("unknown extra fields are tolerated, as in a plain proposal");
        assert_eq!(reply.intent, BeingIntent::Idle);
        assert_eq!(reply.text, "I watch the horizon.");
    }

    #[test]
    fn the_request_asks_for_two_fields_and_constrains_decoding() {
        let request = narrative_request(&view(), "req-1", "mock-model", 5_000, 0);
        assert_eq!(request.request_id, "req-1");
        assert_eq!(request.sampling.max_tokens, NARRATIVE_MAX_TOKENS);
        assert_eq!(request.sampling.temperature_milli, 0);
        let schema = request
            .json_schema
            .expect("a narrative request constrains decoding");
        assert_eq!(schema.name, NARRATIVE_SCHEMA_NAME);
        let required = &schema.schema["required"];
        assert_eq!(required[0], "intent");
        assert_eq!(required[1], "text");

        let joined: String = request
            .messages
            .iter()
            .map(|message| message.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("\"text\""), "{joined}");
        assert!(
            joined.contains("forage"),
            "the allowed intents must be listed"
        );
        assert!(joined.contains("Ayla"), "the subject must be described");
    }

    #[test]
    fn the_prompt_is_deterministic() {
        let first = narrative_request(&view(), "req-1", "m", 1_000, 0);
        let second = narrative_request(&view(), "req-1", "m", 1_000, 0);
        assert_eq!(first.messages, second.messages);
        assert_eq!(first.json_schema, second.json_schema);
    }
}
