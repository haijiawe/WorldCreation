//! 会话身份与只追加的会话记录。
//!
//! 会话是运行时所界定的一切的单位：一段对话、一份预算、一份
//! 审批账本、一段 trace。关闭它即撤销这三者——不存在“重开”。

use core::fmt;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::error::AgentError;
use crate::message::{AgentMessage, MAX_MESSAGE_BYTES};

/// 会话 id 的最大字节长度。
pub const MAX_SESSION_ID_LEN: usize = 64;

/// 一个经过校验的会话标识符。
///
/// # 不变量
///
/// 非空、至多 [`MAX_SESSION_ID_LEN`] 字节，且只含 `[A-Za-z0-9_-]`。这个受限
/// 字母表并非装饰：id 会进入日志行、trace 详情字符串以及（在后续切片中）
/// 文件名，因此在其中放行 `/`、`.`、空格或控制字符会形成路径与
/// 日志注入面。校验发生在 [`AgentSessionId::try_new`]；不存在
/// 未校验的构造函数。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgentSessionId(String);

impl AgentSessionId {
    /// 校验并包装一个会话 id。
    ///
    /// # Errors
    ///
    /// 当 id 为空、长于
    /// [`MAX_SESSION_ID_LEN`]，或含有 `[A-Za-z0-9_-]` 之外的字节时返回 [`AgentError::InvalidSessionId`]。
    pub fn try_new(id: impl Into<String>) -> Result<Self, AgentError> {
        let id = id.into();
        if id.is_empty() {
            return Err(AgentError::InvalidSessionId {
                id,
                reason: "an id must not be empty",
            });
        }
        if id.len() > MAX_SESSION_ID_LEN {
            return Err(AgentError::InvalidSessionId {
                id,
                reason: "an id must be at most 64 bytes",
            });
        }
        if let Some(bad) = id
            .bytes()
            .find(|byte| !(byte.is_ascii_alphanumeric() || *byte == b'-' || *byte == b'_'))
        {
            let reason = if bad.is_ascii_control() {
                "an id must not contain control characters"
            } else {
                "an id may only contain ASCII letters, digits, '-' and '_'"
            };
            return Err(AgentError::InvalidSessionId { id, reason });
        }
        Ok(Self(id))
    }

    /// id 文本。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AgentSessionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for AgentSessionId {
    type Error = AgentError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::try_new(value)
    }
}

impl From<AgentSessionId> for String {
    fn from(id: AgentSessionId) -> Self {
        id.0
    }
}

/// 与一个 agent 的一段对话，以及其中发生的一切的记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSession {
    /// 会话经过校验的 id。
    pub id: AgentSessionId,
    /// 会话开启时的 tick。
    pub opened_at_tick: Tick,
    /// 会话关闭时的 tick（一旦关闭）。开启期间为 `None`。
    pub closed_at_tick: Option<Tick>,
    /// 对话记录，只追加，按序列顺序排列。
    pub messages: Vec<AgentMessage>,
    /// 下一条追加消息将获得的序列号。
    pub next_sequence: u64,
}

impl AgentSession {
    /// 开启一个会话。只应由运行时调用；它同时记录 trace 事件。
    pub(crate) fn open(id: AgentSessionId, opened_at_tick: Tick) -> Self {
        Self {
            id,
            opened_at_tick,
            closed_at_tick: None,
            messages: Vec::new(),
            next_sequence: 0,
        }
    }

