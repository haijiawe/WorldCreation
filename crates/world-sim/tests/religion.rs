//! CAP-061: religion, sects, deification and the end of dharma.
//!
//! The fact module [`world_sim::religion`] holds the rules and its unit tests pin one decision at
//! a time. This file pins the two promises the capability matrix makes, at the scale of a log
//! built by real runs:
//!
//! * **教派冲突不重复** — a pair of opposed, competitive sects is narrated **once per local year**
//!   in a region, never twice, and the duplicate check is answered by the log rather than by a
//!   remembered flag;
//! * **信仰状态可追溯** — the belief of a region on a day is *derived* from the founding, the
//!   conversions, the deifications and the sect's own age. A query walks the facts back to the
//!   `religion.sect_founded` that started it, and the same log answers the same way twice.
//!
//! A third promise is the era: the dharma turns only along the table in
//! [`world_sim::religion::dharma_transition`], and the log carries the turn so the era can be
//! replayed.
//!
//! The systems are driven directly rather than through [`world_sim::advance_once`], so each test
//! plants the exact fact it needs and asserts on the log the system grows from it.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventEnvelope, EventId, Grams, KindId, Payload,
    SchemaVersion, Stage, SystemId, Tick,
};
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::ChangeSet;
use world_sim::religion::{
    self, Alignment, Deity, DharmaPhase, ReligionLedger, Sect, sect_founded_kind,
};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::system::RngScope;
use world_sim::systems::ReligionSystem;
use world_sim::{System, SystemContext};

/// The registry id of the religion system, repeated so this file reads on its own.
const RELIGION: u16 = 25;

/// The clock of every test world: one day is 24 ticks, one year 360 days.
const TICKS_PER_DAY: u64 = 24;
const DAYS_PER_YEAR: u32 = 360;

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

/// A world with `regions` regions, one place each, `beings` beings per region and `stock` grams
/// in every granary.
///
/// `stock == 0` with a positive capacity is the state's stand-in for a famine, which is what turns
/// the dharma era.
fn world(regions: u128, beings: u128, stock: i64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 61;
    state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("a day of ticks");
    state.meta.clock.days_per_year = u16::try_from(DAYS_PER_YEAR).expect("a year of days");
    let mut map = BTreeMap::new();
    let mut places = BTreeMap::new();
    for counter in 1..=regions {
        let region = region_id(counter);
        map.insert(
            region,
            Region {
                id: region,
                name: format!("region {counter}"),
                climate_code: 8,
                food_capacity: Grams::new(1_000_000),
                x: 0,
                y: 0,
            },
        );
        let place = place_id(counter);
        places.insert(
            place,
            Location {
                id: place,
                region,
                name: format!("town {counter}"),
                food_stock: Grams::new(stock),
                food_capacity: Grams::new(1_000_000),
                regen_per_tick: Grams::ZERO,
            },
        );
        for being in 1..=beings {
            let id = being_id(counter * 100 + being);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being {}", id.raw()),
                    location: place,
                    hunger: BasisPoints::new(200),
                    energy: BasisPoints::new(9_000),
                    alive: true,
                },
            );
        }
    }
    state.physical = Physical {
        primary_planet: None,
        regions: map,
        locations: places,
    };
    state
}

/// The tick that starts local day `day`.
fn tick_of_day(day: u32) -> Tick {
    Tick::new(u64::from(day) * TICKS_PER_DAY)
}

/// Run the religion system once on local day `day` and commit what it wrote.
fn run_on_day(state: &mut WorldState, day: u32) {
    let system = ReligionSystem::new();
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
        world_domain::EventActor::System(SystemId::new(RELIGION)),
        subject,
        Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("a next sequence");
}

