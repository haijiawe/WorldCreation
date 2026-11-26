//! Proposal intake: an external proposal becomes a being intent, or it does not.
//!
//! The model side of the system never writes state. It submits a
//! [`world_domain::ProposalEnvelope`] describing what a being *should try to do*; this module
//! decides whether that proposal still describes the world it was generated against and, only
//! when the answer is yes, turns it into the single [`Mutation::SetBeingIntent`] write plus a
//! `proposal.accepted` fact.
//!
//! # Intent is an input, not an output
//!
//! This is the seam that keeps "the model chooses, the world decides what happens" checkable
//! rather than aspirational:
//!
//! * the write is authored by [`SYSTEM_PROPOSAL_INTAKE`], a channel that is *not* a registered
//!   simulation system, and it lands in [`world_domain::Stage::ValidateInputs`] — the stage
//!   that exists for inputs, before any system of the tick runs;
//! * [`crate::applier::apply`] refuses the mutation from any other system, so a simulation
//!   system cannot invent an intent even by accident;
//! * [`crate::systems::needs_system`] and [`crate::systems::movement_system`] read the intent
//!   and never write it.
//!
//! # Decision order
//!
//! The checks run in a fixed order and the first failure wins, so the same envelope always
//! produces the same outcome:
//!
//! 1. the proposal names another world → [`PERMISSION_DENIED`], no fact recorded;
//! 2. `expires_at_tick < current tick` → `proposal.expired`, counted as expired;
//! 3. [`subject_fingerprint`] differs from the envelope's `context_hash` (including "the
//!    subject no longer exists") → `proposal.stale` with [`STALE_PROPOSAL`];
//! 4. `kind` is not [`world_domain::PROPOSAL_KIND_BEING_ACTION`] → `proposal.unknown_kind`;
//! 5. the payload is not a valid [`BeingActionPayload`] (or names a different being than the
//!    envelope) → `proposal.malformed`;
//! 6. otherwise the intent is written and `proposal.accepted` is appended.
//!
//! Expiry is checked before staleness on purpose: a proposal that ran out of time is expired
//! regardless of what happened to its subject, and the counter an operator looks at should say
//! "too late" rather than "stale".
//!
//! # The subject fingerprint
//!
//! [`subject_fingerprint`] is `blake3(postcard(subject's physical record))`. It covers exactly
//! the facts a proposal's viability depends on — identity, location, hunger, energy, alive —
//! and deliberately covers neither the being's `name` (a rename must not invalidate a
//! proposal) nor its intent (intent is what a proposal *produces*; including it would make
//! every accepted proposal invalidate the next one for the same being). Nothing in the
//! fingerprint reads a clock, so the same subject state always hashes the same.
//!
//! # Replay
//!
//! An accepted proposal is an input to a tick, so it has to be replayed as one. The session
//! records the change set this module returns and re-applies it in `Stage::ValidateInputs`
//! before the tick's systems run, which is why [`crate::session::WorldSession::replay_to`]
//! reproduces a world that was steered by accepted proposals.

use core::fmt;

use serde::Serialize;
use world_domain::{
    BeingActionPayload, CausedBy, EntityId, EventActor, KindId, PROPOSAL_KIND_BEING_ACTION,
    Payload, ProposalEnvelope, ProposalId, Stage, SystemId, Tick,
};

use crate::applier::{self, ApplyContext};
use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::ApplyError;
use crate::state::WorldState;

/// Identifier of the proposal intake channel.
///
/// This is **not** a registered system: it never appears in a `SystemRegistry` and owns no
/// stage, cadence or lens. It exists so that a `SetBeingIntent` mutation has an author
/// distinct from every real system, and so its RNG stream (if it ever drew one) could not
/// collide with a real system's.
///
/// Registered systems number `1..=999`. Authors that are not registered systems use
/// `>= 1000`, which keeps the two spaces from ever overlapping again — the previous id `7`
/// silently collided with `agriculture_system`.
///
/// It is deliberately *not* a registered [`crate::system::System`]: it runs no simulation
/// logic, it only carries the authority to write [`crate::change::Mutation::SetBeingIntent`].
/// The value `7` is the next free slot after the six batch-1 systems
/// (`1` calendar … `6` narrative) and is frozen by the JOB-0005 contract.
pub const SYSTEM_PROPOSAL_INTAKE: SystemId = SystemId::new(1000);

