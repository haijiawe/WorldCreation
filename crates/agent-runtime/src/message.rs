//! 会话记录：[`AgentSession`](crate::AgentSession)、[`AgentMessage`]、[`AgentRole`]、[`ToolCall`]。
//!
//! # 为什么工具输入以文本存储
//!
//! [`ToolCall::input_json`] 保存 agent 提议的原始 JSON *文本*，而不是解析后的
//! `serde_json::Value`。因此权威会话状态中永不含
//! `serde_json` 值树：`serde_json` 只在 dispatch 边界作为工具参数的解析器，
//! 所以那个 crate 的变更永远无法改变本 crate 视为真实
//! 历史的东西。解析发生在
//! [`AgentRuntime::call_tool`](crate::AgentRuntime::call_tool)，在 [`untrusted`](crate::untrusted)
//! 中的不可信输入检查已界定该文本之后。
//!
//! 消息是只追加的，永不编辑：改写历史会使每一个在其中
//! 计算出的 trace 哈希失效。

use core::fmt;

use serde::{Deserialize, Serialize};

/// 谁产出了这条消息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    /// 人类，或代人类行事的宿主。
    User,
    /// 模型。永不权威：它说的一切都是 proposal。
    Assistant,
    /// 一条工具结果，由运行时在一次获准调用之后追加。
    Tool,
}

impl AgentRole {
    /// 用于追踪详情的稳定小写名。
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

/// agent 提议的一次工具调用，以文本记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    /// agent 请求的工具名。在 dispatch 时对照注册表解析，
    /// 从不被信任为存在。
    pub tool: String,
    /// 提议的参数，作为原始 JSON 文本。
    ///
    /// 不是 `serde_json::Value`：见模块文档。文本在真正被解析之前
    /// 已校验（长度与嵌套有界、schema 匹配）。
    pub input_json: String,
}

impl ToolCall {
    /// 记录一次提议的调用。
    #[must_use]
    pub fn new(tool: impl Into<String>, input_json: impl Into<String>) -> Self {
        Self {
            tool: tool.into(),
            input_json: input_json.into(),
        }
    }
}

/// 会话中的一条消息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMessage {
    /// 在会话中的位置，从 0 开始，每条消息递增一。
    pub sequence: u64,
    /// 谁产出了这条消息。
    pub role: AgentRole,
    /// 消息正文，至多 [`MAX_MESSAGE_BYTES`] 字节的 UTF-8。
    pub text: String,
    /// 提议的工具调用，当该消息是 proposal 而非散文时。
    pub tool_call: Option<ToolCall>,
}

impl AgentMessage {
    /// 构建一条消息。序号分配是会话的职责而不是调用方的，所以
    /// 这个构造器不接收序号，这里的值是会话稍后替换的占位符。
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

/// 单条消息正文的最大长度，以字节计。
///
/// 契约把它固定为 64 KiB。它界定一个会话在内存中能钉住多少，以及
/// 单条 trace 条目能变得多大。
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
        // 文本逐字节回显，包括空白：记录是一份抄本，
        // 而不是规范化文档。
        assert!(recorded.input_json.contains(":"));
    }
}
