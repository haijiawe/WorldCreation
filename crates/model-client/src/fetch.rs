//! Getting a model file onto the disk: download, resume, update, verify.
//!
//! [`integrity`] answers "is the file at this path the model it
//! claims to be". This module is the other half of CAP-111: it *puts* a file
//! there, from an `http://` or `https://` source, and refuses to call it
//! installed until [`verify_model_file`] has accepted the exact bytes it just
//! wrote.
//!
//! Five things live here:
//!
//! * [`ModelFetcher::fetch`] — the transfer itself: a `.part` file, a resumable
//!   `Range` request, a pre-flight disk-space check, a full `size + sha256`
//!   verification of the finished `.part`, and only then an atomic rename into
//!   place. A failed transfer never replaces a working model.
//! * [`decide_update`] — "is the local file the file the manifest asks for",
//!   answered as [`UpdateVerdict`] (up to date / needs download / wrong size /
//!   wrong contents) without touching the network. [`classify_report`] is the
//!   pure part of it, so the four-way decision is pinned by a table test.
//! * [`FetchProgress`] — the callback a UI needs to draw a progress bar.
//! * [`SpaceProbe`] — the disk precheck, injected so tests can simulate a full
//!   disk without filling one.
//! * [`FetchError`] — a closed set of wire codes on top of the twelve that
//!   [`integrity`] already defines.
//!
//! # The invariants this module exists to keep
//!
//! 1. **No half file is ever installed.** Bytes go to `<target>.part`; the
//!    target is only ever replaced by a rename of a `.part` that verified. A
//!    crash, a kill or a broken network leaves the previously installed model
//!    untouched, and at worst a `.part` to resume from.
//! 2. **A verified file is verified as a whole.** Resume is checked at the end
//!    with a full-file SHA-256 pass over the bytes on disk, never by trusting
//!    the ranges the server said it sent. A server that quietly serves the wrong
//!    bytes in the middle of a range fails here.
//! 3. **Memory does not scale with the model.** The body is read through one
//!    [`FETCH_CHUNK_BYTES`] buffer and written straight to the file; the
//!    verification pass of [`verify_model_file`] then streams through its own
//!    [`HASH_BUFFER_BYTES`](crate::integrity::HASH_BUFFER_BYTES) buffer. Peak
//!    resident memory is one chunk plus one hash buffer plus whatever the HTTP
//!    stack keeps in flight — a few megabytes for a 40 GB file, not 40 GB.
//! 4. **Every failure has a stable code.** [`FetchError::wire_code`] returns a
//!    `&'static str` from a closed set, pinned by tests, so `app-api` maps a
//!    broken download onto a diagnostic without matching Rust enums.
//!
//! # Blocking by design
//!
//! [`ModelFetcher::fetch`] is synchronous. A download is minutes of sequential
//! I/O with a progress callback; the async runtime this crate already has is for
//! chatting with a model, not for moving bytes. Callers that live on an async
//! executor must run it on a blocking thread (`tokio::task::spawn_blocking`),
//! **not** call it from inside a runtime: `reqwest`'s blocking client parks the
//! calling thread and would stall the executor.
//!
//! # What this module does not do
//!
//! No proxy support, no authentication headers, no multi-source mirroring, no
//! persistent resume metadata beyond the length of the `.part` file, no
//! delta/incremental updates, and no scheduler that decides *when* to update:
//! `decide_update` says what should happen to one file, and nothing here calls
//! it. `jobs/JOB-0024-model-download-and-update/verification.md` records those
//! gaps rather than implying they are closed.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::integrity::{
    self, DiskSpaceReport, ExpectedModelFile, IntegrityError, ModelFileReport, ModelFileStatus,
    verify_model_file,
};
use crate::port::CancelToken;

/// How many bytes are read from the socket and written to the file per step.
///
/// 256 KiB is large enough that a 500 MiB model is ~2 000 writes rather than
/// ~128 000, and small enough that progress callbacks are frequent, that a
/// cancel is observed within one chunk, and that a dozen concurrent fetches cost
/// a dozen quarters of a megabyte rather than a dozen gigabytes.
pub const FETCH_CHUNK_BYTES: usize = 256 * 1024;

/// Default slack demanded on top of the bytes still to transfer.
///
/// A disk check that asks for exactly the remaining bytes is a race: the volume
/// also has to hold the old model until the rename, and the OS needs room for
/// its own bookkeeping. 64 MiB is small next to any real model and large enough
/// that "it fit the precheck but failed mid-write" needs a very busy disk.
pub const DEFAULT_RESERVE_BYTES: u64 = 64 * 1024 * 1024;

/// Default stall deadline: how long a transfer may go without receiving a byte.
///
/// This is deliberately *not* a total wall-clock budget. A 4.4 GB model on a
/// slow link legitimately takes an hour; a fixed total timeout would kill it,
/// while a stalled connection (a proxy that stopped forwarding) should be
/// abandoned quickly. [`FetchLimits::max_bytes`] is the other half of "a
/// transfer must not run forever": a byte budget rather than a time budget.
pub const DEFAULT_STALL_TIMEOUT_MS: u64 = 60_000;

/// Suffix appended to the target path for the in-progress file.
pub const PART_SUFFIX: &str = ".part";

/// Wire code: the url did not parse as a url.
pub const CODE_INVALID_URL: &str = "invalid_url";
/// Wire code: the url is well formed but not `http://` or `https://`.
pub const CODE_UNSUPPORTED_SCHEME: &str = "unsupported_scheme";
/// Wire code: a download was asked for without both a size and a sha256.
pub const CODE_EXPECTATION_INCOMPLETE: &str = "expectation_incomplete";
/// Wire code: the HTTP client could not be constructed (TLS backend, etc.).
pub const CODE_CLIENT_BUILD_FAILED: &str = "client_build_failed";
/// Wire code: the request or the connection failed below HTTP.
pub const CODE_TRANSPORT_FAILED: &str = "transport_failed";
/// Wire code: the transfer stalled for longer than the stall deadline.
pub const CODE_TIMEOUT: &str = "timeout";
/// Wire code: the caller cancelled the transfer.
pub const CODE_CANCELLED: &str = "cancelled";
/// Wire code: the transfer reached the byte budget before the body ended.
pub const CODE_BYTE_CAP_EXCEEDED: &str = "byte_cap_exceeded";
/// Wire code: the connection ended before the declared body did.
pub const CODE_TRUNCATED: &str = "truncated";
/// Wire code: the server answered with a status that is not 200 or 206.
pub const CODE_HTTP_STATUS: &str = "http_status";
/// Wire code: a 206 whose `Content-Range` does not describe the resume asked for.
pub const CODE_BAD_CONTENT_RANGE: &str = "bad_content_range";
/// Wire code: a local file operation failed (open, write, create directory).
pub const CODE_IO_FAILED: &str = "io_failed";
/// Wire code: the verified `.part` could not be renamed onto the target.
pub const CODE_RENAME_FAILED: &str = "rename_failed";
/// Wire code: the local file already matches the manifest.
pub const CODE_UP_TO_DATE: &str = "up_to_date";
/// Wire code: there is no local file, so there is nothing to keep.
pub const CODE_NEEDS_DOWNLOAD: &str = "needs_download";
/// Wire code: the local file has the wrong length, so it must be re-fetched.
pub const CODE_SIZE_MISMATCH_REDOWNLOAD: &str = "size_mismatch_redownload";
/// Wire code: the local file has the right length and the wrong bytes.
pub const CODE_HASH_MISMATCH_REDOWNLOAD: &str = "hash_mismatch_redownload";

/// Knobs for one transfer.
///
/// [`Default`] is what production wants: the default slack, the default stall
/// deadline, and a byte budget equal to the bytes still missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchLimits {
    /// Hard cap on bytes transferred by this call.
    ///
    /// `None` means "the bytes still missing", i.e. the transfer is allowed to
    /// complete but not one byte more: a server that keeps sending past the
    /// declared size is a runaway (or a lying) server, and
    /// [`FetchError::ByteCapExceeded`] says so instead of filling the disk.
    /// `Some(n)` is stricter and is how a caller stops a transfer after a fixed
    /// amount — the `.part` keeps what arrived, so a later call resumes it.
    pub max_bytes: Option<u64>,
    /// How long a single body read may block before the transfer is abandoned.
    ///
    /// `None` disables the stall deadline; a stalled connection then blocks
    /// until the operating system gives up on the socket.
    pub stall_timeout: Option<Duration>,
    /// Slack demanded on top of the remaining bytes by the disk precheck.
    pub reserve_bytes: u64,
}

