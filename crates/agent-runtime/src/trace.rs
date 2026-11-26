//! The audit trace: every session event, in order, plus the digest over it.
//!
//! # What the trace is for
//!
//! `docs/08-security-capabilities.md` §8 requires that permission grants, approvals, tool calls
//! and security refusals are all recorded, that the record cannot be edited by the agent, and
//! that it carries `who/what/world/tick/result`. This module is that record for the agent
//! boundary. It is append-only: [`TraceLog`] has no removal or editing method, and the only
//! writer is the runtime.
//!
//! # The digest is tamper *evidence*, not tamper *proof*
//!
//! [`trace_hash`] is BLAKE3 over a canonical byte encoding of the events. It detects an edited
//! or reordered log only if the expected digest was recorded somewhere the editor cannot reach
//! — a later slice writes it to the run record. It is not a signature, and a reader must not
//! treat a matching digest as proof of authenticity. It *is* enough to pin the audit format in
//! tests: any change to a sequence number, tick, kind or detail changes the digest, which is
//! what makes "every denial is traced" mechanically testable.
//!
//! # Encoding
//!
//! ```text
//! tag     = b"wc.agent-runtime.trace.v1"
//! header  = u64 LE event count
//! event   = u64 LE sequence
//!           u64 LE tick
//!           u8     kind code (1..=7, never renumbered)
//!           u32 LE detail byte length
//!           detail UTF-8 bytes
//! ```
//!
//! Every field is fixed width or length-prefixed, so no detail string can be crafted to look
//! like a following event. The tag is versioned because changing this format changes every
//! digest: a v2 must be a new tag, not a silent edit.

use core::fmt;

use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::hash;

/// Maximum length of one trace detail in bytes.
///
/// Details are built from validated names, ticks and short reasons. The bound exists so a
/// hostile argument cannot inflate the log: the runtime truncates instead of trusting its
/// callers to be brief.
pub const MAX_TRACE_DETAIL_BYTES: usize = 512;

/// Marks the encoding version. Changing the encoding requires a new tag.
pub const TRACE_ENCODING_TAG: &[u8] = b"wc.agent-runtime.trace.v1";

/// What happened. The frozen set from contract §4 — seven variants, no more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceKind {
    /// A session was opened.
    SessionOpened,
    /// A message was appended to a session.
    MessageAppended,
    /// A tool call was permitted and dispatched.
    ToolCalled,
    /// A tool call was refused. Every denial appends one of these.
    ToolDenied,
    /// An approval was granted for a session.
    ApprovalGranted,
    /// An approval was found expired. Appended immediately before the matching `ToolDenied`.
    ApprovalExpired,
    /// A session was closed.
    SessionClosed,
}

impl TraceKind {
    /// Every variant, in encoding order.
    pub const ALL: [Self; 7] = [
        Self::SessionOpened,
        Self::MessageAppended,
        Self::ToolCalled,
        Self::ToolDenied,
        Self::ApprovalGranted,
        Self::ApprovalExpired,
        Self::SessionClosed,
    ];

    /// The stable lowercase name used in diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SessionOpened => "session_opened",
            Self::MessageAppended => "message_appended",
            Self::ToolCalled => "tool_called",
            Self::ToolDenied => "tool_denied",
            Self::ApprovalGranted => "approval_granted",
            Self::ApprovalExpired => "approval_expired",
            Self::SessionClosed => "session_closed",
        }
    }

    /// The byte written into the canonical encoding. Frozen: renumbering changes every digest.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::SessionOpened => 1,
            Self::MessageAppended => 2,
            Self::ToolCalled => 3,
            Self::ToolDenied => 4,
            Self::ApprovalGranted => 5,
            Self::ApprovalExpired => 6,
            Self::SessionClosed => 7,
        }
    }
}

impl fmt::Display for TraceKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One audit entry. Fields are public so an auditor can read a dump as plain data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceEvent {
    /// Position in the trace, starting at 0 and increasing by one.
    pub sequence: u64,
    /// The tick the event is attributed to.
    pub tick: Tick,
    /// What happened.
    pub kind: TraceKind,
    /// Bounded, log-safe description: identifiers, numbers and short reasons only.
    pub detail: String,
}

