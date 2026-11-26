//! Law: whether a court, a sentence and a review behave the way the capability claims.
//!
//! [`crate::law`] holds the rules as pure functions and [`crate::systems::law_system`] is the
//! system that turns a rule into facts. Their unit tests pin one decision at a time. This file
//! pins the promises the capability matrix makes, at the scale of a whole tick driven by
//! [`advance_once`]:
//!
//! * **a verdict is reproducible** — the same world twice gives the same fact log, bit for bit;
//! * **the same crime is punished once** — a second review of a decided case adds no verdict and
//!   takes no second fine, which is the whole of "AI 复核不重复处罚";
//! * **a prisoner produces nothing, and works again once released** — a standing prison fact
//!   removes a being from the workforce, and the day the term ends it is back;
//! * **a starving crowd is not jailed for being hungry** — the crime table needs a victim with
//!   something to take, otherwise a famine would put a whole settlement behind bars.
//!
//! Two of these need a fixture the granary cannot produce. A hungry being standing on grain
//! *steals*, and a thief is either fined or excused, never jailed (`adjudicate` in `law.rs`),
//! so a prison term can only be born where there is no food to take. The workforce test
//! therefore plants the verdict fact directly: the fact log is the interface production reads,
//! and the point under test is what production does when the fact is there.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, Cadence, EntityId, EntityKind, EventActor, EventEnvelope, Grams, Money, Payload,
    SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor, Tick,
};
use world_sim::change::EventDraft;
use world_sim::law::EVENT_KIND_VERDICT;
use world_sim::state::{
    Being, GoodId, GoodLedger, Location, Market, Physical, Polity, Region, WorldState,
};
use world_sim::systems::{LawSystem, NeedsSystem, ProductionSystem};
use world_sim::{ChangeSet, Mutation, System, SystemContext, SystemRegistry, advance_once, law};

/// How many ticks the workforce arms run: production is due on ticks `0, 12, 24, …`, so this
/// window covers the ticks before the sentence, and the one after release at 48.
const BEFORE_RELEASE: u64 = 37;
const AFTER_RELEASE: u64 = 49;

/// The id of the test-only review channel: it sits in `ApplyAcceptedProposals`, before the
/// court, which is where a real reviewer's accepted proposal would land.
const SYSTEM_REVIEW_CLERK: SystemId = SystemId::new(999);

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn farm() -> EntityId {
    entity(EntityKind::Location, 1)
}

/// A settlement with no market at all: grain cannot be stolen because there is none for sale.
fn town() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// One region and one location with no market, holding nothing but the beings the test adds.
fn town_world(beings: &[(u128, i32)]) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 26;
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(800),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            town(),
            Location {
                id: town(),
                region: region(),
                name: "town".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(200),
                regen_per_tick: Grams::ZERO,
            },
        )]),
    };
    for (counter, hunger) in beings {
        let id = being_id(*counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: town(),
                hunger: BasisPoints::new(*hunger),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state
}

/// A granary: one location, one market, grain to mill and meal to show for it.
fn granary_world(beings: &[(u128, i32)]) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 26;
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(2_600),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            farm(),
            Location {
                id: farm(),
                region: region(),
                name: "farm".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(2_600),
                regen_per_tick: Grams::ZERO,
            },
        )]),
    };
    let mut market = Market::new(farm());
    market.goods.insert(
        GoodId::GRAIN,
        GoodLedger {
            stock: Grams::new(4_000),
            ..Default::default()
        },
    );
    state.economy.markets.insert(farm(), market);
    state.polity = Polity {
        treasury: Money::new(500),
        ..state.polity
    };
    for (counter, hunger) in beings {
        let id = being_id(*counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: farm(),
                hunger: BasisPoints::new(*hunger),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state
}

/// Files a prison term into the log before the first tick, the way a court would have.
fn with_prison_fact(mut state: WorldState, prisoner: EntityId, at: Tick) -> WorldState {
    let cause = law::CrimeCause {
        being: prisoner,
        crime: law::Crime::Assault,
        at,
        severity_bp: BasisPoints::new(9_000),
    };
    let verdict = law::adjudicate(&cause);
    assert_eq!(
        verdict.kind,
        law::VerdictKind::Prison,
        "the fixture needs a prison term"
    );
    let event = EventEnvelope::new(
        world_domain::EventId::new("evt_prison").expect("event id"),
        world_domain::WorldId::from_bytes([0; 16]),
        at,
        world_domain::EventSequence::FIRST,
        law::verdict_kind().expect("kind"),
        EventActor::System(world_sim::systems::law_system::SYSTEM_ID),
        prisoner,
        Payload::new(verdict.to_payload()),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = state
        .narrative
        .next_sequence
        .checked_next()
        .expect("sequence room");
    state
}

fn needs_production_and_law() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(NeedsSystem::new()),
        Box::new(ProductionSystem::new()),
        Box::new(LawSystem::new()),
    ])
    .expect("the law set is a valid registry")
}

