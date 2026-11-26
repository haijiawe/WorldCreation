//! L5 (civilisation) and L6 (narrative).
//!
//! [`world_gen::pipeline::generate`] still stops at the L4 placeholder, so almost
//! every test here drives [`civilization::build`] / [`narrative::build`] directly
//! with real L0..L3 and a **synthetic** L4 [`Biosphere`]. That is deliberate: L5
//! and L6 must be testable on their own, and the two interesting L4 inputs
//! ("has sapients" / "has none") do not need a real biosphere simulation. The one
//! end-to-end test tolerates the L4 placeholder and skips, but fails loudly on any
//! other error, so it starts covering the full pipeline the moment L4 lands.
//!
//! ## A content inconsistency this file works around
//!
//! `assets/content/templates/world.json` ships `civilization_expected: false` for
//! `ice_world`, `desert_world`, `ocean_world`, `dying_earth`, `binary_star` and
//! `custom` even though all of them set `allow_sapient: true`. Under the L5
//! predicate (sapients ∧ `civilization_expected`) those archetypes have sapients
//! but no society, so their [`Civilization::population`] is `0`. The mandated
//! "life-rich beats harsh, both having sapients" comparison is therefore made
//! against a **patched** `ice_world` template whose only change is
//! `preset.civilization_expected = true`; the archetype's climate bias — the thing
//! under test — is untouched. See the report for the same note.

mod common;

use std::collections::BTreeSet;

use common::{encode, recipe};
use world_content::{ArchetypeTemplate, ContentPack};
use world_gen::config::Determinism;
use world_gen::layers::biosphere::{Biosphere, SapientTraits};
use world_gen::layers::celestial::CelestialSystem;
use world_gen::layers::civilization::{
    self, Civilization, DEFAULT_DISCOVERED_COUNT, Society, TECH_TABLE, TechId, Technology,
};
use world_gen::layers::climate::{self, Climate};
use world_gen::layers::geology::{self, Geology};
use world_gen::layers::meta::MetaPhysics;
use world_gen::layers::narrative::{self, Narrative};
use world_gen::{
    Archetype, GenError, Layer, ResolvedContent, ResolvedRecipe, WorldGenInput, WorldRecipe,
};

/// 任何一个原型能到的人口上限（R9 重标）。
///
/// `BASE_CARRYING_CAPACITY` 是 1:1 地球尺度的 3.5e9，乘满宜居度（1.0）、丰富度（2.5）
/// 与四个智慧种（4.0）得 3.5e10；上界取 1e11，仍然只是抓算术爆炸，不钉任何调过的值。
const POPULATION_SANITY_CEILING: u64 = 100_000_000_000;

/// L0..L5, kept together so a test can hand the same world to L6.
struct L5World {
    meta: MetaPhysics,
    celestial: CelestialSystem,
    geology: Geology,
    climate: Climate,
    civilization: Civilization,
}

fn embedded() -> &'static ContentPack {
    ContentPack::embedded().expect("the embedded content pack parses")
}

fn resolve<'a>(pack: &'a ContentPack, archetype: Archetype) -> ResolvedContent<'a> {
    ResolvedContent::resolve(pack, archetype).expect("every Archetype has a template")
}

/// Clones one archetype template so a test can patch it.
fn template(pack: &ContentPack, archetype: Archetype) -> ArchetypeTemplate {
    pack.archetype(archetype.as_str())
        .expect("every Archetype has a template")
        .clone()
}

/// Rebuilds a [`ResolvedContent`] around a patched template.
fn content_for<'a>(
    pack: &'a ContentPack,
    archetype_template: &'a ArchetypeTemplate,
    archetype: Archetype,
) -> ResolvedContent<'a> {
    ResolvedContent {
        archetype: archetype_template,
        archetype_id: archetype,
        biosphere: pack.biosphere_rules(),
        naming: pack.naming_rules(),
        species: pack.species_templates(),
        patterns: pack.patterns(),
        syllables: pack.syllables(),
    }
}

/// A synthetic L4: `species_count` species in total, the first `sapient_count` of
/// them sapient and able to use fire.
///
/// Written as `..Biosphere::default()` plus a field write rather than a full
/// literal so that a fourth field added by the L4 owner does not break this file.
fn biosphere_with(species_count: u32, sapient_count: usize) -> Biosphere {
    let sapients = (0..sapient_count)
        .map(|index| SapientTraits {
            common_name: format!("test-people-{index}"),
            fire_use: true,
            ..SapientTraits::default()
        })
        .collect();

    let mut biosphere = Biosphere {
        species_count,
        ..Biosphere::default()
    };
    biosphere.sapient_species = sapients;
    biosphere
}

/// A synthetic L4 whose sapients cannot act on their world (no fire, no hands).
fn helpless_biosphere(species_count: u32) -> Biosphere {
    let mut biosphere = Biosphere {
        species_count,
        ..Biosphere::default()
    };
    biosphere.sapient_species = vec![SapientTraits {
        common_name: "test-observers".to_owned(),
        ..SapientTraits::default()
    }];
    biosphere
}

