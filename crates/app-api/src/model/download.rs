//! The model download: one transfer per process, owned by the API layer rather than the host
//! (CAP-111's missing caller).
//!
//! # Why this lives in `app-api` and not in the desktop host
//!
//! `docs/dependency-rules.json` says `studio-host -> ["app-api"]`. The host may not depend on
//! `model-client`, but `app-api` already does — it is the crate that owns the `ModelPort` edge. The
//! first draft of this feature put the adapter in the host and failed to compile for exactly that
//! reason; moving it here is not a preference, it is the boundary.
//!
//! # What was missing, and what is not
//!
//! `model-client::fetch` has been complete since JOB-0024: chunked transfer, resume from `.part`,
//! pre-write space check, size + sha256 verification, atomic install, sixteen typed `FetchError`
//! codes. `model-client::integrity` verifies a file on disk. **Neither had a caller in any product
//! path.** This module is that caller; it adds no transfer logic of its own.
//!
//! # Polling, not events
//!
//! `status` and `cancel` take no argument because at most one transfer runs per process. A poll
//! returns *state*, so a dropped sample or a page reload repairs itself, where a missed event leaves
//! a progress bar frozen for ever. The transfer runs on its own thread, so no call blocks.
//!
//! # Two shapes this module and the panel had to agree on
//!
//! * **Byte counts travel as decimal strings.** A 4 GB model exceeds JavaScript's exact integer
//!   range, and this repository already sends `bytes_written`, `tick` and `revision` as strings.
//! * **`fraction_milli` is thousandths (0–1000), not percent.** `FetchProgress::fraction_milli`
//!   already computes that; converting here would make the host's 500 and the panel's 50% disagree.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use model_client::CancelToken;
use model_client::fetch::{FetchProgress, FetchRequest, ModelFetcher};
use model_client::integrity::ExpectedModelFile;

/// Where a download is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    /// Nothing has been started in this process.
    Idle,
    /// A worker thread is transferring.
    Running,
    /// The file is installed and verified.
    Done,
    /// The transfer stopped; `wire_code` says why.
    Failed,
    /// The caller fired the cancel token; the `.part` file is kept for a resume.
    Cancelled,
}

impl DownloadState {
    /// The stable wire word the panel switches on.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// One snapshot of the transfer.
///
/// `Serialize` because this is a Tauri command's return value; the field names are the wire contract
/// the panel was written against (`downloaded_bytes`, `fraction_milli`, …), so renaming one is a
/// breaking change on both sides.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DownloadStatus {
    /// Where the download is.
    pub state: DownloadState,
    /// Bytes on disk, including any resumed prefix. Decimal string.
    pub downloaded_bytes: String,
    /// Expected total when known. Decimal string.
    pub total_bytes: Option<String>,
    /// Progress in thousandths (0–1000), or `None` when the total is unknown.
    pub fraction_milli: Option<u32>,
    /// The path the verified file will occupy.
    pub target_path: Option<String>,
    /// Lowercase hex sha256 of the installed file, once verified.
    pub sha256: Option<String>,
    /// Bytes that came from a `.part` file instead of the network.
    pub resumed_from_bytes: String,
    /// `FetchError::wire_code()` when `state` is `Failed`.
    pub wire_code: Option<String>,
    /// The backend's own message, verbatim, when `state` is `Failed`.
    pub message: Option<String>,
    /// Correlation id of the call that produced this snapshot.
    pub correlation_id: String,
}

impl DownloadStatus {
    /// The snapshot before anything has been started.
    #[must_use]
    pub fn idle(correlation_id: &str) -> Self {
        Self {
            state: DownloadState::Idle,
            downloaded_bytes: "0".to_owned(),
            total_bytes: None,
            fraction_milli: None,
            target_path: None,
            sha256: None,
            resumed_from_bytes: "0".to_owned(),
            wire_code: None,
            message: None,
            correlation_id: correlation_id.to_owned(),
        }
    }

