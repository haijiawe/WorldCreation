//! 各层共用的词汇表：层的顺序、Q20 边界类型以及跨层反馈记录。
//!
//! 此处不依赖任何特定层的数据结构。各层载荷位于 [`crate::layers`]，正因如此，
//! L2..L6 的实现者才能给自己的结构体新增字段而不必改动本模块。

use core::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use world_math::{QUANTUM, dequantise, quantise};

use crate::config::{WorldRecipe, WorldSeed};
use crate::error::GenError;
use crate::version::GeneratorVersion;

/// 一个 Q20 定点数：以 `i64` 表示 `2^-20` 的单位数。
///
/// # 为何用包装类型而不是 `f64`
///
/// 生成过程以 `f64` 计算，再通过这些字段把世界交接出去，因此权威输出不可能包含
/// `NaN`、`±∞`，或与自身比较不相等的值。整数还让快照字节天然可复现：
/// 黄金测试会逐字节比较 `postcard` 输出。
///
/// # 编码
///
/// 序列化为 *精确* Q20 值对应的 `f64`（[`Self::to_f64`] 按 `2^-20` 缩放，这在二进制
/// 浮点中恰好精确），因此 JSON 保持可读，同时载荷在多次运行间保持字节稳定。反序列化会
/// 拒绝 `NaN`、`±∞` 及超出 Q20 范围的数量级，而不是强行转换。
///
/// # 范围
///
/// `±i64::MAX * 2^-20 ≈ ±8.8e12`，也就是 [`world_math::quantise`] 的范围。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fixed(i64);

impl Fixed {
    /// 零。
    pub const ZERO: Self = Self(0);

    /// 一（`1.0`）。
    pub const ONE: Self = Self(1 << world_math::SCALE_BITS);

    /// 一个 Q20 步长，`2^-20`。
    pub const QUANTUM: f64 = QUANTUM;

    /// 直接包装原始 Q20 单位，不做转换。
    ///
    /// 适用于编译期表格，以及解码一个已经量化的值；凡经过计算得到的一律用
    /// [`Self::from_f64`]。
    #[must_use]
    pub const fn from_raw(units: i64) -> Self {
        Self(units)
    }

    /// 包装一个整数（`whole * 2^20`），用于编译期表格。
    ///
    /// # Panics
    ///
    /// 若 `whole` 超出 Q20 范围，则在编译期（const 求值）触发 panic。这是有意为之：
    /// 超出 `±8.8e12` 的表格常量就是 bug。
    #[must_use]
    pub const fn from_whole(whole: i64) -> Self {
        Self(whole << world_math::SCALE_BITS)
    }

    /// 包装千分数（`milli / 1000`），四舍五入到最近的 Q20 步长，用于
    /// `0.27` 之类的编译期表格。
    ///
    /// 采用「半数远离零」的舍入，使表格常量对本 crate 用到的每个值都与
    /// [`world_math::quantise`] 一致；无论哪种情况，黄金测试都会钉住结果的比特。
    ///
    /// # Panics
    ///
    /// 若 `milli` 超出 Q20 范围，则在编译期触发 panic。
    #[must_use]
    pub const fn from_milli(milli: i64) -> Self {
        let half = if milli >= 0 { 500 } else { -500 };
        Self((milli << world_math::SCALE_BITS).saturating_add(half) / 1000)
    }

    /// 把一个 `f64` 量化为 Q20 单位（就近取整，平局取偶）。
    ///
    /// # Errors
    ///
    /// 对 `NaN`、`±∞` 或超出 Q20 范围的数量级，返回 [`GenError::Quantise`]。
    /// 调用方不得预先舍入：只在边界处量化一次。
    pub fn from_f64(value: f64) -> Result<Self, GenError> {
        quantise(value).map(Self).map_err(GenError::from)
    }

    /// 原始 Q20 单位。
    #[must_use]
    pub const fn raw(self) -> i64 {
        self.0
    }

    /// 这些单位的精确 `f64` 值。
    #[must_use]
    pub fn to_f64(self) -> f64 {
        dequantise(self.0)
    }

