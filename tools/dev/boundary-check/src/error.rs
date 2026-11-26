//! One error type for "the checker could not run".
//!
//! A [`ToolError`] is *not* a violation. It means the tool is unable to decide
//! (missing rules file, malformed rules, no cargo, unreadable source), and the
//! CLI maps it to exit code 2. Never to 0: a check that could not run must fail
//! the gate.

use std::fmt;

#[derive(Debug, Clone)]
pub struct ToolError {
    message: String,
}

impl ToolError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ToolError {}

impl From<std::io::Error> for ToolError {
    fn from(error: std::io::Error) -> Self {
        Self::new(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_errors_become_tool_errors() {
        let io = std::io::Error::new(std::io::ErrorKind::NotFound, "nope");
        let tool: ToolError = io.into();
        assert!(tool.message().contains("nope"));
    }
}
