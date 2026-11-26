//! CAP-014: one universe seed → many star systems, deterministically.
//!
//! This file pins the properties the contract cares about, not the individual
//! numbers:
//!
//! 1. **Same seed, same universe** — including the encoded bytes.
//! 2. **The seed chain reuses the frozen prefix rule** —
//!    `system[i].world_seed == seeds::derive_star_seed(universe, i)`, and growing the
//!    system count never rewrites a system you already had.
//! 3. **System 0 is the single-star path.** `world_gen::generate` on
//!    [`world_seed_of_single_star`] equals the universe's focused planet, so a
//!    universe cannot quietly disagree with JOB-0003 about what a seed means.
//! 4. **Ids are flat and unique** across the whole universe, not per system.
//!
//! The LOD tiers get their own file (`planet_lod.rs`).

mod common;

use std::collections::BTreeSet;

use common::{decode, encode, fnv1a64, seed};
use world_domain::EntityKind;
use world_gen::config::{Archetype, WorldRecipe};
use world_gen::error::ConfigError;
use world_gen::pipeline::generate;
use world_gen::types::WorldGenInput;
use world_gen::universe::{
    MAX_PLANETS_PER_SYSTEM, MAX_UNIVERSE_SYSTEMS, Universe, UniverseSeed, UniverseShape,
    world_seed_of_single_star,
};
use world_gen::{PlanetLod, derive_star_seed};

/// A small universe for the cheap assertions: 4 systems × 4 planets.
fn small_universe(seed_raw: u64) -> Universe {
    Universe::generate(
        UniverseSeed::new(seed_raw).expect("test seeds are non-zero"),
        Archetype::RealisticEarth,
        UniverseShape::new(4, 4).expect("4x4 is inside the contract bounds"),
    )
    .expect("a legal shape generates")
}

/// The same seed generates the same universe, field for field and byte for byte.
#[test]
fn same_seed_builds_the_same_universe() {
    let first = small_universe(7);
    let second = small_universe(7);

    assert_eq!(first, second, "the universe is a pure function of its seed");
    assert_eq!(
        encode(&first),
        encode(&second),
        "the encoded bytes are identical"
    );
    assert_eq!(fnv1a64(&encode(&first)), fnv1a64(&encode(&second)));
}

/// A different universe seed gives a different universe.
#[test]
fn different_seeds_build_different_universes() {
    let first = small_universe(7);
    let second = small_universe(8);

    assert_ne!(first.seed, second.seed);
    assert_ne!(
        first.systems[0].world_seed, second.systems[0].world_seed,
        "system 0's world seed depends on the universe seed"
    );
    assert_ne!(
        encode(&first),
        encode(&second),
        "two seeds must not encode to the same universe"
    );
}

/// Every system's world seed is the frozen prefix-rule derivation of the universe
/// seed and its own index — nothing ad hoc, nothing seed-local.
#[test]
fn system_world_seeds_follow_the_seed_prefix() {
    let universe = small_universe(7);
    let root = universe.seed.as_world_seed();

    assert_eq!(universe.system_count(), 4);
    for (position, system) in universe.systems.iter().enumerate() {
        assert_eq!(
            system.index as usize, position,
            "systems are stored at their own index"
        );
        assert_eq!(
            system.world_seed,
            derive_star_seed(root, position as u64),
            "system {position} must use derive_star_seed(root, {position})"
        );
    }

    // The explicit single-star helper is the same derivation, not a parallel one.
    assert_eq!(
        world_seed_of_single_star(universe.seed),
        universe.systems[0].world_seed
    );
}