/// Event kind recorded when a proposal was accepted and its intent landed.
pub const EVENT_PROPOSAL_ACCEPTED: &str = "proposal.accepted";

/// Event kind recorded when a proposal arrived after `expires_at_tick`.
pub const EVENT_PROPOSAL_EXPIRED: &str = "proposal.expired";

/// Event kind recorded when the subject no longer matches the proposal's `context_hash`.
pub const EVENT_PROPOSAL_STALE: &str = "proposal.stale";

/// Event kind recorded when the proposal's `kind` is not a known proposal kind.
pub const EVENT_PROPOSAL_UNKNOWN_KIND: &str = "proposal.unknown_kind";

/// Event kind recorded when the proposal's payload cannot be decoded.
pub const EVENT_PROPOSAL_MALFORMED: &str = "proposal.malformed";

/// Rejection code: the world moved on since the proposal was generated.
///
/// Also used for expiry, because "too late" is a form of "no longer true".
pub const STALE_PROPOSAL: &str = "STALE_PROPOSAL";

/// Rejection code: the proposal itself is not well formed (unknown kind, bad payload).
pub const INVALID_ARGUMENT: &str = "INVALID_ARGUMENT";

/// Rejection code: the proposal has no authority here (it names another world).
pub const PERMISSION_DENIED: &str = "PERMISSION_DENIED";

/// Outcome code reported for an accepted proposal.
pub const ACCEPTED: &str = "ACCEPTED";

/// A proposal that was accepted and whose intent has been written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcceptedProposal {
    /// The idempotency key of the proposal; unique per world.
    pub proposal_id: ProposalId,
    /// The tick the proposal was generated against.
    pub base_tick: Tick,
    /// The tick whose input stage the intent was written in.
    ///
    /// This is the tick the intent acts on: the systems of this tick read it.
    pub accepted_at_tick: Tick,
    /// The subject fingerprint the proposal was accepted against.
    ///
    /// Stored rather than recomputed so an accepted proposal can be audited against the
    /// snapshot it was landed in, even after the subject has moved on.
    pub context_hash: [u8; 32],
}

/// What happened to one submitted proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalOutcome {
    /// The intent was written; the world will act on it this tick.
    Accepted(AcceptedProposal),
    /// The proposal was refused and nothing about the world changed.
    Rejected {
        /// Stable machine-readable code: [`STALE_PROPOSAL`], [`INVALID_ARGUMENT`] or
        /// [`PERMISSION_DENIED`].
        code: &'static str,
        /// Human-readable explanation, for logs. Never hashed into state.
        detail: String,
    },
}

impl ProposalOutcome {
    /// Returns `true` when the proposal was accepted.
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted(_))
    }

    /// The stable outcome code: [`ACCEPTED`] or the rejection code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Accepted(_) => ACCEPTED,
            Self::Rejected { code, .. } => code,
        }
    }
}

impl fmt::Display for ProposalOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Accepted(accepted) => write!(
                formatter,
                "accepted {} at tick {}",
                accepted.proposal_id, accepted.accepted_at_tick
            ),
            Self::Rejected { code, detail } => write!(formatter, "rejected {code}: {detail}"),
        }
    }
}

/// The physical record of a proposal subject, as hashed into
/// [`subject_fingerprint`].
///
/// Field order is the hash input: append only, and never reuse a field for a different
/// meaning, or every stored `context_hash` silently changes meaning.
#[derive(Serialize)]
struct SubjectRecord {
    /// The subject being.
    being: EntityId,
    /// Where the subject stands.
    location: EntityId,
    /// Hunger, in basis points.
    hunger: i32,
    /// Energy, in basis points.
    energy: i32,
    /// Whether the subject is alive.
    alive: bool,
}

