//! Deterministic fixed-point quantisation (D-MATH-1).
//!
//! Reference: `docs/05-domain-runtime-contracts.md` §2.3 ("world generation may
//! use `f64` internally, but must quantise before entering `WorldState`") and
//! `docs/10-performance-budgets-and-transport.md` §6.
//!
//! # Scale: Q20, one unit is `2^-20`
//!
//! [`SCALE_BITS`] is 20 and [`UNITS_PER_UNIT`] is `2^20 = 1_048_576`, so one
//! integer unit is exactly [`QUANTUM`] `= 2^-20 = 9.536_743_164_062_5e-7`
//! (≈ 0.95 µm when the value is metres, ≈ 9.5e-7 of any unit).
//!
//! A *binary* scale was chosen over the decimal `1e-6` on purpose:
//!
//! 1. Scaling by a power of two is **exact** in binary floating point (up to
//!    overflow and the subnormal range), so `x * 2^20` introduces no rounding of
//!    its own. The single rounding step is therefore the tie-to-even step itself,
//!    and `quantise` is provably "round once". With `1e-6`, `x * 1e6` rounds,
//!    and a value sitting exactly on a `.5` boundary could be pushed across it by
//!    that pre-rounding — a double-rounding hazard that differs per magnitude.
//! 2. Values that land exactly on `.5` are exactly representable at Q20, which
//!    makes the tie rule testable instead of approximate.
//! 3. Subnormal inputs scale exactly too (they cannot overflow when multiplied
//!    by `2^20`), so denormals have one defined answer: they quantise to 0 while
//!    `|x| < 0.5 * 2^-20`, exactly like any other small value.
//! 4. The representable range is `±i64::MAX * 2^-20 ≈ ±8.8e12` — far beyond any
//!    physical quantity the world sim stores, while keeping 20 fractional bits
//!    (about 6 decimal digits, matching the `1e-6` the design doc suggests).
//!
//! # Rounding mode: nearest integer, ties to even
//!
//! The rounding step is IEEE 754 `roundToIntegralTiesToEven`, implemented as
//! `libm::roundeven` — the same fixed implementation this crate uses for
//! transcendentals, so the mode does not depend on the process rounding mode or
//! the platform. Ties to even is chosen because it is the IEEE 754 default, it
//! is unbiased over many samples, and `libm` implements it exactly (no
//! platform-dependent `rint`).
//!
//! Concretely: `quantise(x) = roundTiesToEven(x * 2^20)`. Examples at the tie
//! boundary: `0.5` quantum → `0`, `1.5` → `2`, `2.5` → `2`, `3.5` → `4`;
//! negatives are symmetric (`-1.5` → `-2`, `-2.5` → `-2`).
//!
//! # Non-finite and out-of-range input
//!
//! `NaN`/`±∞` never enter authoritative state (`docs/05` §2.3), so they are
//! rejected rather than coerced:
//!
//! * [`QuantiseError::Nan`] — input is `NaN` (including a `NaN` payload);
//! * [`QuantiseError::Infinite`] — input is `+∞` or `-∞`;
//! * [`QuantiseError::Overflow`] — input is finite but
//!   `x >= `[`MAX_INPUT_EXCLUSIVE`] or `x < `[`MIN_INPUT_INCLUSIVE`]; the scaled
//!   magnitude does not fit in `i64`.
//!
//! The range bounds are exact: `MAX_INPUT_EXCLUSIVE = 2^43` and
//! `MIN_INPUT_INCLUSIVE = -2^43`, because `i64` units divided by `2^20` give
//! `2^43`. `-2^43` quantises to `i64::MIN`; `+2^43` is one step too far and is
//! rejected (two's complement has no `+2^63`). [`quantise_saturating`] clamps
//! finite out-of-range input to `i64::MIN`/`i64::MAX` instead, but still rejects
//! `NaN`/`±∞`.
//!
//! # Denormals
//!
//! Denormal (`subnormal`) inputs are ordinary finite values here: they are
//! accepted, scale exactly by `2^20`, and round to `0` (or to `-0`, which is
//! stored as `0`) once `|x| < 0.5` quantum. No flush-to-zero is involved, so a
//! denormal cannot be mistaken for a gap or an error.
//!
//! # Rule: quantise once, at the boundary, never per call site
//!
//! Callers must satisfy all four points below; they are the reason this module
//! exists as a single implementation:
//!
//! 1. **One transition.** A value is quantised exactly when it moves from
//!    internal computation (`f64`) into authoritative state, a snapshot payload,
//!    or a persisted projection — that is, once per value, at that boundary.
//! 2. **Never per call site.** Do not quantise inside a loop, in a system's
//!    intermediate arithmetic, or "for safety" before comparing; that re-rounds
//!    values that are already integers and makes results depend on how many
//!    times a code path ran.
//! 3. **Never re-quantise.** Quantised units are `i64`; converting them back to
//!    `f64` with [`dequantise`] and then quantising again is only identity for
//!    `|units| <= 2^53` and must not be used as a normalisation trick.
//! 4. **Never compare with a tolerance.** Once quantised, values are integers and
//!    are compared exactly (`docs/05` §2.3: no undefined-epsilon float compares).
//!
//! # Exactness of the inverse
//!
//! [`dequantise`] is `units as f64 * 2^-20`. The power-of-two multiply is exact;
//! the `i64 as f64` cast is exact for `|units| <= 2^53`, so
//! `quantise(dequantise(u)) == u` holds exactly there and starts rounding above
//! it (`dequantise(2^53 + 1)` is `2^53`). This bound is tested.

