//! The content data pack, as typed Rust.
//!
//! Every struct here mirrors one JSON document under `assets/content/` and is
//! parsed with `deny_unknown_fields`: a typo in content is a hard error at load
//! time rather than a silently ignored key. Fields keep the JSON's own units
//! (`_bp` basis points, `_centi_c` hundredths of a degree Celsius); conversion to
//! the generator's fixed-point quantum happens in `world-gen`, not here, so this
//! crate stays a pure data layer with no arithmetic of its own.
//!
//! Nothing in this module decides a rule. If a threshold looks like a magic number,
//! it belongs in `assets/content/rules/*.json` and this file only carries it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `assets/content/manifest.json`: the single entry point of the pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Version of the pack as a whole; every document carries the same value.
    pub dataset_version: u32,
    /// Hash over the listed files, using [`Manifest::hash_scope`].
    pub content_hash: String,
    /// What `content_hash` covers (`"listed_files"`).
    pub hash_scope: String,
    /// Sum of [`ManifestFile::bytes`].
    pub total_bytes: u64,
    /// Path of the JSON Schema document, relative to the pack root.
    pub schema_path: String,
    /// Every data file in the pack, with the hash a loader must verify.
    pub files: Vec<ManifestFile>,
    /// How the documents are written, so a regeneration reproduces the bytes.
    pub format: ManifestFormat,
    /// What to do when a document fails to load.
    pub fallback: ManifestFallback,
}

/// `Manifest::format`: the on-disk conventions content is authored with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestFormat {
    /// Whether files may start with a byte-order mark (they may not).
    pub bom: bool,
    /// Text encoding (`"utf-8"`).
    pub encoding: String,
    /// Spaces per indent level.
    pub indent: u8,
    /// Key ordering (`"sorted"`).
    pub key_order: String,
    /// Line endings (`"lf"`).
    pub line_endings: String,
}

/// `Manifest::fallback`: what a missing or broken document means.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestFallback {
    /// Version of the built-in minimal dataset a fallback would use.
    pub builtin_minimal_dataset_version: u32,
    /// Name of the flag a world records when it was generated from a fallback.
    pub flag_key: String,
    /// Behaviour on a missing file (`"warn_and_fallback"` or `"reject"`).
    pub on_missing_file: String,
}

/// One entry of [`Manifest::files`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestFile {
    /// Path relative to the pack root, `/`-separated.
    pub path: String,
    /// Lowercase hex SHA-256 of the file's bytes.
    pub sha256: String,
    /// Byte length of the file.
    pub bytes: u64,
}

/// `assets/content/templates/world.json`: the archetype presets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldTemplates {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// The eleven archetypes, in file order.
    pub archetypes: Vec<ArchetypeTemplate>,
}

/// One archetype: what the generator should bias towards when it is chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchetypeTemplate {
    /// Stable machine id, equal to the generator's `Archetype::as_str()`.
    pub archetype: String,
    /// Display name in Chinese, as authored in content.
    pub name_zh: String,
    /// Resource abundance in basis points (`10000` = the default of `2.0`).
    pub resource_abundance_bp: i32,
    /// Climate bias handed to L3.
    pub climate_bias: ClimateBias,
    /// Meta-physics bias handed to L0.
    pub meta_physics: MetaPhysicsTemplate,
    /// Integer closed ranges the generator jitters the base values in
    /// `meta_physics` by, keyed by the snake_case field name.
    ///
    /// Absent means the archetype's `meta_physics` values are used verbatim: a
    /// world of this archetype has no per-world physical variance. That is a
    /// deliberate distinction from an empty map, so this is `Option`, not `default`.
    pub meta_physics_ranges: Option<BTreeMap<String, NumericRange>>,
    /// Recipe defaults handed to the recipe resolver.
    pub preset: PresetTemplate,
}

/// `ArchetypeTemplate::climate_bias`: the knobs L3 starts from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClimateBias {
    /// Aridity in basis points; `3000` = `0.30`.
    pub aridity_bp: i32,
    /// Baseline surface temperature in hundredths of a degree Celsius.
    pub base_temp_centi_c: i32,
    /// Target forest cover in basis points.
    pub forest_cover_bp: i32,
    /// How the hydrosphere is skewed.
    pub hydrosphere: Hydrosphere,
    /// Target ice cover in basis points.
    pub ice_cover_bp: i32,
    /// How strong the seasons are, in basis points.
    pub seasonality_bp: i32,
}

/// How a world's water is distributed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hydrosphere {
    /// Land and ocean roughly balanced.
    Balanced,
    /// Mostly land.
    LandDominated,
    /// Mostly ocean.
    OceanDominated,
}

