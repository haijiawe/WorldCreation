//! 人口：出生、出生对应的粮食，以及把两者绑定在一起的守恒恒等式。
//!
//! 本切片只增加了一种不靠饥饿改变人口的方式，因此
//! 每个 tick 都值得检查的不变量，是一条记账不变量：
//!
//! ```text
//! initial_alive + births - deaths == population_total(state)
//! ```
//!
//! Deaths are counted from the record (`Being::alive == false`), not from the difference, so the
//! 恒等式是可证伪的：一次从未真正落地的出生、一次未被记录的死亡，或一个
//! 被发放两次的 id，都会打破它。出生数从记录集合中数出，而该集合只增
//! ([`world_sim::state::Society::beings`] keeps the dead), so "records now minus records at the
//! 与 `start` 之差正好就是其间发放的 id 数量。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Stage, SystemId, Tick};
use world_sim::System;
use world_sim::applier::{ApplyContext, apply};
use world_sim::birth;
use world_sim::change::{ChangeSet, Mutation};
use world_sim::error::ApplyError;
use world_sim::projection::state_hash;
use world_sim::society::{
    FACTION_FORMATION_POPULATION, MAX_FACTIONS, being_id_after, next_being_id, population_at,
    population_total,
};
use world_sim::state::{Being, GoodId, Location, Physical, Region, WorldState};
use world_sim::systems::PopulationSystem;
use world_sim::systems::population_system::{
    GRAIN_CAPACITY_PER_RESIDENT, GRAIN_PER_NEW_BEING, MAX_BIRTHS_PER_LOCATION_PER_RUN,
};

/// 人口切片编写时对标的十四个系统，不含 JOB-0009 的增补。
///
/// The two tests below (`the_conservation_identity_holds_on_every_tick`,
/// `the_beings_map_only_ever_grows`) prove the **death path** of JOB-0008: a crowd on barren
/// 荒地会因无人决定离开而挨饿。JOB-0009 的 `CognitionSystem` 会合法地
/// 改变那个世界——本地没有食物的饥饿 being 现在会决定 `Move`，`MovementSystem`
/// walks it to the granary, and it eats instead of dying (measured on the same fixture:
/// `records=404 alive=404 dead=0 at_farm=404 at_badlands=0`). The starvation invariant still
/// 仍然成立，但已无法通过出货注册表观察到，因此这两个测试钉住的是
/// the population slice **in isolation** and the shipped-registry behaviour (the migration) is
/// pinned by `tests/cognition.rs::a_hungry_crowd_migrates_instead_of_starving`.
///
/// 这里刻意用完整的 JOB-0008 集合，而不是亲手挑选的子集：要点是
/// that the *slice* still starves, including the needs system that does the killing and the
/// 供养农场的经济。
fn population_slice_registry() -> world_sim::SystemRegistry {
    use world_sim::systems::{
        AgricultureSystem, CalendarSystem, CivilizationStageSystem, ConsumptionSystem,
        ContactSystem, FactionSystem, MarketSystem, MovementSystem, NarrativeSystem, NeedsSystem,
        ProductionSystem, ResourceSystem, TechnologySystem,
    };
    world_sim::SystemRegistry::new(vec![
        Box::new(CalendarSystem::new()),
        Box::new(NeedsSystem::new()),
        Box::new(MovementSystem::new()),
        Box::new(ResourceSystem::new()),
        Box::new(ContactSystem::new()),
        Box::new(NarrativeSystem::new()),
        Box::new(AgricultureSystem::new()),
        Box::new(ProductionSystem::new()),
        Box::new(ConsumptionSystem::new()),
        Box::new(MarketSystem::new()),
        Box::new(PopulationSystem::with_birth_rate_per_mille(1_000_000)),
        Box::new(FactionSystem::new()),
        Box::new(TechnologySystem::new()),
        Box::new(CivilizationStageSystem::new()),
    ])
    .expect("the JOB-0008 system set is a valid registry")
}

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

