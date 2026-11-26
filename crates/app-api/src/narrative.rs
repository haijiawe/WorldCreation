//! Attaching model prose to the proposals the world actually accepted.
//!
//! # The shape of this module
//!
//! Two things happen per candidate and they must not be confused with each other:
//!
//! 1. **The proposal is submitted.** `world-sim` decides — accepted, stale, expired, malformed.
//!    This module has no opinion and no bypass; it calls the same
//!    [`world_sim::WorldSession::submit_proposal`] every other author channel calls.
//! 2. **The prose is attached, if and only if the proposal was accepted.** The text is written to
//!    the side channel in `world-store`, keyed by the accepted proposal's observation tick and the
//!    next free sequence for that tick.
//!
//! The order matters. Prose is written *after* the decision, never before, so a rejected proposal
//! can never leave a sentence behind describing something that did not happen. And the text never
//! enters [`world_sim`]'s state at all — it cannot, because the only thing this module hands the
//! session is a [`ProposalEnvelope`], whose payload is a frozen intent record.
//!
//! # Why the store is optional
//!
//! A turn whose replies all failed validation carries no prose. In that case the caller passes
//! `None` and this module never opens the side channel, which keeps the no-narrative path (the
//! default: `AiPump::narrative` is off) byte-identical to what it was before narrative support
//! existed. When a text *is* present but no store was opened, that is a caller bug, and it is
//! reported as `NARRATIVE_STORE_UNAVAILABLE` rather than silently dropping the prose.
//!
//! # The read path
//!
//! Writing prose nobody can read is half a feature, so this module owns both halves of the side
//! channel: the [`submit_narrated`] write above and the batch read below
//! ([`NarrativeBatch`], served by [`crate::Workspace::narrative_query`] and the host's
//! `narrative_query` command). Three rules shape the read side:
//!
//! 1. **It never writes.** A read must not create the side channel, append a row or advance a
//!    tick. A world that never narrated has no `narrative.sqlite`, and reading it answers "no
//!    rows" instead of materialising an empty database behind the user's back.
//! 2. **It never decides what is true.** `intact` is recomputed from the stored text and the
//!    stored hash ([`NarrativeRow::is_intact`]) on every read, so the batch reports what the file
//!    says rather than what the writer intended.
//! 3. **It never hides a failure.** A side channel that exists but cannot be opened is an error
//!    carrying a stable `details.reason`, never an empty list pretending success.

use serde::{Deserialize, Serialize};
use world_domain::{ProposalEnvelope, Tick, WorldId};
use world_sim::WorldSession;
use world_store::{NarrativeRow, NarrativeStore, SqliteSaveSink};

use crate::ai::pump::Submission;
use crate::error::ApiError;

/// One proposal together with the prose the model produced for it, if any.
#[derive(Debug, Clone)]
pub struct NarratedCandidate {
    envelope: ProposalEnvelope,
    text: Option<String>,
}

impl NarratedCandidate {
    /// A candidate with no prose: the deterministic path.
    #[must_use]
    pub fn plain(envelope: ProposalEnvelope) -> Self {
        Self {
            envelope,
            text: None,
        }
    }

    /// A candidate with the model's sentence attached.
    #[must_use]
    pub fn narrated(envelope: ProposalEnvelope, text: impl Into<String>) -> Self {
        Self {
            envelope,
            text: Some(text.into()),
        }
    }

    /// The proposal to submit.
    #[must_use]
    pub fn envelope(&self) -> &ProposalEnvelope {
        &self.envelope
    }

    /// The prose, when there is any.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// `true` when this candidate carries prose that still has to be stored.
    #[must_use]
    pub fn has_text(&self) -> bool {
        self.text.is_some()
    }

    /// Splits the candidate back into its envelope and its prose.
    ///
    /// Used when a turn has to be put back for a later tick: the pump keeps envelopes and
    /// sentences in two separate lists, so both halves must be recovered, not just one.
    #[must_use]
    pub fn into_parts(self) -> (ProposalEnvelope, Option<String>) {
        (self.envelope, self.text)
    }
}