impl Default for FetchLimits {
    fn default() -> Self {
        Self {
            max_bytes: None,
            stall_timeout: Some(Duration::from_millis(DEFAULT_STALL_TIMEOUT_MS)),
            reserve_bytes: DEFAULT_RESERVE_BYTES,
        }
    }
}

/// One download: where from, where to, and what the result must be.
///
/// The [`ExpectedModelFile`] must name **both** the size and the digest. A
/// download without an expected size cannot detect a truncation, and a download
/// without a digest cannot detect a corrupted byte — the two failures that
/// matter most for a multi-gigabyte file, so neither may be left to chance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchRequest {
    /// The `http://` or `https://` url of the file.
    pub url: String,
    /// Where the verified file must end up.
    pub target_path: PathBuf,
    /// Size and digest the finished file must have.
    pub expected: ExpectedModelFile,
    /// Byte budget, stall deadline and disk slack.
    pub limits: FetchLimits,
}

impl FetchRequest {
    /// A request with the default limits.
    pub fn new(
        url: impl Into<String>,
        target_path: impl Into<PathBuf>,
        expected: ExpectedModelFile,
    ) -> Self {
        Self {
            url: url.into(),
            target_path: target_path.into(),
            expected,
            limits: FetchLimits::default(),
        }
    }

    /// The in-progress path for this request's target.
    pub fn part_path(&self) -> PathBuf {
        part_path(&self.target_path)
    }
}

/// One progress sample.
///
/// Samples are emitted before the first byte of a run (with
/// [`Self::downloaded_bytes`] equal to what a resume is starting from), after
/// every chunk, and once more after the file has been verified and installed.
/// They are monotonically non-decreasing within a run, and the last one always
/// reports the expected size — those two properties are what a progress bar
/// needs and what the tests assert; nothing here depends on *when* a sample
/// arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchProgress {
    /// Bytes of the file that are on disk now, including any resumed prefix.
    pub downloaded_bytes: u64,
    /// Size the finished file must have, when it is known.
    pub total_bytes: Option<u64>,
    /// Bytes that were already in the `.part` file when this run started.
    pub resumed_from_bytes: u64,
}

impl FetchProgress {
    /// Progress in thousandths, for a UI that wants an integer percentage.
    ///
    /// `None` when the total is unknown. An empty file is reported as complete
    /// (`Some(1000)`) rather than as a division by zero.
    pub fn fraction_milli(&self) -> Option<u32> {
        let total = self.total_bytes?;
        if total == 0 {
            return Some(1_000);
        }
        let done = self.downloaded_bytes.min(total) as u128;
        Some(((done * 1_000) / total as u128) as u32)
    }

    /// Whether this sample says the file is fully on disk.
    pub fn is_complete(&self) -> bool {
        matches!(self.total_bytes, Some(total) if self.downloaded_bytes >= total)
    }
}

/// What a successful [`ModelFetcher::fetch`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchOutcome {
    /// The path that now holds the verified file.
    pub target_path: PathBuf,
    /// Size of the installed file, which the verification confirmed.
    pub final_size_bytes: u64,
    /// Lowercase hex SHA-256 the verification computed.
    pub sha256: String,
    /// Bytes that came from an existing `.part` instead of the network.
    pub resumed_from_bytes: u64,
    /// Bytes this call pulled off the network.
    pub bytes_transferred: u64,
    /// Whether the target already verified, so nothing was transferred at all.
    pub reused_existing_file: bool,
    /// Wall-clock time from the start of the call to the moment the body was
    /// fully on disk, excluding the verifying hash pass (which is
    /// [`verify_elapsed`](Self::verify_elapsed)) and excluding the disk
    /// precheck. Zero when nothing was transferred because an already verified
    /// file was reused, or because a complete `.part` was installed.
    pub elapsed: Duration,
    /// Wall-clock time of the verification hash pass this call ran, whether
    /// over freshly transferred bytes, a resumed `.part`, or a file that was
    /// already in place.
    pub verify_elapsed: Duration,
}

/// The disk precheck, as a trait so a test can fake a full disk.
///
/// The production implementation is [`SystemSpaceProbe`]; tests use
/// [`FixedSpaceProbe`] to say "this volume has 3 bytes free" without creating
/// such a volume. Injection here is not test scaffolding smuggled into the API:
/// a caller that manages its own quota (a save-file budget, a container) can
/// supply its own answer, and the fetcher does not care where the number
/// comes from.
pub trait SpaceProbe: Send + Sync {
    /// Reports whether `required_bytes` more bytes fit on the volume behind
    /// `directory`.
    ///
    /// # Errors
    ///
    /// [`IntegrityError::TargetMissing`] when the directory does not exist, or
    /// [`IntegrityError::SpaceQueryFailed`] when the volume refuses to answer.
    fn available_for(
        &self,
        directory: &Path,
        required_bytes: u64,
    ) -> Result<DiskSpaceReport, IntegrityError>;
}

/// Asks the operating system for the volume's free space.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemSpaceProbe;

impl SpaceProbe for SystemSpaceProbe {
    fn available_for(
        &self,
        directory: &Path,
        required_bytes: u64,
    ) -> Result<DiskSpaceReport, IntegrityError> {
        integrity::check_disk_space(directory, required_bytes)
    }
}

/// A probe that always reports the same numbers, whatever the volume has.
///
/// Used by the tests to reach [`FetchError::InsufficientSpace`] without writing
/// a single byte, and usable in production by a caller that enforces a budget of
/// its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedSpaceProbe {
    /// Bytes reported as available.
    pub available_bytes: u64,
    /// Bytes reported as the volume's total size.
    pub total_bytes: u64,
}

impl FixedSpaceProbe {
    /// A probe that reports `available_bytes` free out of `total_bytes`.
    pub fn new(available_bytes: u64, total_bytes: u64) -> Self {
        Self {
            available_bytes,
            total_bytes,
        }
    }

    /// A probe for a volume with essentially nothing left.
    pub fn full() -> Self {
        Self::new(0, 64 * 1024 * 1024)
    }
}

impl SpaceProbe for FixedSpaceProbe {
    fn available_for(
        &self,
        directory: &Path,
        required_bytes: u64,
    ) -> Result<DiskSpaceReport, IntegrityError> {
        // A missing directory is still a real fault even in a fake probe: the
        // fake is about the number, not about pretending the path exists.
        if !directory.is_dir() {
            return Err(IntegrityError::TargetMissing {
                path: directory.to_path_buf(),
            });
        }
        Ok(DiskSpaceReport {
            target_dir: directory.to_path_buf(),
            required_bytes,
            available_bytes: self.available_bytes,
            total_bytes: self.total_bytes,
        })
    }
}

/// Downloads model files: `.part`, resume, verify, rename.
///
/// A fetcher owns one HTTP client, so construct one per application and reuse
/// it; the client is what keeps the connection pool and the TLS session cache
/// alive. It is `Send + Sync`, so one fetcher can serve several worker threads.
pub struct ModelFetcher {
    client: reqwest::blocking::Client,
    space: Box<dyn SpaceProbe>,
}

impl ModelFetcher {
    /// A fetcher that asks the operating system for free space.
    ///
    /// # Errors
    ///
    /// [`FetchError::ClientBuildFailed`] when the HTTP/TLS client cannot be
    /// constructed (for example when no system trust store is readable).
    pub fn new() -> Result<Self, FetchError> {
        Self::with_space_probe(Box::new(SystemSpaceProbe))
    }

