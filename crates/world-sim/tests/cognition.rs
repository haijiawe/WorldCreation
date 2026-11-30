//! being 的认知：离线决策表、它写下的心智，以及两条
//! 可以为某个 being 发声的通道。
//!
//! 这些测试是 JOB-0009 第一切片的产物证据。受测的主张是
//! narrow and strong: **a world with no model at all still decides what everybody does.** The
//! 决策来自 [`world_sim::cognition::decide_intent`]——冻结状态的纯函数——并且
//! 它通过普通 applier 以一条普通
//! `Mutation::SetBeingIntent`.
//!
//! 这里钉住三个彼此独立的风险：
//!
//! * **The table is walked in order.** Steps 2 to 6 of the frozen table are checked one at a
//!   time, and the pairs that could plausibly be reordered (anchor over hunger, hunger over
//!   exhaustion, exhaustion over belonging) are checked against each other, not in isolation.
//! * **Nobody is decided twice in one tick.** The two failure modes are opposite and both are
//!   彩排：在认知之前落地的模型 proposal 不得在同一
//!   个 tick 内被覆盖，而来自更早 tick 的 intent 也不得永远存活。
//! * **A mind cannot grow without bound.** Ten thousand ticks leave every memory list at or
//!   低于 [`MEMORY_CAP`]，而尸体会保留它挣得的心智，但不新增条目。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, BeingIntent, EntityId, EntityKind, Grams, Stage, SystemId, Tick};
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::{ChangeSet, Mutation};
use world_sim::cognition::{
    AnchorKind, FateAnchor, Goal, HUNGER_FORAGE_THRESHOLD, MEMORY_CAP, Memory, MemoryKind,
    SOCIAL_MIN_ALIVE_AT_LOCATION, SYSTEM_COGNITION, decide_intent, has_food, mood_for,
    neighbours_alive, observe_memory,
};
use world_sim::error::ApplyError;
use world_sim::projection::state_hash;
use world_sim::proposal::SYSTEM_PROPOSAL_INTAKE;
use world_sim::society::population_at;
use world_sim::state::{Being, GoodId, GoodLedger, Location, Market, Physical, Region, WorldState};
use world_sim::systems::CognitionSystem;
use world_sim::{RngScope, System, SystemContext, advance_once, default_registry};

// ------------------------------------------------------------------------ fixtures

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn farm() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn badlands() -> EntityId {
    entity(EntityKind::Location, 2)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// 一个双地点世界：农场的粮仓里有 `larder` 克粮食，市场账上有 `market_grain`
/// 克粮食，还有一处两者皆无的荒地。
///
/// 两个食物来源都是参数，因为冻结规则取两者的并集，而每个来源都必须
/// 被单独证明足够。
fn world_with(market_grain: i64, larder: i64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 11;
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                // R10：容量口径从「两天产量」改成「一年产量」，2,600 的旧值折成 23,725，
                // 座位数因而仍是 325，本文件的 150/400 人场景一字未改。
                food_capacity: Grams::new(23_725),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([
            (
                farm(),
                Location {
                    id: farm(),
                    region: region(),
                    name: "farm".to_owned(),
                    food_stock: Grams::new(larder),
                    food_capacity: Grams::new(23_725),
                    regen_per_tick: Grams::new(1),
                },
            ),
            (
                badlands(),
                Location {
                    id: badlands(),
                    region: region(),
                    name: "badlands".to_owned(),
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::ZERO,
                    regen_per_tick: Grams::ZERO,
                },
            ),
        ]),
        cities: std::collections::BTreeMap::new(),
    };
    let mut market = Market::new(farm());
    market.goods.insert(
        GoodId::GRAIN,
        GoodLedger {
            stock: Grams::new(market_grain),
            ..Default::default()
        },
    );
    state.economy.markets.insert(farm(), market);
    state
}

/// 默认夹具：两处都有食物，因此饥饿的 being 就地采集而不是远行。
fn world() -> WorldState {
    world_with(100, 200)
}

fn add_being(
    state: &mut WorldState,
    counter: u128,
    location: EntityId,
    hunger: i32,
    energy: i32,
) -> EntityId {
    let id = being_id(counter);
    state.society.beings.insert(
        id,
        Being {
            id,
            name: format!("being {counter}"),
            location,
            hunger: BasisPoints::new(hunger),
            energy: BasisPoints::new(energy),
            alive: true,
        },
    );
    id
}

fn kill(state: &mut WorldState, id: EntityId) {
    let record = state.society.beings.get_mut(&id).expect("a being to kill");
    record.alive = false;
}

fn set_goal(state: &mut WorldState, id: EntityId, goal: Goal) {
    state.narrative.minds.entry(id).or_default().goal = goal;
}

fn file_anchor(state: &mut WorldState, tick: Tick, anchor: FateAnchor) {
    state
        .narrative
        .anchors
        .entry(tick)
        .or_default()
        .push(anchor);
}

