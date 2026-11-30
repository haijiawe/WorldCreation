//! 采集：地从哪里来，原料就从哪里来（JOB-0096）。
//!
//! 林地出木材，矿地出石料与矿石，水面出鱼。每一「天」由地点的居民把它们送进本地
//! 市场的账本，价格由 [`crate::systems::market_system`] 照着库存重报。
//!
//! # 为什么采集要单独一个系统
//!
//! 种地已有 agriculture（第七号系统）管粮食；伐木、采石、打鱼不是种地，是**从地形里拿**，
//! 拿多少取决于这块地有多大、有多少人干活。把它放进同一个系统会逼着粮食也去读地块，
//! 而粮食目前是全世界按气候产出的整体量，两者混在一起会同时打破旧读数与旧守恒。
//!
//! # 产出规则
//!
//! ```text
//! gain = min(活着的人, MAX_WORKERS) × PER_WORKER_G × 地块面积 / 10_000
//! ```
//!
//! 面积越大、人越多，采得越多；人再多也受 [`MAX_WORKERS`] 限制，因为一块地放不下
//! 整座城的人。

use world_domain::{
    Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::material::ParcelKind;
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};

/// 开采系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(43);

/// 采集的节奏：一天一次。
pub const RUN_EVERY_TICKS: u32 = 12;

/// 开采系统的运行节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 一个工人一天能采出多少「料」（库存单位）。
///
/// # 这套数从哪来（JOB-0098）
///
/// 按真实体力劳动的日产量，再折成料：伐木工一天三到半立方原木约 350 公斤，木材一料
/// 50 公斤，所以 7 料；采石工一天半吨石料，10 料；采矿工一天两百多公斤矿石，5 料；
/// 取土制坯一天四百公斤，8 料；割草捆草一天一百五十公斤，秆草一料 25 公斤，6 料；
/// 渔民一天二十公斤上下，鱼按「份」计，3 份。
///
/// 分货种而不是一刀切，是因为一刀切会逼着所有材料的相对产量一样，房子的木石配比就
/// 只能靠编；分开之后，「一座瓦房要二十吨石料」直接决定它要多少个工日去采。
/// 这是**默认表**（JOB-0114 起规则在 [`crate::state::WorldState::rules`] 的
/// `extraction_daily_yield`），系统读状态而不是读这里。
pub fn daily_yield(good: GoodId) -> i64 {
    match good {
        GoodId::TIMBER => 7,
        GoodId::STONE => 10,
        GoodId::ORE => 5,
        GoodId::CLAY => 8,
        GoodId::THATCH => 6,
        GoodId::FISH => 3,
        _ => 0,
    }
}

/// 一块地最多同时容纳多少工人。
pub const MAX_WORKERS: u32 = 20;

/// 全部地块面积的合计上限，用来把「面积份额」折算成产出比例。
pub const FULL_AREA_BP: i64 = 10_000;

/// 开采系统的静态描述。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Material,
        StateLens::Economy,
    ],
    &[StateLens::Economy, StateLens::Material],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 从林地、矿地、水面里采原料。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExtractionSystem;

