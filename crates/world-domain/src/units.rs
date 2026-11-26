//! Fixed-point physical units and the single quantisation rule
//! (`docs/05-domain-runtime-contracts.md` §2.3).
//!
//! Authoritative state never holds a float. Simulation systems may compute with `f64`
//! internally, but a value entering `WorldState` must be quantised through the helpers in
//! this module, so there is exactly one rounding rule in the codebase.
//!
//! # Quantisation rule (the single rule)
//!
//! 1. Reject `NaN` and `±Infinity` ([`require_finite`]).
//! 2. Multiply by the unit scale (`scale > 0`, in the unit's smallest representable
//!    quantity) and reject a product that is no longer finite.
//! 3. Round with [`f64::round`], that is half away from zero, in the scaled binary
//!    value.
//! 4. Reject a result outside the target integer range; never clamp, never wrap.
//!
//! Step 3 operates on the *binary* product, not on a decimal expansion. `1.005` is not
//! representable in binary, so `CentiCelsius::from_celsius(1.005)` yields `100`, not
//! `101`. This is deterministic: the same `f64` input always produces the same unit
//! value on every platform, which is what the replay guarantee needs. Do not compare a
//! quantised value against a differently-computed decimal expectation.
//!
//! # Negatives and overflow
//!
//! Units are signed where the physical quantity is signed and are documented per type.
//! All arithmetic is checked: overflow returns `None` and never wraps. Range policies
//! (a ledger must not go negative, a mass must not be negative) belong to the owning
//! domain system, not to the unit type, which would otherwise have to know about every
//! aggregate that uses it.

use crate::DomainError;

/// Reject a value that is `NaN` or infinite.
///
/// # Errors
///
/// Returns [`DomainError::NonFiniteFloat`] for `NaN` and both infinities.
pub fn require_finite(value: f64) -> Result<f64, DomainError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(DomainError::NonFiniteFloat { value })
    }
}

/// `i64::MIN` as `f64` (`-2^63`, exactly representable).
const I64_MIN_F64: f64 = -9_223_372_036_854_775_808.0;
/// `2^63` as `f64`: the exclusive upper bound of `i64`, because `i64::MAX` is not exactly
/// representable as an `f64`.
const I64_MAX_EXCLUSIVE_F64: f64 = 9_223_372_036_854_775_808.0;

fn checked_scale(scale: i64) -> Result<f64, DomainError> {
    if scale <= 0 {
        return Err(DomainError::InvalidScale { scale });
    }
    Ok(scale as f64)
}

/// Quantise a non-finite-safe `f64` into an `i64` fixed-point value.
///
/// `scale` is how many smallest units make one whole unit (for example `100` for
/// centimetres per metre). See the module documentation for the exact rule.
///
/// # Errors
///
/// - [`DomainError::NonFiniteFloat`] if `value` is `NaN` or infinite;
/// - [`DomainError::InvalidScale`] if `scale <= 0`;
/// - [`DomainError::OutOfRange`] if the scaled value overflows `f64` or the `i64` range.
pub fn quantize_scaled_i64(value: f64, scale: i64, unit: &'static str) -> Result<i64, DomainError> {
    let scale = checked_scale(scale)?;
    let value = require_finite(value)?;
    let scaled = value * scale;
    if !scaled.is_finite() {
        return Err(DomainError::OutOfRange {
            value: scaled,
            unit,
        });
    }
    let rounded = scaled.round();
    if !(I64_MIN_F64..I64_MAX_EXCLUSIVE_F64).contains(&rounded) {
        return Err(DomainError::OutOfRange {
            value: rounded,
            unit,
        });
    }
    // `rounded` is an integer-valued f64 inside the i64 range, so the cast is exact.
    Ok(rounded as i64)
}

