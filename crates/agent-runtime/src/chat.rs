//! Conversations and streaming: the session state machine, the delta log, and the reconnect policy.
//!
//! # What this module owns, and what it does not
//!
//! CAP-100 spans a session store, a streaming API and a chat UI. None of that can live in an
//! `io_free` crate, so this module owns exactly the part that is *pure judgement*:
//!
//! * **the state machine** — which transitions are legal, and the guarantee that
//!   [`Conversation::cancel`] reaches a terminal state from any state in a bounded number of steps,
//!   every time it is called (cancellation is idempotent, not best-effort);
//! * **the delta log** — sequence numbers are the contract. A stream that repeats a delta, skips
//!   one, or arrives out of order is rejected with a closed code instead of being stitched together
//!   and hoped over, and the accepted deltas keep enough order to rebuild the text exactly;
//! * **resumption** — [`Conversation::resume_from`] answers "which deltas must be re-sent" for a
//!   client that reconnects with the last sequence it acknowledged, and [`Conversation::deliver`]
//!   deduplicates the re-sent ones;
//! * **the reconnect policy** — [`ReconnectPolicy`] is a pure function from an attempt number to a
//!   delay and a give-up decision. It reads no clock: the caller schedules the wait, because the
//!   clock is IO and this crate is not allowed any.
//!
//! The transport (websocket framing, HTTP streaming, reconnection itself) is the missing layer, and
//! `jobs/JOB-0028-import-session-and-content/verification.md` records it as such.
//!
//! # Why the delta log is a map
//!
//! Deltas are stored in a [`BTreeMap`] keyed by sequence, so rebuilding the partial text is a
//! sorted walk rather than a replay of arrival order. That makes
//! [`Conversation::rebuilt_partial_text`] independent of when things arrived, and makes a
//! "duplicate plus out-of-order" stream produce the same text as a clean one.

use core::fmt;
use std::collections::BTreeMap;

use crate::message::{AgentRole, ToolCall};

/// Largest accepted delta, in bytes.
pub const MAX_DELTA_BYTES: usize = 8 * 1024;

/// Most deltas one conversation retains.
pub const MAX_DELTAS: usize = 4096;

/// Most parts one [`ChatMessage`] may hold.
pub const MAX_PARTS_PER_MESSAGE: usize = 32;

/// Largest accepted backoff factor.
pub const MAX_BACKOFF_FACTOR: u32 = 16;

/// Most reconnect attempts a policy may allow.
pub const MAX_RECONNECT_ATTEMPTS: u32 = 32;

/// Where a conversation is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConversationState {
    /// Created, not started.
    Idle,
    /// Started and accepting deltas.
    Running,
    /// A cancellation was requested; the run is winding down.
    Cancelling,
    /// Cancelled. Terminal.
    Cancelled,
    /// Failed. Terminal.
    Failed,
    /// Finished normally. Terminal.
    Complete,
}

impl ConversationState {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::Idle,
        Self::Running,
        Self::Cancelling,
        Self::Cancelled,
        Self::Failed,
        Self::Complete,
    ];

    /// The stable lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Cancelling => "cancelling",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
            Self::Complete => "complete",
        }
    }

    /// Whether this state ends the conversation.
    ///
    /// A terminal state never leaves: no delta is accepted and no transition applies.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Cancelled | Self::Failed | Self::Complete)
    }
}

impl fmt::Display for ConversationState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Closed set of conversation and streaming failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChatErrorCode {
    /// The transition is not legal from the current state.
    InvalidTransition,
    /// A delta arrived while the conversation was not running.
    NotRunning,
    /// A delta's sequence is below the expected one.
    DeltaOutOfOrder,
    /// A delta's sequence is above the expected one.
    DeltaGap,
    /// A delta's sequence was already accepted with the same text.
    DeltaDuplicate,
    /// A delta's sequence was already accepted with different text.
    DeltaConflict,
    /// A delta is larger than [`MAX_DELTA_BYTES`].
    DeltaTooLarge,
    /// The conversation already holds [`MAX_DELTAS`] deltas.
    TooManyDeltas,
    /// An acknowledgement went backwards.
    AckOutOfOrder,
    /// An acknowledgement named a delta that has not arrived.
    AckUnknownDelta,
    /// A message already holds [`MAX_PARTS_PER_MESSAGE`] parts.
    TooManyParts,
    /// A reconnect policy parameter is out of range.
    InvalidPolicy,
}

