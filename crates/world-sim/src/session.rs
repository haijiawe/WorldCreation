//! 拥有式模拟会话：由状态机在两次保存之间携带的 [`WorldState`]。
//!
//! [`WorldSession`] 是整个工作区中唯一在 tick *之间* 拥有可变世界（world）的对象。它持有
//! 注册表、保存端口和一条回放轨迹，并拒绝任何只在其他状态下才合法的调用，
//! 且在错误中同时指出这两个状态。
//!
//! # 状态
//!
//! ```text
//! Loading ──▶ Ready ──▶ Running ⇄ Paused
//!    │          │         │   ▲       │
//!    │          │         ▼   │       │
//!    │          │       Saving ───────┘   （一次保存会回到它离开时的状态）
//!    ▼          ▼         │
//!  Failed ◀─────┴─────────┘              任意状态 ──▶ Closed
//! ```
//!
//! * `Backpressured` **不是**一个状态：它是 `Running` 的次状态，由
//!   [`WorldSession::backpressure`] 描述。`Running` 会话总是接受 `advance`；变化的只是
//!   一次调用在回报剩余量之前允许运行多少个 tick。
//! * `Failed` 对前进路径是终态：`start`、`pause`、`resume`、`advance` 和
//!   `save` 全部被拒绝。两个恢复操作（[`WorldSession::load_generation`]、
//!   [`WorldSession::load_previous`]）和 [`WorldSession::close`] 是文档化的例外，
//!   因为一次失败的保存正是它们存在的场景。
//! * `Closed` 对一切操作都是终态。[`WorldSession::close`] 幂等并且从不
//!   刷新（flush）；想要最后一次保存的调用方必须先调用 [`WorldSession::save`]。
//!
//! # 推进与背压
//!
//! 一次 [`WorldSession::advance`] 调用最多运行 [`WorldSession::tick_budget`] 个 tick（一个
//! `NonZeroU32`，默认值为 [`DEFAULT_TICK_BUDGET`]）。当请求大于预算时，
//! 调用仍然成功：它返回已运行的结果，并记录一张 [`Backpressure`] 回执，
//! 说明还欠多少 tick。世界恰好停在最后产出的 tick，
//! [`crate::tick::advance_once`] 对每个 tick 都是原子的，回执写明下一个
//! 产出的结果将携带的 tick —— 因此重试会从待处理的 tick 继续，任何 tick 都不会被
//! 跳过、半运行或运行两次。
//!
//! # 保存
//!
//! [`WorldSession::save`] 严格按照冻结的 [`SaveSink`]
//! 契约要求的顺序走完保存端口：
//!
//! 1. 编码 `postcard(WorldState)` —— 快照格式所定义的载荷；
//! 2. `sink.write_snapshot(world_id, tick, revision, payload)` —— 先写字节，索引不变；
//! 3. `sink.commit_pointer(&meta)` —— 索引在一次事务中移动，指向已
//!    存在的字节。
//!
//! 任何一步失败，会话都会进入 `Failed`，并在
//! [`SessionError::Save`] 中报告是哪一步失败。内存中的世界绝不会因一次失败的保存而被推进、
//! 回滚或丢弃：它仍可通过 [`WorldSession::world`] 读取，并能从一个
//! 新的会话再次保存。
//!
//! # 回放
//!
//! 会话保留一个 [`WorldState`] 供再次推进（基线（baseline）：构造时
//! 或最后一次加载时的状态），外加一条连续的 `(tick, revision,
//! state_hash)` 轨迹，记录自那时起推进过的每个 tick。[`WorldSession::replay_to`] 会重新推进一份
//! 基线的草稿副本，并逐条比较轨迹条目；第一处不匹配即是一个
//! [`SessionError::ReplayDiverged`]，携带该 tick 与两个哈希，绝不是警告。回放
//! 从不改动实时世界，因此一次分叉不会破坏会话。
//!
//! 加载也对照同一条轨迹来校验：加载某一代，若其载荷解码出的哈希
//! 与本会话已经推进过的某个 tick 不同，即为分叉；损坏或被伪造的存档经端口进入时，
//! 正是以此在它替换世界之前被拦截。
//!
//! # 边界
//!
//! 本模块不包含时钟、文件系统和数据库访问；它能执行的唯一 IO
//! 是通过交给它的 [`SaveSink`]，并且它只能到达上述这些状态。
//! 它遍历的每个集合都是 [`WorldState`] 中以 `BTreeMap` 为底的部分，或一个按 tick
//! 排序的 `Vec`，因此会话自身不引入任何不确定性。

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;

use world_domain::{
    CommandDecision, CommandDecisionRecord, CommandEnvelope, CommandId, EventEnvelope, EventId,
    EventSequence, KindId, Payload, ProposalEnvelope, ProposalId, Revision, Tick, WorldId,
};
use world_store::Codec;
use world_store::saves::{SaveError, SaveMeta, SaveSink};

use crate::change::ChangeSet;
use crate::command::CommandOutcome;
use crate::error::SimError;
use crate::projection::state_hash;
use crate::proposal::{self, AcceptedProposal, ProposalOutcome};
use crate::registry::SystemRegistry;
use crate::state::{DEFAULT_DAY_LENGTH_TICKS, WorldState};
use crate::tick::{TickOutcome, advance_once};

/// 一次 [`WorldSession::advance`] 调用在回报背压之前运行的 tick 数。
///
/// 预算的存在是为了让单次调用无法独占一个 UI 帧；它是每次调用的上限，
/// 而非每个会话的上限，重试会开始一份新的预算。
pub const DEFAULT_TICK_BUDGET: NonZeroU32 = NonZeroU32::new(10_000).unwrap();

/// [`WorldSession`] 的状态。
///
/// `Backpressured` 被刻意排除在外：它是 [`SessionState::Running`] 的次状态，
/// 由 [`WorldSession::backpressure`] 携带，而不是会话可以处于的、*替代*
/// 运行中（running）的某个状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SessionState {
    /// 会话已存在但尚未采用任何世界：未完成加载的 `WorldSession::loading`。
    /// 只接受 `finish_loading` 与 `close`。
    Loading,
    /// 拥有并已校验一个世界；`start` 会移动到 [`SessionState::Running`]。
    Ready,
    /// 接受 tick。可能携带一个 [`Backpressure`] 次状态。
    Running,
    /// 在 `resume` 之前拒绝 tick。暂停不运行任何 tick，恢复也不重放任何 tick。
    Paused,
    /// 一次保存正在进行。只有进入此状态的那次保存会离开它。
    Saving,
    /// 最近一次保存或加载失败。对前进路径是终态；用
    /// [`WorldSession::load_generation`] / [`WorldSession::load_previous`] 恢复，或关闭。
    Failed,
    /// 会话已结束。除 `close` 外的一切操作都被拒绝。
    Closed,
}

impl SessionState {
    /// 在此状态下 [`WorldSession::advance`] 是否被接受。
    ///
    /// 只有 [`SessionState::Running`] 接受 tick；处于背压的会话仍是 `Running`。
    #[must_use]
    pub const fn accepts_ticks(self) -> bool {
        matches!(self, Self::Running)
    }

    /// 在此状态下会话是否拥有一个世界。
    ///
    /// 仅在加载时为 `false`，此时 [`WorldSession::world`] 返回占位符。
    #[must_use]
    pub const fn has_world(self) -> bool {
        !matches!(self, Self::Loading)
    }
}

impl fmt::Display for SessionState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Loading => "Loading",
            Self::Ready => "Ready",
            Self::Running => "Running",
            Self::Paused => "Paused",
            Self::Saving => "Saving",
            Self::Failed => "Failed",
            Self::Closed => "Closed",
        };
        formatter.write_str(name)
    }
}

/// [`SessionState::Running`] 的背压次状态。
///
/// 由一次请求超出每次调用 tick 预算的 [`WorldSession::advance`] 调用产生。
/// 它是那次调用的回执，而非队列：下一次 `advance` 调用会替换它，
/// 延迟由调用方负责。因为回执写明了 [`Backpressure::next_tick`]，重试
/// 会恰好在待处理的 tick 上继续。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backpressure {
    /// 在被打断的那次调用中，调用方请求的 tick 数。
    pub requested: u32,
    /// 那次调用实际运行的 tick 数。
    pub applied: u32,
    /// 调用方仍需重新请求的 tick 数：`requested - applied`。
    pub deferred: u32,
    /// 下一个产出的 [`TickOutcome`] 将携带的 tick。重试从此处继续。
    pub next_tick: Tick,
    /// 打断此次调用的预算。
    pub budget: u32,
}

/// 一个 `blake3` 状态指纹，以会话比较和报告时使用的形式表示。
///
/// 这就是与 [`crate::projection::state_hash`] 相同的 32 字节，被包装起来，使分叉报告
/// 绝不会与其他字节数组混淆。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    /// 包装原始哈希字节。
    #[must_use]
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// 一个世界的指纹，按 [`crate::projection::state_hash`] 的定义。
    #[must_use]
    pub fn of(world: &WorldState) -> Self {
        Self(state_hash(world))
    }

    /// 原始字节。
    #[must_use]
    pub const fn get(self) -> [u8; 32] {
        self.0
    }

    /// 小写十六进制文本形式。
    #[must_use]
    pub fn to_hex(self) -> String {
        let mut text = String::with_capacity(64);
        for byte in self.0 {
            text.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
            text.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
        }
        text
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

/// 回放停止与已记录历史匹配的第一个 tick。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// 状态不匹配的那个 tick。
    pub tick: Tick,
    /// 会话最初推进过 `tick` 时记录的指纹。
    pub expected: Fingerprint,
    /// 重放运行在 `tick` 处产出的指纹。
    pub actual: Fingerprint,
}

/// 一次成功的 [`WorldSession::replay_to`] 比较了什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayReport {
    /// 回放起始的 tick：会话的基线（构造时或最后一次加载）。
    pub baseline_tick: Tick,
    /// 回放被要求到达的 tick。其余字段描述的是恰好运行到
    /// 此 tick 的那次运行。
    pub target_tick: Tick,
    /// 重新推进并比较了多少个 tick。
    pub ticks_compared: u32,
    /// 成功返回时总是 [`None`]：分叉是
    /// [`SessionError::ReplayDiverged`]，是错误而非警告。该字段让
    /// 这份报告成为一次回放尝试的完整描述，供需要存储报告的调用方使用。
    pub first_divergence: Option<Divergence>,
    /// 重放后世界在 `target_tick` 处的指纹。
    pub final_hash: Fingerprint,
    /// 重放后世界在 `target_tick` 处的修订号。
    pub final_revision: Revision,
}

/// 哪一个 [`SaveSink`] 步骤失败了。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SinkStep {
    /// 读取保存索引：`latest_save`、`previous_save` 或 `saves`。
    ReadIndex,
    /// 读取快照字节：`read_snapshot`。
    ReadSnapshot,
    /// 写入快照字节：`write_snapshot`。索引未被触碰。
    WriteSnapshot,
    /// 移动保存指针：`commit_pointer`。字节可能作为孤儿存在。
    CommitPointer,
    /// 追加到叙事归档：`archive`。世界未被改动，索引
    /// 也未被触碰，因此只要归档路径可写，重试仍可能成功。
    Archive,
    /// 加载时读取叙事归档：`read_archive`。世界声称存在一个
    /// 无法读取或校验的已归档前缀。
    ReadArchive,
}

impl fmt::Display for SinkStep {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::ReadIndex => "reading the save index",
            Self::ReadSnapshot => "reading the snapshot payload",
            Self::WriteSnapshot => "writing the snapshot payload",
            Self::CommitPointer => "committing the save pointer",
            Self::Archive => "appending to the narrative archive",
            Self::ReadArchive => "reading the narrative archive",
        };
        formatter.write_str(text)
    }
}