/// Growing the universe leaves the systems it already had untouched (prefix
/// stability). If this fails, every stored universe is invalidated by a config
/// change, which is the property the prefix rule exists to prevent.
#[test]
fn growing_the_shape_keeps_the_existing_systems() {
    let shape = UniverseShape::new(4, 4).expect("legal");
    let bigger = UniverseShape::new(8, 4).expect("legal");
    let seed_raw = 11;
    let archetype = Archetype::RealisticEarth;

    let small = Universe::generate(
        UniverseSeed::new(seed_raw).expect("non-zero"),
        archetype,
        shape,
    )
    .expect("generates");
    let large = Universe::generate(
        UniverseSeed::new(seed_raw).expect("non-zero"),
        archetype,
        bigger,
    )
    .expect("generates");

    assert_eq!(small.system_count(), 4);
    assert_eq!(large.system_count(), 8);
    for position in 0..4 {
        assert_eq!(
            small.systems[position], large.systems[position],
            "system {position} changed when the universe grew"
        );
    }
}

/// The universe's focused planet and the JOB-0003 single-star path produce the same
/// world from the same seed. This is the observable meaning of "same seed, same
/// result" between the two slices.
#[test]
fn system_zero_matches_the_single_star_path() {
    let universe = small_universe(7);
    let root = world_seed_of_single_star(universe.seed);

    assert_eq!(root, universe.systems[0].world_seed);

    let mut recipe = WorldRecipe::new(root);
    recipe.archetype = Archetype::RealisticEarth;
    let single_star =
        generate(&WorldGenInput::new(recipe)).expect("the single-star path generates");

    let focus = universe.focus_planet().expect("one planet is in focus");
    let detail = focus.detail().expect("a full planet carries its world");

    assert_eq!(detail, &single_star, "the two paths agree field for field");
    assert_eq!(
        encode(detail),
        encode(&single_star),
        "the two paths agree byte for byte"
    );
}

/// Adding planets to a system does not perturb the planets already in it: a
/// planet's record depends on its **coordinates**, never on how many siblings it
/// was generated with.
#[test]
fn adding_planets_does_not_disturb_existing_ones() {
    let seed_raw = 13;
    let archetype = Archetype::RealisticEarth;
    let narrow = Universe::generate(
        UniverseSeed::new(seed_raw).expect("non-zero"),
        archetype,
        UniverseShape::new(4, 4).expect("legal"),
    )
    .expect("generates");
    let wide = Universe::generate(
        UniverseSeed::new(seed_raw).expect("non-zero"),
        archetype,
        UniverseShape::new(4, MAX_PLANETS_PER_SYSTEM).expect("legal"),
    )
    .expect("generates");

    assert_eq!(wide.planet_count(), 4 * usize::from(MAX_PLANETS_PER_SYSTEM));
    for system in 0..4 {
        for orbit in 0..4 {
            assert_eq!(
                narrow.systems[system].planets[orbit], wide.systems[system].planets[orbit],
                "planet ({system}, {orbit}) changed when the system got more planets"
            );
        }
    }
}

/// Planet ids are unique across the universe and all belong to the `Planet` kind.
#[test]
fn planet_ids_are_unique_and_flat() {
    let universe = small_universe(7);
    let mut ids = BTreeSet::new();

    for system in &universe.systems {
        for planet in &system.planets {
            assert_eq!(
                planet.id.kind(),
                EntityKind::Planet,
                "{} is not a Planet id",
                planet.id
            );
            assert!(
                ids.insert(planet.id),
                "planet id {} appears twice",
                planet.id
            );
        }
    }

    assert_eq!(ids.len(), universe.planet_count());
    assert_eq!(universe.planet_count(), 4 * 4);
}

/// Star ids are unique, are `Star` ids, and never collide with planet ids.
#[test]
fn star_ids_are_unique_and_distinct_from_planet_ids() {
    let universe = small_universe(7);
    let mut stars = BTreeSet::new();
    let mut planets = BTreeSet::new();

    for system in &universe.systems {
        assert_eq!(system.star.id.kind(), EntityKind::Star);
        assert!(stars.insert(system.star.id), "duplicate star id");
        for planet in &system.planets {
            planets.insert(planet.id);
        }
    }

    assert_eq!(stars.len(), universe.system_count());
    assert!(
        stars.is_disjoint(&planets),
        "a star id must never equal a planet id"
    );
}