/// Number of fractional bits in the fixed-point representation: the scale is
/// `2^-SCALE_BITS`.
pub const SCALE_BITS: u32 = 20;

/// Integer units per whole number: `2^SCALE_BITS = 1_048_576`.
pub const UNITS_PER_UNIT: i64 = 1 << SCALE_BITS;

/// One quantisation step as `f64`, `2^-20`. Exactly representable.
pub const QUANTUM: f64 = 1.0 / 1_048_576.0;

/// Largest input magnitude that still quantises, exclusive: `2^43`, because
/// `2^63` units divided by `2^20` is `2^43`.
pub const MAX_INPUT_EXCLUSIVE: f64 = 8_796_093_022_208.0;

/// Most negative input that still quantises, inclusive: `-2^43`, which maps to
/// exactly `i64::MIN` units.
pub const MIN_INPUT_INCLUSIVE: f64 = -8_796_093_022_208.0;

const UNITS_PER_UNIT_F64: f64 = 1_048_576.0;

/// Why a value could not be quantised.
///
/// Every variant is a hard rejection: no silent clamping, no `NaN` propagation
/// into state. Use [`quantise_saturating`] when finite saturation is the desired
/// documented policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantiseError {
    /// The input was `NaN`.
    Nan,
    /// The input was `+∞` or `-∞`.
    Infinite,
    /// The input was finite but outside `[`[`MIN_INPUT_INCLUSIVE`]`],
    /// `[`[`MAX_INPUT_EXCLUSIVE`]`))`.
    Overflow,
}

impl core::fmt::Display for QuantiseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Nan => f.write_str("cannot quantise NaN"),
            Self::Infinite => f.write_str("cannot quantise an infinite value"),
            Self::Overflow => f.write_str("value does not fit the Q20 fixed-point i64 range"),
        }
    }
}

impl core::error::Error for QuantiseError {}

/// Turns an `f64` into Q20 fixed-point units: nearest integer, ties to even.
///
/// # Errors
///
/// Returns [`QuantiseError::Nan`] for `NaN`, [`QuantiseError::Infinite`] for
/// `±∞`, and [`QuantiseError::Overflow`] when the finite input is outside
/// `[MIN_INPUT_INCLUSIVE, MAX_INPUT_EXCLUSIVE)`.
///
/// # Examples
///
/// ```
/// # use world_math::{quantise, QUANTUM};
/// assert_eq!(quantise(1.0).unwrap(), 1_048_576);
/// assert_eq!(quantise(QUANTUM).unwrap(), 1);
/// // 1.5 quanta ties to even: it becomes 2 quanta.
/// assert_eq!(quantise(1.5 * QUANTUM).unwrap(), 2);
/// assert!(quantise(f64::NAN).is_err());
/// ```
#[inline]
pub fn quantise(value: f64) -> Result<i64, QuantiseError> {
    if value.is_nan() {
        return Err(QuantiseError::Nan);
    }
    if !value.is_finite() {
        return Err(QuantiseError::Infinite);
    }
    // NaN is already rejected above, so a plain range test is unambiguous here.
    if !(MIN_INPUT_INCLUSIVE..MAX_INPUT_EXCLUSIVE).contains(&value) {
        return Err(QuantiseError::Overflow);
    }
    // Exact: multiplying by a power of two cannot round in the normal range.
    let scaled = value * UNITS_PER_UNIT_F64;
    // Nearest integer, ties to even. `libm` is the fixed implementation, so this
    // does not depend on the platform libm or the process rounding mode.
    let rounded = libm::roundeven(scaled);
    // In range by construction: |rounded| <= 2^63, and the positive bound is
    // exclusive, so the cast cannot saturate.
    Ok(rounded as i64)
}

