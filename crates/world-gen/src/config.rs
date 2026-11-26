//! The world recipe: what the caller asks for, and how a preset fills the gaps.
//!
//! # Two shapes, one meaning
//!
//! [`WorldRecipe`] is the *input* shape: a required [`WorldSeed`], an
//! [`Archetype`], and a pile of `Option` fields where `Some` means "the caller
//! decided this" and `None` means "let the archetype preset decide".
//!
//! [`ResolvedRecipe`] is the *resolved* shape: every field concrete, produced by
//! [`WorldRecipe::merge`]. The layers only ever see the resolved shape, so a layer
//! never has to ask "was this overridden?".
//!
//! # Precedence: preset first, explicit field second
//!
//! Merging is the old `applyArchetypePresets` (`VirtualWorldEngine.ts:87-92`):
//! `{ ...preset, ...recipe }` — an explicitly set field always wins over the
//! archetype's value, field by field. There is no "partial archetype" concept and
//! no ordering dependency between fields.
//!
//! # Validation
//!
//! [`WorldRecipe::validate`] checks the input and [`WorldRecipe::merge`] calls it
//! first, so an invalid recipe can never reach a layer. Bounds come from the old
//! recipe spec (`worldRecipe.ts`): `resource_abundance 0..=5`,
//! `tech_level 0..=10`, `tectonic_activity 0..=1`,
//! `sapient_species_count 0..=8`, `fate_anchors_count 0..=12`.

use core::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::ConfigError;

/// A world seed. **Zero is not a valid seed.**
///
/// Zero is reserved: the RNG contract uses it nowhere as a real world, and a
/// missing/uninitialised seed fields would silently default to it. Construction
/// therefore refuses `0` ([`ConfigError::ZeroSeed`]), including on deserialisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorldSeed(u64);

impl WorldSeed {
    /// The smallest accepted seed.
    pub const MIN: u64 = 1;

    /// The largest accepted seed.
    pub const MAX: u64 = u64::MAX;

    /// The seed `1`, usable as a deterministic fallback in `const` context.
    pub const ONE: Self = Self(1);

    /// Validates and wraps a raw seed.
    ///
    /// # Errors
    ///
    /// [`ConfigError::ZeroSeed`] when `raw == 0`.
    pub const fn new(raw: u64) -> Result<Self, ConfigError> {
        if raw == 0 {
            Err(ConfigError::ZeroSeed)
        } else {
            Ok(Self(raw))
        }
    }

    /// The raw seed.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for WorldSeed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl Serialize for WorldSeed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(self.0)
    }
}

impl<'de> Deserialize<'de> for WorldSeed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u64::deserialize(deserializer)?;
        Self::new(raw).map_err(serde::de::Error::custom)
    }
}

/// The world archetype, i.e. which preset the recipe starts from.
///
/// The eleven variants are the old `ARCHETYPE_PRESETS` (`VirtualWorldEngine.ts:21-85`)
/// plus `custom`. The serde names are the old string ids and are part of the
/// on-disk contract: renaming one is a snapshot-breaking change.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Archetype {
    /// Earth-like: one sapient species, no magic, global narrative zoom.
    #[serde(rename = "realistic_earth")]
    #[default]
    RealisticEarth,
    /// High magic: two sapient species, five fate anchors, regional zoom.
    #[serde(rename = "high_fantasy")]
    HighFantasy,
    /// Low magic: one sapient species, three fate anchors, regional zoom.
    #[serde(rename = "low_fantasy")]
    LowFantasy,
    /// Science fiction: one sapient species, no fate anchors, global zoom.
    ScienceFiction,
    /// Dying earth: one sapient species, four fate anchors, local zoom.
    DyingEarth,
    /// Ocean world: one sapient species, regional zoom.
    OceanWorld,
    /// Desert world: one sapient species, regional zoom.
    DesertWorld,
    /// Ice world: one sapient species, local zoom.
    IceWorld,
    /// Jungle world: one sapient species, regional zoom.
    JungleWorld,
    /// Binary star system: one sapient species, global zoom.
    BinaryStar,
    /// No preset opinions at all: every field keeps the neutral default.
    Custom,
}

