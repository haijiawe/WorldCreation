//! Tests for [`world_ai::proposal`]: which replies may become proposals, and the
//! exact envelope they produce.
//!
//! Covers contract §4.5 requirements 3 (availability is decided from the bytes, not
//! from `FinishReason`), 4 (kind), 5 (tick arithmetic), 6 (`context_hash`) and the
//! "no `String` errors, named variants" rule.

mod common;

use common::{context, context_allowing, response, response_with_intent};
use model_client::FinishReason;
use world_ai::proposal::{
    AiProposalError, DEFAULT_EXPIRY_TICKS, parse_reply_intent, proposal_from_response,
    proposal_from_response_with_expiry,
};
use world_domain::{
    BEING_ACTION_PAYLOAD_LEN, BeingActionPayload, BeingIntent, PROPOSAL_KIND_BEING_ACTION, Source,
    Tick,
};

#[test]
fn legal_intent_is_accepted() {
    let reply = response("{\"intent\":\"rest\"}");
    let envelope = proposal_from_response(&context(), &reply, BeingIntent::Rest, Tick::new(7))
        .expect("a legal intent becomes a proposal");
    assert_eq!(envelope.source(), Source::Model);
}

#[test]
fn intent_outside_the_legal_set_is_rejected() {
    // `rest` is a perfectly good word; it is simply not on this tick's menu.
    let reply = response("{\"intent\":\"rest\"}");
    let view = context_allowing(&[BeingIntent::Idle, BeingIntent::Forage]);
    let error = proposal_from_response(&view, &reply, BeingIntent::Rest, Tick::new(7))
        .expect_err("a legal word outside the menu must be refused");
    assert_eq!(
        error,
        AiProposalError::IntentNotAllowed {
            intent: BeingIntent::Rest
        }
    );
    assert_eq!(error.code(), "AI_INTENT_NOT_ALLOWED");
}

#[test]
fn unknown_intent_spelling_is_rejected() {
    let reply = response("{\"intent\":\"dance\"}");
    let error = parse_reply_intent(&reply.text).expect_err("`dance` is not an intent");
    assert_eq!(
        error,
        AiProposalError::UnknownIntent {
            found: "dance".to_owned()
        }
    );
}

#[test]
fn intent_is_case_sensitive() {
    let error = parse_reply_intent("{\"intent\":\"Rest\"}").expect_err("case is not folded");
    assert_eq!(
        error,
        AiProposalError::UnknownIntent {
            found: "Rest".to_owned()
        }
    );
}

#[test]
fn intent_is_space_sensitive() {
    let error = parse_reply_intent("{\"intent\":\" rest\"}").expect_err("spaces are not trimmed");
    assert_eq!(
        error,
        AiProposalError::UnknownIntent {
            found: " rest".to_owned()
        }
    );
}

#[test]
fn non_json_reply_is_rejected() {
    let error = parse_reply_intent("sure, I will rest").expect_err("prose is not JSON");
    assert!(matches!(error, AiProposalError::MalformedJson { .. }));
    assert_eq!(error.code(), "AI_MALFORMED_JSON");
}

#[test]
fn json_array_is_not_a_decision() {
    let error = parse_reply_intent("[\"rest\"]").expect_err("an array is not an object");
    assert!(matches!(error, AiProposalError::MalformedJson { .. }));
}

#[test]
fn empty_text_is_rejected() {
    let reply = response("   ");
    let error = proposal_from_response(&context(), &reply, BeingIntent::Idle, Tick::new(7))
        .expect_err("whitespace is not a decision");
    assert!(matches!(error, AiProposalError::EmptyCompletion { .. }));
    assert_eq!(error.code(), "AI_EMPTY_COMPLETION");
}

#[test]
fn zero_completion_tokens_is_rejected() {
    // Text present, but the backend says it generated nothing: a transport artefact,
    // not a decision.
    let mut reply = response("{\"intent\":\"idle\"}");
    reply.usage.completion_tokens = 0;
    let error = proposal_from_response(&context(), &reply, BeingIntent::Idle, Tick::new(7))
        .expect_err("zero generated tokens is a failed completion");
    assert!(matches!(error, AiProposalError::EmptyCompletion { .. }));
}

