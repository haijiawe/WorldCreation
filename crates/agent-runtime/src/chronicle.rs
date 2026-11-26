//! Daily chronicles: bounded, canonically ordered day logs built from caller-supplied facts, for
//! CAP-078 (`日常编年、日志`, agent side).
//!
//! # What this module is
//!
//! A [`Fact`] is one thing that happened: a tick, a [`FactKind`], the subject it happened to and a
//! line of text. A [`DailyChronicle`] merges facts into [`ChronicleEntry`]s, one entry per tick,
//! and keeps at most [`MAX_CHRONICLE_ENTRIES`] of them. [`DailyChronicle::summary_in`] reports what
//! one tick window holds.
//!
//! The old implementation (`dailyChronicleService.ts`) kept one buffer of day entries per being and
//! asked a model to write the day up, falling back to a deterministic template when the model was
//! unavailable. Only the data decisions move here. Calling a model, choosing a template and
//! rendering the prose stay with the caller.
//!
//! # The one rule: this module decides, its caller acts
//!
//! `agent-runtime` is `io_free` (see `docs/dependency-rules.json`), so nothing here reads a clock,
//! a file or a socket. That is the boundary, not a gap:
//!
//! * **Time is a parameter.** A fact carries the [`Tick`] its caller observed; a window is two
//!   ticks the caller chose. The chronicle never asks what time it is.
//! * **The facts are the caller's.** [`DailyChronicle::record`] takes a fact the caller already
//!   validated (a [`Fact`] cannot exist unvalidated) and stores it. Nothing here invents a fact,
//!   infers one from a model answer or fills in a missing hour.
//! * **Rendering is not a decision.** An entry is a list of facts, not a paragraph. Turning it into
//!   prose — the old `templated()` fallback included — is text work that belongs to the caller.
//!
//! # Canonical order, not arrival order
//!
//! Two properties make a chronicle byte-stable no matter how its facts arrived:
//!
//! * entries are ordered by [`Tick`] ascending, one entry per tick;
//! * inside an entry, facts are ordered by `(kind, subject, text)` — a total order on validated
//!   facts.
//!
//! So [`DailyChronicle::from_facts`] of a permuted slice produces the same serde bytes as of the
//! original slice, and a reader diffing two days sees a change only when the day itself changed.
//! There is no sort by insertion time, no hash map and no float.
//!
//! # Bounded, and the bound is visible
//!
//! At most [`MAX_CHRONICLE_ENTRIES`] entries (one per tick) and at most [`MAX_FACTS_PER_ENTRY`]
//! facts per entry. Both bounds are enforced, never circumvented:
//!
//! * a full chronicle evicts its **earliest tick** and counts the loss in
//!   [`DailyChronicle::dropped`], because a day log that silently grew would be a leak;
//! * a full entry **refuses** the fact with [`ChronicleErrorCode::TooManyFacts`] instead of
//!   dropping an older one, because which of two lines about the same tick matters less is not a
//!   decision this module may make silently.
//!
//! # Deliberate gaps (recorded, not hidden)
//!
//! * **No day boundaries.** A "day" is a window the caller chooses ([`ChronicleWindow`]); this
//!   module does not own a calendar. That keeps a 360-day world year and a 1440-tick day in the
//!   world model where they belong.
//! * **No persistence.** The serde shape is frozen ([`Fact`], [`ChronicleEntry`],
//!   [`DailyChronicle`]) so a caller writes the same bytes twice, but reading a chronicle back is
//!   the caller's job: it re-enters through [`Fact::new`] and [`DailyChronicle::record`], which
//!   re-validate.
//! * **No model, no prose, no highlights.** Selecting the twelve interesting lines of a day is a
//!   presentation decision with no invariant to test.
//! * **No per-subject registry.** One chronicle covers one subject (or all of them); keeping a map
//!   of them is the caller's store.

use std::cmp::Ordering;
use std::fmt;

use serde::Serialize;
use world_domain::{EntityId, Tick};

use crate::importer::{ImportFinding, scan};

/// Most entries one chronicle keeps (one per tick) before evicting the earliest.
pub const MAX_CHRONICLE_ENTRIES: usize = 512;

/// Most facts one entry (one tick) may hold.
pub const MAX_FACTS_PER_ENTRY: usize = 16;

/// Longest fact text, in bytes.
pub const MAX_FACT_TEXT_BYTES: usize = 512;

/// What kind of thing happened.
///
/// Declaration order is the canonical order, so sorting facts by kind sorts them in this order:
/// what someone did, what they said, where they went, what they traded, what they fought over and
/// how they rested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    /// A deliberate deed.
    Action,
    /// Something said.
    Speech,
    /// A move between places.
    Travel,
    /// A trade or a payment.
    Trade,
    /// A quarrel or a fight.
    Conflict,
    /// Rest, sleep or recovery.
    Rest,
}

