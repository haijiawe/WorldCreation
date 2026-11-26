//! Tests for [`world_ai::fallback`]: the deterministic stand-in used when the
//! sidecar is disabled or has failed.
//!
//! Covers contract §4.5 requirement 7 (deterministic, legal, `LocalFallback`,
//! drawn uniformly rather than constant, and distinguishable from a model
//! proposal on the same tick).

mod common;

use std::collections::BTreeSet;

use common::{context, context_allowing, response};
use world_ai::fallback::{SYSTEM_WORLD_AI, choose_intent, fallback_proposal};
use world_ai::proposal::{DEFAULT_EXPIRY_TICKS, proposal_from_response};
use world_domain::{BeingActionPayload, BeingIntent, PROPOSAL_KIND_BEING_ACTION, Source, Tick};

/// The intent carried by a proposal's payload.
fn payload_intent(proposal: &world_domain::ProposalEnvelope) -> BeingIntent {
    BeingActionPayload::from_bytes(proposal.payload().as_bytes())
        .expect("the payload is a being-action payload")
        .intent()
}

#[test]
fn fallback_is_deterministic() {
    let view = context();
    let first = fallback_proposal(&view, 0x5EED, view.tick);
    let second = fallback_proposal(&view, 0x5EED, view.tick);
    let third = fallback_proposal(&view, 0x5EED, view.tick);

    assert_eq!(first, second, "same inputs, same bytes");
    assert_eq!(second, third);
}

#[test]
fn fallback_draws_only_from_the_legal_set() {
    let view = context_allowing(&[BeingIntent::Rest, BeingIntent::Move]);
    for seed in 0..256 {
        let proposal = fallback_proposal(&view, seed, view.tick);
        let intent = payload_intent(&proposal);
        assert!(
            matches!(intent, BeingIntent::Rest | BeingIntent::Move),
            "seed {seed} produced {intent:?}, which is outside the legal set"
        );
    }
}

#[test]
fn fallback_marks_itself_as_local() {
    let view = context();
    let proposal = fallback_proposal(&view, 1, view.tick);
    assert_eq!(
        proposal.source(),
        Source::LocalFallback,
        "the envelope source is how consumers tell a degraded reply from a model reply"
    );
}

#[test]
fn fallback_envelope_fields_are_correct() {
    let view = context();
    let now = view.tick;
    let proposal = fallback_proposal(&view, 11, now);

    assert_eq!(proposal.world_id(), view.world_id);
    assert_eq!(proposal.subject_id(), view.subject.being_id);
    assert_eq!(proposal.base_tick(), view.tick);
    assert_eq!(
        proposal.expires_at_tick(),
        Tick::new(view.tick.get() + u64::from(DEFAULT_EXPIRY_TICKS))
    );
    assert_eq!(
        proposal.context_hash().as_bytes(),
        &view.subject_state_hash,
        "the fallback envelope carries the caller-supplied causal fingerprint"
    );
    assert_eq!(proposal.kind().as_str(), PROPOSAL_KIND_BEING_ACTION);
    assert_eq!(proposal.payload().len(), 18);

    let payload =
        BeingActionPayload::from_bytes(proposal.payload().as_bytes()).expect("18-byte payload");
    assert_eq!(payload.being_id(), view.subject.being_id);
    assert!(view.allows_intent(payload.intent()));
    assert_eq!(payload.intent(), payload_intent(&proposal));
}

#[test]
fn fallback_varies_with_the_seed() {
    let view = context();
    let mut seen = BTreeSet::new();
    for seed in 0..256u64 {
        seen.insert(payload_intent(&fallback_proposal(&view, seed, view.tick)).code());
    }
    assert!(
        seen.len() > 1,
        "a constant fallback would be a hidden policy, not a fallback"
    );
    assert_eq!(
        seen.len(),
        BeingIntent::ALL.len(),
        "uniform over the legal set: every intent shows up within 256 seeds"
    );
}

#[test]
fn fallback_varies_with_the_tick() {
    let view = context();
    let mut seen = BTreeSet::new();
    for offset in 0..256u64 {
        let mut at_tick = view.clone();
        at_tick.tick = Tick::new(view.tick.get() + offset);
        seen.insert(payload_intent(&fallback_proposal(&at_tick, 3, at_tick.tick)).code());
    }
    assert!(seen.len() > 1, "the rng key includes the tick");
}