/// A generated name must sit inside the pack's global character bounds and use
/// only the validated charset; a blank name fails the lower bound, so this
/// subsumes a bare "not empty" check.
fn assert_name_bounds(content: &ResolvedContent<'_>, name: &str, context: &str) {
    let bounds = content.naming.global_bounds;
    let chars = u32::try_from(name.chars().count()).unwrap_or(u32::MAX);
    assert!(
        chars >= bounds.min_chars && chars <= bounds.max_chars,
        "{context}: `{name}` has {chars} characters, outside [{}, {}]",
        bounds.min_chars,
        bounds.max_chars
    );
    assert!(
        name.chars().all(|character| character.is_ascii_alphabetic()
            || character == '-'
            || character == '\''),
        "{context}: `{name}` uses characters outside the name charset"
    );
}

/// Runs L0 → L5.
fn l5_world(
    resolved: &ResolvedRecipe,
    content: &ResolvedContent<'_>,
    biosphere: &Biosphere,
) -> L5World {
    let meta = MetaPhysics::build(resolved).expect("L0");
    let celestial = CelestialSystem::build(resolved, &meta).expect("L1");
    let geology = geology::build(resolved, &meta, &celestial).expect("L2");
    let climate = climate::build(resolved, &meta, &celestial, &geology, content).expect("L3");
    let civilization = civilization::build(
        resolved, &meta, &celestial, &geology, &climate, biosphere, content,
    )
    .expect("L5");
    L5World {
        meta,
        celestial,
        geology,
        climate,
        civilization,
    }
}

/// Runs L6 on an already-built L5 world.
fn narrative_of(world: &L5World, resolved: &ResolvedRecipe, biosphere: &Biosphere) -> Narrative {
    narrative::build(
        resolved,
        &world.meta,
        &world.celestial,
        &world.geology,
        &world.climate,
        biosphere,
        &world.civilization,
    )
    .expect("L6")
}

/// The society of a world that definitely has one, with a readable failure.
fn society_of(world: &L5World, expected: bool) -> &Society {
    match (&world.civilization.society, expected) {
        (Some(society), true) => society,
        (None, false) => panic!("this test only asks for worlds that have a society"),
        (Some(society), false) => {
            panic!(
                "expected no society, got one with {} people",
                society.population
            )
        }
        (None, true) => panic!("expected a society, got none"),
    }
}

#[test]
fn realistic_earth_has_a_society() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    assert!(
        content.archetype.preset.civilization_expected,
        "realistic_earth is the archetype the preset marks as a civilisation"
    );

    let biosphere = biosphere_with(12, 1);
    let mut populations = Vec::new();

    for raw_seed in [1_u64, 7, 42, 1234] {
        let resolved = recipe(Archetype::RealisticEarth, raw_seed);
        let world = l5_world(&resolved, &content, &biosphere);

        let society = society_of(&world, true);
        assert!(
            society.population > 0,
            "seed {raw_seed}: a society cannot have zero people"
        );
        assert!(
            society.population <= POPULATION_SANITY_CEILING,
            "seed {raw_seed}: implausible population {}",
            society.population
        );
        assert_name_bounds(
            &content,
            &society.name,
            &format!("seed {raw_seed}: the society name"),
        );
        assert_eq!(
            world.civilization.population(),
            society.population,
            "population() must agree with the society it exposes"
        );
        populations.push(society.population);
    }

    // 温带、生物丰富的世界必须过工业化阈值（`derive_cross_layer_feedback` 读的那个数），
    // 这正是这条公式存在的理由。R9 把承载量抬到 1:1 尺度之后这个方向只会更松，不会更紧。
    for population in populations {
        assert!(
            population > 1_000_000,
            "realistic_earth only supports {population} people, below the L5→L3/L2 threshold"
        );
    }
}

#[test]
fn culture_needs_a_mind() {
    // Same archetype, same recipe: only L4 differs. Habitability alone must not
    // conjure a society — a world of plants and animals has no polity.
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 3);

    let lifeless_minds = l5_world(&resolved, &content, &biosphere_with(12, 0));
    assert!(
        lifeless_minds.civilization.society.is_none(),
        "a biosphere with no sapient produced a society"
    );
    assert_eq!(lifeless_minds.civilization.population(), 0);

    let with_minds = l5_world(&resolved, &content, &biosphere_with(12, 1));
    let society = society_of(&with_minds, true);
    assert!(
        society.population > 0,
        "adding one sapient species produced a society with no people"
    );
}

