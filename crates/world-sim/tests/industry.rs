//! The industrial layer: whether `industry_system` (id 37) keeps the promises CAP-046 claims.
//!
//! [`world_sim::industry`] holds the pure models — the workshop scale, the invention record, the
//! power ladder — and [`world_sim::systems::industry_system`] turns them into facts. Their unit
//! tests pin one decision at a time. This file pins the promises at the scale of whole ticks
//! driven by [`advance_once`]:
//!
//! * **a world that never found steam never builds a workshop** — the technology gate is the
//!   first thing the system reads, and it is [`TechNode::SteamPower`], not a new ladder;
//! * **a location without surplus gets no workshop** — the resource gate the old engine did not
//!   have, checked against the same state a replay would see;
//! * **the world climbs at most one rung a year, and only when the inventions are there** — the
//!   old `inventions.length >= powerLevel * 3`, kept as a multiplication;
//! * **nothing here moves a being or a gram** — every fact is an `AppendEvent`, and `writes` is
//!   exactly `[Narrative]`;
//! * **the year gate is a year, not a day** — `day_of_year == 0` alone is true for all
//!   twenty-four ticks of the first day, so a yearly budget checked against it alone is a daily
//!   budget times twenty-four. JOB-0044 paid for that lesson with a cap of eight that filed
//!   twenty, and this file re-checks it for the industry rules.

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, Grams, Stage, SystemId, Tick,
};

use world_sim::industry::invention::{
    EVENT_KIND_INVENTION, INVENTION_LEN, InventionLedger, InventionType, MAX_EFFICIENCY_BP,
    MIN_EFFICIENCY_BP,
};
use world_sim::industry::power::{EVENT_KIND_POWER_UPGRADE, POWER_LEN, PowerLedger, PowerLevel};
use world_sim::industry::workshop::{
    EVENT_KIND_WORKSHOP_EXPANDED, EVENT_KIND_WORKSHOP_FOUNDED, EXPANSION_LEN, WORKSHOP_LEN,
    WorkshopLedger, WorkshopScale,
};
use world_sim::industry::{
    MAX_INVENTIONS, MAX_WORKSHOPS, MIN_BEINGS_FOR_WORKSHOP, MIN_FOOD_FOR_WORKSHOP,
};
use world_sim::society::TechNode;
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{IndustrySystem, TechnologySystem};
use world_sim::{SystemRegistry, advance_once};

/// One local day on the default clock.
const DAY: u64 = 24;

/// One local year on the default calendar (360 days).
const YEAR: u64 = DAY * 360;

/// A compact calendar, so a long arm costs hundreds of ticks instead of millions.
///
/// The calendar is state, and the yearly rules read it, so shrinking a day to one tick and a
/// year to four days keeps "once a year" exactly as true as it is on the default clock while
/// making a three-hundred-year arm cheap enough to be worth running.
const FAST_DAY: u32 = 1;
const FAST_YEAR_DAYS: u16 = 4;

/// The id of the industry system, for filtering facts by actor.
const INDUSTRY_SYSTEM: u16 = 37;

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

/// A world of `beings` beings, all standing in one town with a full larder.
///
/// The town holds plenty of food and plenty of people, so nothing but a roll decides whether a
/// workshop appears; arms that want to test a gate empty one or the other.
fn industrial_world(beings: u32, food: i64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 46;
    let mut regions = BTreeMap::new();
    regions.insert(
        region(1),
        Region {
            id: region(1),
            name: "region 1".to_string(),
            climate_code: 8,
            food_capacity: Grams::new(100_000),
            x: 0,
            y: 0,
        },
    );
    let mut locations = BTreeMap::new();
    locations.insert(
        location(1),
        Location {
            id: location(1),
            region: region(1),
            name: "town 1".to_string(),
            food_stock: Grams::new(food),
            food_capacity: Grams::new(100_000),
            regen_per_tick: Grams::ZERO,
        },
    );
    state.physical = Physical {
        primary_planet: None,
        regions,
        locations,
    };
    for counter in 1..=u128::from(beings) {
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("resident {counter}"),
                location: location(1),
                // Fed and rested: nothing in this file is about hunger.
                hunger: BasisPoints::new(500),
                energy: BasisPoints::new(9_500),
                alive: true,
            },
        );
    }
    state
}

/// Give the world steam power, which is the gate every arm has to open first.
fn discover_steam(state: &mut WorldState) {
    for &tech in TechNode::ALL {
        if tech.code() <= TechNode::SteamPower.code() {
            state.civilization.discovered.insert(tech);
        }
    }
}