fn run_cognition(state: &WorldState) -> ChangeSet {
    let mut changes = ChangeSet::new();
    CognitionSystem::new()
        .run(
            &SystemContext {
                state,
                tick: state.meta.tick,
                rng: RngScope::new(state.meta.world_seed, SYSTEM_COGNITION, state.meta.tick),
                events: &[],
            },
            &mut changes,
        )
        .expect("the cognition system runs");
    changes
}

fn apply_as(state: &mut WorldState, changes: &ChangeSet, system: SystemId, stage: Stage) {
    let context = ApplyContext::new(state.meta.tick, system, stage);
    apply(state, changes, &context).expect("the applier accepts the change set");
}

fn apply_cognition(state: &mut WorldState, changes: &ChangeSet) {
    apply_as(state, changes, SYSTEM_COGNITION, Stage::DecideLocal);
}

fn apply_intake(state: &mut WorldState, changes: &ChangeSet) {
    apply_as(
        state,
        changes,
        SYSTEM_PROPOSAL_INTAKE,
        Stage::ValidateInputs,
    );
}

fn intent_of(state: &WorldState, id: EntityId) -> BeingIntent {
    state.society.intent_of(id)
}

fn intent_text(state: &WorldState) -> String {
    state
        .society
        .intents
        .iter()
        .map(|(id, intent)| format!("{}={}", id.raw(), intent.as_str()))
        .collect::<Vec<_>>()
        .join(",")
}

/// 只数饿死：R18 起默认自然死亡是命理寿元，夹具里未经登记的老年龄人口
/// 可能在命限到点时死去；那不属于本测试要守的“不能在路上饿死”。
fn hunger_death_count(state: &WorldState) -> u64 {
    let count = state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == world_sim::death::EVENT_KIND_DEATH_CAUSE)
        .filter(|event| {
            event
                .payload()
                .as_bytes()
                .first()
                .is_some_and(|code| *code == world_sim::death::DeathCause::Hunger.code())
        })
        .count();
    u64::try_from(count).expect("hunger death count fits in u64")
}

// ------------------------------------------------------------- 决策表

#[test]
fn the_decision_table_is_walked_in_order() {
    let mut state = world();
    let content = add_being(&mut state, 1, farm(), 1_000, 9_000);
    let hungry_at_farm = add_being(&mut state, 2, farm(), 9_000, 9_000);
    let hungry_at_badlands = add_being(&mut state, 3, badlands(), 9_000, 9_000);
    let exhausted = add_being(&mut state, 4, farm(), 1_000, 2_000);
    let corpse = add_being(&mut state, 5, badlands(), 10_000, 0);
    kill(&mut state, corpse);

    // 第 1 步：根本不是一个 being。
    assert_eq!(
        decide_intent(&state, being_id(999), Tick::ZERO),
        BeingIntent::Idle,
        "a being that does not exist has nothing to decide"
    );
    assert_eq!(
        decide_intent(&state, corpse, Tick::ZERO),
        BeingIntent::Idle,
        "a corpse decides nothing even though it is starving"
    );
    // Step 3 / step 4: hunger first, then whether the location can feed it.
    assert_eq!(
        decide_intent(&state, hungry_at_farm, Tick::ZERO),
        BeingIntent::Forage
    );
    assert_eq!(
        decide_intent(&state, hungry_at_badlands, Tick::ZERO),
        BeingIntent::Move
    );
    // 第 5 步：吃饱但力竭的 being 休息。
    assert_eq!(
        decide_intent(&state, exhausted, Tick::ZERO),
        BeingIntent::Rest
    );
    // 第 7 步：无任何规则适用。
    assert_eq!(
        decide_intent(&state, content, Tick::ZERO),
        BeingIntent::Idle
    );
}

#[test]
fn an_anchor_outranks_the_body() {
    // 这里每个 being 都在挨饿、力竭，并站在荒地上：若没有锚定，
    // 它们每一个都会决定 `Move`。锚定是它们中任何一个做出别的选择的唯一原因。
    let mut state = world_with(0, 0);
    let doom = add_being(&mut state, 1, badlands(), 10_000, 0);
    let rise = add_being(&mut state, 2, badlands(), 10_000, 0);
    let turn = add_being(&mut state, 3, badlands(), 10_000, 0);
    let tick = Tick::new(5);
    file_anchor(
        &mut state,
        tick,
        FateAnchor::new(doom, AnchorKind::Doom, "the fall"),
    );
    file_anchor(
        &mut state,
        tick,
        FateAnchor::new(rise, AnchorKind::Rise, "the climb"),
    );
    file_anchor(
        &mut state,
        tick,
        FateAnchor::new(turn, AnchorKind::TurningPoint, "the crossing"),
    );

    assert_eq!(decide_intent(&state, doom, tick), BeingIntent::Rest);
    assert_eq!(decide_intent(&state, rise, tick), BeingIntent::Move);
    assert_eq!(decide_intent(&state, turn, tick), BeingIntent::Socialize);
    // 锚定是按某个 tick 归档的，而不是永久的：就在下一个 tick，躯体又回到
    // charge.
    assert_eq!(
        decide_intent(&state, doom, tick.next()),
        BeingIntent::Move,
        "an anchor must not outlive the tick it is filed against"
    );
}