/// The causal fingerprint of `subject` as it is now, or `None` when no such being exists.
///
/// A caller generating a proposal stores this value in the envelope's `context_hash`; the
/// intake recomputes it at landing time and refuses the proposal when the two differ, which
/// is how "the model decided against a world that no longer exists" becomes a rejection
/// instead of a surprise.
///
/// The hash covers the subject's physical record only — see the module documentation for what
/// is included and, more importantly, what is not.
#[must_use]
pub fn subject_fingerprint(state: &WorldState, subject: EntityId) -> Option<[u8; 32]> {
    let being = state.society.beings.get(&subject)?;
    let record = SubjectRecord {
        being: being.id,
        location: being.location,
        hunger: being.hunger.get(),
        energy: being.energy.get(),
        alive: being.alive,
    };
    let bytes = postcard::to_allocvec(&record).ok()?;
    Some(*blake3::hash(&bytes).as_bytes())
}

/// Why a proposal was refused, before it is turned into an outcome and an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    /// Later than `expires_at_tick`.
    Expired,
    /// The subject is gone or its physical record changed.
    Stale,
    /// The `kind` is not a known proposal kind.
    UnknownKind,
    /// The payload does not decode into a `being_action` payload.
    Malformed,
    /// The envelope names a different world.
    ForeignWorld,
}

impl Cause {
    /// The rejection code reported to the caller.
    const fn code(self) -> &'static str {
        match self {
            Self::Expired | Self::Stale => STALE_PROPOSAL,
            Self::UnknownKind | Self::Malformed => INVALID_ARGUMENT,
            Self::ForeignWorld => PERMISSION_DENIED,
        }
    }

    /// The event kind recording this rejection, when it is recorded at all.
    ///
    /// A proposal for another world is not recorded here: it was never an input to this
    /// world, and writing it into this world's narrative would let a misaddressed proposal
    /// rewrite history it does not belong to.
    const fn event_kind(self) -> Option<&'static str> {
        match self {
            Self::Expired => Some(EVENT_PROPOSAL_EXPIRED),
            Self::Stale => Some(EVENT_PROPOSAL_STALE),
            Self::UnknownKind => Some(EVENT_PROPOSAL_UNKNOWN_KIND),
            Self::Malformed => Some(EVENT_PROPOSAL_MALFORMED),
            Self::ForeignWorld => None,
        }
    }
}

/// One decided proposal: the outcome to report, the change set that records it, and whether
/// the decision was an expiry.
///
/// A session needs the three apart: the outcome goes back to the submitter, the change set is
/// the input it must replay, and "expired" is counted separately from "rejected" because a
/// proposal that ran out of time is not a proposal that was wrong.
pub(crate) struct Landed {
    /// What the caller is told.
    pub(crate) outcome: ProposalOutcome,
    /// The writes that make the decision a fact. Empty for a foreign-world proposal.
    pub(crate) changes: ChangeSet,
    /// Whether the proposal was refused for being late.
    pub(crate) expired: bool,
}

/// Decides `envelope` against `state` without writing anything.
///
/// This is the half a session calls when a proposal arrives: it validates against the current
/// world and produces the change set that will be landed at the next tick boundary. Separating
/// decision from landing is what keeps a submission from writing outside a tick.
///
/// # Errors
///
/// Returns [`ApplyError`] only when the decision's own event drafts cannot be built (an event
/// kind that is not a valid [`KindId`]). A decision that *refuses* the proposal is not an
/// error: it is a [`ProposalOutcome::Rejected`], because refusing a bad proposal is normal
/// operation.
pub(crate) fn evaluate(
    state: &WorldState,
    envelope: &ProposalEnvelope,
) -> Result<Landed, ApplyError> {
    decide(state, envelope)
}

/// Decides `envelope` against `state` and lands the decision in one step.
///
/// This is what a caller with no tick boundary of its own uses — a test, or a host that owns the
/// tick. A session does not: it decides with [`evaluate`] when the proposal arrives and lands
/// with [`land_decision`] at the tick boundary, so that no submission writes outside a tick.
///
/// # Errors
///
/// Returns [`ApplyError`] when the decision's writes cannot be landed — for example when the
/// narrative has no sequence number left. A refused proposal is not an error.
#[cfg(test)]
pub(crate) fn land(
    state: &mut WorldState,
    envelope: &ProposalEnvelope,
) -> Result<Landed, ApplyError> {
    let landed = decide(state, envelope)?;
    land_decision(state, landed.changes.clone())?;
    Ok(landed)
}

