//! L5 —— 文明：社会、技术，以及 L3/L2 能感知到的人口。
//!
//! ### 接口契约（勿改名）
//!
//! - [`Civilization::population`] —— L5→L3/L2 的反馈在人口超过
//!   `1_000_000` 时触发。
//! - [`Civilization::has_technology`] —— 同一反馈还要求
//!   [`TechId::SteamPower`]；两个条件都来自
//!   `VirtualWorldEngine.ts:98-141`。
//! - [`Civilization::society`] 是 `Option`，因为一个世界可能有智慧生命，
//!   但尚未形成有组织的社会。
//!
//! 新增字段可自由追加（放在末尾，保留 derives）。
//!
//! # 这一层决定什么，以及如何决定
//!
//! L5 对*人口*不加任何自己的随机性：下面的每个数都是 L0..L4 与 recipe 的纯函数。
//! 唯一的抽取是社会名称，它来自冻结的 [`crate::naming`] 解析器，在 L5 的
//! `Settlement #1` / [`world_rng::Purpose::Settlement`] 流上（`draw_index` 0）——
//! 除非 recipe 覆盖了它，如第 5 节所述。因此由同一 recipe 与种子重新生成的世界
//! 会产生相同的字节。
//!
//! ## 1. 社会是否存在？
//!
//! ```text
//! society = Some(..)  iff  biosphere.first_sapient().is_some()      // L4 发现了智慧生命
//!                     &&   recipe.allow_sapient                     // recipe 允许智慧生命
//!                     &&   recipe.sapient_species_count > 0          // 且要求至少一个
//!                     &&   content.archetype.preset.civilization_expected
//! ```
//!
//! 最后一个合取项最重要：`civilization_expected` 位于内容包的 [`PresetTemplate`]，
//! 从不在 [`ResolvedRecipe`] 中，因为它是关于*原型*（“这是一个关于人的故事”）的陈述，
//! 而不是关于某个特定世界。`binary_star`、`desert_world`、`ice_world`、
//! `ocean_world` 与 `dying_earth` 都带 `civilization_expected: false`——即前文明状态，
//! 一个有智慧生命但尚未组织起社会的世界。正因如此，尽管 [`Biosphere::first_sapient`]
//! 回答 `Some`，它们的 [`Civilization::population`] 仍为 `0`。
//!
//! 没有任何东西是*假定*的：一个有智慧生命且 `civilization_expected: true`
//! 但 `allow_sapient: false` 的世界得不到社会；L4 根本没产出智慧生命的世界也同样没有。
//!
//! ## 2. 人口 = 整数承载容量
//!
//! ```text
//! capacity = BASE_CARRYING_CAPACITY            // 3_500_000_000（R9 起）
//!          * habitability_bp  / 1_000          // 0 .. 1_000
//!          * richness_bp      / 10_000         // 5_000 .. 25_000
//!          * sapient_bp       / 1_000          // 1_000 .. 4_000
//! ```
//!
//! * `habitability_bp` 是四项的加权平均，权重之和为 100：
//!   * 40% 气候：[`Climate::zones`] 上 [`climate_habitability_bp`] 的均值，即
//!     每个 [`ClimateKind`]“这种气候能养活人”的权重（热带雨林 950，冰盖 30）；
//!   * 30% 森林覆盖：`content.archetype.climate_bias.forest_cover_bp`
//!     重新缩放到 `0..=1_000`；
//!   * 20% 水圈：主行星的
//!     [`water_coverage`](crate::layers::celestial::Planet::water_coverage)，
//!     `300 + min(water_bp, 7_000) * 7 / 100` —— 人既需要淡水也需要耕地，
//!     所以极旱与全淹没的世界得分都低于均衡的世界；
//!   * 10% 冰盖：`1_000 - content.archetype.climate_bias.ice_cover_bp / 10`，
//!     因为几公里厚的冰不是农田。
//! * `richness_bp = 5_000 + 1_000 * min(biosphere.species_count, 20)` —— 食物网越丰富
//!   能养活的人越多；上限避免某个极度多样的世界压过气候项。
//! * `sapient_bp = 1_000 + 500 * min(sapient_species, 6) - 500`，即每多一个
//!   智慧种，就增加第一个智慧种一半的容量。
//!
//! 随后 `habitability_bp` 会被一个小的火山惩罚削减
//! （`geology.volcanism_index() / 20`，最多 50 bp），因为熔岩原与火山灰
//! 会侵蚀耕地。
//!
//! 所有算术都用整数。中间乘积加宽到 `u128`，所以有界因子不会回绕；
//! 结果随后饱和到 `u64::MAX`。存在的
//! 社会至少有
//! [`MIN_SOCIETY_POPULATION`] 个成员，因为无人的政体不是政体。
//!
//! 关键在于定性方向，并由测试固定：湿润、生机勃勃的世界远高于 `1_000_000`，
//! 严酷的世界则远低于此。
//!
//! ## 3. 技术是一条固定阶梯的前缀
//!
//! `recipe.tech_level`（默认 [`crate::config::DEFAULT_TECH_LEVEL`] `= 5.0`）只量化一次
//! 成 [`Fixed`]，再与整级阈值比较：技术 *k*（从 0 起）当且仅当 `tech_level >= k + 1`
//! 时解锁。阶梯就是 [`TECH_TABLE`]，所以 `discovered` 始终是它的前缀，`max_level`
//! 为 `discovered.len()`。因此默认等级 `5.0` 恰好产出前五项——直到并包括
//! [`TechId::SteamPower`]，而*不是* [`TechId::Electricity`]，后者正是跨层反馈所依赖的边界。
//!
//! ## 4. 错误
//!
//! L5 恰有四条错误路径，全都属于“数据不一致”，从不是“这个世界恰好很严酷”：
//!
//! 1. [`GenError::Quantise`]：当 `recipe.tech_level` 为 `NaN` 或 `±∞` 时——它无法
//!    表示为 Q20。
//! 2. [`GenError::Invariant`]：量化后的 `tech_level` 落在
//!    [`crate::config::TECH_LEVEL_RANGE`] 之外时。recipe 校验已经会拒绝这种情形，
//!    但 [`ResolvedRecipe`] 的字段是公开的，所以手工构造的 recipe 仍可能抵达这一层。
//! 3. [`GenError::Invariant`]：L1 没有产出主行星时——L2..L6 都定义在一颗行星上，
//!    若继续就会悄悄凭空造出一颗。
//! 4. [`GenError::Rng`] / 命名失败：命名流耗尽或内容包无法满足命名边界时；两者都归到
//!    [`Layer::Civilization`]。
//! 5. [`GenError::Invariant`]：`recipe.civilization_name` 去除空白后长于
//!    [`crate::config::MAX_NAME_BYTES`] 时。该覆盖值是与 `WorldRecipe::name` 同限的用户
//!    数据，所以超长属于配置错误，而不是世界严酷。
//!
//! ## 5. 社会的名称
//!
//! 名称优先级由高到低：
//!
//! 1. `recipe.civilization_name`，当其是 `Some(name)` 且 `name.trim()` 非空时。
//!    使用*去除空白后*的文本原文，且**不**抽取任何随机数，所以添加覆盖不会移动任何其它流。
//! 2. 否则用 [`crate::naming`] 解析器，在 L5 的 `Settlement #1` /
//!    [`world_rng::Purpose::Settlement`] 流、通道 [`ChannelId::FactionName`]、
//!    `draw_index` 0 上生成。
//!
//! 空串或纯空白的覆盖视为缺席，回退到生成的名称。[`crate::config::WorldRecipe::merge`]
//! 已把这种情况当作配置错误拒绝，所以带着它抵达 L5 意味着手工构造的
//! [`ResolvedRecipe`]；把“留空”当作“使用生成器”比在此判失败更友好。
//! 去除空白后长于 [`crate::config::MAX_NAME_BYTES`]（64 字节）的覆盖会返回
//! [`GenError::Invariant`]，与 recipe 自身的限制一致。
//!
//! ## 6. 不使用浮点
//!
//! 本模块中没有任何计算用 `f64`/`f32`。`recipe.tech_level` 按契约是 `f64`，
//! 只在此模块边界处精确转换一次，和本 crate 中其它所有量化一样；
//! 其它每个量都是整数或 [`Fixed`]。
//!
//! [`PresetTemplate`]: world_content::PresetTemplate