    /// The snapshot the moment a transfer is accepted, before its first progress report.
    ///
    /// Answering `Running` immediately matters: the panel's start button must not look dead while
    /// the first chunk is in flight, and a freshly spawned worker that has not reported yet would
    /// otherwise be indistinguishable from a refusal.
    #[must_use]
    pub fn starting(
        target_path: String,
        expected_bytes: Option<u64>,
        correlation_id: &str,
    ) -> Self {
        Self {
            state: DownloadState::Running,
            downloaded_bytes: "0".to_owned(),
            total_bytes: expected_bytes.map(|value| value.to_string()),
            fraction_milli: Some(0),
            target_path: Some(target_path),
            sha256: None,
            resumed_from_bytes: "0".to_owned(),
            wire_code: None,
            message: None,
            correlation_id: correlation_id.to_owned(),
        }
    }
}

/// What the worker records when it finishes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    /// Installed and verified.
    Done {
        /// Where it landed.
        target_path: String,
        /// The digest that was verified.
        sha256: String,
        /// Bytes that came from a `.part`.
        resumed_from_bytes: u64,
    },
    /// Stopped, with the backend's code.
    Failed {
        /// `FetchError::wire_code()`.
        wire_code: String,
        /// The backend's message.
        message: String,
    },
}

/// The shared, single transfer slot.
///
/// A `Mutex` rather than atomics because a snapshot is several fields that must agree: a downloaded
/// count from one instant beside a total from another is a bar that jumps backwards. The worker
/// takes the lock only to write, never while transferring.
#[derive(Debug, Default)]
pub struct DownloadSlot {
    /// The current snapshot, if anything started.
    status: Mutex<Option<DownloadStatus>>,
    /// The token the running worker polls, if one is running.
    cancel: Mutex<Option<CancelToken>>,
    /// Whether a worker is in flight.
    running: AtomicBool,
}

impl DownloadSlot {
    /// An empty slot.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a transfer is in flight.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// The current snapshot, or the idle one when nothing has started.
    ///
    /// # Panics
    ///
    /// Panics if a previous caller panicked while holding the lock. That cannot leave a half-written
    /// snapshot: every writer replaces the whole `Option` in one assignment.
    #[must_use]
    pub fn snapshot(&self, correlation_id: &str) -> DownloadStatus {
        let guard = self.status.lock().expect("download status lock");
        match guard.as_ref() {
            Some(status) => {
                let mut status = status.clone();
                status.correlation_id = correlation_id.to_owned();
                status
            }
            None => DownloadStatus::idle(correlation_id),
        }
    }

    /// Fires the cancel token, if one exists, and answers the snapshot after firing.
    ///
    /// The state is forced to `Cancelled` only while a transfer runs: cancelling a finished or idle
    /// download must not rewrite `Done` into `Cancelled`.
    pub fn cancel(&self, correlation_id: &str) -> DownloadStatus {
        if let Some(token) = self.cancel.lock().expect("cancel lock").as_ref() {
            token.fire();
        }
        if self.is_running()
            && let Some(status) = self.status.lock().expect("status lock").as_mut()
        {
            status.state = DownloadState::Cancelled;
        }
        self.snapshot(correlation_id)
    }

