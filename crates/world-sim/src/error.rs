//! Error types raised by the simulation kernel.
//!
//! Every error names the system, aggregate, entity and field that produced it so a
//! failed tick can be diagnosed without replaying the world. Nothing here reads a
//! clock, touches the filesystem or depends on a platform API.

use world_domain::{DomainError, EntityId, Revision, Stage, StateLens, SystemId, Tick};
use world_rng::RngError;

/// Failure that aborts an entire tick.
///
/// [`crate::tick::advance_once`] converts any of these into "the world did not
/// advance": the caller's [`crate::state::WorldState`] is left exactly as it was.
#[derive(Debug, thiserror::Error)]
pub enum SimError {
    /// A system failed while planning its changes.
    #[error(transparent)]
    System(#[from] SystemError),
    /// A change set failed validation or could not be landed.
    #[error(transparent)]
    Apply(#[from] ApplyError),
    /// The logical clock has no next tick.
    #[error("cannot advance past tick {tick}: the logical clock is exhausted")]
    TickOverflow {
        /// The tick that could not be advanced.
        tick: Tick,
    },
    /// The revision counter has no next value.
    #[error("cannot advance past revision {revision}: the revision counter is exhausted")]
    RevisionOverflow {
        /// The revision that could not be advanced.
        revision: Revision,
    },
}

/// A failure inside one system's `run` implementation.
///
/// The kernel never panics on a system error: it aborts the tick and returns this
/// value to the driver, which can log it and retry on the next wall-clock budget.
#[derive(Debug, thiserror::Error)]
pub enum SystemError {
    /// The system's own logic rejected the state it observed.
    #[error("system {system} failed: {detail}")]
    Failed {
        /// The system that failed.
        system: SystemId,
        /// Human-readable explanation.
        detail: String,
    },
    /// A random stream refused a draw (exhausted or empty range).
    #[error("system {system} could not derive randomness")]
    Rng {
        /// The system that failed.
        system: SystemId,
        /// The underlying RNG failure.
        #[source]
        source: RngError,
    },
    /// The system built a change the kernel refuses to even validate.
    #[error("system {system} produced an invalid change: {detail}")]
    InvalidChange {
        /// The system that failed.
        system: SystemId,
        /// Human-readable explanation.
        detail: String,
    },
}

/// A registry rejected the systems it was given.
///
/// The registry is built once per process, so these errors are programming errors
/// rather than runtime conditions.
#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    /// Two systems declare the same [`SystemId`].
    #[error("system id {id} is registered more than once")]
    DuplicateSystemId {
        /// The duplicated id.
        id: SystemId,
    },
    /// A descriptor violates a `world-domain` invariant (for example a lens listed
    /// twice inside `reads`).
    #[error("system {id} has an invalid descriptor: {source}")]
    InvalidDescriptor {
        /// The system whose descriptor is invalid.
        id: SystemId,
        /// The domain-level rejection.
        #[source]
        source: DomainError,
    },
    /// A `parallel_safe` system conflicts with another system of its stage on a state lens.
    ///
    /// A lens appearing in both `reads` and `writes` of the *same* system is legal
    /// (read-modify-write); this error is about two *different* systems a parallel
    /// scheduler could run at the same time. Systems that declare `parallel_safe: false`
    /// may conflict freely, which is what the flag means.
    #[error(
        "parallel-safe system {id} conflicts with stage {stage} peer {peer} on state lens '{lens}'"
    )]
    ParallelUnsafe {
        /// The offending `parallel_safe` system.
        id: SystemId,
        /// The stage both systems run in.
        stage: Stage,
        /// The other system of that stage involved in the conflict.
        peer: SystemId,
        /// The lens the two systems disagree about.
        lens: StateLens,
    },
    /// A system declares a cadence that would never run.
    #[error("system {id} declares a zero-tick cadence")]
    ZeroCadence {
        /// The offending system.
        id: SystemId,
    },
}

/// A change set was rejected before any of it was applied.
///
/// [`crate::applier::apply`] validates the whole set first, so receiving one of these
/// means the world state is still byte-identical to what it was on entry.
#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    /// A mutation names an entity that does not exist in this state.
    #[error("mutation targets unknown {aggregate} {id}")]
    UnknownEntity {
        /// The aggregate family that was searched, for example `"being"`.
        aggregate: &'static str,
        /// The missing entity.
        id: EntityId,
    },
    /// A mutation writes a value outside the range the field accepts.
    #[error("mutation sets {field} of {aggregate} {id} to {value}, outside {min}..={max}")]
    ValueOutOfRange {
        /// The aggregate family being written.
        aggregate: &'static str,
        /// The entity being written.
        id: EntityId,
        /// The field name.
        field: &'static str,
        /// The rejected value.
        value: i64,
        /// Inclusive lower bound.
        min: i64,
        /// Inclusive upper bound.
        max: i64,
    },
    /// Two mutations in one change set write the same field of the same entity.
    #[error("change set writes {field} of {aggregate} {id} more than once")]
    DuplicateWrite {
        /// The aggregate family being written.
        aggregate: &'static str,
        /// The entity being written.
        id: EntityId,
        /// The field name.
        field: &'static str,
    },
    /// A mutation would leave a reference pointing at nothing.
    #[error("mutation sets {field} of {aggregate} {id} to {target}, which does not exist")]
    DanglingReference {
        /// The aggregate family being written.
        aggregate: &'static str,
        /// The entity being written.
        id: EntityId,
        /// The referring field.
        field: &'static str,
        /// The target that does not exist.
        target: EntityId,
    },
    /// A `SetLastRun` mutation targets a system other than the one being applied.
    #[error("system {found} tried to record a run for system {expected}")]
    UnexpectedSystem {
        /// The system the applier is applying for.
        expected: SystemId,
        /// The system named by the mutation.
        found: SystemId,
    },
    /// A `SetLastRun` mutation carries a tick other than the tick being applied.
    #[error("mutation records tick {found} while applying tick {expected}")]
    TickMismatch {
        /// The tick being applied.
        expected: Tick,
        /// The tick named by the mutation.
        found: Tick,
    },
    /// The narrative sequence is exhausted.
    #[error("the event sequence has no next value: history is full")]
    EventSequenceOverflow,
    /// An appended event is malformed (identifier or payload rejected by `world-domain`).
    #[error("the appended event is invalid: {detail}")]
    InvalidEvent {
        /// Human-readable explanation.
        detail: String,
    },
    /// A mutation writes to an entity that exists but is no longer alive.
    ///
    /// This is separate from [`ApplyError::UnknownEntity`] on purpose: a dead
    /// being is still in `Society.beings` (that map only ever grows, so an id is
    /// never reissued), and "the row is there but you may not write it" is a
    /// different diagnosis from "there is no such row".
    #[error("mutation targets dead {aggregate} {id}")]
    NotAlive {
        /// The aggregate family being written.
        aggregate: &'static str,
        /// The entity that is present but dead.
        id: EntityId,
    },
}
