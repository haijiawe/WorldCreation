//! 生产：市场用站在其上的劳动力把谷物变成餐食。
//!
//! 每第十二个 tick，每个市场按 [`crate::state::Economy::recipes`] 中的配方运行，
//! 次数以其工人数与投入存量允许为限。研磨配方的一批需要
//! [`crate::state::Recipe::labour`] 个工人与 [`crate::state::Recipe::per_ticks`] 个 tick，因此
//! 一个市场能运行的批数为
//!
//! ```text
//! min( RUN_EVERY_TICKS / per_ticks,   // what fits in this system's cadence
//!      workers / labour,              // what the people here can do
//!      stock[input] / input_grams )   // what the granary can feed the mill
//! ```
//!
//! # 为什么批量是被规划的，而不是被循环的
//!
//! 朴素的“跑一批、再检查”循环会让结果依赖配方被访问的
//! 顺序。在任何批次被应用 *之前* 从状态预先计算 `runs`，可以让
//! 结果成为 `(workers, stock, recipe)` 的纯函数，这正是确定性
//! 契约所需要的。配方仍按表顺序应用，而触及同一 good 的两个配方
//! 会叠加，因为两者写入的是同一份工作账本副本。
//!
//! # 它写入什么
//!
//! 每个存量或流量实际变化的 good 一个 [`Mutation::SetGoodStock`]。`price`
//! 原样传递：定价是 [`crate::systems::market_system`] 的职责，而一个
//! 同时给自己的产出定价的生产系统无法被检查这一点。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor, Tick,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::state::{GoodId, GoodLedger, Recipe, RecipeId, WorldState};
use crate::system::{System, SystemContext};

/// 生产系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(8);

/// 生产多久运行一次，单位为 tick。
pub const RUN_EVERY_TICKS: u32 = 12;

/// 生产系统的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 生产系统的静态描述。
///
/// 它读取市场与站在其上的 beings，跳过由
/// `law.verdict` 事实指名的囚犯，并把市场写回。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Economy, StateLens::Society, StateLens::Narrative],
    &[StateLens::Economy],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 在每个市场运行配方表。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProductionSystem;

impl ProductionSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ProductionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let workers = workers_per_location(cx.state, cx.tick);

        // 规划阶段：(location, good) -> 预期账本。
        let mut planned: BTreeMap<(EntityId, GoodId), GoodLedger> = BTreeMap::new();
        for (location_id, market) in &cx.state.economy.markets {
            if workers.total.get(location_id).copied().unwrap_or(0) == 0 {
                continue;
            }
            let mut working = market.goods.clone();
            let mut produced: BTreeMap<GoodId, i64> = BTreeMap::new();
            let mut consumed: BTreeMap<GoodId, i64> = BTreeMap::new();

            for recipe in &cx.state.economy.recipes {
                let available = workers.for_recipe(*location_id, recipe.id);
                if available == 0 {
                    continue;
                }
                let runs = batches_for(recipe, available, &working);
                if runs == 0 {
                    continue;
                }
                for (good, grams) in &recipe.inputs {
                    let taken = grams.get().saturating_mul(runs);
                    if let Some(ledger) = working.get_mut(good) {
                        ledger.stock = Grams::new(ledger.stock.get().saturating_sub(taken).max(0));
                    }
                    let entry = consumed.entry(*good).or_insert(0);
                    *entry = entry.saturating_add(taken);
                }
                let (good, grams) = recipe.output;
                let made = grams.get().saturating_mul(runs);
                let ledger = working.entry(good).or_default();
                ledger.stock = Grams::new(ledger.stock.get().saturating_add(made));
                let entry = produced.entry(good).or_insert(0);
                *entry = entry.saturating_add(made);
            }

            for good in working.keys().copied().collect::<Vec<_>>() {
                let existing = market.goods.get(&good).copied().unwrap_or_default();
                let stock = working
                    .get(&good)
                    .map_or(existing.stock, |ledger| ledger.stock);
                let produced_last = Grams::new(
                    existing
                        .produced_last
                        .get()
                        .saturating_add(produced.get(&good).copied().unwrap_or(0)),
                );
                let consumed_last = Grams::new(
                    existing
                        .consumed_last
                        .get()
                        .saturating_add(consumed.get(&good).copied().unwrap_or(0)),
                );
                if stock == existing.stock
                    && produced_last == existing.produced_last
                    && consumed_last == existing.consumed_last
                {
                    continue;
                }
                planned.insert(
                    (*location_id, good),
                    GoodLedger {
                        stock,
                        produced_last,
                        consumed_last,
                        price: existing.price,
                    },
                );
            }
        }

        // 发出阶段，按 (location, good) 顺序，因为 map 是有序的。
        for ((location, good), ledger) in planned {
            out.push(Mutation::SetGoodStock {
                location,
                good,
                stock: ledger.stock,
                produced_last: ledger.produced_last,
                consumed_last: ledger.consumed_last,
            });
        }
        Ok(())
    }
}