/// Applies an already-decided change set at the current tick's input stage.
///
/// Split out so a session can hold a decision's writes and land them later without re-deciding:
/// the decision was made against a world that cannot change between the two points (a tick only
/// moves forward through the same session, and a load clears the held decisions).
///
/// # Errors
///
/// Returns [`ApplyError`] from [`crate::applier::apply`] when a write is invalid or the tick
/// moved.
pub(crate) fn land_decision(state: &mut WorldState, changes: ChangeSet) -> Result<(), ApplyError> {
    if changes.is_empty() {
        return Ok(());
    }
    let context = ApplyContext::new(
        state.meta.tick,
        SYSTEM_PROPOSAL_INTAKE,
        Stage::ValidateInputs,
    );
    applier::apply(state, &changes, &context)?;
    Ok(())
}

/// Decides one proposal without writing anything.
fn decide(state: &WorldState, envelope: &ProposalEnvelope) -> Result<Landed, ApplyError> {
    let current = state.meta.tick;

    if envelope.world_id() != state.meta.world_id {
        return refuse(
            state,
            envelope,
            Cause::ForeignWorld,
            format!(
                "proposal targets world {} but this session owns {}",
                envelope.world_id(),
                state.meta.world_id
            ),
        );
    }

    if envelope.expires_at_tick() < current {
        return refuse(
            state,
            envelope,
            Cause::Expired,
            format!(
                "proposal expired at tick {} and arrived at tick {current}",
                envelope.expires_at_tick()
            ),
        );
    }

    let fingerprint = subject_fingerprint(state, envelope.subject_id());
    if fingerprint.as_ref() != Some(envelope.context_hash().as_bytes()) {
        let detail = match fingerprint {
            Some(found) => format!(
                "subject {} changed since the proposal was generated (context hash {} != {})",
                envelope.subject_id(),
                hex(&found),
                hex(envelope.context_hash().as_bytes())
            ),
            None => format!(
                "subject {} does not exist in this world",
                envelope.subject_id()
            ),
        };
        return refuse(state, envelope, Cause::Stale, detail);
    }

    if envelope.kind().as_str() != PROPOSAL_KIND_BEING_ACTION {
        return refuse(
            state,
            envelope,
            Cause::UnknownKind,
            format!(
                "unknown proposal kind '{}', only '{PROPOSAL_KIND_BEING_ACTION}' is understood",
                envelope.kind()
            ),
        );
    }

    let Ok(payload) = BeingActionPayload::from_bytes(envelope.payload().as_bytes()) else {
        return refuse(
            state,
            envelope,
            Cause::Malformed,
            format!(
                "payload of {} bytes is not a valid being-action payload",
                envelope.payload().len()
            ),
        );
    };
    if payload.being_id() != envelope.subject_id() {
        return refuse(
            state,
            envelope,
            Cause::Malformed,
            format!(
                "payload names being {} but the envelope names {}",
                payload.being_id(),
                envelope.subject_id()
            ),
        );
    }

    // Accepted: the intent write and the fact that records it travel in one change set, so
    // either both land or neither does.
    let intent = payload.intent();
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingIntent {
        id: envelope.subject_id(),
        intent,
    });
    changes.push(Mutation::AppendEvent {
        draft: event_draft(
            EVENT_PROPOSAL_ACCEPTED,
            envelope.subject_id(),
            envelope.proposal_id(),
            Payload::new(payload.to_bytes()),
        )?,
    });

    Ok(Landed {
        outcome: ProposalOutcome::Accepted(AcceptedProposal {
            proposal_id: envelope.proposal_id().clone(),
            base_tick: envelope.base_tick(),
            accepted_at_tick: current,
            context_hash: *envelope.context_hash().as_bytes(),
        }),
        changes,
        expired: false,
    })
}