    /// Reserves the slot for one transfer, or `None` when one is already running.
    ///
    /// `compare_exchange` rather than load-then-store: two callers can arrive together, and two
    /// workers writing one file is the corruption the single-slot rule exists to prevent.
    pub fn begin(&self, first: DownloadStatus) -> Option<CancelToken> {
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return None;
        }
        let token = CancelToken::new();
        *self.cancel.lock().expect("cancel lock") = Some(token.clone());
        *self.status.lock().expect("status lock") = Some(first);
        Some(token)
    }

    /// Records one progress report from the worker.
    fn record_progress(&self, progress: FetchProgress) {
        // The guard is bound first: `lock().expect(..).as_mut()` in a `let ... else` drops the
        // temporary guard at the end of the statement, so the borrow it handed out would outlive
        // it. Naming the guard keeps it alive for the whole body.
        let mut guard = self.status.lock().expect("status lock");
        let Some(status) = guard.as_mut() else {
            return;
        };
        // A worker still pushing progress after a cancel must not resurrect `Running`.
        if status.state != DownloadState::Running {
            return;
        }
        status.downloaded_bytes = progress.downloaded_bytes.to_string();
        status.total_bytes = progress.total_bytes.map(|value| value.to_string());
        status.fraction_milli = progress.fraction_milli();
        status.resumed_from_bytes = progress.resumed_from_bytes.to_string();
    }

    /// Records the worker's outcome and frees the slot.
    fn finish(&self, outcome: Outcome) {
        if let Some(status) = self.status.lock().expect("status lock").as_mut() {
            match outcome {
                Outcome::Done {
                    target_path,
                    sha256,
                    resumed_from_bytes,
                } => {
                    status.state = DownloadState::Done;
                    status.target_path = Some(target_path);
                    status.sha256 = Some(sha256);
                    status.resumed_from_bytes = resumed_from_bytes.to_string();
                    // The file verified, so it is complete whatever the expectation said.
                    status.fraction_milli = Some(1_000);
                }
                Outcome::Failed { wire_code, message } => {
                    status.state = DownloadState::Failed;
                    status.wire_code = Some(wire_code);
                    status.message = Some(message);
                }
            }
        }
        self.running.store(false, Ordering::SeqCst);
        // Dropping the token makes the next cancel a no-op on a fresh transfer instead of firing a
        // token nobody is listening to.
        *self.cancel.lock().expect("cancel lock") = None;
    }
}