impl ExtractionSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ExtractionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 先按地点汇总每种原料的产量，再一笔写进账本：一个 tick 里同一个地点的同一种货
        // 只能被写一次（applier 的重复写拒绝），所以必须先在内存里合并。
        let mut gains: std::collections::BTreeMap<(EntityId, GoodId), Grams> =
            std::collections::BTreeMap::new();
        // 这块地上这一 tick 从各条矿脉里各挖走多少（JOB-0104）。
        let mut taken: std::collections::BTreeMap<EntityId, i64> =
            std::collections::BTreeMap::new();
        for parcel in cx.state.material.parcels.values() {
            let goods = harvest_goods(parcel.kind);
            if goods.is_empty() {
                continue;
            }
            let workers =
                workers_at(cx.state, parcel.location).min(cx.state.rules.extraction_max_workers);
            if workers == 0 {
                continue;
            }
            let area = i64::from(parcel.area_bp.get()).max(0);
            for good in goods {
                // 每种货按自己的日产量算，不再把总产量平均摊给几种货：石料与矿石的
                // 产量本来就差一倍，摊平会让「采石场」和「矿场」变成同一个东西。
                let mut per_good = i64::from(workers)
                    .saturating_mul(cx.state.rules.extraction_daily_yield.for_good(*good))
                    .saturating_mul(area)
                    / FULL_AREA_BP;
                if per_good <= 0 {
                    continue;
                }
                // 矿石受矿脉储量限制：脉里没有了，这一天就挖不出这么多（JOB-0104）。
                //
                // 以前矿地是无限的，产量只由人头与面积决定；现在同一块地上能挖出来的
                // 总量是有限的，采空的矿地只剩石头。
                if *good == GoodId::ORE {
                    if let Some(deposit) = cx
                        .state
                        .material
                        .deposits
                        .values()
                        .find(|deposit| deposit.parcel == parcel.id)
                    {
                        let already = taken.get(&deposit.id).copied().unwrap_or(0);
                        let left = deposit.remaining_g().get().saturating_sub(already).max(0);
                        per_good = per_good.min(left);
                        if per_good <= 0 {
                            continue;
                        }
                        *taken.entry(deposit.id).or_insert(0) += per_good;
                    } else {
                        // 矿地上还没登记矿脉（划地那一轮不登记，要等下一轮），先不出矿。
                        continue;
                    }
                }
                let entry = gains.entry((parcel.location, *good)).or_insert(Grams::ZERO);
                *entry = Grams::new(entry.get().saturating_add(per_good));
            }
        }
        // 挖走的量记回矿脉：写累计绝对值，重放不会多挖一遍。
        for (deposit_id, dug) in taken {
            if dug <= 0 {
                continue;
            }
            let Some(deposit) = cx.state.material.deposits.get(&deposit_id) else {
                continue;
            };
            let mined_after = deposit.mined_g.get().saturating_add(dug);
            out.push(Mutation::SetDepositMined {
                id: deposit_id,
                mined_g: mined_after,
            });
            // 挖到见底就记一笔「采空」（JOB-0118）：这是矿脉一生唯一一件值得记的事。
            if mined_after >= deposit.reserve_g.get() {
                out.push(Mutation::AppendEvent {
                    draft: crate::material::material_event(
                        crate::material::EVENT_DEPOSIT_EXHAUSTED,
                        SYSTEM_ID,
                        deposit_id,
                        Vec::new(),
                    )?,
                });
            }
        }
        for ((location, good), gain) in gains {
            let existing = existing_ledger(cx.state, location, good);
            out.push(Mutation::SetGoodStock {
                location,
                good,
                stock: Grams::new(existing.stock.get().saturating_add(gain.get())),
                produced_last: Grams::new(existing.produced_last.get().saturating_add(gain.get())),
                consumed_last: existing.consumed_last,
            });
        }
        Ok(())
    }
}

/// 一种地能采出哪些货。
///
/// 耕地不在这里：粮食归 agriculture。牧场也不在这里：牲口归 JOB-0098 的畜牧系统。
fn harvest_goods(kind: ParcelKind) -> &'static [GoodId] {
    match kind {
        ParcelKind::WOODLAND => &[GoodId::TIMBER],
        ParcelKind::MINE => &[GoodId::STONE, GoodId::ORE],
        ParcelKind::WATER => &[GoodId::FISH],
        // 耕地与牧场是原材料的地方，不是粮食的地方：秸秆能做草顶，地里的黏土能做墙。
        ParcelKind::ARABLE => &[GoodId::CLAY, GoodId::THATCH],
        ParcelKind::PASTURE => &[GoodId::THATCH],
        ParcelKind::URBAN => &[],
        _ => &[],
    }
}

/// 这个地点上还活着、能干活的人数。
fn workers_at(state: &WorldState, location: EntityId) -> u32 {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == location)
        .count()
        .try_into()
        .unwrap_or(u32::MAX)
}

