//! The one error type the harness reports and the exit codes it maps to.
//!
//! Two classes only, because the job contract distinguishes exactly two:
//!
//! * [`HarnessError::Usage`] — the caller's command line is not usable (bad number, unknown
//!   archetype, zero beings, zero ticks, unknown flag). Exit code `2`.
//! * everything else — a *measurement* could not be taken: generation or materialisation
//!   failed, the kernel returned [`world_sim::SimError`], the state did not validate, or the
//!   snapshot did not round-trip. Exit code `1`.
//!
//! Being over a performance budget is **not** an error: this recorder only reports (see
//! `jobs/JOB-0004-simulation-slice/contract.md` §6, "性能（只记录）").

use std::fmt;

/// How the harness failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HarnessError {
    /// The command line is not usable; the message names the offending flag.
    Usage(String),
    /// The world generator or the `WorldOutput` → `WorldState` bridge refused the recipe.
    World(String),
    /// The generated world did not satisfy the invariants this harness relies on.
    InvalidWorld(String),
    /// A `SystemRegistry` could not be built.
    Registry(String),
    /// `world_sim::advance_once` returned an error while driving the shipping path.
    Simulation(String),
    /// The snapshot payload could not be encoded or decoded.
    Codec(String),
    /// `world_store::write_snapshot` / `read_snapshot` failed.
    Snapshot(String),
    /// The filesystem refused an operation under `.tmp/perf/`.
    Io(String),
    /// The measurement ran, but two runs of the same flags disagreed. The report is not
    /// reproducible, so its numbers are not evidence.
    NotReproducible(String),
    /// A self-check inside the harness failed (accounting mismatch, unexpected system id).
    SelfCheck(String),
}

impl HarnessError {
    /// The process exit code this error maps to.
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::World(_)
            | Self::InvalidWorld(_)
            | Self::Registry(_)
            | Self::Simulation(_)
            | Self::Codec(_)
            | Self::Snapshot(_)
            | Self::Io(_)
            | Self::NotReproducible(_)
            | Self::SelfCheck(_) => 1,
        }
    }

    /// Whether this error is the caller's command-line mistake.
    #[must_use]
    pub const fn is_usage(&self) -> bool {
        matches!(self, Self::Usage(_))
    }
}

impl fmt::Display for HarnessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) => write!(formatter, "{message}"),
            Self::World(message) => write!(formatter, "world generation failed: {message}"),
            Self::InvalidWorld(message) => {
                write!(formatter, "generated world does not validate: {message}")
            }
            Self::Registry(message) => write!(formatter, "system registry rejected: {message}"),
            Self::Simulation(message) => write!(formatter, "tick driver failed: {message}"),
            Self::Codec(message) => write!(formatter, "state encoding failed: {message}"),
            Self::Snapshot(message) => write!(formatter, "snapshot failed: {message}"),
            Self::Io(message) => write!(formatter, "file operation failed: {message}"),
            Self::NotReproducible(message) => write!(formatter, "not reproducible: {message}"),
            Self::SelfCheck(message) => write!(formatter, "harness self-check failed: {message}"),
        }
    }
}