#[test]
fn hunger_outranks_exhaustion() {
    let mut state = world();
    let id = add_being(&mut state, 1, farm(), 9_000, 0);
    set_goal(&mut state, id, Goal::Belong);
    assert_eq!(
        decide_intent(&state, id, Tick::ZERO),
        BeingIntent::Forage,
        "the hunger step comes before the exhaustion step, so eating wins"
    );
}

#[test]
fn exhaustion_outranks_belonging() {
    let mut state = world();
    let id = add_being(&mut state, 1, farm(), 1_000, 2_000);
    add_being(&mut state, 2, farm(), 1_000, 9_000);
    add_being(&mut state, 3, farm(), 1_000, 9_000);
    set_goal(&mut state, id, Goal::Belong);
    assert_eq!(
        decide_intent(&state, id, Tick::ZERO),
        BeingIntent::Rest,
        "a being at the energy floor rests even when it would rather socialise"
    );
}

/// 一个饥饿到 hunger_bp 的人要吃多少克谷子才饱（用来算「够不够这一顿」的门槛）。
fn meal_in_grams(hunger_bp: i32) -> i64 {
    world_sim::economy::grams_to_satiate(GoodId::GRAIN, BasisPoints::new(hunger_bp)).get()
}

/// R6 把判据从「有没有」改成「够不够这一顿」，所以下面四条**换了命题**，不是放松断言：
/// 以前「1 克也算有饭」被当成正确，正是设计文档 §2.7 第 3 条点名的缺陷——它让一个吃不饱的
/// 人拿到 Forage，而 Forage 每 tick 只降 20 bp 饥饿，追不上就饿死，日志上却显示「他有粮」。
/// R9 之后这条测试量的是**新的边界**，不是放松断言。
///
/// 单次进食上限 `MAX_EAT_GRAMS` 从五公斤收到一公斤，而 `grams_to_satiate` 本来就把结果钳在
/// 这个上限上，于是「一顿要吃几个单位」在新口径下恒为 1——库存在整数公斤上再也凑不出
/// 「不够一顿」的正数。一公斤口粮/谷物**就是**一顿（现实里一人一餐主粮 0.5 公斤），所以这里
/// 断言的是：一个单位足以被认成饭，少于此只有空账本那一种情况（见
/// `neither_source_means_no_food`）。
#[test]
fn one_unit_on_the_ledger_is_a_meal_under_the_one_kilogram_cap() {
    let mut state = world_with(1, 0);
    let id = add_being(&mut state, 1, farm(), 9_000, 9_000);
    assert_eq!(
        meal_in_grams(9_000),
        1,
        "前提：单次上限一公斤，所以一顿就是吃完上限"
    );
    assert!(has_food(&state, farm()), "一公斤是一顿，够就该算有饭吃");
    assert_eq!(decide_intent(&state, id, Tick::ZERO), BeingIntent::Forage);
}

#[test]
fn a_full_meal_on_the_ledger_counts_as_food() {
    let mut state = world_with(meal_in_grams(9_000), 0);
    let id = add_being(&mut state, 1, farm(), 9_000, 9_000);
    assert!(has_food(&state, farm()), "够吃一顿就该算有饭吃");
    assert_eq!(decide_intent(&state, id, Tick::ZERO), BeingIntent::Forage);
}

#[test]
fn a_full_meal_in_the_larder_counts_as_food() {
    let mut state = world_with(0, meal_in_grams(9_000));
    let id = add_being(&mut state, 1, farm(), 9_000, 9_000);
    assert!(has_food(&state, farm()), "本地存粮够吃一顿也算有饭吃");
    assert_eq!(decide_intent(&state, id, Tick::ZERO), BeingIntent::Forage);
}

/// 同 [`one_unit_on_the_ledger_is_a_meal_under_the_one_kilogram_cap`]，量的是仓里那一份。
#[test]
fn one_unit_in_the_larder_is_a_meal_under_the_one_kilogram_cap() {
    let mut state = world_with(0, 1);
    let id = add_being(&mut state, 1, farm(), 9_000, 9_000);
    assert_eq!(meal_in_grams(9_000), 1, "前提：一顿就是吃完上限");
    assert!(has_food(&state, farm()), "一公斤同样够一顿");
    assert_eq!(decide_intent(&state, id, Tick::ZERO), BeingIntent::Forage);
}

