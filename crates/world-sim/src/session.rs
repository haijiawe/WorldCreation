//! The owned simulation session: a [`WorldState`] carried between saves by a state machine.
//!
//! A [`WorldSession`] is the only object in the workspace that owns a mutable world *between*
//! ticks. It owns the registry, the save port, and a replay trace, and it refuses any call that
//! would be legal only in another state, naming both states in the error.
//!
//! # States
//!
//! ```text
//! Loading ──▶ Ready ──▶ Running ⇄ Paused
//!    │          │         │   ▲       │
//!    │          │         ▼   │       │
//!    │          │       Saving ───────┘   (a save returns to the state it left)
//!    ▼          ▼         │
//!  Failed ◀─────┴─────────┘              any state ──▶ Closed
//! ```
//!
//! * `Backpressured` is **not** a state: it is the sub-state of `Running` described by
//!   [`WorldSession::backpressure`]. A `Running` session always accepts `advance`; what changes
//!   is how many ticks one call is allowed to run before it reports the remainder back.
//! * `Failed` is terminal for the forward path: `start`, `pause`, `resume`, `advance` and
//!   `save` are all refused. The two recovery operations ([`WorldSession::load_generation`],
//!   [`WorldSession::load_previous`]) and [`WorldSession::close`] are the documented exceptions,
//!   because a failed save is exactly the situation they exist for.
//! * `Closed` is terminal for everything. [`WorldSession::close`] is idempotent and never
//!   flushes; a caller that wants a final save must call [`WorldSession::save`] first.
//!
//! # Ticking and backpressure
//!
//! One [`WorldSession::advance`] call runs at most [`WorldSession::tick_budget`] ticks (a
//! `NonZeroU32`, [`DEFAULT_TICK_BUDGET`] by default). When the request is larger than the budget
//! the call still succeeds: it returns the outcomes it ran and records a [`Backpressure`] receipt
//! describing how many ticks are still owed. The world stands exactly at the last produced tick,
//! [`crate::tick::advance_once`] is atomic per tick, and the receipt names the tick the next
//! produced outcome will carry — so a retry resumes on the pending tick and no tick is ever
//! skipped, half-run or run twice.
//!
//! # Saving
//!
//! [`WorldSession::save`] walks the save port strictly in the order the frozen [`SaveSink`]
//! contract requires:
//!
//! 1. encode `postcard(WorldState)` — the payload the snapshot format is defined over;
//! 2. `sink.write_snapshot(world_id, tick, revision, payload)` — bytes first, no index change;
//! 3. `sink.commit_pointer(&meta)` — the index moves in one transaction, pointing at bytes that
//!    already exist.
//!
//! If any step fails the session enters `Failed` and reports which step failed in
//! [`SessionError::Save`]. The in-memory world is never advanced, rolled back or dropped by a
//! failed save: it stays readable through [`WorldSession::world`] and can be saved again from a
//! fresh session.
//!
//! # Replay
//!
//! A session keeps a [`WorldState`] to re-advance from (its *baseline*: the state it was
//! constructed with or last loaded from) plus a contiguous trace of `(tick, revision,
//! state_hash)` for every tick it advanced since. [`WorldSession::replay_to`] re-advances a
//! scratch copy of the baseline and compares the trace entry by entry; the first mismatch is a
//! [`SessionError::ReplayDiverged`] carrying the tick and both hashes, never a warning. Replay
//! never mutates the live world, so a divergence does not damage the session.
//!
//! Loads are checked against the same trace: loading a generation whose payload decodes to a
//! different hash for a tick this session already advanced through is a divergence, which is how
//! a corrupted or forged save entered through the port is caught before it replaces the world.
//!
//! # Boundaries
//!
//! This module contains no clock, no filesystem and no database access; the only IO it can
//! perform is through the [`SaveSink`] it was given, and it can only reach the states above.
//! Every collection it iterates is a `BTreeMap`-backed part of [`WorldState`] or a `Vec` in tick
//! order, so the session adds no nondeterminism of its own.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;

use world_domain::{ProposalEnvelope, ProposalId, Revision, Tick, WorldId};
use world_store::Codec;
use world_store::saves::{SaveError, SaveMeta, SaveSink};

use crate::change::ChangeSet;
use crate::error::SimError;
use crate::projection::state_hash;
use crate::proposal::{self, AcceptedProposal, ProposalOutcome};
use crate::registry::SystemRegistry;
use crate::state::WorldState;
use crate::tick::{TickOutcome, advance_once};

/// The number of ticks one [`WorldSession::advance`] call runs before it reports backpressure.
///
/// The budget exists so that a single call cannot monopolise a UI frame; it is a per-call limit,
/// not a per-session one, and a retry starts a fresh budget.
pub const DEFAULT_TICK_BUDGET: NonZeroU32 = NonZeroU32::new(10_000).unwrap();

/// The state of a [`WorldSession`].
///
/// `Backpressured` is deliberately absent: it is a sub-state of [`SessionState::Running`]
/// carried by [`WorldSession::backpressure`], not a state a session can be in *instead of*
/// running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SessionState {
    /// The session exists but no world has been adopted yet: `WorldSession::loading` without a
    /// completed load. Only `finish_loading` and `close` are accepted.
    Loading,
    /// A world is owned and verified; `start` moves to [`SessionState::Running`].
    Ready,
    /// Ticks are accepted. May carry a [`Backpressure`] sub-state.
    Running,
    /// Ticks are refused until `resume`. A pause runs no tick and a resume replays none.
    Paused,
    /// A save is in flight. Only the save that entered this state leaves it.
    Saving,
    /// The last save or load failed. Terminal for the forward path; recover with
    /// [`WorldSession::load_generation`] / [`WorldSession::load_previous`], or close.
    Failed,
    /// The session is finished. Every operation but `close` is refused.
    Closed,
}

impl SessionState {
    /// Whether [`WorldSession::advance`] is accepted in this state.
    ///
    /// Only [`SessionState::Running`] accepts ticks; a backpressured session is still `Running`.
    #[must_use]
    pub const fn accepts_ticks(self) -> bool {
        matches!(self, Self::Running)
    }

    /// Whether the session owns a world in this state.
    ///
    /// `false` only while loading, where [`WorldSession::world`] returns a placeholder.
    #[must_use]
    pub const fn has_world(self) -> bool {
        !matches!(self, Self::Loading)
    }
}

impl fmt::Display for SessionState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Loading => "Loading",
            Self::Ready => "Ready",
            Self::Running => "Running",
            Self::Paused => "Paused",
            Self::Saving => "Saving",
            Self::Failed => "Failed",
            Self::Closed => "Closed",
        };
        formatter.write_str(name)
    }
}

/// The backpressure sub-state of [`SessionState::Running`].
///
/// Produced by a [`WorldSession::advance`] call whose request exceeded the per-call tick budget.
/// It is a receipt for that call, not a queue: the next `advance` call replaces it, and the
/// caller owns the deferral. Because the receipt names [`Backpressure::next_tick`], a retry
/// resumes on exactly the pending tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backpressure {
    /// Ticks the caller asked for in the call that was cut short.
    pub requested: u32,
    /// Ticks that call actually ran.
    pub applied: u32,
    /// Ticks the caller still has to re-request: `requested - applied`.
    pub deferred: u32,
    /// The tick the next produced [`TickOutcome`] will carry. A retry resumes here.
    pub next_tick: Tick,
    /// The budget that cut the call short.
    pub budget: u32,
}

/// A `blake3` state fingerprint, in the form the session compares and reports.
///
/// This is the same 32 bytes as [`crate::projection::state_hash`], wrapped so a divergence report
/// can never be confused with other byte arrays.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    /// Wrap raw hash bytes.
    #[must_use]
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The fingerprint of a world, as [`crate::projection::state_hash`] defines it.
    #[must_use]
    pub fn of(world: &WorldState) -> Self {
        Self(state_hash(world))
    }

    /// The raw bytes.
    #[must_use]
    pub const fn get(self) -> [u8; 32] {
        self.0
    }

    /// The lowercase hexadecimal text form.
    #[must_use]
    pub fn to_hex(self) -> String {
        let mut text = String::with_capacity(64);
        for byte in self.0 {
            text.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
            text.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
        }
        text
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

/// The first tick where a replay stopped matching recorded history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// The tick whose state did not match.
    pub tick: Tick,
    /// The fingerprint recorded when the session originally advanced through `tick`.
    pub expected: Fingerprint,
    /// The fingerprint the replayed run produced at `tick`.
    pub actual: Fingerprint,
}

