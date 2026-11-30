//! 土地：谁需要地，地就给谁划出来（JOB-0096）。
//!
//! 世界生成器只造地形与人，不造地块：一片地之所以存在，是因为**有人要用它**。
//! 所以每一「天」（二十四 tick）这个系统按居民数与新需求划一次地：
//!
//! * 宅地（urban）：每个居民 'URBAN_AREA_BP_PER_RESIDENT' 份额，凑够一块就划一块；
//! * 乡野地（耕地/牧场/林地/矿地/水面）：按地点所在 region 的气候各划一块，
//!   给后面的种植、放牧、伐木、采矿留位置。
//!
//! # 为什么按气候划，而不是按「需要」划
//!
//! 一块林地能砍出木材，一块矿地能挖出矿石，这是地形给的，不是人挑的。气候决定一个地点
//! 天生适合什么，于是它先得到那一类地；人多了再补宅地。
//!
//! # 不变量
//!
//! * 同一地点全部地块的面积合计不超过 10_000 份额（applier 校验，这里先用预算算好）；
//! * 地块 id 只能是下一个未发的号，系统不能挑号；
//! * 没有人住的地点不划地。

use world_domain::{
    BasisPoints, Cadence, EntityId, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::material::{
    ParcelKind, area_used_bp, deposit_id_after, deposit_reserve_for, parcel_id_after,
};
use crate::state::{GoodId, WorldState};
use crate::system::{System, SystemContext};

/// 土地系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(38);

/// 一天等于二十四 tick（默认时钟十二 tick 半天）。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 节奏：一天一次。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 一个居民占多少宅地，千分之一。三十六个居民就是三千六百份额，刚好够一个村子。
pub const URBAN_AREA_BP_PER_RESIDENT: u32 = 100;

/// 一块宅地的面积，千分之一。
pub const URBAN_PARCEL_BP: u32 = 500;

/// 一块乡野地的面积，千分之一。
pub const COUNTRYSIDE_PARCEL_BP: u32 = 2_000;

/// 地租，千分之一。收租排在 JOB-0097 的职业与劳动里，这里只记下数。
pub const RENT_BP: BasisPoints = BasisPoints::new(500);

/// 全部地块面积的合计上限，与 applier 的校验同一个数。
pub const LOCATION_AREA_CAP_BP: u32 = 10_000;

/// 土地系统的静态描述。
///
/// 读地形（气候）、人（谁要地）与物质层已有的地，只写物质层。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Physical, StateLens::Society, StateLens::Material],
    &[StateLens::Material],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 按居民数与气候划地。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LandSystem;

impl LandSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for LandSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let mut planned_index: u64 = 0;
        let mut planned_deposits: u64 = 0;
        for (location_id, location) in &cx.state.physical.locations {
            let residents = alive_at(cx.state, *location_id);
            if residents == 0 {
                continue;
            }
            let mut used = area_used_bp(cx.state, *location_id);
            let mut kinds_here = existing_kinds(cx.state, *location_id);
            // 乡野地块多大由这一世界的规则给（JOB-0114），不再是写死的两千份额。
            let parcel_bp = cx.state.rules.countryside_parcel_bp;

            // 先给这块地它天生该有的东西：林地、矿地、水面、牧场、耕地。
            let climate = cx
                .state
                .physical
                .regions
                .get(&location.region)
                .map_or(0, |region| region.climate_code);
            for kind in countryside_kinds(climate) {
                if kinds_here.contains(kind) {
                    continue;
                }
                if used.saturating_add(parcel_bp) > LOCATION_AREA_CAP_BP {
                    continue;
                }
                let parcel = parcel_id_after(cx.state, planned_index);
                let area_bp = BasisPoints::new(i32::try_from(parcel_bp).unwrap_or(0));
                out.push(Mutation::FoundParcel {
                    id: parcel,
                    location: *location_id,
                    kind: *kind,
                    area_bp,
                    holder: None,
                    rent_bp: RENT_BP,
                });
                // 矿地底下有脉，但脉要等这块地落库之后的下一轮才登记（JOB-0104）。
                //
                // applier 按 `(aggregate_kind, subject)` 排序落地，"deposit" 排在
                // "parcel" 前面，所以同一次变更里不能既开地又开脉——脉会指向一块
                // 还没落库的地。改成下一轮巡检时补登记，晚一天，但顺序永远成立。
                planned_index = planned_index.saturating_add(1);
                used = used.saturating_add(parcel_bp);
                kinds_here.push(*kind);
            }

            // 已经落库的矿地：还没登记矿脉的，这一轮补上（JOB-0104）。
            //
            // 储量按地块面积发：一块两千份额的矿地埋四千克矿石，够采几十天。
            for parcel in cx.state.material.parcels.values() {
                if parcel.location != *location_id || parcel.kind != ParcelKind::MINE {
                    continue;
                }
                if cx
                    .state
                    .material
                    .deposits
                    .values()
                    .any(|deposit| deposit.parcel == parcel.id)
                {
                    continue;
                }
                out.push(Mutation::FoundDeposit {
                    id: deposit_id_after(cx.state, planned_deposits),
                    location: *location_id,
                    parcel: parcel.id,
                    good: GoodId::ORE.code(),
                    reserve_g: deposit_reserve_for(parcel.area_bp).get(),
                });
                planned_deposits = planned_deposits.saturating_add(1);
            }

            // 再按人头补宅地：居民越多，宅地越大，到上限为止。
            let wanted = residents
                .saturating_mul(URBAN_AREA_BP_PER_RESIDENT)
                .min(LOCATION_AREA_CAP_BP);
            let mut urban = urban_area_bp(cx.state, *location_id);
            while urban.saturating_add(URBAN_PARCEL_BP) <= wanted
                && used.saturating_add(URBAN_PARCEL_BP) <= LOCATION_AREA_CAP_BP
            {
                out.push(Mutation::FoundParcel {
                    id: parcel_id_after(cx.state, planned_index),
                    location: *location_id,
                    kind: ParcelKind::URBAN,
                    area_bp: BasisPoints::new(i32::try_from(URBAN_PARCEL_BP).unwrap_or(0)),
                    holder: None,
                    rent_bp: RENT_BP,
                });
                planned_index = planned_index.saturating_add(1);
                urban = urban.saturating_add(URBAN_PARCEL_BP);
                used = used.saturating_add(URBAN_PARCEL_BP);
            }
        }
        Ok(())
    }
}

