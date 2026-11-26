//! Proving that a model file on disk is the file it claims to be.
//!
//! The sidecar gives `llama-server` a path and trusts whatever is at it: a
//! truncated download, a half-written file from a killed copy, or a `.gguf` that
//! is really an HTML error page from a proxy all start the server the same way
//! and fail minutes later with a parse error that names none of them. This
//! module is the cheap check that turns "the server fell over" into "the file
//! that was supposed to be Qwen is 3 847 bytes of HTML".
//!
//! Three things live here, and only three:
//!
//! * [`verify_model_file`] — compare a file against an expected size and/or
//!   SHA-256 digest and report the answer as a [`ModelFileStatus`].
//! * [`hash_file_sha256`] — the streaming digest itself, for callers that want
//!   to compute one (a manifest writer, a cache key) without comparing.
//! * [`check_disk_space`] — "is there room for `n` more bytes under this
//!   directory", the precheck a download needs *before* it writes anything.
//!
//! # What this module deliberately does not do
//!
//! There is no download, no resume, no update check and no progress callback
//! *in this module*. Those live in [`crate::fetch`], which is built on the three
//! functions above: it writes bytes to a `.part` file, then calls
//! [`verify_model_file`] before letting anything take the model's real name, and
//! it asks [`check_disk_space`] before it opens a socket. Keeping the fetching
//! out of here is why this module stays testable without a network.
//!
//! # Large files are streamed, never slurped
//!
//! A 7B model at `Q4_K_M` is about 4.4 GB. Nothing in this module ever holds
//! more than [`HASH_BUFFER_BYTES`] of a file in memory, and hashing borrows one
//! reused buffer for the whole file, so the peak cost of verifying a 40 GB file
//! is the same as verifying a 40 byte one. The digest is computed in one pass
//! from the bytes the kernel actually returns, so a file that grows or shrinks
//! while it is being read produces a digest of *what was read*, and the size in
//! [`ModelFileReport::measured_size_bytes`] is the size at open time.
//!
//! # Failures the caller can tell apart
//!
//! Every verdict and every error carries a wire code — a `&'static str` that is
//! part of this crate's contract and is pinned by tests, so `app-api` can map it
//! onto a diagnostic code without matching on Rust enum variants:
//!
//! | code | meaning |
//! |---|---|
//! | [`CODE_OK`] | the file matched everything that was asked for |
//! | [`CODE_MISSING`] | there is no file at the path |
//! | [`CODE_SIZE_MISMATCH`] | the file is the wrong length (no hash was computed) |
//! | [`CODE_HASH_MISMATCH`] | the length is right, the contents are not |
//! | [`CODE_NO_EXPECTATION`] | the caller asked for nothing to be checked |
//! | [`CODE_INVALID_EXPECTATION`] | the expected digest was not 64 hex digits |
//! | [`CODE_NOT_A_FILE`] | the path exists but is a directory or similar |
//! | [`CODE_READ_FAILED`] | the file exists but could not be read |
//! | [`CODE_TARGET_MISSING`] | the directory for a space check does not exist |
//! | [`CODE_SPACE_QUERY_FAILED`] | the volume refused to report its free space |
//! | [`CODE_INSUFFICIENT_SPACE`] | the volume has less than the caller needs |
//!
//! A size mismatch short-circuits: there is no point spending twenty seconds
//! hashing 4 GB that are already known to be the wrong 4 GB.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

/// How many bytes are read per `read` call while hashing.
///
/// One mebibyte is large enough that the syscall cost disappears against the
/// hash cost (SHA-256 runs at hundreds of megabytes a second; a 4 KiB buffer
/// would spend more time in the kernel than in the hash) and small enough that a
/// dozen concurrent verifications cost a dozen megabytes of resident memory
/// rather than a dozen gigabytes.
pub const HASH_BUFFER_BYTES: usize = 1024 * 1024;