/// Starts one transfer on a worker thread and returns the first snapshot, or `None` when a transfer
/// is already running.
///
/// The worker owns its request, so the thread outlives the call that started it and the slot is the
/// only thing the two sides share.
pub fn start(
    slot: Arc<DownloadSlot>,
    url: String,
    target_path: PathBuf,
    expected: ExpectedModelFile,
    correlation_id: &str,
) -> Option<DownloadStatus> {
    let expected_bytes = expected.size_bytes;
    let first = DownloadStatus::starting(
        target_path.to_string_lossy().into_owned(),
        expected_bytes,
        correlation_id,
    );
    let token = slot.begin(first.clone())?;

    let worker_slot = Arc::clone(&slot);
    std::thread::spawn(move || {
        let request = FetchRequest::new(url, target_path, expected);
        // A client per transfer rather than one shared across transfers: `ModelFetcher` owns its
        // connection pool and its space probe, and a download that fails to build a client must not
        // leave a half-configured one behind for the next attempt.
        let fetcher = match ModelFetcher::new() {
            Ok(fetcher) => fetcher,
            Err(error) => {
                worker_slot.finish(Outcome::Failed {
                    wire_code: error.wire_code().to_owned(),
                    message: error.to_string(),
                });
                return;
            }
        };
        let mut on_progress = |progress: FetchProgress| {
            worker_slot.record_progress(progress);
        };
        match fetcher.fetch(&request, &token, &mut on_progress) {
            Ok(done) => worker_slot.finish(Outcome::Done {
                target_path: done.target_path.to_string_lossy().into_owned(),
                sha256: done.sha256,
                resumed_from_bytes: done.resumed_from_bytes,
            }),
            Err(error) => worker_slot.finish(Outcome::Failed {
                wire_code: error.wire_code().to_owned(),
                message: error.to_string(),
            }),
        }
    });

    Some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_untouched_slot_reports_idle_with_zeros_not_missing_fields() {
        let slot = DownloadSlot::new();
        let status = slot.snapshot("corr-1");
        assert_eq!(status.state, DownloadState::Idle);
        assert_eq!(status.downloaded_bytes, "0");
        assert_eq!(status.resumed_from_bytes, "0");
        assert_eq!(status.correlation_id, "corr-1");
        assert!(status.total_bytes.is_none());
        assert!(status.wire_code.is_none());
    }

    #[test]
    fn a_second_start_is_refused_while_one_runs() {
        let slot = DownloadSlot::new();
        assert!(
            slot.begin(DownloadStatus::starting("a".to_owned(), Some(10), "c1"))
                .is_some()
        );
        assert!(
            slot.begin(DownloadStatus::starting("b".to_owned(), Some(10), "c2"))
                .is_none(),
            "the second is refused, not queued"
        );
        assert!(slot.is_running());
    }

    #[test]
    fn progress_is_recorded_as_decimal_strings_and_thousandths() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), Some(1_000), "c"));
        slot.record_progress(FetchProgress {
            downloaded_bytes: 250,
            total_bytes: Some(1_000),
            resumed_from_bytes: 0,
        });
        let status = slot.snapshot("c");
        assert_eq!(status.downloaded_bytes, "250");
        assert_eq!(status.total_bytes.as_deref(), Some("1000"));
        assert_eq!(status.fraction_milli, Some(250));
    }

    #[test]
    fn finishing_frees_the_slot_so_a_new_transfer_can_start() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), Some(1), "c"));
        slot.finish(Outcome::Done {
            target_path: "t".to_owned(),
            sha256: "a".repeat(64),
            resumed_from_bytes: 0,
        });
        assert!(!slot.is_running());
        assert!(
            slot.begin(DownloadStatus::starting("u".to_owned(), Some(1), "c2"))
                .is_some(),
            "a finished transfer must not block the next one"
        );
    }

    #[test]
    fn a_failure_carries_the_backends_own_code() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), Some(1), "c"));
        slot.finish(Outcome::Failed {
            wire_code: model_client::fetch::CODE_TIMEOUT.to_owned(),
            message: "the body stalled".to_owned(),
        });
        let status = slot.snapshot("c");
        assert_eq!(status.state, DownloadState::Failed);
        assert_eq!(status.wire_code.as_deref(), Some("timeout"));
        assert_eq!(status.message.as_deref(), Some("the body stalled"));
    }

    #[test]
    fn progress_arriving_after_a_cancel_does_not_resurrect_running() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), Some(1_000), "c"));
        assert_eq!(slot.cancel("c").state, DownloadState::Cancelled);
        slot.record_progress(FetchProgress {
            downloaded_bytes: 500,
            total_bytes: Some(1_000),
            resumed_from_bytes: 0,
        });
        assert_eq!(slot.snapshot("c").state, DownloadState::Cancelled);
    }

    #[test]
    fn cancelling_when_nothing_runs_does_not_invent_a_state() {
        let slot = DownloadSlot::new();
        assert_eq!(slot.cancel("c").state, DownloadState::Idle);
    }

    #[test]
    fn a_done_file_reads_as_complete_even_without_an_expectation() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), None, "c"));
        slot.finish(Outcome::Done {
            target_path: "t".to_owned(),
            sha256: "b".repeat(64),
            resumed_from_bytes: 7,
        });
        let status = slot.snapshot("c");
        assert_eq!(status.fraction_milli, Some(1_000));
        assert_eq!(status.resumed_from_bytes, "7");
        assert_eq!(status.sha256.as_deref(), Some("b".repeat(64).as_str()));
    }

    #[test]
    fn the_state_words_are_the_ones_the_panel_switches_on() {
        assert_eq!(DownloadState::Idle.as_str(), "idle");
        assert_eq!(DownloadState::Running.as_str(), "running");
        assert_eq!(DownloadState::Done.as_str(), "done");
        assert_eq!(DownloadState::Failed.as_str(), "failed");
        assert_eq!(DownloadState::Cancelled.as_str(), "cancelled");
    }
}
