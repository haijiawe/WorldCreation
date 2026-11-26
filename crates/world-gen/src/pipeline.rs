//! The pipeline: L0 → L1 → … → L6, all or nothing.
//!
//! # The contract this file enforces
//!
//! 1. **Order.** Layers run in [`Layer::ALL`] order. A layer only ever sees the
//!    output of the layers before it.
//! 2. **Total or nothing.** The first error aborts the whole generation and is
//!    returned attributed to its layer. There is no partially filled
//!    [`WorldOutput`], no "best effort" mode and no way to observe a half-built
//!    world: the value simply does not exist if any layer failed.
//! 3. **`life_exists` is back-filled from L4.** L1 writes `false` (it cannot know);
//!    after L4 the pipeline writes [`biosphere::Biosphere::has_life`] into the primary planet.
//!    This is the fix for the old code's bug (`VirtualWorldEngine.ts:288-293`):
//!    the celestial layer used to *own* `lifeExists`, so it disagreed with the
//!    species table whenever L4 changed.
//! 4. **Cross-layer feedback is derived, not applied.** [`derive_cross_layer_feedback`]
//!    records what coupled after the fact; it never feeds back into a layer's
//!    numbers, so generation stays acyclic and reproducible.

use world_content::ContentPack;

use crate::catalog::CosmosCatalog;
use crate::config::ResolvedRecipe;
use crate::content::ResolvedContent;
use crate::error::GenError;
use crate::layers::{biosphere, celestial, civilization, climate, geology, meta, narrative};
use crate::output::WorldOutput;
use crate::provenance_section::{CONTENT_PACK_DATASET_ID, WorldProvenance};
use crate::types::{CrossLayerFeedback, FeedbackEdge, FeedbackKind, Fixed, Layer, WorldGenInput};
use crate::version;

/// Generates a world.
///
/// # Order
///
/// 1. The version gate, when [`WorldGenInput::expected_generator_version`] is set.
///    A mismatch is refused before any work is done, so an old snapshot is never
///    silently replaced by a different world from the same seed.
/// 2. Recipe resolution: validate, then let explicit fields override the archetype
///    preset.
/// 3. L0 → L6, in order, aborting on the first error.
/// 4. The L4 → L1 `life_exists` back-fill.
/// 5. The cross-layer feedback.
///
/// # Errors
///
/// - [`GenError::GeneratorVersionMismatch`] for a stale/future expected version.
/// - [`GenError::InvalidConfig`] for a recipe that fails validation.
/// - [`GenError::Content`] when the compiled content pack cannot serve this
///   archetype; checked before any layer runs.
/// - Any layer's own error, attributed with [`GenError::in_layer`]. Since JOB-0003
///   no layer is a placeholder, so [`GenError::NotImplemented`] is no longer
///   produced here; the variant stays in the enum because a later job that adds a
///   system kind may need to refuse one it does not implement yet.
pub fn generate(input: &WorldGenInput) -> Result<WorldOutput, GenError> {
    generate_with_pack(input, ContentPack::embedded()?)
}

/// Generates a world against an explicit content pack (JOB-0095).
///
/// `generate` is this function with the embedded pack, so the only difference between the
/// two paths is *which* definitions the world is born with. The caller supplies the pack it
/// will later freeze into `WorldState.material.catalog`, which keeps generation and the
/// compiled catalogue from ever disagreeing.
///
/// # Errors
///
/// The same set `generate` documents.
pub fn generate_with_pack(
    input: &WorldGenInput,
    pack: &ContentPack,
) -> Result<WorldOutput, GenError> {
    if let Some(expected) = input.expected_generator_version {
        version::require_current(expected)?;
    }

    let mut recipe: ResolvedRecipe = input.recipe.merge()?;

    // 变量优先于常量：只有诊断路径会先改写这一层，从而**只**让该层及其下游变。
    // 这条覆盖口是「改任一层 seed，下游必变」的判别力测试用的，正常生成永远走默认派生链。
    if let Some((level, seed)) = input.seed_override {
        recipe.layer_seeds = recipe.layer_seeds.with_level_override(level, seed)?;
    }

    // The content pack is compiled in (`world-content`), so a failure here is a
    // broken build rather than a bad recipe; it is checked before any layer runs so
    // that no world is ever produced against content the code does not understand.
    let content = ResolvedContent::resolve(pack, recipe.archetype)?;

    let meta_physics =
        meta::MetaPhysics::build(&recipe).map_err(|error| error.in_layer(Layer::MetaPhysics))?;
    let mut celestial = celestial::CelestialSystem::build(&recipe, &meta_physics)
        .map_err(|error| error.in_layer(Layer::Celestial))?;
    let geology = geology::build(&recipe, &meta_physics, &celestial)
        .map_err(|error| error.in_layer(Layer::Geology))?;
    let climate = climate::build(&recipe, &meta_physics, &celestial, &geology, &content)
        .map_err(|error| error.in_layer(Layer::Climate))?;
    let biosphere = biosphere::build(
        &recipe,
        &meta_physics,
        &celestial,
        &geology,
        &climate,
        &content,
    )
    .map_err(|error| error.in_layer(Layer::Biosphere))?;

    // L4 → L1: the species table decides whether the primary planet has life.
    backfill_life_exists(&mut celestial, &biosphere)?;

    let civilization = civilization::build(
        &recipe,
        &meta_physics,
        &celestial,
        &geology,
        &climate,
        &biosphere,
        &content,
    )
    .map_err(|error| error.in_layer(Layer::Civilization))?;
    let narrative = narrative::build(
        &recipe,
        &meta_physics,
        &celestial,
        &geology,
        &climate,
        &biosphere,
        &civilization,
    )
    .map_err(|error| error.in_layer(Layer::Narrative))?;

    let feedback =
        derive_cross_layer_feedback(&meta_physics, &geology, &climate, &biosphere, &civilization);

    // 溯源段与七层读的是同一份 `LayerSeeds`（`recipe` 里的那一份），所以段里记的种子就是
    // 七层实际开流用的种子，不可能各说各话。
    let provenance = WorldProvenance::build(
        &recipe.layer_seeds,
        CONTENT_PACK_DATASET_ID,
        pack.dataset_version(),
    )
    .map_err(|error| GenError::Content {
        path: "provenance_section".to_owned(),
        reason: error.to_string(),
    })
    .map_err(|error| error.in_layer(Layer::MetaPhysics))?;

    // S0–S2 目录：三段各读自己那一格的种子，互不读取，也不读 L0–L6 的任何产物。
    // 因此「改任一层种子只有那一层的目录变」是结构上成立的，且目录内容不会渗回七层。
    let catalog = CosmosCatalog::build(&recipe.layer_seeds)
        .map_err(|error| error.in_layer(Layer::MetaPhysics))?;

    Ok(WorldOutput {
        generator_version: version::CURRENT_GENERATOR_VERSION,
        seed: recipe.seed,
        name: recipe.name.clone(),
        dataset_version: pack.dataset_version(),
        meta_physics,
        celestial,
        geology,
        climate,
        biosphere,
        civilization,
        narrative,
        feedback,
        provenance,
        catalog,
    })
}

