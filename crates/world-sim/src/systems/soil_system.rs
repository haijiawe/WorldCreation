//! `soil`（id 56）：耕地表土的年侵蚀（R78）。
//!
//! # 一个世界年做什么
//!
//! 1. 只在本年的最后一个日界运行（`day_index % days_per_year == days_per_year - 1`）；
//! 2. 对每个至少有一块 `ParcelKind::ARABLE` 地块的区域：
//!    - 取该区域气候的 [`world_hydro::soil::SoilProfile`] 与 R76 派生的 `slope_bp`；
//!    - 按耕地面积加权求区域改良度，换成 USLE 的 `P` 因子（R79）；
//!    - 用
//!      [`world_hydro::soil::annual_loss_t_per_ha_x100_with_slope_and_practice`]
//!      算年侵蚀 `A`；
//!    - `loss_mm_x100 = A / 13`（1 mm 表土 = 13 t/ha，容重 1.3 t/m³）；
//!    - 写 `SetSoilDepth`，厚度不低于 0；
//! 3. 没有耕地的区域不写；`A < 13` 的区域年损失不足 0.01 mm，也不写。
//!
//! # 为什么按年
//!
//! USLE 的 `A` 是年率。按日做整数除法会把 `A=7,418` 的 1.56 mm_x100/日截成 1，
//! 年损失少 36%。年边界一次结算精确到 0.01 mm；代价是年内表土不变。
//!
//! # 确定性
//!
//! 没有随机数、没有浮点、没有 `HashMap` 遍历：区域按 `BTreeMap` 顺序扫，地块也按
//! `BTreeMap` 顺序扫；同一份状态永远得到同一个厚度。

use world_domain::{
    Cadence, EntityId, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// 土壤系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(56);

/// 一天等于二十四 tick，与政治、舆论、地块、年龄系统同一个时钟。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 注册表登记的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 土壤系统的静态描述。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::CommitFacts,
    &[StateLens::Physical, StateLens::Material],
    &[StateLens::Physical],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 每年结算一次耕地表土侵蚀。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoilSystem;

impl SoilSystem {
    /// 创建一个系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for SoilSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let state = cx.state;
        if !is_world_year_end(state, cx) {
            return Ok(());
        }
        for region in state.physical.regions.values() {
            if !region_has_arable(state, region.id) {
                continue;
            }
            let Some(profile) = world_hydro::soil::profile_for_climate(region.climate_code) else {
                continue;
            };
            let slope_bp =
                i32::try_from(crate::terrain::region_slope_bp(region)).unwrap_or(i32::MAX);
            let practice_bp = region_arable_support_practice_bp(state, region.id, slope_bp);
            let annual = world_hydro::soil::annual_loss_t_per_ha_x100_with_slope_and_practice(
                profile,
                world_hydro::soil::ARABLE_COVER_BP,
                slope_bp,
                practice_bp,
            );
            let loss = world_hydro::soil::annual_topsoil_loss_mm_x100(annual);
            if loss <= 0 {
                continue;
            }
            let current = state.soil.depth_of(region.id);
            let next = current
                .saturating_sub(i32::try_from(loss).unwrap_or(i32::MAX))
                .max(0);
            if next < current {
                out.push(Mutation::SetSoilDepth {
                    region: region.id,
                    topsoil_mm_x100: next,
                });
            }
        }
        Ok(())
    }
}

/// 当前 tick 是否是本年的最后一个日界（tick 0 所在的第一天不算年尾）。
///
/// `advance_once` 在 tick `T` 运行系统后把状态推进到 `T + 1`，所以
/// `day_index == days_per_year - 1` 的那一天，正好是 8,760 tick 存档里
/// 已经走完的最后一个世界日。把年侵蚀放在这里，8,760 tick 的世界
/// 才带着第一年的 5.70 mm 损失，而不是等到下一次推进才补。
fn is_world_year_end(state: &WorldState, cx: &SystemContext<'_>) -> bool {
    let ticks_per_day = u64::from(state.rules.ticks_per_day.max(1));
    let days_per_year = u64::from(state.rules.days_per_year.max(1));
    let day = cx.tick.get() / ticks_per_day;
    day % days_per_year == days_per_year - 1
}