impl Archetype {
    /// Every archetype, in the old preset order.
    pub const ALL: [Self; 11] = [
        Self::RealisticEarth,
        Self::HighFantasy,
        Self::LowFantasy,
        Self::ScienceFiction,
        Self::DyingEarth,
        Self::OceanWorld,
        Self::DesertWorld,
        Self::IceWorld,
        Self::JungleWorld,
        Self::BinaryStar,
        Self::Custom,
    ];

    /// Stable machine-readable id (`realistic_earth`, ...).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RealisticEarth => "realistic_earth",
            Self::HighFantasy => "high_fantasy",
            Self::LowFantasy => "low_fantasy",
            Self::ScienceFiction => "science_fiction",
            Self::DyingEarth => "dying_earth",
            Self::OceanWorld => "ocean_world",
            Self::DesertWorld => "desert_world",
            Self::IceWorld => "ice_world",
            Self::JungleWorld => "jungle_world",
            Self::BinaryStar => "binary_star",
            Self::Custom => "custom",
        }
    }

    /// The preset's default world name, in the old Chinese wording.
    #[must_use]
    pub const fn default_name(self) -> &'static str {
        match self {
            Self::RealisticEarth => "类地世界",
            Self::HighFantasy => "高魔世界",
            Self::LowFantasy => "低魔世界",
            Self::ScienceFiction => "科幻世界",
            Self::DyingEarth => "垂死世界",
            Self::OceanWorld => "海洋世界",
            Self::DesertWorld => "沙漠世界",
            Self::IceWorld => "冰封世界",
            Self::JungleWorld => "丛林世界",
            Self::BinaryStar => "双星世界",
            Self::Custom => "自定义世界",
        }
    }

    /// The preset for this archetype.
    #[must_use]
    pub const fn preset(self) -> ArchetypePreset {
        match self {
            Self::RealisticEarth => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Global,
                fate_anchors_count: 0,
                requires_habitable_planet: true,
            },
            Self::HighFantasy => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 2,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 5,
                requires_habitable_planet: true,
            },
            Self::LowFantasy => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 3,
                requires_habitable_planet: true,
            },
            Self::ScienceFiction => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Global,
                fate_anchors_count: 0,
                requires_habitable_planet: true,
            },
            Self::DyingEarth => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Local,
                fate_anchors_count: 4,
                requires_habitable_planet: true,
            },
            Self::OceanWorld => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 0,
                requires_habitable_planet: true,
            },
            Self::DesertWorld => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 0,
                requires_habitable_planet: false,
            },
            Self::IceWorld => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Local,
                fate_anchors_count: 0,
                requires_habitable_planet: false,
            },
            Self::JungleWorld => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 0,
                requires_habitable_planet: true,
            },
            Self::BinaryStar => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Global,
                fate_anchors_count: 0,
                requires_habitable_planet: false,
            },
            Self::Custom => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Global,
                fate_anchors_count: 0,
                requires_habitable_planet: false,
            },
        }
    }
}

impl fmt::Display for Archetype {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The values an archetype contributes before explicit recipe fields override
/// them.
///
/// Every field here is *also* a [`WorldRecipe`] field, so "preset then override"
/// is field-for-field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchetypePreset {
    /// Which archetype this preset belongs to.
    pub archetype: Archetype,
    /// Default world name (Chinese, as in the old presets).
    pub name: &'static str,
    /// Whether a sapient species may exist at all.
    pub allow_sapient: bool,
    /// How many sapient species to aim for (`0..=8`).
    pub sapient_species_count: u16,
    /// Narrative zoom level.
    pub narrative_zoom: ZoomLevel,
    /// How many fate anchors the narrative layer should place (`0..=12`).
    pub fate_anchors_count: u16,
    /// Whether L1 must provide a habitable primary planet.
    ///
    /// True for the six archetypes the old `needsHabitable` list covered; when no
    /// planet happens to be habitable, L1 forces the primary planet habitable
    /// rather than failing. Not caller-overridable: it is a property of the
    /// archetype, not a knob.
    pub requires_habitable_planet: bool,
}