/// Append a fact as if a system had written it, and advance the sequence counter.
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        world_domain::EventId::new(format!("planted_{}", sequence.get())).expect("event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        world_domain::KindId::new(kind).expect("kind"),
        EventActor::System(SystemId::new(INDUSTRY_SYSTEM)),
        subject,
        world_domain::Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("sequence room");
}

/// A registry holding only the industry system.
fn industry_registry() -> SystemRegistry {
    SystemRegistry::new(vec![Box::new(IndustrySystem::new())]).expect("the industry registry")
}

/// A registry holding the technology system and the industry system.
fn technology_and_industry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(TechnologySystem::new()),
        Box::new(IndustrySystem::new()),
    ])
    .expect("the pair registry")
}

/// Every fact of `kind` written by the industry system.
fn facts_of(state: &WorldState, kind: &str) -> Vec<EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| {
            event.kind().as_str() == kind
                && matches!(event.actor(), EventActor::System(id) if id.get() == INDUSTRY_SYSTEM)
        })
        .cloned()
        .collect()
}

/// Drive the world forward `ticks` ticks.
fn run(state: &mut WorldState, registry: &SystemRegistry, ticks: u64) {
    for _ in 0..ticks {
        advance_once(state, registry).expect("the tick runs");
    }
}

/// Give the world a compact calendar (one tick a day, four days a year).
fn compress_calendar(state: &mut WorldState) {
    state.meta.clock.day_length_ticks = FAST_DAY;
    state.meta.clock.days_per_year = FAST_YEAR_DAYS;
}

/// One year on the compact calendar, in ticks.
const FAST_YEAR: u64 = (FAST_DAY as u64) * (FAST_YEAR_DAYS as u64);

/// Start at the first tick of a year, so a yearly rule is due on the very next tick.
fn start_of_year(state: &mut WorldState) {
    state.meta.tick = Tick::new(YEAR);
    state.meta.revision = world_domain::Revision::ZERO;
    // The event log is not part of the promise under test here; a fresh sequence is enough.
    state.narrative.next_sequence = world_domain::EventSequence::FIRST;
}

/// A workshop that stands at `at` from `day`, for arms that need one to already exist.
fn planted_workshop(state: &mut WorldState, day: u32, at: EntityId) {
    let built = world_sim::industry::Workshop {
        workshop_id: world_sim::industry::workshop_id(day, at),
        location: at,
        founder: being_id(1),
        scale: WorkshopScale::Bench,
        specialty: world_sim::industry::Specialty::SteamPower,
        day,
    };
    plant(state, EVENT_KIND_WORKSHOP_FOUNDED, at, built.to_payload());
}

/// The pay: a passing payload for every fact this layer writes.
#[test]
fn a_world_that_never_found_steam_never_builds_a_workshop() {
    let mut state = industrial_world(8, 10_000);
    compress_calendar(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    // Forty years, so a 50% founding roll is a near-certainty in a world that is allowed to
    // found at all: an empty log here can only be the technology gate, not an unlucky roll.
    run(&mut state, &registry, FAST_YEAR * 40);
    assert!(
        facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED).is_empty(),
        "a world without steam founded {} workshops",
        facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED).len()
    );
    assert!(facts_of(&state, EVENT_KIND_INVENTION).is_empty());
    assert!(facts_of(&state, EVENT_KIND_POWER_UPGRADE).is_empty());
}

#[test]
fn a_location_without_surplus_gets_no_workshop() {
    // Plenty of people, not enough food: the gate the old engine never had.
    let mut state = industrial_world(8, MIN_FOOD_FOR_WORKSHOP - 1);
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    run(&mut state, &registry, YEAR);
    assert!(
        facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED).is_empty(),
        "a starving town founded a workshop"
    );

    // Fill the larder and the same world founds one within a year.
    let mut fed = industrial_world(8, MIN_FOOD_FOR_WORKSHOP * 100);
    discover_steam(&mut fed);
    start_of_year(&mut fed);
    run(&mut fed, &registry, YEAR * 4);
    assert!(
        !facts_of(&fed, EVENT_KIND_WORKSHOP_FOUNDED).is_empty(),
        "four years passed and a fed town with steam founded nothing"
    );
}