    /// A fetcher whose disk precheck is `space`.
    ///
    /// # Errors
    ///
    /// [`FetchError::ClientBuildFailed`] when the HTTP/TLS client cannot be
    /// constructed.
    pub fn with_space_probe(space: Box<dyn SpaceProbe>) -> Result<Self, FetchError> {
        let client = reqwest::blocking::Client::builder()
            // The default already follows ten redirects; naming it here makes
            // the limit part of this crate's decision rather than a dependency's
            // silent default. A model mirror that redirects to a CDN is normal.
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|error| FetchError::ClientBuildFailed {
                detail: error.to_string(),
            })?;
        Ok(Self { client, space })
    }

    /// Fetches `request` and installs it at `request.target_path`.
    ///
    /// The sequence, and why each step is where it is:
    ///
    /// 1. The url and the expectation are validated. A download needs both a
    ///    size and a digest, so a half-specified expectation is refused before
    ///    any network traffic ([`FetchError::ExpectationIncomplete`]).
    /// 2. If the target already verifies, nothing happens and the outcome says
    ///    [`FetchOutcome::reused_existing_file`]. This makes a repeated call
    ///    free of surprises — in particular, a second call during a UI retry
    ///    cannot replace a good file with a fresh download.
    /// 3. A `.part` left by an earlier attempt is measured. A complete `.part`
    ///    is verified and installed without touching the network; a corrupt one
    ///    is deleted.
    /// 4. The disk precheck asks for the missing bytes plus
    ///    [`FetchLimits::reserve_bytes`], and fails with
    ///    [`FetchError::InsufficientSpace`] *before* the first byte is written.
    /// 5. The request goes out with `Range: bytes=<n>-` when a prefix exists. A
    ///    `206` continues the file; a `200` means the server ignored the range,
    ///    so the `.part` is truncated and the file is fetched again from the
    ///    first byte (there is no way to resume against a server that will not
    ///    serve ranges, and appending a full body to a prefix would corrupt it).
    /// 6. The body is streamed to the `.part` through one
    ///    [`FETCH_CHUNK_BYTES`] buffer, checking the cancel token and the byte
    ///    budget between chunks.
    /// 7. The finished `.part` goes through [`verify_model_file`] — size *and*
    ///    digest, as a whole file, whether or not a range was used. On failure
    ///    the `.part` is **deleted** and the error carries the report: a
    ///    corrupt prefix would silently poison every later resume, and the
    ///    diagnosis (expected vs actual digest) is in the error, so keeping
    ///    gigabytes of known-bad bytes buys nothing.
    /// 8. Only a verified `.part` is renamed onto the target. The rename is the
    ///    commit point: before it the old file is intact, after it the new file
    ///    is complete.
    ///
    /// # Errors
    ///
    /// [`FetchError`], whose [`wire_code`](FetchError::wire_code) is a stable
    /// string from a closed set. Interrupted transfers
    /// ([`FetchError::Cancelled`], [`FetchError::Timeout`],
    /// [`FetchError::Truncated`], [`FetchError::ByteCapExceeded`]) keep the
    /// `.part` so the next call resumes; a failed verification deletes it; the
    /// previously installed target is never modified by a failed call.
    pub fn fetch(
        &self,
        request: &FetchRequest,
        cancel: &CancelToken,
        on_progress: &mut dyn FnMut(FetchProgress),
    ) -> Result<FetchOutcome, FetchError> {
        let started = Instant::now();
        validate_source_url(&request.url)?;
        let (expected_bytes, expected_sha256) = complete_expectation(request)?;
        let expected =
            ExpectedModelFile::of_size_and_sha256(expected_bytes, expected_sha256.clone());
        let target = request.target_path.clone();
        let part = part_path(&target);
        let directory = working_directory(&target);

        // (2) An already installed file wins over everything: re-downloading a
        // good model because a UI retried a button is pure waste.
        if let Some(report) = installed_report(&target, &expected)? {
            let _ = fs::remove_file(&part); // a leftover .part can never be needed
            let sha256 = report.measured_sha256.unwrap_or(expected_sha256);
            on_progress(FetchProgress {
                downloaded_bytes: expected_bytes,
                total_bytes: Some(expected_bytes),
                resumed_from_bytes: 0,
            });
            return Ok(FetchOutcome {
                target_path: target,
                final_size_bytes: expected_bytes,
                sha256,
                resumed_from_bytes: 0,
                bytes_transferred: 0,
                reused_existing_file: true,
                elapsed: Duration::ZERO,
                verify_elapsed: report.hash_elapsed.unwrap_or_default(),
            });
        }

        // (3) How much of a previous attempt is on disk?
        let mut resumed_from = part_length(&part);
        if resumed_from > expected_bytes {
            // Longer than the target file: it cannot be a prefix of it. (A
            // server that sent more than the declared size, a .part from a
            // different model, a hand-edited file.)
            remove_part(&part)?;
            resumed_from = 0;
        }
        if resumed_from == expected_bytes {
            let report = verify_model_file(&part, &expected).map_err(FetchError::Integrity)?;
            if report.is_ok() {
                let sha256 = report.measured_sha256.unwrap_or(expected_sha256.clone());
                install(&part, &target)?;
                on_progress(FetchProgress {
                    downloaded_bytes: expected_bytes,
                    total_bytes: Some(expected_bytes),
                    resumed_from_bytes: resumed_from,
                });
                return Ok(FetchOutcome {
                    target_path: target,
                    final_size_bytes: expected_bytes,
                    sha256,
                    resumed_from_bytes: resumed_from,
                    bytes_transferred: 0,
                    reused_existing_file: false,
                    elapsed: Duration::ZERO,
                    verify_elapsed: report.hash_elapsed.unwrap_or_default(),
                });
            }
            // A complete-but-wrong .part is worthless as a prefix and would be
            // re-fetched anyway; drop it so the restart is honest.
            remove_part(&part)?;
            resumed_from = 0;
        }

        // (4) Room for what is still missing, plus slack, before any write.
        let remaining = expected_bytes.saturating_sub(resumed_from);
        let required = remaining.saturating_add(request.limits.reserve_bytes);
        let space = self
            .space
            .available_for(&directory, required)
            .map_err(FetchError::Integrity)?;
        if !space.enough() {
            return Err(FetchError::InsufficientSpace(space));
        }

        // (5) Ask for the rest, and decide how the answer is handled.
        let mut builder = self.client.get(&request.url);
        if let Some(stall) = request.limits.stall_timeout {
            // Per-read deadline: `reqwest`'s blocking client applies the request
            // timeout to every body read, so this is a stall detector rather
            // than a total budget.
            builder = builder.timeout(stall);
        }
        if resumed_from > 0 {
            builder = builder.header(reqwest::header::RANGE, format!("bytes={resumed_from}-"));
        }
        let mut response = builder.send().map_err(|error| {
            transport_error(
                &request.url,
                error,
                resumed_from,
                request.limits.stall_timeout,
            )
        })?;

        let status = response.status().as_u16();
        let offset = match status {
            200 => {
                // The server ignored `Range` (or there was none). Anything
                // already in the `.part` is useless: appending a whole body to
                // a prefix would produce a file of the wrong length and the
                // wrong contents. Restart from zero, explicitly.
                0
            }
            206 => {
                if resumed_from == 0 {
                    return Err(FetchError::BadContentRange {
                        url: request.url.clone(),
                        header: content_range_header(&response).unwrap_or_default(),
                        problem: PartialContentProblem::NoRangeRequested,
                        detail: String::from(
                            "the server answered 206 but no range was requested, so the body is \
                             not a continuation of anything",
                        ),
                    });
                }
                check_content_range(&response, &request.url, resumed_from, expected_bytes)?;
                resumed_from
            }
            other => {
                return Err(FetchError::HttpStatus {
                    status: other,
                    url: request.url.clone(),
                });
            }
        };

        // The prefix the caller is told about is the one actually used: a
        // restart reports zero, so a UI does not claim a resume that did not
        // happen.
        let resumed_from = if offset == 0 { 0 } else { resumed_from };

        // (6) Stream the body into the `.part`.
        let mut sink = open_part(&part, offset == 0)?;
        let cap = request
            .limits
            .max_bytes
            .unwrap_or_else(|| expected_bytes.saturating_sub(offset));
        let transferred = {
            let mut body = BodySink {
                response: &mut response,
                file: &mut sink,
                part_path: &part,
                url: &request.url,
                already_bytes: offset,
                total_bytes: expected_bytes,
                cap_bytes: cap,
                stall_timeout: request.limits.stall_timeout,
                cancel,
                on_progress,
            };
            body.pump()?
        };
        sink.flush().map_err(|source| FetchError::IoFailed {
            path: part.clone(),
            action: "flush the .part file",
            source,
        })?;
        drop(sink); // close before verifying: no half-written handle in the way

        // A body that ended early is a truncation whether the transport reported
        // it as an error or as a clean end of stream: either way the file is not
        // the model, the `.part` is a valid prefix, and hashing it would only
        // spend ten seconds proving what the byte count already says.
        let received_total = offset.saturating_add(transferred);
        if received_total < expected_bytes {
            return Err(FetchError::Truncated {
                expected_bytes,
                received_bytes: received_total,
                detail: String::from("the connection ended before the declared body did"),
            });
        }

        // (7) The whole file, not just the part that just arrived.
        let verify_started = Instant::now();
        let report = verify_model_file(&part, &expected).map_err(FetchError::Integrity)?;
        let verify_elapsed = verify_started.elapsed();
        if !report.is_ok() {
            remove_part(&part)?;
            return Err(FetchError::VerificationFailed(Box::new(report)));
        }
        let sha256 = report.measured_sha256.unwrap_or(expected_sha256);

        // (8) Commit.
        install(&part, &target)?;
        on_progress(FetchProgress {
            downloaded_bytes: expected_bytes,
            total_bytes: Some(expected_bytes),
            resumed_from_bytes: resumed_from,
        });
        Ok(FetchOutcome {
            target_path: target,
            final_size_bytes: expected_bytes,
            sha256,
            resumed_from_bytes: resumed_from,
            bytes_transferred: transferred,
            reused_existing_file: false,
            elapsed: verify_started.saturating_duration_since(started),
            verify_elapsed,
        })
    }
}