/// What happened to the prose in one turn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NarrativeAttach {
    /// Rows written to the side channel.
    pub attached: u32,
    /// Prose that was refused, with the reason in [`Self::last_code`].
    pub refused: u32,
    /// The stable code of the most recent refusal, if any.
    ///
    /// One of `STALE_PROPOSAL` (the world refused the proposal, so the sentence describes
    /// nothing), `DUPLICATE_NARRATIVE` (that proposal already has prose, or the slot was taken),
    /// `NARRATIVE_STORE_UNAVAILABLE` (prose present but no store was opened).
    pub last_code: Option<&'static str>,
}

impl NarrativeAttach {
    /// Records one refusal.
    fn refuse(&mut self, code: &'static str) {
        self.refused = self.refused.saturating_add(1);
        self.last_code = Some(code);
    }
}

/// Submits every candidate and stores the prose of the ones the world accepted.
///
/// Returns the [`Submission`] delta (the same counters
/// [`crate::ai::pump::submit_candidates`] returns, so `AiPumpReport` keeps its meaning) and the
/// [`NarrativeAttach`] describing what happened to the prose.
///
/// # Determinism
///
/// Nothing here is observable to the simulation: the side-channel write happens after
/// `submit_proposal` returned and touches a different file, so `state_hash` for a given seed is
/// unchanged by whether narrative mode is on.
pub fn submit_narrated(
    session: &mut WorldSession<SqliteSaveSink>,
    mut store: Option<&mut NarrativeStore>,
    candidates: &[NarratedCandidate],
) -> (Submission, NarrativeAttach) {
    let applied_before = session.proposals_applied();
    let rejected_before = session.proposals_rejected();
    let expired_before = session.proposals_expired();

    let mut attach = NarrativeAttach::default();
    for candidate in candidates {
        let outcome = session.submit_proposal(candidate.envelope.clone());
        let Some(text) = candidate.text() else {
            continue;
        };
        // The world's decision first, and only then the prose. A refused proposal has nothing for
        // the sentence to describe, so it is refused with the world's own code.
        let accepted = match &outcome {
            Ok(decision) if decision.is_accepted() => true,
            Ok(decision) => {
                attach.refuse(decision.code());
                false
            }
            Err(_) => {
                attach.refuse("PROPOSAL_NOT_SUBMITTED");
                false
            }
        };
        if !accepted {
            continue;
        }
        let Some(target) = store.as_deref_mut() else {
            attach.refuse("NARRATIVE_STORE_UNAVAILABLE");
            continue;
        };
        let tick = candidate.envelope.base_tick();
        let world_id = candidate.envelope.world_id();
        let sequence = match target.next_sequence(world_id, tick) {
            Ok(sequence) => sequence,
            Err(_) => {
                attach.refuse("NARRATIVE_STORE_UNAVAILABLE");
                continue;
            }
        };
        let row = NarrativeRow::new(
            world_id,
            tick,
            sequence,
            candidate.envelope.proposal_id().as_str(),
            candidate.envelope.subject_id().to_string(),
            candidate.envelope.kind().as_str(),
            text,
        );
        match target.append(&row) {
            Ok(()) => attach.attached = attach.attached.saturating_add(1),
            Err(error) => attach.refuse(error.code()),
        }
    }

    let submission = Submission {
        submitted: narrow(
            session.proposals_applied() - applied_before + session.proposals_rejected()
                - rejected_before
                + session.proposals_expired()
                - expired_before,
        ),
        accepted: narrow(session.proposals_applied() - applied_before),
        rejected: narrow(session.proposals_rejected() - rejected_before),
        expired: narrow(session.proposals_expired() - expired_before),
    };
    (submission, attach)
}

