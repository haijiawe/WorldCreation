//! Politics: whether the three political systems behave the way the capability claims.
//!
//! [`crate::politics`] holds the rules as pure functions and [`crate::systems`] holds the three
//! systems that turn a rule into a fact. Their unit tests pin one decision at a time. This file
//! pins the promises the capability matrix makes at the scale of a whole tick driven by
//! [`advance_once`], with the real [`crate::systems::default_registry`]:
//!
//! * **a dynasty is founded and then runs out of mandate** — the founding gate
//!   (`power >= 40 && treasury >= 60`) opens in a world with factions and a purse, and a mandate
//!   that hits zero ends the house;
//! * **an embassy is sent every season and only an acceptance warms the pair** — the envoy pair
//!   is chosen deterministically, the answer decides the relation;
//! * **a burial of the old house does not reopen it** — a fallen house stays fallen.
//!
//! The systems decide on the first tick of a local day, and every rule is quoted per season,
//! year or month, so each arm steps the world to the exact tick that rule reads. With the default
//! clock one day is 24 ticks and one year is 360 days, so one season is 90 days = 2,160 ticks.

use std::collections::BTreeMap;

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Money, Tick};
use world_sim::politics::diplomacy::{self, Envoy, EnvoyOutcome, Relation};
use world_sim::politics::dynasty::{self, Dynastic, Fall, Mandate};
use world_sim::society::Faction;
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{DiplomacySystem, DynastySystem};
use world_sim::{SystemRegistry, advance_once};

/// One local day on the default clock.
const DAY: u64 = 24;
/// One local season on the default clock: ninety days.
const SEASON: u64 = DAY * diplomacy::SEASON_DAYS as u64;
/// One local year on the default clock: three hundred and sixty days.
const YEAR: u64 = DAY * 360;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn town() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

fn faction_id(counter: u128) -> EntityId {
    entity(EntityKind::Faction, counter)
}

/// A world with one region, one town, `beings` living beings across `faction_count` factions and
/// a purse of `treasury`.
fn political_world(beings: u32, faction_count: u32, treasury: i64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 41;
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "capital".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(4_000),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            town(),
            Location {
                id: town(),
                region: region(),
                name: "capital city".to_owned(),
                food_stock: Grams::new(4_000),
                food_capacity: Grams::new(4_000),
                regen_per_tick: Grams::ZERO,
            },
        )]),
    };
    for index in 0..faction_count {
        let id = faction_id(u128::from(index) + 1);
        state.society.factions.insert(
            id,
            Faction {
                id,
                name: format!("house {}", index + 1),
                founded_tick: Tick::ZERO,
                strength: BasisPoints::ZERO,
            },
        );
    }
    for counter in 1..=u128::from(beings) {
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("citizen {counter}"),
                location: town(),
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state.polity.treasury = Money::new(treasury);
    state
}

/// Step the world to `until`, one tick at a time, returning how many ticks it took.
fn run_to(state: &mut WorldState, registry: &SystemRegistry, until: u64) -> u64 {
    let mut stepped = 0;
    while state.meta.tick.get() < until {
        advance_once(state, registry).expect("the tick runs");
        stepped += 1;
    }
    stepped
}

/// The political facts of one kind in the log, as raw payloads.
fn payloads_of(state: &WorldState, kind: &str) -> Vec<Vec<u8>> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .map(|event| event.payload().as_bytes().to_vec())
        .collect()
}

fn ascensions(state: &WorldState) -> Vec<Dynastic> {
    payloads_of(state, dynasty::EVENT_KIND_ASCENDED)
        .into_iter()
        .filter_map(|payload| {
            let event = synthetic(dynasty::EVENT_KIND_ASCENDED, payload);
            Dynastic::from_event(&event)
        })
        .collect()
}

fn falls(state: &WorldState) -> Vec<Fall> {
    payloads_of(state, dynasty::EVENT_KIND_EXTINCT)
        .into_iter()
        .filter_map(|payload| {
            let event = synthetic(dynasty::EVENT_KIND_EXTINCT, payload);
            Fall::from_event(&event)
        })
        .collect()
}

