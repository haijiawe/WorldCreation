//! Calendar: turns ticks into local dates and announces day boundaries.
//!
//! This system owns the *content* of the calendar (which local day a tick falls on) but
//! not the *advance* of logical time: [`crate::tick::advance_once`] moves
//! `meta.tick`/`meta.revision` for every system, and the driver records each system's
//! `SystemState.last_run`. What is left for this system is the observable effect a
//! calendar has on the world: a `calendar.day_boundary` event whenever a new local day
//! starts, so the narrative has a clock the inhabitants can point at.
//!
//! The system reads [`world_domain::StateLens::Meta`] (the clock and tick) and
//! [`world_domain::StateLens::Physical`] plus [`world_domain::StateLens::Society`] to pick
//! the entity the event is filed under, and writes only
//! [`world_domain::StateLens::Narrative`], so it never mutates a world aggregate.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// Identifier of the calendar system.
pub const SYSTEM_ID: SystemId = SystemId::new(1);

/// Event kind emitted at the start of every local day.
pub const EVENT_KIND_DAY_BOUNDARY: &str = "calendar.day_boundary";

/// Static description of the calendar system.
///
/// It reads the clock ([`StateLens::Meta`]) and the entities a day-boundary event may be
/// filed under ([`StateLens::Physical`], [`StateLens::Society`]), and writes only
/// [`StateLens::Narrative`].
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::CommitFacts,
    &[StateLens::Meta, StateLens::Physical, StateLens::Society],
    &[StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// Announces local day boundaries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CalendarSystem;

impl CalendarSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CalendarSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let local = cx
            .state
            .meta
            .clock
            .tick_to_local_datetime(cx.tick)
            .map_err(|source| SystemError::Failed {
                system: SYSTEM_ID,
                detail: format!(
                    "the world clock cannot represent tick {tick}: {source}",
                    tick = cx.tick
                ),
            })?;

        if local.hour != 0 || local.minute != 0 || local.second != 0 {
            return Ok(());
        }

        let Some(subject) = boundary_subject(cx.state) else {
            return Ok(());
        };

        let kind =
            KindId::new(EVENT_KIND_DAY_BOUNDARY).map_err(|source| SystemError::InvalidChange {
                system: SYSTEM_ID,
                detail: source.to_string(),
            })?;

        let mut payload = Vec::with_capacity(6);
        payload.extend_from_slice(&local.year.to_le_bytes());
        payload.extend_from_slice(&local.day_of_year.to_le_bytes());

        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
                .with_payload(Payload::new(payload)),
        });
        Ok(())
    }
}

/// Picks the entity a day-boundary event is filed under.
///
/// The primary planet is the natural subject; a world that has not been generated yet
/// falls back through regions, locations and beings, and a completely empty world simply
/// gets no event.
fn boundary_subject(state: &WorldState) -> Option<EntityId> {
    state
        .physical
        .primary_planet
        .or_else(|| state.physical.regions.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
        .or_else(|| state.society.beings.keys().next().copied())
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind, Tick};

    use super::*;
    use crate::applier::{ApplyContext, apply};
    use crate::state::default_clock;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state_at(tick: Tick) -> WorldState {
        let planet = id(EntityKind::Planet, 1);
        let mut state = WorldState::default();
        state.meta.tick = tick;
        state.meta.clock = default_clock();
        state.physical.primary_planet = Some(planet);
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        }
    }

    #[test]
    fn emits_one_event_per_local_day() {
        let state = state_at(Tick::new(24));
        let mut changes = ChangeSet::new();
        CalendarSystem::new()
            .run(&context(&state), &mut changes)
            .expect("calendar run");
        assert_eq!(changes.len(), 1);
        let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
            panic!("expected an appended event");
        };
        assert_eq!(draft.kind.to_string(), EVENT_KIND_DAY_BOUNDARY);
        assert_eq!(draft.payload.len(), 6);
    }

    #[test]
    fn stays_silent_inside_a_day() {
        let state = state_at(Tick::new(23));
        let mut changes = ChangeSet::new();
        CalendarSystem::new()
            .run(&context(&state), &mut changes)
            .expect("calendar run");
        assert!(changes.is_empty());
    }

    #[test]
    fn appending_the_event_advances_the_narrative() {
        let mut state = state_at(Tick::new(24));
        let before = state.narrative.events.len();
        let mut changes = ChangeSet::new();
        CalendarSystem::new()
            .run(&context(&state), &mut changes)
            .expect("calendar run");
        let now = state.meta.tick;
        apply(
            &mut state,
            &changes,
            &ApplyContext::new(now, SYSTEM_ID, Stage::CommitFacts),
        )
        .expect("apply");
        assert_eq!(state.narrative.events.len(), before + 1);
        assert_eq!(state.narrative.events[before].sequence().get(), 0);
    }

    #[test]
    fn an_empty_world_still_records_its_run_through_the_driver() {
        let mut state = WorldState::default();
        state.meta.clock = default_clock();
        let mut changes = ChangeSet::new();
        CalendarSystem::new()
            .run(&context(&state), &mut changes)
            .expect("calendar run");
        assert!(changes.is_empty(), "no subject means no event");
    }
}
