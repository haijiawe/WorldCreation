//! 内容数据包，以 Rust 强类型表示。
//!
//! 这里的每个结构体都对应 `assets/content/` 下的一份 JSON 文档，并以 `deny_unknown_fields` 解析：
//! 内容里写错一个键，载入时就是硬错误，而不是被悄悄忽略。字段沿用 JSON 自己的单位
//!（`_bp` 是基点、`_centi_c` 是百分之一摄氏度）；换算到生成器的定点量化发生在 `world-gen`，
//! 不在本 crate，因此这里保持为纯数据层，自身不做任何算术。
//!
//! 本模块不决定任何规则。某个阈值如果看起来像魔数，它就该待在 `assets/content/rules/*.json`，
//! 本文件只负责承载。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `assets/content/manifest.json`：整个内容包的唯一入口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// 整个内容包的版本号；每份文档都携带同一个值。
    pub dataset_version: u32,
    /// 内容包的格式版本（R50）。
    ///
    /// 缺省读作 1：R50 之前的包没有这一项，它们就是格式 1。格式 2 起包里显式写
    /// `"format_version": 2` 并带 [`Manifest::capabilities`]。
    ///
    /// 这一项与 `dataset_version` 是两件事：前者是「manifest 与目录结构的格式」，
    /// 后者是「这些文档的字段集合」。前者由 `app-api` 的迁移链升级，后者由内核拒绝。
    #[serde(default)]
    pub format_version: Option<u32>,
    /// 这个包被允许声明哪几类数据（R50）。
    ///
    /// 缺省读作「两项都授予」：旧包没有能力清单，按 v1 的语义它们本来就能改规则。
    /// 能力是**声明**不是授权——它不授予代码执行、文件或网络访问，本仓没有 mod 代码执行。
    #[serde(default)]
    pub capabilities: Option<Vec<String>>,
    /// 对清单所列文件取的哈希，口径见 [`Manifest::hash_scope`]。
    pub content_hash: String,
    /// `content_hash` 覆盖的范围（`"listed_files"`）。
    pub hash_scope: String,
    /// 全部 [`ManifestFile::bytes`] 之和。
    pub total_bytes: u64,
    /// JSON Schema 文档的路径，相对于内容包根目录。
    pub schema_path: String,
    /// 内容包里的每个数据文件，以及载入方必须校验的哈希。
    pub files: Vec<ManifestFile>,
    /// 文档的书写约定，使重新生成能复现出同样的字节。
    pub format: ManifestFormat,
    /// 某份文档载入失败时怎么办。
    pub fallback: ManifestFallback,
}

/// `Manifest::format`：内容作者书写内容时遵循的落盘约定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestFormat {
    /// 文件是否允许以字节序标记开头（不允许）。
    pub bom: bool,
    /// 文本编码（`"utf-8"`）。
    pub encoding: String,
    /// 每级缩进的空格数。
    pub indent: u8,
    /// 键的排序方式（`"sorted"`）。
    pub key_order: String,
    /// 换行符（`"lf"`）。
    pub line_endings: String,
}

/// `Manifest::fallback`：文档缺失或损坏意味着什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestFallback {
    /// 兜底所用内置最小数据集的版本。
    pub builtin_minimal_dataset_version: u32,
    /// 世界由兜底数据生成时记录的标志位名称。
    pub flag_key: String,
    /// 文件缺失时的行为（`"warn_and_fallback"` 或 `"reject"`）。
    pub on_missing_file: String,
}

/// [`Manifest::files`] 的一项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestFile {
    /// 相对于内容包根目录的路径，用 `/` 分隔。
    pub path: String,
    /// 文件字节的小写十六进制 SHA-256。
    pub sha256: String,
    /// 文件的字节长度。
    pub bytes: u64,
}

/// `assets/content/templates/world.json`：原型预设。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldTemplates {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 十一个原型，按文件顺序。
    pub archetypes: Vec<ArchetypeTemplate>,
}

/// 一个原型：它被选中时，生成器应当偏向什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchetypeTemplate {
    /// 稳定的机器标识，等于生成器的 `Archetype::as_str()`。
    pub archetype: String,
    /// 中文显示名，按内容中的写法。
    pub name_zh: String,
    /// 资源丰度，单位基点（`10000` 即默认的 `2.0`）。
    pub resource_abundance_bp: i32,
    /// 交给 L3 的气候偏好。
    pub climate_bias: ClimateBias,
    /// 交给 L0 的元物理偏好。
    pub meta_physics: MetaPhysicsTemplate,
    /// 生成器对 `meta_physics` 中的基准值做抖动所用的整数闭区间，
    /// 以字段名的 snake_case 写法为键。
    ///
    /// 缺省表示原样使用原型自身的 `meta_physics` 取值：该原型的世界没有逐世界的物理差异。
    /// 这与空映射是刻意区分的两种情形，所以这里用 `Option`，而不是 `default`。
    pub meta_physics_ranges: Option<BTreeMap<String, NumericRange>>,
    /// 交给配方解析器的配方默认值。
    pub preset: PresetTemplate,
}

