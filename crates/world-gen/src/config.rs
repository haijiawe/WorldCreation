//! 世界配方：调用方提出的要求，以及预设如何补齐空缺。
//!
//! # 两种形态，一种含义
//!
//! [`WorldRecipe`] 是*输入*形态：一个必需的 [`WorldSeed`]、一个 [`Archetype`]，
//! 以及一组 `Option` 字段——`Some` 表示「调用方已决定此项」，`None` 表示「交由
//! 原型预设决定」。
//!
//! [`ResolvedRecipe`] 是*已解析*形态：每个字段都是具体值，由 [`WorldRecipe::merge`]
//! 产出。各层只会看到已解析形态，因此某一层永远不必追问「这个字段被覆盖过吗？」。
//!
//! # 优先级：预设优先，显式字段其次
//!
//! 合并逻辑沿用旧的 `applyArchetypePresets`（`VirtualWorldEngine.ts:87-92`）：
//! `{ ...preset, ...recipe }` —— 显式设置的字段总是逐字段覆盖原型的值。不存在
//! 「部分原型」的概念，字段之间也没有顺序依赖。
//!
//! # 校验
//!
//! [`WorldRecipe::validate`] 校验输入，[`WorldRecipe::merge`] 会先调用它，
//! 因此非法配方永远无法进入任何一层。取值范围来自旧的配方规范（`worldRecipe.ts`）：
//! `resource_abundance 0..=5`、`tech_level 0..=10`、`tectonic_activity 0..=1`、
//! `sapient_species_count 0..=8`、`fate_anchors_count 0..=12`。

use core::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::ConfigError;

/// 世界种子。**零不是合法种子。**
///
/// 零被保留：RNG 契约在任何地方都不把它当作真实世界，而未设置／未初始化的种子字段
/// 会静默地默认成它。因此构造过程拒绝 `0`（[`ConfigError::ZeroSeed`]），反序列化时
/// 同样拒绝。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorldSeed(u64);

impl WorldSeed {
    /// 可接受的最小种子。
    pub const MIN: u64 = 1;

    /// 可接受的最大种子。
    pub const MAX: u64 = u64::MAX;

    /// 种子 `1`，可在 `const` 上下文中作为确定性回退值。
    pub const ONE: Self = Self(1);

    /// 校验并包装一个原始种子。
    ///
    /// # 错误
    ///
    /// 当 `raw == 0` 时返回 [`ConfigError::ZeroSeed`]。
    pub const fn new(raw: u64) -> Result<Self, ConfigError> {
        if raw == 0 {
            Err(ConfigError::ZeroSeed)
        } else {
            Ok(Self(raw))
        }
    }

    /// 原始种子。
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for WorldSeed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl Serialize for WorldSeed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(self.0)
    }
}

impl<'de> Deserialize<'de> for WorldSeed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u64::deserialize(deserializer)?;
        Self::new(raw).map_err(serde::de::Error::custom)
    }
}

/// 世界原型，即配方从哪个预设出发。
///
/// 十一个变体是旧的 `ARCHETYPE_PRESETS`（`VirtualWorldEngine.ts:21-85`）再加上
/// `custom`。serde 名称就是旧的字符串 id，属于落盘契约的一部分：重命名其中任何一个
/// 都是会破坏快照的改动。
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Archetype {
    /// 类地：一个智慧物种，无魔法，全局叙事缩放。
    #[serde(rename = "realistic_earth")]
    #[default]
    RealisticEarth,
    /// 高魔：两个智慧物种，五个命运锚点，区域缩放。
    #[serde(rename = "high_fantasy")]
    HighFantasy,
    /// 低魔：一个智慧物种，三个命运锚点，区域缩放。
    #[serde(rename = "low_fantasy")]
    LowFantasy,
    /// 科幻：一个智慧物种，无命运锚点，全局缩放。
    ScienceFiction,
    /// 垂死世界：一个智慧物种，四个命运锚点，局部缩放。
    DyingEarth,
    /// 海洋世界：一个智慧物种，区域缩放。
    OceanWorld,
    /// 沙漠世界：一个智慧物种，区域缩放。
    DesertWorld,
    /// 冰封世界：一个智慧物种，局部缩放。
    IceWorld,
    /// 丛林世界：一个智慧物种，区域缩放。
    JungleWorld,
    /// 双星系统：一个智慧物种，全局缩放。
    BinaryStar,
    /// 完全不带预设主张：每个字段都保持中性默认值。
    Custom,
}