/// `ArchetypeTemplate::meta_physics`: the knobs L0 starts from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetaPhysicsTemplate {
    /// How causality works in this world.
    pub determinism: DeterminismTemplate,
    /// Number of chemical elements.
    pub element_count: u16,
    /// Whether fate anchors exist.
    pub fate_anchors: bool,
    /// Surface gravity in basis points (`10000` = Earth).
    pub gravity_bp: i32,
    /// Light speed in basis points (`10000` = our universe).
    pub light_speed_bp: i32,
    /// Whether magic essence exists at all.
    pub magic_essence_exists: bool,
    /// Probability that a place carries magic essence, in basis points.
    pub magic_essence_probability_bp: i32,
    /// How strongly matter conducts mana, in basis points.
    pub mana_conductivity_bp: i32,
    /// How fast mana decays, in basis points.
    pub mana_decay_bp: i32,
    /// Deepest paradox the physics tolerates.
    pub max_paradox_depth: u8,
}

/// How causality works, as authored in content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeterminismTemplate {
    /// Every event follows from prior state.
    Statistical,
    /// Fate anchors can override the statistics.
    FateAnchored,
}

/// An inclusive numeric range, `min`/`max` in the field's own unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumericRange {
    /// Lower bound, inclusive.
    pub min: i64,
    /// Upper bound, inclusive.
    pub max: i64,
}

/// `ArchetypeTemplate::preset`: the fictional intent of an archetype.
///
/// # Why this is only two fields
///
/// Structural rules — `allow_sapient`, `sapient_species_count`,
/// `narrative_zoom`, `fate_anchors_count`, `requires_habitable_planet` — live in
/// `crates/world-gen/src/config.rs::Archetype::preset()`, where they are compiled
/// next to the enum and unit-tested with it. They used to be duplicated here as
/// well, with no check that the two tables agreed: `WorldRecipe::merge` silently
/// took the code table, so the content copies were dead data, and `custom` had
/// already drifted (`narrative_zoom: "regional"`, `sapient_species_count: 0`
/// against the code's `Global`/`1`).
///
/// What stays here is what code genuinely has no opinion on: whether this
/// archetype's fiction expects a civilisation, and how to read the sapient count
/// (an authored hint, not a rule). One fact, one home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetTemplate {
    /// Whether this archetype's fiction expects a civilisation.
    ///
    /// A hint for L5, not a guarantee: a world can expect one and fail to get one
    /// (no sapient ever qualifies). Never neutralises `allow_sapient`.
    pub civilization_expected: bool,
    /// Whether the code table's `sapient_species_count` is exact or ignored in
    /// favour of a uniform draw.
    ///
    /// [`CountMode::Fixed`] takes the recipe's count verbatim.
    /// [`CountMode::Random`] **ignores that count** and draws uniformly in
    /// `1..=sapience_rules.max_sapient_species` (see
    /// `world_gen::layers::biosphere`). Every shipped archetype is `Fixed`:
    /// letting `Random` win would mean an explicitly set
    /// `sapient_species_count` on the recipe is silently overridden, which breaks
    /// the merge rule that an explicitly set field always wins. `Random` is kept
    /// for a future author and is unit-tested directly rather than through the
    /// shipped data.
    pub sapient_species_count_mode: CountMode,
}

/// Narrative zoom, as authored in content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoomTemplate {
    /// One world, seen as a whole.
    Global,
    /// One region.
    Regional,
    /// One settlement or household.
    Local,
}

/// How a species count is interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CountMode {
    /// Exactly the authored number.
    Fixed,
    /// At most the authored number, drawn at random.
    Random,
}

/// `assets/content/templates/species.json`: the species archetypes L4 samples from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesCatalog {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// The templates, in file order.
    pub species_templates: Vec<SpeciesTemplate>,
}

/// One species archetype.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesTemplate {
    /// Stable machine id (`abyssal_hunter`).
    pub id: String,
    /// Display name in Chinese.
    pub name_zh: String,
    /// Sampling weight; a larger number means the template is drawn more often.
    pub weight: i32,
    /// Habitats the species can occupy.
    pub habitat_tags: Vec<HabitatCode>,
    /// Position in the food web.
    pub trophic_level: TrophicCode,
    /// What it eats.
    pub diet: DietCode,
    /// Compatible biochemistries.
    pub biochemistries: Vec<BiochemistryCode>,
    /// Compatible body plans.
    pub body_plans: Vec<BodyPlanCode>,
    /// Whether this template may be promoted to a sapient species.
    pub can_be_sapient: bool,
    /// Typical lifespan in years.
    pub life_span_years: u32,
    /// Offspring per year.
    pub offspring_per_year: u32,
    /// Adult body mass range in grams.
    pub size_grams: SizeRange,
}

