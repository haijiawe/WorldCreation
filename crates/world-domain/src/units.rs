//! 定点物理单位与唯一的量化规则
//! (`docs/05-domain-runtime-contracts.md` §2.3)。
//!
//! 权威状态绝不保存浮点数。模拟系统内部可以用 `f64` 计算，但进入 `WorldState` 的值
//! 必须经过本模块的辅助函数量化，因此整个代码库只有一条舍入规则。
//!
//! # 量化规则（唯一规则）
//!
//! 1. 拒绝 `NaN` 与 `±Infinity`（[`require_finite`]）。
//! 2. 乘以单位尺度（`scale > 0`，以该单位最小可表示量计），
//!    若乘积不再是有限值则拒绝。
//! 3. 对缩放后的*二进制*值用 [`f64::round`] 舍入，即 halfway away from zero（远离零方向）。
//! 4. 结果超出目标整数范围则拒绝；绝不裁剪、绝不回绕。
//!
//! 第 3 步作用于*二进制*乘积，而不是十进制展开。`1.005` 无法用二进制精确表示，
//! 因此 `CentiCelsius::from_celsius(1.005)` 得到 `100` 而非 `101`。
//! 这是确定性的：相同的 `f64` 输入在每个平台总是产生相同的单位值，
//! 这正是重放保证所需要的。不要把量化值与用其它方式算出的十进制期望值比较。
//!
//! # 负数与溢出
//!
//! 物理量可为负时单位即有符号，各类型会逐一说明。
//! 所有算术都是检查式的：溢出返回 `None`，绝不回绕。范围策略
//! （账目不得为负、质量不得为负）属于拥有该量的领域系统，而不是单位类型本身——
//! 否则单位类型就必须了解每一个使用它的聚合体。

use crate::DomainError;

/// 拒绝 `NaN` 或无穷大的值。
///
/// # Errors
///
/// 对 `NaN` 和正负无穷返回 [`DomainError::NonFiniteFloat`]。
pub fn require_finite(value: f64) -> Result<f64, DomainError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(DomainError::NonFiniteFloat { value })
    }
}

/// `i64::MIN` 作为 `f64`（`-2^63`，可精确表示）。
const I64_MIN_F64: f64 = -9_223_372_036_854_775_808.0;
/// 以 `f64` 表示的 `2^63`：`i64` 的排他上界，因为 `i64::MAX` 无法用 `f64` 精确表示。
const I64_MAX_EXCLUSIVE_F64: f64 = 9_223_372_036_854_775_808.0;

fn checked_scale(scale: i64) -> Result<f64, DomainError> {
    if scale <= 0 {
        return Err(DomainError::InvalidScale { scale });
    }
    Ok(scale as f64)
}

/// 把一个已排除非有限值的 `f64` 量化为 `i64` 定点值。
///
/// `scale` 是构成一个完整单位所需的最小单位数（例如每米 100 厘米时为 `100`）。
/// 精确规则见模块文档。
///
/// # Errors
///
/// - `value` 为 `NaN` 或无穷时返回 [`DomainError::NonFiniteFloat`]；
/// - `scale <= 0` 时返回 [`DomainError::InvalidScale`]；
/// - 缩放后的值溢出 `f64` 或超出 `i64` 范围时返回 [`DomainError::OutOfRange`]。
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
    // `rounded` 是位于 i64 范围内的整数值 f64，因此该转换是精确的。
    Ok(rounded as i64)
}

/// 把一个已排除非有限值的 `f64` 量化为 `i32` 定点值。
///
/// 规则与 [`quantize_scaled_i64`] 相同；`i32` 的边界是闭区间，
/// 因为 `i32::MIN` 与 `i32::MAX` 都能用 `f64` 精确表示。
///
/// # Errors
///
/// 与 [`quantize_scaled_i64`] 相同。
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
    // `rounded` 是位于 i32 范围内的整数值 f64，因此该转换是精确的。
    Ok(rounded as i32)
}

signed_unit! {
    /// 以最小货币单位（例如分）表示的金额。
    ///
    /// 金额绝不使用浮点数。负数可表示，因为负债、退款与更正都是真实存在的；
    /// 账户是否允许为负属于领域策略。
    pub struct Money(i64),
}

