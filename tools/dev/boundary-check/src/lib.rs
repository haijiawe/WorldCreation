//! Architecture boundary checker for the WorldCreation cargo workspace.
//!
//! It answers one question with evidence: *does the tree on disk still obey
//! `docs/dependency-rules.json`, and does world code still obey the
//! deterministic-execution red lines the JSON cannot express?*
//!
//! Design rules for this crate:
//!
//! * **Fail closed.** Any condition the checker cannot evaluate (unreadable
//!   rules file, unparseable metadata, unreadable source) is a tool error
//!   (exit 2), never a pass.
//! * **Read the live graph.** `cargo metadata --no-deps` is the only source for
//!   members and declared dependencies; no crate names are hardcoded.
//! * **Explain every finding.** Each violation names the rule id, the file and
//!   the line (line 0 means the manifest as a whole), and `--explain` prints
//!   which rules are enforced, partial or delegated.

pub mod assets;
pub mod checks;
pub mod cli;
pub mod error;
pub mod graph;
pub mod io_scan;
pub mod rules;
pub mod scan;
pub mod selftest;

pub use error::ToolError;
