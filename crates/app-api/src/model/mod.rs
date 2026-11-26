//! The model side of the API: the download a user triggers, and what the panel polls.
//!
//! One transfer per process, `app-api`-owned because `studio-host` may only depend on this crate
//! (`docs/dependency-rules.json`), and the `model-client` edge lives here.

pub mod download;

pub use download::{DownloadSlot, DownloadState, DownloadStatus, start};
pub use model_client::integrity::ExpectedModelFile;

/// Builds the expectation the download verifies against.
///
/// Re-exported as a function rather than exposing model_client's type through this crate's public
/// surface: the host may depend only on app-api, so every model-client type it needs has to be
/// reachable from here.
#[must_use]
pub fn expected_file(size_bytes: u64, sha256: impl Into<String>) -> ExpectedModelFile {
    ExpectedModelFile::of_size_and_sha256(size_bytes, sha256)
}