/// [`WorldSession`] 调用可能拒绝或失败的一切情形。
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// 该操作在 `from` 中不合法。状态与世界都未改变。
    ///
    /// 对于并非状态机转换的操作（`save`、`replay_to`、
    /// `load_generation`、`finish_loading`），`to` 指明该操作所需的状态；对于
    /// 真正的转换，它指明调用方所请求的状态。
    #[error("illegal session transition: {from} -> {to}")]
    IllegalTransition {
        /// 会话当时所处的状态。
        from: SessionState,
        /// 调用方请求的状态，或该操作所需的状态。
        to: SessionState,
    },

    /// 某个 [`SaveSink`] 步骤失败；`step` 说明是哪一步，`source` 说明原因。关于仍然成立的
    /// 顺序保证，见 [`SinkStep`]。
    #[error("{step} failed: {source}")]
    Save {
        /// 失败的端口操作。
        step: SinkStep,
        /// 端口返回的错误。
        #[source]
        source: SaveError,
    },

    /// 世界无法被编码为 `postcard`。这是状态类型中的缺陷（bug），而非
    /// 可恢复的 IO 状况；会话被留在 `Failed`。
    #[error("the world could not be encoded as a snapshot payload: {detail}")]
    Encode {
        /// 编解码器对失败的描述。
        detail: String,
    },

    /// 快照字节无法被解码为 [`WorldState`]，或它们属于与
    /// 会话打开时所针对的世界不同的世界。
    #[error("the snapshot payload could not be decoded: {detail}")]
    Decode {
        /// 原因，按编解码器或会话所描述。
        detail: String,
    },

    /// 一次回放（或一次带校验的加载）复现出与会话所记录不同的状态。
    #[error(
        "replay diverged at tick {}: expected {}, replayed {}",
        divergence.tick,
        divergence.expected,
        divergence.actual
    )]
    ReplayDiverged {
        /// 第一个不匹配的 tick 与两个指纹。
        divergence: Divergence,
    },

    /// 请求的回放目标超出本会话可校验的窗口：从其
    /// 基线 tick 到其当前 tick。
    #[error("replay target {target} is outside the verifiable window {earliest}..={latest}")]
    ReplayOutOfRange {
        /// 调用方要求回放到的 tick。
        target: Tick,
        /// 最早可校验的 tick：会话的基线。
        earliest: Tick,
        /// 最晚可校验的 tick：实时世界。
        latest: Tick,
    },

    /// [`crate::tick::advance_once`] 拒绝了该 tick。那个 tick 未落地任何东西，因此世界在
    /// 失败的那个 tick 处保持完好，会话留在 `Running` 以便重试。
    #[error("the tick failed: {source}")]
    Tick {
        /// 内核的错误。
        #[source]
        source: SimError,
    },
}

/// 会话历史中一个已记录的 tick，用于回放。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TraceEntry {
    tick: Tick,
    revision: Revision,
    hash: Fingerprint,
}

/// 会话已裁决但尚未落地的一个 proposal。
///
/// 裁决在 proposal 到达时即作出，因此提交者会立即得知其结果，
/// 但它的写入只在下一个 tick 边界落地。持有变更集而非重新决策，能让
/// 两半保持一致：在裁决与落地之间，世界只能通过一次加载而改变，
/// 而加载会清空队列。
#[derive(Clone, Debug)]
struct QueuedProposal {
    /// proposal 生成时所针对的 tick；第一排序键。
    base_tick: Tick,
    /// proposal 的幂等键；第二排序键。
    proposal_id: ProposalId,
    /// 待落地的写入，已对照裁决所看到的世界校验过。
    changes: ChangeSet,
}

/// 一个已裁决、等待在下一个 tick 输入阶段落地的玩家命令。
#[derive(Clone, Debug)]
struct QueuedCommand {
    /// 命令生成时所针对的 tick。
    base_tick: Tick,
    /// 命令的幂等键。
    command_id: CommandId,
    /// 待落地的写入，已对照裁决所看到的世界校验过。
    changes: ChangeSet,
}

/// 一个拥有式世界，外加围绕它的状态机、注册表、保存端口和回放轨迹。
///
/// 关于各状态以及每个操作的保证，见[模块文档](self)。
pub struct WorldSession<S: SaveSink> {
    state: SessionState,
    world: WorldState,
    registry: SystemRegistry,
    sink: S,
    world_id: WorldId,
    /// 会话起始时或最后一次加载时的状态：回放会重新推进它。
    baseline: WorldState,
    /// 自 `baseline` 以来推进过的每个 tick 的 `(tick, revision, hash)`，连续且
    /// 递增。构造或加载之后立即为空。
    trace: Vec<TraceEntry>,
    /// 已提交但尚未落地的裁决，按提交顺序。
    ///
    /// 落地时按 `(base_tick, proposal_id)` 排序，因此提交顺序并非
    /// 世界所看到的顺序。
    queued: Vec<QueuedProposal>,
    /// 意图尚未落地的已接受 proposal。
    pending: Vec<AcceptedProposal>,
    /// 本会话裁决过的每个 proposal id 的最终结果，用于幂等。
    decided: BTreeMap<ProposalId, ProposalOutcome>,
    /// 每个 tick 落地的变更集，按落地顺序，以便回放能注入它们。
    landed: Vec<(Tick, Vec<ChangeSet>)>,
    /// 已裁决但尚未落地的玩家命令。
    queued_commands: Vec<QueuedCommand>,
    /// 本会话裁决过的每条命令的最终结果，用于幂等。
    decided_commands: BTreeMap<CommandId, crate::command::CommandOutcome>,
    /// 每个 tick 落地的命令变更集，按落地顺序；回放时用命令通道重新注入。
    landed_commands: Vec<(Tick, Vec<ChangeSet>)>,
    /// 本会话裁决过的每一条命令信封，按提交顺序（含被拒绝的）。
    ///
    /// 与 `landed_commands` 的区别是**输入 vs 输出**：这里存的是命令本身，
    /// 跨进程加载时可以重新裁决，而 `ChangeSet` 不实现 `Serialize`、也从不落盘。
    command_history: Vec<CommandEnvelope>,
    /// 跨进程读回的裁决台账，按 `command_id` 索引；打开世界时注入。
    ///
    /// 它的用途只有一个：同一个 id 再次提交时返回第一次的裁决，而不是
    /// `DUPLICATE_COMMAND`。
    persisted_decisions: BTreeMap<CommandId, CommandDecisionRecord>,
    /// 本进程新裁决、还没写进台账的记录，按提交顺序（含被拒绝的）。
    ///
    /// 调用方在推进与保存之前把它追加到 `inputs/commands.decisions`；写失败时
    /// 世界不推进，所以这些记录不会领先快照太远。
    fresh_decisions: Vec<CommandDecisionRecord>,
    /// 是否由 [`WorldSession::attach_command_history`] 注入过命令历史。
    ///
    /// 注入后 `landed_commands` 在加载时是空的，回放改从 `command_history`
    /// 重新裁决；同会话（未注入）仍走 `landed_commands`，行为不变。
    history_injected: bool,
    commands_applied: u64,
    commands_rejected: u64,
    proposals_applied: u64,
    proposals_rejected: u64,
    proposals_expired: u64,
    /// 本会话加载自或最后一次写入的保存。
    loaded: Option<SaveMeta>,
    /// 下一次 `save` 将使用的代；一个高水位标记，绝不复用。
    next_generation: u64,
    /// 最近一次 `advance` 调用的背压回执，若它被打断。
    pressure: Option<Backpressure>,
    /// 每次调用的 tick 预算。
    budget: NonZeroU32,
}

impl<S: SaveSink> fmt::Debug for WorldSession<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorldSession")
            .field("state", &self.state)
            .field("world_id", &self.world_id)
            .field("tick", &self.world.meta.tick)
            .field("revision", &self.world.meta.revision)
            .field("trace", &self.trace.len())
            .field("queued_proposals", &self.queued.len())
            .field("queued_commands", &self.queued_commands.len())
            .field("applied", &self.proposals_applied)
            .field("rejected", &self.proposals_rejected)
            .field("expired", &self.proposals_expired)
            .field("generation", &self.next_generation)
            .field("backpressure", &self.pressure)
            .finish_non_exhaustive()
    }
}

impl<S: SaveSink> WorldSession<S> {
    // ---------------------------------------------------------------- 构造

    /// 一个基于已构建世界的会话，处于 [`SessionState::Ready`]。
    ///
    /// `state` 成为会话的基线：[`WorldSession::replay_to`] 从它重新推进，
    /// 且第一次 `save` 使用代 `1`。
    ///
    /// 此构造函数不读取接收端（sink），因此它假定会话是该世界的第一个写入者。要续接一个
    /// 已有保存的世界，请使用 [`WorldSession::open`] 或
    /// [`WorldSession::load_generation`]，它们从索引读取代的高水位标记；
    /// 从 `new` 会话对既有索引保存会被接收端（sink）以代冲突为由拒绝（并使会话失败），
    /// 而不是静默覆盖一次保存。
    pub fn new(state: WorldState, registry: SystemRegistry, sink: S) -> Self {
        let world_id = state.meta.world_id;
        Self {
            state: SessionState::Ready,
            baseline: state.clone(),
            world: state,
            registry,
            sink,
            world_id,
            trace: Vec::new(),
            queued: Vec::new(),
            pending: Vec::new(),
            decided: BTreeMap::new(),
            landed: Vec::new(),
            queued_commands: Vec::new(),
            decided_commands: BTreeMap::new(),
            landed_commands: Vec::new(),
            command_history: Vec::new(),
            persisted_decisions: BTreeMap::new(),
            fresh_decisions: Vec::new(),
            history_injected: false,
            commands_applied: 0,
            commands_rejected: 0,
            proposals_applied: 0,
            proposals_rejected: 0,
            proposals_expired: 0,
            loaded: None,
            next_generation: 1,
            pressure: None,
            budget: DEFAULT_TICK_BUDGET,
        }
    }

    /// 一个处于 [`SessionState::Loading`]、尚无世界的会话。
    ///
    /// 当 [`WorldSession::finish_loading`] 成功时世界才可用。加载期间，
    /// [`WorldSession::world`] 返回占位符，[`SessionState::has_world`] 为
    /// `false`；常见的一次调用形式请使用 [`WorldSession::open`]。
    pub fn loading(world_id: WorldId, registry: SystemRegistry, sink: S) -> Self {
        let mut world = WorldState::default();
        world.meta.world_id = world_id;
        Self {
            state: SessionState::Loading,
            baseline: world.clone(),
            world,
            registry,
            sink,
            world_id,
            trace: Vec::new(),
            queued: Vec::new(),
            pending: Vec::new(),
            decided: BTreeMap::new(),
            landed: Vec::new(),
            queued_commands: Vec::new(),
            decided_commands: BTreeMap::new(),
            landed_commands: Vec::new(),
            command_history: Vec::new(),
            persisted_decisions: BTreeMap::new(),
            fresh_decisions: Vec::new(),
            history_injected: false,
            commands_applied: 0,
            commands_rejected: 0,
            proposals_applied: 0,
            proposals_rejected: 0,
            proposals_expired: 0,
            loaded: None,
            next_generation: 1,
            pressure: None,
            budget: DEFAULT_TICK_BUDGET,
        }
    }

    /// 加载世界的最新保存并返回一个 [`SessionState::Ready`] 会话。
    ///
    /// 这相当于 [`WorldSession::loading`] 之后再 [`WorldSession::finish_loading`]；任何
    /// 失败都会返回错误，且不存在任何会话。
    ///
    /// # 错误
    ///
    /// 当索引或载荷无法读取时返回 [`SessionError::Save`]（此世界没有保存为
    /// `SaveError::NotFound`），当字节不是此世界的 [`WorldState`] 时返回
    /// [`SessionError::Decode`]。
    pub fn open(
        world_id: WorldId,
        registry: SystemRegistry,
        sink: S,
    ) -> Result<Self, SessionError> {
        let mut session = Self::loading(world_id, registry, sink);
        session.finish_loading()?;
        Ok(session)
    }

