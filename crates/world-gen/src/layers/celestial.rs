//! L1 — the celestial system: one star, its planets, their moons, and the
//! habitable zone the rest of the pipeline cares about.
//!
//! # Provenance
//!
//! Ported from `packages/fate-core/src/world/virtual/CelestialLayer.ts` (`D:\NPC`,
//! read-only): `STAR_TABLE`, the three power laws
//! (`luminosity = mass^3.5`, `radius = mass^0.8`, `temperature = 5800·√mass`), the
//! habitable-zone bounds, the per-archetype star selection, `generatePlanet`'s
//! type/mass/temperature chain, and `generateCelestialSystem`'s planet layout,
//! primary-planet scoring and forced-habitable fallback.
//!
//! # Deliberate deviations from the source
//!
//! 1. **Randomness is keyed, not sequential.** The source ran one LCG for the whole
//!    system. Here system-level draws use the `Star#1` stream and *each planet*
//!    uses its own `Planet#(i+1)` stream, so regenerating one planet does not
//!    renumber the others' draws. Same seed still gives the same system, byte for
//!    byte; the numbers simply differ from the old LCG's.
//! 2. **The draw count per branch is constant.** Where the source drew once or
//!    twice depending on a coin flip (`rng() < 0.4 ? a : (rng() < 0.7 ? b : c)`),
//!    this port always draws the same number of values and uses the second one only
//!    on branches that need it. Stream position therefore never depends on a value:
//!    a changed threshold moves one planet, not the whole system.
//! 3. **`water + land + ice <= 1`** by construction (land is the remainder), where
//!    the source could let ice and land both eat into water.
//! 4. **`life_exists` is always `false` here.** Its source of truth is L4; the
//!    pipeline back-fills it after L4 (see [`crate::pipeline::generate`]).
//!
//! # Two source quirks kept on purpose
//!
//! - `luminosity` is multiplied by L0's `dark_matter_density` (default `0.27`), as
//!   in the source. That dims every star and shrinks the habitable zone; the
//!   archetypes that require a habitable planet compensate by placing their first
//!   planets inside the zone.
//! - Blackbody temperature uses the `16π` form (albedo folded in), as in the source.
//!
//! # Names
//!
//! The star name is drawn from a small two-syllable table (`Purpose::Name`); planet
//! and moon names are derived from the star name and the orbital index, so naming
//! consumes no further draws.

use serde::{Deserialize, Serialize};
use world_math::{ln, powf, sqrt};
use world_rng::Purpose;

use crate::config::{Archetype, ResolvedRecipe};
use crate::error::GenError;
use crate::layers::meta::MetaPhysics;
use crate::layers::{Draws, Layer, planet_entity, star_entity};
use crate::types::Fixed;

/// Factor inside the blackbody formula, as in the source (`16π`).
const STEFAN_BOLTZMANN: f64 = 5.67e-8;

/// Solar luminosity in watts, as in the source.
const SOLAR_LUMINOSITY_W: f64 = 3.828e26;

/// Astronomical unit in metres, as in the source.
const AU_IN_METRES: f64 = 1.496e11;

/// Earth surface gravity in m/s², as in the source.
const EARTH_GRAVITY_MS2: f64 = 9.8;

/// Earth mean radius in metres, as in the source.
const EARTH_RADIUS_M: f64 = 6371e3;

/// Moon mean radius in km, as in the source.
const MOON_RADIUS_KM: f64 = 1737.0;

/// Surface temperature of a one-solar-mass star, in kelvin, as in the source.
const STAR_TEMPERATURE_SCALE_K: f64 = 5800.0;

/// Minimum number of planets in a system.
pub const PLANET_COUNT_MIN: u32 = 3;

/// Number of additional planets drawn on top of [`PLANET_COUNT_MIN`] (so `3..=9`).
pub const PLANET_COUNT_SPREAD: u32 = 7;

/// How many of the first planets are placed inside the habitable zone when the
/// archetype requires a habitable planet.
pub const HABITABLE_FIRST_PLANETS: usize = 3;

/// The star and its planets.
///
/// Field order is the encoding order: append, never reorder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialSystem {
    /// The system's single star.
    pub star: Star,
    /// Planets in orbital order, at least [`PLANET_COUNT_MIN`].
    pub planets: Vec<Planet>,
    /// Index into [`Self::planets`] of the world the lower layers run on.
    pub primary_planet_index: u8,
    /// The system's habitable zone.
    pub habitable_zone: HabitableZone,
    /// The asteroid belt, when the system has one.
    pub asteroid_belt: Option<AsteroidBelt>,
}