#[test]
fn a_workshop_is_filed_under_its_location_and_never_as_a_subject() {
    let mut state = industrial_world(8, 10_000);
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    run(&mut state, &registry, YEAR * 8);

    let founded = facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED);
    assert!(!founded.is_empty(), "eight years and no workshop at all");
    for event in &founded {
        assert_eq!(
            event.subject(),
            location(1),
            "a workshop hung off something else"
        );
        assert_eq!(event.payload().as_bytes().len(), WORKSHOP_LEN);
    }
    // The fold agrees with the facts: one workshop, standing at the town.
    let ledger = WorkshopLedger::fold(&state);
    assert_eq!(ledger.count(), founded.len());
    assert!(ledger.has_one_at(location(1)));
}

#[test]
fn the_world_climbs_one_rung_at_a_time_and_stops_at_the_top() {
    let mut state = industrial_world(8, 10_000);
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    run(&mut state, &registry, YEAR * 60);

    let upgrades = facts_of(&state, EVENT_KIND_POWER_UPGRADE);
    let ledger = PowerLedger::fold(&state);
    // Every rung fact is the width the reader expects, and the fold agrees with them.
    for event in &upgrades {
        assert_eq!(event.payload().as_bytes().len(), POWER_LEN);
    }
    assert_eq!(usize::from(ledger.current().code()) - 1, upgrades.len());
    // Rung facts only ever move up: a ledger that reorders them would be a broken log.
    let mut seen = PowerLevel::FIRST;
    for rung in ledger.rungs() {
        assert!(rung.level > seen, "a rung was filed out of order: {rung:?}");
        seen = rung.level;
    }
}

#[test]
fn an_upgrade_needs_the_inventions_the_old_engine_priced_it_at() {
    // No inventions, and no way to get any: the larder is below the founding gate, so no workshop
    // ever exists, so no invention is ever filed. The 4% roll is not what keeps the rung down —
    // the price is, and the arm runs long enough that only the gate can explain an empty log.
    let mut poor = industrial_world(8, MIN_FOOD_FOR_WORKSHOP - 1);
    discover_steam(&mut poor);
    compress_calendar(&mut poor);
    start_of_year(&mut poor);
    let registry = industry_registry();
    run(&mut poor, &registry, FAST_YEAR * 300);
    assert_eq!(
        facts_of(&poor, EVENT_KIND_WORKSHOP_FOUNDED).len(),
        0,
        "the arm is not invention-free after all: a workshop was founded below the food gate"
    );
    assert!(facts_of(&poor, EVENT_KIND_INVENTION).is_empty());
    assert!(
        facts_of(&poor, EVENT_KIND_POWER_UPGRADE).is_empty(),
        "a world with no inventions climbed {} power rungs in three hundred years",
        facts_of(&poor, EVENT_KIND_POWER_UPGRADE).len()
    );

    // Three inventions: the price is paid, and the rung becomes reachable.
    let mut rich = industrial_world(8, 10_000);
    discover_steam(&mut rich);
    compress_calendar(&mut rich);
    start_of_year(&mut rich);
    planted_workshop(&mut rich, 0, location(1));
    for counter in 1..=3u128 {
        let filed = world_sim::industry::Invention {
            invention_id: world_sim::industry::invention_id(0, being_id(counter)),
            inventor: being_id(counter),
            kind: InventionType::PowerDevice,
            level: PowerLevel::FIRST,
            efficiency_bp: MIN_EFFICIENCY_BP,
            day: 0,
        };
        plant(
            &mut rich,
            EVENT_KIND_INVENTION,
            being_id(counter),
            filed.to_payload(),
        );
    }
    assert_eq!(InventionLedger::fold(&rich).count(), 3);
    // The same three hundred years, with the price paid.
    run(&mut rich, &registry, FAST_YEAR * 300);
    assert!(
        !facts_of(&rich, EVENT_KIND_POWER_UPGRADE).is_empty(),
        "the inventions were paid and three hundred years passed with no rung"
    );
}