signed_unit! {
    /// 以克表示的质量。
    pub struct Grams(i64),
}

signed_unit! {
    /// 以米表示的距离。
    pub struct Meters(i64),
}

signed_unit! {
    /// 以微米表示的水深。
    ///
    /// 这是水文内核的权威水深单位：0.1 mm 等于 100 µm，因此校准得到的 58.8 mm 产流深度
    /// 可以精确表示。报告时转换为 [`Millimetres`]；权威状态绝不使用浮点深度。
    pub struct Micrometres(i64),
}

signed_unit! {
    /// 以毫米表示的水深，用于报告。
    ///
    /// 一个 `Millimetres` 就是一整个毫米；需要亚毫米精度时（例如 58.8 mm）
    /// 请使用 [`Micrometres`]。
    pub struct Millimetres(i64),
}

signed_unit! {
    /// 以平方米表示的面积。
    pub struct SquareMetres(i64),
}

signed_unit! {
    /// 以毫升表示的体积。
    ///
    /// 毫升是权威的水体积单位，因为 `1 µm × 1 m² = 1 mL` 恰好成立；
    /// 升与立方米是报告单位。
    pub struct Millilitres(i64),
}

signed_unit! {
    /// 以升表示的体积，用于报告。
    pub struct Litres(i64),
}

signed_unit! {
    /// 以立方米表示的体积，用于报告与预算。
    pub struct CubicMetres(i64),
}

signed_unit! {
    /// 以摄氏度的百分之一表示的温度。
    pub struct CentiCelsius(i32),
}

signed_unit! {
    /// 以百分之百分之一表示的概率或比率（1 基点 = 0.01%）。
    pub struct BasisPoints(i32),
}

impl Money {
    /// 构成一个完整货币单位所需的最小货币单位数。
    ///
    /// 为 1：`Money` 已经按最小单位计数。
    pub const SCALE: i64 = 1;

    /// 把以最小货币单位计的 `f64` 数值量化。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_minor_units(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::SCALE, "Money").map(Self)
    }
}

impl Grams {
    /// 一克等于多少克：1，`Grams` 已经按克计数。
    pub const SCALE: i64 = 1;

    /// 把以克计的 `f64` 质量量化。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_grams(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::SCALE, "Grams").map(Self)
    }
}

impl Meters {
    /// 一米等于多少米：1，`Meters` 已经按整米计数。
    ///
    /// 采用米分辨率是刻意的：亚米位置属于投影细节而非权威状态，
    /// 较粗的单位能保持重放哈希稳定。
    pub const SCALE: i64 = 1;

    /// 把以米计的 `f64` 距离量化为整米。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_meters(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::SCALE, "Meters").map(Self)
    }
}

impl Micrometres {
    /// 一毫米等于多少微米。
    pub const PER_MILLIMETRE: i64 = 1_000;

    /// 一米等于多少微米。
    pub const PER_METRE: i64 = 1_000_000;

    /// 把以毫米计的 `f64` 深度量化为整微米。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。`58.8` mm 变为 `58_800` µm。
    pub fn from_millimetres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::PER_MILLIMETRE, "Micrometres").map(Self)
    }

    /// 把以微米计的 `f64` 深度量化。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_micrometres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "Micrometres").map(Self)
    }

    /// 转换为整毫米的报告值，按远离零方向四舍五入。
    ///
    /// 仅当结果会溢出 `i64` 时返回 `None`；输入范围使这几乎不可能发生，
    /// 但检查路径保持了规则的一致。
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
    /// 把以毫米计的 `f64` 深度量化为整毫米。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_millimetres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "Millimetres").map(Self)
    }
}

impl SquareMetres {
    /// 一公顷等于多少平方米。
    pub const PER_HECTARE: i64 = 10_000;

    /// 把以平方米计的 `f64` 面积量化为整平方米。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_square_metres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "SquareMetres").map(Self)
    }

    /// 把以公顷计的 `f64` 面积量化为整平方米。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_hectares(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, Self::PER_HECTARE, "SquareMetres").map(Self)
    }
}