/// 一个双地点世界：一处能养活人的农场，和一处养不活人的荒地。
///
/// `food_capacity` 仍按**旧口径**（R9 的「两天产量、每人 8 公斤常备」）给出，这里就地折成
/// R10 的年产量口径。本文件的场景全部按「`2_600` 的地能坐 325 人」「`40` 的地能坐 5 人」
/// 写的，所以换算必须保**座位数**不变：`新 = 旧 / 8 × 73`。换算之后座位数与重标前逐点相同，
/// 断言一条都不用改写。
fn world(food_capacity: i64, grain: i64) -> WorldState {
    let annual_capacity =
        food_capacity.saturating_mul(GRAIN_CAPACITY_PER_RESIDENT.get().max(1)) / 8;
    let mut state = WorldState::default();
    state.meta.world_seed = 1;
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
        locations: BTreeMap::from([
            (
                farm(),
                Location {
                    id: farm(),
                    region: region(),
                    name: "farm".to_owned(),
                    food_stock: Grams::new(grain),
                    food_capacity: Grams::new(annual_capacity),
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
    // 人口系统是按该地点的经济粮食账本支付的，而不是按
    // 物理层支付：粮仓是 `Economy::markets[farm].goods[GRAIN].stock`。
    let mut market = world_sim::state::Market::new(farm());
    market.goods.insert(
        GoodId::GRAIN,
        world_sim::state::GoodLedger {
            stock: Grams::new(grain),
            ..Default::default()
        },
    );
    state.economy.markets.insert(farm(), market);
    state
}

/// 向 `location` 加入 `count` 个活体 being，being 计数器从 1 开始。
fn with_beings(mut state: WorldState, count: u32, location: EntityId) -> WorldState {
    for counter in 1..=u128::from(count) {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location,
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
        record_founder_birth(&mut state, id, counter);
    }
    state
}

/// R19：给测试居民补一条出生台账。性别按计数交替，保证有男有女。
fn record_founder_birth(state: &mut WorldState, id: EntityId, counter: u128) {
    let mut record = birth::founder_record(state, id, 24 * world_sim::aging::DAYS_PER_YEAR)
        .expect("founder chart");
    record.sex = if counter.is_multiple_of(2) {
        birth::Sex::Female
    } else {
        birth::Sex::Male
    };
    state.society.births.insert(id, record);
}

fn context(state: &WorldState) -> ApplyContext {
    ApplyContext::new(state.meta.tick, SystemId::new(11), Stage::ResolveDomains)
}

fn run_population(state: &WorldState) -> ChangeSet {
    let mut changes = ChangeSet::new();
    // 出生账目测试用“每天必生一个”的率，避免把概率抽签混进账目断言；
    // 现实率由 `PopulationSystem::new` 与 demography_calibration 单独钉。
    PopulationSystem::with_birth_rate_per_mille(1_000_000)
        .run(
            &world_sim::SystemContext {
                state,
                tick: state.meta.tick,
                rng: world_sim::RngScope::new(
                    state.meta.world_seed,
                    SystemId::new(11),
                    state.meta.tick,
                ),
                events: &[],
            },
            &mut changes,
        )
        .expect("population run");
    changes
}

/// `location` 的粮食账本，按经济模块所持有的样子。
fn grain(state: &WorldState, location: EntityId) -> (i64, i64, i64) {
    let ledger = state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&GoodId::GRAIN))
        .copied()
        .unwrap_or_default();
    (
        ledger.stock.get(),
        ledger.produced_last.get(),
        ledger.consumed_last.get(),
    )
}

fn births_in(changes: &ChangeSet) -> Vec<(EntityId, EntityId)> {
    changes
        .iter()
        .filter_map(|mutation| match mutation {
            Mutation::AddBeing { id, location, .. } => Some((*id, *location)),
            _ => None,
        })
        .collect()
}

fn stock_writes(changes: &ChangeSet) -> Vec<(EntityId, i64)> {
    changes
        .iter()
        .filter_map(|mutation| match mutation {
            Mutation::SetGoodStock {
                location,
                good,
                stock,
                ..
            } if *good == GoodId::GRAIN => Some((*location, stock.get())),
            _ => None,
        })
        .collect()
}

// -------------------------------------------------------------- id 分配

/// 下一次出生必须携带的 id。这里通过公开辅助函数重新实现，好让测试
/// 不依赖 applier 的内部实现；下面的断言把它钉在契约上。
fn next_id(state: &WorldState, offset: u64) -> EntityId {
    being_id_after(state, offset)
}

#[test]
fn a_birth_must_use_the_next_issued_id() {
    // §4.7.1 (revision 2): the id is derived from the beings that exist, never chosen by the
    // system and never stored. Here three beings hold ids 1..=3, so the only legal next one is 4.
    let mut state = with_beings(world(2_600, 1_000), 3, farm());
    assert_eq!(state.society.beings.len(), 3);

    let next = next_being_id(&state);
    assert_eq!(next.counter(), 4);
    assert_eq!(next, next_id(&state, 0));

    // 跳过前面的号会被拒绝，即使那个 id 是空闲的。
    let error = {
        let mut changes = ChangeSet::new();
        changes.push(Mutation::AddBeing {
            id: next_id(&state, 1),
            name: "skipped".to_owned(),
            location: farm(),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::HUNDRED_PERCENT,
        });
        let ctx = context(&state);
        apply(&mut state, &changes, &ctx).expect_err("an id from the future is refused")
    };
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "being",
                field: "id",
                value: 5,
                min: 4,
                max: 4,
                ..
            }
        ),
        "{error:?}"
    );

    // 重用已被占用的 id 同样被拒绝：起决定作用的是期望值。
    let error = {
        let mut changes = ChangeSet::new();
        changes.push(Mutation::AddBeing {
            id: entity(EntityKind::Being, 1),
            name: "reused".to_owned(),
            location: farm(),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::HUNDRED_PERCENT,
        });
        let ctx = context(&state);
        apply(&mut state, &changes, &ctx).expect_err("a taken id is refused")
    };
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                field: "id",
                value: 1,
                min: 4,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        state.society.beings.len(),
        3,
        "a refused birth must not add a record"
    );

    // 发放的 id 落地，计数器随之移动。
    {
        let mut changes = ChangeSet::new();
        changes.push(Mutation::AddBeing {
            id: next,
            name: "newborn".to_owned(),
            location: farm(),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::HUNDRED_PERCENT,
        });
        let ctx = context(&state);
        apply(&mut state, &changes, &ctx).expect("the issued id lands");
    }
    assert_eq!(state.society.beings.len(), 4);
    assert_eq!(
        next_being_id(&state).counter(),
        5,
        "the derived id moved on"
    );
    assert!(state.society.beings.contains_key(&next));
    let newborn = state.society.beings.get(&next).expect("the newborn exists");
    assert!(newborn.alive, "a birth starts alive");
    assert_eq!(newborn.location, farm());
    assert_eq!(population_at(&state, farm()), 4);
}