/// An inclusive body-mass range in grams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeRange {
    /// Lightest adult, in grams.
    pub min: u64,
    /// Heaviest adult, in grams.
    pub max: u64,
}

/// Where a species lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HabitatCode {
    /// In water.
    Aquatic,
    /// In the air.
    Aerial,
    /// On land.
    Terrestrial,
    /// Underground.
    Subterranean,
}

/// A species' position in the food web.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrophicCode {
    /// Primary producer.
    Producer,
    /// Eats producers.
    PrimaryConsumer,
    /// Eats primary consumers.
    SecondaryConsumer,
    /// Breaks down dead matter.
    Decomposer,
    /// Top predator.
    Apex,
}

impl TrophicCode {
    /// The trophic level this role occupies in a food chain, as the simulation records it.
    ///
    /// `0` producers, `1` herbivores, `2` carnivores, `3` apex predators. A decomposer is recorded
    /// as `0`: it feeds on dead matter rather than on a living level, so putting it above the
    /// producers would claim a food chain that does not exist. The whole ladder is deliberately
    /// short — it is a level, not a species ranking, and readers treat it as an ordinal.
    #[must_use]
    pub const fn level(self) -> u8 {
        match self {
            Self::Producer | Self::Decomposer => 0,
            Self::PrimaryConsumer => 1,
            Self::SecondaryConsumer => 2,
            Self::Apex => 3,
        }
    }
}

/// What a species eats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DietCode {
    /// Plants only.
    Herbivore,
    /// Meat only.
    Carnivore,
    /// Both.
    Omnivore,
}

/// A prey category used by the diet/prey matrix columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreyCode {
    /// A producer.
    Producer,
    /// An herbivore.
    Herbivore,
    /// A carnivore.
    Carnivore,
    /// An omnivore.
    Omnivore,
    /// Dead matter.
    Detritus,
}

/// The base biochemistry a species runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BiochemistryCode {
    /// Carbon chemistry in water.
    CarbonWater,
    /// Silicon chemistry in ammonia.
    SiliconAmmonia,
    /// Arsenic/sulfur chemistry.
    ArsenicSulfur,
    /// Something stranger; content decides the details.
    Exotic,
}

/// A body plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyPlanCode {
    /// Left/right symmetry.
    Bilateral,
    /// Rotational symmetry.
    Radial,
    /// No fixed shape.
    Amorphous,
    /// No symmetry.
    Asymmetric,
    /// Many small bodies acting as one.
    Colonial,
}

/// `assets/content/rules/biosphere.json`: how L4 assembles a food web.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiosphereRules {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// Climate codes, in the column order used by the matrices below.
    pub climate_codes: Vec<ClimateCode>,
    /// Diet codes, in the row order used by [`Self::diet_prey_matrix`].
    pub diet_codes: Vec<DietCode>,
    /// `1` when the diet in that row may prey on the category in that column.
    pub diet_prey_matrix: Vec<Vec<i8>>,
    /// What the matrix rows describe (`"consumer_only"`: producers are never rows).
    pub diet_prey_matrix_scope: String,
    /// Habitat codes, in the row order used by [`Self::habitat_climate_compat`].
    pub habitat_codes: Vec<HabitatCode>,
    /// Per habitat (row) and climate (column): `0` incompatible, larger is better.
    pub habitat_climate_compat: Vec<Vec<i8>>,
    /// Per diet (row) and habitat (column): `1` when that diet is plausible there.
    pub habitat_feeding_compat: Vec<Vec<i8>>,
    /// Per trophic level and habitat: an adjustment to the drawn biomass, in basis points.
    pub habitat_trophic_delta_bp: BTreeMap<TrophicCode, BTreeMap<HabitatCode, i32>>,
    /// Prey categories, in the column order of [`Self::diet_prey_matrix`].
    pub prey_codes: Vec<PreyCode>,
    /// How a producer's biomass is adjusted from its habitat.
    pub producer_grounded_rule: ProducerGroundedRule,
    /// What may become sapient.
    pub sapience_rules: SapienceRules,
    /// Species count range per climate code, in [`Self::climate_codes`] order.
    pub species_count_by_climate: Vec<SpeciesCountRange>,
    /// Biomass share per trophic level, in basis points (sums to `10000`).
    pub trophic_biomass_share_bp: BTreeMap<TrophicCode, i32>,
    /// Trophic codes, in the order the generator should emit them.
    pub trophic_codes: Vec<TrophicCode>,
}