impl std::fmt::Debug for ModelFetcher {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ModelFetcher")
            .field("client", &"reqwest::blocking::Client")
            .field("space", &"dyn SpaceProbe")
            .finish()
    }
}

/// The pump that turns a response body into `.part` bytes.
///
/// A separate struct rather than a nine-argument function: the state that must
/// agree (how much is already on disk, how much the file should be, how much
/// this run may still write) is otherwise easy to transpose at a call site.
struct BodySink<'a> {
    response: &'a mut reqwest::blocking::Response,
    file: &'a mut File,
    part_path: &'a Path,
    url: &'a str,
    /// Bytes already in the file when this run started (the resume offset).
    already_bytes: u64,
    /// Size the finished file must have.
    total_bytes: u64,
    /// Bytes this run may transfer at most.
    cap_bytes: u64,
    stall_timeout: Option<Duration>,
    cancel: &'a CancelToken,
    on_progress: &'a mut dyn FnMut(FetchProgress),
}

impl BodySink<'_> {
    /// Copies the body to the file, returning the bytes transferred.
    fn pump(&mut self) -> Result<u64, FetchError> {
        // One buffer for the whole transfer: peak memory does not depend on the
        // model's size.
        let mut buffer = vec![0_u8; FETCH_CHUNK_BYTES];
        let mut transferred = 0_u64;
        (self.on_progress)(FetchProgress {
            downloaded_bytes: self.already_bytes,
            total_bytes: Some(self.total_bytes),
            resumed_from_bytes: self.already_bytes,
        });
        loop {
            if self.cancel.is_fired() {
                return Err(FetchError::Cancelled {
                    downloaded_bytes: self.already_bytes + transferred,
                });
            }
            let read = match self.response.read(&mut buffer) {
                Ok(read) => read,
                Err(error) => {
                    let received = self.already_bytes + transferred;
                    if is_timeout(&error) {
                        return Err(FetchError::Timeout {
                            url: self.url.to_string(),
                            waited_ms: self
                                .stall_timeout
                                .map(|stall| stall.as_millis() as u64)
                                .unwrap_or_default(),
                            received_bytes: received,
                        });
                    }
                    // Everything that was asked for already arrived: the socket
                    // dying after the last byte is not a failed transfer.
                    if received >= self.total_bytes {
                        break;
                    }
                    return Err(FetchError::Truncated {
                        expected_bytes: self.total_bytes,
                        received_bytes: received,
                        detail: error.to_string(),
                    });
                }
            };
            if read == 0 {
                break;
            }
            let room = self.cap_bytes.saturating_sub(transferred);
            if read as u64 > room {
                // Write only what the budget allows, then stop: the `.part`
                // holds a correct prefix that a later call can resume.
                let allowed = room as usize;
                self.file
                    .write_all(&buffer[..allowed])
                    .map_err(|source| FetchError::IoFailed {
                        path: self.part_path.to_path_buf(),
                        action: "write to the .part file",
                        source,
                    })?;
                transferred += allowed as u64;
                return Err(FetchError::ByteCapExceeded {
                    cap_bytes: self.cap_bytes,
                    downloaded_bytes: self.already_bytes + transferred,
                });
            }
            self.file
                .write_all(&buffer[..read])
                .map_err(|source| FetchError::IoFailed {
                    path: self.part_path.to_path_buf(),
                    action: "write to the .part file",
                    source,
                })?;
            transferred += read as u64;
            (self.on_progress)(FetchProgress {
                downloaded_bytes: self.already_bytes + transferred,
                total_bytes: Some(self.total_bytes),
                resumed_from_bytes: self.already_bytes,
            });
        }
        Ok(transferred)
    }
}

/// What should be done about the file at `target`, given `expected`.
///
/// [`UpdateVerdict::UpToDate`] | [`UpdateVerdict::NeedsDownload`] |
/// [`UpdateVerdict::SizeMismatchRedownload`] |
/// [`UpdateVerdict::HashMismatchRedownload`] — one closed set, four wire codes,
/// no fifth state implied. The decision reads the local file and (when the size
/// matches) hashes it; it never touches the network, so it is cheap to test and
/// safe to call on a UI thread that is deciding whether to show "update".
///
/// # Errors
///
/// [`FetchError::Integrity`] when the expectation is empty
/// ([`IntegrityError::NoExpectation`]), malformed
/// ([`IntegrityError::InvalidExpectation`]), or names a path that is not a file
/// ([`IntegrityError::NotAFile`]). A *missing* file is not an error: it is
/// [`UpdateVerdict::NeedsDownload`].
pub fn decide_update(
    target: &Path,
    expected: &ExpectedModelFile,
) -> Result<UpdateDecision, FetchError> {
    let report = verify_model_file(target, expected).map_err(FetchError::Integrity)?;
    let verdict = classify_report(&report);
    let partial_bytes = partial_length(target, expected);
    Ok(UpdateDecision {
        target_path: target.to_path_buf(),
        verdict,
        report: Some(report),
        partial_bytes,
        expected: expected.clone(),
    })
}

/// The pure half of [`decide_update`]: a verdict from a verification report.
///
/// `Missing` and `SizeMismatch` need no digest — the file is known not to be
/// the model — while `HashMismatch` is the only verdict that proves a redownload
/// has to happen even though the length matched.
pub fn classify_report(report: &ModelFileReport) -> UpdateVerdict {
    match &report.status {
        ModelFileStatus::Ok => UpdateVerdict::UpToDate,
        ModelFileStatus::Missing => UpdateVerdict::NeedsDownload,
        ModelFileStatus::SizeMismatch {
            expected_bytes,
            actual_bytes,
        } => UpdateVerdict::SizeMismatchRedownload {
            expected_bytes: *expected_bytes,
            actual_bytes: *actual_bytes,
        },
        ModelFileStatus::HashMismatch {
            expected_sha256,
            actual_sha256,
        } => UpdateVerdict::HashMismatchRedownload {
            expected_sha256: expected_sha256.clone(),
            actual_sha256: actual_sha256.clone(),
        },
    }
}

/// What [`decide_update`] concluded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateDecision {
    /// The file the question was about.
    pub target_path: PathBuf,
    /// The verdict.
    pub verdict: UpdateVerdict,
    /// The verification behind the verdict, or `None` when the file was absent
    /// and no hash was computed.
    pub report: Option<ModelFileReport>,
    /// Bytes already in `<target>.part` that a resume would keep.
    pub partial_bytes: u64,
    /// The expectation the verdict was reached against, kept so a caller can
    /// pass the same one to [`ModelFetcher::fetch`].
    pub expected: ExpectedModelFile,
}

impl UpdateDecision {
    /// The stable wire code for this verdict.
    pub fn wire_code(&self) -> &'static str {
        self.verdict.wire_code()
    }

    /// Whether a download is needed (i.e. any verdict but
    /// [`UpdateVerdict::UpToDate`]).
    pub fn needs_download(&self) -> bool {
        self.verdict.needs_download()
    }
}

/// The four answers [`decide_update`] can give.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateVerdict {
    /// The local file already matches the manifest.
    UpToDate,
    /// There is no local file.
    NeedsDownload,
    /// The local file has the wrong length.
    SizeMismatchRedownload {
        /// Length the manifest asks for.
        expected_bytes: u64,
        /// Length the file has.
        actual_bytes: u64,
    },
    /// The local file has the right length and the wrong contents.
    HashMismatchRedownload {
        /// Digest the manifest asks for.
        expected_sha256: String,
        /// Digest the file has.
        actual_sha256: String,
    },
}

