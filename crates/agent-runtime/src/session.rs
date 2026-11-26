//! Session identity and the append-only session record.
//!
//! A session is the unit of everything the runtime bounds: one conversation, one budget, one
//! approval ledger, one slice of the trace. Closing it revokes all three — there is no "reopen".

use core::fmt;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::error::AgentError;
use crate::message::{AgentMessage, MAX_MESSAGE_BYTES};

/// Maximum length of a session id in bytes.
pub const MAX_SESSION_ID_LEN: usize = 64;

/// A validated session identifier.
///
/// # Invariants
///
/// Non-empty, at most [`MAX_SESSION_ID_LEN`] bytes, and only `[A-Za-z0-9_-]`. The restricted
/// alphabet is not cosmetic: ids reach log lines, trace detail strings and (in later slices)
/// file names, so allowing `/`, `.`, spaces or control characters there would be a path and
/// log-injection surface. Validation happens in [`AgentSessionId::try_new`]; there is no
/// unchecked constructor.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgentSessionId(String);

impl AgentSessionId {
    /// Validate and wrap a session id.
    ///
    /// # Errors
    ///
    /// [`AgentError::InvalidSessionId`] when the id is empty, longer than
    /// [`MAX_SESSION_ID_LEN`], or contains a byte outside `[A-Za-z0-9_-]`.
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

    /// The id text.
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

/// One conversation with one agent, and the record of everything that happened in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSession {
    /// The session's validated id.
    pub id: AgentSessionId,
    /// The tick at which the session was opened.
    pub opened_at_tick: Tick,
    /// The tick at which it was closed, once closed. `None` while open.
    pub closed_at_tick: Option<Tick>,
    /// The transcript, append-only, in sequence order.
    pub messages: Vec<AgentMessage>,
    /// The sequence number the next appended message will receive.
    pub next_sequence: u64,
}

impl AgentSession {
    /// Open a session. Only the runtime should call this; it also records the trace event.
    pub(crate) fn open(id: AgentSessionId, opened_at_tick: Tick) -> Self {
        Self {
            id,
            opened_at_tick,
            closed_at_tick: None,
            messages: Vec::new(),
            next_sequence: 0,
        }
    }

    /// Whether the session is closed. A closed session accepts nothing.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed_at_tick.is_some()
    }

    /// Append a message and return the sequence number it received.
    ///
    /// Sequences are gapless by construction: the value comes from `next_sequence`, which only
    /// this method advances. A gap would make "message 7 is missing" indistinguishable from
    /// "message 7 was never written", which defeats the audit trail.
    ///
    /// # Errors
    ///
    /// [`AgentError::SessionClosed`] when the session is closed, and
    /// [`AgentError::MessageTooLong`] when `text` exceeds [`MAX_MESSAGE_BYTES`].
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

    /// Close the session at `tick`.
    ///
    /// # Errors
    ///
    /// [`AgentError::SessionClosed`] when it is already closed: closing twice would leave two
    /// "closed" events with different ticks and no way to tell which one counts.
    pub fn close(&mut self, tick: Tick) -> Result<(), AgentError> {
        if self.is_closed() {
            return Err(AgentError::SessionClosed(self.id.clone()));
        }
        self.closed_at_tick = Some(tick);
        Ok(())
    }

    /// The sequence numbers present in the transcript, as a set, for gap detection.
    ///
    /// Exposed so a test (or a later auditor) can assert the record is gapless without
    /// re-implementing the rule.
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
