//! 没有模型可用时，一个 being 想要什么。
//!
//! `world-ai` 可以通过 proposal 接收通道为某个 being 提出一个动作（[`BeingIntent`]），
//! 但世界在模型离线、被限流或干脆未配置时，也必须继续向前运转。
//! 本模块就是那道兜底：[`decide_intent`] 是 `(state, being, tick)` 的
//! **纯函数**，它从不读取时钟、从不抽取随机数，也从不向运行时随机源
//! 申请内存，所以离线的世界与联网的世界一样
//! 具有确定性。
//!
//! # 谁可以调用它
//!
//! [`crate::systems::cognition_system`] 会为每一个*本 tick* 还没有意图的活着的 being
//! 做决定（见 [`crate::state::Society::intents_decided_at`]）。因此同一 tick 里更早落地的
//! 模型 proposal 总是优先；而此刻做出的决定总是取代更早 tick 遗留的意图。
//! 这条规则的两半
//! 都在承重：
//!
//! * 无条件决定会覆盖同一 tick 里的模型结果；
//! * 只在意图表为空时才决定，会让过期意图永久留在原处，
//!   因为 [`crate::state::Society::intents`] 从不清空。
//!
//! # 决策顺序
//!
//! 这个顺序是契约，不是实现细节：既饿又累的 being 必须先吃，
//! 而处在命运锚点上的 being 是在**身体开始抱怨之前**就按故事写的那样做事。
//! 下面这张表是穷尽的，每一步都由
//! `tests/cognition.rs` 里的一个测试钉住。
//!
//! | # | 条件 | 意图（intent） |
//! |---|-----------|--------|
//! | 1 | being 缺失或并非 [`crate::state::Being::alive`] | [`BeingIntent::Idle`] |
//! | 2 | 本 tick 上该 being 有一个 [`FateAnchor`] | 锚定种类（见下） |
//! | 3 | 饥饿 `>=` [`HUNGER_FORAGE_THRESHOLD`] 且此处有食物 | [`BeingIntent::Forage`] |
//! | 4 | 饥饿 `>=` [`HUNGER_FORAGE_THRESHOLD`] 且此处没有食物 | [`BeingIntent::Move`] |
//! | 5 | 能量 `<=` [`ENERGY_REST_THRESHOLD`] | [`BeingIntent::Rest`] |
//! | 6 | 目标为 [`Goal::Belong`]，且该地点至少有 [`SOCIAL_MIN_ALIVE_AT_LOCATION`] 个活着的
//!    being（被决定的那个也在内） | [`BeingIntent::Socialize`] |
//! | 7 | 其他情况 | [`BeingIntent::Idle`] |
//!
//! 第 2 步的锚点映射是刻意的、封闭的：[`AnchorKind::Doom`] 让 being 停下休息，
//! [`AnchorKind::Rise`] 让它迁徙，而 [`AnchorKind::TurningPoint`] 让它去寻找他人。
//! 当同一个 being 在同一 tick 上有不止一个锚点时，向量里的第一个胜出，
//! 因为锚点按作者顺序存储，重读它们不能依赖一个
//! 状态并不保留的
//! 排序。
//!
//! # 「此处有食物」是什么意思
//!
//! 要查两个来源，**任一即可**：
//!
//! 1. being 所在地点的市场，前提是它带有一本 [`GoodId::GRAIN`] 账本且 `stock`
//!    为正（这是经济系统自己的数字，也是消费与市场系统
//!    据以交易的那个数）；
//! 2. 该地点自己的 [`crate::state::Location::food_stock`]（前经济时代的数字，由
//!    [`crate::systems::resource_system`] 再生），在该地点没有市场、
//!    或者没有谷物账本时作为兜底。
//!
//! 只有**两个**来源都为空或都不存在时才算没有食物，此时它把一个饥饿
//! 的 being 送去 [`BeingIntent::Move`]，而不是让它在空市场上做一次毫无意义的
//! [`BeingIntent::Forage`]。取并集而不是「有市场时以市场为准」，正是为了
//! 不让一个经济退化为空账本的世界守着满仓粮食却饿死。
//!
//! # 情绪与记忆是派生的，从不被直接设定
//!
//! [`Mind::mood`] 是**写入时派生**的：每次心智写入落地，应用方（applier）都会从当前状态
//! 重新计算它（见 [`crate::applier`]）。这里刻意没有 `SetMindMood`
//! 变异——情绪是关于状态的看法，若允许两个系统各自设定它，
//! 它们就会与世界不一致。[`Mind::goal`] 与
//! [`Mind::memories`] 则*是*由作者设定的，通过
//! [`crate::change::Mutation::SetMindGoal`] 与
//! [`crate::change::Mutation::PushMemory`]。
//!
//! # 有界记忆
//!
//! [`Mind::memories`] 是一个至多 [`MEMORY_CAP`] 条回忆的环，最旧的先丢。
//! 一个活了一万个 tick 的 being 不会携带一万条记忆；
//! 它带着最近的三十二条，这正是让长期运行的世界状态文件
//! 不会无限增长的原因。

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};
use world_domain::{BasisPoints, BeingIntent, EntityId, Grams, SystemId, Tick};

