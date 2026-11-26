//! User satisfaction feedback and its windowed statistics: the pure logic for CAP-118
//! (`用户满意度反馈与统计`, agent side).
//!
//! # What this module is
//!
//! A [`SatisfactionEntry`] is one rating a user gave, plus an optional comment and the tick the
//! caller observed it at. [`SatisfactionLog`] is the bounded store, and
//! [`SatisfactionLog::stats_in`] is the windowed report over it: `count`, a mean in thousandths of
//! a rating point, the nearest-rank `p50`/`p90`, the `min`/`max` and a five-bucket histogram.
//!
//! The old implementation was an HTTP router (`api/routers/satisfaction.ts`): a POST that validated
//! and stored, a GET that filtered by an `hours` window and averaged. Only the decisions move here.
//! The request line, the JSON body and the process-lifetime store stay in the caller.
//!
//! # The one rule: this module decides, its caller acts
//!
//! `agent-runtime` is `io_free` (see `docs/dependency-rules.json`), so nothing here reads a clock,
//! opens a file, listens on a socket or reads an environment variable. That is the boundary, not a
//! gap:
//!
//! * **Time is a parameter.** An entry carries the [`Tick`] its caller observed; a window is two
//!   ticks the caller chose. This module never asks what time it is, so a store replayed from the
//!   same ticks produces the same report forever.
//! * **Storage is a parameter.** [`SatisfactionLog`] is a plain value the caller owns, keeps for as
//!   long as it wants and swaps out. There is no global store and no lock.
//! * **Transport is the caller's job.** Parsing a request, choosing the status code and rendering
//!   the report belong to `app-api`.
//!
//! # Validation is a closed gate
//!
//! Every refusal is one variant of [`SatisfactionErrorCode`] (8 codes), each with a stable
//! spelling, and the checks run in a frozen order: the rating first (it is the required field), then
//! the session identifier, then the comment. A caller that sends two problems learns about the
//! first one only, which is what makes the order observable in a test.
//!
//! Where the old router *coerced* (it clamped a rating into `1..=5` with `Math.max`/`Math.min` and
//! truncated a comment to 200 characters), this module *refuses*. Silent coercion rewrites what a
//! user said and makes a bad client look like a good one; a [`SatisfactionErrorCode::RatingOutOfRange`]
//! or [`SatisfactionErrorCode::FieldTooLong`] tells the caller exactly what to fix.
//!
//! # Bounded storage
//!
//! At most [`MAX_SATISFACTION_ENTRIES`] entries are kept — the same number the old router used
//! (`SATISFACTION_MAX_ENTRIES = 10_000`). When the store is full, [`SatisfactionLog::record`]
//! evicts the *oldest inserted* entry and counts it in [`SatisfactionLog::dropped`], so the bound
//! is on the memory, never on the count of what happened. Eviction is by insertion order, not by
//! tick order: the store never reorders what it was given.
//!
//! A log read back from bytes cannot evict anything (eviction is an act of recording), so
//! deserialisation refuses a payload that already breaks the bound instead of quietly shrinking it:
//! that is [`SatisfactionErrorCode::TooManyEntries`].
//!
//! # Determinism
//!
//! Statistics are a single pass over the stored entries, accumulated into a fixed
//! `[u32; RATING_BUCKETS]` histogram. There is no sort, no hash map, no float and no iteration over
//! anything whose order is unspecified, so two logs with the same entries report identical values —
//! and the percentiles are defined by nearest rank, not by an interpolating library call.
//!
//! # Deliberate gaps (recorded, not hidden)
//!
//! * **No wall clock.** "Last 168 hours" is a caller-side translation from hours to a [`Tick`]
//!   window; this module only knows ticks.
//! * **No persistence and no locking.** The store is a value; keeping it, sharing it and writing it
//!   down are the caller's decisions.
//! * **No free-text rejection.** A comment is user prose, so it is bounded and checked for control
//!   characters but not for markup: the crate renders text as text.

use std::fmt;

use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::importer::{ImportFinding, scan};

/// Most entries one [`SatisfactionLog`] keeps before evicting the oldest.
pub const MAX_SATISFACTION_ENTRIES: usize = 10_000;

