//! One structured digest of the tick that just happened.
//!
//! [`ChronicleSystem`] runs last-but-one in [`Stage::CommitFacts`] and appends **at most one**
//! event per tick: a [`crate::systems::narrative_system::EVENT_KIND_TICK_DIGEST`] envelope
//! whose payload is a handful of little-endian integers — how many beings are alive, how many
//! were born, how many died, how many proposals were accepted.
//!
//! # No prose
//!
//! The digest carries no sentences. A chronicle that wrote prose would have to generate it
//! from a model, which would put a network call inside the tick and make the run
//! non-reproducible; it would also make the event stream a text product instead of a fact
//! stream. Numeric fields can be re-rendered into any language by a projection, and two runs
//! of the same seed stay byte-identical.
//!
//! # At most one per tick
//!
//! [`crate::systems::narrative_system`] (id `6`) already appends one
//! `narrative.tick_digest` per tick — its payload is `tick ‖ observed-event-count`. Two
//! systems emitting the same kind on the same tick would make "the digest for tick N"
//! ambiguous, so this system **defers to the base narrative digest** when it is present: it
//! looks for an event of that kind among the events already committed in this tick (the
//! driver hands exactly those to [`SystemContext::events`]) and returns without emitting
//! anything when it finds one.
//!
//! The two behaviours that follow are both wanted:
//!
//! * in the shipped registry, tick 0 already has the base digest, so the event stream keeps
//!   exactly one digest per tick — the invariant, not a duplicate;
//! * in a registry without [`crate::systems::narrative_system`] (a lean kernel, an embedding
//!   that only wants counts), this system is the one that supplies the digest, so the stream
//!   is never silent.
//!
//! Ordering makes it deterministic: both systems are in `CommitFacts` and the registry sorts
//! by `(stage, id)`, so `6` always lands before `16` and the deferral always sees the same
//! stream.
//!
//! # Births and deaths are counted from their events
//!
//! The counts are taken from the event stream — `being.born` and `being.died` — because the
//! state records neither a birth tick nor a death tick: [`crate::state::Being`] has an
//! `alive` flag and no timestamp, so "how many died *on this tick*" cannot be read off the
//! snapshot. Both kinds have a producer since JOB-0014: `population_system` appends
//! `being.born` next to the `AddBeing` it emits, and `needs_system` appends `being.died` at
//! the one place that flips `alive` to false. The payload layout did not have to change for
//! that — it was sized for these counters on day one, which is exactly why adding the
//! producers was not a wire-format change.

use world_domain::{
    EntityId, EventActor, KindId, Payload, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use crate::systems::narrative_system::EVENT_KIND_TICK_DIGEST;

/// The id of this system: `16`.
pub const SYSTEM_ID: SystemId = SystemId::new(16);

/// Declares what this system reads, writes and how often it runs.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::CommitFacts,
    &[StateLens::Society, StateLens::Narrative],
    &[StateLens::Narrative],
    world_domain::Cadence::EVERY_TICK,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// The event kind a birth is recorded under.
///
/// Produced by [`crate::systems::population_system`], one event per newborn, subject = the
/// birth location (the newborn does not exist yet in the pre-tick state).
pub const EVENT_KIND_BEING_BORN: &str = "being.born";

/// The event kind a death is recorded under.
///
/// Produced by [`crate::systems::needs_system`], at the one place in the crate that flips
/// `Being::alive` to false, subject = the being that died.
pub const EVENT_KIND_BEING_DIED: &str = "being.died";

/// The size of the digest payload in bytes: `tick(8) alive(4) births(4) deaths(4) accepted(4)`.
pub const DIGEST_PAYLOAD_LEN: usize = 24;

/// Appends the one structured digest of the tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChronicleSystem;

impl ChronicleSystem {
    /// Creates the system. It holds no state; the world state carries everything.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ChronicleSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    /// Appends the digest unless one of this kind already landed this tick.
    ///
    /// # Errors
    ///
    /// Returns [`SystemError::InvalidChange`] when the kind tag cannot be constructed, which
    /// would mean a compile-time constant stopped being a valid kind — a bug, not input.
    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // `cx.events` is exactly the events committed on this tick, so this is the "already
        // digested?" question and not a scan over history.
        if cx
            .events
            .iter()
            .any(|event| event.kind().as_str() == EVENT_KIND_TICK_DIGEST)
        {
            return Ok(());
        }

        let Some(subject) = digest_subject(cx.state) else {
            return Ok(());
        };

        let kind =
            KindId::new(EVENT_KIND_TICK_DIGEST).map_err(|source| SystemError::InvalidChange {
                system: SYSTEM_ID,
                detail: source.to_string(),
            })?;

        let payload = digest_payload(cx);

        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
                .with_payload(Payload::new(payload)),
        });
        Ok(())
    }
}

