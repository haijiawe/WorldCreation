//! Predation: who may eat whom, how likely a hunt is to succeed, and the injury the attempt can
//! leave behind.
//!
//! The habitat gate is the load-bearing rule of this module: a carnivore in the wrong region is
//! not "unlikely" to eat, its catch chance is undefined because [`is_predator_of`] and the
//! hunting entry point both require the two species to share a habitat. That is what makes the
//! habitat field meaningful instead of decorative.
//!
//! Injury is deliberately a *behaviour-layer* number owned by this module. It never writes the
//! injury into a population health field: the old engine's creature behaviour component records
//! injury separately for exactly this reason, and it makes the effective health of an individual
//! `health - injury`, a value that can be recomputed at any time.

use world_domain::Grams;

use crate::state::WorldState;

use super::FULL_SCALE_BP;
use super::ecology::{TROPHIC_CARNIVORE, TROPHIC_HERBIVORE, biomass_of, habitat, trophic_of};
use super::geography::scale_grams;

/// The rank of a producer in the food chain.
pub const RANK_PRODUCER: u8 = 0;

/// The rank of a herbivore in the food chain.
pub const RANK_HERBIVORE: u8 = 1;

/// The rank of a carnivore in the food chain.
pub const RANK_CARNIVORE: u8 = 2;

/// The chance of a successful hunt on a calm day, in basis points.
pub const HUNT_BASE_CATCH_BP: i32 = 3_500;

/// The catch malus for hunting at night, in basis points of the base chance.
pub const NIGHT_CATCH_BP: i32 = 700;

/// The catch bonus a chase earns, in basis points per hour.
pub const CHASE_BONUS_BP_PER_HOUR: i32 = 800;

/// The catch malus per extra head in the prey herd, in basis points.
///
/// A herd dilutes a predator's chance: this is the "many eyes" effect, and it is why herd size
/// matters to the outcome rather than only to the read model.
pub const HERD_DILUTION_BP_PER_HEAD: i32 = 150;

/// The largest herd a dilution penalty is computed for.
pub const HERD_MAX_HEAD: u32 = 8;

/// The biomass of one head in a herd, used to turn a biomass into a head count.
pub const HERD_HEAD_MASS: Grams = Grams::new(1_000);

/// The fraction of a prey's biomass a predator takes from one successful hunt, in basis points.
pub const PREY_DEFENSE_BP: i32 = 600;

/// The base injury risk of a hunt, in basis points.
pub const INJURY_RISK_BP: i32 = 900;

/// The injury a prey inflicts when a hunt succeeds against it, in basis points.
pub const INJURY_ON_CAPTURE_BP: i32 = 400;

/// The injury a failed hunt leaves on the predator, in basis points.
pub const INJURY_ON_FAILURE_BP: i32 = 150;

/// How much injury heals per day, in basis points.
pub const INJURY_HEAL_BP_PER_DAY: i32 = 50;

/// The highest injury a creature can carry.
pub const MAX_INJURY_BP: i32 = 10_000;

/// The food-chain rank of a trophic code.
#[must_use]
pub const fn rank_of(trophic: u8) -> Option<u8> {
    match trophic {
        0 => Some(RANK_PRODUCER),
        1 => Some(RANK_HERBIVORE),
        2 => Some(RANK_CARNIVORE),
        _ => None,
    }
}

/// Returns `true` when `predator` may eat `prey` at all, ignoring where they are.
///
/// A predator eats exactly one rank below it: herbivores eat producers, carnivores eat
/// herbivores. Carnivores do not eat each other here (there is no cannibalism model), and a
/// species never eats itself.
#[must_use]
pub fn can_eat(predator_trophic: u8, prey_trophic: u8) -> bool {
    match (rank_of(predator_trophic), rank_of(prey_trophic)) {
        (Some(predator), Some(prey)) => predator > RANK_PRODUCER && predator == prey + 1,
        _ => false,
    }
}

/// Returns `true` when `predator` may eat `prey` in this world right now.
///
/// Both species must be on the roster, the trophic relation must hold, and they must share a
/// habitat. This is the gate the hunting system calls, so a predator outside its habitat cannot
/// hunt no matter how its numbers look.
#[must_use]
pub fn is_predator_of(
    state: &WorldState,
    predator: world_domain::EntityId,
    prey: world_domain::EntityId,
) -> bool {
    if predator == prey {
        return false;
    }
    let (Some(predator_trophic), Some(prey_trophic)) =
        (trophic_of(state, predator), trophic_of(state, prey))
    else {
        return false;
    };
    can_eat(predator_trophic, prey_trophic) && super::ecology::shares_habitat(state, predator, prey)
}