/// A half-open count range (`min` inclusive, `max` inclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesCountRange {
    /// Fewest species the climate supports.
    pub min: u32,
    /// Most species the climate supports.
    pub max: u32,
}

/// How a producer's biomass follows its habitat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProducerGroundedRule {
    /// Share of aerial production that flows to aquatic habitats, in basis points.
    pub aerial_to_aquatic_bp: i32,
    /// Share that flows to terrestrial habitats, in basis points.
    pub aerial_to_terrestrial_bp: i32,
    /// Flat bonus for aquatic habitats, in basis points.
    pub aquatic_flat_bonus_bp: i32,
    /// Ceiling for aerial production, in basis points (`0` = none).
    pub max_aerial_bp: i32,
    /// Adjustment for subterranean habitats, in basis points.
    pub subterranean_delta_bp: i32,
    /// Flat bonus for terrestrial habitats, in basis points.
    pub terrestrial_flat_bonus_bp: i32,
}

/// What may become sapient.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SapienceRules {
    /// Diets a sapient species may have.
    pub allowed_diets: Vec<DietCode>,
    /// Trophic levels a sapient species may occupy.
    pub allowed_trophic: Vec<TrophicCode>,
    /// Hard ceiling on sapient species per world.
    pub max_sapient_species: u16,
    /// Minimum adult body mass, in grams.
    pub min_body_mass_g: u64,
    /// Minimum intelligence, in basis points.
    pub min_intelligence_bp: i32,
}

/// A climate code, mirroring `assets/content`'s vocabulary.
///
/// The generator maps this onto its own `ClimateKind`; the two lists must stay in
/// the same order, which `world-gen`'s content parity test enforces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClimateCode {
    /// Hot and wet all year.
    TropicalRainforest,
    /// Hot with a strong wet season.
    TropicalMonsoon,
    /// Hot with a dry season.
    TropicalSavanna,
    /// Hot desert.
    DesertHot,
    /// Cold desert.
    DesertCold,
    /// Semi-arid grassland.
    Steppe,
    /// Dry summer, mild winter.
    Mediterranean,
    /// Warm and wet.
    HumidSubtropical,
    /// Mild, wet, narrow temperature range.
    Oceanic,
    /// Continental, humid.
    ContinentalHumid,
    /// Continental, dry.
    ContinentalDry,
    /// Cold and short summers.
    Subarctic,
    /// Cold treeless plain.
    Tundra,
    /// Permanent ice.
    IceCap,
    /// Altitude-driven.
    Highland,
}

impl ClimateCode {
    /// The snake_case spelling this code carries in the content documents.
    ///
    /// Hand-written rather than derived so that a rename in [serde] cannot silently
    /// change how a crop names its climates.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TropicalRainforest => "tropical_rainforest",
            Self::TropicalMonsoon => "tropical_monsoon",
            Self::TropicalSavanna => "tropical_savanna",
            Self::DesertHot => "desert_hot",
            Self::DesertCold => "desert_cold",
            Self::Steppe => "steppe",
            Self::Mediterranean => "mediterranean",
            Self::HumidSubtropical => "humid_subtropical",
            Self::Oceanic => "oceanic",
            Self::ContinentalHumid => "continental_humid",
            Self::ContinentalDry => "continental_dry",
            Self::Subarctic => "subarctic",
            Self::Tundra => "tundra",
            Self::IceCap => "ice_cap",
            Self::Highland => "highland",
        }
    }
}

/// `assets/content/rules/naming.json`: which patterns each channel may draw from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamingRules {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// Allowed pattern ids per archetype id.
    pub archetype_patterns: BTreeMap<String, Vec<String>>,
    /// Per naming channel: syllable bounds and allowed patterns.
    pub channels: BTreeMap<ChannelId, ChannelRule>,
    /// Bounds no name may leave, whatever the channel says.
    pub global_bounds: GlobalBounds,
    /// Path of the syllable document, relative to the pack root.
    pub syllable_source: String,
}

/// One naming channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelRule {
    /// Most syllables a name in this channel may have.
    pub max_syllables: u8,
    /// Fewest syllables a name in this channel may have.
    pub min_syllables: u8,
    /// Pattern ids this channel may use.
    pub pattern_ids: Vec<String>,
}

/// Bounds no name may leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlobalBounds {
    /// Longest name in characters.
    pub max_chars: u32,
    /// Most syllables.
    pub max_syllables: u8,
    /// Shortest name in characters.
    pub min_chars: u32,
    /// Fewest syllables.
    pub min_syllables: u8,
}

/// What a name is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelId {
    /// A faction's name.
    FactionName,
    /// A person's name.
    PersonalName,
    /// A place's name.
    PlaceName,
    /// A species' name.
    SpeciesName,
    /// A star's name.
    StarName,
}

