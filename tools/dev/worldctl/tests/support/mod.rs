//! Shared helpers for `worldctl`'s integration tests.
//!
//! The tests drive the **real binary** (`CARGO_BIN_EXE_worldctl`) rather than calling
//! [`worldctl::run`] in-process, because half of what §5.4 freezes is process behaviour:
//! stdout must carry results and nothing else, diagnostics must land on stderr, and the
//! exit code must be `0`/`1`/`2`. Only a real process can be checked for that.
//!
//! Sandboxes live under the platform temp directory, named from the process id and a
//! counter rather than a clock, and are removed on drop.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

/// Distinguishes sandboxes within one test binary.
static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A throwaway directory holding one or more world directories.
pub struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    /// Creates an empty sandbox.
    pub fn new(label: &str) -> Self {
        let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "worldctl-test-{}-{serial}-{label}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("could not create the test sandbox");
        Self { root }
    }

    /// The sandbox root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The world directory inside the sandbox (not created; `worldctl new` creates it).
    pub fn world(&self) -> PathBuf {
        self.root.join("world")
    }

    /// [`Sandbox::world`] as a string, for the argument list.
    pub fn world_arg(&self) -> String {
        self.world().display().to_string()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// One finished `worldctl` invocation.
pub struct Run {
    /// The process exit code (`-1` if the process was killed by a signal).
    pub code: i32,
    /// Everything the process wrote to stdout.
    pub stdout: String,
    /// Everything the process wrote to stderr.
    pub stderr: String,
}

/// Runs the built binary with `args`.
pub fn worldctl(args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_worldctl"))
        .args(args)
        .output()
        .expect("could not spawn worldctl");
    Run {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

impl Run {
    /// Parses every non-empty stdout line as a JSON object.
    ///
    /// Panics if a line is not valid JSON, which is itself the assertion that stdout is a
    /// machine channel (contract §5.4 rule 1).
    pub fn lines(&self) -> Vec<serde_json::Value> {
        self.stdout
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                serde_json::from_str(line)
                    .unwrap_or_else(|error| panic!("stdout line is not JSON: {line:?}: {error}"))
            })
            .collect()
    }

    /// Asserts stdout held exactly one JSON object and returns it.
    pub fn single(&self) -> serde_json::Value {
        let lines = self.lines();
        assert_eq!(
            lines.len(),
            1,
            "expected exactly one stdout line, got {}: {:?}",
            lines.len(),
            self.stdout
        );
        lines.into_iter().next().expect("one line")
    }

    /// Asserts stdout was empty — the "a failure prints no result" rule.
    pub fn assert_silent_stdout(&self) {
        assert!(
            self.stdout.trim().is_empty(),
            "a failing invocation must not write to stdout, got {:?}",
            self.stdout
        );
    }
}
