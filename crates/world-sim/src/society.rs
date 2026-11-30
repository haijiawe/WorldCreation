//! 社会与文明：人口、派系、阶段，以及技术阶梯。
//!
//! 本模块是 JOB-0008 的**策略那一半**。它拥有封闭枚举
//! （[`CivilizationStage`]、[`TechNode`]）、[`Faction`] 记录、两个人口
//! 访问函数，以及四个新 system 所查的每一个阈值常量。它不持有
//! 任何需要 tick 或变更缓冲的行为：
//! [`crate::systems::population_system`], [`crate::systems::faction_system`],
//! [`crate::systems::technology_system`] 和
//! [`crate::systems::civilization_stage_system`] 读取这些值并发出 mutation。
//!
//! # 技术阶梯定义在哪里
//!
//! [`TechNode`] **不**在这里定义。它是 `world-domain` 类型的再导出，因为
//! `world-gen` 需要同一条阶梯，而边界检查器在两个方向上
//! 都禁止依赖。一处声明意味着一种拼写和一套编号：两边以前
//! 各带一份拷贝，而在合并拷贝之前它们的文本名就已经漂移开了。
//! 如今不一致是编译错误，而不是无声的分歧。
//!
//! # 只用整数
//!
//! 这里没有任何东西用浮点。每个比率要么是整数除法，要么是具名
//! 基点常量，所以两台同种子、同状态的机器产出
//! 逐字节相同的计划。

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use world_domain::{BasisPoints, EntityId, EntityKind, Tick};

use crate::state::WorldState;

// ---------------------------------------------------------------------------
// 文明阶段
// ---------------------------------------------------------------------------

/// 一个文明把自己组织到了什么程度。
///
/// 排序*就是*进程：[`CivilizationStage::ordinal`] 等于派生的
/// 判别值，所以"更晚"和"更大"是一回事。该值只会
/// 向前走 —— [`crate::change::Mutation::SetCivilizationStage`] 会拒绝相等或更小的
/// 阶段，而不是忽略它，因为静默的空操作会掩盖坏掉的闸门。
///
/// # 线路格式
///
/// 人类可读格式（测试里的 JSON）存 [`CivilizationStage::as_str`]；二进制
/// 格式把 [`CivilizationStage::ordinal`] 存为一个字节（postcard）。这照搬了
/// `world-domain` 内部 `closed_enum!` 宏对它自己的枚举所做的事；本 crate 不能
/// 用那个宏（它没有导出），所以下面两个 impl 重复了该行为
/// deliberately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CivilizationStage {
    /// 几户人家，没有常设权威。
    #[default]
    Band = 0,
    /// 若干个承认共同血统的族群。
    Tribe = 1,
    /// 有首领和世袭地位的分层社会。
    Chiefdom = 2,
    /// 能征税、能书写的官僚制。
    State = 3,
    /// 同一权威下的若干国家。
    Empire = 4,
}

impl CivilizationStage {
    /// 每个阶段，按进程顺序。
    pub const ALL: [Self; 5] = [
        Self::Band,
        Self::Tribe,
        Self::Chiefdom,
        Self::State,
        Self::Empire,
    ];

    /// 阶段数量。
    pub const COUNT: usize = Self::ALL.len();

    /// 稳定的数字码，等于该变体的判别值。
    #[must_use]
    pub const fn ordinal(self) -> u8 {
        self as u8
    }

    /// 稳定的小写名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Band => "band",
            Self::Tribe => "tribe",
            Self::Chiefdom => "chiefdom",
            Self::State => "state",
            Self::Empire => "empire",
        }
    }

    /// 解码一个数字码。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Band),
            1 => Some(Self::Tribe),
            2 => Some(Self::Chiefdom),
            3 => Some(Self::State),
            4 => Some(Self::Empire),
            _ => None,
        }
    }

    /// 解析精确的小写名；其他任何东西都是 `None`。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stage| stage.as_str() == text)
    }

    /// 下一个阶段，在 [`CivilizationStage::Empire`] 处为 `None`。
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        Self::from_code(self.ordinal() + 1)
    }
}