    /// 会话是否已关闭。已关闭的会话不接受任何东西。
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed_at_tick.is_some()
    }

    /// 追加一条消息并返回它获得的序列号。
    ///
    /// 序列按构造无缺口：该值来自 `next_sequence`，只有
    /// 本方法会推进它。缺口会让“第 7 条消息缺失”与
    /// “第 7 条消息从未写入”无法区分，从而使审计轨迹失效。
    ///
    /// # Errors
    ///
    /// 会话已关闭时返回 [`AgentError::SessionClosed`]，
    /// `text` 超过 [`MAX_MESSAGE_BYTES`] 时返回 [`AgentError::MessageTooLong`]。
    pub fn append(
        &mut self,
        role: crate::message::AgentRole,
        text: impl Into<String>,
        tool_call: Option<crate::message::ToolCall>,
    ) -> Result<u64, AgentError> {
        if self.is_closed() {
            return Err(AgentError::SessionClosed(self.id.clone()));
        }
        let text = text.into();
        if text.len() > MAX_MESSAGE_BYTES {
            return Err(AgentError::MessageTooLong {
                len: text.len(),
                max: MAX_MESSAGE_BYTES,
            });
        }
        let sequence = self.next_sequence;
        let mut message = AgentMessage::new(role, text, tool_call);
        message.sequence = sequence;
        self.messages.push(message);
        self.next_sequence += 1;
        Ok(sequence)
    }

    /// 在 `tick` 时关闭会话。
    ///
    /// # Errors
    ///
    /// 会话已关闭时返回 [`AgentError::SessionClosed`]：关闭两次会留下两条
    /// tick 不同的“closed”事件，且无法判断哪一条才算数。
    pub fn close(&mut self, tick: Tick) -> Result<(), AgentError> {
        if self.is_closed() {
            return Err(AgentError::SessionClosed(self.id.clone()));
        }
        self.closed_at_tick = Some(tick);
        Ok(())
    }

    /// 对话记录中出现的序列号，作为集合，用于缺口检测。
    ///
    /// 公开出来，使测试（或日后的审计者）能断言记录无缺口，而无需
    /// 重新实现该规则。
    #[must_use]
    pub fn sequences(&self) -> BTreeSet<u64> {
        self.messages
            .iter()
            .map(|message| message.sequence)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::AgentRole;

    fn id(text: &str) -> AgentSessionId {
        AgentSessionId::try_new(text).expect("valid id")
    }

    #[test]
    fn session_id_accepts_the_documented_alphabet() {
        for text in ["a", "A1", "run_2026-11-16"] {
            let parsed = AgentSessionId::try_new(text).expect("accepted");
            assert_eq!(parsed.as_str(), text);
        }
        let longest = "x".repeat(MAX_SESSION_ID_LEN);
        let parsed = AgentSessionId::try_new(longest.clone()).expect("accepted at the limit");
        assert_eq!(parsed.as_str(), longest);
    }

    #[test]
    fn session_id_rejects_empty_too_long_and_foreign_characters() {
        for bad in [
            "",
            "with space",
            "slash/es",
            "dots.are",
            "new\nline",
            "ümlaut",
        ] {
            assert!(
                AgentSessionId::try_new(bad).is_err(),
                "{bad:?} must be rejected"
            );
        }
        let too_long = "x".repeat(MAX_SESSION_ID_LEN + 1);
        let error = AgentSessionId::try_new(too_long).expect_err("too long");
        assert!(matches!(error, AgentError::InvalidSessionId { .. }));
    }

    #[test]
    fn session_id_serde_round_trips_through_validation() {
        let text = serde_json::to_string(&id("run_1")).expect("serialize");
        assert_eq!(text, "\"run_1\"");
        let back: AgentSessionId = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back.as_str(), "run_1");

        let bad = serde_json::from_str::<AgentSessionId>("\"not valid\"");
        assert!(bad.is_err(), "deserialisation must run the same validation");
    }

    #[test]
    fn append_assigns_gapless_monotonic_sequences() {
        let mut session = AgentSession::open(id("run_1"), Tick::ZERO);
        for expected in 0..5u64 {
            let sequence = session
                .append(AgentRole::User, format!("message {expected}"), None)
                .expect("append");
            assert_eq!(sequence, expected);
        }
        assert_eq!(session.messages.len(), 5);
        assert_eq!(session.next_sequence, 5);
        assert_eq!(
            session.sequences(),
            (0..5u64).collect::<BTreeSet<_>>(),
            "no gaps allowed"
        );
    }

    #[test]
    fn append_rejects_text_over_the_limit_and_keeps_the_transcript_untouched() {
        let mut session = AgentSession::open(id("run_1"), Tick::ZERO);
        let oversized = "x".repeat(MAX_MESSAGE_BYTES + 1);
        let error = session
            .append(AgentRole::User, oversized, None)
            .expect_err("must reject");
        assert!(matches!(error, AgentError::MessageTooLong { .. }));
        assert!(
            session.messages.is_empty(),
            "a rejected append changes nothing"
        );
        assert_eq!(session.next_sequence, 0);
    }

    #[test]
    fn closing_twice_is_rejected_and_the_first_tick_is_kept() {
        let mut session = AgentSession::open(id("run_1"), Tick::ZERO);
        session.close(Tick::new(7)).expect("close");
        assert_eq!(session.closed_at_tick, Some(Tick::new(7)));
        assert!(session.is_closed());
        assert!(session.close(Tick::new(9)).is_err());
        assert_eq!(session.closed_at_tick, Some(Tick::new(7)));
        assert!(session.append(AgentRole::User, "late", None).is_err());
    }
}