/// Quantise a non-finite-safe `f64` into an `i32` fixed-point value.
///
/// Same rule as [`quantize_scaled_i64`]; `i32` bounds are inclusive because
/// `i32::MIN` and `i32::MAX` are exactly representable as `f64`.
///
/// # Errors
///
/// Same as [`quantize_scaled_i64`].
pub fn quantize_scaled_i32(value: f64, scale: i64, unit: &'static str) -> Result<i32, DomainError> {
    let scale = checked_scale(scale)?;
    let value = require_finite(value)?;
    let scaled = value * scale;
    if !scaled.is_finite() {
        return Err(DomainError::OutOfRange {
            value: scaled,
            unit,
        });
    }
    let rounded = scaled.round();
    let min = f64::from(i32::MIN);
    let max = f64::from(i32::MAX);
    if !(min..=max).contains(&rounded) {
        return Err(DomainError::OutOfRange {
            value: rounded,
            unit,
        });
    }
    // `rounded` is an integer-valued f64 inside the i32 range, so the cast is exact.
    Ok(rounded as i32)
}

signed_unit! {
    /// An amount of money in the smallest currency unit (for example cents).
    ///
    /// Never use floating point for money. Negative amounts are representable because
    /// debt, refunds and corrections are real; whether an account may go negative is a
    /// domain policy.
    pub struct Money(i64),
}

signed_unit! {
    /// A mass in grams.
    pub struct Grams(i64),
}

signed_unit! {
    /// A distance in metres.
    pub struct Meters(i64),
}

signed_unit! {
    /// A water depth in micrometres.
    ///
    /// This is the authoritative depth unit for the hydrological core: 0.1 mm is 100 µm, so
    /// the calibrated 58.8 mm runoff depth is exactly representable. Reports convert to
    /// [`Millimetres`]; authoritative state never uses a float depth.
    pub struct Micrometres(i64),
}

signed_unit! {
    /// A water depth in millimetres, for reports.
    ///
    /// One `Millimetres` is one whole millimetre; use [`Micrometres`] when sub-millimetre
    /// precision matters (for example 58.8 mm).
    pub struct Millimetres(i64),
}

signed_unit! {
    /// An area in square metres.
    pub struct SquareMetres(i64),
}

signed_unit! {
    /// A volume in millilitres.
    ///
    /// Millilitres are the authoritative water volume because `1 µm × 1 m² = 1 mL` exactly;
    /// litres and cubic metres are report units.
    pub struct Millilitres(i64),
}

signed_unit! {
    /// A volume in litres, for reports.
    pub struct Litres(i64),
}

signed_unit! {
    /// A volume in cubic metres, for reports and budgets.
    pub struct CubicMetres(i64),
}

signed_unit! {
    /// A temperature in hundredths of a degree Celsius.
    pub struct CentiCelsius(i32),
}

signed_unit! {
    /// A probability or fraction in hundredths of a percent (1 basis point = 0.01%).
    pub struct BasisPoints(i32),
}

impl Money {
    /// How many smallest currency units make one whole currency unit.
    ///
    /// One: `Money` already counts the smallest unit.
    pub const SCALE: i64 = 1;

    /// Quantise a `f64` count of smallest currency units.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_minor_units(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::SCALE, "Money").map(Self)
    }
}

impl Grams {
    /// How many grams make one gram: one, `Grams` already counts grams.
    pub const SCALE: i64 = 1;

    /// Quantise a `f64` mass in grams.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_grams(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::SCALE, "Grams").map(Self)
    }
}

impl Meters {
    /// How many metres make one metre: one, `Meters` already counts whole metres.
    ///
    /// Metre resolution is deliberate: sub-metre positions are projection detail, not
    /// authoritative state, and a coarser unit keeps replay hashes stable.
    pub const SCALE: i64 = 1;

    /// Quantise a `f64` distance in metres to whole metres.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_meters(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::SCALE, "Meters").map(Self)
    }
}

impl Micrometres {
    /// How many micrometres make one millimetre.
    pub const PER_MILLIMETRE: i64 = 1_000;

    /// How many micrometres make one metre.
    pub const PER_METRE: i64 = 1_000_000;