impl FactKind {
    /// Every variant, in canonical order.
    pub const ALL: [Self; 6] = [
        Self::Action,
        Self::Speech,
        Self::Travel,
        Self::Trade,
        Self::Conflict,
        Self::Rest,
    ];

    /// The stable lowercase name stored in reports and shown in the UI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Action => "action",
            Self::Speech => "speech",
            Self::Travel => "travel",
            Self::Trade => "trade",
            Self::Conflict => "conflict",
            Self::Rest => "rest",
        }
    }
}

impl fmt::Display for FactKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The closed set of chronicle failures.
///
/// Every variant has a stable spelling ([`Self::as_str`]) so a report, an audit filter and a test
/// assertion can name the same failure, and nothing here is a free-text message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChronicleErrorCode {
    /// A fact's text is empty or whitespace.
    EmptyText,
    /// A fact's text is longer than [`MAX_FACT_TEXT_BYTES`].
    FieldTooLong,
    /// A fact's text carries a control character or a bidi override.
    ControlCharacter,
    /// A fact's text carries active markup or a suspicious URI shape.
    ForbiddenMarkup,
    /// The tick already holds [`MAX_FACTS_PER_ENTRY`] facts.
    TooManyFacts,
    /// The fact is about a subject this chronicle does not cover.
    WrongSubject,
    /// A window ends before it starts.
    BackwardsWindow,
}

impl ChronicleErrorCode {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 7] = [
        Self::EmptyText,
        Self::FieldTooLong,
        Self::ControlCharacter,
        Self::ForbiddenMarkup,
        Self::TooManyFacts,
        Self::WrongSubject,
        Self::BackwardsWindow,
    ];

    /// The stable lowercase name stored in reports and shown in the UI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyText => "chronicle_empty_text",
            Self::FieldTooLong => "chronicle_field_too_long",
            Self::ControlCharacter => "chronicle_control_character",
            Self::ForbiddenMarkup => "chronicle_forbidden_markup",
            Self::TooManyFacts => "chronicle_too_many_facts",
            Self::WrongSubject => "chronicle_wrong_subject",
            Self::BackwardsWindow => "chronicle_backwards_window",
        }
    }
}

impl fmt::Display for ChronicleErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One chronicle failure: a closed code and a bounded detail.
///
/// The detail names the field and the count — never the offending payload, because a chronicle line
/// is exactly the kind of text an error message must not become a second copy of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChronicleError {
    code: ChronicleErrorCode,
    detail: String,
}

