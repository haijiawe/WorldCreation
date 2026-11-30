//! 证明磁盘上的模型文件确实是它自称的那个文件。
//!
//! sidecar 把一个路径交给 `llama-server`，然后信任该路径上的一切：一次被截断的下载、一个被中断的拷贝留下的半截文件，或者一个实为代理返回的 HTML 错误页的 `.gguf`，都会以同样的方式启动服务，几分钟后才以一个解析错误失败，而这个错误不会指明上述任何一种原因。本模块就是那项廉价检查，把“服务崩了”变成“那个本应是 Qwen 的文件其实是 3 847 字节的 HTML”。
//!
//! 这里只放三样东西，且仅此三样：
//!
//! * [`verify_model_file`] — 将文件与期望的大小和/或 SHA-256 摘要比对，并以 [`ModelFileStatus`] 报告结果。
//! * [`hash_file_sha256`] — 流式摘要本身，供只想计算（写清单、缓存键）而不比对的调用方使用。
//! * [`check_disk_space`] — “该目录下还能不能再容纳 `n` 个字节”，这是下载在写入任何东西*之前*需要的预检。
//!
//! # 本模块刻意不做的事
//!
//! *本模块内*没有下载、没有断点续传、没有更新检查，也没有进度回调。这些都在 [`crate::fetch`] 中，它建立在上面三个函数之上：先把字节写入 `.part` 文件，然后调用 [`verify_model_file`] 之后才让任何东西取用模型的真实文件名，并在打开套接字之前询问 [`check_disk_space`]。把抓取隔离在外，正是本模块不需要网络也能保持可测试的原因。
//!
//! # 大文件走流式，绝不整体吞入
//!
//! 一个 `Q4_K_M` 量化的 7B 模型约 4.4 GB。本模块任何时候在内存中持有的文件字节都不超过 [`HASH_BUFFER_BYTES`]，且哈希在整个文件上复用一个缓冲区，因此校验 40 GB 文件的峰值开销与校验 40 字节文件相同。摘要只对内核实际返回的字节做一遍计算，所以一个在被读取过程中增长或缩短的文件，得到的是*实际读取内容*的摘要，而 [`ModelFileReport::measured_size_bytes`] 中的大小是打开那一刻的大小。
//!
//! # 调用方能够区分的失败
//!
//! 每个判定和每个错误都携带一个 wire code —— 一个 `&'static str`，它属于本 crate 的契约并由测试锁定，因此 `app-api` 可以把它映射到诊断码，而不必匹配 Rust 枚举变体：
//!
//! | 代码 | 含义 |
//! |---|---|
//! | [`CODE_OK`] | 文件与所有被要求的期望都相符 |
//! | [`CODE_MISSING`] | 该路径下没有文件 |
//! | [`CODE_SIZE_MISMATCH`] | 文件长度不对（未计算哈希） |
//! | [`CODE_HASH_MISMATCH`] | 长度正确，内容不对 |
//! | [`CODE_NO_EXPECTATION`] | 调用方没有要求检查任何东西 |
//! | [`CODE_INVALID_EXPECTATION`] | 期望的摘要不是 64 位十六进制数字 |
//! | [`CODE_NOT_A_FILE`] | 路径存在，但它是目录或类似物 |
//! | [`CODE_READ_FAILED`] | 文件存在，但无法读取 |
//! | [`CODE_TARGET_MISSING`] | 空间检查所针对的目录不存在 |
//! | [`CODE_SPACE_QUERY_FAILED`] | 卷拒绝报告其可用空间 |
//! | [`CODE_INSUFFICIENT_SPACE`] | 卷的空间少于调用方所需 |
//!
//! 大小不匹配会短路：明知这 4 GB 是错误的 4 GB，就没必要再花二十秒去哈希它。

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

/// 哈希时每次 `read` 调用读取多少字节。
///
/// 一 mebibyte 足够大，使系统调用开销相对于哈希开销可以忽略（SHA-256 每秒可处理数百兆字节；4 KiB 的缓冲区会把更多时间花在内核里而不是哈希上），又足够小，使十几个并发校验只占用十几兆字节的常驻内存，而不是十几吉字节。
pub const HASH_BUFFER_BYTES: usize = 1024 * 1024;

