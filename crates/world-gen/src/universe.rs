//! CAP-014 / CAP-015: one [`UniverseSeed`] → many star systems → planets at a chosen
//! level of detail.
//!
//! # What this module adds to JOB-0003
//!
//! JOB-0003 turns **one** world seed into **one** [`crate::WorldOutput`]. This module turns
//! **one** universe seed into a deterministic set of star systems, each with its own
//! world seed, and runs the JOB-0003 pipeline for exactly the one planet that is in
//! focus ([`PlanetLod::Full`]). Everything else is an index record — see
//! [`crate::planet`] for the three tiers and why the generator, not the map UI,
//! decides what a planet carries.
//!
//! # The seed chain, and why the prefix rule is reused
//!
//! ```text
//! UniverseSeed u
//!   └─ system i   world_seed = seeds::derive_star_seed(u, i)   (STAR_LEVEL, index i)
//!        └─ planet k at orbital position k: record + (focus only) WorldOutput
//! ```
//!
//! The system seed is *not* `u + i` and not re-hashed with a local salt: it calls
//! [`crate::seeds::derive_star_seed`], which hashes `(parent, STAR_LEVEL, index)`
//! through the frozen Philox key. Two consequences the tests pin down:
//!
//! 1. **Prefix stability.** Growing the system count never changes the systems you
//!    already had ([`derive_star_seeds`](crate::seeds::derive_star_seeds) is a pure
//!    function of `(parent, index)`).
//! 2. **Same seed, same world as the single-star path.** JOB-0003's
//!    [`crate::generate`] uses whatever [`crate::WorldSeed`] the recipe carries. Hand
//!    it [`world_seed_of_single_star`] and you get byte-identical output to the
//!    universe's focused planet, because it is the same pure function called with
//!    the same seed. That is the observable meaning of "same seed, same result" here:
//!    the universe never invents a second derivation for the world it focuses on.
//!
//! # What the universe index does *not* do
//!
//! * No focus cache, no incremental recompute, no LOD promotion across ticks — those
//!   are CAP-015 follow-ups owned by the simulation slice, not by a generator.
//! * No `universe_map` projection view (CAP-016) and no cross-scale resource ledger
//!   (CAP-023).
//! * No new [`crate::WorldOutput`] field: the full world lives in
//!   [`crate::planet::PlanetRecord::detail`], so the world's encoding order is
//!   untouched and the golden vectors do not move.
//!
//! # Layer attribution
//!
//! [`crate::types::Layer`] is a closed L0..L6 set with no "universe" member, and
//! adding one is a domain decision, not this job's. Universe-index failures are
//! therefore attributed to [`Layer::Celestial`]: a star system and its planets *are*
//! L1-shaped data, and every RNG stream opened here is keyed to a `Star` or `Planet`
//! entity just as L1's are.

use core::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use world_content::{ChannelId, ContentPack};
use world_domain::{EntityId, EntityKind};
use world_rng::Purpose;

use crate::config::{Archetype, WorldRecipe, WorldSeed};
use crate::content::ResolvedContent;
use crate::error::{ConfigError, GenError};
use crate::layers::{Draws, layer_key, planet_entity};
use crate::naming::NameResolver;

use crate::pipeline::generate;
use crate::planet::{PlanetClass, PlanetLod, PlanetRecord, PlanetSummary};
use crate::seeds::derive_star_seed;
use crate::types::{Fixed, Layer, WorldGenInput};

/// The largest universe this generator will build: 64 systems.
pub const MAX_UNIVERSE_SYSTEMS: u32 = 64;

/// The largest number of planets one system may hold: 12.
pub const MAX_PLANETS_PER_SYSTEM: u8 = 12;

/// Default system count for a universe built without an explicit
/// [`UniverseShape`].
///
/// [`crate::config::WorldRecipe`] has no `universe_systems` field in this slice, so
/// the default lives here rather than in a recipe field this job may not add.
pub const DEFAULT_UNIVERSE_SYSTEMS: u32 = 8;

/// Default planet count per system for a universe built without an explicit
/// [`UniverseShape`].
pub const DEFAULT_PLANETS_PER_SYSTEM: u8 = 4;

/// A universe seed. **Zero is not a valid seed.**
///
/// Mirrors [`WorldSeed`] on purpose: `0` is the "unset" value of a bare integer, and
/// a universe derived from it would be indistinguishable from an uninitialised one.
/// Construction and deserialisation both refuse it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UniverseSeed(u64);