#[test]
fn neither_source_means_no_food() {
    let mut state = world_with(0, 0);
    let id = add_being(
        &mut state,
        1,
        badlands(),
        HUNGER_FORAGE_THRESHOLD.get(),
        9_000,
    );
    assert!(!has_food(&state, badlands()));
    assert!(!has_food(&state, farm()));
    assert_eq!(
        decide_intent(&state, id, Tick::ZERO),
        BeingIntent::Move,
        "hunger at the threshold on barren ground is a reason to walk"
    );
}

#[test]
fn decide_intent_is_pure() {
    let mut state = world();
    let hungry = add_being(&mut state, 1, badlands(), 9_000, 9_000);
    set_goal(&mut state, hungry, Goal::Belong);
    add_being(&mut state, 2, badlands(), 1_000, 9_000);
    let before = state.clone();

    for _ in 0..3 {
        assert_eq!(
            decide_intent(&state, hungry, Tick::new(4)),
            BeingIntent::Move
        );
    }
    assert_eq!(state, before, "deciding must not touch the state it reads");
}

// ---------------------------------------------------- 产物证据：完全没有模型

#[test]
fn the_world_keeps_deciding_without_a_model() {
    // 本测试中从不写入任何 proposal：唯一写 `SetBeingIntent` 的是
    // 认知系统，而它属于出货注册表的一部分。
    let mut state = world();
    for counter in 1..=8u128 {
        let location = if counter % 2 == 0 { farm() } else { badlands() };
        let hunger = 1_000 + i32::try_from(counter).expect("small") * 1_000;
        let energy = 9_000 - i32::try_from(counter).expect("small") * 700;
        add_being(&mut state, counter, location, hunger, energy);
    }
    let registry = default_registry().expect("the shipped registry builds");

    let mut per_tick: Vec<Vec<BeingIntent>> = Vec::new();
    for _ in 0..200u64 {
        advance_once(&mut state, &registry).expect("a tick");
        let line = state
            .society
            .beings
            .keys()
            .map(|id| state.society.intent_of(*id))
            .collect();
        per_tick.push(line);
    }

    let decided = per_tick
        .iter()
        .flatten()
        .filter(|intent| **intent != BeingIntent::Idle)
        .count();
    assert!(
        decided > 0,
        "an offline world must still decide intents, but every intent stayed idle"
    );

    let shapes: BTreeSet<Vec<u8>> = per_tick
        .iter()
        .map(|line| line.iter().map(|intent| intent.code()).collect())
        .collect();
    assert!(
        shapes.len() >= 3,
        "the intent distribution must vary across ticks, but only {} distinct shapes appeared",
        shapes.len()
    );

    let mut histogram = BTreeMap::new();
    for intent in per_tick.iter().flatten() {
        *histogram.entry(intent.as_str()).or_insert(0u32) += 1;
    }
    println!(
        "offline decisions over 200 ticks: {decided} non-idle, shapes={} histogram={histogram:?}",
        shapes.len()
    );
}

