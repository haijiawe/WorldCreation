//! 溢出与舍入行为都有明确定义的整数辅助函数。
//!
//! 定点状态以整数比较与持久化，但单位换算和缩放仍要除一步：“这么多米、比例 `1/1000`”、
//! “`值 * 分子 / 分母`”等等。先写 `值 * 分子` 对合理取值就会溢出 `i64`，写成两次除法又
//! 会改变舍入。这里的辅助函数把答案一次性定义清楚：
//!
//! * 乘积累在 `i128` 里算（`i64 * i64` 必定装得下），所以没有中间溢出；
//! * 舍入模式固定，且按函数命名 —— [`mul_div_floor`]（向 `-∞`）或
//!   [`mul_div_round_half_even`]（就近、平局取偶，与 [`crate::quantise`] 同一模式）；
//! * 结果做范围检查，`saturating_*` 系列则夹到 `i64::MIN`/`i64::MAX` 而不是返回 `None`。
//!
//! 除以零不可表示：除数类型是 [`NonZeroI64`]，编译器因此逼调用方先想清楚“除以零”对它
//! 意味着什么。这些辅助函数永不 panic。
//!
//! `std` 的 `saturating_add`/`checked_mul`/… 已经定义了普通的整数溢出，这里不重复造；
//! 本模块只补上“带舍入、宽中间量”的比例运算。
//!
//! 本 crate 不含任何单位或实体类型 —— 那些属于 `world-domain`。这些辅助函数与量纲无关：
//! [`crate::quantise`] 产出的 Q20 定点单位，在这里就是普通的 `i64`。
//!
//! [`NonZeroI64`]：core::num::NonZeroI64

use core::num::NonZeroI64;

/// 计算 `(a * b) / divisor`，向 `-∞` 舍入；结果装不下 `i64` 时返回 `None`。
///
/// 中间乘积是精确的（`i128`），所以只有最终值可能越界。向 `-∞` 舍入意味着 `-7 / 2 = -4`，
/// 而 `/` 是向零截断、会给出 `-3`。
///
/// # 示例
///
/// ```
/// # use core::num::NonZeroI64;
/// # use world_math::mul_div_floor;
/// let two = NonZeroI64::new(2).unwrap();
/// assert_eq!(mul_div_floor(7, 1, two), Some(3));
/// assert_eq!(mul_div_floor(-7, 1, two), Some(-4));
/// // 本来会溢出 i64 的乘积，仍然被精确算出。
/// assert_eq!(mul_div_floor(i64::MAX, 2, NonZeroI64::new(2).unwrap()), Some(i64::MAX));
/// assert_eq!(mul_div_floor(i64::MAX, 2, NonZeroI64::new(1).unwrap()), None);
/// ```
#[inline]
#[must_use]
pub fn mul_div_floor(a: i64, b: i64, divisor: NonZeroI64) -> Option<i64> {
    narrow(floor_quotient(product(a, b), divisor.get()))
}

/// 计算 `(a * b) / divisor`，就近舍入、平局取偶；结果装不下 `i64` 时返回 `None`。
///
/// 这是 [`crate::quantise`] 舍入模式的整数版，因此缩放过的值与量化过的值按同一规则舍入。
///
/// # 示例
///
/// ```
/// # use core::num::NonZeroI64;
/// # use world_math::mul_div_round_half_even;
/// let two = NonZeroI64::new(2).unwrap();
/// assert_eq!(mul_div_round_half_even(1, 1, two), Some(0)); // 0.5 平局取 0
/// assert_eq!(mul_div_round_half_even(3, 1, two), Some(2)); // 1.5 平局取 2
/// assert_eq!(mul_div_round_half_even(5, 1, two), Some(2)); // 2.5 平局取 2
/// assert_eq!(mul_div_round_half_even(-3, 1, two), Some(-2));
/// ```
#[inline]
#[must_use]
pub fn mul_div_round_half_even(a: i64, b: i64, divisor: NonZeroI64) -> Option<i64> {
    narrow(round_half_even_quotient(product(a, b), divisor.get()))
}

/// 带饱和的 [`mul_div_floor`]：夹到 `i64::MIN`/`i64::MAX`，而不是返回 `None`。
///
/// # 示例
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

/// 带饱和的 [`mul_div_round_half_even`]：夹到 `i64::MIN`/`i64::MAX`，
/// 而不是返回 `None`。
#[inline]
#[must_use]
pub fn saturating_mul_div_round_half_even(a: i64, b: i64, divisor: NonZeroI64) -> i64 {
    saturate(round_half_even_quotient(product(a, b), divisor.get()))
}

/// 在 `i128` 里精确计算 `i64 * i64` 的乘积。
#[inline]
fn product(a: i64, b: i64) -> i128 {
    i128::from(a) * i128::from(b)
}

/// 在 `i128` 里计算向 `-∞` 舍入的商。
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

/// 在 `i128` 里计算就近舍入、平局取偶的商。
#[inline]
fn round_half_even_quotient(numerator: i128, divisor: i64) -> i128 {
    let divisor = i128::from(divisor);
    // 把符号统一到分子上，使余数非负。
    let (numerator, divisor) = if divisor < 0 {
        (-numerator, -divisor)
    } else {
        (numerator, divisor)
    };
    let floor = numerator.div_euclid(divisor);
    let remainder = numerator - floor * divisor; // 0 <= remainder < divisor
    // 比较 2*余数与除数，但不要翻倍到会溢出的量级。
    // 除数 <= 2^63、余数 < 除数，所以 2*余数在 i128 里轻轻松松。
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

/// 收窄到 `i64`，越界时返回 `None`。
#[inline]
fn narrow(value: i128) -> Option<i64> {
    i64::try_from(value).ok()
}

/// 收窄到 `i64`，越界时夹取。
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
        // 非平局值就近舍入。
        assert_eq!(mul_div_round_half_even(1, 1, divisor(3)), Some(0));
        assert_eq!(mul_div_round_half_even(2, 1, divisor(3)), Some(1));
        assert_eq!(mul_div_round_half_even(-2, 1, divisor(3)), Some(-1));
        // 负除数不得改变答案。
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
        // 饱和就是纯夹取：范围内的结果原样不动。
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
        // 性质：|round(n/d) * d - n| <= d/2，即舍入结果与精确商的距离在正反两个方向都
        // 不超过半个除数。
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