use crate::state::WorldState;

/// [`crate::systems::cognition_system`] 的系统 id。
///
/// 它放在这里、紧挨着系统所执行的规则，因为另外两处需要这个数字却不需要系统本身：
/// [`crate::applier`] 用它来授权 `SetBeingIntent`，而
/// [`crate::state::Society::intents_decided_at`] 在文档里引用它。已注册系统的
/// id 范围是 `1..=999`，所以 `15` 落在保留区间内，也不会与未注册的
/// proposal 接收通道（`1000`）相撞。
pub const SYSTEM_COGNITION: SystemId = SystemId::new(15);

/// 一个心智在丢弃最旧记忆之前保留多少条回忆。
///
/// 三十二是产品决定，不是存储上的偶然：本批需要的是*最近*的若干经验
/// （我吃到了吗？我挨打了吗？那个锚点触发了吗？），而二的幂让
/// 这个环在档案视图里检查起来很便宜。
pub const MEMORY_CAP: usize = 32;

/// 饥饿达到或高于该值时 being 去找食物（`8000` 基点，即 80%）。
pub const HUNGER_FORAGE_THRESHOLD: BasisPoints = BasisPoints::new(8_000);

/// 能量达到或低于该值时 being 休息（`2000` 基点，即 20%）。
pub const ENERGY_REST_THRESHOLD: BasisPoints = BasisPoints::new(2_000);

/// 一个 [`Goal::Belong`] 的 being 要在某地社交，该地必须有多少个活着的 being，
/// **被决定的 being 本身也算**。
///
/// 计数刻意包含自己：冻结的契约把规则写成「该地活着的 being >= 2」，
/// 这个说法把行动者算在内，所以一个同伴就够作伴了。这与
/// [`crate::cognition::neighbours_alive`] 刻意不同：后者排除行动者，
/// 用于填充情绪量表。
pub const SOCIAL_MIN_ALIVE_AT_LOCATION: usize = 2;

/// 饥饿达到或低于该值时，being 在 [`Goal::Prosper`] 意义上算作吃饱（`2000` 基点）。
pub const PROSPER_HUNGER_MAX: BasisPoints = BasisPoints::new(2_000);

/// 能量达到或高于该值时，being 在 [`Goal::Prosper`] 意义上算作休息充分（`8000` 基点）。
pub const PROSPER_ENERGY_MIN: BasisPoints = BasisPoints::new(8_000);

/// 每个活着的邻居带来的安全感，单位为基点（`2500`，即满值的四分之一）。
pub const SAFETY_PER_NEIGHBOUR: i32 = 2_500;

/// 邻居超过这个数量就不再增加安全感（四个邻居即可填满量表）。
pub const SAFETY_FULL_NEIGHBOURS: usize = 4;

/// 关于命运锚点的回忆的显著度。
pub const SALIENCE_FATE_ANCHOR: BasisPoints = BasisPoints::new(10_000);

/// 关于迁徙的回忆的显著度（`3000`，例行事件）。
pub const SALIENCE_MOVED: BasisPoints = BasisPoints::new(3_000);

/// 关于遇见某人的回忆的显著度（`5000`，值得反复讲述）。
pub const SALIENCE_MET: BasisPoints = BasisPoints::new(5_000);

/// 一个 being 记住的是哪一类事情。
///
/// 刻意封闭：记忆是一条*有类型*的事实，投影和档案视图可以按它分组，
/// 而不是一行自由文本。新增一个变体属于契约变更。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemoryKind {
    /// being 吃饱了。
    Ate,
    /// being 挨饿了。
    Starved,
    /// being 恢复了。
    Rested,
    /// being 迁徙了。
    Moved,
    /// being 遇到了某人。
    Met,
    /// being 被外部作者（模型、脚本）告知了某件事。
    WasTold,
    /// being 经历了一次 [`FateAnchor`]。
    FateAnchor,
}