impl ChannelId {
    /// Stable machine-readable id, matching the JSON key (`faction_name`, ...).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FactionName => "faction_name",
            Self::PersonalName => "personal_name",
            Self::PlaceName => "place_name",
            Self::SpeciesName => "species_name",
            Self::StarName => "star_name",
        }
    }
}

/// `assets/content/names/patterns.json`: the syllable patterns names are built from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamePatterns {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// The patterns, in file order.
    pub patterns: Vec<NamePattern>,
}

/// One naming pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamePattern {
    /// Stable machine id (`archaic_court`).
    pub id: String,
    /// How the result is capitalised.
    pub capitalization: Capitalization,
    /// Most syllables.
    pub max_syllables: u8,
    /// Fewest syllables.
    pub min_syllables: u8,
    /// Separator inserted between syllables; `"-"` means a hyphen.
    pub separator: String,
    /// Syllable shapes this pattern may use (`cv`, `cvc`, `vc`).
    pub syllable_shapes: Vec<String>,
    /// Stylistic register.
    pub tone: Tone,
    /// Channels this pattern serves.
    pub used_for: Vec<ChannelId>,
    /// Sampling weight.
    pub weight: i32,
}

/// How a generated name is capitalised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capitalization {
    /// Each word capitalised.
    TitleCase,
    /// All characters upper case.
    UpperCase,
}

/// A stylistic register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// Old and formal.
    Archaic,
    /// Foreign-sounding.
    Exotic,
    /// Contemporary.
    Modern,
}

/// `assets/content/names/syllables.json`: the syllable inventory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Syllables {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// Character set the syllables are written in (`ascii_lowercase`).
    pub charset: String,
    /// Word onsets.
    pub onsets: Vec<String>,
    /// Vowel nuclei.
    pub nuclei: Vec<String>,
    /// Word codas.
    pub codas: Vec<String>,
    /// How syllables may combine.
    pub phonotactics: Phonotactics,
}

/// How syllables may combine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phonotactics {
    /// Onset/coda pairs that may not meet.
    pub forbidden_onset_coda: Vec<[String; 2]>,
    /// Longest onset in characters.
    pub max_onset_length: u8,
    /// Marker that means "no coda" (`"-"`).
    pub open_syllable_marker: String,
    /// Allowed syllable shapes.
    pub syllable_shapes: Vec<String>,
}

// ---- 物质层定义（JOB-0095）：商品、配方、建筑与载具、家畜、作物、规则 ----

/// `assets/content/templates/goods.json`: every tradeable good a world may hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodsCatalog {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// The goods, in ascending `id` order.
    pub goods: Vec<GoodTemplate>,
}

/// One good definition. `id` is the number the simulator persists; `code` is the stable
/// name a user sees in a content pack and never a parsed key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodTemplate {
    /// Persisted identity, unique inside the pack.
    pub id: u16,
    /// Stable machine code (`grain`), unique inside the pack.
    pub code: String,
    /// Display name in Chinese.
    pub name_zh: String,
    /// `raw` / `food` / `material` / `good`, for grouping in the UI.
    pub category: String,
    /// Price of one gram at `target_stock`.
    pub base: i64,
    /// Stock at which the good is normally supplied, in grams.
    pub target_stock: i64,
    /// Hunger relieved by one gram, in basis points; `0` means inedible.
    pub nutrition_bp: i32,
    /// Days before it spoils; `0` means it keeps forever.
    pub perish_ticks: u32,
    /// Real mass of one stock unit, in kilograms; `0` means the good is counted
    /// in portions rather than by weight (food, tools by the piece).
    ///
    /// JOB-0098: this is what makes a building cost checkable. A hut needs 2.5 tonnes
    /// of timber, which is 50 lots at 50 kg per lot; a woodcutter brings in 350 kg a
    /// day, which is 7 lots. Both sides use the same ruler.
    #[serde(default)]
    pub mass_kg_per_unit: u32,
}

/// A good and a quantity of it.
///
/// 两份文档用同一对字段，但单位不同：配方里的 `grams` 是真的克（10 克谷磨 7 克口粮），
/// 作品里的 `grams` 是「料」——一个库存单位，折多少公斤看 `GoodTemplate::mass_kg_per_unit`
/// （JOB-0098 起）。名字沿用 `grams` 是为了不动既有 wire 格式，语义由使用方解释。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodAmount {
    /// The good, by `GoodTemplate::id`.
    pub good: u16,
    /// Grams.
    pub grams: i64,
}

/// `assets/content/templates/recipes.json`: the production chains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeCatalog {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// The recipes, in ascending `id` order.
    pub recipes: Vec<RecipeTemplate>,
}