#[test]
fn several_births_in_one_change_set_take_consecutive_ids() {
    let mut state = with_beings(world(2_600, 1_000), 5, farm());
    let mut changes = ChangeSet::new();
    for offset in 0..3u64 {
        changes.push(Mutation::AddBeing {
            id: next_id(&state, offset),
            name: format!("newborn {offset}"),
            location: farm(),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::HUNDRED_PERCENT,
        });
    }
    let ctx = context(&state);
    apply(&mut state, &changes, &ctx).expect("three births in one set");
    assert_eq!(state.society.beings.len(), 8);
    for counter in 6..=8u128 {
        assert!(
            state
                .society
                .beings
                .contains_key(&entity(EntityKind::Being, counter)),
            "id {counter} must exist"
        );
    }
}

#[test]
fn a_newborn_id_of_the_wrong_kind_is_refused() {
    let mut state = with_beings(world(2_600, 1_000), 3, farm());
    let mut changes = ChangeSet::new();
    changes.push(Mutation::AddBeing {
        id: entity(EntityKind::Location, 4),
        name: "not a being".to_owned(),
        location: farm(),
        hunger: BasisPoints::new(0),
        energy: BasisPoints::HUNDRED_PERCENT,
    });
    let ctx = context(&state);
    let error = apply(&mut state, &changes, &ctx).expect_err("a location id is not a being id");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "being",
                field: "kind",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn a_newborn_must_be_placed_at_a_location_that_exists() {
    let mut state = with_beings(world(2_600, 1_000), 3, farm());
    let mut changes = ChangeSet::new();
    changes.push(Mutation::AddBeing {
        id: next_id(&state, 0),
        name: "nowhere".to_owned(),
        location: entity(EntityKind::Location, 99),
        hunger: BasisPoints::new(0),
        energy: BasisPoints::HUNDRED_PERCENT,
    });
    let ctx = context(&state);
    let error = apply(&mut state, &changes, &ctx).expect_err("a missing location is refused");
    assert!(
        matches!(
            error,
            ApplyError::DanglingReference {
                aggregate: "being",
                field: "location",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn a_newborn_needs_a_name_and_a_state_inside_the_scale() {
    let mut state = with_beings(world(2_600, 1_000), 3, farm());
    let mut changes = ChangeSet::new();
    changes.push(Mutation::AddBeing {
        id: next_id(&state, 0),
        name: String::new(),
        location: farm(),
        hunger: BasisPoints::new(0),
        energy: BasisPoints::HUNDRED_PERCENT,
    });
    let ctx = context(&state);
    let error = apply(&mut state, &changes, &ctx).expect_err("an empty name is refused");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                field: "name",
                value: 0,
                ..
            }
        ),
        "{error:?}"
    );

    let mut changes = ChangeSet::new();
    changes.push(Mutation::AddBeing {
        id: next_id(&state, 0),
        name: "hot".to_owned(),
        location: farm(),
        hunger: BasisPoints::new(10_001),
        energy: BasisPoints::new(0),
    });
    let ctx = context(&state);
    let error = apply(&mut state, &changes, &ctx).expect_err("11 000 basis points of hunger");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "being",
                field: "hunger",
                ..
            }
        ),
        "{error:?}"
    );
}