#[test]
fn missing_intent_field_is_rejected() {
    let error = parse_reply_intent("{\"action\":\"rest\"}").expect_err("no intent field");
    assert_eq!(error, AiProposalError::MissingIntent);
    assert_eq!(error.code(), "AI_MISSING_INTENT");
}

#[test]
fn non_string_intent_is_rejected() {
    let error = parse_reply_intent("{\"intent\":7}").expect_err("an integer is not a spelling");
    assert_eq!(
        error,
        AiProposalError::IntentNotString { found: "a number" }
    );
    assert_eq!(error.code(), "AI_INTENT_NOT_STRING");
}

#[test]
fn caller_intent_must_match_the_reply() {
    // The caller decoded `forage`; the reply says `rest`. Refuse rather than pick one.
    let reply = response("{\"intent\":\"rest\"}");
    let error = proposal_from_response(&context(), &reply, BeingIntent::Forage, Tick::new(7))
        .expect_err("a disagreement between caller and reply must not be resolved silently");
    assert_eq!(
        error,
        AiProposalError::IntentMismatch {
            claimed: BeingIntent::Forage,
            found: BeingIntent::Rest,
        }
    );
}

#[test]
fn finish_reason_unknown_still_produces_a_proposal() {
    // Every reply from the gateway reports `Unknown`; it must not be read as failure.
    let reply = response_with_intent(BeingIntent::Socialize, FinishReason::Unknown);
    let envelope = proposal_from_response(&context(), &reply, BeingIntent::Socialize, Tick::new(7))
        .expect("Unknown is the normal case");
    assert_eq!(envelope.source(), Source::Model);
}

#[test]
fn finish_reason_stop_does_not_rescue_a_bad_reply() {
    // `Stop` is not a promise about content either.
    let reply = response_with_intent(BeingIntent::Rest, FinishReason::Stop);
    let bad = model_client::ModelResponse {
        text: "{\"intent\":\"dance\"}".to_owned(),
        ..reply
    };
    let error = proposal_from_response(&context(), &bad, BeingIntent::Rest, Tick::new(7))
        .expect_err("Stop plus unusable content is still unusable");
    assert!(matches!(error, AiProposalError::UnknownIntent { .. }));
}

#[test]
fn envelope_fields_are_correct() {
    let view = context();
    let reply = response("{\"intent\":\"forage\"}");
    let envelope =
        proposal_from_response(&view, &reply, BeingIntent::Forage, Tick::new(7)).expect("valid");

    assert_eq!(envelope.kind().as_str(), PROPOSAL_KIND_BEING_ACTION);
    assert_eq!(envelope.base_tick(), view.tick);
    assert_eq!(
        envelope.expires_at_tick(),
        Tick::new(7 + u64::from(DEFAULT_EXPIRY_TICKS))
    );
    assert_eq!(
        envelope.context_hash().as_bytes(),
        &view.subject_state_hash,
        "the envelope carries the caller-supplied causal fingerprint verbatim"
    );
    assert_eq!(envelope.source(), Source::Model);
    assert_eq!(envelope.subject_id(), view.subject.being_id);
    assert_eq!(envelope.world_id(), view.world_id);
}

#[test]
fn payload_decodes_back_to_the_same_intent() {
    let view = context();
    let reply = response("{\"intent\":\"socialize\"}");
    let envelope =
        proposal_from_response(&view, &reply, BeingIntent::Socialize, Tick::new(7)).expect("valid");
    let bytes = envelope.payload().as_bytes();
    assert_eq!(bytes.len(), BEING_ACTION_PAYLOAD_LEN);
    let payload = BeingActionPayload::from_bytes(bytes).expect("the payload is the frozen form");
    assert_eq!(payload.intent(), BeingIntent::Socialize);
    assert_eq!(payload.being_id(), view.subject.being_id);
}

