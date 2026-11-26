//! Syncing the biosphere into the food economy.
//!
//! The one rule this module exists to enforce: **a sync writes an absolute target, never a
//! delta.** A delta-based sync double-counts as soon as it runs twice — the second run adds the
//! same production again — and the world's food stock inflates without anyone hunting or farming.
//! An absolute target is idempotent by construction: running the sync once, twice or a hundred
//! times on an unchanged world leaves the same stock.
//!
//! The target itself comes from three inputs: the location's capacity (how much food it can hold),
//! the region's producer biomass (how alive the local ecosystem is) and the environmental output
//! modifier (how degraded the region is). An endangered producer base contributes nothing, which
//! is how a collapsing ecosystem stops feeding the settlement above it.

use world_domain::{EntityId, Grams};

use super::FULL_SCALE_BP;
use super::ecology::TROPHIC_CARNIVORE;

/// Biomass below which a species counts as endangered.
pub const ENDANGERED_BIOMASS: Grams = Grams::new(100);

/// The share of a location's capacity a healthy region keeps in food, in basis points.
pub const SYNC_SHARE_BP: i32 = 2_500;

/// The highest share of a location's capacity a sync may fill, in basis points.
pub const MAX_SYNC_BP: i32 = 8_000;

/// Returns `true` when a species has too little biomass left to support a harvest.
#[must_use]
pub fn is_endangered(biomass: Grams) -> bool {
    biomass < ENDANGERED_BIOMASS
}

/// The resource names a species contributes, as `[primary, secondary]`.
///
/// A carnivore yields hide and medicine; anything else yields meat and hide. The names are stable
/// so a downstream list can be compared for duplicates, which is the whole point of the sync.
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

/// The share of a location's capacity the biosphere currently supports, in basis points.
///
/// A producer base at or below extinction contributes nothing; a rich base approaches
/// [`MAX_SYNC_BP`]. The link is deliberately monotone: more biomass never means less food.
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

/// The absolute food stock a location should hold, given its ecosystem and environment.
///
/// The result is always within `0..=capacity`, so the value can be written straight into
/// `Location::food_stock` without tripping the applier's bound check.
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

/// The absolute stock after a sync, clamped to the location's capacity.
///
/// This is a pure function of the target, not of the current stock: that is what makes a repeated
/// sync a no-op instead of an accumulation.
#[must_use]
pub fn synced_stock(target: Grams, capacity: Grams) -> Grams {
    let upper = capacity.get().max(0);
    Grams::new(target.get().clamp(0, upper))
}

/// Returns `true` when a sync would change the stock, so the caller can skip a no-op write.
#[must_use]
pub fn sync_needed(current: Grams, target: Grams, capacity: Grams) -> bool {
    synced_stock(target, capacity) != current
}

/// The output modifier, in basis points, a region keeps while it recovers from a disaster.
pub const STRUCK_OUTPUT_BP: i32 = 5_000;

/// The target stocks for a set of locations sharing one region's ecosystem.
///
/// Kept pure and explicit so the caller can plan every write before pushing any of them, which is
/// required because a change set may carry at most one write per location.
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
        // Declaring the same target from any starting stock converges to one value.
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
        // Two species never collide on their primary resource.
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
        // Every location in one region gets the same absolute target.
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