/// `ArchetypeTemplate::climate_bias`：L3 起步时的那几个旋钮。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClimateBias {
    /// 干旱度，单位基点；`3000` 即 `0.30`。
    pub aridity_bp: i32,
    /// 地表基准温度，单位百分之一摄氏度。
    pub base_temp_centi_c: i32,
    /// 目标森林覆盖率，单位基点。
    pub forest_cover_bp: i32,
    /// 水圈的偏斜方式。
    pub hydrosphere: Hydrosphere,
    /// 目标冰盖覆盖率，单位基点。
    pub ice_cover_bp: i32,
    /// 季节强度，单位基点。
    pub seasonality_bp: i32,
}

/// 一个世界的水如何分布。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hydrosphere {
    /// 陆地与海洋大致均衡。
    Balanced,
    /// 以陆地为主。
    LandDominated,
    /// 以海洋为主。
    OceanDominated,
}

/// `ArchetypeTemplate::meta_physics`：L0 起步时的那几个旋钮。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetaPhysicsTemplate {
    /// 这个世界的因果如何运作。
    pub determinism: DeterminismTemplate,
    /// 化学元素的数量。
    pub element_count: u16,
    /// 是否存在命运锚点。
    pub fate_anchors: bool,
    /// 地表重力，单位基点（`10000` 即地球）。
    pub gravity_bp: i32,
    /// 光速，单位基点（`10000` 即我们所在的宇宙）。
    pub light_speed_bp: i32,
    /// 是否根本存在魔力精粹。
    pub magic_essence_exists: bool,
    /// 一处地方携带魔力精粹的概率，单位基点。
    pub magic_essence_probability_bp: i32,
    /// 物质导引法力的强度，单位基点。
    pub mana_conductivity_bp: i32,
    /// 法力衰减的快慢，单位基点。
    pub mana_decay_bp: i32,
    /// 这套物理能容忍的最深悖论。
    pub max_paradox_depth: u8,
}

/// 因果如何运作，按内容中的写法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeterminismTemplate {
    /// 每个事件都由先前状态推导而来。
    Statistical,
    /// 命运锚点可以覆盖统计结果。
    FateAnchored,
}

/// 一个闭区间数值范围，`min`/`max` 用字段自身的单位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumericRange {
    /// 下界，闭区间。
    pub min: i64,
    /// 上界，闭区间。
    pub max: i64,
}

/// `ArchetypeTemplate::preset`：一个原型在虚构设定上的意图。
///
/// # 为什么这里只有两个字段
///
/// 结构性规则 —— `allow_sapient`、`sapient_species_count`、`narrative_zoom`、
/// `fate_anchors_count`、`requires_habitable_planet` —— 住在
/// `crates/world-gen/src/config.rs::Archetype::preset()`，与枚举编译在一起并随枚举做单测。
/// 它们过去在这里也抄了一份，且没有任何检查保证两张表一致：`WorldRecipe::merge` 悄悄取代码
/// 里那张，于是内容里的副本成了死数据，而 `custom` 早已漂移
///（`narrative_zoom: "regional"`、`sapient_species_count: 0`，与代码的 `Global`/`1` 不一致）。
///
/// 留在这里的是代码确实没有意见的东西：这个原型的虚构设定是否预期出现文明，以及如何解读
/// 智慧物种数量（作者给的提示，不是规则）。一个事实只有一个归属地。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetTemplate {
    /// 这个原型的虚构设定是否预期出现文明。
    ///
    /// 这是给 L5 的提示，不是保证：一个世界可以预期出现文明，却最终没有（没有任何智慧
    /// 物种达标）。它永远不会把 `allow_sapient` 中和掉。
    pub civilization_expected: bool,
    /// 代码表里的 `sapient_species_count` 是精确值，还是被忽略并改用均匀抽取。
    ///
    /// [`CountMode::Fixed`] 原样采用配方里的数量。
    /// [`CountMode::Random`] **忽略那个数量**，改在
    /// `1..=sapience_rules.max_sapient_species` 上均匀抽取（见
    /// `world_gen::layers::biosphere`）。所有随仓发布的原型都是 `Fixed`：
    /// 让 `Random` 生效就意味着配方上显式设置的 `sapient_species_count` 被悄悄覆盖，
    /// 这破坏「显式设置的字段永远胜出」这条合并规则。`Random` 留给未来的作者，
    /// 并且是对它直接做单测，而不是通过随仓数据。
    pub sapient_species_count_mode: CountMode,
}

/// 叙事缩放，按内容中的写法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoomTemplate {
    /// 一个世界，整体视之。
    Global,
    /// 一个区域。
    Regional,
    /// 一个聚落或一户人家。
    Local,
}

/// 物种数量如何解读。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CountMode {
    /// 严格等于作者给出的数量。
    Fixed,
    /// 至多作者给出的数量，随机抽取。
    Random,
}