impl Archetype {
    /// 所有原型，按旧预设顺序排列。
    pub const ALL: [Self; 11] = [
        Self::RealisticEarth,
        Self::HighFantasy,
        Self::LowFantasy,
        Self::ScienceFiction,
        Self::DyingEarth,
        Self::OceanWorld,
        Self::DesertWorld,
        Self::IceWorld,
        Self::JungleWorld,
        Self::BinaryStar,
        Self::Custom,
    ];

    /// 稳定的机器可读 id（`realistic_earth` 等）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RealisticEarth => "realistic_earth",
            Self::HighFantasy => "high_fantasy",
            Self::LowFantasy => "low_fantasy",
            Self::ScienceFiction => "science_fiction",
            Self::DyingEarth => "dying_earth",
            Self::OceanWorld => "ocean_world",
            Self::DesertWorld => "desert_world",
            Self::IceWorld => "ice_world",
            Self::JungleWorld => "jungle_world",
            Self::BinaryStar => "binary_star",
            Self::Custom => "custom",
        }
    }

    /// 预设的默认世界名，沿用旧的中文措辞。
    #[must_use]
    pub const fn default_name(self) -> &'static str {
        match self {
            Self::RealisticEarth => "类地世界",
            Self::HighFantasy => "高魔世界",
            Self::LowFantasy => "低魔世界",
            Self::ScienceFiction => "科幻世界",
            Self::DyingEarth => "垂死世界",
            Self::OceanWorld => "海洋世界",
            Self::DesertWorld => "沙漠世界",
            Self::IceWorld => "冰封世界",
            Self::JungleWorld => "丛林世界",
            Self::BinaryStar => "双星世界",
            Self::Custom => "自定义世界",
        }
    }

    /// 此原型对应的预设。
    #[must_use]
    pub const fn preset(self) -> ArchetypePreset {
        match self {
            Self::RealisticEarth => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Global,
                fate_anchors_count: 0,
                requires_habitable_planet: true,
            },
            Self::HighFantasy => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 2,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 5,
                requires_habitable_planet: true,
            },
            Self::LowFantasy => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 3,
                requires_habitable_planet: true,
            },
            Self::ScienceFiction => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Global,
                fate_anchors_count: 0,
                requires_habitable_planet: true,
            },
            Self::DyingEarth => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Local,
                fate_anchors_count: 4,
                requires_habitable_planet: true,
            },
            Self::OceanWorld => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 0,
                requires_habitable_planet: true,
            },
            Self::DesertWorld => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 0,
                requires_habitable_planet: false,
            },
            Self::IceWorld => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Local,
                fate_anchors_count: 0,
                requires_habitable_planet: false,
            },
            Self::JungleWorld => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Regional,
                fate_anchors_count: 0,
                requires_habitable_planet: true,
            },
            Self::BinaryStar => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Global,
                fate_anchors_count: 0,
                requires_habitable_planet: false,
            },
            Self::Custom => ArchetypePreset {
                archetype: self,
                name: self.default_name(),
                allow_sapient: true,
                sapient_species_count: 1,
                narrative_zoom: ZoomLevel::Global,
                fate_anchors_count: 0,
                requires_habitable_planet: false,
            },
        }
    }
}

impl fmt::Display for Archetype {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 原型在显式配方字段覆盖之前所提供的取值。
///
/// 这里的每个字段*同时*也是 [`WorldRecipe`] 的字段，因此「先预设后覆盖」是逐字段
/// 对应的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchetypePreset {
    /// 此预设所属的原型。
    pub archetype: Archetype,
    /// 默认世界名（中文，与旧预设一致）。
    pub name: &'static str,
    /// 是否允许智慧物种存在。
    pub allow_sapient: bool,
    /// 目标智慧物种数量（`0..=8`）。
    pub sapient_species_count: u16,
    /// 叙事缩放层级。
    pub narrative_zoom: ZoomLevel,
    /// 叙事层应放置的命运锚点数量（`0..=12`）。
    pub fate_anchors_count: u16,
    /// L1 是否必须提供一颗宜居的主行星。
    ///
    /// 对旧 `needsHabitable` 列表所覆盖的六种原型为真；当恰好没有行星宜居时，L1 会
    /// 强制主行星宜居，而不是失败。调用方不可覆盖：这是原型的属性，而不是一个可调
    /// 旋钮。
    pub requires_habitable_planet: bool,
}

