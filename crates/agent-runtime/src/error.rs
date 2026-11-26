//! Errors raised by the runtime's own API, and the error type tools return.
//!
//! Two different things are modelled here on purpose:
//!
//! * [`AgentError`] is a *caller* error: the host passed a bad session id, registered a tool
//!   twice, or tried to append to a closed session. It is not a policy denial and must not be
//!   reported as one — mixing the two would let a bug in the host look like a security event.
//! * [`ToolError`] is what a [`AgentTool`](crate::AgentTool) implementation returns when it ran
//!   but failed. The call was permitted and the budget was therefore consumed; the failure is
//!   recorded, not silently dropped.
//!
//! Policy denials are *not* errors: they are [`Decision::Deny`](crate::Decision) values carried
//! by [`ToolOutcome`](crate::ToolOutcome) and always paired with a
//! [`TraceKind::ToolDenied`](crate::TraceKind) event. Making them errors would invite `?`-based
//! error swallowing, which is exactly how an audit trail loses entries.

use core::fmt;

use world_domain::Tick;

use crate::session::AgentSessionId;

/// A caller-side failure of the runtime API.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AgentError {
    /// A session id was empty, too long, or used a character outside `[A-Za-z0-9_-]`.
    #[error("invalid session id {id:?}: {reason}")]
    InvalidSessionId {
        /// The rejected id text.
        id: String,
        /// Why it was rejected, phrased for a log line.
        reason: &'static str,
    },

    /// [`AgentRuntime::open_session`](crate::AgentRuntime::open_session) was called twice for
    /// one id. Ids are not reusable: reusing one would make two distinct audit trails collide.
    #[error("session {0} is already open")]
    SessionAlreadyOpen(AgentSessionId),

    /// The id was never opened.
    #[error("unknown session: {0}")]
    UnknownSession(AgentSessionId),

    /// The session was closed; it accepts no further messages or tool calls.
    #[error("session {0} is closed")]
    SessionClosed(AgentSessionId),

    /// Two tools were registered under the same `ToolSpec::name`.
    #[error("duplicate tool name: {0}")]
    DuplicateTool(&'static str),

    /// A [`ToolSpec`](crate::ToolSpec) failed startup validation: bad schema text, a
    /// non-snake_case name, or `writes_world` without `requires_approval`.
    #[error("invalid tool spec {tool:?}: {reason}")]
    InvalidToolSpec {
        /// The offending tool name, echoed for the startup log.
        tool: &'static str,
        /// Why the spec was rejected.
        reason: String,
    },

    /// A message exceeded the 64 KiB limit that keeps one session from pinning memory.
    #[error("message text is {len} bytes, over the {max}-byte limit")]
    MessageTooLong {
        /// Actual length in bytes.
        len: usize,
        /// The enforced limit.
        max: usize,
    },

    /// An approval was presented to
    /// [`call_tool`](crate::AgentRuntime::call_tool) that was never granted through
    /// [`grant_approval`](crate::AgentRuntime::grant_approval).
    ///
    /// This is the failure mode `docs/08-security-capabilities.md` §5 calls out: text in a
    /// model output that claims approval is not approval. Only the runtime's own grant path
    /// creates one.
    #[error("approval for {tool:?} was not granted through this runtime")]
    UnregisteredApproval {
        /// The tool named by the unregistered approval.
        tool: &'static str,
    },

    /// An approval was created with `granted_at_tick >= expires_at_tick`, i.e. it was already
    /// expired when granted.
    #[error("approval window is empty: granted at tick {granted}, expires at tick {expires}")]
    EmptyApprovalWindow {
        /// The grant tick.
        granted: Tick,
        /// The expiry tick that does not lie after it.
        expires: Tick,
    },
}

/// A tool ran but failed.
///
/// The code is a stable, low-cardinality string so logs and dashboards can group failures
/// without parsing prose (`"invalid_input"`, `"world_rejected"`, `"unavailable"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    code: &'static str,
    message: String,
}

impl ToolError {
    /// Build a tool error from a stable code and a human-readable message.
    #[must_use]
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// The stable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable message.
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