// ------------------------------------------------------------------- births

#[test]
fn a_birth_is_paid_for_at_the_location_it_happens_in() {
    // 农场初始有三百克粮食，并且还有容纳更多人的空间。
    let state = with_beings(world(2_600, 300), 4, farm());
    let changes = run_population(&state);
    let births = births_in(&changes);
    assert!(
        !births.is_empty(),
        "four people in a big farm have children"
    );
    assert!(
        births.iter().all(|(_, location)| *location == farm()),
        "every birth is at the farm"
    );

    let cost = i64::try_from(births.len()).expect("births fit in i64") * GRAIN_PER_NEW_BEING.get();
    let writes = stock_writes(&changes);
    assert_eq!(writes.len(), 1, "one grain write for the whole location");
    assert_eq!(writes[0].0, farm());
    assert_eq!(
        writes[0].1,
        300 - cost,
        "the grain ledger pays exactly the birth cost"
    );
    assert_eq!(
        i64::try_from(births.len()).expect("births fit in i64"),
        cost / GRAIN_PER_NEW_BEING.get(),
        "births and grain are the same number"
    );
}

#[test]
fn a_birth_and_its_grain_land_together_or_not_at_all() {
    let state = with_beings(world(2_600, 300), 4, farm());
    let changes = run_population(&state);
    assert!(!changes.is_empty());

    let mut target = state.clone();
    let ctx = context(&target);
    apply(&mut target, &changes, &ctx).expect("the emitted set lands");
    let births = target.society.beings.len() - state.society.beings.len();
    assert!(births > 0);
    let (stock, _produced, consumed) = grain(&target, farm());
    assert_eq!(
        stock,
        300 - i64::try_from(births).expect("small") * GRAIN_PER_NEW_BEING.get()
    );
    assert!(
        consumed > 0,
        "the birth cost is recorded as consumption, not as unexplained loss"
    );

    // 现在破坏出生那一半：粮食那一半必须不落地，因为校验是全量的。
    let mut broken = ChangeSet::new();
    for mutation in changes.iter() {
        match mutation {
            Mutation::AddBeing {
                name,
                location,
                hunger,
                energy,
                ..
            } => broken.push(Mutation::AddBeing {
                id: being_id_after(&state, 99),
                name: name.clone(),
                location: *location,
                hunger: *hunger,
                energy: *energy,
            }),
            other => broken.push(other.clone()),
        }
    }
    let before = state_hash(&state);
    let mut target = state.clone();
    let ctx = context(&target);
    apply(&mut target, &broken, &ctx).expect_err("a bad id refuses the whole set");
    assert_eq!(
        state_hash(&target),
        before,
        "no grain may be spent on a birth that was refused"
    );
}