#[test]
fn binary_star_has_sapients_but_no_society() {
    let pack = embedded();
    let content = resolve(pack, Archetype::BinaryStar);
    assert!(
        !content.archetype.preset.civilization_expected,
        "binary_star is the archetype the preset explicitly excludes"
    );

    let biosphere = biosphere_with(10, 2);
    let resolved = recipe(Archetype::BinaryStar, 5);
    let world = l5_world(&resolved, &content, &biosphere);

    assert!(
        world.civilization.society.is_none(),
        "binary_star has sapients but expects no civilisation, yet produced a society"
    );
    assert_eq!(
        world.civilization.population(),
        0,
        "a world with no society reports zero people"
    );

    let narrative = narrative_of(&world, &resolved, &biosphere);
    assert_eq!(
        narrative.event_count, 0,
        "a world with no society has no recorded historical beats"
    );
    // binary_star ships `fate_anchors_count: 0` and statistical causality, so the
    // fate-anchor rule gives zero for two independent reasons.
    assert_eq!(resolved.fate_anchors_count, 0);
    assert_eq!(narrative.fate_anchor_count, 0);

    // Anti-vacuity for the *technology* half: the same world still discovers the
    // technologies its recipe asks for. L6's zero is about the society, not about L5.
    assert_eq!(
        world.civilization.technology.max_level as usize,
        world.civilization.technology.discovered.len()
    );
    // The default tech level is exactly the shipped ladder's first five rungs:
    // an empty or differently-ordered list would break the prefix contract.
    assert_eq!(
        world.civilization.technology.discovered,
        TECH_TABLE[..DEFAULT_DISCOVERED_COUNT].to_vec(),
        "the default tech level discovers the first {DEFAULT_DISCOVERED_COUNT} \
         technologies, in order"
    );
    assert_eq!(
        world.civilization.technology.max_level,
        u16::try_from(DEFAULT_DISCOVERED_COUNT).expect("five fits in u16"),
        "the max level is the last discovered rung"
    );
}

#[test]
fn technology_is_a_prefix_ladder() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(8, 1);
    let mut previous_count = 0_usize;

    // 0.0 .. 10.0 in tenths: enough to walk every threshold on the ladder.
    for tenths in 0_u32..=100 {
        let mut resolved = recipe(Archetype::RealisticEarth, 11);
        resolved.tech_level = f64::from(tenths) / 10.0;

        let technology = civilization::build(
            &resolved,
            &MetaPhysics::build(&resolved).expect("L0"),
            &CelestialSystem::build(&resolved, &MetaPhysics::build(&resolved).expect("L0"))
                .expect("L1"),
            &Geology::default(),
            &Climate::default(),
            &biosphere,
            &content,
        )
        .expect("L5")
        .technology;

        let level = f64::from(tenths) / 10.0;
        // Each entry k unlocks at whole level k + 1, so the count is the floor of
        // the level, capped at the ladder's length.
        let expected = usize::try_from(tenths / 10)
            .unwrap_or(usize::MAX)
            .min(TECH_TABLE.len());

        assert_eq!(
            technology.discovered,
            TECH_TABLE[..expected],
            "tech_level {level} discovered the wrong prefix"
        );
        assert_eq!(
            technology.max_level as usize,
            technology.discovered.len(),
            "max_level must be the number of discovered technologies"
        );
        assert!(
            technology.discovered.len() >= previous_count,
            "tech_level {level} discovered fewer technologies than a lower level"
        );
        previous_count = technology.discovered.len();
    }

    assert_eq!(
        previous_count,
        TECH_TABLE.len(),
        "the sweep must reach the top of the ladder"
    );
}

#[test]
fn default_tech_level_discovers_steam_but_not_electricity() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(8, 1);
    let resolved = recipe(Archetype::RealisticEarth, 11);
    assert_eq!(resolved.tech_level, 5.0, "the recipe default is 5.0");

    let world = l5_world(&resolved, &content, &biosphere);
    let technology = &world.civilization.technology;

    assert_eq!(
        technology.max_level, 5,
        "the default level discovers five technologies"
    );
    assert!(
        world.civilization.has_technology(TechId::SteamPower),
        "the L5→L3/L2 feedback requires steam power at the default level"
    );
    assert!(
        !world.civilization.has_technology(TechId::Electricity),
        "electricity must stay undiscovered at the default level"
    );
    assert_eq!(
        technology.discovered.last().copied(),
        Some(TechId::SteamPower),
        "the prefix must end exactly at steam power"
    );
}

