//! Building the measured world: real generation, real materialisation, then inflation.
//!
//! The harness must drive the *shipping* path, so the world it measures is built the same way
//! `tools/dev/worldctl/src/world.rs` builds a playable world: `world_gen::pipeline::generate`
//! → `WorldOutput` → `WorldState`. That bridge exists exactly once in the workspace and is in
//! a tool this crate may not depend on (`docs/dependency-rules.json` allows `perf-baseline`
//! the four `world-*` libraries only), so the *approach* is reproduced here — the materialise
//! policy is copied, not imported. Everything the simulation sees is therefore a real kernel
//! state; only the population size is a harness decision, documented in [`inflation_note`].
//!
//! ## Why the world is inflated, and what "valid" means here
//!
//! A generated `realistic_earth` world materialises a handful of beings (two per location).
//! The C1 baseline is defined at 1,000 beings, so [`inflate`] mints beings until the
//! population is exactly the requested count:
//!
//! * ids come from [`world_domain::EntityIdAllocator`], the crate's own allocator, so they are
//!   unique per kind, monotone and never reused (the allocator is also what minted the planet,
//!   regions, locations and species, so no counter can collide);
//! * every being's `location` is one of the locations already in `physical.locations`
//!   (round-robin over the ascending id list), so no being points at a missing location;
//! * `hunger` and `energy` are inside `0..=10_000` basis points and `alive` is `true`.
//!
//! [`verify`] re-checks all of that on the finished state and the run fails as a measurement
//! error if it is ever violated — an invalid state would make the timings meaningless.

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, EntityId, EntityIdAllocator, EntityKind, Grams, Revision, Tick, WorldId,
};
use world_gen::layers::climate::{ClimateKind, ClimateZone};
use world_gen::{Archetype, Fixed, WorldGenInput, WorldOutput, WorldRecipe, WorldSeed};
use world_sim::state::{Being, Location, Region, SpeciesRecord, WorldState, default_clock};

use crate::error::HarnessError;

/// Locations materialised per climate zone (copied from `worldctl`).
pub const LOCATIONS_PER_REGION: usize = 2;
/// Beings the generated world seeds per location (copied from `worldctl`).
pub const BEINGS_PER_LOCATION: usize = 2;

/// Lowest hunger a minted being starts with, in basis points.
pub const MINTED_HUNGER_BASE: i32 = 400;
/// Hunger step per minted being, so the population is not perfectly uniform.
pub const MINTED_HUNGER_STEP: i32 = 300;
/// Lowest energy a minted being starts with, in basis points.
pub const MINTED_ENERGY_BASE: i32 = 6_000;
/// Energy step per minted being.
pub const MINTED_ENERGY_STEP: i32 = 500;

/// The size of the basis-point scale (`world_domain::BasisPoints::HUNDRED_PERCENT`).
const FULL_SCALE: i32 = 10_000;

/// Facts about the built world that the report needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldFacts {
    /// The archetype that was generated.
    pub archetype: Archetype,
    /// The seed that was generated.
    pub seed: u64,
    /// Beings in the world at tick 0 (exactly the requested `--beings`).
    pub beings: usize,
    /// Locations in the world at tick 0.
    pub locations: usize,
    /// Regions in the world at tick 0.
    pub regions: usize,
    /// Species records materialised from the biosphere layer.
    pub species: usize,
    /// `dataset_version` stamped onto the generated world.
    pub dataset_version: u32,
    /// `generator_version` stamped onto the generated world.
    pub generator_version: u32,
    /// `content_hash` of the content pack the generator embedded.
    pub content_hash: String,
    /// The identity stamped into `meta.world_id`, lower-case hex.
    pub world_id: String,
    /// Beings the generator materialised before inflation.
    pub generated_beings: usize,
    /// Beings the harness minted to reach `beings`.
    pub minted_beings: usize,
    /// Beings removed because the request was smaller than the generated population.
    pub trimmed_beings: usize,
}

/// A world ready to be measured.
#[derive(Debug, Clone)]
pub struct BuiltWorld {
    /// The initial state, at tick 0, with exactly `--beings` beings.
    pub state: WorldState,
    /// Reported facts.
    pub facts: WorldFacts,
}

