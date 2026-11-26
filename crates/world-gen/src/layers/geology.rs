//! L2 — geology: plates, terrain, volcanism, seismicity.
//!
//! ### Interface contract (do not rename)
//!
//! The struct and the accessors below are the integration surface that the rest of
//! the pipeline and the cross-layer feedback depend on, so they keep their names
//! and meaning:
//!
//! - [`Geology::volcanism_index`] — normalised `0..=1`; the L2→L3 feedback fires
//!   above `0.6`.
//! - [`Geology::seismicity_index`] — normalised `0..=1`.
//! - [`Geology::tectonic_activity`] — normalised `0..=1`; the recipe's
//!   `tectonic_activity` knob is the requested value, this is the realised one.
//!
//! New fields may be added freely (append them at the end, keep the derives); that
//! is why the struct lives in this module rather than in `output.rs`.
//!
//! ### Model
//!
//! Geology is driven by one requested knob (`recipe.tectonic_activity`, `0..=1`)
//! and three planetary properties, then split into the two indices the rest of the
//! generator consumes. Everything is computed in `f64` and quantised **once** at
//! the end, so the Q20 result is exactly the nearest representable value.
//!
//! ```text
//! mass_factor  = clamp(planet.mass_earth / 1.5, 0.3, 3.0)      # TS GeologyLayer.ts:41
//! mass_heat    = 0.94 + 0.10 * (mass_factor / 3.0)             # 0.95 .. 1.04
//! youth        = clamp(1 - star.age_gyr / star.lifespan_gyr, 0, 1)
//! age_heat     = 0.97 + 0.05 * youth                           # 0.97 .. 1.02
//! isotope_heat = 1.02 - 0.04 * meta.matter.stable_isotope_ratio # 0.98 .. 1.02
//! tidal_heat   = 0.02 if planet.tidal_locked else 0.0
//! scale        = mass_heat * age_heat * isotope_heat + tidal_heat   # 0.90 .. 1.10
//!
//! jitter      = (u0 - 0.5) * 0.02                              # +-0.01
//! tectonic    = clamp((requested + jitter) * scale, 0, 1)
//! volcanism   = clamp(tectonic * (0.82 + 0.18 * u1), 0, 1)
//! seismicity  = clamp(tectonic * min((0.78 + 0.22 * u2)
//!                     * (0.95 + 0.10 * mass_factor / 3.0), 1.0), 0, 1)
//! ```
//!
//! `u0`, `u1`, `u2` are three consecutive `Draws::unit` samples from the L2 RNG
//! stream (see the allocation table in `layers/mod.rs`: primary planet,
//! [`Purpose::Terrain`]), in exactly that order.
//!
//! **Why these numbers.**
//!
//! - The *requested* activity is the author's intent and therefore dominates: it is
//!   scaled by at most `+-10%`, and the jitter is `+-0.01`. A world authored as calm
//!   cannot become volcanic, and one authored as violent cannot become dormant; the
//!   planet only nudges the realised value.
//! - `mass_factor` follows the retired TS layer (`planet.mass / 1.5`, clamped to
//!   `0.3..3`): a larger body retains more accretion and radiogenic heat per unit
//!   surface, so it is the strongest planetary modifier. It only moves `mass_heat`
//!   by `+-5%`, because mass is already a *consequence* of the same accretion that
//!   the requested activity describes.
//! - `age_heat` uses the *star's* age relative to its lifespan as a proxy for system
//!   age (L1 does not expose a planetary age). Younger systems are hotter: a
//!   `5%` swing from youth to old age.
//! - `isotope_heat` is the one genuinely L0 (meta-physics) input: a universe with a
//!   higher stable-isotope ratio has fewer radionuclides, hence less radiogenic
//!   heating (`4%` swing). `meta.matter.stable_isotope_ratio` defaults to `0.3`, so
//!   the default world sits at `1.008`.
//! - `tidal_heat` adds `0.02` for a tidally locked planet: the permanent day side
//!   drives continuous tidal flexing. Small on purpose — tidal heating matters for
//!   moons, not for the tectonic style of a terrestrial planet.
//! - The volcanism/seismicity *fractions* come from the TS layer
//!   (`0.5 + 0.5u` / `0.6 + 0.4u`), narrowed to `0.82..1.0` / `0.78..1.0`.
//!   Volcanism is the surface expression of tectonics and is always a little weaker
//!   than the plate motion itself; seismicity is closer to it, and scales weakly with
//!   mass (`0.95..1.05`) because a heavier planet stores more elastic strain.
//!
//! **The `0.6` feedback threshold** (`pipeline::derive_cross_layer_feedback`). With
//! the bounds above, `requested = 0.95` can never produce a volcanism index below
//! `(0.95 - 0.01) * 0.90 * 0.82 = 0.69`, and `requested = 0.05` can never exceed
//! `(0.05 + 0.01) * 1.10 * 1.0 = 0.066`. Both sides of the threshold are therefore
//! structural, not seed-dependent, and `tests/layers_l2_l3.rs` pins them.

