//! The social slice: education, psychology, death cascade, medicine, the underworld and culture.
//!
//! The three fact modules (`world_sim::life`, `world_sim::underworld`, `world_sim::culture`)
//! hold the rules and their unit tests pin one decision at a time. This file pins the promises
//! the capability matrix makes, at the scale of a log built by real runs:
//!
//! * **CAP-053, 生命周期单调** — a being's education ladder never goes down, and a medical visit
//!   names the visit before it, so the record is a chain an auditor can walk backwards;
//! * **CAP-053, 死亡级联** — a death leaves a cascade fact naming the mourners;
//! * **CAP-055, 身份/自由状态转换合法** — every freedom fact and every identity fact in the log
//!   is *reachable through the transition table* from the being's previous state. This is the
//!   whole of the acceptance criterion: replay the log through the tables and every step must
//!   type-check, which a log of arbitrary states would not.
//! * **CAP-060, 作品/建筑生命周期与引用** — a citation only ever points at a strictly older work
//!   that was still live, a work is retired only once its spread has decayed to nothing, and a
//!   building only ever moves along `Planned → Building → Done → Derelict`.
//!
//! The tests drive the systems directly rather than through [`world_sim::advance_once`] so each
//! one can plant the exact fact it needs (a death, a hungry being) and then assert on the log the
//! system grows. Every assertion is on facts, because facts are the interface these capabilities
//! expose.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams,
    KindId, Payload, SchemaVersion, Stage, SystemId, Tick, WorldId,
};
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::ChangeSet;
use world_sim::culture::{self, BuildingPhase, Work, WorkDomain};
use world_sim::life;
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::system::RngScope;
use world_sim::systems::{CultureSystem, LifeCycleSystem, UnderworldSystem};
use world_sim::underworld::{self, FreedomMove, FreedomState, IdentityMove, IdentityState};
use world_sim::{System, SystemContext};

/// The system id of the life-cycle system, repeated here so the file reads on its own.
const LIFE: u16 = 22;
/// The system id of the underworld system.
const UNDERWORLD: u16 = 23;
/// The system id of the culture system.
const CULTURE: u16 = 24;

/// The clock of every test world: one day is 24 ticks, one year is 360 days, one season 90.
const TICKS_PER_DAY: usize = 24;
const TICKS_PER_YEAR: usize = 360 * TICKS_PER_DAY;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn place() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// A settlement with `capacity` grams of food capacity, `stock` grams in the granary and one
/// being per entry of `beings`, where each entry is (counter, hunger, energy, alive).
fn world(capacity: i64, stock: i64, beings: &[(u128, i32, i32, bool)]) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 32;
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(capacity),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            place(),
            Location {
                id: place(),
                region: region(),
                name: "town".to_owned(),
                food_stock: Grams::new(stock),
                food_capacity: Grams::new(capacity),
                regen_per_tick: Grams::ZERO,
            },
        )]),
    };
    for (counter, hunger, energy, alive) in beings {
        let id = being_id(*counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: place(),
                hunger: BasisPoints::new(*hunger),
                energy: BasisPoints::new(*energy),
                alive: *alive,
            },
        );
    }
    state
}