/// Generates, materialises, inflates and validates the world for `beings`/`seed`/`archetype`.
///
/// # Errors
///
/// [`HarnessError::World`] when generation or the bridge fails, [`HarnessError::SelfCheck`] /
/// [`HarnessError::InvalidWorld`] when the result does not meet the invariants the measurement
/// depends on.
pub fn build(beings: usize, seed: u64, archetype: Archetype) -> Result<BuiltWorld, HarnessError> {
    let output = generate(archetype, seed)?;
    let mut allocator = EntityIdAllocator::new();
    let mut state = materialise(&output, &mut allocator)?;
    let generated_beings = state.society.beings.len();
    let inflation = inflate(&mut state, &mut allocator, beings)?;

    // The world id is derived from the initial state hash: `perf-baseline` may not depend on
    // `blake3` directly (that would add a dependency to a crate whose allowed dependency list
    // is frozen) and `world_store` exposes blake3 only through a snapshot file. Deriving it
    // from the state hash keeps it a pure function of (archetype, seed, population), and the
    // value only ever identifies the world inside this report.
    let probe = world_sim::try_state_hash(&state).map_err(|error| {
        HarnessError::Codec(format!("could not fingerprint the world: {error}"))
    })?;
    let mut id_bytes = [0u8; 16];
    id_bytes.copy_from_slice(&probe[..16]);
    state.meta.world_id = WorldId::from_bytes(id_bytes);

    verify(&state, beings)?;

    let facts = WorldFacts {
        archetype,
        seed,
        beings: state.society.beings.len(),
        locations: state.physical.locations.len(),
        regions: state.physical.regions.len(),
        species: state.ecology.species.len(),
        dataset_version: output.dataset_version.get(),
        generator_version: output.generator_version.get(),
        content_hash: content_hash()?,
        world_id: state.meta.world_id.to_hex(),
        generated_beings,
        minted_beings: inflation.minted,
        trimmed_beings: inflation.trimmed,
    };
    Ok(BuiltWorld { state, facts })
}

/// Generates the `WorldOutput` for `archetype`/`seed` exactly as `worldctl` does.
///
/// # Errors
///
/// [`HarnessError::World`] for a seed or recipe the generator rejects.
pub fn generate(archetype: Archetype, seed: u64) -> Result<WorldOutput, HarnessError> {
    let world_seed = WorldSeed::new(seed)
        .map_err(|error| HarnessError::World(format!("--seed {seed} is not usable: {error}")))?;
    let mut recipe = WorldRecipe::new(world_seed);
    recipe.archetype = archetype;
    world_gen::pipeline::generate(&WorldGenInput::new(recipe))
        .map_err(|error| HarnessError::World(error.to_string()))
}