/// Saturates a counter delta to `u32`, like `AiPumpReport`'s fields.
fn narrow(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

// --------------------------------------------------------------------------------- read path

/// The `limit` a narrative read gets when the request omits one.
pub const DEFAULT_NARRATIVE_LIMIT: u32 = 200;

/// The largest `limit` the API serves.
///
/// Larger requests are clamped, not refused: a reader asking for more rows than the cap wants
/// the same thing as one asking for exactly the cap, so an error would only invent a failure.
pub const MAX_NARRATIVE_LIMIT: u32 = 1000;

/// `details.reason` for a `world_id` that names no world on disk.
///
/// The same string `export` uses, so one UI branch covers every "that world is not here".
pub const REASON_WORLD_NOT_FOUND: &str = crate::export::cards::REASON_WORLD_NOT_FOUND;

/// `details.reason` for a side channel that should be readable but is not.
///
/// Verbatim the code [`NarrativeAttach::last_code`] already reports on the write side
/// (JOB-0009), so one failure keeps one name across both halves of the channel.
pub const REASON_STORE_UNAVAILABLE: &str = "NARRATIVE_STORE_UNAVAILABLE";

/// One narrative read request (§3.2 of the narrative contract).
///
/// Every field is optional because the three "everything" answers are the useful ones: the
/// open world, its whole history, and the default page size.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrativeRequest {
    /// The world to read, in 32-digit hex. `None` reads the world the workspace has open.
    pub world_id: Option<String>,
    /// One tick to read. `None` reads the whole world.
    pub tick: Option<u64>,
    /// Requested row count; [`DEFAULT_NARRATIVE_LIMIT`] when omitted, capped at
    /// [`MAX_NARRATIVE_LIMIT`].
    pub limit: Option<u32>,
}

/// One piece of prose as it crosses the IPC boundary (§3.2).
///
/// Deliberately not [`NarrativeRow`]: that type is the store's record and carries fields
/// (`subject`, `kind`, `world_id` per row) a reader does not need, and keeping a DTO here means
/// the wire shape cannot drift when the store's schema grows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrativeRowDto {
    /// The tick the situation was observed at.
    pub tick: u64,
    /// Position within that tick, counting from zero.
    pub sequence: u64,
    /// The accepted proposal this sentence describes.
    pub proposal_id: String,
    /// The prose, verbatim.
    pub text: String,
    /// `blake3(text)` as 64 lowercase hex digits.
    pub text_hash: String,
    /// Whether the stored hash still matches the stored text (§3.2).
    pub intact: bool,
}

/// One page of the side channel (§3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrativeBatch {
    /// The world that was read, in 32-digit hex.
    pub world_id: String,
    /// The tick that was asked for, or `None` for a whole-world read.
    pub tick: Option<u64>,
    /// The prose itself, at most `limit` rows.
    pub rows: Vec<NarrativeRowDto>,
    /// How many rows the world (or that tick) holds, independent of `limit`.
    pub total: u64,
    /// `true` when `rows` is a truncated view, i.e. `total > rows.len()`.
    pub truncated: bool,
}

impl From<NarrativeRow> for NarrativeRowDto {
    fn from(row: NarrativeRow) -> Self {
        // Read before any field moves: the check borrows both `text` and `text_hash`.
        let intact = row.is_intact();
        Self {
            tick: row.tick.get(),
            sequence: row.sequence,
            proposal_id: row.proposal_id,
            text: row.text,
            text_hash: hex32(&row.text_hash),
            intact,
        }
    }
}

/// The row cap a request actually gets: default when omitted, cap when `0` or over the cap.
#[must_use]
pub fn narrative_limit(requested: Option<u32>) -> u32 {
    match requested {
        None => DEFAULT_NARRATIVE_LIMIT,
        Some(0) => MAX_NARRATIVE_LIMIT,
        Some(limit) => limit.min(MAX_NARRATIVE_LIMIT),
    }
}

/// The answer for a world whose side channel was never created: no rows, and nothing written.
#[must_use]
pub fn empty_narrative_batch(world_id: WorldId, tick: Option<Tick>) -> NarrativeBatch {
    NarrativeBatch {
        world_id: world_id.to_hex(),
        tick: tick.map(Tick::get),
        rows: Vec::new(),
        total: 0,
        truncated: false,
    }
}

