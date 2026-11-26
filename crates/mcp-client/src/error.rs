//! The two value types every failure and every ignored message is reported through.
//!
//! [`McpError`] is the single error type of this crate. It is deliberately narrow: either the
//! *spec* was refused before anything was started ([`McpError::InvalidSpec`]) or the connection
//! failed at a point the closed [`WireCode`] set names ([`McpError::Wire`]). There is no third
//! case, so a caller can always decide "was a process started?" from the variant.
//!
//! [`Notice`] is how a non-fatal transport event — a stray reply, a server request this client
//! refuses, a server notification nobody listens to — is recorded *without* turning into an
//! error. Those events must not fail a healthy connection, but they must not vanish either: a
//! stray reply is exactly what a bug in a server looks like, and an audit trail that drops it is
//! useless.

use std::fmt;

use crate::spec::SpecError;
use crate::wire::WireCode;

/// Everything this crate can refuse to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpError {
    /// The [`ServerSpec`](crate::ServerSpec) broke a rule; nothing was spawned.
    InvalidSpec(SpecError),
    /// The connection failed, at the stage and for the reason the code names.
    ///
    /// `detail` is free-form and bounded by the caller's log; `code` is the closed part.
    Wire {
        /// The closed code. This is the only part a program should branch on.
        code: WireCode,
        /// A human-readable account, including the server's own message when it sent one.
        detail: String,
    },
}

impl McpError {
    /// Builds a wire failure.
    pub fn wire(code: WireCode, detail: impl Into<String>) -> Self {
        Self::Wire {
            code,
            detail: detail.into(),
        }
    }

    /// The closed code, or `None` when the spec never produced a connection.
    pub fn code(&self) -> Option<WireCode> {
        match self {
            Self::InvalidSpec(_) => None,
            Self::Wire { code, .. } => Some(*code),
        }
    }

    /// The free-form detail.
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::InvalidSpec(_) => None,
            Self::Wire { detail, .. } => Some(detail),
        }
    }

    /// Whether this failure means the connection is finished (as opposed to one message being
    /// refused while the pipe stays usable).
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

/// A non-fatal event the connection handled and moved past.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    code: WireCode,
    detail: String,
}

impl Notice {
    /// Builds a notice.
    pub fn new(code: WireCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    /// The closed code.
    pub fn code(&self) -> WireCode {
        self.code
    }

    /// The human-readable account.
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