/// 一个拥有 `workers` 人的市场本 tick 能运行 `recipe` 多少批。
///
/// 配方不合法时为零（无劳动力、每批无时间，或输入非正），
/// 这是内核选择不执行的内容错误，而不是让 tick 失败的理由：
/// 一个做不通的配方就是什么也不产出。
fn batches_for(recipe: &Recipe, workers: u32, working: &BTreeMap<GoodId, GoodLedger>) -> i64 {
    if recipe.per_ticks == 0 || recipe.labour == 0 {
        return 0;
    }
    let by_time = i64::from(RUN_EVERY_TICKS / recipe.per_ticks);
    let by_labour = i64::from(workers / recipe.labour);
    let mut by_input = by_time;
    for (good, grams) in &recipe.inputs {
        if grams.get() <= 0 {
            return 0;
        }
        let stock = working
            .get(good)
            .map_or(0, |ledger| ledger.stock.get().max(0));
        by_input = by_input.min(stock / grams.get());
    }
    by_time.min(by_labour).min(by_input).max(0)
}

/// 统计站在每个地点的活着的、自由的 beings。
///
/// 囚犯被排除：刑期会把一个 being 从生产中移除，这正是
/// 判决的意义。囚犯集合从叙事日志中的 `law.verdict` 事实读取
/// ——状态中没有 `prisoners` 字段——这就是本系统在其读取中声明
/// [`StateLens::Narrative`] 的原因。
fn workers_per_location(state: &WorldState, now: Tick) -> Workers {
    let imprisoned = crate::law::prison_terms(state, now);
    let mut workers = Workers::default();
    for being in state.society.beings.values() {
        if !being.alive || imprisoned.contains_key(&being.id) {
            continue;
        }
        let entry = workers.total.entry(being.location).or_insert(0);
        *entry = entry.saturating_add(1);
        // 只有登记过工牌的人才算「这一地已经分过工」。一地一个人都没牌，
        // 就按老办法把所有人当万用工人，免得没跑过职业系统的世界停产。
        if let Some(role) = state.society.roles.get(&being.id) {
            workers.staffed.insert(being.location);
            let entry = workers
                .by_trade
                .entry((being.location, role.trade))
                .or_insert(0);
            *entry = entry.saturating_add(1);
        }
    }
    workers
}

/// 一个地点上能干活的人，按「有没有分工」分两种口径。
#[derive(Clone, Debug, Default)]
struct Workers {
    /// 每一地的活人总数（不分手艺）。
    total: BTreeMap<EntityId, u32>,
    /// 每一地每一种手艺的人数。
    by_trade: BTreeMap<(EntityId, crate::labour::Trade), u32>,
    /// 已经分过工的地点。
    staffed: BTreeSet<EntityId>,
}

impl Workers {
    /// 这一地能派给某个手艺的工人数。
    ///
    /// 分过工的地方只数对上牌的人；没分过工的地方退回「人人都是万用工人」。
    /// 没有对应手艺的配方在分过工的世界里没人做——这正是分工的意义。
    fn for_recipe(&self, location: EntityId, recipe: RecipeId) -> u32 {
        let total = self.total.get(&location).copied().unwrap_or(0);
        if !self.staffed.contains(&location) {
            return total;
        }
        let Some(trade) = crate::labour::trade_for_recipe(recipe) else {
            return 0;
        };
        self.by_trade.get(&(location, trade)).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Tick};

