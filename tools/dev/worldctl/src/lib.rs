//! `worldctl` — drive a real world through the real kernel, without Tauri.
//!
//! The desktop app is one adapter over `world-gen`, `world-sim`, `world-store` and
//! `app-api`. This crate is the other one: a local, network-free CLI that generates a
//! world, advances it, persists it, replays it and projects it, using **only** those
//! crates. If any of them secretly needed Tauri, `worldctl` could not work — so a green
//! `worldctl` end-to-end run is the proof that the simulation slice is headless.
//!
//! # What each subcommand is wired to
//!
//! | Subcommand | Real code path |
//! |---|---|
//! | `new` | [`world_gen::pipeline::generate`] → [`world::materialise`] → [`world_sim::session::WorldSession::save`] |
//! | `tick` | [`world_sim::session::WorldSession::advance`] → `save` |
//! | `info` | [`world_sim::session::WorldSession::open`] → [`world_sim::projection::state_hash`] |
//! | `save` | [`world_sim::session::WorldSession::save`] |
//! | `replay` | `load_generation` → `advance` → [`world_sim::session::WorldSession::replay_to`] |
//! | `query` | [`app_api::projection::projection_query`] over the live [`world_sim::state::WorldState`] |
//!
//! # Stream discipline (contract §5.4 rule 1)
//!
//! **stdout carries results only**: every successful command writes one compact JSON
//! object per line, and nothing else. Every diagnostic — progress notes, warnings, error
//! text — goes to stderr. `worldctl ... | jq -c .` therefore works, and a `jq` consumer
//! never sees a stray log line.
//!
//! # Exit codes (contract §5.4 rule 6)
//!
//! * `0` — the command ran and its result is what was expected;
//! * `1` — the command ran, but the result contradicts expectation: replay divergence, a
//!   save whose payload no longer hashes to the digest recorded in the index, a corrupt
//!   snapshot, an illegal session transition. This is the "the world disagreed with
//!   itself" code;
//! * `2` — the invocation could not be carried out at all: unusable arguments, an unknown
//!   archetype/view, a directory that is not a `worldctl` world, or an I/O failure.
//!
//! Nothing in this crate panics on bad input: every failure path returns a
//! [`ToolError`] carrying the exit code the process should use.
//!
//! # On-disk contract
//!
//! A world directory holds the canonical save layout plus one sidecar of ours.
//!
//! The save layout is not described here, because it is not this crate's knowledge:
//! `docs/dependency-rules.json` gives `world-store` the world database and the boundary
//! checker forbids any other module from even naming its files. `worldctl` therefore asks
//! [`world_store::WorldPaths`] for every path it needs — [`world_store::WorldPaths::index`]
//! for the save index, [`world_store::WorldPaths::snapshots`] for the snapshot directory,
//! [`world_store::WorldPaths::create_save_dirs`] to create them. If the layout ever
//! changes, it changes in the owning crate and this CLI follows for free.
//!
//! The only file this crate names inside a world directory is its own sidecar,
//! [`manifest::MANIFEST_FILE`], which records which world the directory holds (world id,
//! seed, archetype, generator version, the output digest) — see [`manifest`] for why the
//! index cannot answer that question.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod census;
pub mod cli;
pub mod commands;
pub mod error;
pub mod explain;
pub mod manifest;
pub mod wire;
pub mod world;

pub use error::{Exit, ToolError};

/// Runs one invocation and returns the process exit code.
///
/// This is the whole binary: parsing, dispatch and exit-code mapping. `main` is a
/// wrapper so `cargo test -p worldctl` can exercise the CLI without spawning a process.
pub fn run(argv: &[String]) -> u8 {
    match cli::parse(argv).and_then(commands::dispatch) {
        Ok(exit) => exit.code(),
        Err(error) => {
            eprintln!("worldctl: {error}");
            error.exit().code()
        }
    }
}
