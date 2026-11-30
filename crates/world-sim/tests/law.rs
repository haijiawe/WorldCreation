//! 法律：法庭、判决与复审是否按能力所声称的方式运作。
//!
//! [`crate::law`] 把规则作为纯函数持有，而 [`crate::systems::law_system`] 是
//! 把规则变成事实的系统。它们的单元测试一次钉住一个决定。本文件
//! 钉住能力矩阵所做出的承诺，尺度由
//! [`advance_once`]:
//!
//! * **a verdict is reproducible** — the same world twice gives the same fact log, bit for bit;
//! * **the same crime is punished once** — a second review of a decided case adds no verdict and
//!   takes no second fine, which is the whole of "AI 复核不重复处罚";
//! * **a prisoner produces nothing, and works again once released** — a standing prison fact
//!   把 being 从劳动力中移除，而刑期结束那天它又回来了；
//! * **a starving crowd is not jailed for being hungry** — the crime table needs a victim with
//!   有东西可拿，否则一场饥荒会把整个聚落关进牢里。
//!
//! 其中两个需要粮仓造不出的夹具。一个饥饿的 being 站在谷物上
//! *steals*, and a thief is either fined or excused, never jailed (`adjudicate` in `law.rs`),
//! 所以监禁只可能诞生在没有食物可拿的地方。劳动力测试
//! 因此直接植入判决事实：事实日志是生产读取的接口，
//! 而被测的点是事实存在时生产会做什么。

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
/// 窗口覆盖判决之前的那些 tick，以及 48 释放之后的那个。
const BEFORE_RELEASE: u64 = 37;
const AFTER_RELEASE: u64 = 49;

/// 仅测试用的复审通道的 id：它位于 `ApplyAcceptedProposals` 中，在
/// 法庭之前，那正是真实复审者被接受的 proposal 会落地的地方。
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

/// 一个完全没有市场的聚落：谷物不能被偷，因为根本没有可卖的。
fn town() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// 一个区域和一个没有市场的地点，除了测试添加的 being 之外什么都没有。
fn town_world(beings: &[(u128, i32)]) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 26;
    state.physical = Physical {
        celestial: Default::default(),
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
        cities: std::collections::BTreeMap::new(),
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

/// 一个粮仓：一个地点，一个市场，有谷物可磨，也有饭可显。
fn granary_world(beings: &[(u128, i32)]) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 26;
    state.physical = Physical {
        celestial: Default::default(),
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
        cities: std::collections::BTreeMap::new(),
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

/// 在第一个 tick 之前把一条监禁刑期归入日志，就像法庭本会做的那样。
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

/// 农场市场上有饭，或无人磨面时为零。
fn meal(state: &WorldState) -> i64 {
    state
        .economy
        .markets
        .get(&farm())
        .and_then(|market| market.goods.get(&GoodId::MEAL))
        .map_or(0, |ledger| ledger.stock.get())
}

/// 日志里的判决事实，已解码。
fn verdicts(state: &WorldState) -> Vec<law::Verdict> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == EVENT_KIND_VERDICT)
        .filter_map(law::Verdict::from_event)
        .collect()
}

// ------------------------------------------------------------- 驱动 tick 中的法庭

#[test]
fn a_hungry_being_who_assaults_a_neighbour_is_imprisoned() {
    // 一个挨饿的邻居和一个吃饱的邻居，两者之间没有市场：饥饿的 being 无法
    // 偷窃，于是它转向那个还有东西的人。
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
    // 所有人都挨饿，没人吃饱：没有带东西可拿的受害者，所以没人
    // 被指控。否则十二个饥饿 tick 会让日志塞满袭击判决，并
    // the whole settlement out of production, which is the failure mode `tests/cognition.rs`
    // 在规则太宽时被抓个正着。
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

// --------------------------------------------------------------- 刑期的实践

#[test]
fn a_prisoner_produces_no_meal_while_the_sentence_runs() {
    let prisoner = being_id(1);
    // 两个工人和谷物：二正好是一个磨面批次，所以失去一个工人就意味着
    // 整个批次都失去。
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

/// 一个被驱动 `ticks` 个 tick 的粮仓世界，返回以用于释放断言。
fn state_after(prisoner: EntityId, ticks: u64) -> WorldState {
    let mut state = with_prison_fact(granary_world(&[(1, 300), (2, 300)]), prisoner, Tick::ZERO);
    let registry = needs_production_and_law();
    for _ in 0..ticks {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    state
}

// ------------------------------------------------------------- no double punishment (the AI)

/// 世界-ai 复审者的替身：每个 tick 它都向法庭询问它能看到的最近
/// 一条判决，正如一份被接受的复审 proposal 会做的那样。
///
/// 它只写一条 `law.review` 事实。如果法庭尊重每一次复审，它就会在每个 tick 上再次惩罚
/// 同一个罪行——而这正是这个 trait 实现存在
/// 所要抓的 bug。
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

    // 而且没有任何案件被裁决两次，无论它来自哪个分支。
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
    // 在一百个 tick 里，法庭每个 tick 都遇到同一个饥饿的 being。冷却
    // 正是阻止这件事变成一百条判决的东西。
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