/// Meal on the farm's market, or zero when nobody milled anything.
fn meal(state: &WorldState) -> i64 {
    state
        .economy
        .markets
        .get(&farm())
        .and_then(|market| market.goods.get(&GoodId::MEAL))
        .map_or(0, |ledger| ledger.stock.get())
}

/// The verdict facts in the log, decoded.
fn verdicts(state: &WorldState) -> Vec<law::Verdict> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == EVENT_KIND_VERDICT)
        .filter_map(law::Verdict::from_event)
        .collect()
}

// ------------------------------------------------------------- the court in a driven tick

#[test]
fn a_hungry_being_who_assaults_a_neighbour_is_imprisoned() {
    // A starving neighbour and a fed one, no market between them: the hungry being cannot
    // steal, so it turns on the one who still has something.
    let mut state = town_world(&[(1, 9_500), (2, 300)]);
    let registry = needs_production_and_law();
    advance_once(&mut state, &registry).expect("the tick runs");

    let verdicts = verdicts(&state);
    assert_eq!(verdicts.len(), 1, "one case, one verdict: {verdicts:?}");
    let verdict = &verdicts[0];
    assert_eq!(verdict.being, being_id(1));
    assert_eq!(verdict.crime, law::Crime::Assault);
    assert_eq!(verdict.kind, law::VerdictKind::Prison);
    assert_eq!(
        verdict.sentence_ticks,
        law::PRISON_SENTENCE_TICKS,
        "the sentence is the documented term"
    );
    assert!(
        law::is_imprisoned(&state, Tick::ZERO, being_id(1)),
        "the court's fact makes the being a prisoner from the tick it was decided"
    );
    assert!(
        !law::is_imprisoned(&state, Tick::ZERO, being_id(2)),
        "the victim is not the criminal"
    );
}