#[test]
fn no_grain_means_no_birth() {
    // 七十二公斤差一公斤才够一个人（垫底粮 73 公斤）；什么都不写。
    let state = with_beings(world(2_600, 0), 4, farm());
    assert!(run_population(&state).is_empty());

    let state = with_beings(world(2_600, 72), 4, farm());
    assert!(run_population(&state).is_empty());
}

#[test]
fn the_carrying_capacity_and_the_rate_limit_both_bind() {
    // 容量 40 公斤（旧口径）= 五个座位；已经住了三个，还剩两个座位，
    // 但每日上限是 1，所以这一天只生一个（R10：5 × 73 公斤年产量）。
    let state = with_beings(world(40, 10_000), 3, farm());
    assert_eq!(
        births_in(&run_population(&state)).len(),
        1,
        "one seat is used today; the daily cap is one"
    );

    // 满员的农场无论多富都不会有人出生。
    let state = with_beings(world(40, 10_000), 5, farm());
    assert!(run_population(&state).is_empty());

    // 而一个有繁殖对、很富的农场仍遵守每次运行的速率上限。一个居民
    // could not have children at all (JOB-0023: a location grows only from the people on it),
    // 以便用两个来测量速率上限。
    let state = with_beings(world(16_000, 100_000), 2, farm());
    assert_eq!(
        births_in(&run_population(&state)).len(),
        usize::try_from(MAX_BIRTHS_PER_LOCATION_PER_RUN).expect("small"),
        "one run cannot found a village"
    );
}

#[test]
fn the_newborn_starts_healthy_and_the_mother_location_is_unchanged_in_count() {
    let state = with_beings(world(2_600, 1_000), 2, farm());
    let mut target = state.clone();
    let changes = run_population(&state);
    let born = u32::try_from(births_in(&changes).len()).expect("births fit in u32");
    assert!(born >= 1, "two people in a rich farm have a child");
    let ctx = context(&target);
    apply(&mut target, &changes, &ctx).expect("landing");
    let newborn_id = being_id_after(&state, 0);
    let newborn = target
        .society
        .beings
        .get(&newborn_id)
        .expect("the newborn exists");
    assert_eq!(
        newborn.hunger,
        BasisPoints::new(0),
        "a newborn is not hungry"
    );
    assert_eq!(
        newborn.energy,
        BasisPoints::HUNDRED_PERCENT,
        "a newborn is full of energy"
    );
    assert!(newborn.alive);
    assert!(!newborn.name.is_empty() && newborn.name.is_ascii());
    assert_eq!(
        population_at(&target, farm()),
        2 + born,
        "the mother location gains exactly the children born into it"
    );
}

#[test]
fn the_society_systems_never_kill_anyone() {
    // `Being::alive` 的唯一写者只能是 `NeedsSystem`。这四个系统甚至不得
    // 包含这样的改动，因此只运行它们的世界上不可能有人消失。
    let state = with_beings(world(2_600, 1_000), 120, farm());
    for changes in [
        run_population(&state),
        {
            let mut changes = ChangeSet::new();
            world_sim::systems::FactionSystem::new()
                .run(
                    &world_sim::SystemContext {
                        state: &state,
                        tick: Tick::new(12),
                        rng: world_sim::RngScope::new(
                            state.meta.world_seed,
                            SystemId::new(12),
                            Tick::new(12),
                        ),
                        events: &[],
                    },
                    &mut changes,
                )
                .expect("faction run");
            changes
        },
        {
            let mut changes = ChangeSet::new();
            world_sim::systems::TechnologySystem::new()
                .run(
                    &world_sim::SystemContext {
                        state: &state,
                        tick: Tick::new(24),
                        rng: world_sim::RngScope::new(
                            state.meta.world_seed,
                            SystemId::new(13),
                            Tick::new(24),
                        ),
                        events: &[],
                    },
                    &mut changes,
                )
                .expect("technology run");
            changes
        },
        {
            let mut changes = ChangeSet::new();
            world_sim::systems::CivilizationStageSystem::new()
                .run(
                    &world_sim::SystemContext {
                        state: &state,
                        tick: Tick::new(24),
                        rng: world_sim::RngScope::new(
                            state.meta.world_seed,
                            SystemId::new(14),
                            Tick::new(24),
                        ),
                        events: &[],
                    },
                    &mut changes,
                )
                .expect("stage run");
            changes
        },
    ] {
        for mutation in changes.iter() {
            assert!(
                !matches!(mutation, Mutation::SetBeingAlive { .. }),
                "{} must not kill",
                mutation.kind()
            );
        }
    }
}

