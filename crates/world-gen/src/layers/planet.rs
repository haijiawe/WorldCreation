//! CAP-015：行星 LOD 数据模型——三个层级、一条记录，丢字段不在 UI 侧发生。
//!
//! # 为什么由生成器而非 UI 决定一颗行星承载多少
//!
//! 一个宇宙最多包含 [`crate::universe::MAX_UNIVERSE_SYSTEMS`] 个恒星系，每个系最多
//! [`crate::universe::MAX_PLANETS_PER_SYSTEM`] 颗行星。若为其中每一颗都生成完整的
//! [`WorldOutput`]（L0..L6），既会撑爆 CPU 预算，也会撑爆编码预算：存下来的宇宙将
//! 携带几十个无人查看的世界。旧 studio 的做法正好相反——它先全都生成，再让地图
//! 视图把字段丢弃——这正是“我们对这颗行星了解多少”无法从数据中得到答案的原因。
//!
//! 本模块把这个答案做成一个字段 [`PlanetRecord::lod`]，其取值是一个封闭的三层集合：
//!
//! | tier | 生成器计算了什么 | `detail` |
//! |---|---|---|
//! | [`PlanetLod::Full`] | 完整的 `WorldOutput`（L0..L6） | `Some(Box<WorldOutput>)` |
//! | [`PlanetLod::Reduced`] | 逐行星抽取：类型、质量、温度、生命 | `None` |
//! | [`PlanetLod::Aggregate`] | 每个轨道分区一个众数分类，不做任何抽取 | `None` |
//!
//! # 一句话概括的不变量
//!
//! `detail.is_some()` **当且仅当** `lod == PlanetLod::Full`。这一点由构造过程保证
//! （[`PlanetRecord::new_summary`] 从不接收 detail，[`PlanetRecord::new_detailed`]
//! 总是产出一个），并由 [`crate::universe::Universe::validate`] 复核，因此 UI 只凭
//! `lod` 即可分支，存储也可以信任这个 `Option` 而无需重新推导层级。
//!
//! # 与 `celestial::PlanetKind` 的关系
//!
//! L1 已经有一个详细的 [`crate::layers::celestial::PlanetKind`]，包含八个变体
//! （`Terrestrial`、`IceGiant`、`Lava`、`Gaia` 等）。宇宙索引不需要这个分辨率：
//! 星图只是给一个点着色。这里的 [`PlanetClass`] 是地图所用的*粗粒度*分类，
//! [`PlanetClass::from_celestial`] 是从详细枚举到此的唯一有文档记录的投影。保留两种
//! 类型是有意为之：合并二者会迫使宇宙索引携带 L1 的词汇，并让将来每个 L1 变体都
//! 成为对地图的破坏性变更。
//!
//! # 状态中不用浮点数
//!
//! 每个存储量都是整数或 [`Fixed`]。[`to_milli`] 只用整数运算把 `Fixed` 换算为千分位，
//! 因此从生成世界到索引记录的投影不会在不同平台之间引入舍入差异。

use serde::{Deserialize, Serialize};
use world_domain::EntityId;

use crate::error::GenError;
use crate::layers::celestial::PlanetKind as CelestialPlanetKind;
use crate::output::WorldOutput;
use crate::types::{Fixed, Layer};

/// 生成器对一颗行星实际计算了多少。
///
/// 判别值就是层级顺序：`0` 表示最详细，`2` 表示最粗略。
/// 切勿重新编号——[`PlanetLod::rank`] 与 serde 表示都依赖它们。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum PlanetLod {
    /// 焦点行星：完整的 [`WorldOutput`] 存放于
    /// [`PlanetRecord::detail`]。
    Full = 0,
    /// 逐行星抽取，不跑世界管线。
    Reduced = 1,
    /// 每个轨道分区一个众数分类；对每颗行星连一次 RNG 抽取都不做。
    Aggregate = 2,
}

impl PlanetLod {
    /// 所有层级，最详细的在前。
    pub const ALL: [Self; 3] = [Self::Full, Self::Reduced, Self::Aggregate];