impl UpdateVerdict {
    /// The stable wire code for this verdict.
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::UpToDate => CODE_UP_TO_DATE,
            Self::NeedsDownload => CODE_NEEDS_DOWNLOAD,
            Self::SizeMismatchRedownload { .. } => CODE_SIZE_MISMATCH_REDOWNLOAD,
            Self::HashMismatchRedownload { .. } => CODE_HASH_MISMATCH_REDOWNLOAD,
        }
    }

    /// Whether this verdict asks for a download.
    pub fn needs_download(&self) -> bool {
        !matches!(self, Self::UpToDate)
    }
}

/// Why a `206 Partial Content` answer was refused.
///
/// [`FetchError::BadContentRange`] is only one wire code (`bad_content_range`),
/// but the causes are not interchangeable: a multipart body is a mirror this
/// client cannot assemble, a wrong start is a resume that raced a different
/// file, an unsatisfied range means the source no longer has the bytes, and a
/// disagreeing total means the source is serving a different size than the
/// manifest promised. A caller that wants to react — retry, restart, tell the
/// user the manifest is stale — needs to tell those apart without reading
/// English out of a message, so the refusal carries this discriminator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PartialContentProblem {
    /// A `206` arrived for a request that carried no `Range` header at all, so
    /// the body is not the continuation of anything.
    NoRangeRequested,
    /// The `206` carried no `Content-Range` header, so there is nothing to
    /// check the body against.
    MissingHeader,
    /// The answer is `multipart/byteranges`: several ranges in one body, which
    /// this client refuses rather than mis-assembling.
    MultipartBody,
    /// The header said `bytes */total` — the source has no such range to give.
    UnsatisfiedRange,
    /// The header is not `bytes <start>-<end>/<total>`.
    MalformedHeader,
    /// The body starts somewhere other than the end of the `.part` file.
    WrongStart,
    /// The header's total is not the size the expectation asks for.
    TotalDisagrees,
}

/// Why a fetch or an update decision failed.
///
/// A closed set: [`Self::wire_code`] maps every variant onto a stable
/// `&'static str`, and the two variants that wrap another module's answer
/// ([`Self::Integrity`], [`Self::VerificationFailed`]) reuse that module's codes
/// rather than inventing a second vocabulary for the same fact.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FetchError {
    /// The url did not parse as an absolute url.
    #[error("bad model url {url}: {detail}")]
    InvalidUrl {
        /// The url as given.
        url: String,
        /// What was wrong with it.
        detail: String,
    },
    /// The url is well formed but not an `http`/`https` url.
    #[error("model url {url} uses scheme {scheme:?}, but only http and https are fetched")]
    UnsupportedScheme {
        /// The url as given.
        url: String,
        /// The scheme that was found, lowercased.
        scheme: String,
    },
    /// A download was asked for without both a size and a digest.
    #[error(
        "{target} was asked to be downloaded without {detail}; a download must name both the size \
         and the sha256, because otherwise a truncation or a corrupted byte cannot be detected"
    )]
    ExpectationIncomplete {
        /// The target the download was for.
        target: PathBuf,
        /// Which half of the expectation is missing.
        detail: &'static str,
    },
    /// The HTTP client could not be constructed.
    #[error("could not build the http client for model downloads: {detail}")]
    ClientBuildFailed {
        /// The client library's complaint.
        detail: String,
    },
    /// An integrity question could not be answered.
    #[error(transparent)]
    Integrity(#[from] IntegrityError),
    /// The volume does not have room for the download.
    #[error(
        "not enough space for the download into {}: {required} bytes are needed, {available} are \
         available (short by {short})",
        .0.target_dir.display(),
        required = .0.required_bytes,
        available = .0.available_bytes,
        short = .0.shortfall_bytes()
    )]
    InsufficientSpace(DiskSpaceReport),
    /// The request failed below HTTP: DNS, connect, TLS, a reset socket.
    #[error("the request for {url} failed after {received_bytes} bytes: {detail}")]
    TransportFailed {
        /// The url that was asked for.
        url: String,
        /// How much of the body had arrived.
        received_bytes: u64,
        /// The transport's complaint.
        detail: String,
    },
    /// The transfer stalled for longer than the stall deadline.
    #[error(
        "the download from {url} received nothing for {waited_ms} ms after {received_bytes} bytes, \
         so the connection was abandoned"
    )]
    Timeout {
        /// The url that was asked for.
        url: String,
        /// The stall deadline that expired, in milliseconds.
        waited_ms: u64,
        /// How much of the body had arrived.
        received_bytes: u64,
    },
    /// The caller cancelled the transfer.
    #[error("the download was cancelled after {downloaded_bytes} bytes")]
    Cancelled {
        /// Bytes on disk, kept for a resume.
        downloaded_bytes: u64,
    },
    /// The transfer reached its byte budget before the body ended.
    #[error(
        "the download stopped at its byte budget of {cap_bytes} bytes after \
         {downloaded_bytes} bytes were written"
    )]
    ByteCapExceeded {
        /// The budget that was hit.
        cap_bytes: u64,
        /// Bytes on disk, kept for a resume.
        downloaded_bytes: u64,
    },
    /// The connection ended before the declared body did.
    #[error(
        "the connection to the model source ended after {received_bytes} of {expected_bytes} bytes: \
         {detail}"
    )]
    Truncated {
        /// The size the file must have.
        expected_bytes: u64,
        /// How much arrived.
        received_bytes: u64,
        /// The transport's complaint.
        detail: String,
    },
    /// The server answered with a status that cannot be a body of the model.
    #[error("the model source answered HTTP {status} for {url}")]
    HttpStatus {
        /// The status code.
        status: u16,
        /// The url that was asked for.
        url: String,
    },
    /// A `206` whose `Content-Range` does not describe the resume that was asked
    /// for.
    ///
    /// The `problem` field says which way it failed; the
    /// variant is never produced for a `200` (that is a restart, not a range),
    /// and never for a refusal that leaves the reassembled file ambiguous.
    #[error("the model source answered 206 for {url} with Content-Range {header:?}: {detail}")]
    BadContentRange {
        /// The url that was asked for.
        url: String,
        /// The header as received, or an empty string when it was absent.
        header: String,
        /// Which kind of unusable answer this was.
        problem: PartialContentProblem,
        /// Why it was refused, in one sentence for a log or a UI.
        detail: String,
    },
    /// The finished file did not verify.
    #[error(
        "the downloaded file {} did not verify ({}); the .part file was deleted and the previously \
         installed model is untouched",
        .0.path.display(),
        .0.wire_code()
    )]
    VerificationFailed(Box<ModelFileReport>),
    /// A local file operation failed.
    #[error("could not {action} at {}: {source}", path.display())]
    IoFailed {
        /// The path involved.
        path: PathBuf,
        /// What was being attempted.
        action: &'static str,
        /// The operating system's complaint.
        #[source]
        source: io::Error,
    },
    /// The verified `.part` could not be moved onto the target.
    #[error(
        "could not move the verified file from {} to {}: {source}",
        from.display(),
        to.display()
    )]
    RenameFailed {
        /// The verified `.part` file.
        from: PathBuf,
        /// The path it was supposed to become.
        to: PathBuf,
        /// The operating system's complaint.
        #[source]
        source: io::Error,
    },
}

impl FetchError {
    /// The stable wire code for this failure.
    ///
    /// Part of this crate's contract and pinned by tests: `app-api` maps these
    /// onto diagnostic codes, so renaming one is a breaking change. The two
    /// wrapped cases delegate to the module that owns the vocabulary.
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::InvalidUrl { .. } => CODE_INVALID_URL,
            Self::UnsupportedScheme { .. } => CODE_UNSUPPORTED_SCHEME,
            Self::ExpectationIncomplete { .. } => CODE_EXPECTATION_INCOMPLETE,
            Self::ClientBuildFailed { .. } => CODE_CLIENT_BUILD_FAILED,
            Self::Integrity(error) => error.wire_code(),
            Self::InsufficientSpace(_) => integrity::CODE_INSUFFICIENT_SPACE,
            Self::TransportFailed { .. } => CODE_TRANSPORT_FAILED,
            Self::Timeout { .. } => CODE_TIMEOUT,
            Self::Cancelled { .. } => CODE_CANCELLED,
            Self::ByteCapExceeded { .. } => CODE_BYTE_CAP_EXCEEDED,
            Self::Truncated { .. } => CODE_TRUNCATED,
            Self::HttpStatus { .. } => CODE_HTTP_STATUS,
            Self::BadContentRange { .. } => CODE_BAD_CONTENT_RANGE,
            Self::VerificationFailed(report) => report.wire_code(),
            Self::IoFailed { .. } => CODE_IO_FAILED,
            Self::RenameFailed { .. } => CODE_RENAME_FAILED,
        }
    }

    /// Whether `<target>.part` is still on disk and still a valid prefix.
    ///
    /// False only where this failure discarded or invalidated the bytes: a
    /// failed verification deletes the `.part`, because a corrupt prefix would
    /// silently poison every later resume, and a `.part` longer than the
    /// expected file is deleted before the transfer starts. Nothing else deletes
    /// it, so a cancelled, stalled or truncated download can be retried cheaply
    /// and a rejected url leaves any earlier `.part` exactly as it was.
    pub fn keeps_partial_file(&self) -> bool {
        !matches!(self, Self::VerificationFailed(_))
    }
}

