//! 运行期自身 API 引发的错误，以及工具返回的错误类型。
//!
//! 这里刻意建模两件不同的事：
//!
//! * [`AgentError`] 是*调用方*错误：宿主传入了坏的 session id、重复注册了某个工具，
//!   或试图向已关闭的会话追加内容。它不是策略拒绝，也不得
//!   被报告成策略拒绝——混淆两者会让宿主的 bug 看起来像安全事件。
//! * [`ToolError`] 是 [`AgentTool`](crate::AgentTool) 实现运行了
//!   但失败时返回的东西。该调用已被允许，因此预算已被消耗；失败会被
//!   记录，而不是被悄悄丢弃。
//!
//! 策略拒绝*不是*错误：它们是由 [`ToolOutcome`](crate::ToolOutcome) 携带的
//! [`Decision::Deny`](crate::Decision) 值，并且总是与一条
//! [`TraceKind::ToolDenied`](crate::TraceKind) 事件配对。把它们变成错误会招来基于 `?` 的
//! 错误吞没，而那正是审计轨迹丢失条目的方式。

use core::fmt;

use world_domain::Tick;

use crate::session::AgentSessionId;

/// 运行期 API 的调用方侧失败。
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AgentError {
    /// session id 为空、过长，或使用了 `[A-Za-z0-9_-]` 之外的字符。
    #[error("invalid session id {id:?}: {reason}")]
    InvalidSessionId {
        /// 被拒绝的 id 文本。
        id: String,
        /// 它被拒绝的原因，按日志行口吻措辞。
        reason: &'static str,
    },

    /// 同一 id 调用了两次
    /// [`AgentRuntime::open_session`](crate::AgentRuntime::open_session)。id 不可复用：复用会让两条不同的审计轨迹相撞。
    #[error("session {0} is already open")]
    SessionAlreadyOpen(AgentSessionId),

    /// 该 id 从未被打开过。
    #[error("unknown session: {0}")]
    UnknownSession(AgentSessionId),

    /// 会话已关闭；它不再接受任何消息或工具调用。
    #[error("session {0} is closed")]
    SessionClosed(AgentSessionId),

    /// 两个工具以同一个 `ToolSpec::name` 注册。
    #[error("duplicate tool name: {0}")]
    DuplicateTool(&'static str),

    /// 某个 [`ToolSpec`](crate::ToolSpec) 未通过启动校验：schema 文本有误、
    /// 名称不是 snake_case，或有 `writes_world` 却没有 `requires_approval`。
    #[error("invalid tool spec {tool:?}: {reason}")]
    InvalidToolSpec {
        /// 违规的工具名，为启动日志回显。
        tool: &'static str,
        /// 该 spec 被拒绝的原因。
        reason: String,
    },

    /// 一条消息超过了 64 KiB 的限制，该限制防止单个会话占住内存。
    #[error("message text is {len} bytes, over the {max}-byte limit")]
    MessageTooLong {
        /// 实际字节长度。
        len: usize,
        /// 强制执行的限制。
        max: usize,
    },

    /// 一个 approval 被提交给了
    /// [`call_tool`](crate::AgentRuntime::call_tool)，而它从未经
    /// [`grant_approval`](crate::AgentRuntime::grant_approval).
    ///
    /// 这正是 `docs/08-security-capabilities.md` §5 指出的失败模式：模型输出中
    /// 声称已批准的文字并不是批准。只有运行期自身的授予路径
    /// 才会创建一个。
    #[error("approval for {tool:?} was not granted through this runtime")]
    UnregisteredApproval {
        /// 该未注册 approval 所点名的工具。
        tool: &'static str,
    },

    /// 创建 approval 时 `granted_at_tick >= expires_at_tick`，即授予时它
    /// 就已经过期。
    #[error("approval window is empty: granted at tick {granted}, expires at tick {expires}")]
    EmptyApprovalWindow {
        /// 授予 tick。
        granted: Tick,
        /// 并不在其之后到期的那个截止 tick。
        expires: Tick,
    },
}

/// 工具运行了但失败了。
///
/// 该码是稳定、低基数的字符串，因此日志与看板可以按失败分组
/// 而无需解析散文（`"invalid_input"`、`"world_rejected"`、`"unavailable"`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    code: &'static str,
    message: String,
}

impl ToolError {
    /// 由稳定码与人类可读消息构建工具错误。
    #[must_use]
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// 稳定的错误码。
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.code
    }

    /// 人类可读的消息。
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ToolError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_error_display_names_the_offending_id() {
        let error = AgentError::InvalidSessionId {
            id: "bad id".to_owned(),
            reason: "contains a space",
        };
        let text = error.to_string();
        assert!(text.contains("bad id"), "{text}");
        assert!(text.contains("contains a space"), "{text}");
    }

    #[test]
    fn tool_error_display_leads_with_the_code() {
        let error = ToolError::new("invalid_input", "target entity does not exist");
        assert_eq!(error.code(), "invalid_input");
        assert_eq!(error.message(), "target entity does not exist");
        assert_eq!(
            error.to_string(),
            "invalid_input: target entity does not exist"
        );
    }

    #[test]
    fn tool_error_is_comparable_for_test_assertions() {
        assert_eq!(
            ToolError::new("x", "y"),
            ToolError::new("x", "y"),
            "equal code and message must compare equal"
        );
        assert_ne!(ToolError::new("x", "y"), ToolError::new("z", "y"));
    }
}