/// 这个地点这个货当前的账本；没有账本就给一份空的。
fn existing_ledger(state: &WorldState, location: EntityId, good: GoodId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&good))
        .copied()
        .unwrap_or_default()
}
#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{BasisPoints, EntityKind, Grams, Tick};

    use super::*;
    use crate::material::Parcel;
    use crate::state::{Being, Location, Market, Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn place() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn state_with(beings: u128) -> WorldState {
        let region_id = id(EntityKind::Region, 1);
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: BTreeMap::from([(
                    region_id,
                    Region {
                        id: region_id,
                        name: "here".to_owned(),
                        climate_code: 0,
                        food_capacity: Grams::new(1_000),
                        x: 0,
                        y: 0,
                    },
                )]),
                locations: BTreeMap::from([(
                    place(),
                    Location {
                        id: place(),
                        region: region_id,
                        name: "site".to_owned(),
                        food_stock: Grams::new(1_000),
                        food_capacity: Grams::new(1_000),
                        regen_per_tick: Grams::new(1),
                    },
                )]),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        for counter in 1..=beings {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("being {counter}"),
                    location: place(),
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state.economy.markets.insert(place(), Market::new(place()));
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

    fn add_parcel(state: &mut WorldState, counter: u128, kind: ParcelKind, area_bp: i32) {
        let parcel = id(EntityKind::Parcel, counter);
        state.material.parcels.insert(
            parcel,
            Parcel {
                id: parcel,
                location: place(),
                kind,
                area_bp: BasisPoints::new(area_bp),
                holder: None,
                rent_bp: BasisPoints::new(500),
                improved_bp: BasisPoints::new(0),
                arrears_days: 0,
            },
        );
    }

    fn add_deposit(state: &mut WorldState, counter: u128, parcel_counter: u128, reserve: i64) {
        let deposit = id(EntityKind::Deposit, counter);
        state.material.deposits.insert(
            deposit,
            crate::material::Deposit {
                id: deposit,
                location: place(),
                parcel: id(EntityKind::Parcel, parcel_counter),
                good: GoodId::ORE,
                reserve_g: world_domain::Grams::new(reserve),
                mined_g: world_domain::Grams::ZERO,
            },
        );
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        ExtractionSystem::new()
            .run(&context(state), &mut changes)
            .expect("extraction runs");
        changes.as_slice().to_vec()
    }

    fn gain_of(changes: &[Mutation], good: GoodId) -> Option<i64> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::SetGoodStock {
                good: written,
                stock,
                ..
            } if *written == good => Some(stock.get()),
            _ => None,
        })
    }

    #[test]
    fn a_woodland_yields_timber_by_the_area_worked() {
        let mut state = state_with(10);
        add_parcel(&mut state, 1, ParcelKind::WOODLAND, 2_000);
        // 十个人、百分之二十的地：10 x 7 x 2000 / 10000 = 14 料木材（一料 50 公斤）。
        assert_eq!(gain_of(&run(&state), GoodId::TIMBER), Some(14));
    }

    #[test]
    fn a_mine_splits_its_yield_between_stone_and_ore() {
        let mut state = state_with(10);
        add_parcel(&mut state, 1, ParcelKind::MINE, 10_000);
        // 矿地下面的脉要先登记：没有脉的矿地只出石头（JOB-0104）。
        add_deposit(&mut state, 1, 1, 1_000_000);
        let changes = run(&state);
        // 整块矿地、十个工人：石料每天每人 10 料、矿石 5 料，各按自己的产量出，不再摊平。
        assert_eq!(gain_of(&changes, GoodId::STONE), Some(100));
        assert_eq!(gain_of(&changes, GoodId::ORE), Some(50));
    }

    #[test]
    fn a_mine_without_a_vein_yields_only_stone() {
        let mut state = state_with(10);
        add_parcel(&mut state, 1, ParcelKind::MINE, 10_000);
        let changes = run(&state);
        assert_eq!(gain_of(&changes, GoodId::STONE), Some(100));
        assert_eq!(gain_of(&changes, GoodId::ORE), None);
    }

    #[test]
    fn a_spent_vein_stops_giving_ore() {
        let mut state = state_with(10);
        add_parcel(&mut state, 1, ParcelKind::MINE, 10_000);
        // 脉里只剩三克：这一天只挖得出三克，石料照常。
        add_deposit(&mut state, 1, 1, 3);
        let changes = run(&state);
        assert_eq!(gain_of(&changes, GoodId::ORE), Some(3));
        assert_eq!(gain_of(&changes, GoodId::STONE), Some(100));
        // 脉挖空的那一天要记一笔（JOB-0118）。
        let recorded = changes.iter().any(|mutation| match mutation {
            Mutation::AppendEvent { draft } => {
                draft.kind.as_str() == crate::material::EVENT_DEPOSIT_EXHAUSTED
            }
            _ => false,
        });
        assert!(recorded, "采空要记一笔");
    }

    #[test]
    fn a_field_yields_clay_and_thatch_but_a_town_yields_nothing() {
        let mut state = state_with(10);
        add_parcel(&mut state, 1, ParcelKind::ARABLE, 5_000);
        let changes = run(&state);
        // 耕地不是粮食的地方：它出黏土与秆草，用来砌墙盖顶（JOB-0098）。
        assert_eq!(gain_of(&changes, GoodId::CLAY), Some(40));
        assert_eq!(gain_of(&changes, GoodId::THATCH), Some(30));
        assert_eq!(gain_of(&changes, GoodId::TIMBER), None);

        // 城里没有地可采。
        let mut town = state_with(10);
        add_parcel(&mut town, 1, ParcelKind::URBAN, 5_000);
        assert!(run(&town).is_empty());
    }

    #[test]
    fn nobody_works_the_land() {
        let mut state = state_with(0);
        add_parcel(&mut state, 1, ParcelKind::WOODLAND, 10_000);
        assert!(run(&state).is_empty());
    }
}
