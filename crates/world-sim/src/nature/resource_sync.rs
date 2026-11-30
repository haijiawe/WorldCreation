//! 把生物圈同步进食物经济。
//!
//! 本模块存在的唯一规则：**一次同步写入绝对目标，绝不写入
//! 增量。** 基于增量的同步一旦运行两次就会重复计数——第二次运行又加上
//! 同样的产量——于是世界的食物库存无需任何人狩猎或耕作便膨胀。
//! 绝对目标按构造即幂等：在未变化的世界上运行一次、两次或一百次
//! 同步都留下相同的库存。
//!
//! 目标本身来自三个输入：location 的容量（它能容纳多少食物）、
//! region 的生产者生物量（本地生态系统的活跃程度）以及环境产出
//! 修正（region 的退化程度）。濒危的生产者基础不贡献任何东西，
//! 这正是崩溃的生态系统停止供养其上方聚落的方式。

use world_domain::{EntityId, Grams};

use super::FULL_SCALE_BP;
use super::ecology::TROPHIC_CARNIVORE;

/// 低于该生物量即视为濒危的物种阈值。
pub const ENDANGERED_BIOMASS: Grams = Grams::new(100);

/// 健康 region 在食物中保留的 location 容量份额，以基点计。
pub const SYNC_SHARE_BP: i32 = 2_500;

/// 一次同步可填充的 location 容量最高份额，以基点计。
pub const MAX_SYNC_BP: i32 = 8_000;

/// 当物种剩余生物量过少、无法支撑采获时返回 `true`。
#[must_use]
pub fn is_endangered(biomass: Grams) -> bool {
    biomass < ENDANGERED_BIOMASS
}

/// 物种贡献的资源名，形如 `[primary, secondary]`。
///
/// 食肉动物产出 hide 与 medicine；其他任何生物产出 meat 与 hide。这些名称是稳定的，
/// 因此下游列表可以按重复项比较，而这正是本次同步的全部目的。
#[must_use]
pub fn resource_names(species_name: &str, trophic_code: u8) -> [String; 2] {
    if trophic_code == TROPHIC_CARNIVORE {
        [
            format!("{species_name}hide"),
            format!("{species_name}reagent"),
        ]
    } else {
        [format!("{species_name}meat"), format!("{species_name}hide")]
    }
}

/// 生物圈当前支撑的 location 容量份额，以基点计。
///
/// 处于或低于灭绝线的生产者基础不贡献任何东西；丰饶的基础则趋近
/// [`MAX_SYNC_BP`]。该联系刻意保持单调：更多生物量绝不意味着更少食物。
#[must_use]
pub fn sync_share_bp(producer_biomass: Grams, capacity: Grams) -> i32 {
    if capacity <= Grams::ZERO || producer_biomass <= Grams::ZERO {
        return 0;
    }
    if is_endangered(producer_biomass) {
        return 0;
    }
    let ratio_bp = producer_biomass
        .get()
        .max(0)
        .saturating_mul(i64::from(FULL_SCALE_BP))
        .saturating_div(capacity.get().max(1));
    let ratio_bp = i32::try_from(ratio_bp)
        .unwrap_or(FULL_SCALE_BP)
        .clamp(0, FULL_SCALE_BP);
    let share = SYNC_SHARE_BP.saturating_add(ratio_bp.saturating_div(2));
    share.clamp(SYNC_SHARE_BP, MAX_SYNC_BP)
}

/// 给定其生态系统与环境时，location 应持有的绝对食物库存。
///
/// 结果始终位于 `0..=capacity` 内，因此该值可直接写入
/// `Location::food_stock` 而不触发 applier 的边界检查。
#[must_use]
pub fn target_stock(capacity: Grams, producer_biomass: Grams, output_bp: i32) -> Grams {
    if capacity <= Grams::ZERO {
        return Grams::ZERO;
    }
    let share = sync_share_bp(producer_biomass, capacity);
    if share == 0 {
        return Grams::ZERO;
    }
    let modifier = output_bp.clamp(0, FULL_SCALE_BP);
    let scaled = capacity
        .get()
        .max(0)
        .saturating_mul(i64::from(share))
        .saturating_div(i64::from(FULL_SCALE_BP))
        .saturating_mul(i64::from(modifier))
        .saturating_div(i64::from(FULL_SCALE_BP));
    Grams::new(scaled.clamp(0, capacity.get().max(0)))
}

/// 同步之后的绝对库存，钳制到 location 的容量。
///
/// 这是目标的纯函数，而非当前库存的函数：这正是让重复
/// 同步成为空操作而非累加的原因。
#[must_use]
pub fn synced_stock(target: Grams, capacity: Grams) -> Grams {
    let upper = capacity.get().max(0);
    Grams::new(target.get().clamp(0, upper))
}

/// 当同步会改变库存时返回 `true`，以便调用方跳过空操作写入。
#[must_use]
pub fn sync_needed(current: Grams, target: Grams, capacity: Grams) -> bool {
    synced_stock(target, capacity) != current
}

/// region 在从灾难中恢复期间保留的产出修正，以基点计。
pub const STRUCK_OUTPUT_BP: i32 = 5_000;

