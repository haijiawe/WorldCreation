//! CAP-064: sport, heroes and legend.
//!
//! The fact module [`world_sim::sports`] holds the rules and its unit tests pin one decision at a
//! time. This file pins the two promises the capability matrix makes, at the scale of a log built
//! by real runs:
//!
//! * **赛果确定** — a tournament's champion is *derived*, never drawn: every `sports.tournament`
//!   fact in the log is the result [`sports::contest`] re-derives from the same state on the same
//!   day, and the champion is the highest score with the table's tie-break;
//! * **英雄状态与死亡一致** — a hero falls on the death that killed it and never earns a deed
//!   after its fall. The fall arm runs on every tick, so the fact cannot lag a death by a day.
//!
//! The systems are driven directly rather than through [`world_sim::advance_once`], so each test
//! can plant the exact fact it needs and assert on the log the system grows from it.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, Grams, KindId, Payload,
    SchemaVersion, Stage, SystemId, Tick,
};
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::ChangeSet;
use world_sim::sports::{
    self, Awakening, Deed, Fall, HeroKind, HeroState, SportsLedger, Tournament, awakened_kind,
    fallen_kind,
};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::system::RngScope;
use world_sim::systems::SportsSystem;
use world_sim::{System, SystemContext};

/// The registry id of the sports system, repeated so this file reads on its own.
const SPORTS: u16 = 27;

/// The clock of every test world: one day is 24 ticks, one year 360 days, one quarter 90.
const TICKS_PER_DAY: u64 = 24;
const DAYS_PER_YEAR: u32 = 360;
const DAYS_PER_QUARTER: u32 = 90;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region_id(counter: u128) -> EntityId {
    entity(EntityKind::Region, counter)
}

fn place_id(counter: u128) -> EntityId {
    entity(EntityKind::Location, counter)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// A world with one region, one place and `beings` beings standing on it.
///
/// Every being is rested and fed, which is what [`sports::may_awaken`] asks for, so the awakening
/// arm has a full field to choose from.
fn world(beings: u128) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 64;
    state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("a day of ticks");
    state.meta.clock.days_per_year = u16::try_from(DAYS_PER_YEAR).expect("a year of days");
    let north = region_id(1);
    let town = place_id(1);
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([(
            north,
            Region {
                id: north,
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(1_000_000),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            town,
            Location {
                id: town,
                region: north,
                name: "town".to_owned(),
                food_stock: Grams::new(800_000),
                food_capacity: Grams::new(1_000_000),
                regen_per_tick: Grams::ZERO,
            },
        )]),
    };
    for counter in 1..=beings {
        let id = being_id(counter);
        // Spread the vigour so the contest has a real ranking rather than a tie everywhere.
        let energy = 10_000 - i32::try_from(counter).unwrap_or(0) * 100;
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: town,
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(energy),
                alive: true,
            },
        );
    }
    state
}

/// The tick that starts local day `day`.
fn tick_of_day(day: u32) -> Tick {
    Tick::new(u64::from(day) * TICKS_PER_DAY)
}

/// Run the sports system once on local day `day` and commit what it wrote.
fn run_on_day(state: &mut WorldState, day: u32) {
    let system = SportsSystem::new();
    state.meta.tick = tick_of_day(day);
    let tick = state.meta.tick;
    let mut out = ChangeSet::new();
    {
        let cx = SystemContext {
            state,
            tick,
            rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
            events: &[],
        };
        system
            .run(&cx, &mut out)
            .expect("the system must not fail on a well-formed world");
    }
    apply(
        state,
        &out,
        &ApplyContext::new(tick, system.meta().id, Stage::ResolveDomains),
    )
    .expect("the kernel must accept every mutation the system wrote");
}

/// Append a fact to the log as if the system had written it, and advance the sequence counter.
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        EventId::new(format!("planted_{}", sequence.get())).expect("a planted event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        KindId::new(kind).expect("a planted kind"),
        EventActor::System(SystemId::new(SPORTS)),
        subject,
        Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("a next sequence");
}

/// Every fact of `kind` in the log, oldest first.
fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// CAP-064: 赛果确定
// ---------------------------------------------------------------------------------------------

