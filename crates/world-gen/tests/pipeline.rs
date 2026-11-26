//! The pipeline: layer order, all-or-nothing behaviour, the version gate and the
//! L4 → L1 `life_exists` back-fill.
//!
//! Since JOB-0003 all six layers are implemented, so this file asserts a whole
//! world: every archetype generates, the result is byte-identical for a repeated
//! seed, and the cross-layer couplings hold. The per-layer arithmetic lives in
//! `layers_l2_l3.rs`, `layers_l4_biosphere.rs` and `layers_l5_l6.rs`; this file
//! only cares that the composition is sound.

mod common;

use common::{encode, fnv1a64, recipe, seed};
use world_gen::config::{Archetype, WorldRecipe, WorldSeed};
use world_gen::error::{ConfigError, GenError};
use world_gen::layers::biosphere::{Biosphere, SapientTraits};
use world_gen::layers::celestial::CelestialSystem;
use world_gen::layers::climate::ClimateKind;
use world_gen::layers::meta::MetaPhysics;
use world_gen::pipeline::{backfill_life_exists, generate};
use world_gen::types::WorldGenInput;
use world_gen::version::{self, GeneratorVersion};

/// Every archetype in the content pack, so a new one cannot be forgotten here.
const ALL_ARCHETYPES: [Archetype; 11] = [
    Archetype::BinaryStar,
    Archetype::Custom,
    Archetype::DesertWorld,
    Archetype::DyingEarth,
    Archetype::HighFantasy,
    Archetype::IceWorld,
    Archetype::JungleWorld,
    Archetype::LowFantasy,
    Archetype::OceanWorld,
    Archetype::RealisticEarth,
    Archetype::ScienceFiction,
];

fn input(archetype: Archetype, raw_seed: u64) -> WorldGenInput {
    let mut recipe = WorldRecipe::new(seed(raw_seed));
    recipe.archetype = archetype;
    WorldGenInput::new(recipe)
}

#[test]
fn generation_succeeds_end_to_end() {
    let output = generate(&input(Archetype::RealisticEarth, 7)).expect("all six layers run");

    assert_eq!(output.generator_version, version::CURRENT_GENERATOR_VERSION);
    assert_eq!(output.seed, seed(7));
    // The name comes from the L6 narrative layer's own naming channel, so it must
    // be the archetype's declared name, not a placeholder.
    assert_eq!(output.name, Archetype::RealisticEarth.default_name());
    assert!(
        output.dataset_version.get() >= 1,
        "the output records the content pack it came from"
    );

    // Every layer contributed something; an empty layer here means a layer silently
    // did nothing, which is a failure even though `generate` returned `Ok`.
    assert!(output.meta_physics.matter.element_count > 0);
    // seed 7 的 L1 布局抽出六颗行星，其中恰好一颗是主行星（R2 种子链接线后由 8 变 6）。
    assert_eq!(
        output.celestial.planets.len(),
        6,
        "seed 7 draws six planets"
    );
    // The primary index must address one of those planets, and a realistic earth
    // forces its primary habitable, so the pointed-at planet must say so.
    assert!(
        usize::from(output.celestial.primary_planet_index) < output.celestial.planets.len(),
        "the primary index must address one of the eight planets"
    );
    assert_eq!(
        output
            .celestial
            .primary_planet()
            .map(|planet| planet.habitable),
        Some(true),
        "a realistic earth forces a habitable primary planet"
    );
    // seed 7 主行星落在闭集十五种气候里的九种上，彼此不重复（R2 种子链接线后由 7 变 9）。
    let kinds: Vec<ClimateKind> = output.climate.zones.iter().map(|zone| zone.kind).collect();
    assert_eq!(kinds.len(), 9, "seed 7 lays out nine climate zones");
    let mut distinct = kinds.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        kinds.len(),
        "each climate zone has its own kind"
    );

    // The L4 → L1 back-fill must be visible in the returned world, not just in the
    // helper: whoever reads `planets` sees the same answer as whoever reads the
    // biosphere.
    if output.biosphere.has_life() {
        let primary = output
            .primary_planet()
            .expect("an inhabited world has a primary planet");
        assert!(
            primary.life_exists,
            "the species table says there is life, so the primary planet must say so too"
        );
    }
}

#[test]
fn every_archetype_generates() {
    for archetype in ALL_ARCHETYPES {
        let output = generate(&input(archetype, 7))
            .unwrap_or_else(|error| panic!("{archetype:?} must generate a world, got {error}"));
        assert_eq!(
            output.seed,
            seed(7),
            "{archetype:?} keeps the seed it was given"
        );
        // At least one zone, no more than the closed set of kinds, and no kind
        // drawn twice: an empty or duplicating climate layer would be a silent
        // failure even though `generate` returned `Ok`.
        let mut kinds: Vec<ClimateKind> =
            output.climate.zones.iter().map(|zone| zone.kind).collect();
        let drawn = kinds.len();
        assert!(drawn >= 1, "{archetype:?} has a climate");
        assert!(
            drawn <= ClimateKind::ALL.len(),
            "{archetype:?} drew {drawn} zones, more than the {} kinds",
            ClimateKind::ALL.len()
        );
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds.len(), drawn, "{archetype:?} repeats a climate kind");
    }
}

#[test]
fn generation_is_deterministic() {
    let first = encode(&generate(&input(Archetype::HighFantasy, 42)).expect("L0..L6 run"));
    let second = encode(&generate(&input(Archetype::HighFantasy, 42)).expect("L0..L6 run"));
    assert_eq!(
        fnv1a64(&first),
        fnv1a64(&second),
        "the same seed must produce byte-identical worlds"
    );

    // A different seed must actually change the world: determinism that ignores the
    // seed would also pass the assertion above.
    let other = encode(&generate(&input(Archetype::HighFantasy, 43)).expect("L0..L6 run"));
    assert_ne!(
        fnv1a64(&first),
        fnv1a64(&other),
        "a different seed must produce a different world"
    );
}