/// A star and its derived physical properties.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Star {
    /// Generated name.
    pub name: String,
    /// Spectral class.
    pub class: StarClass,
    /// Mass in solar masses.
    pub mass: Fixed,
    /// Radius in solar radii.
    pub radius: Fixed,
    /// Surface temperature in kelvin.
    pub temperature_k: Fixed,
    /// Bolometric luminosity in solar luminosities, after L0's dark-matter factor.
    pub luminosity: Fixed,
    /// Main-sequence lifespan in gigayears, from the class table.
    pub lifespan_gyr: Fixed,
    /// Current age in gigayears.
    pub age_gyr: Fixed,
    /// Whether the star produces strong flares.
    pub flares: bool,
    /// Spectral type string (`G5V`).
    pub spectral_type: String,
}

/// Spectral class, with the source's `STAR_TABLE` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StarClass {
    /// Blue, extremely hot, short-lived.
    O,
    /// Blue-white.
    B,
    /// White.
    A,
    /// Yellow-white.
    F,
    /// Yellow (the Sun).
    G,
    /// Orange.
    K,
    /// Red dwarf.
    M,
}

impl StarClass {
    /// The class letter (`"G"`).
    #[must_use]
    pub const fn letter(self) -> &'static str {
        match self {
            Self::O => "O",
            Self::B => "B",
            Self::A => "A",
            Self::F => "F",
            Self::G => "G",
            Self::K => "K",
            Self::M => "M",
        }
    }

    /// Main-sequence lifespan in gigayears (`STAR_TABLE.lifespan`).
    #[must_use]
    pub const fn lifespan_gyr(self) -> f64 {
        match self {
            Self::O => 0.04,
            Self::B => 0.4,
            Self::A => 1.2,
            Self::F => 3.5,
            Self::G => 10.0,
            Self::K => 35.0,
            Self::M => 100.0,
        }
    }

    /// Whether the class flares (`STAR_TABLE.flares`).
    #[must_use]
    pub const fn flares(self) -> bool {
        matches!(self, Self::O | Self::K | Self::M)
    }

    /// The classes this archetype may draw, in the source's order.
    ///
    /// `realistic_earth` is pinned to `G` because the archetype means "Earth-like".
    #[must_use]
    pub const fn candidates(archetype: Archetype) -> &'static [Self] {
        match archetype {
            Archetype::RealisticEarth => &[Self::G],
            Archetype::HighFantasy | Archetype::LowFantasy => &[Self::F, Self::G, Self::K],
            Archetype::DyingEarth => &[Self::K, Self::M],
            Archetype::BinaryStar => &[Self::F, Self::G, Self::K],
            Archetype::ScienceFiction
            | Archetype::OceanWorld
            | Archetype::DesertWorld
            | Archetype::IceWorld
            | Archetype::JungleWorld
            | Archetype::Custom => &[Self::F, Self::G, Self::K, Self::M],
        }
    }

    /// The mass range in solar masses for this `(archetype, class)` pair.
    ///
    /// `None` when the pair cannot occur, i.e. when `class` is not one of
    /// [`Self::candidates`] for `archetype`.
    #[must_use]
    pub const fn mass_range(archetype: Archetype, class: Self) -> Option<(f64, f64)> {
        match (archetype, class) {
            (Archetype::RealisticEarth, Self::G) => Some((0.9, 1.1)),
            (Archetype::HighFantasy | Archetype::LowFantasy, Self::F) => Some((1.2, 1.7)),
            (Archetype::HighFantasy | Archetype::LowFantasy, Self::G) => Some((0.8, 1.2)),
            (Archetype::HighFantasy | Archetype::LowFantasy, Self::K) => Some((0.5, 0.8)),
            (Archetype::DyingEarth, Self::K) => Some((0.5, 0.8)),
            (Archetype::DyingEarth, Self::M) => Some((0.2, 0.4)),
            (Archetype::BinaryStar, Self::F) => Some((1.1, 1.5)),
            (Archetype::BinaryStar, Self::G) => Some((0.9, 1.2)),
            (Archetype::BinaryStar, Self::K) => Some((0.6, 0.8)),
            (_, Self::F) => Some((1.0, 1.7)),
            (_, Self::G) => Some((0.8, 1.2)),
            (_, Self::K) => Some((0.5, 0.8)),
            (_, Self::M) => Some((0.2, 0.4)),
            (_, Self::O | Self::B | Self::A) => None,
        }
    }
}

/// The habitable zone of a star, in astronomical units.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HabitableZone {
    /// Inner edge in AU.
    pub inner_au: Fixed,
    /// Outer edge in AU.
    pub outer_au: Fixed,
}

/// The system's asteroid belt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsteroidBelt {
    /// Inner edge in AU.
    pub inner_au: Fixed,
    /// Outer edge in AU.
    pub outer_au: Fixed,
    /// Relative density in `0..=1`.
    pub density: Fixed,
}

