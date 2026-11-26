//! Overflow- and rounding-defined integer helpers.
//!
//! Fixed-point state is compared and persisted as integers, but unit conversion
//! and scaling still need a division step: "this many metres at a ratio of
//! `1/1000`", "`value * numerator / denominator`", and so on. Writing that as
//! `value * numerator` first overflows `i64` for plausible values, and writing it
//! as two divisions changes the rounding. The helpers here define the answer once:
//!
//! * the product is formed in `i128` (`i64 * i64` always fits), so there is no
//!   intermediate overflow;
//! * the rounding mode is fixed and named per function — [`mul_div_floor`]
//!   (toward `-∞`) or [`mul_div_round_half_even`] (nearest, ties to even, the same
//!   mode as [`crate::quantise`]);
//! * the result is range-checked, and the `saturating_*` variants clamp to
//!   `i64::MIN`/`i64::MAX` instead of returning `None`.
//!
//! Division by zero is not representable: the divisor is a [`NonZeroI64`], so the
//! compiler forces callers to decide what "divide by zero" means for them. These
//! helpers never panic.
//!
//! `std`'s `saturating_add`/`checked_mul`/… already define plain integer
//! overflow and are not duplicated here; what this module adds is only the
//! rounded, wide-intermediate ratio operation.
//!
//! This crate contains no unit or entity types — those belong to `world-domain`.
//! These helpers are scale-agnostic: Q20 fixed-point units from
//! [`crate::quantise`] are just `i64` here.
//!
//! [`NonZeroI64`]: core::num::NonZeroI64

use core::num::NonZeroI64;

/// Computes `(a * b) / divisor` rounded toward `-∞`, or `None` if the result does
/// not fit in `i64`.
///
/// The intermediate product is exact (`i128`), so only the final value can be out
/// of range. Rounding toward `-∞` means `-7 / 2 = -4`, unlike `/` which truncates
/// toward zero and would give `-3`.
///
/// # Examples
///
/// ```
/// # use core::num::NonZeroI64;
/// # use world_math::mul_div_floor;
/// let two = NonZeroI64::new(2).unwrap();
/// assert_eq!(mul_div_floor(7, 1, two), Some(3));
/// assert_eq!(mul_div_floor(-7, 1, two), Some(-4));
/// // A product that would overflow i64 is still computed exactly.
/// assert_eq!(mul_div_floor(i64::MAX, 2, NonZeroI64::new(2).unwrap()), Some(i64::MAX));
/// assert_eq!(mul_div_floor(i64::MAX, 2, NonZeroI64::new(1).unwrap()), None);
/// ```
#[inline]
#[must_use]
pub fn mul_div_floor(a: i64, b: i64, divisor: NonZeroI64) -> Option<i64> {
    narrow(floor_quotient(product(a, b), divisor.get()))
}

/// Computes `(a * b) / divisor` rounded to nearest, ties to even, or `None` if
/// the result does not fit in `i64`.
///
/// This is the integer counterpart of [`crate::quantise`]'s rounding mode, so a
/// scaled value and a quantised one round the same way.
///
/// # Examples
///
/// ```
/// # use core::num::NonZeroI64;
/// # use world_math::mul_div_round_half_even;
/// let two = NonZeroI64::new(2).unwrap();
/// assert_eq!(mul_div_round_half_even(1, 1, two), Some(0)); // 0.5 ties to 0
/// assert_eq!(mul_div_round_half_even(3, 1, two), Some(2)); // 1.5 ties to 2
/// assert_eq!(mul_div_round_half_even(5, 1, two), Some(2)); // 2.5 ties to 2
/// assert_eq!(mul_div_round_half_even(-3, 1, two), Some(-2));
/// ```
#[inline]
#[must_use]
pub fn mul_div_round_half_even(a: i64, b: i64, divisor: NonZeroI64) -> Option<i64> {
    narrow(round_half_even_quotient(product(a, b), divisor.get()))
}

