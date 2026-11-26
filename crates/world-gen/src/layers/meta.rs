//! L0 — meta-physics: the ground rules the rest of the world is simulated under.
//!
//! # Provenance
//!
//! Ported from `packages/fate-core/src/world/virtual/MetaPhysicsLayer.ts`
//! (`D:\NPC`, read-only): `DEFAULT_META_PHYSICS` / `FANTASY_META_PHYSICS`, the
//! per-archetype adjustments in `getArchetypeMetaPhysics`, and the field-by-field
//! overlay in `buildMetaPhysics`. The TypeScript structure (a `Record<string, ...>`
//! overlay merged with spread) is *not* copied: the overlay here is the typed
//! [`MetaPhysicsOverrides`] and the merge is explicit per field.
//!
//! # Deliberate deviation
//!
//! The old code reset `randomnessSeed` to the constant `42` for the fantasy
//! archetypes. Here [`Causality::randomness_seed`] is always the world seed unless
//! the recipe overrides it: the same constant across worlds would make observable
//! randomness correlated between worlds, which is the opposite of what the field
//! is for. L0 output is otherwise a faithful port.
//!
//! # Draws
//!
//! All L0 randomness uses one stream, `(seed, system 1, Universe#1, tick 0,
//! Purpose::Fate)`, and each archetype consumes a fixed number of draws in a fixed
//! order, so the stream stays reproducible if the recipe changes a non-RNG field.

use serde::{Deserialize, Serialize};
use world_rng::Purpose;

use crate::config::{Archetype, Determinism, MetaPhysicsOverrides, ResolvedRecipe, TimeDirection};
use crate::error::GenError;
use crate::layers::{Draws, universe_entity};
use crate::types::{Fixed, Layer};

/// Spatial dimensions of the simulated universe. One of `3`, `4`, `5`
/// (`DimensionCount` in the old types).
pub type DimensionCount = u8;

/// L0 output: the cosmic ground rules.
///
/// Field order is the encoding order: append, never reorder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaPhysics {
    /// Spacetime geometry and the two headline constants.
    pub spacetime: Spacetime,
    /// Matter content and the optional magic essence.
    pub matter: Matter,
    /// How causality binds and how randomness is seeded.
    pub causality: Causality,
    /// The three dimensionless physical constants.
    pub constants: PhysicalConstants,
}

/// Spacetime geometry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spacetime {
    /// Number of spatial dimensions: `3`, `4` or `5`.
    pub dimensions: DimensionCount,
    /// Direction of time.
    pub time_direction: TimeDirection,
    /// Speed of light in world units (`1.0` = Earth).
    pub light_speed: Fixed,
    /// Surface gravity in g (`1.0` = Earth). L1 does not use it (planetary gravity
    /// is derived from mass and radius), but later layers may.
    pub gravity_strength: Fixed,
}

/// Matter content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matter {
    /// Number of stable elements.
    pub element_count: u16,
    /// Fraction of elements that have a stable isotope.
    pub stable_isotope_ratio: Fixed,
    /// Dark-matter density multiplier. Scales stellar luminosity in L1.
    pub dark_matter_density: Fixed,
    /// Whether a magic essence exists.
    pub has_magic_essence: bool,
    /// How well the magic essence conducts.
    pub mana_conductivity: Fixed,
    /// How fast the magic essence decays per tick.
    pub mana_decay_rate: Fixed,
}

/// Causality and observable randomness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Causality {
    /// How strictly causality binds.
    pub determinism: Determinism,
    /// Seed for *observable* randomness (weather-like variation inside the world).
    /// Distinct from the world seed, which drives generation itself.
    pub randomness_seed: u64,
    /// Whether fate anchors exist (consumed by L6).
    pub fate_anchors: bool,
    /// Deepest causally tolerated paradox.
    pub max_paradox_depth: u8,
}

/// The dimensionless physical constants, all in world units (`1.0` = Earth).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalConstants {
    /// Planck constant.
    pub planck_constant: Fixed,
    /// Fine-structure constant.
    pub fine_structure: Fixed,
    /// Strong-force coupling.
    pub strong_force: Fixed,
}