/// Narrative zoom level (`local | regional | global | cosmic`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ZoomLevel {
    /// One settlement and its surroundings.
    Local,
    /// A region and its factions.
    Regional,
    /// The whole planet.
    #[default]
    Global,
    /// Interplanetary scale.
    Cosmic,
    /// Single being.
    Personal,
}

impl ZoomLevel {
    /// Stable machine-readable id.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Regional => "regional",
            Self::Global => "global",
            Self::Cosmic => "cosmic",
            Self::Personal => "personal",
        }
    }
}

impl fmt::Display for ZoomLevel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Base biochemistry of life in this world.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Biochemistry {
    /// Carbon-based, liquid water solvent (Earth).
    #[default]
    CarbonWater,
    /// Silicon-based, liquid ammonia solvent.
    SiliconAmmonia,
    /// Arsenic-sulfur metabolism.
    ArsenicSulfur,
    /// Something the model has no name for.
    Exotic,
}

impl Biochemistry {
    /// Stable machine-readable id.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CarbonWater => "carbon_water",
            Self::SiliconAmmonia => "silicon_ammonia",
            Self::ArsenicSulfur => "arsenic_sulfur",
            Self::Exotic => "exotic",
        }
    }
}

impl fmt::Display for Biochemistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Direction of time in the simulated universe.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum TimeDirection {
    /// One-way (the usual case).
    #[default]
    Linear,
    /// Time loops; the same events recur.
    Cyclic,
    /// Time forks; paradoxes are possible.
    Branching,
}

impl TimeDirection {
    /// Stable machine-readable id.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Cyclic => "cyclic",
            Self::Branching => "branching",
        }
    }
}

/// How strictly causality binds.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Determinism {
    /// Every event is determined; no randomness is observable.
    Strict,
    /// Individually random, statistically predictable.
    #[default]
    Statistical,
    /// Random except at fate anchors, which are fixed points.
    FateAnchored,
}

impl Determinism {
    /// Stable machine-readable id.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Statistical => "statistical",
            Self::FateAnchored => "fate_anchored",
        }
    }
}

impl fmt::Display for Determinism {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Caller overrides for L0 meta-physics.
///
/// Every field is `Option`: `Some` replaces the archetype's derived value
/// wholesale, `None` keeps it. The field set is the old
/// `MetaPhysicsConfig` overlay (`MetaPhysicsLayer.ts:67-99`), minus nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetaPhysicsOverrides {
    /// Spatial dimensions, one of `3`, `4`, `5`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<u8>,
    /// Direction of time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_direction: Option<TimeDirection>,
    /// Speed of light in world units (`1.0` = Earth).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_speed: Option<f64>,
    /// Surface gravity in g (`1.0` = Earth).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gravity_strength: Option<f64>,
    /// Number of stable elements (`1..=200`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_count: Option<u16>,
    /// Fraction of elements with a stable isotope (`0..=1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable_isotope_ratio: Option<f64>,
    /// Dark-matter density multiplier (`0..=1`). Scales stellar luminosity in L1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark_matter_density: Option<f64>,
    /// Whether a magic essence exists at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_magic_essence: Option<bool>,
    /// How well the magic essence conducts (`0..=1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mana_conductivity: Option<f64>,
    /// How fast the magic essence decays per tick (`0..=1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mana_decay_rate: Option<f64>,
    /// How strictly causality binds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub determinism: Option<Determinism>,
    /// Seed for observable randomness. Defaults to the world seed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub randomness_seed: Option<u64>,
    /// Whether fate anchors exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fate_anchors: Option<bool>,
    /// Deepest causally tolerated paradox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_paradox_depth: Option<u8>,
    /// Planck constant in world units (`1.0` = Earth).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planck_constant: Option<f64>,
    /// Fine-structure constant in world units (`1.0` = Earth).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fine_structure: Option<f64>,
    /// Strong-force coupling in world units (`1.0` = Earth).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strong_force: Option<f64>,
}

