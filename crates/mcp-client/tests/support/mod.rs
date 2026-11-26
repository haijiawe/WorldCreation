//! Shared helpers for the integration tests.
//!
//! Everything here is about the *fixture* server that ships with this crate (a real child process,
//! built from `src/bin/fake_mcp_server.rs`) and about waiting without guessing: every wait in these
//! tests has an upper bound and re-checks its condition, so a slow machine makes a test slower, not
//! flakier.

#![allow(dead_code)]

use mcp_client::{McpClient, ServerSpec};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The longest any single wait in these tests may take before the test fails.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// How often a bounded wait looks again.
pub const TICK: Duration = Duration::from_millis(10);

/// The fixture server binary cargo built for this test run.
///
/// A `[[bin]]` target rather than an example, because cargo then names it here and because
/// `--all-targets` builds it: no test has to know the package's private target directory.
pub fn fixture_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-mcp-server"))
}

/// The directory the fixture lives in: used as the server's working directory.
pub fn fixture_dir() -> PathBuf {
    fixture_exe()
        .parent()
        .expect("a built binary has a parent directory")
        .to_path_buf()
}

/// A spec that starts the fixture in `mode`.
pub fn spec(mode: &str) -> ServerSpec {
    ServerSpec::new(fixture_exe(), fixture_dir())
        .with_arguments(["--mode".to_owned(), mode.to_owned()])
}

/// A spec for a mode that is expected to survive its handshake.
pub fn start(mode: &str) -> McpClient {
    McpClient::start(spec(mode)).expect("the fixture handshakes")
}

/// Waits until `condition` holds, or fails the test once [`PATIENCE`] is spent.
pub fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        std::thread::sleep(TICK);
    }
    panic!("waited {PATIENCE:?} for {what} and it never happened");
}

/// Whether a process id is still running, asked of the operating system rather than assumed.
///
/// Windows answers through `tasklist`, whose output is matched against the id as a whole token so
/// the check does not depend on the console language. Other platforms use `kill -0`.
pub fn process_is_running(pid: u32) -> bool {
    if cfg!(windows) {
        let filter = format!("PID eq {pid}");
        let Ok(output) = std::process::Command::new("tasklist")
            .args(["/FI", &filter, "/NH"])
            .output()
        else {
            // The check could not be made. Saying "gone" would make a zombie look like a pass, so
            // the caller is told the truth: unknown counts as running, and the assertion fails.
            return true;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        text.split(|character: char| !character.is_ascii_alphanumeric())
            .any(|token| token == pid.to_string())
    } else {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .map(|status| status.success())
            .unwrap_or(true)
    }
}