/// `assets/content/templates/species.json`：L4 从中采样的物种原型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesCatalog {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 模板列表，按文件顺序。
    pub species_templates: Vec<SpeciesTemplate>,
}

/// 一个物种原型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesTemplate {
    /// 稳定的机器标识（`abyssal_hunter`）。
    pub id: String,
    /// 中文显示名。
    pub name_zh: String,
    /// 采样权重；数值越大，该模板被抽到的次数越多。
    pub weight: i32,
    /// 该物种能占据的生境。
    pub habitat_tags: Vec<HabitatCode>,
    /// 在食物网中的位置。
    pub trophic_level: TrophicCode,
    /// 它吃什么。
    pub diet: DietCode,
    /// 兼容的生化体系。
    pub biochemistries: Vec<BiochemistryCode>,
    /// 兼容的身体构型。
    pub body_plans: Vec<BodyPlanCode>,
    /// 该模板是否可以被提升为智慧物种。
    pub can_be_sapient: bool,
    /// 典型寿命，单位年。
    pub life_span_years: u32,
    /// 每年产仔数。
    pub offspring_per_year: u32,
    /// 成体体重范围，单位克。
    pub size_grams: SizeRange,
}

/// 一个闭区间体重范围，单位克。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeRange {
    /// 最轻的成体，单位克。
    pub min: u64,
    /// 最重的成体，单位克。
    pub max: u64,
}

/// 一个物种住在哪里。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HabitatCode {
    /// 水中。
    Aquatic,
    /// 空中。
    Aerial,
    /// 陆上。
    Terrestrial,
    /// 地下。
    Subterranean,
}

/// 一个物种在食物网中的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrophicCode {
    /// 初级生产者。
    Producer,
    /// 以生产者为食。
    PrimaryConsumer,
    /// 以初级消费者为食。
    SecondaryConsumer,
    /// 分解死亡物质。
    Decomposer,
    /// 顶级掠食者。
    Apex,
}

impl TrophicCode {
    /// 该角色在食物链中所处的营养级，按模拟记录的口径。
    ///
    /// `0` 生产者、`1` 草食、`2` 肉食、`3` 顶级掠食者。分解者记为 `0`：它取食死亡物质，
    /// 而不是取食某个活着的层级，把它摆在生产者之上等于宣称一条并不存在的食物链。
    /// 整条阶梯刻意很短 —— 它是一个层级，不是物种排名，读者按序数对待它。
    #[must_use]
    pub const fn level(self) -> u8 {
        match self {
            Self::Producer | Self::Decomposer => 0,
            Self::PrimaryConsumer => 1,
            Self::SecondaryConsumer => 2,
            Self::Apex => 3,
        }
    }
}

/// 一个物种吃什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DietCode {
    /// 只吃植物。
    Herbivore,
    /// 只吃肉。
    Carnivore,
    /// 两者都吃。
    Omnivore,
}

/// 食性/猎物矩阵的列所使用的猎物类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreyCode {
    /// 生产者。
    Producer,
    /// 草食动物。
    Herbivore,
    /// 肉食动物。
    Carnivore,
    /// 杂食动物。
    Omnivore,
    /// 死亡物质。
    Detritus,
}

/// 一个物种所依赖的基础生化体系。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BiochemistryCode {
    /// 水中的碳化学。
    CarbonWater,
    /// 氨中的硅化学。
    SiliconAmmonia,
    /// 砷/硫化学。
    ArsenicSulfur,
    /// 更古怪的东西；细节由内容决定。
    Exotic,
}

/// 身体构型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyPlanCode {
    /// 左右对称。
    Bilateral,
    /// 旋转对称。
    Radial,
    /// 没有固定形状。
    Amorphous,
    /// 没有对称性。
    Asymmetric,
    /// 许多小个体作为一个整体行动。
    Colonial,
}

/// `assets/content/rules/biosphere.json`：L4 如何组装一张食物网。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiosphereRules {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 气候代码，按下面各矩阵所用的列顺序排列。
    pub climate_codes: Vec<ClimateCode>,
    /// 食性代码，按 [`Self::diet_prey_matrix`] 所用的行顺序排列。
    pub diet_codes: Vec<DietCode>,
    /// 该行的食性可以捕食该列的类别时取 `1`。
    pub diet_prey_matrix: Vec<Vec<i8>>,
    /// 矩阵各行描述的是什么（`"consumer_only"`：生产者永远不作为行）。
    pub diet_prey_matrix_scope: String,
    /// 生境代码，按 [`Self::habitat_climate_compat`] 所用的行顺序排列。
    pub habitat_codes: Vec<HabitatCode>,
    /// 每个生境（行）× 气候（列）：`0` 表示不兼容，越大越好。
    pub habitat_climate_compat: Vec<Vec<i8>>,
    /// 每个食性（行）× 生境（列）：该食性在那里说得通时取 `1`。
    pub habitat_feeding_compat: Vec<Vec<i8>>,
    /// 每个营养级 × 生境：对抽到的生物量的调整量，单位基点。
    pub habitat_trophic_delta_bp: BTreeMap<TrophicCode, BTreeMap<HabitatCode, i32>>,
    /// 猎物类别，按 [`Self::diet_prey_matrix`] 的列顺序排列。
    pub prey_codes: Vec<PreyCode>,
    /// 生产者的生物量如何按其生境调整。
    pub producer_grounded_rule: ProducerGroundedRule,
    /// 什么可以成为智慧物种。
    pub sapience_rules: SapienceRules,
    /// 每个气候代码的物种数量范围，按 [`Self::climate_codes`] 的顺序排列。
    pub species_count_by_climate: Vec<SpeciesCountRange>,
    /// 每个营养级的生物量占比，单位基点（合计为 `10000`）。
    pub trophic_biomass_share_bp: BTreeMap<TrophicCode, i32>,
    /// 营养级代码，按生成器应当输出的顺序排列。
    pub trophic_codes: Vec<TrophicCode>,
}

