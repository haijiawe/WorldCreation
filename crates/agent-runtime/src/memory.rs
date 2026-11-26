//! Bounded, deterministic memory: what the agent remembers about the run so far.
//!
//! # Bounded by construction
//!
//! [`MemoryStore`] holds at most [`MEMORY_CAP`] records and each record's text is at most
//! [`MEMORY_TEXT_MAX_BYTES`] bytes, so the whole store has a fixed upper bound. When it is full,
//! [`MemoryStore::push`] drops the *oldest* record. Eviction is not a policy a planner can lobby
//! for: it depends only on insertion order, which is why a full store cannot be made to grow by
//! feeding it more interesting text.
//!
//! # Why `sequence` never repeats and never has gaps
//!
//! Each record gets a [`MemoryRecord::sequence`] starting at 1 and incremented on every push —
//! including pushes that evict something. So the store is a sliding window over a strictly
//! increasing sequence, and a trace that says "memory 57 was consulted" stays unambiguous after
//! 57 has been evicted. Sequence numbers are not reused, so "the same number twice" cannot mean
//! two different records.
//!
//! # Why truncation is on a character boundary
//!
//! [`MemoryRecord::text`] is always valid UTF-8, because the store truncates by *bytes but never
//! inside a character*: the cut point walks back to the nearest [`str::is_char_boundary`]. A naive
//! `&text[..512]` would panic on a multi-byte character straddling the limit (or, with `unsafe`,
//! produce invalid text); here a 3-byte character that begins at byte 511 is dropped whole, and
//! the record's text is 511 bytes instead of 512.
//!
//! # The digest
//!
//! [`MemoryStore::digest`] is BLAKE3 — the crate's own implementation in `crate::hash`, the same
//! one the trace uses — over the canonical encoding frozen by contract §8.3: for each record in
//! insertion order, `sequence` (u64 little-endian), `tick` (u64 little-endian), `kind` (one
//! byte), `text_len` (u32 little-endian) and the text bytes, concatenated. Little-endian and
//! length-prefixed, so no two different stores can encode to the same bytes by moving a boundary.
//! This is what a planner receives as
//! [`PlanRequest::memory_digest`](crate::PlanRequest::memory_digest): a fingerprint that changes
//! when memory changes, without handing the planner the records themselves.
//!
//! # No persistence
//!
//! Nothing here touches a file or a database; this crate is `io_free`. Loading and saving memory
//! belong to `app-api`, which owns IO (and the agent database), and reflection/self-improvement
//! (CAP-119) is a later slice.

use std::collections::VecDeque;

use world_domain::Tick;

/// How many records a store keeps. The oldest record is dropped when a push would exceed this.
pub const MEMORY_CAP: usize = 64;

/// How many bytes of a record's text are kept. Longer text is truncated on a character boundary.
pub const MEMORY_TEXT_MAX_BYTES: usize = 512;

/// What kind of memory a record is. The kind is part of the digest, so re-labelling a record is a
/// content change, not a cosmetic one.
///
/// The numeric codes are frozen: they are what [`MemoryStore::digest`] encodes, so changing one
/// would silently invalidate every previously computed digest that someone kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemoryKind {
    /// Something the agent saw happen.
    Observation,
    /// A choice the agent made, and (elsewhere) why.
    Decision,
    /// A refusal the agent received. On the record so the same plan is not retried blindly.
    Denial,
    /// Guidance the agent was given.
    Advice,
    /// The agent's own note about how the run went.
    Reflection,
}

impl MemoryKind {
    /// Every kind, in the frozen coding order.
    pub const ALL: [Self; 5] = [
        Self::Observation,
        Self::Decision,
        Self::Denial,
        Self::Advice,
        Self::Reflection,
    ];

    /// The frozen one-byte code used by [`MemoryStore::digest`].
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Observation => 1,
            Self::Decision => 2,
            Self::Denial => 3,
            Self::Advice => 4,
            Self::Reflection => 5,
        }
    }

    /// A stable lowercase name, for diagnostics and storage outside this crate.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Observation => "observation",
            Self::Decision => "decision",
            Self::Denial => "denial",
            Self::Advice => "advice",
            Self::Reflection => "reflection",
        }
    }
}