/// What a successful [`WorldSession::replay_to`] compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayReport {
    /// The tick the replay started from: the session's baseline (construction or last load).
    pub baseline_tick: Tick,
    /// The tick the replay was asked to reach. The other fields describe the run to exactly this
    /// tick.
    pub target_tick: Tick,
    /// How many ticks were re-advanced and compared.
    pub ticks_compared: u32,
    /// Always [`None`] on a successful return: a divergence is
    /// [`SessionError::ReplayDiverged`], an error rather than a warning. The field keeps the
    /// report a complete description of a replay attempt for callers that store reports.
    pub first_divergence: Option<Divergence>,
    /// The fingerprint of the replayed world at `target_tick`.
    pub final_hash: Fingerprint,
    /// The revision of the replayed world at `target_tick`.
    pub final_revision: Revision,
}

/// Which [`SaveSink`] step failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SinkStep {
    /// Reading the save index: `latest_save`, `previous_save` or `saves`.
    ReadIndex,
    /// Reading snapshot bytes: `read_snapshot`.
    ReadSnapshot,
    /// Writing snapshot bytes: `write_snapshot`. The index was not touched.
    WriteSnapshot,
    /// Moving the save pointer: `commit_pointer`. The bytes may exist as an orphan.
    CommitPointer,
    /// Appending to the narrative archive: `archive`. The world was not mutated and the index
    /// was not touched, so a retry can still succeed once the archive path is writable.
    Archive,
    /// Reading the narrative archive while loading: `read_archive`. The world claims an archived
    /// prefix that could not be read or verified.
    ReadArchive,
}

impl fmt::Display for SinkStep {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::ReadIndex => "reading the save index",
            Self::ReadSnapshot => "reading the snapshot payload",
            Self::WriteSnapshot => "writing the snapshot payload",
            Self::CommitPointer => "committing the save pointer",
            Self::Archive => "appending to the narrative archive",
            Self::ReadArchive => "reading the narrative archive",
        };
        formatter.write_str(text)
    }
}

/// Everything a [`WorldSession`] call can refuse or fail with.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The operation is not legal in `from`. Neither the state nor the world changed.
    ///
    /// For operations that are not transitions of the machine (`save`, `replay_to`,
    /// `load_generation`, `finish_loading`), `to` names the state the operation requires; for
    /// real transitions it names the state the caller asked for.
    #[error("illegal session transition: {from} -> {to}")]
    IllegalTransition {
        /// The state the session was in.
        from: SessionState,
        /// The state the caller asked for, or the state the operation requires.
        to: SessionState,
    },

    /// A [`SaveSink`] step failed; `step` says which, and `source` why. See [`SinkStep`] for the
    /// ordering guarantees that still hold.
    #[error("{step} failed: {source}")]
    Save {
        /// The port operation that failed.
        step: SinkStep,
        /// The error the port returned.
        #[source]
        source: SaveError,
    },

    /// The world could not be encoded as `postcard`. This is a bug in a state type, not a
    /// recoverable IO condition; the session is left in `Failed`.
    #[error("the world could not be encoded as a snapshot payload: {detail}")]
    Encode {
        /// The codec's description of the failure.
        detail: String,
    },

    /// Snapshot bytes could not be decoded as a [`WorldState`], or they belong to a different
    /// world than the session was opened for.
    #[error("the snapshot payload could not be decoded: {detail}")]
    Decode {
        /// The reason, as the codec or the session describes it.
        detail: String,
    },

    /// A replay (or a checked load) reproduced different state than the session recorded.
    #[error(
        "replay diverged at tick {}: expected {}, replayed {}",
        divergence.tick,
        divergence.expected,
        divergence.actual
    )]
    ReplayDiverged {
        /// The first mismatching tick and both fingerprints.
        divergence: Divergence,
    },

    /// The requested replay target is outside the window this session can verify: from its
    /// baseline tick to its current tick.
    #[error("replay target {target} is outside the verifiable window {earliest}..={latest}")]
    ReplayOutOfRange {
        /// The tick the caller asked to replay to.
        target: Tick,
        /// The earliest verifiable tick: the session's baseline.
        earliest: Tick,
        /// The latest verifiable tick: the live world.
        latest: Tick,
    },

    /// [`crate::tick::advance_once`] refused the tick. That tick landed nothing, so the world is
    /// intact at the tick that failed and the session stays in `Running` for a retry.
    #[error("the tick failed: {source}")]
    Tick {
        /// The kernel's error.
        #[source]
        source: SimError,
    },
}

/// One recorded tick of a session's history, for replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TraceEntry {
    tick: Tick,
    revision: Revision,
    hash: Fingerprint,
}

/// One proposal a session has decided but not yet landed.
///
/// A decision is made when the proposal arrives, so the submitter learns its outcome
/// immediately, but its writes only land at the next tick boundary. Holding the change set
/// rather than re-deciding keeps the two halves consistent: the world cannot change between the
/// decision and the landing except by a load, which clears the queue.
#[derive(Clone, Debug)]
struct QueuedProposal {
    /// The tick the proposal was generated against; the first ordering key.
    base_tick: Tick,
    /// The proposal's idempotency key; the second ordering key.
    proposal_id: ProposalId,
    /// The writes to land, already validated against the world the decision saw.
    changes: ChangeSet,
}

/// An owned world plus the state machine, registry, save port and replay trace around it.
///
/// See the [module documentation](self) for the states and the guarantees of each operation.
pub struct WorldSession<S: SaveSink> {
    state: SessionState,
    world: WorldState,
    registry: SystemRegistry,
    sink: S,
    world_id: WorldId,
    /// The state the session started from or last loaded: replay re-advances this.
    baseline: WorldState,
    /// `(tick, revision, hash)` for every tick advanced since `baseline`, contiguous and
    /// ascending. Empty immediately after construction or a load.
    trace: Vec<TraceEntry>,
    /// Decisions submitted but not yet landed, in submission order.
    ///
    /// Landing sorts them by `(base_tick, proposal_id)`, so submission order is not the order
    /// the world sees.
    queued: Vec<QueuedProposal>,
    /// The accepted proposals whose intent has not landed yet.
    pending: Vec<AcceptedProposal>,
    /// The final outcome of every proposal id this session decided, for idempotency.
    decided: BTreeMap<ProposalId, ProposalOutcome>,
    /// The change sets landed per tick, in landing order, so a replay can inject them.
    landed: Vec<(Tick, Vec<ChangeSet>)>,
    proposals_applied: u64,
    proposals_rejected: u64,
    proposals_expired: u64,
    /// The save this session was loaded from or last wrote.
    loaded: Option<SaveMeta>,
    /// The generation the next `save` will use; a high-water mark, never reused.
    next_generation: u64,
    /// The backpressure receipt of the most recent `advance` call, if it was cut short.
    pressure: Option<Backpressure>,
    /// Per-call tick budget.
    budget: NonZeroU32,
}

impl<S: SaveSink> fmt::Debug for WorldSession<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorldSession")
            .field("state", &self.state)
            .field("world_id", &self.world_id)
            .field("tick", &self.world.meta.tick)
            .field("revision", &self.world.meta.revision)
            .field("trace", &self.trace.len())
            .field("queued_proposals", &self.queued.len())
            .field("applied", &self.proposals_applied)
            .field("rejected", &self.proposals_rejected)
            .field("expired", &self.proposals_expired)
            .field("generation", &self.next_generation)
            .field("backpressure", &self.pressure)
            .finish_non_exhaustive()
    }
}

impl<S: SaveSink> WorldSession<S> {
    // ---------------------------------------------------------------- construction

    /// A session over an already-built world, in [`SessionState::Ready`].
    ///
    /// `state` becomes the session's baseline: [`WorldSession::replay_to`] re-advances from it,
    /// and the first `save` uses generation `1`.
    ///
    /// This constructor does not read the sink, so it assumes the session is the first writer of
    /// the world. To continue a world that already has saves, use [`WorldSession::open`] or
    /// [`WorldSession::load_generation`], which read the generation high-water mark from the index;
    /// saving from a `new` session over an existing index is rejected by the sink as a generation
    /// collision (and fails the session) rather than overwriting a save silently.
    pub fn new(state: WorldState, registry: SystemRegistry, sink: S) -> Self {
        let world_id = state.meta.world_id;
        Self {
            state: SessionState::Ready,
            baseline: state.clone(),
            world: state,
            registry,
            sink,
            world_id,
            trace: Vec::new(),
            queued: Vec::new(),
            pending: Vec::new(),
            decided: BTreeMap::new(),
            landed: Vec::new(),
            proposals_applied: 0,
            proposals_rejected: 0,
            proposals_expired: 0,
            loaded: None,
            next_generation: 1,
            pressure: None,
            budget: DEFAULT_TICK_BUDGET,
        }
    }