impl MemoryKind {
    /// 所有种类，按线码顺序排列。供穷尽测试与投影使用。
    pub const ALL: [Self; 7] = [
        Self::Ate,
        Self::Starved,
        Self::Rested,
        Self::Moved,
        Self::Met,
        Self::WasTold,
        Self::FateAnchor,
    ];

    /// 稳定的线码。绝不重新分配已有的数字。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Ate => 0,
            Self::Starved => 1,
            Self::Rested => 2,
            Self::Moved => 3,
            Self::Met => 4,
            Self::WasTold => 5,
            Self::FateAnchor => 6,
        }
    }

    /// [`Self::code`] 的逆操作。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Ate),
            1 => Some(Self::Starved),
            2 => Some(Self::Rested),
            3 => Some(Self::Moved),
            4 => Some(Self::Met),
            5 => Some(Self::WasTold),
            6 => Some(Self::FateAnchor),
            _ => None,
        }
    }

    /// 稳定的文本形式，供日志、投影与诊断使用。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ate => "ate",
            Self::Starved => "starved",
            Self::Rested => "rested",
            Self::Moved => "moved",
            Self::Met => "met",
            Self::WasTold => "was_told",
            Self::FateAnchor => "fate_anchor",
        }
    }

    /// [`Self::as_str`] 的逆操作，只接受精确的小写拼写。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

/// 一个 being 记住的一件事：何时发生、是什么、有多重要。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    /// 这段经历发生的 tick。
    pub tick: Tick,
    /// 这是哪一类经历。
    pub kind: MemoryKind,
    /// 它有多重要，`0..=10_000` 基点。
    ///
    /// 显著度只是后续挑选时的权重（这个 being 会提起什么？），而不是存储上的
    /// 截断：每条被推入的记忆都会保留，直到 [`MEMORY_CAP`] 把它挤出，
    /// 无论它的显著度多小。
    pub salience: BasisPoints,
}

impl Memory {
    /// 创建一条记忆。
    #[must_use]
    pub const fn new(tick: Tick, kind: MemoryKind, salience: BasisPoints) -> Self {
        Self {
            tick,
            kind,
            salience,
        }
    }
}

/// being 的内心感受，单位为基点。
///
/// 情绪是**写入时派生**的，从不被直接设定：见模块文档。
/// 三个分量由 [`mood_for`] 计算，并在每次心智写入落地时由
/// 由应用方刷新。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mood {
    /// being 感到多安全；来自活着的邻居数量（见
    /// [`SAFETY_PER_NEIGHBOUR`]）。
    pub safety: BasisPoints,
    /// being 感到多饱；是其饥饿的补数。
    pub satiety: BasisPoints,
    /// being 感到多有归属感；只有带同伴的 [`Goal::Belong`] being
    /// 才为满值。
    pub belonging: BasisPoints,
}

impl Mood {
    /// 全零情绪：不安全、饥饿、孤独。一个心智正是从这里开始的。
    pub const ZERO: Self = Self {
        safety: BasisPoints::ZERO,
        satiety: BasisPoints::ZERO,
        belonging: BasisPoints::ZERO,
    };
}

impl Default for Mood {
    fn default() -> Self {
        Self::ZERO
    }
}

/// 一个 being 想达成什么，超出本 tick 的 [`BeingIntent`] 之外。
///
/// 目标比意图更粗、更持久：意图是一个 tick 的动作，
/// 而目标解释一连串动作。[`Goal::SeekMeaning`] 只能通过
/// [`AnchorKind::TurningPoint`] 抵达——being 不会自己决定
/// 说自己的生活需要一个故事。
#[derive(
    Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum Goal {
    /// 保持吃饱、保持呼吸。
    #[default]
    Survive,
    /// 找到并维持陪伴。
    Belong,
    /// 在生存之外建造些什么。
    Prosper,
    /// 在转折点之后寻找意义。
    SeekMeaning,
}

impl Goal {
    /// 所有目标，按线码顺序排列。供穷尽测试使用。
    pub const ALL: [Self; 4] = [
        Self::Survive,
        Self::Belong,
        Self::Prosper,
        Self::SeekMeaning,
    ];

    /// 稳定的线码。绝不重新分配已有的数字。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Survive => 0,
            Self::Belong => 1,
            Self::Prosper => 2,
            Self::SeekMeaning => 3,
        }
    }

    /// [`Self::code`] 的逆操作。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Survive),
            1 => Some(Self::Belong),
            2 => Some(Self::Prosper),
            3 => Some(Self::SeekMeaning),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Survive => "survive",
            Self::Belong => "belong",
            Self::Prosper => "prosper",
            Self::SeekMeaning => "seek_meaning",
        }
    }

    /// [`Self::as_str`] 的逆操作，只接受精确的小写拼写。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|goal| goal.as_str() == text)
    }
}