impl MetaPhysicsOverrides {
    /// Whether every override is `None`, i.e. the archetype decides everything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The caller's world request.
///
/// # Required vs optional
///
/// [`Self::seed`] is required (and validated at construction); everything else is
/// an override that falls back to the archetype preset through [`Self::merge`].
/// `archetype` defaults to [`Archetype::RealisticEarth`].
///
/// # Encoding
///
/// Field names are part of the on-disk contract; unknown fields are rejected so a
/// typo cannot silently produce a different world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldRecipe {
    /// The world seed. Required: a recipe without a seed is not a world.
    pub seed: WorldSeed,
    /// Starting archetype preset.
    #[serde(default)]
    pub archetype: Archetype,
    /// World name override. Defaults to the archetype's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Civilisation name override (`None` lets L5 name it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub civilization_name: Option<String>,
    /// Resource abundance, `0..=5`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_abundance: Option<f64>,
    /// Starting technology level, `0..=10`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tech_level: Option<f64>,
    /// Tectonic activity, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tectonic_activity: Option<f64>,
    /// Whether sapient life may exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_sapient: Option<bool>,
    /// Target number of sapient species, `0..=8`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sapient_species_count: Option<u16>,
    /// Biosphere species capacity, `1..=1024`; must be at least
    /// `sapient_species_count`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub species_cap: Option<u16>,
    /// Number of narrative fate anchors, `0..=12`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fate_anchors_count: Option<u16>,
    /// Narrative zoom level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrative_zoom: Option<ZoomLevel>,
    /// Base biochemistry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biochemistry: Option<Biochemistry>,
    /// L0 overrides, applied field by field on top of the archetype's values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_physics: Option<MetaPhysicsOverrides>,
}

impl WorldRecipe {
    /// A recipe with only a seed: archetype preset decides everything else.
    #[must_use]
    pub fn new(seed: WorldSeed) -> Self {
        Self {
            seed,
            archetype: Archetype::default(),
            name: None,
            civilization_name: None,
            resource_abundance: None,
            tech_level: None,
            tectonic_activity: None,
            allow_sapient: None,
            sapient_species_count: None,
            species_cap: None,
            fate_anchors_count: None,
            narrative_zoom: None,
            biochemistry: None,
            meta_physics: None,
        }
    }

    /// The seed, for logging and error context.
    #[must_use]
    pub const fn seed(&self) -> WorldSeed {
        self.seed
    }

    /// Validates every set field.
    ///
    /// # Errors
    ///
    /// - [`ConfigError::OutOfRange`] for a numeric knob outside its documented
    ///   range, including `NaN` (a range check rejects it because `NaN` is inside
    ///   no range).
    /// - [`ConfigError::EmptyField`] / [`ConfigError::TooLong`] /
    ///   [`ConfigError::ControlCharacter`] for `name` and `civilization_name`.
    /// - [`ConfigError::SpeciesCapTooSmall`] when `species_cap` cannot hold the
    ///   requested sapient species.
    pub fn validate(&self) -> Result<(), ConfigError> {
        validate_name("name", self.name.as_deref())?;
        validate_name("civilization_name", self.civilization_name.as_deref())?;
        check_range(
            "resource_abundance",
            self.resource_abundance,
            RESOURCE_ABUNDANCE_RANGE,
        )?;
        check_range("tech_level", self.tech_level, TECH_LEVEL_RANGE)?;
        check_range(
            "tectonic_activity",
            self.tectonic_activity,
            TECTONIC_ACTIVITY_RANGE,
        )?;
        check_u16_range(
            "sapient_species_count",
            self.sapient_species_count,
            SAPIENT_SPECIES_COUNT_RANGE,
        )?;
        check_u16_range("species_cap", self.species_cap, SPECIES_CAP_RANGE)?;
        check_u16_range(
            "fate_anchors_count",
            self.fate_anchors_count,
            FATE_ANCHORS_COUNT_RANGE,
        )?;
        if let Some(overrides) = &self.meta_physics {
            validate_meta_physics(overrides)?;
        }

        // Cross-field: the biosphere cannot hold more sapient species than the
        // total species capacity. Checked against the *merged* value so an
        // archetype preset cannot smuggle in a contradiction.
        let resolved = self.merge_presets()?;
        if u32::from(resolved.species_cap) < u32::from(resolved.sapient_species_count) {
            return Err(ConfigError::SpeciesCapTooSmall {
                species_cap: resolved.species_cap,
                sapient_species_count: resolved.sapient_species_count,
            });
        }
        Ok(())
    }