/// The fixed-width digest record for the tick `cx` belongs to.
///
/// This is the **one** encoder of the digest layout, shared by both producers so the two can
/// never drift apart: [`ChronicleSystem`] emits it directly, and
/// [`crate::systems::narrative_system`] — which wins in the shipped registry — emits the very
/// same bytes. The layout is:
///
/// ```text
/// tick(8) ‖ alive(4) ‖ births(4) ‖ deaths(4) ‖ accepted(4)
/// ```
///
/// all little-endian, `births` and `deaths` counted from the `being.born` and `being.died`
/// events committed this tick (those are the only place the count exists: a
/// [`crate::state::Being`] carries an `alive` flag and no timestamp).
pub(crate) fn digest_payload(cx: &SystemContext<'_>) -> Vec<u8> {
    let mut payload = Vec::with_capacity(DIGEST_PAYLOAD_LEN);
    payload.extend_from_slice(&cx.tick.get().to_le_bytes());
    payload.extend_from_slice(&count_u32(alive_count(cx.state)).to_le_bytes());
    payload.extend_from_slice(&count_kind(cx, EVENT_KIND_BEING_BORN).to_le_bytes());
    payload.extend_from_slice(&count_kind(cx, EVENT_KIND_BEING_DIED).to_le_bytes());
    payload
        .extend_from_slice(&count_kind(cx, crate::proposal::EVENT_PROPOSAL_ACCEPTED).to_le_bytes());
    payload
}

/// Living beings in the world right now.
#[must_use]
pub fn alive_count(state: &WorldState) -> usize {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .count()
}

/// How many events of `kind` landed this tick.
fn count_kind(cx: &SystemContext<'_>, kind: &str) -> u32 {
    count_u32(
        cx.events
            .iter()
            .filter(|event| event.kind().as_str() == kind)
            .count(),
    )
}

/// Saturating `usize` to `u32`, so a payload field can never wrap.
fn count_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The entity the digest event is filed against.
///
/// Mirrors [`crate::systems::narrative_system`]: the digest is about the world as a whole and
/// an event needs *some* subject, so the most specific one that exists is used — planet, then
/// region, then location, then being. A world with none of those (a default state) has
/// nothing to digest and no valid subject, so it gets no event.
fn digest_subject(state: &WorldState) -> Option<EntityId> {
    state
        .physical
        .primary_planet
        .or_else(|| state.physical.regions.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
        .or_else(|| state.society.beings.keys().next().copied())
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick};

    use super::*;
    use crate::state::{Being, Location, Region, WorldState};

    fn location() -> EntityId {
        EntityId::from_parts(EntityKind::Location, 1).expect("location id")
    }

    fn state() -> WorldState {
        let mut state = WorldState::default();
        let region = EntityId::from_parts(EntityKind::Region, 1).expect("region id");
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "Lowlands".to_string(),
                climate_code: 3,
                food_capacity: Grams::new(100),
                x: 0,
                y: 0,
            },
        );
        state.physical.locations.insert(
            location(),
            Location {
                id: location(),
                region,
                name: "Field".to_string(),
                food_stock: Grams::new(10),
                food_capacity: Grams::new(100),
                regen_per_tick: Grams::new(1),
            },
        );
        for id in 1..=2 {
            let being = EntityId::from_parts(EntityKind::Being, id).expect("being id");
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("Being {id}"),
                    location: location(),
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: id == 1,
                },
            );
        }
        state
    }

    fn context<'a>(
        state: &'a WorldState,
        events: &'a [world_domain::EventEnvelope],
    ) -> SystemContext<'a> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events,
        }
    }

    #[test]
    fn the_digest_counts_the_living() {
        let state = state();
        let mut out = ChangeSet::new();
        ChronicleSystem::new()
            .run(&context(&state, &[]), &mut out)
            .expect("run");
        assert_eq!(out.len(), 1, "one digest per tick, got {out:?}");
        let Mutation::AppendEvent { draft } = out.iter().next().expect("one") else {
            panic!("expected an AppendEvent");
        };
        assert_eq!(draft.kind.as_str(), EVENT_KIND_TICK_DIGEST);
        let payload = draft.payload.as_bytes();
        assert_eq!(payload.len(), DIGEST_PAYLOAD_LEN);
        let alive = u32::from_le_bytes(payload[8..12].try_into().expect("alive"));
        assert_eq!(alive, 1, "only one of the two beings is alive");
    }

    #[test]
    fn an_existing_digest_this_tick_suppresses_this_one() {
        let state = state();
        let kind = KindId::new(EVENT_KIND_TICK_DIGEST).expect("kind");
        let existing = world_domain::EventEnvelope::new(
            world_domain::EventId::new("evt_1").expect("event id"),
            state.meta.world_id,
            state.meta.tick,
            world_domain::EventSequence::FIRST,
            kind,
            EventActor::System(SystemId::new(6)),
            location(),
            Payload::new(Vec::new()),
            None,
        );
        let mut out = ChangeSet::new();
        ChronicleSystem::new()
            .run(&context(&state, &[existing]), &mut out)
            .expect("run");
        assert!(
            out.is_empty(),
            "a digest already landed this tick; a second one would make it ambiguous: {out:?}"
        );
    }

    #[test]
    fn an_empty_world_has_nothing_to_digest() {
        let state = WorldState::default();
        let mut out = ChangeSet::new();
        ChronicleSystem::new()
            .run(&context(&state, &[]), &mut out)
            .expect("run");
        assert!(out.is_empty());
    }

    #[test]
    fn the_digest_records_the_tick_it_belongs_to() {
        let mut state = state();
        state.meta.tick = Tick::new(77);
        let mut out = ChangeSet::new();
        ChronicleSystem::new()
            .run(&context(&state, &[]), &mut out)
            .expect("run");
        let Mutation::AppendEvent { draft } = out.iter().next().expect("one") else {
            panic!("expected an AppendEvent");
        };
        let payload = draft.payload.as_bytes();
        let tick = u64::from_le_bytes(payload[0..8].try_into().expect("tick"));
        assert_eq!(tick, 77);
    }
}
