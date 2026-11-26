//! Ecosystem accounting: trophic levels, habitats, producer growth, and the biomass operations
//! that must conserve what they move.
//!
//! Two rules carry this module:
//!
//! * **Mass is conserved by transfers and by births.** Predation, herbivory and reproduction
//!   only move grams between ledgers; the total after equals the total before, to the gram.
//!   Producer growth is the one declared external input (sunlight), and it only ever fills
//!   headroom below the region's carrying capacity.
//! * **A habitat is a property of the species, not of the individual.** An animal individual is
//!   a sampled view derived from its species biomass; nothing here writes back from an
//!   individual into the population ledger.

use world_domain::{EntityId, EntityKind, Grams};

use crate::state::{SpeciesRecord, WorldState};

use super::FULL_SCALE_BP;
use super::geography::scale_grams;

/// The trophic code of a producer (a plant).
pub const TROPHIC_PRODUCER: u8 = 0;

/// The trophic code of a herbivore (a primary consumer).
pub const TROPHIC_HERBIVORE: u8 = 1;

/// The trophic code of a carnivore (a secondary consumer or apex predator).
pub const TROPHIC_CARNIVORE: u8 = 2;

/// The highest trophic code a species may carry.
pub const TROPHIC_MAX: u8 = TROPHIC_CARNIVORE;

/// Growth rate of a producer per day, in basis points of the headroom below capacity.
///
/// Twenty percent a day means a depleted region refills in about a week of good days, which is
/// fast enough to be visible and slow enough that over-harvesting still hurts.
pub const GROWTH_PER_DAY_BP: i32 = 2_000;

/// Grams of producer biomass a region supports per gram of its food capacity.
pub const CARRYING_CAPACITY_PER_CAPACITY_GRAM: i64 = 2;

/// The biomass below which a species cannot reproduce.
pub const BIRTH_MIN_BIOMASS: Grams = Grams::new(400);

/// The share of a parent's biomass an offspring takes, in basis points.
pub const BIRTH_FRACTION_BP: i32 = 2_500;

/// The biomass below which a species is considered locally extinct.
pub const EXTINCTION_BELOW: Grams = Grams::new(10);

/// Returns `true` when a trophic code is one this module understands.
#[must_use]
pub const fn is_known_trophic(code: u8) -> bool {
    code <= TROPHIC_MAX
}

/// The stable spelling of a trophic code.
#[must_use]
pub const fn trophic_name(code: u8) -> &'static str {
    match code {
        TROPHIC_PRODUCER => "producer",
        TROPHIC_HERBIVORE => "herbivore",
        TROPHIC_CARNIVORE => "carnivore",
        _ => "unknown",
    }
}

/// Returns `true` when the code names a producer.
#[must_use]
pub const fn is_producer(code: u8) -> bool {
    code == TROPHIC_PRODUCER
}

/// Returns `true` when the code names an animal (a consumer of any rank).
#[must_use]
pub const fn is_consumer(code: u8) -> bool {
    code == TROPHIC_HERBIVORE || code == TROPHIC_CARNIVORE
}

/// Looks a species up in the roster.
#[must_use]
pub fn species_record(state: &WorldState, species: EntityId) -> Option<&SpeciesRecord> {
    state
        .ecology
        .species
        .iter()
        .find(|record| record.id == species)
}

/// Returns `true` when the species is on the roster.
#[must_use]
pub fn is_known_species(state: &WorldState, species: EntityId) -> bool {
    species_record(state, species).is_some()
}

/// The trophic code of a species, or `None` when it is not on the roster.
#[must_use]
pub fn trophic_of(state: &WorldState, species: EntityId) -> Option<u8> {
    species_record(state, species).map(|record| record.trophic_code)
}

/// The name of a species, or `None` when it is not on the roster.
#[must_use]
pub fn species_name(state: &WorldState, species: EntityId) -> Option<&str> {
    species_record(state, species).map(|record| record.name.as_str())
}