/// The head count a prey biomass represents, clamped to the modelled herd size.
#[must_use]
pub fn herd_size(biomass: Grams) -> u32 {
    if biomass.get() <= 0 {
        return 0;
    }
    let heads = biomass.get() / HERD_HEAD_MASS.get().max(1);
    let heads = u32::try_from(heads).unwrap_or(HERD_MAX_HEAD);
    heads.clamp(1, HERD_MAX_HEAD)
}

/// The defence a prey puts up, in basis points, from its biomass relative to the predator.
///
/// Bigger prey defend better, which is why a wolf hunts a herd of grazers and not a lone adult.
/// The result is capped at the full scale so it can be used as a multiplier directly.
#[must_use]
pub fn prey_defense_bp(prey: Grams, predator: Grams) -> i32 {
    if predator.get() <= 0 {
        return 0;
    }
    let ratio = prey
        .get()
        .saturating_mul(10_000)
        .saturating_div(predator.get().max(1));
    let scaled = scale_grams(
        Grams::new(PREY_DEFENSE_BP.into()),
        ratio.clamp(0, 10_000),
        10_000,
    );
    scaled.get().clamp(0, i64::from(FULL_SCALE_BP)) as i32
}

/// The chance a hunt succeeds, in basis points, given the numbers on both sides.
///
/// Every argument moves the chance in the direction a player would expect: a herd and a healthy
/// prey lower it, night lowers it, a chase and a wounded predator... also lower it, because a
/// wounded hunter is a worse hunter. The result is clamped to `0..=10_000`.
#[must_use]
pub fn catch_bp(
    prey_biomass: Grams,
    predator_biomass: Grams,
    herd_head: u32,
    night: bool,
    chase_hours: u32,
    injury_bp: i32,
) -> i32 {
    let mut chance = HUNT_BASE_CATCH_BP;
    // Herd dilution: each head beyond the first hides the prey a little better.
    let extra_heads = herd_head.saturating_sub(1).min(HERD_MAX_HEAD - 1);
    let dilution = i32::try_from(extra_heads).unwrap_or(0) * HERD_DILUTION_BP_PER_HEAD;
    chance -= dilution;
    // Prey defence: how much mass the prey can bring to the fight.
    chance -= prey_defense_bp(prey_biomass, predator_biomass) / 10;
    // Night: a hunter that cannot see hunts worse.
    if night {
        chance -= NIGHT_CATCH_BP;
    }
    // A chase improves the position.
    let chase = i32::try_from(chase_hours)
        .unwrap_or(0)
        .saturating_mul(CHASE_BONUS_BP_PER_HOUR);
    chance += chase;
    // A wounded hunter is a worse hunter.
    let injury = injury_bp.clamp(0, MAX_INJURY_BP);
    chance = scale_i32(chance, FULL_SCALE_BP - injury, FULL_SCALE_BP);
    chance.clamp(0, FULL_SCALE_BP)
}

/// The injury a hunt inflicts, in basis points: on the prey when it is caught, on the predator
/// when it is not.
#[must_use]
pub fn hunt_injury_bp(caught: bool, prey_defense_bp: i32) -> i32 {
    if caught {
        INJURY_ON_CAPTURE_BP
            .saturating_add(prey_defense_bp / 4)
            .clamp(0, MAX_INJURY_BP)
    } else {
        INJURY_ON_FAILURE_BP
    }
}

/// The chance a hunt risks injury at all, in basis points.
#[must_use]
pub fn injury_risk_bp(prey_defense_bp: i32) -> i32 {
    INJURY_RISK_BP
        .saturating_add(prey_defense_bp / 2)
        .clamp(0, FULL_SCALE_BP)
}

/// Applies one day of healing to an injury, never going below zero.
#[must_use]
pub fn heal_injury(injury_bp: i32) -> i32 {
    injury_bp.saturating_sub(INJURY_HEAL_BP_PER_DAY).max(0)
}