#[test]
fn tech_level_outside_the_representable_range_is_refused() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(8, 1);
    let meta_recipe = recipe(Archetype::RealisticEarth, 13);
    let meta = MetaPhysics::build(&meta_recipe).expect("L0");
    let celestial = CelestialSystem::build(&meta_recipe, &meta).expect("L1");
    let geology = geology::build(&meta_recipe, &meta, &celestial).expect("L2");
    let climate = climate::build(&meta_recipe, &meta, &celestial, &geology, &content).expect("L3");

    // NaN / ±∞ cannot be quantised at all.
    for impossible in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut resolved = recipe(Archetype::RealisticEarth, 13);
        resolved.tech_level = impossible;
        let error = civilization::build(
            &resolved, &meta, &celestial, &geology, &climate, &biosphere, &content,
        )
        .expect_err("a non-finite tech_level must be refused");
        let GenError::LayerFailed { layer, source } = error else {
            panic!("expected a layer failure for tech_level {impossible}, got {error:?}");
        };
        assert_eq!(layer, Layer::Civilization);
        assert!(
            matches!(*source, GenError::Quantise { .. }),
            "a non-finite tech_level must be refused as unquantisable, got {source:?}"
        );
    }

    // Representable but outside the contract range: an inconsistent recipe, not a
    // harsh world. This path already names its layer, so it is not re-wrapped.
    for out_of_range in [-0.5_f64, 10.5] {
        let mut resolved = recipe(Archetype::RealisticEarth, 13);
        resolved.tech_level = out_of_range;
        let error = civilization::build(
            &resolved, &meta, &celestial, &geology, &climate, &biosphere, &content,
        )
        .expect_err("a tech_level outside TECH_LEVEL_RANGE must be refused");
        assert!(
            matches!(
                error,
                GenError::Invariant {
                    layer: Layer::Civilization,
                    ..
                }
            ),
            "an out-of-range tech_level is an invariant violation, got {error:?}"
        );
    }
}

#[test]
fn fate_anchors_require_fate_anchored_causality() {
    let pack = embedded();
    let biosphere = biosphere_with(9, 1);

    for archetype in [
        Archetype::HighFantasy,
        Archetype::LowFantasy,
        Archetype::DyingEarth,
    ] {
        let content = resolve(pack, archetype);
        let resolved = recipe(archetype, 21);
        assert!(
            resolved.fate_anchors_count > 0,
            "{} is supposed to be fate-anchored at the recipe level",
            archetype.as_str()
        );

        let world = l5_world(&resolved, &content, &biosphere);
        assert_eq!(
            world.meta.causality.determinism,
            Determinism::FateAnchored,
            "{} must be fate-anchored at the L0 level too",
            archetype.as_str()
        );
        assert!(
            world.meta.causality.fate_anchors,
            "{} must place anchors at the L0 level",
            archetype.as_str()
        );

        let narrative = narrative_of(&world, &resolved, &biosphere);
        assert_eq!(
            narrative.fate_anchor_count,
            resolved.fate_anchors_count,
            "{} did not carry its fate-anchor budget through L6",
            archetype.as_str()
        );
    }

    // The statistically-determined archetype gets none, even though L5 derives a
    // perfectly good society from it.
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 21);
    assert_eq!(resolved.fate_anchors_count, 0);
    let world = l5_world(&resolved, &content, &biosphere);
    assert_eq!(
        world.meta.causality.determinism,
        Determinism::Statistical,
        "realistic_earth must not be fate-anchored"
    );
    let society = society_of(&world, true);
    assert!(
        society.population > 0,
        "a statistical world still supports a society with people"
    );
    assert_eq!(
        narrative_of(&world, &resolved, &biosphere).fate_anchor_count,
        0
    );
}

#[test]
fn fate_anchors_ignore_a_statistical_world_that_asks_for_them() {
    // Guards the `determinism == FateAnchored` conjunct: a recipe can be given a
    // non-zero `fate_anchors_count` (the field is public), and a world with
    // statistical causality must still emit zero anchors. Drop the guard and this
    // test fails with 9 anchors on a statistical world.
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(9, 1);

    let mut resolved = recipe(Archetype::RealisticEarth, 22);
    resolved.fate_anchors_count = 9;
    let world = l5_world(&resolved, &content, &biosphere);
    assert_eq!(world.meta.causality.determinism, Determinism::Statistical);

    assert_eq!(
        narrative_of(&world, &resolved, &biosphere).fate_anchor_count,
        0,
        "a statistically-determined world minted fate anchors"
    );
}

#[test]
fn society_names_are_ascii_and_reproducible() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(12, 1);
    let mut seen = BTreeSet::new();

    for raw_seed in [1_u64, 2, 3, 99, 424242] {
        let resolved = recipe(Archetype::RealisticEarth, raw_seed);
        let first = l5_world(&resolved, &content, &biosphere);
        let second = l5_world(&resolved, &content, &biosphere);

        let first_name = &society_of(&first, true).name;
        let second_name = &society_of(&second, true).name;

        assert_eq!(
            first_name, second_name,
            "seed {raw_seed}: the same seed produced two different society names"
        );
        assert!(
            first_name.is_ascii(),
            "seed {raw_seed}: society name {first_name:?} is not ASCII"
        );
        assert!(
            first_name
                .chars()
                .all(|character| character.is_ascii_alphanumeric()
                    || matches!(character, ' ' | '-' | '\'')),
            "seed {raw_seed}: society name {first_name:?} uses characters the naming rules forbid"
        );
        seen.insert(first_name.clone());
    }

    assert!(
        seen.len() >= 2,
        "five seeds produced one society name ({seen:?}); the name is not seed-dependent"
    );
}