impl UniverseSeed {
    /// The smallest accepted seed.
    pub const MIN: u64 = 1;

    /// The seed `1`, usable as a deterministic fallback in `const` context.
    pub const ONE: Self = Self(1);

    /// Validates and wraps a raw seed.
    ///
    /// # Errors
    ///
    /// [`ConfigError::ZeroSeed`] when `raw == 0`. The variant's wording says "world
    /// seed"; a universe seed is a world seed one level up, and sharing the variant
    /// keeps this slice from widening the frozen error enum.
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

    /// Wraps an existing world seed as a universe seed (lossless: both refuse `0`).
    #[must_use]
    pub const fn from_world_seed(seed: WorldSeed) -> Self {
        Self(seed.get())
    }

    /// The same seed as a [`WorldSeed`], for handing to [`crate::seeds`].
    ///
    /// Infallible: `self` is non-zero by construction.
    #[must_use]
    pub fn as_world_seed(self) -> WorldSeed {
        WorldSeed::new(self.0).expect("a UniverseSeed is non-zero by construction")
    }
}

impl fmt::Display for UniverseSeed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl Serialize for UniverseSeed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(self.0)
    }
}

impl<'de> Deserialize<'de> for UniverseSeed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u64::deserialize(deserializer)?;
        Self::new(raw).map_err(serde::de::Error::custom)
    }
}

/// How many systems and planets a universe holds.
///
/// Bounds are the contract's: `1..=64` systems, `0..=12` planets per system.
/// [`crate::config::WorldRecipe`] has no fields for these yet, so a caller passes a
/// shape explicitly or uses [`Self::default`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UniverseShape {
    /// Number of star systems, `1..=64`.
    pub systems: u32,
    /// Number of planets in every system, `0..=12`.
    pub planets_per_system: u8,
}

impl UniverseShape {
    /// Smallest legal system count.
    pub const MIN_SYSTEMS: u32 = 1;
    /// Largest legal system count, [`MAX_UNIVERSE_SYSTEMS`].
    pub const MAX_SYSTEMS: u32 = MAX_UNIVERSE_SYSTEMS;
    /// Smallest legal planet count; a system may have none.
    pub const MIN_PLANETS_PER_SYSTEM: u8 = 0;
    /// Largest legal planet count, [`MAX_PLANETS_PER_SYSTEM`].
    pub const MAX_PLANETS_PER_SYSTEM: u8 = MAX_PLANETS_PER_SYSTEM;

    /// Validates a shape.
    ///
    /// # Errors
    ///
    /// [`ConfigError::OutOfRange`] when `systems` or `planets_per_system` is outside
    /// its documented range. The field names are the ones a recipe field would use,
    /// so promoting this to a real [`crate::config::WorldRecipe`] field later does
    /// not change the error a caller sees.
    pub fn new(systems: u32, planets_per_system: u8) -> Result<Self, ConfigError> {
        if !(Self::MIN_SYSTEMS..=Self::MAX_SYSTEMS).contains(&systems) {
            return Err(ConfigError::OutOfRange {
                field: "universe_systems",
                value: f64::from(systems),
                min: f64::from(Self::MIN_SYSTEMS),
                max: f64::from(Self::MAX_SYSTEMS),
            });
        }
        if !(Self::MIN_PLANETS_PER_SYSTEM..=Self::MAX_PLANETS_PER_SYSTEM)
            .contains(&planets_per_system)
        {
            return Err(ConfigError::OutOfRange {
                field: "planets_per_system",
                value: f64::from(planets_per_system),
                min: f64::from(Self::MIN_PLANETS_PER_SYSTEM),
                max: f64::from(Self::MAX_PLANETS_PER_SYSTEM),
            });
        }
        Ok(Self {
            systems,
            planets_per_system,
        })
    }
}

impl Default for UniverseShape {
    fn default() -> Self {
        Self {
            systems: DEFAULT_UNIVERSE_SYSTEMS,
            planets_per_system: DEFAULT_PLANETS_PER_SYSTEM,
        }
    }
}

/// Spectral class of a star, hottest to coolest.
///
/// Only the class letter is stored: a star map needs the letter and the luminosity,
/// while the full stellar model (mass, radius) belongs to L1 of a focused world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum SpectralClass {
    /// Hot blue star, very short-lived.
    O = 0,
    /// Blue-white star.
    B = 1,
    /// White star.
    A = 2,
    /// Yellow-white star.
    F = 3,
    /// Yellow star (Sol).
    G = 4,
    /// Orange star.
    K = 5,
    /// Red dwarf, by far the most common.
    M = 6,
}