/// 叙事缩放层级（`local | regional | global | cosmic`）。
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ZoomLevel {
    /// 一个聚落及其周边。
    Local,
    /// 一个区域及其势力。
    Regional,
    /// 整颗行星。
    #[default]
    Global,
    /// 行星际尺度。
    Cosmic,
    /// 单个人物。
    Personal,
}

impl ZoomLevel {
    /// 稳定的机器可读 id。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Regional => "regional",
            Self::Global => "global",
            Self::Cosmic => "cosmic",
            Self::Personal => "personal",
        }
    }
}

impl fmt::Display for ZoomLevel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 本世界生命的基础生化类型。
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Biochemistry {
    /// 碳基，液态水溶剂（地球）。
    #[default]
    CarbonWater,
    /// 硅基，液态氨溶剂。
    SiliconAmmonia,
    /// 砷硫代谢。
    ArsenicSulfur,
    /// 模型叫不出名字的类型。
    Exotic,
}

impl Biochemistry {
    /// 稳定的机器可读 id。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CarbonWater => "carbon_water",
            Self::SiliconAmmonia => "silicon_ammonia",
            Self::ArsenicSulfur => "arsenic_sulfur",
            Self::Exotic => "exotic",
        }
    }
}

impl fmt::Display for Biochemistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 模拟宇宙中时间的方向。
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum TimeDirection {
    /// 单向（通常情况）。
    #[default]
    Linear,
    /// 时间成环；相同事件反复发生。
    Cyclic,
    /// 时间分叉；可能出现悖论。
    Branching,
}

impl TimeDirection {
    /// 稳定的机器可读 id。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Cyclic => "cyclic",
            Self::Branching => "branching",
        }
    }
}

/// 因果约束的严格程度。
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Determinism {
    /// 每个事件都已确定；观察不到随机性。
    Strict,
    /// 个体随机，统计上可预测。
    #[default]
    Statistical,
    /// 随机，唯有命运锚点是固定点。
    FateAnchored,
}

impl Determinism {
    /// 稳定的机器可读 id。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Statistical => "statistical",
            Self::FateAnchored => "fate_anchored",
        }
    }
}

impl fmt::Display for Determinism {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 调用方对 L0 元物理的覆盖。
///
/// 每个字段都是 `Option`：`Some` 整体替换原型推导出的值，`None` 保留它。字段集合
/// 就是旧的 `MetaPhysicsConfig` 覆盖层（`MetaPhysicsLayer.ts:67-99`），未删减任何一项。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetaPhysicsOverrides {
    /// 空间维度，取 `3`、`4`、`5` 之一。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<u8>,
    /// 时间的方向。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_direction: Option<TimeDirection>,
    /// 世界单位下的光速（`1.0` = 地球）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_speed: Option<f64>,
    /// 以 g 计的表面重力（`1.0` = 地球）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gravity_strength: Option<f64>,
    /// 稳定元素数量（`1..=200`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_count: Option<u16>,
    /// 拥有稳定同位素的元素占比（`0..=1`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable_isotope_ratio: Option<f64>,
    /// 暗物质密度倍率（`0..=1`）。在 L1 中缩放恒星光度。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark_matter_density: Option<f64>,
    /// 是否允许存在魔法精华。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_magic_essence: Option<bool>,
    /// 魔法精华的传导能力（`0..=1`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mana_conductivity: Option<f64>,
    /// 魔法精华每 tick 的衰减速率（`0..=1`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mana_decay_rate: Option<f64>,
    /// 因果约束的严格程度。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub determinism: Option<Determinism>,
    /// 可观测随机性的种子。默认为世界种子。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub randomness_seed: Option<u64>,
    /// 是否存在命运锚点。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fate_anchors: Option<bool>,
    /// 因果上可容忍的最深悖论。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_paradox_depth: Option<u8>,
    /// 世界单位下的普朗克常数（`1.0` = 地球）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planck_constant: Option<f64>,
    /// 世界单位下的精细结构常数（`1.0` = 地球）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fine_structure: Option<f64>,
    /// 世界单位下的强核力耦合（`1.0` = 地球）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strong_force: Option<f64>,
}