/// Shape bounds are enforced at the contract's edges, in both directions.
#[test]
fn shape_limits_are_enforced() {
    assert!(
        UniverseShape::new(1, 0).is_ok(),
        "1 system, 0 planets is legal"
    );
    assert!(UniverseShape::new(MAX_UNIVERSE_SYSTEMS, MAX_PLANETS_PER_SYSTEM).is_ok());
    assert!(UniverseShape::new(0, 4).is_err(), "a universe has a system");
    assert!(
        UniverseShape::new(MAX_UNIVERSE_SYSTEMS + 1, 4).is_err(),
        "65 systems is out of range"
    );
    assert!(
        UniverseShape::new(4, MAX_PLANETS_PER_SYSTEM + 1).is_err(),
        "13 planets is out of range"
    );

    // The error names the recipe field a future `WorldRecipe` field would use.
    match UniverseShape::new(0, 4) {
        Err(ConfigError::OutOfRange { field, .. }) => assert_eq!(field, "universe_systems"),
        other => panic!("expected OutOfRange for universe_systems, got {other:?}"),
    }
    match UniverseShape::new(4, 13) {
        Err(ConfigError::OutOfRange { field, .. }) => assert_eq!(field, "planets_per_system"),
        other => panic!("expected OutOfRange for planets_per_system, got {other:?}"),
    }
}

/// A generated universe survives an encode/decode round trip unchanged, so the
/// index is storable without a second representation.
#[test]
fn a_universe_round_trips_through_postcard() {
    let universe = small_universe(7);
    let bytes = encode(&universe);
    let decoded: Universe = decode(&bytes);

    assert_eq!(decoded, universe);
    assert_eq!(encode(&decoded), bytes);
    assert_eq!(
        decoded.focus_planet().map(|planet| planet.lod),
        Some(PlanetLod::Full)
    );
}

/// A zero universe seed is refused — `0` is "unset", not a world.
#[test]
fn zero_universe_seed_is_refused() {
    assert!(matches!(UniverseSeed::new(0), Err(ConfigError::ZeroSeed)));
    let one = UniverseSeed::new(1).expect("1 is a seed");
    assert_eq!(one.get(), 1);
    assert_eq!(one.as_world_seed(), seed(1));
}

/// The contract's maximum universe generates, validates, and stays inside its
/// bounds. (One world pipeline run: only the focus is `Full`.)
#[test]
fn the_maximum_shape_is_inside_the_contract() {
    let universe = Universe::generate(
        UniverseSeed::new(5).expect("non-zero"),
        Archetype::RealisticEarth,
        UniverseShape::new(MAX_UNIVERSE_SYSTEMS, MAX_PLANETS_PER_SYSTEM).expect("legal"),
    )
    .expect("the maximum shape generates");

    assert_eq!(
        universe.system_count(),
        usize::try_from(MAX_UNIVERSE_SYSTEMS).expect("fits")
    );
    assert_eq!(
        universe.planet_count(),
        usize::try_from(MAX_UNIVERSE_SYSTEMS).expect("fits") * usize::from(MAX_PLANETS_PER_SYSTEM)
    );
    universe
        .validate()
        .expect("the generated universe is valid");
}

/// The world seed of a single-star generation is stable across universes, so a
/// caller can store one seed and reach the same world from either entry point.
#[test]
fn the_single_star_seed_is_a_pure_function() {
    let first = world_seed_of_single_star(UniverseSeed::new(42).expect("non-zero"));
    let second = world_seed_of_single_star(UniverseSeed::new(42).expect("non-zero"));
    let other = world_seed_of_single_star(UniverseSeed::new(43).expect("non-zero"));

    assert_eq!(first, second);
    assert_ne!(first, other);
    // Two systems of the same universe never share a world seed, so the focus of a
    // universe is unambiguous.
    let universe = small_universe(42);
    assert_ne!(
        universe.systems[0].world_seed,
        universe.systems[1].world_seed
    );
}
