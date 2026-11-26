//! CAP-015: the planet LOD data model — three tiers, one record, no UI-side dropping.
//!
//! # Why the generator, not the UI, decides what a planet carries
//!
//! A universe holds up to [`crate::universe::MAX_UNIVERSE_SYSTEMS`] systems and up to
//! [`crate::universe::MAX_PLANETS_PER_SYSTEM`] planets each. Generating a full
//! [`WorldOutput`] (L0..L6) for every one of them would be both a CPU budget failure
//! and an encoding failure: a stored universe would carry dozens of worlds nobody
//! looked at. The old studio did the opposite — it generated everything and let the
//! map view throw fields away — which is why "how much do we know about this planet"
//! was unanswerable from the data.
//!
//! This module makes that answer a field, [`PlanetRecord::lod`], with a closed set of
//! three tiers:
//!
//! | tier | what the generator computed | `detail` |
//! |---|---|---|
//! | [`PlanetLod::Full`] | the whole `WorldOutput` (L0..L6) | `Some(Box<WorldOutput>)` |
//! | [`PlanetLod::Reduced`] | per-planet draws: kind, mass, temperature, life | `None` |
//! | [`PlanetLod::Aggregate`] | a modal classification per orbital zone, no draws | `None` |
//!
//! # The invariant, in one sentence
//!
//! `detail.is_some()` **iff** `lod == PlanetLod::Full`. That is enforced by
//! construction ([`PlanetRecord::new_summary`] never takes a detail,
//! [`PlanetRecord::new_detailed`] always produces one) and re-checked by
//! [`crate::universe::Universe::validate`], so a UI can branch on `lod` alone and a
//! store can trust the `Option` without re-deriving the tier.
//!
//! # Relationship to `celestial::PlanetKind`
//!
//! L1 already has a detailed [`crate::layers::celestial::PlanetKind`] with eight
//! variants (`Terrestrial`, `IceGiant`, `Lava`, `Gaia`, ...). The universe index does
//! not need that resolution: a star map colours a dot. [`PlanetClass`] here is the
//! *coarse* classification used by the map, and [`PlanetClass::from_celestial`] is the
//! one documented projection from the detailed enum. Keeping two types is deliberate:
//! collapsing them would force the universe index to carry L1's vocabulary and make
//! every future L1 variant a breaking change for the map.
//!
//! # No floats in state
//!
//! Every stored quantity is an integer or [`Fixed`]. [`to_milli`] converts a `Fixed`
//! to thousandths with integer arithmetic only, so the projection from a generated
//! world into an index record cannot introduce a rounding difference between
//! platforms.

use serde::{Deserialize, Serialize};
use world_domain::EntityId;

use crate::error::GenError;
use crate::layers::celestial::PlanetKind as CelestialPlanetKind;
use crate::output::WorldOutput;
use crate::types::{Fixed, Layer};

/// How much of a planet the generator actually computed.
///
/// The discriminants are the tier order: `0` is the most detail, `2` the least.
/// Never renumber — [`PlanetLod::rank`] and the serde representation both use them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum PlanetLod {
    /// The focused planet: a complete [`WorldOutput`] travels in
    /// [`PlanetRecord::detail`].
    Full = 0,
    /// Per-planet draws, no world pipeline run.
    Reduced = 1,
    /// A modal classification per orbital zone; not even one RNG draw per planet.
    Aggregate = 2,
}

impl PlanetLod {
    /// Every tier, most detailed first.
    pub const ALL: [Self; 3] = [Self::Full, Self::Reduced, Self::Aggregate];

    /// Stable machine-readable name (`full`, `reduced`, `aggregate`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Reduced => "reduced",
            Self::Aggregate => "aggregate",
        }
    }

    /// The tier order: `0` for [`Self::Full`], `2` for [`Self::Aggregate`].
    #[must_use]
    pub const fn rank(self) -> u8 {
        self as u8
    }

    /// Whether a record of this tier must carry a [`PlanetRecord::detail`].
    ///
    /// This is the whole LOD contract as one predicate: [`Self::Full`] carries one,
    /// the other two must not.
    #[must_use]
    pub const fn carries_detail(self) -> bool {
        matches!(self, Self::Full)
    }
}