use world_content::ChannelId;
use world_domain::{EntityId, EntityKind};
use world_rng::{Purpose, RngStream};

use crate::config::{MAX_NAME_BYTES, ResolvedRecipe, TECH_LEVEL_RANGE};
use crate::content::ResolvedContent;
use crate::error::GenError;
use crate::layers::biosphere::Biosphere;
use crate::layers::celestial::CelestialSystem;
use crate::layers::climate::{Climate, ClimateKind};
use crate::layers::geology::Geology;
use crate::layers::layer_key;
use crate::layers::meta::MetaPhysics;
use crate::naming::NameResolver;
use crate::types::{Fixed, Layer};

/// L5 输出：世界的文明（如果它有一个）。
///
/// 字段顺序即编码顺序：只追加，绝不重排。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Civilization {
    /// 有组织的社会（若存在）。
    pub society: Option<Society>,
    /// 技术状态，默认为空（未发现任何技术）。
    pub technology: Technology,
}

impl Civilization {
    /// 总人口，无社会时为 `0`。
    #[must_use]
    pub fn population(&self) -> u64 {
        self.society
            .as_ref()
            .map_or(0, |society| society.population)
    }

    /// `tech` 是否已被发现。
    #[must_use]
    pub fn has_technology(&self, tech: TechId) -> bool {
        self.technology.discovered.contains(&tech)
    }
}

