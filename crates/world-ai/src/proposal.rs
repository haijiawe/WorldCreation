//! Turning a model reply into a validated proposal.
//!
//! # Why this module exists
//!
//! A model's reply is untrusted text. The simulation may only consume it after it
//! has been proven to be *a decision this world can actually take*: a single known
//! intent, one that was on the menu, turned into the frozen 18-byte being-action
//! payload and wrapped in an envelope that names the exact context it answered.
//! Doing that here — not in `app-api`, not in `world-sim` — keeps the boundary
//! between "text arrived" and "the world changed" in one auditable function.
//!
//! # Boundary
//!
//! * This module never performs the call; [`crate::context::ContextView::to_request`]
//!   only describes it. `app-api` owns the sidecar round trip.
//! * It never mutates the world: the envelope is a *request* to the proposal
//!   intake; the simulation decides whether to accept it.
//! * It never reads a clock. `now` is passed in, so a replayed message produces
//!   the same verdict on any machine.
//!
//! # What counts as usable
//!
//! Only three things, in this order: the reply is JSON, it carries an `intent`
//! field whose value is one of the closed enum spellings, and that intent is in
//! [`crate::context::ContextView::legal_intents`]. The transport's own `finish`
//! field is deliberately not consulted: the gateway this project talks to reports
//! `Unknown` for every reply, and a clean stop can still carry garbage.
//! Availability is a property of the bytes, not of the transport's opinion about
//! them.
//!
//! # The envelope's `context_hash`
//!
//! The envelope carries [`crate::context::ContextView::subject_state_hash`]
//! verbatim. That value is the simulation's causal fingerprint of the subject's
//! physical record — computed by its `subject_fingerprint` and handed to this
//! crate by the caller. It is never
//! [`ContextBeingView::fingerprint`](crate::context::ContextBeingView::fingerprint):
//! that one hashes the prompt-side summary, and the simulation recomputes its own
//! fingerprint when the proposal lands, refusing the proposal when the bytes
//! differ. An envelope built from a view-derived hash is stale by construction.

use model_client::ModelResponse;
use thiserror::Error;
use world_domain::{
    BeingActionPayload, BeingIntent, ContextHash, KindId, PROPOSAL_KIND_BEING_ACTION, Payload,
    ProposalEnvelope, ProposalId, Source, Tick,
};

use crate::context::ContextView;

/// Expiry of a proposal, in logical ticks, when the caller does not override it.
///
/// Sixty ticks is one in-game hour at the project's default tick rate. Expiry is
/// counted in ticks rather than wall-clock seconds (OPEN-20): a paused or
/// accelerated world must not make a decision stale at a different rate than the
/// world itself ages.
pub const DEFAULT_EXPIRY_TICKS: u32 = 60;

/// Why a reply could not become a proposal.
///
/// Every variant is named so a caller can map one to one telemetry counter; no
/// variant carries a free-form message *as its only meaning* — the `detail` fields
/// exist for logs, never for control flow.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AiProposalError {
    /// The reply carried no text, or the backend reported zero completion tokens.
    #[error("the model returned an empty completion (request {request_id})")]
    EmptyCompletion {
        /// The request the empty reply belongs to.
        request_id: String,
    },
    /// The response did not echo a correlation id, so it cannot be attributed.
    #[error("the model response carries no request id")]
    MissingRequestId,
    /// The reply text is not a JSON object.
    #[error("the model reply is not a JSON object: {detail}")]
    MalformedJson {
        /// Parser diagnostic, for logs only.
        detail: String,
    },
    /// The JSON object has no `intent` field.
    #[error("the model reply has no `intent` field")]
    MissingIntent,
    /// The `intent` field exists but is not a string.
    #[error("the model reply's `intent` field is {found}, not a string")]
    IntentNotString {
        /// The JSON type that was found instead.
        found: &'static str,
    },
    /// The `intent` string is not one of the closed enum spellings.
    #[error("`{found}` is not a known intent")]
    UnknownIntent {
        /// The spelling the model used.
        found: String,
    },
    /// The reply's intent disagrees with the intent the caller decoded from it.
    #[error("the caller claimed {claimed:?} but the reply says {found:?}")]
    IntentMismatch {
        /// The intent the caller passed in.
        claimed: BeingIntent,
        /// The intent parsed out of the reply text.
        found: BeingIntent,
    },
    /// The reply named an intent outside this tick's legal set.
    #[error("{intent:?} was not one of the intents this context allows")]
    IntentNotAllowed {
        /// The rejected intent.
        intent: BeingIntent,
    },
    /// The reply arrived after its proposal had already expired.
    #[error("the reply arrived at tick {now} but expired at tick {expires_at_tick}")]
    Expired {
        /// The tick the reply was handled at.
        now: Tick,
        /// The tick the proposal would have expired at.
        expires_at_tick: Tick,
    },
    /// The expiry tick cannot be represented.
    #[error("tick overflow: {base} + {delta} ticks is not representable")]
    TickOverflow {
        /// The base tick the context was taken at.
        base: Tick,
        /// The requested lifetime, in ticks.
        delta: u32,
    },
    /// The derived proposal id is not a legal identifier.
    #[error("derived proposal id is invalid: {detail}")]
    InvalidProposalId {
        /// The identifier error, for logs only.
        detail: String,
    },
    /// The proposal kind is not a legal kind identifier.
    #[error("proposal kind is invalid: {detail}")]
    InvalidKind {
        /// The identifier error, for logs only.
        detail: String,
    },
    /// The envelope constructor rejected the assembled parts.
    #[error("the simulation rejected the proposal envelope: {detail}")]
    InvalidEnvelope {
        /// The domain error, for logs only.
        detail: String,
    },
}

