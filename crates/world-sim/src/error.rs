//! 模拟内核抛出的错误类型。
//!
//! 每个错误都指明产生它的系统、聚合、实体与字段，因此
//! 失败的 tick 无需回放世界就能诊断。这里不读取
//! 时钟、不触碰文件系统、也不依赖平台 API。

use world_domain::{DomainError, EntityId, Revision, Stage, StateLens, SystemId, Tick};
use world_rng::RngError;

/// 中止整个 tick 的失败。
///
/// [`crate::tick::advance_once`] 会把这些全部转换为“世界未能
/// 推进”：调用方的 [`crate::state::WorldState`] 保持原样不动。
#[derive(Debug, thiserror::Error)]
pub enum SimError {
    /// 某系统在规划其变更时失败。
    #[error(transparent)]
    System(#[from] SystemError),
    /// 一次变更集校验失败或无法落地。
    #[error(transparent)]
    Apply(#[from] ApplyError),
    /// 逻辑时钟没有下一个 tick。
    #[error("cannot advance past tick {tick}: the logical clock is exhausted")]
    TickOverflow {
        /// 无法推进的那个 tick。
        tick: Tick,
    },
    /// 版本计数器没有下一个值。
    #[error("cannot advance past revision {revision}: the revision counter is exhausted")]
    RevisionOverflow {
        /// 无法推进的那个版本。
        revision: Revision,
    },
}

/// 某个系统 `run` 实现内部的失败。
///
/// 内核从不在系统错误上 panic：它会中止该 tick，并把该值返回给
/// 驱动层，驱动层可以记录它，并在下一个墙钟预算重试。
#[derive(Debug, thiserror::Error)]
pub enum SystemError {
    /// 该系统自身的逻辑否定了它观测到的状态。
    #[error("system {system} failed: {detail}")]
    Failed {
        /// 失败的系统。
        system: SystemId,
        /// 人类可读的说明。
        detail: String,
    },
    /// 某条随机流拒绝了抽取（已耗尽或区间为空）。
    #[error("system {system} could not derive randomness")]
    Rng {
        /// 失败的系统。
        system: SystemId,
        /// 底层 RNG 失败。
        #[source]
        source: RngError,
    },
    /// 该系统构造了内核连校验都不愿校验的变更。
    #[error("system {system} produced an invalid change: {detail}")]
    InvalidChange {
        /// 失败的系统。
        system: SystemId,
        /// 人类可读的说明。
        detail: String,
    },
}

/// 某注册表拒绝了交给它的系统。
///
/// 注册表每进程只构建一次，因此这些错误是编程错误
/// 而不是运行时状况。
#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    /// 两个系统声明了同一个 [`SystemId`]。
    #[error("system id {id} is registered more than once")]
    DuplicateSystemId {
        /// 被重复的 id。
        id: SystemId,
    },
    /// 某个描述符违反了 `world-domain` 不变量（例如某个 lens 在 `reads` 中
    /// 被列了两次）。
    #[error("system {id} has an invalid descriptor: {source}")]
    InvalidDescriptor {
        /// 描述符非法的那个系统。
        id: SystemId,
        /// 领域层的拒绝。
        #[source]
        source: DomainError,
    },
    /// 一个 `parallel_safe` 系统与其同阶段另一系统在某个状态 lens 上冲突。
    ///
    /// 同一系统的 `reads` 与 `writes` 中都出现某个 lens 是合法的
    /// （读-改-写）；本错误针对的是并行调度器可能同时运行的
    /// 两个*不同*系统。声明 `parallel_safe: false` 的系统
    /// 可以自由冲突，这正是该标志的含义。
    #[error(
        "parallel-safe system {id} conflicts with stage {stage} peer {peer} on state lens '{lens}'"
    )]
    ParallelUnsafe {
        /// 违规的 `parallel_safe` 系统。
        id: SystemId,
        /// 两个系统共同运行的阶段。
        stage: Stage,
        /// 该阶段中卷入冲突的另一个系统。
        peer: SystemId,
        /// 两个系统存在分歧的那个 lens。
        lens: StateLens,
    },
    /// 某系统声明了永远不会运行的节奏。
    #[error("system {id} declares a zero-tick cadence")]
    ZeroCadence {
        /// 违规的系统。
        id: SystemId,
    },
}