/// One recipe: turn `inputs` into `output` once every `per_ticks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeTemplate {
    /// Persisted identity, unique inside the pack.
    pub id: u16,
    /// Stable machine code (`milling`).
    pub code: String,
    /// Display name in Chinese.
    pub name_zh: String,
    /// What goes in.
    pub inputs: Vec<GoodAmount>,
    /// What comes out; a recipe has exactly one output.
    pub output: GoodAmount,
    /// Labour units the run costs.
    pub labour: u32,
    /// Ticks one run takes.
    pub per_ticks: u32,
}

/// `assets/content/templates/works.json`: buildings and vehicles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorksCatalog {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// The works, in ascending `id` order.
    pub works: Vec<WorkTemplate>,
}

/// One building or vehicle a world can raise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkTemplate {
    /// Persisted identity, unique inside the pack.
    pub id: u16,
    /// Stable machine code (`granary`, `cart`).
    pub code: String,
    /// Display name in Chinese.
    pub name_zh: String,
    /// `building` or `vehicle`.
    pub kind: String,
    /// What raising it consumes.
    pub materials: Vec<GoodAmount>,
    /// Labour units to build.
    pub labour: u32,
    /// Ticks to build.
    pub build_ticks: u32,
    /// Storage a building adds, or cargo a vehicle carries, in grams; `0` means neither.
    pub capacity: u32,
}

/// `assets/content/templates/breeds.json`: the domestic animals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreedsCatalog {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// The breeds, in ascending `id` order.
    pub breeds: Vec<BreedTemplate>,
}

/// One domestic breed. `species` names the wild template it descends from when the pack
/// has one; a breed without it is a stock animal the biosphere does not otherwise model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreedTemplate {
    /// Persisted identity, unique inside the pack.
    pub id: u16,
    /// Stable machine code (`cattle`).
    pub code: String,
    /// Display name in Chinese.
    pub name_zh: String,
    /// The `SpeciesTemplate::id` it descends from, when the pack lists one.
    #[serde(default)]
    pub species: Option<String>,
    /// Feed one animal eats per day.
    pub feed: Vec<GoodAmount>,
    /// What one animal yields when slaughtered, in grams; empty means it is not slaughtered.
    pub yields: Vec<GoodAmount>,
    /// 一头一天能挤出来、剪下来、捡起来的东西，克；空表示这一天什么也不出。
    ///
    /// 与 yields 分开：yields 是宰了才有的一次性产出，这里是活着的每日产出（奶、毛、蛋）。
    /// 母畜与仔畜的差别这一层不建模，offspring_bp 只决定增头概率。
    #[serde(default)]
    pub daily_yields: Vec<GoodAmount>,
    /// Days to maturity.
    pub mature_ticks: u32,
    /// Days it lives.
    pub lifespan_ticks: u32,
    /// Offspring chance per day, in basis points.
    pub offspring_bp: i32,
}

/// `assets/content/templates/crops.json`: what a field can grow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CropsCatalog {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// The crops, in ascending `id` order.
    pub crops: Vec<CropTemplate>,
}

/// One crop: sown from `seed`, harvests `harvest` after `grow_ticks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CropTemplate {
    /// Persisted identity, unique inside the pack.
    pub id: u16,
    /// Stable machine code (`wheat`).
    pub code: String,
    /// Display name in Chinese.
    pub name_zh: String,
    /// Climate codes (from `rules/biosphere.json`) where it grows.
    pub climate_tags: Vec<String>,
    /// Ticks from sowing to harvest.
    pub grow_ticks: u32,
    /// What one harvest yields.
    pub harvest: GoodAmount,
    /// What sowing costs.
    pub seed: Vec<GoodAmount>,
    /// Water the crop needs, in basis points of the field water budget.
    pub water_bp: i32,
}

/// `assets/content/rules/material.json`: the numbers the material layer reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialRules {
    /// Version of the pack as a whole.
    pub dataset_version: u32,
    /// Area one location may be parcelled up into, in basis points of a full cell.
    pub parcel_area_cap_bp: u32,
    /// Rent as basis points of the parcel price per day.
    pub rent_bp: i32,
    /// Storage capacity one warehouse grade adds, in grams.
    pub store_capacity_g: i64,
    /// Share of stored goods lost per day to damp and rats, in basis points.
    pub store_loss_bp: i32,
    /// Ore one mine yields per day, in grams.
    pub mine_yield_g: i64,
    /// Ore a deposit holds before it is worked out, in grams.
    pub mine_reserve_g: i64,
    /// Labour units one harvest costs.
    pub harvest_labour: u32,
    /// Labour units one herd costs per day.
    pub herd_labour: u32,
    /// Season multipliers on field yield, in basis points; one entry per season.
    pub field_yield_bp_by_season: Vec<i32>,
    /// 世界规则覆盖（JOB-0114）。
    ///
    /// 这一段是可选的：旧内容包没有它，解析出来的每个字段都是 `None`，世界就用
    /// `world-sim` 里那份默认规则，也就是与「规则写死在代码里」时逐位相同的数值。
    #[serde(default)]
    pub rules: RulesSection,
}