/// 一个数量范围（`min` 含、`max` 也含）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesCountRange {
    /// 该气候能支撑的最少物种数。
    pub min: u32,
    /// 该气候能支撑的最多物种数。
    pub max: u32,
}

/// 一个生产者的生物量如何随其生境变化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProducerGroundedRule {
    /// 空中产出流向水生生境的份额，单位基点。
    pub aerial_to_aquatic_bp: i32,
    /// 流向陆生生境的份额，单位基点。
    pub aerial_to_terrestrial_bp: i32,
    /// 对水生生境的固定加成，单位基点。
    pub aquatic_flat_bonus_bp: i32,
    /// 空中产出的上限，单位基点（`0` 表示没有上限）。
    pub max_aerial_bp: i32,
    /// 对地下生境的调整量，单位基点。
    pub subterranean_delta_bp: i32,
    /// 对陆生生境的固定加成，单位基点。
    pub terrestrial_flat_bonus_bp: i32,
}

/// 什么可以成为智慧物种。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SapienceRules {
    /// 智慧物种可以有的食性。
    pub allowed_diets: Vec<DietCode>,
    /// 智慧物种可以占据的营养级。
    pub allowed_trophic: Vec<TrophicCode>,
    /// 每个世界的智慧物种数硬上限。
    pub max_sapient_species: u16,
    /// 成体最小体重，单位克。
    pub min_body_mass_g: u64,
    /// 最低智力，单位基点。
    pub min_intelligence_bp: i32,
}

/// 一个气候代码，与 `assets/content` 的词汇表保持一致。
///
/// 生成器把它映射到自己的 `ClimateKind`；两张表的顺序必须一致，由 `world-gen` 的
/// 内容一致性测试把关。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClimateCode {
    /// 全年湿热。
    TropicalRainforest,
    /// 炎热且雨季明显。
    TropicalMonsoon,
    /// 炎热且有旱季。
    TropicalSavanna,
    /// 炎热沙漠。
    DesertHot,
    /// 寒冷沙漠。
    DesertCold,
    /// 半干旱草原。
    Steppe,
    /// 夏季干燥、冬季温和。
    Mediterranean,
    /// 温暖湿润。
    HumidSubtropical,
    /// 温和湿润，温差小。
    Oceanic,
    /// 大陆性湿润。
    ContinentalHumid,
    /// 大陆性干燥。
    ContinentalDry,
    /// 寒冷且夏季短暂。
    Subarctic,
    /// 寒冷无树的平原。
    Tundra,
    /// 永久冰盖。
    IceCap,
    /// 由海拔决定。
    Highland,
}

impl ClimateCode {
    /// 该代码在内容文档里携带的 snake_case 拼写。
    ///
    /// 手写而不派生：这样 [serde] 层面的改名不会悄悄改变作物怎么称呼自己的气候。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TropicalRainforest => "tropical_rainforest",
            Self::TropicalMonsoon => "tropical_monsoon",
            Self::TropicalSavanna => "tropical_savanna",
            Self::DesertHot => "desert_hot",
            Self::DesertCold => "desert_cold",
            Self::Steppe => "steppe",
            Self::Mediterranean => "mediterranean",
            Self::HumidSubtropical => "humid_subtropical",
            Self::Oceanic => "oceanic",
            Self::ContinentalHumid => "continental_humid",
            Self::ContinentalDry => "continental_dry",
            Self::Subarctic => "subarctic",
            Self::Tundra => "tundra",
            Self::IceCap => "ice_cap",
            Self::Highland => "highland",
        }
    }
}

/// `assets/content/rules/naming.json`：各命名通道可以取用哪些模式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamingRules {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 每个原型 id 允许使用的模式 id。
    pub archetype_patterns: BTreeMap<String, Vec<String>>,
    /// 每个命名通道：音节数上下界与允许的模式。
    pub channels: BTreeMap<ChannelId, ChannelRule>,
    /// 任何名字都不得越出的边界，无论通道怎么说。
    pub global_bounds: GlobalBounds,
    /// 音节文档的路径，相对于内容包根目录。
    pub syllable_source: String,
}

