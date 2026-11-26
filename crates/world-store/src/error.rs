//! Classified errors for the snapshot container.
//!
//! Every failure names the header field (or file-level condition) that failed, and I/O failures
//! carry an explicit retry classification instead of collapsing into "save failed"
//! (`docs/10-performance-budgets-and-transport.md` §7).

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Header field (or file-level condition) a [`SnapshotError`] talks about.
///
/// The string form is what appears in `Display`, so tests and logs agree on the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// The 8-byte `WCSNAP\0\0` magic.
    Magic,
    /// The container `format_version` (`u16`).
    FormatVersion,
    /// The payload codec tag (`u8`).
    Codec,
    /// The payload `schema_version` (`u32`).
    SchemaVersion,
    /// `payload_hash` (blake3 of the uncompressed payload).
    PayloadHash,
    /// `payload_len` (uncompressed payload byte count).
    PayloadLen,
    /// The payload bytes themselves.
    Payload,
    /// The file as a whole (truncation, short read, torn write).
    File,
}

impl Field {
    /// Stable field name used in `Display` output and error assertions.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Magic => "magic",
            Self::FormatVersion => "format_version",
            Self::Codec => "codec",
            Self::SchemaVersion => "schema_version",
            Self::PayloadHash => "payload_hash",
            Self::PayloadLen => "payload_len",
            Self::Payload => "payload",
            Self::File => "file",
        }
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An I/O failure with its operation, path, OS code and retry classification.
///
/// Retryability follows `docs/10` §7: a sharing/lock violation is retryable, `ACCESS_DENIED`
/// is not. The classification is computed once, at construction, so callers cannot disagree
/// with the writer about whether a retry is worth attempting.
#[derive(Debug)]
pub struct IoFailure {
    operation: &'static str,
    path: PathBuf,
    kind: io::ErrorKind,
    raw_os_error: Option<i32>,
    retryable: bool,
    source: io::Error,
}

impl IoFailure {
    /// Classify an I/O error that happened while performing `operation` on `path`.
    #[must_use]
    pub fn new(operation: &'static str, path: &Path, source: io::Error) -> Self {
        let kind = source.kind();
        let raw_os_error = source.raw_os_error();
        let retryable = classify_retryable(kind, raw_os_error);
        Self {
            operation,
            path: path.to_path_buf(),
            kind,
            raw_os_error,
            retryable,
            source,
        }
    }

    /// What the writer/reader was doing, e.g. `"write temp file"` or `"replace target"`.
    #[must_use]
    pub fn operation(&self) -> &'static str {
        self.operation
    }

    /// Path the operation was applied to.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Cross-platform `std::io::ErrorKind`.
    #[must_use]
    pub fn kind(&self) -> io::ErrorKind {
        self.kind
    }

    /// Raw OS error code, when the platform reported one.
    #[must_use]
    pub fn raw_os_error(&self) -> Option<i32> {
        self.raw_os_error
    }

    /// `true` when retrying the same operation can succeed without user intervention
    /// (Windows `ERROR_SHARING_VIOLATION` / `ERROR_LOCK_VIOLATION`, POSIX `EBUSY`/`ETXTBSY`/`EAGAIN`).
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        self.retryable
    }
}

impl fmt::Display for IoFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "snapshot io failure during {} at {}: {} (kind={:?}, raw_os_error={:?}, retryable={})",
            self.operation,
            self.path.display(),
            self.source,
            self.kind,
            self.raw_os_error,
            self.retryable
        )
    }
}

impl Error for IoFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.source)
    }
}

/// Retry classification for an I/O error (`docs/10` §7).
///
/// `ACCESS_DENIED` is deliberately *not* retryable: a read-only or ACL-protected destination
/// will fail the same way every time, so retrying only delays the failure report.
fn classify_retryable(kind: io::ErrorKind, raw_os_error: Option<i32>) -> bool {
    if matches!(
        kind,
        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    ) {
        return true;
    }
    match raw_os_error {
        #[cfg(windows)]
        Some(code) => {
            // ERROR_SHARING_VIOLATION = 32, ERROR_LOCK_VIOLATION = 33.
            // ERROR_ACCESS_DENIED = 5 stays non-retryable on purpose.
            code == 32 || code == 33
        }
        #[cfg(unix)]
        Some(code) => {
            // EBUSY = 16, ETXTBSY = 26, EAGAIN = 11.
            code == 16 || code == 26 || code == 11
        }
        #[cfg(not(any(windows, unix)))]
        Some(_) => false,
        None => false,
    }
}

/// Everything that can go wrong reading or writing a snapshot file.
///
/// The variants are deliberately *not* collapsed into one opaque error: the caller decides
/// (e.g.) whether a length mismatch means "re-download" or "the writer lied about its own
/// header", and whether an I/O failure is worth retrying.
#[derive(Debug)]
pub enum SnapshotError {
    /// Filesystem-level failure, classified (see [`IoFailure`]).
    Io(IoFailure),
    /// Bytes are unusable: bad magic, truncated file, hash mismatch, unparsable payload.
    Corrupt {
        /// Which field/condition proved the corruption.
        field: Field,
        /// Human-readable detail; the field name is also in `Display`.
        detail: String,
    },
    /// A version this build cannot interpret. Never guessed at (`docs/10` §2.4).
    VersionUnsupported {
        /// Which version field was rejected.
        field: Field,
        /// The value found in the file.
        found: u64,
        /// Versions this build accepts.
        supported: Vec<u64>,
    },
    /// `payload_len` disagrees with the bytes actually present (a complete but longer/shorter body).
    LengthMismatch {
        /// Which length field disagreed.
        field: Field,
        /// Length declared by the header.
        expected: u64,
        /// Length actually present.
        found: u64,
    },
    /// The codec tag is unknown to this build, or disagrees with what the caller requires.
    CodecMismatch {
        /// Which codec field disagreed.
        field: Field,
        /// Tag found in the file.
        found: u8,
        /// Tag the caller required, if any.
        expected: Option<u8>,
    },
}