/// `rules/material.json` 的 `"rules"` 段：内容包对世界规则的覆盖（JOB-0114）。
///
/// 每个字段都是 `Option`，`None` 表示「内容包没说」，由 `world-sim` 的
/// `WorldRules::default()` 补齐。用 `Option` 而不是直接给出默认数字，是为了让默认值只
/// 有一个来源：真要改默认行为，改的是内核的 `WorldRules`，而不是这份内容模板。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RulesSection {
    /// 一天有多少 tick（决定世界时钟的日长）。
    pub ticks_per_day: Option<u32>,
    /// 每 tick 自然增长的饥饿，单位基点。
    pub hunger_per_tick_bp: Option<i32>,
    /// 饥饿低于它才算「还吃得下」，单位基点。
    pub eat_threshold_bp: Option<i32>,
    /// 吃到这个饱腹值就停嘴，单位基点。
    pub satiation_bp: Option<i32>,
    /// 一次进食最多吃多少克。
    pub max_eat_grams: Option<i64>,
    /// 饥饿高于它就去觅食，单位基点。
    pub forage_hunger_bp: Option<i32>,
    /// 饥饿低于它就跑不动，单位基点。
    pub move_hunger_bp: Option<i32>,
    /// 新建市场的默认税率，单位基点。
    pub default_tax_bp: Option<i32>,
    /// 一年有多少天（寿命、年龄换算用）。
    pub days_per_year: Option<u32>,
    /// 一块乡野地占一个地点面积的份额，单位基点。
    pub countryside_parcel_bp: Option<u32>,
    /// 各采掘货种每天的产量，缺省项按默认产量表补。
    pub extraction_daily_yield: Option<ExtractionYieldsSection>,
    /// 一处采掘场最多几个工人。
    pub extraction_max_workers: Option<u32>,
    /// 沙漠地块的降雨供给，单位基点。
    pub desert_rain_bp: Option<i32>,
    /// 磨损超过它就要修缮，单位基点。
    pub repair_threshold_bp: Option<i32>,
    /// 修缮用料占整件作品的比例，单位基点。
    pub repair_share_bp: Option<i32>,
    /// 一个聚落至少几个人才会生育（JOB-0120）。
    pub breeding_residents: Option<u32>,
    /// 育龄下限，单位**年**；天数由 `days_per_year` 现算。
    pub fertile_from_years: Option<u32>,
    /// 育龄上限，单位**年**。
    pub fertile_to_years: Option<u32>,
    /// 职业权重与名额（JOB-0120），缺省项按默认表补。
    pub occupation: Option<OccupationRulesSection>,
    /// 分工资的底薪权重：手艺为零的人也拿这一份。
    pub wage_base_weight: Option<i64>,
    /// 一天涨多少手艺，单位基点。
    pub skill_gain_per_day_bp: Option<i32>,
    /// 每一跳的运输损耗，单位基点。
    pub trade_loss_per_hop_bp: Option<i32>,
    /// 每一跳的贸易抽成，单位基点。
    pub trade_levy_per_hop_bp: Option<i32>,
    /// 跨区路线最多多算几跳。
    pub trade_max_extra_hops: Option<u32>,
    /// 迁徙压力达到多少才走，单位基点。
    pub migration_pressure_bp: Option<i32>,
    /// 目的地要比原地富多少倍才值得走。
    pub migration_min_gain: Option<i64>,
    /// 同一处地方迁徙冷却多少天。
    pub migration_return_cooldown_days: Option<u64>,
    /// 一次迁徙最少走几个生灵。
    pub migration_min_beings: Option<u32>,
    /// 一次迁徙最多走几个生灵。
    pub migration_max_beings: Option<u32>,
    /// 官员起歪心的概率，单位基点。
    pub corruption_probability_bp: Option<i32>,
    /// 贪腐被查获的概率，单位基点。
    pub corruption_caught_bp: Option<i32>,
    /// 一笔贪腐的最小金额。
    pub corruption_min_amount: Option<i64>,
    /// 一笔贪腐的最大金额。
    pub corruption_max_amount: Option<i64>,
    /// 一 tick 最多记几笔贪腐。
    pub max_corruption_per_tick: Option<u32>,
    /// 饥饿高于它才赈济，单位基点。
    pub relief_hunger_bp: Option<i32>,
    /// 一次赈济能动用国库的份额，单位基点。
    pub relief_budget_bp: Option<i32>,
    /// 钱包低于它就不赈济。
    pub relief_purse_floor: Option<i64>,
    /// 一次赈济发多少。
    pub relief_grant: Option<i64>,
    /// 畜群承载量的分母：一面积份额除以它得几头。
    pub herd_capacity_divisor: Option<u32>,
    /// 新建畜群放几头。
    pub herd_start_head: Option<u32>,
    /// 建群要备多少克饲料。
    pub herd_found_feed_grams: Option<i64>,
    /// 建群时畜群的初始膘情，单位基点。
    pub herd_start_condition_bp: Option<i32>,
}