/// Reads one page of a world's side channel (§3.2).
///
/// `store` is the world's side channel, or `None` when the caller could not open one. `None` is
/// an error rather than an empty page: "the prose is unreachable" and "there is no prose" are
/// different answers, and the panel can only offer the right remedy for the first one.
///
/// `total` is the real count — [`NarrativeStore::count`] for a whole-world read, and the full
/// row count of that tick for a tick-scoped one — so it does not move with `limit`.
///
/// # Errors
///
/// [`ApiError`] with [`crate::ErrorCode::Internal`] when `store` is `None`, or with
/// [`crate::ErrorCode::Internal`] and the store's own message when a read fails.
pub fn narrative_batch(
    world_id: WorldId,
    tick: Option<Tick>,
    limit: Option<u32>,
    store: Option<&NarrativeStore>,
    correlation_id: &str,
) -> Result<NarrativeBatch, ApiError> {
    // Counting seam: an attempt, not a success, because "the panel showed no prose" is
    // exactly the case a diagnostics package is asked about.
    let outcome = narrative_batch_inner(world_id, tick, limit, store, correlation_id);
    crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::NarrativeQuery);
    if let Err(error) = &outcome {
        crate::diagnostics::record_error(error, "narrative_query");
    }
    outcome
}

/// The body of [`narrative_batch`], without the counting seam.
fn narrative_batch_inner(
    world_id: WorldId,
    tick: Option<Tick>,
    limit: Option<u32>,
    store: Option<&NarrativeStore>,
    correlation_id: &str,
) -> Result<NarrativeBatch, ApiError> {
    let limit = narrative_limit(limit);
    let Some(store) = store else {
        return Err(store_unavailable(
            format!(
                "the narrative side channel of world {} is not open",
                world_id.to_hex()
            ),
            correlation_id,
        ));
    };

    let (mut rows, total) = match tick {
        Some(tick) => {
            let rows = store
                .rows_for_tick(world_id, tick)
                .map_err(|error| read_failure(world_id, Some(tick), &error, correlation_id))?;
            let total = u64::try_from(rows.len()).unwrap_or(u64::MAX);
            (rows, total)
        }
        None => {
            let total = store
                .count(world_id)
                .map_err(|error| read_failure(world_id, None, &error, correlation_id))?;
            let rows = store
                .rows_for_world(world_id)
                .map_err(|error| read_failure(world_id, None, &error, correlation_id))?;
            (rows, total)
        }
    };

    rows.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    // Compared against what is actually returned, which is why it is computed after the cut:
    // three stored rows served with `limit = 2` is exactly the case this flag names.
    let truncated = total > u64::try_from(rows.len()).unwrap_or(u64::MAX);

    Ok(NarrativeBatch {
        world_id: world_id.to_hex(),
        tick: tick.map(Tick::get),
        rows: rows.into_iter().map(NarrativeRowDto::from).collect(),
        total,
        truncated,
    })
}

/// The §3.3 error for a `world_id` that names no world on disk.
#[must_use]
pub fn world_not_found(message: impl Into<String>, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(message, correlation_id)
        .with_details(serde_json::json!({ "reason": REASON_WORLD_NOT_FOUND }))
}

/// The §3.3 error for a side channel that cannot be opened or read as a store.
#[must_use]
pub fn store_unavailable(message: impl Into<String>, correlation_id: &str) -> ApiError {
    ApiError::internal(message, correlation_id)
        .with_details(serde_json::json!({ "reason": REASON_STORE_UNAVAILABLE }))
}

/// Wraps a store read failure, keeping the underlying error in the message (§3.3).
fn read_failure(
    world_id: WorldId,
    tick: Option<Tick>,
    source: &impl std::fmt::Display,
    correlation_id: &str,
) -> ApiError {
    let scope = match tick {
        Some(tick) => format!("at tick {}", tick.get()),
        None => "for the whole world".to_string(),
    };
    ApiError::internal(
        format!(
            "cannot read the narrative side channel of world {} {scope}: {source}",
            world_id.to_hex()
        ),
        correlation_id,
    )
}

/// `bytes` as 64 lowercase hex digits, the same text form `blake3` prints.
fn hex32(bytes: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(64);
    for byte in bytes {
        // Writing into a `String` cannot fail.
        let _ = write!(text, "{byte:02x}");
    }
    text
}