/// 一个 being 脑子里携带的一切：回忆、情绪与目标。
///
/// # 为什么记忆用 `VecDeque` 而不是 `Vec`
///
/// 淘汰会丢弃*最旧*的那条记忆，也就是队列的队首。[`MEMORY_CAP`] 使它
/// 成为环形缓冲区，所以多记住一件事的代价是常数，一个 being 的内存
/// 占用也因此有界，无论世界跑多久。
///
/// # 为什么死亡不回收一份心智
///
/// 一个死去 being 的 [`Mind`] 会留在 [`crate::state::Narrative::minds`] 里。没有删除
/// 变异，而发明一个会让宇宙在 [`crate::state::Society::beings`] 仍持有
/// 记录时忘掉某个人——两张表会漂移，回放就会取决于某个系统恰好读的是
/// 哪一张。让它保持诚实的不变量是 `minds.keys() ⊆ beings.keys()`：
/// 心智为 being 而创建，也从不比它活得久，因为唯一的写入者是
/// [`crate::systems::cognition_system`]，而它只访问活着的
/// being（人物）。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Mind {
    /// 最近的若干条回忆，最旧的在前，至多 [`MEMORY_CAP`] 条。
    pub memories: VecDeque<Memory>,
    /// being 此刻对世界的感受。
    ///
    /// **写入时派生：**这不是一项独立的输入。[`mood_for`] 会从当前状态
    /// 计算它，并在 [`crate::change::Mutation::SetMindGoal`] 或
    /// [`crate::change::Mutation::PushMemory`] 落地时由应用方刷新。
    /// 不要去找某个设定情绪的变异；根本没有，因为同一个看法有两个
    /// 作者，正是让 being 在挨饿的同时显得开心的
    /// 原因。
    pub mood: Mood,
    /// being 想在一连串 tick 里达成什么。
    pub goal: Goal,
}

impl Default for Mind {
    fn default() -> Self {
        Self {
            memories: VecDeque::new(),
            mood: Mood::ZERO,
            goal: Goal::Survive,
        }
    }
}

impl Mind {
    /// 记录一条记忆，超过 [`MEMORY_CAP`] 时丢弃最旧的一条。
    ///
    /// 这是记忆进入心智的*唯一*方式；应用方在验证显著度范围之后，
    /// 通过 [`crate::change::Mutation::PushMemory`] 调用它。
    pub fn remember(&mut self, memory: Memory) {
        self.memories.push_back(memory);
        while self.memories.len() > MEMORY_CAP {
            self.memories.pop_front();
        }
    }

    /// 最近的一条记忆，如果该 being 有的话。
    #[must_use]
    pub fn latest(&self) -> Option<&Memory> {
        self.memories.back()
    }

    /// being 携带了多少条记忆。
    #[must_use]
    pub fn memory_count(&self) -> usize {
        self.memories.len()
    }
}

/// 一个 [`FateAnchor`] 标记的是哪一类转折点。
///
/// 这三种是生成器与命运引擎可以写入的封闭词汇；每一种都映射到
/// [`decide_intent`] 里的一个行为。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnchorKind {
    /// 一个改变 being 走向的选择：它去寻找他人。
    TurningPoint,
    /// being 的故事转向终结：它停下并休息。
    Doom,
    /// being 的故事向上转折：它继续迁徙。
    Rise,
}

impl AnchorKind {
    /// 所有种类，按线码顺序排列。供穷尽测试使用。
    pub const ALL: [Self; 3] = [Self::TurningPoint, Self::Doom, Self::Rise];

    /// 稳定的线码。绝不重新分配已有的数字。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::TurningPoint => 0,
            Self::Doom => 1,
            Self::Rise => 2,
        }
    }

    /// [`Self::code`] 的逆操作。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::TurningPoint),
            1 => Some(Self::Doom),
            2 => Some(Self::Rise),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TurningPoint => "turning_point",
            Self::Doom => "doom",
            Self::Rise => "rise",
        }
    }

    /// 这种锚点强加给其对象的意图。
    ///
    /// 毁灭（Doom）让 being 停下，崛起（Rise）让它迁徙，转折点（TurningPoint）让它去找
    /// 他人。见模块文档里决策顺序的第 2 步。
    #[must_use]
    pub const fn intent(self) -> BeingIntent {
        match self {
            Self::TurningPoint => BeingIntent::Socialize,
            Self::Doom => BeingIntent::Rest,
            Self::Rise => BeingIntent::Move,
        }
    }
}