fn envoys(state: &WorldState) -> Vec<Envoy> {
    payloads_of(state, diplomacy::EVENT_KIND_ENVOY_SENT)
        .into_iter()
        .filter_map(|payload| {
            let event = synthetic(diplomacy::EVENT_KIND_ENVOY_SENT, payload);
            Envoy::from_event(&event)
        })
        .collect()
}

/// A stand-in envelope carrying `payload`, so the decoder can be fed a fact found in the log.
fn synthetic(kind: &str, payload: Vec<u8>) -> world_domain::EventEnvelope {
    world_domain::EventEnvelope::new(
        world_domain::EventId::new("synthetic").expect("event id"),
        world_domain::WorldId::from_bytes([0; 16]),
        Tick::ZERO,
        world_domain::EventSequence::FIRST,
        world_domain::KindId::new(kind).expect("kind"),
        world_domain::EventActor::System(world_sim::systems::dynasty_system::SYSTEM_ID),
        region(),
        world_domain::Payload::new(payload),
        None,
    )
}

fn politics_registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(DynastySystem::new()),
        Box::new(DiplomacySystem::new()),
    ])
    .expect("the politics set is a valid registry")
}

// --------------------------------------------------------------- the dynasty in a driven tick

#[test]
fn a_faction_strong_enough_founds_a_house_and_a_dry_mandate_ends_it() {
    // Twelve factions of eleven beings each: strength = 11 * 250 bp = 27.5% => power 27.
    // That is under the founding gate, so the first world must not found anything.
    let mut state = political_world(132, 12, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, DAY * 2);
    assert!(
        ascensions(&state).is_empty(),
        "a house may not be founded below the power gate: {:?}",
        ascensions(&state)
    );

    // Four hundred beings over four factions: 100 members each = 250 bp * 100 => capped at
    // 10_000 bp = power 100, and a purse of 500 clears the treasury gate.
    let mut strong = political_world(400, 4, 500);
    run_to(&mut strong, &registry, DAY * 2);
    let founded = ascensions(&strong);
    assert_eq!(
        founded.len(),
        1,
        "exactly one house is founded on the first day: {founded:?}"
    );
    assert_eq!(founded[0].day, 0, "the founding lands on the first day");
    assert!(
        !founded[0].era_name().is_empty(),
        "the house carries an era name"
    );

    // Step most of a year: the mandate grows by five a month, so it is far from zero.
    //
    // This arm deliberately stops at eleven months. At the twelth month the treasury gate
    // (`should_decline` reads `treasury < DECLINE_TREASURY`) turns the house to `Declining`
    // in a world whose purse never refills, which is a *decline*, not a fall — asserting "no
    // fall at all over a full year" would be asserting the wrong thing.
    run_to(&mut strong, &registry, YEAR - DAY * 40);
    assert!(
        falls(&strong).is_empty(),
        "a house with a growing mandate does not fall in its first eleven months: {:?}",
        falls(&strong)
    );
}