impl MetaPhysicsOverrides {
    /// 是否每个覆盖都是 `None`，即完全由原型决定。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// 调用方提出的世界请求。
///
/// # 必需与可选
///
/// [`Self::seed`] 是必需的（并在构造时校验）；其余都是覆盖，通过 [`Self::merge`]
/// 回退到原型预设。`archetype` 默认取 [`Archetype::RealisticEarth`]。
///
/// # 编码
///
/// 字段名是落盘契约的一部分；未知字段会被拒绝，以免一个拼写错误悄悄产出不同的世界。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldRecipe {
    /// 世界种子。必需：没有种子的配方不成其为世界。
    pub seed: WorldSeed,
    /// 起始原型预设。
    #[serde(default)]
    pub archetype: Archetype,
    /// 世界名覆盖。默认为原型的名称。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 文明名覆盖（`None` 表示交给 L5 命名）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub civilization_name: Option<String>,
    /// 资源丰度，`0..=5`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_abundance: Option<f64>,
    /// 起始科技水平，`0..=10`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tech_level: Option<f64>,
    /// 构造活动强度，`0..=1`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tectonic_activity: Option<f64>,
    /// 是否允许智慧生命存在。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_sapient: Option<bool>,
    /// 目标智慧物种数量，`0..=8`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sapient_species_count: Option<u16>,
    /// 生物圈物种容量，`1..=1024`；必须不少于
    /// `sapient_species_count`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub species_cap: Option<u16>,
    /// 叙事命运锚点数量，`0..=12`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fate_anchors_count: Option<u16>,
    /// 叙事缩放层级。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrative_zoom: Option<ZoomLevel>,
    /// 基础生化类型。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biochemistry: Option<Biochemistry>,
    /// L0 覆盖，逐字段叠加在原型的取值之上。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_physics: Option<MetaPhysicsOverrides>,
}

impl WorldRecipe {
    /// 只带种子的配方：其余一切由原型预设决定。
    #[must_use]
    pub fn new(seed: WorldSeed) -> Self {
        Self {
            seed,
            archetype: Archetype::default(),
            name: None,
            civilization_name: None,
            resource_abundance: None,
            tech_level: None,
            tectonic_activity: None,
            allow_sapient: None,
            sapient_species_count: None,
            species_cap: None,
            fate_anchors_count: None,
            narrative_zoom: None,
            biochemistry: None,
            meta_physics: None,
        }
    }

    /// 种子，用于日志与错误上下文。
    #[must_use]
    pub const fn seed(&self) -> WorldSeed {
        self.seed
    }

    /// 校验每个已设置的字段。
    ///
    /// # 错误
    ///
    /// - 数值旋钮超出其文档所述范围时返回 [`ConfigError::OutOfRange`]，包括 `NaN`
    ///   （范围检查会拒绝它，因为 `NaN` 不在任何区间内）。
    /// - `name` 与 `civilization_name` 触发 [`ConfigError::EmptyField`] /
    ///   [`ConfigError::TooLong`] / [`ConfigError::ControlCharacter`]。
    /// - 当 `species_cap` 容纳不下请求的智慧物种时返回
    ///   [`ConfigError::SpeciesCapTooSmall`]。
    pub fn validate(&self) -> Result<(), ConfigError> {
        validate_name("name", self.name.as_deref())?;
        validate_name("civilization_name", self.civilization_name.as_deref())?;
        check_range(
            "resource_abundance",
            self.resource_abundance,
            RESOURCE_ABUNDANCE_RANGE,
        )?;
        check_range("tech_level", self.tech_level, TECH_LEVEL_RANGE)?;
        check_range(
            "tectonic_activity",
            self.tectonic_activity,
            TECTONIC_ACTIVITY_RANGE,
        )?;
        check_u16_range(
            "sapient_species_count",
            self.sapient_species_count,
            SAPIENT_SPECIES_COUNT_RANGE,
        )?;
        check_u16_range("species_cap", self.species_cap, SPECIES_CAP_RANGE)?;
        check_u16_range(
            "fate_anchors_count",
            self.fate_anchors_count,
            FATE_ANCHORS_COUNT_RANGE,
        )?;
        if let Some(overrides) = &self.meta_physics {
            validate_meta_physics(overrides)?;
        }

        // 跨字段：生物圈的智慧物种数不能超过总物种容量。此处针对*合并后*的值检查，
        // 以免原型预设偷偷塞进一个矛盾。
        let resolved = self.merge_presets()?;
        if u32::from(resolved.species_cap) < u32::from(resolved.sapient_species_count) {
            return Err(ConfigError::SpeciesCapTooSmall {
                species_cap: resolved.species_cap,
                sapient_species_count: resolved.sapient_species_count,
            });
        }
        Ok(())
    }