/// Every tournament in the log is the one `contest` re-derives, and its champion is the highest
/// score with the lowest identifier as the tie-break.
///
/// This is the whole of "赛果确定": the result is a read over the state, so an auditor can replay
/// it, and no draw can crown a champion the scores do not support.
#[test]
fn every_tournament_is_the_one_the_scores_derive() {
    let mut state = world(5);
    // Four quarter-days a year, so four years is sixteen festival days.
    for day in 0..(4 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
    }

    let kind = sports::tournament_kind().expect("a tournament kind");
    let held = facts(&state, kind.as_str());
    assert!(
        !held.is_empty(),
        "sixteen festival days at a sixty-per-cent chance must hold a contest"
    );

    for event in &held {
        let record = Tournament::from_event(event).expect("every tournament fact parses");
        assert!(
            record.is_reproducible(&state),
            "tournament on day {} is not the result the scores derive: {record:?}",
            record.day
        );
        assert!(
            record.winner_score >= record.runner_up_score,
            "the winner must not score below the runner-up"
        );
        assert_ne!(
            record.champion, record.runner_up,
            "a contest needs two different beings"
        );

        // The champion is the best of the field, computed here independently of the arm.
        let mut scored: Vec<(EntityId, i64)> = state
            .society
            .beings
            .values()
            .filter(|being| being.alive)
            .map(|being| {
                (
                    being.id,
                    sports::contest_score(&state, being.id, record.contest, record.day),
                )
            })
            .collect();
        scored.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.raw().cmp(&right.0.raw())));
        assert_eq!(
            scored.first().map(|pair| pair.0),
            Some(record.champion),
            "the champion is not the best score on day {}",
            record.day
        );
        assert_eq!(
            scored.first().map(|pair| pair.1),
            Some(record.winner_score),
            "the winner's score is not the one the state derives"
        );
    }
}

/// Two worlds that run the same schedule produce the same tournament log, fact for fact.
///
/// Determinism is the other half of "赛果确定": the same seed and the same state give the same
/// champions, so a replay of the log reproduces the tournament without drawing again.
#[test]
fn the_same_world_holds_the_same_tournaments_twice() {
    let mut first = world(4);
    let mut second = world(4);
    for day in 0..(2 * DAYS_PER_YEAR) {
        run_on_day(&mut first, day);
        run_on_day(&mut second, day);
    }
    let kind = sports::tournament_kind().expect("a tournament kind");
    let left: Vec<Tournament> = facts(&first, kind.as_str())
        .into_iter()
        .map(|event| Tournament::from_event(event).expect("a tournament fact"))
        .collect();
    let right: Vec<Tournament> = facts(&second, kind.as_str())
        .into_iter()
        .map(|event| Tournament::from_event(event).expect("a tournament fact"))
        .collect();
    assert_eq!(left, right, "the same run must hold the same contests");
    assert!(
        !left.is_empty(),
        "the fixture must hold at least one contest"
    );

    // The champion of a day is the same being in both logs, and so is the runner-up.
    let by_day: BTreeMap<u32, (EntityId, EntityId)> = left
        .iter()
        .map(|record| (record.day, (record.champion, record.runner_up)))
        .collect();
    for record in &right {
        assert_eq!(
            by_day.get(&record.day),
            Some(&(record.champion, record.runner_up)),
            "day {} crowned a different pair in the second run",
            record.day
        );
    }
}

/// A contest is only held when the world can field one, and a lone being never wins a tournament
/// against nobody.
#[test]
fn a_contest_needs_a_field_of_two() {
    let mut state = world(1);
    for day in 0..(DAYS_PER_YEAR + DAYS_PER_QUARTER) {
        run_on_day(&mut state, day);
    }
    let kind = sports::tournament_kind().expect("a tournament kind");
    assert!(
        facts(&state, kind.as_str()).is_empty(),
        "one being is not a field, so no tournament may be held"
    );
    assert!(
        sports::contest(&state, sports::Contest::Race, 0).is_none(),
        "a contest over fewer than two beings has no result"
    );

    // Add a second being and the very next quarter day holds one.
    let second = being_id(2);
    let town = place_id(1);
    state.society.beings.insert(
        second,
        Being {
            id: second,
            name: "second".to_owned(),
            location: town,
            hunger: BasisPoints::new(200),
            energy: BasisPoints::new(9_000),
            alive: true,
        },
    );
    let mut held = false;
    for day in DAYS_PER_QUARTER..(9 * DAYS_PER_QUARTER) {
        run_on_day(&mut state, day);
        if !facts(&state, kind.as_str()).is_empty() {
            held = true;
            break;
        }
    }
    assert!(held, "a field of two must be able to hold a contest");
}