/// 一个有组织的社会。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Society {
    /// 总人口。
    pub population: u64,
    /// 显示名称。
    pub name: String,
}

/// 技术状态。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Technology {
    /// 已发现的技术，按发现顺序。
    pub discovered: Vec<TechId>,
    /// 达到的最高技术等级。
    pub max_level: u16,
}

/// 一个技术标记：共享阶梯上的一级。
///
/// 这是再导出，而非声明。阶梯只在 `world-domain` 定义一次，
/// 因为 `world-sim` 需要同一套词汇，且两个 crate 都不能依赖对方
/// （`docs/dependency-rules.json`）。因此 `world_gen::layers::civilization::TechId` 与
/// `world_sim::society::TechNode` 是同一个类型：一个文本名、一个数字代码，
/// 任一 crate 私有的副本都无法与此编译兼容。
///
/// 代码与文本名沿用本生成器一贯写入的值：可读格式用 `"fire"` ..
/// `"spaceflight"`，二进制格式用 `u8` 代码 `0` .. `7`。
pub use world_domain::tech::TechNode as TechId;

/// 技术阶梯，按发现顺序；`discovered` 始终是它的前缀。
///
/// 这就是共享声明本身（[`TechId::ALL`]），而非另一份手写清单，
/// 所以某一级不可能在此缺失、或只在此出现。
pub const TECH_TABLE: &[TechId] = TechId::ALL;

/// 每个 [`TECH_TABLE`] 条目解锁所需的 `tech_level`，以整级表示。
///
/// 条目 `k` 当且仅当 `tech_level >= k + 1` 时解锁，所以默认等级 `5.0`
/// 恰好发现前五个条目。
///
/// 长度绑定到 [`TechId::COUNT`]：新增一级却不决定其阈值会编译报错，
/// 而不是悄悄截断阶梯。
pub const TECH_THRESHOLDS: [i64; TechId::COUNT] = [1, 2, 3, 4, 5, 6, 7, 8];