    use super::*;
    use crate::state::{Being, Market, Physical, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn state(grain: i64, meal: i64, workers: u32) -> WorldState {
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: BTreeMap::new(),
                locations: BTreeMap::new(),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        let mut market = Market::new(location());
        market.goods.insert(
            GoodId::GRAIN,
            GoodLedger {
                stock: Grams::new(grain),
                ..GoodLedger::default()
            },
        );
        market.goods.insert(
            GoodId::MEAL,
            GoodLedger {
                stock: Grams::new(meal),
                ..GoodLedger::default()
            },
        );
        state.economy.markets.insert(location(), market);
        for index in 0..workers {
            let being_id = id(EntityKind::Being, u128::from(index) + 1);
            state.society.beings.insert(
                being_id,
                Being {
                    id: being_id,
                    name: format!("B{index}"),
                    location: location(),
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::ZERO),
            events: &[],
        }
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        ProductionSystem::new()
            .run(&context(state), &mut changes)
            .expect("production run");
        changes.as_slice().to_vec()
    }

    /// 给某一地的人全部发同一种工牌。
    fn staff_all(state: &mut WorldState, trade: crate::labour::Trade) {
        let ids: Vec<EntityId> = state.society.beings.keys().copied().collect();
        for being in ids {
            state.society.roles.insert(
                being,
                crate::labour::Role {
                    trade,
                    ..crate::labour::Role::default()
                },
            );
        }
    }

    /// 给市场里添一项库存。
    fn stock_the_market(state: &mut WorldState, good: GoodId, grams: i64) {
        if let Some(market) = state.economy.markets.get_mut(&location()) {
            market.goods.insert(
                good,
                GoodLedger {
                    stock: Grams::new(grams),
                    ..GoodLedger::default()
                },
            );
        }
    }

    #[test]
    fn a_kitchen_with_no_cook_makes_no_bread() {
        // 八份口粮和两克奶足够烤六份馒头，但没人挂着厨工的牌。
        let mut state = state(0, 800, 4);
        stock_the_market(&mut state, GoodId::MILK, 200);
        staff_all(&mut state, crate::labour::Trade::FARMER);
        let changes = run(&state);
        assert_eq!(
            stock_of(&changes, GoodId::BREAD),
            None,
            "a kitchen read by farmers must not bake anything: {changes:?}"
        );
    }

    #[test]
    fn a_cook_turns_meal_and_milk_into_bread() {
        let mut state = state(0, 800, 4);
        stock_the_market(&mut state, GoodId::MILK, 200);
        staff_all(&mut state, crate::labour::Trade::BAKER);
        let changes = run(&state);
        let baked = stock_of(&changes, GoodId::BREAD).map(|triple| triple.0);
        assert_eq!(
            baked,
            Some(12),
            "four cooks at two per batch make twelve bread: {changes:?}"
        );
    }
    fn stock_of(changes: &[Mutation], good: GoodId) -> Option<(i64, i64, i64)> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::SetGoodStock {
                good: written,
                stock,
                produced_last,
                consumed_last,
                ..
            } if *written == good => Some((stock.get(), produced_last.get(), consumed_last.get())),
            _ => None,
        })
    }

    #[test]
    fn two_workers_mill_one_batch_into_seven_grams_of_meal() {
        let changes = run(&state(10, 0, 2));
        assert_eq!(
            stock_of(&changes, GoodId::GRAIN),
            Some((0, 0, 10)),
            "the mill ate every gram of grain it had"
        );
        assert_eq!(
            stock_of(&changes, GoodId::MEAL),
            Some((7, 7, 0)),
            "one batch yields 7 g of meal"
        );
    }

    #[test]
    fn grain_and_meal_are_written_in_one_change_set_without_colliding() {
        // 针对 applier 重复写入键的回归守卫：两个 mutation 都指明
        // 同一个市场，只有 `field()` 能区分它们。
        let changes = run(&state(50, 0, 8));
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].aggregate_kind(), "market");
        assert_eq!(changes[1].aggregate_kind(), "market");
        assert_eq!(changes[0].subject(), changes[1].subject());
        assert_ne!(changes[0].field(), changes[1].field());
    }

    #[test]
    fn production_is_limited_by_workers() {
        // 4 个工人放得下两批，而且谷物充裕。
        let changes = run(&state(1_000, 0, 4));
        assert_eq!(stock_of(&changes, GoodId::MEAL), Some((14, 14, 0)));
        assert_eq!(stock_of(&changes, GoodId::GRAIN), Some((980, 0, 20)));
    }

    #[test]
    fn production_is_limited_by_input_stock() {
        // 8 个工人本可运行四批，但 25 克谷物只够养两批。
        let changes = run(&state(25, 0, 8));
        assert_eq!(stock_of(&changes, GoodId::MEAL), Some((14, 14, 0)));
        assert_eq!(stock_of(&changes, GoodId::GRAIN), Some((5, 0, 20)));
    }

    #[test]
    fn production_is_limited_by_the_cadence() {
        // 100 个工人本可运行五十批；十二批才放得进十二 tick 的节奏。
        let changes = run(&state(10_000, 0, 100));
        assert_eq!(stock_of(&changes, GoodId::MEAL), Some((84, 84, 0)));
        assert_eq!(stock_of(&changes, GoodId::GRAIN), Some((9_880, 0, 120)));
    }

    #[test]
    fn nobody_standing_there_means_no_industry() {
        assert!(run(&state(1_000, 0, 0)).is_empty());
    }

    #[test]
    fn no_grain_means_no_meal() {
        assert!(run(&state(0, 0, 10)).is_empty());
    }

    #[test]
    fn a_dead_worker_does_not_mill() {
        let mut state = state(10, 0, 2);
        for being in state.society.beings.values_mut() {
            being.alive = false;
        }
        assert!(run(&state).is_empty());
    }

    #[test]
    fn flows_accumulate_until_the_market_settles_them() {
        let mut state = state(10, 0, 2);
        let market = state
            .economy
            .markets
            .get_mut(&location())
            .expect("market exists");
        market
            .goods
            .get_mut(&GoodId::GRAIN)
            .expect("grain")
            .consumed_last = Grams::new(3);
        let changes = run(&state);
        assert_eq!(
            stock_of(&changes, GoodId::GRAIN),
            Some((0, 0, 13)),
            "3 g already consumed this window plus the 10 g the mill ate"
        );
    }

    #[test]
    fn a_malformed_recipe_is_skipped_rather_than_failing_the_tick() {
        let mut state = state(100, 0, 10);
        for recipe in &mut state.economy.recipes {
            recipe.labour = 0;
        }
        assert!(run(&state).is_empty());
    }

    #[test]
    fn the_registry_accepts_the_production_system_with_its_twelve_tick_cadence() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(ProductionSystem::new())])
                .expect("the production descriptor is valid");
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence.ticks(), RUN_EVERY_TICKS);
        assert!(!meta.parallel_safe);
    }
}