impl core::fmt::Display for CivilizationStage {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for CivilizationStage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.serialize_str(self.as_str())
        } else {
            serializer.serialize_u8(self.ordinal())
        }
    }
}

impl<'de> Deserialize<'de> for CivilizationStage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;

        if deserializer.is_human_readable() {
            let text = String::deserialize(deserializer)?;
            Self::parse(&text)
                .ok_or_else(|| D::Error::custom(format!("unknown civilization stage {text:?}")))
        } else {
            let code = u8::deserialize(deserializer)?;
            Self::from_code(code)
                .ok_or_else(|| D::Error::custom(format!("unknown civilization stage code {code}")))
        }
    }
}

/// 一个阶段进入前所需的人口。
///
/// `Band` 是起始阶段，所以它的要求是 `0`：要成为
/// band.
#[must_use]
pub const fn stage_population_requirement(stage: CivilizationStage) -> u32 {
    match stage {
        CivilizationStage::Band => 0,
        CivilizationStage::Tribe => TRIBE_POPULATION,
        CivilizationStage::Chiefdom => CHIEFDOM_POPULATION,
        CivilizationStage::State => STATE_POPULATION,
        CivilizationStage::Empire => EMPIRE_POPULATION,
    }
}

/// 一个阶段额外需要的技术，若有。
///
/// 这条阶梯刻意*不是*技术前缀：`State` 要 `Writing` 却
/// 不在乎 `Metallurgy`，因为组织先通过文书扩散，再通过
/// 冶炼扩散。只有技术阶梯本身严格前缀闭合。
#[must_use]
pub const fn stage_tech_requirement(stage: CivilizationStage) -> Option<TechNode> {
    match stage {
        CivilizationStage::Band | CivilizationStage::Tribe => None,
        CivilizationStage::Chiefdom => Some(TechNode::Agriculture),
        CivilizationStage::State => Some(TechNode::Writing),
        CivilizationStage::Empire => Some(TechNode::Metallurgy),
    }
}

/// 世界满足 `stage` 的每个闸门时返回 `true`。
///
/// 人口闸门和技术闸门都必须成立。这是唯一决定该
/// 闸门的地方，所以推进阶段的 system 和检查
/// 阈值的测试不会互相矛盾。
#[must_use]
pub fn stage_unlocked(state: &WorldState, stage: CivilizationStage) -> bool {
    if population_total(state) < stage_population_requirement(stage) {
        return false;
    }
    match stage_tech_requirement(stage) {
        Some(tech) => state.civilization.discovered.contains(&tech),
        None => true,
    }
}

/// 高于 [`CivilizationStage::Band`] 的第一个阶段所需的人口。
///
/// 写这条阶梯时这四个数没有校准；它们沿袭了
/// 真实阶梯的历史形状（几十、几百、几千、几万）。本
/// crate 实际生成的世界人数远少于那个量级，所以 JOB-0072 先测量了世界
/// 能到达多少，才保留其中任何一个。测量与改动见 [`EMPIRE_POPULATION`]。
/// 以及改了什么。
pub const TRIBE_POPULATION: u32 = 50;

/// [`CivilizationStage::Chiefdom`] 所需的人口。
///
/// JOB-0072 把它从 `500` 下调。测量（对 3,000 tick 跑十六次：seed 1 上的十一个
/// 原型，加上 seed 1-6 的 `realistic_earth`，在出货的四十七 system
/// 注册表上）发现人口上限在 3 到 767 之间，十六个世界中只有九个
/// 曾超过 500 —— 同一世界中它上方再无空间容纳两级。
pub const CHIEFDOM_POPULATION: u32 = 200;

/// [`CivilizationStage::State`] 所需的人口。
///
/// JOB-0072 把它从 `5_000` 下调。测量到的世界连它的十分之一都没到：
/// 最大的峰值是 767，所以 `State` 是任何世界都爬不上去的一级，而 `Empire` 更
/// 远。两者都是装饰。
pub const STATE_POPULATION: u32 = 400;

