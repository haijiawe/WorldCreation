//! 确定性定点量化（D-MATH-1）。
//!
//! 依据：`docs/05-domain-runtime-contracts.md` §2.3（“世界生成内部可以用 `f64`，
//! 但进入 `WorldState` 之前必须先量化”）与 `docs/10-performance-budgets-and-transport.md` §6。
//!
//! # 量纲：Q20，一个整数单位是 `2^-20`
//!
//! [`SCALE_BITS`] 为 20、[`UNITS_PER_UNIT`] 为 `2^20 = 1_048_576`，所以一个整数单位正好是
//! [`QUANTUM`] `= 2^-20 = 9.536_743_164_062_5e-7`
//! （数值单位是米时约 0.95 µm，换成任何单位都是该单位的 9.5e-7）。
//!
//! 这里刻意选**二进制**量纲，而不是十进制的 `1e-6`：
//!
//! 1. 乘 `2` 的幂在二进制浮点里是**精确**的（除溢出与次正规区间外），所以 `x * 2^20` 自己
//!    不引入舍入。于是唯一一次舍入就是平局取偶本身，`quantise` 可证明“只舍入一次”。换
//!    成 `1e-6` 时 `x * 1e6` 会先舍入一次，正好落在 `.5` 边界上的值可能被这一步推过界 ——
//!    这种二次舍入的隐患还随量级不同而异。
//! 2. 正好落在 `.5` 上的值在 Q20 下可精确表示，取偶规则因此是可测的，而不是近似的。
//! 3. 次正规输入同样精确缩放（乘 `2^20` 不会溢出），所以非规格化数只有一个确定答案：
//!    当 `|x| < 0.5 * 2^-20` 时量化为 0，与其他任何小值的处理一致。
//! 4. 可表示范围是 `±i64::MAX * 2^-20 ≈ ±8.8e12` —— 远超世界模拟存储的任何物理量，
//!    同时保住 20 位小数（约 6 位十进制，与设计文档建议的 `1e-6` 相当）。
//!
//! # 舍入模式：就近取整、平局取偶
//!
//! 舍入步骤是 IEEE 754 的 `roundToIntegralTiesToEven`，由 `libm::roundeven` 实现 ——
//! 与本 crate 超越函数用的是同一份固定实现，所以舍入模式既不取决于进程舍入模式，
//! 也不取决于平台。选平局取偶是因为它是 IEEE 754 的默认，在大量样本上无偏，且 `libm`
//! 精确实现了它（不依赖平台相关的 `rint`）。
//!
//! 具体地：`quantise(x) = roundTiesToEven(x * 2^20)`。平局边界上的例子：
//! `0.5` 个量子 → `0`、`1.5` → `2`、`2.5` → `2`、`3.5` → `4`；
//! 负数对称（`-1.5` → `-2`、`-2.5` → `-2`）。
//!
//! # 非有限值与越界输入
//!
//! `NaN`/`±∞` 永远进不了权威状态（`docs/05` §2.3），所以直接拒绝，不做强制转换：
//!
//! * [`QuantiseError::Nan`] —— 输入是 `NaN`（含 `NaN` 载荷）；
//! * [`QuantiseError::Infinite`] —— 输入是 `+∞` 或 `-∞`；
//! * [`QuantiseError::Overflow`] —— 输入有限，但
//!   `x >= `[`MAX_INPUT_EXCLUSIVE`] 或 `x < `[`MIN_INPUT_INCLUSIVE`]；
//!   缩放后的量级装不进 `i64`。
//!
//! 范围边界是精确的：`MAX_INPUT_EXCLUSIVE = 2^43`、`MIN_INPUT_INCLUSIVE = -2^43`，
//! 因为 `i64` 单位数除以 `2^20` 正好得 `2^43`。`-2^43` 量化为 `i64::MIN`；
//! `+2^43` 多走一步，被拒绝（补码里没有 `+2^63`）。[`quantise_saturating`] 则把有限的
//! 越界输入夹到 `i64::MIN`/`i64::MAX`，但依然拒绝 `NaN`/`±∞`。
//!
//! # 非规格化数
//!
//! 非规格化（`subnormal`）输入在这里就是普通有限值：接受、按 `2^20` 精确缩放，
//! 一旦 `|x| < 0.5` 个量子就舍入成 `0`（或舍入成 `-0`，按 `0` 存）。
//! 全程没有 flush-to-zero，所以非规格化数不会被误当成空洞或错误。
//!
//! # 规则：只在边界量化一次，绝不按调用点量化
//!
//! 调用方必须满足下面四条；它们也是本模块作为唯一实现存在的理由：
//!
//! 1. **只跃迁一次。** 值从内部计算（`f64`）进入权威状态、快照载荷或持久化投影的那一刻，
//!    正是它被量化的时候 —— 即每个值只在该边界量化一次。
//! 2. **绝不按调用点量化。** 不要在循环里、在系统的中间算术里，或者“为了保险”在比较之前
//!    量化；那会把已经是整数的值再舍入一遍，使结果取决于某条代码路径跑了多少次。
//! 3. **绝不重复量化。** 量化后的单位是 `i64`；用 [`dequantise`] 转回 `f64` 再量化一次，
//!    只在 `|units| <= 2^53` 时才是恒等，不得拿它当归一化技巧。
//! 4. **绝不带容差比较。** 量化之后就是整数，逐位精确比较
//!    （`docs/05` §2.3：不允许未定义 ε 的浮点比较）。
//!
//! # 逆变换的精确性
//!
//! [`dequantise`] 是 `units as f64 * 2^-20`。乘 2 的幂是精确的；`i64 as f64` 转换在
//! `|units| <= 2^53` 时精确，因此 `quantise(dequantise(u)) == u` 在那里严格成立，超过之后
//! 开始舍入（`dequantise(2^53 + 1)` 得到 `2^53`）。这条边界有测试钉住。

