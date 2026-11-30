//! 流水线：层序、全有或全无的行为、版本闸门以及
//! L4 → L1 `life_exists` back-fill.
//!
//! 自 JOB-0003 起六层全部实现，所以本文件断言的是一个完整的
//! 世界：每个原型都能生成，重复同一个种子结果逐字节一致，
//! 并且跨层耦合成立。逐层的算术放在
//! `layers_l2_l3.rs`、`layers_l4_biosphere.rs` 和 `layers_l5_l6.rs`；本文件
//! 只关心组合是否可靠。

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

/// 内容包里的每个原型，这样新增一个也不会在这里被漏掉。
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
    // 名字来自 L6 叙事层自己的命名通道，所以它必须
    // 是原型声明的名字，而不是占位符。
    assert_eq!(output.name, Archetype::RealisticEarth.default_name());
    assert!(
        output.dataset_version.get() >= 1,
        "the output records the content pack it came from"
    );

    // 每一层都有贡献；这里出现空层意味着某一层悄悄地
    // 什么都没做，即便 `generate` 返回了 `Ok`，这仍是失败。
    assert!(output.meta_physics.matter.element_count > 0);
    // seed 7 的 L1 布局抽出六颗行星，其中恰好一颗是主行星（R2 种子链接线后由 8 变 6）。
    assert_eq!(
        output.celestial.planets.len(),
        6,
        "seed 7 draws six planets"
    );
    // 主索引必须指向那些行星中的一个，而写实的地球
    // 强制它的主星可居住，所以被指向的行星必须这么声明。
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

    // L4 → L1 的回填必须在返回的世界里可见，而不只是在
    // helper 里：读 `planets` 的人和读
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
        // 至少一个 zone，种类不超过那个封闭集合，且没有哪种
        // 被抽中两次：空的气候层或重复的气候层会是悄无声息的
        // 失败，即便 `generate` 返回了 `Ok`。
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

    // 不同的种子必须真的改变世界：无视种子的确定性
    // 同样能通过上面的断言。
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
    // 更旧的快照：被拒绝，而不是悄悄重生成成另一个世界。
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

    // 更新的快照：同样拒绝，方向相反。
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
    // 拒绝不得取决于 generation 本来会走到哪一步。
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

    // L1 总是说 false；物种表才是事实来源。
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