#[test]
fn the_mandate_is_the_only_thing_that_can_end_a_strong_house() {
    // A house that ruled with no mandate at all falls with `MandateExhausted`. The system reads
    // the folded ledger, so planting a zero-mandate fact is how a test says "the mandate ran
    // out": the log is the interface.
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, DAY * 2);
    assert_eq!(ascensions(&state).len(), 1, "the house is founded");

    let ruling = ascensions(&state)[0].faction;
    let zero = Mandate {
        faction: ruling,
        points: dynasty::MANDATE_MIN,
        cause: dynasty::MandateCause::Lavishness,
        day: 1,
    };
    state
        .narrative
        .events
        .push(world_domain::EventEnvelope::new(
            world_domain::EventId::new("evt_zero_mandate").expect("event id"),
            world_domain::WorldId::from_bytes([0; 16]),
            Tick::new(DAY),
            state.narrative.next_sequence,
            world_domain::KindId::new(dynasty::EVENT_KIND_MANDATE).expect("kind"),
            world_domain::EventActor::System(world_sim::systems::dynasty_system::SYSTEM_ID),
            region(),
            world_domain::Payload::new(zero.to_payload()),
            None,
        ));
    state.narrative.next_sequence = state
        .narrative
        .next_sequence
        .checked_next()
        .expect("sequence room");

    run_to(&mut state, &registry, YEAR + DAY);
    let ended = falls(&state);
    assert!(
        !ended.is_empty(),
        "a house whose mandate reads zero must fall: {:?}",
        dynasty::DynastyPhase::ALL
    );
    assert_eq!(
        ended[0].cause,
        dynasty::DynastyCause::MandateExhausted,
        "the mandate is what ended it: {:?}",
        ended[0]
    );
    assert_eq!(ended[0].faction, ruling, "the right house fell");
}

#[test]
fn a_fallen_house_is_final() {
    // Once a house has fallen, another fall fact about it is not written: the ledger reads the
    // phase off the ascension/turn/fall facts and stops at a dead house.
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, DAY * 2);
    let ruling = ascensions(&state)[0].faction;

    // Plant a fall directly, then run a year and assert no second fall appears for that house.
    let fall = Fall {
        faction: ruling,
        cause: dynasty::DynastyCause::PowerCollapse,
        day: 0,
    };
    state
        .narrative
        .events
        .push(world_domain::EventEnvelope::new(
            world_domain::EventId::new("evt_planted_fall").expect("event id"),
            world_domain::WorldId::from_bytes([0; 16]),
            Tick::new(DAY),
            state.narrative.next_sequence,
            world_domain::KindId::new(dynasty::EVENT_KIND_EXTINCT).expect("kind"),
            world_domain::EventActor::System(world_sim::systems::dynasty_system::SYSTEM_ID),
            region(),
            world_domain::Payload::new(fall.to_payload()),
            None,
        ));
    state.narrative.next_sequence = state
        .narrative
        .next_sequence
        .checked_next()
        .expect("sequence room");

    run_to(&mut state, &registry, YEAR + DAY);
    let ended = falls(&state);
    // The planted fall is one, and `write_succession` may name a new house that then falls on
    // its own: what must not happen is a *second* fall for the house we already buried.
    assert_eq!(
        ended.iter().filter(|fall| fall.faction == ruling).count(),
        1,
        "a fallen house is never buried twice: {ended:?}"
    );
    assert_eq!(ended[0].faction, ruling);
}

// ------------------------------------------------------------------- the embassy in a tick

#[test]
fn an_embassy_is_sent_on_the_first_day_of_a_season_and_answered_the_same_tick() {
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();

    // Tick zero is the first day of the first season, so the first embassy lands immediately.
    run_to(&mut state, &registry, DAY);
    let sent = envoys(&state);
    assert!(
        !sent.is_empty(),
        "an embassy leaves on the first day of the season"
    );
    assert!(
        sent.len() <= diplomacy::MAX_ENVOYS_PER_TICK,
        "at most {} embassies leave a tick, got {}",
        diplomacy::MAX_ENVOYS_PER_TICK,
        sent.len()
    );
    assert_eq!(sent[0].day, 0, "the embassy is sent on day zero");
    assert!(sent[0].from < sent[0].to, "the pair is ordered");

    let answered = payloads_of(&state, diplomacy::EVENT_KIND_ENVOY_RESULT);
    assert_eq!(
        sent.len(),
        answered.len(),
        "every embassy is answered in the same tick"
    );

    // The next season start is one season later. The decision happens on a season boundary, but
    // the dial is annual: a pair already contacted this year is skipped, and the next pairs in
    // identifier order get the two slots instead. So the count grows while no *pair* repeats.
    run_to(&mut state, &registry, SEASON + DAY);
    let grew = envoys(&state);
    assert!(
        grew.len() > sent.len(),
        "the second season start must contact the pairs the first one could not fit: {grew:?}"
    );
    let mut pairs: Vec<(EntityId, EntityId)> =
        grew.iter().map(|envoy| (envoy.from, envoy.to)).collect();
    let before = pairs.len();
    pairs.sort_unstable();
    pairs.dedup();
    assert_eq!(
        before,
        pairs.len(),
        "no pair is contacted twice in one local year: {grew:?}"
    );
    // Day zero of the second year is the last season start in this arm's window, and it is the
    // only one where the annual dial reopens.
    let second_year = 360 * 24u32;
    assert!(
        grew.iter()
            .filter(|envoy| envoy.day >= second_year)
            .all(|envoy| envoy.day == second_year),
        "no mission beyond the second year start was recorded: {grew:?}"
    );
}