#[test]
fn a_hungry_crowd_migrates_into_the_room_the_granary_has() {
    // The JOB-0008 population fixture, run on the *shipped* registry. The granary's land holds
    // 2,600 克常存收成按每人十六克算，可容纳 162 个 being；拥挤
    // here is 150, which fits, because this test is about *deciding to walk* and not about what
    // 在土地耗尽时发生。这个上限在下面有它自己的测试
    // (`a_crowd_never_stands_above_the_ceiling_of_its_land`), pinned after JOB-0066 found that
    // 走向食物的行走与为其供给的迁徙都从未参考过它：那个粮仓当时用的是
    // to be overrun to 2.5 times its capacity with `dead=0`.
    let mut state = world_with(4_000, 4_000);
    for counter in 1..=150u128 {
        let id = being_id(counter);
        let (location, hunger) = if counter <= 50 {
            (farm(), 1_000)
        } else {
            (badlands(), 9_000)
        };
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    let registry = default_registry().expect("the shipped registry builds");
    for _ in 0..400u64 {
        advance_once(&mut state, &registry).expect("a tick");
    }

    let seats = world_sim::systems::population_system::capacity_for(Grams::new(23_725));
    assert!(
        u64::from(population_at(&state, farm())) <= u64::from(seats),
        "the crowd must fit: {seats} seats, {} standing there",
        population_at(&state, farm())
    );
    assert_eq!(
        population_at(&state, badlands()),
        0,
        "the barren site must be empty once cognition can decide to leave it"
    );
    assert_eq!(
        u64::from(population_at(&state, farm())),
        u64::from(world_sim::society::population_total(&state)),
        "everybody who is still alive must be standing where the food is"
    );
    assert_eq!(
        hunger_death_count(&state),
        0,
        "a crowd that fits the granary must not starve on the way to it"
    );
}

#[test]
fn a_crowd_never_stands_above_the_ceiling_of_its_land() {
    // JOB-0066。粮仓容量为 162，而这个夹具把 400 个饥饿的人放到地图上，所以
    // 从算术上看地图已经过满。对一份过满的地图，针对
    // 容量规则只有一种正确行为：任何地点容纳的活体 being 都不超过其土地可容纳的数量。
    // 修复之前，404 个幸存者全都站在容纳 162 个的山谷里，人口普查报告
    // 世界人口的 88.9% 集中在一处，因为走向食物按原始储量给地点排序，
    // 而为其供给的迁徙只挑第一个尚有容量的邻居。
    let mut state = world_with(4_000, 4_000);
    // 该夹具自己摆放人群，因此起始地图在规则被
    // 要求维持合法之前就必须合法：荒地拿到可容纳 375 的土地。农场保持 162。
    if let Some(record) = state.physical.regions.get_mut(&region()) {
        record.food_capacity = Grams::new(91_250);
    }
    if let Some(record) = state.physical.locations.get_mut(&badlands()) {
        record.food_capacity = Grams::new(54_750);
    }
    for counter in 1..=400u128 {
        let id = being_id(counter);
        let (location, hunger) = if counter <= 100 {
            (farm(), 1_000)
        } else {
            (badlands(), 9_000)
        };
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    let registry = default_registry().expect("the shipped registry builds");
    for _ in 0..400u64 {
        advance_once(&mut state, &registry).expect("a tick");
        for (location_id, location) in &state.physical.locations {
            let seats = world_sim::systems::population_system::capacity_for(location.food_capacity);
            assert!(
                population_at(&state, *location_id) <= seats,
                "{} held {} beings against a ceiling of {seats} at tick {}",
                location.name,
                population_at(&state, *location_id),
                state.meta.tick.get()
            );
        }
    }
}

// ------------------------------------------------------- 产物证据：确定性

#[test]
fn two_runs_of_the_same_seed_agree_on_every_tick() {
    let build = || {
        let mut state = world();
        for counter in 1..=6u128 {
            let location = if counter % 3 == 0 { badlands() } else { farm() };
            add_being(&mut state, counter, location, 2_000, 6_000);
        }
        state
    };
    let registry = default_registry().expect("the shipped registry builds");

    let mut left = build();
    let mut right = build();
    for tick in 0..200u64 {
        advance_once(&mut left, &registry).expect("a tick");
        advance_once(&mut right, &registry).expect("a tick");
        assert_eq!(
            state_hash(&left),
            state_hash(&right),
            "the same seed must produce the same world at tick {tick}"
        );
        assert_eq!(
            intent_text(&left),
            intent_text(&right),
            "the same seed must produce the same intents at tick {tick}"
        );
    }
}

// --------------------------------------------------- 产物证据：有界内存

#[test]
fn ten_thousand_ticks_keep_every_mind_under_the_cap() {
    let mut state = world();
    let hungry = add_being(&mut state, 1, badlands(), 9_000, 9_000);
    let content = add_being(&mut state, 2, farm(), 1_000, 9_000);
    let exhausted = add_being(&mut state, 3, farm(), 1_000, 1_000);
    let beings = vec![hungry, content, exhausted];

    for _ in 0..10_000u64 {
        let changes = run_cognition(&state);
        apply_cognition(&mut state, &changes);
        state.meta.tick = state.meta.tick.checked_next().expect("tick has room");
    }

    for id in &beings {
        let mind = state
            .narrative
            .minds
            .get(id)
            .expect("a decided being has a mind");
        assert!(
            mind.memory_count() <= MEMORY_CAP,
            "being {id} kept {} memories, above the cap of {MEMORY_CAP}",
            mind.memory_count()
        );
        assert_eq!(
            mind.memory_count(),
            MEMORY_CAP,
            "after ten thousand ticks the log must be full, not empty"
        );
        assert_eq!(
            mind.latest().expect("a full log has a head").tick,
            Tick::new(9_999),
            "the newest memory must be the tick just decided"
        );
    }
    assert_eq!(
        state.narrative.minds.len(),
        beings.len(),
        "the mind map must track the beings that have one, not grow per tick"
    );
    for id in state.narrative.minds.keys() {
        assert!(
            state.society.beings.contains_key(id),
            "a mind without a being would be unbounded growth"
        );
    }
}

// -------------------------------------------------------------------- 情绪计量表

#[test]
fn the_mood_meters_follow_the_body_and_the_crowd() {
    let mut state = world();
    let subject = add_being(&mut state, 1, farm(), 3_000, 9_000);
    add_being(&mut state, 2, farm(), 1_000, 9_000);
    add_being(&mut state, 3, farm(), 1_000, 9_000);

    let mood = mood_for(&state, subject, Goal::Survive);
    assert_eq!(
        mood.satiety,
        BasisPoints::new(7_000),
        "satiety is 10000 - hunger"
    );
    assert_eq!(
        mood.safety,
        BasisPoints::new(5_000),
        "two neighbours at 2500 each fill half the safety meter"
    );
    assert_eq!(
        mood.belonging,
        BasisPoints::ZERO,
        "a being without the belonging goal does not feel it"
    );

    let belonging = mood_for(&state, subject, Goal::Belong);
    assert_eq!(
        belonging.belonging,
        BasisPoints::HUNDRED_PERCENT,
        "the belonging goal with company fills the meter"
    );

    // 六个邻居的人群让安全感饱和，而不是溢出。
    for counter in 4..=9u128 {
        add_being(&mut state, counter, farm(), 1_000, 9_000);
    }
    assert_eq!(neighbours_alive(&state, subject), 8);
    assert_eq!(
        mood_for(&state, subject, Goal::Survive).safety,
        BasisPoints::HUNDRED_PERCENT,
        "safety saturates at four neighbours"
    );

    // 独自待在荒地：没有安全感，没有归属感，而饱足仍随身体变化。
    let lonely = add_being(&mut state, 10, badlands(), 10_000, 9_000);
    let alone = mood_for(&state, lonely, Goal::Belong);
    assert_eq!(alone.safety, BasisPoints::ZERO);
    assert_eq!(alone.belonging, BasisPoints::ZERO);
    assert_eq!(alone.satiety, BasisPoints::ZERO);
}

#[test]
fn belonging_needs_both_the_goal_and_the_company() {
    let mut state = world();
    let subject = add_being(&mut state, 1, farm(), 1_000, 9_000);
    add_being(&mut state, 2, farm(), 1_000, 9_000);
    assert!(
        world_sim::cognition::alive_count_at(&state, farm()) >= SOCIAL_MIN_ALIVE_AT_LOCATION,
        "the fixture must have the company first"
    );
    set_goal(&mut state, subject, Goal::Belong);
    assert_eq!(
        decide_intent(&state, subject, Tick::ZERO),
        BeingIntent::Socialize
    );

    // 同样的同伴，不同的目标：没有社交。
    set_goal(&mut state, subject, Goal::Prosper);
    assert_eq!(
        decide_intent(&state, subject, Tick::ZERO),
        BeingIntent::Idle
    );

    // 同样的目标，没有同伴：也没有社交。
    let mut alone = world();
    let lonely = add_being(&mut alone, 1, badlands(), 1_000, 9_000);
    set_goal(&mut alone, lonely, Goal::Belong);
    assert_eq!(decide_intent(&alone, lonely, Tick::ZERO), BeingIntent::Idle);
}

// ------------------------------------------- 一个 tick 出错的两条路径

#[test]
fn a_landed_model_proposal_survives_the_cognition_pass() {
    // 本批次中模型离线，但它将来要用的通道已经可用：
    // 入口在落地时会盖戳决策账本，因此认知会认为该 being 已被代言，
    // 从而不介入。
    let mut state = world();
    let id = add_being(&mut state, 1, badlands(), 9_000, 9_000);
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingIntent {
        id,
        intent: BeingIntent::Socialize,
    });
    apply_intake(&mut state, &changes);
    assert_eq!(intent_of(&state, id), BeingIntent::Socialize);
    assert_eq!(state.society.intent_decided_at(id), Some(Tick::ZERO));

    let cognition = run_cognition(&state);
    assert!(
        cognition.is_empty(),
        "cognition must not overwrite an intent that was already decided this tick, but it \
         proposed {cognition:?}"
    );
    apply_cognition(&mut state, &cognition);
    assert_eq!(
        intent_of(&state, id),
        BeingIntent::Socialize,
        "the model's intent must survive the tick it landed in"
    );
}

#[test]
fn a_stale_intent_is_replaced_on_the_next_tick() {
    let mut state = world();
    let id = add_being(&mut state, 1, badlands(), 9_000, 9_000);
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingIntent {
        id,
        intent: BeingIntent::Socialize,
    });
    apply_intake(&mut state, &changes);

    state.meta.tick = Tick::new(1);
    let cognition = run_cognition(&state);
    assert!(
        !cognition.is_empty(),
        "an intent from an earlier tick must not freeze the being for good"
    );
    apply_cognition(&mut state, &cognition);
    assert_eq!(
        intent_of(&state, id),
        BeingIntent::Move,
        "the fresh decision replaces the stale one"
    );
    assert_eq!(state.society.intent_decided_at(id), Some(Tick::new(1)));
}