impl MetaPhysics {
    /// The neutral, Earth-like ground rules (`DEFAULT_META_PHYSICS`).
    #[must_use]
    pub const fn neutral() -> Self {
        Self {
            spacetime: Spacetime {
                dimensions: 3,
                time_direction: TimeDirection::Linear,
                light_speed: Fixed::from_whole(1),
                gravity_strength: Fixed::from_whole(1),
            },
            matter: Matter {
                element_count: 118,
                stable_isotope_ratio: Fixed::from_milli(300),
                dark_matter_density: Fixed::from_milli(270),
                has_magic_essence: false,
                mana_conductivity: Fixed::ZERO,
                mana_decay_rate: Fixed::ZERO,
            },
            causality: Causality {
                determinism: Determinism::Statistical,
                randomness_seed: 0,
                fate_anchors: false,
                max_paradox_depth: 0,
            },
            constants: PhysicalConstants {
                planck_constant: Fixed::from_whole(1),
                fine_structure: Fixed::from_whole(1),
                strong_force: Fixed::from_whole(1),
            },
        }
    }

    /// The high-fantasy ground rules (`FANTASY_META_PHYSICS`): magic exists, fate
    /// anchors bind, paradoxes are tolerated two deep.
    #[must_use]
    pub const fn fantasy() -> Self {
        let mut physics = Self::neutral();
        physics.matter.has_magic_essence = true;
        physics.matter.mana_conductivity = Fixed::from_milli(700);
        physics.matter.mana_decay_rate = Fixed::from_milli(10);
        physics.causality.determinism = Determinism::FateAnchored;
        physics.causality.fate_anchors = true;
        physics.causality.max_paradox_depth = 2;
        physics
    }

    /// The archetype's base ground rules, before per-archetype draws.
    ///
    /// Only the two fantasy archetypes start from [`Self::fantasy`]; every other
    /// archetype (including `custom`) starts from [`Self::neutral`] — the old
    /// `getArchetypeMetaPhysics` switch does exactly this.
    #[must_use]
    pub const fn defaults(archetype: Archetype) -> Self {
        match archetype {
            Archetype::HighFantasy | Archetype::LowFantasy => Self::fantasy(),
            _ => Self::neutral(),
        }
    }