/// Wire code: the file matched every expectation.
pub const CODE_OK: &str = "ok";
/// Wire code: nothing exists at the path.
pub const CODE_MISSING: &str = "missing";
/// Wire code: the file's length is not the expected one.
pub const CODE_SIZE_MISMATCH: &str = "size_mismatch";
/// Wire code: the file's digest is not the expected one.
pub const CODE_HASH_MISMATCH: &str = "hash_mismatch";
/// Wire code: the caller supplied no expectation at all.
pub const CODE_NO_EXPECTATION: &str = "no_expectation";
/// Wire code: the expected digest is not a SHA-256 digest.
pub const CODE_INVALID_EXPECTATION: &str = "invalid_expectation";
/// Wire code: the path exists but is not a regular file.
pub const CODE_NOT_A_FILE: &str = "not_a_file";
/// Wire code: the file exists but could not be read.
pub const CODE_READ_FAILED: &str = "read_failed";
/// Wire code: the directory to check for free space does not exist.
pub const CODE_TARGET_MISSING: &str = "target_missing";
/// Wire code: the volume would not report its free space.
pub const CODE_SPACE_QUERY_FAILED: &str = "space_query_failed";
/// Wire code: the volume has less free space than the caller needs.
pub const CODE_INSUFFICIENT_SPACE: &str = "insufficient_space";

/// What a model file is supposed to look like.
///
/// Both expectations are optional, but [`verify_model_file`] refuses an empty
/// one: "verify nothing" is always true, and a check that always passes is worse
/// than no check because it is mistaken for evidence. Construct with
/// [`ExpectedModelFile::of_size`], [`ExpectedModelFile::of_sha256`] or
/// [`ExpectedModelFile::of_size_and_sha256`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExpectedModelFile {
    /// Exact length the file must have, if the length is known.
    pub size_bytes: Option<u64>,
    /// Lowercase hex SHA-256 the file must have, if the digest is known.
    ///
    /// Uppercase and surrounding whitespace are accepted and normalised at
    /// verification time; anything that is not 64 hex digits is refused with
    /// [`CODE_INVALID_EXPECTATION`] rather than silently compared as a string.
    pub sha256: Option<String>,
}

impl ExpectedModelFile {
    /// Expects nothing: kept so a builder can start empty, refused by
    /// [`verify_model_file`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Expects an exact length and nothing about the contents.
    pub fn of_size(size_bytes: u64) -> Self {
        Self {
            size_bytes: Some(size_bytes),
            sha256: None,
        }
    }

    /// Expects an exact digest and nothing about the length.
    pub fn of_sha256(sha256: impl Into<String>) -> Self {
        Self {
            size_bytes: None,
            sha256: Some(sha256.into()),
        }
    }

    /// Expects both an exact length and an exact digest.
    pub fn of_size_and_sha256(size_bytes: u64, sha256: impl Into<String>) -> Self {
        Self {
            size_bytes: Some(size_bytes),
            sha256: Some(sha256.into()),
        }
    }

    /// Whether this expectation asks for anything at all.
    pub fn is_empty(&self) -> bool {
        self.size_bytes.is_none() && self.sha256.is_none()
    }
}

/// The answer [`verify_model_file`] gives when it could compare the file.
///
/// A wrong file is a *result*, not an error: the caller asked "is this the right
/// model" and "no" is an answer. [`IntegrityError`] is reserved for "I could not
/// find out", which is a different thing for a caller to handle.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModelFileStatus {
    /// The file matched every expectation that was supplied.
    Ok,
    /// Nothing exists at the path.
    Missing,
    /// The file's length is not the expected length.
    SizeMismatch {
        /// Length the caller expected.
        expected_bytes: u64,
        /// Length the file actually has.
        actual_bytes: u64,
    },
    /// The file's length matched but its contents did not.
    HashMismatch {
        /// Digest the caller expected, lowercase hex.
        expected_sha256: String,
        /// Digest the file actually has, lowercase hex.
        actual_sha256: String,
    },
}

impl ModelFileStatus {
    /// The stable wire code for this verdict.
    ///
    /// Part of the crate's contract: tests pin every string, so renaming one is
    /// a breaking change rather than an accident.
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::Ok => CODE_OK,
            Self::Missing => CODE_MISSING,
            Self::SizeMismatch { .. } => CODE_SIZE_MISMATCH,
            Self::HashMismatch { .. } => CODE_HASH_MISMATCH,
        }
    }

    /// Whether the file was accepted.
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok)
    }
}

/// Everything [`verify_model_file`] learned about one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFileReport {
    /// The path that was checked, so a caller can log it without keeping it.
    pub path: PathBuf,
    /// The verdict.
    pub status: ModelFileStatus,
    /// Length at open time, or `None` when the file was missing.
    pub measured_size_bytes: Option<u64>,
    /// Digest of the bytes actually read, or `None` when no digest was asked for
    /// (a size-only check, or a size mismatch that short-circuited the hash).
    pub measured_sha256: Option<String>,
    /// How long hashing took, or `None` when no hash was computed.
    ///
    /// Carried because "verify before starting the server" has to be cheap
    /// enough to be unconditional, and the only way to keep a claim like that
    /// honest is to measure it on real model files.
    pub hash_elapsed: Option<Duration>,
}