impl ChronicleError {
    /// Longest detail kept, in bytes.
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// Build an error, truncating the detail on a character boundary.
    #[must_use]
    pub fn new(code: ChronicleErrorCode, detail: impl Into<String>) -> Self {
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
    pub const fn code(&self) -> ChronicleErrorCode {
        self.code
    }

    /// The detail.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for ChronicleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for ChronicleError {}

/// Validate one fact line: non-blank, bounded, and free of the crate's hard import findings.
fn check_text(place: &str, text: &str, limit: usize) -> Result<(), ChronicleError> {
    if text.trim().is_empty() {
        return Err(ChronicleError::new(
            ChronicleErrorCode::EmptyText,
            format!("{place} is empty"),
        ));
    }
    if text.len() > limit {
        return Err(ChronicleError::new(
            ChronicleErrorCode::FieldTooLong,
            format!("{place} is {} bytes, limit {limit}", text.len()),
        ));
    }
    for (finding, count) in scan(text).findings() {
        if !finding.is_hard() {
            continue;
        }
        let code = match finding {
            ImportFinding::ControlCharacter | ImportFinding::BidiControl => {
                ChronicleErrorCode::ControlCharacter
            }
            _ => ChronicleErrorCode::ForbiddenMarkup,
        };
        return Err(ChronicleError::new(
            code,
            format!("{place} carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// One thing that happened, already validated.
///
/// There is no unchecked constructor, so every `Fact` that exists has a non-blank, bounded line of
/// text — the chronicle never has to re-check one, and a caller cannot smuggle a payload into a day
/// log through a fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fact {
    tick: Tick,
    kind: FactKind,
    subject: EntityId,
    text: String,
}

impl Fact {
    /// Validate and build one fact.
    ///
    /// # Errors
    ///
    /// [`ChronicleErrorCode::EmptyText`], [`ChronicleErrorCode::FieldTooLong`],
    /// [`ChronicleErrorCode::ControlCharacter`] or [`ChronicleErrorCode::ForbiddenMarkup`] when the
    /// text does not pass [`check_text`] at [`MAX_FACT_TEXT_BYTES`].
    pub fn new(
        tick: Tick,
        kind: FactKind,
        subject: EntityId,
        text: impl Into<String>,
    ) -> Result<Self, ChronicleError> {
        let text = text.into();
        check_text("fact text", &text, MAX_FACT_TEXT_BYTES)?;
        Ok(Self {
            tick,
            kind,
            subject,
            text,
        })
    }

    /// The tick this happened at.
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// What kind of thing happened.
    #[must_use]
    pub const fn kind(&self) -> FactKind {
        self.kind
    }

    /// Who or what it happened to.
    #[must_use]
    pub const fn subject(&self) -> EntityId {
        self.subject
    }

    /// The line of text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// The canonical order of two facts: kind, then subject, then text.
fn canonical_order(left: &Fact, right: &Fact) -> Ordering {
    left.kind
        .cmp(&right.kind)
        .then_with(|| left.subject.cmp(&right.subject))
        .then_with(|| left.text.cmp(&right.text))
}

/// One tick of a chronicle: every fact that happened at that tick, in canonical order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChronicleEntry {
    tick: Tick,
    facts: Vec<Fact>,
}

impl ChronicleEntry {
    /// The tick this entry covers.
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// The facts, in canonical order.
    #[must_use]
    pub fn facts(&self) -> &[Fact] {
        &self.facts
    }

    /// How many facts the tick holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.facts.len()
    }

    /// Whether the tick holds no facts. Never true for a stored entry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.facts.is_empty()
    }

    /// How many facts of one kind the tick holds.
    #[must_use]
    pub fn count_of(&self, kind: FactKind) -> usize {
        self.facts.iter().filter(|fact| fact.kind == kind).count()
    }

    /// The subjects that appear at this tick, ascending, without duplicates.
    #[must_use]
    pub fn subjects(&self) -> Vec<EntityId> {
        let mut subjects: Vec<EntityId> = self.facts.iter().map(Fact::subject).collect();
        subjects.sort_unstable();
        subjects.dedup();
        subjects
    }
}

/// A half-open tick window: `from <= tick < to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChronicleWindow {
    from: Tick,
    to: Tick,
}

impl ChronicleWindow {
    /// Build a window.
    ///
    /// # Errors
    ///
    /// [`ChronicleErrorCode::BackwardsWindow`] when `to` is before `from`. An empty window
    /// (`from == to`) is legal and covers no tick.
    pub fn new(from: Tick, to: Tick) -> Result<Self, ChronicleError> {
        if to < from {
            return Err(ChronicleError::new(
                ChronicleErrorCode::BackwardsWindow,
                format!(
                    "window ends at {} before it starts at {}",
                    to.get(),
                    from.get()
                ),
            ));
        }
        Ok(Self { from, to })
    }

    /// The inclusive start.
    #[must_use]
    pub const fn from(&self) -> Tick {
        self.from
    }

    /// The exclusive end.
    #[must_use]
    pub const fn to(&self) -> Tick {
        self.to
    }

    /// Whether `tick` falls in `from <= tick < to`.
    #[must_use]
    pub fn contains(&self, tick: Tick) -> bool {
        self.from <= tick && tick < self.to
    }

    /// Whether the window covers no tick at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.from == self.to
    }
}

/// What one window of a chronicle holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChronicleSummary {
    /// How many ticks have an entry in the window.
    pub entries: usize,
    /// How many facts the window holds.
    pub facts: usize,
    /// How many facts of each kind, in [`FactKind::ALL`] order (zeros included).
    pub by_kind: Vec<(FactKind, usize)>,
}

impl ChronicleSummary {
    /// A summary of nothing.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            entries: 0,
            facts: 0,
            by_kind: FactKind::ALL.iter().map(|kind| (*kind, 0)).collect(),
        }
    }

    /// Whether the window held nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries == 0
    }

    /// How many facts of one kind the window holds.
    #[must_use]
    pub fn count_of(&self, kind: FactKind) -> usize {
        self.by_kind
            .iter()
            .find(|(other, _)| *other == kind)
            .map_or(0, |(_, count)| *count)
    }
}

impl Default for ChronicleSummary {
    fn default() -> Self {
        Self::empty()
    }
}

/// A bounded day log: one entry per tick, in tick order, for one subject or for all of them.
///
/// Build one with [`DailyChronicle::new`] (every subject) or [`DailyChronicle::for_subject`] (one
/// being, the way the old per-being buffer worked), then [`DailyChronicle::record`] facts as they
/// happen. The chronicle is a plain value: the caller owns it and decides how long it lives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DailyChronicle {
    subject: Option<EntityId>,
    entries: Vec<ChronicleEntry>,
    dropped: u64,
}

impl Default for DailyChronicle {
    fn default() -> Self {
        Self::new()
    }
}

