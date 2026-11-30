//! 本 crate 的每一次失败、每一条被忽略的消息都经由这两个值类型报告。
//!
//! [`McpError`] 是本 crate 唯一的错误类型，且刻意收得很窄：要么 *spec* 在任何东西启动之前就被
//! 拒绝（[`McpError::InvalidSpec`]），要么连接在封闭集合 [`WireCode`] 所命名的某个点上
//! 失败（[`McpError::Wire`]）。没有第三种情况，因此调用方总能从变体判断
//! 「进程到底启没启动过？」。
//!
//! [`Notice`] 用来记录一次非致命的传输事件 —— 一条游离回复、一条本客户端拒绝的服务器
//! 请求、一条没人监听的服务器通知 —— *而不*把它变成
//! 错误。这类事件不得让健康的连接失败，但也不得凭空消失：
//! 一条游离回复恰恰就是服务器有 bug 的模样，而丢掉它的审计记录
//! 毫无用处。

use std::fmt;

use crate::spec::SpecError;
use crate::wire::WireCode;

/// 本 crate 可以拒绝去做的一切。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpError {
    /// [`ServerSpec`](crate::ServerSpec) 违反了某条规则，没有 spawn 任何进程。
    InvalidSpec(SpecError),
    /// 连接失败，阶段与原因由该代码命名。
    ///
    /// `detail` 是自由文本，篇幅由调用方的日志约束；`code` 是封闭的那部分。
    Wire {
        /// 封闭代码。这是程序唯一应当据以分支的部分。
        code: WireCode,
        /// 供人阅读的说明，服务器自己发过消息时也包含在内。
        detail: String,
    },
}

impl McpError {
    /// 构造一次传输层失败。
    pub fn wire(code: WireCode, detail: impl Into<String>) -> Self {
        Self::Wire {
            code,
            detail: detail.into(),
        }
    }

    /// 封闭代码；spec 从未产生连接时为 `None`。
    pub fn code(&self) -> Option<WireCode> {
        match self {
            Self::InvalidSpec(_) => None,
            Self::Wire { code, .. } => Some(*code),
        }
    }

    /// 自由文本细节。
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::InvalidSpec(_) => None,
            Self::Wire { detail, .. } => Some(detail),
        }
    }

    /// 该失败是否意味着连接已经终结（与之相对的是：一条消息被拒绝，而管道仍可用）。
    pub fn ends_connection(&self) -> bool {
        match self {
            Self::InvalidSpec(_) => true,
            Self::Wire { code, .. } => code.ends_connection(),
        }
    }
}

impl fmt::Display for McpError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSpec(error) => write!(formatter, "invalid spec: {error}"),
            Self::Wire { code, detail } => write!(formatter, "{code}: {detail}"),
        }
    }
}

impl std::error::Error for McpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidSpec(error) => Some(error),
            Self::Wire { .. } => None,
        }
    }
}

impl From<SpecError> for McpError {
    fn from(error: SpecError) -> Self {
        Self::InvalidSpec(error)
    }
}

/// 连接已处理并越过的一次非致命事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    code: WireCode,
    detail: String,
}

impl Notice {
    /// 构造一条通知。
    pub fn new(code: WireCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    /// 封闭代码。
    pub fn code(&self) -> WireCode {
        self.code
    }

    /// 供人阅读的说明。
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for Notice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.detail)
    }
}

#[cfg(test)]
mod tests {
    use super::{McpError, Notice};
    use crate::spec::SpecError;
    use crate::wire::WireCode;

    #[test]
    fn an_invalid_spec_carries_no_wire_code() {
        let error = McpError::from(SpecError::InvalidHost);
        assert_eq!(error.code(), None);
        assert_eq!(error.detail(), None);
        assert!(error.ends_connection());
        assert_eq!(error.to_string(), "invalid spec: invalid_host");
        assert!(std::error::Error::source(&error).is_some());
    }

    #[test]
    fn a_wire_failure_reports_its_code_and_detail() {
        let error = McpError::wire(WireCode::CallTimeout, "waited 30s");
        assert_eq!(error.code(), Some(WireCode::CallTimeout));
        assert_eq!(error.detail(), Some("waited 30s"));
        assert_eq!(error.to_string(), "call_timeout: waited 30s");
        assert!(error.ends_connection());
        assert!(std::error::Error::source(&error).is_none());
    }

    #[test]
    fn only_the_three_message_level_codes_leave_the_connection_open() {
        let stray = McpError::wire(WireCode::UnknownResponseId, "id 9999");
        assert!(!stray.ends_connection());
        let unknown = McpError::wire(WireCode::UnknownMethod, "sampling/createMessage");
        assert!(!unknown.ends_connection());
        let refused = McpError::wire(
            WireCode::JsonRpcError,
            "tools/call failed with error -32602",
        );
        assert!(
            !refused.ends_connection(),
            "a tool that says no is not a broken pipe"
        );
    }

    #[test]
    fn a_notice_is_just_a_code_and_a_detail() {
        let notice = Notice::new(WireCode::UnknownMethod, "sampling/createMessage");
        assert_eq!(notice.code(), WireCode::UnknownMethod);
        assert_eq!(notice.detail(), "sampling/createMessage");
        assert_eq!(notice.to_string(), "unknown_method: sampling/createMessage");
    }
}