    /// A session in [`SessionState::Loading`] with no world yet.
    ///
    /// The world becomes available when [`WorldSession::finish_loading`] succeeds. While
    /// loading, [`WorldSession::world`] returns a placeholder and [`SessionState::has_world`] is
    /// `false`; use [`WorldSession::open`] for the common one-call form.
    pub fn loading(world_id: WorldId, registry: SystemRegistry, sink: S) -> Self {
        let mut world = WorldState::default();
        world.meta.world_id = world_id;
        Self {
            state: SessionState::Loading,
            baseline: world.clone(),
            world,
            registry,
            sink,
            world_id,
            trace: Vec::new(),
            queued: Vec::new(),
            pending: Vec::new(),
            decided: BTreeMap::new(),
            landed: Vec::new(),
            proposals_applied: 0,
            proposals_rejected: 0,
            proposals_expired: 0,
            loaded: None,
            next_generation: 1,
            pressure: None,
            budget: DEFAULT_TICK_BUDGET,
        }
    }

    /// Loads the world's latest save and returns a [`SessionState::Ready`] session.
    ///
    /// This is [`WorldSession::loading`] followed by [`WorldSession::finish_loading`]; on any
    /// failure the error is returned and no session exists.
    ///
    /// # Errors
    ///
    /// [`SessionError::Save`] when the index or the payload cannot be read (no save for this
    /// world is `SaveError::NotFound`), and [`SessionError::Decode`] when the bytes are not a
    /// [`WorldState`] of this world.
    pub fn open(
        world_id: WorldId,
        registry: SystemRegistry,
        sink: S,
    ) -> Result<Self, SessionError> {
        let mut session = Self::loading(world_id, registry, sink);
        session.finish_loading()?;
        Ok(session)
    }