impl DailyChronicle {
    /// An empty chronicle that accepts facts about any subject.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            subject: None,
            entries: Vec::new(),
            dropped: 0,
        }
    }

    /// An empty chronicle that accepts facts about `subject` only.
    #[must_use]
    pub const fn for_subject(subject: EntityId) -> Self {
        Self {
            subject: Some(subject),
            entries: Vec::new(),
            dropped: 0,
        }
    }

    /// The subject this chronicle is restricted to, if any.
    #[must_use]
    pub const fn subject(&self) -> Option<EntityId> {
        self.subject
    }

    /// Every entry, by tick ascending.
    #[must_use]
    pub fn entries(&self) -> &[ChronicleEntry] {
        &self.entries
    }

    /// How many ticks the chronicle holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the chronicle holds nothing yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many entries were evicted to stay inside [`MAX_CHRONICLE_ENTRIES`].
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// The entry for one tick, if the chronicle still holds it.
    #[must_use]
    pub fn entry(&self, tick: Tick) -> Option<&ChronicleEntry> {
        self.entries
            .binary_search_by_key(&tick, ChronicleEntry::tick)
            .ok()
            .map(|index| &self.entries[index])
    }

    /// Record one fact.
    ///
    /// # Errors
    ///
    /// * [`ChronicleErrorCode::WrongSubject`] when the chronicle covers one subject and the fact is
    ///   about another — a fact is never re-attributed.
    /// * [`ChronicleErrorCode::TooManyFacts`] when the fact's tick already holds
    ///   [`MAX_FACTS_PER_ENTRY`] facts. The fact is refused, not swapped for an older one.
    ///
    /// A full chronicle does not fail: it evicts its earliest tick, counts the loss in
    /// [`Self::dropped`] and stores the fact. A refused fact leaves the chronicle untouched.
    pub fn record(&mut self, fact: Fact) -> Result<(), ChronicleError> {
        let mismatch = self.subject.filter(|subject| *subject != fact.subject);
        if let Some(subject) = mismatch {
            return Err(ChronicleError::new(
                ChronicleErrorCode::WrongSubject,
                format!("fact is about {}, chronicle covers {subject}", fact.subject),
            ));
        }
        match self
            .entries
            .binary_search_by_key(&fact.tick, ChronicleEntry::tick)
        {
            Ok(index) => {
                let entry = &mut self.entries[index];
                if entry.facts.len() >= MAX_FACTS_PER_ENTRY {
                    return Err(ChronicleError::new(
                        ChronicleErrorCode::TooManyFacts,
                        format!(
                            "tick {} already holds {MAX_FACTS_PER_ENTRY} facts",
                            fact.tick.get()
                        ),
                    ));
                }
                let slot = entry.facts.partition_point(|existing| {
                    canonical_order(existing, &fact) != Ordering::Greater
                });
                entry.facts.insert(slot, fact);
            }
            Err(index) => {
                let mut insert_at = index;
                if self.entries.len() >= MAX_CHRONICLE_ENTRIES {
                    self.entries.remove(0);
                    self.dropped = self.dropped.saturating_add(1);
                    insert_at = insert_at.saturating_sub(1);
                }
                self.entries.insert(
                    insert_at,
                    ChronicleEntry {
                        tick: fact.tick,
                        facts: vec![fact],
                    },
                );
            }
        }
        Ok(())
    }

    /// Build a chronicle from a slice of facts, in any order.
    ///
    /// # Errors
    ///
    /// The first [`ChronicleError`] [`Self::record`] returns for the slice taken in the given order
    /// — which is also why the caller should not depend on *which* fact is refused when a slice
    /// holds more than one conflict: the output is canonical, the refusal is by arrival.
    pub fn from_facts(facts: &[Fact]) -> Result<Self, ChronicleError> {
        let mut chronicle = Self::new();
        for fact in facts {
            chronicle.record(fact.clone())?;
        }
        Ok(chronicle)
    }

    /// The entries inside one window, by tick ascending.
    #[must_use]
    pub fn entries_in(&self, window: ChronicleWindow) -> Vec<&ChronicleEntry> {
        self.entries
            .iter()
            .filter(|entry| window.contains(entry.tick))
            .collect()
    }

    /// Report one window: how many ticks, how many facts, and the split by kind.
    #[must_use]
    pub fn summary_in(&self, window: ChronicleWindow) -> ChronicleSummary {
        let mut summary = ChronicleSummary::empty();
        for entry in &self.entries {
            if !window.contains(entry.tick) {
                continue;
            }
            summary.entries += 1;
            summary.facts += entry.len();
            for fact in &entry.facts {
                if let Some((_, count)) = summary
                    .by_kind
                    .iter_mut()
                    .find(|(kind, _)| *kind == fact.kind)
                {
                    *count += 1;
                }
            }
        }
        summary
    }
}
