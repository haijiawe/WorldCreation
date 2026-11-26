//! External proposals crossing the tick boundary: decide on arrival, land as an intent, replay.
//!
//! These tests drive the whole seam the model-side JOB asks for, through the public API only:
//!
//! * [`world_sim::WorldSession::submit_proposal`] decides a
//!   [`world_domain::ProposalEnvelope`] against the world as it stands and answers immediately;
//! * the accepted intent lands at the next tick's input stage, so a system in that same tick
//!   reads it — an intent is an *input* to a tick, not a result of one;
//! * the landed decision is recorded, which is what lets [`world_sim::WorldSession::replay_to`]
//!   reproduce a world that was steered from outside;
//! * only [`world_sim::SYSTEM_PROPOSAL_INTAKE`] may write an intent: an ordinary system that
//!   tries is refused by the applier.
//!
//! The fixture is [`common::sample_state`]: six beings, four locations, all six systems.

mod common;

use common::in_memory_sink::InMemorySink;
use common::{being_id, registry, sample_state};
use world_domain::{
    BEING_ACTION_SCHEMA_VERSION, BeingActionPayload, BeingIntent, Cadence, ContextHash, EntityId,
    KindId, Payload, ProposalEnvelope, ProposalId, SchemaVersion, Source, Stage, StateLens,
    SystemId, SystemMetaDescriptor, Tick,
};
use world_sim::{
    ApplyError, ChangeSet, Fingerprint, Mutation, ProposalOutcome, STALE_PROPOSAL, SessionError,
    SimError, SystemContext, SystemError, WorldSession, WorldState, subject_fingerprint,
};

const SEED: u64 = 11;
/// Far enough away that a proposal is alive for the whole test unless it says otherwise.
const LATER: Tick = Tick::new(10_000);

/// A session over the fixture world, in `Ready`.
fn session(sink: InMemorySink) -> WorldSession<InMemorySink> {
    WorldSession::new(sample_state(SEED), registry(), sink)
}

/// A session over the fixture world, already `Running`.
fn running_session() -> WorldSession<InMemorySink> {
    let mut session = session(InMemorySink::new());
    session.start().expect("a fresh session starts");
    session
}

/// The first fixture being — the one these tests steer.
fn subject() -> EntityId {
    being_id(0)
}

fn proposal_id(text: &str) -> ProposalId {
    ProposalId::new(text).expect("a valid proposal id")
}

/// Builds an envelope against `state` as it is now, so the context hash matches on arrival.
fn envelope(
    state: &WorldState,
    subject: EntityId,
    intent: BeingIntent,
    expires_at_tick: Tick,
) -> ProposalEnvelope {
    let kind =
        KindId::new(world_domain::PROPOSAL_KIND_BEING_ACTION).expect("the being-action kind");
    let fingerprint = subject_fingerprint(state, subject).expect("the subject exists");
    envelope_with(
        state,
        subject,
        intent,
        expires_at_tick,
        kind,
        fingerprint,
        proposal_id("prop-1"),
    )
}

fn envelope_with(
    state: &WorldState,
    subject: EntityId,
    intent: BeingIntent,
    expires_at_tick: Tick,
    kind: KindId,
    context_hash: [u8; 32],
    proposal_id: ProposalId,
) -> ProposalEnvelope {
    ProposalEnvelope::new(
        proposal_id,
        state.meta.world_id,
        state.meta.tick,
        expires_at_tick,
        ContextHash::from_bytes(context_hash),
        Source::Model,
        subject,
        kind,
        Payload::new(BeingActionPayload::new(subject, intent).to_bytes()),
    )
    .expect("a well-formed envelope")
}

/// An envelope naming `subject` in a session's current world.
fn envelope_for(session: &WorldSession<InMemorySink>, intent: BeingIntent) -> ProposalEnvelope {
    envelope(session.world(), subject(), intent, LATER)
}

/// The outcome code of a rejection, panicking when it was accepted.
fn rejection_code(outcome: &ProposalOutcome) -> &'static str {
    match outcome {
        ProposalOutcome::Accepted(_) => panic!("expected a rejection, got {outcome:?}"),
        ProposalOutcome::Rejected { code, .. } => code,
    }
}