    /// Completes a load: `Loading -> Ready`, adopting the world's latest save.
    ///
    /// # Errors
    ///
    /// [`SessionError::IllegalTransition`] when the session is not loading. Any load failure
    /// leaves the session in [`SessionState::Failed`] with no world adopted, because a session
    /// that never got a world cannot continue.
    pub fn finish_loading(&mut self) -> Result<SaveMeta, SessionError> {
        if self.state != SessionState::Loading {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Ready,
            });
        }
        let latest = match self.sink.latest_save(self.world_id) {
            Ok(Some(meta)) => meta,
            Ok(None) => {
                self.fail();
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source: SaveError::NotFound {
                        world: self.world_id,
                    },
                });
            }
            Err(source) => {
                self.fail();
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source,
                });
            }
        };
        match self.adopt_loaded(latest) {
            Ok(meta) => Ok(meta),
            Err(error) => {
                self.fail();
                Err(error)
            }
        }
    }

    // ---------------------------------------------------------------- inspection

    /// The current state of the machine.
    #[must_use]
    pub fn state(&self) -> SessionState {
        self.state
    }

    /// The world this session owns.
    ///
    /// While [`SessionState::Loading`] this is a placeholder whose `meta.world_id` is the
    /// session's world and whose tick is zero; [`SessionState::has_world`] says which case
    /// applies.
    #[must_use]
    pub fn world(&self) -> &WorldState {
        &self.world
    }

    /// The world this session is for.
    #[must_use]
    pub fn world_id(&self) -> WorldId {
        self.world_id
    }

    /// The tick the world currently stands at.
    #[must_use]
    pub fn tick(&self) -> Tick {
        self.world.meta.tick
    }

    /// The backpressure receipt of the most recent `advance` call, if it was cut short.
    ///
    /// Non-[`None`] exactly while the session is [`SessionState::Running`] with deferred ticks
    /// owed to the caller; `pause` and `close` clear it.
    #[must_use]
    pub fn backpressure(&self) -> Option<Backpressure> {
        self.pressure
    }

    /// Whether the last `advance` call was cut short by the tick budget.
    #[must_use]
    pub fn is_backpressured(&self) -> bool {
        self.pressure.is_some()
    }

    /// The tick budget one `advance` call may use.
    #[must_use]
    pub fn tick_budget(&self) -> NonZeroU32 {
        self.budget
    }

    /// Replaces the tick budget. The next `advance` call uses it.
    pub fn set_tick_budget(&mut self, budget: NonZeroU32) {
        self.budget = budget;
    }

    /// The save this session was loaded from or last wrote, if any.
    #[must_use]
    pub fn last_save(&self) -> Option<&SaveMeta> {
        self.loaded.as_ref()
    }

    /// The save port, for a host that owns the storage handle and needs to inspect it.
    #[must_use]
    pub fn sink(&self) -> &S {
        &self.sink
    }

    // ---------------------------------------------------------------- proposals

    /// Submits an external proposal: decide it now, land it at the next tick boundary.
    ///
    /// This is the only door through which the model side of the system can change a world. The
    /// proposal is validated against the world as it stands ([`crate::proposal`] documents the
    /// fixed decision order), and an accepted one is held as *pending* until the next
    /// [`WorldSession::advance`], where its intent lands in
    /// [`world_domain::Stage::ValidateInputs`] — before the tick's systems run, because an
    /// intent is an input to the tick, not a result of it.
    ///
    /// A decision is final and idempotent per proposal id: submitting the same id again returns
    /// the first outcome without counting it twice or recording a second fact. This is what makes
    /// a retried submission safe.
    ///
    /// The counters ([`WorldSession::proposals_applied`],
    /// [`WorldSession::proposals_rejected`], [`WorldSession::proposals_expired`]) move once per
    /// proposal id, at decision time; a proposal that expires counts as expired and not as
    /// rejected.
    ///
    /// # Errors
    ///
    /// [`SessionError::IllegalTransition`] unless the session is `Ready`, `Running` or `Paused`;
    /// [`SessionError::Tick`] when the decision cannot even be expressed (an invalid event kind).
    /// A *refused* proposal is not an error: it is [`ProposalOutcome::Rejected`].
    pub fn submit_proposal(
        &mut self,
        envelope: ProposalEnvelope,
    ) -> Result<ProposalOutcome, SessionError> {
        if !matches!(
            self.state,
            SessionState::Ready | SessionState::Running | SessionState::Paused
        ) {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Ready,
            });
        }
        if let Some(outcome) = self.decided.get(envelope.proposal_id()) {
            return Ok(outcome.clone());
        }

        let decision =
            proposal::evaluate(&self.world, &envelope).map_err(|source| SessionError::Tick {
                source: SimError::Apply(source),
            })?;

        match &decision.outcome {
            ProposalOutcome::Accepted(accepted) => {
                self.proposals_applied = self.proposals_applied.saturating_add(1);
                self.pending.push(accepted.clone());
                self.queued.push(QueuedProposal {
                    base_tick: envelope.base_tick(),
                    proposal_id: envelope.proposal_id().clone(),
                    changes: decision.changes,
                });
            }
            ProposalOutcome::Rejected { .. } => {
                if decision.expired {
                    self.proposals_expired = self.proposals_expired.saturating_add(1);
                } else {
                    self.proposals_rejected = self.proposals_rejected.saturating_add(1);
                }
                // A refusal is a fact too: it lands at the next tick boundary, which keeps a
                // rejection with a subject inside the tick loop rather than outside it.
                if !decision.changes.is_empty() {
                    self.queued.push(QueuedProposal {
                        base_tick: envelope.base_tick(),
                        proposal_id: envelope.proposal_id().clone(),
                        changes: decision.changes,
                    });
                }
            }
        }

        self.decided
            .insert(envelope.proposal_id().clone(), decision.outcome.clone());
        Ok(decision.outcome)
    }

    /// The accepted proposals whose intent has not landed yet.
    ///
    /// Empty in the common case where every submission has already been advanced over. The
    /// proposals that *have* landed are not retained here: their intents live in
    /// [`crate::state::Society::intents`] and their accepted facts in
    /// [`crate::state::Narrative::events`], which are the world's own record and survive a
    /// save/load, unlike this session-local queue.
    #[must_use]
    pub fn pending_proposals(&self) -> &[AcceptedProposal] {
        &self.pending
    }

    /// How many proposals this session accepted.
    #[must_use]
    pub const fn proposals_applied(&self) -> u64 {
        self.proposals_applied
    }

    /// How many proposals this session refused for a reason other than expiry.
    #[must_use]
    pub const fn proposals_rejected(&self) -> u64 {
        self.proposals_rejected
    }

    /// How many proposals this session refused for arriving after `expires_at_tick`.
    #[must_use]
    pub const fn proposals_expired(&self) -> u64 {
        self.proposals_expired
    }

    // ---------------------------------------------------------------- lifecycle

    /// `Ready -> Running`: begins accepting ticks.
    ///
    /// # Errors
    ///
    /// [`SessionError::IllegalTransition`] unless the session is [`SessionState::Ready`]; the
    /// state does not change on refusal.
    pub fn start(&mut self) -> Result<(), SessionError> {
        if self.state != SessionState::Ready {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Ready,
            });
        }
        self.state = SessionState::Running;
        Ok(())
    }

    /// `Running -> Paused`: refuses ticks until [`WorldSession::resume`].
    ///
    /// A pause consumes no tick and replays none: the world keeps the tick it had, including any
    /// ticks a backpressure receipt still owed to the caller, and those are dropped.
    ///
    /// # Errors
    ///
    /// [`SessionError::IllegalTransition`] unless the session is [`SessionState::Running`].
    pub fn pause(&mut self) -> Result<(), SessionError> {
        if self.state != SessionState::Running {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Paused,
            });
        }
        self.state = SessionState::Paused;
        self.pressure = None;
        Ok(())
    }

    /// `Paused || Ready -> Running`: accepts ticks again.
    ///
    /// A resume replays none of the ticks that the pause did not run.
    ///
    /// # Errors
    ///
    /// [`SessionError::IllegalTransition`] when the session is neither [`SessionState::Paused`]
    /// nor [`SessionState::Ready`].
    pub fn resume(&mut self) -> Result<(), SessionError> {
        match self.state {
            SessionState::Ready | SessionState::Paused => {
                self.state = SessionState::Running;
                Ok(())
            }
            other => Err(SessionError::IllegalTransition {
                from: other,
                to: SessionState::Running,
            }),
        }
    }

    /// Any state -> [`SessionState::Closed`]. Idempotent.
    ///
    /// `close` never flushes: it writes nothing and deletes nothing, so the last durable save is
    /// whatever the caller last committed. `docs/05-domain-runtime-contracts.md` §7 requires the
    /// session to say which it is; a host that wants a final snapshot calls
    /// [`WorldSession::save`] first.
    ///
    /// # Errors
    ///
    /// This cannot fail today; the `Result` is the seam for a future close handshake that may
    /// flush or wait for an in-flight save.
    pub fn close(&mut self) -> Result<(), SessionError> {
        self.state = SessionState::Closed;
        self.pressure = None;
        Ok(())
    }

    // ---------------------------------------------------------------- ticking

    /// Advances the world by up to `ticks` ticks.
    ///
    /// Runs `min(ticks, budget)` ticks. When the request is larger than the budget the call still
    /// returns `Ok` with the outcomes it ran and records a [`Backpressure`] receipt; a retry
    /// continues at [`Backpressure::next_tick`], so no tick is skipped. The receipt is replaced
    /// by every call, and `pause` clears it.
    ///
    /// Pending proposals land first: every decision [`WorldSession::submit_proposal`] made since
    /// the last tick is applied in [`world_domain::Stage::ValidateInputs`], ordered by
    /// `(base_tick, proposal_id)`, *before* the first tick's systems run. An intent is an input to
    /// the tick, so a system reading it in this call sees the intent this call landed. A call that
    /// runs no tick lands nothing, and a call whose first tick fails lands nothing either: the
    /// decision stays pending for the next attempt.
    ///
    /// # Errors
    ///
    /// [`SessionError::IllegalTransition`] unless the session is [`SessionState::Running`] (a
    /// backpressured session is running, so retries are always accepted), and
    /// [`SessionError::Tick`] when the kernel refuses a tick. A refused tick landed nothing; the
    /// session stays `Running`, the outcomes already produced in this call are kept, and the world
    /// stands at the tick that failed.
    pub fn advance(&mut self, ticks: u32) -> Result<Vec<TickOutcome>, SessionError> {
        if self.state != SessionState::Running {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Running,
            });
        }
        let budget = self.budget.get();
        let planned = ticks.min(budget);
        if planned == 0 {
            self.pressure = if planned < ticks {
                Some(Backpressure {
                    requested: ticks,
                    applied: 0,
                    deferred: ticks,
                    next_tick: self.world.meta.tick,
                    budget,
                })
            } else {
                None
            };
            return Ok(Vec::new());
        }

        // Work on a copy so that a failed tick leaves the world, the trace and the proposal
        // queue exactly as they were.
        let mut working = self.world.clone();
        let mut landed_changes: Vec<ChangeSet> = Vec::new();
        if !self.queued.is_empty() {
            let mut order: Vec<usize> = (0..self.queued.len()).collect();
            order.sort_by(|&left, &right| {
                let left = &self.queued[left];
                let right = &self.queued[right];
                left.base_tick
                    .cmp(&right.base_tick)
                    .then_with(|| left.proposal_id.as_str().cmp(right.proposal_id.as_str()))
            });
            for index in order {
                let changes = self.queued[index].changes.clone();
                if let Err(source) = proposal::land_decision(&mut working, changes.clone()) {
                    self.pressure = None;
                    return Err(SessionError::Tick {
                        source: SimError::Apply(source),
                    });
                }
                landed_changes.push(changes);
            }
        }
        // Landings belong to the tick this call is about to run, and the trace keys every entry by
        // the tick that *results* from it (`TickOutcome::tick` is `next_tick`). So record the
        // landing under the same key the trace will use, or a replay cannot line them up.
        let landing_tick = working.meta.tick.checked_next().unwrap_or(Tick::MAX);

        let mut outcomes = Vec::with_capacity(planned as usize);
        let mut completed = 0usize;
        for _ in 0..planned {
            match advance_once(&mut working, &self.registry) {
                Ok(outcome) => {
                    self.trace.push(TraceEntry {
                        tick: outcome.tick,
                        revision: outcome.revision,
                        hash: Fingerprint::of(&working),
                    });
                    outcomes.push(outcome);
                    completed += 1;
                }
                Err(source) => {
                    if completed > 0 {
                        // The ticks that did run are real: adopt them, along with the intents
                        // that were landed for them, and drop the queue. Retention runs on the
                        // adopted world for the same reason it runs below: ticks that became
                        // real are ticks whose log may now exceed the budget.
                        crate::retention::prune(&mut working, crate::retention::DERIVED_KEEP);
                        self.world = working;
                        if !landed_changes.is_empty() {
                            self.landed.push((landing_tick, landed_changes));
                        }
                        self.queued.clear();
                        self.pending.clear();
                    }
                    self.pressure = None;
                    return Err(SessionError::Tick { source });
                }
            }
        }

        // Retention: the log is append-only by design and would otherwise grow without bound.
        // It is pruned here, once per `advance`, and never inside a tick — a tick's readers see
        // the whole log it committed, which is what makes dropping an older `being.contact` safe.
        crate::retention::prune(&mut working, crate::retention::DERIVED_KEEP);
        self.world = working;
        if !landed_changes.is_empty() {
            self.landed.push((landing_tick, landed_changes));
        }
        self.queued.clear();
        self.pending.clear();
        self.pressure = if planned < ticks {
            Some(Backpressure {
                requested: ticks,
                applied: planned,
                deferred: ticks - planned,
                next_tick: self.world.meta.tick.checked_next().unwrap_or(Tick::MAX),
                budget,
            })
        } else {
            None
        };
        Ok(outcomes)
    }

    // ---------------------------------------------------------------- saving

    /// Writes the world through the save port and adopts the new generation.
    ///
    /// Order: encode, `write_snapshot`, `commit_pointer`. The session is in
    /// [`SessionState::Saving`] while the port is being used and returns to the state it left once
    /// the pointer is committed.
    ///
    /// # Errors
    ///
    /// * [`SessionError::IllegalTransition`] unless the session is `Ready`, `Running` or `Paused`
    ///   (in particular a `Failed` or `Closed` session cannot save);
    /// * [`SessionError::Save`] with the failing [`SinkStep`] — `WriteSnapshot` means the index
    ///   was not touched, `CommitPointer` means the bytes exist as an orphan and the previous
    ///   generation still resolves;
    /// * [`SessionError::Encode`] when the world cannot be encoded.
    ///
    /// In every failure case the session enters [`SessionState::Failed`] and the in-memory world
    /// is neither advanced nor dropped.
    pub fn save(&mut self) -> Result<SaveMeta, SessionError> {
        if !matches!(
            self.state,
            SessionState::Ready | SessionState::Running | SessionState::Paused
        ) {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Saving,
            });
        }
        let prior = self.state;
        self.state = SessionState::Saving;
        match self.save_while_saving(prior) {
            Ok(meta) => Ok(meta),
            Err(error) => {
                self.fail();
                Err(error)
            }
        }
    }

    fn save_while_saving(&mut self, prior: SessionState) -> Result<SaveMeta, SessionError> {
        self.archive_before_save()?;
        let payload =
            Codec::Postcard
                .serialize(&self.world)
                .map_err(|error| SessionError::Encode {
                    detail: error.to_string(),
                })?;
        let tick = self.world.meta.tick;
        let revision = self.world.meta.revision;
        let snapshot = self
            .sink
            .write_snapshot(self.world_id, tick, revision, &payload)
            .map_err(|source| SessionError::Save {
                step: SinkStep::WriteSnapshot,
                source,
            })?;
        let generation = self.next_generation;
        let meta = SaveMeta {
            world_id: self.world_id,
            tick,
            revision,
            snapshot,
            generation,
        };
        self.sink
            .commit_pointer(&meta)
            .map_err(|source| SessionError::Save {
                step: SinkStep::CommitPointer,
                source,
            })?;
        // The pointer is durable: only now does the session consider the generation spent.
        self.next_generation = generation.saturating_add(1);
        self.loaded = Some(meta.clone());
        self.state = prior;
        Ok(meta)
    }

    /// Moves the oldest durable events into the archive file, before anything is persisted.
    ///
    /// The order is the point: plan, write the file, and only then mutate the state. A file that
    /// could not be written leaves the world untouched and the save aborts with
    /// [`SinkStep::Archive`], so the snapshot that follows can never claim a digest the archive
    /// does not contain (OPEN-25's reconciliation criterion).
    ///
    /// Nothing happens while the live log is within [`crate::retention::DURABLE_KEEP`], which is
    /// the normal case for a fresh world and for every test world.
    fn archive_before_save(&mut self) -> Result<(), SessionError> {
        let Some(plan) = crate::retention::plan_archive(
            &self.world,
            crate::retention::DURABLE_KEEP,
            crate::retention::DERIVED_KEEP,
        ) else {
            return Ok(());
        };
        let records = plan.records();
        let written = self
            .sink
            .archive(self.world_id, &records)
            .map_err(|source| SessionError::Save {
                step: SinkStep::Archive,
                source,
            })?;
        if written != plan.digest {
            return Err(SessionError::Save {
                step: SinkStep::Archive,
                source: SaveError::Archive {
                    path: self.world_id.to_hex(),
                    reason: format!(
                        "the archive file produced digest {} but the plan computed {}; the \
                         snapshot would claim records the file does not hold",
                        hex32(&written),
                        hex32(&plan.digest)
                    ),
                },
            });
        }
        crate::retention::commit_archive(&mut self.world, &plan);
        // The removed prefix cannot be recomputed, so it cannot be replayed either: the world as
        // it now stands becomes the baseline every later replay re-advances from. Without this,
        // a replay would compare a shorter log against fingerprints recorded with the full one
        // and report a divergence that is really just the archive boundary.
        self.baseline = self.world.clone();
        self.trace.clear();
        Ok(())
    }

    /// Reconstructs, in memory, the archive a save would have performed at this tick.
    ///
    /// `replay` never writes, but a checkpoint it compares against was produced by a save, and a
    /// save moves the oldest durable events into the archive *before* the world is encoded. A
    /// replay that skipped that step would compare a full live log against a fingerprint recorded
    /// with a shorter one and report a divergence that is really just the archive boundary.
    ///
    /// This method therefore reproduces the transaction minus the file write: it plans over the
    /// live log, commits the plan, and returns how many durable events moved. It is *not* a
    /// substitute for verification — if the recalled prefix differs from what the recorded state
    /// archived, the state hash that follows differs too, which is exactly what the caller's
    /// comparison catches. The file itself is verified when a snapshot claims an archive (see
    /// [`Self::verify_archive`]).
    ///
    /// Returns `0` when the live log is within [`crate::retention::DURABLE_KEEP`], which is the
    /// normal case for a world that was never saved above the budget.
    ///
    /// # Errors
    ///
    /// None: planning and committing are pure, so this cannot fail. It returns a count rather
    /// than a `Result` for that reason.
    pub fn settle_archive(&mut self) -> usize {
        let Some(plan) = crate::retention::plan_archive(
            &self.world,
            crate::retention::DURABLE_KEEP,
            crate::retention::DERIVED_KEEP,
        ) else {
            return 0;
        };
        let archived = plan.archived.len();
        crate::retention::commit_archive(&mut self.world, &plan);
        // The baseline and the trace are deliberately left alone. Every fingerprint in the trace
        // was taken *before* retention ran for that tick, and `replay_to` re-advances from the
        // baseline without archiving either, so the comparison stays valid: replaying a world
        // that archived at save time still reproduces the tick-by-tick trace, and the archive
        // reconstruction above only aligns the final state with the snapshot that was persisted.
        archived
    }

    // ---------------------------------------------------------------- loading / recovery

    /// Loads a specific save generation and adopts it: `Ready|Running|Paused|Failed -> Ready`.
    ///
    /// This is a recovery operation: it is accepted from `Failed`, where the forward path is
    /// closed. The world is replaced only after the payload was read, decoded and verified
    /// against the session's replay trace; a mismatch is [`SessionError::ReplayDiverged`] and
    /// leaves the current world untouched.
    ///
    /// # Errors
    ///
    /// [`SessionError::IllegalTransition`] while `Loading`, `Saving` or `Closed`;
    /// [`SessionError::Save`] when the index or the payload cannot be read, or when the generation
    /// does not exist (`SaveError::NotFound`); [`SessionError::Decode`] for bytes that are not a
    /// world of this world id; [`SessionError::ReplayDiverged`] for a payload that contradicts
    /// history this session already advanced through.
    pub fn load_generation(&mut self, generation: u64) -> Result<SaveMeta, SessionError> {
        self.require_recovery_state()?;
        let metas = self
            .sink
            .saves(self.world_id)
            .map_err(|source| SessionError::Save {
                step: SinkStep::ReadIndex,
                source,
            })?;
        let high_water = metas.iter().map(|meta| meta.generation).max();
        let meta = match metas.into_iter().find(|meta| meta.generation == generation) {
            Some(meta) => meta,
            None => {
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source: SaveError::NotFound {
                        world: self.world_id,
                    },
                });
            }
        };
        if let Some(high_water) = high_water {
            self.raise_generation_floor(high_water);
        }
        self.adopt_loaded(meta)
    }

    /// Loads the generation before the current one and adopts it: the crash-window recovery path,
    /// for when the pointer does not point at the last write the host wants.
    ///
    /// # Errors
    ///
    /// The same as [`WorldSession::load_generation`]; `SaveError::NotFound` when no previous
    /// generation was retained.
    pub fn load_previous(&mut self) -> Result<SaveMeta, SessionError> {
        self.require_recovery_state()?;
        let meta = match self.sink.previous_save(self.world_id) {
            Ok(Some(meta)) => meta,
            Ok(None) => {
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source: SaveError::NotFound {
                        world: self.world_id,
                    },
                });
            }
            Err(source) => {
                return Err(SessionError::Save {
                    step: SinkStep::ReadIndex,
                    source,
                });
            }
        };
        // The next save must clear *every* committed generation, not just the restored one:
        // restoring generation 1 while generation 2 is still the pointer and then saving must not
        // reuse generation 2 (the sink would reject it and fail the session for no reason).
        let latest = self
            .sink
            .latest_save(self.world_id)
            .map_err(|source| SessionError::Save {
                step: SinkStep::ReadIndex,
                source,
            })?;
        if let Some(latest) = latest {
            self.raise_generation_floor(latest.generation);
        }
        self.adopt_loaded(meta)
    }

    fn require_recovery_state(&self) -> Result<(), SessionError> {
        match self.state {
            SessionState::Ready
            | SessionState::Running
            | SessionState::Paused
            | SessionState::Failed => Ok(()),
            other => Err(SessionError::IllegalTransition {
                from: other,
                to: SessionState::Ready,
            }),
        }
    }

    /// Ensures the next `save` uses a generation above `generation`.
    fn raise_generation_floor(&mut self, generation: u64) {
        self.next_generation = self.next_generation.max(generation.saturating_add(1));
    }

    /// Checks that the snapshot's archived narrative is present and authentic.
    ///
    /// A world with a non-zero [`crate::state::Narrative::archive_digest`] claims that its oldest
    /// durable events live in the archive file rather than in the live log. Loading it without
    /// the file would silently accept a world whose history is gone, so this is a hard error and
    /// not a warning: replay has nothing to verify the removed prefix against otherwise.
    ///
    /// A world with an all-zero digest claims nothing, so there is nothing to read — even if a
    /// file happens to exist beside it (a leftover from a longer-lived world whose save is older).
    fn verify_archive(&self, world: &WorldState) -> Result<(), SessionError> {
        let digest = world.narrative.archive_digest;
        if digest == world_store::archive::EMPTY_DIGEST {
            return Ok(());
        }
        let records =
            self.sink
                .read_archive(self.world_id)
                .map_err(|source| SessionError::Save {
                    step: SinkStep::ReadArchive,
                    source,
                })?;
        let Some(records) = records else {
            return Err(SessionError::Save {
                step: SinkStep::ReadArchive,
                source: SaveError::Archive {
                    path: self.world_id.to_hex(),
                    reason: "replay: the world claims an archive that is not on disk".to_owned(),
                },
            });
        };
        world_store::archive::verify(digest, world.narrative.archived_through.get(), &records)
            .map_err(|error| SessionError::Save {
                step: SinkStep::ReadArchive,
                source: SaveError::Archive {
                    path: self.world_id.to_hex(),
                    reason: format!("replay: the archive does not match the world: {error}"),
                },
            })
    }

    /// Reads, decodes and verifies `meta`; adopts it only if every check passed.
    fn adopt_loaded(&mut self, meta: SaveMeta) -> Result<SaveMeta, SessionError> {
        let payload = self
            .sink
            .read_snapshot(&meta)
            .map_err(|source| SessionError::Save {
                step: SinkStep::ReadSnapshot,
                source,
            })?;
        let world = decode_world(&payload)?;
        if world.meta.world_id != self.world_id {
            return Err(SessionError::Save {
                step: SinkStep::ReadSnapshot,
                source: SaveError::Corrupt {
                    reason: format!(
                        "snapshot of world {} loaded into a session for world {}",
                        world.meta.world_id, self.world_id
                    ),
                },
            });
        }
        let actual = Fingerprint::of(&world);
        self.verify_archive(&world)?;
        if let Some(entry) = self
            .trace
            .iter()
            .find(|entry| entry.tick == world.meta.tick)
            && entry.hash != actual
        {
            return Err(SessionError::ReplayDiverged {
                divergence: Divergence {
                    tick: entry.tick,
                    expected: entry.hash,
                    actual,
                },
            });
        }
        self.raise_generation_floor(meta.generation);
        self.baseline = world.clone();
        self.world = world;
        self.trace.clear();
        // The loaded world is a new baseline: decisions made against the old one are void, and
        // the proposals that already landed are part of the loaded snapshot, not of this queue.
        self.queued.clear();
        self.pending.clear();
        self.landed.clear();
        self.decided.clear();
        self.pressure = None;
        self.loaded = Some(meta.clone());
        self.state = SessionState::Ready;
        Ok(meta)
    }

    // ---------------------------------------------------------------- replay

    /// Re-advances from the session's baseline and verifies history up to `target_tick`.
    ///
    /// Compares `revision` and `state_hash` at every tick against the trace recorded while the
    /// session advanced. Replay runs on a scratch copy: the live world and the recorded trace are
    /// untouched, so a divergence leaves the session usable.
    ///
    /// # Errors
    ///
    /// [`SessionError::IllegalTransition`] while `Loading`, `Saving` or `Closed`;
    /// [`SessionError::ReplayOutOfRange`] when `target_tick` is before the baseline or after the
    /// live tick; [`SessionError::ReplayDiverged`] at the first tick whose state does not match,
    /// carrying the tick and both fingerprints; [`SessionError::Tick`] when the kernel refuses a
    /// replayed tick.
    pub fn replay_to(&mut self, target_tick: Tick) -> Result<ReplayReport, SessionError> {
        if !matches!(
            self.state,
            SessionState::Ready
                | SessionState::Running
                | SessionState::Paused
                | SessionState::Failed
        ) {
            return Err(SessionError::IllegalTransition {
                from: self.state,
                to: SessionState::Ready,
            });
        }
        let baseline_tick = self.baseline.meta.tick;
        let latest_tick = self.world.meta.tick;
        if target_tick < baseline_tick || target_tick > latest_tick {
            return Err(SessionError::ReplayOutOfRange {
                target: target_tick,
                earliest: baseline_tick,
                latest: latest_tick,
            });
        }

        let mut scratch = self.baseline.clone();
        let mut compared: u32 = 0;
        for entry in self
            .trace
            .iter()
            .take_while(|entry| entry.tick <= target_tick)
        {
            // Re-inject the accepted proposals (and recorded refusals) that landed in this
            // tick's input stage, exactly as `advance` did before running it. Without this a
            // world steered by proposals could never replay.
            for (_, changes) in self.landed.iter().filter(|(tick, _)| *tick == entry.tick) {
                for change in changes {
                    proposal::land_decision(&mut scratch, change.clone()).map_err(|source| {
                        SessionError::Tick {
                            source: SimError::Apply(source),
                        }
                    })?;
                }
            }
            advance_once(&mut scratch, &self.registry)
                .map_err(|source| SessionError::Tick { source })?;
            let actual = Fingerprint::of(&scratch);
            if scratch.meta.tick != entry.tick
                || scratch.meta.revision != entry.revision
                || actual != entry.hash
            {
                return Err(SessionError::ReplayDiverged {
                    divergence: Divergence {
                        tick: entry.tick,
                        expected: entry.hash,
                        actual,
                    },
                });
            }
            compared += 1;
        }
        if scratch.meta.tick != target_tick {
            // Every tick in the window is recorded, so a short run means the window was
            // mis-measured; report it rather than claim a replay that stopped early.
            return Err(SessionError::ReplayOutOfRange {
                target: target_tick,
                earliest: scratch.meta.tick,
                latest: latest_tick,
            });
        }
        Ok(ReplayReport {
            baseline_tick,
            target_tick,
            ticks_compared: compared,
            first_divergence: None,
            final_hash: Fingerprint::of(&scratch),
            final_revision: scratch.meta.revision,
        })
    }

    // ---------------------------------------------------------------- internals

    fn fail(&mut self) {
        self.state = SessionState::Failed;
        self.pressure = None;
    }
}