/// 一个命名通道。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelRule {
    /// 本通道的名字最多几个音节。
    pub max_syllables: u8,
    /// 本通道的名字最少几个音节。
    pub min_syllables: u8,
    /// 本通道可以使用的模式 id。
    pub pattern_ids: Vec<String>,
}

/// 任何名字都不得越出的边界。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlobalBounds {
    /// 名字最长多少个字符。
    pub max_chars: u32,
    /// 最多几个音节。
    pub max_syllables: u8,
    /// 名字最短多少个字符。
    pub min_chars: u32,
    /// 最少几个音节。
    pub min_syllables: u8,
}

/// 一个名字是给谁用的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelId {
    /// 阵营的名字。
    FactionName,
    /// 人物的名字。
    PersonalName,
    /// 地点的名字。
    PlaceName,
    /// 物种的名字。
    SpeciesName,
    /// 恒星的名字。
    StarName,
}

impl ChannelId {
    /// 稳定的机器可读标识，与 JSON 键一致（`faction_name` 等）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FactionName => "faction_name",
            Self::PersonalName => "personal_name",
            Self::PlaceName => "place_name",
            Self::SpeciesName => "species_name",
            Self::StarName => "star_name",
        }
    }
}

/// `assets/content/names/patterns.json`：名字由哪些音节模式拼成。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamePatterns {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 模式列表，按文件顺序。
    pub patterns: Vec<NamePattern>,
}

/// 一个命名模式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamePattern {
    /// 稳定的机器标识（`archaic_court`）。
    pub id: String,
    /// 结果如何大写化。
    pub capitalization: Capitalization,
    /// 最多几个音节。
    pub max_syllables: u8,
    /// 最少几个音节。
    pub min_syllables: u8,
    /// 音节之间的分隔符；`"-"` 表示连字符。
    pub separator: String,
    /// 本模式可用的音节形状（`cv`、`cvc`、`vc`）。
    pub syllable_shapes: Vec<String>,
    /// 文体语域。
    pub tone: Tone,
    /// 本模式服务的通道。
    pub used_for: Vec<ChannelId>,
    /// 采样权重。
    pub weight: i32,
}

/// 生成的名字如何大写化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capitalization {
    /// 每个词首字母大写。
    TitleCase,
    /// 全部字符大写。
    UpperCase,
}

/// 一种文体语域。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// 古老而正式。
    Archaic,
    /// 带异域感。
    Exotic,
    /// 当代口吻。
    Modern,
}

/// `assets/content/names/syllables.json`：音节清单。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Syllables {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 音节书写所用的字符集（`ascii_lowercase`）。
    pub charset: String,
    /// 词首辅音。
    pub onsets: Vec<String>,
    /// 元音核心。
    pub nuclei: Vec<String>,
    /// 词尾辅音。
    pub codas: Vec<String>,
    /// 音节如何组合。
    pub phonotactics: Phonotactics,
}

/// 音节如何组合。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phonotactics {
    /// 不得相遇的声母/韵尾配对。
    pub forbidden_onset_coda: Vec<[String; 2]>,
    /// 最长的声母，按字符数。
    pub max_onset_length: u8,
    /// 表示「没有韵尾」的标记（`"-"`）。
    pub open_syllable_marker: String,
    /// 允许的音节形状。
    pub syllable_shapes: Vec<String>,
}

// ---- 物质层定义（JOB-0095）：商品、配方、建筑与载具、家畜、作物、规则 ----

/// `assets/content/templates/goods.json`：一个世界可能持有的全部可交易货物。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodsCatalog {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 货物列表，按 `id` 升序。
    pub goods: Vec<GoodTemplate>,
}

/// 一条货物定义。`id` 是模拟器持久化的数字；`code` 是用户能在内容包里看到的稳定名字，
/// 永不作为解析用的键。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodTemplate {
    /// 持久化身份，包内唯一。
    pub id: u16,
    /// 稳定的机器代码（`grain`），包内唯一。
    pub code: String,
    /// 中文显示名。
    pub name_zh: String,
    /// `raw` / `food` / `material` / `good`，用于界面分组。
    pub category: String,
    /// `target_stock` 下一克的价格。
    pub base: i64,
    /// 该货物正常供给所对应的库存量，单位克。
    pub target_stock: i64,
    /// 一克缓解的饥饿，单位基点；`0` 表示不可食用。
    pub nutrition_bp: i32,
    /// 多久变质，单位天；`0` 表示永久保存。
    pub perish_ticks: u32,
    /// 一个库存单位的真实质量，单位千克；`0` 表示该货物按份计而不是按重量计
    ///（食物、按件计的工具）。
    ///
    /// JOB-0098：正因如此，建筑成本才可核账。一间小屋要 2.5 吨木材，即每料 50 kg 的 50 料；
    /// 一个伐木工一天带回 350 kg，即 7 料。两边用的是同一把尺子。
    #[serde(default)]
    pub mass_kg_per_unit: u32,
}