    /// Resolves the recipe against its archetype preset.
    ///
    /// This is the old `applyArchetypePresets` (`VirtualWorldEngine.ts:87-92`):
    /// start from the preset, then let every explicitly set field win.
    ///
    /// # Errors
    ///
    /// Whatever [`Self::validate`] returns; a partially valid recipe is never
    /// resolved.
    pub fn merge(&self) -> Result<ResolvedRecipe, ConfigError> {
        self.validate()?;
        self.merge_presets()
    }

    /// Merges without validating. Callers must have validated first; the public
    /// entry point is [`Self::merge`].
    fn merge_presets(&self) -> Result<ResolvedRecipe, ConfigError> {
        let preset = self.archetype.preset();
        let default_name = preset.name.to_owned();

        let overrides = self.meta_physics.clone().unwrap_or_default();
        Ok(ResolvedRecipe {
            archetype: self.archetype,
            seed: self.seed,
            name: self.name.clone().unwrap_or(default_name),
            civilization_name: self.civilization_name.clone(),
            resource_abundance: self
                .resource_abundance
                .unwrap_or(DEFAULT_RESOURCE_ABUNDANCE),
            tech_level: self.tech_level.unwrap_or(DEFAULT_TECH_LEVEL),
            tectonic_activity: self.tectonic_activity.unwrap_or(DEFAULT_TECTONIC_ACTIVITY),
            allow_sapient: self.allow_sapient.unwrap_or(preset.allow_sapient),
            sapient_species_count: self
                .sapient_species_count
                .unwrap_or(preset.sapient_species_count),
            species_cap: self.species_cap.unwrap_or(DEFAULT_SPECIES_CAP),
            fate_anchors_count: self.fate_anchors_count.unwrap_or(preset.fate_anchors_count),
            narrative_zoom: self.narrative_zoom.unwrap_or(preset.narrative_zoom),
            biochemistry: self.biochemistry.unwrap_or_default(),
            requires_habitable_planet: preset.requires_habitable_planet,
            meta_physics: overrides,
            layer_seeds: crate::seeds::LayerSeeds::from_root(self.seed),
        })
    }
}

/// The fully resolved recipe handed to the layers.
///
/// Produced only by [`WorldRecipe::merge`]; every field is concrete, so a layer
/// never needs to know what was overridden.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedRecipe {
    /// The archetype this world was resolved from (kept for layer branching).
    pub archetype: Archetype,
    /// The validated world seed.
    pub seed: WorldSeed,
    /// The final world name.
    pub name: String,
    /// Optional civilisation name; L5 names the civilisation when absent.
    pub civilization_name: Option<String>,
    /// Resource abundance, `0..=5`.
    pub resource_abundance: f64,
    /// Starting technology level, `0..=10`.
    pub tech_level: f64,
    /// Tectonic activity, `0..=1`.
    pub tectonic_activity: f64,
    /// Whether sapient life may exist.
    pub allow_sapient: bool,
    /// Target number of sapient species.
    pub sapient_species_count: u16,
    /// Biosphere species capacity.
    pub species_cap: u16,
    /// Number of narrative fate anchors.
    pub fate_anchors_count: u16,
    /// Narrative zoom level.
    pub narrative_zoom: ZoomLevel,
    /// Base biochemistry.
    pub biochemistry: Biochemistry,
    /// Whether L1 must force a habitable primary planet.
    pub requires_habitable_planet: bool,
    /// L0 overrides still to be applied on top of the archetype's derived values.
    pub meta_physics: MetaPhysicsOverrides,
    /// 本次生成实际使用的整条种子链（根 → S0 → … → S7）。
    ///
    /// 由 [`WorldRecipe::merge`] 从 [`Self::seed`] 一次算出；各层只读自己那一格，
    /// 因此「改任一层 seed，下游必变」在生成期就成立，而不是事后记录。
    pub layer_seeds: crate::seeds::LayerSeeds,
}