/// The `.part` path a transfer for `target` uses.
///
/// The suffix is appended to the whole file name (`model.gguf` →
/// `model.gguf.part`) rather than replacing the extension, so two models whose
/// names differ only in their extension cannot collide on one `.part` file.
pub fn part_path(target: &Path) -> PathBuf {
    let mut text = target.as_os_str().to_os_string();
    text.push(PART_SUFFIX);
    PathBuf::from(text)
}

/// Checks that `url` is an absolute `http://` or `https://` url with a host.
///
/// Exposed because the UI wants the same answer before it offers a download
/// button: a "download" that fails after ten seconds because the source was
/// `ftp://…` is a worse experience than a rejected field.
///
/// # Errors
///
/// [`FetchError::InvalidUrl`] when the url is empty, is not absolute, contains
/// whitespace, or has no host; [`FetchError::UnsupportedScheme`] for any scheme
/// other than `http`/`https`.
pub fn validate_source_url(url: &str) -> Result<(), FetchError> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(FetchError::InvalidUrl {
            url: url.to_string(),
            detail: String::from("the url is empty"),
        });
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(FetchError::InvalidUrl {
            url: url.to_string(),
            detail: String::from("a url cannot contain whitespace"),
        });
    }
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return Err(FetchError::InvalidUrl {
            url: url.to_string(),
            detail: String::from("a url must start with http:// or https://"),
        });
    };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(FetchError::UnsupportedScheme {
            url: url.to_string(),
            scheme,
        });
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() {
        return Err(FetchError::InvalidUrl {
            url: url.to_string(),
            detail: String::from("the url has no host"),
        });
    }
    // `host:port`, `[v6]`, or `host` — in all three the part before an optional
    // port must be non-empty. (Full parsing is `reqwest`'s job; this is the
    // check that lets a caller reject a field before the download starts.)
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') && !port.is_empty() => host,
        _ => authority,
    };
    if host.is_empty() || host == "[]" {
        return Err(FetchError::InvalidUrl {
            url: url.to_string(),
            detail: String::from("the url has no host"),
        });
    }
    Ok(())
}

/// Requires both halves of the expectation and returns them normalised.
fn complete_expectation(request: &FetchRequest) -> Result<(u64, String), FetchError> {
    let target = request.target_path.clone();
    let Some(size_bytes) = request.expected.size_bytes else {
        return Err(FetchError::ExpectationIncomplete {
            target,
            detail: "an expected size",
        });
    };
    let Some(sha256) = request.expected.sha256.as_deref() else {
        return Err(FetchError::ExpectationIncomplete {
            target,
            detail: "an expected sha256",
        });
    };
    let normalised = sha256.trim().to_ascii_lowercase();
    let hex_digits = normalised.chars().filter(char::is_ascii_hexdigit).count();
    if normalised.len() != 64 || hex_digits != 64 {
        return Err(FetchError::Integrity(IntegrityError::InvalidExpectation {
            path: target,
            detail: format!(
                "{:?} is {} characters and {hex_digits} hex digits, but a sha256 is 64 hex digits",
                sha256.trim(),
                normalised.chars().count()
            ),
        }));
    }
    Ok((size_bytes, normalised))
}

/// The directory a download into `target` writes into.
fn working_directory(target: &Path) -> PathBuf {
    match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// The verification report of an already installed file, or `None` when there
/// is nothing installed.
fn installed_report(
    target: &Path,
    expected: &ExpectedModelFile,
) -> Result<Option<ModelFileReport>, FetchError> {
    let report = verify_model_file(target, expected).map_err(|error| match error {
        // "No file there" is the normal state before an install; every other
        // integrity failure (a directory, an unreadable file) is real.
        IntegrityError::ReadFailed { .. } => FetchError::Integrity(error),
        other => FetchError::Integrity(other),
    })?;
    if report.is_ok() {
        return Ok(Some(report));
    }
    Ok(None)
}

/// Length of the `.part` file, or `0` when there is none.
fn part_length(part: &Path) -> u64 {
    match fs::metadata(part) {
        Ok(metadata) if metadata.is_file() => metadata.len(),
        _ => 0,
    }
}

/// Bytes in `<target>.part` a resume could keep.
fn partial_length(target: &Path, expected: &ExpectedModelFile) -> u64 {
    let length = part_length(&part_path(target));
    match expected.size_bytes {
        // A part longer than the target file cannot be a prefix of it.
        Some(size_bytes) if length > size_bytes => 0,
        _ => length,
    }
}

/// Deletes the `.part` file if it exists.
fn remove_part(part: &Path) -> Result<(), FetchError> {
    match fs::remove_file(part) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(FetchError::IoFailed {
            path: part.to_path_buf(),
            action: "delete the unusable .part file",
            source,
        }),
    }
}

/// Opens the `.part` file for writing, truncating when restarting from zero.
fn open_part(part: &Path, truncate: bool) -> Result<File, FetchError> {
    let mut options = OpenOptions::new();
    options.write(true).create(true);
    if truncate {
        options.truncate(true);
    } else {
        // Append, not seek: the file must be exactly the received bytes even if
        // something else appended to it in between.
        options.append(true);
    }
    options.open(part).map_err(|source| FetchError::IoFailed {
        path: part.to_path_buf(),
        action: "open the .part file for writing",
        source,
    })
}

/// Renames a verified `.part` onto the target.
///
/// On Windows `std::fs::rename` replaces an existing file (it is
/// `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)`), so the common case is one
/// call. When the replacement is refused — the old model is open, or read-only —
/// the fallback is remove-then-rename, which loses the old file if the second
/// step fails; that is why it is the fallback and not the default.
fn install(part: &Path, target: &Path) -> Result<(), FetchError> {
    if fs::rename(part, target).is_ok() {
        return Ok(());
    }
    let rename_error = |source: io::Error| FetchError::RenameFailed {
        from: part.to_path_buf(),
        to: target.to_path_buf(),
        source,
    };
    match fs::remove_file(target) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => return Err(rename_error(source)),
    }
    fs::rename(part, target).map_err(rename_error)
}

/// The `Content-Range` header as text, if it is there and readable.
fn content_range_header(response: &reqwest::blocking::Response) -> Option<String> {
    response
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

/// Whether the body is `multipart/byteranges`, which this client refuses.
///
/// Recognised from the media type alone. A multipart `206` carries one
/// `Content-Range` per part and no single file-level range, so treating it as a
/// continuation of the `.part` file would write a boundary line into the model.
/// The client never asks for several ranges, which makes a multipart answer a
/// reply to a request that was not sent.
fn is_multipart_byteranges(response: &reqwest::blocking::Response) -> bool {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("multipart/byteranges"))
        })
}

/// One parsed `Content-Range` header.
#[derive(Debug)]
struct ParsedContentRange {
    /// First byte of the body, as a file offset.
    start: u64,
    /// Last byte of the body, inclusive.
    end: u64,
    /// The complete file's size, or `None` when the header said `*`.
    total: Option<u64>,
}