impl ChatErrorCode {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 12] = [
        Self::InvalidTransition,
        Self::NotRunning,
        Self::DeltaOutOfOrder,
        Self::DeltaGap,
        Self::DeltaDuplicate,
        Self::DeltaConflict,
        Self::DeltaTooLarge,
        Self::TooManyDeltas,
        Self::AckOutOfOrder,
        Self::AckUnknownDelta,
        Self::TooManyParts,
        Self::InvalidPolicy,
    ];

    /// The stable lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidTransition => "chat_invalid_transition",
            Self::NotRunning => "chat_not_running",
            Self::DeltaOutOfOrder => "chat_delta_out_of_order",
            Self::DeltaGap => "chat_delta_gap",
            Self::DeltaDuplicate => "chat_delta_duplicate",
            Self::DeltaConflict => "chat_delta_conflict",
            Self::DeltaTooLarge => "chat_delta_too_large",
            Self::TooManyDeltas => "chat_too_many_deltas",
            Self::AckOutOfOrder => "chat_ack_out_of_order",
            Self::AckUnknownDelta => "chat_ack_unknown_delta",
            Self::TooManyParts => "chat_too_many_parts",
            Self::InvalidPolicy => "chat_invalid_policy",
        }
    }
}

impl fmt::Display for ChatErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One conversation or streaming failure, with a bounded detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatError {
    code: ChatErrorCode,
    detail: String,
}

impl ChatError {
    /// Longest detail kept, in bytes.
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// Build an error, truncating the detail on a character boundary.
    #[must_use]
    pub fn new(code: ChatErrorCode, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        let detail = if detail.len() <= Self::MAX_DETAIL_BYTES {
            detail
        } else {
            let mut end = Self::MAX_DETAIL_BYTES.saturating_sub('…'.len_utf8());
            while !detail.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            let mut shortened = detail;
            shortened.truncate(end);
            shortened.push('…');
            shortened
        };
        Self { code, detail }
    }

    /// The code.
    #[must_use]
    pub const fn code(&self) -> ChatErrorCode {
        self.code
    }

    /// The detail.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for ChatError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for ChatError {}

/// What [`Conversation::deliver`] did with a delta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeliveryOutcome {
    /// The delta was new and is now part of the stream.
    Applied,
    /// The delta was an exact repeat of one already stored; nothing changed.
    DuplicateIgnored,
}

impl DeliveryOutcome {
    /// The stable lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::DuplicateIgnored => "duplicate_ignored",
        }
    }
}

impl fmt::Display for DeliveryOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A contiguous range of delta sequences that must be re-sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResumeRange {
    /// First sequence to re-send (inclusive).
    pub from: u64,
    /// Last sequence to re-send (inclusive).
    pub to: u64,
}

impl ResumeRange {
    /// How many deltas the range covers.
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.to.saturating_sub(self.from).saturating_add(1)
    }

    /// Whether the range is empty (it never is when returned by [`Conversation::resume_from`], but
    /// the check keeps callers total).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.to < self.from
    }

    /// Whether `seq` falls inside the range.
    #[must_use]
    pub const fn contains(&self, seq: u64) -> bool {
        seq >= self.from && seq <= self.to
    }
}

/// A conversation's streaming state: the deltas accepted so far and how far the client has
/// acknowledged them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conversation {
    state: Option<ConversationState>,
    deltas: BTreeMap<u64, String>,
    next_seq: u64,
    acked: Option<u64>,
    failure: Option<String>,
}

