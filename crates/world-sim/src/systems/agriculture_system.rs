//! 农业：每个地点把谷物种进它的市场。
//!
//! 每十二个 tick，每个地点产出
//! [`economy::harvest_grams`] 克
//! [`GoodId::GRAIN`](crate::state::GoodId::GRAIN) 并加入该处市场的谷物账目。
//! 产量是
//!
//! ```text
//! location.food_capacity / 730  ×  climate  ×  season  ×  ecology
//! ```
//!
//! # 一个字段，一个含义（R10）
//!
//! [`crate::state::Location::food_capacity`] 只有一个含义：**这块土地一年的谷物产量**，
//! 单位公斤。12 tick 是半天，一年 730 个半天，所以每个周期收年产的 `1 / 730`——一年下来
//! 正好把 [`crate::state::Location::food_capacity`] 收干净，1:1 的产量锚点由此成立
//! （[::`crate::state::Location::food_capacity`] 的值由
//! `app_api::materialise::food_capacity_of` 按面积乘降水乘水分利用效率算出）。
//!
//! [`economy::harvest_grams`] 自己还要再除以一个 [`economy::HARVEST_CAPACITY_DIVISOR`]，
//! 那是这个系统管不着的另一个模块的常数。所以这里先把年产量折成「一个周期要按几天算」的
//! 等效容量 [`cycle_capacity`] 再交给它：两个常数合起来正是每年 730 个收成周期，收成节奏因而与 R9 逐位
//! 相同，而字段语义只剩一个。
//!
//! 三个乘数取自 [`crate::economy`]：
//!
//! | 项 | 来源 | 读取自 |
//! |------|--------|-----------|
//! | climate | [`economy::climate_factor_bp`] | 地点所属区域的 `Region::climate_code` |
//! | season | [`economy::season_factor_bp`] | 本 tick 的 [`crate::state::WorldMeta::clock`] 的 `day_of_year` |
//! | ecology | [`economy::ecology_factor_bp`] | 生产者物种的生物量之和 |
//!
//! # 为什么季节来自时钟
//!
//! 本 crate 允许拥有的唯一时间概念是 tick，所以季节是
//! 是*派生*的：tick 被投影到世界时钟上
//! ([`WorldClock::tick_to_local_datetime`](world_domain::WorldClock::tick_to_local_datetime)),
//! 年份中的日取自那个投影，
//! 再由 [`economy::season_of`] 分成四季。若时钟无法表示
//! 该 tick，system 就让该 tick 失败而不是猜一个季节 —— 与
//! [`crate::systems::calendar_system`] 所做的选择相同。
//!
//! # 它写什么
//!
//! 每个谷物账目确实变化的地点一个 [`Mutation::SetGoodStock`]。
//! `produced_last` 流量是*累加*而不是替换：流量由
//! [`crate::systems::market_system`] 定价之后结算（清零），所以十二 tick 的节奏可以上报
//! 自上次结算以来它长出的一切。`consumed_last` 和 `price` 原样传过，
//! 因为本 system 不产出这两者。

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::economy;
use crate::error::SystemError;
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};

/// agriculture system 的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(7);

/// 收获运行的频率，以 tick 计：默认时钟下每天两次。
pub const RUN_EVERY_TICKS: u32 = 12;

/// agriculture system 的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 本 system 产出的商品。
pub const GOOD: GoodId = GoodId::GRAIN;

/// 一个模拟日有多少 tick：24（默认时钟）。
pub const TICKS_PER_DAY: i64 = 24;

/// 一个模拟日有多少个收成周期：`24 / RUN_EVERY_TICKS = 2`。
///
/// 收成每 12 tick 一次，一天 24 tick，所以一个模拟日收两回。
pub const RUNS_PER_DAY: i64 = TICKS_PER_DAY / RUN_EVERY_TICKS as i64;

/// 一年有多少个模拟日：365。
pub const DAYS_PER_YEAR: i64 = 365;

/// 一年有多少个收成周期：`2 × 365 = 730`。
///
/// 这是把「年产量」折成「一个周期的产量」时用的分母，也是 R10 之前
/// [`crate::state::Location::food_capacity`] 所代表的「两天产量」与「一年产量」之间的倍数。
pub const RUNS_PER_YEAR: i64 = RUNS_PER_DAY * DAYS_PER_YEAR;