#[test]
fn only_the_intake_and_cognition_channels_may_speak_for_a_being() {
    let mut state = world();
    let id = add_being(&mut state, 1, farm(), 1_000, 9_000);
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingIntent {
        id,
        intent: BeingIntent::Rest,
    });

    // 已注册但不是认知系统的系统不得写 intents。
    let intruder = ApplyContext::new(state.meta.tick, SystemId::new(7), Stage::ResolveDomains);
    match apply(&mut state, &changes, &intruder) {
        Err(ApplyError::UnexpectedSystem { expected, found }) => {
            assert_eq!(expected, SYSTEM_PROPOSAL_INTAKE);
            assert_eq!(found, SystemId::new(7));
        }
        other => panic!("a non-cognition system must be refused, got {other:?}"),
    }

    // 契约点名的两条通道都被接受。
    apply_intake(&mut state, &changes);
    let mut second = ChangeSet::new();
    second.push(Mutation::SetBeingIntent {
        id,
        intent: BeingIntent::Forage,
    });
    apply_cognition(&mut state, &second);
    assert_eq!(intent_of(&state, id), BeingIntent::Forage);
}

#[test]
fn landing_an_intent_stamps_the_decision_ledger() {
    let mut state = world();
    let id = add_being(&mut state, 1, badlands(), 9_000, 9_000);
    state.meta.tick = Tick::new(3);
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingIntent {
        id,
        intent: BeingIntent::Rest,
    });
    apply_intake(&mut state, &changes);
    assert_eq!(
        state.society.intent_decided_at(id),
        Some(Tick::new(3)),
        "the channel that lands the intent also records when it was decided"
    );

    state.meta.tick = Tick::new(4);
    let cognition = run_cognition(&state);
    apply_cognition(&mut state, &cognition);
    assert_eq!(
        state.society.intent_decided_at(id),
        Some(Tick::new(4)),
        "the cognition channel stamps the ledger too"
    );
}

