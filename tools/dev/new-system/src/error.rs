//! Error type shared by every module.
//!
//! Exit-code contract (mirrors `boundary-check`):
//!
//! * `0` — the scaffold was planned/written as requested,
//! * `2` — refusal or bad usage: bad flag, bad name, duplicate system, path outside
//!   `crates/`, unknown stage. Nothing was written,
//! * `1` — unexpected I/O failure *after* a valid request (e.g. permission denied).
//!
//! A refused request never writes a partial file: every write happens only after the whole
//! plan has been validated.

use std::fmt;

/// Why the tool stopped. `Usage` is the tool refusing its input (exit 2); `Failure` is the
/// environment failing at something the input asked for (exit 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Usage,
    Failure,
}

#[derive(Debug, Clone)]
pub struct ToolError {
    kind: Kind,
    message: String,
}

impl ToolError {
    /// The request itself is wrong; the caller must fix the invocation. Exit code 2.
    pub fn usage(message: impl Into<String>) -> Self {
        ToolError {
            kind: Kind::Usage,
            message: message.into(),
        }
    }

    /// The request was valid but the environment refused it. Exit code 1.
    pub fn failure(message: impl Into<String>) -> Self {
        ToolError {
            kind: Kind::Failure,
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn exit_code(&self) -> i32 {
        match self.kind {
            Kind::Usage => 2,
            Kind::Failure => 1,
        }
    }

    /// Attach context to an I/O error without losing the operating-system message.
    pub fn io(context: impl fmt::Display, error: std::io::Error) -> Self {
        ToolError::failure(format!("{context}: {error}"))
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for ToolError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_errors_exit_2_and_failures_exit_1() {
        assert_eq!(ToolError::usage("bad flag").exit_code(), 2);
        assert_eq!(ToolError::failure("disk full").exit_code(), 1);
    }

    #[test]
    fn io_errors_keep_the_os_message() {
        let error = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied by test");
        let tool = ToolError::io("could not write x", error);
        assert_eq!(tool.exit_code(), 1);
        assert!(tool.message().contains("could not write x"), "{tool}");
        assert!(tool.message().contains("denied by test"), "{tool}");
    }
}