impl AiProposalError {
    /// A stable, greppable code for logs and counters.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyCompletion { .. } => "AI_EMPTY_COMPLETION",
            Self::MissingRequestId => "AI_MISSING_REQUEST_ID",
            Self::MalformedJson { .. } => "AI_MALFORMED_JSON",
            Self::MissingIntent => "AI_MISSING_INTENT",
            Self::IntentNotString { .. } => "AI_INTENT_NOT_STRING",
            Self::UnknownIntent { .. } => "AI_UNKNOWN_INTENT",
            Self::IntentMismatch { .. } => "AI_INTENT_MISMATCH",
            Self::IntentNotAllowed { .. } => "AI_INTENT_NOT_ALLOWED",
            Self::Expired { .. } => "AI_PROPOSAL_EXPIRED",
            Self::TickOverflow { .. } => "AI_TICK_OVERFLOW",
            Self::InvalidProposalId { .. } => "AI_INVALID_PROPOSAL_ID",
            Self::InvalidKind { .. } => "AI_INVALID_KIND",
            Self::InvalidEnvelope { .. } => "AI_INVALID_ENVELOPE",
        }
    }
}

/// Decode the frozen decision out of a model reply.
///
/// Strict on purpose: the outer value must be a JSON *object*, `intent` must be
/// present and a string, and the string must match a [`BeingIntent`] spelling
/// exactly — no case folding, no trimming. A model that answers `"Intent"` or
/// `" idle"` is told its answer was unusable rather than silently given a
/// different intention than the one it wrote.
///
/// Unknown extra fields are tolerated: the reply is a hint channel, and a future
/// provider may add metadata we do not care about.
pub fn parse_reply_intent(text: &str) -> Result<BeingIntent, AiProposalError> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| AiProposalError::MalformedJson {
            detail: error.to_string(),
        })?;

    let serde_json::Value::Object(object) = value else {
        return Err(AiProposalError::MalformedJson {
            detail: format!("the reply is a {}, not an object", json_kind(&value)),
        });
    };

    let Some(field) = object.get("intent") else {
        return Err(AiProposalError::MissingIntent);
    };

    let serde_json::Value::String(spelling) = field else {
        return Err(AiProposalError::IntentNotString {
            found: json_kind(field),
        });
    };

    BeingIntent::parse(spelling).ok_or_else(|| AiProposalError::UnknownIntent {
        found: spelling.clone(),
    })
}

/// Build the proposal a reply justifies, with the default expiry.
///
/// See [`proposal_from_response_with_expiry`]; this is the same operation at
/// [`DEFAULT_EXPIRY_TICKS`].
pub fn proposal_from_response(
    ctx: &ContextView,
    resp: &ModelResponse,
    intent: BeingIntent,
    now: Tick,
) -> Result<ProposalEnvelope, AiProposalError> {
    proposal_from_response_with_expiry(ctx, resp, intent, now, DEFAULT_EXPIRY_TICKS)
}