/// Writes L4's answer into L1: the primary planet has life iff the biosphere says so.
///
/// This exists as its own function (rather than three lines inside [`generate`])
/// because it is the one rule that ties two layers together, and because it can be
/// tested directly while L2..L6 are still placeholders.
///
/// # Errors
///
/// [`GenError::Invariant`] when L1 produced no primary planet. L1 always produces at
/// least [`crate::layers::celestial::PLANET_COUNT_MIN`] planets, so this cannot fire
/// in practice; it is an error rather than a silent skip because a world with no
/// primary planet would break every later layer.
pub fn backfill_life_exists(
    celestial: &mut crate::layers::celestial::CelestialSystem,
    biosphere: &crate::layers::biosphere::Biosphere,
) -> Result<(), GenError> {
    let has_life = biosphere.has_life();
    let planet = celestial.primary_planet_mut().ok_or(GenError::Invariant {
        layer: Layer::Celestial,
        rule: "a generated system always has a primary planet",
    })?;
    planet.life_exists = has_life;
    Ok(())
}

/// Derives the six cross-layer couplings from finished layers.
///
/// The set and the thresholds are the old `deriveCrossLayerFeedback`
/// (`VirtualWorldEngine.ts:98-141`); edges come out in [`FeedbackKind::ALL`] order,
/// so the result is stable without sorting. `narrative_highlights` stays empty, as
/// it did in the old implementation.
///
/// [`FeedbackEdge::trigger`] carries the observed upstream quantity in that
/// quantity's own unit: a conductivity, a fraction, millimetres of rain, `1.0` for a
/// satisfied boolean condition, or a population count.
#[must_use]
pub fn derive_cross_layer_feedback(
    meta: &meta::MetaPhysics,
    geology: &geology::Geology,
    climate: &climate::Climate,
    biosphere: &biosphere::Biosphere,
    civilization: &civilization::Civilization,
) -> CrossLayerFeedback {
    let mut edges = Vec::with_capacity(FeedbackKind::ALL.len());

    // L0 → L4: magic essence conducts into biology.
    if meta.matter.has_magic_essence {
        edges.push(FeedbackEdge {
            kind: FeedbackKind::PhysicsToBiology,
            trigger: meta.matter.mana_conductivity,
        });
    }

    // L2 → L3: high volcanism warms and dries the climate.
    if geology.volcanism_index() > Fixed::from_milli(600) {
        edges.push(FeedbackEdge {
            kind: FeedbackKind::GeologyToClimate,
            trigger: geology.volcanism_index(),
        });
    }

    // L3 → L4: heavy rainforest rainfall drives biodiversity.
    if let Some(zone) = climate.is_tropical_rainforest() {
        edges.push(FeedbackEdge {
            kind: FeedbackKind::ClimateToBiology,
            trigger: zone.avg_precipitation_mm,
        });
    }

    // L4 → L5: a sapient species with fire or manipulators founds civilisation.
    if let Some(sapient) = biosphere.first_sapient()
        && (sapient.fire_use || sapient.manipulators)
    {
        edges.push(FeedbackEdge {
            kind: FeedbackKind::BiologyToCivilization,
            trigger: Fixed::ONE,
        });
    }

    // L5 → L3 and L5 → L2: industrialisation changes climate and geology.
    let industrial = civilization.population() > 1_000_000
        && civilization.has_technology(civilization::TechId::SteamPower);
    if industrial {
        let population = i64::try_from(civilization.population()).unwrap_or(i64::MAX);
        let trigger = Fixed::from_f64(population as f64).unwrap_or(Fixed::ZERO);
        edges.push(FeedbackEdge {
            kind: FeedbackKind::CivilizationToClimate,
            trigger,
        });
        edges.push(FeedbackEdge {
            kind: FeedbackKind::CivilizationToGeology,
            trigger,
        });
    }

    CrossLayerFeedback {
        edges,
        narrative_highlights: Vec::new(),
    }
}