/// The coarse planet classification used by the universe index.
///
/// See the module docs for why this is not
/// [`crate::layers::celestial::PlanetKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanetClass {
    /// Solid, mostly rock and metal.
    Rocky,
    /// Hydrogen/helium envelope, no surface.
    GasGiant,
    /// Volatile-dominated, frozen or icy.
    Ice,
    /// Liquid-water dominated surface.
    Ocean,
    /// Airless or near-airless rock.
    Barren,
}

impl PlanetClass {
    /// Every kind, in the order the map legend lists them.
    pub const ALL: [Self; 5] = [
        Self::Rocky,
        Self::GasGiant,
        Self::Ice,
        Self::Ocean,
        Self::Barren,
    ];

    /// Stable machine-readable name (`rocky`, `gas_giant`, ...).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rocky => "rocky",
            Self::GasGiant => "gas_giant",
            Self::Ice => "ice",
            Self::Ocean => "ocean",
            Self::Barren => "barren",
        }
    }

    /// Projects L1's detailed kind down to the map's coarse kind.
    ///
    /// The mapping is total and documented per variant:
    ///
    /// * `Terrestrial`, `Desert`, `Lava`, `Gaia` → [`Self::Rocky`] (a solid surface
    ///   with an atmosphere; the map does not distinguish "temperate" from "molten",
    ///   the full record does),
    /// * `GasGiant`, `IceGiant` → [`Self::GasGiant`],
    /// * `Ocean` → [`Self::Ocean`],
    /// * `Ice` → [`Self::Ice`].
    #[must_use]
    pub const fn from_celestial(kind: CelestialPlanetKind) -> Self {
        match kind {
            CelestialPlanetKind::Terrestrial
            | CelestialPlanetKind::Desert
            | CelestialPlanetKind::Lava
            | CelestialPlanetKind::Gaia => Self::Rocky,
            CelestialPlanetKind::GasGiant | CelestialPlanetKind::IceGiant => Self::GasGiant,
            CelestialPlanetKind::Ocean => Self::Ocean,
            CelestialPlanetKind::Ice => Self::Ice,
        }
    }

    /// Lowest plausible mass for this kind, in thousandths of an Earth mass.
    ///
    /// Used only by the [`PlanetLod::Reduced`] and [`PlanetLod::Aggregate`] summary
    /// paths: a [`PlanetLod::Full`] planet takes its mass from the generated world
    /// instead, so these bounds never overwrite a real value.
    #[must_use]
    pub const fn min_mass_milli(self) -> u32 {
        match self {
            Self::Rocky => 200,
            Self::GasGiant => 50_000,
            Self::Ice => 3_000,
            Self::Ocean => 500,
            Self::Barren => 50,
        }
    }

    /// Highest plausible mass for this kind, in thousandths of an Earth mass.
    #[must_use]
    pub const fn max_mass_milli(self) -> u32 {
        match self {
            Self::Rocky => 1_800,
            Self::GasGiant => 400_000,
            Self::Ice => 20_000,
            Self::Ocean => 2_500,
            Self::Barren => 500,
        }
    }

    /// Whether a planet of this kind can support life at all.
    ///
    /// A gas giant and an airless rock cannot, at any temperature; this is used by
    /// the [`PlanetLod::Reduced`] life rule.
    #[must_use]
    pub const fn can_host_life(self) -> bool {
        matches!(self, Self::Rocky | Self::Ocean)
    }
}

/// The physical facts a summary record states, bundled.
///
/// Grouping them keeps [`PlanetRecord::new_summary`] to a readable arity and makes
/// the four values a summary may claim visible in one place. A
/// [`PlanetLod::Full`] planet does not take one of these: it derives all four from
/// its [`WorldOutput`], so the summary and the detail cannot drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanetSummary {
    /// The map's coarse classification.
    pub kind: PlanetClass,
    /// Mean surface temperature, in degrees Celsius.
    pub mean_temperature_c: Fixed,
    /// Mass in thousandths of an Earth mass.
    pub mass_earth_milli: u32,
    /// Whether the planet has a biosphere.
    pub has_life: bool,
}