/// 这个区域是否至少有一块耕地。
fn region_has_arable(state: &WorldState, region: EntityId) -> bool {
    state.material.parcels.values().any(|parcel| {
        parcel.kind == crate::material::ParcelKind::ARABLE
            && state
                .physical
                .locations
                .get(&parcel.location)
                .is_some_and(|location| location.region == region)
    })
}

/// 这个区域耕地改良度的面积加权值，0…10,000。
///
/// 只统计耕地；非耕地不参与。区域没有耕地时返回 0（调用方在此之前已经跳过），
/// 权重按 `area_bp` 计，面积 0 的地块不占权重。`worldctl info.soil` 也读这条
/// 纯函数，避免投影与系统各写一份加权。
#[must_use]
pub fn region_arable_improved_bp(state: &WorldState, region: EntityId) -> i32 {
    let mut weighted = 0_i64;
    let mut area = 0_i64;
    for parcel in state.material.parcels.values() {
        if parcel.kind != crate::material::ParcelKind::ARABLE {
            continue;
        }
        let Some(location) = state.physical.locations.get(&parcel.location) else {
            continue;
        };
        if location.region != region {
            continue;
        }
        let parcel_area = i64::from(parcel.area_bp.get().max(0));
        weighted = weighted.saturating_add(
            parcel_area.saturating_mul(i64::from(parcel.improved_bp.get().clamp(0, 10_000))),
        );
        area = area.saturating_add(parcel_area);
    }
    if area <= 0 {
        return 0;
    }
    i32::try_from(weighted / area).unwrap_or(0)
}

/// 这个区域耕地 `P` 的面积加权值，0…10,000（R81）。
///
/// 每块耕地先按自己的措施、改良度与区域坡度算 `P`，再按 `area_bp` 加权。
/// **不能**先平均改良度再算 `P`：`contour` 的 `P` 是坡度与改良度的非线性函数，
/// 先平均会得到一个世界上不存在的“平均地块”。
#[must_use]
pub fn region_arable_support_practice_bp(
    state: &WorldState,
    region: EntityId,
    slope_bp: i32,
) -> i32 {
    let mut weighted = 0_i64;
    let mut area = 0_i64;
    let mut all_generic = true;
    for parcel in state.material.parcels.values() {
        if parcel.kind != crate::material::ParcelKind::ARABLE {
            continue;
        }
        let Some(location) = state.physical.locations.get(&parcel.location) else {
            continue;
        };
        if location.region != region {
            continue;
        }
        let parcel_area = i64::from(parcel.area_bp.get().max(0));
        let practice = state.parcel_practices.practice_of(parcel.id);
        if practice != crate::practice::ParcelPractice::GENERIC {
            all_generic = false;
        }
        let p = world_hydro::soil::support_practice_factor_bp_with_practice(
            parcel.improved_bp.get(),
            practice.code(),
            slope_bp,
        );
        weighted = weighted.saturating_add(parcel_area.saturating_mul(i64::from(p)));
        area = area.saturating_add(parcel_area);
    }
    if area <= 0 {
        return 0;
    }
    if all_generic {
        // R79 的世界没有 `PracticeBook`，这里必须逐位回到旧公式：先面积加权改良度，
        // 再算 P。逐块 P 加权在数学上等价，但整数除法可能差 1 个基点；旧世界不能
        // 因为 R81 的聚合顺序变化而换一个 P。
        return world_hydro::soil::support_practice_factor_bp(region_arable_improved_bp(
            state, region,
        ));
    }
    i32::try_from(weighted / area).unwrap_or(0)
}