impl SnapshotError {
    /// Build a `Corrupt` error.
    pub(crate) fn corrupt(field: Field, detail: impl Into<String>) -> Self {
        Self::Corrupt {
            field,
            detail: detail.into(),
        }
    }

    /// Build a `LengthMismatch` error.
    pub(crate) fn length_mismatch(field: Field, expected: u64, found: u64) -> Self {
        Self::LengthMismatch {
            field,
            expected,
            found,
        }
    }

    /// Build a `CodecMismatch` for an unknown tag.
    pub(crate) fn unknown_codec(found: u8) -> Self {
        Self::CodecMismatch {
            field: Field::Codec,
            found,
            expected: None,
        }
    }

    /// Build a `VersionUnsupported` error.
    pub(crate) fn version_unsupported(field: Field, found: u64, supported: &[u64]) -> Self {
        Self::VersionUnsupported {
            field,
            found,
            supported: supported.to_vec(),
        }
    }

    /// The field named by this error, when it has one.
    #[must_use]
    pub fn field(&self) -> Field {
        match self {
            Self::Io(_) => Field::File,
            Self::Corrupt { field, .. }
            | Self::VersionUnsupported { field, .. }
            | Self::LengthMismatch { field, .. }
            | Self::CodecMismatch { field, .. } => *field,
        }
    }

    /// `true` when retrying the same call can succeed without user intervention.
    ///
    /// Only I/O sharing/lock failures are retryable; corruption and version skew never are.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Io(failure) => failure.is_retryable(),
            _ => false,
        }
    }
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(failure) => write!(f, "{failure}"),
            Self::Corrupt { field, detail } => {
                write!(f, "snapshot corrupt: field {field}: {detail}")
            }
            Self::VersionUnsupported {
                field,
                found,
                supported,
            } => write!(
                f,
                "snapshot version unsupported: field {field} = {found}, supported {supported:?}"
            ),
            Self::LengthMismatch {
                field,
                expected,
                found,
            } => write!(
                f,
                "snapshot length mismatch: field {field} declares {expected}, found {found}"
            ),
            Self::CodecMismatch {
                field,
                found,
                expected: Some(expected),
            } => write!(
                f,
                "snapshot codec mismatch: field {field} = {found} but caller requires {expected}"
            ),
            Self::CodecMismatch {
                field,
                found,
                expected: None,
            } => write!(
                f,
                "snapshot codec mismatch: field {field} = {found} is not a codec known to this \
                 build (supported: postcard=1, bincode=2)"
            ),
        }
    }
}

impl Error for SnapshotError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(failure) => Some(failure),
            _ => None,
        }
    }
}

impl From<IoFailure> for SnapshotError {
    fn from(failure: IoFailure) -> Self {
        Self::Io(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_failure_names_operation_and_path() {
        let error = io::Error::new(io::ErrorKind::PermissionDenied, "denied");
        let failure = IoFailure::new("replace target", Path::new("C:/tmp/a.wcsnap"), error);
        let text = failure.to_string();
        assert!(text.contains("replace target"), "{text}");
        assert!(text.contains("a.wcsnap"), "{text}");
        assert!(!failure.is_retryable(), "{failure}");
    }

    #[test]
    fn interrupted_io_is_retryable() {
        let error = io::Error::new(io::ErrorKind::Interrupted, "eintr");
        let failure = IoFailure::new("read", Path::new("a"), error);
        assert!(failure.is_retryable(), "{failure}");
    }

    #[cfg(windows)]
    #[test]
    fn windows_sharing_violation_is_retryable_but_access_denied_is_not() {
        let sharing = io::Error::from_raw_os_error(32);
        let failure = IoFailure::new("replace target", Path::new("a"), sharing);
        assert!(failure.is_retryable(), "{failure}");

        let denied = io::Error::from_raw_os_error(5);
        let failure = IoFailure::new("replace target", Path::new("a"), denied);
        assert!(!failure.is_retryable(), "{failure}");
    }

    #[test]
    fn every_error_names_its_field() {
        let cases = [
            (
                SnapshotError::corrupt(Field::PayloadHash, "mismatch"),
                "payload_hash",
            ),
            (SnapshotError::corrupt(Field::File, "truncated"), "file"),
            (
                SnapshotError::length_mismatch(Field::PayloadLen, 10, 9),
                "payload_len",
            ),
            (SnapshotError::unknown_codec(9), "codec"),
            (
                SnapshotError::version_unsupported(Field::SchemaVersion, 7, &[2]),
                "schema_version",
            ),
        ];
        for (error, field) in cases {
            assert_eq!(error.field().as_str(), field);
            assert!(error.to_string().contains(field), "{error}");
            assert!(!error.is_retryable(), "{error}");
        }
    }
}