/// Longest session identifier, in bytes.
pub const MAX_SATISFACTION_SESSION_BYTES: usize = 64;

/// Longest comment kept, in bytes.
pub const MAX_SATISFACTION_COMMENT_BYTES: usize = 200;

/// Lowest accepted rating.
pub const RATING_MIN: u8 = 1;

/// Highest accepted rating.
pub const RATING_MAX: u8 = 5;

/// How many buckets the histogram has: one per accepted rating.
pub const RATING_BUCKETS: usize = 5;

/// Every accepted rating, ascending, so `RATINGS[i]` is the rating `i + 1`.
const RATINGS: [Rating; RATING_BUCKETS] = [
    Rating(RATING_MIN),
    Rating(2),
    Rating(3),
    Rating(4),
    Rating(RATING_MAX),
];

/// A validated rating: an integer in `RATING_MIN..=RATING_MAX`.
///
/// There is no unchecked constructor, and deserialisation runs the same check (`try_from`), so
/// every `Rating` value that exists is in range and the statistics never have to re-check one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Rating(u8);

impl Rating {
    /// The lowest accepted rating.
    pub const MIN: Self = Self(RATING_MIN);

    /// The highest accepted rating.
    pub const MAX: Self = Self(RATING_MAX);

    /// Validate and wrap a rating.
    ///
    /// # Errors
    ///
    /// [`SatisfactionErrorCode::RatingOutOfRange`] when `value` is outside
    /// `RATING_MIN..=RATING_MAX`.
    pub fn new(value: u8) -> Result<Self, SatisfactionError> {
        if !(RATING_MIN..=RATING_MAX).contains(&value) {
            return Err(SatisfactionError::new(
                SatisfactionErrorCode::RatingOutOfRange,
                format!("rating is {value}, accepted range is {RATING_MIN}..={RATING_MAX}"),
            ));
        }
        Ok(Self(value))
    }

    /// The rating as a number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The zero-based histogram bucket this rating falls in.
    #[must_use]
    fn bucket(self) -> usize {
        usize::from(self.0) - usize::from(RATING_MIN)
    }
}

impl TryFrom<u8> for Rating {
    type Error = SatisfactionError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Rating> for u8 {
    fn from(rating: Rating) -> Self {
        rating.0
    }
}

/// The closed set of satisfaction failures.
///
/// Every variant has a stable spelling ([`Self::as_str`]) so a report, an audit filter and a test
/// assertion can name the same failure, and nothing here is a free-text message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SatisfactionErrorCode {
    /// The rating was absent. It is the one required field.
    MissingRating,
    /// The rating is outside `RATING_MIN..=RATING_MAX`.
    RatingOutOfRange,
    /// The session identifier is empty or whitespace.
    EmptySession,
    /// A text field is longer than its limit.
    FieldTooLong,
    /// A text field carries a control character or a bidi override.
    ControlCharacter,
    /// A text field carries active markup or a suspicious URI shape.
    ForbiddenMarkup,
    /// A statistics window ends before it starts.
    BackwardsWindow,
    /// A stored log holds more than [`MAX_SATISFACTION_ENTRIES`] entries.
    TooManyEntries,
}

impl SatisfactionErrorCode {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::MissingRating,
        Self::RatingOutOfRange,
        Self::EmptySession,
        Self::FieldTooLong,
        Self::ControlCharacter,
        Self::ForbiddenMarkup,
        Self::BackwardsWindow,
        Self::TooManyEntries,
    ];

    /// The stable lowercase name stored in reports and shown in the UI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingRating => "satisfaction_missing_rating",
            Self::RatingOutOfRange => "satisfaction_rating_out_of_range",
            Self::EmptySession => "satisfaction_empty_session",
            Self::FieldTooLong => "satisfaction_field_too_long",
            Self::ControlCharacter => "satisfaction_control_character",
            Self::ForbiddenMarkup => "satisfaction_forbidden_markup",
            Self::BackwardsWindow => "satisfaction_backwards_window",
            Self::TooManyEntries => "satisfaction_too_many_entries",
        }
    }
}

