//! 命令裁决台账：把“这条命令当时被如何裁决”从会话内存搬到磁盘。
//!
//! R60 只让同一个 `command_id` 在重启后**被拒绝**，不返回第一次的结果；本模块补的是
//! 结果的持久表示。台账记录与命令日志一一对应，但只存裁决，不存 `ChangeSet`：
//! 世界状态仍由快照承载，台账只回答“重启后同一条命令应该返回什么”。
//!
//! 记录只携带 `CommandEnvelope` 与一个封闭的 [`CommandDecision`]。它不进入世界状态，
//! 也不参与 `state_hash`；解码时 `CommandEnvelope` 自己的 schema 校验仍会执行。

use serde::{Deserialize, Serialize};

use crate::{CommandEnvelope, CommandId, Tick};

/// 一条命令的持久裁决。
///
/// `Accepted` 记下裁决 tick（落地在下一个 tick），`Rejected` 记下稳定拒绝码与可读说明。
/// 拒绝码以文本保存，因为台账格式不依赖 `world-sim` 的常量模块；回读时由会话映射回
/// 静态码。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandDecision {
    /// 命令已排队，将在 `decided_at_tick` 的下一个 tick 落地。
    Accepted {
        /// 命令种类标签。
        kind: String,
        /// 裁决发生的 tick。
        decided_at_tick: Tick,
    },
    /// 命令被拒绝，世界没有改变。
    Rejected {
        /// 稳定的机器可读码。
        code: String,
        /// 供日志使用的人类可读说明。
        detail: String,
    },
}

impl CommandDecision {
    /// 这条裁决是否为接受。
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted { .. })
    }

    /// 这条裁决是否为拒绝。
    #[must_use]
    pub const fn is_rejected(&self) -> bool {
        matches!(self, Self::Rejected { .. })
    }
}

/// 一条命令与它的裁决。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandDecisionRecord {
    /// 当时提交的信封，原样保存。
    pub command: CommandEnvelope,
    /// 当时的裁决。
    pub decision: CommandDecision,
}

impl CommandDecisionRecord {
    /// 用信封与裁决构造一条记录。
    #[must_use]
    pub const fn new(command: CommandEnvelope, decision: CommandDecision) -> Self {
        Self { command, decision }
    }

    /// 这条记录的命令 id。
    #[must_use]
    pub const fn command_id(&self) -> &CommandId {
        self.command.command_id()
    }
}
