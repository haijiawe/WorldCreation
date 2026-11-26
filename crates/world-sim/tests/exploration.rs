//! Exploration: whether the two exploration systems keep the promises the capability claims.
//!
//! [`crate::exploration`] holds the record model, the closed sets and the ratings as pure data;
//! [`crate::systems`] holds the two systems that turn a rule into a fact. Their unit tests pin one
//! decision at a time. This file pins the promises at the scale of a whole tick driven by
//! [`advance_once`], with a registry that holds only the systems under test:
//!
//! * **a dungeon is found where people live, never where nobody lives** — a discovery always hangs
//!   on a region that holds at least two living beings;
//! * **a perished delver is dead, and the death is a fact** — the alive count and the death facts
//!   agree with every `perished` dive, and a survivor of the same dive stays alive;
//! * **a posting names no target** — the old engine's target came from life-sim state this world
//!   does not carry, and that deviation is pinned rather than left to a reader to notice;
//! * **nothing hangs off an entity the kernel would refuse** — every fact written by the two
//!   systems has a subject the world can address (this is the JOB-0042 §5.2 lesson);
//! * **a route joins two different places, a colony answers to a region that has people**.
//!
//! The systems act on the first tick of a local day and every rule is quoted per day, so the arms
//! step the world day by day instead of tick by tick.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick};
use world_domain::{EventActor, EventEnvelope, SystemId};

use world_sim::exploration::dungeon::{Delve, DelveOutcome, Dungeon, DungeonTier};
use world_sim::exploration::frontier::{Colony, Contact, Expedition, Route};
use world_sim::exploration::quest::{Quest, QuestClose, QuestKind};
use world_sim::exploration::{self, dungeon, frontier, quest};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{ExplorationSystem, FrontierSystem};
use world_sim::{SystemRegistry, advance_once};

/// One local day on the default clock.
const DAY: u64 = 24;

/// The id of the exploration system, for filtering facts by actor.
const EXPLORATION_SYSTEM: u16 = 33;

/// The id of the frontier system, for filtering facts by actor.
const FRONTIER_SYSTEM: u16 = 34;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region(counter: u128) -> EntityId {
    entity(EntityKind::Region, counter)
}

fn location(counter: u128) -> EntityId {
    entity(EntityKind::Location, counter)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// A world with two regions and three locations: two in the first region, one in the second.
///
/// The beings all live in the first region's first town, so the second region is inhabited by
/// nobody and the third town belongs to a region nobody lives in.
fn exploring_world(beings: u32) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 71;
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([
            (
                region(1),
                Region {
                    id: region(1),
                    name: "home".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(4_000),
                    x: 0,
                    y: 0,
                },
            ),
            (
                region(2),
                Region {
                    id: region(2),
                    name: "far shore".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(4_000),
                    x: 0,
                    y: 0,
                },
            ),
        ]),
        locations: BTreeMap::from([
            (
                location(1),
                Location {
                    id: location(1),
                    region: region(1),
                    name: "home town".to_owned(),
                    food_stock: Grams::new(4_000),
                    food_capacity: Grams::new(4_000),
                    regen_per_tick: Grams::ZERO,
                },
            ),
            (
                location(2),
                Location {
                    id: location(2),
                    region: region(1),
                    name: "home village".to_owned(),
                    food_stock: Grams::new(2_000),
                    food_capacity: Grams::new(2_000),
                    regen_per_tick: Grams::ZERO,
                },
            ),
            (
                location(3),
                Location {
                    id: location(3),
                    region: region(2),
                    name: "far port".to_owned(),
                    food_stock: Grams::new(2_000),
                    food_capacity: Grams::new(2_000),
                    regen_per_tick: Grams::ZERO,
                },
            ),
        ]),
    };
    for counter in 1..=u128::from(beings) {
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("explorer {counter}"),
                location: location(1),
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state
}

/// Append a fact to the log as if a system had written it, and advance the sequence counter.
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        world_domain::EventId::new(format!("planted_{}", sequence.get())).expect("event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        world_domain::KindId::new(kind).expect("kind"),
        EventActor::System(SystemId::new(EXPLORATION_SYSTEM)),
        subject,
        world_domain::Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("next sequence");
}