fn decode_world(payload: &[u8]) -> Result<WorldState, SessionError> {
    Codec::Postcard
        .deserialize::<WorldState>(payload)
        .map_err(|error| SessionError::Decode {
            detail: error.to_string(),
        })
}

/// Renders a 32-byte digest as lowercase hex, for rejection details only.
fn hex32(bytes: &[u8; 32]) -> String {
    use core::fmt::Write as _;

    let mut text = String::with_capacity(64);
    for byte in bytes {
        // Writing into a `String` cannot fail; the result is discarded on purpose.
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{
        Backpressure, DEFAULT_TICK_BUDGET, Divergence, Fingerprint, ReplayReport, SessionError,
        SessionState, SinkStep, WorldSession,
    };
    use crate::registry::SystemRegistry;
    use crate::state::WorldState;
    use crate::tick::advance_once;
    use std::num::NonZeroU32;
    use world_domain::{Revision, Tick, WorldId};
    use world_store::saves::{SaveError, SaveMeta, SaveSink, SnapshotRef};

    /// A save port that owns nothing and refuses every mutation, for state-machine tests that must
    /// not reach storage. `latest_save` answers "no save" so the loading path can be exercised
    /// without any IO at all.
    struct NoopSink;

    impl SaveSink for NoopSink {
        fn write_snapshot(
            &mut self,
            _world_id: WorldId,
            _tick: Tick,
            _revision: Revision,
            _payload: &[u8],
        ) -> Result<SnapshotRef, SaveError> {
            Err(SaveError::Io {
                path: "noop".to_string(),
                reason: "the noop sink refuses to write".to_string(),
            })
        }

        fn commit_pointer(&mut self, _meta: &SaveMeta) -> Result<(), SaveError> {
            Err(SaveError::Io {
                path: "noop".to_string(),
                reason: "the noop sink refuses to commit".to_string(),
            })
        }

        fn read_snapshot(&self, _meta: &SaveMeta) -> Result<Vec<u8>, SaveError> {
            Err(SaveError::Io {
                path: "noop".to_string(),
                reason: "the noop sink refuses to read".to_string(),
            })
        }

        fn latest_save(&self, _world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
            Ok(None)
        }

        fn previous_save(&self, _world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
            Ok(None)
        }

        fn saves(&self, _world_id: WorldId) -> Result<Vec<SaveMeta>, SaveError> {
            Ok(Vec::new())
        }
    }

    fn world_id() -> WorldId {
        WorldId::from_bytes([0x5a; 16])
    }

    fn registry() -> SystemRegistry {
        SystemRegistry::new(Vec::new()).expect("an empty registry is valid")
    }

    fn world() -> WorldState {
        let mut world = WorldState::default();
        world.meta.world_id = world_id();
        world.meta.name = "session test".to_string();
        world
    }

    fn ready() -> WorldSession<NoopSink> {
        WorldSession::new(world(), registry(), NoopSink)
    }

    fn running() -> WorldSession<NoopSink> {
        let mut session = ready();
        session.start().expect("Ready -> Running");
        session
    }

    fn paused() -> WorldSession<NoopSink> {
        let mut session = running();
        session.pause().expect("Running -> Paused");
        session
    }

    fn failed() -> WorldSession<NoopSink> {
        let mut session = WorldSession::loading(world_id(), registry(), NoopSink);
        let error = session
            .finish_loading()
            .expect_err("the noop sink has no save to load");
        assert!(matches!(
            error,
            SessionError::Save {
                step: SinkStep::ReadIndex,
                source: SaveError::NotFound { .. }
            }
        ));
        assert_eq!(session.state(), SessionState::Failed);
        session
    }

    fn closed() -> WorldSession<NoopSink> {
        let mut session = ready();
        session.close().expect("close never fails");
        session
    }

    fn budget(ticks: u32) -> NonZeroU32 {
        NonZeroU32::new(ticks).expect("a non-zero budget")
    }

    /// Asserts that `operation` is refused with `IllegalTransition` naming both states, and that
    /// neither the state nor the world changed.
    macro_rules! assert_refused {
        ($session:expr, $from:expr, $to:expr, |$s:ident| $operation:expr) => {{
            let session = &mut $session;
            let state_before = session.state();
            let hash_before = Fingerprint::of(session.world());
            let result = {
                let $s = &mut *session;
                $operation
            };
            match result {
                Err(SessionError::IllegalTransition { from, to }) => {
                    assert_eq!(from, $from, "wrong refusing state");
                    assert_eq!(to, $to, "wrong required state");
                }
                other => panic!(
                    "expected IllegalTransition {{ from: {}, to: {} }}, got {:?}",
                    $from, $to, other
                ),
            }
            assert_eq!(session.state(), state_before, "a refusal changed the state");
            assert_eq!(
                Fingerprint::of(session.world()),
                hash_before,
                "a refusal changed the world"
            );
        }};
    }

    // ------------------------------------------------------------------ construction

    #[test]
    fn a_new_session_is_ready_with_the_world_it_was_built_from() {
        let session = ready();
        assert_eq!(session.state(), SessionState::Ready);
        assert!(session.state().has_world());
        assert!(!session.state().accepts_ticks());
        assert_eq!(session.world_id(), world_id());
        assert_eq!(session.world(), &world());
        assert_eq!(session.tick(), Tick::ZERO);
        assert_eq!(session.tick_budget(), DEFAULT_TICK_BUDGET);
        assert_eq!(session.backpressure(), None);
        assert!(!session.is_backpressured());
        assert!(session.last_save().is_none());
    }

    #[test]
    fn a_loading_session_has_no_world_until_the_load_finishes() {
        let mut session = WorldSession::loading(world_id(), registry(), NoopSink);
        assert_eq!(session.state(), SessionState::Loading);
        assert!(!session.state().has_world());
        assert_eq!(session.world_id(), world_id());
        assert_eq!(session.tick(), Tick::ZERO);
        assert_refused!(
            session,
            SessionState::Loading,
            SessionState::Running,
            |session| session.advance(1)
        );
        // A load with nothing to load is reported as a missing save, and the session cannot
        // continue: it never got a world.
        let error = session
            .finish_loading()
            .expect_err("nothing to load")
            .to_string();
        assert!(error.contains("reading the save index"), "{error}");
        assert_eq!(session.state(), SessionState::Failed);
    }

    #[test]
    fn a_world_less_session_cannot_be_finished_twice() {
        let mut session = WorldSession::loading(world_id(), registry(), NoopSink);
        assert!(session.finish_loading().is_err());
        assert_refused!(
            session,
            SessionState::Failed,
            SessionState::Ready,
            |session| session.finish_loading()
        );
    }

    // ------------------------------------------------------------------ transitions

    #[test]
    fn start_pause_and_resume_follow_the_contract_edges() {
        let mut session = ready();
        assert_eq!(session.state(), SessionState::Ready);
        session.start().expect("Ready -> Running");
        assert_eq!(session.state(), SessionState::Running);
        session.pause().expect("Running -> Paused");
        assert_eq!(session.state(), SessionState::Paused);
        session.resume().expect("Paused -> Running");
        assert_eq!(session.state(), SessionState::Running);
        session.pause().expect("Running -> Paused again");
        session.resume().expect("Paused -> Running again");
        // `resume` is also accepted from Ready: it is the same edge `start` takes.
        let mut ready_again = self::ready();
        ready_again.resume().expect("Ready -> Running");
        assert_eq!(ready_again.state(), SessionState::Running);
    }

    #[test]
    fn a_pause_runs_no_tick_and_a_resume_replays_none() {
        let mut session = running();
        session.advance(3).expect("three ticks");
        assert_eq!(session.tick(), Tick::new(3));
        session.pause().expect("Running -> Paused");
        assert_eq!(session.tick(), Tick::new(3));
        session.resume().expect("Paused -> Running");
        assert_eq!(session.tick(), Tick::new(3));
        let outcomes = session.advance(1).expect("one tick");
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].tick, Tick::new(4));
    }

    #[test]
    fn advance_is_refused_in_every_state_but_running() {
        let mut loading = WorldSession::loading(world_id(), registry(), NoopSink);
        assert_refused!(
            loading,
            SessionState::Loading,
            SessionState::Running,
            |session| session.advance(1)
        );

        let mut ready = self::ready();
        assert_refused!(
            ready,
            SessionState::Ready,
            SessionState::Running,
            |session| session.advance(1)
        );

        let mut paused = self::paused();
        assert_refused!(
            paused,
            SessionState::Paused,
            SessionState::Running,
            |session| session.advance(1)
        );

        let mut failed = self::failed();
        assert_refused!(
            failed,
            SessionState::Failed,
            SessionState::Running,
            |session| session.advance(1)
        );

        let mut closed = self::closed();
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Running,
            |session| session.advance(1)
        );
    }

    #[test]
    fn pause_and_resume_name_the_state_they_need() {
        let mut ready = self::ready();
        assert_refused!(
            ready,
            SessionState::Ready,
            SessionState::Paused,
            |session| session.pause()
        );

        let mut paused = self::paused();
        assert_refused!(
            paused,
            SessionState::Paused,
            SessionState::Paused,
            |session| session.pause()
        );

        let mut running = running();
        assert_refused!(
            running,
            SessionState::Running,
            SessionState::Ready,
            |session| session.start()
        );

        let mut closed = self::closed();
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Running,
            |session| session.resume()
        );
    }

    #[test]
    fn save_is_refused_outside_ready_running_and_paused() {
        let mut loading = WorldSession::loading(world_id(), registry(), NoopSink);
        assert_refused!(
            loading,
            SessionState::Loading,
            SessionState::Saving,
            |session| session.save()
        );

        let mut failed = self::failed();
        assert_refused!(
            failed,
            SessionState::Failed,
            SessionState::Saving,
            |session| session.save()
        );

        let mut closed = self::closed();
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Saving,
            |session| session.save()
        );
    }

    #[test]
    fn load_and_replay_are_refused_while_loading_or_closed() {
        let mut loading = WorldSession::loading(world_id(), registry(), NoopSink);
        assert_refused!(
            loading,
            SessionState::Loading,
            SessionState::Ready,
            |session| session.load_generation(1)
        );
        assert_refused!(
            loading,
            SessionState::Loading,
            SessionState::Ready,
            |session| session.replay_to(Tick::ZERO)
        );

        let mut closed = self::closed();
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Ready,
            |session| session.load_previous()
        );
        assert_refused!(
            closed,
            SessionState::Closed,
            SessionState::Ready,
            |session| session.replay_to(Tick::ZERO)
        );
    }

    #[test]
    fn a_failed_session_can_still_be_recovered_or_closed() {
        // `Failed` is terminal for the forward path but not for recovery: the port may still hold
        // the generation before the failed save.
        let mut session = WorldSession::loading(world_id(), registry(), NoopSink);
        assert!(session.finish_loading().is_err());
        assert_eq!(session.state(), SessionState::Failed);
        // The noop sink has no generations, so recovery reports a missing save rather than an
        // illegal transition: the state machine let the call through.
        let error = session
            .load_generation(1)
            .expect_err("no generation exists");
        assert!(matches!(
            error,
            SessionError::Save {
                step: SinkStep::ReadIndex,
                source: SaveError::NotFound { .. }
            }
        ));
        assert_eq!(session.state(), SessionState::Failed);
        session.close().expect("close never fails");
        assert_eq!(session.state(), SessionState::Closed);
    }

    #[test]
    fn close_is_idempotent_and_terminal() {
        let mut session = running();
        session.advance(2).expect("two ticks");
        let tick = session.tick();
        session.close().expect("close never fails");
        assert_eq!(session.state(), SessionState::Closed);
        session
            .close()
            .expect("closing a closed session is a no-op");
        assert_eq!(session.state(), SessionState::Closed);
        assert_eq!(session.tick(), tick, "close does not advance or rewind");
        // The world stays readable after close: closing a window must not destroy the session.
        assert!(session.state().has_world());
    }

    // ------------------------------------------------------------------ backpressure

    #[test]
    fn a_request_over_budget_reports_backpressure_and_owes_the_rest() {
        let mut session = running();
        session.set_tick_budget(budget(3));
        let outcomes = session.advance(5).expect("a cut-short call still succeeds");
        assert_eq!(outcomes.len(), 3);
        assert!(session.is_backpressured());
        assert_eq!(session.state(), SessionState::Running);
        assert_eq!(
            session.backpressure(),
            Some(Backpressure {
                requested: 5,
                applied: 3,
                deferred: 2,
                next_tick: Tick::new(4),
                budget: 3,
            })
        );
        assert_eq!(
            session.tick(),
            Tick::new(3),
            "the world stands where the budget stopped"
        );
    }

    #[test]
    fn backpressure_accepts_the_retry_of_the_pending_tick() {
        let mut session = running();
        session.set_tick_budget(budget(4));
        let first = session.advance(6).expect("cut short after four");
        let pressure = session.backpressure().expect("a receipt");
        assert_eq!(pressure.deferred, 2);
        assert_eq!(pressure.next_tick, Tick::new(5));

        // The retry starts exactly where the receipt says; no tick is skipped and none is run
        // twice, so the produced tick sequence is contiguous across both calls.
        let second = session.advance(pressure.deferred).expect("the retry runs");
        assert_eq!(second.len(), 2);
        assert_eq!(second[0].tick, pressure.next_tick);
        assert_eq!(second[1].tick, pressure.next_tick.checked_next().unwrap());
        let ticks: Vec<u64> = first
            .iter()
            .chain(second.iter())
            .map(|outcome| outcome.tick.get())
            .collect();
        assert_eq!(ticks, vec![1, 2, 3, 4, 5, 6]);

        assert!(!session.is_backpressured(), "the debt was paid");
        assert_eq!(session.backpressure(), None);
        assert_eq!(session.tick(), Tick::new(6));
    }

    #[test]
    fn a_request_inside_the_budget_never_reports_backpressure() {
        let mut session = running();
        session.set_tick_budget(budget(4));
        let outcomes = session.advance(4).expect("exactly the budget");
        assert_eq!(outcomes.len(), 4);
        assert!(!session.is_backpressured());
    }

    #[test]
    fn a_zero_tick_request_runs_nothing_and_keeps_the_world() {
        let mut session = running();
        let hash = Fingerprint::of(session.world());
        let outcomes = session.advance(0).expect("zero ticks is a legal request");
        assert!(outcomes.is_empty());
        assert_eq!(session.tick(), Tick::ZERO);
        assert_eq!(Fingerprint::of(session.world()), hash);
        assert!(!session.is_backpressured());
    }

    #[test]
    fn a_pause_drops_the_backpressure_debt() {
        let mut session = running();
        session.set_tick_budget(budget(2));
        session.advance(5).expect("cut short after two");
        assert!(session.is_backpressured());
        session.pause().expect("Running -> Paused");
        assert_eq!(session.backpressure(), None);
        assert!(!session.is_backpressured());
        assert_eq!(session.tick(), Tick::new(2));
        session.resume().expect("Paused -> Running");
        assert!(
            !session.is_backpressured(),
            "resume does not resurrect the debt"
        );
        let outcomes = session.advance(1).expect("one tick");
        assert_eq!(outcomes[0].tick, Tick::new(3));
    }

    #[test]
    fn a_tick_error_keeps_the_session_running_at_the_failed_tick() {
        let mut at_max = WorldState::default();
        at_max.meta.world_id = world_id();
        at_max.meta.tick = Tick::MAX;
        let mut session = WorldSession::new(at_max, registry(), NoopSink);
        session.start().expect("Ready -> Running");
        session.set_tick_budget(budget(2));
        let error = session
            .advance(2)
            .expect_err("the tick cannot go past the maximum");
        assert!(matches!(error, SessionError::Tick { .. }), "{error}");
        assert_eq!(session.state(), SessionState::Running);
        assert_eq!(session.tick(), Tick::MAX);
        assert!(!session.is_backpressured());
    }

    // ------------------------------------------------------------------ replay

    #[test]
    fn replay_reproduces_every_tick_it_recorded() {
        let mut session = running();
        session.advance(6).expect("six ticks");
        let live = Fingerprint::of(session.world());
        let report = session.replay_to(Tick::new(6)).expect("the replay matches");
        assert_eq!(
            report,
            ReplayReport {
                baseline_tick: Tick::ZERO,
                target_tick: Tick::new(6),
                ticks_compared: 6,
                first_divergence: None,
                final_hash: live,
                final_revision: Revision::new(6),
            }
        );

        // A prefix replays too, and its final hash is the prefix's hash, not the live one.
        session.advance(2).expect("two more ticks");
        let prefix = session.replay_to(Tick::new(3)).expect("a prefix replays");
        assert_eq!(prefix.ticks_compared, 3);
        assert_ne!(prefix.final_hash, live);
        assert_eq!(prefix.final_revision, Revision::new(3));

        // Replaying the baseline itself compares nothing and returns the baseline hash.
        let baseline = session.replay_to(Tick::ZERO).expect("the baseline replays");
        assert_eq!(baseline.ticks_compared, 0);
        assert_eq!(baseline.final_hash, Fingerprint::of(&world()));
    }

    #[test]
    fn replay_refuses_a_target_outside_the_verifiable_window() {
        let mut session = running();
        session.advance(3).expect("three ticks");
        let error = session
            .replay_to(Tick::new(4))
            .expect_err("the live world is at three");
        match error {
            SessionError::ReplayOutOfRange {
                target,
                earliest,
                latest,
            } => {
                assert_eq!(target, Tick::new(4));
                assert_eq!(earliest, Tick::ZERO);
                assert_eq!(latest, Tick::new(3));
            }
            other => panic!("expected ReplayOutOfRange, got {other:?}"),
        }
    }

    #[test]
    fn a_corrupted_trace_is_reported_as_a_divergence_at_its_tick() {
        // The unit-level twin of the forged-save test in `tests/session_persistence.rs`: replay
        // compares recorded fingerprints, so a trace entry that no longer describes the run is a
        // hard error naming the tick. (The integration test corrupts the *input* through the save
        // port; this one corrupts the record directly, which needs private access and therefore
        // lives here.)
        let mut session = running();
        session.advance(5).expect("five ticks");
        let hacked = Fingerprint::new([0xab; 32]);
        session.trace[2].hash = hacked;

        let mut probe = world();
        let registry = registry();
        for _ in 0..3 {
            advance_once(&mut probe, &registry).expect("the probe advances");
        }
        let actual = Fingerprint::of(&probe);

        let error = session
            .replay_to(Tick::new(5))
            .expect_err("the trace was corrupted");
        match error {
            SessionError::ReplayDiverged { divergence } => {
                assert_eq!(
                    divergence,
                    Divergence {
                        tick: Tick::new(3),
                        expected: hacked,
                        actual,
                    }
                );
            }
            other => panic!("expected ReplayDiverged, got {other:?}"),
        }
        // The divergence did not damage the session.
        assert_eq!(session.state(), SessionState::Running);
        assert_eq!(session.tick(), Tick::new(5));
    }

    #[test]
    fn a_revision_that_does_not_match_is_a_divergence_too() {
        let mut session = running();
        session.advance(4).expect("four ticks");
        session.trace[1].revision = Revision::new(99);
        let error = session
            .replay_to(Tick::new(4))
            .expect_err("the revision was corrupted");
        match error {
            SessionError::ReplayDiverged { divergence } => {
                assert_eq!(divergence.tick, Tick::new(2));
            }
            other => panic!("expected ReplayDiverged, got {other:?}"),
        }
    }

    // ------------------------------------------------------------------ boundaries

    /// Rule 1: `world-sim` owns no clock, no filesystem and no database, and its manifest declares
    /// none either. The session's only IO is the `SaveSink` it is given, which the other tests
    /// exercise with an in-memory fake and never with a real file.
    #[test]
    fn world_sim_does_not_touch_the_clock_the_filesystem_or_a_database() {
        // Built with `concat!` so that this test's own source cannot satisfy the scan.
        let forbidden = [
            concat!("std", "::fs"),
            concat!("std", "::net"),
            concat!("std", "::env"),
            concat!("std", "::process"),
            concat!("std", "::time"),
            concat!("In", "stant::now"),
            concat!("System", "Time"),
            concat!("thread", "::sleep"),
            concat!("rus", "qlite"),
            concat!("sq", "lite"),
            concat!("tok", "io"),
        ];
        let sources = [
            ("src/session.rs", include_str!("session.rs")),
            ("src/tick.rs", include_str!("tick.rs")),
            ("src/state.rs", include_str!("state.rs")),
            ("src/projection.rs", include_str!("projection.rs")),
        ];
        for (path, source) in sources {
            for needle in forbidden {
                assert!(
                    !source.contains(needle),
                    "{path} must not contain `{needle}`: world-sim has no clock, no network, no \
                     filesystem and no database"
                );
            }
        }
        let manifest = include_str!("../Cargo.toml");
        for needle in [
            concat!("tok", "io"),
            concat!("rus", "qlite"),
            concat!("req", "west"),
            concat!("tau", "ri"),
        ] {
            assert!(
                !manifest.contains(needle),
                "world-sim must not depend on `{needle}`"
            );
        }
    }
}