impl ModelFileReport {
    /// The stable wire code for this report's verdict.
    pub fn wire_code(&self) -> &'static str {
        self.status.wire_code()
    }

    /// Whether the file was accepted.
    pub fn is_ok(&self) -> bool {
        self.status.is_ok()
    }
}

/// A digest computed from a file, with the size and time it took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDigest {
    /// Lowercase hex SHA-256 of the bytes that were read.
    pub sha256: String,
    /// Bytes hashed.
    pub size_bytes: u64,
    /// Wall-clock time the pass took.
    pub elapsed: Duration,
}

/// Whether a directory has room for something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskSpaceReport {
    /// The directory that was asked about.
    pub target_dir: PathBuf,
    /// Bytes the caller says it needs.
    pub required_bytes: u64,
    /// Bytes available to this user on that volume, as the operating system
    /// reports them (not the volume's raw free size: quotas count).
    pub available_bytes: u64,
    /// Total size of the volume, for the "you asked for 8 GB of a 6 GB disk"
    /// diagnostic.
    pub total_bytes: u64,
}

impl DiskSpaceReport {
    /// Whether `required_bytes` fit in `available_bytes`.
    pub fn enough(&self) -> bool {
        self.available_bytes >= self.required_bytes
    }

    /// How many bytes are missing, or `0` when there is room.
    pub fn shortfall_bytes(&self) -> u64 {
        self.required_bytes.saturating_sub(self.available_bytes)
    }

    /// The stable wire code for this answer.
    pub fn wire_code(&self) -> &'static str {
        if self.enough() {
            CODE_OK
        } else {
            CODE_INSUFFICIENT_SPACE
        }
    }
}

/// Why an integrity question could not be answered.
///
/// Distinct from [`ModelFileStatus`]: that says "the file is wrong", this says
/// "the check itself did not happen".
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IntegrityError {
    /// The caller supplied no expectation, so nothing could be verified.
    #[error(
        "no expectation was given for {path}: a size or a sha256 is required, because a check that \
         cannot fail is not a check"
    )]
    NoExpectation {
        /// The path the caller wanted checked.
        path: PathBuf,
    },
    /// The expected digest was not a SHA-256 digest.
    #[error("the expected sha256 for {path} is not 64 hex digits: {detail}")]
    InvalidExpectation {
        /// The path the caller wanted checked.
        path: PathBuf,
        /// What was wrong with the expected value.
        detail: String,
    },
    /// The path exists but is not a regular file (a directory, a device).
    #[error("{path} is not a regular file, so it cannot be a model")]
    NotAFile {
        /// The offending path.
        path: PathBuf,
    },
    /// The file exists but could not be opened or read.
    #[error("could not read {path}: {source}")]
    ReadFailed {
        /// The file that could not be read.
        path: PathBuf,
        /// The operating system's complaint.
        #[source]
        source: io::Error,
    },
    /// The directory for a space check does not exist.
    #[error("cannot check free space for {path}: the directory does not exist")]
    TargetMissing {
        /// The directory the caller asked about.
        path: PathBuf,
    },
    /// The volume refused to report its free space.
    #[error("could not ask the volume behind {path} for its free space: {source}")]
    SpaceQueryFailed {
        /// The directory the caller asked about.
        path: PathBuf,
        /// The operating system's complaint.
        #[source]
        source: io::Error,
    },
}

impl IntegrityError {
    /// The stable wire code for this failure.
    ///
    /// Part of the crate's contract, pinned by tests: `app-api` maps these onto
    /// diagnostic codes, so a new variant must get a new code rather than
    /// reusing an old one.
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::NoExpectation { .. } => CODE_NO_EXPECTATION,
            Self::InvalidExpectation { .. } => CODE_INVALID_EXPECTATION,
            Self::NotAFile { .. } => CODE_NOT_A_FILE,
            Self::ReadFailed { .. } => CODE_READ_FAILED,
            Self::TargetMissing { .. } => CODE_TARGET_MISSING,
            Self::SpaceQueryFailed { .. } => CODE_SPACE_QUERY_FAILED,
        }
    }
}