#[test]
fn an_accepted_proposal_lands_as_an_intent_before_the_tick_runs() {
    let mut session = running_session();
    let before = session.world().society.intent_of(subject());
    assert_ne!(
        before,
        BeingIntent::Rest,
        "the fixture must start elsewhere"
    );
    let envelope = envelope_for(&session, BeingIntent::Rest);
    let id = envelope.proposal_id().clone();

    let outcome = session
        .submit_proposal(envelope)
        .expect("a submission decides");
    let accepted = match &outcome {
        ProposalOutcome::Accepted(accepted) => accepted,
        ProposalOutcome::Rejected { code, detail } => {
            panic!("expected acceptance, got {code}: {detail}");
        }
    };
    assert_eq!(accepted.proposal_id, id, "the outcome names the proposal");
    assert_eq!(accepted.base_tick, Tick::ZERO, "decided against tick 0");
    assert_eq!(
        accepted.accepted_at_tick,
        Tick::ZERO,
        "landing tick is this tick"
    );
    assert_eq!(
        accepted.context_hash,
        subject_fingerprint(session.world(), subject()).expect("the subject exists"),
        "the accepted record keeps the hash it validated"
    );

    // Deciding is not landing: the world still shows the intent it had.
    assert_eq!(
        session.world().society.intent_of(subject()),
        before,
        "a decision must not write outside a tick"
    );
    assert_eq!(
        session.pending_proposals().len(),
        1,
        "pending until it lands"
    );

    session.advance(1).expect("the tick runs");
    assert_eq!(
        session.world().society.intent_of(subject()),
        BeingIntent::Rest,
        "the intent landed in the tick's input stage"
    );
    assert!(
        session.pending_proposals().is_empty(),
        "landed proposals leave the pending list"
    );
    assert_eq!(session.proposals_applied(), 1);
    assert_eq!(session.proposals_rejected(), 0);
    assert_eq!(session.proposals_expired(), 0);

    let facts: Vec<&str> = session
        .world()
        .narrative
        .events
        .iter()
        .map(|event| event.kind().as_str())
        .collect();
    assert!(
        facts.contains(&world_sim::EVENT_PROPOSAL_ACCEPTED),
        "the acceptance is a fact in the narrative, got {facts:?}"
    );
}

#[test]
fn a_late_proposal_is_counted_as_expired_and_never_lands() {
    let mut session = running_session();
    let before = session.world().society.intent_of(subject());
    // Generated against tick 0, expiring at tick 2, submitted after the world moved on.
    let envelope = envelope(
        session.world(),
        subject(),
        BeingIntent::Forage,
        Tick::new(2),
    );
    session.advance(5).expect("five ticks run");

    let outcome = session
        .submit_proposal(envelope)
        .expect("a submission decides");
    assert_eq!(rejection_code(&outcome), STALE_PROPOSAL);
    assert_eq!(session.proposals_expired(), 1, "late is expired");
    assert_eq!(
        session.proposals_rejected(),
        0,
        "an expiry is not a rejection (contract §4.2)"
    );
    assert_eq!(session.proposals_applied(), 0);
    assert!(session.pending_proposals().is_empty());
    assert_eq!(
        session.world().society.intent_of(subject()),
        before,
        "a late proposal never writes an intent"
    );
}

#[test]
fn a_proposal_for_a_changed_being_is_stale() {
    let mut session = running_session();
    let before = session.world().society.intent_of(subject());
    let envelope = envelope_for(&session, BeingIntent::Forage);
    let seen = Some(*envelope.context_hash().as_bytes());

    // The needs system and the resource system trade the being's hunger and energy around, so
    // a single tick can leave the physical record byte-identical. Advance until it really has
    // moved: the premise of this test is that the being changed while the hash did not.
    let mut ticks = 0;
    while subject_fingerprint(session.world(), subject()) == seen {
        assert!(
            ticks < 12,
            "the fixture being never changes; the premise is void"
        );
        session.advance(1).expect("a tick runs");
        ticks += 1;
    }

    let outcome = session
        .submit_proposal(envelope)
        .expect("a submission decides");
    assert_eq!(rejection_code(&outcome), STALE_PROPOSAL);
    assert_eq!(session.proposals_rejected(), 1);
    assert_eq!(session.proposals_expired(), 0);
    assert_eq!(session.proposals_applied(), 0);
    assert_eq!(
        session.world().society.intent_of(subject()),
        before,
        "a stale proposal never writes an intent"
    );
    // A refusal naming a living subject is itself a fact, and facts land inside the tick loop:
    // the recorded refusal appears once the next tick boundary is crossed.
    session.advance(1).expect("the next tick runs");
    assert!(
        session
            .world()
            .narrative
            .events
            .iter()
            .any(|event| event.kind().as_str() == world_sim::EVENT_PROPOSAL_STALE),
        "the refusal is a fact in the narrative"
    );
    assert_eq!(
        session.world().society.intent_of(subject()),
        before,
        "recording the refusal still must not write an intent"
    );
}

#[test]
fn resubmitting_a_proposal_id_returns_the_first_outcome_once() {
    let mut session = running_session();
    let envelope = envelope_for(&session, BeingIntent::Rest);
    let first = session
        .submit_proposal(envelope.clone())
        .expect("first submission");
    let second = session
        .submit_proposal(envelope)
        .expect("a duplicate is not an error");

    assert_eq!(
        first, second,
        "the same proposal id must report one outcome (docs/05 §6.2)"
    );
    assert_eq!(session.proposals_applied(), 1, "counted once");
    assert_eq!(session.pending_proposals().len(), 1, "queued once");
}

#[test]
fn an_unknown_kind_is_rejected_without_touching_the_being() {
    let mut session = running_session();
    let before = session.world().society.intent_of(subject());
    let kind = KindId::new("not_a_proposal").expect("a valid kind id");
    let fingerprint = subject_fingerprint(session.world(), subject()).expect("the subject exists");
    let envelope = envelope_with(
        session.world(),
        subject(),
        BeingIntent::Rest,
        LATER,
        kind,
        fingerprint,
        proposal_id("prop-unknown"),
    );

    let outcome = session
        .submit_proposal(envelope)
        .expect("a submission decides");
    assert_eq!(
        rejection_code(&outcome),
        world_sim::INVALID_ARGUMENT,
        "an unknown kind is invalid input, not stale"
    );
    assert_eq!(session.proposals_rejected(), 1);
    assert_eq!(session.world().society.intent_of(subject()), before);
}