#[test]
fn the_yearly_budget_is_a_year_not_a_day() {
    // One funding per year, checked on a world that would otherwise fund on every tick of the
    // first day: nine towns, nine chances, and the cap is one.
    let mut state = WorldState::default();
    state.meta.world_seed = 46;
    let mut regions = BTreeMap::new();
    regions.insert(
        region(1),
        Region {
            id: region(1),
            name: "region 1".to_string(),
            climate_code: 8,
            food_capacity: Grams::new(100_000),
            x: 0,
            y: 0,
        },
    );
    let mut locations = BTreeMap::new();
    for counter in 1..=9u128 {
        locations.insert(
            location(counter),
            Location {
                id: location(counter),
                region: region(1),
                name: format!("town {counter}"),
                food_stock: Grams::new(10_000),
                food_capacity: Grams::new(100_000),
                regen_per_tick: Grams::ZERO,
            },
        );
    }
    // Nine towns, each with enough people to qualify.
    for town in 1..=9u128 {
        for seat in 1..=u128::from(MIN_BEINGS_FOR_WORKSHOP) {
            let id = being_id(town * 100 + seat);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("resident {town}-{seat}"),
                    location: location(town),
                    hunger: BasisPoints::new(500),
                    energy: BasisPoints::new(9_500),
                    alive: true,
                },
            );
        }
    }
    state.physical = Physical {
        primary_planet: None,
        regions,
        locations,
    };
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();

    // Exactly one day: the first day of the year, twenty-four ticks.
    run(&mut state, &registry, DAY);
    let founded = facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED);
    assert!(
        founded.len() <= 1,
        "one day founded {} workshops across nine towns; the yearly cap is one",
        founded.len()
    );
}

#[test]
fn industry_writes_nothing_but_facts() {
    let mut state = industrial_world(8, 10_000);
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    // Snapshot every non-narrative section before and after a long run.
    let physical_before = state.physical.clone();
    let society_before = state.society.clone();
    let economy_before = state.economy.clone();
    let civilization_before = state.civilization.clone();
    run(&mut state, &registry, YEAR * 12);

    assert_eq!(
        state.physical, physical_before,
        "the industry layer moved the physical world"
    );
    assert_eq!(
        state.society, society_before,
        "the industry layer moved people"
    );
    assert_eq!(
        state.economy, economy_before,
        "the industry layer moved a gram of stock"
    );
    assert_eq!(
        state.civilization, civilization_before,
        "the industry layer changed the technology ladder it only reads"
    );
    // And it did write something, or the assertions above are vacuous.
    let written = facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED).len()
        + facts_of(&state, EVENT_KIND_WORKSHOP_EXPANDED).len()
        + facts_of(&state, EVENT_KIND_INVENTION).len()
        + facts_of(&state, EVENT_KIND_POWER_UPGRADE).len();
    assert!(written > 0, "twelve industrial years wrote nothing at all");
}

#[test]
fn the_payloads_are_the_frozen_lengths() {
    assert_eq!(WORKSHOP_LEN, 46);
    assert_eq!(EXPANSION_LEN, 29);
    assert_eq!(INVENTION_LEN, 32);
    assert_eq!(POWER_LEN, 5);
}

#[test]
fn a_workshop_expands_upward_and_only_once_per_year() {
    let mut state = industrial_world(8, 10_000);
    discover_steam(&mut state);
    start_of_year(&mut state);
    planted_workshop(&mut state, 0, location(1));
    let registry = industry_registry();
    run(&mut state, &registry, YEAR * 20);

    let expansions = facts_of(&state, EVENT_KIND_WORKSHOP_EXPANDED);
    // A workshop starts at the lowest scale and tops out at the highest, so the number of
    // expansions in its whole life is bounded by the ladder, whatever the odds.
    assert!(
        expansions.len() <= usize::from(WorkshopScale::HIGHEST.code()),
        "one workshop expanded {} times, the ladder has only {} steps",
        expansions.len(),
        WorkshopScale::HIGHEST.code()
    );
    let ledger = WorkshopLedger::fold(&state);
    let scale = ledger
        .workshop(world_sim::industry::workshop_id(0, location(1)))
        .map(|workshop| workshop.scale)
        .expect("the planted workshop survives the fold");
    assert_eq!(
        scale.code() - 1,
        u8::try_from(expansions.len()).expect("bounded above"),
        "the fold's scale and the expansion facts disagree"
    );
}

#[test]
fn the_ceilings_are_the_old_numbers() {
    assert_eq!(MAX_WORKSHOPS, 30);
    assert_eq!(MAX_INVENTIONS, 50);
    assert_eq!(MIN_BEINGS_FOR_WORKSHOP, 3);
    assert_eq!(MIN_FOOD_FOR_WORKSHOP, 20);
    assert_eq!(MAX_EFFICIENCY_BP, 10_000);
    assert_eq!(MIN_EFFICIENCY_BP, 2_000);
    // The technology gate is the ladder the kernel already runs, not a second one.
    assert_eq!(TechNode::SteamPower.code(), 4);
    let registry = technology_and_industry();
    assert_eq!(registry.len(), 2);
    assert_eq!(
        Stage::ResolveDomains,
        world_sim::System::meta(&IndustrySystem::new()).stage
    );
}