    /// 稳定的机器可读名称（`full`、`reduced`、`aggregate`）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Reduced => "reduced",
            Self::Aggregate => "aggregate",
        }
    }

    /// 层级顺序：`0` 对应 [`Self::Full`]，`2` 对应 [`Self::Aggregate`]。
    #[must_use]
    pub const fn rank(self) -> u8 {
        self as u8
    }

    /// 该层级的记录是否必须携带 [`PlanetRecord::detail`]。
    ///
    /// 整个 LOD 契约浓缩成这一个谓词：[`Self::Full`] 携带一个，
    /// 其余两个必须不携带。
    #[must_use]
    pub const fn carries_detail(self) -> bool {
        matches!(self, Self::Full)
    }
}

/// 宇宙索引所用的粗粒度行星分类。
///
/// 它为何不是 [`crate::layers::celestial::PlanetKind`]，
/// 见模块文档。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanetClass {
    /// 固态，以岩石和金属为主。
    Rocky,
    /// 氢/氦包层，无表面。
    GasGiant,
    /// 挥发物为主，冻结或覆冰。
    Ice,
    /// 液态水主导的表面。
    Ocean,
    /// 无大气或近无大气的岩石。
    Barren,
}

impl PlanetClass {
    /// 所有类别，按地图图例列出的顺序排列。
    pub const ALL: [Self; 5] = [
        Self::Rocky,
        Self::GasGiant,
        Self::Ice,
        Self::Ocean,
        Self::Barren,
    ];

    /// 稳定的机器可读名称（`rocky`、`gas_giant` 等）。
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

    /// 把 L1 的详细类别投影为地图的粗粒度类别。
    ///
    /// 该映射是全函数，并逐变体注明：
    ///
    /// * `Terrestrial`、`Desert`、`Lava`、`Gaia` → [`Self::Rocky`]（带大气的固态
    ///   表面；地图不区分“温带”与“熔融”，完整记录才区分），
    /// * `GasGiant`、`IceGiant` → [`Self::GasGiant`]，
    /// * `Ocean` → [`Self::Ocean`]，
    /// * `Ice` → [`Self::Ice`]。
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

    /// 该类别合理的最小质量，单位为地球质量的千分之一。
    ///
    /// 仅用于 [`PlanetLod::Reduced`] 与 [`PlanetLod::Aggregate`] 的摘要路径：
    /// [`PlanetLod::Full`] 行星的质量取自生成世界，因此这些边界永远不会覆盖真实值。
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

    /// 该类别合理的最大质量，单位为地球质量的千分之一。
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

    /// 该类别行星究竟能否支持生命。
    ///
    /// 气态巨行星和无大气岩石在任何温度下都不能；[`PlanetLod::Reduced`] 的生命规则会用到它。
    #[must_use]
    pub const fn can_host_life(self) -> bool {
        matches!(self, Self::Rocky | Self::Ocean)
    }
}

/// 摘要记录所陈述的物理事实，打包在一起。
///
/// 归组后 [`PlanetRecord::new_summary`] 的参数个数保持可读，也让摘要可以声称的四个值
/// 集中可见。一颗 [`PlanetLod::Full`] 行星不接收它：这四个值全部从它的
/// [`WorldOutput`] 推导，因此摘要与详情不会彼此漂移。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanetSummary {
    /// 地图的粗粒度分类。
    pub kind: PlanetClass,
    /// 平均地表温度，单位为摄氏度。
    pub mean_temperature_c: Fixed,
    /// 质量，单位为地球质量的千分之一。
    pub mass_earth_milli: u32,
    /// 该行星是否有生物圈。
    pub has_life: bool,
}

/// 宇宙索引中的一颗行星。
///
/// 记录本身是*摘要*；[`Self::detail`] 才是完整世界，且只有 [`PlanetLod::Full`]
/// 行星才有。`orbit_index` 是其所在恒星系内 0 起的轨道位置，在每个系内唯一（由
/// [`crate::universe::Universe::validate`] 校验）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanetRecord {
    /// 稳定标识，在整个宇宙中唯一。
    pub id: EntityId,
    /// 显示名称，取自 [`world_content::ChannelId::PlaceName`]。
    pub name: String,
    /// 在其系统内 0 起的轨道位置。
    pub orbit_index: u8,
    /// 生成器为这颗行星计算了多少。
    pub lod: PlanetLod,
    /// 地图的粗粒度分类。
    pub kind: PlanetClass,
    /// 平均地表温度，单位为摄氏度。
    pub mean_temperature_c: Fixed,
    /// 质量，单位为地球质量的千分之一。
    pub mass_earth_milli: u32,
    /// 该行星是否有生物圈。在 [`PlanetLod::Aggregate`] 下恒为 `false`，
    /// 因为生成器尚未查看那里。
    pub has_life: bool,
    /// 完整世界。当且仅当 [`Self::lod`] 为 [`PlanetLod::Full`] 时为 `Some`。
    pub detail: Option<Box<WorldOutput>>,
}