/// 一个「biodiversity 最丰富、气候最宜人」的 1:1 地球尺度世界能承载多少人（R9 重标）。
///
/// # 这个数怎么来的
///
/// 行星承载量是 `BASE × 宜居度 × 物种丰富度 × 智慧种数`：
///
/// ```text
/// 宜居度   habitability_bp / 1000     0 .. 1.0   （温带林地典型 0.90）
/// 丰富度   richness_bp / 10000        0.5 .. 2.5 （20 种以上取满 2.5）
/// 智慧种   sapient_bp / 1000          1.0 .. 4.0 （一个智慧种取 1.0）
/// ```
///
/// 1:1 的参照是**地球**：可耕地约 15 亿公顷、按谷物单产折算养得活约 80 亿人。取温带林地
/// 一个典型世界（0.90 × 2.5 × 1.0 = 2.25 倍），
/// `BASE = 8.0e9 / 2.25 ≈ 3.56e9`，取整到 3.5e9。
///
/// 于是类地温带世界落在 79 亿（与地球同量级），丛林世界更高，冰盖世界远低于此。
///
/// # 与旧值的关系
///
/// 旧值 `4_000_000` 是**模型自洽值**：它唯一的依据是「要让类地世界稳过 100 万工业化阈值」，
/// 与任何 1:1 人口尺度无关——它让一颗行星只能站下 40 万人到 4,000 万人，比一个中等国家还少。
/// 工业化阈值（`world_gen::layers::narrative::INDUSTRIAL_POPULATION_THRESHOLD` = 100 万）
/// 仍然远低于新尺度下的任何一个有人类文明的世界，所以阈值的判定方向没有变。
pub const BASE_CARRYING_CAPACITY: u64 = 3_500_000_000;

/// 一个社会能有的最小人口。无人的政体不是政体，
/// 所以当 [`Civilization::society`] 为 `Some` 时，公式绝不向下取整到 `0`。
pub const MIN_SOCIETY_POPULATION: u64 = 1;

/// 默认 `tech_level`（recipe 默认值）发现的技术数量。
///
/// 默认 recipe 的 `discovered.len()`：[`TechId::Fire`] 到
/// [`TechId::SteamPower`]，绝不含 [`TechId::Electricity`]。
pub const DEFAULT_DISCOVERED_COUNT: usize = 5;

/// 每个 [`ClimateKind`] 的宜居权重，以“完全宜居气候”为基准的万分点（`0..=1_000`）。
///
/// 排序依据是生物群系能养活多少人：湿润的热带与
/// 温带在前，干旱与冰封的在后。它只是一个*排序*，不是
/// 测量值；测试只固定方向。
#[must_use]
pub const fn climate_habitability_bp(kind: ClimateKind) -> i64 {
    match kind {
        ClimateKind::TropicalRainforest => 950,
        ClimateKind::TropicalMonsoon => 900,
        ClimateKind::HumidSubtropical => 880,
        ClimateKind::Oceanic => 850,
        ClimateKind::Mediterranean => 780,
        ClimateKind::TropicalSavanna => 750,
        ClimateKind::ContinentalHumid => 720,
        ClimateKind::Steppe => 420,
        ClimateKind::Highland => 400,
        ClimateKind::ContinentalDry => 320,
        ClimateKind::Subarctic => 260,
        ClimateKind::DesertHot => 120,
        ClimateKind::Tundra => 120,
        ClimateKind::DesertCold => 90,
        ClimateKind::IceCap => 30,
    }
}

/// 构建 L5。
///
/// # Errors
///
/// 见模块文档：无法表示或越界的 `recipe.tech_level`、缺失主行星，
/// 或命名/RNG 失败。严酷的世界从不是错误——它只是没有社会，或社会很小。
pub fn build(
    recipe: &ResolvedRecipe,
    _meta: &MetaPhysics,
    celestial: &CelestialSystem,
    geology: &Geology,
    climate: &Climate,
    biosphere: &Biosphere,
    content: &ResolvedContent<'_>,
) -> Result<Civilization, GenError> {
    let technology = technology_from_level(recipe.tech_level)?;

    let society = if expects_society(recipe, biosphere, content) {
        Some(Society {
            population: carrying_capacity(celestial, geology, climate, biosphere, content)?,
            name: society_name(recipe, content)?,
        })
    } else {
        None
    };

    Ok(Civilization {
        society,
        technology,
    })
}

/// 模块文档中的“社会是否存在”判据。
///
/// 四个独立信号必须一致：L4 找到了智慧生命、recipe 允许智慧生命、
/// recipe 要求至少一个，且原型的预设期望一个
/// 有组织的文明。缺任何一个都意味着没有社会——这是一次推导，而不是默认值。
fn expects_society(
    recipe: &ResolvedRecipe,
    biosphere: &Biosphere,
    content: &ResolvedContent<'_>,
) -> bool {
    biosphere.first_sapient().is_some()
        && recipe.allow_sapient
        && recipe.sapient_species_count > 0
        && content.archetype.preset.civilization_expected
}