/// [`CivilizationStage::Empire`] 所需的人口。
///
/// JOB-0072 把它从 `50_000` 下调。按测量到的上限校准，而不是按
/// 历史阶梯：测到的最大世界（`realistic_earth`，seed 3）峰值 767，
/// 这一级位于其 85%，所以帝国是一个几乎填满其土地的世界。十六次
/// 测量运行中有四次达到。
///
/// 因此四级是 `50 / 200 / 400 / 650`：严格递增，且每一级都在
/// 生成世界实际能到达的范围内。这条阶梯仍依赖世界规模 ——
/// 它是为 JOB-0072 的十四地点世界推导的，产生更大世界的
/// 生成器必须重新推导它，而不是继承这些数字。有两个后果
/// 是刻意的并由测试锁定：一个极小原型（四个地点、十四个席位）永远是
/// band，且最高一级很少见。
pub const EMPIRE_POPULATION: u32 = 650;

// ---------------------------------------------------------------------------
// 技术阶梯
// ---------------------------------------------------------------------------

/// 技术阶梯的一级。
///
/// 定义在 `world-domain` 中并在此再导出，因为本 crate
/// 和 `world-gen` 都需要这条阶梯，而边界检查器在两个方向上
/// 都禁止依赖。这是一个类型两个名字，不是两份拷贝：
/// `world_sim::society::TechNode` 和 `world_gen::layers::civilization::TechId` 是同一个
/// 条目，所以它们的拼写和编号不可能不一致。
///
/// 这条阶梯是**前缀闭合**的：一个节点只有在更早的每个节点
/// 都已被发现后才能被发现。[`crate::applier`] 在
/// [`crate::change::Mutation::DiscoverTech`] 上强制这一点，所以 system 即使
/// 意外也无法跳级，且"世界认识 `Writing`"确实蕴含"世界认识 `Fire`"。
///
/// # 线路格式
///
/// 人类可读格式存稳定文本名（`"fire"` .. `"spaceflight"`），二进制
/// 格式存声明的 `u8` 码（`0` .. `7`）。两者都来自
/// [`world_domain::tech`] 中那处唯一声明；为何不在本 crate 定义阶梯，见那里。
pub use world_domain::TechNode;

/// 一个节点尚能被发现所需的世界人口。
///
/// 按 [`TechNode::code`] 索引。第一级是免费的（`1`：单个 being 就能点
/// 起火）；此后每一级大约需要前一级五倍的人口，所以
/// 这条阶梯的节奏由人口学而非运气决定。
pub const TECH_POPULATION_REQUIREMENT: [u32; TechNode::COUNT] =
    [1, 20, 90, 400, 2_000, 8_000, 30_000, 100_000];

/// 一次发现成为可能时，必须共享同一地点的 being 数。
///
/// 发现需要*接触*：一个散居隐士的世界什么也发明不出来，无论
/// 其总人口有多大。只有一个地点至少住着这么多活着的
/// being，才可能产生一次发现。
pub const TECH_CONTACT_POPULATION: u32 = 10;

/// 一个节点变得可发现所需的世界人口。
#[must_use]
pub fn tech_population_requirement(tech: TechNode) -> u32 {
    TECH_POPULATION_REQUIREMENT[usize::from(tech.code())]
}

/// 世界尚未发现的第一个节点，按阶梯顺序。
#[must_use]
pub fn next_undiscovered(state: &WorldState) -> Option<TechNode> {
    TechNode::ALL
        .iter()
        .copied()
        .find(|tech| !state.civilization.discovered.contains(tech))
}

// ---------------------------------------------------------------------------
// Factions
// ---------------------------------------------------------------------------

/// 一个有持久身份的组织化群体。
///
/// `strength` **不是**自由数字：它由
/// [`strength_for_members`] 从成员数派生，且 [`crate::systems::faction_system`] 是唯一写入方。
/// 保留名字但失去成员的一方，会在同一次运行中失去实力。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Faction {
    /// 该派系的身份；其 kind 是 [`EntityKind::Faction`]。
    pub id: EntityId,
    /// 确定性名称，由 [`NAME_SYLLABLES`] 组装。
    pub name: String,
    /// 该派系被创立的 tick。
    pub founded_tick: Tick,
    /// 以基点计的实力，`0..=10_000`。
    pub strength: BasisPoints,
}