/// Builds the initial [`WorldState`] from a generated world.
///
/// This is the `worldctl` materialisation policy, reproduced here because `perf-baseline` may
/// not import that tool. Ids are minted through [`EntityIdAllocator`] instead of
/// `EntityId::from_parts`, which is the same 1-based sequence the tool's counters produce.
///
/// # Errors
///
/// [`HarnessError::SelfCheck`] if the allocator cannot mint an id (impossible for a generated
/// world, and reported rather than panicked on).
pub fn materialise(
    output: &WorldOutput,
    allocator: &mut EntityIdAllocator,
) -> Result<WorldState, HarnessError> {
    let mut state = WorldState::default();
    state.meta.world_seed = output.seed.get();
    state.meta.name = output.name.clone();
    state.meta.tick = Tick::ZERO;
    state.meta.revision = Revision::ZERO;
    state.meta.generator_version = output.generator_version;
    state.meta.dataset_version = output.dataset_version;
    state.meta.clock = default_clock();
    state.physical.primary_planet = Some(mint(allocator, EntityKind::Planet)?);

    for zone in &output.climate.zones {
        let region_id = mint(allocator, EntityKind::Region)?;
        let capacity = food_capacity_of(zone);
        state.physical.regions.insert(
            region_id,
            Region {
                id: region_id,
                name: format!("{} {}", zone.kind.as_str(), region_id.counter()),
                climate_code: climate_code_of(zone.kind),
                food_capacity: Grams::new(capacity),
                x: zone.x,
                y: zone.y,
            },
        );

        let per_location = capacity / i64::try_from(LOCATIONS_PER_REGION).unwrap_or(1);
        for slot in 1..=LOCATIONS_PER_REGION {
            let location_id = mint(allocator, EntityKind::Location)?;
            let stock = Grams::new(per_location.max(1));
            state.physical.locations.insert(
                location_id,
                Location {
                    id: location_id,
                    region: region_id,
                    name: format!("{} site {slot}", zone.kind.as_str()),
                    food_stock: stock,
                    food_capacity: stock,
                    regen_per_tick: Grams::new((per_location / 100).max(1)),
                },
            );
        }
    }

    state.ecology.species_count = output.biosphere.species_count;
    for zone in &output.biosphere.zones {
        for template in &zone.species {
            let id = mint(allocator, EntityKind::CreatureSpecies)?;
            state.ecology.species.push(SpeciesRecord {
                id,
                name: template.clone(),
                // Trophic level is a later slice's concern; the generator records the
                // selected template, not its role in the food web.
                trophic_code: 0,
            });
            state.ecology.biomass.insert(id, Grams::new(500));
        }
    }

    if output.biosphere.has_life() {
        let species_name = output.biosphere.first_sapient().map_or_else(
            || "dweller".to_owned(),
            |sapient| sapient.common_name.clone(),
        );
        let locations = state
            .physical
            .locations
            .keys()
            .copied()
            .collect::<Vec<EntityId>>();
        for location in locations {
            for slot in 0..BEINGS_PER_LOCATION {
                let id = mint(allocator, EntityKind::Being)?;
                let slot = i32::try_from(slot).unwrap_or(0);
                // Staggered exactly like `worldctl`: the first slot starts hungry enough to
                // travel, the second does not; both start with enough energy for a short run.
                let hunger = 400 + slot * 1_900;
                let energy = 6_000 + i32::try_from(id.counter() % 4).unwrap_or(0) * 500;
                state.society.beings.insert(
                    id,
                    Being {
                        id,
                        name: format!("{species_name} {}", id.counter()),
                        location,
                        hunger: BasisPoints::new(hunger),
                        energy: BasisPoints::new(energy),
                        alive: true,
                    },
                );
            }
        }
    }

    Ok(state)
}

/// How the population was brought to exactly `target` beings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InflateReport {
    /// Beings minted by the harness.
    pub minted: usize,
    /// Beings dropped because the request was below the generated population.
    pub trimmed: usize,
}

/// Makes `state.society.beings` contain exactly `target` valid beings.
///
/// Minting uses [`EntityIdAllocator::allocate`] (never `from_parts`), places the new being on
/// an existing location round-robin over the ascending location ids, and seeds
/// `hunger = 400 + (i % 4) * 300`, `energy = 6_000 + (i % 4) * 500`, `alive = true`.
/// Trimming (only for a `--beings` below the generated population) removes the highest entity
/// ids first, so it is deterministic even though ids stay allocated.
///
/// # Errors
///
/// [`HarnessError::InvalidWorld`] if a positive target is requested for a world with no
/// locations (a being would have nowhere to stand) or if the allocator is exhausted.
pub fn inflate(
    state: &mut WorldState,
    allocator: &mut EntityIdAllocator,
    target: usize,
) -> Result<InflateReport, HarnessError> {
    let locations = state
        .physical
        .locations
        .keys()
        .copied()
        .collect::<Vec<EntityId>>();
    if target > 0 && locations.is_empty() {
        return Err(HarnessError::InvalidWorld(format!(
            "cannot place {target} beings: the generated world has no locations"
        )));
    }

    let mut trimmed = 0;
    while state.society.beings.len() > target {
        if state.society.beings.pop_last().is_some() {
            trimmed += 1;
        }
    }

    let mut minted = 0;
    let mut index = state.society.beings.len();
    while state.society.beings.len() < target {
        let id = allocator.allocate(EntityKind::Being).ok_or_else(|| {
            HarnessError::InvalidWorld("the entity id allocator ran out of being ids".to_owned())
        })?;
        let location = locations[index % locations.len()];
        let slot = i32::try_from(index % 4).unwrap_or(0);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("inflated {index}"),
                location,
                hunger: BasisPoints::new(MINTED_HUNGER_BASE + slot * MINTED_HUNGER_STEP),
                energy: BasisPoints::new(MINTED_ENERGY_BASE + slot * MINTED_ENERGY_STEP),
                alive: true,
            },
        );
        minted += 1;
        index += 1;
    }

    Ok(InflateReport { minted, trimmed })
}