impl ResolvedRecipe {
    /// 校验过的世界种子（派生链的根）。
    #[must_use]
    pub const fn seed(&self) -> WorldSeed {
        self.seed
    }

    /// 本次生成实际使用的层种子链。
    #[must_use]
    pub const fn layer_seeds(&self) -> crate::seeds::LayerSeeds {
        self.layer_seeds
    }
}

/// Default resource abundance when neither recipe nor preset sets one.
///
/// The old recipe spec gave only the `0..=5` range, not a default, so this value is
/// this crate's decision (`2.0` = "average"); see the JOB-0003 report.
pub const DEFAULT_RESOURCE_ABUNDANCE: f64 = 2.0;

/// Default technology level, mid-range on `0..=10`.
pub const DEFAULT_TECH_LEVEL: f64 = 5.0;

/// Default tectonic activity, mid-range on `0..=1`.
pub const DEFAULT_TECTONIC_ACTIVITY: f64 = 0.5;

/// Default biosphere species capacity.
///
/// Chosen to exceed the shipped per-zone maxima: `species_count_by_climate` sums to
/// 52 across the fifteen climate zones, so 64 leaves headroom and the global cap
/// behaves as a safety bound rather than the binding constraint. The earlier value
/// of 8 capped an entire planet at eight species, which truncated almost every zone
/// to nothing and made `species_count_by_climate` decorative. It stays far below
/// [`SPECIES_CAP_RANGE`]'s ceiling, so a recipe can still ask for a richer or a
/// deliberately poorer biosphere.
pub const DEFAULT_SPECIES_CAP: u16 = 64;

/// Inclusive range accepted for [`WorldRecipe::resource_abundance`].
pub const RESOURCE_ABUNDANCE_RANGE: (f64, f64) = (0.0, 5.0);

/// Inclusive range accepted for [`WorldRecipe::tech_level`].
pub const TECH_LEVEL_RANGE: (f64, f64) = (0.0, 10.0);

/// Inclusive range accepted for [`WorldRecipe::tectonic_activity`].
pub const TECTONIC_ACTIVITY_RANGE: (f64, f64) = (0.0, 1.0);

/// Inclusive range accepted for [`WorldRecipe::sapient_species_count`].
pub const SAPIENT_SPECIES_COUNT_RANGE: (u16, u16) = (0, 8);

/// Inclusive range accepted for [`WorldRecipe::species_cap`].
pub const SPECIES_CAP_RANGE: (u16, u16) = (1, 1024);

/// Inclusive range accepted for [`WorldRecipe::fate_anchors_count`].
pub const FATE_ANCHORS_COUNT_RANGE: (u16, u16) = (0, 12);

/// Maximum accepted byte length of [`WorldRecipe::name`] and
/// [`WorldRecipe::civilization_name`].
pub const MAX_NAME_BYTES: usize = 64;

/// Inclusive range accepted for [`MetaPhysicsOverrides::light_speed`].
pub const LIGHT_SPEED_RANGE: (f64, f64) = (0.01, 100.0);

/// Inclusive range accepted for [`MetaPhysicsOverrides::gravity_strength`].
pub const GRAVITY_STRENGTH_RANGE: (f64, f64) = (0.0, 10.0);

/// Inclusive range accepted for [`MetaPhysicsOverrides::element_count`].
pub const ELEMENT_COUNT_RANGE: (u16, u16) = (1, 200);

/// Inclusive range accepted for the `0..=1` ratios in
/// [`MetaPhysicsOverrides`].
pub const UNIT_RATIO_RANGE: (f64, f64) = (0.0, 1.0);