/// A planet.
///
/// Field order is the encoding order: append, never reorder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planet {
    /// Generated name (`星名-III`).
    pub name: String,
    /// Zero-based orbital position.
    pub orbit_index: u16,
    /// Semi-major axis in AU.
    pub semi_major_axis_au: Fixed,
    /// Planet class.
    pub kind: PlanetKind,
    /// Mass in Earth masses.
    pub mass_earth: Fixed,
    /// Mean density in g/cm³.
    pub density: Fixed,
    /// Radius in Earth radii.
    pub radius_earth: Fixed,
    /// Surface gravity in g.
    pub gravity_g: Fixed,
    /// Escape velocity in km/s.
    pub escape_velocity_kms: Fixed,
    /// Atmosphere by volume fraction.
    pub atmosphere: Atmosphere,
    /// Surface pressure in atmospheres; `0` when the planet cannot hold one.
    pub surface_pressure_atm: Fixed,
    /// Fraction of the surface covered by liquid water.
    pub water_coverage: Fixed,
    /// Fraction of the surface that is land.
    pub land_coverage: Fixed,
    /// Fraction of the surface covered by ice.
    pub ice_coverage: Fixed,
    /// Mean surface temperature in degrees Celsius.
    pub mean_temperature_c: Fixed,
    /// Half-width of the seasonal temperature swing, in kelvin.
    pub temperature_range_c: Fixed,
    /// Greenhouse multiplier applied to the blackbody temperature.
    pub greenhouse_factor: Fixed,
    /// Whether the planet is tidally locked to its star.
    pub tidal_locked: bool,
    /// Rotation period in hours.
    pub rotation_period_hours: Fixed,
    /// Orbital period in days.
    pub orbital_period_days: Fixed,
    /// Orbital eccentricity in `0..=1`.
    pub eccentricity: Fixed,
    /// Orbital inclination in degrees.
    pub inclination_deg: Fixed,
    /// Axial tilt in degrees.
    pub axial_tilt_deg: Fixed,
    /// Magnetic field strength in arbitrary units, `0` when there is none.
    pub magnetic_field: Fixed,
    /// Highest elevation in km.
    pub max_elevation_km: Fixed,
    /// Whether the planet has a ring system.
    pub ring_system: bool,
    /// Whether the planet is inside the habitable zone with a survivable
    /// atmosphere and temperature.
    pub habitable: bool,
    /// Whether life exists. **Written by the pipeline after L4**, never by L1.
    pub life_exists: bool,
    /// Moons in orbital order.
    pub moons: Vec<Moon>,
}

/// Planet class (`PlanetType` in the old types, minus `binary`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanetKind {
    /// Rocky with an atmosphere and oceans.
    Terrestrial,
    /// Hydrogen/helium giant.
    GasGiant,
    /// Icy giant.
    IceGiant,
    /// Mostly ocean.
    Ocean,
    /// Dry.
    Desert,
    /// Molten.
    Lava,
    /// Frozen.
    Ice,
    /// Ideal: temperate, wet, breathable.
    Gaia,
}

impl PlanetKind {
    /// Stable machine-readable id.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Terrestrial => "terrestrial",
            Self::GasGiant => "gas_giant",
            Self::IceGiant => "ice_giant",
            Self::Ocean => "ocean",
            Self::Desert => "desert",
            Self::Lava => "lava",
            Self::Ice => "ice",
            Self::Gaia => "gaia",
        }
    }

    /// Whether the class is a giant (no solid surface, no moons in this model).
    #[must_use]
    pub const fn is_giant(self) -> bool {
        matches!(self, Self::GasGiant | Self::IceGiant)
    }
}

/// A moon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moon {
    /// Generated name (`行星名a`).
    pub name: String,
    /// Radius in km.
    pub radius_km: Fixed,
    /// Mass in lunar masses.
    pub mass_lunar: Fixed,
    /// Orbital radius in planetary radii.
    pub orbital_radius_planetary: Fixed,
    /// Orbital period in days.
    pub orbital_period_days: Fixed,
    /// Whether the moon is tidally locked to its planet.
    pub tidal_locked: bool,
    /// Moon class.
    pub kind: MoonKind,
}

/// Moon class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoonKind {
    /// Water ice.
    Icy,
    /// Silicate rock.
    Rocky,
    /// A captured asteroid.
    CapturedAsteroid,
}

impl MoonKind {
    /// Stable machine-readable id.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Icy => "icy",
            Self::Rocky => "rocky",
            Self::CapturedAsteroid => "captured_asteroid",
        }
    }
}

/// An atmosphere: gas shares by volume, in a fixed order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Atmosphere {
    /// Gas shares. Empty for an airless body; otherwise normalised to sum to 1 in
    /// `f64` before each share is quantised, so the quantised sum can be a few Q20
    /// steps off 1.
    pub composition: Vec<GasShare>,
}

/// One gas in an atmosphere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GasShare {
    /// Which gas.
    pub gas: Gas,
    /// Volume fraction.
    pub fraction: Fixed,
}

/// An atmospheric gas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gas {
    /// Molecular hydrogen.
    H2,
    /// Helium.
    He,
    /// Methane.
    Ch4,
    /// Nitrogen.
    N2,
    /// Oxygen.
    O2,
    /// Argon.
    Ar,
    /// Carbon dioxide.
    Co2,
    /// Water vapour.
    H2o,
}