/// 关于某个 being 的一条故事层事实，挂在某个 tick 上。
///
/// 锚点是命运引擎（之后还有模型）说「此刻很重要」的方式，同时
/// 不允许它们把散文写进状态。它们按 tick、按作者顺序存储，
/// 因此 [`decide_intent`] 无需扫描整个世界就能找到它们。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FateAnchor {
    /// 该锚点所关于的 being。
    pub subject: EntityId,
    /// 这是哪一种时刻。
    pub kind: AnchorKind,
    /// 一个简短的稳定标签，供档案视图使用。绝不是散文，也绝不按运行生成。
    pub label: &'static str,
}

impl FateAnchor {
    /// 创建一个锚点。
    #[must_use]
    pub const fn new(subject: EntityId, kind: AnchorKind, label: &'static str) -> Self {
        Self {
            subject,
            kind,
            label,
        }
    }
}

/// [`FateAnchor`] 的可序列化形式：标签以字符串的形式传输。
#[derive(Serialize)]
struct AnchorRef<'a> {
    subject: EntityId,
    kind: AnchorKind,
    label: &'a str,
}

/// [`FateAnchor`] 的可反序列化形式。
#[derive(Deserialize)]
struct AnchorOwned {
    subject: EntityId,
    kind: AnchorKind,
    label: String,
}

impl Serialize for FateAnchor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        AnchorRef {
            subject: self.subject,
            kind: self.kind,
            label: self.label,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for FateAnchor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let owned = AnchorOwned::deserialize(deserializer)?;
        Ok(Self {
            subject: owned.subject,
            kind: owned.kind,
            label: intern_label(owned.label),
        })
    }
}

/// 把一个已解码的标签还原成 `&'static str`。
///
/// [`FateAnchor::label`] 的类型是 `&'static str`，因为锚点是从内容字面量
/// 编写的；解码快照是文本以拥有所有权的数据到达的唯一地方。
/// 这些字节对每个解码出的锚点泄漏一次，这是安全的，范围由快照中锚点的
/// 数量所限，并且保住了冻结契约所指定的类型，而不是把它放宽成
/// `String`（那会改变每个锚点的线格式布局）。
fn intern_label(label: String) -> &'static str {
    Box::leak(label.into_boxed_str())
}

/// 每个地点的活着的 being 数量，一次遍历建好之后反复查询。
///
/// [`alive_count_at`] 和 [`neighbours_alive`] 靠遍历整张 being 表来回答这个问题，
/// 于是每个 being 都要问一次的系统每 tick 要付 O(beings x beings) 的代价。
/// 这个索引用一次查表回答同一个问题：每 tick 建一次
/// （[`Crowd::of`]，O(beings × log locations)），再按 being 逐个查询，合计 O(beings × log locations)。
///
/// 它是精确的，不是近似：这些计数是
/// [`crate::state::Society::beings`] 的纯投影，所以从某个状态建好、并在该状态
/// 不变期间复用的索引，与每次都重新扫描的结果无从区分。调用方要负责
/// 「不变」那一半——[`crate::applier`] 在任何可能移动或杀死 being 的变异落地
/// 的那一刻就丢弃它的缓存副本。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crowd {
    alive_at: BTreeMap<EntityId, usize>,
}

impl Crowd {
    /// 只遍历 `state` 一遍，统计每个地点的活着的 being 数量。
    #[must_use]
    pub fn of(state: &WorldState) -> Self {
        let mut alive_at: BTreeMap<EntityId, usize> = BTreeMap::new();
        for being in state.society.beings.values() {
            if being.alive {
                *alive_at.entry(being.location).or_insert(0) += 1;
            }
        }
        Self { alive_at }
    }

    /// `location` 上有多少个活着的 being，也就是 `location` 的全部人群。
    ///
    /// 对同一状态，等于 [`alive_count_at`]。
    #[must_use]
    pub fn alive_count_at(&self, location: EntityId) -> usize {
        self.alive_at.get(&location).copied().unwrap_or(0)
    }

    /// 有多少个*其他*活着的 being 与 `being` 处于同一地点。
    ///
    /// 对同一状态，等于 [`neighbours_alive`]：活着的 `being` 是所计人群的一员，
    /// 而死去的那个两边都不计。
    #[must_use]
    pub fn neighbours_alive(&self, state: &WorldState, being: EntityId) -> usize {
        let Some(record) = state.society.beings.get(&being) else {
            return 0;
        };
        let here = self.alive_count_at(record.location);
        if record.alive {
            here.saturating_sub(1)
        } else {
            here
        }
    }
}