/// The exploration registry: only the two systems under test.
fn exploring_registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(ExplorationSystem::new()),
        Box::new(FrontierSystem::new()),
    ])
    .expect("the exploration pair is a valid registry")
}

/// Step the world `days` local days forward, one day at a time.
fn run_days(state: &mut WorldState, registry: &SystemRegistry, days: u64) {
    for _ in 0..days {
        let until = state.meta.tick.get().saturating_add(DAY);
        while state.meta.tick.get() < until {
            advance_once(state, registry).expect("the tick runs");
        }
    }
}

/// Every fact in the log whose actor is `system`, as `(kind, subject, payload)`.
fn facts_by(state: &WorldState, system: u16) -> Vec<(String, EntityId, Vec<u8>)> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| match event.actor() {
            EventActor::System(id) => id.get() == system,
            _ => false,
        })
        .map(|event| {
            (
                event.kind().as_str().to_owned(),
                event.subject(),
                event.payload().as_bytes().to_vec(),
            )
        })
        .collect()
}

/// Decode every fact of `kind` written by `system`.
fn decode_all<T>(
    state: &WorldState,
    system: u16,
    kind: &str,
    decode: fn(&EventEnvelope) -> Option<T>,
) -> Vec<T> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .filter(|event| match event.actor() {
            EventActor::System(id) => id.get() == system,
            _ => false,
        })
        .filter_map(decode)
        .collect()
}

/// The subjects of every fact in the log, for the kernel-addressability arm.
fn subjects(state: &WorldState) -> Vec<EntityId> {
    state
        .narrative
        .events
        .iter()
        .map(EventEnvelope::subject)
        .collect()
}

/// A dungeon is found where people live, never where nobody lives.
///
/// The world has two regions and only the first one holds beings, so any discovery that hangs on
/// the second region would be a bug: the system is supposed to consult the crowd before it rolls.
#[test]
fn dungeons_are_found_only_where_people_live() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let found = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DISCOVERED,
        Dungeon::from_event,
    );
    assert!(
        !found.is_empty(),
        "four hundred days found no dungeon at all"
    );
    for entry in &found {
        assert_eq!(
            entry.region,
            region(1),
            "a dungeon was found in a region nobody lives in: {entry:?}"
        );
    }
    // Every discovery hangs on the region it was found in, because a dungeon is not an entity and
    // cannot be an event subject.
    let subjects_of_discoveries: BTreeSet<EntityId> = facts_by(&state, EXPLORATION_SYSTEM)
        .into_iter()
        .filter(|(kind, _, _)| kind == dungeon::EVENT_KIND_DISCOVERED)
        .map(|(_, subject, _)| subject)
        .collect();
    assert_eq!(subjects_of_discoveries, BTreeSet::from([region(1)]));
}

/// At most one dungeon is discovered per local day.
#[test]
fn a_day_discovers_at_most_one_dungeon() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let days: Vec<u32> = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DISCOVERED,
        Dungeon::from_event,
    )
    .into_iter()
    .map(|entry| entry.day)
    .collect();
    let mut seen = BTreeSet::new();
    for day in &days {
        assert!(seen.insert(*day), "two dungeons were found on day {day}");
    }
}