    /// Quantise a `f64` depth in millimetres to whole micrometres.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`]. `58.8` mm becomes `58_800` µm.
    pub fn from_millimetres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::PER_MILLIMETRE, "Micrometres").map(Self)
    }

    /// Quantise a `f64` depth in micrometres.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_micrometres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "Micrometres").map(Self)
    }

    /// Convert to a whole-millimetre report value, rounding half away from zero.
    ///
    /// Returns `None` only when the result would overflow `i64`; the input range makes
    /// that practically unreachable, but the checked path keeps the rule uniform.
    #[must_use]
    pub const fn to_millimetres_rounded(self) -> Option<Millimetres> {
        let quotient = self.0 / Self::PER_MILLIMETRE;
        let remainder = self.0 % Self::PER_MILLIMETRE;
        let rounded = if remainder.abs() >= Self::PER_MILLIMETRE / 2 {
            if self.0 >= 0 {
                quotient + 1
            } else {
                quotient - 1
            }
        } else {
            quotient
        };
        Some(Millimetres(rounded))
    }
}

impl Millimetres {
    /// Quantise a `f64` depth in millimetres to whole millimetres.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_millimetres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "Millimetres").map(Self)
    }
}

impl SquareMetres {
    /// How many square metres make one hectare.
    pub const PER_HECTARE: i64 = 10_000;

    /// Quantise a `f64` area in square metres to whole square metres.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_square_metres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "SquareMetres").map(Self)
    }

    /// Quantise a `f64` area in hectares to whole square metres.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_hectares(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::PER_HECTARE, "SquareMetres").map(Self)
    }
}

impl Millilitres {
    /// How many millilitres make one litre.
    pub const PER_LITRE: i64 = 1_000;

    /// How many millilitres make one cubic metre.
    pub const PER_CUBIC_METRE: i64 = 1_000_000;

    /// Quantise a `f64` volume in millilitres.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_millilitres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "Millilitres").map(Self)
    }

    /// The exact volume of a depth over an area: `1 µm × 1 m² = 1 mL`.
    ///
    /// Returns `None` for a negative depth or area, or when the product overflows `i64`.
    #[must_use]
    pub fn from_depth_and_area(depth: Micrometres, area: SquareMetres) -> Option<Self> {
        if depth.get() < 0 || area.get() < 0 {
            return None;
        }
        let product = i128::from(depth.get()).checked_mul(i128::from(area.get()))?;
        let millilitres = i64::try_from(product).ok()?;
        Some(Self(millilitres))
    }

    /// Convert to whole litres, rounding half away from zero.
    #[must_use]
    pub const fn to_litres_rounded(self) -> Option<Litres> {
        match round_ratio(self.0, Self::PER_LITRE) {
            Some(value) => Some(Litres(value)),
            None => None,
        }
    }

    /// Convert to whole cubic metres, rounding half away from zero.
    #[must_use]
    pub const fn to_cubic_metres_rounded(self) -> Option<CubicMetres> {
        match round_ratio(self.0, Self::PER_CUBIC_METRE) {
            Some(value) => Some(CubicMetres(value)),
            None => None,
        }
    }
}

impl Litres {
    /// How many litres make one cubic metre.
    pub const PER_CUBIC_METRE: i64 = 1_000;

    /// Quantise a `f64` volume in litres.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_litres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "Litres").map(Self)
    }

    /// Convert to whole cubic metres, rounding half away from zero.
    #[must_use]
    pub const fn to_cubic_metres_rounded(self) -> Option<CubicMetres> {
        match round_ratio(self.0, Self::PER_CUBIC_METRE) {
            Some(value) => Some(CubicMetres(value)),
            None => None,
        }
    }
}

impl CubicMetres {
    /// Quantise a `f64` volume in cubic metres.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i64`].
    pub fn from_cubic_metres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "CubicMetres").map(Self)
    }
}