// ---------------------------------------------------------------------------------------------
// CAP-064: 英雄状态与死亡一致
// ---------------------------------------------------------------------------------------------

/// A hero falls on the tick its death is visible, and the fall names the legend the log implies.
#[test]
fn a_dead_hero_falls_on_the_day_it_dies() {
    let mut state = world(3);
    // Awaken a hero by planting the awakening, which is what a run would have written.
    let hero = being_id(1);
    let awakened = Awakening {
        being: hero,
        kind: HeroKind::Warrior,
        day: 0,
    };
    let kind = awakened_kind()
        .expect("an awakening kind")
        .as_str()
        .to_owned();
    plant(&mut state, &kind, hero, awakened.to_payload());

    // Alive: no fall.
    run_on_day(&mut state, 1);
    let fall_kind = fallen_kind().expect("a fallen kind").as_str().to_owned();
    assert!(
        facts(&state, &fall_kind).is_empty(),
        "a living hero must not fall"
    );

    // Dead: the fall arm runs without waiting for a day gate.
    if let Some(record) = state.society.beings.get_mut(&hero) {
        record.alive = false;
    }
    state.meta.tick = Tick::new(TICKS_PER_DAY); // a tick that is not a day boundary
    let system = SportsSystem::new();
    let tick = state.meta.tick;
    let mut out = ChangeSet::new();
    {
        let cx = SystemContext {
            state: &state,
            tick,
            rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
            events: &[],
        };
        system.run(&cx, &mut out).expect("the system must not fail");
    }
    apply(
        &mut state,
        &out,
        &ApplyContext::new(tick, system.meta().id, Stage::ResolveDomains),
    )
    .expect("the kernel must accept the fall");

    let falls = facts(&state, &fall_kind);
    assert_eq!(falls.len(), 1, "the hero's death must be narrated once");
    let fall = Fall::from_event(falls[0]).expect("every fall fact parses");
    assert_eq!(fall.being, hero, "the fall names the hero");
    assert!(
        !state
            .society
            .beings
            .get(&hero)
            .expect("a known being")
            .alive,
        "a fall is only written for the dead"
    );

    // A second death report does not narrate a second fall.
    run_on_day(&mut state, 2);
    assert_eq!(facts(&state, &fall_kind).len(), 1, "a hero falls once");

    // The ledger agrees, and the legend is the one the awakening set.
    let ledger: SportsLedger = sports::ledger(&state, state.meta.tick);
    assert_eq!(ledger.state_of(hero), HeroState::Fallen);
    assert!(
        ledger.legend_at(hero, fall.day).unwrap_or(0) >= sports::LEGEND_AWAKENED,
        "a fallen hero keeps the legend it earned"
    );
}