/// One memory, as stored.
///
/// The contract freezes these four fields (contract §8.2). `text` is the *stored* text: already
/// truncated to [`MEMORY_TEXT_MAX_BYTES`] on a character boundary, never the caller's full input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryRecord {
    /// Monotonic, starting at 1. Never reused, not even after eviction.
    pub sequence: u64,
    /// The tick the record was pushed at. Taken from the caller; this crate has no clock.
    pub tick: Tick,
    /// What kind of memory this is.
    pub kind: MemoryKind,
    /// The recorded text, at most [`MEMORY_TEXT_MAX_BYTES`] bytes, always valid UTF-8.
    pub text: String,
}

/// A bounded ring of memories with deterministic eviction.
///
/// The records live in a [`VecDeque`] in insertion order, so "oldest" and "newest" are decided by
/// push order alone — never by a hash map's iteration order, never by comparing text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryStore {
    records: VecDeque<MemoryRecord>,
    next_sequence: u64,
}

impl MemoryStore {
    /// An empty store. The first record pushed gets sequence 1.
    #[must_use]
    pub fn new() -> Self {
        Self {
            records: VecDeque::new(),
            next_sequence: 1,
        }
    }

    /// How many records are stored, `0..=MEMORY_CAP`.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether the store is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Record one memory and return a copy of what was stored.
    ///
    /// `text` is truncated to [`MEMORY_TEXT_MAX_BYTES`] on a character boundary; the returned
    /// record is the truncated one, so a caller can see exactly what was kept. If the store is
    /// already at [`MEMORY_CAP`], the oldest record is dropped first. Both the drop and the
    /// sequence bump happen on every push, so `sequence` is strictly increasing with no gaps.
    pub fn push(&mut self, tick: Tick, kind: MemoryKind, text: &str) -> MemoryRecord {
        let record = MemoryRecord {
            sequence: self.next_sequence,
            tick,
            kind,
            text: truncate_on_char_boundary(text, MEMORY_TEXT_MAX_BYTES).to_owned(),
        };
        self.next_sequence = self.next_sequence.saturating_add(1);
        if self.records.len() == MEMORY_CAP {
            self.records.pop_front();
        }
        self.records.push_back(record.clone());
        record
    }

    /// The newest records that match `kind` (`None` matches every kind), newest first, at most
    /// `limit` of them.
    ///
    /// Order is reverse insertion order, so the first element is always the most recent record
    /// that matches. `limit == 0` returns an empty vector.
    #[must_use]
    pub fn recent(&self, kind: Option<MemoryKind>, limit: usize) -> Vec<&MemoryRecord> {
        self.records
            .iter()
            .rev()
            .filter(|record| kind.is_none_or(|wanted| record.kind == wanted))
            .take(limit)
            .collect()
    }

    /// The digest of everything stored, for [`PlanRequest::memory_digest`](crate::PlanRequest::memory_digest).
    ///
    /// See the module docs for the encoding. Two stores holding the same records in the same order
    /// digest equally; changing any record's text, kind or tick, or evicting a record, changes the
    /// digest. An empty store has a fixed digest of its own (the hash of zero bytes), so "no
    /// memory" is distinguishable from "memory that happens to be blank".
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        let mut encoded =
            Vec::with_capacity(self.records.len() * (8 + 8 + 1 + 4 + MEMORY_TEXT_MAX_BYTES));
        for record in &self.records {
            encoded.extend_from_slice(&record.sequence.to_le_bytes());
            encoded.extend_from_slice(&record.tick.get().to_le_bytes());
            encoded.push(record.kind.code());
            let text_len = u32::try_from(record.text.len()).unwrap_or(u32::MAX);
            encoded.extend_from_slice(&text_len.to_le_bytes());
            encoded.extend_from_slice(record.text.as_bytes());
        }
        crate::hash::hash(&encoded)
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new()
    }
}

/// `text`, truncated to at most `max_bytes` bytes without splitting a character.
///
/// Returns `text` unchanged when it already fits. Otherwise the cut starts at `max_bytes` and
/// walks back to the nearest character boundary, which may be up to three bytes earlier.
fn truncate_on_char_boundary(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