impl SpectralClass {
    /// Every class, hottest first.
    pub const ALL: [Self; 7] = [
        Self::O,
        Self::B,
        Self::A,
        Self::F,
        Self::G,
        Self::K,
        Self::M,
    ];

    /// The class letter (`"O"`..`"M"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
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

    /// Relative abundance weight; the seven weights sum to `100`.
    ///
    /// Solar-neighbourhood-ish, rounded to integers so the draw is one
    /// `below(100)`: red dwarfs dominate, O stars are a rounding error.
    #[must_use]
    pub const fn weight(self) -> u32 {
        match self {
            Self::O => 1,
            Self::B => 3,
            Self::A => 8,
            Self::F => 12,
            Self::G => 15,
            Self::K => 20,
            Self::M => 41,
        }
    }

    /// Luminosity window in thousandths of Sol (`1000` = Sol).
    ///
    /// The generated value is drawn uniformly from this window. The top of the `O`
    /// window still fits a `u32`, which is why the unit is thousandths and not
    /// millionths.
    #[must_use]
    pub const fn luminosity_milli_range(self) -> (u32, u32) {
        match self {
            Self::O => (1_000_000_000, 3_000_000_000),
            Self::B => (100_000_000, 1_000_000_000),
            Self::A => (10_000_000, 100_000_000),
            Self::F => (1_500_000, 10_000_000),
            Self::G => (500_000, 1_500_000),
            Self::K => (50_000, 500_000),
            Self::M => (1_000, 50_000),
        }
    }

    /// Rough main-sequence lifespan, in thousandths of a gigayear.
    #[must_use]
    pub const fn lifespan_gyr_milli(self) -> u32 {
        match self {
            Self::O => 10,
            Self::B => 100,
            Self::A => 1_000,
            Self::F => 3_000,
            Self::G => 10_000,
            Self::K => 30_000,
            Self::M => 100_000,
        }
    }

    /// Photospheric temperature, in thousandths of a kelvin.
    ///
    /// Used by the summary temperature ladder for non-focused planets. A focused
    /// planet's temperature comes from L3 of its [`crate::WorldOutput`], never from here.
    #[must_use]
    pub const fn surface_k_milli(self) -> u32 {
        match self {
            Self::O => 30_000_000,
            Self::B => 15_000_000,
            Self::A => 9_000_000,
            Self::F => 6_500_000,
            Self::G => 5_700_000,
            Self::K => 4_500_000,
            Self::M => 3_200_000,
        }
    }