/// Divide an integer by a positive scale, rounding half away from zero, without relying
/// on `f64`.
const fn round_ratio(value: i64, scale: i64) -> Option<i64> {
    if scale <= 0 {
        return None;
    }
    let quotient = value / scale;
    let remainder = value % scale;
    let half = scale / 2;
    if remainder.abs() >= half {
        if value >= 0 {
            quotient.checked_add(1)
        } else {
            quotient.checked_sub(1)
        }
    } else {
        Some(quotient)
    }
}

impl CentiCelsius {
    /// How many hundredths of a degree make one degree.
    pub const SCALE: i64 = 100;

    /// Absolute zero in hundredths of a degree Celsius (`-273.15 °C`).
    ///
    /// Provided as a constant only: values below it are physically meaningless, but
    /// rejecting them is a domain check performed by the owning system. The unit type
    /// deliberately does not encode that policy, because imported or generated data is
    /// validated at the boundary where the rejection can be reported with context.
    pub const ABSOLUTE_ZERO: Self = Self(-27_315);

    /// Quantise a `f64` temperature in degrees Celsius.
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i32`].
    pub fn from_celsius(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i32(value, Self::SCALE, "CentiCelsius").map(Self)
    }
}

impl BasisPoints {
    /// How many basis points make one whole unit (100%).
    pub const SCALE: i64 = 10_000;

    /// One hundred percent.
    pub const HUNDRED_PERCENT: Self = Self(10_000);

    /// Quantise a `f64` ratio in `0.0..=1.0` into basis points (`0.5` -> `5000`).
    ///
    /// # Errors
    ///
    /// See [`quantize_scaled_i32`]. A ratio outside `0.0..=1.0` is *not* rejected here:
    /// leverage and over-subscription are real, and the owning domain decides the range.
    pub fn from_ratio(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i32(value, Self::SCALE, "BasisPoints").map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_arithmetic_is_checked_at_the_boundaries() {
        assert_eq!(
            Money::new(1).checked_add(Money::new(2)),
            Some(Money::new(3))
        );
        assert_eq!(
            Money::new(i64::MAX).checked_add(Money::new(1)),
            None,
            "addition must not wrap"
        );
        assert_eq!(
            Money::new(i64::MIN).checked_sub(Money::new(1)),
            None,
            "subtraction must not wrap"
        );
        assert_eq!(
            Money::new(i64::MIN).checked_neg(),
            None,
            "i64::MIN has no positive counterpart"
        );
        assert_eq!(
            Money::new(i64::MAX).checked_mul(2),
            None,
            "multiplication must not wrap"
        );
        assert_eq!(Money::new(-3).checked_mul(3), Some(Money::new(-9)));
        assert_eq!(Grams::new(0), Grams::ZERO);
        assert_eq!(Meters::new(-5).checked_neg(), Some(Meters::new(5)));
        assert_eq!(
            CentiCelsius::new(i32::MIN).checked_neg(),
            None,
            "i32::MIN has no positive counterpart"
        );
        assert_eq!(
            CentiCelsius::new(i32::MAX).checked_add(CentiCelsius::new(1)),
            None
        );
        assert_eq!(
            BasisPoints::new(-1).checked_mul(2),
            Some(BasisPoints::new(-2))
        );
        assert_eq!(BasisPoints::HUNDRED_PERCENT.get(), 10_000);
    }

    #[test]
    fn units_are_transparent_in_serialization() {
        assert_eq!(serde_json::to_string(&Money::new(42)).expect("json"), "42");
        assert_eq!(
            serde_json::from_str::<Grams>("-7").expect("json"),
            Grams::new(-7)
        );
        assert_eq!(
            serde_json::to_string(&BasisPoints::new(5000)).expect("json"),
            "5000"
        );
        assert!(
            serde_json::from_str::<Money>("1.5").is_err(),
            "a float must not deserialize into a unit: units only accept integers"
        );
    }

    #[test]
    fn non_finite_floats_are_rejected() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                require_finite(value),
                Err(DomainError::NonFiniteFloat { .. })
            ));
            assert!(matches!(
                quantize_scaled_i64(value, 1, "Money"),
                Err(DomainError::NonFiniteFloat { .. })
            ));
            assert!(matches!(
                quantize_scaled_i32(value, 100, "CentiCelsius"),
                Err(DomainError::NonFiniteFloat { .. })
            ));
        }
        assert!(require_finite(0.0).is_ok());
        assert!(require_finite(f64::MIN).is_ok());
    }

    #[test]
    fn non_positive_scales_are_rejected() {
        assert!(matches!(
            quantize_scaled_i64(1.0, 0, "Money"),
            Err(DomainError::InvalidScale { scale: 0 })
        ));
        assert!(matches!(
            quantize_scaled_i32(1.0, -100, "BasisPoints"),
            Err(DomainError::InvalidScale { scale: -100 })
        ));
    }

    #[test]
    fn quantisation_rounds_half_away_from_zero() {
        assert_eq!(quantize_scaled_i64(0.5, 1, "Money"), Ok(1));
        assert_eq!(quantize_scaled_i64(-0.5, 1, "Money"), Ok(-1));
        assert_eq!(quantize_scaled_i64(2.5, 1, "Money"), Ok(3));
        assert_eq!(quantize_scaled_i64(-2.5, 1, "Money"), Ok(-3));
        assert_eq!(quantize_scaled_i64(2.4, 1, "Money"), Ok(2));
        assert_eq!(quantize_scaled_i64(-2.4, 1, "Money"), Ok(-2));
        assert_eq!(
            CentiCelsius::from_celsius(21.006),
            Ok(CentiCelsius::new(2101))
        );
        assert_eq!(
            CentiCelsius::from_celsius(-0.005),
            Ok(CentiCelsius::new(-1))
        );
    }

    #[test]
    fn quantisation_documents_binary_representation_effects() {
        // 1.005 is stored as slightly less than 1.005, so the scaled product rounds down.
        // The rule is applied to the binary value on purpose; this test pins the outcome.
        assert_eq!(
            CentiCelsius::from_celsius(1.005),
            Ok(CentiCelsius::new(100))
        );
        assert_eq!(Meters::from_meters(0.5), Ok(Meters::new(1)));
        assert_eq!(Meters::from_meters(0.499), Ok(Meters::new(0)));
        assert_eq!(Meters::from_meters(-0.5), Ok(Meters::new(-1)));
    }

    #[test]
    fn quantisation_round_trips_at_the_boundaries() {
        for value in [0.0f64, 1.0, -1.0, 1_000_000.0, -1_000_000.0] {
            let money = Money::from_minor_units(value).expect("in range");
            assert!((money.get() as f64 - value).abs() < f64::EPSILON);
            let grams = Grams::from_grams(value).expect("in range");
            assert!((grams.get() as f64 - value).abs() < f64::EPSILON);
        }
        assert_eq!(
            Money::from_minor_units(I64_MAX_EXCLUSIVE_F64),
            Err(DomainError::OutOfRange {
                value: I64_MAX_EXCLUSIVE_F64,
                unit: "Money"
            })
        );
        assert_eq!(
            Money::from_minor_units(I64_MIN_F64),
            Ok(Money::new(i64::MIN))
        );
        assert!(matches!(
            Money::from_minor_units(I64_MAX_EXCLUSIVE_F64 * 2.0),
            Err(DomainError::OutOfRange { .. })
        ));

        // i32 bounds are exactly representable, so both ends are inclusive.
        assert_eq!(
            quantize_scaled_i32(f64::from(i32::MAX), 1, "CentiCelsius"),
            Ok(i32::MAX)
        );
        assert_eq!(
            quantize_scaled_i32(f64::from(i32::MIN), 1, "CentiCelsius"),
            Ok(i32::MIN)
        );
        assert!(matches!(
            quantize_scaled_i32(f64::from(i32::MAX) + 1.0, 1, "CentiCelsius"),
            Err(DomainError::OutOfRange { .. })
        ));
        assert!(matches!(
            quantize_scaled_i32(f64::from(i32::MIN) - 1.0, 1, "CentiCelsius"),
            Err(DomainError::OutOfRange { .. })
        ));
    }

    #[test]
    fn quantisation_rejects_scaled_overflow() {
        assert!(matches!(
            quantize_scaled_i64(f64::MAX, 2, "Money"),
            Err(DomainError::OutOfRange { .. })
        ));
        assert!(matches!(
            quantize_scaled_i32(f64::MAX, 100, "BasisPoints"),
            Err(DomainError::OutOfRange { .. })
        ));
    }

    #[test]
    fn basis_points_and_temperatures_use_their_documented_scales() {
        assert_eq!(BasisPoints::from_ratio(0.5), Ok(BasisPoints::new(5_000)));
        assert_eq!(
            BasisPoints::from_ratio(1.0),
            Ok(BasisPoints::HUNDRED_PERCENT)
        );
        assert_eq!(BasisPoints::from_ratio(0.0), Ok(BasisPoints::ZERO));
        assert_eq!(BasisPoints::from_ratio(-0.25), Ok(BasisPoints::new(-2_500)));
        assert_eq!(CentiCelsius::ABSOLUTE_ZERO.get(), -27_315);
        assert_eq!(
            CentiCelsius::from_celsius(-273.15),
            Ok(CentiCelsius::ABSOLUTE_ZERO)
        );
        assert_eq!(Money::SCALE, 1);
        assert_eq!(Grams::SCALE, 1);
        assert_eq!(Meters::SCALE, 1);
        assert_eq!(CentiCelsius::SCALE, 100);
        assert_eq!(BasisPoints::SCALE, 10_000);
    }

    #[test]
    fn water_depths_keep_sub_millimetre_precision() {
        assert_eq!(
            Micrometres::from_millimetres(58.8),
            Ok(Micrometres::new(58_800)),
            "the calibrated 58.8 mm runoff depth must survive quantisation"
        );
        assert_eq!(
            Micrometres::new(58_800).to_millimetres_rounded(),
            Some(Millimetres::new(59)),
            "reports round half away from zero"
        );
        assert_eq!(
            Micrometres::new(58_400).to_millimetres_rounded(),
            Some(Millimetres::new(58))
        );
        assert_eq!(
            Micrometres::new(-500).to_millimetres_rounded(),
            Some(Millimetres::new(-1))
        );
    }

    #[test]
    fn water_volume_is_exact_at_one_micrometre_over_one_square_metre() {
        assert_eq!(
            Millilitres::from_depth_and_area(Micrometres::new(1), SquareMetres::new(1)),
            Some(Millilitres::new(1))
        );
        assert_eq!(
            Millilitres::from_depth_and_area(
                Micrometres::from_millimetres(80.0).expect("80 mm"),
                SquareMetres::from_hectares(1_000.0).expect("10 km2")
            ),
            Some(Millilitres::new(800_000_000_000)),
            "80 mm over 10 km2 is 800,000 m3"
        );
        assert_eq!(
            Millilitres::new(800_000_000_000).to_litres_rounded(),
            Some(Litres::new(800_000_000))
        );
        assert_eq!(
            Millilitres::new(800_000_000_000).to_cubic_metres_rounded(),
            Some(CubicMetres::new(800_000))
        );
        assert_eq!(
            Millilitres::from_depth_and_area(Micrometres::new(-1), SquareMetres::new(1)),
            None,
            "negative depth has no volume"
        );
    }

    #[test]
    fn water_units_round_trip_through_json() {
        assert_eq!(
            serde_json::to_string(&Micrometres::new(58_800)).expect("json"),
            "58800"
        );
        assert_eq!(
            serde_json::from_str::<SquareMetres>("10000000").expect("json"),
            SquareMetres::new(10_000_000)
        );
        assert_eq!(
            serde_json::to_string(&CubicMetres::new(800_000)).expect("json"),
            "800000"
        );
    }
}