/// Parses `bytes <start>-<end>/<total|*>`.
///
/// The range unit is matched case-insensitively because RFC 9110 makes range
/// units case-insensitive: a mirror that answers `Bytes 0-9/10` is not broken,
/// and refusing it would turn a legal source into a failed download.
fn parse_content_range(
    header: &str,
) -> Result<ParsedContentRange, (PartialContentProblem, String)> {
    let malformed = |detail: String| (PartialContentProblem::MalformedHeader, detail);
    let trimmed = header.trim();
    let Some((unit, rest)) = trimmed.split_once(' ') else {
        return Err(malformed(format!(
            "the header {trimmed:?} has no range unit"
        )));
    };
    if !unit.eq_ignore_ascii_case("bytes") {
        return Err(malformed(format!(
            "the range unit {unit:?} is not \"bytes\""
        )));
    }
    let Some((range, total)) = rest.trim().split_once('/') else {
        return Err(malformed(format!(
            "the header {trimmed:?} has no \"/total\""
        )));
    };
    let total = match total.trim() {
        "*" => None,
        digits => Some(digits.parse::<u64>().map_err(|_| {
            malformed(format!(
                "the total {digits:?} is neither a byte count nor \"*\""
            ))
        })?),
    };
    // `bytes */total` is how a source says it has no such range: there is no
    // `start-end` to read, and whatever body follows is not the file.
    if range.trim() == "*" {
        return Err((
            PartialContentProblem::UnsatisfiedRange,
            format!("the source has no such range to give ({trimmed:?})"),
        ));
    }
    let Some((start, end)) = range.trim().split_once('-') else {
        return Err(malformed(format!(
            "the range {:?} has no \"start-end\"",
            range.trim()
        )));
    };
    let start = start.trim().parse::<u64>().map_err(|_| {
        malformed(format!(
            "the range start {:?} is not a byte offset",
            start.trim()
        ))
    })?;
    let end = end.trim().parse::<u64>().map_err(|_| {
        malformed(format!(
            "the range end {:?} is not a byte offset",
            end.trim()
        ))
    })?;
    if end < start {
        return Err(malformed(format!(
            "the range {start}-{end} ends before it starts"
        )));
    }
    if let Some(total) = total
        && end >= total
    {
        return Err(malformed(format!(
            "the range {start}-{end} ends past the declared total of {total} bytes"
        )));
    }
    Ok(ParsedContentRange { start, end, total })
}

/// Validates that a `206` continues exactly where the `.part` ends.
///
/// Every branch refuses; nothing is repaired. A body appended at the wrong
/// offset, or taken from a file of another size, yields a file that passes a
/// length check and fails its digest — after writing gigabytes twice. The checks
/// run from "there is nothing to read the body against" to "the numbers
/// disagree":
///
/// 1. a multipart body is refused before the header is looked at;
/// 2. a missing header is refused (a `206` without one has no anchor);
/// 3. `bytes */total` is refused as an unsatisfied range;
/// 4. a malformed header is refused rather than half-read;
/// 5. a start that is not the end of the `.part` is refused;
/// 6. a total that is not the expected size is refused, and so is a `*` total
///    whose end offset already proves the source file is longer.
fn check_content_range(
    response: &reqwest::blocking::Response,
    url: &str,
    resumed_from: u64,
    expected_bytes: u64,
) -> Result<(), FetchError> {
    let header = content_range_header(response).unwrap_or_default();
    let refuse = |problem: PartialContentProblem, detail: String| FetchError::BadContentRange {
        url: url.to_string(),
        header: header.clone(),
        problem,
        detail,
    };
    if is_multipart_byteranges(response) {
        return Err(refuse(
            PartialContentProblem::MultipartBody,
            String::from(
                "the answer is multipart/byteranges, which carries several ranges in one body; \
                 this client asks for a single range and refuses to assemble parts into a model",
            ),
        ));
    }
    if header.trim().is_empty() {
        return Err(refuse(
            PartialContentProblem::MissingHeader,
            String::from("the 206 carried no Content-Range header to check the body against"),
        ));
    }
    let parsed = match parse_content_range(&header) {
        Ok(parsed) => parsed,
        Err((problem, detail)) => return Err(refuse(problem, detail)),
    };
    if parsed.start != resumed_from {
        return Err(refuse(
            PartialContentProblem::WrongStart,
            format!(
                "the body starts at byte {} but the .part file ends at byte {resumed_from}, so \
                 appending it would corrupt the file",
                parsed.start
            ),
        ));
    }
    if let Some(total) = parsed.total
        && total != expected_bytes
    {
        return Err(refuse(
            PartialContentProblem::TotalDisagrees,
            format!(
                "the source says the file is {total} bytes but the expectation says \
                 {expected_bytes}, so this range belongs to a different file"
            ),
        ));
    }
    // With a `*` total the header names no size, so the end offset is the only
    // evidence of how large the source thinks the file is.
    if parsed.total.is_none() && parsed.end >= expected_bytes {
        return Err(refuse(
            PartialContentProblem::TotalDisagrees,
            format!(
                "the range ends at byte {} but the expectation says the file is {expected_bytes} \
                 bytes",
                parsed.end
            ),
        ));
    }
    Ok(())
}

/// Classifies a request-level `reqwest` error.
fn transport_error(
    url: &str,
    error: reqwest::Error,
    received_bytes: u64,
    stall_timeout: Option<Duration>,
) -> FetchError {
    if error.is_timeout() {
        return FetchError::Timeout {
            url: url.to_string(),
            waited_ms: stall_timeout
                .map(|stall| stall.as_millis() as u64)
                .unwrap_or_default(),
            received_bytes,
        };
    }
    FetchError::TransportFailed {
        url: url.to_string(),
        received_bytes,
        detail: error.to_string(),
    }
}