// ------------------------------------------------------------------ 心智写入

fn one(mutation: Mutation) -> ChangeSet {
    let mut changes = ChangeSet::new();
    changes.push(mutation);
    changes
}

fn mind_of(state: &WorldState, id: EntityId) -> Option<&world_sim::cognition::Mind> {
    state.narrative.minds.get(&id)
}

#[test]
fn a_mind_goal_lands_on_a_living_being() {
    let mut state = world();
    let id = add_being(&mut state, 1, farm(), 1_000, 9_000);
    apply_cognition(
        &mut state,
        &one(Mutation::SetMindGoal {
            id,
            goal: Goal::SeekMeaning,
        }),
    );
    let mind = mind_of(&state, id).expect("the goal creates the mind");
    assert_eq!(mind.goal, Goal::SeekMeaning);
    assert_eq!(mind.memory_count(), 0, "a goal alone records nothing");
    assert_eq!(
        mind.mood.satiety,
        BasisPoints::new(9_000),
        "landing a mind write refreshes the mood from the body it belongs to"
    );
}

#[test]
fn a_goal_for_an_unknown_being_is_refused() {
    let mut state = world();
    let id = being_id(99);
    let context = ApplyContext::new(state.meta.tick, SYSTEM_COGNITION, Stage::DecideLocal);
    match apply(
        &mut state,
        &one(Mutation::SetMindGoal {
            id,
            goal: Goal::Belong,
        }),
        &context,
    ) {
        Err(ApplyError::UnknownEntity {
            aggregate,
            id: found,
        }) => {
            assert_eq!(aggregate, "being");
            assert_eq!(found, id);
        }
        other => panic!("a goal for a being that does not exist must be refused, got {other:?}"),
    }
    assert!(state.narrative.minds.is_empty());
}

#[test]
fn a_goal_for_a_dead_being_is_refused() {
    let mut state = world();
    let id = add_being(&mut state, 1, farm(), 1_000, 9_000);
    kill(&mut state, id);
    let context = ApplyContext::new(state.meta.tick, SYSTEM_COGNITION, Stage::DecideLocal);
    match apply(
        &mut state,
        &one(Mutation::SetMindGoal {
            id,
            goal: Goal::Belong,
        }),
        &context,
    ) {
        Err(ApplyError::NotAlive {
            aggregate,
            id: found,
        }) => {
            assert_eq!(aggregate, "being");
            assert_eq!(found, id);
        }
        other => panic!("a dead being must be refused with NotAlive, got {other:?}"),
    }
}

#[test]
fn a_memory_lands_and_the_cap_drops_the_oldest() {
    let mut state = world();
    let id = add_being(&mut state, 1, farm(), 1_000, 9_000);
    let overflow = u64::try_from(MEMORY_CAP).expect("small") + 8;
    for tick in 0..overflow {
        apply_cognition(
            &mut state,
            &one(Mutation::PushMemory {
                id,
                memory: Memory::new(Tick::new(tick), MemoryKind::Rested, BasisPoints::new(10)),
            }),
        );
    }
    let mind = mind_of(&state, id).expect("the memories create the mind");
    assert_eq!(mind.memory_count(), MEMORY_CAP);
    let first = mind
        .memories
        .front()
        .expect("a capped log still has a front");
    let last = mind.latest().expect("a capped log still has a back");
    assert_eq!(
        first.tick,
        Tick::new(overflow - u64::try_from(MEMORY_CAP).expect("small")),
        "the log drops from the front, so the oldest survivor is eight ticks in"
    );
    assert_eq!(last.tick, Tick::new(overflow - 1));
}