/// 这个地点上还活着的人数。
fn alive_at(state: &WorldState, location: EntityId) -> u32 {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == location)
        .count()
        .try_into()
        .unwrap_or(u32::MAX)
}

/// 这个地点已经有哪些用途的地。
fn existing_kinds(state: &WorldState, location: EntityId) -> Vec<ParcelKind> {
    let mut kinds: Vec<ParcelKind> = state
        .material
        .parcels
        .values()
        .filter(|parcel| parcel.location == location)
        .map(|parcel| parcel.kind)
        .collect();
    kinds.sort_by_key(|kind| kind.code());
    kinds.dedup();
    kinds
}

/// 这个地点的宅地面积合计。
fn urban_area_bp(state: &WorldState, location: EntityId) -> u32 {
    state
        .material
        .parcels
        .values()
        .filter(|parcel| parcel.location == location && parcel.kind == ParcelKind::URBAN)
        .map(|parcel| u32::try_from(parcel.area_bp.get()).unwrap_or(0))
        .fold(0u32, |total, area| total.saturating_add(area))
}

/// 一种气候天生适合哪些乡野用途。
///
/// 序号是 biosphere.json 里 climate_codes 的下标，与 Region.climate_code 同一个编码。
/// 冰原什么都不长，所以那里只有人自己带去的宅地。
fn countryside_kinds(climate_code: u8) -> &'static [ParcelKind] {
    match climate_code {
        0 | 1 => &[ParcelKind::ARABLE, ParcelKind::WOODLAND],
        2 => &[ParcelKind::ARABLE, ParcelKind::PASTURE],
        3 | 4 => &[ParcelKind::MINE],
        5 => &[ParcelKind::PASTURE],
        6 | 7 => &[ParcelKind::ARABLE, ParcelKind::WOODLAND],
        8 => &[ParcelKind::ARABLE, ParcelKind::PASTURE, ParcelKind::WATER],
        9 => &[ParcelKind::ARABLE, ParcelKind::WOODLAND],
        10 => &[ParcelKind::PASTURE],
        11 => &[ParcelKind::WOODLAND],
        12 => &[ParcelKind::PASTURE],
        13 => &[],
        14 => &[ParcelKind::MINE, ParcelKind::PASTURE],
        _ => &[ParcelKind::ARABLE],
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{BasisPoints, EntityKind, Grams, Tick};

    use super::*;
    use crate::state::{Being, Location, Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn place() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn state_with(climate: u8, beings: u128) -> WorldState {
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
                        climate_code: climate,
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
        LandSystem::new()
            .run(&context(state), &mut changes)
            .expect("land system runs");
        changes.as_slice().to_vec()
    }

    fn kinds(changes: &[Mutation]) -> Vec<ParcelKind> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::FoundParcel { kind, .. } => Some(*kind),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_settlement_gets_the_land_its_climate_offers() {
        // 温带雨林（气候 0）天生是耕地与林地。四个人要 400 份额宅地，不够一块 500，所以只有乡野地。
        let changes = run(&state_with(0, 4));
        assert_eq!(
            kinds(&changes),
            vec![ParcelKind::ARABLE, ParcelKind::WOODLAND]
        );
    }

    #[test]
    fn land_follows_the_people_and_never_overfills_a_site() {
        let changes = run(&state_with(0, 36));
        let kinds = kinds(&changes);
        let urban = kinds
            .iter()
            .filter(|kind| **kind == ParcelKind::URBAN)
            .count();
        assert_eq!(
            urban, 7,
            "36 people want 3,600 bp, which is seven 500 bp plots"
        );
        let total: i32 = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::FoundParcel { area_bp, .. } => Some(area_bp.get()),
                _ => None,
            })
            .sum();
        assert!(
            total <= 10_000,
            "a site cannot hand out more than its whole area"
        );
    }

    #[test]
    fn nobody_means_no_land() {
        assert!(run(&state_with(0, 0)).is_empty());
    }

    #[test]
    fn an_ice_cap_offers_no_countryside() {
        // 气候 13 是冰原：那里什么都不长，人只能自己圈宅地。
        assert_eq!(kinds(&run(&state_with(13, 36))), vec![ParcelKind::URBAN; 7]);
    }
}
