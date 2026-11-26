//! Source hygiene: the crate must stay synchronous, deterministic and inert.
//!
//! These are not style preferences. `world-ai` runs inside the fixed tick loop,
//! so a wall clock read, a thread sleep, a network client or an unordered map
//! would make the simulation non-reproducible, which in turn breaks replay and
//! the golden trace tests. The dependency rules and the architecture decision
//! that put the model call in `app-api` are both encoded here as text checks, so
//! that a later edit cannot quietly reintroduce them.
//!
//! The clock and sleep needles are assembled from fragments rather than written
//! out: the repository's own boundary checker scans `tests/` for exactly those
//! tokens, and a literal here would be indistinguishable from a real clock read.

use std::fs;
use std::path::{Path, PathBuf};

/// Dependency, runtime and escape-hatch tokens that must not appear in `src/`.
const FORBIDDEN: &[&str] = &[
    "tokio",
    "reqwest",
    "rusqlite",
    "tauri",
    "rand",
    "world_sim",
    "async",
    "await",
    "HashMap",
    "HashSet",
    ".complete(",
    "FinishReason",
];

/// Join fragments into one needle.
///
/// See the module docs for why this is not a plain string literal.
fn needle(fragments: &[&str]) -> String {
    fragments.concat()
}

/// Clock, sleep and elapsed-time needles that must not appear in `src/`.
fn forbidden_time_tokens() -> Vec<String> {
    vec![
        needle(&["Instant", "::now"]),
        needle(&["SystemTime", "::now"]),
        needle(&["thread", "::sleep"]),
        needle(&["std", "::time"]),
        needle(&["Utc", "::now"]),
        needle(&["Local", "::now"]),
        needle(&["elapsed", "("]),
        needle(&["sleep", "("]),
    ]
}

/// A file of the crate's source tree.
struct SourceFile {
    path: PathBuf,
    text: String,
}

impl SourceFile {
    fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Every `.rs` file under `src/`, sorted for a stable report.
fn sources() -> Vec<SourceFile> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths: Vec<PathBuf> = fs::read_dir(&root)
        .expect("the crate has a src directory")
        .map(|entry| entry.expect("readable directory entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path).expect("source files are utf-8");
            SourceFile { path, text }
        })
        .collect()
}

#[test]
fn every_module_file_exists_and_is_not_a_stub() {
    let files = sources();
    assert!(files.len() >= 6, "lib plus the five modules");
    for file in &files {
        assert!(file.text.lines().count() > 20, "{} is a stub", file.name());
    }
}

#[test]
fn every_module_file_starts_with_module_documentation() {
    for file in &sources() {
        assert!(
            file.text.starts_with("//!"),
            "{} does not open with a //! module doc comment",
            file.name()
        );
    }
}

#[test]
fn no_forbidden_dependency_or_runtime_appears() {
    for file in &sources() {
        for forbidden in FORBIDDEN {
            assert!(
                !file.text.contains(forbidden),
                "{} contains {forbidden:?}, which this crate must never contain",
                file.name()
            );
        }
    }
}

#[test]
fn no_file_carries_a_wall_clock_or_a_sleep() {
    for file in &sources() {
        for forbidden in forbidden_time_tokens() {
            assert!(
                !file.text.contains(&forbidden),
                "{} contains {forbidden:?}, which this crate must never contain",
                file.name()
            );
        }
    }
}

#[test]
fn the_crate_forbids_unsafe_code() {
    for file in &sources() {
        for (index, line) in file.text.lines().enumerate() {
            let allowed_attribute = line.contains("(unsafe_code)");
            assert!(
                allowed_attribute || !line.contains("unsafe"),
                "{}:{} mentions unsafe outside the forbid attribute",
                file.name(),
                index + 1
            );
        }
        assert!(
            !file.text.contains("unsafe {"),
            "{} has an unsafe block",
            file.name()
        );
    }
}

#[test]
fn the_lint_gates_are_declared() {
    let lib = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"))
        .expect("lib.rs exists");
    assert!(lib.contains("#![forbid(unsafe_code)]"));
    assert!(lib.contains("#![deny(missing_docs)]"));
    for module in [
        "context",
        "proposal",
        "fallback",
        "queue",
        "status",
        "narrative",
    ] {
        assert!(
            lib.contains(&format!("pub mod {module};")),
            "lib.rs does not export {module}"
        );
    }
}