#[test]
fn expiry_can_be_overridden() {
    let view = context();
    let reply = response("{\"intent\":\"idle\"}");
    let envelope =
        proposal_from_response_with_expiry(&view, &reply, BeingIntent::Idle, Tick::new(7), 5)
            .expect("valid");
    assert_eq!(envelope.expires_at_tick(), Tick::new(12));
}

#[test]
fn tick_overflow_is_an_error_not_a_panic() {
    let mut view = context();
    view.tick = Tick::MAX;
    let reply = response("{\"intent\":\"idle\"}");
    let error = proposal_from_response(&view, &reply, BeingIntent::Idle, Tick::MAX)
        .expect_err("MAX + 60 is not representable");
    assert_eq!(
        error,
        AiProposalError::TickOverflow {
            base: Tick::MAX,
            delta: DEFAULT_EXPIRY_TICKS,
        }
    );
    assert_eq!(error.code(), "AI_TICK_OVERFLOW");
}

#[test]
fn late_reply_is_rejected_as_expired() {
    let view = context();
    let reply = response("{\"intent\":\"idle\"}");
    let expires_at_tick = Tick::new(7 + u64::from(DEFAULT_EXPIRY_TICKS));
    let error = proposal_from_response(
        &view,
        &reply,
        BeingIntent::Idle,
        Tick::new(expires_at_tick.get() + 1),
    )
    .expect_err("a reply that outlived its proposal is not usable");
    assert_eq!(
        error,
        AiProposalError::Expired {
            now: Tick::new(expires_at_tick.get() + 1),
            expires_at_tick,
        }
    );
    assert_eq!(error.code(), "AI_PROPOSAL_EXPIRED");
}

#[test]
fn reply_on_the_expiry_tick_is_still_accepted() {
    let view = context();
    let reply = response("{\"intent\":\"idle\"}");
    let expires_at_tick = Tick::new(7 + u64::from(DEFAULT_EXPIRY_TICKS));
    let envelope =
        proposal_from_response(&view, &reply, BeingIntent::Idle, expires_at_tick).expect("valid");
    assert_eq!(envelope.expires_at_tick(), expires_at_tick);
}

#[test]
fn response_without_request_id_is_rejected() {
    let mut reply = response("{\"intent\":\"idle\"}");
    reply.request_id.clear();
    let error = proposal_from_response(&context(), &reply, BeingIntent::Idle, Tick::new(7))
        .expect_err("an unattributable reply cannot become a proposal");
    assert_eq!(error, AiProposalError::MissingRequestId);
}

#[test]
fn proposal_id_is_deterministic_for_the_same_reply() {
    let view = context();
    let reply = response("{\"intent\":\"move\"}");
    let first =
        proposal_from_response(&view, &reply, BeingIntent::Move, Tick::new(7)).expect("valid");
    let second =
        proposal_from_response(&view, &reply, BeingIntent::Move, Tick::new(7)).expect("valid");
    assert_eq!(first.proposal_id(), second.proposal_id());
}

#[test]
fn proposal_id_differs_per_request() {
    let view = context();
    let first = response("{\"intent\":\"move\"}");
    let mut second = response("{\"intent\":\"move\"}");
    second.request_id = "req-test-2".to_owned();
    let first = proposal_from_response(&view, &first, BeingIntent::Move, Tick::new(7)).expect("1");
    let second =
        proposal_from_response(&view, &second, BeingIntent::Move, Tick::new(7)).expect("2");
    assert_ne!(first.proposal_id(), second.proposal_id());
}

#[test]
fn extra_json_fields_are_tolerated() {
    let reply = response("{\"intent\":\"rest\",\"why\":\"tired\",\"confidence\":0.9}");
    let envelope = proposal_from_response(&context(), &reply, BeingIntent::Rest, Tick::new(7))
        .expect("a hint channel tolerates extra fields");
    assert_eq!(envelope.source(), Source::Model);
}