use serde::{Deserialize, Serialize};

use world_rng::Purpose;

use crate::config::ResolvedRecipe;
use crate::error::GenError;
use crate::layers::celestial::CelestialSystem;
use crate::layers::meta::MetaPhysics;
use crate::layers::{Draws, planet_entity};
use crate::types::{Fixed, Layer};

/// The mass the TS layer divides by to get its "planet mass factor"
/// (`GeologyLayer.ts:41`). Earth is `1.0`, so a `1.5`-Earth planet is the neutral
/// case.
const PLATE_MASS_REFERENCE_EARTH: f64 = 1.5;

/// Bounds on the derived mass factor, from `GeologyLayer.ts:41`.
const MASS_FACTOR_MIN: f64 = 0.3;
const MASS_FACTOR_MAX: f64 = 3.0;

/// Heat retention from mass: `0.94 + 0.10 * (mass_factor / max)`.
const MASS_HEAT_FLOOR: f64 = 0.94;
const MASS_HEAT_SPAN: f64 = 0.10;

/// Heat retention from system youth: `0.97 + 0.05 * youth`.
const AGE_HEAT_FLOOR: f64 = 0.97;
const AGE_HEAT_SPAN: f64 = 0.05;

/// Radiogenic heat from the meta-physics isotope ratio: `1.02 - 0.04 * ratio`.
const ISOTOPE_HEAT_PEAK: f64 = 1.02;
const ISOTOPE_HEAT_SPAN: f64 = 0.04;

/// Extra internal heat for a tidally locked planet.
const TIDAL_HEAT_BONUS: f64 = 0.02;

/// Full width of the tectonic jitter: `+-0.01` around the requested value.
const TECTONIC_JITTER_WIDTH: f64 = 0.02;

/// Volcanism as a fraction of the realised tectonics: `0.82 + 0.18 * u1`.
const VOLCANISM_FRACTION_FLOOR: f64 = 0.82;
const VOLCANISM_FRACTION_SPAN: f64 = 0.18;

/// Seismicity as a fraction of the realised tectonics: `0.78 + 0.22 * u2`.
const SEISMICITY_FRACTION_FLOOR: f64 = 0.78;
const SEISMICITY_FRACTION_SPAN: f64 = 0.22;

/// Elastic-strain coupling to mass: `0.95 + 0.10 * (mass_factor / max)`.
const SEISMICITY_MASS_FLOOR: f64 = 0.95;
const SEISMICITY_MASS_SPAN: f64 = 0.10;

/// L2 output: the planet's geology.
///
/// Field order is the encoding order: append, never reorder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Geology {
    /// Realised tectonic activity, `0..=1`.
    pub tectonic_activity: Fixed,
    /// Volcanism index, `0..=1`.
    pub volcanism_index: Fixed,
    /// Seismicity index, `0..=1`.
    pub seismicity_index: Fixed,
}

impl Geology {
    /// The volcanism index, `0..=1`.
    #[must_use]
    pub fn volcanism_index(&self) -> Fixed {
        self.volcanism_index
    }

    /// The seismicity index, `0..=1`.
    #[must_use]
    pub fn seismicity_index(&self) -> Fixed {
        self.seismicity_index
    }
}

