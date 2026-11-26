//! Fixtures for the host's own tests.
//!
//! The host is command plumbing: what it can be tested for without a live webview is
//! argument merging, correlation-id stamping, log/exit contracts, and reporting the
//! errors `app_api` returns. Those need an app-data directory and nothing else — a
//! seeded world belongs to `app_api`'s tests, where the catalog and the projection
//! workspace live.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A temporary app data directory that deletes itself.
///
/// Named after the test so a failure that leaves a directory behind is traceable, and
/// suffixed with the pid + a counter so parallel test binaries never collide.
#[derive(Debug)]
pub struct TempDataDir {
    path: PathBuf,
}

impl TempDataDir {
    /// Creates an empty data directory for `label`.
    pub fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = format!(
            "studio-host-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create the temporary data dir");
        Self { path }
    }

    /// The data directory the host would be given.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        // Best effort: a leaked temp dir must not fail the test that just passed.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