/// The biomass a species holds, zero when it has no ledger entry.
#[must_use]
pub fn biomass_of(state: &WorldState, species: EntityId) -> Grams {
    state
        .ecology
        .biomass
        .get(&species)
        .copied()
        .unwrap_or(Grams::ZERO)
}

/// The summed biomass of every species on the roster.
///
/// Entries in the ledger that are not on the roster are not counted: the roster is the source of
/// truth for what exists, so a stray ledger row cannot inflate the total.
#[must_use]
pub fn total_biomass(state: &WorldState) -> Grams {
    let mut total = 0i64;
    for record in &state.ecology.species {
        total = total.saturating_add(biomass_of(state, record.id).get());
    }
    Grams::new(total)
}

/// Every species of one trophic level, in roster order.
#[must_use]
pub fn species_of_trophic(state: &WorldState, code: u8) -> Vec<EntityId> {
    state
        .ecology
        .species
        .iter()
        .filter(|record| record.trophic_code == code)
        .map(|record| record.id)
        .collect()
}

/// Every producer, in roster order.
#[must_use]
pub fn producer_species(state: &WorldState) -> Vec<EntityId> {
    species_of_trophic(state, TROPHIC_PRODUCER)
}

/// Every herbivore, in roster order.
#[must_use]
pub fn herbivore_species(state: &WorldState) -> Vec<EntityId> {
    species_of_trophic(state, TROPHIC_HERBIVORE)
}

/// Every carnivore, in roster order.
#[must_use]
pub fn carnivore_species(state: &WorldState) -> Vec<EntityId> {
    species_of_trophic(state, TROPHIC_CARNIVORE)
}

/// The region a species lives in.
///
/// The habitat is derived, not stored: the species' counter picks a region out of the sorted
/// region list. That makes it stable for a given world (the region list is a `BTreeMap`, so the
/// order is canonical) and it means two species with adjacent counters share a habitat, which is
/// what makes predation possible at all.
#[must_use]
pub fn habitat(state: &WorldState, species: EntityId) -> Option<EntityId> {
    let count = state.physical.regions.len();
    if count == 0 {
        return None;
    }
    let index = (species.counter() % count as u128) as usize;
    state.physical.regions.keys().nth(index).copied()
}