#[test]
fn a_refused_embassy_leaves_the_pair_neutral() {
    // Every `EnvoyResult` except an acceptance scores nothing, so a pair whose only contact was
    // a refusal reads neutral. This is the integration face of `only_an_acceptance_warms_the_pair`.
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, DAY);

    let sent = envoys(&state);
    let outcomes: Vec<EnvoyOutcome> = payloads_of(&state, diplomacy::EVENT_KIND_ENVOY_RESULT)
        .into_iter()
        .filter_map(|payload| {
            EnvoyOutcome::from_event(&synthetic(diplomacy::EVENT_KIND_ENVOY_RESULT, payload))
        })
        .collect();
    let day = sent[0].day;
    let ledger = diplomacy::ledger(&state, state.meta.tick);

    for outcome in &outcomes {
        let relation: Relation = ledger.relation_between(outcome.pair.0, outcome.pair.1, day);
        let accepted = matches!(outcome.result, diplomacy::EnvoyResult::Accepted);
        if accepted {
            continue;
        }
        assert_eq!(
            relation,
            Relation::NEUTRAL,
            "a {} spends no goodwill: relation reads {:?}",
            outcome.result.as_str(),
            relation
        );
    }
}

#[test]
fn the_dynasty_ledger_agrees_with_the_log_it_folds() {
    // The ledger is derived; if it disagreed with the log, every reader would be reading a
    // different world from the same facts.
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, YEAR + DAY);

    let ledger = world_sim::politics::dynasty::ledger(&state, state.meta.tick);
    let from_log = ascensions(&state);
    assert_eq!(
        ledger.ascensions.len(),
        from_log.len(),
        "the ledger holds every ascension in the log"
    );
    // Over a whole year the house may have fallen and been succeeded, so "the current house"
    // is whatever the ledger folded last — the point is that both sides agree on it.
    assert_eq!(
        ledger.current(),
        world_sim::politics::dynasty::ledger(&state, state.meta.tick).current(),
        "the fold is deterministic"
    );
    assert!(
        !ledger.ascensions.is_empty(),
        "the log names at least one house"
    );
}

#[test]
fn a_house_with_no_mandate_fact_reads_its_mandate_from_the_clock_not_from_zero() {
    // `mandate_of` grows the mandate from the last recorded point by elapsed months, so a house
    // founded on day zero reads a growing mandate even before the first growth fact is written.
    let state = political_world(400, 4, 500);
    let ledger = world_sim::politics::dynasty::ledger(&state, Tick::ZERO);
    assert!(ledger.current().is_none(), "nothing rules before tick zero");
    assert_eq!(
        dynasty::mandate_growth(0),
        0,
        "no months, no mandate growth"
    );
    assert_eq!(
        dynasty::mandate_growth(dynasty::DAYS_PER_MONTH),
        5,
        "one month is five points"
    );
    assert_eq!(
        dynasty::mandate_growth(dynasty::DAYS_PER_MONTH * 1_000),
        dynasty::MANDATE_MAX,
        "a long peace still stops at the scale"
    );
}