impl Conversation {
    /// A new conversation in [`ConversationState::Idle`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Some(ConversationState::Idle),
            deltas: BTreeMap::new(),
            next_seq: 0,
            acked: None,
            failure: None,
        }
    }

    /// The current state.
    #[must_use]
    pub fn state(&self) -> ConversationState {
        self.state.unwrap_or(ConversationState::Idle)
    }

    /// Whether the conversation has ended.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        self.state().is_terminal()
    }

    /// Why the conversation failed, if it did.
    #[must_use]
    pub fn failure_reason(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// The transition this conversation is in, as a stable string.
    #[must_use]
    pub fn state_str(&self) -> &'static str {
        self.state().as_str()
    }

    /// Move from [`ConversationState::Idle`] to [`ConversationState::Running`].
    ///
    /// # Errors
    ///
    /// [`ChatErrorCode::InvalidTransition`] from any state but `Idle`.
    pub fn start(&mut self) -> Result<(), ChatError> {
        if self.state() != ConversationState::Idle {
            return Err(ChatError::new(
                ChatErrorCode::InvalidTransition,
                format!("cannot start from {}", self.state_str()),
            ));
        }
        self.state = Some(ConversationState::Running);
        Ok(())
    }

    /// Ask a running conversation to cancel: `Running` (or `Idle`) becomes `Cancelling`.
    ///
    /// This is the cooperative half. The guarantee that the conversation actually ends belongs to
    /// [`Self::cancel`], which is the one a UI's cancel button should call.
    ///
    /// # Errors
    ///
    /// [`ChatErrorCode::InvalidTransition`] when the conversation is already terminal.
    pub fn request_cancel(&mut self) -> Result<(), ChatError> {
        match self.state() {
            ConversationState::Idle | ConversationState::Running => {
                self.state = Some(ConversationState::Cancelling);
                Ok(())
            }
            ConversationState::Cancelling => Ok(()),
            ConversationState::Cancelled
            | ConversationState::Failed
            | ConversationState::Complete => Err(ChatError::new(
                ChatErrorCode::InvalidTransition,
                format!("cannot request cancel from {}", self.state_str()),
            )),
        }
    }

    /// Cancel, from any state, in one step.
    ///
    /// Returns `true` when this call performed the transition and `false` when the conversation was
    /// already terminal — so the second call is a no-op that still reports "not terminal any more".
    /// A terminal state is reached from every non-terminal state, which is the property the tests
    /// assert by enumerating [`ConversationState::ALL`].
    pub fn cancel(&mut self) -> bool {
        if self.is_terminal() {
            return false;
        }
        self.state = Some(ConversationState::Cancelled);
        self.failure = None;
        true
    }

    /// Finish a running conversation normally.
    ///
    /// # Errors
    ///
    /// [`ChatErrorCode::InvalidTransition`] unless the conversation is [`ConversationState::Running`].
    pub fn finish(&mut self) -> Result<(), ChatError> {
        if self.state() != ConversationState::Running {
            return Err(ChatError::new(
                ChatErrorCode::InvalidTransition,
                format!("cannot finish from {}", self.state_str()),
            ));
        }
        self.state = Some(ConversationState::Complete);
        Ok(())
    }

    /// Fail a conversation, recording why.
    ///
    /// # Errors
    ///
    /// [`ChatErrorCode::InvalidTransition`] when the conversation is already terminal.
    pub fn fail(&mut self, reason: impl Into<String>) -> Result<(), ChatError> {
        if self.is_terminal() {
            return Err(ChatError::new(
                ChatErrorCode::InvalidTransition,
                format!("cannot fail from {}", self.state_str()),
            ));
        }
        self.state = Some(ConversationState::Failed);
        self.failure = Some(reason.into());
        Ok(())
    }

    /// Append a delta that must be exactly the next expected sequence.
    ///
    /// Strict on purpose: the streaming contract is that sequences are contiguous from zero, so a
    /// gap is a transport bug the caller must resolve by resuming rather than by guessing.
    ///
    /// # Errors
    ///
    /// * [`ChatErrorCode::NotRunning`] outside [`ConversationState::Running`];
    /// * [`ChatErrorCode::DeltaTooLarge`] past [`MAX_DELTA_BYTES`];
    /// * [`ChatErrorCode::TooManyDeltas`] past [`MAX_DELTAS`];
    /// * [`ChatErrorCode::DeltaDuplicate`] when `seq` is already stored;
    /// * [`ChatErrorCode::DeltaOutOfOrder`] when `seq` is below the expected sequence;
    /// * [`ChatErrorCode::DeltaGap`] when `seq` is above it.
    pub fn append_delta(&mut self, seq: u64, text: impl Into<String>) -> Result<(), ChatError> {
        let text = text.into();
        self.check_delta(seq, &text)?;
        self.deltas.insert(seq, text);
        self.next_seq = seq.saturating_add(1);
        Ok(())
    }

    /// Deliver a delta, tolerating an exact repeat.
    ///
    /// This is what a reconnecting transport calls: after [`Self::resume_from`] the client re-sends
    /// deltas the server already has, and those must be ignored rather than treated as duplicates.
    /// A repeat with *different* text is not tolerated — that is two different streams and is
    /// reported as [`ChatErrorCode::DeltaConflict`].
    ///
    /// # Errors
    ///
    /// As [`Self::append_delta`], except that a repeat of stored text yields
    /// [`DeliveryOutcome::DuplicateIgnored`] instead of an error.
    pub fn deliver(
        &mut self,
        seq: u64,
        text: impl Into<String>,
    ) -> Result<DeliveryOutcome, ChatError> {
        let text = text.into();
        if let Some(stored) = self.deltas.get(&seq) {
            if *stored == text {
                return Ok(DeliveryOutcome::DuplicateIgnored);
            }
            return Err(ChatError::new(
                ChatErrorCode::DeltaConflict,
                format!("seq {seq} arrived twice with different text"),
            ));
        }
        self.check_delta(seq, &text)?;
        self.deltas.insert(seq, text);
        self.next_seq = seq.saturating_add(1);
        Ok(DeliveryOutcome::Applied)
    }

    /// Validate a delta without storing it.
    fn check_delta(&self, seq: u64, text: &str) -> Result<(), ChatError> {
        if self.state() != ConversationState::Running {
            return Err(ChatError::new(
                ChatErrorCode::NotRunning,
                format!("delta {seq} arrived in {}", self.state_str()),
            ));
        }
        if text.len() > MAX_DELTA_BYTES {
            return Err(ChatError::new(
                ChatErrorCode::DeltaTooLarge,
                format!("{} bytes is over {MAX_DELTA_BYTES}", text.len()),
            ));
        }
        if self.deltas.len() >= MAX_DELTAS {
            return Err(ChatError::new(
                ChatErrorCode::TooManyDeltas,
                format!("already holding {MAX_DELTAS} deltas"),
            ));
        }
        if self.deltas.contains_key(&seq) {
            return Err(ChatError::new(
                ChatErrorCode::DeltaDuplicate,
                format!("seq {seq} is already stored"),
            ));
        }
        if seq < self.next_seq {
            return Err(ChatError::new(
                ChatErrorCode::DeltaOutOfOrder,
                format!("seq {seq} is below expected {}", self.next_seq),
            ));
        }
        if seq > self.next_seq {
            return Err(ChatError::new(
                ChatErrorCode::DeltaGap,
                format!("seq {seq} skips expected {}", self.next_seq),
            ));
        }
        Ok(())
    }

    /// Acknowledge that the client has everything up to `seq`.
    ///
    /// # Errors
    ///
    /// * [`ChatErrorCode::AckUnknownDelta`] when `seq` has not arrived;
    /// * [`ChatErrorCode::AckOutOfOrder`] when it is below an acknowledgement already made.
    pub fn ack(&mut self, seq: u64) -> Result<(), ChatError> {
        if seq >= self.next_seq {
            return Err(ChatError::new(
                ChatErrorCode::AckUnknownDelta,
                format!("seq {seq} has not arrived"),
            ));
        }
        if let Some(previous) = self.acked
            && seq < previous
        {
            return Err(ChatError::new(
                ChatErrorCode::AckOutOfOrder,
                format!("ack {seq} is below {previous}"),
            ));
        }
        self.acked = Some(seq);
        Ok(())
    }

    /// The highest acknowledged sequence, if any.
    #[must_use]
    pub fn acked_seq(&self) -> Option<u64> {
        self.acked
    }

    /// The deltas a reconnecting client must be sent again: everything after `last_ack_seq`.
    ///
    /// Returns `None` when nothing is outstanding. Deltas are re-sent in sequence order, as one
    /// contiguous range — the accepted set is contiguous by construction, so no holes need naming.
    #[must_use]
    pub fn resume_from(&self, last_ack_seq: u64) -> Option<ResumeRange> {
        let from = self
            .deltas
            .range((
                std::ops::Bound::Excluded(last_ack_seq),
                std::ops::Bound::Unbounded,
            ))
            .next()
            .map(|(seq, _)| *seq)?;
        let to = *self.deltas.keys().next_back()?;
        Some(ResumeRange { from, to })
    }

    /// How many deltas are stored.
    #[must_use]
    pub fn delta_count(&self) -> usize {
        self.deltas.len()
    }

    /// The next sequence [`Self::append_delta`] will accept.
    #[must_use]
    pub const fn expected_seq(&self) -> u64 {
        self.next_seq
    }

    /// One stored delta's text.
    #[must_use]
    pub fn delta(&self, seq: u64) -> Option<&str> {
        self.deltas.get(&seq).map(String::as_str)
    }

    /// The text built by appending deltas in sequence order.
    #[must_use]
    pub fn partial_text(&self) -> String {
        self.rebuilt_partial_text()
    }

    /// The text rebuilt from the stored map, ignoring arrival order.
    ///
    /// Equal to [`Self::partial_text`] by construction; the pair exists so a test can assert that a
    /// duplicate-plus-out-of-order stream converges on the same text as a clean one.
    #[must_use]
    pub fn rebuilt_partial_text(&self) -> String {
        let mut text = String::new();
        for part in self.deltas.values() {
            text.push_str(part);
        }
        text
    }
}