#[test]
fn recipe_override_wins_the_society_name() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(12, 1);

    let mut overridden = recipe(Archetype::RealisticEarth, 17);
    overridden.civilization_name = Some("Sigil of the Long Dawn".to_owned());

    let first = l5_world(&overridden, &content, &biosphere);
    let second = l5_world(&overridden, &content, &biosphere);
    assert_eq!(
        society_of(&first, true).name,
        "Sigil of the Long Dawn",
        "the recipe override did not become the society name"
    );
    assert_eq!(
        encode(&first.civilization),
        encode(&second.civilization),
        "the override path is not reproducible"
    );

    // Anti-vacuity: the same seed without the override draws a different name, so
    // the assertion above really is about the override and not about a constant.
    let generated = l5_world(&recipe(Archetype::RealisticEarth, 17), &content, &biosphere);
    assert_ne!(
        society_of(&generated, true).name,
        "Sigil of the Long Dawn",
        "the generated name happened to equal the override"
    );

    // Surrounding whitespace is not part of a name; the trimmed text is stored.
    let mut padded = recipe(Archetype::RealisticEarth, 17);
    padded.civilization_name = Some("  \tSigil of the Long Dawn \r\n".to_owned());
    assert_eq!(
        society_of(&l5_world(&padded, &content, &biosphere), true).name,
        "Sigil of the Long Dawn",
        "the override was not trimmed before use"
    );
}

#[test]
fn blank_override_falls_back_to_the_generated_name() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(12, 1);

    let generated = l5_world(&recipe(Archetype::RealisticEarth, 23), &content, &biosphere);
    let expected = society_of(&generated, true).name.clone();

    // An empty override means "not set", not "a nameless people": recipe validation
    // already refuses blank names, so a blank one can only reach here from a
    // hand-built `ResolvedRecipe`, and falling back is friendlier than failing.
    for blank in ["", " ", "\t", " \n\r\t "] {
        let mut resolved = recipe(Archetype::RealisticEarth, 23);
        resolved.civilization_name = Some(blank.to_owned());
        let world = l5_world(&resolved, &content, &biosphere);
        assert_eq!(
            society_of(&world, true).name,
            expected,
            "a blank override ({blank:?}) changed the name instead of falling back"
        );
    }
}

#[test]
fn overlong_override_is_refused() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(8, 1);
    let base = recipe(Archetype::RealisticEarth, 29);
    let meta = MetaPhysics::build(&base).expect("L0");
    let celestial = CelestialSystem::build(&base, &meta).expect("L1");
    let geology = geology::build(&base, &meta, &celestial).expect("L2");
    let climate = climate::build(&base, &meta, &celestial, &geology, &content).expect("L3");

    let mut resolved = base;
    resolved.civilization_name = Some("a".repeat(world_gen::config::MAX_NAME_BYTES + 1));
    let error = civilization::build(
        &resolved, &meta, &celestial, &geology, &climate, &biosphere, &content,
    )
    .expect_err("an oversized civilization_name must be refused");
    assert!(
        matches!(
            error,
            GenError::Invariant {
                layer: Layer::Civilization,
                ..
            }
        ),
        "an oversized override is an invariant violation, got {error:?}"
    );

    // Exactly at the limit is accepted: the bound is inclusive, as in `WorldRecipe`.
    let mut at_limit = recipe(Archetype::RealisticEarth, 29);
    at_limit.civilization_name = Some("b".repeat(world_gen::config::MAX_NAME_BYTES));
    let accepted = civilization::build(
        &at_limit, &meta, &celestial, &geology, &climate, &biosphere, &content,
    )
    .expect("a name of exactly MAX_NAME_BYTES must be accepted");
    assert_eq!(
        accepted.society.expect("a society").name.len(),
        world_gen::config::MAX_NAME_BYTES
    );
}

#[test]
fn pre_civilisational_archetypes_have_sapients_but_no_society() {
    // Content ships these five with `civilization_expected: false` on purpose: they
    // are the pre-civilisational state — minds exist, an organised society does not
    // yet. This pins the distinction the L5 predicate is built on, so "no society"
    // can never be confused with "no sapients".
    let pack = embedded();
    let biosphere = biosphere_with(12, 2);
    assert_eq!(
        biosphere.sapient_species.len(),
        2,
        "the fixture must contain two sapients, otherwise this test proves nothing"
    );
    assert!(
        biosphere.first_sapient().is_some(),
        "the fixture must contain a sapient, otherwise this test proves nothing"
    );

    for archetype in [
        Archetype::BinaryStar,
        Archetype::DesertWorld,
        Archetype::DyingEarth,
        Archetype::IceWorld,
        Archetype::OceanWorld,
    ] {
        let content = resolve(pack, archetype);
        assert!(
            !content.archetype.preset.civilization_expected,
            "{} is supposed to ship civilization_expected: false",
            archetype.as_str()
        );

        let world = l5_world(&recipe(archetype, 5), &content, &biosphere);
        assert!(
            world.civilization.society.is_none(),
            "{} has sapients but expects no civilisation, yet a society was built",
            archetype.as_str()
        );
        assert_eq!(
            world.civilization.population(),
            0,
            "{} has no society, so it cannot have people",
            archetype.as_str()
        );
        assert_eq!(
            narrative_of(&world, &recipe(archetype, 5), &biosphere).event_count,
            0,
            "{} has no society, so L6 must record no beats",
            archetype.as_str()
        );
    }
}