// ------------------------------------------------------- 守恒恒等式

/// Counts the death records: beings that stay in the map with `alive == false`.
fn deaths(state: &WorldState) -> u64 {
    let dead = state
        .society
        .beings
        .values()
        .filter(|being| !being.alive)
        .count();
    u64::try_from(dead).expect("dead count fits in u64")
}

#[test]
fn the_conservation_identity_holds_on_every_tick() {
    // 这里不需要一千个 id：要点是出生与死亡都确实发生。一个
    // 带粮仓的农场，加上三百个在荒地上终将饿死的人。这些 id
    // 从 1 起密集排列，因为实体化出来的世界就是这个样子。
    let mut state = world(2_600, 4_000);
    for counter in 1..=400u128 {
        let id = entity(EntityKind::Being, counter);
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
        record_founder_birth(&mut state, id, counter);
    }
    let registry = population_slice_registry();
    let initial_alive = u64::from(population_total(&state));
    let initial_records = state.society.beings.len() as u64;
    assert_eq!(initial_alive, 400);
    assert_eq!(initial_records, 400);

    let mut last_next = next_being_id(&state).counter();
    let mut last_stage = state.civilization.stage.ordinal();
    for tick in 0..400u64 {
        world_sim::advance_once(&mut state, &registry).expect("a tick");
        assert_eq!(state.meta.tick, Tick::new(tick + 1));

        let births = state.society.beings.len() as u64 - initial_records;
        let dead = deaths(&state);
        let alive = u64::from(population_total(&state));

        let next = next_being_id(&state).counter();
        assert!(
            next >= last_next,
            "the next being id went backwards at tick {}",
            tick + 1
        );
        assert_eq!(
            next,
            state.society.beings.len() as u128 + 1,
            "ids stay dense, so the next id is the record count plus one (tick {})",
            tick + 1
        );
        last_next = next;

        assert_eq!(
            state.society.beings.len() as u64,
            initial_records + births,
            "the record set is exactly the births plus the starting world (tick {})",
            tick + 1
        );
        assert_eq!(
            initial_alive + births - dead,
            alive,
            "initials + births - deaths must equal the census at tick {}",
            tick + 1
        );

        let stage = state.civilization.stage.ordinal();
        assert!(stage >= last_stage, "the stage went backwards");
        last_stage = stage;
    }

    let births = state.society.beings.len() as u64 - initial_records;
    assert!(births > 0, "the farm must have had children");
    assert_eq!(
        state.society.births.len(),
        state.society.beings.len(),
        "every being in the run must carry a birth record"
    );
    for id in state.society.beings.keys() {
        let record = state
            .society
            .births
            .get(id)
            .unwrap_or_else(|| panic!("being {} has no birth record", id.counter()));
        if id.counter() > u128::from(initial_records) {
            let father = record.father.expect("a newborn has a father");
            let mother = record.mother.expect("a newborn has a mother");
            assert!(
                state.society.beings.contains_key(&father),
                "the newborn's father must already exist"
            );
            assert!(
                state.society.beings.contains_key(&mother),
                "the newborn's mother must already exist"
            );
            assert!(record.birth_day >= 0, "a newborn is born inside the run");
        } else {
            assert!(record.father.is_none() && record.mother.is_none());
        }
    }
    assert!(deaths(&state) > 0, "the badlands must have starved people");
    assert!(
        population_total(&state) < 400,
        "without deaths the identity test would be vacuous"
    );
    assert!(
        state.society.factions.len() <= MAX_FACTIONS,
        "the faction map respects its cap"
    );
    assert!(
        u64::from(population_at(&state, farm()))
            <= u64::try_from(food_seats(2_600)).expect("small"),
        "the farm never exceeds its carrying capacity"
    );
}