/// Run `system` once at the current tick and commit what it wrote.
fn run_once<S: System>(state: &mut WorldState, system: &S, events: &[EventEnvelope]) {
    let tick = state.meta.tick;
    let mut out = ChangeSet::new();
    {
        let cx = SystemContext {
            state,
            tick,
            rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
            events,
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
    state.meta.tick = tick.next();
}

/// Run `system` for `ticks` ticks, one at a time.
fn run_for<S: System>(state: &mut WorldState, system: &S, ticks: usize) {
    for _ in 0..ticks {
        run_once(state, system, &[]);
    }
}

/// Append a fact to the log as if a system had written it, and advance the sequence counter.
///
/// The culture rules are annual, so a work only decays out of fashion after nine local years.
/// Planting one old work lets a test reach the retirement arm without simulating a decade of art
/// first — the same trick `tests/law.rs` uses to plant the crime a verdict is about.
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        EventId::new(format!("planted_{}", sequence.get())).expect("a planted event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        KindId::new(kind).expect("a planted kind"),
        EventActor::System(SystemId::new(CULTURE)),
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

/// A `being.died` envelope for `subject`, at `tick`.
fn death_event(subject: EntityId, tick: u64) -> EventEnvelope {
    EventEnvelope::new(
        EventId::new(format!("evt_died_{}", subject.raw())).expect("test event id"),
        WorldId::from_bytes([0; 16]),
        Tick::new(tick),
        EventSequence::new(1),
        KindId::new("being.died").expect("test kind"),
        EventActor::System(world_domain::SystemId::new(2)),
        subject,
        Payload::new(Vec::new()),
        None,
    )
}

// ---------------------------------------------------------------------------------------------
// CAP-053: education, psychology, death cascade, medicine
// ---------------------------------------------------------------------------------------------

/// A death leaves a cascade fact, and the cascade names the beings who were standing there.
#[test]
fn a_death_leaves_a_cascade_naming_the_mourners() {
    let mut state = world(
        200_000,
        150_000,
        &[(1, 100, 9_000, true), (2, 100, 9_000, false)],
    );
    let events = vec![death_event(being_id(2), 0)];
    run_once(&mut state, &LifeCycleSystem::new(), &events);

    let cascades = facts(&state, life::EVENT_KIND_CASCADE);
    assert_eq!(
        cascades.len(),
        1,
        "one death must leave exactly one cascade, got {}",
        cascades.len()
    );
    let cascade = life::Cascade::from_event(cascades[0]).expect("a decodable cascade");
    assert_eq!(cascade.deceased, being_id(2));
    assert!(
        cascade.mourners.contains(&being_id(1)),
        "the living being in the same place must mourn, got {:?}",
        cascade.mourners
    );
    assert!(
        !cascade.mourners.contains(&being_id(2)),
        "the dead do not mourn themselves"
    );
}

/// A death is cascaded exactly once, however many ticks pass over the same fact.
#[test]
fn a_tick_that_cascades_the_same_death_twice_writes_it_once() {
    let mut state = world(
        200_000,
        150_000,
        &[(1, 100, 9_000, true), (2, 100, 9_000, false)],
    );
    let events = vec![death_event(being_id(2), 0)];
    run_once(&mut state, &LifeCycleSystem::new(), &events);
    // The same death fact is still in the tick window: a second run must not duplicate it.
    run_once(&mut state, &LifeCycleSystem::new(), &events);
    assert_eq!(
        facts(&state, life::EVENT_KIND_CASCADE).len(),
        1,
        "one death is one cascade, even when the tick window still holds the death"
    );
}

/// The education ladder a being reaches never goes down, across every window the log covers.
#[test]
fn the_education_ladder_never_goes_down() {
    let mut state = world(
        200_000,
        150_000,
        &[
            (1, 100, 9_500, true),
            (2, 100, 9_500, true),
            (3, 100, 9_500, true),
            (4, 100, 9_500, true),
        ],
    );
    // Three school windows: one window is one local year, which is 360 days of 24 ticks.
    run_for(&mut state, &LifeCycleSystem::new(), 3 * TICKS_PER_YEAR);

    let mut per_being: BTreeMap<EntityId, Vec<u8>> = BTreeMap::new();
    for event in facts(&state, life::EVENT_KIND_EDUCATION) {
        let record = life::EducationRecord::from_event(event).expect("a decodable record");
        per_being
            .entry(record.being)
            .or_default()
            .push(record.ladder);
    }
    let total: usize = per_being.values().map(Vec::len).sum();
    assert!(
        total >= 1,
        "three windows over four eager beings must educate somebody"
    );
    for (being, ladders) in &per_being {
        let mut previous = 0u8;
        for ladder in ladders {
            assert!(
                *ladder >= previous,
                "the ladder of {being:?} fell from {previous} to {ladder}"
            );
            previous = *ladder;
        }
        assert!(
            previous <= life::EDUCATION_LADDER_MAX,
            "no ladder may exceed the ceiling, got {previous}"
        );
    }
}

/// A medical record is a chain: the first visit of a patient points at nothing, and every later
/// visit points at the visit before it, so the history can be walked backwards.
#[test]
fn a_medical_record_is_traceable_backwards() {
    // Low energy is the port's low-mood signal, so these beings fall ill and are treated.
    let mut state = world(
        200_000,
        150_000,
        &[(1, 100, 500, true), (2, 100, 500, true)],
    );
    run_for(&mut state, &LifeCycleSystem::new(), 4_000);

    let mut per_patient: BTreeMap<EntityId, Vec<(u64, u64)>> = BTreeMap::new();
    for event in facts(&state, life::EVENT_KIND_MEDICAL) {
        let visit = life::MedicalVisit::from_event(event).expect("a decodable visit");
        per_patient
            .entry(visit.patient)
            .or_default()
            .push((visit.visit_id, visit.prev_visit));
    }
    assert!(
        !per_patient.is_empty(),
        "four thousand ticks of low mood must produce a medical record"
    );
    for (patient, visits) in &per_patient {
        let (first_id, first_prev) = visits[0];
        assert_eq!(
            first_prev, 0,
            "the first visit of {patient:?} must not claim a predecessor"
        );
        let mut seen = BTreeSet::from([first_id]);
        for (visit_id, prev) in &visits[1..] {
            assert!(
                seen.contains(prev),
                "visit {visit_id} of {patient:?} points at {prev}, which is not an earlier visit"
            );
            assert!(
                seen.insert(*visit_id),
                "visit {visit_id} of {patient:?} is recorded twice"
            );
        }
    }
}

/// A being is never treated at a place with no clinic, which in this port means a place whose
/// capacity puts the medical level at the bottom of its range.
#[test]
fn the_medical_level_follows_the_place_not_the_patient() {
    let level = life::medical_level(Grams::new(0));
    assert_eq!(level, life::MEDICAL_LEVEL_MIN);
    assert_eq!(
        life::medical_level(Grams::new(1_000_000)),
        life::MEDICAL_LEVEL_MAX
    );
    assert!(
        life::medical_fail_bp(level) > life::medical_fail_bp(life::MEDICAL_LEVEL_MAX),
        "a worse place must fail more often"
    );
}

// ---------------------------------------------------------------------------------------------
// CAP-055: the underworld, secret societies, bonded labour
// ---------------------------------------------------------------------------------------------

/// Every freedom fact in the log is reachable through the transition table.
///
/// This is the acceptance criterion itself: replay the log for each being from `Free`, applying
/// each recorded move, and every step must have a target state. A log the system invented rather
/// than derived would fail here.
#[test]
fn every_freedom_fact_is_reachable_through_the_table() {
    let mut state = world(
        60_000,
        20_000,
        &[
            (1, 9_500, 8_000, true),
            (2, 9_600, 8_000, true),
            (3, 200, 9_000, true),
            (4, 9_700, 8_000, true),
        ],
    );
    run_for(&mut state, &UnderworldSystem::new(), 800);

    let mut moves: BTreeMap<EntityId, Vec<(u32, FreedomMove)>> = BTreeMap::new();
    for event in facts(&state, underworld::EVENT_KIND_BONDED) {
        let record = underworld::Servitude::from_bond(event).expect("a decodable bond");
        moves
            .entry(record.being)
            .or_default()
            .push((record.day, FreedomMove::Bond));
    }
    for event in facts(&state, underworld::EVENT_KIND_FREED) {
        let record = underworld::Servitude::from_release(event).expect("a decodable release");
        let movement = match record.reason {
            underworld::ReleaseReason::TermServed => FreedomMove::Manumit,
            underworld::ReleaseReason::Revolt => FreedomMove::Revolt,
        };
        moves
            .entry(record.being)
            .or_default()
            .push((record.day, movement));
    }

    let total: usize = moves.values().map(Vec::len).sum();
    assert!(
        total >= 1,
        "eight hundred ticks of hungry beings beside a well-fed patron must bond somebody"
    );

    for (being, mut timeline) in moves {
        timeline.sort_by_key(|(day, movement)| (*day, movement.code()));
        let mut current = FreedomState::Free;
        let mut released_at: Option<u32> = None;
        for (day, movement) in timeline {
            let since = released_at.map_or(u32::MAX, |released| day.saturating_sub(released));
            let next = underworld::transition(current, movement, since).unwrap_or_else(|| {
                panic!("{being:?} moved {movement:?} from {current:?} on day {day}, which the table forbids")
            });
            if next == FreedomState::Manumitted {
                released_at = Some(day);
            }
            current = next;
        }
    }
}

/// A bond is only ever written for a being that is actually hungry, and the patron is not.
#[test]
fn a_bond_joins_a_hungry_being_to_a_fed_one() {
    let mut state = world(
        60_000,
        20_000,
        &[(1, 9_500, 8_000, true), (2, 100, 9_000, true)],
    );
    run_for(&mut state, &UnderworldSystem::new(), 120);

    let bonds = facts(&state, underworld::EVENT_KIND_BONDED);
    assert!(
        !bonds.is_empty(),
        "a starving being beside a fed one must bond"
    );
    for event in bonds {
        let record = underworld::Servitude::from_bond(event).expect("a decodable bond");
        let being = state.being(record.being).expect("the bonded being exists");
        let holder = state.being(record.holder).expect("the holder exists");
        assert!(
            being.hunger >= BasisPoints::new(underworld::BONDAGE_HUNGER_BP),
            "only a hungry being is bonded, got hunger {}",
            being.hunger.get()
        );
        assert!(
            holder.hunger < BasisPoints::new(underworld::PATRON_HUNGER_BP),
            "only a fed being holds a bond, got hunger {}",
            holder.hunger.get()
        );
    }
}

/// Every identity fact in the log is reachable through the identity table, per (being, society).
#[test]
fn every_identity_fact_is_reachable_through_the_table() {
    let mut state = world(
        60_000,
        20_000,
        &[
            (1, 100, 9_000, true),
            (2, 100, 9_000, true),
            (3, 100, 9_000, true),
        ],
    );
    run_for(&mut state, &UnderworldSystem::new(), 2_000);

    let mut timelines: BTreeMap<(EntityId, u64), Vec<(u32, IdentityState)>> = BTreeMap::new();
    for event in facts(&state, underworld::EVENT_KIND_IDENTITY) {
        let record = underworld::IdentityFact::from_event(event).expect("a decodable identity");
        timelines
            .entry((record.being, record.society_id))
            .or_default()
            .push((record.day, record.state));
    }

    for ((being, society), mut timeline) in timelines {
        timeline.sort_by_key(|(day, state)| (*day, state.code()));
        let mut current = IdentityState::Outsider;
        for (day, recorded) in timeline {
            let movement = identity_move_towards(current, recorded).unwrap_or_else(|| {
                panic!("{being:?} of society {society} recorded {recorded:?} on day {day} from {current:?}, which no move reaches")
            });
            current = underworld::identity_transition(current, movement).unwrap_or_else(|| {
                panic!("{being:?} of society {society} moved {movement:?} from {current:?} on day {day}, which the table forbids")
            });
            assert_eq!(
                current, recorded,
                "the move {movement:?} from the table landed on {current:?}, not the recorded {recorded:?}"
            );
        }
    }
}

/// The single move that reaches `target` from `from`, if there is exactly one.
fn identity_move_towards(from: IdentityState, target: IdentityState) -> Option<IdentityMove> {
    const ALL: [IdentityMove; 5] = [
        IdentityMove::Recruit,
        IdentityMove::Promote,
        IdentityMove::Lead,
        IdentityMove::Defect,
        IdentityMove::Expel,
    ];
    ALL.into_iter()
        .find(|movement| underworld::identity_transition(from, *movement) == Some(target))
}

/// A gang, a society and a turf war are all facts about a being or a place that exists.
#[test]
fn every_underworld_fact_hangs_from_an_entity_that_exists() {
    let mut state = world(
        60_000,
        20_000,
        &[
            (1, 100, 9_000, true),
            (2, 100, 9_000, true),
            (3, 100, 9_000, true),
        ],
    );
    run_for(&mut state, &UnderworldSystem::new(), 2_000);

    let mut seen = 0usize;
    for kind in [
        underworld::EVENT_KIND_GANG,
        underworld::EVENT_KIND_GANG_HIT,
        underworld::EVENT_KIND_SOCIETY,
        underworld::EVENT_KIND_EXPOSED,
        underworld::EVENT_KIND_BONDED,
        underworld::EVENT_KIND_FREED,
        underworld::EVENT_KIND_REVOLT,
        underworld::EVENT_KIND_IDENTITY,
    ] {
        for event in facts(&state, kind) {
            seen += 1;
            assert!(
                state.has_entity(event.subject()),
                "fact {kind} has subject {:?}, which is not in the state",
                event.subject()
            );
        }
    }
    assert!(
        seen > 0,
        "two thousand ticks must leave some underworld fact"
    );
}

// ---------------------------------------------------------------------------------------------
// CAP-060: culture, art, entertainment, building, festival
// ---------------------------------------------------------------------------------------------

/// Every citation in the log points at a work that is strictly older and was still live when the
/// citation was made. This is what keeps the citation graph acyclic.
#[test]
fn a_citation_only_points_at_a_strictly_older_live_work() {
    // A maker rolls once per local year, so the fixture needs enough makers and enough years for
    // the log to hold two works at once. Twelve makers over six years is about eight works.
    let mut beings = Vec::new();
    for counter in 1..=12u128 {
        beings.push((counter, 100, 9_000, true));
    }
    let mut state = world(200_000, 150_000, &beings);
    run_for(&mut state, &CultureSystem::new(), 6 * TICKS_PER_YEAR);

    let works: BTreeMap<u64, Work> = facts(&state, culture::EVENT_KIND_WORK)
        .into_iter()
        .filter_map(Work::from_event)
        .map(|work| (work.work_id, work))
        .collect();
    let retired: BTreeSet<u64> = facts(&state, culture::EVENT_KIND_WORK_RETIRED)
        .into_iter()
        .filter_map(culture::WorkRetired::from_event)
        .map(|record| record.work_id)
        .collect();

    let mut citations = 0usize;
    for event in facts(&state, culture::EVENT_KIND_REFERENCE) {
        let reference = culture::Reference::from_event(event).expect("a decodable citation");
        citations += 1;
        assert!(
            reference.cited_id < reference.work_id,
            "a citation must point at a strictly smaller work id, got {} -> {}",
            reference.cited_id,
            reference.work_id
        );
        let cited = works
            .get(&reference.cited_id)
            .unwrap_or_else(|| panic!("citation names unknown work {}", reference.cited_id));
        assert!(
            cited.day <= reference.day,
            "citation of work {} is dated {} but the work was made {}",
            cited.work_id,
            reference.day,
            cited.day
        );
        assert!(
            !retired.contains(&reference.cited_id),
            "citation names work {}, which was already retired",
            reference.cited_id
        );
    }
    assert!(
        citations > 0,
        "six years with twelve makers must produce a citation"
    );
}

/// A building only ever moves along the four legal edges of the table.
#[test]
fn a_building_moves_only_along_the_table() {
    let mut state = world(
        200_000,
        150_000,
        &[(1, 100, 9_000, true), (2, 100, 9_000, true)],
    );
    // Construction runs on the season boundary, so three years is twelve boundaries: enough for
    // a shell to be planned, built and finished.
    run_for(&mut state, &CultureSystem::new(), 3 * TICKS_PER_YEAR);

    let mut phases: BTreeMap<u64, Vec<(u32, BuildingPhase)>> = BTreeMap::new();
    for event in facts(&state, culture::EVENT_KIND_BUILDING_STATE) {
        let record = culture::BuildingState::from_event(event).expect("a decodable building state");
        phases
            .entry(record.building_id)
            .or_default()
            .push((record.day, record.phase));
    }
    assert!(
        !phases.is_empty(),
        "three years with a surplus must plan a building"
    );
    for (building, timeline) in phases {
        let mut current = BuildingPhase::Planned;
        let seen = timeline.clone();
        for (index, (day, recorded)) in timeline.into_iter().enumerate() {
            if index == 0 {
                assert_eq!(
                    recorded,
                    BuildingPhase::Planned,
                    "building {building} must start planned, timeline {seen:?}"
                );
                continue;
            }
            assert!(
                culture::building_transition(current, recorded),
                "building {building} moved {current:?} -> {recorded:?} on day {day}, which the table forbids"
            );
            current = recorded;
        }
    }
}

/// A work is retired only once its derived spread has decayed to nothing.
///
/// The test plants one poor work (quality one, spread seventeen) on day zero and runs ten local
/// years: its spread is gone after nine, so the retirement arm is genuinely exercised rather than
/// merely guarded.
#[test]
fn a_work_is_retired_only_when_its_spread_is_gone() {
    let mut state = world(200_000, 150_000, &[(1, 100, 9_000, true)]);
    let author = being_id(1);
    let poor = Work {
        work_id: culture::work_id_for(0, author),
        author,
        domain: WorkDomain::Poetry,
        quality: 1,
        spread: 17,
        day: 0,
    };
    plant(
        &mut state,
        culture::EVENT_KIND_WORK,
        author,
        poor.to_payload(),
    );
    run_for(&mut state, &CultureSystem::new(), 10 * TICKS_PER_YEAR);

    let works: BTreeMap<u64, Work> = facts(&state, culture::EVENT_KIND_WORK)
        .into_iter()
        .filter_map(Work::from_event)
        .map(|work| (work.work_id, work))
        .collect();
    let days_per_year = u32::try_from(culture::days_per_year(&state)).expect("a sane year");

    let mut retirements = 0usize;
    let mut times_retired = 0usize;
    for event in facts(&state, culture::EVENT_KIND_WORK_RETIRED) {
        let record = culture::WorkRetired::from_event(event).expect("a decodable retirement");
        retirements += 1;
        if record.work_id == poor.work_id {
            times_retired += 1;
            assert_eq!(
                record.day,
                9 * days_per_year,
                "the poor work must decay out in its ninth year, not on day {}",
                record.day
            );
        }
        let work = works
            .get(&record.work_id)
            .unwrap_or_else(|| panic!("retired work {} was never created", record.work_id));
        assert_eq!(
            culture::spread_at(days_per_year, work, record.day),
            0,
            "work {} was retired on day {} with spread still left",
            record.work_id,
            record.day
        );
    }
    assert!(retirements > 0, "the planted work must be retired");
    assert_eq!(times_retired, 1, "a work is retired once, not once a day");
}

/// A celebration only happens once per festival per year, and attendance is the crowd present.
#[test]
fn a_festival_happens_once_per_year_and_counts_the_crowd() {
    let mut state = world(
        200_000,
        150_000,
        &[
            (1, 100, 9_000, true),
            (2, 100, 9_000, true),
            (3, 100, 9_000, false),
        ],
    );
    // A full local year: four quarter days.
    run_for(&mut state, &CultureSystem::new(), TICKS_PER_YEAR);

    let mut per_year: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    for event in facts(&state, culture::EVENT_KIND_FESTIVAL) {
        let festival = culture::Festival::from_event(event).expect("a decodable festival");
        assert_eq!(
            festival.attendance, 2,
            "only the living attend, got {}",
            festival.attendance
        );
        per_year
            .entry(festival.year)
            .or_default()
            .push(festival.index);
    }
    assert!(
        !per_year.is_empty(),
        "a full local year must hold at least one festival"
    );
    for (year, indexes) in per_year {
        let unique: BTreeSet<u8> = indexes.iter().copied().collect();
        assert_eq!(
            unique.len(),
            indexes.len(),
            "year {year} celebrated festival {indexes:?} twice"
        );
    }
}

/// The three social systems never write anything outside the narrative lens, which is what keeps
/// the schema at version 5.
#[test]
fn the_social_systems_write_only_facts() {
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    let mut checked = 0usize;
    for system in registry.systems() {
        let meta = system.meta();
        if !matches!(meta.id.get(), LIFE | UNDERWORLD | CULTURE) {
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
        assert!(!meta.parallel_safe, "no shipped system is parallel safe");
    }
    assert_eq!(
        checked, 3,
        "the three social systems must be in the registry"
    );
}

/// The default registry runs the whole social slice without a model and without a float.
#[test]
fn a_small_world_runs_the_whole_slice() {
    let mut state = world(
        200_000,
        150_000,
        &[
            (1, 100, 9_000, true),
            (2, 9_500, 8_000, true),
            (3, 100, 500, true),
        ],
    );
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    for _ in 0..200 {
        world_sim::advance_once(&mut state, &registry).expect("a tick of the whole registry");
    }
    // The tick advanced, the log grew, and every subject of every fact is a real entity.
    assert_eq!(state.meta.tick, Tick::new(200));
    assert!(!state.narrative.events.is_empty());
    for event in &state.narrative.events {
        if !event.kind().as_str().starts_with("life.")
            && !event.kind().as_str().starts_with("underworld.")
            && !event.kind().as_str().starts_with("culture.")
        {
            continue;
        }
        assert!(
            state.has_entity(event.subject()),
            "fact {} has subject {:?}, which is not in the state",
            event.kind().as_str(),
            event.subject()
        );
    }
}