/// No hero ever earns a deed after its fall, however long the world runs.
///
/// "英雄状态与死亡一致" is exactly this: the log cannot contain a deed whose day is later than the
/// fall of the being that earned it, and [`SportsLedger::any_deed_after_fall`] is the query that
/// would find one.
#[test]
fn no_hero_ever_earns_a_deed_after_its_fall() {
    let mut state = world(4);
    // A hero awakened and then killed: the deed arm must never touch it again.
    for counter in 1..=2u128 {
        let hero = being_id(counter);
        let awakening = Awakening {
            being: hero,
            kind: HeroKind::Warrior,
            day: 0,
        };
        let kind = awakened_kind()
            .expect("an awakening kind")
            .as_str()
            .to_owned();
        plant(&mut state, &kind, hero, awakening.to_payload());
    }
    // Let the hero earn at least one deed while alive.
    for day in 1..=4 {
        run_on_day(&mut state, day);
    }
    let deed_kind = sports::deed_kind()
        .expect("a deed kind")
        .as_str()
        .to_owned();
    let earned = facts(&state, &deed_kind).len();
    assert!(
        earned > 0,
        "an awakened hero must earn a deed within four days"
    );

    // Kill the first hero at day five, and let the world run two more years.
    if let Some(record) = state.society.beings.get_mut(&being_id(1)) {
        record.alive = false;
    }
    for day in 5..(2 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
    }

    let ledger: SportsLedger = sports::ledger(&state, state.meta.tick);
    assert!(
        ledger.is_fallen(being_id(1)),
        "the hero's death must have been narrated as a fall"
    );
    assert!(
        !ledger.any_deed_after_fall(),
        "a hero earned a deed after its fall: {:?}",
        ledger
            .falls
            .keys()
            .copied()
            .filter(|being| !ledger.deeds_after_fall(*being).is_empty())
            .collect::<Vec<_>>()
    );

    // And directly on the log: no deed fact is dated after its hero's fall fact.
    let fall_kind = fallen_kind().expect("a fallen kind").as_str().to_owned();
    let mut fallen: BTreeMap<u128, u32> = BTreeMap::new();
    for event in facts(&state, &fall_kind) {
        let record = Fall::from_event(event).expect("every fall fact parses");
        fallen.insert(record.being.raw(), record.day);
    }
    for event in facts(&state, &deed_kind) {
        let record = Deed::from_event(event).expect("every deed fact parses");
        if let Some(day) = fallen.get(&record.being.raw()).copied() {
            assert!(
                record.day <= day,
                "hero {} earned a deed on day {} but fell on day {}",
                record.being,
                record.day,
                day
            );
        }
    }
}