/// 依据 `tech_level` 构建技术状态。
///
/// 等级只量化一次，随后与 [`TECH_THRESHOLDS`] 比较；因为比较是在递增阶梯上做 `>=`，
/// 所以 `discovered` 按构造就是前缀，`max_level` 即其长度。
fn technology_from_level(tech_level: f64) -> Result<Technology, GenError> {
    let level = Fixed::from_f64(tech_level).map_err(|error| error.in_layer(Layer::Civilization))?;

    let (low, high) = TECH_LEVEL_RANGE;
    let low = Fixed::from_f64(low).map_err(|error| error.in_layer(Layer::Civilization))?;
    let high = Fixed::from_f64(high).map_err(|error| error.in_layer(Layer::Civilization))?;
    if level.raw() < low.raw() || level.raw() > high.raw() {
        return Err(GenError::Invariant {
            layer: Layer::Civilization,
            rule: "recipe validation confines tech_level to TECH_LEVEL_RANGE",
        });
    }

    let mut discovered = Vec::with_capacity(TECH_TABLE.len());
    for (tech, threshold) in TECH_TABLE.iter().zip(TECH_THRESHOLDS) {
        if level.raw() >= Fixed::from_whole(threshold).raw() {
            discovered.push(*tech);
        } else {
            // 阶梯是单调的，所以第一次未命中就终结了前缀。
            break;
        }
    }

    let max_level = u16::try_from(discovered.len()).unwrap_or(u16::MAX);
    Ok(Technology {
        discovered,
        max_level,
    })
}

/// 模块文档描述的整数承载容量。
///
/// 中间乘积加宽到 `u128`，并饱和到 `u64::MAX`；
/// 绝不 panic，也绝不回绕。
fn carrying_capacity(
    celestial: &CelestialSystem,
    geology: &Geology,
    climate: &Climate,
    biosphere: &Biosphere,
    content: &ResolvedContent<'_>,
) -> Result<u64, GenError> {
    let habitability = habitability_bp(celestial, geology, climate, content)?;
    let richness = richness_bp(biosphere.species_count);
    let sapient = sapient_bp(biosphere.sapient_species.len());

    // 每个因子都是非负有界整数，所以 `as u128` 不会丢失符号，
    // 下面的乘积也不会溢出 128 位。
    let mut capacity = u128::from(BASE_CARRYING_CAPACITY);
    capacity = capacity * (habitability as u128) / 1_000;
    capacity = capacity * (richness as u128) / 10_000;
    capacity = capacity * (sapient as u128) / 1_000;

    let capacity = u64::try_from(capacity.min(u128::from(u64::MAX))).unwrap_or(u64::MAX);
    Ok(capacity.max(MIN_SOCIETY_POPULATION))
}

/// 以万分点表示的宜居度（`0..=1_000`）：气候、森林、水与冰的加权平均值，
/// 减去火山惩罚。
fn habitability_bp(
    celestial: &CelestialSystem,
    geology: &Geology,
    climate: &Climate,
    content: &ResolvedContent<'_>,
) -> Result<i64, GenError> {
    let climate_bp = climate_term_bp(climate);
    let forest_bp = i64::from(
        content
            .archetype
            .climate_bias
            .forest_cover_bp
            .clamp(0, 10_000)
            / 10,
    );
    let water_bp = water_term_bp(celestial)?;
    let ice_bp =
        1_000 - i64::from(content.archetype.climate_bias.ice_cover_bp.clamp(0, 10_000) / 10);

    // 权重之和为 100，所以结果保持在 0..=1_000 之内。
    let weighted = climate_bp * 40 + forest_bp * 30 + water_bp * 20 + ice_bp * 10;
    let penalty = volcanism_penalty_bp(geology);
    Ok((weighted / 100 - penalty).max(0))
}

