//! Events are the world's committed facts: they only ever grow, and they never repeat.

mod common;

use world_domain::{EntityId, EntityKind, EventActor, KindId, Stage, SystemId};
use world_sim::WorldState;
use world_sim::advance_once;
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::{ChangeSet, EventDraft, Mutation};

#[test]
fn events_are_monotonic() {
    let mut state = common::sample_state(41);
    let registry = common::registry();
    for _ in 0..60 {
        advance_once(&mut state, &registry).expect("tick");
    }

    let events = &state.narrative.events;
    assert!(
        events.len() >= 60,
        "one digest per tick alone should be at least 60 events, found {}",
        events.len()
    );

    let mut seen = std::collections::BTreeSet::new();
    for (index, event) in events.iter().enumerate() {
        assert_eq!(
            event.sequence().get(),
            index as u32,
            "event sequence must be dense and ascending"
        );
        assert!(
            seen.insert(event.sequence().get()),
            "duplicate sequence {}",
            event.sequence().get()
        );
    }

    // Ticks never move backwards inside the log.
    let ticks: Vec<u64> = events.iter().map(|event| event.tick().get()).collect();
    let mut sorted = ticks.clone();
    sorted.sort_unstable();
    assert_eq!(ticks, sorted, "event ticks must be non-decreasing");
    assert_eq!(
        ticks.last().copied(),
        Some(world_domain::Tick::new(59).get()),
        "the last event belongs to the last completed tick"
    );

    // The next sequence to hand out is one past the last committed event.
    assert_eq!(
        state.narrative.next_sequence.get(),
        events.len() as u32,
        "the counter must match the log"
    );

    // Appending is append-only: an event already in the log keeps its identity.
    let first = state.narrative.events[0].clone();
    let len_before = state.narrative.events.len();
    advance_once(&mut state, &registry).expect("tick");
    assert_eq!(state.narrative.events[0], first);
    assert!(state.narrative.events.len() > len_before);
}

#[test]
fn every_event_belongs_to_the_tick_it_was_committed_in() {
    let mut state = common::sample_state(42);
    let registry = common::registry();

    for _ in 0..30 {
        let expected = state.meta.tick;
        let before = state.narrative.events.len();
        advance_once(&mut state, &registry).expect("tick");
        for event in &state.narrative.events[before..] {
            assert_eq!(
                event.tick(),
                expected,
                "an event was filed under the wrong tick"
            );
            assert_eq!(event.world_id(), state.meta.world_id);
        }
    }
}

#[test]
fn events_are_replayable_from_the_state_alone() {
    // Nothing in an event may depend on the wall clock or an external id generator: the same
    // two worlds produce byte-identical event logs.
    let mut left = common::sample_state(43);
    let mut right = common::sample_state(43);
    let registry = common::registry();
    common::run_ticks(&mut left, &registry, 25);
    common::run_ticks(&mut right, &registry, 25);
    assert_eq!(left.narrative.events, right.narrative.events);
    assert_eq!(left.narrative.next_sequence, right.narrative.next_sequence);
}

/// Appends one event about `subject` through the applier, the only public path.
fn append_about(state: &mut WorldState, subject: EntityId) {
    let mut changes = ChangeSet::new();
    changes.push(Mutation::AppendEvent {
        draft: EventDraft::new(
            KindId::new("test.place").expect("kind id"),
            EventActor::System(SystemId::new(2)),
            subject,
        ),
    });
    let context = ApplyContext::new(state.meta.tick, SystemId::new(2), Stage::ResolveDomains);
    apply(state, &changes, &context).expect("the event lands");
}

fn last_place(state: &WorldState) -> Option<EntityId> {
    state
        .narrative
        .events
        .last()
        .expect("an event was just appended")
        .place()
}

#[test]
fn an_event_about_a_location_carries_that_location() {
    let mut state = common::sample_state(44);
    let place = common::locations()[0];

    append_about(&mut state, place);

    assert_eq!(last_place(&state), Some(place));
}

#[test]
fn an_event_about_a_being_carries_where_that_being_is() {
    let mut state = common::sample_state(45);
    let being = common::beings()[0];
    let where_they_are = state.society.beings[&being].location;

    append_about(&mut state, being);

    assert_eq!(last_place(&state), Some(where_they_are));
}

#[test]
fn an_event_about_a_region_carries_the_region() {
    let mut state = common::sample_state(46);
    let region = common::region_north();

    append_about(&mut state, region);

    assert_eq!(last_place(&state), Some(region));
}

#[test]
fn an_event_about_something_without_a_position_is_placeless() {
    // A species-level fact (a trophic shift, say) belongs to the whole ecology, not to one
    // site; picking a location would be a fabrication. \`place_of\` answers None and the
    // envelope says so.
    //
    // The subject still has to exist: the applier refuses an unknown subject before it ever
    // reaches the envelope, so "unknown location" is not a case the reader has to handle.
    let mut state = common::sample_state(47);
    let species = common::entity(EntityKind::CreatureSpecies, 1);

    append_about(&mut state, species);

    assert_eq!(last_place(&state), None);
}

#[test]
fn the_place_is_frozen_at_write_time() {
    // The whole reason place lives in the envelope: after someone moves, the old event must
    // still say where it happened, not where they are now.
    let mut state = common::sample_state(49);
    let being = common::beings()[0];
    let from = state.society.beings[&being].location;
    let to = common::locations()
        .into_iter()
        .find(|candidate| *candidate != from)
        .expect("the fixture has more than one location");

    append_about(&mut state, being);
    let filed = state.narrative.events.len() - 1;

    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingLocation {
        id: being,
        location: to,
    });
    let context = ApplyContext::new(state.meta.tick, SystemId::new(2), Stage::ResolveDomains);
    apply(&mut state, &changes, &context).expect("the move lands");

    assert_eq!(state.society.beings[&being].location, to);
    assert_eq!(
        state.narrative.events[filed].place(),
        Some(from),
        "the old event must not follow the being"
    );

    append_about(&mut state, being);
    assert_eq!(last_place(&state), Some(to));
}