/// Like [`quantise`], but clamps finite out-of-range input to `i64::MIN` /
/// `i64::MAX` instead of failing.
///
/// # Errors
///
/// Still returns [`QuantiseError::Nan`] and [`QuantiseError::Infinite`]:
/// saturation is defined only for finite values, and non-finite input must never
/// become a state value.
///
/// # Examples
///
/// ```
/// # use world_math::quantise_saturating;
/// assert_eq!(quantise_saturating(1.0e300).unwrap(), i64::MAX);
/// assert_eq!(quantise_saturating(-1.0e300).unwrap(), i64::MIN);
/// // In range, it behaves exactly like `quantise`.
/// assert_eq!(quantise_saturating(1.0).unwrap(), 1_048_576);
/// assert!(quantise_saturating(f64::INFINITY).is_err());
/// ```
#[inline]
pub fn quantise_saturating(value: f64) -> Result<i64, QuantiseError> {
    if value.is_nan() {
        return Err(QuantiseError::Nan);
    }
    if !value.is_finite() {
        return Err(QuantiseError::Infinite);
    }
    if value >= MAX_INPUT_EXCLUSIVE {
        return Ok(i64::MAX);
    }
    if value < MIN_INPUT_INCLUSIVE {
        return Ok(i64::MIN);
    }
    quantise(value)
}