    /// 依据原型预设解析配方。
    ///
    /// 这就是旧的 `applyArchetypePresets`（`VirtualWorldEngine.ts:87-92`）：
    /// 从预设出发，再让每个显式设置的字段胜出。
    ///
    /// # 错误
    ///
    /// 返回 [`Self::validate`] 的任何错误；部分合法的配方永远不会被解析。
    pub fn merge(&self) -> Result<ResolvedRecipe, ConfigError> {
        self.validate()?;
        self.merge_presets()
    }

    /// 合并但不校验。调用方必须先完成校验；公开入口是 [`Self::merge`]。
    fn merge_presets(&self) -> Result<ResolvedRecipe, ConfigError> {
        let preset = self.archetype.preset();
        let default_name = preset.name.to_owned();

        let overrides = self.meta_physics.clone().unwrap_or_default();
        Ok(ResolvedRecipe {
            archetype: self.archetype,
            seed: self.seed,
            name: self.name.clone().unwrap_or(default_name),
            civilization_name: self.civilization_name.clone(),
            resource_abundance: self
                .resource_abundance
                .unwrap_or(DEFAULT_RESOURCE_ABUNDANCE),
            tech_level: self.tech_level.unwrap_or(DEFAULT_TECH_LEVEL),
            tectonic_activity: self.tectonic_activity.unwrap_or(DEFAULT_TECTONIC_ACTIVITY),
            allow_sapient: self.allow_sapient.unwrap_or(preset.allow_sapient),
            sapient_species_count: self
                .sapient_species_count
                .unwrap_or(preset.sapient_species_count),
            species_cap: self.species_cap.unwrap_or(DEFAULT_SPECIES_CAP),
            fate_anchors_count: self.fate_anchors_count.unwrap_or(preset.fate_anchors_count),
            narrative_zoom: self.narrative_zoom.unwrap_or(preset.narrative_zoom),
            biochemistry: self.biochemistry.unwrap_or_default(),
            requires_habitable_planet: preset.requires_habitable_planet,
            meta_physics: overrides,
            layer_seeds: crate::seeds::LayerSeeds::from_root(self.seed),
        })
    }
}

/// 交给各层的完全解析后的配方。
///
/// 只由 [`WorldRecipe::merge`] 产出；每个字段都是具体值，因此某一层永远不必知道
/// 什么被覆盖过。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedRecipe {
    /// 本世界解析所依据的原型（保留用于各层分支）。
    pub archetype: Archetype,
    /// 校验过的世界种子。
    pub seed: WorldSeed,
    /// 最终的世界名。
    pub name: String,
    /// 可选的文明名；缺省时由 L5 命名文明。
    pub civilization_name: Option<String>,
    /// 资源丰度，`0..=5`。
    pub resource_abundance: f64,
    /// 起始科技水平，`0..=10`。
    pub tech_level: f64,
    /// 构造活动强度，`0..=1`。
    pub tectonic_activity: f64,
    /// 是否允许智慧生命存在。
    pub allow_sapient: bool,
    /// 目标智慧物种数量。
    pub sapient_species_count: u16,
    /// 生物圈物种容量。
    pub species_cap: u16,
    /// 叙事命运锚点数量。
    pub fate_anchors_count: u16,
    /// 叙事缩放层级。
    pub narrative_zoom: ZoomLevel,
    /// 基础生化类型。
    pub biochemistry: Biochemistry,
    /// L1 是否必须强制保证一颗宜居的主行星。
    pub requires_habitable_planet: bool,
    /// 仍需叠加在原型推导值之上的 L0 覆盖。
    pub meta_physics: MetaPhysicsOverrides,
    /// 本次生成实际使用的整条种子链（根 → S0 → … → S7）。
    ///
    /// 由 [`WorldRecipe::merge`] 从 [`Self::seed`] 一次算出；各层只读自己那一格，
    /// 因此「改任一层 seed，下游必变」在生成期就成立，而不是事后记录。
    pub layer_seeds: crate::seeds::LayerSeeds,
}

