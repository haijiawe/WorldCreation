//! The exit-code contract and the single error type every module returns.
//!
//! Contract §5.4 rule 6 and the task brief agree on `0` and disagree on the edge between
//! `1` and `2`, so this crate splits the two failure kinds explicitly and documents the
//! split in one place:
//!
//! * [`Exit::Contradiction`] (`1`) — the command *ran*: it reached the kernel, the save
//!   index or the projection layer, and what came back contradicts what was expected
//!   (replay divergence, a payload that does not hash to its recorded digest, a corrupt
//!   snapshot, an illegal state transition). Contract §5.4 rule 6 lists exactly these.
//! * [`Exit::Usage`] (`2`) — the command could not run at all: unusable arguments, an
//!   unknown archetype or view, a directory that is not a `worldctl` world, or an I/O
//!   failure while creating/reading the world directory. This is the task brief's
//!   "unusable arguments or I/O failure".

use std::fmt;

/// The process exit code for one invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// `0`: the command ran and its result is what was expected.
    Success = 0,
    /// `1`: the command ran, but the result contradicts expectation.
    Contradiction = 1,
    /// `2`: the invocation could not be carried out (bad arguments or I/O failure).
    Usage = 2,
}

impl Exit {
    /// The numeric process exit code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }
}

impl fmt::Display for Exit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.code())
    }
}

/// Why an invocation stopped, together with the exit code it must exit with.
///
/// The message is written to stderr by [`crate::run`] with a `worldctl: ` prefix; it is
/// never written to stdout, which is reserved for results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    exit: Exit,
    message: String,
}

impl ToolError {
    /// The invocation itself is wrong (bad flag, unknown archetype, missing `--to`).
    #[must_use]
    pub fn usage(message: impl Into<String>) -> Self {
        Self {
            exit: Exit::Usage,
            message: message.into(),
        }
    }

    /// The command ran and its result contradicts expectation.
    #[must_use]
    pub fn contradiction(message: impl Into<String>) -> Self {
        Self {
            exit: Exit::Contradiction,
            message: message.into(),
        }
    }

    /// A filesystem/OS failure: the invocation was well-formed but the environment refused
    /// it. Exit code `2`, per the task brief's "I/O failure".
    #[must_use]
    pub fn io(context: impl fmt::Display, source: &std::io::Error) -> Self {
        Self {
            exit: Exit::Usage,
            message: format!("{context}: {source}"),
        }
    }

    /// The exit code this failure must produce.
    #[must_use]
    pub const fn exit(&self) -> Exit {
        self.exit
    }

    /// The human-readable diagnostic (stderr).
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ToolError {}