#[test]
fn the_beings_map_only_ever_grows() {
    // Death is `alive = false`, never a `BTreeMap::remove`. Both directions of the slice depend on
    // 这一点：下一个 being id 由映射的最后一个键推导，因此一条被删除的记录会
    // 把它的 id 再发一次并分叉重放，而人口普查统计的是记录，因此删除会
    // 悄悄改写历史。一次既饿死又生育的运行，必须让每条记录完好无损。
    let mut state = world(2_600, 4_000);
    for counter in 1..=400u128 {
        let id = entity(EntityKind::Being, counter);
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
        record_founder_birth(&mut state, id, counter);
    }
    let registry = population_slice_registry();
    let mut seen: BTreeSet<EntityId> = state.society.beings.keys().copied().collect();
    let mut last_records = seen.len();

    for tick in 0..400u64 {
        world_sim::advance_once(&mut state, &registry).expect("a tick");

        assert!(
            state.society.beings.len() >= last_records,
            "the record set shrank at tick {}",
            tick + 1
        );
        for id in &seen {
            assert!(
                state.society.beings.contains_key(id),
                "the record {id} disappeared at tick {}",
                tick + 1
            );
        }
        seen.extend(state.society.beings.keys().copied());
        last_records = state.society.beings.len();
    }

    assert!(deaths(&state) > 0, "the badlands must have starved people");
    assert!(
        state.society.beings.len() > 400,
        "and the farm must have had children, so the map did grow"
    );
}

/// 人口系统由某地点的食物容量推导出的承载量。
///
/// `food_capacity` 按旧口径（两天产量、每人 8 公斤）给出，所以旧座位数就是 `/ 8`。
///
/// R10 把 `food_capacity` 改成一年产量、把每人常备量改成 `73`，但 `world()` 会先把旧口径
/// 换算成新口径，两边一乘一除抵消，座位数与重标前**逐点相同**：同一条断言的期望值因此
/// 既对旧世界成立，也对新世界成立。
fn food_seats(food_capacity: i64) -> i64 {
    food_capacity / 8
}

#[test]
fn a_population_is_deterministic_across_two_runs() {
    let build = || {
        let mut state = world(2_600, 4_000);
        for counter in 1..=120u128 {
            let id = entity(EntityKind::Being, counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being {counter}"),
                    location: farm(),
                    hunger: BasisPoints::new(3_000),
                    energy: BasisPoints::new(6_000),
                    alive: true,
                },
            );
            record_founder_birth(&mut state, id, counter);
        }
        state
    };
    let registry = population_slice_registry();
    let mut left = build();
    let mut right = build();
    for _ in 0..48 {
        world_sim::advance_once(&mut left, &registry).expect("left tick");
        world_sim::advance_once(&mut right, &registry).expect("right tick");
    }
    assert_eq!(
        state_hash(&left),
        state_hash(&right),
        "two runs of one seed must produce the same population, ids and names"
    );
    assert!(left.society.beings.len() > 120, "children were born");
}

#[test]
fn the_formation_population_is_reachable_from_births_alone() {
    // 低于派系阈值的世界会长过阈值：出现的第一个派系必须
    // 在人口普查至少达到成派人口的 tick 上被创建。
    let mut state = world(16_000, 100_000);
    for counter in 1..=10u128 {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: farm(),
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
        record_founder_birth(&mut state, id, counter);
    }
    let registry = population_slice_registry();
    let mut founded_at = None;
    // 每天最多一个出生：十人村要到 100 人需要约 90 天（2,160 tick），
    // 留到 2,640 tick 是为了给前几次抽签与派系门槛留余量。
    for tick in 0..2_640u64 {
        world_sim::advance_once(&mut state, &registry).expect("a tick");
        if !state.society.factions.is_empty() {
            founded_at = Some((tick + 1, population_total(&state)));
            break;
        }
    }
    let (tick, census) = founded_at.expect("a growing village must form a faction");
    assert!(
        census >= FACTION_FORMATION_POPULATION,
        "the first faction appeared at census {census} on tick {tick}"
    );
}

#[test]
fn the_documented_constants_are_what_the_module_docs_say() {
    assert_eq!(GRAIN_PER_NEW_BEING.get(), 73);
    assert_eq!(GRAIN_CAPACITY_PER_RESIDENT.get(), 73);
    assert_eq!(MAX_BIRTHS_PER_LOCATION_PER_RUN, 1);
}