/// 定点表示里的小数位数：量纲是 `2^-SCALE_BITS`。
pub const SCALE_BITS: u32 = 20;

/// 一个整数对应的整数单位数：`2^SCALE_BITS = 1_048_576`。
pub const UNITS_PER_UNIT: i64 = 1 << SCALE_BITS;

/// 一个量化步长，以 `f64` 表示，即 `2^-20`。可精确表示。
pub const QUANTUM: f64 = 1.0 / 1_048_576.0;

/// 仍能量化的最大输入量级，开区间：`2^43`，因为 `2^63` 个单位除以 `2^20` 是 `2^43`。
pub const MAX_INPUT_EXCLUSIVE: f64 = 8_796_093_022_208.0;

/// 仍能量化的最小（最负）输入，闭区间：`-2^43`，正好映射到 `i64::MIN` 个单位。
pub const MIN_INPUT_INCLUSIVE: f64 = -8_796_093_022_208.0;

const UNITS_PER_UNIT_F64: f64 = 1_048_576.0;

/// 一个值为什么无法量化。
///
/// 每个变体都是硬拒绝：不静默夹取，也不让 `NaN` 传播进状态。需要有限值饱和时用
/// [`quantise_saturating`]，那是显式写进文档的策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantiseError {
    /// 输入是 `NaN`。
    Nan,
    /// 输入是 `+∞` 或 `-∞`。
    Infinite,
    /// 输入有限，但落在
    /// `[`[`MIN_INPUT_INCLUSIVE`]`], `[`[`MAX_INPUT_EXCLUSIVE`]`)) 之外。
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