/// 一种货物及其数量。
///
/// 两份文档用同一对字段，但单位不同：配方里的 `grams` 是真的克（10 克谷磨 7 克口粮），
/// 作品里的 `grams` 是「料」——一个库存单位，折多少公斤看 `GoodTemplate::mass_kg_per_unit`
/// （JOB-0098 起）。名字沿用 `grams` 是为了不动既有 wire 格式，语义由使用方解释。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodAmount {
    /// 货物，按 `GoodTemplate::id` 指认。
    pub good: u16,
    /// 克数。
    pub grams: i64,
}

/// `assets/content/templates/recipes.json`：各条产线。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeCatalog {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 配方列表，按 `id` 升序。
    pub recipes: Vec<RecipeTemplate>,
}

/// 一条配方：每隔 `per_ticks` 把 `inputs` 变成一次 `output`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeTemplate {
    /// 持久化身份，包内唯一。
    pub id: u16,
    /// 稳定的机器代码（`milling`）。
    pub code: String,
    /// 中文显示名。
    pub name_zh: String,
    /// 投入什么。
    pub inputs: Vec<GoodAmount>,
    /// 产出什么；一条配方恰好一个产出。
    pub output: GoodAmount,
    /// 一次运行耗费的劳力单位。
    pub labour: u32,
    /// 一次运行占用的 tick 数。
    pub per_ticks: u32,
}

/// `assets/content/templates/works.json`：建筑与载具。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorksCatalog {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 作品列表，按 `id` 升序。
    pub works: Vec<WorkTemplate>,
}

/// 一个世界可以建造的建筑或载具。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkTemplate {
    /// 持久化身份，包内唯一。
    pub id: u16,
    /// 稳定的机器代码（`granary`、`cart`）。
    pub code: String,
    /// 中文显示名。
    pub name_zh: String,
    /// `building` 或 `vehicle`。
    pub kind: String,
    /// 建造它要消耗什么。
    pub materials: Vec<GoodAmount>,
    /// 建造所需劳力单位。
    pub labour: u32,
    /// 建造所需 tick 数。
    pub build_ticks: u32,
    /// 建筑增加的仓储或载具承载的货物量，单位克；`0` 表示两者皆无。
    pub capacity: u32,
}

/// `assets/content/templates/breeds.json`：家畜。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreedsCatalog {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 畜种列表，按 `id` 升序。
    pub breeds: Vec<BreedTemplate>,
}

/// 一个家畜品种。当内容包里存在对应的野生模板时，`species` 指明它由哪个模板驯化而来；
/// 没有该字段的品种，就是生物圈并不另行建模的存栏动物。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreedTemplate {
    /// 持久化身份，包内唯一。
    pub id: u16,
    /// 稳定的机器代码（`cattle`）。
    pub code: String,
    /// 中文显示名。
    pub name_zh: String,
    /// 它源自哪个 `SpeciesTemplate::id`，前提是内容包列出了。
    #[serde(default)]
    pub species: Option<String>,
    /// 一头每天要吃的饲料。
    pub feed: Vec<GoodAmount>,
    /// 一头被宰杀时的产出，单位克；为空表示不宰杀。
    pub yields: Vec<GoodAmount>,
    /// 一头一天能挤出来、剪下来、捡起来的东西，克；空表示这一天什么也不出。
    ///
    /// 与 yields 分开：yields 是宰了才有的一次性产出，这里是活着的每日产出（奶、毛、蛋）。
    /// 母畜与仔畜的差别这一层不建模，offspring_bp 只决定增头概率。
    #[serde(default)]
    pub daily_yields: Vec<GoodAmount>,
    /// 长成需要多少天。
    pub mature_ticks: u32,
    /// 能活多少天。
    pub lifespan_ticks: u32,
    /// 每天产仔的概率，单位基点。
    pub offspring_bp: i32,
}

/// `assets/content/templates/crops.json`：一块地能种什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CropsCatalog {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 作物列表，按 `id` 升序。
    pub crops: Vec<CropTemplate>,
}

/// 一种作物：由 `seed` 播种，经 `grow_ticks` 后收获 `harvest`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CropTemplate {
    /// 持久化身份，包内唯一。
    pub id: u16,
    /// 稳定的机器代码（`wheat`）。
    pub code: String,
    /// 中文显示名。
    pub name_zh: String,
    /// 它能生长的气候代码（来自 `rules/biosphere.json`）。
    pub climate_tags: Vec<String>,
    /// 从播种到收获的 tick 数。
    pub grow_ticks: u32,
    /// 一次收获的产出。
    pub harvest: GoodAmount,
    /// 播种要花费什么。
    pub seed: Vec<GoodAmount>,
    /// 该作物需水，单位是地块水量预算的基点。
    pub water_bp: i32,
}