#[test]
fn a_famine_does_not_jail_the_whole_settlement() {
    // Everybody starving, nobody fed: there is no victim with anything to take, so nobody is
    // charged. Twelve hungry ticks would otherwise fill the log with assault verdicts and take
    // the whole settlement out of production, which is the failure mode `tests/cognition.rs`
    // caught when this rule was too loose.
    let mut state = town_world(&[(1, 9_000), (2, 9_000), (3, 9_000)]);
    let registry = needs_production_and_law();
    for _ in 0..12 {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    assert!(
        verdicts(&state).is_empty(),
        "a starving crowd with nobody fed has no case to answer: {:?}",
        verdicts(&state)
    );
    assert_eq!(
        law::prison_terms(&state, state.meta.tick).len(),
        0,
        "nobody is in prison"
    );
}

// --------------------------------------------------------------- the practice of a sentence

#[test]
fn a_prisoner_produces_no_meal_while_the_sentence_runs() {
    let prisoner = being_id(1);
    // Two workers and grain: two is exactly one milling batch, so losing one worker means
    // losing the batch entirely.
    let state = with_prison_fact(granary_world(&[(1, 300), (2, 300)]), prisoner, Tick::ZERO);

    let control = {
        let mut state = granary_world(&[(1, 300), (2, 300)]);
        let registry = needs_production_and_law();
        for _ in 0..BEFORE_RELEASE {
            advance_once(&mut state, &registry).expect("the tick runs");
        }
        meal(&state)
    };
    let jailed = {
        let mut state = state;
        let registry = needs_production_and_law();
        for _ in 0..BEFORE_RELEASE {
            advance_once(&mut state, &registry).expect("the tick runs");
        }
        meal(&state)
    };

    assert!(
        control > 0,
        "the control arm must mill something, otherwise the comparison proves nothing"
    );
    assert_eq!(
        jailed, 0,
        "a prisoner is not a worker: one free being cannot staff a two-person batch (control: {control})"
    );
}

#[test]
fn a_released_prisoner_works_again() {
    let prisoner = being_id(1);
    let registry = needs_production_and_law();

    let jailed = {
        let mut state =
            with_prison_fact(granary_world(&[(1, 300), (2, 300)]), prisoner, Tick::ZERO);
        for _ in 0..BEFORE_RELEASE {
            advance_once(&mut state, &registry).expect("the tick runs");
        }
        meal(&state)
    };
    let released = {
        let mut state =
            with_prison_fact(granary_world(&[(1, 300), (2, 300)]), prisoner, Tick::ZERO);
        for _ in 0..AFTER_RELEASE {
            advance_once(&mut state, &registry).expect("the tick runs");
        }
        meal(&state)
    };

    assert_eq!(jailed, 0, "nothing is milled while the sentence runs");
    assert!(
        released > jailed,
        "the first production tick after release must mill again: jailed={jailed} released={released}"
    );
    assert!(
        !law::is_imprisoned(
            &state_after(prisoner, AFTER_RELEASE),
            Tick::new(48),
            prisoner
        ),
        "the term ends at crime_tick + the sentence"
    );
}

/// A granary world driven for `ticks`, returned for the release assertion.
fn state_after(prisoner: EntityId, ticks: u64) -> WorldState {
    let mut state = with_prison_fact(granary_world(&[(1, 300), (2, 300)]), prisoner, Tick::ZERO);
    let registry = needs_production_and_law();
    for _ in 0..ticks {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    state
}

// ------------------------------------------------------------- no double punishment (the AI)

/// A stand-in for the world-ai reviewer: every tick it asks the court about the most recent
/// verdict it can see, exactly as an accepted review proposal would.
///
/// It writes only a `law.review` fact. If the court honoured every review it would punish the
/// same crime again on every tick — which is precisely the bug this trait implementation exists
/// to catch.
#[derive(Clone, Copy, Debug, Default)]
struct ReviewClerk;

impl ReviewClerk {
    const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
        SYSTEM_REVIEW_CLERK,
        Stage::ApplyAcceptedProposals,
        &[StateLens::Narrative],
        &[StateLens::Narrative],
        Cadence::EVERY_TICK,
        SchemaVersion::CURRENT,
        false,
    );
}

impl System for ReviewClerk {
    fn meta(&self) -> &SystemMetaDescriptor {
        &Self::META
    }

    fn run(
        &self,
        cx: &SystemContext<'_>,
        out: &mut ChangeSet,
    ) -> Result<(), world_sim::SystemError> {
        let Some(verdict) = cx
            .state
            .narrative
            .events
            .iter()
            .rev()
            .filter(|event| event.kind().as_str() == EVENT_KIND_VERDICT)
            .find_map(law::Verdict::from_event)
        else {
            return Ok(());
        };
        let review = law::LawReview {
            being: verdict.being,
            crime: verdict.crime,
            at: verdict.crime_tick,
            confidence_bp: BasisPoints::HUNDRED_PERCENT,
        };
        let kind = law::review_kind().map_err(|source| world_sim::SystemError::InvalidChange {
            system: SYSTEM_REVIEW_CLERK,
            detail: source.to_string(),
        })?;
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind, EventActor::System(SYSTEM_REVIEW_CLERK), verdict.being)
                .with_payload(Payload::new(review.to_payload())),
        });
        Ok(())
    }
}

fn review_registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(NeedsSystem::new()),
        Box::new(ProductionSystem::new()),
        Box::new(ReviewClerk),
        Box::new(LawSystem::new()),
    ])
    .expect("the review set is a valid registry")
}