/// Builds L2.
///
/// Draw order, fixed: `u0` tectonic jitter, `u1` volcanism fraction, `u2`
/// seismicity fraction. Adding a draw anywhere earlier would change every world.
///
/// # Errors
///
/// [`GenError::Invariant`] when L1 produced no primary planet (L1 guarantees one, so
/// this is a broken-input signal, not something a caller can trigger), and
/// [`GenError::Quantise`] if a realised value is not representable in Q20 or is
/// non-finite (it cannot be: every term is clamped into `0..=1` first).
pub fn build(
    recipe: &ResolvedRecipe,
    meta: &MetaPhysics,
    celestial: &CelestialSystem,
) -> Result<Geology, GenError> {
    let planet = celestial.primary_planet().ok_or(GenError::Invariant {
        layer: Layer::Geology,
        rule: "L1 always produces a primary planet",
    })?;

    let requested = recipe.tectonic_activity.clamp(0.0, 1.0);

    // Planetary heat budget. Each factor is a bounded multiplier around 1.0; their
    // product can only move the requested activity by about +-10%.
    let mass_factor = (planet.mass_earth.to_f64() / PLATE_MASS_REFERENCE_EARTH)
        .clamp(MASS_FACTOR_MIN, MASS_FACTOR_MAX);
    let mass_heat = MASS_HEAT_FLOOR + MASS_HEAT_SPAN * (mass_factor / MASS_FACTOR_MAX);

    let star_age_gyr = celestial.star.age_gyr.to_f64().max(0.0);
    let star_lifespan_gyr = celestial.star.lifespan_gyr.to_f64();
    let youth = if star_lifespan_gyr > 0.0 {
        (1.0 - star_age_gyr / star_lifespan_gyr).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let age_heat = AGE_HEAT_FLOOR + AGE_HEAT_SPAN * youth;

    let isotope_ratio = meta.matter.stable_isotope_ratio.to_f64().clamp(0.0, 1.0);
    let isotope_heat = ISOTOPE_HEAT_PEAK - ISOTOPE_HEAT_SPAN * isotope_ratio;

    let tidal_heat = if planet.tidal_locked {
        TIDAL_HEAT_BONUS
    } else {
        0.0
    };

    let scale = mass_heat * age_heat * isotope_heat + tidal_heat;

    // 三次抽样，顺序固定。这条流是主行星的 `Terrain` key（`layers/mod.rs` 的分配表）——与 L1
    // 造行星时用的是**同一个元组**，所以本流的前缀重复 L1 的抽样；它仍然是确定的，而 L2 需要的
    // 只有确定性。R2 把种子换成 S4 行星种子时 deliberately 保持了这条共享前缀关系：断开它会让
    // L2 的抽样顺序变成另一个独立设计问题。
    let mut draws = Draws::open(
        recipe.layer_seeds.planet,
        planet_entity(usize::from(celestial.primary_planet_index)),
        Purpose::Terrain,
        Layer::Geology,
    );
    let jitter = (draws.unit()? - 0.5) * TECTONIC_JITTER_WIDTH;
    let volcanism_fraction = VOLCANISM_FRACTION_FLOOR + VOLCANISM_FRACTION_SPAN * draws.unit()?;
    let seismicity_fraction =
        SEISMICITY_FRACTION_FLOOR + SEISMICITY_FRACTION_SPAN * draws.unit()?;

    let tectonic = ((requested + jitter) * scale).clamp(0.0, 1.0);
    let volcanism = (tectonic * volcanism_fraction).clamp(0.0, 1.0);
    let seismicity_mass =
        SEISMICITY_MASS_FLOOR + SEISMICITY_MASS_SPAN * (mass_factor / MASS_FACTOR_MAX);
    // Capped at 1.0 so seismicity stays a *share* of the tectonic budget: the mass
    // term must not let it exceed `tectonic_activity`, which would claim a world
    // releases more seismic energy than its total tectonic budget.
    let seismicity_share = (seismicity_fraction * seismicity_mass).min(1.0);
    let seismicity = (tectonic * seismicity_share).clamp(0.0, 1.0);

    // Quantise once: everything above is `f64`, everything below is Q20.
    Ok(Geology {
        tectonic_activity: Fixed::from_f64(tectonic)?.clamp(Fixed::ZERO, Fixed::ONE),
        volcanism_index: Fixed::from_f64(volcanism)?.clamp(Fixed::ZERO, Fixed::ONE),
        seismicity_index: Fixed::from_f64(seismicity)?.clamp(Fixed::ZERO, Fixed::ONE),
    })
}