/// 气候区上的平均宜居权重。
///
/// 空的区列表从 L3 不可达，但会返回 `0` 而不是
/// 除零：没有气候的行星养不活任何人。
fn climate_term_bp(climate: &Climate) -> i64 {
    let Some(zone_count) = i64::try_from(climate.zones.len()).ok().filter(|n| *n > 0) else {
        return 0;
    };
    let total: i64 = climate
        .zones
        .iter()
        .map(|zone| climate_habitability_bp(zone.kind))
        .sum();
    total / zone_count
}

/// 水圈项：`300 + min(water_bp, 7_000) * 7 / 100`，即 `300..=790`。
///
/// `water_coverage` 是 `[0, 1]` 内的 Q20 小数；只用整数运算
/// 换算成万分点。70% 的上限是刻意的：超过它，
/// 世界就主要是海洋，而海洋不是农田。
fn water_term_bp(celestial: &CelestialSystem) -> Result<i64, GenError> {
    let planet = celestial.primary_planet().ok_or(GenError::Invariant {
        layer: Layer::Civilization,
        rule: "a generated system always has a primary planet",
    })?;
    let raw = planet.water_coverage.raw().max(0);
    let water_bp = (i128::from(raw) * 10_000 / i128::from(Fixed::ONE.raw())).max(0);
    let water_bp = i64::try_from(water_bp).unwrap_or(i64::MAX);
    Ok(300 + water_bp.min(7_000) * 7 / 100)
}

/// 火山活动带来的小宜居惩罚：`volcanism_index / 20`，即
/// 最多 50 bp。熔岩原与火山灰确实存在，但并非决定性。
fn volcanism_penalty_bp(geology: &Geology) -> i64 {
    let raw = geology.volcanism_index().raw().max(0);
    let volcanism_bp = i128::from(raw) * 1_000 / i128::from(Fixed::ONE.raw());
    i64::try_from((volcanism_bp / 20).max(0)).unwrap_or(i64::MAX)
}

/// 以万分点表示的食物网丰富度：`5_000 + 1_000 * min(species_count, 20)`。
fn richness_bp(species_count: u32) -> i64 {
    5_000 + 1_000 * i64::from(species_count.min(20))
}

/// 智慧种乘数，以千分点表示：第一个种为 `1_000`，
/// 每多一个加 `500`，最多额外六个种。
fn sapient_bp(sapient_species_count: usize) -> i64 {
    let extra = u32::try_from(sapient_species_count.saturating_sub(1))
        .unwrap_or(u32::MAX)
        .min(6);
    1_000 + 500 * i64::from(extra)
}

/// 解析社会名称，优先遵从 recipe 覆盖。
///
/// 优先级与规范化见模块文档第 5 节：非空的 `recipe.civilization_name` 优先
/// 且会被去空白；否则回退到命名解析器，使用 [`crate::layers`] 的分配表中冻结的
/// `Settlement #1` / [`Purpose::Settlement`] / `draw_index 0` 分配。
/// 覆盖路径不抽取任何随机数，所以不会移动其它流。
fn society_name(
    recipe: &ResolvedRecipe,
    content: &ResolvedContent<'_>,
) -> Result<String, GenError> {
    let override_name = recipe
        .civilization_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());

    if let Some(name) = override_name {
        if name.len() > MAX_NAME_BYTES {
            return Err(GenError::Invariant {
                layer: Layer::Civilization,
                rule: "a civilization_name override is at most MAX_NAME_BYTES after trimming",
            });
        }
        return Ok(name.to_owned());
    }

    let resolver = NameResolver::new(content)
        .map_err(|error| GenError::from(error).in_layer(Layer::Civilization))?;
    let key = layer_key(
        recipe.layer_seeds.civilization.get(),
        settlement_entity(),
        Purpose::Settlement,
        0,
    );
    let mut stream = RngStream::new(key);
    resolver
        .generate(ChannelId::FactionName, &mut stream)
        .map_err(|error| GenError::from(error).in_layer(Layer::Civilization))
}

/// L5 拥有的唯一 `Settlement` 实体，依 [`crate::layers`] 的分配表。
fn settlement_entity() -> EntityId {
    EntityId::from_parts(EntityKind::Settlement, 1).expect("counter 1 is a valid EntityId counter")
}