/// `rules/material.json` 的 `"rules.occupation"` 段：职业权重与名额（JOB-0120）。
///
/// 字段语义与 `world-sim` 的 `OccupationRules` 一一对应；`None` 表示内容包没说，
/// 由默认规则补齐。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct OccupationRulesSection {
    /// 农夫的基数权重（另加耕地数）。
    pub farmer_base: Option<u32>,
    /// 牧民的基数权重（另加牧场数）。
    pub herder_base: Option<u32>,
    /// 林夫的基数权重（另加林地数）。
    pub forester_base: Option<u32>,
    /// 矿工的基数权重（另加矿点数）。
    pub miner_base: Option<u32>,
    /// 工匠的基数权重（有工地才给）。
    pub builder_base: Option<u32>,
    /// 磨坊工的名额。
    pub miller: Option<HandsRuleSection>,
    /// 面包师的名额。
    pub baker: Option<HandsRuleSection>,
    /// 织工的名额。
    pub weaver: Option<HandsRuleSection>,
    /// 铁匠的名额。
    pub smith: Option<HandsRuleSection>,
    /// 木匠的名额。
    pub carpenter: Option<HandsRuleSection>,
}

/// 一门手艺的名额：一份活多少料、最多几个人。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HandsRuleSection {
    /// 一份活要的原料，单位克。
    pub lot_grams: Option<i64>,
    /// 名额上限。
    pub most: Option<u32>,
}

/// 采掘日产量表：内容包只写想改的那几种，其余沿用默认。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExtractionYieldsSection {
    /// 木材每天产量，单位克。
    pub timber: Option<i64>,
    /// 石料每天产量，单位克。
    pub stone: Option<i64>,
    /// 矿石每天产量，单位克。
    pub ore: Option<i64>,
    /// 黏土每天产量，单位克。
    pub clay: Option<i64>,
    /// 茅草每天产量，单位克。
    pub thatch: Option<i64>,
    /// 鱼每天产量，单位克。
    pub fish: Option<i64>,
}

// ---- 命名规则预设（JOB-0121）：一份可选的规则套装 ----

/// `assets/content/templates/rulesets.json`：这个内容包提供的命名规则预设（JOB-0121）。
///
/// 整份文档是**可选**的：内容包不写它，就等于「没有预设」，世界仍可按 `rules/material.json`
/// 的 `rules` 段或默认值生成。写了却为空数组同样合法——两种情况都表示「作者没给预设」，
/// 区别只是作者明确说过一次。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesetCatalog {
    /// 整个内容包的版本号，必须等于 `manifest.json` 的 `dataset_version`。
    pub dataset_version: u32,
    /// 预设列表，按作者书写顺序；空数组合法。
    pub rulesets: Vec<RulesetTemplate>,
}

impl RulesetCatalog {
    /// 一份没有任何预设的目录。
    ///
    /// 内容包没写这份文档时用它占位，于是「没写」与「写了空数组」在上层是同一件事。
    #[must_use]
    pub fn empty(dataset_version: u32) -> Self {
        Self {
            dataset_version,
            rulesets: Vec::new(),
        }
    }
}

/// 一套命名规则预设：世界里选它，就按它生成 `WorldRules`（JOB-0121）。
///
/// `id` 是写进世界状态与命令行里的稳定标识（小写字母、数字与连字符，最长 32 字节），
/// `name_zh` 是给人看的中文名。`rules` 与 `rules/material.json` 的 `rules` 段同形，
/// 所以两者的校验与换算只有一份实现。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesetTemplate {
    /// 稳定标识，包内唯一。
    pub id: String,
    /// 中文显示名，不能为空。
    pub name_zh: String,
    /// 这套预设覆盖的规则；没写的字段沿用默认值。
    #[serde(default)]
    pub rules: RulesSection,
}