/// The biomass a successful hunt moves, clamped to what the prey actually holds.
#[must_use]
pub fn hunt_amount(prey_biomass: Grams, predator_biomass: Grams, catch_bp: i32) -> Grams {
    if prey_biomass.get() <= 0 || predator_biomass.get() <= 0 {
        return Grams::ZERO;
    }
    let wanted = scale_grams(
        predator_biomass,
        i64::from(catch_bp.clamp(0, FULL_SCALE_BP)),
        i64::from(FULL_SCALE_BP),
    );
    Grams::new(wanted.get().clamp(0, prey_biomass.get()))
}

/// The effective health of an individual: its health minus the injury it carries.
///
/// Kept as a pure function so the read model and the behaviour layer agree, and so a test can
/// show that an injury never edits the health field itself.
#[must_use]
pub fn effective_health_bp(health_bp: i32, injury_bp: i32) -> i32 {
    health_bp
        .clamp(0, FULL_SCALE_BP)
        .saturating_sub(injury_bp.clamp(0, MAX_INJURY_BP))
        .clamp(0, FULL_SCALE_BP)
}

/// Multiplies two basis-point values and divides back down, rounding towards zero.
fn scale_i32(value: i32, numerator: i32, denominator: i32) -> i32 {
    if denominator == 0 {
        return 0;
    }
    let product = i64::from(value) * i64::from(numerator);
    i32::try_from(product / i64::from(denominator)).unwrap_or(i32::MAX)
}

/// The predators that can hunt a given prey in its habitat.
#[must_use]
pub fn predators_of(
    state: &WorldState,
    prey: world_domain::EntityId,
) -> Vec<world_domain::EntityId> {
    let Some(prey_habitat) = habitat(state, prey) else {
        return Vec::new();
    };
    let _ = prey_habitat;
    state
        .ecology
        .species
        .iter()
        .filter(|record| is_predator_of(state, record.id, prey))
        .map(|record| record.id)
        .collect()
}

/// Whether a predator has enough biomass to bother hunting.
#[must_use]
pub fn is_hungry_enough(state: &WorldState, predator: world_domain::EntityId) -> bool {
    biomass_of(state, predator).get() < super::ecology::BIRTH_MIN_BIOMASS.get()
}

/// The trophic code a carnivore hunts, exposed for tests and read models.
#[must_use]
pub const fn prey_trophic_of(predator_trophic: u8) -> Option<u8> {
    match predator_trophic {
        TROPHIC_CARNIVORE => Some(TROPHIC_HERBIVORE),
        TROPHIC_HERBIVORE => Some(super::ecology::TROPHIC_PRODUCER),
        _ => None,
    }
}

/// The payload of a hunt event: the prey, how much biomass changed hands, the injury it cost, and
/// whether the hunt succeeded.
///
/// One codec serves both predation (`nature.predation`) and grazing (`nature.herbivory`): a grazer
/// eating a plant is the same transaction at a lower trophic level, and pretending otherwise would
/// mean two formats that could drift apart.
#[must_use]
pub fn predation_payload(
    prey: world_domain::EntityId,
    amount: Grams,
    injury_bp: i32,
    caught: bool,
) -> Vec<u8> {
    let mut payload = Vec::with_capacity(29);
    payload.extend_from_slice(&prey.raw().to_le_bytes());
    payload.extend_from_slice(&amount.get().to_le_bytes());
    payload.extend_from_slice(&injury_bp.to_le_bytes());
    payload.push(u8::from(caught));
    payload
}