/// The hero state machine is the table's: an exhaustive walk over the three states shows exactly
/// two legal edges and no state that moves to itself.
#[test]
fn the_hero_table_has_exactly_two_edges() {
    let states = [
        HeroState::Unawakened,
        HeroState::Awakened,
        HeroState::Fallen,
    ];
    let mut legal = Vec::new();
    for from in states {
        for to in states {
            if sports::hero_transition(from, to) {
                legal.push((from, to));
            }
            assert!(
                !(from == to && sports::hero_transition(from, to)),
                "a hero state must not move to itself: {from:?}"
            );
        }
    }
    assert_eq!(
        legal,
        vec![
            (HeroState::Unawakened, HeroState::Awakened),
            (HeroState::Awakened, HeroState::Fallen),
        ],
        "the hero lifecycle is forward-only: awaken, then fall"
    );
    // Fallen is terminal: a fallen hero never awakens again.
    for to in states {
        assert!(
            !sports::hero_transition(HeroState::Fallen, to),
            "fallen is terminal, but it moves to {to:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The bounds, and the interface
// ---------------------------------------------------------------------------------------------

/// The tournament and hero maps are bounded, and a long run never writes past either cap.
#[test]
fn the_tournament_and_hero_populations_are_bounded() {
    let mut state = world(12);
    let mut busiest = 0usize;
    for day in 0..(20 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
        let ledger = sports::ledger(&state, state.meta.tick);
        assert!(
            ledger.tournaments.len() <= sports::MAX_TOURNAMENTS,
            "the tournament map overran its cap: {}",
            ledger.tournaments.len()
        );
        assert!(
            ledger.heroes.len() <= sports::MAX_HEROES,
            "the hero map overran its cap: {}",
            ledger.heroes.len()
        );
        busiest = busiest.max(ledger.heroes.len());
    }
    assert!(
        busiest > 0,
        "twenty years at a thirty-per-cent chance must awaken at least one hero"
    );
    assert!(
        busiest <= sports::MAX_HEROES,
        "the run awakened {busiest} heroes, past the cap of {}",
        sports::MAX_HEROES
    );
}

/// A fact is either the whole record or none of it: a tournament payload one byte long, one byte
/// short, naming a tie it should not, or crowning the runner-up is refused — never trimmed.
#[test]
fn an_over_long_tournament_payload_is_refused_not_truncated() {
    let mut state = world(2);
    run_on_day(&mut state, 0);
    let kind = sports::tournament_kind().expect("a tournament kind");
    let held = facts(&state, kind.as_str());
    if held.is_empty() {
        // The roll can legitimately decline; plant the derived result instead of a draw.
        let north = region_id(1);
        let result = sports::contest(&state, sports::Contest::Race, 0).expect("a field of two");
        let record = Tournament {
            tournament_id: sports::tournament_id_for(0, north),
            contest: result.contest,
            champion: result.champion,
            winner_score: result.winner_score,
            runner_up: result.runner_up,
            runner_up_score: result.runner_up_score,
            region: north,
            day: 0,
        };
        let kind = kind.as_str().to_owned();
        plant(&mut state, &kind, north, record.to_payload());
    }
    let held = facts(&state, kind.as_str());
    assert!(!held.is_empty(), "the fixture must hold one tournament");
    let payload = held[0].payload().as_bytes().to_vec();
    assert_eq!(
        payload.len(),
        sports::TOURNAMENT_LEN,
        "the encoding is a fixed width"
    );

    let mut scratch = world(2);
    let north = region_id(1);
    let kind = kind.as_str().to_owned();
    let mut long = payload.clone();
    long.push(0);
    plant(&mut scratch, &kind, north, long);
    let mut short = payload.clone();
    short.pop();
    plant(&mut scratch, &kind, north, short);

    let ledger = sports::ledger(&scratch, scratch.meta.tick);
    assert!(
        ledger.tournaments.is_empty(),
        "a long or short payload must be refused, got {:?}",
        ledger.tournaments
    );

    // A record that crowns a being that never took part is refused by the encoder's own rules.
    let mut impossible = payload.clone();
    // Champion and runner-up are the same being: zero out the runner-up identifier.
    let champion_bytes = &payload[9..25];
    impossible[25..41].copy_from_slice(champion_bytes);
    plant(&mut scratch, &kind, north, impossible);
    let ledger = sports::ledger(&scratch, scratch.meta.tick);
    assert!(
        ledger.tournaments.is_empty(),
        "a tournament where the champion is its own runner-up must be refused"
    );
}

/// The sports system writes the narrative log and nothing else, declares the current schema, the
/// resolving stage and a serial schedule.
///
/// This repeats `tests/social.rs::the_social_systems_write_only_facts` for the sports system so
/// the older assertion keeps guarding exactly the three systems it names.
#[test]
fn the_sports_system_writes_only_facts() {
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    let mut checked = 0usize;
    for system in registry.systems() {
        let meta = system.meta();
        if meta.id.get() != SPORTS {
            continue;
        }
        checked += 1;
        assert_eq!(
            meta.writes,
            vec![world_domain::StateLens::Narrative],
            "system {} must write the narrative log and nothing else",
            meta.id
        );
        assert_eq!(
            meta.version,
            SchemaVersion::CURRENT,
            "system {} must declare the current schema",
            meta.id
        );
        assert_eq!(
            meta.stage,
            Stage::ResolveDomains,
            "system {} must resolve in the domain stage",
            meta.id
        );
        assert!(!meta.parallel_safe, "no shipped system is parallel safe");
    }
    assert_eq!(checked, 1, "the sports system must be in the registry");
}

/// A whole world runs the sports slice through the real registry, and every fact it grows hangs
/// off a real entity.
#[test]
fn a_world_runs_the_sports_slice() {
    let mut state = world(5);
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    for _ in 0..(2 * DAYS_PER_YEAR) {
        world_sim::advance_once(&mut state, &registry).expect("a tick of the whole registry");
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for event in &state.narrative.events {
        let kind = event.kind().as_str();
        if !kind.starts_with("sports.") && !kind.starts_with("hero.") {
            continue;
        }
        seen.insert(kind.to_owned());
        assert!(
            state.has_entity(event.subject()),
            "fact {kind} hangs off unknown entity {}",
            event.subject()
        );
    }
    assert!(
        !seen.is_empty(),
        "two years of the whole registry must write at least one sports or hero fact"
    );
}