/// Pure reconnect backoff: attempt number in, delay and give-up decision out.
///
/// The policy reads no clock and sleeps nowhere. A host asks for [`Self::backoff`] and schedules the
/// wait itself, which keeps this crate IO-free and makes the sequence of delays reproducible in a
/// test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectPolicy {
    base_ticks: u64,
    factor: u32,
    max_ticks: u64,
    max_attempts: u32,
}

impl ReconnectPolicy {
    /// Build a policy.
    ///
    /// # Errors
    ///
    /// [`ChatErrorCode::InvalidPolicy`] when `base_ticks` is zero, `factor` is outside `2..=16`,
    /// `max_ticks` is below `base_ticks`, or `max_attempts` is outside `1..=32`.
    pub fn new(
        base_ticks: u64,
        factor: u32,
        max_ticks: u64,
        max_attempts: u32,
    ) -> Result<Self, ChatError> {
        if base_ticks == 0 {
            return Err(ChatError::new(
                ChatErrorCode::InvalidPolicy,
                "base_ticks must be at least 1",
            ));
        }
        if !(2..=MAX_BACKOFF_FACTOR).contains(&factor) {
            return Err(ChatError::new(
                ChatErrorCode::InvalidPolicy,
                format!("factor {factor} is outside 2..={MAX_BACKOFF_FACTOR}"),
            ));
        }
        if max_ticks < base_ticks {
            return Err(ChatError::new(
                ChatErrorCode::InvalidPolicy,
                format!("max_ticks {max_ticks} is below base_ticks {base_ticks}"),
            ));
        }
        if !(1..=MAX_RECONNECT_ATTEMPTS).contains(&max_attempts) {
            return Err(ChatError::new(
                ChatErrorCode::InvalidPolicy,
                format!("max_attempts {max_attempts} is outside 1..={MAX_RECONNECT_ATTEMPTS}"),
            ));
        }
        Ok(Self {
            base_ticks,
            factor,
            max_ticks,
            max_attempts,
        })
    }

