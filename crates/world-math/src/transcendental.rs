//! Deterministic transcendentals (D-MATH-1).
//!
//! Every function here forwards to the pure-Rust [`libm`] crate. The wrappers
//! exist so the domain layer has exactly one call site per function and so that
//! a silent drift back to the platform implementation is caught:
//!
//! * the grid test below compares every wrapper with `libm` **directly** (bit for
//!   bit, including the sign of zero), so a wrapper that starts calling
//!   `f64::sin` or friends fails as soon as the platform libm disagrees with
//!   `libm` on any sampled input;
//! * `tests/frozen_vectors.rs` pins the exact bits `libm` produces, so a `libm`
//!   version bump or an accidental hand-rolled approximation fails even on a
//!   platform where `std` happens to agree.
//!
//! [`sqrt`] is the one exception in spirit: IEEE 754 requires square root to be
//! correctly rounded, so `std`'s version is bit-identical on every conforming
//! platform. It is wrapped anyway so that "no bare `std` float calls in domain
//! code" stays a simple, mechanically checkable rule.
//!
//! All functions keep `libm`'s documented special-case behaviour: `NaN` inputs
//! return `NaN` (payload not part of this contract), and arguments outside a
//! function's domain return `NaN` rather than panicking. No function panics.

/// Deterministic `sin` in radians.
///
/// Special cases follow IEEE 754 / `libm`: `sin(±0) = ±0`, `sin(±∞) = NaN`.
#[inline]
#[must_use]
pub fn sin(x: f64) -> f64 {
    libm::sin(x)
}

/// Deterministic `cos` in radians.
///
/// Special cases: `cos(±0) = 1`, `cos(±∞) = NaN`.
#[inline]
#[must_use]
pub fn cos(x: f64) -> f64 {
    libm::cos(x)
}

/// Deterministic `tan` in radians.
///
/// Special cases: `tan(±0) = ±0`, `tan(±∞) = NaN`.
#[inline]
#[must_use]
pub fn tan(x: f64) -> f64 {
    libm::tan(x)
}

/// Deterministic `asin`, returning radians in `[-π/2, π/2]`.
///
/// Special cases: `|x| > 1` gives `NaN`; `asin(±0) = ±0`.
#[inline]
#[must_use]
pub fn asin(x: f64) -> f64 {
    libm::asin(x)
}

/// Deterministic `acos`, returning radians in `[0, π]`.
///
/// Special cases: `|x| > 1` gives `NaN`.
#[inline]
#[must_use]
pub fn acos(x: f64) -> f64 {
    libm::acos(x)
}

/// Deterministic `atan`, returning radians in `[-π/2, π/2]`.
///
/// Special cases: `atan(±0) = ±0`, `atan(±∞) = ±π/2`.
#[inline]
#[must_use]
pub fn atan(x: f64) -> f64 {
    libm::atan(x)
}

/// Deterministic two-argument `atan2(y, x)`, returning radians in `[-π, π]`.
///
/// The argument order matches `f64::atan2` and C: `y` first. The signed zero
/// conventions follow `libm` (`atan2(±0, -0) = ±π` and so on), which is why the
/// wrapper test compares raw bits instead of numeric equality.
#[inline]
#[must_use]
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

/// Deterministic `e^x`.
///
/// Special cases: `exp(0) = 1`, overflow to `+∞`, underflow to `+0` (never `-0`).
#[inline]
#[must_use]
pub fn exp(x: f64) -> f64 {
    libm::exp(x)
}

/// Deterministic natural logarithm (`ln`).
///
/// Special cases: `ln(1) = 0`, `ln(0) = -∞`, `ln(x < 0) = NaN`, `ln(+∞) = +∞`.
#[inline]
#[must_use]
pub fn ln(x: f64) -> f64 {
    libm::log(x)
}

/// Deterministic base-10 logarithm.
///
/// Special cases match [`ln`]: `log10(1) = 0`, `log10(0) = -∞`,
/// `log10(x < 0) = NaN`.
#[inline]
#[must_use]
pub fn log10(x: f64) -> f64 {
    libm::log10(x)
}

/// Deterministic `x^y` for non-integer and fractional exponents.
///
/// This is the sanctioned replacement for `f64::powf`. Integer powers with a
/// small exponent should be written as repeated multiplication instead; large
/// exponents must not use `powi` (see the crate-level "Not sanctioned" list).
#[inline]
#[must_use]
pub fn powf(x: f64, y: f64) -> f64 {
    libm::pow(x, y)
}

