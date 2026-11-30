//! L6 —— 叙事：历史节拍与命运锚点，从不产出散文。
//!
//! ### 接口契约（请勿改名）
//!
//! [`Narrative`] 只承载计数。L6 是唯一被允许*谈论*故事的一层，但故事文本
//! 不属于模拟状态（关于什么可以进入 `WorldState`，见
//! `docs/05-domain-runtime-contracts.md` §2.3），因此本层只输出两个整数，
//! 别无其他。L6 附近唯一的字符串是社会名称，而它们由
//! [`crate::layers::civilization`] 铸造，不在这里。
//!
//! # 本层决定什么，以及如何决定
//!
//! L6 是一次**纯推导**：它不开启 RNG 流，也不读取时钟，因此一个世界的叙事骨架
//! 是 L0..L5 与配方的函数。于是同一随机种子的两次运行会产生逐字节相同的
//! [`Narrative`] 字节。
//!
//! ## 1. `event_count` —— 推导出的历史节拍
//!
//! 没有组织化社会的世界谈不上有历史，因此只要 [`Civilization::society`] 为
//! [`None`]，`event_count = 0`。注意这样的世界仍可能有智慧生物（见 L5 谓词）——
//! 它只是没有可记录的政体。
//!
//! 否则，计数是一组相互独立、有据可查的节拍之和：
//!
//! ```text
//! event_count = FOUNDING_BEAT                                  1
//!             + civilization.technology.max_level             0 .. 8
//!             + population_scale_beats(population)            0 .. 6
//!             + min(climate.zones.len(), MAX_CLIMATE_BEATS)   0 .. 8
//!             + min(sapients, MAX_SAPIENT_BEATS)              0 .. 4
//!             + MIND_BEAT     (L4→L5 feedback edge)           0 .. 1
//!             + INDUSTRY_BEAT (L5→L3/L2 feedback edge)        0 .. 2
//! ```
//!
//! * **奠基。** 任何社会都有一个起源节拍。
//! * **技术节拍** —— 每项已发现的技术一个，直接来自 L5：
//!   会书写、冶炼、制造引擎的社会拥有更多里程碑。
//! * **人口规模节拍** —— 每超过 [`POPULATION_BEATS_FLOOR`]（100 人）一个完整
//!   数量级一个，上限为 [`POPULATION_BEATS_CAP`] 六个节拍（一亿人）。增长造就
//!   历史；越过该点之后，多出的位数不再是额外的故事。
//! * **环境节拍** —— 每个气候带一个，上限为 [`MAX_CLIMATE_BEATS`]：
//!   拥有十五种气候的世界，比单一气候的冰球拥有更多边疆。这是关于世界
//!   多样性的一种陈述，而非关于其上的人民。
//! * **智慧生物节拍** —— 每个智慧生物物种一个，上限为
//!   [`MAX_SAPIENT_BEATS`]：多个族群意味着接触、贸易与冲突。
//! * **`MIND_BEAT`** —— 来自 [`crate::pipeline::derive_cross_layer_feedback`]
//!   的 L4→L5 反馈边：会使用火或拥有操作肢体的心智能够*改变*它的世界，这本
//!   身就是一个节拍。L6 在本地重新推导该谓词，而不是读取反馈，因为在
//!   [`crate::pipeline::generate`] 中 `derive_cross_layer_feedback` 在 L6 之后运行。
//! * **`INDUSTRY_BEAT`** —— L5→L3/L2 反馈边：人口超过
//!   [`INDUSTRIAL_POPULATION_THRESHOLD`] 且已发现 [`TechId::SteamPower`]
//!   的社会会获得两个额外节拍（工业化，以及它所导致的地貌变迁）。重新推导
//!   的说明同上。
//!
//! 所有加法都是饱和的，因此计数不会回绕；它是一个 `u32`，理论上限远低于
//! `u32::MAX`。
//!
//! ## 2. `fate_anchor_count` —— 因果决定，而非人口
//!
//! ```text
//! fate_anchor_count = recipe.fate_anchors_count
//!                     if meta.causality.determinism == Determinism::FateAnchored
//!                        && meta.causality.fate_anchors
//!                     else 0
//! ```
//!
//! 命运锚点是*世界因果性*的属性，而非取决于社会是否恰好存在，因此
//! [`Narrative`] 的这一半刻意与 L5 无关：一个以命运为锚、却没有社会的世界
//! 仍会得到它的锚点，而一个由统计决定的世界即便拥有繁荣的文明也会一无所获。
//! 两个标志都必须满足：`determinism` 指明因果性的*种类*，而 `fate_anchors`
//! 说明该因果性是否真的放置了锚点。如今在所有原型中二者都一致（L0 将它们
//! 一同设置），而要求二者同时成立，意味着未来某个想要命运式*统计*的原型无法
//! 悄悄铸造锚点。
//!
//! 计数是直接复制的，从不超出，因此 `fate_anchor_count <=
//! recipe.fate_anchors_count` 在构造上恒成立。
//!
//! ## 3. 错误
//!
//! 仅有一个，且它是一种不一致，而非对世界的评判：当 [`Civilization::society`]
//! 为 `Some` 但其人口为 `0` 时，抛出 [`GenError::Invariant`]。L5 保证至少
//! [`MIN_SOCIETY_POPULATION`]，因此这只会对手工构造的 [`Civilization`] 触发；
//! 另一种做法是为一个空无一人的政体输出 `event_count > 0`，而那将是谎言。
//!
//! ## 4. L6 不读取什么
//!
//! `celestial` 与 `geology` 出现在签名中，是因为冻结的调用点会传入它们，但叙事
//! 关乎人：恒星与火山已被计入 L3 的 [`Climate`] 与 L4 的 [`Biosphere`]，在这里
//! 重新计数会对同一个世界重复记账。它们以下划线绑定并加以说明，而非移除，
//! 因为签名已冻结。
//!
//! [`MIN_SOCIETY_POPULATION`]: crate::layers::civilization::MIN_SOCIETY_POPULATION
//! [`TechId::SteamPower`]: crate::layers::civilization::TechId::SteamPower