/// Wire code：文件符合每一项期望。
pub const CODE_OK: &str = "ok";
/// Wire code：该路径下没有任何文件。
pub const CODE_MISSING: &str = "missing";
/// Wire code：文件长度不是期望的长度。
pub const CODE_SIZE_MISMATCH: &str = "size_mismatch";
/// Wire code：文件的摘要不是期望的摘要。
pub const CODE_HASH_MISMATCH: &str = "hash_mismatch";
/// Wire code：调用方完全没有提供期望。
pub const CODE_NO_EXPECTATION: &str = "no_expectation";
/// Wire code：期望的摘要不是 SHA-256 摘要。
pub const CODE_INVALID_EXPECTATION: &str = "invalid_expectation";
/// Wire code：路径存在，但不是常规文件。
pub const CODE_NOT_A_FILE: &str = "not_a_file";
/// Wire code：文件存在，但无法读取。
pub const CODE_READ_FAILED: &str = "read_failed";
/// Wire code：用于检查可用空间的目录不存在。
pub const CODE_TARGET_MISSING: &str = "target_missing";
/// Wire code：卷不愿报告其可用空间。
pub const CODE_SPACE_QUERY_FAILED: &str = "space_query_failed";
/// Wire code：卷的可用空间少于调用方所需。
pub const CODE_INSUFFICIENT_SPACE: &str = "insufficient_space";

/// 模型文件应当是什么样子。
///
/// 两项期望都是可选的，但 [`verify_model_file`] 会拒绝空期望：“什么都不校验”永远为真，而一个永远通过的检查比没有检查更糟，因为它会被误当作证据。用 [`ExpectedModelFile::of_size`]、[`ExpectedModelFile::of_sha256`] 或 [`ExpectedModelFile::of_size_and_sha256`] 构造。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExpectedModelFile {
    /// 文件必须具有的精确长度（若长度已知）。
    pub size_bytes: Option<u64>,
    /// 文件必须具有的小写十六进制 SHA-256（若摘要已知）。
    ///
    /// 大写字母和前后空白会被接受，并在校验时归一化；任何不是 64 位十六进制数字的内容都会以 [`CODE_INVALID_EXPECTATION`] 被拒绝，而不是被当作字符串静默比对。
    pub sha256: Option<String>,
}

impl ExpectedModelFile {
    /// 不期望任何东西：保留它是为了便于构建器从空开始，但会被 [`verify_model_file`] 拒绝。
    pub fn new() -> Self {
        Self::default()
    }

    /// 期望精确长度，但不关心内容。
    pub fn of_size(size_bytes: u64) -> Self {
        Self {
            size_bytes: Some(size_bytes),
            sha256: None,
        }
    }

    /// 期望精确摘要，但不关心长度。
    pub fn of_sha256(sha256: impl Into<String>) -> Self {
        Self {
            size_bytes: None,
            sha256: Some(sha256.into()),
        }
    }

    /// 同时期望精确长度和精确摘要。
    pub fn of_size_and_sha256(size_bytes: u64, sha256: impl Into<String>) -> Self {
        Self {
            size_bytes: Some(size_bytes),
            sha256: Some(sha256.into()),
        }
    }

    /// 这份期望是否要求了任何东西。
    pub fn is_empty(&self) -> bool {
        self.size_bytes.is_none() && self.sha256.is_none()
    }
}

/// [`verify_model_file`] 在能够比对文件时给出的答案。
///
/// 文件不对是一个*结果*，不是错误：调用方问的是“这是不是正确的模型”，而“不是”本身就是一个答案。[`IntegrityError`] 则留给“我无法查明”，这是调用方需要区别处理的情况。
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModelFileStatus {
    /// 文件符合所有被提供的期望。
    Ok,
    /// 该路径下没有任何文件。
    Missing,
    /// 文件长度不是期望的长度。
    SizeMismatch {
        /// 调用方期望的长度。
        expected_bytes: u64,
        /// 文件实际具有的长度。
        actual_bytes: u64,
    },
    /// 文件长度相符，但内容不符。
    HashMismatch {
        /// 调用方期望的摘要，小写十六进制。
        expected_sha256: String,
        /// 文件实际具有的摘要，小写十六进制。
        actual_sha256: String,
    },
}