/// 这个区域耕地中 `contour` 的面积占比，0…10,000（R81）。
#[must_use]
pub fn region_arable_contour_area_bp(state: &WorldState, region: EntityId) -> i32 {
    let mut contour = 0_i64;
    let mut area = 0_i64;
    for parcel in state.material.parcels.values() {
        if parcel.kind != crate::material::ParcelKind::ARABLE {
            continue;
        }
        let Some(location) = state.physical.locations.get(&parcel.location) else {
            continue;
        };
        if location.region != region {
            continue;
        }
        let parcel_area = i64::from(parcel.area_bp.get().max(0));
        area = area.saturating_add(parcel_area);
        if state.parcel_practices.practice_of(parcel.id) == crate::practice::ParcelPractice::CONTOUR
        {
            contour = contour.saturating_add(parcel_area);
        }
    }
    if area <= 0 {
        return 0;
    }
    i32::try_from(contour.saturating_mul(10_000) / area).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use world_domain::units::{BasisPoints, Grams};
    use world_domain::{EntityId, EntityKind, Tick};

    use super::*;
    use crate::material::{Parcel, ParcelKind};
    use crate::state::{Location, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test id")
    }

    fn region_id() -> EntityId {
        id(EntityKind::Region, 1)
    }

    fn location_id() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn parcel_id() -> EntityId {
        id(EntityKind::Parcel, 1)
    }

    fn state_with(climate_code: u8, kind: ParcelKind) -> WorldState {
        let mut state = WorldState::default();
        let region = region_id();
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "r".to_owned(),
                climate_code,
                food_capacity: Grams::new(1_000_000),
                x: 0,
                y: 0,
            },
        );
        let location = location_id();
        state.physical.locations.insert(
            location,
            Location {
                id: location,
                region,
                name: "l".to_owned(),
                food_stock: Grams::new(0),
                food_capacity: Grams::new(0),
                regen_per_tick: Grams::new(0),
            },
        );
        state.material.parcels.insert(
            parcel_id(),
            Parcel {
                id: parcel_id(),
                location,
                kind,
                area_bp: BasisPoints::new(10_000),
                holder: None,
                rent_bp: BasisPoints::new(0),
                improved_bp: BasisPoints::new(0),
                arrears_days: 0,
            },
        );
        state
    }

    fn run_at(state: &WorldState, tick: u64) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        let context = SystemContext {
            state,
            tick: Tick::new(tick),
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::new(tick)),
            events: &[],
        };
        SoilSystem::new()
            .run(&context, &mut changes)
            .expect("soil system runs");
        changes.iter().cloned().collect()
    }

    fn depth_change(changes: &[Mutation]) -> Option<i32> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::SetSoilDepth {
                topsoil_mm_x100, ..
            } => Some(*topsoil_mm_x100),
            _ => None,
        })
    }

    #[test]
    fn a_year_end_erodes_arable_land_once() {
        let state = state_with(0, ParcelKind::ARABLE);
        assert!(
            depth_change(&run_at(&state, 8_735)).is_none(),
            "年尾之前不该动土"
        );
        let changes = run_at(&state, 8_736);
        assert_eq!(
            depth_change(&changes),
            Some(30_000 - 570),
            "雨林 7,418 × 0.01 t/ha 一年应冲掉 5.70 mm"
        );
        assert!(
            depth_change(&run_at(&state, 8_760)).is_none(),
            "同一世界年只结算一次"
        );
    }

    #[test]
    fn non_arable_land_does_not_erode() {
        let state = state_with(0, ParcelKind::PASTURE);
        assert!(run_at(&state, 8_760).is_empty(), "牧场不按耕地表土结算");
    }

    #[test]
    fn full_improvement_halves_the_annual_topsoil_loss() {
        let mut state = state_with(0, ParcelKind::ARABLE);
        state
            .material
            .parcels
            .get_mut(&parcel_id())
            .expect("parcel")
            .improved_bp = BasisPoints::new(10_000);
        assert_eq!(
            depth_change(&run_at(&state, 8_736)),
            Some(30_000 - 285),
            "P=0.50 应把雨林的 5.70 mm 年损失减到 2.85 mm"
        );
    }

    #[test]
    fn the_region_improvement_is_weighted_by_arable_area() {
        let mut state = state_with(0, ParcelKind::ARABLE);
        state
            .material
            .parcels
            .get_mut(&parcel_id())
            .expect("parcel")
            .area_bp = BasisPoints::new(2_500);
        state
            .material
            .parcels
            .get_mut(&parcel_id())
            .expect("parcel")
            .improved_bp = BasisPoints::new(10_000);
        let other = id(EntityKind::Parcel, 2);
        state.material.parcels.insert(
            other,
            Parcel {
                id: other,
                location: location_id(),
                kind: ParcelKind::ARABLE,
                area_bp: BasisPoints::new(7_500),
                holder: None,
                rent_bp: BasisPoints::new(0),
                improved_bp: BasisPoints::new(0),
                arrears_days: 0,
            },
        );
        assert_eq!(
            region_arable_improved_bp(&state, region_id()),
            2_500,
            "2,500/10,000 的耕地改良度应加权出 2,500"
        );
    }

    #[test]
    fn contour_practice_is_weighted_per_parcel_not_after_averaging() {
        let mut state = state_with(0, ParcelKind::ARABLE);
        state
            .material
            .parcels
            .get_mut(&parcel_id())
            .expect("parcel")
            .area_bp = BasisPoints::new(2_500);
        state
            .material
            .parcels
            .get_mut(&parcel_id())
            .expect("parcel")
            .improved_bp = BasisPoints::new(10_000);
        state
            .parcel_practices
            .set_practice(parcel_id(), crate::practice::ParcelPractice::CONTOUR);
        let other = id(EntityKind::Parcel, 2);
        state.material.parcels.insert(
            other,
            Parcel {
                id: other,
                location: location_id(),
                kind: ParcelKind::ARABLE,
                area_bp: BasisPoints::new(7_500),
                holder: None,
                rent_bp: BasisPoints::new(0),
                improved_bp: BasisPoints::new(0),
                arrears_days: 0,
            },
        );
        assert_eq!(region_arable_improved_bp(&state, region_id()), 2_500);
        assert_eq!(
            region_arable_support_practice_bp(&state, region_id(), 300),
            8_750,
            "2,500 面积给 P=5,000、7,500 面积给 P=10,000，加权应为 8,750"
        );
        assert_eq!(region_arable_contour_area_bp(&state, region_id()), 2_500);
    }

    #[test]
    fn thirty_years_thin_the_topsoil_and_lower_the_yield() {
        let mut state = state_with(0, ParcelKind::ARABLE);
        let mut depth = world_hydro::soil::INITIAL_TOPSOIL_MM_X100;
        for year in 1..=30 {
            let tick = year * 8_760 - 24;
            let changes = run_at(&state, tick);
            let next = depth_change(&changes).expect("each year should erode");
            assert!(next < depth, "第 {year} 年厚度 {next} 没有低于 {depth}");
            depth = next;
            state.soil.set_depth(region_id(), depth);
        }
        assert_eq!(depth, 30_000 - 30 * 570);
        assert!(
            depth < world_hydro::soil::SHALLOW_TOPSOIL_MM_X100,
            "30 年后应进入 200 mm 以下的折产区"
        );
        let factor = world_hydro::soil::topsoil_depth_factor_bp(depth);
        assert!(factor < 10_000, "30 年后产量因子 {factor} 应低于 1");
        let deep = world_hydro::soil::farming_soil_bp_with_slope_and_depth(
            0,
            0,
            world_hydro::soil::INITIAL_TOPSOIL_MM_X100,
        );
        let thin = world_hydro::soil::farming_soil_bp_with_slope_and_depth(0, 0, depth);
        assert!(thin < deep, "薄土收成 {thin} 应低于厚土 {deep}");
    }
}