impl Gas {
    /// Stable machine-readable id (`h2`, `ch4`, ...).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::H2 => "h2",
            Self::He => "he",
            Self::Ch4 => "ch4",
            Self::N2 => "n2",
            Self::O2 => "o2",
            Self::Ar => "ar",
            Self::Co2 => "co2",
            Self::H2o => "h2o",
        }
    }
}

impl CelestialSystem {
    /// Builds L1 for `recipe` under the ground rules `meta`.
    ///
    /// # Draw order
    ///
    /// System stream (`Star#1`, `Purpose::Terrain`), always in this order:
    /// 1. one `below(candidates.len())` for the spectral class, even when the
    ///    archetype has a single candidate;
    /// 2. one `unit` for the star's mass;
    /// 3. one `unit` for the star's age;
    /// 4. one `below(PLANET_COUNT_SPREAD)` for the planet count;
    /// 5. one `chance(0.7)` for an asteroid belt, plus three `unit` when it exists;
    /// 6. one `unit` per planet for its orbital radius;
    /// 7. three `unit` when a habitable planet had to be forced for this archetype.
    ///
    /// Name stream (`Star#1`, `Purpose::Name`): two `below(12)` for the star name.
    ///
    /// Planet stream (`Planet#(i+1)`, `Purpose::Terrain`), per planet, always
    /// exactly this order: two for the class, then mass, density, pressure, water,
    /// ice, temperature range, tidal-lock coin, rotation, eccentricity, inclination,
    /// axial tilt, magnetic field, maximum elevation, ring coin, one
    /// `below(3)`-style moon count, then five per moon (radius, orbital radius,
    /// period, tidal coin, class coin), then four gas fractions for a rocky planet
    /// or three for a giant.
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`] when a stream cannot supply a draw; [`GenError::Invariant`]
    /// if a derived count exceeds its field; [`GenError::Quantise`] if a computed
    /// value is outside the Q20 range.
    pub fn build(recipe: &ResolvedRecipe, meta: &MetaPhysics) -> Result<Self, GenError> {
        // 系统级流用 S3 恒星种子。
        let seed = recipe.layer_seeds.star;
        let mut system = Draws::open(seed, star_entity(), Purpose::Terrain, Layer::Celestial);

        // 1. Spectral class.
        let candidates = StarClass::candidates(recipe.archetype);
        let candidate_count = u32::try_from(candidates.len()).map_err(|_| GenError::Invariant {
            layer: Layer::Celestial,
            rule: "the star-class candidate list fits in u32",
        })?;
        let class = candidates[system.below(candidate_count)? as usize];

        // 2. Mass.
        let (mass_lo, mass_hi) =
            StarClass::mass_range(recipe.archetype, class).ok_or(GenError::Invariant {
                layer: Layer::Celestial,
                rule: "every candidate class has a mass range",
            })?;
        let mass = mass_lo + system.unit()? * (mass_hi - mass_lo);

        // 3. Age.
        let lifespan_gyr = class.lifespan_gyr();
        let age_gyr = system.unit()? * lifespan_gyr * 0.8;

        // Derived stellar properties (no draws).
        let dark_matter = meta.matter.dark_matter_density.to_f64();
        let luminosity = powf(mass, 3.5) * dark_matter;
        let radius = powf(mass, 0.8);
        let temperature_k = STAR_TEMPERATURE_SCALE_K * sqrt(mass);
        let hz_inner_au = sqrt(luminosity / 1.1);
        let hz_outer_au = sqrt(luminosity / 0.53);

        // Star name (separate stream, two draws).
        let mut names = Draws::open(seed, star_entity(), Purpose::Name, Layer::Celestial);
        let star_name = star_name(&mut names)?;

        let spectral_type = format!("{}{}V", class.letter(), temperature_k as u32 / 1000);

        let star = Star {
            name: star_name.clone(),
            class,
            mass: Fixed::from_f64(mass)?,
            radius: Fixed::from_f64(radius)?,
            temperature_k: Fixed::from_f64(temperature_k)?,
            luminosity: Fixed::from_f64(luminosity)?,
            lifespan_gyr: Fixed::from_f64(lifespan_gyr)?,
            age_gyr: Fixed::from_f64(age_gyr)?,
            flares: class.flares(),
            spectral_type,
        };

        // 4. Planet count.
        let planet_count = PLANET_COUNT_MIN + system.below(PLANET_COUNT_SPREAD)?;

        // 5. Asteroid belt.
        let asteroid_belt = if system.chance(0.7)? {
            let inner = 1.8 + system.unit()? * 0.5;
            let outer = 2.5 + system.unit()? * 0.8;
            let density = 0.1 + system.unit()? * 0.5;
            Some(AsteroidBelt {
                inner_au: Fixed::from_f64(inner)?,
                outer_au: Fixed::from_f64(outer)?,
                density: Fixed::from_f64(density)?,
            })
        } else {
            None
        };

        // 6. Orbital radii and planets.
        let habitable_zone = HabitableZone {
            inner_au: Fixed::from_f64(hz_inner_au)?,
            outer_au: Fixed::from_f64(hz_outer_au)?,
        };
        let mut planets = Vec::with_capacity(planet_count as usize);
        for index in 0..planet_count {
            let au = next_orbit_au(
                &mut system,
                recipe.archetype,
                index,
                planet_count,
                hz_inner_au,
                hz_outer_au,
            )?;
            let in_hz = au >= hz_inner_au && au <= hz_outer_au;
            let planet = build_planet(
                recipe,
                luminosity,
                &star_name,
                index,
                au,
                in_hz,
                hz_inner_au,
            )?;
            planets.push(planet);
        }

        let mut primary_index = choose_primary(&planets);

        // 7. Force a habitable primary planet where the archetype requires one.
        if recipe.requires_habitable_planet && !planets[primary_index].habitable {
            let water = 0.45 + system.unit()? * 0.25;
            let mean_temperature_c = 12.0 + system.unit()? * 8.0;
            let pressure = 0.9 + system.unit()? * 0.4;
            let planet = &mut planets[primary_index];
            force_habitable(planet, water, mean_temperature_c, pressure)?;
        }
        // Re-score after the forced-habitable edit, so the reported primary is the
        // one the pipeline will actually build on.
        primary_index = choose_primary(&planets);

        let primary_planet_index =
            u8::try_from(primary_index).map_err(|_| GenError::Invariant {
                layer: Layer::Celestial,
                rule: "the primary planet index fits in u8",
            })?;

        Ok(Self {
            star,
            planets,
            primary_planet_index,
            habitable_zone,
            asteroid_belt,
        })
    }

    /// The planet the lower layers build on.
    #[must_use]
    pub fn primary_planet(&self) -> Option<&Planet> {
        self.planets.get(usize::from(self.primary_planet_index))
    }

    /// Mutable access for the L4 back-fill of [`Planet::life_exists`].
    #[must_use]
    pub fn primary_planet_mut(&mut self) -> Option<&mut Planet> {
        self.planets.get_mut(usize::from(self.primary_planet_index))
    }

    /// Number of planets.
    #[must_use]
    pub fn planet_count(&self) -> usize {
        self.planets.len()
    }

    /// Whether any planet is habitable.
    #[must_use]
    pub fn has_habitable_planet(&self) -> bool {
        self.planets.iter().any(|planet| planet.habitable)
    }
}

/// One orbital radius draw. See [`CelestialSystem::build`] for the draw order.
fn next_orbit_au(
    system: &mut Draws,
    archetype: Archetype,
    index: u32,
    planet_count: u32,
    hz_inner_au: f64,
    hz_outer_au: f64,
) -> Result<f64, GenError> {
    let requires_habitable = archetype_requires_habitable(archetype);
    let au = if requires_habitable && (index as usize) < HABITABLE_FIRST_PLANETS {
        let mid = f64::midpoint(hz_inner_au, hz_outer_au);
        let spread = hz_outer_au - hz_inner_au;
        let offset = system.unit()? * spread;
        (mid - spread / 2.0 + offset).max(0.1)
    } else {
        let fraction = f64::from(index + 1) / f64::from(planet_count);
        0.2 + system.unit()? * 8.0 * fraction
    };
    Ok(au)
}

/// Whether this archetype must end up with a habitable primary planet.
///
/// Mirrors the source's `needsHabitable` list; the canonical copy lives on
/// [`crate::config::ArchetypePreset::requires_habitable_planet`] and is passed
/// through [`ResolvedRecipe`], so this helper exists only for the draw-order
/// function, which does not receive the recipe.
const fn archetype_requires_habitable(archetype: Archetype) -> bool {
    matches!(
        archetype,
        Archetype::RealisticEarth
            | Archetype::HighFantasy
            | Archetype::LowFantasy
            | Archetype::JungleWorld
            | Archetype::ScienceFiction
            | Archetype::OceanWorld
    )
}

/// Builds one planet from its own stream.
#[allow(clippy::too_many_arguments)]
fn build_planet(
    recipe: &ResolvedRecipe,
    star_luminosity: f64,
    star_name: &str,
    index: u32,
    au: f64,
    in_hz: bool,
    hz_inner_au: f64,
) -> Result<Planet, GenError> {
    // 每颗行星的流用 S4 行星种子，**不是** S3：L2 地质在 `geology.rs` 里要用与这里完全相同的
    // `(种子, Planet#n, Terrain, tick 0)` 元组，两层的共享流前缀是记录在案的设计，不能断开。
    let seed = recipe.layer_seeds.planet;
    let mut draws = Draws::open(
        seed,
        planet_entity(index as usize),
        Purpose::Terrain,
        Layer::Celestial,
    );

    // Class: always two draws, the second used only inside the habitable zone.
    let class_coin = draws.unit()?;
    let subtype_coin = draws.unit()?;
    let kind = classify(au, in_hz, hz_inner_au, class_coin, subtype_coin);

    // Mass and density.
    let mass = match kind {
        PlanetKind::GasGiant => 50.0 + draws.unit()? * 300.0,
        PlanetKind::IceGiant => 10.0 + draws.unit()? * 40.0,
        _ if in_hz => 0.4 + draws.unit()? * 1.6,
        _ => 0.1 + draws.unit()? * 3.0,
    };
    let density = match kind {
        PlanetKind::GasGiant => 0.7 + draws.unit()? * 0.6,
        PlanetKind::IceGiant => 1.0 + draws.unit()? * 0.5,
        _ => 4.5 + draws.unit()? * 2.0,
    };

    // Derived geometry (no draws).
    let radius = powf(mass / density * 5.5, 1.0 / 3.0);
    let gravity = mass / (radius * radius);
    let escape_velocity_kms =
        sqrt(2.0 * EARTH_GRAVITY_MS2 * gravity * radius * EARTH_RADIUS_M) / 1000.0;
    let can_hold_atmosphere = gravity >= 0.3 && mass >= 0.3;

    // Pressure: always drawn, zeroed when there is no atmosphere.
    let pressure_draw = draws.unit()?;
    let surface_pressure_atm = if can_hold_atmosphere {
        (0.1 + pressure_draw * 4.0 * (mass / 1.5)).clamp(0.0, 10.0)
    } else {
        0.0
    };

    // Water and ice.
    let water_draw = draws.unit()?;
    let water_coverage = match kind {
        PlanetKind::Ocean => 0.85 + water_draw * 0.14,
        PlanetKind::Gaia => 0.6 + water_draw * 0.2,
        PlanetKind::Terrestrial => water_draw * 0.5,
        _ => water_draw * 0.1,
    };
    let ice_draw = draws.unit()?;

    // Temperature.
    let temperature_range_c = 30.0 + draws.unit()? * 40.0;
    let blackbody_k = blackbody_temperature(star_luminosity, au)?;
    let greenhouse_factor = if surface_pressure_atm > 0.0 {
        1.0 + ln(surface_pressure_atm + 1.0) * 0.15
    } else {
        1.0
    };
    let mean_temperature_c = blackbody_k * greenhouse_factor - 273.15;

    // Ice caps are carved out of the *unfrozen* part of the surface, so water + ice can
    // never exceed the whole surface. The old code rolled both independently and could
    // report a planet that was 110% ocean and ice.
    let ice_coverage = if kind == PlanetKind::Ice {
        (0.5 + ice_draw * 0.5).min(1.0 - water_coverage)
    } else if mean_temperature_c < 0.0 {
        (ice_draw * 0.3).min(1.0 - water_coverage)
    } else {
        0.0
    };
    let land_coverage = (1.0 - water_coverage - ice_coverage).max(0.0);

    // Rotation, orbit shape, magnetic field, relief, rings.
    let tidal_locked = au < 0.1 || (draws.chance(0.3)? && in_hz);
    let rotation_draw = draws.unit()?;
    let rotation_period_hours = if kind.is_giant() {
        8.0 + rotation_draw * 12.0
    } else if tidal_locked {
        au * 365.25 * 24.0
    } else {
        10.0 + rotation_draw * 50.0
    };
    let eccentricity = draws.unit()? * 0.15;
    let inclination_deg = draws.unit()? * 10.0;
    let axial_tilt_draw = draws.unit()?;
    let axial_tilt_deg = if tidal_locked {
        0.0
    } else {
        axial_tilt_draw * 50.0
    };
    let magnetic_draw = draws.unit()?;
    let magnetic_field = if can_hold_atmosphere {
        (0.2 + magnetic_draw * 2.0).clamp(0.0, 5.0)
    } else {
        0.0
    };
    let elevation_draw = draws.unit()?;
    let max_elevation_km = if gravity < 0.5 {
        elevation_draw * 5.0
    } else {
        elevation_draw * 9.0
    };
    let ring_system = draws.chance(0.1)? && kind == PlanetKind::GasGiant;

    // Moons.
    let planet_name = format!("{star_name}-{}", roman(index + 1));
    let moon_count = if kind.is_giant() { 0 } else { draws.below(3)? };
    let mut moons = Vec::with_capacity(moon_count as usize);
    for moon_index in 0..moon_count {
        moons.push(build_moon(&mut draws, &planet_name, moon_index)?);
    }

    // Atmosphere: four fractions for a rocky body, three for a giant.
    let atmosphere = build_atmosphere(&mut draws, kind, surface_pressure_atm)?;

    let habitable = in_hz
        && (0.3..=5.0).contains(&surface_pressure_atm)
        && (-20.0..=50.0).contains(&mean_temperature_c);

    let name = planet_name;
    let orbit_index = u16::try_from(index).map_err(|_| GenError::Invariant {
        layer: Layer::Celestial,
        rule: "the orbit index fits in u16",
    })?;

    Ok(Planet {
        name,
        orbit_index,
        semi_major_axis_au: Fixed::from_f64(au)?,
        kind,
        mass_earth: Fixed::from_f64(mass)?,
        density: Fixed::from_f64(density)?,
        radius_earth: Fixed::from_f64(radius)?,
        gravity_g: Fixed::from_f64(gravity)?,
        escape_velocity_kms: Fixed::from_f64(escape_velocity_kms)?,
        atmosphere,
        surface_pressure_atm: Fixed::from_f64(surface_pressure_atm)?,
        water_coverage: Fixed::from_f64(water_coverage)?,
        land_coverage: Fixed::from_f64(land_coverage)?,
        ice_coverage: Fixed::from_f64(ice_coverage)?,
        mean_temperature_c: Fixed::from_f64(mean_temperature_c)?,
        temperature_range_c: Fixed::from_f64(temperature_range_c)?,
        greenhouse_factor: Fixed::from_f64(greenhouse_factor)?,
        tidal_locked,
        rotation_period_hours: Fixed::from_f64(rotation_period_hours)?,
        orbital_period_days: Fixed::from_f64(powf(au, 1.5) * 365.25)?,
        eccentricity: Fixed::from_f64(eccentricity)?,
        inclination_deg: Fixed::from_f64(inclination_deg)?,
        axial_tilt_deg: Fixed::from_f64(axial_tilt_deg)?,
        magnetic_field: Fixed::from_f64(magnetic_field)?,
        max_elevation_km: Fixed::from_f64(max_elevation_km)?,
        ring_system,
        habitable,
        life_exists: false,
        moons,
    })
}

/// Planetary class from orbital radius, as in the source's threshold chain.
fn classify(au: f64, in_hz: bool, hz_inner_au: f64, coin: f64, subtype: f64) -> PlanetKind {
    if au < 0.3 {
        if coin < 0.7 {
            PlanetKind::Lava
        } else {
            PlanetKind::Desert
        }
    } else if au < hz_inner_au - 0.1 {
        if coin < 0.5 {
            PlanetKind::Desert
        } else {
            PlanetKind::Terrestrial
        }
    } else if in_hz {
        if coin < 0.4 {
            PlanetKind::Terrestrial
        } else if subtype < 0.7 {
            PlanetKind::Ocean
        } else {
            PlanetKind::Gaia
        }
    } else if au < 2.5 {
        if coin < 0.5 {
            PlanetKind::Desert
        } else {
            PlanetKind::Ice
        }
    } else if au < 5.0 {
        if coin < 0.6 {
            PlanetKind::GasGiant
        } else {
            PlanetKind::IceGiant
        }
    } else if coin < 0.5 {
        PlanetKind::IceGiant
    } else {
        PlanetKind::Ice
    }
}

/// Equilibrium temperature in kelvin, as in the source.
fn blackbody_temperature(star_luminosity: f64, au: f64) -> Result<f64, GenError> {
    let au_metres = au * AU_IN_METRES;
    let flux = star_luminosity * SOLAR_LUMINOSITY_W
        / (16.0 * core::f64::consts::PI * au_metres * au_metres * STEFAN_BOLTZMANN);
    Ok(powf(flux, 0.25))
}

/// Builds one moon from the planet's stream.
fn build_moon(draws: &mut Draws, planet_name: &str, moon_index: u32) -> Result<Moon, GenError> {
    let radius_km = 500.0 + draws.unit()? * 2000.0;
    let mass_lunar = powf(radius_km / MOON_RADIUS_KM, 3.0);
    let orbital_radius_planetary = 3.0 + draws.unit()? * 15.0;
    let orbital_period_days = 5.0 + draws.unit()? * 30.0;
    let tidal_locked = draws.chance(0.5)?;
    let kind_coin = draws.unit()?;
    let kind = if kind_coin < 0.3 {
        MoonKind::Icy
    } else if kind_coin < 0.6 {
        MoonKind::Rocky
    } else {
        MoonKind::CapturedAsteroid
    };
    let letter = char::from(b'a' + u8::try_from(moon_index % 26).unwrap_or(0));
    let name = format!("{planet_name}{letter}");
    Ok(Moon {
        name,
        radius_km: Fixed::from_f64(radius_km)?,
        mass_lunar: Fixed::from_f64(mass_lunar)?,
        orbital_radius_planetary: Fixed::from_f64(orbital_radius_planetary)?,
        orbital_period_days: Fixed::from_f64(orbital_period_days)?,
        tidal_locked,
        kind,
    })
}

/// Builds the atmosphere from the planet's stream (see the draw order docs).
///
/// # The two early returns are empty atmospheres on purpose
///
/// A world with `surface_pressure_atm <= 0` is an airless body, so an empty
/// composition is the *correct* answer, not a degraded one — there is nothing to
/// draw. It does mean the number of draws depends on the planet: an airless
/// planet consumes zero atmosphere draws while a pressurised one consumes three
/// to five. That is still deterministic (same input, same stream position), and
/// the goldens in `tests/celestial.rs` pin it, but anyone inserting a draw here
/// must not move it above this branch.
///
/// The `total <= 0.0` guard below cannot be reached with the current fractions
/// (`N2` alone is `0.6 + unit * 0.2`), and it stays because a future gas mix is
/// allowed to add a table entry whose base share is zero: dividing by a zero
/// total would produce `NaN` quantisation instead of an empty atmosphere.
fn build_atmosphere(
    draws: &mut Draws,
    kind: PlanetKind,
    surface_pressure_atm: f64,
) -> Result<Atmosphere, GenError> {
    if surface_pressure_atm <= 0.0 {
        return Ok(Atmosphere::default());
    }
    let mut shares: Vec<(Gas, f64)> = if kind.is_giant() {
        vec![
            (Gas::H2, 0.8 + draws.unit()? * 0.15),
            (Gas::He, 0.05 + draws.unit()? * 0.1),
            (Gas::Ch4, draws.unit()? * 0.05),
        ]
    } else {
        vec![
            (Gas::N2, 0.6 + draws.unit()? * 0.2),
            (Gas::O2, draws.unit()? * 0.25),
            (Gas::Ar, 0.01),
            (Gas::Co2, draws.unit()? * 0.1),
            (Gas::H2o, draws.unit()? * 0.03),
        ]
    };
    let total: f64 = shares.iter().map(|(_, fraction)| fraction).sum();
    if total <= 0.0 {
        return Ok(Atmosphere::default());
    }
    let mut composition = Vec::with_capacity(shares.len());
    for (gas, fraction) in shares.drain(..) {
        composition.push(GasShare {
            gas,
            fraction: Fixed::from_f64(fraction / total)?,
        });
    }
    Ok(Atmosphere { composition })
}

/// The index of the planet the lower layers should build on.
///
/// Scores habitable, non-giant planets the way the source does and falls back to
/// the second planet (or the last one) when nothing is habitable.
fn choose_primary(planets: &[Planet]) -> usize {
    let mut best: Option<(usize, f64)> = None;
    for (index, planet) in planets.iter().enumerate() {
        if !planet.habitable || planet.kind.is_giant() {
            continue;
        }
        let water = planet.water_coverage.to_f64();
        let mean = planet.mean_temperature_c.to_f64();
        let pressure = planet.surface_pressure_atm.to_f64();
        let mut score = water * 0.3 + (1.0 - (mean - 15.0).abs() / 50.0) * 0.4;
        score += if (-10.0..50.0).contains(&mean) {
            0.3
        } else {
            -0.5
        };
        score += if (0.5..=2.0).contains(&pressure) {
            0.3
        } else {
            0.0
        };
        if best.is_none_or(|(_, best_score)| score > best_score) {
            best = Some((index, score));
        }
    }
    best.map_or_else(
        || planets.len().saturating_sub(1).min(1),
        |(index, _)| index,
    )
}

/// Forces a planet to be habitable, for archetypes that require it.
fn force_habitable(
    planet: &mut Planet,
    water: f64,
    mean_temperature_c: f64,
    pressure: f64,
) -> Result<(), GenError> {
    planet.kind = PlanetKind::Terrestrial;
    planet.habitable = true;
    planet.water_coverage = Fixed::from_f64(water)?;
    planet.mean_temperature_c = Fixed::from_f64(mean_temperature_c)?;
    planet.surface_pressure_atm = Fixed::from_f64(pressure)?;
    // A thawed planet loses its ice cap, and whatever is left over is land.
    planet.ice_coverage = Fixed::ZERO;
    planet.land_coverage = Fixed::from_f64((1.0 - water).max(0.0))?;
    Ok(())
}

/// Draws a two-syllable star name from the name stream.
fn star_name(draws: &mut Draws) -> Result<String, GenError> {
    const FIRST: [&str; 12] = [
        "天", "辰", "曦", "曜", "苍", "玄", "赤", "白", "青", "紫", "琉", "景",
    ];
    const SECOND: [&str; 12] = [
        "枢", "玑", "璇", "权", "衡", "阳", "阴", "光", "华", "明", "渊", "极",
    ];
    let first = FIRST[draws.below(FIRST.len() as u32)? as usize];
    let second = SECOND[draws.below(SECOND.len() as u32)? as usize];
    Ok(format!("{first}{second}"))
}

/// Roman numerals for `1..=3999`, used for planet names.
fn roman(mut value: u32) -> String {
    const TABLE: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (number, glyph) in TABLE {
        while value >= number {
            out.push_str(glyph);
            value -= number;
        }
    }
    out
}