impl PlanetRecord {
    /// 一条摘要记录（[`PlanetLod::Reduced`] 或 [`PlanetLod::Aggregate`]）。
    ///
    /// 有意不接收 [`WorldOutput`]：这个构造函数*不可能*产出一条带 detail 的记录，
    /// 因此从摘要路径无法破坏 LOD 不变量。
    ///
    /// # Errors
    ///
    /// 当 `lod` 为 [`PlanetLod::Full`] 时返回 [`GenError::Invariant`]：一颗没有
    /// detail 的完整行星正是模型所禁止的状态，因此予以拒绝，而不是以 `detail: None`
    /// 写入。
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

    /// 一条 [`PlanetLod::Full`] 记录，从它所承载的世界投影而来。
    ///
    /// 摘要字段是*从* `detail` *推导*出来的，而不是随它一起传入，因此同一颗行星的两种
    /// 视图不会相互矛盾：调用方无法一边描述气态巨行星一边交来一颗海洋世界。
    ///
    /// # Errors
    ///
    /// 当世界没有主行星时返回 [`GenError::Invariant`]（L1 总会产出一颗，所以这意味
    /// 着管线与本投影不一致）；若温度换算超出 Q20 范围则返回 [`GenError::Quantise`]。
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

    /// 若这颗行星是 [`PlanetLod::Full`]，返回其完整世界。
    #[must_use]
    pub fn detail(&self) -> Option<&WorldOutput> {
        self.detail.as_deref()
    }

    /// 该记录自身是否满足 LOD 不变量。
    ///
    /// `detail.is_some()` 必须等于 `lod.carries_detail()`。保留为方法（而不只是
    /// [`crate::universe::Universe::validate`] 的检查）是为了让测试能针对单颗行星断言。
    #[must_use]
    pub fn lod_is_consistent(&self) -> bool {
        self.detail.is_some() == self.lod.carries_detail()
    }
}

/// 把 [`Fixed`] 值换算为千分位，仅用整数运算。
///
/// 算术为 `i128` 中的 `raw * 1000 / 2^20`，先加上除数的一半，使结果四舍五入到最近
/// （正好的 `.5` 向上取整）。换算全程不出现 `f64`：经过浮点的投影可能在不同目标间
/// 相差一个千分位，而这个投影会写入已存储的索引字段。
#[must_use]
pub fn to_milli(value: Fixed) -> i64 {
    let raw = i128::from(value.raw()) * 1000;
    let half = 1_i128 << (world_math::SCALE_BITS - 1);
    let scaled = (raw + half) >> world_math::SCALE_BITS;
    // `i64::MAX * 1000 / 2^20` 远在 `i64` 范围内，因此该转换不会截断。
    i64::try_from(scaled).unwrap_or(i64::MAX)
}

/// 把 [`Fixed`] 值换算为千分位，并在 `u32` 范围内饱和。
///
/// 用于质量等非负的索引字段；负值会塌缩为 `0` 而非回绕，因为负质量属于生成器缺陷，
/// 索引应把它记为“未知”，而不是“40 亿倍地球质量”。
#[must_use]
pub fn to_milli_u32(value: Fixed) -> u32 {
    u32::try_from(to_milli(value)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{PlanetClass, PlanetLod, to_milli, to_milli_u32};
    use crate::types::Fixed;

    /// 层级顺序是线上契约的一部分（判别值 0、1、2）。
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

    /// 只有 `Full` 可以携带 detail。
    #[test]
    fn only_full_carries_a_detail() {
        assert!(PlanetLod::Full.carries_detail());
        assert!(!PlanetLod::Reduced.carries_detail());
        assert!(!PlanetLod::Aggregate.carries_detail());
    }

    /// 对索引所用的取值，Fixed → 千分位投影是精确的。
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

    /// 每个粗粒度类别都有机器 id 和一个非空的质量区间。
    #[test]
    fn planet_kinds_are_total_and_ordered() {
        for kind in PlanetClass::ALL {
            assert!(!kind.as_str().is_empty());
            assert!(kind.min_mass_milli() < kind.max_mass_milli());
        }
        assert_eq!(PlanetClass::ALL.len(), 5);
    }
}
