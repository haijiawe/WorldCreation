//! Narrative: one digest event per tick summarising what just happened.
//!
//! The tick's committed facts are already individual events in
//! [`world_domain::StateLens::Narrative`]; this system adds the sentence that ties them
//! together. It runs in the last non-projection stage, so `cx.events` already contains
//! everything the other systems committed this tick, and it reduces them to a single
//! `narrative.tick_digest` event.
//!
//! # The payload is the chronicle record
//!
//! The digest carries the **same fixed-width record** [`crate::systems::chronicle_system`]
//! defines — `tick(8) alive(4) births(4) deaths(4) accepted(4)` — through the same encoder,
//! so whichever of the two producers wins a given tick the reader sees one layout. This system
//! wins in the shipped registry (it has the lower id in `CommitFacts`), which is what makes
//! the chronicle's births and deaths counters observable at all.
//!
//! Keeping the digest as an ordinary event means the narrative is self-describing: a
//! reader can count digests to know how many ticks were simulated, without trusting
//! `meta.tick`.
//!
//! # No prose
//!
//! Every field is a little-endian integer. A digest that carried a sentence would need a
//! model inside the tick, which would break reproducibility; numbers can be rendered into any
//! language by a projection instead.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use crate::systems::chronicle_system::digest_payload;

/// Identifier of the narrative system.
pub const SYSTEM_ID: SystemId = SystemId::new(6);

/// Event kind emitted once per simulated tick.
pub const EVENT_KIND_TICK_DIGEST: &str = "narrative.tick_digest";

/// Static description of the narrative system.
///
/// It reads the tick's committed events (the [`StateLens::Narrative`] content handed over
/// through [`SystemContext::events`]) plus the entities a digest may be filed under
/// ([`StateLens::Physical`], [`StateLens::Society`]), and writes [`StateLens::Narrative`]:
/// a read-modify-write of the narrative it digests.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::CommitFacts,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// Reduces each tick's events into a digest event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NarrativeSystem;

impl NarrativeSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for NarrativeSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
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

/// Picks the entity a digest event is filed under.
///
/// A digest is about the world, not about one being, so it uses the most stable entity the
/// world has: the primary planet, then the first region, location or being. An entirely
/// empty world has nothing to file a digest under and gets none.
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
    use std::collections::BTreeMap;

    use world_domain::{
        BasisPoints, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams, KindId,
        Payload, Tick,
    };

    use super::*;
    use crate::state::{Being, Location, Physical, WorldState};
    use crate::systems::chronicle_system::{
        DIGEST_PAYLOAD_LEN, EVENT_KIND_BEING_BORN as EVENT_KIND_BORN,
        EVENT_KIND_BEING_DIED as EVENT_KIND_DIED,
    };

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state() -> WorldState {
        let region = id(EntityKind::Region, 1);
        let location = id(EntityKind::Location, 1);
        let being = id(EntityKind::Being, 1);
        let mut state = WorldState::default();
        state.meta.tick = Tick::new(3);
        state.physical = Physical {
            primary_planet: None,
            regions: BTreeMap::new(),
            locations: [(
                location,
                Location {
                    id: location,
                    region,
                    name: "L".to_owned(),
                    food_stock: Grams::new(1),
                    food_capacity: Grams::new(1),
                    regen_per_tick: Grams::ZERO,
                },
            )]
            .into_iter()
            .collect(),
        };
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "B".to_owned(),
                location,
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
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
    fn emits_one_digest_per_tick() {
        let state = state();
        let mut changes = ChangeSet::new();
        NarrativeSystem::new()
            .run(&context(&state, &[]), &mut changes)
            .expect("narrative run");
        assert_eq!(changes.len(), 1);
        let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
            panic!("expected an appended event");
        };
        assert_eq!(draft.kind.to_string(), EVENT_KIND_TICK_DIGEST);
        assert_eq!(draft.payload.len(), DIGEST_PAYLOAD_LEN);
    }

    #[test]
    fn the_digest_counts_the_beings_of_the_world() {
        let state = state();
        let subject = digest_subject(&state).expect("subject");
        let events: Vec<_> = (0..2_u32)
            .map(|sequence| {
                EventEnvelope::new(
                    EventId::new(format!("evt_{sequence}")).expect("test event id"),
                    state.meta.world_id,
                    Tick::new(3),
                    EventSequence::new(sequence),
                    KindId::new("test.event").expect("test kind"),
                    EventActor::System(SYSTEM_ID),
                    subject,
                    Payload::new(Vec::new()),
                    None,
                )
            })
            .collect();
        let mut changes = ChangeSet::new();
        NarrativeSystem::new()
            .run(&context(&state, &events), &mut changes)
            .expect("narrative run");
        let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
            panic!("expected an appended event");
        };
        // The layout is the chronicle's: tick(8) alive(4) births(4) deaths(4) accepted(4).
        let tick = u64::from_le_bytes(
            draft.payload.as_bytes()[0..8]
                .try_into()
                .expect("eight bytes"),
        );
        let alive = u32::from_le_bytes(
            draft.payload.as_bytes()[8..12]
                .try_into()
                .expect("four bytes"),
        );
        assert_eq!(tick, 3);
        assert_eq!(alive, 1, "the one being of the fixture is alive");
        assert_eq!(EventSequence::FIRST.get(), 0);
    }

    #[test]
    fn a_birth_and_a_death_reach_the_digest() {
        let state = state();
        let subject = digest_subject(&state).expect("subject");
        let events: Vec<_> = [EVENT_KIND_BORN, EVENT_KIND_DIED]
            .into_iter()
            .enumerate()
            .map(|(sequence, kind)| {
                EventEnvelope::new(
                    EventId::new(format!("evt_{sequence}")).expect("test event id"),
                    state.meta.world_id,
                    Tick::new(3),
                    EventSequence::new(u32::try_from(sequence).expect("sequence")),
                    KindId::new(kind).expect("test kind"),
                    EventActor::System(SYSTEM_ID),
                    subject,
                    Payload::new(Vec::new()),
                    None,
                )
            })
            .collect();
        let mut changes = ChangeSet::new();
        NarrativeSystem::new()
            .run(&context(&state, &events), &mut changes)
            .expect("narrative run");
        let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
            panic!("expected an appended event");
        };
        let word = |range: std::ops::Range<usize>| -> u32 {
            u32::from_le_bytes(
                draft.payload.as_bytes()[range]
                    .try_into()
                    .expect("four bytes"),
            )
        };
        assert_eq!(word(12..16), 1, "one birth this tick");
        assert_eq!(word(16..20), 1, "one death this tick");
    }
}