    /// 完成一次加载：`Loading -> Ready`，采用世界的最新保存。
    ///
    /// # 错误
    ///
    /// 当会话不在加载状态时返回 [`SessionError::IllegalTransition`]。任何加载失败都会
    /// 让会话留在 [`SessionState::Failed`] 且未采用任何世界，因为从未获得
    /// 世界的会话无法继续。
    pub fn finish_loading(&mut self) -> Result<SaveMeta, SessionError> {
        if self.state != SessionState::Loading {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Ready,
            });
        }
        let latest = match self.sink.latest_save(self.world_id) {
            Ok(Some(meta)) => meta,
            Ok(None) => {
                self.fail();
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source: SaveError::NotFound {
                        world: self.world_id,
                    },
                });
            }
            Err(source) => {
                self.fail();
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source,
                });
            }
        };
        match self.adopt_loaded(latest) {
            Ok(meta) => Ok(meta),
            Err(error) => {
                self.fail();
                Err(error)
            }
        }
    }

    // ---------------------------------------------------------------- 检视

    /// 状态机当前的状态。
    #[must_use]
    pub fn state(&self) -> SessionState {
        self.state
    }

    /// 本会话拥有的世界。
    ///
    /// 在 [`SessionState::Loading`] 期间，这是一个占位符，其 `meta.world_id` 为
    /// 会话的世界、tick 为零；[`SessionState::has_world`] 说明
    /// 属于哪种情形。
    #[must_use]
    pub fn world(&self) -> &WorldState {
        &self.world
    }

    /// 本会话所针对的世界。
    #[must_use]
    pub fn world_id(&self) -> WorldId {
        self.world_id
    }

    /// 世界当前所处的 tick。
    #[must_use]
    pub fn tick(&self) -> Tick {
        self.world.meta.tick
    }

    /// 最近一次 `advance` 调用的背压回执，若它被打断。
    ///
    /// 恰在会话为 [`SessionState::Running`] 且有欠调用方的延迟 tick 时非 [`None`]；
    /// `pause` 和 `close` 会清除它。
    #[must_use]
    pub fn backpressure(&self) -> Option<Backpressure> {
        self.pressure
    }

    /// 上一次 `advance` 调用是否被 tick 预算打断。
    #[must_use]
    pub fn is_backpressured(&self) -> bool {
        self.pressure.is_some()
    }

    /// 一次 `advance` 调用可使用的 tick 预算。
    #[must_use]
    pub fn tick_budget(&self) -> NonZeroU32 {
        self.budget
    }

    /// 替换 tick 预算。下一次 `advance` 调用会使用它。
    pub fn set_tick_budget(&mut self, budget: NonZeroU32) {
        self.budget = budget;
    }

    /// 本会话加载自或最后一次写入的保存（若有）。
    #[must_use]
    pub fn last_save(&self) -> Option<&SaveMeta> {
        self.loaded.as_ref()
    }

    /// 保存端口，供持有存储句柄并需要检视它的宿主使用。
    #[must_use]
    pub fn sink(&self) -> &S {
        &self.sink
    }

    // ---------------------------------------------------------------- 提议（proposal）

    /// 提交一个外部 proposal：立即裁决，在下一个 tick 边界落地。
    ///
    /// 这是系统模型侧能够改变世界的唯一入口。proposal 会对照当前的世界
    /// 进行校验（[`crate::proposal`] 记录了固定的裁决顺序），被接受的会作为
    /// *待处理（pending）* 持有，直到下一次
    /// [`WorldSession::advance`]，届时其意图在
    /// [`world_domain::Stage::ValidateInputs`] 中落地 —— 在该 tick 的系统运行之前，因为
    /// 意图是 tick 的输入，而不是它的结果。
    ///
    /// 裁决按 proposal id 是最终且幂等的：再次提交同一个 id 会返回
    /// 第一个结果，不会重复计数，也不会记录第二条事实。这正是让
    /// 重试提交安全的原因。
    ///
    /// 计数器（[`WorldSession::proposals_applied`]、
    /// [`WorldSession::proposals_rejected`]、[`WorldSession::proposals_expired`]）每个
    /// proposal id 在裁决时移动一次；过期的 proposal 计为已过期（expired）而不计为
    /// 已拒绝（rejected）。
    ///
    /// # 错误
    ///
    /// 除非会话为 `Ready`、`Running` 或 `Paused`，否则返回 [`SessionError::IllegalTransition`]；
    /// 当裁决甚至无法表达（无效的事件种类）时返回 [`SessionError::Tick`]。
    /// *被拒绝* 的 proposal 不是错误：它是 [`ProposalOutcome::Rejected`]。
    pub fn submit_proposal(
        &mut self,
        envelope: ProposalEnvelope,
    ) -> Result<ProposalOutcome, SessionError> {
        if !matches!(
            self.state,
            SessionState::Ready | SessionState::Running | SessionState::Paused
        ) {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Ready,
            });
        }
        if let Some(outcome) = self.decided.get(envelope.proposal_id()) {
            return Ok(outcome.clone());
        }

        let decision =
            proposal::evaluate(&self.world, &envelope).map_err(|source| SessionError::Tick {
                source: SimError::Apply(source),
            })?;

        match &decision.outcome {
            ProposalOutcome::Accepted(accepted) => {
                self.proposals_applied = self.proposals_applied.saturating_add(1);
                self.pending.push(accepted.clone());
                self.queued.push(QueuedProposal {
                    base_tick: envelope.base_tick(),
                    proposal_id: envelope.proposal_id().clone(),
                    changes: decision.changes,
                });
            }
            ProposalOutcome::Rejected { .. } => {
                if decision.expired {
                    self.proposals_expired = self.proposals_expired.saturating_add(1);
                } else {
                    self.proposals_rejected = self.proposals_rejected.saturating_add(1);
                }
                // 拒绝同样是一条事实：它在下一个 tick 边界落地，这让一次
                // 带主体的拒绝留在 tick 循环内部，而非其外部。
                if !decision.changes.is_empty() {
                    self.queued.push(QueuedProposal {
                        base_tick: envelope.base_tick(),
                        proposal_id: envelope.proposal_id().clone(),
                        changes: decision.changes,
                    });
                }
            }
        }

        self.decided
            .insert(envelope.proposal_id().clone(), decision.outcome.clone());
        Ok(decision.outcome)
    }

    /// 意图尚未落地的已接受 proposal。
    ///
    /// 在常见情形（每次提交都已被推进过）下为空。*已经* 落地的
    /// proposal 不保留在此：它们的意图存在于
    /// [`crate::state::Society::intents`]，被接受的事实存在于
    /// [`crate::state::Narrative::events`]，那是世界自身的记录，能在
    /// 保存/加载后存续，与这个会话本地队列不同。
    #[must_use]
    pub fn pending_proposals(&self) -> &[AcceptedProposal] {
        &self.pending
    }

    // ---------------------------------------------------------------- 命令（command）

    /// 提交一条玩家命令：立即裁决，在下一个 tick 边界落地。
    ///
    /// 与 [`WorldSession::submit_proposal`] 同一形态：裁决是最终且幂等的，
    /// 再次提交同一个 `command_id` 返回第一个结果，不重复计数也不写第二条事实。
    /// 区别在于命令的作者是 [`crate::command::SYSTEM_PLAYER_COMMAND`]，
    /// 事件 actor 是 `EventActor::User`，因果链接是 `CausedBy::Command`。
    ///
    /// 注入过持久化历史的会话（跨进程打开）没有第一次的结果可返回：同一个
    /// `command_id` 已在日志里出现过时直接返回 [`crate::command::DUPLICATE_COMMAND`]
    /// 拒绝，不重新裁决、不排队、不写事实。要重新执行同一条操作必须换一个新 id。
    ///
    /// 命令的写入在 proposal 之后、同一 tick 的系统运行之前落地。
    ///
    /// # 错误
    ///
    /// 除非会话为 `Ready`、`Running` 或 `Paused`，否则返回
    /// [`SessionError::IllegalTransition`]；审计事件无法构造时返回
    /// [`SessionError::Tick`]。*被拒绝* 的命令不是错误：它是
    /// [`CommandOutcome::Rejected`]。
    pub fn submit_command(
        &mut self,
        envelope: CommandEnvelope,
    ) -> Result<CommandOutcome, SessionError> {
        if !matches!(
            self.state,
            SessionState::Ready | SessionState::Running | SessionState::Paused
        ) {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Ready,
            });
        }
        if let Some(outcome) = self.decided_commands.get(envelope.command_id()) {
            return Ok(outcome.clone());
        }
        // R63：裁决台账里有第一次的结果就原样返回。它优先于下面的
        // `DUPLICATE_COMMAND` 兜底——后者只用于“有命令日志、没有裁决台账”的旧世界。
        if let Some(record) = self.persisted_decisions.get(envelope.command_id())
            && let Some(outcome) = persisted_outcome(record)
        {
            return Ok(outcome);
        }
        // 跨进程打开时 `command_history` 来自磁盘日志，`decided_commands` 是空的；
        // 同一个 id 已经在这个世界里裁决过，再走 `evaluate` 会把同一条输入
        // 第二次排进队列。这里只拒绝、不写事件，世界状态保持不变。
        if self.history_injected
            && self
                .command_history
                .iter()
                .any(|known| known.command_id() == envelope.command_id())
        {
            return Ok(CommandOutcome::Rejected {
                command_id: envelope.command_id().clone(),
                code: crate::command::DUPLICATE_COMMAND,
                detail: format!(
                    "command id {} was already decided before this process opened the world; it was not applied again",
                    envelope.command_id().as_str()
                ),
            });
        }

        // 命令本身是输入事实：先记入历史，跨进程重放靠它重新裁决
        // （`ChangeSet` 不实现 `Serialize`，也从不落盘）。被拒绝的命令也记，
        // 因为它们会写 `command.rejected` 事件，同样进状态。
        self.command_history.push(envelope.clone());

        let decision = crate::command::evaluate(&self.world, &envelope).map_err(|source| {
            SessionError::Tick {
                source: SimError::Apply(source),
            }
        })?;

        let outcome = decision.outcome;
        let changes = decision.changes;
        match &outcome {
            CommandOutcome::Accepted { .. } => {
                self.commands_applied = self.commands_applied.saturating_add(1);
            }
            CommandOutcome::Rejected { .. } => {
                self.commands_rejected = self.commands_rejected.saturating_add(1);
            }
        }
        if !changes.is_empty() {
            self.queued_commands.push(QueuedCommand {
                base_tick: envelope.issued_at_tick(),
                command_id: envelope.command_id().clone(),
                changes,
            });
        }
        self.fresh_decisions.push(CommandDecisionRecord::new(
            envelope.clone(),
            match &outcome {
                CommandOutcome::Accepted {
                    kind,
                    decided_at_tick,
                    ..
                } => CommandDecision::Accepted {
                    kind: kind.clone(),
                    decided_at_tick: *decided_at_tick,
                },
                CommandOutcome::Rejected { code, detail, .. } => CommandDecision::Rejected {
                    code: (*code).to_owned(),
                    detail: detail.clone(),
                },
            },
        ));
        self.decided_commands
            .insert(envelope.command_id().clone(), outcome.clone());
        Ok(outcome)
    }

    /// 本会话接受了多少条命令。
    #[must_use]
    pub const fn commands_applied(&self) -> u64 {
        self.commands_applied
    }

    /// 本会话裁决过的每一条命令信封，按提交顺序（含被拒绝的）。
    ///
    /// 这就是「命令世界的输入日志」：把它持久化，另一个进程加载同一份快照后
    /// 用 [`WorldSession::attach_command_history`] 注入，再 [`WorldSession::replay_to`]
    /// 就能重放出同一条历史。
    #[must_use]
    pub fn command_history(&self) -> &[CommandEnvelope] {
        &self.command_history
    }

    /// 撤回本会话刚裁决、尚未落地的命令；只用于提交后审计写失败的回滚（R68）。
    ///
    /// 只有 `fresh_decisions` 里存在该 id 时才动作：跨进程注入的原裁决、已经在
    /// 之前落地过的命令不会被误删。撤回会同时移除队列、待写台账记录、幂等结果与
    /// 输入历史，并按原结果回退接受/拒绝计数；不写世界状态，也不改
    /// `landed_commands`，所以必须在 `advance` 之前调用。
    ///
    /// 返回 `true` 表示确实撤回了一条本会话新裁决的命令；`false` 表示该 id 不是
    /// 本会话的新裁决，未做任何修改。
    pub fn withdraw_command(&mut self, command_id: &CommandId) -> bool {
        if !self
            .fresh_decisions
            .iter()
            .any(|record| record.command_id() == command_id)
        {
            return false;
        }
        if let Some(outcome) = self.decided_commands.remove(command_id) {
            match outcome {
                crate::command::CommandOutcome::Accepted { .. } => {
                    self.commands_applied = self.commands_applied.saturating_sub(1);
                }
                crate::command::CommandOutcome::Rejected { .. } => {
                    self.commands_rejected = self.commands_rejected.saturating_sub(1);
                }
            }
        }
        self.queued_commands
            .retain(|queued| &queued.command_id != command_id);
        self.fresh_decisions
            .retain(|record| record.command_id() != command_id);
        self.command_history
            .retain(|envelope| envelope.command_id() != command_id);
        true
    }

    /// 注入跨进程读回的裁决台账。
    ///
    /// 只接受属于这个世界的记录；同一个 `command_id` 以第一条为准。注入后
    /// [`WorldSession::submit_command`] 对已存在的 id 返回第一次的裁决，不再
    /// 返回 `DUPLICATE_COMMAND`。
    pub fn attach_command_decisions(&mut self, decisions: Vec<CommandDecisionRecord>) {
        for record in decisions {
            if record.command.world_id() != self.world_id {
                continue;
            }
            self.persisted_decisions
                .entry(record.command_id().clone())
                .or_insert(record);
        }
    }

    /// 本进程新裁决、尚未写进台账的记录，按提交顺序。
    ///
    /// 调用方在推进与保存之前把它追加到 `inputs/commands.decisions`；重复追加
    /// 是幂等的（台账按 `command_id` 去重）。
    #[must_use]
    pub fn fresh_command_decisions(&self) -> &[CommandDecisionRecord] {
        &self.fresh_decisions
    }

    /// 注入外部命令历史，供跨进程 [`WorldSession::replay_to`] 重新裁决。
    ///
    /// 加载自保存的会话在构造时 `landed_commands` 为空（`ChangeSet` 不落盘），
    /// 因此含命令的世界在新进程里重放必分叉。注入后回放改从命令信封重新裁决，
    /// 与当时 `advance` 的落地顺序一致：命令排在 proposal 之后、按
    /// `(issued_at_tick, command_id)` 排序。
    ///
    /// 重复的 `command_id` 只保留第一条；世界 id 不匹配的命令会被忽略
    /// （它们不可能是这个世界的历史）。
    pub fn attach_command_history(&mut self, history: Vec<CommandEnvelope>) {
        let mut seen = std::collections::BTreeSet::new();
        self.command_history = history
            .into_iter()
            .filter(|envelope| envelope.world_id() == self.world_id)
            .filter(|envelope| seen.insert(envelope.command_id().as_str().to_owned()))
            .collect();
        self.history_injected = true;
    }

    /// 本会话拒绝了多少条命令。
    #[must_use]
    pub const fn commands_rejected(&self) -> u64 {
        self.commands_rejected
    }

    /// 本会话接受了多少个 proposal。
    #[must_use]
    pub const fn proposals_applied(&self) -> u64 {
        self.proposals_applied
    }

    /// 本会话因过期以外的原因拒绝了多少个 proposal。
    #[must_use]
    pub const fn proposals_rejected(&self) -> u64 {
        self.proposals_rejected
    }

    /// 本会话因在 `expires_at_tick` 之后到达而拒绝了多少个 proposal。
    #[must_use]
    pub const fn proposals_expired(&self) -> u64 {
        self.proposals_expired
    }

    // ---------------------------------------------------------------- 生命周期

    /// `Ready -> Running`：开始接受 tick。
    ///
    /// # 错误
    ///
    /// 除非会话为 [`SessionState::Ready`]，否则返回 [`SessionError::IllegalTransition`]；
    /// 拒绝时状态不改变。
    pub fn start(&mut self) -> Result<(), SessionError> {
        if self.state != SessionState::Ready {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Ready,
            });
        }
        self.state = SessionState::Running;
        Ok(())
    }

    /// `Running -> Paused`：在 [`WorldSession::resume`] 之前拒绝 tick。
    ///
    /// 暂停不消耗任何 tick，也不重放任何 tick：世界保留它原有的 tick，包括
    /// 背压回执仍欠调用方的那些 tick，而它们会被丢弃。
    ///
    /// # 错误
    ///
    /// 除非会话为 [`SessionState::Running`]，否则返回 [`SessionError::IllegalTransition`]。
    pub fn pause(&mut self) -> Result<(), SessionError> {
        if self.state != SessionState::Running {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Paused,
            });
        }
        self.state = SessionState::Paused;
        self.pressure = None;
        Ok(())
    }

    /// `Paused || Ready -> Running`：再次接受 tick。
    ///
    /// 恢复不会重放暂停期间未运行的任何 tick。
    ///
    /// # 错误
    ///
    /// 当会话既非 [`SessionState::Paused`] 也非 [`SessionState::Ready`] 时，
    /// 返回 [`SessionError::IllegalTransition`]。
    pub fn resume(&mut self) -> Result<(), SessionError> {
        match self.state {
            SessionState::Ready | SessionState::Paused => {
                self.state = SessionState::Running;
                Ok(())
            }
            other => Err(SessionError::IllegalTransition {
                from: other,
                to: SessionState::Running,
            }),
        }
    }

    /// 任意状态 -> [`SessionState::Closed`]。幂等。
    ///
    /// `close` 从不刷新（flush）：它不写任何东西，也不删任何东西，因此最后一次持久保存就是
    /// 调用方最后提交的那次。`docs/05-domain-runtime-contracts.md` §7 要求
    /// 会话说明属于哪种情形；想要最终快照的宿主应先调用
    /// [`WorldSession::save`]。
    ///
    /// # 错误
    ///
    /// 目前这不会失败；`Result` 是为未来某个可能刷新（flush）或等待进行中保存的
    /// 关闭（close）握手预留的接缝。
    pub fn close(&mut self) -> Result<(), SessionError> {
        self.state = SessionState::Closed;
        self.pressure = None;
        Ok(())
    }

    // ---------------------------------------------------------------- 推进

    /// 将世界推进至多 `ticks` 个 tick。
    ///
    /// 运行 `min(ticks, budget)` 个 tick。当请求大于预算时，调用仍
    /// 返回 `Ok` 及它运行的结果，并记录一张 [`Backpressure`] 回执；重试
    /// 从 [`Backpressure::next_tick`] 继续，因此不会跳过任何 tick。回执每次调用都会被
    /// 替换，`pause` 会清除它。
    ///
    /// 待处理的 proposal 先落地：自上一个 tick 以来 [`WorldSession::submit_proposal`] 作出的每个裁决
    /// 都在 [`world_domain::Stage::ValidateInputs`] 中应用，按
    /// `(base_tick, proposal_id)` 排序，在第一个 tick 的系统运行 *之前*。意图是 tick 的
    /// 输入，因此本次调用中读取它的系统会看到本次调用落地的意图。不运行
    /// 任何 tick 的调用不落地任何东西，第一个 tick 就失败的调用也不落地任何东西：
    /// 裁决会保持待处理，供下一次尝试。
    ///
    /// # 错误
    ///
    /// 除非会话为 [`SessionState::Running`]（处于背压的会话也是运行中，因此
    /// 重试总会被接受），否则返回 [`SessionError::IllegalTransition`]；当内核拒绝
    /// 某个 tick 时返回 [`SessionError::Tick`]。被拒绝的 tick 未落地任何东西；
    /// 会话留在 `Running`，本次调用已产出的结果被保留，世界
    /// 停在失败的那个 tick。
    pub fn advance(&mut self, ticks: u32) -> Result<Vec<TickOutcome>, SessionError> {
        if self.state != SessionState::Running {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Running,
            });
        }
        let budget = self.budget.get();
        let planned = ticks.min(budget);
        if planned == 0 {
            self.pressure = if planned < ticks {
                Some(Backpressure {
                    requested: ticks,
                    applied: 0,
                    deferred: ticks,
                    next_tick: self.world.meta.tick,
                    budget,
                })
            } else {
                None
            };
            return Ok(Vec::new());
        }

        // 在一份副本上工作，这样一次失败的 tick 会让世界、轨迹和 proposal
        // 队列保持原样。
        let mut working = self.world.clone();
        let mut landed_changes: Vec<ChangeSet> = Vec::new();
        let mut landed_command_changes: Vec<ChangeSet> = Vec::new();
        if !self.queued.is_empty() {
            let mut order: Vec<usize> = (0..self.queued.len()).collect();
            order.sort_by(|&left, &right| {
                let left = &self.queued[left];
                let right = &self.queued[right];
                left.base_tick
                    .cmp(&right.base_tick)
                    .then_with(|| left.proposal_id.as_str().cmp(right.proposal_id.as_str()))
            });
            for index in order {
                let changes = self.queued[index].changes.clone();
                if let Err(source) = proposal::land_decision(&mut working, changes.clone()) {
                    self.pressure = None;
                    return Err(SessionError::Tick {
                        source: SimError::Apply(source),
                    });
                }
                landed_changes.push(changes);
            }
        }
        // 命令排在 proposal 之后落地：两者都是 tick 的输入，固定顺序让
        // advance 与 replay_to 看到同一份历史。玩家命令优先于同一 tick
        // 的模型 intent，因为它是操作者明确下达的指令。
        //
        // 注入过命令历史的会话（跨进程重放）改从历史重新裁决：它和
        // `queued_commands` 是同一份输入的两种形式（信封 vs 变更集），
        // 只取一边，否则同一条命令会被应用两次。
        if self.history_injected {
            let current = working.meta.tick;
            let mut batch: Vec<CommandEnvelope> = self
                .command_history
                .iter()
                .filter(|envelope| envelope.issued_at_tick() == current)
                .cloned()
                .collect();
            batch
                .sort_by(|left, right| left.command_id().as_str().cmp(right.command_id().as_str()));
            for envelope in batch {
                let decision = match crate::command::evaluate(&working, &envelope) {
                    Ok(decision) => decision,
                    Err(source) => {
                        self.pressure = None;
                        return Err(SessionError::Tick {
                            source: SimError::Apply(source),
                        });
                    }
                };
                let changes = decision.changes;
                if let Err(source) = crate::command::land_command(&mut working, changes.clone()) {
                    self.pressure = None;
                    return Err(SessionError::Tick {
                        source: SimError::Apply(source),
                    });
                }
                landed_command_changes.push(changes);
            }
        } else if !self.queued_commands.is_empty() {
            let mut order: Vec<usize> = (0..self.queued_commands.len()).collect();
            order.sort_by(|&left, &right| {
                let left = &self.queued_commands[left];
                let right = &self.queued_commands[right];
                left.base_tick
                    .cmp(&right.base_tick)
                    .then_with(|| left.command_id.as_str().cmp(right.command_id.as_str()))
            });
            for index in order {
                let changes = self.queued_commands[index].changes.clone();
                if let Err(source) = crate::command::land_command(&mut working, changes.clone()) {
                    self.pressure = None;
                    return Err(SessionError::Tick {
                        source: SimError::Apply(source),
                    });
                }
                landed_command_changes.push(changes);
            }
        }
        // 落地属于本次调用即将运行的那个 tick，而轨迹以每个条目所 *产生* 的
        // tick 为键（`TickOutcome::tick` 即 `next_tick`）。因此用轨迹将使用的
        // 同一个键来记录落地，否则回放无法把它们对齐。
        let landing_tick = working.meta.tick.checked_next().unwrap_or(Tick::MAX);

        let mut outcomes = Vec::with_capacity(planned as usize);
        let mut completed = 0usize;
        // 保留节奏必须按世界时间而不是按调用边界：一次 `advance(8_640)` 与
        // 十二次 `advance(720)` 必须看到同样的日志，否则同一份输入会因为
        // 调用者的分块方式得到不同的人口与生态。这里在每个本地日边界裁掉
        // 超预算的 derived 事件；durable 事件由 `archive_before_save` 在保存时
        // 搬去档案，不在这里丢弃。
        let period = retention_period(&working);
        for _ in 0..planned {
            match advance_once(&mut working, &self.registry) {
                Ok(outcome) => {
                    outcomes.push(outcome);
                    completed += 1;
                    if working.meta.tick.get().is_multiple_of(period) {
                        crate::retention::prune(&mut working, crate::retention::DERIVED_KEEP);
                    }
                    // 指纹是裁剪后的规范状态：`replay_to` 在同一日边界做同一次
                    // 裁剪，才能逐 tick 对齐。
                    self.trace.push(TraceEntry {
                        tick: working.meta.tick,
                        revision: working.meta.revision,
                        hash: Fingerprint::of(&working),
                    });
                }
                Err(source) => {
                    if completed > 0 {
                        // 确实运行过的 tick 是真实的：采用它们，连同为它们落地的
                        // 意图一起，并丢弃队列。保留（retention）只在循环里的日边界
                        // 发生；在调用边界或错误边界再裁一次会让同一段 tick 因分块
                        // 方式不同而得到不同状态（R66 的 tick 10,000 分叉就是这样）。
                        self.world = working;
                        if !landed_changes.is_empty() {
                            self.landed.push((landing_tick, landed_changes));
                        }
                        if !landed_command_changes.is_empty() {
                            self.landed_commands
                                .push((landing_tick, landed_command_changes));
                        }
                        self.queued.clear();
                        self.pending.clear();
                        self.queued_commands.clear();
                    }
                    self.pressure = None;
                    return Err(SessionError::Tick { source });
                }
            }
        }

        // 保留（retention）只在日边界发生：调用边界不是世界时间，不能成为
        // 裁剪点，否则一次 `advance(26_280)` 与两段 `advance(10_000)+...`
        // 会在非日边界分叉（R66 的 tick 10,000 就是这样）。
        self.world = working;
        if !landed_changes.is_empty() {
            self.landed.push((landing_tick, landed_changes));
        }
        if !landed_command_changes.is_empty() {
            self.landed_commands
                .push((landing_tick, landed_command_changes));
        }
        self.queued.clear();
        self.pending.clear();
        self.queued_commands.clear();
        self.pressure = if planned < ticks {
            Some(Backpressure {
                requested: ticks,
                applied: planned,
                deferred: ticks - planned,
                next_tick: self.world.meta.tick.checked_next().unwrap_or(Tick::MAX),
                budget,
            })
        } else {
            None
        };
        Ok(outcomes)
    }

    // ---------------------------------------------------------------- 保存

    /// 通过保存端口写入世界，并采用新的世代。
    ///
    /// 顺序：编码、`write_snapshot`、`commit_pointer`。会话在使用端口期间
    /// 处于 [`SessionState::Saving`]，一旦指针提交完成，就回到它
    /// 离开时的状态。
    ///
    /// # 错误
    ///
    /// * 会话不是 `Ready`、`Running` 或 `Paused` 时返回 [`SessionError::IllegalTransition`]
    ///   （尤其是一个 `Failed` 或 `Closed` 的会话无法保存）；
    /// * [`SessionError::Save`] 携带失败的 [`SinkStep`] — `WriteSnapshot` 表示索引
    ///   没有被触碰，`CommitPointer` 表示字节成了孤儿，而上一代
    ///   仍然可解析；
    /// * 世界无法编码时返回 [`SessionError::Encode`]。
    ///
    /// 任何失败情形下会话都会进入 [`SessionState::Failed`]，而内存中的世界
    /// 既不推进也不丢弃。
    pub fn save(&mut self) -> Result<SaveMeta, SessionError> {
        if !matches!(
            self.state,
            SessionState::Ready | SessionState::Running | SessionState::Paused
        ) {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Saving,
            });
        }
        let prior = self.state;
        self.state = SessionState::Saving;
        match self.save_while_saving(prior) {
            Ok(meta) => Ok(meta),
            Err(error) => {
                self.fail();
                Err(error)
            }
        }
    }

    fn save_while_saving(&mut self, prior: SessionState) -> Result<SaveMeta, SessionError> {
        self.archive_before_save()?;
        let payload =
            Codec::Postcard
                .serialize(&self.world)
                .map_err(|error| SessionError::Encode {
                    detail: error.to_string(),
                })?;
        let tick = self.world.meta.tick;
        let revision = self.world.meta.revision;
        let snapshot = self
            .sink
            .write_snapshot(self.world_id, tick, revision, &payload)
            .map_err(|source| SessionError::Save {
                step: SinkStep::WriteSnapshot,
                source,
            })?;
        let generation = self.next_generation;
        let meta = SaveMeta {
            world_id: self.world_id,
            tick,
            revision,
            snapshot,
            generation,
        };
        self.sink
            .commit_pointer(&meta)
            .map_err(|source| SessionError::Save {
                step: SinkStep::CommitPointer,
                source,
            })?;
        // 指针已持久：直到此刻会话才把这代视为已用掉。
        self.next_generation = generation.saturating_add(1);
        self.loaded = Some(meta.clone());
        self.state = prior;
        Ok(meta)
    }

    /// 在持久化任何东西之前，把最旧的持久事件移进归档文件。
    ///
    /// 顺序本身就是重点：先规划，再写文件，最后才改动状态。一个写不成的
    /// 文件会让世界保持原样，保存以 [`SinkStep::Archive`] 中止，因此随后的
    /// 快照永远不可能声称一个归档里并不存在的摘要（OPEN-25 的核对
    /// 标准）。
    ///
    /// 当实时日志仍在 [`crate::retention::DURABLE_KEEP`] 之内时什么也不做，这对
    /// 新世界以及每个测试世界都是常态。
    fn archive_before_save(&mut self) -> Result<(), SessionError> {
        let Some(plan) = crate::retention::plan_archive(
            &self.world,
            crate::retention::DURABLE_KEEP,
            crate::retention::DERIVED_KEEP,
        ) else {
            return Ok(());
        };
        let records = plan.records();
        let written = self
            .sink
            .archive(self.world_id, &records)
            .map_err(|source| SessionError::Save {
                step: SinkStep::Archive,
                source,
            })?;
        if written != plan.digest {
            return Err(SessionError::Save {
                step: SinkStep::Archive,
                source: SaveError::Archive {
                    path: self.world_id.to_hex(),
                    reason: format!(
                        "the archive file produced digest {} but the plan computed {}; the \
                         snapshot would claim records the file does not hold",
                        hex32(&written),
                        hex32(&plan.digest)
                    ),
                },
            });
        }
        crate::retention::commit_archive(&mut self.world, &plan);
        // 被移走的前缀无法重算，因此也无法重放：此刻的世界状态成为此后
        // 每次重放重新推进的基线。没有这一步，重放就会拿更短的日志与用
        // 完整日志记录的指纹比较，报告一个其实只是归档边界的
        // 偏离。
        self.baseline = self.world.clone();
        self.trace.clear();
        Ok(())
    }

    /// 在内存中重建一次保存在本 tick 本会执行的归档。
    ///
    /// `replay` 从不写盘，但它用来比较的检查点是由一次保存产出的，
    /// 而保存在世界编码 *之前* 就把最旧的持久事件移进归档。跳过这一步的重放
    /// 会拿完整的实时日志与一份用更短日志记录的指纹比较，报告一个其实只是
    /// 归档边界的偏离。
    ///
    /// 因此这个方法复现了整笔事务、只少了文件写入：它在实时日志上规划、
    /// 提交规划，并返回移走了多少持久事件。它 *不是* 验证的替代品 ——
    /// 如果回想到的前缀与记录状态所归档的不同，随后的状态哈希
    /// 也会不同，而这正是调用方那次比较能抓住的。文件本身在快照
    /// 声称有归档时才校验（见
    /// [`Self::verify_archive`]）。
    ///
    /// 当实时日志仍在 [`crate::retention::DURABLE_KEEP`] 之内时返回 `0`，这对一个
    /// 从未在预算之上保存过的世界来说是常态。
    ///
    /// # 错误
    ///
    /// 无：规划与提交都是纯操作，所以这里不可能失败。也正因如此，它返回计数而
    /// 不是 `Result`。
    pub fn settle_archive(&mut self) -> usize {
        let Some(plan) = crate::retention::plan_archive(
            &self.world,
            crate::retention::DURABLE_KEEP,
            crate::retention::DERIVED_KEEP,
        ) else {
            return 0;
        };
        let archived = plan.archived.len();
        crate::retention::commit_archive(&mut self.world, &plan);
        // 基线与轨迹被刻意保持不变。轨迹里的每个指纹都是在该 tick 的保留
        // （retention）运行 *之前* 取的，而 `replay_to` 从基线重新推进时同样
        // 不归档，因此比较依然成立：重放一个在保存时归档过的世界，仍然
        // 能复现逐 tick 的轨迹，上面那次归档重建只是让最终状态与
        // 持久化的快照对齐。
        archived
    }

    // ---------------------------------------------------------------- 加载 / 恢复

    /// 加载指定的保存世代并采用它：`Ready|Running|Paused|Failed -> Ready`。
    ///
    /// 这是一个恢复操作：它允许从 `Failed` 发起，而在那里前进路径已经
    /// 关闭。只有当载荷被读出、解码并通过与会话回放轨迹的校验之后，世界
    /// 才会被替换；不匹配就是 [`SessionError::ReplayDiverged`]，并让
    /// 当前世界保持原样。
    ///
    /// # 错误
    ///
    /// 处于 `Loading`、`Saving` 或 `Closed` 时返回 [`SessionError::IllegalTransition`]；
    /// 索引或载荷读不出，或者该世代不存在（`SaveError::NotFound`）时返回
    /// [`SessionError::Save`]；字节不是本 world id 的世界时返回
    /// [`SessionError::Decode`]；载荷与本会话已经推进过的历史矛盾时返回
    /// [`SessionError::ReplayDiverged`]。
    pub fn load_generation(&mut self, generation: u64) -> Result<SaveMeta, SessionError> {
        self.require_recovery_state()?;
        let metas = self
            .sink
            .saves(self.world_id)
            .map_err(|source| SessionError::Save {
                step: SinkStep::ReadIndex,
                source,
            })?;
        let high_water = metas.iter().map(|meta| meta.generation).max();
        let meta = match metas.into_iter().find(|meta| meta.generation == generation) {
            Some(meta) => meta,
            None => {
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source: SaveError::NotFound {
                        world: self.world_id,
                    },
                });
            }
        };
        if let Some(high_water) = high_water {
            self.raise_generation_floor(high_water);
        }
        self.adopt_loaded(meta)
    }

    /// 加载当前世代的上一代并采用它：崩溃窗口的恢复路径，用于指针没有指向宿主
    /// 想要的那次写入的场景。
    ///
    /// # 错误
    ///
    /// 与 [`WorldSession::load_generation`] 相同；没有保留任何上一代时是
    /// `SaveError::NotFound`。
    pub fn load_previous(&mut self) -> Result<SaveMeta, SessionError> {
        self.require_recovery_state()?;
        let meta = match self.sink.previous_save(self.world_id) {
            Ok(Some(meta)) => meta,
            Ok(None) => {
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source: SaveError::NotFound {
                        world: self.world_id,
                    },
                });
            }
            Err(source) => {
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source,
                });
            }
        };
        // 下一次保存必须越过 *每一个* 已提交的世代，而不只是被恢复的那一个：
        // 在世代 2 仍是指针时恢复世代 1 再保存，不能复用世代 2
        // （端口会拒绝它，并毫无理由地让会话失败）。
        let latest = self
            .sink
            .latest_save(self.world_id)
            .map_err(|source| SessionError::Save {
                step: SinkStep::ReadIndex,
                source,
            })?;
        if let Some(latest) = latest {
            self.raise_generation_floor(latest.generation);
        }
        self.adopt_loaded(meta)
    }

    fn require_recovery_state(&self) -> Result<(), SessionError> {
        match self.state {
            SessionState::Ready
            | SessionState::Running
            | SessionState::Paused
            | SessionState::Failed => Ok(()),
            other => Err(SessionError::IllegalTransition {
                from: other,
                to: SessionState::Ready,
            }),
        }
    }

    /// 确保下一次 `save` 使用高于 `generation` 的世代。
    fn raise_generation_floor(&mut self, generation: u64) {
        self.next_generation = self.next_generation.max(generation.saturating_add(1));
    }

    /// 校验快照的归档叙事存在且可信。
    ///
    /// 一个 [`crate::state::Narrative::archive_digest`] 非零的世界声称它最旧的
    /// 持久事件存放在归档文件而不是实时日志里。在没有该文件的情况下加载它，就会
    /// 悄悄接受一个历史已经丢失的世界，所以这里是硬错误而不是警告：否则重放
    /// 没有任何东西可以用来校验被移走的前缀。
    ///
    /// 摘要全为零的世界什么也不声称，因此没有东西可读 —— 即使旁边恰好存在一个
    /// 文件（那是一个更长寿世界的遗留，它的保存更早）。
    fn verify_archive(&self, world: &mut WorldState) -> Result<(), SessionError> {
        let digest = world.narrative.archive_digest;
        if digest == world_store::archive::EMPTY_DIGEST {
            return Ok(());
        }
        let records =
            self.sink
                .read_archive(self.world_id)
                .map_err(|source| SessionError::Save {
                    step: SinkStep::ReadArchive,
                    source,
                })?;
        let Some(records) = records else {
            return Err(SessionError::Save {
                step: SinkStep::ReadArchive,
                source: SaveError::Archive {
                    path: self.world_id.to_hex(),
                    reason: "replay: the world claims an archive that is not on disk".to_owned(),
                },
            });
        };
        let through = world.narrative.archived_through.get();
        let archived_count = records
            .iter()
            .position(|record| record.sequence > through)
            .unwrap_or(records.len());
        let archived = &records[..archived_count];
        world_store::archive::verify(digest, through, archived).map_err(|error| {
            SessionError::Save {
                step: SinkStep::ReadArchive,
                source: SaveError::Archive {
                    path: self.world_id.to_hex(),
                    reason: format!("replay: the archive does not match the world: {error}"),
                },
            }
        })?;

        // 归档是持久事件的唯一完整副本；从它重建内存镜像后，所有从日志折叠的
        // 读取者（探索、命运锚点、生命/文化账本、SEIR……）才与从未分块保存过的
        // 同一个世界看到同一段历史（OPEN-43）。
        let mut history = Vec::with_capacity(archived.len());
        for record in archived {
            let event_id =
                EventId::new(format!("archived_{}", record.sequence)).map_err(|error| {
                    self.archive_read_error(format!(
                        "replay: archived event id {} is invalid: {error}",
                        record.sequence
                    ))
                })?;
            let kind = KindId::new(record.kind.clone()).map_err(|error| {
                self.archive_read_error(format!(
                    "replay: archived event kind {:?} is invalid: {error}",
                    record.kind
                ))
            })?;
            history.push(
                EventEnvelope::new(
                    event_id,
                    world.meta.world_id,
                    Tick::new(record.tick),
                    EventSequence::new(record.sequence),
                    kind,
                    record.identity.actor,
                    record.identity.subject,
                    Payload::new(record.payload.clone()),
                    record.identity.caused_by.clone(),
                )
                .with_place(record.identity.place),
            );
        }
        world.narrative.history = std::sync::Arc::new(history);
        Ok(())
    }

    fn archive_read_error(&self, reason: String) -> SessionError {
        SessionError::Save {
            step: SinkStep::ReadArchive,
            source: SaveError::Archive {
                path: self.world_id.to_hex(),
                reason,
            },
        }
    }

    /// 读取、解码并校验 `meta`；只有每一项检查都通过才采用它。
    fn adopt_loaded(&mut self, meta: SaveMeta) -> Result<SaveMeta, SessionError> {
        let payload = self
            .sink
            .read_snapshot(&meta)
            .map_err(|source| SessionError::Save {
                step: SinkStep::ReadSnapshot,
                source,
            })?;
        let mut world = decode_world(&payload)?;
        if world.meta.world_id != self.world_id {
            return Err(SessionError::Save {
                step: SinkStep::ReadSnapshot,
                source: SaveError::Corrupt {
                    reason: format!(
                        "snapshot of world {} loaded into a session for world {}",
                        world.meta.world_id, self.world_id
                    ),
                },
            });
        }
        let actual = Fingerprint::of(&world);
        self.verify_archive(&mut world)?;
        if let Some(entry) = self
            .trace
            .iter()
            .find(|entry| entry.tick == world.meta.tick)
            && entry.hash != actual
        {
            return Err(SessionError::ReplayDiverged {
                divergence: Divergence {
                    tick: entry.tick,
                    expected: entry.hash,
                    actual,
                },
            });
        }
        self.raise_generation_floor(meta.generation);
        self.baseline = world.clone();
        self.world = world;
        self.trace.clear();
        // 加载进来的世界是一条新基线：针对旧世界做出的决定一律作废，而已落地的提案
        // 属于加载进来的快照，不属于这个队列。
        self.queued.clear();
        self.pending.clear();
        self.landed.clear();
        self.decided.clear();
        self.queued_commands.clear();
        self.landed_commands.clear();
        self.decided_commands.clear();
        self.pressure = None;
        self.loaded = Some(meta.clone());
        self.state = SessionState::Ready;
        Ok(meta)
    }

    // ---------------------------------------------------------------- 重放

    /// 从会话的基线重新推进，并校验直到 `target_tick` 的历史。
    ///
    /// 在每个 tick 上把 `revision` 与 `state_hash` 与会话推进期间记录的轨迹比较。
    /// 重放在一份临时副本上运行：实时世界与已记录的轨迹都不受影响，所以出现偏离
    /// 之后会话仍然可用。
    ///
    /// # 错误
    ///
    /// 处于 `Loading`、`Saving` 或 `Closed` 时返回 [`SessionError::IllegalTransition`]；
    /// `target_tick` 早于基线或晚于实时 tick 时返回 [`SessionError::ReplayOutOfRange`]；
    /// 在第一个状态不匹配的 tick 返回 [`SessionError::ReplayDiverged`]，
    /// 携带该 tick 与两个指纹；内核拒绝某个被重放的 tick 时
    /// 返回 [`SessionError::Tick`]。
    pub fn replay_to(&mut self, target_tick: Tick) -> Result<ReplayReport, SessionError> {
        if !matches!(
            self.state,
            SessionState::Ready
                | SessionState::Running
                | SessionState::Paused
                | SessionState::Failed
        ) {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Ready,
            });
        }
        let baseline_tick = self.baseline.meta.tick;
        let latest_tick = self.world.meta.tick;
        if target_tick < baseline_tick || target_tick > latest_tick {
            return Err(SessionError::ReplayOutOfRange {
                target: target_tick,
                earliest: baseline_tick,
                latest: latest_tick,
            });
        }

        let mut scratch = self.baseline.clone();
        let mut compared: u32 = 0;
        let period = retention_period(&self.baseline);
        for entry in self
            .trace
            .iter()
            .take_while(|entry| entry.tick <= target_tick)
        {
            // 把这个 tick 输入阶段落地的已接受提案（以及被记录的拒绝）重新注入，
            // 与 `advance` 在运行它之前的做法完全一致。没有这一步，一个由提案
            // 操控的世界永远无法重放。
            for (_, changes) in self.landed.iter().filter(|(tick, _)| *tick == entry.tick) {
                for change in changes {
                    proposal::land_decision(&mut scratch, change.clone()).map_err(|source| {
                        SessionError::Tick {
                            source: SimError::Apply(source),
                        }
                    })?;
                }
            }
            // 命令的写入用命令通道重新注入，与 `advance` 的落地顺序一致：
            // 先 proposal、后命令，各自按 `(base_tick, id)` 排序。
            //
            // 注入过命令历史的会话跳过这一步：两份输入等价，只取历史，
            // 否则同一条命令会被应用两次。
            if !self.history_injected {
                for (_, changes) in self
                    .landed_commands
                    .iter()
                    .filter(|(tick, _)| *tick == entry.tick)
                {
                    for change in changes {
                        crate::command::land_command(&mut scratch, change.clone()).map_err(
                            |source| SessionError::Tick {
                                source: SimError::Apply(source),
                            },
                        )?;
                    }
                }
            }
            // 跨进程加载的会话没有 `landed_commands`（`ChangeSet` 不落盘），
            // 从注入的命令历史重新裁决。命令在 `issued_at_tick` 提交、在下一个
            // tick 的输入阶段落地（`landing_tick = tick + 1`），同 tick 内按
            // `command_id` 排序，与 `advance` 完全一致。
            //
            // `issued_at_tick < baseline` 的命令已反映在基线快照里，再注入会重复
            // 应用一次；它们必须被排除，否则从中间存档起放必分叉。
            if self.history_injected {
                let mut batch: Vec<&CommandEnvelope> = self
                    .command_history
                    .iter()
                    .filter(|envelope| {
                        envelope.issued_at_tick() >= baseline_tick
                            && envelope.issued_at_tick().get().checked_add(1)
                                == Some(entry.tick.get())
                    })
                    .collect();
                batch.sort_by(|left, right| {
                    left.command_id().as_str().cmp(right.command_id().as_str())
                });
                for envelope in batch {
                    let decision =
                        crate::command::evaluate(&scratch, envelope).map_err(|source| {
                            SessionError::Tick {
                                source: SimError::Apply(source),
                            }
                        })?;
                    crate::command::land_command(&mut scratch, decision.changes).map_err(
                        |source| SessionError::Tick {
                            source: SimError::Apply(source),
                        },
                    )?;
                }
            }
            advance_once(&mut scratch, &self.registry)
                .map_err(|source| SessionError::Tick { source })?;
            // 与 `advance` 完全一致：只在日边界裁剪，调用/目标边界不是裁剪点。
            if scratch.meta.tick.get().is_multiple_of(period) {
                crate::retention::prune(&mut scratch, crate::retention::DERIVED_KEEP);
            }
            let actual = Fingerprint::of(&scratch);
            if scratch.meta.tick != entry.tick
                || scratch.meta.revision != entry.revision
                || actual != entry.hash
            {
                return Err(SessionError::ReplayDiverged {
                    divergence: Divergence {
                        tick: entry.tick,
                        expected: entry.hash,
                        actual,
                    },
                });
            }
            compared += 1;
        }
        if scratch.meta.tick != target_tick {
            // 窗口里的每个 tick 都有记录，所以跑少了说明窗口被量错了：如实报告，
            // 而不是声称一次提前停止的重放。
            return Err(SessionError::ReplayOutOfRange {
                target: target_tick,
                earliest: scratch.meta.tick,
                latest: latest_tick,
            });
        }
        Ok(ReplayReport {
            baseline_tick,
            target_tick,
            ticks_compared: compared,
            first_divergence: None,
            final_hash: Fingerprint::of(&scratch),
            final_revision: scratch.meta.revision,
        })
    }

    // ---------------------------------------------------------------- 内部实现

    fn fail(&mut self) {
        self.state = SessionState::Failed;
        self.pressure = None;
    }
}