/// [`mul_div_floor`] with saturation: clamps to `i64::MIN`/`i64::MAX` instead of
/// returning `None`.
///
/// # Examples
///
/// ```
/// # use core::num::NonZeroI64;
/// # use world_math::saturating_mul_div_floor;
/// assert_eq!(
///     saturating_mul_div_floor(i64::MAX, 2, NonZeroI64::new(1).unwrap()),
///     i64::MAX
/// );
/// assert_eq!(
///     saturating_mul_div_floor(i64::MIN, 2, NonZeroI64::new(1).unwrap()),
///     i64::MIN
/// );
/// ```
#[inline]
#[must_use]
pub fn saturating_mul_div_floor(a: i64, b: i64, divisor: NonZeroI64) -> i64 {
    saturate(floor_quotient(product(a, b), divisor.get()))
}

/// [`mul_div_round_half_even`] with saturation: clamps to `i64::MIN`/`i64::MAX`
/// instead of returning `None`.
#[inline]
#[must_use]
pub fn saturating_mul_div_round_half_even(a: i64, b: i64, divisor: NonZeroI64) -> i64 {
    saturate(round_half_even_quotient(product(a, b), divisor.get()))
}

/// Exact `i64 * i64` product in `i128`.
#[inline]
fn product(a: i64, b: i64) -> i128 {
    i128::from(a) * i128::from(b)
}

/// Quotient rounded toward `-∞`, computed in `i128`.
#[inline]
fn floor_quotient(numerator: i128, divisor: i64) -> i128 {
    let divisor = i128::from(divisor);
    let truncated = numerator / divisor;
    let remainder = numerator % divisor;
    if remainder != 0 && ((remainder < 0) != (divisor < 0)) {
        truncated - 1
    } else {
        truncated
    }
}

/// Quotient rounded to nearest, ties to even, computed in `i128`.
#[inline]
fn round_half_even_quotient(numerator: i128, divisor: i64) -> i128 {
    let divisor = i128::from(divisor);
    // Normalise the sign onto the numerator so the remainder is non-negative.
    let (numerator, divisor) = if divisor < 0 {
        (-numerator, -divisor)
    } else {
        (numerator, divisor)
    };
    let floor = numerator.div_euclid(divisor);
    let remainder = numerator - floor * divisor; // 0 <= remainder < divisor
    // Compare 2*remainder with divisor without doubling into overflow territory.
    // divisor <= 2^63 and remainder < divisor, so 2*remainder fits in i128 easily.
    match (remainder * 2).cmp(&divisor) {
        core::cmp::Ordering::Less => floor,
        core::cmp::Ordering::Greater => floor + 1,
        core::cmp::Ordering::Equal => {
            if floor % 2 == 0 {
                floor
            } else {
                floor + 1
            }
        }
    }
}

/// Narrows to `i64`, returning `None` when out of range.
#[inline]
fn narrow(value: i128) -> Option<i64> {
    i64::try_from(value).ok()
}