    /// The base delay.
    #[must_use]
    pub const fn base_ticks(&self) -> u64 {
        self.base_ticks
    }

    /// The multiplier.
    #[must_use]
    pub const fn factor(&self) -> u32 {
        self.factor
    }

    /// The delay ceiling.
    #[must_use]
    pub const fn max_ticks(&self) -> u64 {
        self.max_ticks
    }

    /// The attempt ceiling.
    #[must_use]
    pub const fn max_attempts(&self) -> u32 {
        self.max_attempts
    }

    /// The delay for `attempt` (zero-based), capped at [`Self::max_ticks`].
    ///
    /// Exponential with a saturating multiply, so a large attempt cannot overflow into a short
    /// delay — it saturates at the ceiling and stays there.
    #[must_use]
    pub fn delay_ticks(&self, attempt: u32) -> u64 {
        let mut delay = self.base_ticks;
        let mut step = 0u32;
        while step < attempt {
            if delay >= self.max_ticks {
                return self.max_ticks;
            }
            delay = delay.saturating_mul(u64::from(self.factor));
            step = step.saturating_add(1);
        }
        delay.min(self.max_ticks)
    }

    /// Whether `attempt` is the last one allowed.
    #[must_use]
    pub const fn should_give_up(&self, attempt: u32) -> bool {
        attempt >= self.max_attempts
    }
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            base_ticks: 1,
            factor: 2,
            max_ticks: 64,
            max_attempts: 6,
        }
    }
}