/// Whether an `io::Error` from a body read is `reqwest`'s stall deadline.
///
/// The blocking client parks the calling thread and reports the expiry as an
/// `io::Error` wrapping a `reqwest::Error`, whose `is_timeout` walks the source
/// chain for the internal marker. Checking the kind too covers a socket-level
/// deadline should one ever surface instead.
fn is_timeout(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::TimedOut {
        return true;
    }
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<reqwest::Error>())
        .is_some_and(reqwest::Error::is_timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(status: ModelFileStatus) -> ModelFileReport {
        ModelFileReport {
            path: PathBuf::from("model.gguf"),
            status,
            measured_size_bytes: None,
            measured_sha256: None,
            hash_elapsed: None,
        }
    }

    #[test]
    fn a_part_file_keeps_the_whole_name() {
        assert_eq!(
            part_path(Path::new("model.gguf")),
            PathBuf::from("model.gguf.part")
        );
        assert_eq!(
            part_path(Path::new("models/qwen.gguf")),
            PathBuf::from("models/qwen.gguf.part")
        );
        assert_eq!(part_path(Path::new("model")), PathBuf::from("model.part"));
    }

    #[test]
    fn the_four_update_verdicts_are_a_table() {
        let table = [
            (ModelFileStatus::Ok, CODE_UP_TO_DATE),
            (ModelFileStatus::Missing, CODE_NEEDS_DOWNLOAD),
            (
                ModelFileStatus::SizeMismatch {
                    expected_bytes: 11,
                    actual_bytes: 5,
                },
                CODE_SIZE_MISMATCH_REDOWNLOAD,
            ),
            (
                ModelFileStatus::HashMismatch {
                    expected_sha256: String::from("aa"),
                    actual_sha256: String::from("bb"),
                },
                CODE_HASH_MISMATCH_REDOWNLOAD,
            ),
        ];
        for (status, code) in table {
            let verdict = classify_report(&report(status));
            assert_eq!(verdict.wire_code(), code);
            assert_eq!(verdict.needs_download(), code != CODE_UP_TO_DATE);
        }
    }

    #[test]
    fn a_progress_fraction_is_clamped_and_handles_an_empty_file() {
        let sample = |downloaded, total: Option<u64>| FetchProgress {
            downloaded_bytes: downloaded,
            total_bytes: total,
            resumed_from_bytes: 0,
        };
        assert_eq!(sample(0, Some(0)).fraction_milli(), Some(1_000));
        assert_eq!(sample(0, Some(200)).fraction_milli(), Some(0));
        assert_eq!(sample(50, Some(200)).fraction_milli(), Some(250));
        assert_eq!(sample(200, Some(200)).fraction_milli(), Some(1_000));
        // A server that sends more than the total must not report 300 %.
        assert_eq!(sample(600, Some(200)).fraction_milli(), Some(1_000));
        assert_eq!(sample(50, None).fraction_milli(), None);
        assert!(sample(200, Some(200)).is_complete());
        assert!(!sample(199, Some(200)).is_complete());
    }

    #[test]
    fn the_default_limits_stop_at_the_declared_size_and_do_not_stall_forever() {
        let limits = FetchLimits::default();
        assert_eq!(limits.max_bytes, None);
        assert_eq!(
            limits.stall_timeout,
            Some(Duration::from_millis(DEFAULT_STALL_TIMEOUT_MS))
        );
        assert_eq!(limits.reserve_bytes, DEFAULT_RESERVE_BYTES);
        const { assert!(DEFAULT_RESERVE_BYTES >= 16 * 1024 * 1024) };
    }

    #[test]
    fn a_url_must_be_absolute_http_or_https() {
        assert!(validate_source_url("http://127.0.0.1:8080/model.gguf").is_ok());
        assert!(validate_source_url("  https://example.com/a/b.gguf  ").is_ok());
        assert_eq!(
            validate_source_url("")
                .expect_err("an empty url is not a url")
                .wire_code(),
            CODE_INVALID_URL
        );
        assert_eq!(
            validate_source_url("model.gguf")
                .expect_err("a relative path is not a url")
                .wire_code(),
            CODE_INVALID_URL
        );
        assert_eq!(
            validate_source_url("http://")
                .expect_err("a url needs a host")
                .wire_code(),
            CODE_INVALID_URL
        );
        assert_eq!(
            validate_source_url("http://127.0.0.1:8080/a b.gguf")
                .expect_err("a url cannot contain whitespace")
                .wire_code(),
            CODE_INVALID_URL
        );
        let scheme = validate_source_url("ftp://example.com/model.gguf")
            .expect_err("only http and https are fetched");
        assert_eq!(scheme.wire_code(), CODE_UNSUPPORTED_SCHEME);
        assert!(scheme.to_string().contains("ftp"));
        let file = validate_source_url("file:///C:/models/model.gguf")
            .expect_err("a local file is not fetched over the network");
        assert_eq!(file.wire_code(), CODE_UNSUPPORTED_SCHEME);
    }

    #[test]
    fn an_incomplete_expectation_names_the_missing_half() {
        let no_size = FetchRequest {
            url: String::from("http://127.0.0.1/model.gguf"),
            target_path: PathBuf::from("model.gguf"),
            expected: ExpectedModelFile::of_sha256("00".repeat(32)),
            limits: FetchLimits::default(),
        };
        let error = complete_expectation(&no_size).expect_err("a size is required");
        assert_eq!(error.wire_code(), CODE_EXPECTATION_INCOMPLETE);
        assert!(error.to_string().contains("size"), "{error}");

        let no_digest = FetchRequest {
            expected: ExpectedModelFile::of_size(11),
            ..no_size
        };
        let error = complete_expectation(&no_digest).expect_err("a digest is required");
        assert_eq!(error.wire_code(), CODE_EXPECTATION_INCOMPLETE);
        assert!(error.to_string().contains("sha256"), "{error}");

        let malformed = FetchRequest {
            expected: ExpectedModelFile::of_size_and_sha256(11, "not-a-digest"),
            ..no_digest
        };
        let error = complete_expectation(&malformed).expect_err("a digest is 64 hex digits");
        assert_eq!(error.wire_code(), integrity::CODE_INVALID_EXPECTATION);
    }

    #[test]
    fn every_fetch_wire_code_is_distinct_and_stable() {
        // The values are the contract: `app-api` maps these strings onto
        // diagnostics, so a rename is a breaking change, not a refactor.
        let codes = [
            (CODE_INVALID_URL, "invalid_url"),
            (CODE_UNSUPPORTED_SCHEME, "unsupported_scheme"),
            (CODE_EXPECTATION_INCOMPLETE, "expectation_incomplete"),
            (CODE_CLIENT_BUILD_FAILED, "client_build_failed"),
            (CODE_TRANSPORT_FAILED, "transport_failed"),
            (CODE_TIMEOUT, "timeout"),
            (CODE_CANCELLED, "cancelled"),
            (CODE_BYTE_CAP_EXCEEDED, "byte_cap_exceeded"),
            (CODE_TRUNCATED, "truncated"),
            (CODE_HTTP_STATUS, "http_status"),
            (CODE_BAD_CONTENT_RANGE, "bad_content_range"),
            (CODE_IO_FAILED, "io_failed"),
            (CODE_RENAME_FAILED, "rename_failed"),
            (CODE_UP_TO_DATE, "up_to_date"),
            (CODE_NEEDS_DOWNLOAD, "needs_download"),
            (CODE_SIZE_MISMATCH_REDOWNLOAD, "size_mismatch_redownload"),
            (CODE_HASH_MISMATCH_REDOWNLOAD, "hash_mismatch_redownload"),
        ];
        for (constant, expected) in codes {
            assert_eq!(constant, expected);
        }
        for (index, (code, _)) in codes.iter().enumerate() {
            for (other, _) in codes.iter().skip(index + 1) {
                assert_ne!(code, other, "two fetch codes must not share a string");
            }
        }
    }

    #[test]
    fn only_a_failed_verification_gives_up_the_partial_file() {
        let cancelled = FetchError::Cancelled {
            downloaded_bytes: 7,
        };
        assert!(cancelled.keeps_partial_file());
        let truncated = FetchError::Truncated {
            expected_bytes: 11,
            received_bytes: 5,
            detail: String::from("closed"),
        };
        assert!(truncated.keeps_partial_file());
        let timeout = FetchError::Timeout {
            url: String::from("http://127.0.0.1/model.gguf"),
            waited_ms: 60_000,
            received_bytes: 9,
        };
        assert!(timeout.keeps_partial_file());
        // A rejected request or a bad status does not delete what an earlier
        // attempt left behind: the prefix is still a valid resume point.
        let status = FetchError::HttpStatus {
            status: 404,
            url: String::from("http://127.0.0.1/model.gguf"),
        };
        assert!(status.keeps_partial_file());
        let verification =
            FetchError::VerificationFailed(Box::new(report(ModelFileStatus::HashMismatch {
                expected_sha256: String::from("aa"),
                actual_sha256: String::from("bb"),
            })));
        assert!(!verification.keeps_partial_file());
        assert_eq!(verification.wire_code(), integrity::CODE_HASH_MISMATCH);
    }

    #[test]
    fn the_working_directory_of_a_bare_file_name_is_the_current_one() {
        assert_eq!(
            working_directory(Path::new("model.gguf")),
            PathBuf::from(".")
        );
        assert_eq!(
            working_directory(Path::new("models/model.gguf")),
            PathBuf::from("models")
        );
        assert_eq!(
            working_directory(Path::new("C:/models/model.gguf")),
            PathBuf::from("C:/models")
        );
    }

    #[test]
    fn the_content_range_parser_accepts_every_legal_shape() {
        // (header, start, end, total)
        let table = [
            ("bytes 0-0/1", 0, 0, Some(1)),
            // RFC 9110 makes the range unit case-insensitive, so this is a
            // legal answer from a mirror that spells it "Bytes".
            ("Bytes 5000-9999/10000", 5_000, 9_999, Some(10_000)),
            // `*` means the source will not say how big the file is.
            ("bytes 5-9/*", 5, 9, None),
            // Extra whitespace between the unit and the range is tolerated.
            ("  bytes   5000-9999/10000  ", 5_000, 9_999, Some(10_000)),
        ];
        for (header, start, end, total) in table {
            let parsed = parse_content_range(header).unwrap_or_else(|(problem, detail)| {
                panic!("{header:?} refused: {problem:?}: {detail}")
            });
            assert_eq!(parsed.start, start, "{header}");
            assert_eq!(parsed.end, end, "{header}");
            assert_eq!(parsed.total, total, "{header}");
        }
    }

    #[test]
    fn the_content_range_parser_names_each_way_a_header_can_be_unusable() {
        use PartialContentProblem::{MalformedHeader, UnsatisfiedRange};
        let table = [
            ("", MalformedHeader),
            ("bytes", MalformedHeader),
            ("bytes 0-1", MalformedHeader),
            ("items 0-1/2", MalformedHeader),
            ("bytes 0-1/x", MalformedHeader),
            ("bytes a-1/2", MalformedHeader),
            ("bytes 0-b/2", MalformedHeader),
            // Ends before it starts: two offsets, no bytes.
            ("bytes 5-4/10", MalformedHeader),
            // The end is past the size the same header declares.
            ("bytes 0-9/5", MalformedHeader),
            // The assigned shape: a source with no such range to give is not a
            // source with a range starting at byte zero.
            ("bytes */6000", UnsatisfiedRange),
            ("bytes */*", UnsatisfiedRange),
        ];
        for (header, expected) in table {
            let (problem, detail) = parse_content_range(header)
                .expect_err(&format!("{header:?} should not parse as a range"));
            assert_eq!(problem, expected, "{header:?} said: {detail}");
            assert!(!detail.is_empty(), "{header:?} must say why");
        }
    }
}