#[test]
fn every_error_has_a_distinct_code() {
    let codes = [
        AiProposalError::EmptyCompletion {
            request_id: String::new(),
        }
        .code(),
        AiProposalError::MissingRequestId.code(),
        AiProposalError::MalformedJson {
            detail: String::new(),
        }
        .code(),
        AiProposalError::MissingIntent.code(),
        AiProposalError::IntentNotString { found: "a number" }.code(),
        AiProposalError::UnknownIntent {
            found: String::new(),
        }
        .code(),
        AiProposalError::IntentMismatch {
            claimed: BeingIntent::Idle,
            found: BeingIntent::Rest,
        }
        .code(),
        AiProposalError::IntentNotAllowed {
            intent: BeingIntent::Idle,
        }
        .code(),
        AiProposalError::Expired {
            now: Tick::ZERO,
            expires_at_tick: Tick::ZERO,
        }
        .code(),
        AiProposalError::TickOverflow {
            base: Tick::ZERO,
            delta: 0,
        }
        .code(),
        AiProposalError::InvalidProposalId {
            detail: String::new(),
        }
        .code(),
        AiProposalError::InvalidKind {
            detail: String::new(),
        }
        .code(),
        AiProposalError::InvalidEnvelope {
            detail: String::new(),
        }
        .code(),
    ];
    let mut sorted = codes.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), codes.len(), "codes must be unique: {codes:?}");
}

#[test]
fn the_envelope_hash_comes_from_the_caller_not_the_view() {
    // Regression guard: the envelope used to be stamped with
    // `ContextBeingView::fingerprint()`, which the simulation recomputes from a
    // different byte source and therefore rejected as stale every single time. The
    // only correct source is the fingerprint the caller passes in.
    let reply = response("{\"intent\":\"rest\"}");
    let now = Tick::new(7);

    // (a) Two views identical except the caller's fingerprint must produce
    // envelopes with different context hashes.
    let base = context();
    let mut other_fingerprint = base.clone();
    other_fingerprint.subject_state_hash = [0x33; 32];

    let from_base = proposal_from_response(&base, &reply, BeingIntent::Rest, now).expect("valid");
    let from_other =
        proposal_from_response(&other_fingerprint, &reply, BeingIntent::Rest, now).expect("valid");
    assert_ne!(
        from_base.context_hash(),
        from_other.context_hash(),
        "the envelope must carry the caller's fingerprint instead of ignoring it"
    );
    assert_eq!(
        from_base.context_hash().as_bytes(),
        &base.subject_state_hash,
        "the envelope copies the caller's fingerprint verbatim"
    );

    // (b) Two views that differ in the prompt-side summary but share the caller's
    // fingerprint must produce equal context hashes, while the view-side
    // fingerprint moves. This is the exact shape of the original bug: a renamed or
    // busier being used to rewrite the envelope hash, so the simulation's
    // recomputation could never match.
    let mut renamed = base.clone();
    renamed.subject.name = "Grace".to_owned();
    renamed.subject.nearby_beings = base.subject.nearby_beings.wrapping_add(1);
    assert_ne!(
        base.subject.fingerprint(),
        renamed.subject.fingerprint(),
        "the fixture must actually move the view-side fingerprint"
    );

    let from_renamed =
        proposal_from_response(&renamed, &reply, BeingIntent::Rest, now).expect("valid");
    assert_eq!(
        from_base.context_hash(),
        from_renamed.context_hash(),
        "a display-name or neighbour change must not move the causal fingerprint"
    );

    // The fallback shares `assemble`, so it must obey the same rule.
    let fallback_base = world_ai::fallback::fallback_proposal(&base, 3, now);
    let fallback_renamed = world_ai::fallback::fallback_proposal(&renamed, 3, now);
    assert_eq!(
        fallback_base.context_hash(),
        fallback_renamed.context_hash(),
        "the fallback envelope is not allowed to hash the prompt-side summary either"
    );
    assert_eq!(
        fallback_base.context_hash(),
        from_base.context_hash(),
        "model and fallback envelopes of one context share the caller's fingerprint"
    );
}