/// 决定 `being` 在 `tick` 上做什么，只使用它能看见的状态。
///
/// 纯函数：同一组 `(state, being, tick)` 在任何机器、任何一次运行上都得到
/// 同一个意图。完整的、有顺序的决策表见模块文档。
///
/// 这是一次性形式：它为单次调用构建一个 [`Crowd`]。要在同一状态上连续
/// 为许多 being 做决定的调用方，应当建一次人群，然后用
/// [`decide_intent_with`]。
#[must_use]
pub fn decide_intent(state: &WorldState, being: EntityId, tick: Tick) -> BeingIntent {
    decide_intent_with(state, &Crowd::of(state), being, tick)
}

/// [`decide_intent`] 针对预先建好的 [`Crowd`] 的版本，而这个群体索引必须由 `state` 建出。
///
/// 结果与 [`decide_intent`] 完全相同；它存在的意义是让每 tick 的循环只付一次
/// 人群索引的代价，而不是每个 being 付一次。
#[must_use]
pub fn decide_intent_with(
    state: &WorldState,
    crowd: &Crowd,
    being: EntityId,
    tick: Tick,
) -> BeingIntent {
    let Some(record) = state.society.beings.get(&being) else {
        return BeingIntent::Idle;
    };
    if !record.alive {
        return BeingIntent::Idle;
    }

    if let Some(anchor) = anchor_for(state, being, tick) {
        return anchor.kind.intent();
    }

    if record.hunger >= state.rules.forage_hunger_bp {
        return if has_food(state, record.location) {
            BeingIntent::Forage
        } else {
            BeingIntent::Move
        };
    }

    if record.energy <= ENERGY_REST_THRESHOLD {
        return BeingIntent::Rest;
    }

    let goal = state
        .narrative
        .minds
        .get(&being)
        .map(|mind| mind.goal)
        .unwrap_or_default();
    if goal == Goal::Belong && crowd.alive_count_at(record.location) >= SOCIAL_MIN_ALIVE_AT_LOCATION
    {
        return BeingIntent::Socialize;
    }

    BeingIntent::Idle
}

/// `being` 在 `tick` 上登记的第一个锚点，按作者顺序。
#[must_use]
pub fn anchor_for(state: &WorldState, being: EntityId, tick: Tick) -> Option<FateAnchor> {
    state
        .narrative
        .anchors
        .get(&tick)?
        .iter()
        .find(|anchor| anchor.subject == being)
        .copied()
}

/// `location` 上的一个 being 此刻能否在那里吃到东西。
///
/// 两个来源，任一即可：市场的可食用账本，以及该地点自己的
/// 存粮。为什么是并集而不是优先级，见模块文档。
///
/// # 判据是「够不够吃一顿」，不是「有没有」（R6）
///
/// 以前这里问的是 `stock > 0`：一个只剩 1 克的账本和 9,695 克在判定上等价。后果是把
/// `Forage` 意图发给一个根本吃不饱的人——而 `Forage` 每 tick 只降 20 bp 饥饿、`Idle` 涨
/// 50 bp，追不上的时候人就饿死了，而日志里显示「他那里有粮」。这不是调参能救的，是判据错
/// 了：**「有没有」不等于「够不够这一顿」**。
///
/// 现在按同一套 `economy::grams_to_satiate_in` 问「要吃多少克才饱」，再看账本/存粮够不够。
/// 阈值只有一条，和消费系统共用，所以「判定说有饭吃」与「真的吃到了」不会再各说各的。
#[must_use]
pub fn has_food(state: &WorldState, location: EntityId) -> bool {
    let scarce_hunger = state.rules.forage_hunger_bp;
    let market_edible = state.economy.markets.get(&location).is_some_and(|market| {
        crate::economy::edible_preference_in(&state.material.catalog)
            .into_iter()
            .any(|good| {
                let Some(ledger) = market.goods.get(&good) else {
                    return false;
                };
                let wanted = crate::economy::grams_to_satiate_in(
                    &state.material.catalog,
                    good,
                    scarce_hunger,
                    &state.rules,
                );
                wanted > Grams::ZERO && ledger.stock >= wanted
            })
    });
    if market_edible {
        return true;
    }
    let location_stock = state
        .physical
        .locations
        .get(&location)
        .map(|entry| entry.food_stock.get())
        .unwrap_or(0);
    // 本地存粮不分公司：够吃到饱就算有得吃。份量按最顶饱的那种可食货估算，取最小需求。
    crate::economy::edible_preference_in(&state.material.catalog)
        .into_iter()
        .filter_map(|good| {
            let wanted = crate::economy::grams_to_satiate_in(
                &state.material.catalog,
                good,
                scarce_hunger,
                &state.rules,
            );
            (wanted > Grams::ZERO).then_some(wanted.get())
        })
        .min()
        .is_some_and(|needed| location_stock >= needed)
}