impl ResolvedRecipe {
    /// 校验过的世界种子（派生链的根）。
    #[must_use]
    pub const fn seed(&self) -> WorldSeed {
        self.seed
    }

    /// 本次生成实际使用的层种子链。
    #[must_use]
    pub const fn layer_seeds(&self) -> crate::seeds::LayerSeeds {
        self.layer_seeds
    }
}

/// 配方与预设都未设定时的默认资源丰度。
///
/// 旧的配方规范只给了 `0..=5` 范围，没有给默认值，因此这个取值是本 crate 的决定
/// （`2.0` = 「平均」）；见 JOB-0003 报告。
pub const DEFAULT_RESOURCE_ABUNDANCE: f64 = 2.0;

/// 默认科技水平，位于 `0..=10` 的中段。
pub const DEFAULT_TECH_LEVEL: f64 = 5.0;

/// 默认构造活动强度，位于 `0..=1` 的中段。
pub const DEFAULT_TECTONIC_ACTIVITY: f64 = 0.5;

/// 默认生物圈物种容量。
///
/// 取值选为超过已出货的逐区域上限：`species_count_by_climate` 在十五个气候区上合计
/// 为 52，因此 64 留有余量，全局上限起的是安全边界而非约束性瓶颈的作用。早先的取值
/// 8 把整颗行星卡在八个物种，几乎把所有区域都截断为零，让 `species_count_by_climate`
/// 沦为摆设。它仍远低于 [`SPECIES_CAP_RANGE`] 的上限，因此配方依然可以要求更丰富或
/// 刻意更贫瘠的生物圈。
pub const DEFAULT_SPECIES_CAP: u16 = 64;

/// [`WorldRecipe::resource_abundance`] 可接受的闭区间范围。
pub const RESOURCE_ABUNDANCE_RANGE: (f64, f64) = (0.0, 5.0);

/// [`WorldRecipe::tech_level`] 可接受的闭区间范围。
pub const TECH_LEVEL_RANGE: (f64, f64) = (0.0, 10.0);

/// [`WorldRecipe::tectonic_activity`] 可接受的闭区间范围。
pub const TECTONIC_ACTIVITY_RANGE: (f64, f64) = (0.0, 1.0);

/// [`WorldRecipe::sapient_species_count`] 可接受的闭区间范围。
pub const SAPIENT_SPECIES_COUNT_RANGE: (u16, u16) = (0, 8);

/// [`WorldRecipe::species_cap`] 可接受的闭区间范围。
pub const SPECIES_CAP_RANGE: (u16, u16) = (1, 1024);

/// [`WorldRecipe::fate_anchors_count`] 可接受的闭区间范围。
pub const FATE_ANCHORS_COUNT_RANGE: (u16, u16) = (0, 12);

/// [`WorldRecipe::name`] 与 [`WorldRecipe::civilization_name`] 可接受的最大字节长度。
pub const MAX_NAME_BYTES: usize = 64;

/// [`MetaPhysicsOverrides::light_speed`] 可接受的闭区间范围。
pub const LIGHT_SPEED_RANGE: (f64, f64) = (0.01, 100.0);

/// [`MetaPhysicsOverrides::gravity_strength`] 可接受的闭区间范围。
pub const GRAVITY_STRENGTH_RANGE: (f64, f64) = (0.0, 10.0);

/// [`MetaPhysicsOverrides::element_count`] 可接受的闭区间范围。
pub const ELEMENT_COUNT_RANGE: (u16, u16) = (1, 200);