#[test]
fn a_memory_for_an_unknown_being_is_refused() {
    let mut state = world();
    let id = being_id(99);
    let context = ApplyContext::new(state.meta.tick, SYSTEM_COGNITION, Stage::DecideLocal);
    match apply(
        &mut state,
        &one(Mutation::PushMemory {
            id,
            memory: Memory::new(Tick::ZERO, MemoryKind::Moved, BasisPoints::new(1)),
        }),
        &context,
    ) {
        Err(ApplyError::UnknownEntity {
            aggregate,
            id: found,
        }) => {
            assert_eq!(aggregate, "being");
            assert_eq!(found, id);
        }
        other => panic!("a memory for a being that does not exist must be refused, got {other:?}"),
    }
}

#[test]
fn a_memory_for_a_dead_being_is_refused() {
    let mut state = world();
    let id = add_being(&mut state, 1, farm(), 1_000, 9_000);
    kill(&mut state, id);
    let context = ApplyContext::new(state.meta.tick, SYSTEM_COGNITION, Stage::DecideLocal);
    match apply(
        &mut state,
        &one(Mutation::PushMemory {
            id,
            memory: Memory::new(Tick::ZERO, MemoryKind::Met, BasisPoints::new(1)),
        }),
        &context,
    ) {
        Err(ApplyError::NotAlive { aggregate, .. }) => assert_eq!(aggregate, "being"),
        other => panic!("a dead being must be refused with NotAlive, got {other:?}"),
    }
    assert!(
        mind_of(&state, id).is_none(),
        "a refused write must not create a mind"
    );
}

#[test]
fn a_memory_with_impossible_salience_is_refused() {
    let mut state = world();
    let id = add_being(&mut state, 1, farm(), 1_000, 9_000);
    let context = ApplyContext::new(state.meta.tick, SYSTEM_COGNITION, Stage::DecideLocal);
    match apply(
        &mut state,
        &one(Mutation::PushMemory {
            id,
            memory: Memory::new(Tick::ZERO, MemoryKind::FateAnchor, BasisPoints::new(10_001)),
        }),
        &context,
    ) {
        Err(ApplyError::ValueOutOfRange { field, value, .. }) => {
            assert_eq!(field, "salience");
            assert_eq!(value, 10_001);
        }
        other => panic!("salience above one hundred percent must be refused, got {other:?}"),
    }
}

#[test]
fn a_dead_being_keeps_its_mind_but_gains_no_memories() {
    let mut state = world();
    let id = add_being(&mut state, 1, farm(), 1_000, 9_000);
    apply_cognition(
        &mut state,
        &one(Mutation::PushMemory {
            id,
            memory: Memory::new(Tick::ZERO, MemoryKind::Ate, BasisPoints::new(500)),
        }),
    );
    kill(&mut state, id);

    // 认知对尸体不做任何决定。
    assert!(run_cognition(&state).is_empty());
    // 它挣得的心智仍在：死亡使 being 停下，但不会抹除它。
    let mind = mind_of(&state, id).expect("a dead being keeps its mind");
    assert_eq!(mind.memory_count(), 1);
}

#[test]
fn the_observation_step_records_at_most_one_memory_per_tick() {
    // 该 being 被给予的 intent 就是它记住的内容，而锚定情形优先于
    // 其他一切，因此日志具有稳定且有据可查的优先级。
    let mut state = world();
    let hungry = add_being(&mut state, 1, badlands(), 9_000, 9_000);
    let recorded = observe_memory(&state, hungry, Tick::ZERO, BeingIntent::Move)
        .expect("a starving being remembers starving");
    assert_eq!(recorded.kind, MemoryKind::Starved);
    assert_eq!(recorded.salience, BasisPoints::new(9_000));

    // 锚定优先于身体：同一个挨饿的 being 记住的反而是那个转折点。
    let tick = Tick::new(2);
    file_anchor(
        &mut state,
        tick,
        FateAnchor::new(hungry, AnchorKind::TurningPoint, "the crossing"),
    );
    let anchored = observe_memory(&state, hungry, tick, BeingIntent::Socialize)
        .expect("an anchored tick is remembered");
    assert_eq!(anchored.kind, MemoryKind::FateAnchor);
    assert_eq!(anchored.salience, BasisPoints::HUNDRED_PERCENT);
    assert_eq!(anchored.tick, tick);

    // 一个吃饱、疲惫、平平无奇的 being 仍会记下这次休息。
    let calm = add_being(&mut state, 2, farm(), 2_500, 9_000);
    let rested = observe_memory(&state, calm, Tick::ZERO, BeingIntent::Rest)
        .expect("a rest is worth remembering");
    assert_eq!(rested.kind, MemoryKind::Rested);
}