/// Build the proposal a reply justifies, with an explicit expiry.
///
/// `intent` is the caller's decode of the same reply; it must agree with what the
/// reply says, so a shuffled field or a decoding bug on the caller's side cannot
/// put one intent in the envelope while the model asked for another.
///
/// The envelope's `context_hash` is
/// [`ContextView::subject_state_hash`] — the simulation's causal fingerprint of the
/// subject, passed in by the caller and copied verbatim. It is not
/// [`crate::context::ContextBeingView::fingerprint`], which hashes the summary the
/// model saw and would make every proposal stale at landing time. `base_tick` is
/// the context's tick, so a proposal is always dated by when the situation was
/// observed, not by when the reply happened to come back; `now` only decides
/// whether the reply is too late to be useful.
pub fn proposal_from_response_with_expiry(
    ctx: &ContextView,
    resp: &ModelResponse,
    intent: BeingIntent,
    now: Tick,
    expiry_ticks: u32,
) -> Result<ProposalEnvelope, AiProposalError> {
    if resp.request_id.trim().is_empty() {
        return Err(AiProposalError::MissingRequestId);
    }
    if resp.text.trim().is_empty() || resp.usage.completion_tokens == 0 {
        return Err(AiProposalError::EmptyCompletion {
            request_id: resp.request_id.clone(),
        });
    }

    let found = parse_reply_intent(&resp.text)?;
    if found != intent {
        return Err(AiProposalError::IntentMismatch {
            claimed: intent,
            found,
        });
    }
    if !ctx.allows_intent(intent) {
        return Err(AiProposalError::IntentNotAllowed { intent });
    }

    let expires_at_tick =
        ctx.tick
            .checked_add(u64::from(expiry_ticks))
            .ok_or(AiProposalError::TickOverflow {
                base: ctx.tick,
                delta: expiry_ticks,
            })?;
    if now > expires_at_tick {
        return Err(AiProposalError::Expired {
            now,
            expires_at_tick,
        });
    }

    let proposal_id = derived_proposal_id(ctx, &resp.request_id, intent, "model")?;
    assemble(ctx, proposal_id, expires_at_tick, intent, Source::Model)
}

/// Assemble the envelope around a decision.
///
/// Kept private so every producer shares one definition of "a well formed
/// proposal": the kind is always [`PROPOSAL_KIND_BEING_ACTION`], the payload is
/// always the frozen 18-byte being-action form, and the context hash is always
/// [`ContextView::subject_state_hash`] — the causal fingerprint the caller received
/// from the simulation, copied verbatim and never derived from this crate's view.
pub(crate) fn assemble(
    ctx: &ContextView,
    proposal_id: ProposalId,
    expires_at_tick: Tick,
    intent: BeingIntent,
    source: Source,
) -> Result<ProposalEnvelope, AiProposalError> {
    let kind =
        KindId::new(PROPOSAL_KIND_BEING_ACTION).map_err(|error| AiProposalError::InvalidKind {
            detail: error.to_string(),
        })?;
    let payload = Payload::new(BeingActionPayload::new(ctx.subject.being_id, intent).to_bytes());

    ProposalEnvelope::new(
        proposal_id,
        ctx.world_id,
        ctx.tick,
        expires_at_tick,
        ContextHash::from_bytes(ctx.subject_state_hash),
        source,
        ctx.subject.being_id,
        kind,
        payload,
    )
    .map_err(|error| AiProposalError::InvalidEnvelope {
        detail: error.to_string(),
    })
}

/// Derive the proposal identifier.
///
/// Deterministic from the things that identify *this* decision: the world, the
/// subject, the tick the context was taken at, the request it answers, the intent
/// and the producer. No clock, no entropy, so replaying a reply yields the same
/// id and a duplicated reply collides on the intake instead of creating a second
/// proposal. The prefix separates model and fallback ids by eye, but
/// [`ProposalEnvelope::source`] remains the authoritative discriminator.
pub(crate) fn derived_proposal_id(
    ctx: &ContextView,
    request_id: &str,
    intent: BeingIntent,
    producer: &str,
) -> Result<ProposalId, AiProposalError> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"world-ai.proposal.v1");
    hasher.update(producer.as_bytes());
    hasher.update(ctx.world_id.as_bytes());
    hasher.update(&ctx.subject.being_id.raw().to_be_bytes());
    hasher.update(&ctx.tick.get().to_be_bytes());
    hasher.update(request_id.as_bytes());
    hasher.update(&[intent.code()]);
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    let prefix = if producer == "model" { "ai" } else { "fb" };
    let text = format!("{prefix}-{}", &hex.as_str()[..32]);
    ProposalId::new(text).map_err(|error| AiProposalError::InvalidProposalId {
        detail: error.to_string(),
    })
}

/// The JSON type name of a value, for error messages.
fn json_kind(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "a boolean",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "an array",
        serde_json::Value::Object(_) => "an object",
    }
}