impl ModelFileStatus {
    /// 此判定的稳定 wire code。
    ///
    /// 属于本 crate 的契约：测试锁定了每一个字符串，因此重命名其中之一是破坏性变更，而非无心之失。
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::Ok => CODE_OK,
            Self::Missing => CODE_MISSING,
            Self::SizeMismatch { .. } => CODE_SIZE_MISMATCH,
            Self::HashMismatch { .. } => CODE_HASH_MISMATCH,
        }
    }

    /// 文件是否被接受。
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok)
    }
}

/// [`verify_model_file`] 针对某个文件了解到的一切。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFileReport {
    /// 被检查的路径，便于调用方记录日志而无需保留它。
    pub path: PathBuf,
    /// 判定结果。
    pub status: ModelFileStatus,
    /// 打开时的长度，文件缺失时为 `None`。
    pub measured_size_bytes: Option<u64>,
    /// 实际读取字节的摘要；未请求摘要时为 `None`（仅检查大小，或因大小不符而短路了哈希）。
    pub measured_sha256: Option<String>,
    /// 哈希耗时；未计算哈希时为 `None`。
    ///
    /// 之所以携带它，是因为“启动服务前先校验”必须足够廉价才能无条件执行，而让这类说法保持诚实的唯一办法就是在真实模型文件上测量它。
    pub hash_elapsed: Option<Duration>,
}

impl ModelFileReport {
    /// 此报告判定的稳定 wire code。
    pub fn wire_code(&self) -> &'static str {
        self.status.wire_code()
    }

    /// 文件是否被接受。
    pub fn is_ok(&self) -> bool {
        self.status.is_ok()
    }
}

/// 从文件计算出的摘要，附带大小和耗时。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDigest {
    /// 所读取字节的小写十六进制 SHA-256。
    pub sha256: String,
    /// 参与哈希的字节数。
    pub size_bytes: u64,
    /// 这一遍扫描消耗的实际耗时。
    pub elapsed: Duration,
}

/// 某个目录是否有容纳某物的空间。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskSpaceReport {
    /// 被询问的目录。
    pub target_dir: PathBuf,
    /// 调用方声称需要的字节数。
    pub required_bytes: u64,
    /// 该卷上对此用户可用的字节数，以操作系统的报告为准（不是卷的原始剩余大小：配额也算数）。
    pub available_bytes: u64,
    /// 卷的总大小，用于“你想要 8 GB，但磁盘只有 6 GB”这类诊断。
    pub total_bytes: u64,
}

impl DiskSpaceReport {
    /// `required_bytes` 是否能装进 `available_bytes`。
    pub fn enough(&self) -> bool {
        self.available_bytes >= self.required_bytes
    }

    /// 还差多少字节；空间足够时为 `0`。
    pub fn shortfall_bytes(&self) -> u64 {
        self.required_bytes.saturating_sub(self.available_bytes)
    }

    /// 此答案的稳定 wire code。
    pub fn wire_code(&self) -> &'static str {
        if self.enough() {
            CODE_OK
        } else {
            CODE_INSUFFICIENT_SPACE
        }
    }
}

/// 一个完整性检查为何无法给出答案。
///
/// 与 [`ModelFileStatus`] 不同：后者表示“文件不对”，这里表示“检查本身没有发生”。
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IntegrityError {
    /// 调用方没有提供任何期望，因此无法校验任何东西。
    #[error(
        "no expectation was given for {path}: a size or a sha256 is required, because a check that \
         cannot fail is not a check"
    )]
    NoExpectation {
        /// 调用方想要检查的路径。
        path: PathBuf,
    },
    /// 期望的摘要不是 SHA-256 摘要。
    #[error("the expected sha256 for {path} is not 64 hex digits: {detail}")]
    InvalidExpectation {
        /// 调用方想要检查的路径。
        path: PathBuf,
        /// 期望值的问题所在。
        detail: String,
    },
    /// 路径存在，但不是常规文件（是目录或设备）。
    #[error("{path} is not a regular file, so it cannot be a model")]
    NotAFile {
        /// 有问题的路径。
        path: PathBuf,
    },
    /// 文件存在，但无法打开或读取。
    #[error("could not read {path}: {source}")]
    ReadFailed {
        /// 无法读取的文件。
        path: PathBuf,
        /// 操作系统报出的错误。
        #[source]
        source: io::Error,
    },
    /// 空间检查所针对的目录不存在。
    #[error("cannot check free space for {path}: the directory does not exist")]
    TargetMissing {
        /// 调用方询问的目录。
        path: PathBuf,
    },
    /// 卷拒绝报告其可用空间。
    #[error("could not ask the volume behind {path} for its free space: {source}")]
    SpaceQueryFailed {
        /// 调用方询问的目录。
        path: PathBuf,
        /// 操作系统报出的错误。
        #[source]
        source: io::Error,
    },
}