/// Turns Q20 fixed-point units back into an `f64`.
///
/// The conversion is exact for `|units| <= 2^53` (the integer is exactly
/// representable in `f64` and the multiply is by a power of two); above that the
/// cast rounds to the nearest representable `f64`, which is the documented and
/// tested limit of the inverse.
///
/// # Examples
///
/// ```
/// # use world_math::{dequantise, QUANTUM};
/// assert_eq!(dequantise(1_048_576), 1.0);
/// assert_eq!(dequantise(1), QUANTUM);
/// ```
#[inline]
#[must_use]
pub fn dequantise(units: i64) -> f64 {
    units as f64 * QUANTUM
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values that are exact multiples of half a quantum: `(n + 0.5) * QUANTUM`
    /// is exactly representable at Q20, so the tie rule is exercised literally.
    fn tie_inputs() -> Vec<(f64, i64)> {
        // (n, expected ties-to-even result)
        let cases = [
            (0, 0),
            (1, 2),
            (2, 2),
            (3, 4),
            (4, 4),
            (5, 6),
            (6, 6),
            (101, 102),
            (102, 102),
        ];
        let mut out = Vec::new();
        for (n, expected) in cases {
            let exact = n as f64 + 0.5;
            // Exact half quantum (scaling by 2^-20 is exact).
            out.push((exact * QUANTUM, expected));
            // Same magnitude, negative: ties-to-even is symmetric.
            out.push((-(exact * QUANTUM), -expected));
        }
        out
    }

    #[test]
    fn round_trip_is_exact_up_to_2_pow_53_units() {
        for units in -1_000..=1_000 {
            assert_eq!(quantise(dequantise(units)), Ok(units), "units = {units}");
        }
        for units in [
            0,
            1,
            -1,
            UNITS_PER_UNIT,
            -UNITS_PER_UNIT,
            1 << 52,
            -(1 << 52),
            1 << 53,
            -(1 << 53),
        ] {
            assert_eq!(quantise(dequantise(units)), Ok(units), "units = {units}");
        }
    }

    #[test]
    fn dequantise_is_exact_at_quantum_and_whole() {
        assert_eq!(dequantise(1).to_bits(), QUANTUM.to_bits());
        assert_eq!(dequantise(UNITS_PER_UNIT), 1.0);
        assert_eq!(dequantise(0), 0.0);
        assert_eq!(dequantise(-UNITS_PER_UNIT), -1.0);
    }

    #[test]
    fn inverse_rounds_above_2_pow_53_units_as_documented() {
        // 2^53 + 1 is not representable in f64, so the inverse rounds it to 2^53.
        let units = (1i64 << 53) + 1;
        assert_eq!(quantise(dequantise(units)), Ok(1i64 << 53));
        assert_ne!(quantise(dequantise(units)), Ok(units));
    }

    #[test]
    fn ties_round_to_even() {
        for (value, expected) in tie_inputs() {
            assert_eq!(quantise(value), Ok(expected), "value = {value:e}");
        }
    }

    #[test]
    fn values_just_either_side_of_a_tie_round_correctly() {
        // One quantum ulp below/above the .5 tie must not be mistaken for a tie.
        let tie = 1.5 * QUANTUM; // ties to 2
        let below = tie.next_down();
        let above = tie.next_up();
        assert_eq!(quantise(below), Ok(1));
        assert_eq!(quantise(above), Ok(2));
        let negative_tie = -1.5 * QUANTUM; // ties to -2
        assert_eq!(quantise(negative_tie.next_up()), Ok(-1));
        assert_eq!(quantise(negative_tie.next_down()), Ok(-2));
    }

    #[test]
    fn last_representable_step_before_overflow() {
        // 2^43 is the first input that overflows. The f64 step just below it is
        // 2^-10 (the binade [2^42, 2^43) has ulp 2^-10), so the last accepted
        // input is 2^43 - 2^-10 and scales to exactly 2^63 - 1024 units.
        let last_ok = MAX_INPUT_EXCLUSIVE.next_down();
        assert_eq!(quantise(last_ok), Ok(i64::MAX - 1_023));
        assert_eq!(quantise(MAX_INPUT_EXCLUSIVE), Err(QuantiseError::Overflow));
        assert_eq!(
            quantise(MAX_INPUT_EXCLUSIVE.next_up()),
            Err(QuantiseError::Overflow)
        );
    }

    #[test]
    fn negative_boundary_maps_to_i64_min() {
        assert_eq!(quantise(MIN_INPUT_INCLUSIVE), Ok(i64::MIN));
        assert_eq!(
            quantise(MIN_INPUT_INCLUSIVE.next_down()),
            Err(QuantiseError::Overflow)
        );
        // i64::MIN is reachable, i64::MAX only up to the largest step below +2^43.
        assert!(quantise(MAX_INPUT_EXCLUSIVE.next_down()).unwrap() < i64::MAX);
    }

    #[test]
    fn non_finite_and_out_of_range_inputs_are_rejected() {
        assert_eq!(quantise(f64::NAN), Err(QuantiseError::Nan));
        assert_eq!(quantise(f64::INFINITY), Err(QuantiseError::Infinite));
        assert_eq!(quantise(f64::NEG_INFINITY), Err(QuantiseError::Infinite));
        assert_eq!(quantise(1.0e300), Err(QuantiseError::Overflow));
        assert_eq!(quantise(-1.0e300), Err(QuantiseError::Overflow));
        assert_eq!(quantise(f64::MAX), Err(QuantiseError::Overflow));
        assert_eq!(quantise(f64::MIN), Err(QuantiseError::Overflow));
        assert_eq!(quantise(1.0e19), Err(QuantiseError::Overflow));
    }

    #[test]
    fn denormals_are_accepted_and_quantise_to_zero() {
        for bits in [1u64, 2, 0x0000_0000_0000_0001, 0x000f_ffff_ffff_ffff] {
            let positive = f64::from_bits(bits);
            assert_eq!(quantise(positive), Ok(0), "bits = {bits:#x}");
            assert_eq!(quantise(-positive), Ok(0), "bits = {bits:#x} (negative)");
        }
        assert_eq!(quantise(f64::MIN_POSITIVE), Ok(0));
        assert_eq!(quantise(-f64::MIN_POSITIVE), Ok(0));
        // Denormals are not errors: the value is simply smaller than half a quantum.
        assert_eq!(quantise(f64::MAX.next_down()), Err(QuantiseError::Overflow));
    }

    #[test]
    fn negative_zero_quantises_to_zero() {
        assert_eq!(quantise(0.0), Ok(0));
        assert_eq!(quantise(-0.0), Ok(0));
        // ... and the sign is not smuggled into the integer domain.
        assert_eq!(dequantise(0).to_bits(), 0f64.to_bits());
    }

    #[test]
    fn smallest_positive_and_negative_quantum_values() {
        // Just under half a quantum rounds to 0; just over rounds to 1.
        assert_eq!(quantise(QUANTUM * 0.499_999), Ok(0));
        assert_eq!(quantise(-QUANTUM * 0.499_999), Ok(0));
        assert_eq!(quantise(QUANTUM * 0.500_001), Ok(1));
        assert_eq!(quantise(-QUANTUM * 0.500_001), Ok(-1));
    }

    #[test]
    fn saturating_clamps_only_finite_values() {
        assert_eq!(quantise_saturating(1.0e300), Ok(i64::MAX));
        assert_eq!(quantise_saturating(-1.0e300), Ok(i64::MIN));
        assert_eq!(quantise_saturating(MAX_INPUT_EXCLUSIVE), Ok(i64::MAX));
        assert_eq!(quantise_saturating(f64::MAX), Ok(i64::MAX));
        assert_eq!(quantise_saturating(f64::MIN), Ok(i64::MIN));
        assert_eq!(quantise_saturating(f64::NAN), Err(QuantiseError::Nan));
        assert_eq!(
            quantise_saturating(f64::INFINITY),
            Err(QuantiseError::Infinite)
        );
        // In range it agrees with the checked version.
        for value in [-1.0, -0.5, 0.0, 0.25, 1.0, 1e12] {
            assert_eq!(quantise_saturating(value), quantise(value));
        }
    }

    #[test]
    fn quantise_is_monotonic_non_decreasing_over_a_sorted_grid() {
        let mut values = vec![
            -1.0e300,
            -1.0e12,
            -1.0e6,
            -1.0,
            -QUANTUM,
            -QUANTUM / 2.0,
            -f64::MIN_POSITIVE,
            -f64::from_bits(1),
            -0.0,
            0.0,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            QUANTUM / 2.0,
            QUANTUM,
            1.0,
            1.0e6,
            1.0e12,
            1.0e300,
            MIN_INPUT_INCLUSIVE,
            MAX_INPUT_EXCLUSIVE.next_down(),
        ];
        let mut x = -8.0;
        while x <= 8.0 {
            values.push(x);
            x += 0.125;
        }
        values.sort_by(|a, b| a.partial_cmp(b).expect("grid contains only ordered values"));

        let mut previous: Option<i64> = None;
        for value in values {
            match quantise(value) {
                Ok(units) => {
                    if let Some(previous) = previous {
                        assert!(
                            previous <= units,
                            "quantise is not monotonic: previous {previous} > current {units} at {value:e}"
                        );
                    }
                    previous = Some(units);
                }
                Err(error) => {
                    // Only the two out-of-range extremes may fail, and only with Overflow.
                    assert_eq!(error, QuantiseError::Overflow, "value = {value:e}");
                    assert!(
                        !(MIN_INPUT_INCLUSIVE..MAX_INPUT_EXCLUSIVE).contains(&value),
                        "value = {value:e}"
                    );
                }
            }
        }
    }

    #[test]
    fn rounding_mode_is_really_ties_to_even() {
        // Independent oracle: std's `round_ties_even` (test builds have std).
        // If `libm::roundeven` ever changed mode, this turns red.
        let mut values = Vec::new();
        let mut x = -4.0;
        while x <= 4.0 {
            values.push(x);
            x += 0.25;
        }
        for exponent in -40..=40 {
            values.push(2f64.powi(exponent));
            values.push(-2f64.powi(exponent));
        }
        for value in values {
            assert_eq!(
                libm::roundeven(value).to_bits(),
                value.round_ties_even().to_bits(),
                "roundeven({value:e})"
            );
        }
    }

    #[test]
    fn error_messages_are_stable() {
        assert_eq!(QuantiseError::Nan.to_string(), "cannot quantise NaN");
        assert_eq!(
            QuantiseError::Infinite.to_string(),
            "cannot quantise an infinite value"
        );
        assert_eq!(
            QuantiseError::Overflow.to_string(),
            "value does not fit the Q20 fixed-point i64 range"
        );
    }
}