    /// 钳制到闭区间 `[low, high]`。
    #[must_use]
    pub fn clamp(self, low: Self, high: Self) -> Self {
        Self(self.0.clamp(low.0, high.0))
    }
}

impl fmt::Display for Fixed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.to_f64(), formatter)
    }
}

// `Fixed` 在传输线上以 **原始 Q20 整数** 传送，绝不用 `f64`。
//
// `f64` 在 JSON dump 里看起来更友好，但对一个以确定性为关键的类型而言是错误的传输格式，
// 因为它并非到 `i64` 的完整双射：经由 `f64` 往返会在范围底部附近丢失一个单位
// （`i64::MIN + 1` 会变回 `i64::MIN`），而 `i64::MAX` 根本无法解码，
// 因为它最接近的 `f64` 会舍入到可表示范围之外。
// 生成过程永不产生这两个值，但保存/加载路径不能永远依赖这一点成立，
// 而且 `--check` 风格的黄金测试要的是精确而非「接近」的字节流。
//
// 整数形式也正是人类查看 diff 时想要的：相邻的两个量子按整数精确比较，
// 而它们的 `f64` dump 可能打印出相同的十进制数。
impl Serialize for Fixed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(self.0)
    }
}

impl<'de> Deserialize<'de> for Fixed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(i64::deserialize(deserializer)?))
    }
}

/// 一个生成层，按流水线顺序排列。
///
/// 判别值即流水线位置：`MetaPhysics` 为 `0`，`Narrative` 为 `6`。
/// 永不重新编号；新层一律追加。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Layer {
    /// L0 —— 宇宙基本规则：时空、物质、因果、常数。
    MetaPhysics = 0,
    /// L1 —— 恒星、其行星、卫星与宜居带。
    Celestial = 1,
    /// L2 —— 板块、地形、火山活动与地震活动。
    Geology = 2,
    /// L3 —— 气候带、温度与降水。
    Climate = 3,
    /// L4 —— 生物群系、物种、食物网与智慧物种。
    Biosphere = 4,
    /// L5 —— 文明、社会与技术。
    Civilization = 5,
    /// L6 —— 叙事事件、命运锚点与时间线。
    Narrative = 6,
}

impl Layer {
    /// 所有层，按流水线顺序排列。
    pub const ALL: [Self; 7] = [
        Self::MetaPhysics,
        Self::Celestial,
        Self::Geology,
        Self::Climate,
        Self::Biosphere,
        Self::Civilization,
        Self::Narrative,
    ];

    /// 层的数量。
    pub const COUNT: usize = Self::ALL.len();

    /// 稳定的机器可读名称（`meta_physics`、`celestial`……）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MetaPhysics => "meta_physics",
            Self::Celestial => "celestial",
            Self::Geology => "geology",
            Self::Climate => "climate",
            Self::Biosphere => "biosphere",
            Self::Civilization => "civilization",
            Self::Narrative => "narrative",
        }
    }

    /// 含层号的人类可读标签（`L0 meta-physics`）。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::MetaPhysics => "L0 meta-physics",
            Self::Celestial => "L1 celestial",
            Self::Geology => "L2 geology",
            Self::Climate => "L3 climate",
            Self::Biosphere => "L4 biosphere",
            Self::Civilization => "L5 civilization",
            Self::Narrative => "L6 narrative",
        }
    }

    /// 流水线位置，L0 为 `0`。
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// [`FeedbackEdge`] 记录的是哪一种有向依赖。
///
/// 这六种正是旧实现 `deriveCrossLayerFeedback` 的六个分组
/// （`VirtualWorldEngine.ts:98-141`）；它们是 *在输出中可观察* 的跨层耦合，
/// 而非在生成过程中被静默施加。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackKind {
    /// L0 → L4：魔力精质传导进生物。
    PhysicsToBiology = 0,
    /// L2 → L3：强烈的火山活动使气候变暖变干。
    GeologyToClimate = 1,
    /// L3 → L4：雨量充沛的热带雨林驱动生物多样性。
    ClimateToBiology = 2,
    /// L4 → L5：具备火与操作器官的智慧物种建立文明。
    BiologyToCivilization = 3,
    /// L5 → L3：工业化的人口改变气候。
    CivilizationToClimate = 4,
    /// L5 → L2：工业化的人口改变地质（采掘）。
    CivilizationToGeology = 5,
}