/// [`MetaPhysicsOverrides`] 中那些 `0..=1` 比例可接受的闭区间范围。
pub const UNIT_RATIO_RANGE: (f64, f64) = (0.0, 1.0);

/// [`MetaPhysicsOverrides`] 中那些 `~1.0` 物理常数可接受的闭区间范围。
pub const PHYSICAL_CONSTANT_RANGE: (f64, f64) = (0.001, 100.0);

/// [`MetaPhysicsOverrides::dimensions`] 可接受的闭区间范围，按是否属于 `{3, 4, 5}` 校验。
pub const DIMENSIONS_RANGE: (f64, f64) = (3.0, 5.0);

fn check_range(
    field: &'static str,
    value: Option<f64>,
    range: (f64, f64),
) -> Result<(), ConfigError> {
    if let Some(value) = value {
        // `NaN` 不可比较，会漏过闭区间判断、稍后到达量化器；在此处、字段尚可识别时
        // 就拒绝它。
        if !value.is_finite() {
            return Err(ConfigError::NotQuantisable { field });
        }
        if !(range.0..=range.1).contains(&value) {
            return Err(ConfigError::OutOfRange {
                field,
                value,
                min: range.0,
                max: range.1,
            });
        }
    }
    Ok(())
}

fn check_u16_range(
    field: &'static str,
    value: Option<u16>,
    range: (u16, u16),
) -> Result<(), ConfigError> {
    if let Some(value) = value
        && !(range.0..=range.1).contains(&value)
    {
        return Err(ConfigError::OutOfRange {
            field,
            value: f64::from(value),
            min: f64::from(range.0),
            max: f64::from(range.1),
        });
    }
    Ok(())
}

fn validate_name(field: &'static str, value: Option<&str>) -> Result<(), ConfigError> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.trim().is_empty() {
        // 全是空白的名字是 UI 无法显示的名字；当作未设置处理。
        return Err(ConfigError::EmptyField { field });
    }
    if value.len() > MAX_NAME_BYTES {
        return Err(ConfigError::TooLong {
            field,
            len: value.len(),
            max: MAX_NAME_BYTES,
        });
    }
    if value.chars().any(char::is_control) {
        return Err(ConfigError::ControlCharacter { field });
    }
    Ok(())
}

fn validate_meta_physics(overrides: &MetaPhysicsOverrides) -> Result<(), ConfigError> {
    if let Some(dimensions) = overrides.dimensions
        && !matches!(dimensions, 3..=5)
    {
        return Err(ConfigError::OutOfRange {
            field: "meta_physics.dimensions",
            value: f64::from(dimensions),
            min: DIMENSIONS_RANGE.0,
            max: DIMENSIONS_RANGE.1,
        });
    }
    check_range(
        "meta_physics.light_speed",
        overrides.light_speed,
        LIGHT_SPEED_RANGE,
    )?;
    check_range(
        "meta_physics.gravity_strength",
        overrides.gravity_strength,
        GRAVITY_STRENGTH_RANGE,
    )?;
    check_range(
        "meta_physics.stable_isotope_ratio",
        overrides.stable_isotope_ratio,
        UNIT_RATIO_RANGE,
    )?;
    check_range(
        "meta_physics.dark_matter_density",
        overrides.dark_matter_density,
        UNIT_RATIO_RANGE,
    )?;
    check_range(
        "meta_physics.mana_conductivity",
        overrides.mana_conductivity,
        UNIT_RATIO_RANGE,
    )?;
    check_range(
        "meta_physics.mana_decay_rate",
        overrides.mana_decay_rate,
        UNIT_RATIO_RANGE,
    )?;
    check_range(
        "meta_physics.planck_constant",
        overrides.planck_constant,
        PHYSICAL_CONSTANT_RANGE,
    )?;
    check_range(
        "meta_physics.fine_structure",
        overrides.fine_structure,
        PHYSICAL_CONSTANT_RANGE,
    )?;
    check_range(
        "meta_physics.strong_force",
        overrides.strong_force,
        PHYSICAL_CONSTANT_RANGE,
    )?;
    check_u16_range(
        "meta_physics.element_count",
        overrides.element_count,
        ELEMENT_COUNT_RANGE,
    )?;
    Ok(())
}