/// One planet in the universe index.
///
/// The record is the *summary*; [`Self::detail`] is the full world, and only a
/// [`PlanetLod::Full`] planet has one. `orbit_index` is the 0-based position in its
/// system and is unique per system (checked by
/// [`crate::universe::Universe::validate`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanetRecord {
    /// Stable identity, unique across the universe.
    pub id: EntityId,
    /// Display name, drawn from [`world_content::ChannelId::PlaceName`].
    pub name: String,
    /// 0-based orbital position inside its system.
    pub orbit_index: u8,
    /// How much the generator computed for this planet.
    pub lod: PlanetLod,
    /// The map's coarse classification.
    pub kind: PlanetClass,
    /// Mean surface temperature, in degrees Celsius.
    pub mean_temperature_c: Fixed,
    /// Mass in thousandths of an Earth mass.
    pub mass_earth_milli: u32,
    /// Whether the planet has a biosphere. Always `false` at
    /// [`PlanetLod::Aggregate`], where the generator has not looked.
    pub has_life: bool,
    /// The complete world. `Some` iff [`Self::lod`] is [`PlanetLod::Full`].
    pub detail: Option<Box<WorldOutput>>,
}

impl PlanetRecord {
    /// A summary record ([`PlanetLod::Reduced`] or [`PlanetLod::Aggregate`]).
    ///
    /// Takes no [`WorldOutput`] by design: this constructor *cannot* produce a
    /// record with a detail, so the LOD invariant cannot be broken from the summary
    /// path.
    ///
    /// # Errors
    ///
    /// [`GenError::Invariant`] when `lod` is [`PlanetLod::Full`]: a full planet
    /// without a detail is exactly the state the model forbids, so it is refused
    /// instead of being written with `detail: None`.
    pub fn new_summary(
        id: EntityId,
        name: String,
        orbit_index: u8,
        lod: PlanetLod,
        summary: PlanetSummary,
    ) -> Result<Self, GenError> {
        if lod.carries_detail() {
            return Err(GenError::Invariant {
                layer: Layer::Celestial,
                rule: "a full planet is built from its detail, never as a summary",
            });
        }
        Ok(Self {
            id,
            name,
            orbit_index,
            lod,
            kind: summary.kind,
            mean_temperature_c: summary.mean_temperature_c,
            mass_earth_milli: summary.mass_earth_milli,
            has_life: summary.has_life,
            detail: None,
        })
    }

    /// A [`PlanetLod::Full`] record, projected from the world it carries.
    ///
    /// The summary fields are *derived from* `detail` rather than passed in
    /// alongside it, so the two views of the same planet cannot disagree: a caller
    /// cannot describe a gas giant while handing over an ocean world.
    ///
    /// # Errors
    ///
    /// [`GenError::Invariant`] when the world has no primary planet (L1 always
    /// produces one, so this means the pipeline and this projection disagree), and
    /// [`GenError::Quantise`] if a temperature conversion leaves the Q20 range.
    pub fn new_detailed(
        id: EntityId,
        name: String,
        orbit_index: u8,
        detail: WorldOutput,
    ) -> Result<Self, GenError> {
        let planet = detail.primary_planet().ok_or(GenError::Invariant {
            layer: Layer::Celestial,
            rule: "a generated world always has a primary planet for its full record",
        })?;
        Ok(Self {
            id,
            name,
            orbit_index,
            lod: PlanetLod::Full,
            kind: PlanetClass::from_celestial(planet.kind),
            mean_temperature_c: planet.mean_temperature_c,
            mass_earth_milli: to_milli_u32(planet.mass_earth),
            has_life: planet.life_exists,
            detail: Some(Box::new(detail)),
        })
    }