/// Checks a model file against an expected size and/or SHA-256.
///
/// The size is compared first, using the path's metadata, so a truncated
/// download is rejected in microseconds without reading 4 GB; only if the size
/// matches (or was not given) is the file opened and its digest computed,
/// streamed through [`HASH_BUFFER_BYTES`] at a time.
///
/// Returns [`ModelFileStatus::Missing`] — not an error — when there is no file
/// at `path`: "the model is not installed yet" is the normal state before a
/// download, not a fault.
///
/// # Errors
///
/// [`IntegrityError::NoExpectation`] when `expected` asks for nothing,
/// [`IntegrityError::InvalidExpectation`] when the expected digest is malformed,
/// [`IntegrityError::NotAFile`] when the path is a directory, and
/// [`IntegrityError::ReadFailed`] when the file cannot be opened or read.
pub fn verify_model_file(
    path: &Path,
    expected: &ExpectedModelFile,
) -> Result<ModelFileReport, IntegrityError> {
    if expected.is_empty() {
        return Err(IntegrityError::NoExpectation {
            path: path.to_path_buf(),
        });
    }
    let wanted_sha256 = match expected.sha256.as_deref() {
        Some(text) => Some(normalise_sha256(path, text)?),
        None => None,
    };

    // Classify the path before opening it: on Windows `File::open` on a
    // directory fails with "access denied" rather than handing back a handle, so
    // a directory would otherwise be reported as *unreadable* instead of as *not
    // a file* — two verdicts a caller acts on differently.
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        // A missing model is the state before an install, not a failure of the
        // check: report it so a caller can say "not installed" instead of
        // "broken".
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Ok(ModelFileReport {
                path: path.to_path_buf(),
                status: ModelFileStatus::Missing,
                measured_size_bytes: None,
                measured_sha256: None,
                hash_elapsed: None,
            });
        }
        Err(source) => {
            return Err(IntegrityError::ReadFailed {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    if !metadata.is_file() {
        return Err(IntegrityError::NotAFile {
            path: path.to_path_buf(),
        });
    }
    let measured_size_bytes = metadata.len();

    // The size check is a let-chain rather than a nested `if` because the
    // comparison only has meaning when an expected size was supplied at all.
    if let Some(expected_bytes) = expected.size_bytes
        && expected_bytes != measured_size_bytes
    {
        return Ok(ModelFileReport {
            path: path.to_path_buf(),
            status: ModelFileStatus::SizeMismatch {
                expected_bytes,
                actual_bytes: measured_size_bytes,
            },
            measured_size_bytes: Some(measured_size_bytes),
            // Deliberately not hashed: the file is already known to be the
            // wrong file, and hashing it would only make the failure slower.
            measured_sha256: None,
            hash_elapsed: None,
        });
    }

    let Some(expected_sha256) = wanted_sha256 else {
        return Ok(ModelFileReport {
            path: path.to_path_buf(),
            status: ModelFileStatus::Ok,
            measured_size_bytes: Some(measured_size_bytes),
            measured_sha256: None,
            hash_elapsed: None,
        });
    };

    // Opened only now, after the cheap checks: a size mismatch never touches the
    // file's contents.
    let file = File::open(path).map_err(|source| IntegrityError::ReadFailed {
        path: path.to_path_buf(),
        source,
    })?;
    let digest = hash_open_file(path, file)?;
    let status = if digest.sha256 == expected_sha256 {
        ModelFileStatus::Ok
    } else {
        ModelFileStatus::HashMismatch {
            expected_sha256,
            actual_sha256: digest.sha256.clone(),
        }
    };
    Ok(ModelFileReport {
        path: path.to_path_buf(),
        status,
        measured_size_bytes: Some(digest.size_bytes),
        measured_sha256: Some(digest.sha256),
        hash_elapsed: Some(digest.elapsed),
    })
}

/// Computes the SHA-256 of a file without loading it into memory.
///
/// # Errors
///
/// [`IntegrityError::ReadFailed`] if the file cannot be opened or read, or
/// [`IntegrityError::NotAFile`] if the path is not a regular file.
pub fn hash_file_sha256(path: &Path) -> Result<FileDigest, IntegrityError> {
    // Same ordering as `verify_model_file`: classify with metadata so a
    // directory is "not a file" rather than "unreadable" on Windows.
    let metadata = std::fs::metadata(path).map_err(|source| IntegrityError::ReadFailed {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_file() {
        return Err(IntegrityError::NotAFile {
            path: path.to_path_buf(),
        });
    }
    let file = File::open(path).map_err(|source| IntegrityError::ReadFailed {
        path: path.to_path_buf(),
        source,
    })?;
    hash_open_file(path, file)
}

/// Streams an already-open file through SHA-256.
fn hash_open_file(path: &Path, mut file: File) -> Result<FileDigest, IntegrityError> {
    let started = Instant::now();
    let mut hasher = Sha256::new();
    // One buffer, reused for every read: peak memory is one mebibyte regardless
    // of how large the model is.
    let mut buffer = vec![0_u8; HASH_BUFFER_BYTES];
    let mut size_bytes = 0_u64;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|source| IntegrityError::ReadFailed {
                path: path.to_path_buf(),
                source,
            })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size_bytes += read as u64;
    }
    Ok(FileDigest {
        sha256: hex(&hasher.finalize()),
        size_bytes,
        elapsed: started.elapsed(),
    })
}

/// Checks that `required_bytes` more bytes fit on the volume behind
/// `target_dir`.
///
/// This is the precheck a downloader runs before it opens its first file: an
/// 8 GB download onto a disk with 3 GB free should fail with "not enough space
/// (short 5 GB)" *before* it spends ten minutes filling the disk and truncates
/// the model, not after.
///
/// # Errors
///
/// [`IntegrityError::TargetMissing`] when the directory does not exist (a
/// download to a directory that is not there is a bug in the caller, not a
/// space problem) and [`IntegrityError::SpaceQueryFailed`] when the volume
/// refuses to answer.
pub fn check_disk_space(
    target_dir: &Path,
    required_bytes: u64,
) -> Result<DiskSpaceReport, IntegrityError> {
    if !target_dir.is_dir() {
        return Err(IntegrityError::TargetMissing {
            path: target_dir.to_path_buf(),
        });
    }
    let query_error = |source: io::Error| IntegrityError::SpaceQueryFailed {
        path: target_dir.to_path_buf(),
        source,
    };
    // `available_space` is the free space this *user* can still write, which is
    // what a download actually needs; `total_space` is carried for the
    // diagnostic ("8 GB will not fit on a 6 GB volume").
    let available_bytes = fs4::available_space(target_dir).map_err(query_error)?;
    let total_bytes = fs4::total_space(target_dir).map_err(query_error)?;
    Ok(DiskSpaceReport {
        target_dir: target_dir.to_path_buf(),
        required_bytes,
        available_bytes,
        total_bytes,
    })
}

/// Lowercase-hex form of a digest.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing into a String cannot fail, so the error branch is unreachable.
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Validates and normalises an expected digest.
fn normalise_sha256(path: &Path, text: &str) -> Result<String, IntegrityError> {
    let trimmed = text.trim();
    let normalised = trimmed.to_ascii_lowercase();
    let valid_length = normalised.len() == 64;
    let all_hex = normalised
        .chars()
        .all(|character| character.is_ascii_hexdigit());
    if !valid_length || !all_hex {
        return Err(IntegrityError::InvalidExpectation {
            path: path.to_path_buf(),
            detail: format!(
                "{trimmed:?} is {} characters and {} hex digits, but a sha256 is 64 hex digits",
                trimmed.chars().count(),
                normalised.chars().filter(char::is_ascii_hexdigit).count()
            ),
        });
    }
    Ok(normalised)
}

#[cfg(test)]
mod tests {
    use super::{hex, normalise_sha256};
    use std::path::Path;

    #[test]
    fn a_digest_is_rendered_as_lowercase_hex() {
        assert_eq!(hex(&[]), "");
        assert_eq!(hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
    }

    #[test]
    fn an_expected_digest_is_trimmed_and_lowercased() {
        let path = Path::new("model.gguf");
        let digest = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";
        assert_eq!(
            normalise_sha256(path, &format!("  {digest}\n")).expect("a 64 digit digest is valid"),
            digest.to_ascii_lowercase()
        );
    }

    #[test]
    fn a_malformed_expected_digest_names_what_is_wrong() {
        let path = Path::new("model.gguf");
        let error = normalise_sha256(path, "abc").expect_err("three digits are not a sha256");
        assert_eq!(error.wire_code(), super::CODE_INVALID_EXPECTATION);
        let text = error.to_string();
        assert!(
            text.contains("model.gguf"),
            "the message must name the file: {text}"
        );
        assert!(
            text.contains("64 hex digits"),
            "the message must say what a sha256 looks like: {text}"
        );
    }
}