/// 一名成员贡献的实力基点。
///
/// 250 bp = 2.5% per member, so **40 members** saturate a faction at
/// [`BasisPoints::HUNDRED_PERCENT`]。超出部分的成员不再增加实力：一个派系
/// 不会仅因更大而更强。
pub const STRENGTH_PER_MEMBER_BP: i32 = 250;

/// [`Faction::strength`] 的硬上限，以基点计。
pub const MAX_FACTION_STRENGTH_BP: i32 = BasisPoints::HUNDRED_PERCENT.get();

/// 本切片中一个世界最多持有的派系数。
///
/// 该上限让注册表保持廉价，更重要的是让 `strength` 有意义：
/// 有八个派系时，成员划分仍让每个数字背后是真实的人。
pub const MAX_FACTIONS: usize = 8;

/// 下一个派系自我创立时必须存在的人口。
///
/// 派系需要身体：世界每这么多活着的 being 就创立一个派系，最多至
/// [`MAX_FACTIONS`].
pub const FACTION_FORMATION_POPULATION: u32 = 100;

/// 由成员数蕴含的实力。
///
/// 用饱和整数算术计算的 `min(members * STRENGTH_PER_MEMBER_BP, 10_000)`，
/// 所以任何成员数都不会让换算溢出。
#[must_use]
pub fn strength_for_members(members: u32) -> BasisPoints {
    let members = i32::try_from(members).unwrap_or(i32::MAX);
    let raw = members.saturating_mul(STRENGTH_PER_MEMBER_BP);
    BasisPoints::new(raw.min(MAX_FACTION_STRENGTH_BP))
}

/// 总共 `total` 个派系时，分配给第 `rank` 个派系的活着的人。
///
/// # 成员规则
///
/// 没有成员表，且 [`crate::state::Being`] 不得长出 `faction` 字段。所以
/// 成员关系是 **id 的纯函数**：派系按 [`EntityId`] 升序
/// 排名（[`std::collections::BTreeMap`] 的迭代本就是那个顺序），
/// 一个 being 属于排名等于
/// `being.id.counter() % total` 的那个派系。后果全部是刻意的：
///
/// * 每个活着的 being 恰好属于一个派系，所以划分是完备的；
/// * 没有 being 属于两个派系，所以实力之和等于全部人口；
/// * 答案只依赖 id，所以在各次运行和机器间稳定；
/// * 改变派系数会重排成员关系，而这正是创立一个新
///   派系的*含义* —— 新群体从每一个现有派系中招募。
#[must_use]
pub fn partition_members(state: &WorldState, rank: usize, total: usize) -> u32 {
    if total == 0 || rank >= total {
        return 0;
    }
    let total = total as u128;
    let rank = rank as u128;
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.id.counter() % total == rank)
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// 分配给 `faction` 的活着的 being，派系不存在时为 `0`。
#[must_use]
pub fn faction_members(state: &WorldState, faction: EntityId) -> u32 {
    let Some(rank) = state.society.factions.keys().position(|id| *id == faction) else {
        return 0;
    };
    partition_members(state, rank, state.society.factions.len())
}

/// `being` 所属的派系，世界没有任何派系时为 `None`。
#[must_use]
pub fn faction_of(state: &WorldState, being: EntityId) -> Option<EntityId> {
    let total = state.society.factions.len();
    if total == 0 {
        return None;
    }
    let rank = usize::try_from(being.counter() % total as u128).unwrap_or(0);
    state.society.factions.keys().nth(rank).copied()
}

// ---------------------------------------------------------------------------
// Population
// ---------------------------------------------------------------------------