/// The canonical byte encoding of a trace. Public so an auditor can re-derive a digest without
/// re-implementing this crate.
#[must_use]
pub fn encode_trace(events: &[TraceEvent]) -> Vec<u8> {
    let mut out =
        Vec::with_capacity(TRACE_ENCODING_TAG.len() + 8 + events.len() * (8 + 8 + 1 + 4 + 32));
    out.extend_from_slice(TRACE_ENCODING_TAG);
    out.extend_from_slice(&(events.len() as u64).to_le_bytes());
    for event in events {
        out.extend_from_slice(&event.sequence.to_le_bytes());
        out.extend_from_slice(&event.tick.get().to_le_bytes());
        out.push(event.kind.code());
        let detail = event.detail.as_bytes();
        out.extend_from_slice(&(detail.len() as u32).to_le_bytes());
        out.extend_from_slice(detail);
    }
    out
}

/// BLAKE3 over [`encode_trace`].
///
/// The frozen signature from contract §4. Any change in sequence, tick, kind or detail changes
/// the digest; this is the property the security tests pin.
#[must_use]
pub fn trace_hash(events: &[TraceEvent]) -> [u8; 32] {
    hash::hash(&encode_trace(events))
}

/// The append-only trace, with gap-free sequence assignment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TraceLog {
    events: Vec<TraceEvent>,
}

impl TraceLog {
    /// An empty trace.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Append an event and return the sequence number it received.
    ///
    /// The sequence is derived from the log length, so it is monotonic and gapless by
    /// construction — there is no caller-supplied sequence to get wrong. The detail is
    /// normalised (control characters removed, length bounded) before it is stored.
    pub(crate) fn push(&mut self, tick: Tick, kind: TraceKind, detail: impl Into<String>) -> u64 {
        let sequence = self.events.len() as u64;
        self.events.push(TraceEvent {
            sequence,
            tick,
            kind,
            detail: normalise_detail(detail.into()),
        });
        sequence
    }

    /// The events, in order.
    #[must_use]
    pub fn events(&self) -> &[TraceEvent] {
        &self.events
    }

    /// The digest of everything recorded so far.
    #[must_use]
    pub fn hash(&self) -> [u8; 32] {
        trace_hash(&self.events)
    }

    /// How many events have been recorded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Whether nothing has been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The most recent event.
    #[must_use]
    pub fn last(&self) -> Option<&TraceEvent> {
        self.events.last()
    }

    /// How many events of one kind have been recorded.
    #[must_use]
    pub fn count_of(&self, kind: TraceKind) -> usize {
        self.events
            .iter()
            .filter(|event| event.kind == kind)
            .count()
    }
}