/// 一次变更集在应用任何部分之前被拒绝。
///
/// [`crate::applier::apply`] 会先校验整个集合，因此收到这些错误之一
/// 意味着世界状态与进入时逐字节相同。
#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    /// 某个变更指向了本状态中不存在的实体。
    #[error("mutation targets unknown {aggregate} {id}")]
    UnknownEntity {
        /// 被搜索的聚合族，例如 `"being"`。
        aggregate: &'static str,
        /// 缺失的实体。
        id: EntityId,
    },
    /// 某个变更写入了字段接受范围之外的值。
    #[error("mutation sets {field} of {aggregate} {id} to {value}, outside {min}..={max}")]
    ValueOutOfRange {
        /// 正被写入的聚合族。
        aggregate: &'static str,
        /// 正被写入的实体。
        id: EntityId,
        /// 字段名。
        field: &'static str,
        /// 被拒绝的值。
        value: i64,
        /// 含端点的下界。
        min: i64,
        /// 含端点的上界。
        max: i64,
    },
    /// 一条文明法不满足自身的约束（R47）。
    ///
    /// 与 [`Self::ValueOutOfRange`] 分开，是因为法律不属于任何实体：
    /// 拿一个编造的实体 id 去报错会让诊断更难读。
    #[error("civil law sets {field} to {value}, which the law does not allow")]
    CivilLawOutOfRange {
        /// 字段名。
        field: &'static str,
        /// 被拒绝的值。
        value: i64,
    },
    /// 同一变更集里的两个变更写入同一实体的同一字段。
    #[error("change set writes {field} of {aggregate} {id} more than once")]
    DuplicateWrite {
        /// 正被写入的聚合族。
        aggregate: &'static str,
        /// 正被写入的实体。
        id: EntityId,
        /// 字段名。
        field: &'static str,
    },
    /// 某个变更会留下指向空处的引用。
    #[error("mutation sets {field} of {aggregate} {id} to {target}, which does not exist")]
    DanglingReference {
        /// 正被写入的聚合族。
        aggregate: &'static str,
        /// 正被写入的实体。
        id: EntityId,
        /// 引用所在字段。
        field: &'static str,
        /// 不存在的目标。
        target: EntityId,
    },
    /// 一个 `SetLastRun` 变更指向的不是正在应用的系统。
    #[error("system {found} tried to record a run for system {expected}")]
    UnexpectedSystem {
        /// applier 正在为其应用的系统。
        expected: SystemId,
        /// 变更所指向的系统。
        found: SystemId,
    },
    /// 一个 `SetLastRun` 变更携带的 tick 不是正在应用的 tick。
    #[error("mutation records tick {found} while applying tick {expected}")]
    TickMismatch {
        /// 正在应用的 tick。
        expected: Tick,
        /// 变更所指向的 tick。
        found: Tick,
    },
    /// 叙事序号已耗尽。
    #[error("the event sequence has no next value: history is full")]
    EventSequenceOverflow,
    /// 追加的事件格式非法（标识符或 payload 被 `world-domain` 拒绝）。
    #[error("the appended event is invalid: {detail}")]
    InvalidEvent {
        /// 人类可读的说明。
        detail: String,
    },
    /// 某个变更写入了一个存在但已不再存活的实体。
    ///
    /// 这刻意与 [`ApplyError::UnknownEntity`] 区分：死亡的
    /// being 仍在 `Society.beings` 中（该映射只增不减，因此 id
    /// 永不复用），而“行在那里但你不能写”与“没有这一行”
    /// 是不同的诊断。
    #[error("mutation targets dead {aggregate} {id}")]
    NotAlive {
        /// 正被写入的聚合族。
        aggregate: &'static str,
        /// 存在但已死亡的实体。
        id: EntityId,
    },
}