    /// Builds L0 for `recipe`.
    ///
    /// # Determinism
    ///
    /// Draw order per archetype (one stream, `Purpose::Fate`):
    ///
    /// | archetype | draws, in order |
    /// |-----------|-----------------|
    /// | `high_fantasy` | 1: mana conductivity `0.6 + u*0.35` |
    /// | `low_fantasy` | 1: mana conductivity `0.05 + u*0.15` |
    /// | `science_fiction` | 1: `below(50)` for element count, 2: fine structure `0.98 + u*0.04` |
    /// | `dying_earth` | 1: mana conductivity `u*0.3`, 2: magic exists with p=0.5 |
    /// | `binary_star` | 1: gravity `1.0 + u*0.5` |
    /// | everything else | none |
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`] if the stream cannot supply a draw, and
    /// [`GenError::Quantise`] if a computed value cannot be represented in Q20
    /// (only possible for a pathological override).
    pub fn build(recipe: &ResolvedRecipe) -> Result<Self, GenError> {
        let mut physics = Self::defaults(recipe.archetype);
        // L0 开的是 S0 宇宙背景的流，不是根种子：这样改 S0 派生路径，L0 的输出必变。
        let mut draws = Draws::open(
            recipe.layer_seeds.cosmos,
            universe_entity(),
            Purpose::Fate,
            Layer::MetaPhysics,
        );

        match recipe.archetype {
            Archetype::HighFantasy => {
                let mana = 0.6 + draws.unit()? * 0.35;
                physics.matter.mana_conductivity = Fixed::from_f64(mana)?;
            }
            Archetype::LowFantasy => {
                let mana = 0.05 + draws.unit()? * 0.15;
                physics.matter.mana_conductivity = Fixed::from_f64(mana)?;
                physics.matter.has_magic_essence = true;
                physics.matter.mana_decay_rate = Fixed::from_milli(50);
                physics.causality.determinism = Determinism::FateAnchored;
                physics.causality.fate_anchors = true;
            }
            Archetype::ScienceFiction => {
                let extra = u16::try_from(draws.below(50)?).map_err(|_| GenError::Invariant {
                    layer: Layer::MetaPhysics,
                    rule: "the element-count draw is below 50, so it fits u16",
                })?;
                physics.matter.element_count = 150 + extra;
                let fine = 0.98 + draws.unit()? * 0.04;
                physics.constants.fine_structure = Fixed::from_f64(fine)?;
            }
            Archetype::DyingEarth => {
                let mana = draws.unit()? * 0.3;
                physics.matter.mana_conductivity = Fixed::from_f64(mana)?;
                physics.matter.has_magic_essence = draws.chance(0.5)?;
                physics.causality.determinism = Determinism::FateAnchored;
                physics.causality.fate_anchors = true;
            }
            Archetype::BinaryStar => {
                let gravity = 1.0 + draws.unit()? * 0.5;
                physics.spacetime.gravity_strength = Fixed::from_f64(gravity)?;
            }
            Archetype::RealisticEarth
            | Archetype::OceanWorld
            | Archetype::DesertWorld
            | Archetype::IceWorld
            | Archetype::JungleWorld
            | Archetype::Custom => {}
        }

        // 这一处**故意**保留根种子：它记录的是「这个世界从哪个种子长出来」，不是开随机流。
        // 改成层种子会让 `randomness_seed` 不再能对回调用方传入的根种子。
        physics.causality.randomness_seed = recipe.seed.get();

        physics.apply_overrides(&recipe.meta_physics)?;
        Ok(physics)
    }

    /// Applies the caller's overrides field by field. `Some` always wins; this is
    /// the old `overlay?.x ?? base.x` in typed form.
    ///
    /// # Errors
    ///
    /// [`GenError::Quantise`] if an override cannot be represented in Q20. Config
    /// validation already bounds every override, so in practice this cannot fire.
    fn apply_overrides(&mut self, overrides: &MetaPhysicsOverrides) -> Result<(), GenError> {
        if let Some(value) = overrides.dimensions {
            self.spacetime.dimensions = value;
        }
        if let Some(value) = overrides.time_direction {
            self.spacetime.time_direction = value;
        }
        if let Some(value) = overrides.light_speed {
            self.spacetime.light_speed = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.gravity_strength {
            self.spacetime.gravity_strength = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.element_count {
            self.matter.element_count = value;
        }
        if let Some(value) = overrides.stable_isotope_ratio {
            self.matter.stable_isotope_ratio = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.dark_matter_density {
            self.matter.dark_matter_density = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.has_magic_essence {
            self.matter.has_magic_essence = value;
        }
        if let Some(value) = overrides.mana_conductivity {
            self.matter.mana_conductivity = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.mana_decay_rate {
            self.matter.mana_decay_rate = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.determinism {
            self.causality.determinism = value;
        }
        if let Some(value) = overrides.randomness_seed {
            self.causality.randomness_seed = value;
        }
        if let Some(value) = overrides.fate_anchors {
            self.causality.fate_anchors = value;
        }
        if let Some(value) = overrides.max_paradox_depth {
            self.causality.max_paradox_depth = value;
        }
        if let Some(value) = overrides.planck_constant {
            self.constants.planck_constant = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.fine_structure {
            self.constants.fine_structure = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.strong_force {
            self.constants.strong_force = Fixed::from_f64(value)?;
        }
        Ok(())
    }

    /// Whether magic exists **and** can conduct, i.e. whether magic can have any
    /// effect at all.
    #[must_use]
    pub fn magic_is_live(&self) -> bool {
        self.matter.has_magic_essence && self.matter.mana_conductivity > Fixed::ZERO
    }

    /// A one-sentence Chinese description, for logs and UI. Never part of state.
    #[must_use]
    pub fn describe(&self) -> String {
        let magic = if self.magic_is_live() {
            format!(
                "存在灵气（传导率 {}，衰减 {}）",
                self.matter.mana_conductivity, self.matter.mana_decay_rate
            )
        } else {
            "无灵气".to_owned()
        };
        format!(
            "{}维时空，时间{}，光速 {}，重力 {}；{} 种元素，暗物质 {}，{}；因果{}，随机种子 {}",
            self.spacetime.dimensions,
            self.spacetime.time_direction.as_str(),
            self.spacetime.light_speed,
            self.spacetime.gravity_strength,
            self.matter.element_count,
            self.matter.dark_matter_density,
            magic,
            self.causality.determinism.as_str(),
            self.causality.randomness_seed,
        )
    }
}

impl Default for MetaPhysics {
    fn default() -> Self {
        Self::neutral()
    }
}