#[test]
fn a_review_of_a_decided_case_never_punishes_it_twice() {
    let mut with_review = town_world(&[(1, 9_500), (2, 300)]);
    let mut without_review = town_world(&[(1, 9_500), (2, 300)]);
    let clerk_registry = review_registry();
    let plain_registry = needs_production_and_law();
    for _ in 0..60 {
        advance_once(&mut with_review, &clerk_registry).expect("the tick runs");
        advance_once(&mut without_review, &plain_registry).expect("the tick runs");
    }

    let reviews = with_review
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == law::EVENT_KIND_REVIEW)
        .count();
    assert!(
        reviews > 0,
        "the clerk must actually have filed reviews, otherwise this proves nothing"
    );

    let reviewed: BTreeSet<u64> = verdicts(&with_review)
        .iter()
        .map(|verdict| verdict.crime_id)
        .collect();
    let plain: BTreeSet<u64> = verdicts(&without_review)
        .iter()
        .map(|verdict| verdict.crime_id)
        .collect();
    assert_eq!(
        reviewed, plain,
        "the review arm must decide exactly the cases the plain arm decided, no more"
    );

    let reviewed_count = verdicts(&with_review).len();
    let plain_count = verdicts(&without_review).len();
    assert_eq!(
        reviewed_count, plain_count,
        "reviews must not multiply verdicts: with={reviewed_count} without={plain_count}"
    );
    assert_eq!(
        with_review.polity.treasury, without_review.polity.treasury,
        "a review must not take a second fine"
    );

    // And no case was decided twice, whichever arm it came from.
    for facts in [&with_review, &without_review] {
        let ids: Vec<u64> = verdicts(facts)
            .iter()
            .map(|verdict| verdict.crime_id)
            .collect();
        let unique: BTreeSet<u64> = ids.iter().copied().collect();
        assert_eq!(ids.len(), unique.len(), "one fact per case: {ids:?}");
    }
}

#[test]
fn one_crime_is_charged_once_per_cooldown() {
    // The court meets the same hungry being every tick for a hundred ticks. The cooldown is
    // what stops that from becoming a hundred verdicts.
    let mut state = town_world(&[(1, 9_500), (2, 300)]);
    let registry = needs_production_and_law();
    for _ in 0..100 {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    let facts = verdicts(&state);
    let assault_verdicts = facts
        .iter()
        .filter(|verdict| verdict.crime == law::Crime::Assault)
        .count();
    assert!(
        assault_verdicts <= 2,
        "one assault cannot produce {assault_verdicts} convictions in a hundred ticks: {facts:?}"
    );
}

// --------------------------------------------------------------------------- determinism

#[test]
fn the_same_world_twice_files_the_same_verdicts() {
    let run = || {
        let mut state = town_world(&[(1, 9_500), (2, 300), (3, 8_500)]);
        let registry = needs_production_and_law();
        for _ in 0..40 {
            advance_once(&mut state, &registry).expect("the tick runs");
        }
        state
    };
    let left = run();
    let right = run();
    assert_eq!(
        world_sim::state_hash(&left),
        world_sim::state_hash(&right),
        "same seed, same world, same hash"
    );
    assert_eq!(
        verdicts(&left)
            .iter()
            .map(|verdict| verdict.crime_id)
            .collect::<Vec<_>>(),
        verdicts(&right)
            .iter()
            .map(|verdict| verdict.crime_id)
            .collect::<Vec<_>>(),
        "and the same case ids"
    );
}

#[test]
fn the_court_is_reproducible_on_one_state() {
    let cause = law::CrimeCause {
        being: being_id(1),
        crime: law::Crime::Assault,
        at: Tick::ZERO,
        severity_bp: BasisPoints::new(9_500),
    };
    let first = law::adjudicate(&cause);
    let second = law::adjudicate(&cause);
    assert_eq!(first, second, "the verdict is a function of the cause");
    assert_eq!(
        first.crime_id,
        law::crime_id_for(being_id(1), law::Crime::Assault, Tick::ZERO),
        "and its id is a function of (being, crime, tick)"
    );
}