/// 有多少个*其他*活着的 being 与 `being` 处于同一地点。
#[must_use]
pub fn neighbours_alive(state: &WorldState, being: EntityId) -> usize {
    let Some(record) = state.society.beings.get(&being) else {
        return 0;
    };
    state
        .society
        .beings
        .values()
        .filter(|other| other.alive && other.id != being && other.location == record.location)
        .count()
}

/// 有多少个活着的生命（`being` 包含在内）位于 `location`。
#[must_use]
pub fn alive_count_at(state: &WorldState, location: EntityId) -> usize {
    state
        .society
        .beings
        .values()
        .filter(|other| other.alive && other.location == location)
        .count()
}

/// 在给定 `goal` 时，being 当前的身体与同伴状况所隐含的情绪。
///
/// 三个公式都是纯整数的，并在模块文档里钉住：
///
/// * `satiety = 10_000 - hunger`，两端都饱和；
/// * `safety = min(neighbours, 4) * 2_500`，于是四个活着的邻居填满量表；
/// * `belonging = 10_000` 只对至少有一个邻居的 [`Goal::Belong`] being 成立，
///   其余情况为 `0`。
#[must_use]
pub fn mood_for(state: &WorldState, being: EntityId, goal: Goal) -> Mood {
    mood_for_with(state, &Crowd::of(state), being, goal)
}

/// [`mood_for`] 针对预先建好的 [`Crowd`] 的版本，而这个群体索引必须由 `state` 建出。
///
/// 结果与 [`mood_for`] 完全相同；应用方每个变更集只建一次人群，
/// 这样刷新一千个情绪的变更集就不会重扫世界一千遍。
#[must_use]
pub fn mood_for_with(state: &WorldState, crowd: &Crowd, being: EntityId, goal: Goal) -> Mood {
    let Some(record) = state.society.beings.get(&being) else {
        return Mood::ZERO;
    };
    let neighbours = crowd.neighbours_alive(state, being);

    let hunger = record.hunger.get().clamp(0, 10_000);
    let satiety = BasisPoints::new(10_000 - hunger);

    let capped = i32::try_from(neighbours.min(SAFETY_FULL_NEIGHBOURS)).unwrap_or(4);
    let safety = BasisPoints::new((capped * SAFETY_PER_NEIGHBOUR).min(10_000));

    let belonging = if goal == Goal::Belong && neighbours > 0 {
        BasisPoints::HUNDRED_PERCENT
    } else {
        BasisPoints::ZERO
    };

    Mood {
        safety,
        satiety,
        belonging,
    }
}

/// 世界此刻为 `being` 隐含的目标。
///
/// 这个推导刻意简单且是全函数，所以即使什么都没为它写过，being 也总有一个
/// 目标：
///
/// 1. 本 tick 上有一个 [`AnchorKind::TurningPoint`]，则它为 [`Goal::SeekMeaning`]；
/// 2. 饥饿达到或高于 [`HUNGER_FORAGE_THRESHOLD`] 时，它为 [`Goal::Survive`]；
/// 3. 该地点有 [`SOCIAL_MIN_ALIVE_AT_LOCATION`] 个活着的 being（行动者算在内），
///    则它为 [`Goal::Belong`]；
/// 4. 一个吃饱且休息充分的 being 独自一人时，为 [`Goal::Prosper`]；
/// 5. 其他情况为 [`Goal::Survive`]。
///
/// 第 4 步要求 [`PROSPER_HUNGER_MAX`] 与 [`PROSPER_ENERGY_MIN`] *两者*都满足：繁荣是
/// being 有了盈余之后做的事，而带着任何一项抱怨的 being 都没有盈余。
#[must_use]
pub fn derive_goal(state: &WorldState, being: EntityId, tick: Tick) -> Goal {
    derive_goal_with(state, &Crowd::of(state), being, tick)
}

