//! The policy verdict and its denial codes.
//!
//! [`Decision`] is what the runtime concludes about one proposed call *before* the tool runs;
//! it is handed back on [`ToolOutcome`](crate::ToolOutcome) so a caller can log "allowed" and
//! "denied for reason" with the same type. It is an enum rather than a `bool` on purpose: a
//! denial has to carry why, or the trace entry and the UI both end up reconstructing the
//! reason from side channels.
//!
//! [`DenyCode`] is the closed, frozen set from contract §4. Seven variants, no more, no fewer;
//! tests pin the count and the spelling so a later refactor cannot quietly retire one.

use core::fmt;

/// What the runtime decided about a proposed tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Every gate passed and the call may run.
    Allow,
    /// A gate refused the call. The tool was not invoked.
    Deny {
        /// Which gate refused, in the closed vocabulary of [`DenyCode`].
        code: DenyCode,
        /// Why, in words meant for an operator reading the trace.
        reason: String,
    },
}

impl Decision {
    /// The permissive verdict.
    #[must_use]
    pub const fn allow() -> Self {
        Self::Allow
    }

    /// A denial with a code and a reason.
    #[must_use]
    pub fn deny(code: DenyCode, reason: impl Into<String>) -> Self {
        Self::Deny {
            code,
            reason: reason.into(),
        }
    }

    /// Whether the call may run.
    #[must_use]
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow)
    }

    /// The denial code, when denied.
    #[must_use]
    pub const fn code(&self) -> Option<DenyCode> {
        match self {
            Self::Allow => None,
            Self::Deny { code, .. } => Some(*code),
        }
    }

    /// The denial reason, when denied.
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

/// Why a call was refused. The frozen vocabulary from contract §4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DenyCode {
    /// No tool with that name is registered. The name came from the agent and is untrusted.
    UnknownTool,
    /// A world-writing call arrived without a currently valid approval.
    NotApproved,
    /// The tool is not in the allowlist, or the session is unknown or closed.
    AclDenied,
    /// The session's call or write budget is spent.
    BudgetExceeded,
    /// The arguments are not valid JSON, or do not satisfy the tool's JSON Schema.
    SchemaInvalid,
    /// The arguments contain an over-long string or exceed the nesting depth limit.
    UntrustedInput,
    /// The tool writes the world and the ACL does not permit world writes at all.
    WorldWriteForbidden,
}

impl DenyCode {
    /// Every variant, in the order of contract §4.
    ///
    /// Kept as data so tests can assert the set is exactly seven and that no two share a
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

    /// The stable lowercase name used in trace details and diagnostics.
    ///
    /// This string is part of the audit format: changing it changes every trace hash that
    /// contains a denial, so it is treated as frozen.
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
        // Deliberately exhaustive and without a wildcard arm: this is the compile-time half of
        // "`DenyCode` 不许少变体". Adding a variant fails to compile here, and the length
        // assertion above fails at run time.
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
