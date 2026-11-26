//! Production: markets turn grain into meal with the labour standing on them.
//!
//! Every twelfth tick, each market runs the recipes in [`crate::state::Economy::recipes`] as
//! often as its workers and its input stock allow. One batch of the milling recipe takes
//! [`crate::state::Recipe::labour`] workers and [`crate::state::Recipe::per_ticks`] ticks, so
//! the number of batches a market can run is
//!
//! ```text
//! min( RUN_EVERY_TICKS / per_ticks,   // what fits in this system's cadence
//!      workers / labour,              // what the people here can do
//!      stock[input] / input_grams )   // what the granary can feed the mill
//! ```
//!
//! # Why the batch count is planned, not looped
//!
//! A naive "run one batch, check again" loop would make the result depend on the order recipes
//! are visited in. Computing `runs` up front from the state *before* any batch is applied keeps
//! the result a pure function of `(workers, stock, recipe)`, which is what the determinism
//! contract needs. Recipes are still applied in table order, and two recipes that touch the
//! same good compose because both write the same working ledger copy.
//!
//! # What it writes
//!
//! One [`Mutation::SetGoodStock`] per good whose stock or flow actually changed. `price` is
//! passed through untouched: pricing is [`crate::systems::market_system`]'s job, and a
//! production system that also priced its own output could not be checked for it.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor, Tick,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::state::{GoodId, GoodLedger, Recipe, RecipeId, WorldState};
use crate::system::{System, SystemContext};

/// Identifier of the production system.
pub const SYSTEM_ID: SystemId = SystemId::new(8);

/// How often production runs, in ticks.
pub const RUN_EVERY_TICKS: u32 = 12;

/// Cadence of the production system.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// Static description of the production system.
///
/// It reads the markets and the beings standing on them, skips prisoners named by the
/// `law.verdict` facts, and writes the markets back.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Economy, StateLens::Society, StateLens::Narrative],
    &[StateLens::Economy],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Runs the recipe table at every market.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProductionSystem;

impl ProductionSystem {
    /// Creates the system.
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

        // Plan phase: (location, good) -> intended ledger.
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

        // Emit phase, in (location, good) order because the map is ordered.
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

/// How many batches of `recipe` a market with `workers` people can run this tick.
///
/// Zero when the recipe is malformed (no labour, no time per batch, or a non-positive input),
/// which is a content error the kernel declines to execute rather than a reason to fail the
/// tick: an unworkable recipe simply produces nothing.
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

/// Counts the living, free beings standing at each location.
///
/// Prisoners are counted out: a prison term removes a being from production, which is the whole
/// point of the sentence. The prison set is read from the `law.verdict` facts in the narrative
/// log — there is no `prisoners` field in the state — which is why this system declares
/// [`StateLens::Narrative`] among its reads.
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
                primary_planet: None,
                regions: BTreeMap::new(),
                locations: BTreeMap::new(),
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
        // Regression guard for the applier's duplicate-write key: both mutations name the
        // same market, and only `field()` distinguishes them.
        let changes = run(&state(50, 0, 8));
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].aggregate_kind(), "market");
        assert_eq!(changes[1].aggregate_kind(), "market");
        assert_eq!(changes[0].subject(), changes[1].subject());
        assert_ne!(changes[0].field(), changes[1].field());
    }

    #[test]
    fn production_is_limited_by_workers() {
        // 4 workers fit two batches, and grain is plentiful.
        let changes = run(&state(1_000, 0, 4));
        assert_eq!(stock_of(&changes, GoodId::MEAL), Some((14, 14, 0)));
        assert_eq!(stock_of(&changes, GoodId::GRAIN), Some((980, 0, 20)));
    }

    #[test]
    fn production_is_limited_by_input_stock() {
        // 8 workers could run four batches, but 25 g of grain only feeds two.
        let changes = run(&state(25, 0, 8));
        assert_eq!(stock_of(&changes, GoodId::MEAL), Some((14, 14, 0)));
        assert_eq!(stock_of(&changes, GoodId::GRAIN), Some((5, 0, 20)));
    }

    #[test]
    fn production_is_limited_by_the_cadence() {
        // 100 workers could run fifty batches; twelve fit in a twelve-tick cadence.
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