#[test]
fn population_is_larger_on_a_life_rich_world() {
    // `ice_world` ships `civilization_expected: false` on purpose: it is the
    // pre-civilisational state, sapients present but no organised society, and such
    // a world has population 0 by definition. This test is about the *carrying
    // capacity* formula, so the harsh side's preset flag is switched on to let a
    // society exist at all; nothing else is patched, and in particular the climate
    // bias the population formula reads is the one the content pack ships. The
    // pre-civilisational archetypes themselves are pinned separately by
    // `pre_civilisational_archetypes_have_sapients_but_no_society`.
    let pack = embedded();
    let jungle_content = resolve(pack, Archetype::JungleWorld);
    let mut ice_template = template(pack, Archetype::IceWorld);
    ice_template.preset.civilization_expected = true;
    let ice_content = content_for(pack, &ice_template, Archetype::IceWorld);

    let biosphere = biosphere_with(12, 1);
    let mut jungle_total = 0_u128;
    let mut ice_total = 0_u128;

    for raw_seed in 1..=40_u64 {
        let jungle_recipe = recipe(Archetype::JungleWorld, raw_seed);
        let ice_recipe = recipe(Archetype::IceWorld, raw_seed);

        let jungle = l5_world(&jungle_recipe, &jungle_content, &biosphere);
        let ice = l5_world(&ice_recipe, &ice_content, &biosphere);

        let jungle_society = society_of(&jungle, true);
        let ice_society = society_of(&ice, true);
        let jungle_population = jungle_society.population;
        let ice_population = ice_society.population;
        jungle_total += u128::from(jungle_population);
        ice_total += u128::from(ice_population);

        assert!(
            jungle_population > ice_population,
            "seed {raw_seed}: jungle_world supports {jungle_population} people but ice_world {ice_population}"
        );
    }

    assert!(
        jungle_total > ice_total,
        "the life-rich archetype is not larger on average"
    );
}

#[test]
fn more_species_means_more_people() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 31);

    let barren_food_web = l5_world(&resolved, &content, &biosphere_with(1, 1))
        .civilization
        .population();
    let rich_food_web = l5_world(&resolved, &content, &biosphere_with(30, 1))
        .civilization
        .population();
    assert!(
        rich_food_web > barren_food_web,
        "a 30-species food web ({rich_food_web}) is not richer than a 1-species one ({barren_food_web})"
    );

    let one_people = l5_world(&resolved, &content, &biosphere_with(12, 1))
        .civilization
        .population();
    let several_peoples = l5_world(&resolved, &content, &biosphere_with(12, 4))
        .civilization
        .population();
    assert!(
        several_peoples > one_people,
        "four sapient species ({several_peoples}) do not out-populate one ({one_people})"
    );
}

#[test]
fn narrative_counts_grow_with_capability() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 37);

    let with_hands = biosphere_with(12, 1);
    let without_hands = helpless_biosphere(12);

    let capable = l5_world(&resolved, &content, &with_hands);
    let passive = l5_world(&resolved, &content, &without_hands);
    // The two worlds differ only in whether the sapients can act, so the L4→L5
    // feedback beat is the only difference in the count.
    assert_eq!(
        narrative_of(&capable, &resolved, &with_hands).event_count,
        narrative_of(&passive, &resolved, &without_hands).event_count + 1,
        "the L4→L5 mind beat is missing or double-counted"
    );

    // More technology must mean more beats: it is the most direct civilisational
    // driver in the formula.
    let mut industrial = recipe(Archetype::RealisticEarth, 37);
    industrial.tech_level = 9.0;
    let industrial_world = l5_world(&industrial, &content, &with_hands);
    assert!(
        narrative_of(&industrial_world, &industrial, &with_hands).event_count
            > narrative_of(&capable, &resolved, &with_hands).event_count,
        "raising tech_level did not add any historical beats"
    );
}

#[test]
fn society_with_zero_population_is_refused() {
    // L5 guarantees at least one member, so this can only come from a hand-built
    // value — but L6 must not silently narrate a polity of nobody.
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 41);
    let biosphere = biosphere_with(12, 1);
    let world = l5_world(&resolved, &content, &biosphere);

    let empty_society = Civilization {
        society: Some(Society {
            population: 0,
            name: "nobody".to_owned(),
        }),
        technology: Technology::default(),
    };

    let error = narrative::build(
        &resolved,
        &world.meta,
        &world.celestial,
        &world.geology,
        &world.climate,
        &biosphere,
        &empty_society,
    )
    .expect_err("a zero-population society must be refused");

    assert!(
        matches!(
            error,
            GenError::Invariant {
                layer: Layer::Narrative,
                ..
            }
        ),
        "expected an L6 invariant, got {error:?}"
    );
}