/// Narrows to `i64`, clamping when out of range.
#[inline]
fn saturate(value: i128) -> i64 {
    if value < i128::from(i64::MIN) {
        i64::MIN
    } else if value > i128::from(i64::MAX) {
        i64::MAX
    } else {
        value as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn divisor(value: i64) -> NonZeroI64 {
        NonZeroI64::new(value).expect("test divisors are non-zero")
    }

    #[test]
    fn floor_rounds_toward_negative_infinity() {
        assert_eq!(mul_div_floor(7, 1, divisor(2)), Some(3));
        assert_eq!(mul_div_floor(-7, 1, divisor(2)), Some(-4));
        assert_eq!(mul_div_floor(7, 1, divisor(-2)), Some(-4));
        assert_eq!(mul_div_floor(-7, 1, divisor(-2)), Some(3));
        assert_eq!(mul_div_floor(-6, 1, divisor(2)), Some(-3));
    }

    #[test]
    fn half_even_is_symmetric_and_unbiased() {
        // 0.5 -> 0, 1.5 -> 2, 2.5 -> 2, 3.5 -> 4, 4.5 -> 4
        let expected = [(1, 0), (3, 2), (5, 2), (7, 4), (9, 4)];
        for (numerator, want) in expected {
            assert_eq!(
                mul_div_round_half_even(numerator, 1, divisor(2)),
                Some(want),
                "positive {numerator}/2"
            );
            assert_eq!(
                mul_div_round_half_even(-numerator, 1, divisor(2)),
                Some(-want),
                "negative {numerator}/2"
            );
        }
        // Non-tie values round to nearest.
        assert_eq!(mul_div_round_half_even(1, 1, divisor(3)), Some(0));
        assert_eq!(mul_div_round_half_even(2, 1, divisor(3)), Some(1));
        assert_eq!(mul_div_round_half_even(-2, 1, divisor(3)), Some(-1));
        // A negative divisor must not change the answer.
        assert_eq!(
            mul_div_round_half_even(3, 1, divisor(-2)),
            mul_div_round_half_even(-3, 1, divisor(2))
        );
    }

    #[test]
    fn wide_intermediate_never_overflows() {
        assert_eq!(
            mul_div_floor(i64::MAX, 2, divisor(2)),
            Some(i64::MAX),
            "i64*i64 is exact in i128, so the halving is exact"
        );
        assert_eq!(mul_div_floor(i64::MIN, 2, divisor(2)), Some(i64::MIN));
        assert_eq!(
            mul_div_floor(i64::MAX, i64::MAX, divisor(i64::MAX)),
            Some(i64::MAX)
        );
        assert_eq!(mul_div_floor(i64::MIN, i64::MIN, divisor(i64::MAX)), None);
    }

    #[test]
    fn checked_variants_return_none_past_the_limits() {
        assert_eq!(mul_div_floor(i64::MAX, 2, divisor(1)), None);
        assert_eq!(
            mul_div_floor(i64::MIN, 1, divisor(-1)),
            None,
            "2^63 is out of range"
        );
        assert_eq!(mul_div_round_half_even(i64::MAX, 2, divisor(1)), None);
        assert_eq!(
            mul_div_round_half_even(i64::MIN, -1, divisor(1)),
            None,
            "2^63 is out of range"
        );
    }

    #[test]
    fn saturating_variants_clamp_at_both_limits() {
        assert_eq!(saturating_mul_div_floor(i64::MAX, 2, divisor(1)), i64::MAX);
        assert_eq!(saturating_mul_div_floor(i64::MIN, 2, divisor(1)), i64::MIN);
        assert_eq!(
            saturating_mul_div_floor(i64::MIN, 1, divisor(-1)),
            i64::MAX,
            "2^63 saturates to the positive limit"
        );
        assert_eq!(
            saturating_mul_div_round_half_even(i64::MAX, 2, divisor(1)),
            i64::MAX
        );
        // Saturation is a pure clamp: an in-range result is untouched.
        assert_eq!(saturating_mul_div_floor(100, 3, divisor(4)), 75);
        assert_eq!(saturating_mul_div_round_half_even(100, 3, divisor(4)), 75);
    }

    #[test]
    fn saturation_and_checked_agree_in_range() {
        for a in [-1_000i64, -7, -1, 0, 1, 7, 1_000] {
            for b in [-3i64, -1, 1, 2, 5] {
                for d in [-7i64, -1, 1, 2, 3] {
                    let d = divisor(d);
                    assert_eq!(
                        saturating_mul_div_floor(a, b, d),
                        mul_div_floor(a, b, d).unwrap(),
                        "a={a} b={b}"
                    );
                    assert_eq!(
                        saturating_mul_div_round_half_even(a, b, d),
                        mul_div_round_half_even(a, b, d).unwrap(),
                        "a={a} b={b}"
                    );
                }
            }
        }
    }

    #[test]
    fn half_even_result_is_never_further_than_half_a_step() {
        // Property: |round(n/d) * d - n| <= d/2, i.e. the rounded result is within
        // half a divisor of the exact quotient, in both directions.
        for numerator in -50i64..=50 {
            for d in 1i64..=9 {
                let rounded = mul_div_round_half_even(numerator, 1, divisor(d)).unwrap();
                let error = (i128::from(rounded) * i128::from(d) - i128::from(numerator)).abs();
                assert!(
                    error * 2 <= i128::from(d),
                    "numerator={numerator} d={d} rounded={rounded} error={error}"
                );
            }
        }
    }
}