impl Millilitres {
    /// 一升等于多少毫升。
    pub const PER_LITRE: i64 = 1_000;

    /// 一立方米等于多少毫升。
    pub const PER_CUBIC_METRE: i64 = 1_000_000;

    /// 把以毫升计的 `f64` 体积量化。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_millilitres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "Millilitres").map(Self)
    }

    /// 某深度覆盖某面积的精确体积：`1 µm × 1 m² = 1 mL`。
    ///
    /// 深度或面积为负，或乘积溢出 `i64` 时返回 `None`。
    #[must_use]
    pub fn from_depth_and_area(depth: Micrometres, area: SquareMetres) -> Option<Self> {
        if depth.get() < 0 || area.get() < 0 {
            return None;
        }
        let product = i128::from(depth.get()).checked_mul(i128::from(area.get()))?;
        let millilitres = i64::try_from(product).ok()?;
        Some(Self(millilitres))
    }

    /// 转换为整升，按远离零方向四舍五入。
    #[must_use]
    pub const fn to_litres_rounded(self) -> Option<Litres> {
        match round_ratio(self.0, Self::PER_LITRE) {
            Some(value) => Some(Litres(value)),
            None => None,
        }
    }

    /// 转换为整立方米，按远离零方向四舍五入。
    #[must_use]
    pub const fn to_cubic_metres_rounded(self) -> Option<CubicMetres> {
        match round_ratio(self.0, Self::PER_CUBIC_METRE) {
            Some(value) => Some(CubicMetres(value)),
            None => None,
        }
    }
}

impl Litres {
    /// 一立方米等于多少升。
    pub const PER_CUBIC_METRE: i64 = 1_000;

    /// 把以升计的 `f64` 体积量化。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_litres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "Litres").map(Self)
    }

    /// 转换为整立方米，按远离零方向四舍五入。
    #[must_use]
    pub const fn to_cubic_metres_rounded(self) -> Option<CubicMetres> {
        match round_ratio(self.0, Self::PER_CUBIC_METRE) {
            Some(value) => Some(CubicMetres(value)),
            None => None,
        }
    }
}

impl CubicMetres {
    /// 把以立方米计的 `f64` 体积量化。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i64`]。
    pub fn from_cubic_metres(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i64(value, 1, "CubicMetres").map(Self)
    }
}

/// 用一个正尺度去除整数，按远离零方向四舍五入，不依赖 `f64`。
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
    /// 一度等于多少百分之一度。
    pub const SCALE: i64 = 100;

    /// 以摄氏度的百分之一表示的绝对零度（`-273.15 °C`）。
    ///
    /// 只作为常量提供：低于它的值没有物理意义，但拒绝这些值是由所属系统执行的领域检查。
    /// 单位类型刻意不编码该策略，因为导入或生成的数据会在边界处校验，
    /// 在那里拒绝时能附带上下文报告。
    pub const ABSOLUTE_ZERO: Self = Self(-27_315);

    /// 把以摄氏度计的 `f64` 温度量化。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i32`]。
    pub fn from_celsius(value: f64) -> Result<Self, DomainError> {
        quantize_scaled_i32(value, Self::SCALE, "CentiCelsius").map(Self)
    }
}

impl BasisPoints {
    /// 一个完整单位（100%）等于多少基点。
    pub const SCALE: i64 = 10_000;

    /// 百分之百。
    pub const HUNDRED_PERCENT: Self = Self(10_000);

    /// 把 `0.0..=1.0` 范围内的 `f64` 比率量化为基点（`0.5` -> `5000`）。
    ///
    /// # Errors
    ///
    /// 见 [`quantize_scaled_i32`]。超出 `0.0..=1.0` 的比率在*此*不拒绝：
    /// 杠杆与超额认购是真实存在的，范围由所属领域决定。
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
        // 1.005 存储为略小于 1.005 的值，因此缩放后的乘积向下舍入。
        // 该规则刻意作用于二进制值；本测试固定了这一结果。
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

        // i32 的边界可以精确表示，因此两端都是闭区间。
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