/// Inclusive range accepted for the `~1.0` physical constants in
/// [`MetaPhysicsOverrides`].
pub const PHYSICAL_CONSTANT_RANGE: (f64, f64) = (0.001, 100.0);

/// Inclusive range accepted for [`MetaPhysicsOverrides::dimensions`], checked by
/// membership in `{3, 4, 5}`.
pub const DIMENSIONS_RANGE: (f64, f64) = (3.0, 5.0);

fn check_range(
    field: &'static str,
    value: Option<f64>,
    range: (f64, f64),
) -> Result<(), ConfigError> {
    if let Some(value) = value {
        // `NaN` is not comparable, so it would fall through an inclusive-range test
        // and reach the quantiser later; reject it here, where the field is known.
        if !value.is_finite() {
            return Err(ConfigError::NotQuantisable { field });
        }
        if !(range.0..=range.1).contains(&value) {
            return Err(ConfigError::OutOfRange {
                field,
                value,
                min: range.0,
                max: range.1,
            });
        }
    }
    Ok(())
}

fn check_u16_range(
    field: &'static str,
    value: Option<u16>,
    range: (u16, u16),
) -> Result<(), ConfigError> {
    if let Some(value) = value
        && !(range.0..=range.1).contains(&value)
    {
        return Err(ConfigError::OutOfRange {
            field,
            value: f64::from(value),
            min: f64::from(range.0),
            max: f64::from(range.1),
        });
    }
    Ok(())
}

fn validate_name(field: &'static str, value: Option<&str>) -> Result<(), ConfigError> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.trim().is_empty() {
        // An all-whitespace name is a name the UI cannot show; treat it as unset.
        return Err(ConfigError::EmptyField { field });
    }
    if value.len() > MAX_NAME_BYTES {
        return Err(ConfigError::TooLong {
            field,
            len: value.len(),
            max: MAX_NAME_BYTES,
        });
    }
    if value.chars().any(char::is_control) {
        return Err(ConfigError::ControlCharacter { field });
    }
    Ok(())
}

fn validate_meta_physics(overrides: &MetaPhysicsOverrides) -> Result<(), ConfigError> {
    if let Some(dimensions) = overrides.dimensions
        && !matches!(dimensions, 3..=5)
    {
        return Err(ConfigError::OutOfRange {
            field: "meta_physics.dimensions",
            value: f64::from(dimensions),
            min: DIMENSIONS_RANGE.0,
            max: DIMENSIONS_RANGE.1,
        });
    }
    check_range(
        "meta_physics.light_speed",
        overrides.light_speed,
        LIGHT_SPEED_RANGE,
    )?;
    check_range(
        "meta_physics.gravity_strength",
        overrides.gravity_strength,
        GRAVITY_STRENGTH_RANGE,
    )?;
    check_range(
        "meta_physics.stable_isotope_ratio",
        overrides.stable_isotope_ratio,
        UNIT_RATIO_RANGE,
    )?;
    check_range(
        "meta_physics.dark_matter_density",
        overrides.dark_matter_density,
        UNIT_RATIO_RANGE,
    )?;
    check_range(
        "meta_physics.mana_conductivity",
        overrides.mana_conductivity,
        UNIT_RATIO_RANGE,
    )?;
    check_range(
        "meta_physics.mana_decay_rate",
        overrides.mana_decay_rate,
        UNIT_RATIO_RANGE,
    )?;
    check_range(
        "meta_physics.planck_constant",
        overrides.planck_constant,
        PHYSICAL_CONSTANT_RANGE,
    )?;
    check_range(
        "meta_physics.fine_structure",
        overrides.fine_structure,
        PHYSICAL_CONSTANT_RANGE,
    )?;
    check_range(
        "meta_physics.strong_force",
        overrides.strong_force,
        PHYSICAL_CONSTANT_RANGE,
    )?;
    check_u16_range(
        "meta_physics.element_count",
        overrides.element_count,
        ELEMENT_COUNT_RANGE,
    )?;
    Ok(())
}