/// The human-readable description of the inflation that the report carries.
#[must_use]
pub fn inflation_note(facts: &WorldFacts) -> String {
    format!(
        "generated world materialised {} beings; harness minted {} more from EntityIdAllocator \
         (unique per kind, never reused) and placed each round-robin over the {} generated \
         locations with hunger = {MINTED_HUNGER_BASE} + (i % 4) * {MINTED_HUNGER_STEP}, energy = \
         {MINTED_ENERGY_BASE} + (i % 4) * {MINTED_ENERGY_STEP}, alive = true; trimmed {} being(s) \
         when the generated population exceeded the request",
        facts.generated_beings, facts.minted_beings, facts.locations, facts.trimmed_beings
    )
}

/// Re-checks every invariant the measurement depends on.
///
/// # Errors
///
/// [`HarnessError::InvalidWorld`] naming the first violation.
pub fn verify(state: &WorldState, expected_beings: usize) -> Result<(), HarnessError> {
    if state.physical.primary_planet.is_none() {
        return Err(invalid("the state has no primary planet"));
    }
    for (id, location) in &state.physical.locations {
        if location.id != *id {
            return Err(invalid(format!(
                "location {id} is stored under a different key"
            )));
        }
        if !state.physical.regions.contains_key(&location.region) {
            return Err(invalid(format!(
                "location {id} references missing region {}",
                location.region
            )));
        }
    }
    if state.society.beings.len() != expected_beings {
        return Err(invalid(format!(
            "expected {expected_beings} beings, found {}",
            state.society.beings.len()
        )));
    }
    for (key, being) in &state.society.beings {
        if being.id != *key {
            return Err(invalid(format!(
                "being {} is stored under key {key}",
                being.id
            )));
        }
        if being.id.kind() != EntityKind::Being {
            return Err(invalid(format!(
                "being id {} is not of kind {:?}",
                being.id,
                EntityKind::Being
            )));
        }
        if !state.physical.locations.contains_key(&being.location) {
            return Err(invalid(format!(
                "being {} references missing location {}",
                being.id, being.location
            )));
        }
        let hunger = being.hunger.get();
        if !(0..=FULL_SCALE).contains(&hunger) {
            return Err(invalid(format!(
                "being {} has hunger {hunger} outside 0..={FULL_SCALE} basis points",
                being.id
            )));
        }
        let energy = being.energy.get();
        if !(0..=FULL_SCALE).contains(&energy) {
            return Err(invalid(format!(
                "being {} has energy {energy} outside 0..={FULL_SCALE} basis points",
                being.id
            )));
        }
        if !being.alive {
            return Err(invalid(format!(
                "being {} is not alive at tick 0",
                being.id
            )));
        }
    }
    Ok(())
}

/// The `content_hash` of the embedded content pack.
///
/// `world-content` owns the pack and exposes `content_hash()`, but it is not in this crate's
/// frozen `allowed_dependencies` (`docs/dependency-rules.json`). The manifest the pack embeds
/// is therefore read from the same asset with `include_str!`, so the reported hash is literally
/// the field the generator used — it is not recomputed here.
///
/// # Errors
///
/// [`HarnessError::SelfCheck`] if the embedded manifest is not valid JSON or has no
/// `content_hash` string.
pub fn content_hash() -> Result<String, HarnessError> {
    const MANIFEST: &str = include_str!("../../../assets/content/manifest.json");
    let manifest: serde_json::Value = serde_json::from_str(MANIFEST).map_err(|error| {
        HarnessError::SelfCheck(format!("content manifest is not valid JSON: {error}"))
    })?;
    manifest
        .get("content_hash")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            HarnessError::SelfCheck("content manifest has no content_hash string".to_owned())
        })
}

/// The climate code of a zone: its position in [`ClimateKind::ALL`].
fn climate_code_of(kind: ClimateKind) -> u8 {
    ClimateKind::ALL
        .iter()
        .position(|candidate| *candidate == kind)
        .and_then(|position| u8::try_from(position).ok())
        .unwrap_or(0)
}