#[test]
fn invalid_recipes_are_refused_before_any_layer_runs() {
    let mut recipe = WorldRecipe::new(seed(7));
    recipe.resource_abundance = Some(99.0);

    let error = generate(&WorldGenInput::new(recipe)).expect_err("out of range");

    assert!(
        matches!(
            error,
            GenError::InvalidConfig {
                source: ConfigError::OutOfRange { .. }
            }
        ),
        "a bad recipe never reaches L0: {error:?}"
    );
    assert_eq!(error.layer(), None, "no layer produced this error");
}

#[test]
fn a_matching_expected_version_passes_the_gate() {
    let request = input(Archetype::RealisticEarth, 7)
        .with_expected_generator_version(version::CURRENT_GENERATOR_VERSION);

    let output = generate(&request).expect("the gate lets the current version through");
    assert_eq!(output.generator_version, version::CURRENT_GENERATOR_VERSION);
}

#[test]
fn a_mismatched_expected_version_is_refused_before_generation() {
    // Older snapshot: refused rather than silently regenerated into a different world.
    let stale = GeneratorVersion::new(version::CURRENT_GENERATOR_VERSION.get() - 1);
    let older =
        WorldGenInput::new(WorldRecipe::new(seed(7))).with_expected_generator_version(stale);
    assert_eq!(
        generate(&older),
        Err(GenError::GeneratorVersionMismatch {
            found: stale,
            expected: version::CURRENT_GENERATOR_VERSION,
        })
    );

    // Newer snapshot: same refusal, other direction.
    let ahead = GeneratorVersion::new(version::CURRENT_GENERATOR_VERSION.get() + 1);
    let newer =
        WorldGenInput::new(WorldRecipe::new(seed(7))).with_expected_generator_version(ahead);
    assert_eq!(
        generate(&newer),
        Err(GenError::GeneratorVersionMismatch {
            found: ahead,
            expected: version::CURRENT_GENERATOR_VERSION,
        })
    );
}

#[test]
fn the_version_gate_is_checked_before_any_layer_runs() {
    // The refusal must not depend on how far generation would have got.
    let request = WorldGenInput::new(WorldRecipe::new(seed(7))).with_expected_generator_version(
        GeneratorVersion::new(version::CURRENT_GENERATOR_VERSION.get() + 4),
    );
    let error = generate(&request).expect_err("stale version");
    assert!(matches!(error, GenError::GeneratorVersionMismatch { .. }));
    assert_eq!(error.layer(), None, "no layer produced this error");
}

#[test]
fn version_metadata_is_exposed() {
    let current = version::CURRENT_GENERATOR_VERSION.get();
    assert!(current >= 1, "versions are one-based");
    assert_eq!(version::CURRENT, version::CURRENT_GENERATOR_VERSION);
    assert!(version::is_current(version::CURRENT));
    assert!(!version::is_current(GeneratorVersion::new(0)));
    assert!(!version::is_current(GeneratorVersion::new(current + 1)));
    assert_eq!(
        version::require_current(version::CURRENT),
        Ok(version::CURRENT)
    );
}

#[test]
fn backfill_takes_life_from_the_biosphere() {
    let resolved = recipe(Archetype::RealisticEarth, 7);
    let meta = MetaPhysics::build(&resolved).expect("L0 never fails");
    let mut celestial = CelestialSystem::build(&resolved, &meta).expect("L1 never fails");

    // L1 always says false; the species table is the source of truth.
    assert!(celestial.planets.iter().all(|planet| !planet.life_exists));

    let lifeless = Biosphere::default();
    backfill_life_exists(&mut celestial, &lifeless).expect("a system has a primary planet");
    assert!(
        celestial.planets.iter().all(|planet| !planet.life_exists),
        "an empty species table leaves every planet lifeless"
    );

    let inhabited = Biosphere {
        species_count: 3,
        sapient_species: Vec::new(),
        zones: Vec::new(),
    };
    backfill_life_exists(&mut celestial, &inhabited).expect("a system has a primary planet");

    let primary = celestial.primary_planet().expect("primary planet");
    assert!(primary.life_exists, "L4's species table says there is life");
    let others_with_life = celestial
        .planets
        .iter()
        .filter(|planet| planet.life_exists)
        .count();
    assert_eq!(
        others_with_life, 1,
        "only the primary planet records the back-fill"
    );

    // Sapient species alone also count as life (the old `||` condition).
    let mut celestial = CelestialSystem::build(&resolved, &meta).expect("L1 never fails");
    let sapient_only = Biosphere {
        species_count: 0,
        sapient_species: vec![SapientTraits {
            common_name: "人类".to_owned(),
            fire_use: true,
            manipulators: true,
        }],
        zones: Vec::new(),
    };
    backfill_life_exists(&mut celestial, &sapient_only).expect("a system has a primary planet");
    assert!(celestial.primary_planet().expect("primary").life_exists);
    assert!(sapient_only.has_life());
    assert_eq!(
        sapient_only
            .first_sapient()
            .map(|sapient| sapient.common_name.as_str()),
        Some("人类")
    );
}

#[test]
fn the_input_carries_the_seed() {
    let input = input(Archetype::OceanWorld, 555);
    assert_eq!(input.seed(), seed(555));
    assert_eq!(input.expected_generator_version, None);
    assert_eq!(input.recipe.archetype, Archetype::OceanWorld);
    assert_eq!(WorldSeed::new(555), Ok(seed(555)));
}
