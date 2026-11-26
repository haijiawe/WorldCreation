//! The conversation record: [`AgentSession`](crate::AgentSession), [`AgentMessage`], [`AgentRole`], [`ToolCall`].
//!
//! # Why the tool input is stored as text
//!
//! [`ToolCall::input_json`] holds the raw JSON *text* the agent proposed, not a parsed
//! `serde_json::Value`. The authoritative session state therefore never contains a
//! `serde_json` value tree: `serde_json` is a parser for tool arguments at the dispatch
//! boundary only, so a change in that crate can never change what this crate considers true
//! history. Parsing happens in
//! [`AgentRuntime::call_tool`](crate::AgentRuntime::call_tool), after the untrusted-input
//! checks in [`untrusted`](crate::untrusted) have bounded the text.
//!
//! A message is append-only and never edited: rewriting history would invalidate every trace
//! hash computed over it.

use core::fmt;

use serde::{Deserialize, Serialize};

/// Who produced a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    /// The human, or the host acting for the human.
    User,
    /// The model. Never authoritative: everything it says is a proposal.
    Assistant,
    /// A tool result, appended by the runtime after a permitted call.
    Tool,
}

impl AgentRole {
    /// The stable lowercase name used in trace details.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
        }
    }
}

impl fmt::Display for AgentRole {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A tool invocation proposed by the agent, recorded as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    /// The tool name the agent asked for. Resolved against the registry at dispatch, never
    /// trusted to exist.
    pub tool: String,
    /// The proposed arguments as raw JSON text.
    ///
    /// Not a `serde_json::Value`: see the module docs. The text is validated (length and
    /// nesting bounded, schema matched) before it is ever parsed.
    pub input_json: String,
}

impl ToolCall {
    /// Record a proposed call.
    #[must_use]
    pub fn new(tool: impl Into<String>, input_json: impl Into<String>) -> Self {
        Self {
            tool: tool.into(),
            input_json: input_json.into(),
        }
    }
}

/// One message in a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMessage {
    /// Position in the session, starting at 0 and increasing by one per message.
    pub sequence: u64,
    /// Who produced the message.
    pub role: AgentRole,
    /// The message body, at most [`MAX_MESSAGE_BYTES`] bytes of UTF-8.
    pub text: String,
    /// The proposed tool call, when the message is a proposal rather than prose.
    pub tool_call: Option<ToolCall>,
}

impl AgentMessage {
    /// Build a message. Sequence assignment is the session's job, not the caller's, so this
    /// constructor takes no sequence and the value here is a placeholder the session
    /// overwrites.
    #[must_use]
    pub fn new(role: AgentRole, text: impl Into<String>, tool_call: Option<ToolCall>) -> Self {
        Self {
            sequence: u64::MAX,
            role,
            text: text.into(),
            tool_call,
        }
    }
}

/// Maximum length of one message body, in bytes.
///
/// The contract fixes this at 64 KiB. It bounds how much one session can pin in memory and how
/// large a single trace entry can become.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_names_are_stable_and_lowercase() {
        assert_eq!(AgentRole::User.as_str(), "user");
        assert_eq!(AgentRole::Assistant.as_str(), "assistant");
        assert_eq!(AgentRole::Tool.as_str(), "tool");
        assert_eq!(AgentRole::Tool.to_string(), "tool");
    }

    #[test]
    fn role_serde_round_trips_as_snake_case() {
        let text = serde_json::to_string(&AgentRole::Assistant).expect("serialize");
        assert_eq!(text, "\"assistant\"");
        let back: AgentRole = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back, AgentRole::Assistant);
    }

    #[test]
    fn message_keeps_raw_json_text_not_a_value_tree() {
        let call = ToolCall::new("spawn_entity", r#"{"kind":"tree","at":[1,2]}"#);
        let message = AgentMessage::new(AgentRole::Assistant, "let me try", Some(call));
        let recorded = message.tool_call.expect("call present");
        assert_eq!(recorded.input_json, r#"{"kind":"tree","at":[1,2]}"#);
        // The text is echoed byte for byte, including whitespace: the record is a transcript,
        // not a normalised document.
        assert!(recorded.input_json.contains(":"));
    }
}