impl FeedbackKind {
    /// 所有种类，按推导发出它们的顺序排列。
    pub const ALL: [Self; 6] = [
        Self::PhysicsToBiology,
        Self::GeologyToClimate,
        Self::ClimateToBiology,
        Self::BiologyToCivilization,
        Self::CivilizationToClimate,
        Self::CivilizationToGeology,
    ];

    /// 该耦合的上游层。
    #[must_use]
    pub const fn from_layer(self) -> Layer {
        match self {
            Self::PhysicsToBiology => Layer::MetaPhysics,
            Self::GeologyToClimate => Layer::Geology,
            Self::ClimateToBiology => Layer::Climate,
            Self::BiologyToCivilization => Layer::Biosphere,
            Self::CivilizationToClimate | Self::CivilizationToGeology => Layer::Civilization,
        }
    }

    /// 该耦合的下游层。
    #[must_use]
    pub const fn to_layer(self) -> Layer {
        match self {
            Self::PhysicsToBiology => Layer::Biosphere,
            Self::GeologyToClimate | Self::CivilizationToClimate => Layer::Climate,
            Self::ClimateToBiology => Layer::Biosphere,
            Self::BiologyToCivilization => Layer::Civilization,
            Self::CivilizationToGeology => Layer::Geology,
        }
    }

    /// 稳定的机器可读名称（`physics_to_biology`……）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PhysicsToBiology => "physics_to_biology",
            Self::GeologyToClimate => "geology_to_climate",
            Self::ClimateToBiology => "climate_to_biology",
            Self::BiologyToCivilization => "biology_to_civilization",
            Self::CivilizationToClimate => "civilization_to_climate",
            Self::CivilizationToGeology => "civilization_to_geology",
        }
    }
}

impl fmt::Display for FeedbackKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一条被观测到的跨层依赖。
///
/// 这条边是 *证据*，不是指令：触发它的那个值保留在 [`Self::trigger`] 中，
/// 好让 UI（或后续层）能解释该耦合而无需重新推导。文本被刻意排除 —— 散文属于
/// 叙事层，不属于状态（`docs/05` §2.3 精神：不把散文当作数据）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackEdge {
    /// 观测到的是哪种耦合。
    pub kind: FeedbackKind,
    /// 越过阈值的上游量，采用该量自身的单位
    /// （电导率、份额、毫米、以 `0`/`1` 表示的布尔值，或人口计数）。
    pub trigger: Fixed,
}

impl FeedbackEdge {
    /// 上游层，[`FeedbackKind::from_layer`] 的便捷封装。
    #[must_use]
    pub const fn from_layer(&self) -> Layer {
        self.kind.from_layer()
    }

    /// 下游层，[`FeedbackKind::to_layer`] 的便捷封装。
    #[must_use]
    pub const fn to_layer(&self) -> Layer {
        self.kind.to_layer()
    }
}

/// 生成一个世界时观测到的跨层耦合。
///
/// 按 [`FeedbackKind::ALL`] 的顺序发出，因此该向量无需排序即可在多次运行间保持稳定。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossLayerFeedback {
    /// 每个真正触发的耦合对应一条记录。
    pub edges: Vec<FeedbackEdge>,
    /// 预留给叙事亮点。本版本中为空：旧实现同样返回一个恒为空数组
    /// （`VirtualWorldEngine.ts:98-141`）。
    pub narrative_highlights: Vec<String>,
}

impl CrossLayerFeedback {
    /// 空记录（没有耦合触发）。
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// 已触发的边数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.edges.len()
    }

    /// 是否没有任何耦合触发。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    /// `kind` 这种耦合是否触发。
    #[must_use]
    pub fn contains(&self, kind: FeedbackKind) -> bool {
        self.edges.iter().any(|edge| edge.kind == kind)
    }
}