/// [`derive_goal`] 针对预先建好的 [`Crowd`] 的版本，而这个群体索引必须由 `state` 建出。
///
/// 结果与 [`derive_goal`] 完全相同；为什么存在这个拆分，见 [`decide_intent_with`]。
#[must_use]
pub fn derive_goal_with(state: &WorldState, crowd: &Crowd, being: EntityId, tick: Tick) -> Goal {
    let Some(record) = state.society.beings.get(&being) else {
        return Goal::Survive;
    };
    if !record.alive {
        return Goal::Survive;
    }
    if anchor_for(state, being, tick).map(|anchor| anchor.kind) == Some(AnchorKind::TurningPoint) {
        return Goal::SeekMeaning;
    }
    if record.hunger >= state.rules.forage_hunger_bp {
        return Goal::Survive;
    }
    if crowd.alive_count_at(record.location) >= SOCIAL_MIN_ALIVE_AT_LOCATION {
        return Goal::Belong;
    }
    if record.hunger <= PROSPER_HUNGER_MAX && record.energy >= PROSPER_ENERGY_MIN {
        return Goal::Prosper;
    }
    Goal::Survive
}

/// `being` 在 `tick` 上根据它刚做出的决定形成的记忆，如果有的话。
///
/// 每个 being 每 tick 至多一条记忆，按下面的顺序挑选：
///
/// 1. 本 tick 上有一个命运锚点 → [`MemoryKind::FateAnchor`]，显著度为
///    [`SALIENCE_FATE_ANCHOR`]；
/// 2. 饥饿达到或高于 [`HUNGER_FORAGE_THRESHOLD`] → [`MemoryKind::Starved`]，显著度
///    等于饥饿本身（越饿越难忘）；
/// 3. 被决定的意图是 [`BeingIntent::Rest`] → [`MemoryKind::Rested`]，显著度为
///    缺少的那部分能量；
/// 4. [`BeingIntent::Move`] → [`MemoryKind::Moved`]，显著度 [`SALIENCE_MOVED`]；
/// 5. [`BeingIntent::Socialize`] → [`MemoryKind::Met`]，显著度 [`SALIENCE_MET`]；
/// 6. 饥饿达到或低于 [`crate::economy::EAT_THRESHOLD`] → [`MemoryKind::Ate`]，显著度为
///    多出来的饱足；
/// 7. 其他情况什么都不形成：一个吃饱了站着不动的 being 没什么值得记住的。
///
/// [`MemoryKind::WasTold`] 从不在这里产生。它留给外部作者（模型
/// 的解释、脚本化的一个节拍），由它们直接通过
/// [`crate::change::Mutation::PushMemory`] 推入一条记忆。
#[must_use]
pub fn observe_memory(
    state: &WorldState,
    being: EntityId,
    tick: Tick,
    intent: BeingIntent,
) -> Option<Memory> {
    let record = state.society.beings.get(&being)?;
    if !record.alive {
        return None;
    }

    if anchor_for(state, being, tick).is_some() {
        return Some(Memory::new(
            tick,
            MemoryKind::FateAnchor,
            SALIENCE_FATE_ANCHOR,
        ));
    }

    let hunger = record.hunger.get().clamp(0, 10_000);
    if record.hunger >= state.rules.forage_hunger_bp {
        return Some(Memory::new(tick, MemoryKind::Starved, record.hunger));
    }

    match intent {
        BeingIntent::Rest => {
            let energy = record.energy.get().clamp(0, 10_000);
            return Some(Memory::new(
                tick,
                MemoryKind::Rested,
                BasisPoints::new(10_000 - energy),
            ));
        }
        BeingIntent::Move => {
            return Some(Memory::new(tick, MemoryKind::Moved, SALIENCE_MOVED));
        }
        BeingIntent::Socialize => {
            return Some(Memory::new(tick, MemoryKind::Met, SALIENCE_MET));
        }
        BeingIntent::Idle | BeingIntent::Forage => {}
    }

    if hunger <= state.rules.eat_threshold_bp.get() {
        return Some(Memory::new(
            tick,
            MemoryKind::Ate,
            BasisPoints::new(10_000 - hunger),
        ));
    }

    None
}

/// 用当前状态重算 `being` 已存储的情绪，使用预先建好的 [`Crowd`]。
///
/// 心智写入落地时由 [`crate::applier`] 调用；为什么情绪是派生的而不是
/// 直接设定的，见模块文档。没有心智的 being 会被原样放过——应用方在
/// 运行到这里之前已经验证该 being 存在。
///
/// 群体索引必须由 `state` 建出。应用方把索引放在状态旁边
/// 而不是状态里面，因为这个索引是派生的：任何可能移动或杀死 being 的
/// 变异一落地它就被重建，否则随变更集一起丢弃。
pub(crate) fn refresh_mood_with(state: &mut WorldState, crowd: &Crowd, being: EntityId) {
    let Some(goal) = state.narrative.minds.get(&being).map(|mind| mind.goal) else {
        return;
    };
    let mood = mood_for_with(state, crowd, being, goal);
    if let Some(mind) = state.narrative.minds.get_mut(&being) {
        mind.mood = mood;
    }
}
