//! 领域词汇表共用的构造与校验失败类型。

use crate::{EntityKind, Revision, StateLens, Tick};

/// [`crate::EntityId`] 为何不是合法标识符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidEntityIdReason {
    /// 计数器 0 被保留：id 总是从 1 开始，以便把零值字段与真实实体区分开。
    /// 真实实体。
    ZeroCounter,
    /// 种类位段里是本构建不认识的编码。
    UnknownKind {
        /// id 中原始的种类编码。
        code: u8,
    },
    /// 计数器超出 120 位计数器字段的容量。
    CounterTooLarge {
        /// 被拒绝的计数器值。
        counter: u128,
    },
}

impl core::fmt::Display for InvalidEntityIdReason {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ZeroCounter => formatter.write_str("counter must not be zero"),
            Self::UnknownKind { code } => write!(formatter, "unknown entity kind code {code}"),
            Self::CounterTooLarge { counter } => {
                write!(formatter, "counter {counter} exceeds the 120-bit id space")
            }
        }
    }
}

/// 领域构造或校验失败。
///
/// 所有失败都是显式的：构造函数不会静默地裁剪、舍入或修复输入。
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DomainError {
    /// 浮点值是 NaN 或无穷大，不能进入权威状态。
    #[error("non-finite float {value} must not enter authoritative state")]
    NonFiniteFloat {
        /// 被拒绝的值。
        value: f64,
    },

    /// 量化尺度为零或负数。
    #[error("quantisation scale {scale} must be a positive integer")]
    InvalidScale {
        /// 被拒绝的尺度。
        scale: i64,
    },

    /// 量化后的值超出了目标定长单位的表示范围。
    #[error("value {value} is out of range for {unit} and cannot be quantised")]
    OutOfRange {
        /// 被拒绝的（已舍入）值。
        value: f64,
        /// 人类可读的目标单位，仅用于诊断。
        unit: &'static str,
    },

    /// 载荷声明了本构建未实现的 schema 版本。
    #[error("unsupported schema version {found}; this build supports {supported}")]
    UnsupportedSchemaVersion {
        /// 载荷中发现的版本。
        found: u32,
        /// 本构建实现的版本。
        supported: u32,
    },

    /// 实体 id 字段不满足冻结的位布局。
    #[error("invalid entity id {raw:#034x}: {reason}")]
    InvalidEntityId {
        /// 被拒绝的原始标识符。
        raw: u128,
        /// 标识符无效的原因。
        reason: InvalidEntityIdReason,
    },

    /// 外部提供的标识符校验失败。
    #[error("invalid {field}: {reason}")]
    InvalidIdentifier {
        /// 标识符种类，仅用于诊断。
        field: &'static str,
        /// 标识符无效的原因。
        reason: &'static str,
    },

    /// 节拍间隔为零 tick 没有意义。
    #[error("cadence interval must be at least one tick")]
    ZeroCadenceInterval,

    /// 系统描述符重复列出了同一个状态透镜。
    #[error("system descriptor lists state lens '{lens}' twice in {list}")]
    DuplicateLens {
        /// 重复的状态透镜。
        lens: StateLens,
        /// 哪个声明列表包含了重复项。
        list: &'static str,
    },

    /// 提案声称在其基准 tick 之前就已过期。
    #[error("proposal expires at tick {expires} but is based on tick {base}")]
    ProposalExpiresBeforeBase {
        /// 提案的基准 tick。
        base: Tick,
        /// 声明的过期 tick。
        expires: Tick,
    },

    /// 试图让修订号回退。
    #[error("revision must increase monotonically: current {current}, requested {target}")]
    RevisionRegression {
        /// 当前修订号。
        current: Revision,
        /// 请求的修订号。
        target: Revision,
    },

    /// 恢复出的分配器计数器超出 id 空间。
    #[error("allocator counter {counter} for kind '{kind}' exceeds the 120-bit id space")]
    AllocatorCounterTooLarge {
        /// 被拒绝的计数器。
        counter: u128,
        /// 计数器被拒绝的种类。
        kind: EntityKind,
    },

    /// 提案载荷与冻结的线格式布局不匹配。
    ///
    /// 载荷来自不可信的模型输出，因此任何偏差都一律拒绝：
    /// 部分解析的载荷会被当作格式完好的数据一样存储并重放；
    /// 所以不能只解析一半。
    #[error("invalid proposal payload: {defect}")]
    InvalidPayload {
        /// 具体错在哪里。
        defect: PayloadDefect,
    },
}

/// 提案载荷为何被拒绝。
///
/// 每个变体刻意实现 `Copy`：[`DomainError`] 是纯数据枚举，这一点
/// 不只是风格，而是承载了功能约束。`Cadence::every` 返回 `Result<_, DomainError>`，
/// 并在 `const` 上下文里被匹配（`crates/world-sim/src/systems/resource_system.rs`），
/// 这要求错误类型没有析构器。若给任何 [`DomainError`] 变体加上
/// 自有的 `String` 字段，所有针对它的 `const` 匹配都会以 `E0493` 失败，因此
/// 请用编码和数字来诊断，而不要依赖格式化后的文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PayloadDefect {
    /// 字节长度与冻结的布局不一致。
    #[error("expected {expected} payload bytes, found {found}")]
    WrongLength {
        /// 布局规定的长度。
        expected: usize,
        /// 实际提供的长度。
        found: usize,
    },
    /// 首字节声明了本构建无法读取的 schema 版本。
    #[error("payload schema {found} is not supported (this build reads {expected})")]
    UnsupportedSchema {
        /// 载荷中发现的版本。
        found: u8,
        /// 本构建理解的版本。
        expected: u8,
    },
    /// 末字节声明了未注册的意图。
    #[error("intent code {code} is not registered")]
    UnknownIntent {
        /// 未注册的编码。
        code: u8,
    },
    /// 字段值超出该载荷允许的范围。
    #[error("payload field {field} = {found} is out of range")]
    ValueOutOfRange {
        /// 被拒绝的字段名，仅用于诊断。
        field: &'static str,
        /// 实际提供的值。
        found: i64,
    },
}