use serde::{Deserialize, Serialize};

use crate::config::{Determinism, ResolvedRecipe};
use crate::error::GenError;
use crate::layers::biosphere::Biosphere;
use crate::layers::celestial::CelestialSystem;
use crate::layers::civilization::{Civilization, TechId};
use crate::layers::climate::Climate;
use crate::layers::geology::Geology;
use crate::layers::meta::MetaPhysics;
use crate::types::Layer;

/// L6 输出：世界的叙事骨架。
///
/// 字段顺序即编码顺序：只追加，从不重排。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Narrative {
    /// 历史事件的数量。
    pub event_count: u32,
    /// 放置了多少个命运锚点。永不超过配方的
    /// `fate_anchors_count`。
    pub fate_anchor_count: u16,
}

/// 每个社会因存在而获得的那个节拍。
pub const FOUNDING_BEAT: u32 = 1;

/// 人口必须达到 `10^POPULATION_BEATS_FLOOR` = 100，单凭规模才开始贡献节拍。
pub const POPULATION_BEATS_FLOOR: u32 = 2;

/// 至多六个人口规模节拍，即最多 `10^8` 人。
pub const POPULATION_BEATS_CAP: u32 = 6;

/// 至多八个气候带节拍。
pub const MAX_CLIMATE_BEATS: u32 = 8;

/// 至多四个智慧生物物种节拍。
pub const MAX_SAPIENT_BEATS: u32 = 4;

/// 当首个智慧生物能够改变其世界（使用火或拥有操作肢体）时授予的节拍 ——
/// L4→L5 反馈边。
pub const MIND_BEAT: u32 = 1;

/// 因工业化而授予的节拍 —— L5→L3/L2 反馈边。
pub const INDUSTRY_BEAT: u32 = 2;

/// 高于此人口数时工业化边才可能触发；与
/// [`crate::pipeline::derive_cross_layer_feedback`] 中的阈值完全一致。
pub const INDUSTRIAL_POPULATION_THRESHOLD: u64 = 1_000_000;

/// 构建 L6。
///
/// # 错误
///
/// 当存在一个人口为零的社会时，抛出 [`GenError::Invariant`] —— 见模块文档。
/// 一个严酷的或没有社会的世界永远不是错误：它只是拥有更少（或没有）节拍。
pub fn build(
    recipe: &ResolvedRecipe,
    meta: &MetaPhysics,
    _celestial: &CelestialSystem,
    _geology: &Geology,
    climate: &Climate,
    biosphere: &Biosphere,
    civilization: &Civilization,
) -> Result<Narrative, GenError> {
    let event_count = match civilization.society.as_ref() {
        None => 0,
        Some(society) if society.population == 0 => {
            return Err(GenError::Invariant {
                layer: Layer::Narrative,
                rule: "a society always has at least one member",
            });
        }
        Some(society) => event_count_for(society.population, climate, biosphere, civilization),
    };

    Ok(Narrative {
        event_count,
        fate_anchor_count: fate_anchor_budget(recipe, meta),
    })
}

/// 来自模块文档的节拍计数公式。
fn event_count_for(
    population: u64,
    climate: &Climate,
    biosphere: &Biosphere,
    civilization: &Civilization,
) -> u32 {
    let technology_beats = u32::from(civilization.technology.max_level);
    let climate_beats = count_beats(climate.zones.len(), MAX_CLIMATE_BEATS);
    let sapient_beats = count_beats(biosphere.sapient_species.len(), MAX_SAPIENT_BEATS);

    FOUNDING_BEAT
        .saturating_add(technology_beats)
        .saturating_add(population_scale_beats(population))
        .saturating_add(climate_beats)
        .saturating_add(sapient_beats)
        .saturating_add(mind_beat(biosphere))
        .saturating_add(industry_beat(population, civilization))
}

/// 以 `u32` 表示的 `min(value, cap)`，对荒谬的长度做饱和处理而非回绕。
fn count_beats(value: usize, cap: u32) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX).min(cap)
}

/// 每超过 [`POPULATION_BEATS_FLOOR`] 一个完整数量级一个节拍，带上限。
///
/// 此处 `population` 至少为 1，因此 `ilog10` 有定义。
fn population_scale_beats(population: u64) -> u32 {
    population
        .ilog10()
        .saturating_sub(POPULATION_BEATS_FLOOR)
        .min(POPULATION_BEATS_CAP)
}

/// L4→L5 反馈边：能够作用于其世界的智慧生物会创造历史。
fn mind_beat(biosphere: &Biosphere) -> u32 {
    if biosphere
        .first_sapient()
        .is_some_and(|sapient| sapient.fire_use || sapient.manipulators)
    {
        MIND_BEAT
    } else {
        0
    }
}

/// L5→L3/L2 反馈边：超过人口阈值的工业。
fn industry_beat(population: u64, civilization: &Civilization) -> u32 {
    if population > INDUSTRIAL_POPULATION_THRESHOLD
        && civilization.has_technology(TechId::SteamPower)
    {
        INDUSTRY_BEAT
    } else {
        0
    }
}

/// 来自模块文档的命运锚点规则：由因果性决定，而非人口。
fn fate_anchor_budget(recipe: &ResolvedRecipe, meta: &MetaPhysics) -> u16 {
    let causality = &meta.causality;
    if causality.determinism == Determinism::FateAnchored && causality.fate_anchors {
        recipe.fate_anchors_count
    } else {
        0
    }
}