#[test]
fn a_malformed_payload_is_rejected() {
    let mut session = running_session();
    let before = session.world().society.intent_of(subject());
    let fingerprint = subject_fingerprint(session.world(), subject()).expect("the subject exists");
    let envelope = {
        let world = session.world();
        ProposalEnvelope::new(
            proposal_id("prop-short"),
            world.meta.world_id,
            world.meta.tick,
            LATER,
            ContextHash::from_bytes(fingerprint),
            Source::Model,
            subject(),
            KindId::new(world_domain::PROPOSAL_KIND_BEING_ACTION).expect("the kind"),
            Payload::new(vec![BEING_ACTION_SCHEMA_VERSION, 0x00]),
        )
        .expect("a well-formed envelope")
    };

    let outcome = session
        .submit_proposal(envelope)
        .expect("a submission decides");
    assert_eq!(rejection_code(&outcome), world_sim::INVALID_ARGUMENT);
    assert_eq!(session.proposals_rejected(), 1);
    assert_eq!(session.world().society.intent_of(subject()), before);
}

#[test]
fn a_foraging_being_sheds_hunger_faster_than_an_idle_one() {
    // The same seed and the same ticks; the only difference is the intent.
    let hunger_after = |intent: BeingIntent| {
        let mut session = running_session();
        let envelope = envelope_for(&session, intent);
        session
            .submit_proposal(envelope)
            .expect("a submission decides");
        session.advance(10).expect("ten ticks run");
        session
            .world()
            .society
            .beings
            .get(&subject())
            .expect("the subject exists")
            .hunger
            .get()
    };

    let foraging = hunger_after(BeingIntent::Forage);
    let idle = hunger_after(BeingIntent::Idle);
    assert!(
        foraging < idle,
        "a foraging being must get less hungry than an idle one ({foraging} vs {idle})"
    );
}

#[test]
fn a_world_steered_from_outside_still_replays_its_own_history() {
    let mut session = running_session();
    let envelope = envelope_for(&session, BeingIntent::Forage);
    session
        .submit_proposal(envelope)
        .expect("a submission decides");
    session.advance(6).expect("six ticks run");

    let final_hash = Fingerprint::of(session.world());
    let report = session
        .replay_to(Tick::new(6))
        .expect("the history replays");
    assert_eq!(report.ticks_compared, 6);
    assert!(report.first_divergence.is_none(), "no divergence");
    assert_eq!(
        report.final_hash, final_hash,
        "the replay reproduces the steered world"
    );
    assert_eq!(
        session.world().society.intent_of(subject()),
        BeingIntent::Forage,
        "replaying does not disturb the live world"
    );
}

/// A system that tries to write an intent as if it were the proposal channel.
struct IntentWriter {
    meta: SystemMetaDescriptor,
}

impl IntentWriter {
    fn new() -> Self {
        Self {
            meta: SystemMetaDescriptor::new(
                SystemId::new(3),
                Stage::DecideLocal,
                &[StateLens::Society],
                &[StateLens::Society],
                Cadence::EVERY_TICK,
                SchemaVersion::CURRENT,
                false,
            ),
        }
    }
}

impl world_sim::System for IntentWriter {
    fn meta(&self) -> &SystemMetaDescriptor {
        &self.meta
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        if let Some(being) = cx.state.society.beings.keys().next() {
            out.push(Mutation::SetBeingIntent {
                id: *being,
                intent: BeingIntent::Rest,
            });
        }
        Ok(())
    }
}

#[test]
fn an_ordinary_system_cannot_write_an_intent() {
    let mut state = sample_state(SEED);
    let registry = world_sim::SystemRegistry::new(vec![Box::new(IntentWriter::new())])
        .expect("one system is a valid registry");

    let error = world_sim::advance_once(&mut state, &registry).expect_err("the write is refused");
    let SimError::Apply(ApplyError::UnexpectedSystem { expected, found }) = error else {
        panic!("expected UnexpectedSystem, got {error:?}");
    };
    assert_eq!(
        expected,
        world_sim::SYSTEM_PROPOSAL_INTAKE,
        "only the intake channel may write an intent"
    );
    assert_eq!(found, SystemId::new(3));
    assert_eq!(
        state.meta.tick,
        Tick::ZERO,
        "a refused tick lands nothing, not even the tick advance"
    );
}

#[test]
fn submitting_outside_a_running_session_is_refused() {
    let mut session = session(InMemorySink::new());
    session.close().expect("a ready session closes");
    let envelope = envelope(&sample_state(SEED), subject(), BeingIntent::Rest, LATER);
    let error = session
        .submit_proposal(envelope)
        .expect_err("a closed session takes no proposals");
    assert!(matches!(error, SessionError::IllegalTransition { .. }));
}