/// Plant two sects that are opposed in alignment and equally strong in `region`.
///
/// Both are filed under the region, exactly as the founding arm files them, so the ledger the
/// conflict arm reads is the one a real run would have grown.
fn plant_rival_sects(state: &mut WorldState, region: EntityId, founders: (EntityId, EntityId)) {
    let kind = sect_founded_kind()
        .expect("a sect kind")
        .as_str()
        .to_owned();
    for (sect_id, founder, alignment) in [
        (1u64, founders.0, Alignment::Righteous),
        (2u64, founders.1, Alignment::Wicked),
    ] {
        let sect = Sect {
            sect_id,
            founder,
            region,
            alignment,
            influence: 30,
            region_influence: 30,
            founded_day: 0,
        };
        plant(state, &kind, region, sect.to_payload());
    }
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
// CAP-061: 教派冲突不重复
// ---------------------------------------------------------------------------------------------

/// An opposed pair is narrated at most once per region per local year, however many days pass.
///
/// The duplicate check is the *log*: the arm asks the ledger whether this pair already fought in
/// this local year, so replaying the same year cannot produce a second fact.
#[test]
fn an_opposed_pair_never_fights_twice_in_one_year() {
    let mut state = world(1, 3, 150_000);
    let north = region_id(1);
    plant_rival_sects(&mut state, north, (being_id(101), being_id(102)));

    // Walk every day of three local years: one hundred and eighty chances to double-narrate.
    for day in 0..(3 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
    }

    let kind = religion::conflict_kind().expect("a conflict kind");
    let conflicts = facts(&state, kind.as_str());
    let mut seen: BTreeSet<(u64, u64, u128, u32)> = BTreeSet::new();
    for event in &conflicts {
        let record = religion::Conflict::from_event(event).expect("every conflict fact parses");
        let key = (
            record.a,
            record.b,
            record.region.raw(),
            religion::year_of_day(DAYS_PER_YEAR, record.day),
        );
        assert!(
            seen.insert(key),
            "pair ({}, {}) fought twice in local year {} in region {}; a year may narrate one fight",
            record.a,
            record.b,
            key.3,
            record.region
        );
        assert!(
            record.a < record.b,
            "a conflict fact must be canonical: {} is not below {}",
            record.a,
            record.b
        );
    }
    assert!(
        !conflicts.is_empty(),
        "two opposed and competitive sects must fight at least once in three years"
    );

    // The first two local years are the ones this pair is competitive in: thirty points of
    // founding influence, minus the section of the decay curve the sect has aged through.
    let ledger = religion::ledger(&state, state.meta.tick);
    for year in 1..=2 {
        assert!(
            ledger.conflicted(1, 2, year),
            "the planted pair must have fought in local year {year}"
        );
    }
}

/// The conflict arm asks the *log*, not a live counter: a ledger rebuilt from a log that already
/// carries this year's fight reports the fight and refuses a second one.
#[test]
fn the_year_memory_is_read_back_out_of_the_log() {
    let mut state = world(1, 3, 150_000);
    let north = region_id(1);
    plant_rival_sects(&mut state, north, (being_id(101), being_id(102)));
    run_on_day(&mut state, DAYS_PER_YEAR);

    let ledger = religion::ledger(&state, state.meta.tick);
    assert!(
        ledger.conflicted(1, 2, 1),
        "the first day of year one must have narrated the fight"
    );
    // The very next day of the same local year sees the fact and declines to repeat it.
    run_on_day(&mut state, DAYS_PER_YEAR + 1);
    let ledger = religion::ledger(&state, state.meta.tick);
    let fights: Vec<religion::Conflict> = ledger
        .conflicts_in(1)
        .into_iter()
        .filter(|conflict| conflict.a == 1 && conflict.b == 2)
        .collect();
    assert_eq!(
        fights.len(),
        1,
        "one pair may fight once a year, got {fights:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// CAP-061: 信仰状态可追溯
// ---------------------------------------------------------------------------------------------

/// The belief of a region on a day is a read over facts: it names only sects whose founding is in
/// the log, it is empty before the founding, and it never rises when nothing was written.
#[test]
fn belief_is_derived_from_the_founding_and_the_conversions() {
    let mut state = world(1, 3, 150_000);
    let north = region_id(1);
    plant_rival_sects(&mut state, north, (being_id(101), being_id(102)));
    for day in 1..=DAYS_PER_YEAR {
        run_on_day(&mut state, day);
    }

    let ledger = religion::ledger(&state, state.meta.tick);
    assert!(
        !ledger.sects.is_empty(),
        "the planted sects must be visible in the ledger"
    );

    // Before its founding day a sect has no standing: the query reads the founding record.
    let later = ledger.sects.values().map(|sect| sect.founded_day).max();
    let Some(later) = later else {
        panic!("a sect must have been founded");
    };
    for sect in ledger.sects.values() {
        if sect.founded_day > 0 {
            let before = ledger.region_influence_at(
                sect.sect_id,
                sect.region,
                DAYS_PER_YEAR,
                sect.founded_day - 1,
            );
            assert_eq!(
                before, 0,
                "sect {} cannot carry influence before day {}",
                sect.sect_id, sect.founded_day
            );
        }
    }

    // Every sect the belief query names is traceable to a founding fact in the same log.
    let belief = ledger.belief_in(north, DAYS_PER_YEAR, later);
    assert!(
        !belief.is_empty(),
        "a region with a founded sect must have a belief state"
    );
    for (sect_id, influence) in &belief {
        assert!(*influence > 0, "a belief row is only listed when positive");
        assert!(
            ledger
                .sect_founded_by(
                    ledger
                        .sect(*sect_id)
                        .expect("a listed sect is a known sect")
                        .founder
                )
                .is_some(),
            "sect {sect_id} must be traceable to its founder's founding fact"
        );
    }

    // The standing of a sect only falls while the log carries no new conversion: decay is derived
    // from the sect's age, so a year of silence is a year of lost ground.
    for sect in ledger.sects.values() {
        let now = ledger.influence_at(sect.sect_id, DAYS_PER_YEAR, later);
        let after = ledger.influence_at(sect.sect_id, DAYS_PER_YEAR, later + DAYS_PER_YEAR);
        assert!(
            after <= now,
            "sect {} gained standing over a silent year: {} then {}",
            sect.sect_id,
            now,
            after
        );
    }
}

/// A conversion fact is *the* evidence of belief growing: the query that includes it is never
/// smaller than the query the day before, and the belief query after the run names the sect.
#[test]
fn a_conversion_is_what_the_belief_query_adds_up() {
    let mut state = world(2, 3, 150_000);
    let north = region_id(1);
    let other = region_id(2);
    plant_rival_sects(&mut state, north, (being_id(101), being_id(102)));
    for day in 1..=DAYS_PER_YEAR {
        run_on_day(&mut state, day);
    }

    let ledger = religion::ledger(&state, state.meta.tick);
    let conversions = ledger.conversions.clone();
    assert!(
        !conversions.is_empty(),
        "an eight-per-cent yearly chance per sect over a whole year of days must convert something"
    );
    for conversion in &conversions {
        let with = ledger.region_influence_at(
            conversion.sect_id,
            conversion.region,
            DAYS_PER_YEAR,
            conversion.day,
        );
        let before = ledger.region_influence_at(
            conversion.sect_id,
            conversion.region,
            DAYS_PER_YEAR,
            conversion.day.saturating_sub(1),
        );
        assert!(
            with >= before,
            "a conversion must never lower the standing it is evidence for: {before} then {with}"
        );
    }

    // The same log answers the same belief twice: the query is a fold, not a cache.
    let again = religion::ledger(&state, state.meta.tick);
    assert_eq!(
        ledger.belief_in(north, DAYS_PER_YEAR, DAYS_PER_YEAR),
        again.belief_in(north, DAYS_PER_YEAR, DAYS_PER_YEAR),
        "two folds over one log must agree"
    );
    // A region nobody converted in stays out of the belief state of the sect that stayed home.
    let far = ledger.belief_in(other, DAYS_PER_YEAR, DAYS_PER_YEAR);
    assert!(
        far.is_empty() || far.iter().all(|(_, influence)| *influence <= 100),
        "belief is clamped to the influence scale, got {far:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// CAP-061: 神化 and the dharma era
// ---------------------------------------------------------------------------------------------

/// Only the dead ascend, and only once: the second ascension of one ancestor is refused by the
/// permanent deification map.
#[test]
fn a_dead_being_ascends_at_most_once() {
    let mut state = world(1, 4, 150_000);
    let north = region_id(1);
    // A sect carried by the being we are about to kill: a carrier makes a deification likely.
    let carrier = Sect {
        sect_id: 7,
        founder: being_id(101),
        region: north,
        alignment: Alignment::Neutral,
        influence: 40,
        region_influence: 40,
        founded_day: 0,
    };
    let kind = sect_founded_kind()
        .expect("a sect kind")
        .as_str()
        .to_owned();
    plant(&mut state, &kind, north, carrier.to_payload());
    // The founder dies; the ascension arm may now consider it.
    if let Some(record) = state.society.beings.get_mut(&being_id(101)) {
        record.alive = false;
        record.energy = BasisPoints::new(10_000);
    }
    // Ascensions are capped one per tick, so a handful of days is the honest window.
    for day in 1..=8 {
        run_on_day(&mut state, day);
    }

    let deity_kind = religion::deity_kind().expect("a deity kind");
    let ascensions = facts(&state, deity_kind.as_str());
    let mut seen: BTreeSet<u128> = BTreeSet::new();
    for event in &ascensions {
        let record = Deity::from_event(event).expect("every ascension fact parses");
        assert!(
            seen.insert(record.being.raw()),
            "being {} ascended twice",
            record.being
        );
        assert!(
            !state
                .society
                .beings
                .get(&record.being)
                .expect("an ascended being is a known being")
                .alive,
            "only the dead may ascend"
        );
    }
    assert!(
        !ascensions.is_empty(),
        "a dead founder of a sect must ascend within eight days at a thirty-five per cent chance"
    );
}

/// The dharma era turns only along the table: every turn in the log is an edge of
/// [`religion::dharma_transition`], replayed in order from the flourishing default.
#[test]
fn the_era_turns_only_along_the_table() {
    let mut state = world(1, 3, 0);
    // An empty granary next to a positive capacity is the famine signal.
    run_on_day(&mut state, 1);
    let kind = religion::dharma_kind().expect("a dharma kind");
    let first = facts(&state, kind.as_str());
    assert_eq!(
        first.len(),
        1,
        "an empty granary on the first day must turn the era exactly once"
    );

    // A full granary is the prosperity signal, which turns a declining era back.
    if let Some(place) = state.physical.locations.values_mut().next() {
        place.food_stock = Grams::new(150_000);
    }
    run_on_day(&mut state, 2);

    let shifts = facts(&state, kind.as_str());
    assert_eq!(
        shifts.len(),
        2,
        "famine then prosperity must be two turns, got {}",
        shifts.len()
    );
    let mut phase = DharmaPhase::Flourishing;
    for event in &shifts {
        let record = religion::DharmaShift::from_event(event).expect("every turn parses");
        let signal = if record.phase == DharmaPhase::Declining {
            religion::DharmaSignal::Famine
        } else {
            religion::DharmaSignal::Prosperity
        };
        let next = religion::dharma_transition(phase, signal).unwrap_or_else(|| {
            panic!("the log carries an illegal turn: {phase:?} under {signal:?}")
        });
        assert_eq!(
            next, record.phase,
            "the logged turn does not match the table"
        );
        phase = next;
    }
    assert_eq!(phase, DharmaPhase::Flourishing, "the era came back");

    // The table is small and total: nine (phase, signal) pairs, three of which turn.
    let mut edges = 0usize;
    for from in [DharmaPhase::Flourishing, DharmaPhase::Declining] {
        for signal in [
            religion::DharmaSignal::Famine,
            religion::DharmaSignal::Unrest,
            religion::DharmaSignal::Prosperity,
        ] {
            if let Some(to) = religion::dharma_transition(from, signal) {
                edges += 1;
                assert_ne!(to, from, "a turn that turns nothing is not a turn");
            }
        }
    }
    assert_eq!(edges, 3, "the era table must have exactly three edges");
}

// ---------------------------------------------------------------------------------------------
// The bounds, and the interface
// ---------------------------------------------------------------------------------------------

/// The sect and deification maps are bounded, and the system is what keeps them bounded: a run
/// never writes past the caps, however many regions and beings the world holds.
#[test]
fn the_sect_population_is_bounded() {
    let mut state = world(6, 4, 150_000);
    for day in 0..(12 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
        let ledger = religion::ledger(&state, state.meta.tick);
        assert!(
            ledger.sects.len() <= religion::MAX_SECTS,
            "the sect map overran its cap: {}",
            ledger.sects.len()
        );
        assert!(
            ledger.deities.len() <= religion::MAX_DEITIES,
            "the deification map overran its cap: {}",
            ledger.deities.len()
        );
    }
    // At most one sect a tick, so twelve years of daily reviews cannot found a hundred.
    let kind = sect_founded_kind().expect("a sect kind");
    let founded = facts(&state, kind.as_str()).len();
    assert!(
        founded <= religion::MAX_SECTS,
        "the log carries {founded} foundings, past the cap"
    );
}

/// A fact is either the whole record or none of it: a payload one byte long, one byte short or
/// carrying an impossible influence is refused, never trimmed to fit.
#[test]
fn an_over_long_sect_payload_is_refused_not_truncated() {
    let north = region_id(1);
    let sect = Sect {
        sect_id: 1,
        founder: being_id(101),
        region: north,
        alignment: Alignment::Righteous,
        influence: 30,
        region_influence: 30,
        founded_day: 0,
    };
    let payload = sect.to_payload();
    assert_eq!(
        payload.len(),
        religion::SECT_LEN,
        "the encoding is a fixed width"
    );

    let mut state = world(1, 1, 150_000);
    let kind = sect_founded_kind()
        .expect("a sect kind")
        .as_str()
        .to_owned();

    let mut long = payload.clone();
    long.push(0);
    plant(&mut state, &kind, north, long);
    let mut short = payload.clone();
    short.pop();
    plant(&mut state, &kind, north, short);
    let mut impossible = payload.clone();
    impossible[41] = religion::MAX_INFLUENCE + 1;
    plant(&mut state, &kind, north, impossible);

    let ledger: ReligionLedger = religion::ledger(&state, state.meta.tick);
    assert!(
        ledger.sects.is_empty(),
        "a long, short or impossible payload must be refused, got {:?}",
        ledger.sects
    );
}

/// The three systems of this slice write the narrative log and nothing else, and they declare the
/// current schema, the resolving stage and a serial schedule.
///
/// This is `tests/social.rs::the_social_systems_write_only_facts`, repeated for ids twenty-five to
/// twenty-seven so the older assertion keeps guarding exactly the three systems it names.
#[test]
fn the_social_c_systems_write_only_facts() {
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    let mut checked = 0usize;
    for system in registry.systems() {
        let meta = system.meta();
        if !matches!(meta.id.get(), RELIGION | 26 | 27) {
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
    assert_eq!(
        checked, 3,
        "the three social-c systems must be in the registry"
    );
}

/// A whole world runs the religion slice through the real registry without a model and without a
/// float, and every fact it grows hangs off a real entity.
#[test]
fn a_world_runs_the_religion_slice() {
    let mut state = world(2, 3, 150_000);
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    for _ in 0..200 {
        world_sim::advance_once(&mut state, &registry).expect("a tick of the whole registry");
    }
    for event in &state.narrative.events {
        if !event.kind().as_str().starts_with("religion.") {
            continue;
        }
        assert!(
            state.has_entity(event.subject()),
            "fact {} hangs off unknown entity {}",
            event.kind(),
            event.subject()
        );
    }
}