/// Reads a hunt payload back.
#[must_use]
pub fn read_predation_payload(
    payload: &world_domain::Payload,
) -> Option<(world_domain::EntityId, Grams, i32, bool)> {
    let mut reader = super::PayloadReader::new(payload);
    let prey = super::payload_entity(&mut reader)?;
    let amount = reader.i64()?;
    let injury = reader.i32()?;
    let caught = reader.u8()? != 0;
    Some((prey, Grams::new(amount), injury, caught))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Region, SpeciesRecord, WorldState};
    use world_domain::{EntityId, EntityKind, Grams};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn world() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 11;
        for counter in 1..=2u128 {
            let region = id(EntityKind::Region, counter);
            state.physical.regions.insert(
                region,
                Region {
                    id: region,
                    name: format!("region-{counter}"),
                    climate_code: 8,
                    food_capacity: Grams::new(500),
                    x: 0,
                    y: 0,
                },
            );
        }
        for (counter, name, code) in [
            (1u128, "Grain", 0u8),
            (2, "Grazer", 1),
            (3, "Wolf", 2),
            (4, "Eagle", 2),
        ] {
            state.ecology.species.push(SpeciesRecord {
                id: id(EntityKind::CreatureSpecies, counter),
                name: name.to_owned(),
                trophic_code: code,
            });
            state
                .ecology
                .biomass
                .insert(id(EntityKind::CreatureSpecies, counter), Grams::new(500));
        }
        state
    }

    #[test]
    fn the_food_chain_is_one_rank_per_step() {
        assert!(can_eat(1, 0), "herbivores eat producers");
        assert!(can_eat(2, 1), "carnivores eat herbivores");
        assert!(!can_eat(2, 0), "carnivores do not graze");
        assert!(!can_eat(2, 2), "carnivores do not eat carnivores");
        assert!(!can_eat(1, 1));
        assert!(!can_eat(0, 0), "producers eat nothing");
        assert!(!can_eat(9, 0));
        assert_eq!(prey_trophic_of(2), Some(1));
        assert_eq!(prey_trophic_of(1), Some(0));
        assert_eq!(prey_trophic_of(0), None);
    }

    #[test]
    fn a_predator_must_share_the_preys_habitat() {
        let mut state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let grazer = id(EntityKind::CreatureSpecies, 2);
        // Two regions: counter 1 -> region 2 (1 % 2 == 1), counter 2 -> region 1.
        assert!(!is_predator_of(&state, grazer, grain), "different habitats");
        assert!(!is_predator_of(&state, grain, grain));

        // Collapse to one region: now everyone shares a habitat.
        let only = id(EntityKind::Region, 1);
        state.physical.regions.retain(|region, _| *region == only);
        assert!(is_predator_of(&state, grazer, grain));
        assert!(!is_predator_of(&state, grain, grazer), "prey cannot eat");
        assert!(!is_predator_of(&state, grazer, grazer), "no self-predation");
        assert!(!is_predator_of(
            &state,
            grazer,
            id(EntityKind::CreatureSpecies, 99)
        ));
    }

    #[test]
    fn herds_dilute_a_hunter_and_night_hurts_it() {
        let prey = Grams::new(1_000);
        let predator = Grams::new(500);
        let lone = catch_bp(prey, predator, 1, false, 0, 0);
        let herd = catch_bp(prey, predator, 4, false, 0, 0);
        assert!(
            herd < lone,
            "a herd must be harder to hunt: {herd} vs {lone}"
        );
        let night = catch_bp(prey, predator, 1, true, 0, 0);
        assert!(night < lone);
        let chased = catch_bp(prey, predator, 1, false, 2, 0);
        assert!(chased > lone);
        // A wounded hunter is worse than a healthy one.
        assert!(catch_bp(prey, predator, 1, false, 0, 5_000) < lone);
        // The extremes still clamp into range.
        assert_eq!(
            catch_bp(prey, predator, HERD_MAX_HEAD, true, 0, MAX_INJURY_BP),
            0
        );
        assert!((0..=FULL_SCALE_BP).contains(&catch_bp(Grams::ZERO, predator, 1, false, 99, 0)));
    }

    #[test]
    fn bigger_prey_defend_better() {
        let small = prey_defense_bp(Grams::new(100), Grams::new(1_000));
        let big = prey_defense_bp(Grams::new(2_000), Grams::new(1_000));
        assert!(big > small, "{big} should beat {small}");
        assert_eq!(prey_defense_bp(Grams::new(100), Grams::ZERO), 0);
        assert!(prey_defense_bp(Grams::new(1_000_000), Grams::new(1)) <= FULL_SCALE_BP);
    }

    #[test]
    fn a_hunt_never_takes_more_than_the_prey_holds() {
        assert_eq!(
            hunt_amount(Grams::new(100), Grams::new(1_000), FULL_SCALE_BP),
            Grams::new(100)
        );
        assert_eq!(
            hunt_amount(Grams::new(1_000), Grams::new(1_000), 0),
            Grams::ZERO
        );
        assert_eq!(
            hunt_amount(Grams::ZERO, Grams::new(1_000), 5_000),
            Grams::ZERO
        );
        assert_eq!(
            hunt_amount(Grams::new(1_000), Grams::ZERO, 5_000),
            Grams::ZERO
        );
    }

    #[test]
    fn injury_heals_back_to_zero_and_never_below() {
        assert_eq!(heal_injury(0), 0);
        assert_eq!(heal_injury(20), 0);
        assert_eq!(heal_injury(70), 20);
        assert_eq!(
            heal_injury(MAX_INJURY_BP),
            MAX_INJURY_BP - INJURY_HEAL_BP_PER_DAY
        );
    }

    #[test]
    fn injury_never_edits_health_it_reduces_the_effective_value() {
        assert_eq!(effective_health_bp(10_000, 0), 10_000);
        assert_eq!(effective_health_bp(10_000, 4_000), 6_000);
        assert_eq!(effective_health_bp(1_000, 4_000), 0);
        // The caller's health value is untouched by construction: this is a pure function.
        let health = 8_000;
        let injury = 3_000;
        let _ = effective_health_bp(health, injury);
        assert_eq!(health - injury, 5_000);
    }

    #[test]
    fn herd_size_is_bounded() {
        assert_eq!(herd_size(Grams::ZERO), 0);
        assert_eq!(herd_size(Grams::new(1)), 1);
        assert_eq!(herd_size(Grams::new(3_500)), 3);
        assert_eq!(herd_size(Grams::new(1_000_000)), HERD_MAX_HEAD);
    }

    #[test]
    fn predators_are_listed_per_prey() {
        let mut state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let grazer = id(EntityKind::CreatureSpecies, 2);
        let wolf = id(EntityKind::CreatureSpecies, 3);
        let eagle = id(EntityKind::CreatureSpecies, 4);
        // With two regions the habitat rule splits the roster: grain and wolf land on the second
        // range while grazer and eagle land on the first. A predator on another range is not a
        // predator here, which is exactly what keeps the listing habitat-gated.
        assert!(predators_of(&state, grain).is_empty());
        assert_eq!(predators_of(&state, grazer), vec![eagle]);
        // Collapsing the world onto one range puts everybody in one habitat, so both carnivores
        // now list as predators of the grazer, in roster order.
        let only = id(EntityKind::Region, 1);
        state.physical.regions.retain(|region, _| *region == only);
        assert_eq!(predators_of(&state, grain), vec![grazer]);
        assert_eq!(predators_of(&state, grazer), vec![wolf, eagle]);
        // An unknown prey has no predators.
        assert!(predators_of(&state, id(EntityKind::CreatureSpecies, 99)).is_empty());
    }

    #[test]
    fn the_rank_table_is_total() {
        assert_eq!(rank_of(0), Some(RANK_PRODUCER));
        assert_eq!(rank_of(1), Some(RANK_HERBIVORE));
        assert_eq!(rank_of(2), Some(RANK_CARNIVORE));
        assert_eq!(rank_of(3), None);
        assert!(injury_risk_bp(0) >= INJURY_RISK_BP);
        assert!(injury_risk_bp(20_000) <= FULL_SCALE_BP);
        assert!(hunt_injury_bp(true, 400) > hunt_injury_bp(false, 400));
    }

    #[test]
    fn hunger_is_a_biomass_comparison() {
        let mut state = world();
        let wolf = id(EntityKind::CreatureSpecies, 3);
        assert!(!is_hungry_enough(&state, wolf));
        state.ecology.biomass.insert(
            wolf,
            Grams::new(crate::nature::ecology::BIRTH_MIN_BIOMASS.get() - 1),
        );
        assert!(is_hungry_enough(&state, wolf));
    }

    #[test]
    fn hunt_payloads_round_trip_and_reject_truncation() {
        let prey = id(EntityKind::CreatureSpecies, 2);
        let payload =
            world_domain::Payload::new(predation_payload(prey, Grams::new(120), 640, true));
        let (read_prey, amount, injury, caught) =
            read_predation_payload(&payload).expect("payload must decode");
        assert_eq!(read_prey, prey);
        assert_eq!(amount, Grams::new(120));
        assert_eq!(injury, 640);
        assert!(caught);
        let miss = world_domain::Payload::new(predation_payload(prey, Grams::ZERO, 150, false));
        assert!(!read_predation_payload(&miss).expect("decode").3);
        assert!(read_predation_payload(&world_domain::Payload::new(vec![0u8; 7])).is_none());
    }
}