impl fmt::Display for SatisfactionErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One satisfaction failure: a closed code and a bounded detail.
///
/// The detail names the field and the count — never the offending payload. Echoing a comment into
/// an error message is how a validation report becomes a copy of user text in a log file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SatisfactionError {
    code: SatisfactionErrorCode,
    detail: String,
}

impl SatisfactionError {
    /// Longest detail kept, in bytes.
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// Build an error, truncating the detail on a character boundary.
    #[must_use]
    pub fn new(code: SatisfactionErrorCode, detail: impl Into<String>) -> Self {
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
    pub const fn code(&self) -> SatisfactionErrorCode {
        self.code
    }

    /// The detail.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for SatisfactionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for SatisfactionError {}

/// Validate one free-text field against its byte limit and the crate's hard import findings.
///
/// `allow_blank` separates a field that carries meaning (a session id) from one that may be empty
/// (a comment nobody wrote).
fn check_text(
    place: &str,
    text: &str,
    limit: usize,
    allow_blank: bool,
) -> Result<(), SatisfactionError> {
    if !allow_blank && text.trim().is_empty() {
        return Err(SatisfactionError::new(
            SatisfactionErrorCode::EmptySession,
            format!("{place} is empty"),
        ));
    }
    if text.len() > limit {
        return Err(SatisfactionError::new(
            SatisfactionErrorCode::FieldTooLong,
            format!("{place} is {} bytes, limit {limit}", text.len()),
        ));
    }
    for (finding, count) in scan(text).findings() {
        if !finding.is_hard() {
            continue;
        }
        let code = match finding {
            ImportFinding::ControlCharacter | ImportFinding::BidiControl => {
                SatisfactionErrorCode::ControlCharacter
            }
            _ => SatisfactionErrorCode::ForbiddenMarkup,
        };
        return Err(SatisfactionError::new(
            code,
            format!("{place} carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// One recorded rating.
///
/// Fields are private because the invariants are the point: a value that exists has a rating in
/// range and text that fits its bounds, so the store and the report never re-validate.
/// Deserialisation goes through the same checks (`try_from`), so a hand-edited payload that breaks
/// a bound is refused rather than stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SatisfactionEntryWire")]
pub struct SatisfactionEntry {
    tick: Tick,
    session: String,
    rating: Rating,
    comment: String,
}

impl SatisfactionEntry {
    /// Validate and build one entry.
    ///
    /// # Errors
    ///
    /// The checks run in a frozen order and stop at the first failure:
    ///
    /// 1. the rating — [`SatisfactionErrorCode::MissingRating`] when `rating` is `None`, then
    ///    [`SatisfactionErrorCode::RatingOutOfRange`];
    /// 2. the session id — [`SatisfactionErrorCode::EmptySession`],
    ///    [`SatisfactionErrorCode::FieldTooLong`], [`SatisfactionErrorCode::ControlCharacter`] or
    ///    [`SatisfactionErrorCode::ForbiddenMarkup`];
    /// 3. the comment, with the same three text codes but empty allowed.
    pub fn new(
        tick: Tick,
        session: impl Into<String>,
        rating: Option<u8>,
        comment: impl Into<String>,
    ) -> Result<Self, SatisfactionError> {
        let Some(rating) = rating else {
            return Err(SatisfactionError::new(
                SatisfactionErrorCode::MissingRating,
                "rating is required",
            ));
        };
        let rating = Rating::new(rating)?;
        let session = session.into();
        ensure_session(&session)?;
        let comment = comment.into();
        check_text("comment", &comment, MAX_SATISFACTION_COMMENT_BYTES, true)?;
        Ok(Self {
            tick,
            session,
            rating,
            comment,
        })
    }

    /// The tick the caller observed this rating at.
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// The session identifier the rating came from.
    #[must_use]
    pub fn session(&self) -> &str {
        &self.session
    }

    /// The rating.
    #[must_use]
    pub const fn rating(&self) -> Rating {
        self.rating
    }

    /// The comment, which may be empty.
    #[must_use]
    pub fn comment(&self) -> &str {
        &self.comment
    }
}

/// Validate a session identifier.
fn ensure_session(session: &str) -> Result<(), SatisfactionError> {
    check_text("session", session, MAX_SATISFACTION_SESSION_BYTES, false)
}

/// The persisted shape of [`SatisfactionEntry`], re-validated on the way in.
#[derive(Deserialize)]
struct SatisfactionEntryWire {
    tick: Tick,
    session: String,
    rating: u8,
    comment: String,
}

impl TryFrom<SatisfactionEntryWire> for SatisfactionEntry {
    type Error = SatisfactionError;

    fn try_from(wire: SatisfactionEntryWire) -> Result<Self, Self::Error> {
        Self::new(wire.tick, wire.session, Some(wire.rating), wire.comment)
    }
}

/// A half-open tick window: `from <= tick < to`.
///
/// Half-open matches the rest of the crate (a capability grant, an approval) and makes adjacent
/// windows tile without double counting an entry that sits exactly on the boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SatisfactionWindow {
    from: Tick,
    to: Tick,
}

impl SatisfactionWindow {
    /// Build a window.
    ///
    /// # Errors
    ///
    /// [`SatisfactionErrorCode::BackwardsWindow`] when `to` is before `from`. An empty window
    /// (`from == to`) is legal and reports zero entries.
    pub fn new(from: Tick, to: Tick) -> Result<Self, SatisfactionError> {
        if to < from {
            return Err(SatisfactionError::new(
                SatisfactionErrorCode::BackwardsWindow,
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

    /// How many ticks the window spans.
    #[must_use]
    pub fn span(&self) -> u64 {
        self.to.get().saturating_sub(self.from.get())
    }
}

/// The report for one window.
///
/// An empty window reports `count == 0`, `mean_milli_rating == 0`, `None` percentiles and an
/// all-zero histogram — the same shape the old router sent (`{count: 0, avg_rating: 0}`), widened
/// with the distribution so a caller does not have to recompute it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SatisfactionStats {
    /// How many entries fell in the window.
    pub count: u32,
    /// The mean rating in thousandths of a point: `3500` is `3.5`.
    ///
    /// Integer division, so the value is truncated towards zero and never a float.
    pub mean_milli_rating: u32,
    /// The nearest-rank 50th percentile, or `None` when the window is empty.
    pub p50: Option<Rating>,
    /// The nearest-rank 90th percentile, or `None` when the window is empty.
    pub p90: Option<Rating>,
    /// The lowest rating in the window, or `None` when the window is empty.
    pub min: Option<Rating>,
    /// The highest rating in the window, or `None` when the window is empty.
    pub max: Option<Rating>,
    /// How many entries carried each rating, indexed by `rating - RATING_MIN`.
    pub histogram: [u32; RATING_BUCKETS],
}

impl SatisfactionStats {
    /// The report for a window that held nothing.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            count: 0,
            mean_milli_rating: 0,
            p50: None,
            p90: None,
            min: None,
            max: None,
            histogram: [0; RATING_BUCKETS],
        }
    }

    /// Whether the window held nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }
}

impl Default for SatisfactionStats {
    fn default() -> Self {
        Self::empty()
    }
}

/// The nearest rank for a percentile: `ceil(percentile * count / 100)`, clamped into `1..=count`.
fn nearest_rank(count: u32, percentile: u32) -> u32 {
    let scaled = u64::from(percentile) * u64::from(count);
    let rank = scaled.div_ceil(100);
    let bounded = rank.clamp(1, u64::from(count));
    u32::try_from(bounded).unwrap_or(count)
}

/// The rating at a percentile of `histogram`, whose buckets already sum to `count`.
fn percentile_of(histogram: &[u32; RATING_BUCKETS], count: u32, percentile: u32) -> Rating {
    let rank = nearest_rank(count, percentile);
    let mut seen: u32 = 0;
    for (bucket, hits) in histogram.iter().enumerate() {
        seen = seen.saturating_add(*hits);
        if seen >= rank {
            return RATINGS[bucket];
        }
    }
    Rating::MAX
}

/// The bounded store of every rating a caller recorded.
///
/// A plain value: the caller owns it, decides how long it lives and can swap it out. Recording past
/// [`MAX_SATISFACTION_ENTRIES`] evicts, so the memory is bounded and the count of evictions is
/// visible in [`Self::dropped`] rather than lost.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SatisfactionLogWire")]
pub struct SatisfactionLog {
    entries: Vec<SatisfactionEntry>,
    dropped: u64,
}

impl SatisfactionLog {
    /// An empty store.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            dropped: 0,
        }
    }

    /// Validate and record one submission, in the frozen check order of
    /// [`SatisfactionEntry::new`].
    ///
    /// # Errors
    ///
    /// Any [`SatisfactionError`] from [`SatisfactionEntry::new`]; a refused submission leaves the
    /// store untouched.
    pub fn submit(
        &mut self,
        tick: Tick,
        session: impl Into<String>,
        rating: Option<u8>,
        comment: impl Into<String>,
    ) -> Result<(), SatisfactionError> {
        let entry = SatisfactionEntry::new(tick, session, rating, comment)?;
        self.record(entry);
        Ok(())
    }

    /// Store an already-validated entry, evicting the oldest when the store is full.
    ///
    /// Eviction is by insertion order: the store never reorders what it was handed, so an entry
    /// that arrives with a tick older than its neighbours still leaves in the order it arrived.
    pub fn record(&mut self, entry: SatisfactionEntry) {
        if self.entries.len() >= MAX_SATISFACTION_ENTRIES {
            self.entries.remove(0);
            self.dropped = self.dropped.saturating_add(1);
        }
        self.entries.push(entry);
    }

    /// Every stored entry, oldest insertion first.
    #[must_use]
    pub fn entries(&self) -> &[SatisfactionEntry] {
        &self.entries
    }

    /// How many entries are stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many entries were evicted to stay inside the bound.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// The most recently stored entry.
    #[must_use]
    pub fn last(&self) -> Option<&SatisfactionEntry> {
        self.entries.last()
    }

    /// Report over one tick window.
    ///
    /// One pass over the stored entries, accumulated into a fixed histogram: no sort, no hash map,
    /// no float. The cost is linear in the stored entries (at most [`MAX_SATISFACTION_ENTRIES`]).
    #[must_use]
    pub fn stats_in(&self, window: SatisfactionWindow) -> SatisfactionStats {
        let mut histogram = [0u32; RATING_BUCKETS];
        let mut count: u32 = 0;
        let mut sum: u64 = 0;
        for entry in &self.entries {
            if !window.contains(entry.tick) {
                continue;
            }
            let value = entry.rating.get();
            count = count.saturating_add(1);
            sum = sum.saturating_add(u64::from(value));
            histogram[entry.rating.bucket()] = histogram[entry.rating.bucket()].saturating_add(1);
        }
        if count == 0 {
            return SatisfactionStats::empty();
        }
        let mean_milli_rating = u32::try_from((sum * 1_000) / u64::from(count)).unwrap_or(0);
        let lowest = histogram.iter().position(|hits| *hits > 0);
        let highest = histogram.iter().rposition(|hits| *hits > 0);
        SatisfactionStats {
            count,
            mean_milli_rating,
            p50: Some(percentile_of(&histogram, count, 50)),
            p90: Some(percentile_of(&histogram, count, 90)),
            min: lowest.map(|bucket| RATINGS[bucket]),
            max: highest.map(|bucket| RATINGS[bucket]),
            histogram,
        }
    }
}

/// The persisted shape of [`SatisfactionLog`], re-validated on the way in.
#[derive(Deserialize)]
struct SatisfactionLogWire {
    entries: Vec<SatisfactionEntry>,
    dropped: u64,
}

impl TryFrom<SatisfactionLogWire> for SatisfactionLog {
    type Error = SatisfactionError;

    fn try_from(wire: SatisfactionLogWire) -> Result<Self, Self::Error> {
        if wire.entries.len() > MAX_SATISFACTION_ENTRIES {
            return Err(SatisfactionError::new(
                SatisfactionErrorCode::TooManyEntries,
                format!(
                    "log holds {} entries, limit {MAX_SATISFACTION_ENTRIES}",
                    wire.entries.len()
                ),
            ));
        }
        Ok(Self {
            entries: wire.entries,
            dropped: wire.dropped,
        })
    }
}