#[test]
fn determinism_two_runs_are_byte_identical() {
    let pack = embedded();
    let biosphere = biosphere_with(12, 1);
    let mut distinct_societies = 0_usize;

    for archetype in Archetype::ALL {
        let content = resolve(pack, archetype);
        let resolved = recipe(archetype, 77);

        let first = l5_world(&resolved, &content, &biosphere);
        let second = l5_world(&resolved, &content, &biosphere);

        assert_eq!(
            encode(&first.civilization),
            encode(&second.civilization),
            "{}: L5 is not reproducible",
            archetype.as_str()
        );
        assert_eq!(
            encode(&narrative_of(&first, &resolved, &biosphere)),
            encode(&narrative_of(&second, &resolved, &biosphere)),
            "{}: L6 is not reproducible",
            archetype.as_str()
        );

        if first.civilization.society.is_some() {
            distinct_societies += 1;
        }
    }

    // Anti-vacuity: the encoding must depend on the seed's drawn name, otherwise
    // the comparisons above could pass on a constant output.
    let content = resolve(pack, Archetype::RealisticEarth);
    let low = l5_world(
        &recipe(Archetype::RealisticEarth, 1000),
        &content,
        &biosphere,
    );
    let high = l5_world(
        &recipe(Archetype::RealisticEarth, 1001),
        &content,
        &biosphere,
    );
    assert_ne!(
        encode(&low.civilization),
        encode(&high.civilization),
        "two seeds produced byte-identical civilisations"
    );

    assert!(
        distinct_societies > 0,
        "no archetype in the sweep produced a society at all"
    );
}

#[test]
fn hundred_seeds_and_eleven_archetypes_stay_sane() {
    let pack = embedded();
    let biosphere = biosphere_with(11, 2);
    let mut with_society = 0_usize;
    let mut without_society = 0_usize;
    let mut max_population = 0_u64;
    let mut populations: BTreeSet<u64> = BTreeSet::new();
    let mut event_counts: BTreeSet<u32> = BTreeSet::new();

    for raw_seed in 1..=100_u64 {
        for archetype in Archetype::ALL {
            let content = resolve(pack, archetype);
            let resolved = recipe(archetype, raw_seed);
            let world = l5_world(&resolved, &content, &biosphere);
            let narrative = narrative_of(&world, &resolved, &biosphere);

            let civilization = &world.civilization;
            assert_eq!(
                civilization.technology.max_level as usize,
                civilization.technology.discovered.len(),
                "{} seed {raw_seed}: max_level disagrees with discovered",
                archetype.as_str()
            );
            assert!(
                civilization.technology.max_level as usize <= TECH_TABLE.len(),
                "{} seed {raw_seed}: discovered more technologies than the ladder holds",
                archetype.as_str()
            );
            assert!(
                narrative.fate_anchor_count <= resolved.fate_anchors_count,
                "{} seed {raw_seed}: L6 minted more fate anchors than the recipe allows",
                archetype.as_str()
            );

            match &civilization.society {
                Some(society) => {
                    with_society += 1;
                    max_population = max_population.max(society.population);
                    populations.insert(society.population);
                    event_counts.insert(narrative.event_count);
                    assert!(
                        society.population > 0 && society.population <= POPULATION_SANITY_CEILING,
                        "{} seed {raw_seed}: implausible population {}",
                        archetype.as_str(),
                        society.population
                    );
                    assert_name_bounds(
                        &content,
                        &society.name,
                        &format!("{} seed {raw_seed}: society name", archetype.as_str()),
                    );
                    assert!(
                        narrative.event_count > 0,
                        "{} seed {raw_seed}: a society recorded no historical beats",
                        archetype.as_str()
                    );
                }
                None => {
                    without_society += 1;
                    assert_eq!(
                        civilization.population(),
                        0,
                        "{} seed {raw_seed}: no society but a non-zero population",
                        archetype.as_str()
                    );
                    assert_eq!(
                        narrative.event_count,
                        0,
                        "{} seed {raw_seed}: no society but recorded beats",
                        archetype.as_str()
                    );
                }
            }
        }
    }

    assert_eq!(
        with_society + without_society,
        100 * Archetype::ALL.len(),
        "the sweep must visit every (seed, archetype) pair exactly once"
    );
    // Both branches must be exercised, otherwise the match above is half-vacuous.
    assert!(with_society > 0, "no world in the sweep had a society");
    assert!(
        without_society > 0,
        "every world in the sweep had a society; the None branch is untested"
    );
    assert!(
        max_population > 1_000_000,
        "no world in the sweep cleared the industrialisation threshold"
    );
    // Spread, not just sanity. Every assertion above would still pass if the
    // population and event-count formulas collapsed to a single constant for all
    // 1100 (seed, archetype) pairs — `population > 0` and `event_count > 0` are
    // shape checks, not distribution checks. A formula that stopped reading its
    // inputs is exactly the silent regression a golden file cannot catch (the
    // golden only compares three seeds), so pin a floor on the variety here.
    //
    // Thresholds are measured, not guessed. On the shipped content pack this sweep
    // yields 600 societies over 247 distinct populations and 7 distinct event
    // counts, with a 2,236,800 .. 7,084,800 span (3.17x). The floors below sit far
    // under those numbers so an intentional tuning change does not trip them, while
    // a collapse to one or two values still does.
    assert!(
        populations.len() >= 100,
        "the sweep produced only {} distinct population(s) across {} societies; \
         a formula that ignores its inputs would look like this",
        populations.len(),
        with_society
    );
    assert!(
        event_counts.len() >= 5,
        "the sweep produced only {} distinct event count(s) across {} societies; \
         L6's beats are supposed to vary with population, tech and zone count",
        event_counts.len(),
        with_society
    );
    let min_population = populations.iter().next().copied().unwrap_or(0);
    assert!(
        min_population.saturating_mul(2) < max_population,
        "population span is {min_population}..{max_population}, under 2x; the \\
         habitability/richness inputs are barely moving the result"
    );
}

