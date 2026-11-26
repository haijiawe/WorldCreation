//! Exit codes and the error type for everything that stops a run before it starts.
//!
//! Contract §4.9 freezes three codes:
//!
//! * `0` — a measurement was taken and no request failed;
//! * `1` — a measurement was taken, but at least one request failed (the report
//!   is still handed back, that is the point of running it on a sick channel);
//! * `2` — nothing was measured because the invocation or the environment was
//!   wrong.
//!
//! [`Exit`] names all three. [`ToolError`] only ever carries the last one: a run
//! that reached the request stage produces a [`crate::report::Report`] instead of
//! an error, even when every single request failed.

use std::fmt;

/// The process exit codes, frozen by contract §4.9.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exit {
    /// A measurement was taken and nothing failed.
    Success,
    /// A measurement was taken and at least one request failed.
    RequestsFailed,
    /// Nothing was measured: the arguments or the environment were unusable.
    UsageOrEnvironment,
}

impl Exit {
    /// The numeric code the process returns.
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Success => 0,
            Self::RequestsFailed => 1,
            Self::UsageOrEnvironment => 2,
        }
    }
}

/// A failure that prevents a measurement from being taken at all (exit 2).
///
/// The message is written to stderr exactly once, prefixed with `model-probe: `,
/// and never to stdout: stdout carries results, stderr carries diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolError {
    /// The operator-facing sentence, already phrased as an instruction.
    message: String,
}

impl ToolError {
    /// A bad invocation: an unknown flag, a missing required option, `--requests 0`.
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// A usable invocation in an environment that cannot run it: no API key, no
    /// runtime, an unwritable `--out` directory.
    pub(crate) fn environment(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The exit code this error produces.
    pub(crate) const fn exit(&self) -> Exit {
        Exit::UsageOrEnvironment
    }

    /// The operator-facing message.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ToolError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_exit_codes_are_the_ones_the_contract_freezes() {
        assert_eq!(Exit::Success.code(), 0);
        assert_eq!(Exit::RequestsFailed.code(), 1);
        assert_eq!(Exit::UsageOrEnvironment.code(), 2);
    }

    #[test]
    fn an_error_is_always_a_usage_or_environment_failure() {
        assert_eq!(
            ToolError::usage("bad").exit(),
            Exit::UsageOrEnvironment,
            "a request failure is a report, never a ToolError"
        );
        assert_eq!(
            ToolError::environment("no key").exit(),
            Exit::UsageOrEnvironment
        );
        assert_eq!(ToolError::usage("bad").to_string(), "bad");
    }
}