    /// The full world, if this planet is [`PlanetLod::Full`].
    #[must_use]
    pub fn detail(&self) -> Option<&WorldOutput> {
        self.detail.as_deref()
    }

    /// Whether the record satisfies the LOD invariant on its own.
    ///
    /// `detail.is_some()` must equal `lod.carries_detail()`. Kept as a method (not
    /// only as a [`crate::universe::Universe::validate`] check) so a test can point
    /// at one planet.
    #[must_use]
    pub fn lod_is_consistent(&self) -> bool {
        self.detail.is_some() == self.lod.carries_detail()
    }
}

/// Converts a [`Fixed`] value to thousandths, integer-only.
///
/// The arithmetic is `raw * 1000 / 2^20` in `i128`, with half of the divisor added
/// first so the result rounds to nearest (an exact `.5` rounds upward). No `f64`
/// appears anywhere in the conversion: a projection that went through floating point
/// could differ by one thousandth between targets, and this projection feeds stored
/// index fields.
#[must_use]
pub fn to_milli(value: Fixed) -> i64 {
    let raw = i128::from(value.raw()) * 1000;
    let half = 1_i128 << (world_math::SCALE_BITS - 1);
    let scaled = (raw + half) >> world_math::SCALE_BITS;
    // `i64::MAX * 1000 / 2^20` is far inside `i64`, so the cast cannot truncate.
    i64::try_from(scaled).unwrap_or(i64::MAX)
}

/// Converts a [`Fixed`] value to thousandths, saturating at the `u32` range.
///
/// Used for masses and other non-negative index fields; a negative value collapses
/// to `0` rather than wrapping, because a negative mass is a generator bug that the
/// index should record as "unknown" instead of "4 billion Earth masses".
#[must_use]
pub fn to_milli_u32(value: Fixed) -> u32 {
    u32::try_from(to_milli(value)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{PlanetClass, PlanetLod, to_milli, to_milli_u32};
    use crate::types::Fixed;

    /// The tier order is part of the wire contract (discriminants 0, 1, 2).
    #[test]
    fn lod_ranks_are_full_reduced_aggregate() {
        assert_eq!(PlanetLod::Full.rank(), 0);
        assert_eq!(PlanetLod::Reduced.rank(), 1);
        assert_eq!(PlanetLod::Aggregate.rank(), 2);
        assert_eq!(PlanetLod::ALL.len(), 3);
        assert_eq!(PlanetLod::Full.as_str(), "full");
        assert_eq!(PlanetLod::Reduced.as_str(), "reduced");
        assert_eq!(PlanetLod::Aggregate.as_str(), "aggregate");
    }

    /// Only `Full` may carry a detail.
    #[test]
    fn only_full_carries_a_detail() {
        assert!(PlanetLod::Full.carries_detail());
        assert!(!PlanetLod::Reduced.carries_detail());
        assert!(!PlanetLod::Aggregate.carries_detail());
    }

    /// The Fixed → thousandths projection is exact for the values the index uses.
    #[test]
    fn fixed_converts_to_thousandths_without_floats() {
        assert_eq!(to_milli(Fixed::ZERO), 0);
        assert_eq!(to_milli(Fixed::ONE), 1000);
        assert_eq!(to_milli(Fixed::from_milli(2500)), 2500);
        assert_eq!(to_milli(Fixed::from_milli(1)), 1);
        assert_eq!(to_milli(Fixed::from_milli(-1500)), -1500);
        assert_eq!(to_milli_u32(Fixed::from_milli(-1)), 0);
        assert_eq!(to_milli_u32(Fixed::from_whole(1)), 1000);
    }

    /// Every coarse kind has a machine id and a non-empty mass window.
    #[test]
    fn planet_kinds_are_total_and_ordered() {
        for kind in PlanetClass::ALL {
            assert!(!kind.as_str().is_empty());
            assert!(kind.min_mass_milli() < kind.max_mass_milli());
        }
        assert_eq!(PlanetClass::ALL.len(), 5);
    }
}