/// Deterministic square root.
///
/// IEEE 754 defines square root as correctly rounded, so this is exact by
/// specification; it is wrapped for uniformity rather than necessity.
/// Special cases: `sqrt(-0) = -0`, `sqrt(x < 0) = NaN`, `sqrt(+∞) = +∞`.
#[inline]
#[must_use]
pub fn sqrt(x: f64) -> f64 {
    libm::sqrt(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fixed sample grid: small dyadic values, wide-magnitude values, multiples
    /// of π (argument reduction), and the boundary set. Reused by every wrapper
    /// test so all twelve functions see the same inputs.
    fn grid() -> Vec<f64> {
        let mut values: Vec<f64> = Vec::new();

        // Exact dyadic values k/8 for k in -40..=40.
        for k in -40..=40 {
            values.push(f64::from(k) / 8.0);
        }

        // Wide normal-range samples, including values far below the quantum.
        values.extend_from_slice(&[
            -1.0e300, -1.0e6, -1.0e3, -8.0, -3.5, -2.0, -1.5, -1.0, -0.75, -0.5, -0.25, -1.0e-3,
            -1.0e-8, -1.0e-16, -1.0e-300, 1.0e-300, 1.0e-16, 1.0e-8, 1.0e-3, 0.25, 0.5, 0.75, 1.0,
            1.5, 2.0, 3.5, 8.0, 1.0e3, 1.0e6, 1.0e300,
        ]);

        // Multiples of π exercise the argument-reduction paths of sin/cos/tan.
        for k in -8..=8 {
            values.push(core::f64::consts::PI * f64::from(k));
        }

        values.extend_from_slice(&boundary_inputs());
        values
    }

    /// The mandated boundary set: zero, denormals, the smallest normal, huge
    /// finite values and the non-finite values.
    fn boundary_inputs() -> Vec<f64> {
        vec![
            0.0,
            -0.0,
            f64::MIN_POSITIVE,
            -f64::MIN_POSITIVE,
            f64::from_bits(1), // smallest positive subnormal
            -f64::from_bits(1),
            f64::from_bits(0x000f_ffff_ffff_ffff), // largest subnormal
            -f64::from_bits(0x000f_ffff_ffff_ffff),
            f64::MAX,
            -f64::MAX,
            1.0e300,
            -1.0e300,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ]
    }

    /// Bit-exact comparison with explicit NaN handling; `NaN` payloads are not
    /// contractual, but every non-NaN result (including the sign of zero) must
    /// match bit for bit.
    #[track_caller]
    fn assert_same_bits(actual: f64, expected: f64, what: &str, input: f64) {
        if expected.is_nan() {
            assert!(
                actual.is_nan(),
                "{what}({input:e}) must be NaN like libm, got {actual:e} [{:#018x}]",
                actual.to_bits()
            );
        } else {
            assert_eq!(
                actual.to_bits(),
                expected.to_bits(),
                "{what}({input:e}): wrapper = {actual:e} [{:#018x}], libm = {expected:e} [{:#018x}]",
                actual.to_bits(),
                expected.to_bits()
            );
        }
    }

    fn check_unary(name: &str, wrapper: fn(f64) -> f64, reference: fn(f64) -> f64) {
        for &x in &grid() {
            assert_same_bits(wrapper(x), reference(x), name, x);
        }
    }

    #[test]
    fn sin_matches_libm_bit_for_bit() {
        check_unary("sin", sin, libm::sin);
    }

    #[test]
    fn cos_matches_libm_bit_for_bit() {
        check_unary("cos", cos, libm::cos);
    }

    #[test]
    fn tan_matches_libm_bit_for_bit() {
        check_unary("tan", tan, libm::tan);
    }

    #[test]
    fn asin_matches_libm_bit_for_bit() {
        check_unary("asin", asin, libm::asin);
    }

    #[test]
    fn acos_matches_libm_bit_for_bit() {
        check_unary("acos", acos, libm::acos);
    }

    #[test]
    fn atan_matches_libm_bit_for_bit() {
        check_unary("atan", atan, libm::atan);
    }

    #[test]
    fn exp_matches_libm_bit_for_bit() {
        check_unary("exp", exp, libm::exp);
    }

    #[test]
    fn ln_matches_libm_bit_for_bit() {
        check_unary("ln", ln, libm::log);
    }

    #[test]
    fn log10_matches_libm_bit_for_bit() {
        check_unary("log10", log10, libm::log10);
    }

    #[test]
    fn sqrt_matches_libm_bit_for_bit() {
        check_unary("sqrt", sqrt, libm::sqrt);
    }

    #[test]
    fn sqrt_is_also_identical_to_std() {
        // IEEE 754 specifies square root as correctly rounded, so this is the one
        // wrapper that is allowed to agree with `std` everywhere.
        for &x in &grid() {
            if x.is_nan() {
                assert!(sqrt(x).is_nan());
            } else {
                assert_eq!(sqrt(x).to_bits(), x.sqrt().to_bits(), "sqrt({x:e})");
            }
        }
    }

    #[test]
    fn atan2_matches_libm_bit_for_bit() {
        for &y in &grid() {
            for &x in &[1.0, -1.0, 0.0, -0.0, 2.5, -1.0e300, 1.0e-300] {
                assert_same_bits(atan2(y, x), libm::atan2(y, x), "atan2", y);
            }
        }
    }

    #[test]
    fn powf_matches_libm_bit_for_bit() {
        for &base in &grid() {
            for &exponent in &[0.5, -0.5, 1.0, 2.0, 3.25, -7.0, 0.0] {
                assert_same_bits(
                    powf(base, exponent),
                    libm::pow(base, exponent),
                    "powf",
                    base,
                );
            }
        }
    }

    #[test]
    fn non_finite_and_domain_errors_are_explicit() {
        assert!(sin(f64::NAN).is_nan());
        assert!(sin(f64::INFINITY).is_nan());
        assert!(asin(2.0).is_nan());
        assert!(acos(-2.0).is_nan());
        assert!(ln(-1.0).is_nan());
        assert!(log10(f64::NEG_INFINITY).is_nan());
        assert_eq!(ln(0.0), f64::NEG_INFINITY);
        assert_eq!(exp(f64::NEG_INFINITY), 0.0);
        assert_eq!(sqrt(-0.0).to_bits(), (-0.0f64).to_bits());
        assert!(powf(-1.0, 0.5).is_nan());
    }
}