/// `assets/content/rules/material.json`：物质层所读的那些数字。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialRules {
    /// 整个内容包的版本号。
    pub dataset_version: u32,
    /// 一个地点最多可划分出的面积，单位是整格面积的基点。
    pub parcel_area_cap_bp: u32,
    /// 地租，按地价基点/天计。
    pub rent_bp: i32,
    /// 每提升一级仓库增加的仓储容量，单位克。
    pub store_capacity_g: i64,
    /// 存放的货物因受潮与鼠害每天折损的份额，单位基点。
    pub store_loss_bp: i32,
    /// 每座矿每天出矿，单位克。
    pub mine_yield_g: i64,
    /// 一处矿床在被采空之前的总储量，单位克。
    pub mine_reserve_g: i64,
    /// 一次收获耗费的劳力单位。
    pub harvest_labour: u32,
    /// 一群牲畜每天耗费的劳力单位。
    pub herd_labour: u32,
    /// 地块产量的季节系数，单位基点；每个季节一项。
    pub field_yield_bp_by_season: Vec<i32>,
    /// 世界规则覆盖（JOB-0114）。
    ///
    /// 这一段是可选的：旧内容包没有它，解析出来的每个字段都是 `None`，世界就用
    /// `world-sim` 里那份默认规则，也就是与「规则写死在代码里」时逐位相同的数值。
    #[serde(default)]
    pub rules: RulesSection,
}

/// `rules/material.json` 的 `"rules"` 段：内容包对世界规则的覆盖（JOB-0114）。
///
/// 每个字段都是 `Option`，`None` 表示「内容包没说」，由 `world-sim` 的
/// `WorldRules::default()` 补齐。用 `Option` 而不是直接给出默认数字，是为了让默认值只
/// 有一个来源：真要改默认行为，改的是内核的 `WorldRules`，而不是这份内容模板。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RulesSection {
    /// 一天有多少 tick（决定世界时钟的日长）。
    pub ticks_per_day: Option<u32>,
    /// 每 tick 自然增长的饥饿，单位基点。
    pub hunger_per_tick_bp: Option<i32>,
    /// 饥饿低于它才算「还吃得下」，单位基点。
    pub eat_threshold_bp: Option<i32>,
    /// 吃到这个饱腹值就停嘴，单位基点。
    pub satiation_bp: Option<i32>,
    /// 一次进食最多吃多少克。
    pub max_eat_grams: Option<i64>,
    /// 饥饿高于它就去觅食，单位基点。
    pub forage_hunger_bp: Option<i32>,
    /// 饥饿低于它就跑不动，单位基点。
    pub move_hunger_bp: Option<i32>,
    /// 新建市场的默认税率，单位基点。
    pub default_tax_bp: Option<i32>,
    /// 一年有多少天（寿命、年龄换算用）。
    pub days_per_year: Option<u32>,
    /// 一块乡野地占一个地点面积的份额，单位基点。
    pub countryside_parcel_bp: Option<u32>,
    /// 各采掘货种每天的产量，缺省项按默认产量表补。
    pub extraction_daily_yield: Option<ExtractionYieldsSection>,
    /// 一处采掘场最多几个工人。
    pub extraction_max_workers: Option<u32>,
    /// 沙漠地块的降雨供给，单位基点。
    pub desert_rain_bp: Option<i32>,
    /// 磨损超过它就要修缮，单位基点。
    pub repair_threshold_bp: Option<i32>,
    /// 修缮用料占整件作品的比例，单位基点。
    pub repair_share_bp: Option<i32>,
    /// 一个聚落至少几个人才会生育（JOB-0120）。
    pub breeding_residents: Option<u32>,
    /// 育龄下限，单位**年**；天数由 `days_per_year` 现算。
    pub fertile_from_years: Option<u32>,
    /// 育龄上限，单位**年**。
    pub fertile_to_years: Option<u32>,
    /// 职业权重与名额（JOB-0120），缺省项按默认表补。
    pub occupation: Option<OccupationRulesSection>,
    /// 分工资的底薪权重：手艺为零的人也拿这一份。
    pub wage_base_weight: Option<i64>,
    /// 一天涨多少手艺，单位基点。
    pub skill_gain_per_day_bp: Option<i32>,
    /// 每一跳的运输损耗，单位基点。
    pub trade_loss_per_hop_bp: Option<i32>,
    /// 每一跳的贸易抽成，单位基点。
    pub trade_levy_per_hop_bp: Option<i32>,
    /// 跨区路线最多多算几跳。
    pub trade_max_extra_hops: Option<u32>,
    /// 迁徙压力达到多少才走，单位基点。
    pub migration_pressure_bp: Option<i32>,
    /// 目的地要比原地富多少倍才值得走。
    pub migration_min_gain: Option<i64>,
    /// 同一处地方迁徙冷却多少天。
    pub migration_return_cooldown_days: Option<u64>,
    /// 一次迁徙最少走几个生灵。
    pub migration_min_beings: Option<u32>,
    /// 一次迁徙最多走几个生灵。
    pub migration_max_beings: Option<u32>,
    /// 官员起歪心的概率，单位基点。
    pub corruption_probability_bp: Option<i32>,
    /// 贪腐被查获的概率，单位基点。
    pub corruption_caught_bp: Option<i32>,
    /// 一笔贪腐的最小金额。
    pub corruption_min_amount: Option<i64>,
    /// 一笔贪腐的最大金额。
    pub corruption_max_amount: Option<i64>,
    /// 一 tick 最多记几笔贪腐。
    pub max_corruption_per_tick: Option<u32>,
    /// 饥饿高于它才赈济，单位基点。
    pub relief_hunger_bp: Option<i32>,
    /// 一次赈济能动用国库的份额，单位基点。
    pub relief_budget_bp: Option<i32>,
    /// 钱包低于它就不赈济。
    pub relief_purse_floor: Option<i64>,
    /// 一次赈济发多少。
    pub relief_grant: Option<i64>,
    /// 畜群承载量的分母：一面积份额除以它得几头。
    pub herd_capacity_divisor: Option<u32>,
    /// 新建畜群放几头。
    pub herd_start_head: Option<u32>,
    /// 建群要备多少克饲料。
    pub herd_found_feed_grams: Option<i64>,
    /// 建群时畜群的初始膘情，单位基点。
    pub herd_start_condition_bp: Option<i32>,
}