/// Builds the refusal outcome and, when the subject is still addressable, its event.
///
/// A rejection is only written into the narrative when its subject exists: an event about a
/// subject the state has never heard of is a dangling fact, and [`crate::applier::apply`]
/// refuses those. The counter and the returned outcome still record the rejection.
fn refuse(
    state: &WorldState,
    envelope: &ProposalEnvelope,
    cause: Cause,
    detail: String,
) -> Result<Landed, ApplyError> {
    let mut changes = ChangeSet::new();
    if let Some(kind) = cause.event_kind()
        && state.has_entity(envelope.subject_id())
    {
        changes.push(Mutation::AppendEvent {
            draft: event_draft(
                kind,
                envelope.subject_id(),
                envelope.proposal_id(),
                Payload::new(Vec::new()),
            )?,
        });
    }
    Ok(Landed {
        outcome: ProposalOutcome::Rejected {
            code: cause.code(),
            detail,
        },
        changes,
        expired: cause == Cause::Expired,
    })
}

/// Builds an event draft authored by the intake channel on behalf of one proposal.
///
/// The causal link is the proposal id, which is what lets an operator ask "what did this
/// proposal do?" and get both the accepted and the rejected attempts.
fn event_draft(
    kind: &'static str,
    subject: EntityId,
    proposal_id: &ProposalId,
    payload: Payload,
) -> Result<EventDraft, ApplyError> {
    let kind = KindId::new(kind).map_err(|source| ApplyError::InvalidEvent {
        detail: source.to_string(),
    })?;
    Ok(
        EventDraft::new(kind, EventActor::System(SYSTEM_PROPOSAL_INTAKE), subject)
            .with_payload(payload)
            .with_caused_by(CausedBy::Proposal(proposal_id.clone())),
    )
}

