//! 策略裁决及其拒绝码。
//!
//! [`Decision`] 是运行时在工具运行*之前*对一次拟议调用所得出的结论；
//! 它经由 [`ToolOutcome`](crate::ToolOutcome) 交回，因此调用方可以用同一类型
//! 记录“允许”与“因某原因拒绝”。它是一个 enum 而非 `bool` 是刻意的：
//! 拒绝必须携带原因，否则 trace 条目与 UI 都只能从侧信道
//! 重建理由。
//!
//! [`DenyCode`] 是契约 §4 的封闭、冻结集合。七个变体，不多不少；
//! 测试钉住数量与拼写，好让日后的重构无法悄悄退掉一个。

use core::fmt;

/// 运行时对一次拟议工具调用所作的决定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// 所有门禁都通过，调用可以运行。
    Allow,
    /// 某道门禁拒绝了调用。工具未被调用。
    Deny {
        /// 哪道门禁拒绝，用 [`DenyCode`] 的封闭词表。
        code: DenyCode,
        /// 原因，写给阅读 trace 的操作者的文字。
        reason: String,
    },
}

impl Decision {
    /// 放行的裁决。
    #[must_use]
    pub const fn allow() -> Self {
        Self::Allow
    }

    /// 带拒绝码与原因的拒绝。
    #[must_use]
    pub fn deny(code: DenyCode, reason: impl Into<String>) -> Self {
        Self::Deny {
            code,
            reason: reason.into(),
        }
    }

    /// 调用是否可以运行。
    #[must_use]
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow)
    }

    /// 被拒绝时的拒绝码。
    #[must_use]
    pub const fn code(&self) -> Option<DenyCode> {
        match self {
            Self::Allow => None,
            Self::Deny { code, .. } => Some(*code),
        }
    }

    /// 被拒绝时的拒绝原因。
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Allow => None,
            Self::Deny { reason, .. } => Some(reason),
        }
    }
}

impl fmt::Display for Decision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Allow => formatter.write_str("allow"),
            Self::Deny { code, reason } => write!(formatter, "deny({code}): {reason}"),
        }
    }
}

/// 一次调用为何被拒。契约 §4 的冻结词表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DenyCode {
    /// 没有以该名字注册的工具。该名字来自 agent，不可信。
    UnknownTool,
    /// 一次写世界的调用到达时没有当前有效的批准。
    NotApproved,
    /// 该工具不在 allowlist 中，或会话未知或已关闭。
    AclDenied,
    /// 该会话的调用或写入预算已用尽。
    BudgetExceeded,
    /// 参数不是合法 JSON，或不满足工具的 JSON Schema。
    SchemaInvalid,
    /// 参数中包含过长的字符串，或超过嵌套深度限制。
    UntrustedInput,
    /// 该工具写世界，而 ACL 根本不允许世界写入。
    WorldWriteForbidden,
}

impl DenyCode {
    /// 每个变体，按契约 §4 的顺序。
    ///
    /// 保持为数据，好让测试断言集合恰好是七个、且没有两个共享
    /// spelling.
    pub const ALL: [Self; 7] = [
        Self::UnknownTool,
        Self::NotApproved,
        Self::AclDenied,
        Self::BudgetExceeded,
        Self::SchemaInvalid,
        Self::UntrustedInput,
        Self::WorldWriteForbidden,
    ];

    /// 用于 trace 详情与诊断的稳定小写名。
    ///
    /// 这个字符串是审计格式的一部分：改动它就会改动每一个
    /// 包含拒绝的 trace 哈希，因此它被视为冻结。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownTool => "unknown_tool",
            Self::NotApproved => "not_approved",
            Self::AclDenied => "acl_denied",
            Self::BudgetExceeded => "budget_exceeded",
            Self::SchemaInvalid => "schema_invalid",
            Self::UntrustedInput => "untrusted_input",
            Self::WorldWriteForbidden => "world_write_forbidden",
        }
    }
}

impl fmt::Display for DenyCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_exactly_seven_denial_codes_with_unique_names() {
        assert_eq!(DenyCode::ALL.len(), 7, "contract §4 fixes seven codes");
        let names: std::collections::BTreeSet<&'static str> =
            DenyCode::ALL.iter().map(|code| code.as_str()).collect();
        assert_eq!(names.len(), 7, "two codes share a spelling");
        for name in &names {
            assert!(
                name.bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
                "{name} is not lower_snake_case"
            );
        }
    }

    #[test]
    fn an_added_or_removed_variant_breaks_this_exhaustive_match() {
        // 刻意穷举且没有通配分支：这是编译期的那一半，
        // "`DenyCode` 不许少变体". Adding a variant fails to compile here, and the length
        // 上面的断言在运行期失败。
        fn name(code: DenyCode) -> &'static str {
            match code {
                DenyCode::UnknownTool => "unknown_tool",
                DenyCode::NotApproved => "not_approved",
                DenyCode::AclDenied => "acl_denied",
                DenyCode::BudgetExceeded => "budget_exceeded",
                DenyCode::SchemaInvalid => "schema_invalid",
                DenyCode::UntrustedInput => "untrusted_input",
                DenyCode::WorldWriteForbidden => "world_write_forbidden",
            }
        }
        for code in DenyCode::ALL {
            assert_eq!(name(code), code.as_str());
        }
    }

    #[test]
    fn decisions_report_code_and_reason_only_when_denied() {
        let allow = Decision::allow();
        assert!(allow.is_allowed());
        assert_eq!(allow.code(), None);
        assert_eq!(allow.reason(), None);
        assert_eq!(allow.to_string(), "allow");

        let deny = Decision::deny(DenyCode::AclDenied, "tool not in allowlist");
        assert!(!deny.is_allowed());
        assert_eq!(deny.code(), Some(DenyCode::AclDenied));
        assert_eq!(deny.reason(), Some("tool not in allowlist"));
        assert_eq!(deny.to_string(), "deny(acl_denied): tool not in allowlist");
    }
}