impl IntegrityError {
    /// 此失败的稳定 wire code。
    ///
    /// 属于本 crate 的契约，由测试锁定：`app-api` 将它们映射到诊断码，因此新增变体必须获得新的 code，而不能复用旧的。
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

/// 将模型文件与期望的大小和/或 SHA-256 进行比对。
///
/// 先比对大小，使用路径的元数据，因此被截断的下载能在几微秒内被拒绝，而无需读取 4 GB；只有当大小相符（或未给出大小）时才打开文件并计算摘要，每次通过 [`HASH_BUFFER_BYTES`] 流式读取。
///
/// 当 `path` 处没有文件时返回 [`ModelFileStatus::Missing`] —— 而不是错误：“模型尚未安装”是下载前的正常状态，不是故障。
///
/// # 错误
///
/// 当 `expected` 不要求任何东西时返回 [`IntegrityError::NoExpectation`]，当期望的摘要格式错误时返回 [`IntegrityError::InvalidExpectation`]，当路径是目录时返回 [`IntegrityError::NotAFile`]，当文件无法打开或读取时返回 [`IntegrityError::ReadFailed`]。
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

    // 在打开之前先对路径分类：在 Windows 上，对目录调用 `File::open` 会以“拒绝访问”失败，而不是返回一个句柄，因此目录否则会被报告为*不可读*，而不是*不是文件*——这是调用方会区别对待的两种判定。
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        // 模型缺失是安装之前的状态，不是检查失败：如实报告它，让调用方可以说“未安装”而不是“损坏”。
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

    // 这里用 let-chain 而不是嵌套 `if`，因为只有在提供了期望大小时该比较才有意义。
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
            // 刻意不做哈希：已经知道这是错误的文件，再哈希只会让失败更慢。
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

    // 直到此时、经过廉价检查之后才打开：大小不匹配的情况下绝不触碰文件内容。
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

/// 计算文件的 SHA-256，而不将其整体载入内存。
///
/// # 错误
///
/// 若文件无法打开或读取则返回 [`IntegrityError::ReadFailed`]，若路径不是常规文件则返回 [`IntegrityError::NotAFile`]。
pub fn hash_file_sha256(path: &Path) -> Result<FileDigest, IntegrityError> {
    // 与 `verify_model_file` 相同的顺序：先用元数据分类，使目录在 Windows 上被判为“不是文件”而不是“不可读”。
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

/// 将已打开的文件流式送入 SHA-256。
fn hash_open_file(path: &Path, mut file: File) -> Result<FileDigest, IntegrityError> {
    let started = Instant::now();
    let mut hasher = Sha256::new();
    // 单个缓冲区，每次读取都复用它：无论模型多大，峰值内存都是一 mebibyte。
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

/// 检查 `target_dir` 所在卷上是否还能容纳额外的 `required_bytes` 个字节。
///
/// 这是下载器在打开第一个文件之前执行的预检：在剩余 3 GB 的磁盘上下载 8 GB，应当在花费十分钟填满磁盘并截断模型*之前*就以“空间不足（还差 5 GB）”失败，而不是之后。
///
/// # 错误
///
/// 目录不存在时返回 [`IntegrityError::TargetMissing`]（下载到一个不存在的目录是调用方的 bug，而不是空间问题），卷拒绝作答时返回 [`IntegrityError::SpaceQueryFailed`]。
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
    // `available_space` 是此*用户*仍可写入的剩余空间，这才是下载真正需要的；`total_space` 则用于诊断（“8 GB 装不进 6 GB 的卷”）。
    let available_bytes = fs4::available_space(target_dir).map_err(query_error)?;
    let total_bytes = fs4::total_space(target_dir).map_err(query_error)?;
    Ok(DiskSpaceReport {
        target_dir: target_dir.to_path_buf(),
        required_bytes,
        available_bytes,
        total_bytes,
    })
}

/// 摘要的小写十六进制形式。
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // 写入 String 不会失败，因此错误分支不可达。
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 校验并归一化期望的摘要。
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