/// Renders a 32-byte hash as lowercase hex, for rejection details only.
fn hex(bytes: &[u8; 32]) -> String {
    use core::fmt::Write as _;

    let mut text = String::with_capacity(64);
    for byte in bytes {
        // Writing into a `String` cannot fail; the result is discarded on purpose.
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests {
    use world_domain::{
        BasisPoints, BeingIntent, ContextHash, EntityKind, Grams, KindId, Payload, ProposalId,
        Source, WorldId,
    };

    use super::*;
    use crate::state::{Being, Location, Region, Society};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn region_id() -> EntityId {
        id(EntityKind::Region, 1)
    }

    fn location_id() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn being_id() -> EntityId {
        id(EntityKind::Being, 1)
    }

    fn world_id() -> WorldId {
        WorldId::from_bytes([0x33; 16])
    }

    fn state() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_id = world_id();
        state.meta.name = "proposal-test".to_owned();
        state.physical.regions.insert(
            region_id(),
            Region {
                id: region_id(),
                name: "R".to_owned(),
                climate_code: 5,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        state.physical.locations.insert(
            location_id(),
            Location {
                id: location_id(),
                region: region_id(),
                name: "L".to_owned(),
                food_stock: Grams::new(10),
                food_capacity: Grams::new(100),
                regen_per_tick: Grams::ZERO,
            },
        );
        state.society.beings.insert(
            being_id(),
            Being {
                id: being_id(),
                name: "B".to_owned(),
                location: location_id(),
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );
        state
    }

    fn envelope(state: &WorldState, intent: BeingIntent) -> ProposalEnvelope {
        envelope_with(
            state,
            intent,
            state.meta.tick,
            KindId::new(PROPOSAL_KIND_BEING_ACTION).unwrap(),
        )
    }

    fn envelope_with(
        state: &WorldState,
        intent: BeingIntent,
        expires_at_tick: Tick,
        kind: KindId,
    ) -> ProposalEnvelope {
        let payload = BeingActionPayload::new(being_id(), intent).to_bytes();
        ProposalEnvelope::new(
            ProposalId::new("prop-1").expect("proposal id"),
            state.meta.world_id,
            state.meta.tick,
            expires_at_tick,
            ContextHash::from_bytes(subject_fingerprint(state, being_id()).expect("fingerprint")),
            Source::Model,
            being_id(),
            kind,
            Payload::new(payload),
        )
        .expect("proposal envelope")
    }

    #[test]
    fn the_fingerprint_ignores_the_name_and_the_intent() {
        let baseline = state();
        let hash = subject_fingerprint(&baseline, being_id()).expect("fingerprint");

        // A rename must not invalidate a proposal.
        let mut renamed = baseline.clone();
        renamed
            .society
            .beings
            .get_mut(&being_id())
            .expect("being")
            .name = "renamed".to_owned();
        assert_eq!(subject_fingerprint(&renamed, being_id()), Some(hash));

        // Intent is what a proposal produces, so writing it must not invalidate the next one.
        let mut with_intent = baseline.clone();
        with_intent
            .society
            .intents
            .insert(being_id(), BeingIntent::Forage);
        assert_eq!(subject_fingerprint(&with_intent, being_id()), Some(hash));

        // The tick is not part of the record either: the same subject hashes the same forever.
        let mut next_tick = baseline.clone();
        next_tick.meta.tick = Tick::new(9);
        assert_eq!(subject_fingerprint(&next_tick, being_id()), Some(hash));
    }

    #[test]
    fn the_fingerprint_tracks_the_physical_record() {
        let baseline = state();
        let hash = subject_fingerprint(&baseline, being_id()).expect("fingerprint");
        for mutate in [
            (|s: &mut WorldState| {
                s.society.beings.get_mut(&being_id()).expect("being").hunger =
                    BasisPoints::new(1_001);
            }) as fn(&mut WorldState),
            |s: &mut WorldState| {
                s.society.beings.get_mut(&being_id()).expect("being").energy =
                    BasisPoints::new(4_999);
            },
            |s: &mut WorldState| {
                s.society.beings.get_mut(&being_id()).expect("being").alive = false;
            },
        ] {
            let mut changed = baseline.clone();
            mutate(&mut changed);
            assert_ne!(
                subject_fingerprint(&changed, being_id()),
                Some(hash),
                "a physical change must change the fingerprint"
            );
        }
        assert_eq!(
            subject_fingerprint(&baseline, id(EntityKind::Being, 99)),
            None
        );
    }

    #[test]
    fn an_accepted_proposal_writes_the_intent_and_records_the_fact() {
        let mut state = state();
        let envelope = envelope(&state, BeingIntent::Rest);
        let Landed {
            outcome, changes, ..
        } = land(&mut state, &envelope).expect("landed");

        assert!(outcome.is_accepted());
        assert_eq!(state.society.intent_of(being_id()), BeingIntent::Rest);
        assert_eq!(changes.len(), 2, "one intent write plus one accepted event");

        let accepted = match &outcome {
            ProposalOutcome::Accepted(accepted) => accepted,
            ProposalOutcome::Rejected { code, .. } => panic!("rejected with {code}"),
        };
        assert_eq!(accepted.accepted_at_tick, state.meta.tick);
        assert_eq!(accepted.base_tick, state.meta.tick);
        assert_eq!(state.narrative.events.len(), 1);
        let event = &state.narrative.events[0];
        assert_eq!(event.kind().as_str(), EVENT_PROPOSAL_ACCEPTED);
        assert_eq!(event.payload().as_bytes(), envelope.payload().as_bytes());
        assert_eq!(
            event.caused_by(),
            Some(&CausedBy::Proposal(ProposalId::new("prop-1").unwrap()))
        );
    }

    #[test]
    fn a_late_proposal_expires_before_anything_else_is_checked() {
        // Generated at tick 0 against a world that then ran past the proposal's expiry.
        let mut state = state();
        let envelope = envelope_with(
            &state,
            BeingIntent::Forage,
            Tick::new(10),
            KindId::new(PROPOSAL_KIND_BEING_ACTION).unwrap(),
        );
        state.meta.tick = Tick::new(11);

        let Landed {
            outcome, changes, ..
        } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), STALE_PROPOSAL);
        match outcome {
            ProposalOutcome::Rejected { detail, .. } => {
                assert!(detail.contains("expired"), "detail was {detail}");
            }
            ProposalOutcome::Accepted(_) => panic!("a late proposal must not be accepted"),
        }
        assert_eq!(
            state.narrative.events[0].kind().as_str(),
            EVENT_PROPOSAL_EXPIRED
        );
        assert_eq!(changes.len(), 1, "only the expired fact, no intent write");
        assert_eq!(state.society.intent_of(being_id()), BeingIntent::Idle);
    }

    #[test]
    fn a_changed_subject_makes_the_proposal_stale_even_if_the_expiry_allows_it() {
        let mut state = state();
        let envelope = envelope(&state, BeingIntent::Forage);
        state
            .society
            .beings
            .get_mut(&being_id())
            .expect("being")
            .hunger = BasisPoints::new(2_000);

        let Landed { outcome, .. } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), STALE_PROPOSAL);
        assert_eq!(state.society.intent_of(being_id()), BeingIntent::Idle);
        assert_eq!(
            state.narrative.events[0].kind().as_str(),
            EVENT_PROPOSAL_STALE
        );
    }

    #[test]
    fn an_unknown_kind_is_rejected_after_the_staleness_checks() {
        let mut state = state();
        let kind = KindId::new("not_a_proposal").expect("kind id");
        let envelope = envelope_with(&state, BeingIntent::Idle, state.meta.tick, kind);

        let Landed { outcome, .. } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), INVALID_ARGUMENT);
        assert_eq!(
            state.narrative.events[0].kind().as_str(),
            EVENT_PROPOSAL_UNKNOWN_KIND
        );
    }

    #[test]
    fn a_payload_for_another_being_is_malformed() {
        let mut state = state();
        let other = id(EntityKind::Being, 2);
        state.society.beings.insert(
            other,
            Being {
                id: other,
                name: "Other".to_owned(),
                location: location_id(),
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::ZERO,
                alive: true,
            },
        );
        let envelope = ProposalEnvelope::new(
            ProposalId::new("prop-2").expect("id"),
            state.meta.world_id,
            state.meta.tick,
            state.meta.tick,
            ContextHash::from_bytes(subject_fingerprint(&state, being_id()).expect("hash")),
            Source::Model,
            being_id(),
            KindId::new(PROPOSAL_KIND_BEING_ACTION).expect("kind"),
            Payload::new(BeingActionPayload::new(other, BeingIntent::Rest).to_bytes()),
        )
        .expect("envelope");

        let Landed { outcome, .. } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), INVALID_ARGUMENT);
        assert_eq!(
            state.narrative.events[0].kind().as_str(),
            EVENT_PROPOSAL_MALFORMED
        );
        assert_eq!(state.society.intent_of(being_id()), BeingIntent::Idle);
    }

    #[test]
    fn a_proposal_for_another_world_is_refused_without_leaving_a_trace() {
        let mut state = state();
        let mut envelope = envelope(&state, BeingIntent::Idle);
        // Rebuild the envelope against a different world id.
        envelope = ProposalEnvelope::new(
            envelope.proposal_id().clone(),
            WorldId::from_bytes([0x44; 16]),
            envelope.base_tick(),
            envelope.expires_at_tick(),
            envelope.context_hash(),
            envelope.source(),
            envelope.subject_id(),
            envelope.kind().clone(),
            envelope.payload().clone(),
        )
        .expect("envelope");

        let Landed {
            outcome, changes, ..
        } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), PERMISSION_DENIED);
        assert!(changes.is_empty(), "a foreign proposal records nothing");
        assert!(state.narrative.events.is_empty());
    }

    #[test]
    fn a_rejection_for_a_vanished_subject_is_counted_but_not_recorded() {
        let mut state = state();
        let envelope = envelope(&state, BeingIntent::Idle);
        state.society = Society::default();

        let Landed {
            outcome, changes, ..
        } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), STALE_PROPOSAL);
        assert!(changes.is_empty(), "no subject to attach the fact to");
        assert!(state.narrative.events.is_empty());
    }
}