/// 把「一年的产量」折成 [`economy::harvest_grams`] 愿意读的等效容量。
///
/// # 这个折算是恒等变换，不是调参
///
/// [`economy::harvest_grams`] 收成时还要再除以 [`economy::HARVEST_CAPACITY_DIVISOR`]（4）。
/// 若把年产量直接交给它，一块地每半个模拟日就收 `年产量 / 4`——一天 268 吨，是 1:1 锚点
/// 的 730 倍。所以这里先把 [`RUNS_PER_YEAR`] 折进去，让「年产量 ÷ 730」等于
/// 「等效容量 ÷ 4」：
///
/// ```text
/// 等效容量 = 年产量 × HARVEST_CAPACITY_DIVISOR / RUNS_PER_YEAR
///          = 年产量 × 4 / 730
/// 收成     = 等效容量 / 4 = 年产量 / 730        ← 正好是一个半天的产量
/// ```
///
/// 换句话说，[`crate::state::Location::food_capacity`] 从 R10 起只有「年产量」一个含义，
/// 而收成的节奏与 R9（那时字段是「两天产量」，除数是 4）**逐位相同**，1:1 的产量锚点
/// 一分不动。
#[must_use]
pub fn cycle_capacity(food_capacity: Grams) -> Grams {
    let scaled = i128::from(food_capacity.get().max(0))
        * i128::from(economy::HARVEST_CAPACITY_DIVISOR)
        / i128::from(RUNS_PER_YEAR);
    Grams::new(i64::try_from(scaled).unwrap_or(i64::MAX))
}

/// 初级生产者（植物，不是食草动物）的营养码。
pub const PRODUCER_TROPHIC_CODE: u8 = 0;

/// agriculture system 的静态描述。
///
/// 它读物理世界（承载能力和气候）和生态（现存生物量），
/// 从 [`StateLens::Meta`] 取历法，并只写市场。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Physical, StateLens::Ecology, StateLens::Meta],
    &[StateLens::Economy],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 在每个地点种谷物。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgricultureSystem;

impl AgricultureSystem {
    /// 创建该 system。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for AgricultureSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let season_bp = season_bp(cx)?;
        let ecology_bp = producer_ecology_bp(cx.state);

        // Plan 阶段：每个谷物变化的地点一份预期账目。
        let mut planned: BTreeMap<EntityId, GoodLedger> = BTreeMap::new();
        for (location_id, location) in &cx.state.physical.locations {
            let climate_bp = cx
                .state
                .physical
                .regions
                .get(&location.region)
                .map_or(economy::UNKNOWN_CLIMATE_YIELD_BP, |region| {
                    economy::climate_factor_bp(region.climate_code)
                });
            let gain = economy::harvest_grams(
                cycle_capacity(location.food_capacity),
                climate_bp,
                season_bp,
                ecology_bp,
            );
            let existing = existing_ledger(cx.state, *location_id);
            let stock = Grams::new(existing.stock.get().saturating_add(gain.get()));
            let produced = Grams::new(existing.produced_last.get().saturating_add(gain.get()));
            if stock == existing.stock && produced == existing.produced_last {
                continue;
            }
            planned.insert(
                *location_id,
                GoodLedger {
                    stock,
                    produced_last: produced,
                    consumed_last: existing.consumed_last,
                    price: existing.price,
                },
            );
        }

        // Emit 阶段。
        for (location, ledger) in planned {
            out.push(Mutation::SetGoodStock {
                location,
                good: GOOD,
                stock: ledger.stock,
                produced_last: ledger.produced_last,
                consumed_last: ledger.consumed_last,
            });
        }
        Ok(())
    }
}

/// `location` 当前持有的谷物账目，或一个空的。
fn existing_ledger(state: &WorldState, location: EntityId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&GOOD))
        .copied()
        .unwrap_or_default()
}

/// 本 tick 季节的收获乘数，以基点计。
fn season_bp(cx: &SystemContext<'_>) -> Result<i32, SystemError> {
    let local = cx
        .state
        .meta
        .clock
        .tick_to_local_datetime(cx.tick)
        .map_err(|source| SystemError::Failed {
            system: SYSTEM_ID,
            detail: format!(
                "the world clock cannot represent tick {tick}: {source}",
                tick = cx.tick
            ),
        })?;
    Ok(economy::season_factor_bp(
        local.day_of_year,
        cx.state.meta.clock.days_per_year,
    ))
}