/// `rules/material.json` 的 `"rules.occupation"` 段：职业权重与名额（JOB-0120）。
///
/// 字段语义与 `world-sim` 的 `OccupationRules` 一一对应；`None` 表示内容包没说，
/// 由默认规则补齐。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct OccupationRulesSection {
    /// 农夫的基数权重（另加耕地数）。
    pub farmer_base: Option<u32>,
    /// 牧民的基数权重（另加牧场数）。
    pub herder_base: Option<u32>,
    /// 林夫的基数权重（另加林地数）。
    pub forester_base: Option<u32>,
    /// 矿工的基数权重（另加矿点数）。
    pub miner_base: Option<u32>,
    /// 工匠的基数权重（有工地才给）。
    pub builder_base: Option<u32>,
    /// 磨坊工的名额。
    pub miller: Option<HandsRuleSection>,
    /// 面包师的名额。
    pub baker: Option<HandsRuleSection>,
    /// 织工的名额。
    pub weaver: Option<HandsRuleSection>,
    /// 铁匠的名额。
    pub smith: Option<HandsRuleSection>,
    /// 木匠的名额。
    pub carpenter: Option<HandsRuleSection>,
}

/// 一门手艺的名额：一份活多少料、最多几个人。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HandsRuleSection {
    /// 一份活要的原料，单位克。
    pub lot_grams: Option<i64>,
    /// 名额上限。
    pub most: Option<u32>,
}

/// 采掘日产量表：内容包只写想改的那几种，其余沿用默认。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExtractionYieldsSection {
    /// 木材每天产量，单位克。
    pub timber: Option<i64>,
    /// 石料每天产量，单位克。
    pub stone: Option<i64>,
    /// 矿石每天产量，单位克。
    pub ore: Option<i64>,
    /// 黏土每天产量，单位克。
    pub clay: Option<i64>,
    /// 茅草每天产量，单位克。
    pub thatch: Option<i64>,
    /// 鱼每天产量，单位克。
    pub fish: Option<i64>,
}

// ---- 命名规则预设（JOB-0121）：一份可选的规则套装 ----

/// `assets/content/templates/rulesets.json`：这个内容包提供的命名规则预设（JOB-0121）。
///
/// 整份文档是**可选**的：内容包不写它，就等于「没有预设」，世界仍可按 `rules/material.json`
/// 的 `rules` 段或默认值生成。写了却为空数组同样合法——两种情况都表示「作者没给预设」，
/// 区别只是作者明确说过一次。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesetCatalog {
    /// 整个内容包的版本号，必须等于 `manifest.json` 的 `dataset_version`。
    pub dataset_version: u32,
    /// 预设列表，按作者书写顺序；空数组合法。
    pub rulesets: Vec<RulesetTemplate>,
}

impl RulesetCatalog {
    /// 一份没有任何预设的目录。
    ///
    /// 内容包没写这份文档时用它占位，于是「没写」与「写了空数组」在上层是同一件事。
    #[must_use]
    pub fn empty(dataset_version: u32) -> Self {
        Self {
            dataset_version,
            rulesets: Vec::new(),
        }
    }
}

/// 一套命名规则预设：世界里选它，就按它生成 `WorldRules`（JOB-0121）。
///
/// `id` 是写进世界状态与命令行里的稳定标识（小写字母、数字与连字符，最长 32 字节），
/// `name_zh` 是给人看的中文名。`rules` 与 `rules/material.json` 的 `rules` 段同形，
/// 所以两者的校验与换算只有一份实现。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesetTemplate {
    /// 稳定标识，包内唯一。
    pub id: String,
    /// 中文显示名，不能为空。
    pub name_zh: String,
    /// 这套预设覆盖的规则；没写的字段沿用默认值。
    #[serde(default)]
    pub rules: RulesSection,
}
