//! 快照容器的已分类错误。
//!
//! 每个失败都会指出出错的文件头字段（或文件级状况），I/O 失败
//! 带有显式的重试分类，而不是笼统地归为“保存失败”
//! （`docs/10-performance-budgets-and-transport.md` §7）。

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// [`SnapshotError`] 所指的文件头字段（或文件级状况）。
///
/// 字符串形式即 `Display` 中显示的内容，因此测试与日志使用相同名称。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// 8 字节的 `WCSNAP\0\0` 魔数。
    Magic,
    /// 容器 `format_version`（`u16`）。
    FormatVersion,
    /// 载荷编解码器标签（`u8`）。
    Codec,
    /// 载荷 `schema_version`（`u32`）。
    SchemaVersion,
    /// `payload_hash`（未压缩载荷的 blake3）。
    PayloadHash,
    /// `payload_len`（未压缩载荷的字节数）。
    PayloadLen,
    /// 载荷字节本身。
    Payload,
    /// 整个文件（截断、短读、撕裂写入）。
    File,
}

impl Field {
    /// 用于 `Display` 输出与错误断言的稳定字段名。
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

/// 带有操作、路径、OS 错误码和重试分类的 I/O 失败。
///
/// 是否可重试遵循 `docs/10` §7：共享/锁冲突可重试，`ACCESS_DENIED`
/// 不可。分类在构造时一次性算出，因此调用方不会与写入方
/// 就是否值得重试产生分歧。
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
    /// 对在 `path` 上执行 `operation` 时发生的 I/O 错误进行分类。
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

    /// 写入方/读取方当时在做什么，例如 `"write temp file"` 或 `"replace target"`。
    #[must_use]
    pub fn operation(&self) -> &'static str {
        self.operation
    }

    /// 操作所作用的路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 跨平台的 `std::io::ErrorKind`。
    #[must_use]
    pub fn kind(&self) -> io::ErrorKind {
        self.kind
    }

    /// 平台报告时的原始 OS 错误码。
    #[must_use]
    pub fn raw_os_error(&self) -> Option<i32> {
        self.raw_os_error
    }

    /// 当无需用户干预、重试同一操作即可成功时返回 `true`
    /// （Windows 的 `ERROR_SHARING_VIOLATION`/`ERROR_LOCK_VIOLATION`，POSIX 的 `EBUSY`/`ETXTBSY`/`EAGAIN`）。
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

/// I/O 错误的重试分类（`docs/10` §7）。
///
/// `ACCESS_DENIED` 刻意*不可*重试：只读或受 ACL 保护的目标
/// 每次都会以同样方式失败，重试只会延迟错误上报。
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
            // ERROR_SHARING_VIOLATION = 32，ERROR_LOCK_VIOLATION = 33。
            // ERROR_ACCESS_DENIED = 5 刻意保持不可重试。
            code == 32 || code == 33
        }
        #[cfg(unix)]
        Some(code) => {
            // EBUSY = 16，ETXTBSY = 26，EAGAIN = 11。
            code == 16 || code == 26 || code == 11
        }
        #[cfg(not(any(windows, unix)))]
        Some(_) => false,
        None => false,
    }
}

/// 读写快照文件时可能出错的一切情况。
///
/// 这些变体刻意*没有*合并成一个不透明错误：调用方自行判断
/// （例如）长度不匹配是意味着“重新下载”还是“写入方对自己的文件头撒了谎”，以及
/// I/O 失败是否值得重试。
#[derive(Debug)]
pub enum SnapshotError {
    /// 文件系统层面的失败，已分类（见 [`IoFailure`]）。
    Io(IoFailure),
    /// 字节不可用：魔数错误、文件截断、哈希不匹配、载荷无法解析。
    Corrupt {
        /// 哪个字段/状况证明了损坏。
        field: Field,
        /// 人类可读的详情；字段名也会出现在 `Display` 中。
        detail: String,
    },
    /// 本构建无法解释的版本。绝不猜测（`docs/10` §2.4）。
    VersionUnsupported {
        /// 被拒绝的是哪个版本字段。
        field: Field,
        /// 文件中发现的值。
        found: u64,
        /// 本构建接受的版本。
        supported: Vec<u64>,
    },
    /// `payload_len` 与实际存在的字节不一致（正文完整但更长/更短）。
    LengthMismatch {
        /// 不一致的是哪个长度字段。
        field: Field,
        /// 文件头声明的长度。
        expected: u64,
        /// 实际存在的长度。
        found: u64,
    },
    /// 编解码器标签本构建不认识，或与调用方要求的不一致。
    CodecMismatch {
        /// 不一致的是哪个编解码器字段。
        field: Field,
        /// 文件中发现的标签。
        found: u8,
        /// 调用方要求的标签（如有）。
        expected: Option<u8>,
    },
}

impl SnapshotError {
    /// 构造一个 `Corrupt` 错误。
    pub(crate) fn corrupt(field: Field, detail: impl Into<String>) -> Self {
        Self::Corrupt {
            field,
            detail: detail.into(),
        }
    }

    /// 构造一个 `LengthMismatch` 错误。
    pub(crate) fn length_mismatch(field: Field, expected: u64, found: u64) -> Self {
        Self::LengthMismatch {
            field,
            expected,
            found,
        }
    }

    /// 为未知标签构造一个 `CodecMismatch`。
    pub(crate) fn unknown_codec(found: u8) -> Self {
        Self::CodecMismatch {
            field: Field::Codec,
            found,
            expected: None,
        }
    }

    /// 构造一个 `VersionUnsupported` 错误。
    pub(crate) fn version_unsupported(field: Field, found: u64, supported: &[u64]) -> Self {
        Self::VersionUnsupported {
            field,
            found,
            supported: supported.to_vec(),
        }
    }

    /// 该错误所指的字段（如果有）。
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

    /// 当无需用户干预、重试同一调用即可成功时返回 `true`。
    ///
    /// 只有 I/O 共享/锁失败可重试；损坏与版本偏差永远不可重试。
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