/// [`crate::generate`] 所需的一切。
///
/// `expected_generator_version` 是调用方想要重新生成的那个 *已存储* 版本
/// （例如从快照读出）。当它存在且不等于 [`crate::CURRENT_GENERATOR_VERSION`] 时，
/// 生成会被拒绝，而不是从同一根种子静默生成出另一个不同的世界。
#[derive(Debug, Clone, PartialEq)]
pub struct WorldGenInput {
    /// 描述要构建的世界的配方。
    pub recipe: WorldRecipe,
    /// 可选的版本闸门：调用方期望的生成器版本。
    pub expected_generator_version: Option<GeneratorVersion>,
    /// 可选的种子链覆盖口：只改写某一层派生出的种子，其余层照常从它下游派生。
    ///
    /// 存在的理由是 R2 的出口判据「改任一层 seed，下游必变」需要一个**能判别接没接线**的
    /// 测试：同一根种子、只改某一层的派生结果，其余不变。没有这个口子，测试只能改根种子，
    /// 而那连「七层用的是层种子还是根种子」都区分不出来。
    ///
    /// 正常生成永远把它留作 `None`；它不是配方的一部分，也不进 `WorldOutput`。
    pub seed_override: Option<(crate::seeds::Scale, WorldSeed)>,
}

impl WorldGenInput {
    /// 一个不带版本闸门的请求。
    #[must_use]
    pub fn new(recipe: WorldRecipe) -> Self {
        Self {
            recipe,
            expected_generator_version: None,
            seed_override: None,
        }
    }

    /// 只改写某一层派生的种子（诊断与判别力测试用）。
    ///
    /// 改的是「这一层派生出了什么」，不是「怎么派生」：该层的父节点保持原值，子节点全部按新值
    /// 重新派生。因此它恰好检验「下游必变」这一条。
    #[must_use]
    pub fn with_seed_override(mut self, scale: crate::seeds::Scale, seed: WorldSeed) -> Self {
        self.seed_override = Some((scale, seed));
        self
    }

    /// 为本请求添加版本闸门。
    #[must_use]
    pub fn with_expected_generator_version(mut self, version: GeneratorVersion) -> Self {
        self.expected_generator_version = Some(version);
        self
    }

    /// 配方的世界种子，用于日志与错误上下文。
    #[must_use]
    pub const fn seed(&self) -> WorldSeed {
        self.recipe.seed
    }
}

#[cfg(test)]
mod tests {
    use super::Fixed;

    /// 传输形式是原始 Q20 整数 —— 参见 `Serialize` 实现上的注释。
    /// 这些用例正是 `f64` 无法承载的那些。
    #[test]
    fn fixed_survives_the_wire_at_the_extremes_of_i64() {
        for raw in [i64::MAX, i64::MIN, i64::MIN + 1, i64::MAX - 1, 0, -1, 1] {
            let value = Fixed::from_raw(raw);
            let bytes = postcard::to_allocvec(&value).expect("encoding a Fixed cannot fail");
            let back: Fixed = postcard::from_bytes(&bytes).expect("decoding a Fixed cannot fail");
            assert_eq!(back, value, "raw {raw} did not survive the wire");
            assert_eq!(back.raw(), raw);
        }
    }

    /// 一个量子的步长必须在传输线上可见：正是这个性质让 `f64` 不可接受
    /// （相邻的两个量子会打印出相同的十进制数）。
    #[test]
    fn one_quantum_is_one_integer_step_and_never_collapses() {
        let base = 1_048_576_i64;
        let a = postcard::to_allocvec(&Fixed::from_raw(base)).unwrap();
        let b = postcard::to_allocvec(&Fixed::from_raw(base + 1)).unwrap();
        assert_ne!(a, b, "adjacent quanta must not encode to the same bytes");
        let decoded: Fixed = postcard::from_bytes(&b).unwrap();
        assert_eq!(decoded.raw() - Fixed::from_raw(base).raw(), 1);
    }

    /// `Display` 保持面向人类的十进制，好让日志行与 `assert_eq!`
    /// 消息读起来仍像人们亲手输入的数值。
    #[test]
    fn display_still_prints_a_decimal_number() {
        assert_eq!(Fixed::from_whole(3).to_string(), "3");
        assert_eq!(Fixed::from_milli(1500).to_string(), "1.5");
    }
}