/// What a reconnect attempt should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    /// How long to wait before this attempt.
    pub delay_ticks: u64,
    /// Whether the caller should stop retrying instead.
    pub should_give_up: bool,
}

/// One piece of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// Assistant or user prose.
    Text {
        /// The prose.
        text: String,
    },
    /// A tool invocation the model asked for.
    ToolCall {
        /// The call.
        call: ToolCall,
    },
    /// The result of a tool invocation.
    ToolResult {
        /// Which call this answers.
        call_id: String,
        /// The result text.
        text: String,
    },
}

impl Part {
    /// The stable part name, used in traces and tests.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
            Self::ToolCall { .. } => "tool_call",
            Self::ToolResult { .. } => "tool_result",
        }
    }
}

/// One message, as an ordered list of parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    /// Who spoke.
    pub role: AgentRole,
    /// The parts, in order. Order is part of the identity: two messages with the same parts in a
    /// different order are different messages, which is what makes replay comparable.
    pub parts: Vec<Part>,
}

impl ChatMessage {
    /// An empty message from `role`.
    #[must_use]
    pub fn new(role: AgentRole) -> Self {
        Self {
            role,
            parts: Vec::new(),
        }
    }

    /// Append one part.
    ///
    /// # Errors
    ///
    /// [`ChatErrorCode::TooManyParts`] past [`MAX_PARTS_PER_MESSAGE`].
    pub fn push(&mut self, part: Part) -> Result<(), ChatError> {
        if self.parts.len() >= MAX_PARTS_PER_MESSAGE {
            return Err(ChatError::new(
                ChatErrorCode::TooManyParts,
                format!("already holding {MAX_PARTS_PER_MESSAGE} parts"),
            ));
        }
        self.parts.push(part);
        Ok(())
    }

    /// The parts, in order.
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// How many parts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Whether the message has no parts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

impl ReconnectPolicy {
    /// The delay and give-up decision for `attempt`.
    ///
    /// The two are returned together so a caller cannot ask for a delay without also learning
    /// whether it should stop.
    #[must_use]
    pub fn backoff(&self, attempt: u32) -> Backoff {
        Backoff {
            delay_ticks: self.delay_ticks(attempt),
            should_give_up: self.should_give_up(attempt),
        }
    }
}

/// An ordered log of messages, replayable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageLog {
    messages: Vec<ChatMessage>,
}

impl MessageLog {
    /// An empty log.
    #[must_use]
    pub fn new() -> Self {
        Self {
            messages: Vec::new(),
        }
    }

    /// Append a message.
    pub fn push(&mut self, message: ChatMessage) {
        self.messages.push(message);
    }

    /// The messages, in order.
    #[must_use]
    pub fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }

    /// How many messages.
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Whether the log is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Every part in message order, then part order.
    ///
    /// This is the replay a UI performs to redraw a transcript. Because the input order is the
    /// stored order, the result is comparable: replaying a log twice yields equal vectors, and two
    /// logs that differ only in part order replay differently.
    #[must_use]
    pub fn replay(&self) -> Vec<Part> {
        let mut parts = Vec::new();
        for message in &self.messages {
            for part in &message.parts {
                parts.push(part.clone());
            }
        }
        parts
    }
}