/// 一个地点唯一的人口读数：那里有多少活着的 being。
///
/// 模拟、投影和测试中的每个"人口"数字都必须来自
/// 此函数或 [`population_total`]，这样"人"恰好只有一个定义。
#[must_use]
pub fn population_at(state: &WorldState, location: EntityId) -> u32 {
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == location)
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// 世界的活着人口：一趟求和 `Σ population_at`。
#[must_use]
pub fn population_total(state: &WorldState) -> u32 {
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// 当前至少住着一个活着的 being 的每个地点。
///
/// 按 [`EntityId`] 升序返回，这是本 crate 中任何东西
/// 唯一可以依赖的顺序。
#[must_use]
pub fn occupied_locations(state: &WorldState) -> BTreeSet<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .map(|being| being.location)
        .collect()
}

// ---------------------------------------------------------------------------
// being id 发放
// ---------------------------------------------------------------------------

/// 该世界将发放的下一个 being id：已用最高计数器加一。
///
/// 派生而非存储：[`crate::state::Society::beings`] 是"哪些 being
/// id 存在"的唯一归宿，死去的 being 也保留（[`crate::state::Being::alive`] `== false`），所以
/// map 中最高的计数器*就是*发放过的最高 id。用派生代替存储
/// 消除了两者可能不一致的唯一途径，也免去每个
/// 生成 being 的地方都要记得自增计数器。
///
/// 这是一个新 being 的 [`EntityId`] 唯一允许的来源
/// （[`crate::change::Mutation::AddBeing`] 除非 id 等于它否则被拒）：从时钟、哈希或
/// 运行时分配器派生的 id 会让回放不可复现。
#[must_use]
pub fn next_being_id(state: &WorldState) -> EntityId {
    being_id_after(state, 0)
}