/// 实时日志按世界时间裁剪的周期：一个本地日，至少 [`DEFAULT_DAY_LENGTH_TICKS`]。
fn retention_period(state: &WorldState) -> u64 {
    u64::from(
        state
            .meta
            .clock
            .day_length_ticks
            .max(DEFAULT_DAY_LENGTH_TICKS),
    )
}

fn decode_world(payload: &[u8]) -> Result<WorldState, SessionError> {
    Codec::Postcard
        .deserialize::<WorldState>(payload)
        .map_err(|error| SessionError::Decode {
            detail: error.to_string(),
        })
}

/// 把 32 字节摘要渲染成小写十六进制，仅用于拒绝详情。
fn hex32(bytes: &[u8; 32]) -> String {
    use core::fmt::Write as _;

    let mut text = String::with_capacity(64);
    for byte in bytes {
        // 往 `String` 里写不会失败；结果是被有意丢弃的。
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// 把台账记录还原成 [`CommandOutcome`]。
///
/// 命令 id 已由台账校验过，但仍重新构造而不是克隆一个存储字符串，这样返回值
/// 与实时裁决的类型完全相同。
fn persisted_outcome(record: &CommandDecisionRecord) -> Option<CommandOutcome> {
    let command_id = CommandId::new(record.command_id().as_str()).ok()?;
    Some(match &record.decision {
        CommandDecision::Accepted {
            kind,
            decided_at_tick,
        } => CommandOutcome::Accepted {
            command_id,
            kind: kind.clone(),
            decided_at_tick: *decided_at_tick,
        },
        CommandDecision::Rejected { code, detail } => CommandOutcome::Rejected {
            command_id,
            code: CommandOutcome::static_code(code),
            detail: detail.clone(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{
        Backpressure, DEFAULT_TICK_BUDGET, Divergence, Fingerprint, ReplayReport, SessionError,
        SessionState, SinkStep, WorldSession,
    };
    use crate::registry::SystemRegistry;
    use crate::state::{Being, Location, Market, Region, WorldState};
    use crate::systems::NarrativeSystem;
    use crate::tick::advance_once;
    use std::num::NonZeroU32;
    use world_domain::{
        BasisPoints, CommandEnvelope, CommandId, EntityId, EntityKind, Grams, KindId, Payload,
        Revision, Source, Tick, WorldId,
    };
    use world_store::saves::{SaveError, SaveMeta, SaveSink, SnapshotRef};

    /// 一个带市场与居民的世界：命令需要可寻址的目标。
    fn command_world() -> WorldState {
        let mut world = world();
        let region = EntityId::from_parts(EntityKind::Region, 1).expect("region");
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("location");
        let being = EntityId::from_parts(EntityKind::Being, 1).expect("being");
        world.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "R".to_owned(),
                climate_code: 5,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        world.physical.locations.insert(
            location,
            Location {
                id: location,
                region,
                name: "L".to_owned(),
                food_stock: Grams::new(10),
                food_capacity: Grams::new(100),
                regen_per_tick: Grams::ZERO,
            },
        );
        world
            .economy
            .markets
            .insert(location, Market::with_tax(location, BasisPoints::new(500)));
        world.society.beings.insert(
            being,
            Being {
                id: being,
                name: "B".to_owned(),
                location,
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );
        world
    }

    fn tax_envelope(session: &WorldSession<NoopSink>, command: &str) -> CommandEnvelope {
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("location");
        CommandEnvelope::new(
            CommandId::new(command).expect("id"),
            session.world().meta.world_id,
            session.world().meta.revision,
            session.world().meta.tick,
            Source::User,
            KindId::new(world_domain::COMMAND_KIND_SET_MARKET_TAX).expect("kind"),
            Payload::new(
                world_domain::SetMarketTaxPayload::new(location, 800)
                    .to_bytes()
                    .to_vec(),
            ),
        )
    }

    #[test]
    fn a_command_lands_before_the_tick_and_survives_replay() {
        let mut session = WorldSession::new(command_world(), registry(), NoopSink);
        session.start().expect("Ready -> Running");
        let outcome = session
            .submit_command(tax_envelope(&session, "cmd-tax"))
            .expect("submits");
        assert!(outcome.is_accepted());
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("location");
        assert_eq!(
            session.world().economy.markets[&location].tax_bp.get(),
            500,
            "a command must not change the world before the next tick"
        );
        session.advance(1).expect("advances");
        assert_eq!(session.world().economy.markets[&location].tax_bp.get(), 800);
        let accepted = session
            .world()
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str() == "command.accepted")
            .count();
        assert_eq!(accepted, 1);
        let report = session.replay_to(session.tick()).expect("replays");
        assert_eq!(report.first_divergence, None);
    }

    #[test]
    fn submitting_the_same_command_twice_is_idempotent() {
        let mut session = WorldSession::new(command_world(), registry(), NoopSink);
        session.start().expect("Ready -> Running");
        let first = session
            .submit_command(tax_envelope(&session, "cmd-tax"))
            .expect("first");
        let second = session
            .submit_command(tax_envelope(&session, "cmd-tax"))
            .expect("second");
        assert_eq!(first, second);
        assert_eq!(session.commands_applied(), 1);
        session.advance(1).expect("advances");
        let accepted = session
            .world()
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str() == "command.accepted")
            .count();
        assert_eq!(accepted, 1, "a retry must not write a second fact");
    }

    #[test]
    fn a_persisted_decision_is_returned_instead_of_duplicate_command() {
        let mut first = WorldSession::new(command_world(), registry(), NoopSink);
        first.start().expect("Ready -> Running");
        let envelope = tax_envelope(&first, "cmd-tax");
        let accepted = first.submit_command(envelope.clone()).expect("first");
        assert!(accepted.is_accepted());
        let decisions = first.fresh_command_decisions().to_vec();
        assert_eq!(decisions.len(), 1);
        assert!(decisions[0].decision.is_accepted());

        let mut reopened = WorldSession::new(command_world(), registry(), NoopSink);
        reopened.start().expect("Ready -> Running");
        reopened.attach_command_history(vec![envelope.clone()]);
        reopened.attach_command_decisions(decisions);
        let replayed = reopened.submit_command(envelope).expect("second process");
        assert_eq!(replayed, accepted);
        assert!(reopened.fresh_command_decisions().is_empty());
        assert_eq!(reopened.commands_applied(), 0);
    }

    /// 一个不拥有任何东西、拒绝一切改动的保存端口，供那些绝不能触及存储
    /// 的状态机测试使用。`latest_save` 回答
    /// "没有保存"，因此加载路径可以在完全没有 IO 的情况下被演练。
    struct NoopSink;

    impl SaveSink for NoopSink {
        fn write_snapshot(
            &mut self,
            _world_id: WorldId,
            _tick: Tick,
            _revision: Revision,
            _payload: &[u8],
        ) -> Result<SnapshotRef, SaveError> {
            Err(SaveError::Io {
                path: "noop".to_string(),
                reason: "the noop sink refuses to write".to_string(),
            })
        }

        fn commit_pointer(&mut self, _meta: &SaveMeta) -> Result<(), SaveError> {
            Err(SaveError::Io {
                path: "noop".to_string(),
                reason: "the noop sink refuses to commit".to_string(),
            })
        }

        fn read_snapshot(&self, _meta: &SaveMeta) -> Result<Vec<u8>, SaveError> {
            Err(SaveError::Io {
                path: "noop".to_string(),
                reason: "the noop sink refuses to read".to_string(),
            })
        }

        fn latest_save(&self, _world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
            Ok(None)
        }

        fn previous_save(&self, _world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
            Ok(None)
        }

        fn saves(&self, _world_id: WorldId) -> Result<Vec<SaveMeta>, SaveError> {
            Ok(Vec::new())
        }
    }

    fn world_id() -> WorldId {
        WorldId::from_bytes([0x5a; 16])
    }

    fn registry() -> SystemRegistry {
        SystemRegistry::new(Vec::new()).expect("an empty registry is valid")
    }

    fn world() -> WorldState {
        let mut world = WorldState::default();
        world.meta.world_id = world_id();
        world.meta.name = "session test".to_string();
        world
    }

    fn ready() -> WorldSession<NoopSink> {
        WorldSession::new(world(), registry(), NoopSink)
    }

    /// 一个每 tick 写一条 derived 摘要的会话：用来把 1,000 条保留上限跑满，
    /// 并让 trace/replay 真正跨过日裁剪边界。
    fn chatty() -> WorldSession<NoopSink> {
        let mut state = world();
        state.physical.primary_planet =
            Some(EntityId::from_parts(EntityKind::Planet, 1).expect("planet id"));
        let registry = SystemRegistry::new(vec![Box::new(NarrativeSystem::new())])
            .expect("one narrative system is valid");
        let mut session = WorldSession::new(state, registry, NoopSink);
        session.start().expect("Ready -> Running");
        session
    }

    fn running() -> WorldSession<NoopSink> {
        let mut session = ready();
        session.start().expect("Ready -> Running");
        session
    }

    fn paused() -> WorldSession<NoopSink> {
        let mut session = running();
        session.pause().expect("Running -> Paused");
        session
    }

    fn failed() -> WorldSession<NoopSink> {
        let mut session = WorldSession::loading(world_id(), registry(), NoopSink);
        let error = session
            .finish_loading()
            .expect_err("the noop sink has no save to load");
        assert!(matches!(
            error,
            SessionError::Save {
                step: SinkStep::ReadIndex,
                source: SaveError::NotFound { .. }
            }
        ));
        assert_eq!(session.state(), SessionState::Failed);
        session
    }

    fn closed() -> WorldSession<NoopSink> {
        let mut session = ready();
        session.close().expect("close never fails");
        session
    }

    fn budget(ticks: u32) -> NonZeroU32 {
        NonZeroU32::new(ticks).expect("a non-zero budget")
    }

    /// 断言 `operation` 被 `IllegalTransition` 拒绝、错误里点名了两个状态，并且
    /// 状态与世界都没有变化。
    macro_rules! assert_refused {
        ($session:expr, $from:expr, $to:expr, |$s:ident| $operation:expr) => {{
            let session = &mut $session;
            let state_before = session.state();
            let hash_before = Fingerprint::of(session.world());
            let result = {
                let $s = &mut *session;
                $operation
            };
            match result {
                Err(SessionError::IllegalTransition { from, to }) => {
                    assert_eq!(from, $from, "wrong refusing state");
                    assert_eq!(to, $to, "wrong required state");
                }
                other => panic!(
                    "expected IllegalTransition {{ from: {}, to: {} }}, got {:?}",
                    $from, $to, other
                ),
            }
            assert_eq!(session.state(), state_before, "a refusal changed the state");
            assert_eq!(
                Fingerprint::of(session.world()),
                hash_before,
                "a refusal changed the world"
            );
        }};
    }

    // ------------------------------------------------------------------ 构造

    #[test]
    fn a_new_session_is_ready_with_the_world_it_was_built_from() {
        let session = ready();
        assert_eq!(session.state(), SessionState::Ready);
        assert!(session.state().has_world());
        assert!(!session.state().accepts_ticks());
        assert_eq!(session.world_id(), world_id());
        assert_eq!(session.world(), &world());
        assert_eq!(session.tick(), Tick::ZERO);
        assert_eq!(session.tick_budget(), DEFAULT_TICK_BUDGET);
        assert_eq!(session.backpressure(), None);
        assert!(!session.is_backpressured());
        assert!(session.last_save().is_none());
    }

    #[test]
    fn a_loading_session_has_no_world_until_the_load_finishes() {
        let mut session = WorldSession::loading(world_id(), registry(), NoopSink);
        assert_eq!(session.state(), SessionState::Loading);
        assert!(!session.state().has_world());
        assert_eq!(session.world_id(), world_id());
        assert_eq!(session.tick(), Tick::ZERO);
        assert_refused!(
            session,
            SessionState::Loading,
            SessionState::Running,
            |session| session.advance(1)
        );
        // 一次没有任何东西可加载的加载被报告成保存缺失，会话也就无法继续：
        // 它从未得到过世界。
        let error = session
            .finish_loading()
            .expect_err("nothing to load")
            .to_string();
        assert!(error.contains("reading the save index"), "{error}");
        assert_eq!(session.state(), SessionState::Failed);
    }

    #[test]
    fn a_world_less_session_cannot_be_finished_twice() {
        let mut session = WorldSession::loading(world_id(), registry(), NoopSink);
        assert!(session.finish_loading().is_err());
        assert_refused!(
            session,
            SessionState::Failed,
            SessionState::Ready,
            |session| session.finish_loading()
        );
    }

    // ------------------------------------------------------------------ 状态转移

    #[test]
    fn start_pause_and_resume_follow_the_contract_edges() {
        let mut session = ready();
        assert_eq!(session.state(), SessionState::Ready);
        session.start().expect("Ready -> Running");
        assert_eq!(session.state(), SessionState::Running);
        session.pause().expect("Running -> Paused");
        assert_eq!(session.state(), SessionState::Paused);
        session.resume().expect("Paused -> Running");
        assert_eq!(session.state(), SessionState::Running);
        session.pause().expect("Running -> Paused again");
        session.resume().expect("Paused -> Running again");
        // `resume` 同样可以从就绪（Ready）发起：它与 `start` 走的是同一条边。
        let mut ready_again = self::ready();
        ready_again.resume().expect("Ready -> Running");
        assert_eq!(ready_again.state(), SessionState::Running);
    }

    #[test]
    fn a_pause_runs_no_tick_and_a_resume_replays_none() {
        let mut session = running();
        session.advance(3).expect("three ticks");
        assert_eq!(session.tick(), Tick::new(3));
        session.pause().expect("Running -> Paused");
        assert_eq!(session.tick(), Tick::new(3));
        session.resume().expect("Paused -> Running");
        assert_eq!(session.tick(), Tick::new(3));
        let outcomes = session.advance(1).expect("one tick");
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].tick, Tick::new(4));
    }

    #[test]
    fn advance_is_refused_in_every_state_but_running() {
        let mut loading = WorldSession::loading(world_id(), registry(), NoopSink);
        assert_refused!(
            loading,
            SessionState::Loading,
            SessionState::Running,
            |session| session.advance(1)
        );

        let mut ready = self::ready();
        assert_refused!(
            ready,
            SessionState::Ready,
            SessionState::Running,
            |session| session.advance(1)
        );

        let mut paused = self::paused();
        assert_refused!(
            paused,
            SessionState::Paused,
            SessionState::Running,
            |session| session.advance(1)
        );

        let mut failed = self::failed();
        assert_refused!(
            failed,
            SessionState::Failed,
            SessionState::Running,
            |session| session.advance(1)
        );

        let mut closed = self::closed();
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Running,
            |session| session.advance(1)
        );
    }

    #[test]
    fn pause_and_resume_name_the_state_they_need() {
        let mut ready = self::ready();
        assert_refused!(
            ready,
            SessionState::Ready,
            SessionState::Paused,
            |session| session.pause()
        );

        let mut paused = self::paused();
        assert_refused!(
            paused,
            SessionState::Paused,
            SessionState::Paused,
            |session| session.pause()
        );

        let mut running = running();
        assert_refused!(
            running,
            SessionState::Running,
            SessionState::Ready,
            |session| session.start()
        );

        let mut closed = self::closed();
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Running,
            |session| session.resume()
        );
    }

    #[test]
    fn save_is_refused_outside_ready_running_and_paused() {
        let mut loading = WorldSession::loading(world_id(), registry(), NoopSink);
        assert_refused!(
            loading,
            SessionState::Loading,
            SessionState::Saving,
            |session| session.save()
        );

        let mut failed = self::failed();
        assert_refused!(
            failed,
            SessionState::Failed,
            SessionState::Saving,
            |session| session.save()
        );

        let mut closed = self::closed();
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Saving,
            |session| session.save()
        );
    }

    #[test]
    fn load_and_replay_are_refused_while_loading_or_closed() {
        let mut loading = WorldSession::loading(world_id(), registry(), NoopSink);
        assert_refused!(
            loading,
            SessionState::Loading,
            SessionState::Ready,
            |session| session.load_generation(1)
        );
        assert_refused!(
            loading,
            SessionState::Loading,
            SessionState::Ready,
            |session| session.replay_to(Tick::ZERO)
        );

        let mut closed = self::closed();
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Ready,
            |session| session.load_previous()
        );
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Ready,
            |session| session.replay_to(Tick::ZERO)
        );
    }

    #[test]
    fn a_failed_session_can_still_be_recovered_or_closed() {
        // `Failed` 对前进路径是终态，但对恢复不是：端口里可能仍然握着那次失败保存
        // 之前的世代。
        let mut session = WorldSession::loading(world_id(), registry(), NoopSink);
        assert!(session.finish_loading().is_err());
        assert_eq!(session.state(), SessionState::Failed);
        // 空实现（noop）端口没有任何世代，所以恢复报告的是保存缺失而不是非法转移：
        // 状态机已经放行了这次调用。
        let error = session
            .load_generation(1)
            .expect_err("no generation exists");
        assert!(matches!(
            error,
            SessionError::Save {
                step: SinkStep::ReadIndex,
                source: SaveError::NotFound { .. }
            }
        ));
        assert_eq!(session.state(), SessionState::Failed);
        session.close().expect("close never fails");
        assert_eq!(session.state(), SessionState::Closed);
    }

    #[test]
    fn close_is_idempotent_and_terminal() {
        let mut session = running();
        session.advance(2).expect("two ticks");
        let tick = session.tick();
        session.close().expect("close never fails");
        assert_eq!(session.state(), SessionState::Closed);
        session
            .close()
            .expect("closing a closed session is a no-op");
        assert_eq!(session.state(), SessionState::Closed);
        assert_eq!(session.tick(), tick, "close does not advance or rewind");
        // 关闭之后世界仍然可读：关掉一个窗口不该毁掉会话。
        assert!(session.state().has_world());
    }

    // ------------------------------------------------------------------ 背压

    #[test]
    fn a_request_over_budget_reports_backpressure_and_owes_the_rest() {
        let mut session = running();
        session.set_tick_budget(budget(3));
        let outcomes = session.advance(5).expect("a cut-short call still succeeds");
        assert_eq!(outcomes.len(), 3);
        assert!(session.is_backpressured());
        assert_eq!(session.state(), SessionState::Running);
        assert_eq!(
            session.backpressure(),
            Some(Backpressure {
                requested: 5,
                applied: 3,
                deferred: 2,
                next_tick: Tick::new(4),
                budget: 3,
            })
        );
        assert_eq!(
            session.tick(),
            Tick::new(3),
            "the world stands where the budget stopped"
        );
    }

    #[test]
    fn backpressure_accepts_the_retry_of_the_pending_tick() {
        let mut session = running();
        session.set_tick_budget(budget(4));
        let first = session.advance(6).expect("cut short after four");
        let pressure = session.backpressure().expect("a receipt");
        assert_eq!(pressure.deferred, 2);
        assert_eq!(pressure.next_tick, Tick::new(5));

        // 重试正好从回执所说的位置开始；没有 tick 被跳过，也没有 tick 被跑两次，
        // 因此两次调用产出的 tick 序列是连续的。
        let second = session.advance(pressure.deferred).expect("the retry runs");
        assert_eq!(second.len(), 2);
        assert_eq!(second[0].tick, pressure.next_tick);
        assert_eq!(second[1].tick, pressure.next_tick.checked_next().unwrap());
        let ticks: Vec<u64> = first
            .iter()
            .chain(second.iter())
            .map(|outcome| outcome.tick.get())
            .collect();
        assert_eq!(ticks, vec![1, 2, 3, 4, 5, 6]);

        assert!(!session.is_backpressured(), "the debt was paid");
        assert_eq!(session.backpressure(), None);
        assert_eq!(session.tick(), Tick::new(6));
    }

    #[test]
    fn a_request_inside_the_budget_never_reports_backpressure() {
        let mut session = running();
        session.set_tick_budget(budget(4));
        let outcomes = session.advance(4).expect("exactly the budget");
        assert_eq!(outcomes.len(), 4);
        assert!(!session.is_backpressured());
    }

    #[test]
    fn a_zero_tick_request_runs_nothing_and_keeps_the_world() {
        let mut session = running();
        let hash = Fingerprint::of(session.world());
        let outcomes = session.advance(0).expect("zero ticks is a legal request");
        assert!(outcomes.is_empty());
        assert_eq!(session.tick(), Tick::ZERO);
        assert_eq!(Fingerprint::of(session.world()), hash);
        assert!(!session.is_backpressured());
    }

    #[test]
    fn a_pause_drops_the_backpressure_debt() {
        let mut session = running();
        session.set_tick_budget(budget(2));
        session.advance(5).expect("cut short after two");
        assert!(session.is_backpressured());
        session.pause().expect("Running -> Paused");
        assert_eq!(session.backpressure(), None);
        assert!(!session.is_backpressured());
        assert_eq!(session.tick(), Tick::new(2));
        session.resume().expect("Paused -> Running");
        assert!(
            !session.is_backpressured(),
            "resume does not resurrect the debt"
        );
        let outcomes = session.advance(1).expect("one tick");
        assert_eq!(outcomes[0].tick, Tick::new(3));
    }

    #[test]
    fn a_tick_error_keeps_the_session_running_at_the_failed_tick() {
        let mut at_max = WorldState::default();
        at_max.meta.world_id = world_id();
        at_max.meta.tick = Tick::MAX;
        let mut session = WorldSession::new(at_max, registry(), NoopSink);
        session.start().expect("Ready -> Running");
        session.set_tick_budget(budget(2));
        let error = session
            .advance(2)
            .expect_err("the tick cannot go past the maximum");
        assert!(matches!(error, SessionError::Tick { .. }), "{error}");
        assert_eq!(session.state(), SessionState::Running);
        assert_eq!(session.tick(), Tick::MAX);
        assert!(!session.is_backpressured());
    }

    // ------------------------------------------------------------------ 重放

    #[test]
    fn a_long_run_replays_across_daily_retention_boundaries() {
        let mut session = chatty();
        session.advance(2_400).expect("2,400 ticks");
        let report = session.replay_to(Tick::new(2_400)).expect("replay");
        assert_eq!(report.ticks_compared, 2_400);
        assert!(report.first_divergence.is_none());
    }

    /// 一次调用在非日边界停下，不能成为裁剪点。
    ///
    /// R66 的 3 年 one-shot 在 tick 10,000 撞到调用预算；旧实现会在调用末尾
    /// 再裁一次，把 trace 的 tick 10,000 记成“已裁剪”，而 `replay_to` 只在
    /// 日边界和 target 裁剪，于是同一进程的第二次仿真在 tick 10,000 分叉。
    #[test]
    fn a_call_boundary_is_not_a_retention_boundary() {
        let mut session = chatty();
        session.set_tick_budget(budget(1_005));
        session
            .advance(1_005)
            .expect("the first call stops at its budget");
        session
            .advance(10)
            .expect("the second call crosses the old boundary");
        let report = session.replay_to(Tick::new(1_015)).expect("replay");
        assert_eq!(report.ticks_compared, 1_015);
        assert!(report.first_divergence.is_none());
    }

    #[test]
    fn replay_reproduces_every_tick_it_recorded() {
        let mut session = running();
        session.advance(6).expect("six ticks");
        let live = Fingerprint::of(session.world());
        let report = session.replay_to(Tick::new(6)).expect("the replay matches");
        assert_eq!(
            report,
            ReplayReport {
                baseline_tick: Tick::ZERO,
                target_tick: Tick::new(6),
                ticks_compared: 6,
                first_divergence: None,
                final_hash: live,
                final_revision: Revision::new(6),
            }
        );

        // 前缀也能重放，且它的最终哈希是该前缀的哈希，而不是实时状态的哈希。
        session.advance(2).expect("two more ticks");
        let prefix = session.replay_to(Tick::new(3)).expect("a prefix replays");
        assert_eq!(prefix.ticks_compared, 3);
        assert_ne!(prefix.final_hash, live);
        assert_eq!(prefix.final_revision, Revision::new(3));

        // 重放基线本身不比较任何东西，并返回基线哈希。
        let baseline = session.replay_to(Tick::ZERO).expect("the baseline replays");
        assert_eq!(baseline.ticks_compared, 0);
        assert_eq!(baseline.final_hash, Fingerprint::of(&world()));
    }

    #[test]
    fn replay_refuses_a_target_outside_the_verifiable_window() {
        let mut session = running();
        session.advance(3).expect("three ticks");
        let error = session
            .replay_to(Tick::new(4))
            .expect_err("the live world is at three");
        match error {
            SessionError::ReplayOutOfRange {
                target,
                earliest,
                latest,
            } => {
                assert_eq!(target, Tick::new(4));
                assert_eq!(earliest, Tick::ZERO);
                assert_eq!(latest, Tick::new(3));
            }
            other => panic!("expected ReplayOutOfRange, got {other:?}"),
        }
    }

    #[test]
    fn a_corrupted_trace_is_reported_as_a_divergence_at_its_tick() {
        // `tests/session_persistence.rs` 里伪造保存测试的单元级双胞胎：
        // 重放比较的是已记录的指纹，所以一条不再描述该次运行的轨迹项
        // 就是一条点名 tick 的硬错误。（集成测试通过保存端口污染 *输入*；
        // 这一条直接污染记录，那需要私有访问权限，
        // 因此留在这里。）
        let mut session = running();
        session.advance(5).expect("five ticks");
        let hacked = Fingerprint::new([0xab; 32]);
        session.trace[2].hash = hacked;

        let mut probe = world();
        let registry = registry();
        for _ in 0..3 {
            advance_once(&mut probe, &registry).expect("the probe advances");
        }
        let actual = Fingerprint::of(&probe);

        let error = session
            .replay_to(Tick::new(5))
            .expect_err("the trace was corrupted");
        match error {
            SessionError::ReplayDiverged { divergence } => {
                assert_eq!(
                    divergence,
                    Divergence {
                        tick: Tick::new(3),
                        expected: hacked,
                        actual,
                    }
                );
            }
            other => panic!("expected ReplayDiverged, got {other:?}"),
        }
        // 那次偏离没有损坏会话。
        assert_eq!(session.state(), SessionState::Running);
        assert_eq!(session.tick(), Tick::new(5));
    }

    #[test]
    fn a_revision_that_does_not_match_is_a_divergence_too() {
        let mut session = running();
        session.advance(4).expect("four ticks");
        session.trace[1].revision = Revision::new(99);
        let error = session
            .replay_to(Tick::new(4))
            .expect_err("the revision was corrupted");
        match error {
            SessionError::ReplayDiverged { divergence } => {
                assert_eq!(divergence.tick, Tick::new(2));
            }
            other => panic!("expected ReplayDiverged, got {other:?}"),
        }
    }

    // ------------------------------------------------------------------ 边界

    /// 规则 1：`world-sim` 不拥有时钟、文件系统和数据库，它的清单（manifest）
    /// 也没有声明这些。会话唯一的 IO 是它收到的 `SaveSink`，其他测试用
    /// 内存假实现演练它，从不用真实文件。
    #[test]
    fn world_sim_does_not_touch_the_clock_the_filesystem_or_a_database() {
        // 用 `concat!` 拼出来，好让这条测试自己的源码无法满足那次扫描。
        let forbidden = [
            concat!("std", "::fs"),
            concat!("std", "::net"),
            concat!("std", "::env"),
            concat!("std", "::process"),
            concat!("std", "::time"),
            concat!("In", "stant::now"),
            concat!("System", "Time"),
            concat!("thread", "::sleep"),
            concat!("rus", "qlite"),
            concat!("sq", "lite"),
            concat!("tok", "io"),
        ];
        let sources = [
            ("src/session.rs", include_str!("session.rs")),
            ("src/tick.rs", include_str!("tick.rs")),
            ("src/state.rs", include_str!("state.rs")),
            ("src/projection.rs", include_str!("projection.rs")),
        ];
        for (path, source) in sources {
            for needle in forbidden {
                assert!(
                    !source.contains(needle),
                    "{path} must not contain `{needle}`: world-sim has no clock, no network, no \
                     filesystem and no database"
                );
            }
        }
        let manifest = include_str!("../Cargo.toml");
        for needle in [
            concat!("tok", "io"),
            concat!("rus", "qlite"),
            concat!("req", "west"),
            concat!("tau", "ri"),
        ] {
            assert!(
                !manifest.contains(needle),
                "world-sim must not depend on `{needle}`"
            );
        }
    }
}