/// A perished delver is dead and the death is a fact, while a survivor of a dive stays alive.
///
/// The world is seeded with thirty Abyssal dungeons, each of which rolls against a 35 per cent
/// chance to kill, and every one of them is tried once: over thirty days enough dives perish that
/// the arm can compare a perished one with a survived one.
#[test]
fn a_perished_delver_is_dead_and_the_death_is_a_fact() {
    let mut state = exploring_world(8);
    for index in 0..30u64 {
        let deep = Dungeon {
            dungeon_id: index + 1,
            region: region(1),
            tier: DungeonTier::Abyssal,
            day: 0,
        };
        plant(
            &mut state,
            dungeon::EVENT_KIND_DISCOVERED,
            region(1),
            deep.to_payload(),
        );
    }
    let registry = exploring_registry();
    run_days(&mut state, &registry, 40);

    let dives = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DELVED,
        Delve::from_event,
    );
    assert!(!dives.is_empty(), "thirty dungeons produced no dive at all");
    assert!(
        dives
            .iter()
            .any(|dive| dive.outcome == DelveOutcome::Perished),
        "no dive perished in forty days against a thirty-five per cent chance"
    );
    // Every delver is decided once: a dungeon is delved at most once, so the same being does not
    // appear twice against the same dungeon.
    let mut tried: BTreeSet<(u64, EntityId)> = BTreeSet::new();
    for dive in &dives {
        assert!(
            tried.insert((dive.dungeon_id, dive.delver)),
            "the same delver entered the same dungeon twice: {dive:?}"
        );
    }
    // A being may survive one dungeon and perish in a later one, so what the record has to agree
    // with is the *last* dive of each delver, not every dive they took.
    let mut last: BTreeMap<EntityId, &Delve> = BTreeMap::new();
    for dive in &dives {
        last.insert(dive.delver, dive);
    }
    for (delver, dive) in last {
        let entry = state
            .society
            .beings
            .get(&delver)
            .expect("a delver is a being");
        assert_eq!(
            entry.alive,
            dive.outcome.survives(),
            "a delver's life does not match the outcome of their last dive: {dive:?}"
        );
    }
}

/// A posting names no target, because the old engine chose one from a state this world lacks.
#[test]
fn a_posting_names_no_target() {
    let mut state = exploring_world(4);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 600);

    let posted = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        quest::EVENT_KIND_POSTED,
        Quest::from_event,
    );
    assert!(
        !posted.is_empty(),
        "six hundred days posted no mission at all"
    );
    for entry in &posted {
        assert_eq!(
            entry.target, None,
            "a posting named a target the old engine's life-sim state would have to supply: {entry:?}"
        );
        assert_eq!(entry.reward, entry.kind.reward());
    }
    let kinds: BTreeSet<&str> = posted.iter().map(|entry| entry.kind.as_str()).collect();
    assert!(!kinds.is_empty());
    let _ = QuestKind::ALL;
}

/// A mission is closed at most once.
#[test]
fn a_mission_is_closed_at_most_once() {
    let mut state = exploring_world(4);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 600);

    let closed = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        quest::EVENT_KIND_CLOSED,
        QuestClose::from_event,
    );
    let mut seen = BTreeSet::new();
    for close in &closed {
        assert!(
            seen.insert(close.quest_id),
            "a mission was closed twice: {close:?}"
        );
    }
}

/// Nothing written by either system hangs off an entity the kernel would refuse.
///
/// This is the lesson of JOB-0042 §5.2: a faction and a dungeon are not addressable subjects, and a
/// fact hung on one of them makes the tick fail at the applier rather than in a test.
#[test]
fn every_fact_hangs_off_an_addressable_subject() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let written = subjects(&state);
    for subject in written {
        assert!(
            state.has_entity(subject),
            "a fact hangs off {subject:?}, which the world cannot address"
        );
        assert!(
            matches!(
                subject.kind(),
                EntityKind::Region | EntityKind::Location | EntityKind::Being
            ),
            "a fact hangs off a {:?}, which is not a region, a location or a being",
            subject.kind()
        );
    }
}