#[test]
fn fallback_is_stable_across_identical_contexts() {
    let view = context();
    let clone = view.clone();
    assert_eq!(
        fallback_proposal(&view, 42, view.tick),
        fallback_proposal(&clone, 42, clone.tick)
    );
}

#[test]
fn empty_legal_intents_fall_back_to_idle() {
    let mut view = context();
    view.legal_intents.clear();
    let proposal = fallback_proposal(&view, 7, view.tick);
    assert_eq!(payload_intent(&proposal), BeingIntent::Idle);
    assert_eq!(proposal.source(), Source::LocalFallback);
}

#[test]
fn default_expiry_is_sixty_ticks() {
    let view = context();
    let proposal = fallback_proposal(&view, 1, view.tick);
    assert_eq!(
        proposal.expires_at_tick().get() - proposal.base_tick().get(),
        u64::from(DEFAULT_EXPIRY_TICKS)
    );
    assert_eq!(DEFAULT_EXPIRY_TICKS, 60);
}

#[test]
fn expiry_can_be_overridden() {
    let view = context();
    let proposal = world_ai::fallback::fallback_proposal_with_expiry(&view, 1, view.tick, 5);
    assert_eq!(proposal.expires_at_tick(), Tick::new(view.tick.get() + 5));
}

#[test]
fn expiry_at_the_end_of_time_saturates() {
    let mut view = context();
    view.tick = Tick::MAX;
    // Contracts say expiry is a fixed tick count; at the very end of the
    // timeline there is nowhere left to go, and panicking would take the
    // tick loop down with it.
    let proposal = fallback_proposal(&view, 1, Tick::MAX);
    assert_eq!(proposal.base_tick(), Tick::MAX);
    assert_eq!(proposal.expires_at_tick(), Tick::MAX);
}

#[test]
fn choose_intent_agrees_with_the_proposal() {
    let view = context();
    for seed in 0..64 {
        let chosen = choose_intent(&view, seed, view.tick);
        assert_eq!(
            chosen,
            payload_intent(&fallback_proposal(&view, seed, view.tick))
        );
    }
}

#[test]
fn a_fallback_grows_a_distinguishable_source_on_the_same_tick() {
    let view = context();
    let now = view.tick;

    // The model path is given a reply that is perfectly legal, so the only
    // difference the consumer can see is the source (and the id prefix).
    let reply = response("{\"intent\":\"forage\"}");
    let from_model = proposal_from_response(&view, &reply, BeingIntent::Forage, now)
        .expect("a legal reply produces a proposal");
    let from_fallback = fallback_proposal(&view, 1, now);

    assert_eq!(from_model.base_tick(), from_fallback.base_tick());
    assert_eq!(from_model.world_id(), from_fallback.world_id());
    assert_eq!(from_model.source(), Source::Model);
    assert_ne!(
        from_model.source(),
        from_fallback.source(),
        "same tick, but a consumer can still tell them apart"
    );
    assert_ne!(
        from_model.proposal_id().as_str(),
        from_fallback.proposal_id().as_str()
    );
}

#[test]
fn the_fallback_system_id_is_a_real_identity() {
    assert_ne!(SYSTEM_WORLD_AI.get(), 0);
    assert!(
        SYSTEM_WORLD_AI.get() >= 1000,
        "non-registered channel ids stay out of the registered system number space"
    );
    assert_ne!(
        SYSTEM_WORLD_AI.get(),
        1000,
        "1000 is the proposal intake channel"
    );
}

#[test]
fn fallback_hash_uses_the_callers_subject_state_hash() {
    // Same caller-supplied physical fingerprint, same tick, different legal sets:
    // the prompt-side summary differs, but the causal fingerprint the simulation
    // will recompute does not, so the envelopes must carry the same hash.
    let view = context();
    let mut narrowed = view.clone();
    narrowed.legal_intents.retain(|i| *i == BeingIntent::Idle);

    let first = fallback_proposal(&view, 5, view.tick);
    let second = fallback_proposal(&narrowed, 5, narrowed.tick);
    assert_eq!(first.context_hash(), second.context_hash());
    assert_eq!(first.context_hash().as_bytes(), &view.subject_state_hash);
}