/// A zone's food capacity in grams; a materialisation policy, not a simulation rule.
fn food_capacity_of(zone: &ClimateZone) -> i64 {
    200 + whole(zone.avg_precipitation_mm).clamp(0, 2_400)
}

/// The whole-number part of a Q20 [`Fixed`], truncated toward zero.
fn whole(fixed: Fixed) -> i64 {
    fixed.raw() / Fixed::ONE.raw()
}

/// Mints one id of `kind`, reporting exhaustion instead of panicking.
fn mint(allocator: &mut EntityIdAllocator, kind: EntityKind) -> Result<EntityId, HarnessError> {
    allocator.allocate(kind).ok_or_else(|| {
        HarnessError::SelfCheck(format!("the entity id allocator ran out of {kind:?} ids"))
    })
}

fn invalid(message: impl Into<String>) -> HarnessError {
    HarnessError::InvalidWorld(message.into())
}

/// Counts alive beings; used by the measurement to report mortality, never inside a timed
/// region.
#[must_use]
pub fn alive_beings(state: &WorldState) -> usize {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .count()
}

/// Beings per location, for the report's placement description.
#[must_use]
pub fn beings_per_location(state: &WorldState) -> BTreeMap<EntityId, usize> {
    let mut counts = BTreeMap::new();
    for being in state.society.beings.values() {
        *counts.entry(being.location).or_insert(0) += 1;
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inflation_reaches_the_requested_population_exactly() {
        let built = build(97, 1, Archetype::RealisticEarth).expect("builds");
        assert_eq!(built.state.society.beings.len(), 97);
        assert_eq!(built.facts.beings, 97);
        assert!(built.facts.locations > 0);
        assert!(built.facts.regions > 0);
        verify(&built.state, 97).expect("valid");
    }

    #[test]
    fn trimming_brings_a_large_generated_world_down() {
        let built = build(3, 1, Archetype::RealisticEarth).expect("builds");
        assert_eq!(built.state.society.beings.len(), 3);
        verify(&built.state, 3).expect("valid");
    }

    #[test]
    fn ids_are_unique_and_allocator_minted() {
        let built = build(500, 3, Archetype::RealisticEarth).expect("builds");
        let mut seen = std::collections::BTreeSet::new();
        for (key, being) in &built.state.society.beings {
            assert_eq!(*key, being.id, "key and id disagree");
            assert!(seen.insert(being.id), "duplicate being id {}", being.id);
            assert!(being.id.counter() > 0);
            assert_eq!(being.id.kind(), EntityKind::Being);
        }
        let max_counter = seen.iter().map(|id| id.counter()).max().unwrap_or(0);
        assert!(max_counter >= 500, "counters must be distinct and dense");
    }

    #[test]
    fn every_being_stands_on_an_existing_location() {
        let built = build(1_000, 1, Archetype::RealisticEarth).expect("builds");
        for being in built.state.society.beings.values() {
            assert!(
                built.state.physical.locations.contains_key(&being.location),
                "being {} stands on a location that is not in the world",
                being.id
            );
        }
    }

    #[test]
    fn generation_is_deterministic() {
        let first = build(64, 9, Archetype::RealisticEarth).expect("builds");
        let second = build(64, 9, Archetype::RealisticEarth).expect("builds");
        assert_eq!(first.state, second.state);
        assert_eq!(first.facts, second.facts);
    }

    #[test]
    fn a_different_seed_is_a_different_world() {
        let first = build(64, 9, Archetype::RealisticEarth).expect("builds");
        let second = build(64, 10, Archetype::RealisticEarth).expect("builds");
        assert_ne!(first.state.meta.world_seed, second.state.meta.world_seed);
        assert_ne!(first.facts.world_id, second.facts.world_id);
    }

    #[test]
    fn content_hash_comes_from_the_embedded_manifest() {
        let hash = content_hash().expect("manifest readable");
        assert!(!hash.is_empty());
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../../../assets/content/manifest.json"))
                .expect("manifest parses");
        assert_eq!(manifest["content_hash"], serde_json::Value::String(hash));
    }
}