#[test]
fn civilization_guard_is_load_bearing() {
    // The three signals that must all agree for a society to exist. This test fails
    // if the `civilization_expected` conjunct is dropped from the predicate.
    let pack = embedded();
    let biosphere = biosphere_with(12, 1);

    let mut suppressed = template(pack, Archetype::RealisticEarth);
    suppressed.preset.civilization_expected = false;
    let suppressed_content = content_for(pack, &suppressed, Archetype::RealisticEarth);

    let mut allowed = template(pack, Archetype::IceWorld);
    allowed.preset.civilization_expected = true;
    let allowed_content = content_for(pack, &allowed, Archetype::IceWorld);

    let realistic = recipe(Archetype::RealisticEarth, 51);
    let ice = recipe(Archetype::IceWorld, 51);

    assert!(
        l5_world(&realistic, &suppressed_content, &biosphere)
            .civilization
            .society
            .is_none(),
        "an archetype that does not expect a civilisation produced one"
    );
    let allowed_world = l5_world(&ice, &allowed_content, &biosphere);
    let allowed_society = society_of(&allowed_world, true);
    assert!(
        allowed_society.population > 0,
        "an archetype that does expect a civilisation produced an empty one"
    );

    // And the recipe side: a world that forbids sapients gets no society even when
    // L4 hands it one and the archetype expects a civilisation.
    let mut no_sapients = recipe(Archetype::RealisticEarth, 51);
    no_sapients.allow_sapient = false;
    let content = resolve(pack, Archetype::RealisticEarth);
    assert!(
        l5_world(&no_sapients, &content, &biosphere)
            .civilization
            .society
            .is_none(),
        "a recipe with allow_sapient = false produced a society"
    );
}

#[test]
fn end_to_end_pipeline_reaches_l5_and_l6() {
    // While L4 was a placeholder this test tolerated exactly that error and nothing
    // else; now that it builds, the `Ok` arm below carries the real assertions. The
    // tolerant arm stays so the test still reports a useful skip if a later change
    // reinstates a placeholder upstream of L5.
    let mut request = WorldRecipe::new(common::seed(9));
    request.archetype = Archetype::RealisticEarth;

    let first = world_gen::generate(&WorldGenInput::new(request.clone()));
    let second = world_gen::generate(&WorldGenInput::new(request));

    match (first, second) {
        (Ok(first), Ok(second)) => {
            // Rule 8: the whole assembled world, not just L5/L6, must serialise to
            // the same bytes for the same recipe and seed.
            assert_eq!(
                encode(&first),
                encode(&second),
                "two identical requests produced different worlds"
            );

            let has_society = first.civilization.society.is_some();
            // RealisticEarth expects a civilisation, so a sapient out of L4 must
            // become a society here — the predicate is a derivation, not a default.
            assert_eq!(
                has_society,
                first.biosphere.first_sapient().is_some(),
                "L5 disagrees with L4 about whether the world has a people"
            );
            assert_eq!(
                first.narrative.event_count == 0,
                !has_society,
                "L6 recorded beats for a world without a society, or none for one with a society"
            );
            assert_eq!(
                first.civilization.population() > 0,
                has_society,
                "population and society disagree in the assembled output"
            );
        }
        (
            Err(GenError::NotImplemented {
                layer: Layer::Biosphere,
            }),
            _,
        )
        | (
            _,
            Err(GenError::NotImplemented {
                layer: Layer::Biosphere,
            }),
        ) => {
            // Tolerated until L4 stops being a placeholder.
        }
        (Err(other), _) | (_, Err(other)) => {
            panic!("the pipeline failed below L5 with {other:?}");
        }
    }
}