/// 把 `f64` 转成 Q20 定点单位：就近取整、平局取偶。
///
/// # 错误
///
/// 输入是 `NaN` 返回 [`QuantiseError::Nan`]，是 `±∞` 返回 [`QuantiseError::Infinite`]，
/// 有限输入落在 `[MIN_INPUT_INCLUSIVE, MAX_INPUT_EXCLUSIVE)` 之外返回
/// [`QuantiseError::Overflow`]。
///
/// # 示例
///
/// ```
/// # use world_math::{quantise, QUANTUM};
/// assert_eq!(quantise(1.0).unwrap(), 1_048_576);
/// assert_eq!(quantise(QUANTUM).unwrap(), 1);
/// // 1.5 个量子平局取偶：变成 2 个量子。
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
    // `NaN` 已在上面被拒，所以这里一个普通范围判断就够，没有歧义。
    if !(MIN_INPUT_INCLUSIVE..MAX_INPUT_EXCLUSIVE).contains(&value) {
        return Err(QuantiseError::Overflow);
    }
    // 精确：乘 2 的幂在正规区间内不可能舍入。
    let scaled = value * UNITS_PER_UNIT_F64;
    // 就近取整、平局取偶。`libm` 是固定实现，所以不依赖平台 libm 或进程舍入模式。
    let rounded = libm::roundeven(scaled);
    // 按构造在范围内：|rounded| <= 2^63，且正侧边界是开的，所以转换不会饱和。
    Ok(rounded as i64)
}

/// 与 [`quantise`] 相同，但把有限的越界输入夹到 `i64::MIN` /
/// `i64::MAX`，而不是报错。
///
/// # 错误
///
/// 仍然会返回 [`QuantiseError::Nan`] 与 [`QuantiseError::Infinite`]：
/// 饱和只对有限值有定义，非有限输入永远不能变成状态值。
///
/// # 示例
///
/// ```
/// # use world_math::quantise_saturating;
/// assert_eq!(quantise_saturating(1.0e300).unwrap(), i64::MAX);
/// assert_eq!(quantise_saturating(-1.0e300).unwrap(), i64::MIN);
/// // 在范围内，行为与 `quantise` 完全一致。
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

/// 把 Q20 定点单位转回 `f64`。
///
/// 该转换在 `|units| <= 2^53` 时精确（整数在 `f64` 里可精确表示，且乘的是 2 的幂）；
/// 超过之后转换舍入到最近的 `f64`，这是逆变换写入文档并被测试钉住的极限。
///
/// # 示例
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

    /// 正好是半个量子整数倍的值：`(n + 0.5) * QUANTUM` 在 Q20 下可精确表示，
    /// 因此取偶规则是被逐字验证的。
    fn tie_inputs() -> Vec<(f64, i64)> {
        // (n, 期望的取偶结果)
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
            // 精确的半量子（乘 2^-20 是精确的）。
            out.push((exact * QUANTUM, expected));
            // 同量级取负：平局取偶是对称的。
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
        // 2^53 + 1 在 f64 里不可表示，所以逆变换把它舍入成 2^53。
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
        // 比 .5 平局低/高一个量子 ulp，不得被误判成平局。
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
        // 2^43 是第一个溢出的输入。它下面一个 f64 步长是 2^-10
        //（binade [2^42, 2^43) 的 ulp 为 2^-10），所以最后一个被接受的输入
        // 是 2^43 - 2^-10，缩放到正好 2^63 - 1024 个单位。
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
        // i64::MIN 可达；i64::MAX 只能到 +2^43 下方最大的那一格。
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
        // 非规格化数不是错误：只是值比半个量子还小。
        assert_eq!(quantise(f64::MAX.next_down()), Err(QuantiseError::Overflow));
    }

    #[test]
    fn negative_zero_quantises_to_zero() {
        assert_eq!(quantise(0.0), Ok(0));
        assert_eq!(quantise(-0.0), Ok(0));
        // ……而且符号不会被夹带进整数域。
        assert_eq!(dequantise(0).to_bits(), 0f64.to_bits());
    }

    #[test]
    fn smallest_positive_and_negative_quantum_values() {
        // 略小于半个量子舍入成 0；略大于则舍入成 1。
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
        // 在范围内与带检查的版本一致。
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
                    // 只有两个越界极端可以失败，且只能以 Overflow 失败。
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
        // 独立 oracle：std 的 `round_ties_even`（测试构建有 std）。
        // 若 `libm::roundeven` 哪天换了模式，这里会变红。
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