/// 来自现存生产者生物量的肥力乘数，以基点计。
///
/// 本切片中物种不归属地点，所以这是全世界一个数：它
/// 能说"这个世界肥沃"，不能说"这条山谷肥沃"。
fn producer_ecology_bp(state: &WorldState) -> i32 {
    let mut biomass = 0i64;
    let mut species = 0u32;
    for record in &state.ecology.species {
        if record.trophic_code != PRODUCER_TROPHIC_CODE {
            continue;
        }
        species = species.saturating_add(1);
        biomass = biomass.saturating_add(
            state
                .ecology
                .biomass
                .get(&record.id)
                .map_or(0, |grams| grams.get().max(0)),
        );
    }
    economy::ecology_factor_bp(Grams::new(biomass), species)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Tick};

    use super::*;
    use crate::state::{Location, Physical, Region, SpeciesRecord, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn region(climate: u8) -> (EntityId, Region) {
        let id = id(EntityKind::Region, 1);
        (
            id,
            Region {
                id,
                name: "R".to_owned(),
                climate_code: climate,
                food_capacity: Grams::new(600),
                x: 0,
                y: 0,
            },
        )
    }

    /// 一块「600 公斤/两天」的地，换算成 R10 的年产量口径：`600 × 365 / 2`。
    ///
    /// 场景本身没变（还是同一块地、同一个气候、同一种生态），变的只是
    /// [`crate::state::Location::food_capacity`] 的单位。收成断言因此逐条保持原值，
    /// 这正是「R10 只换语义、不动产量锚点」在单测里的样子。
    const ANNUAL_CAPACITY: i64 = 109_500;

    fn state(climate: u8, capacity: i64, producers: u32) -> WorldState {
        let (region_id, region) = region(climate);
        let location = id(EntityKind::Location, 1);
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: [(region_id, region)].into_iter().collect(),
                locations: [(
                    location,
                    Location {
                        id: location,
                        region: region_id,
                        name: "L".to_owned(),
                        food_stock: Grams::ZERO,
                        food_capacity: Grams::new(capacity),
                        regen_per_tick: Grams::ZERO,
                    },
                )]
                .into_iter()
                .collect(),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        for index in 0..producers {
            let species_id = id(EntityKind::CreatureSpecies, u128::from(index) + 1);
            state.ecology.species.push(SpeciesRecord {
                id: species_id,
                name: format!("plant {index}"),
                trophic_code: PRODUCER_TROPHIC_CODE,
            });
            state
                .ecology
                .biomass
                .insert(species_id, economy::ECOLOGY_REFERENCE_PER_SPECIES);
        }
        state.ecology.species_count = producers;
        state
    }

    fn context(state: &WorldState, tick: u64) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: Tick::new(tick),
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::new(tick)),
            events: &[],
        }
    }

    /// 在 `tick` 运行一次收获，返回它产出的谷物库存。
    fn harvest_at(state: &mut WorldState, tick: u64) -> i64 {
        let mut changes = ChangeSet::new();
        AgricultureSystem::new()
            .run(&context(state, tick), &mut changes)
            .expect("agriculture run");
        let mut produced = 0;
        for mutation in changes.iter() {
            let Mutation::SetGoodStock {
                stock,
                produced_last,
                ..
            } = mutation
            else {
                continue;
            };
            produced = stock.get();
            assert_eq!(
                produced_last.get(),
                stock.get(),
                "a fresh ledger has only this run's flow"
            );
        }
        produced
    }

    #[test]
    fn spring_and_winter_yield_different_harvests() {
        // 第 0 天是春（900 bp），第 274 天是冬（250 bp）；每天 24 tick。
        let state = state(8, ANNUAL_CAPACITY, 1);
        let spring = harvest_at(&mut state.clone(), 0);
        let winter = harvest_at(&mut state.clone(), 274 * 24);
        let summer = harvest_at(&mut state.clone(), 120 * 24);
        assert_eq!(spring, 135, "150 g at 900 bp of spring");
        assert_eq!(summer, 180, "150 g at 1200 bp of summer");
        assert_eq!(winter, 37, "150 g at 250 bp of winter");
        assert!(winter < spring && spring < summer);
    }

    #[test]
    fn a_harsher_climate_yields_less() {
        // 海洋（代码 8）是 1000 bp，desert_hot（代码 3）是 200 bp。
        let temperate = harvest_at(&mut state(8, ANNUAL_CAPACITY, 1), 0);
        let desert = harvest_at(&mut state(3, ANNUAL_CAPACITY, 1), 0);
        assert_eq!(temperate, 135);
        assert_eq!(desert, 27);
        assert!(desert < temperate);
    }

    #[test]
    fn no_producers_means_the_ecology_floor() {
        let with = harvest_at(&mut state(8, ANNUAL_CAPACITY, 2), 0);
        let without = harvest_at(&mut state(8, ANNUAL_CAPACITY, 0), 0);
        assert_eq!(with, 135, "reference biomass is neutral");
        assert_eq!(without, 67, "the 500 bp floor halves the harvest");
        assert!(without < with);
    }

    #[test]
    fn a_location_with_no_capacity_grows_nothing_and_writes_nothing() {
        let state = state(8, 0, 1);
        let mut changes = ChangeSet::new();
        AgricultureSystem::new()
            .run(&context(&state, 0), &mut changes)
            .expect("agriculture run");
        assert!(changes.is_empty(), "nothing to report, nothing to write");
        assert!(state.economy.markets.is_empty());
    }

    #[test]
    fn a_harvest_adds_to_the_stock_that_is_already_there() {
        let mut state = state(8, ANNUAL_CAPACITY, 1);
        let location = id(EntityKind::Location, 1);
        let mut market = crate::state::Market::new(location);
        market.goods.insert(
            GOOD,
            GoodLedger {
                stock: Grams::new(40),
                produced_last: Grams::ZERO,
                consumed_last: Grams::new(7),
                price: world_domain::Money::new(3),
            },
        );
        state.economy.markets.insert(location, market);

        let mut changes = ChangeSet::new();
        AgricultureSystem::new()
            .run(&context(&state, 0), &mut changes)
            .expect("agriculture run");
        assert_eq!(changes.len(), 1);
        let Mutation::SetGoodStock {
            stock,
            produced_last,
            consumed_last,
            ..
        } = &changes.as_slice()[0]
        else {
            panic!("agriculture writes stock");
        };
        assert_eq!(stock.get(), 175, "40 g on hand plus a 135 g harvest");
        assert_eq!(produced_last.get(), 135);
        assert_eq!(
            consumed_last.get(),
            7,
            "consumption is not this system's flow to overwrite"
        );
    }

    #[test]
    fn a_zero_harvest_still_reports_nothing_when_there_is_nothing_to_say() {
        // 冰盖：气候 0 表示完全没有收获，空账目保持不动。
        let state = state(13, ANNUAL_CAPACITY, 1);
        let mut changes = ChangeSet::new();
        AgricultureSystem::new()
            .run(&context(&state, 0), &mut changes)
            .expect("agriculture run");
        assert!(changes.is_empty());
    }

    #[test]
    fn the_registry_accepts_the_agriculture_system_with_its_twelve_tick_cadence() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(AgricultureSystem::new())])
                .expect("the agriculture descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence.ticks(), RUN_EVERY_TICKS);
        assert!(!meta.parallel_safe);
        assert!(
            meta.cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS)))
        );
        assert!(
            !meta
                .cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS - 1)))
        );
    }

    #[test]
    fn a_broken_clock_fails_the_tick_instead_of_guessing_a_season() {
        let mut state = state(8, 600, 1);
        state.meta.clock.days_per_year = 0;
        let mut changes = ChangeSet::new();
        let error = AgricultureSystem::new()
            .run(&context(&state, 24), &mut changes)
            .expect_err("a zero-length year cannot host a season");
        assert!(matches!(error, SystemError::Failed { system, .. } if system == SYSTEM_ID));
    }

    #[test]
    fn the_harvest_never_needs_a_basis_point_conversion() {
        // 报告的护栏：季节与气候保持整数，任何地方都没有浮点。
        assert_eq!(
            economy::season_factor_bp(0, 360),
            economy::SEASON_YIELD_BP[0]
        );
        assert_eq!(economy::climate_factor_bp(8), economy::CLIMATE_YIELD_BP[8]);
        assert_eq!(
            economy::ecology_factor_bp(economy::ECOLOGY_REFERENCE_PER_SPECIES, 1),
            BasisPoints::HUNDRED_PERCENT.get()
        );
    }

    #[test]
    fn every_producer_species_contributes_its_own_biomass() {
        let mut state = state(8, 600, 2);
        let species = id(EntityKind::CreatureSpecies, 1);
        state.ecology.biomass.insert(species, Grams::new(1_000));
        // Mean producer biomass is now (500 + 1000) / 2 = 750, i.e. 1500 bp, the ceiling.
        assert_eq!(producer_ecology_bp(&state), economy::ECOLOGY_FACTOR_MAX_BP);
    }
}