/// Make a detail log-safe: control characters become spaces, and over-long text is cut with a
/// visible marker.
fn normalise_detail(detail: String) -> String {
    let mut safe = String::with_capacity(detail.len().min(MAX_TRACE_DETAIL_BYTES));
    for character in detail.chars() {
        if safe.len() >= MAX_TRACE_DETAIL_BYTES {
            break;
        }
        safe.push(if character.is_control() {
            ' '
        } else {
            character
        });
    }
    if safe.len() > detail.len().min(MAX_TRACE_DETAIL_BYTES) {
        safe.truncate(MAX_TRACE_DETAIL_BYTES);
    }
    // Cut on a character boundary: `truncate` above only lands mid-character if the input was
    // multi-byte, so walk back to the previous boundary in that case.
    while !safe.is_char_boundary(safe.len()) {
        safe.pop();
    }
    if detail.chars().count() > safe.chars().count() {
        safe.push_str("...");
    }
    safe
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(sequence: u64, tick: u64, kind: TraceKind, detail: &str) -> TraceEvent {
        TraceEvent {
            sequence,
            tick: Tick::new(tick),
            kind,
            detail: detail.to_owned(),
        }
    }

    #[test]
    fn there_are_exactly_seven_kinds_with_distinct_frozen_codes() {
        assert_eq!(TraceKind::ALL.len(), 7);
        let mut codes: Vec<u8> = TraceKind::ALL.iter().map(|kind| kind.code()).collect();
        codes.sort_unstable();
        assert_eq!(codes, vec![1, 2, 3, 4, 5, 6, 7], "codes are 1..=7, no gaps");
        let names: std::collections::BTreeSet<&str> =
            TraceKind::ALL.iter().map(|kind| kind.as_str()).collect();
        assert_eq!(names.len(), 7);
    }

    #[test]
    fn push_assigns_gapless_monotonic_sequences_and_changes_the_hash() {
        let mut log = TraceLog::new();
        assert!(log.is_empty());
        let empty_hash = log.hash();
        let mut previous = empty_hash;
        for expected in 0..5u64 {
            let sequence = log.push(
                Tick::new(expected),
                TraceKind::MessageAppended,
                format!("sequence={expected}"),
            );
            assert_eq!(sequence, expected);
            let hash = log.hash();
            assert_ne!(hash, previous, "each appended event must change the digest");
            previous = hash;
        }
        assert_eq!(
            log.events()
                .iter()
                .map(|event| event.sequence)
                .collect::<Vec<_>>(),
            (0..5u64).collect::<Vec<_>>()
        );
        assert_eq!(log.len(), 5);
        assert_eq!(log.count_of(TraceKind::MessageAppended), 5);
        assert_eq!(log.last().map(|event| event.sequence), Some(4));
    }

    #[test]
    fn the_digest_depends_on_the_kind() {
        // This is the property mutation (c) breaks: if the encoding ignored `kind`, these two
        // traces would hash alike and every "a denial is distinguishable" claim would be false.
        let first = vec![event(0, 3, TraceKind::ToolCalled, "session=a tool=echo")];
        let second = vec![event(0, 3, TraceKind::ToolDenied, "session=a tool=echo")];
        assert_ne!(
            trace_hash(&first),
            trace_hash(&second),
            "an allowed call and a denied call must not hash alike"
        );
    }

    #[test]
    fn the_digest_depends_on_every_field() {
        let base = vec![
            event(0, 3, TraceKind::SessionOpened, "session=a"),
            event(1, 3, TraceKind::ToolCalled, "session=a tool=echo"),
        ];
        let base_hash = trace_hash(&base);

        let mut other_sequence = base.clone();
        other_sequence[1].sequence = 2;
        assert_ne!(
            base_hash,
            trace_hash(&other_sequence),
            "sequence is encoded"
        );

        let mut other_tick = base.clone();
        other_tick[0].tick = Tick::new(4);
        assert_ne!(base_hash, trace_hash(&other_tick), "tick is encoded");

        let mut other_detail = base.clone();
        other_detail[0].detail.push('x');
        assert_ne!(base_hash, trace_hash(&other_detail), "detail is encoded");

        let mut other_kind = base.clone();
        other_kind[0].kind = TraceKind::SessionClosed;
        assert_ne!(base_hash, trace_hash(&other_kind), "kind is encoded");
    }

    #[test]
    fn the_digest_is_order_sensitive_and_length_sensitive() {
        let first = event(0, 1, TraceKind::ToolDenied, "a");
        let second = event(1, 2, TraceKind::ToolDenied, "b");
        let forward = vec![first.clone(), second.clone()];
        let backward = vec![second, first];
        assert_ne!(trace_hash(&forward), trace_hash(&backward), "order matters");
        assert_ne!(
            trace_hash(&forward[..1]),
            trace_hash(&forward),
            "truncating the log matters"
        );
        assert_eq!(trace_hash(&[]), trace_hash(&[]), "hashing is deterministic");
        assert_eq!(trace_hash(&[]).len(), 32);
    }

    #[test]
    fn encoding_starts_with_the_version_tag_and_a_count() {
        let encoded = encode_trace(&[event(0, 3, TraceKind::ToolDenied, "reason=x")]);
        assert!(encoded.starts_with(TRACE_ENCODING_TAG));
        let count_start = TRACE_ENCODING_TAG.len();
        let count = u64::from_le_bytes(
            encoded[count_start..count_start + 8]
                .try_into()
                .expect("eight bytes"),
        );
        assert_eq!(count, 1);
        assert_eq!(
            encoded[count_start + 8 + 8 + 8],
            TraceKind::ToolDenied.code()
        );
    }

    #[test]
    fn details_are_bounded_and_cannot_inject_control_characters() {
        let mut log = TraceLog::new();
        log.push(
            Tick::ZERO,
            TraceKind::ToolDenied,
            format!("line one\nline two\t{}", "x".repeat(5000)),
        );
        let detail = &log.events()[0].detail;
        assert!(
            detail.len() <= MAX_TRACE_DETAIL_BYTES + 3,
            "length is {}",
            detail.len()
        );
        assert!(!detail.contains('\n'), "newlines must be neutralised");
        assert!(!detail.contains('\t'));
        assert!(detail.ends_with("..."), "truncation is visible: {detail}");
    }

    #[test]
    fn short_details_are_kept_verbatim() {
        let mut log = TraceLog::new();
        log.push(Tick::ZERO, TraceKind::SessionOpened, "session=run_1");
        assert_eq!(log.events()[0].detail, "session=run_1");
    }

    #[test]
    fn truncation_never_splits_a_character() {
        let mut log = TraceLog::new();
        // Four-byte characters: a byte-based cut at 512 would land mid-character.
        log.push(Tick::ZERO, TraceKind::MessageAppended, "𐐷".repeat(400));
        let detail = &log.events()[0].detail;
        assert!(detail.is_char_boundary(detail.len()));
        assert!(detail.len() <= MAX_TRACE_DETAIL_BYTES + 3);
    }
}