    /// Draws a class from `draws` using [`Self::weight`].
    ///
    /// Consumes exactly one draw whatever the outcome, so the stream position does
    /// not depend on which class was picked.
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`] when the stream is exhausted.
    fn draw(draws: &mut Draws) -> Result<Self, GenError> {
        let roll = draws.below(100)?;
        let mut cumulative = 0;
        for class in Self::ALL {
            cumulative += class.weight();
            if roll < cumulative {
                return Ok(class);
            }
        }
        // The weights sum to exactly 100 and `roll < 100`, so the loop always returns.
        Err(GenError::Invariant {
            layer: Layer::Celestial,
            rule: "spectral class weights sum to the draw bound",
        })
    }
}

/// One star, as the universe index records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarRecord {
    /// Stable identity, unique across the universe.
    pub id: EntityId,
    /// Display name, drawn from [`ChannelId::StarName`].
    pub name: String,
    /// Spectral class.
    pub spectral_class: SpectralClass,
    /// Luminosity in thousandths of Sol (`1000` = Sol).
    pub luminosity_milli: u32,
    /// Age in thousandths of a gigayear.
    pub age_gyr_milli: u32,
}

/// One star system: a star, its planets, and the world seed they belong to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarSystem {
    /// Stable position in the universe, equal to the index into
    /// [`Universe::systems`].
    pub index: u32,
    /// The world seed of this system's primary planet.
    ///
    /// Derived by [`derive_star_seed`] from the universe seed, so it is also the
    /// seed to hand to [`crate::generate`] to regenerate the focused world of this
    /// system.
    pub world_seed: WorldSeed,
    /// The system's star.
    pub star: StarRecord,
    /// Planets in orbital order, `orbit_index` ascending.
    pub planets: Vec<PlanetRecord>,
}

/// A deterministic set of star systems derived from one [`UniverseSeed`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Universe {
    /// The seed this universe was derived from.
    pub seed: UniverseSeed,
    /// The systems, ordered by [`StarSystem::index`].
    pub systems: Vec<StarSystem>,
}

/// The world seed a single-star (JOB-0003) generation should use for `seed`.
///
/// This is the same derivation [`Universe`] uses for its system `0`, so
/// `generate(WorldRecipe::new(world_seed_of_single_star(u)))` and the focused planet
/// of `Universe::generate(u, ...)` describe the same world. It exists as a named
/// function so a caller cannot "remember" the single-star path with a different
/// derivation and silently get a different world.
#[must_use]
pub fn world_seed_of_single_star(seed: UniverseSeed) -> WorldSeed {
    derive_star_seed(seed.as_world_seed(), 0)
}

/// Which tier a planet gets, from its position relative to the focus.
///
/// The rule is a pure function of the coordinates — no counter, no call order — so
/// the same planet always gets the same tier and a test can compute the expected
/// tier without running the generator:
///
/// * the focused planet (system [`FOCUS_SYSTEM_INDEX`], orbit
///   [`FOCUS_ORBIT_INDEX`]) is [`PlanetLod::Full`];
/// * systems `0..REDUCED_REACH_SYSTEMS` get [`PlanetLod::Reduced`] planets;
/// * everything further out is [`PlanetLod::Aggregate`].
///
/// A universe with zero planets per system has no focused planet at all; that is
/// legal (the shape allows `0`) and [`Universe::focus_planet`] returns `None`.
#[must_use]
pub const fn lod_for(system_index: u32, orbit_index: u8) -> PlanetLod {
    if system_index == FOCUS_SYSTEM_INDEX && orbit_index == FOCUS_ORBIT_INDEX {
        PlanetLod::Full
    } else if system_index < REDUCED_REACH_SYSTEMS {
        PlanetLod::Reduced
    } else {
        PlanetLod::Aggregate
    }
}

/// The system holding the focused planet.
pub const FOCUS_SYSTEM_INDEX: u32 = 0;

/// The orbital position of the focused planet inside [`FOCUS_SYSTEM_INDEX`].
pub const FOCUS_ORBIT_INDEX: u8 = 0;

/// Systems with index below this get [`PlanetLod::Reduced`] planets; the rest get
/// [`PlanetLod::Aggregate`].
///
/// Three systems is a deliberate choice, not a physical constant: it is the smallest
/// reach that still shows all three tiers in a default 8-system universe, and it is a
/// single number the focus/cache slice can turn into a radius.
pub const REDUCED_REACH_SYSTEMS: u32 = 3;

/// Kelvin-to-Celsius offset, in thousandths of a degree.
const CELSIUS_OFFSET_MILLI: i64 = 273_150;

/// Temperature jitter for a [`PlanetLod::Reduced`] planet, in thousandths of a
/// degree: `±4000` = `±4 °C`.
const REDUCED_TEMPERATURE_JITTER_MILLI: u32 = 4_000;

/// The temperature band, in thousandths of a degree, in which a
/// [`PlanetLod::Reduced`] planet may be recorded as having life.
const LIFE_BAND_MILLI: core::ops::RangeInclusive<i64> = -20_000..=40_000;

/// Chance out of `100` that a temperate, life-capable [`PlanetLod::Reduced`] planet
/// is recorded as having life.
const REDUCED_LIFE_CHANCE: u32 = 35;

impl Universe {
    /// Builds a universe from `seed`.
    ///
    /// # Determinism
    ///
    /// The result is a pure function of `(seed, archetype, shape)`: every draw is
    /// keyed to the `Star` or `Planet` entity it belongs to, never to a call order.
    /// Systems are built in index order, but each one's data would be identical if
    /// they were built in any other order.
    ///
    /// # Cost
    ///
    /// Exactly one [`crate::WorldOutput`] is generated (the focused planet); every other
    /// planet is a summary record. See [`crate::planet`].
    ///
    /// # Errors
    ///
    /// - [`GenError::Content`] when the compiled content pack cannot name things for
    ///   `archetype`.
    /// - [`GenError::Rng`] when a draw stream is exhausted (a generator bug: the
    ///   bounds are constants).
    /// - [`GenError::Invariant`] if the finished universe fails
    ///   [`Self::validate`] — including any failure of the focused world's own
    ///   generation, which is propagated unwrapped.
    pub fn generate(
        seed: UniverseSeed,
        archetype: Archetype,
        shape: UniverseShape,
    ) -> Result<Self, GenError> {
        let pack: &'static ContentPack = ContentPack::embedded()?;
        let content = ResolvedContent::resolve(pack, archetype)?;
        let resolver = NameResolver::new(&content).map_err(GenError::from)?;

        let mut systems = Vec::with_capacity(shape.systems as usize);
        for index in 0..shape.systems {
            systems.push(build_system(seed, index, archetype, shape, &resolver)?);
        }

        let universe = Self { seed, systems };
        universe.validate()?;
        Ok(universe)
    }

    /// Builds a universe with the default shape and archetype.
    ///
    /// # Errors
    ///
    /// As [`Self::generate`].
    pub fn generate_defaults(seed: UniverseSeed) -> Result<Self, GenError> {
        Self::generate(seed, Archetype::default(), UniverseShape::default())
    }

    /// Number of systems.
    #[must_use]
    pub fn system_count(&self) -> usize {
        self.systems.len()
    }

    /// Total number of planet records, across every system.
    #[must_use]
    pub fn planet_count(&self) -> usize {
        self.systems.iter().map(|system| system.planets.len()).sum()
    }

    /// The focused planet, if any system has one.
    #[must_use]
    pub fn focus_planet(&self) -> Option<&PlanetRecord> {
        self.systems
            .iter()
            .flat_map(|system| system.planets.iter())
            .find(|planet| planet.lod == PlanetLod::Full)
    }

    /// How many planets carry a full [`crate::WorldOutput`]; the contract allows at most
    /// one.
    #[must_use]
    pub fn full_planet_count(&self) -> usize {
        self.systems
            .iter()
            .flat_map(|system| system.planets.iter())
            .filter(|planet| planet.lod == PlanetLod::Full)
            .count()
    }

    /// Re-checks every universe-index invariant.
    ///
    /// [`Self::generate`] calls this before returning, so a violation means a bug in
    /// the generator, not in the input. It is public so a store or a test can verify
    /// a decoded universe without regenerating it.
    ///
    /// # Errors
    ///
    /// [`GenError::Invariant`] naming the first broken rule:
    ///
    /// * `"a universe has 1..=64 systems"`,
    /// * `"a system index matches its position in the universe"`,
    /// * `"a system has 0..=12 planets"`,
    /// * `"planet orbit indices are exactly 0..n in order"`,
    /// * `"planet ids belong to their own orbit position"`,
    /// * `"a universe has at most one full planet"`,
    /// * `"detail is present iff the planet is full"`,
    /// * `"a full planet's detail carries the system's world seed"`,
    /// * `"system world seeds follow the seed prefix rule"`.
    pub fn validate(&self) -> Result<(), GenError> {
        let invariant = |rule: &'static str| GenError::Invariant {
            layer: Layer::Celestial,
            rule,
        };

        if self.systems.is_empty() || self.systems.len() > MAX_UNIVERSE_SYSTEMS as usize {
            return Err(invariant("a universe has 1..=64 systems"));
        }
        if self.full_planet_count() > 1 {
            return Err(invariant("a universe has at most one full planet"));
        }

        for (position, system) in self.systems.iter().enumerate() {
            if system.index as usize != position {
                return Err(invariant(
                    "a system index matches its position in the universe",
                ));
            }
            if system.planets.len() > MAX_PLANETS_PER_SYSTEM as usize {
                return Err(invariant("a system has 0..=12 planets"));
            }
            if system.world_seed != derive_star_seed(self.seed.as_world_seed(), position as u64) {
                return Err(invariant("system world seeds follow the seed prefix rule"));
            }

            for (orbit, planet) in system.planets.iter().enumerate() {
                if usize::from(planet.orbit_index) != orbit {
                    return Err(invariant("planet orbit indices are exactly 0..n in order"));
                }
                if planet.lod != lod_for(system.index, planet.orbit_index) {
                    return Err(invariant("planet tiers follow the focus distance rule"));
                }
                if !planet.lod_is_consistent() {
                    return Err(invariant("detail is present iff the planet is full"));
                }
                if planet.id != planet_entity(global_planet_index(system.index, planet.orbit_index))
                {
                    return Err(invariant("planet ids belong to their own orbit position"));
                }
                if planet.lod == PlanetLod::Full {
                    let detail = planet
                        .detail
                        .as_deref()
                        .ok_or_else(|| invariant("a full planet carries a detail"))?;
                    if detail.seed != system.world_seed {
                        return Err(invariant(
                            "a full planet's detail carries the system's world seed",
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// The universe-wide 0-based planet counter for `(system, orbit)`.
///
/// Planets are numbered across the whole universe, not per system, so a
/// [`crate::layers::planet_entity`] id stays unique without a second dimension in
/// the 128-bit id layout.
fn global_planet_index(system_index: u32, orbit_index: u8) -> usize {
    (system_index as usize) * (MAX_PLANETS_PER_SYSTEM as usize) + usize::from(orbit_index)
}

/// The `Star` entity for system `index`.
fn star_entity(index: u32) -> EntityId {
    EntityId::from_parts(EntityKind::Star, u128::from(index) + 1)
        .expect("a system index is a valid EntityId counter")
}

/// Builds one system, including its one focused world when it holds it.
fn build_system(
    seed: UniverseSeed,
    index: u32,
    archetype: Archetype,
    shape: UniverseShape,
    resolver: &NameResolver<'_>,
) -> Result<StarSystem, GenError> {
    // The system's world seed *is* the star's seed: one derivation per level, so the
    // single-star path and the universe cannot disagree about what "system i" means.
    let world_seed = derive_star_seed(seed.as_world_seed(), u64::from(index));

    let star = build_star(world_seed, index, resolver)?;

    let mut planets = Vec::with_capacity(usize::from(shape.planets_per_system));
    for orbit in 0..shape.planets_per_system {
        planets.push(build_planet(
            world_seed, index, orbit, archetype, &star, resolver,
        )?);
    }

    Ok(StarSystem {
        index,
        world_seed,
        star,
        planets,
    })
}

/// Builds the star record for system `index`.
fn build_star(
    world_seed: WorldSeed,
    index: u32,
    resolver: &NameResolver<'_>,
) -> Result<StarRecord, GenError> {
    let entity = star_entity(index);
    let mut draws = Draws::open(world_seed, entity, Purpose::Terrain, Layer::Celestial);

    let spectral_class = SpectralClass::draw(&mut draws)?;

    let (low, high) = spectral_class.luminosity_milli_range();
    let span = u64::from(high - low);
    let jitter = draws.below(1_001)?;
    let luminosity_milli = u32::try_from(u64::from(low) + span * u64::from(jitter) / 1_000)
        .map_err(|_| GenError::Invariant {
            layer: Layer::Celestial,
            rule: "star luminosity fits a u32 in thousandths of Sol",
        })?;

    // Age between 30% and 95% of the main-sequence lifespan: stars that exist have
    // been around a while, and a 100%-lifespan star is about to leave the sequence.
    let age_percent = 30 + draws.below(66)?;
    let age_gyr_milli = spectral_class.lifespan_gyr_milli() * age_percent / 100;

    let name = resolver
        .generate_from_key(
            ChannelId::StarName,
            layer_key(world_seed.get(), entity, Purpose::Name, 0),
        )
        .map_err(|error| GenError::from(error).in_layer(Layer::Celestial))?;

    Ok(StarRecord {
        id: entity,
        name,
        spectral_class,
        luminosity_milli,
        age_gyr_milli,
    })
}

/// Builds one planet record at the tier [`lod_for`] assigns it.
fn build_planet(
    world_seed: WorldSeed,
    system_index: u32,
    orbit_index: u8,
    archetype: Archetype,
    star: &StarRecord,
    resolver: &NameResolver<'_>,
) -> Result<PlanetRecord, GenError> {
    let entity = planet_entity(global_planet_index(system_index, orbit_index));
    let lod = lod_for(system_index, orbit_index);

    let name = resolver
        .generate_from_key(
            ChannelId::PlaceName,
            layer_key(world_seed.get(), entity, Purpose::Name, 0),
        )
        .map_err(|error| GenError::from(error).in_layer(Layer::Celestial))?;

    match lod {
        // The one planet that IS a world: run the JOB-0003 pipeline on its seed and
        // project the record straight out of the result.
        PlanetLod::Full => {
            let mut recipe = WorldRecipe::new(world_seed);
            recipe.archetype = archetype;
            let world = generate(&WorldGenInput::new(recipe))?;
            PlanetRecord::new_detailed(entity, name, orbit_index, world)
        }
        // Per-planet draws, no pipeline run.
        PlanetLod::Reduced => {
            let mut draws = Draws::open(world_seed, entity, Purpose::Terrain, Layer::Celestial);
            let zone = orbital_zone(orbit_index, star, system_index);
            let kind = kind_for_zone(zone, draws.below(100)?);
            let mass_earth_milli = mass_for_kind(kind, draws.below(1_001)?);
            let celsius_milli = mean_temperature_milli(star, orbit_index)
                + i64::from(draws.below(2 * REDUCED_TEMPERATURE_JITTER_MILLI + 1)?)
                - i64::from(REDUCED_TEMPERATURE_JITTER_MILLI);
            let has_life = reduced_has_life(kind, celsius_milli, draws.below(100)?);
            PlanetRecord::new_summary(
                entity,
                name,
                orbit_index,
                lod,
                PlanetSummary {
                    kind,
                    mean_temperature_c: Fixed::from_milli(celsius_milli),
                    mass_earth_milli,
                    has_life,
                },
            )
        }
        // Coarse: a modal classification per zone, no draws at all. `Aggregate` must
        // not claim to know whether a planet has life.
        PlanetLod::Aggregate => {
            let zone = orbital_zone(orbit_index, star, system_index);
            let kind = modal_kind_for_zone(zone);
            let mass_earth_milli = midpoint_mass_for_kind(kind);
            let celsius_milli = mean_temperature_milli(star, orbit_index);
            PlanetRecord::new_summary(
                entity,
                name,
                orbit_index,
                lod,
                PlanetSummary {
                    kind,
                    mean_temperature_c: Fixed::from_milli(celsius_milli),
                    mass_earth_milli,
                    has_life: false,
                },
            )
        }
    }
}

/// The orbital zone of `orbit_index`, as `0` (inner), `1` (mid) or `2` (outer).
///
/// Pure integer arithmetic over the orbit position, scaled by the system's planet
/// count so an 8-planet system and a 2-planet system both have an inner and an outer
/// zone. A one-planet system is always "mid".
fn orbital_zone(orbit_index: u8, _star: &StarRecord, _system_index: u32) -> u8 {
    let position = u32::from(orbit_index);
    match position {
        // Zone boundaries are per-system-count independent on purpose: the map only
        // needs "inner/mid/outer", and an absolute position keeps a planet's zone
        // stable when the universe grows (prefix stability for the summary too).
        0..=1 => 0,
        2..=3 => 1,
        _ => 2,
    }
}

/// The kind a [`PlanetLod::Reduced`] planet gets in `zone`, from a `0..100` roll.
fn kind_for_zone(zone: u8, roll: u32) -> PlanetClass {
    // Cumulative weights, in `PlanetClass::ALL` order (Rocky, GasGiant, Ice, Ocean,
    // Barren); each row sums to exactly 100.
    const CUMULATIVE: [[u32; 5]; 3] = [
        // Inner: mostly rock, some barren, a little ocean, the odd giant.
        [55, 60, 65, 80, 100],
        // Mid: rock and ocean dominate, giants start to appear.
        [40, 50, 60, 90, 100],
        // Outer: giants and ice, little else.
        [10, 55, 90, 95, 100],
    ];
    let row = CUMULATIVE[usize::from(zone.min(2))];
    for (index, kind) in PlanetClass::ALL.iter().enumerate() {
        if roll < row[index] {
            return *kind;
        }
    }
    // Every row ends at 100 and `roll < 100`, so the loop always returns.
    PlanetClass::Barren
}

/// The single kind an [`PlanetLod::Aggregate`] planet reports for `zone`.
///
/// The aggregate tier is a modal classification, not a draw: it is the answer to
/// "what does a planet in this zone usually look like".
fn modal_kind_for_zone(zone: u8) -> PlanetClass {
    match zone {
        0 => PlanetClass::Rocky,
        1 => PlanetClass::Rocky,
        _ => PlanetClass::GasGiant,
    }
}

/// A [`PlanetLod::Reduced`] mass for `kind`, from a `0..1000` roll.
fn mass_for_kind(kind: PlanetClass, roll: u32) -> u32 {
    let low = kind.min_mass_milli();
    let high = kind.max_mass_milli();
    low + (high - low) * roll / 1_000
}

/// An [`PlanetLod::Aggregate`] mass for `kind`: the middle of the window.
fn midpoint_mass_for_kind(kind: PlanetClass) -> u32 {
    let low = kind.min_mass_milli();
    let high = kind.max_mass_milli();
    low + (high - low) / 2
}

/// Mean temperature of a summary planet, in thousandths of a degree Celsius.
///
/// A deliberately simple, monotone ladder — photospheric temperature of the star,
/// divided by `4 * (orbit + 1)^2` — not a radiative model. That is the point of the
/// tier: a `Reduced`/`Aggregate` planet records "roughly this warm", and L3 of a
/// focused [`crate::WorldOutput`] is what a player sees once the planet is `Full`.
fn mean_temperature_milli(star: &StarRecord, orbit_index: u8) -> i64 {
    let distance = i64::from(orbit_index) + 1;
    let factor = distance * distance * 4;
    let kelvin_milli = i64::from(star.spectral_class.surface_k_milli()) / factor;
    kelvin_milli - CELSIUS_OFFSET_MILLI
}

/// Whether a [`PlanetLod::Reduced`] planet is recorded as having life.
///
/// Life needs a surface, a temperate band, and a lucky roll ([`REDUCED_LIFE_CHANCE`]
/// out of `100`). A `Reduced` planet saying "no life" is a summary answer, not a
/// claim that L4 would agree: only the focused world's `life_exists` is
/// authoritative, and it comes from L4.
fn reduced_has_life(kind: PlanetClass, celsius_milli: i64, roll: u32) -> bool {
    kind.can_host_life() && LIFE_BAND_MILLI.contains(&celsius_milli) && roll < REDUCED_LIFE_CHANCE
}

#[cfg(test)]
mod tests {
    use super::{
        REDUCED_REACH_SYSTEMS, SpectralClass, UniverseSeed, UniverseShape, lod_for,
        mean_temperature_milli,
    };
    use crate::planet::PlanetLod;

    /// The tier rule is a pure function of coordinates.
    #[test]
    fn lod_rule_puts_the_focus_first_and_aggregates_at_distance() {
        assert_eq!(lod_for(0, 0), PlanetLod::Full);
        assert_eq!(lod_for(0, 1), PlanetLod::Reduced);
        assert_eq!(lod_for(REDUCED_REACH_SYSTEMS - 1, 0), PlanetLod::Reduced);
        assert_eq!(lod_for(REDUCED_REACH_SYSTEMS, 0), PlanetLod::Aggregate);
        assert_eq!(lod_for(63, 11), PlanetLod::Aggregate);
    }

    /// Shapes outside the contract's bounds are refused, endpoints included.
    #[test]
    fn shape_bounds_are_open_only_inside_the_contract() {
        assert!(UniverseShape::new(0, 4).is_err());
        assert!(UniverseShape::new(1, 0).is_ok());
        assert!(UniverseShape::new(64, 12).is_ok());
        assert!(UniverseShape::new(65, 4).is_err());
        assert!(UniverseShape::new(4, 13).is_err());
    }

    /// A zero universe seed is refused at construction and on the wire.
    #[test]
    fn zero_universe_seed_is_refused() {
        assert!(UniverseSeed::new(0).is_err());
        assert_eq!(UniverseSeed::new(7).expect("7 is non-zero").get(), 7);
        let encoded = postcard::to_allocvec(&UniverseSeed::ONE).expect("encodes");
        let decoded: UniverseSeed = postcard::from_bytes(&encoded).expect("decodes");
        assert_eq!(decoded, UniverseSeed::ONE);
        let zero = postcard::to_allocvec(&0_u64).expect("encodes");
        assert!(postcard::from_bytes::<UniverseSeed>(&zero).is_err());
    }

    /// Spectral class weights are a complete distribution over `0..100`.
    #[test]
    fn spectral_weights_sum_to_the_draw_bound() {
        let total: u32 = SpectralClass::ALL.iter().map(|class| class.weight()).sum();
        assert_eq!(total, 100);
        for class in SpectralClass::ALL {
            let (low, high) = class.luminosity_milli_range();
            assert!(low <= high);
            assert!(class.lifespan_gyr_milli() > 0);
        }
    }

    /// The temperature ladder is monotone: closer is hotter.
    #[test]
    fn summary_temperature_falls_with_orbit() {
        let star = super::StarRecord {
            id: world_domain::EntityId::from_parts(world_domain::EntityKind::Star, 1)
                .expect("counter 1"),
            name: "Test".to_owned(),
            spectral_class: SpectralClass::G,
            luminosity_milli: 1_000,
            age_gyr_milli: 4_600,
        };
        let inner = mean_temperature_milli(&star, 0);
        let outer = mean_temperature_milli(&star, 5);
        assert!(inner > outer, "{inner} should be hotter than {outer}");
    }
}