/// Returns `true` when two species live in the same region.
///
/// A species with no habitat (empty world) never shares one.
#[must_use]
pub fn shares_habitat(state: &WorldState, a: EntityId, b: EntityId) -> bool {
    match (habitat(state, a), habitat(state, b)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

/// The producer biomass a region can support before harvest pressure applies.
#[must_use]
pub fn base_producer_capacity(state: &WorldState, region: EntityId) -> Grams {
    let capacity = state
        .physical
        .regions
        .get(&region)
        .map_or(Grams::ZERO, |record| record.food_capacity);
    Grams::new(
        capacity
            .get()
            .saturating_mul(CARRYING_CAPACITY_PER_CAPACITY_GRAM),
    )
}

/// The producer biomass a region supports once its degradation is accounted for.
///
/// `output_bp` is [`super::environment::output_modifier_bp`]: a devastated region has almost no
/// carrying capacity left, which is how degradation reaches the food chain.
#[must_use]
pub fn producer_capacity(state: &WorldState, region: EntityId, output_bp: i32) -> Grams {
    scale_grams(
        base_producer_capacity(state, region),
        i64::from(output_bp),
        i64::from(FULL_SCALE_BP),
    )
}

/// The biomass a producer adds over one day.
///
/// Growth is a fixed share of the headroom below capacity, so it slows to nothing as the region
/// fills and can never overshoot: the result is clamped to the capacity. A region already at or
/// over capacity grows nothing.
#[must_use]
pub fn growth_grams(current: Grams, capacity: Grams, growth_bp: i32) -> Grams {
    if current.get() >= capacity.get() || growth_bp <= 0 {
        return Grams::ZERO;
    }
    let headroom = capacity.get().saturating_sub(current.get());
    let growth = scale_grams(
        Grams::new(headroom),
        i64::from(growth_bp),
        i64::from(FULL_SCALE_BP),
    );
    // A proportional share rounds down to nothing long before the region is full, which would leave
    // the carrying capacity permanently out of reach. At least one gram grows while there is
    // headroom, so biomass converges on the capacity instead of approaching it asymptotically.
    // The floor cannot overshoot: the result is still clamped to the headroom.
    Grams::new(growth.get().max(1).clamp(0, headroom))
}

/// Returns `true` when a species has enough biomass to reproduce.
#[must_use]
pub fn can_reproduce(biomass: Grams, trophic: u8) -> bool {
    is_known_trophic(trophic) && biomass.get() >= BIRTH_MIN_BIOMASS.get()
}

/// Splits a parent's biomass into what the parent keeps and what the offspring receives.
///
/// The two parts sum to the input exactly, so a birth moves mass instead of creating it. The
/// split is done by computing the offspring share and subtracting it, never by two independent
/// percentages, because that is what makes the invariant hold for every input.
#[must_use]
pub fn birth_split(parent: Grams) -> (Grams, Grams) {
    if parent.get() <= 0 {
        return (Grams::ZERO, Grams::ZERO);
    }
    let child = scale_grams(
        parent,
        i64::from(BIRTH_FRACTION_BP),
        i64::from(FULL_SCALE_BP),
    );
    let child = Grams::new(child.get().clamp(0, parent.get()));
    let kept = Grams::new(parent.get().saturating_sub(child.get()));
    (kept, child)
}

/// Moves biomass from prey to predator, conserving the total exactly.
///
/// `amount` is clamped to what the prey actually holds, so a hunt can never create biomass or
/// drive the prey negative. The returned pair always sums to `prey + predator`.
#[must_use]
pub fn transfer(prey: Grams, predator: Grams, amount: Grams) -> (Grams, Grams) {
    let moved = amount.get().clamp(0, prey.get().max(0));
    (
        Grams::new(prey.get().saturating_sub(moved)),
        Grams::new(predator.get().saturating_add(moved)),
    )
}

/// Returns `true` when a biomass level counts as locally extinct.
#[must_use]
pub fn is_extinct(biomass: Grams) -> bool {
    biomass.get() < EXTINCTION_BELOW.get()
}

/// Builds a name for an offspring of a species.
///
/// The counter is part of the name so two births of the same parent never collide, which matters
/// because names are what makes the event log readable.
#[must_use]
pub fn offspring_name(parent: &str, counter: u128) -> String {
    let mut name = String::with_capacity(parent.len() + 8);
    name.push_str(parent);
    name.push('\'');
    name.push_str(&counter.to_string());
    name.truncate(64);
    name
}

/// The next free species counter.
#[must_use]
pub fn next_species_counter(state: &WorldState) -> u128 {
    state
        .ecology
        .species
        .iter()
        .map(|record| record.id.counter())
        .max()
        .unwrap_or(0)
        .saturating_add(1)
}

/// The payload of a `nature.species.born` event: the parent, the child, and the world day.
///
/// Mother: `parent.raw()`, child: `child.raw()`, day. Beings are not written back — a birth is
/// recorded as a fact about species, and the population of record only ever changes through
/// biomass, which is why the payload has to identify both sides.
#[must_use]
pub fn birth_payload(parent: EntityId, child: EntityId, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(40);
    payload.extend_from_slice(&parent.raw().to_le_bytes());
    payload.extend_from_slice(&child.raw().to_le_bytes());
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// Reads a [`birth_payload`] back.
#[must_use]
pub fn read_birth_payload(payload: &world_domain::Payload) -> Option<(EntityId, EntityId, u64)> {
    let mut reader = crate::nature::PayloadReader::new(payload);
    let parent = crate::nature::payload_entity(&mut reader)?;
    let child = crate::nature::payload_entity(&mut reader)?;
    let day = reader.u64()?;
    Some((parent, child, day))
}

/// The id the `offset`-th species born this tick will receive.
///
/// The applier enforces this order for `AddSpecies`, exactly as it does for `AddBeing`, so a
/// system cannot mint ids out of thin air.
#[must_use]
pub fn species_id_after(state: &WorldState, offset: u64) -> EntityId {
    let counter = next_species_counter(state).saturating_add(u128::from(offset));
    EntityId::from_parts(EntityKind::CreatureSpecies, counter)
        .expect("a species counter is always a representable entity id")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Region, WorldState};
    use world_domain::Grams;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn world() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 7;
        for counter in 1..=3u128 {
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
            (1u128, "Grain", TROPHIC_PRODUCER),
            (2, "Grazer", TROPHIC_HERBIVORE),
            (3, "Wolf", TROPHIC_CARNIVORE),
        ] {
            state.ecology.species.push(SpeciesRecord {
                id: id(EntityKind::CreatureSpecies, counter),
                name: name.to_owned(),
                trophic_code: code,
            });
        }
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 1), Grams::new(2_000));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 2), Grams::new(500));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 3), Grams::new(100));
        state
    }

    #[test]
    fn trophic_codes_are_classified() {
        assert!(is_known_trophic(TROPHIC_PRODUCER));
        assert!(is_known_trophic(TROPHIC_CARNIVORE));
        assert!(!is_known_trophic(3));
        assert!(is_producer(0));
        assert!(!is_producer(1));
        assert!(is_consumer(1));
        assert!(is_consumer(2));
        assert!(!is_consumer(0));
        assert_eq!(trophic_name(0), "producer");
        assert_eq!(trophic_name(9), "unknown");
    }

    #[test]
    fn the_roster_is_the_source_of_truth_for_biomass() {
        let mut state = world();
        // A ledger row with no roster entry must not count.
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 77), Grams::new(9_999));
        assert_eq!(total_biomass(&state), Grams::new(2_600));
        assert_eq!(
            producer_species(&state),
            vec![id(EntityKind::CreatureSpecies, 1)]
        );
        assert_eq!(
            herbivore_species(&state),
            vec![id(EntityKind::CreatureSpecies, 2)]
        );
        assert_eq!(
            carnivore_species(&state),
            vec![id(EntityKind::CreatureSpecies, 3)]
        );
        assert!(!is_known_species(
            &state,
            id(EntityKind::CreatureSpecies, 77)
        ));
        // The ledger is a raw store, so the stray row is readable; it is simply not part of the
        // roster's total, which is the fact the invariant is about.
        assert_eq!(
            biomass_of(&state, id(EntityKind::CreatureSpecies, 77)),
            Grams::new(9_999)
        );
    }

    #[test]
    fn habitat_is_stable_and_derived_from_the_counter() {
        let state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let first = habitat(&state, grain).expect("habitat");
        assert_eq!(habitat(&state, grain), Some(first));
        // Counter 1 % 3 = 1, counter 4 % 3 = 1: the same habitat.
        assert_eq!(
            habitat(&state, id(EntityKind::CreatureSpecies, 4)),
            Some(first)
        );
        assert!(shares_habitat(
            &state,
            grain,
            id(EntityKind::CreatureSpecies, 4)
        ));
        assert!(!shares_habitat(
            &state,
            grain,
            id(EntityKind::CreatureSpecies, 2)
        ));
    }

    #[test]
    fn an_empty_world_has_no_habitats() {
        let state = WorldState::default();
        assert_eq!(habitat(&state, id(EntityKind::CreatureSpecies, 1)), None);
        assert!(!shares_habitat(
            &state,
            id(EntityKind::CreatureSpecies, 1),
            id(EntityKind::CreatureSpecies, 1)
        ));
    }

    #[test]
    fn growth_fills_headroom_and_never_overshoots() {
        let capacity = Grams::new(1_000);
        assert_eq!(
            growth_grams(Grams::new(0), capacity, GROWTH_PER_DAY_BP),
            Grams::new(200)
        );
        assert_eq!(
            growth_grams(Grams::new(900), capacity, GROWTH_PER_DAY_BP),
            Grams::new(20)
        );
        assert_eq!(
            growth_grams(Grams::new(1_000), capacity, GROWTH_PER_DAY_BP),
            Grams::ZERO
        );
        assert_eq!(
            growth_grams(Grams::new(2_000), capacity, GROWTH_PER_DAY_BP),
            Grams::ZERO
        );
        // No growth rate means no growth.
        assert_eq!(growth_grams(Grams::new(0), capacity, 0), Grams::ZERO);

        // A thousand days of growth never leaves the capacity.
        let mut current = Grams::new(1);
        for _ in 0..1_000 {
            current = Grams::new(
                current.get() + growth_grams(current, capacity, GROWTH_PER_DAY_BP).get(),
            );
            assert!(current.get() <= capacity.get());
        }
        assert_eq!(current, capacity);
    }

    #[test]
    fn capacity_scales_with_the_region_and_its_health() {
        let state = world();
        let region = id(EntityKind::Region, 1);
        assert_eq!(base_producer_capacity(&state, region), Grams::new(1_000));
        assert_eq!(
            producer_capacity(&state, region, FULL_SCALE_BP),
            Grams::new(1_000)
        );
        assert_eq!(producer_capacity(&state, region, 5_000), Grams::new(500));
        assert_eq!(producer_capacity(&state, region, 0), Grams::ZERO);
        // An unknown region supports nothing.
        assert_eq!(
            base_producer_capacity(&state, id(EntityKind::Region, 99)),
            Grams::ZERO
        );
    }

    #[test]
    fn birth_splits_without_creating_or_losing_a_gram() {
        for parent in [0i64, 1, 3, 400, 401, 2_000, 1_000_001] {
            let (kept, child) = birth_split(Grams::new(parent));
            assert_eq!(
                kept.get() + child.get(),
                parent,
                "birth of {parent} broke conservation"
            );
            assert!(kept.get() >= 0 && child.get() >= 0);
        }
        let (kept, child) = birth_split(Grams::new(1_000));
        assert_eq!(child, Grams::new(250));
        assert_eq!(kept, Grams::new(750));
    }

    #[test]
    fn reproduction_needs_a_minimum_standing_crop() {
        assert!(!can_reproduce(Grams::new(399), TROPHIC_PRODUCER));
        assert!(can_reproduce(Grams::new(400), TROPHIC_PRODUCER));
        assert!(!can_reproduce(Grams::new(1_000), 9));
    }

    #[test]
    fn transfers_conserve_the_total_exactly() {
        for (prey, predator, amount) in [
            (500i64, 100i64, 50i64),
            (500, 100, 0),
            (500, 100, 500),
            (500, 100, 9_999),
            (0, 100, 50),
            (7, 3, 4),
        ] {
            let before = prey + predator;
            let (after_prey, after_predator) =
                transfer(Grams::new(prey), Grams::new(predator), Grams::new(amount));
            assert_eq!(
                after_prey.get() + after_predator.get(),
                before,
                "transfer of {amount} from {prey} to {predator} lost mass"
            );
            assert!(after_prey.get() >= 0);
        }
    }

    #[test]
    fn extinction_is_a_threshold_not_a_sign() {
        assert!(is_extinct(Grams::ZERO));
        assert!(is_extinct(Grams::new(9)));
        assert!(!is_extinct(Grams::new(10)));
        assert!(!is_extinct(Grams::new(2_000)));
    }

    #[test]
    fn ids_are_allocated_in_order() {
        let state = world();
        let first = species_id_after(&state, 0);
        let second = species_id_after(&state, 1);
        assert_eq!(first.kind(), EntityKind::CreatureSpecies);
        assert_eq!(first.counter(), 4);
        assert_eq!(second.counter(), 5);
        assert_eq!(next_species_counter(&WorldState::default()), 1);
    }

    #[test]
    fn offspring_names_are_unique_and_bounded() {
        let long = "a".repeat(80);
        let name = offspring_name(&long, 12);
        assert!(name.len() <= 64);
        assert_ne!(offspring_name("Grain", 1), offspring_name("Grain", 2));
    }
}
