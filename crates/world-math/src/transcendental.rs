//! 确定性超越函数（D-MATH-1）。
//!
//! 这里每个函数都转发到纯 Rust 的 [`libm`] crate。加这层包装是为了让领域层每个函数只有
//! 一个调用点，并且让“悄悄漂回平台实现”这件事能被抓住：
//!
//! * 下面的网格测试把每个包装与 `libm` **直接**比对（逐位，含零的符号），所以某个包装一旦
//!   改成调用 `f64::sin` 之类，只要平台 libm 在任何采样输入上与 `libm` 不一致就会失败；
//! * `tests/frozen_vectors.rs` 钉住 `libm` 产出的确切位型，因此 `libm` 版本升级或手写的近似
//!   实现被误加进来，即使在 `std` 恰好一致的平台上也会失败。
//!
//! [`sqrt`] 是精神上的唯一例外：IEEE 754 要求平方根正确舍入，所以 `std` 的版本在每个符合
//! 规范的平台上逐位相同。仍然包一层，是为了让“领域代码里不许裸调 `std` 浮点函数”这条规则
//! 保持简单、可机械检查。
//!
//! 所有函数都保留 `libm` 文档化的特殊值行为：`NaN` 输入返回 `NaN`（载荷不属于本契约），
//! 超出函数定义域的实参返回 `NaN` 而不是 panic。没有任何函数会 panic。

/// 确定性的 `sin`，单位为弧度。
///
/// 特殊值遵循 IEEE 754 / `libm`：`sin(±0) = ±0`、`sin(±∞) = NaN`。
#[inline]
#[must_use]
pub fn sin(x: f64) -> f64 {
    libm::sin(x)
}

/// 确定性的 `cos`，单位为弧度。
///
/// 特殊值：`cos(±0) = 1`、`cos(±∞) = NaN`。
#[inline]
#[must_use]
pub fn cos(x: f64) -> f64 {
    libm::cos(x)
}

/// 确定性的 `tan`，单位为弧度。
///
/// 特殊值：`tan(±0) = ±0`、`tan(±∞) = NaN`。
#[inline]
#[must_use]
pub fn tan(x: f64) -> f64 {
    libm::tan(x)
}

/// 确定性的 `asin`，返回 `[-π/2, π/2]` 范围内的弧度。
///
/// 特殊值：`|x| > 1` 返回 `NaN`；`asin(±0) = ±0`。
#[inline]
#[must_use]
pub fn asin(x: f64) -> f64 {
    libm::asin(x)
}

/// 确定性的 `acos`，返回 `[0, π]` 范围内的弧度。
///
/// 特殊值：`|x| > 1` 返回 `NaN`。
#[inline]
#[must_use]
pub fn acos(x: f64) -> f64 {
    libm::acos(x)
}

/// 确定性的 `atan`，返回 `[-π/2, π/2]` 范围内的弧度。
///
/// 特殊值：`atan(±0) = ±0`、`atan(±∞) = ±π/2`。
#[inline]
#[must_use]
pub fn atan(x: f64) -> f64 {
    libm::atan(x)
}

/// 确定性的二元 `atan2(y, x)`，返回 `[-π, π]` 范围内的弧度。
///
/// 实参顺序与 `f64::atan2` 及 C 一致：`y` 在前。带符号零的约定跟随 `libm`
/// （`atan2(±0, -0) = ±π` 等），这也是包装测试比原始位型而不比数值相等的原因。
#[inline]
#[must_use]
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

/// 确定性的 `e^x`。
///
/// 特殊值：`exp(0) = 1`，上溢到 `+∞`，下溢到 `+0`（永远不是 `-0`）。
#[inline]
#[must_use]
pub fn exp(x: f64) -> f64 {
    libm::exp(x)
}

/// 确定性的自然对数（`ln`）。
///
/// 特殊值：`ln(1) = 0`、`ln(0) = -∞`、`ln(x < 0) = NaN`、`ln(+∞) = +∞`。
#[inline]
#[must_use]
pub fn ln(x: f64) -> f64 {
    libm::log(x)
}

/// 确定性的以 10 为底对数。
///
/// 特殊值与 [`ln`] 一致：`log10(1) = 0`、`log10(0) = -∞`、
/// `log10(x < 0) = NaN`。
#[inline]
#[must_use]
pub fn log10(x: f64) -> f64 {
    libm::log10(x)
}

/// 确定性的 `x^y`，用于非整数与分数指数。
///
/// 这是 `f64::powf` 经批准的唯一替代。指数较小的整数次幂应改写成连乘；大指数不得使用
/// `powi`（见 crate 级“未经批准的用法”清单）。
#[inline]
#[must_use]
pub fn powf(x: f64, y: f64) -> f64 {
    libm::pow(x, y)
}

/// 确定性的平方根。
///
/// IEEE 754 规定平方根是正确舍入的，所以按规范它本就精确；包一层是为了统一，而不是必需。
/// 特殊值：`sqrt(-0) = -0`、`sqrt(x < 0) = NaN`、`sqrt(+∞) = +∞`。
#[inline]
#[must_use]
pub fn sqrt(x: f64) -> f64 {
    libm::sqrt(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 固定的采样网格：小的二次幂分数值、跨量级的值、π 的整数倍（用于实参规约），
    /// 以及边界集合。每个包装测试都复用它，好让全部十二个函数看到同一批输入。
    fn grid() -> Vec<f64> {
        let mut values: Vec<f64> = Vec::new();

        // 精确的二次幂分数值 k/8，k 取 -40..=40。
        for k in -40..=40 {
            values.push(f64::from(k) / 8.0);
        }

        // 宽范围的正规数样本，含远小于量子的值。
        values.extend_from_slice(&[
            -1.0e300, -1.0e6, -1.0e3, -8.0, -3.5, -2.0, -1.5, -1.0, -0.75, -0.5, -0.25, -1.0e-3,
            -1.0e-8, -1.0e-16, -1.0e-300, 1.0e-300, 1.0e-16, 1.0e-8, 1.0e-3, 0.25, 0.5, 0.75, 1.0,
            1.5, 2.0, 3.5, 8.0, 1.0e3, 1.0e6, 1.0e300,
        ]);

        // π 的整数倍用来走到 sin/cos/tan 的实参规约路径。
        for k in -8..=8 {
            values.push(core::f64::consts::PI * f64::from(k));
        }

        values.extend_from_slice(&boundary_inputs());
        values
    }

    /// 规定必须有的一组边界值：零、非规格化数、最小正规数、巨大的有限值，以及非有限值。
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

    /// 逐位比较，并显式处理 NaN；`NaN` 载荷不属于契约，但每个非 NaN 结果（含零的符号）
    /// 都必须逐位一致。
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
        // IEEE 754 规定平方根是正确舍入的，这是唯一允许与 `std` 处处一致的包装。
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