/// 同一 change set 中第 `offset` 次出生必须携带的 id。
///
/// 对于紧接着的下一个 being，`offset` 是 `0`，恰好就是 [`next_being_id`]。offset
/// 存在的原因是 [`crate::applier::apply`] 拿**pre-tick** 状态校验整个
/// change set：产生多次出生的一 tick 观察不到更早的
/// 落地，所以同一 change set 的第 k 次出生按 `being_id_after(state, k)` 在*同一*
/// pre-tick 状态上检查。这让"出生 id 稠密、从一开
/// 始、永不复用"成为 state 的性质，而不是发出它们的 system 的约定 ——
/// 调用方仍不能选 id，只能按顺序取接下来的。
///
/// [`crate::state::Society::beings`]`keys().next_back()` 是最高键，因为
/// [`std::collections::BTreeMap`] 按键序迭代，且所有 being 共享同一个
/// [`EntityKind`]，所以键序就是计数序。不需要扫描求最大值。
#[must_use]
pub fn being_id_after(state: &WorldState, offset: u64) -> EntityId {
    let counter = match state.society.beings.keys().next_back() {
        Some(last) => last
            .counter()
            .saturating_add(u128::from(offset))
            .saturating_add(1),
        None => u128::from(offset).saturating_add(1),
    };
    EntityId::from_parts(EntityKind::Being, counter)
        .expect("one past an existing being counter is always a representable being id")
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// 生成名字所由拼接的音节。
///
/// 这张表刻意很短：名字只需可区分、可复现，
/// 不必好听。[`crate::systems::faction_system`] 和
/// [`crate::systems::population_system`] 都从它抽取，这就是它在这里
/// 而不在任一 system 里的原因。
pub const NAME_SYLLABLES: [&str; 16] = [
    "ka", "lo", "mi", "ra", "su", "te", "vi", "za", "no", "pe", "ru", "shi", "ta", "vo", "mel",
    "dar",
];

/// 每个生成名字的音节数。
pub const NAME_SYLLABLES_PER_NAME: usize = 3;

/// 由音节索引拼接出一个名字。
///
/// 索引按表长取模，所以越界抽取永远不会 panic；
/// 首音节大写，让结果读起来像名字而不是一个 token。
/// 结果是 ASCII 且最多 `3 * 3 = 9` 字节，远低于 [`crate::applier`] 强制的
/// 64 字节上限。
#[must_use]
pub fn compose_name(indices: &[u32]) -> String {
    let mut name = String::with_capacity(indices.len() * 3);
    for (position, index) in indices.iter().enumerate() {
        let slot = (*index as usize) % NAME_SYLLABLES.len();
        let syllable = NAME_SYLLABLES[slot];
        if position == 0 {
            let mut characters = syllable.chars();
            if let Some(first) = characters.next() {
                name.extend(first.to_uppercase());
                name.push_str(characters.as_str());
            }
        } else {
            name.push_str(syllable);
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_round_trip_through_their_codes_and_names() {
        assert_eq!(CivilizationStage::ALL.len(), 5);
        for stage in CivilizationStage::ALL {
            assert_eq!(CivilizationStage::from_code(stage.ordinal()), Some(stage));
            assert_eq!(CivilizationStage::parse(stage.as_str()), Some(stage));
        }
        assert_eq!(CivilizationStage::from_code(5), None);
        assert_eq!(CivilizationStage::parse("Band"), None);
    }

    #[test]
    fn stages_advance_one_step_at_a_time_and_stop_at_the_top() {
        let mut stage = CivilizationStage::Band;
        let mut seen = Vec::new();
        while let Some(next) = stage.next() {
            seen.push(next);
            stage = next;
        }
        assert_eq!(seen, CivilizationStage::ALL[1..].to_vec());
        assert_eq!(stage, CivilizationStage::Empire);
        assert_eq!(stage.next(), None);
    }

    #[test]
    fn the_population_ladder_rises_strictly_and_starts_at_nothing() {
        // 闸门是阶梯，所以不高过下一级的一级就不算一级。这
        // 是旧数字也会通过的测试；它守形状，不守数值。
        assert_eq!(
            stage_population_requirement(CivilizationStage::Band),
            0,
            "Band is where a world starts, so nothing has to happen to be one"
        );
        let mut previous = 0_u32;
        for stage in &CivilizationStage::ALL[1..] {
            let requirement = stage_population_requirement(*stage);
            assert!(
                requirement > previous,
                "{} needs {requirement}, which is not above the rung below it ({previous})",
                stage.as_str()
            );
            previous = requirement;
        }
    }

    #[test]
    fn every_rung_is_inside_the_range_a_generated_world_reaches() {
        // JOB-0072 测量了十六个世界（seed 1 的十一个原型、seed 1-6 的 `realistic_earth`，
        // 各跑 3,000 tick，出货注册表），最大的峰值 767 人。最高
        // 一级曾是 50,000，没有任何世界能到达。这条测试锁定校准所依据的
        // 上限：如果后来的 job 把阈值抬到超过生成器
        // 能撑住的程度，那一级就又变成装饰，这条测试会说出来。
        const LARGEST_MEASURED_WORLD: u32 = 767;
        // 通过局部变量绑定，让它读起来是对*一对*值的断言，而不是
        // 对一个常量；这一对在下次测量前才恒定，把这种
        // 摩擦显性化正是这条测试的要点。
        let top_rung = EMPIRE_POPULATION;
        let largest_world = LARGEST_MEASURED_WORLD;
        assert!(
            top_rung <= largest_world,
            "the top rung ({top_rung}) is above the largest population measured in a generated \
             world ({largest_world})"
        );
        // 各级也不能挤在一起：每一级至少比下
        // 一级高三分之一，所以跨过一级才有意义。
        let mut previous = stage_population_requirement(CivilizationStage::Tribe);
        for stage in &CivilizationStage::ALL[2..] {
            let requirement = stage_population_requirement(*stage);
            assert!(
                requirement * 3 >= previous * 4,
                "{} needs {requirement}, barely above the rung below it ({previous})",
                stage.as_str()
            );
            previous = requirement;
        }
    }

    #[test]
    fn techs_round_trip_and_their_prefixes_grow_by_one() {
        assert_eq!(TechNode::ALL.len(), 8);
        for &tech in TechNode::ALL {
            assert_eq!(TechNode::from_code(tech.code()), Some(tech));
            assert_eq!(TechNode::from_text(tech.as_str()), Some(tech));
            assert_eq!(tech.prerequisites().len(), usize::from(tech.code()));
        }
        assert_eq!(TechNode::Fire.prerequisites(), &[]);
        assert_eq!(
            TechNode::Writing.prerequisites(),
            &[TechNode::Fire, TechNode::Agriculture, TechNode::Metallurgy]
        );
        assert_eq!(TechNode::Spaceflight.next(), None);
    }

    /// 本 job 存在的意义就是消除这种漂移：`world-sim` 和 `world-gen` 曾
    /// 用两个名字、两套拼写把阶梯声明两次。
    ///
    /// 两处声明如今是一个类型，所以该检查是类型检查：这个绑定只在
    /// [`TechNode`] *就是* `world-domain` 的节点时才能编译。在本 crate 重新引入私有拷贝
    /// 会让 `cargo test` 构建失败，这正是要点 —— 不一致是
    /// 编译错误，而不是测试在运行时要去察觉的东西。
    ///
    /// 断言的其余部分遍历 [`TechNode::ALL`] 而不是手写清单，所以
    /// 只在一边加级无法通过：每一级都必须以它自己的
    /// 位置和文本作答。
    #[test]
    fn the_tech_ladder_is_world_domains_single_definition() {
        let shared: world_domain::TechNode = TechNode::Fire;
        let _: TechNode = world_domain::TechNode::Spaceflight;
        assert_eq!(shared, TechNode::Fire);
        assert_eq!(TechNode::COUNT, world_domain::tech::TechNode::COUNT);

        for (position, tech) in TechNode::ALL.iter().copied().enumerate() {
            assert_eq!(
                usize::from(tech.code()),
                position,
                "{} does not sit at ladder position {position}",
                tech.as_str()
            );
            assert_eq!(TechNode::from_code(tech.code()), Some(tech));
            assert_eq!(
                world_domain::tech::TechNode::from_text(tech.as_str()),
                Some(tech),
                "{} has no matching text name in the shared definition",
                tech.as_str()
            );
        }
    }

    #[test]
    fn strength_is_capped_at_full() {
        assert_eq!(strength_for_members(0).get(), 0);
        assert_eq!(strength_for_members(1).get(), 250);
        assert_eq!(strength_for_members(40).get(), 10_000);
        assert_eq!(strength_for_members(u32::MAX).get(), 10_000);
    }

    #[test]
    fn generated_names_are_capitalised_and_ascii() {
        assert_eq!(compose_name(&[0, 1, 2]), "Kalomi");
        assert_eq!(compose_name(&[]), "");
        // 越界索引回绕而不是 panic。
        assert_eq!(compose_name(&[16, 16, 16]), compose_name(&[0, 0, 0]));
        assert!(compose_name(&[3, 4, 5]).is_ascii());
    }

    #[test]
    fn the_next_being_id_is_one_past_the_highest_key_and_is_never_stored() {
        // 空世界的第一个 being 是 id 1 而不是 0：`EntityId::from_parts` 拒绝
        // 零计数器。
        let empty = WorldState::default();
        let first = next_being_id(&empty);
        assert_eq!(first.kind(), EntityKind::Being);
        assert_eq!(first.counter(), 1);
        assert_eq!(being_id_after(&empty, 0).counter(), 1);

        let mut state = WorldState::default();
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("(Location, 1)");
        for counter in 1..=3_u128 {
            let id = EntityId::from_parts(EntityKind::Being, counter).expect("(Being, counter)");
            state.society.beings.insert(
                id,
                crate::state::Being {
                    id,
                    name: String::from("A"),
                    location,
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::new(0),
                    alive: true,
                },
            );
        }

        // 已在地图里最高键加一；地图是这个事实的唯一归宿。
        assert_eq!(next_being_id(&state).counter(), 4);
        assert_eq!(being_id_after(&state, 0).counter(), 4);
        assert_eq!(being_id_after(&state, 2).counter(), 6);

        // 死去的 being 保留其记录，因而保留其 id：任何东西都不会被复用。
        for being in state.society.beings.values_mut() {
            being.alive = false;
        }
        assert_eq!(next_being_id(&state).counter(), 4);
    }
}
