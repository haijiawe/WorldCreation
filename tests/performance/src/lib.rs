//! `perf-baseline` — the C1 performance recorder for the simulation slice.
//!
//! This crate exists to answer one question with reproducible evidence: *how long does the
//! shipping simulation kernel take for 1,000 beings over 1,000 ticks, and where does that time
//! go?* It is a recorder, not a gate: `jobs/JOB-0004-simulation-slice/contract.md` §6 asks for
//! the numbers to be written into the verification, and `docs/10-performance-budgets-and-transport.md`
//! §4 defines targets the report compares against but never fails on.
//!
//! ## What "shipping path" means here
//!
//! Every number is produced by the same code the game runs:
//!
//! * the world is generated with `world_gen::pipeline::generate` from a
//!   [`world_gen::WorldGenInput`] and materialised into a
//!   [`world_sim::WorldState`] with the same policy `tools/dev/worldctl` uses;
//! * ticks are advanced only through [`world_sim::advance_once`] with a
//!   [`world_sim::SystemRegistry`] holding the six systems from
//!   `crates/world-sim/src/systems/`;
//! * the snapshot is written by [`world_store::write_snapshot`].
//!
//! Nothing is mocked, nothing is re-implemented in the harness, and the harness never adds a
//! fast path of its own.
//!
//! ## Modules
//!
//! * [`cli`] — argument parsing, all invalid input becoming exit code `2`;
//! * [`world`] — generation, materialisation, population inflation and the validity check;
//! * [`measure`] — the timing runs and the snapshot round-trip;
//! * [`report`] — JSONL and human rendering, including the budget comparison;
//! * [`error`] — the single error type and its exit codes.
//!
//! ## Reproducibility
//!
//! `--runs N` repeats the whole measurement in one process and compares state hashes, event and
//! mutation counts, snapshot bytes and hashes, the content hash and the death count. A mismatch
//! is an error, because a timing that cannot be reproduced is not a baseline.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod cli;
pub mod error;
pub mod measure;
pub mod report;
pub mod world;

pub use cli::{Format, Invocation, Options, USAGE, parse};
pub use error::HarnessError;
pub use measure::{Measurement, RunReport, measure, run_once};
pub use report::{JSON_LINE_ORDER, render};