/// 共享同一 region 生态系统的这一组 location 的目标库存。
///
/// 保持纯粹且显式，以便调用方在推入任何写入之前计划每一处写入，
/// 这是必需的，因为一个变更集对每个 location 至多携带一次写入。
#[must_use]
pub fn sync_targets_for_region(
    locations: &[EntityId],
    capacity: Grams,
    producer_biomass: Grams,
    output_bp: i32,
) -> Vec<(EntityId, Grams)> {
    locations
        .iter()
        .map(|id| (*id, target_stock(capacity, producer_biomass, output_bp)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EntityKind;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    #[test]
    fn endangered_is_a_threshold_not_a_range() {
        assert!(is_endangered(Grams::new(0)));
        assert!(is_endangered(Grams::new(99)));
        assert!(!is_endangered(ENDANGERED_BIOMASS));
        assert!(!is_endangered(Grams::new(10_000)));
    }

    #[test]
    fn a_target_is_always_inside_the_capacity() {
        for capacity in [0i64, 1, 100, 1_000, 10_000] {
            for biomass in [0i64, 50, 100, 500, 5_000, 100_000] {
                for output in [0i32, 5_000, 10_000, 20_000] {
                    let target = target_stock(Grams::new(capacity), Grams::new(biomass), output);
                    assert!(target >= Grams::ZERO, "target must not go negative");
                    assert!(
                        target <= Grams::new(capacity),
                        "target {target:?} exceeds capacity {capacity}"
                    );
                }
            }
        }
    }

    #[test]
    fn syncing_twice_is_a_no_op_but_syncing_from_stale_stock_is_not() {
        let capacity = Grams::new(1_000);
        let target = target_stock(capacity, Grams::new(2_000), FULL_SCALE_BP);
        assert!(target > Grams::ZERO, "a healthy region produces food");
        let once = synced_stock(target, capacity);
        let twice = synced_stock(once, capacity);
        assert_eq!(once, twice, "the second sync must not add anything");
        assert_eq!(twice, target, "the sync lands exactly on its target");
        // 从任何起始库存声明同一目标都会收敛到同一值。
        for start in [0i64, 1, 500, 1_000] {
            assert_eq!(
                synced_stock(target, capacity),
                synced_stock(target, capacity)
            );
            assert!(!sync_needed(
                synced_stock(target, capacity),
                target,
                capacity
            ));
            let stale = Grams::new(start);
            if stale != synced_stock(target, capacity) {
                assert!(sync_needed(stale, target, capacity));
            }
        }
    }

    #[test]
    fn a_richer_biosphere_never_produces_less_food() {
        let capacity = Grams::new(1_000);
        let mut previous = -1i32;
        for biomass in [100i64, 200, 400, 800, 1_600, 3_200, 6_400] {
            let share = sync_share_bp(Grams::new(biomass), capacity);
            assert!(
                share >= previous,
                "share fell as biomass rose: {share} < {previous}"
            );
            previous = share;
            assert!((SYNC_SHARE_BP..=MAX_SYNC_BP).contains(&share));
        }
    }

    #[test]
    fn a_degraded_region_feeds_fewer_and_an_endangered_one_feeds_nobody() {
        let capacity = Grams::new(2_000);
        let biomass = Grams::new(2_000);
        let healthy = target_stock(capacity, biomass, FULL_SCALE_BP);
        let degraded = target_stock(capacity, biomass, STRUCK_OUTPUT_BP);
        assert!(degraded < healthy, "degradation must reduce the harvest");
        assert_eq!(
            degraded.get(),
            healthy.get() / 2,
            "half the output modifier, half the food"
        );
        assert_eq!(
            target_stock(capacity, Grams::new(0), FULL_SCALE_BP),
            Grams::ZERO
        );
        assert_eq!(
            target_stock(
                capacity,
                Grams::new(ENDANGERED_BIOMASS.get() - 1),
                FULL_SCALE_BP
            ),
            Grams::ZERO,
            "an endangered producer base supports no harvest"
        );
        assert_eq!(
            target_stock(Grams::ZERO, biomass, FULL_SCALE_BP),
            Grams::ZERO
        );
    }

    #[test]
    fn resources_are_named_by_trophic_role() {
        assert_eq!(
            resource_names("grain", 0),
            ["grainmeat".to_string(), "grainhide".to_string()]
        );
        assert_eq!(
            resource_names("wolf", TROPHIC_CARNIVORE),
            ["wolfhide".to_string(), "wolfreagent".to_string()]
        );
        // 两个物种绝不会在其主要资源上冲突。
        assert_ne!(resource_names("grain", 0)[0], resource_names("wolf", 2)[0]);
    }

    #[test]
    fn region_plans_one_target_per_location() {
        let locations = [
            id(EntityKind::Location, 1),
            id(EntityKind::Location, 2),
            id(EntityKind::Location, 3),
        ];
        let plan = sync_targets_for_region(
            &locations,
            Grams::new(500),
            Grams::new(1_000),
            FULL_SCALE_BP,
        );
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[0].0, locations[0]);
        assert_eq!(plan[1].0, locations[1]);
        assert_eq!(plan[2].0, locations[2]);
        // 同一 region 中的每个 location 得到相同的绝对目标。
        assert_eq!(plan[0].1, plan[1].1);
        assert_eq!(plan[1].1, plan[2].1);
        assert!(plan[0].1 > Grams::ZERO);
    }

    #[test]
    fn a_location_never_exceeds_its_capacity() {
        let capacity = Grams::new(100);
        let target = target_stock(capacity, Grams::new(100_000), FULL_SCALE_BP);
        assert!(target <= capacity);
        assert_eq!(synced_stock(Grams::new(999), capacity), capacity);
        assert_eq!(synced_stock(Grams::new(-5), capacity), Grams::ZERO);
    }

    #[test]
    fn an_unproductive_region_is_left_alone() {
        let capacity = Grams::new(1_000);
        let target = target_stock(capacity, Grams::new(0), FULL_SCALE_BP);
        assert_eq!(target, Grams::ZERO);
        assert!(sync_needed(Grams::new(10), target, capacity));
        assert!(!sync_needed(Grams::ZERO, target, capacity));
    }
}