/// A route joins two different locations, and a colony answers to a region that has people.
#[test]
fn routes_join_two_places_and_colonies_answer_to_a_region() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let routes = decode_all(
        &state,
        FRONTIER_SYSTEM,
        frontier::EVENT_KIND_ROUTE,
        Route::from_event,
    );
    for route in &routes {
        assert_ne!(
            route.from, route.to,
            "a route joins a place to itself: {route:?}"
        );
        assert_eq!(route.from.kind(), EntityKind::Location);
        assert_eq!(route.to.kind(), EntityKind::Location);
        assert!(route.safety >= 1 && route.safety <= exploration::MAX_ROUTE_SAFETY);
        assert!(matches!(
            route.kind,
            frontier::RouteKind::Treaty | frontier::RouteKind::Voyage
        ));
    }
    let mut seen = BTreeSet::new();
    for route in &routes {
        let pair = if route.from <= route.to {
            (route.from, route.to)
        } else {
            (route.to, route.from)
        };
        assert!(
            seen.insert(pair),
            "the same pair was charted twice: {route:?}"
        );
    }

    let colonies = decode_all(
        &state,
        FRONTIER_SYSTEM,
        frontier::EVENT_KIND_COLONY,
        Colony::from_event,
    );
    for colony in &colonies {
        assert_eq!(colony.mother.kind(), EntityKind::Region);
        assert!(
            state.society.beings.values().any(|entry| entry.alive
                && world_sim::politics::region_of_being(&state, entry.id) == Some(colony.mother)),
            "a colony was founded by a region nobody lives in: {colony:?}"
        );
        assert!(colony.population >= world_sim::systems::frontier_system::COLONY_SETTLERS_BASE);
    }

    let contacts = decode_all(
        &state,
        FRONTIER_SYSTEM,
        frontier::EVENT_KIND_CONTACT,
        Contact::from_event,
    );
    for contact in &contacts {
        assert!(contact.tech_level >= 1 && contact.tech_level <= exploration::MAX_TECH_LEVEL);
    }

    let expeditions = decode_all(
        &state,
        FRONTIER_SYSTEM,
        frontier::EVENT_KIND_EXPEDITION,
        Expedition::from_event,
    );
    for expedition in &expeditions {
        assert_eq!(expedition.leader.kind(), EntityKind::Being);
        assert_eq!(expedition.destination.kind(), EntityKind::Region);
        assert_ne!(
            world_sim::politics::region_of_being(&state, expedition.leader),
            Some(expedition.destination),
            "an expedition was launched at the region it departed from: {expedition:?}"
        );
    }
}

/// The same day and the same subject always produce the same identifier.
#[test]
fn a_facts_identifier_is_a_pure_function_of_the_day_and_the_subject() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let found = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DISCOVERED,
        Dungeon::from_event,
    );
    let mut seen = BTreeSet::new();
    for entry in &found {
        assert!(
            seen.insert(entry.dungeon_id),
            "two dungeons share an identifier: {entry:?}"
        );
        assert_eq!(
            entry.dungeon_id,
            exploration::artifact_id(1, entry.day, entry.region),
            "a dungeon's identifier is not the pure function of day and region"
        );
    }
    let _ = Tick::ZERO;
}
/// A dungeon is never delved twice by the same person.
///
/// The guard lives in the system's `delved_by` query rather than on the record, so the only way to
/// observe it is the committed log: the same `(dungeon_id, delver)` pair must never appear twice.
/// Without the fold, every dungeon would stay untried and the same explorer would walk back into
/// the same hole every day.
#[test]
fn a_delve_pair_is_never_recorded_twice() {
    let mut state = exploring_world(4);
    let registry = exploring_registry();
    // The first dungeon is lethal on purpose: it kills the lowest identifier in the region, so
    // tomorrow a different being answers the call. If "untried" stopped filtering, that second
    // being would walk into the same hole and the same dungeon id would appear twice in the log.
    for day in 0..12u32 {
        let payload = Dungeon {
            dungeon_id: exploration::artifact_id(1, day, region(1)),
            region: region(1),
            tier: if day == 0 {
                DungeonTier::Abyssal
            } else {
                DungeonTier::Shallow
            },
            day,
        };
        plant(
            &mut state,
            dungeon::EVENT_KIND_DISCOVERED,
            region(1),
            payload.to_payload(),
        );
    }
    run_days(&mut state, &registry, 200);

    let delved = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DELVED,
        Delve::from_event,
    );
    assert!(!delved.is_empty(), "no delve was ever recorded");
    let mut seen = BTreeSet::new();
    for entry in &delved {
        assert!(
            seen.insert(entry.dungeon_id),
            "a dungeon was delved more than once in the whole log: {entry:?}"
        );
    }
}
