//! 把模型文件放到磁盘上：下载、续传、更新、校验。
//!
//! [`integrity`] 回答的是"这个路径上的文件是不是它自称的那个模型"。本模块是
//! CAP-111 的另一半：它负责把文件*放*到这里——从 `http://` 或 `https://` 源拉取，
//! 并且在 [`verify_model_file`] 接受它刚刚写入的那些确切字节之前，绝不宣称它已安装。
//!
//! 这里有五样东西：
//!
//! * [`ModelFetcher::fetch`] —— 传输本身：一个 `.part` 文件、一个可续传的
//!   `Range` 请求、一次预检磁盘空间、对完成的 `.part` 做完整的 `size + sha256`
//!   校验，只有这些都通过才原子重命名就位。失败的传输永远不会替换掉一个可用的模型。
//! * [`decide_update`] —— "本地文件是不是清单所要求的那个文件"，以
//!   [`UpdateVerdict`] 作答（已是最新 / 需要下载 / 长度不对 / 内容不对），全程
//!   不访问网络。[`classify_report`] 是其中纯函数的部分，因此这个四路判定被一张
//!   表测试钉死。
//! * [`FetchProgress`] —— UI 画进度条所需的回调。
//! * [`SpaceProbe`] —— 磁盘预检，通过注入实现，使测试能够在不必真的填满磁盘的
//!   情况下模拟磁盘已满。
//! * [`FetchError`] —— 一组封闭的 wire code，叠在 [`integrity`] 已定义的十二个
//!   之上。
//!
//! # 本模块要维持的不变量
//!
//! 1. **绝不安装半个文件。** 字节先写入 `<target>.part`；目标文件只会被一个已通过
//!    校验的 `.part` 重命名替换。崩溃、被杀或网络中断，都让先前安装的模型原封不动，
//!    最坏情况也只是留下一个可供续传的 `.part`。
//! 2. **校验是就整个文件做的。** 续传在结束时通过对磁盘上的字节做一次全文件
//!    SHA-256 来检查，绝不轻信服务器声称已发送的那些区间。一个在区间中途悄悄发送
//!    错误字节的服务器会在这里失败。
//! 3. **内存占用不随模型增大。** 响应体通过一个 [`FETCH_CHUNK_BYTES`] 缓冲区读取
//!    并直接写入文件；[`verify_model_file`] 的校验阶段接着用自己独立的
//!    [`HASH_BUFFER_BYTES`](crate::integrity::HASH_BUFFER_BYTES) 缓冲区流式处理。
//!    峰值常驻内存是一个分块加一个哈希缓冲区，再加 HTTP 栈在途保留的量——对一个
//!    40 GB 文件而言只是几兆字节，而不是 40 GB。
//! 4. **每种失败都有稳定代码。** [`FetchError::wire_code`] 从一组封闭集合返回
//!    `&'static str`，由测试钉死，因此 `app-api` 能把一次损坏的下载映射到诊断码，
//!    而无需匹配 Rust 枚举。
//!
//! # 有意采用阻塞设计
//!
//! [`ModelFetcher::fetch`] 是同步的。一次下载是数分钟的、带进度回调的顺序 I/O；
//! 本 crate 已有的异步运行时是用来与模型对话的，不是用来搬字节的。位于异步执行器上
//! 的调用方必须把它放到阻塞线程上运行（`tokio::task::spawn_blocking`），而**不要**
//! 在运行时内部调用它：`reqwest` 的阻塞客户端会挂起调用线程，从而拖住执行器。
//!
//! # 本模块不做什么
//!
//! 不支持代理、不支持认证头、不支持多源镜像、除 `.part` 文件长度之外不保留续传
//! 元数据、不做增量/差量更新，也没有一个决定*何时*更新的调度器：`decide_update`
//! 只说明某个文件应当如何处理，本模块中没有任何地方调用它。
//! `jobs/JOB-0024-model-download-and-update/verification.md` 记录了这些缺口，而不是
//! 暗示它们已被补上。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::integrity::{
    self, DiskSpaceReport, ExpectedModelFile, IntegrityError, ModelFileReport, ModelFileStatus,
    verify_model_file,
};
use crate::port::CancelToken;

/// 每一步从 socket 读取、并向文件写入的字节数。
///
/// 256 KiB 足够大，使得一个 500 MiB 的模型约需 2 000 次写入，而不是约
/// 128 000 次；又足够小，使得进度回调频繁、取消能在一个分块内被察觉，
/// 并且十几个并发传输只花掉十几个 1/4 兆字节，而不是十几吉字节。
pub const FETCH_CHUNK_BYTES: usize = 256 * 1024;

/// 在仍待传输的字节之外额外要求的默认余量。
///
/// 只按剩余字节数做磁盘检查是一种竞态：在重命名之前，卷上还得容纳旧模型，
/// 操作系统也需要空间来做自己的记账。64 MiB 相对任何真实模型都很小，又足够大，
/// 以至于"预检通过但写入中途失败"需要一个非常繁忙的磁盘才会发生。
pub const DEFAULT_RESERVE_BYTES: u64 = 64 * 1024 * 1024;

/// 默认停滞时限：一次传输最多可以多久收不到任何字节。
///
/// 这有意*不*是整体的墙钟预算。一个 4.4 GB 的模型在慢速链路上合法地要跑一个小时；
/// 固定的总超时会把它杀掉，而一个停滞的连接（停止转发的代理）则应当被尽快放弃。
/// [`FetchLimits::max_bytes`] 是"传输不得无限进行"的另一半：用字节预算而非时间预算。
pub const DEFAULT_STALL_TIMEOUT_MS: u64 = 60_000;

/// 追加到目标路径上、用于表示进行中文件的后缀。
pub const PART_SUFFIX: &str = ".part";

/// Wire code：该 url 无法解析为一个 url。
pub const CODE_INVALID_URL: &str = "invalid_url";
/// Wire code：该 url 格式正确，但不是 `http://` 或 `https://`。
pub const CODE_UNSUPPORTED_SCHEME: &str = "unsupported_scheme";
/// Wire code：请求下载时没有同时给出大小和 sha256。
pub const CODE_EXPECTATION_INCOMPLETE: &str = "expectation_incomplete";
/// Wire code：无法构建 HTTP 客户端（TLS 后端等）。
pub const CODE_CLIENT_BUILD_FAILED: &str = "client_build_failed";
/// Wire code：请求或连接在 HTTP 以下层面失败。
pub const CODE_TRANSPORT_FAILED: &str = "transport_failed";
/// Wire code：传输停滞时间超过了停滞时限。
pub const CODE_TIMEOUT: &str = "timeout";
/// Wire code：调用方取消了传输。
pub const CODE_CANCELLED: &str = "cancelled";
/// Wire code：传输在响应体结束前就达到了字节预算。
pub const CODE_BYTE_CAP_EXCEEDED: &str = "byte_cap_exceeded";
/// Wire code：连接在声明的主体长度到达前就结束了。
pub const CODE_TRUNCATED: &str = "truncated";
/// Wire code：服务器返回了不是 200 或 206 的状态。
pub const CODE_HTTP_STATUS: &str = "http_status";
/// Wire code：一个 206 的 `Content-Range` 与所请求的续传不符。
pub const CODE_BAD_CONTENT_RANGE: &str = "bad_content_range";
/// Wire code：一次本地文件操作失败（打开、写入、创建目录）。
pub const CODE_IO_FAILED: &str = "io_failed";
/// Wire code：已通过校验的 `.part` 无法重命名到目标路径上。
pub const CODE_RENAME_FAILED: &str = "rename_failed";
/// Wire code：本地文件已与清单一致。
pub const CODE_UP_TO_DATE: &str = "up_to_date";
/// Wire code：没有本地文件，因此没有可保留的东西。
pub const CODE_NEEDS_DOWNLOAD: &str = "needs_download";
/// Wire code：本地文件长度不对，必须重新拉取。
pub const CODE_SIZE_MISMATCH_REDOWNLOAD: &str = "size_mismatch_redownload";
/// Wire code：本地文件长度正确但字节不对。
pub const CODE_HASH_MISMATCH_REDOWNLOAD: &str = "hash_mismatch_redownload";

/// 一次传输的可调参数。
///
/// [`Default`] 就是生产环境想要的：默认余量、默认停滞时限，以及一个等于仍缺失
/// 字节数的字节预算。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchLimits {
    /// 本次调用所传输字节数的硬上限。
    ///
    /// `None` 表示"仍缺失的字节数"，即允许传输完成但一个字节也不许多：
    /// 一个持续发送超过声明大小的服务器是失控（或在撒谎）的服务器，
    /// [`FetchError::ByteCapExceeded`] 会如实报告，而不是把磁盘塞满。
    /// `Some(n)` 更严格，是调用方在固定数量后停止传输的方式——`.part` 会保留已到达
    /// 的部分，因此后续调用可以续传它。
    pub max_bytes: Option<u64>,
    /// 单次读取响应体最多可以在放弃传输前阻塞多久。
    ///
    /// `None` 会禁用停滞时限；此时一个停滞的连接将阻塞，直到操作系统放弃该 socket。
    pub stall_timeout: Option<Duration>,
    /// 磁盘预检在剩余字节之外额外要求的余量。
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

/// 一次下载：从哪来、到哪去、结果必须是什么样。
///
/// [`ExpectedModelFile`] 必须**同时**给出大小和摘要。没有预期大小的下载无法察觉
/// 截断，没有摘要的下载无法察觉损坏的字节——对于几吉字节的文件，这两种是最要紧的
/// 失败，因此任何一半都不能听天由命。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchRequest {
    /// 文件的 `http://` 或 `https://` url。
    pub url: String,
    /// 已通过校验的文件最终要落到的位置。
    pub target_path: PathBuf,
    /// 完成后的文件必须具备的大小和摘要。
    pub expected: ExpectedModelFile,
    /// 字节预算、停滞时限和磁盘余量。
    pub limits: FetchLimits,
}

impl FetchRequest {
    /// 使用默认限制的请求。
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

    /// 本次请求目标对应的进行中路径。
    pub fn part_path(&self) -> PathBuf {
        part_path(&self.target_path)
    }
}

/// 一个进度采样。
///
/// 采样会在一次运行的首个字节之前发出（此时 [`Self::downloaded_bytes`] 等于续传
/// 的起点），在每个分块之后发出，并在文件通过校验并安装之后再发一次。在一次运行内
/// 它们单调不减，且最后一个采样总是报告期望大小——这两条性质正是进度条所需要的，
/// 也正是测试所断言的；这里没有任何东西依赖于采样*何时*到达。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchProgress {
    /// 当前已落盘的该文件字节数，包含任何续传的前缀。
    pub downloaded_bytes: u64,
    /// 完成后的文件必须具备的大小（已知时）。
    pub total_bytes: Option<u64>,
    /// 本次运行开始时已存在于 `.part` 文件中的字节数。
    pub resumed_from_bytes: u64,
}

impl FetchProgress {
    /// 以千分之一为单位的进度，供想要整数百分比的 UI 使用。
    ///
    /// 当总量未知时为 `None`。空文件被报告为完成（`Some(1000)`），而不是除零。
    pub fn fraction_milli(&self) -> Option<u32> {
        let total = self.total_bytes?;
        if total == 0 {
            return Some(1_000);
        }
        let done = self.downloaded_bytes.min(total) as u128;
        Some(((done * 1_000) / total as u128) as u32)
    }

    /// 这个采样是否表示文件已完全落盘。
    pub fn is_complete(&self) -> bool {
        matches!(self.total_bytes, Some(total) if self.downloaded_bytes >= total)
    }
}

/// 一次成功的 [`ModelFetcher::fetch`] 做了什么。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchOutcome {
    /// 现在存放已校验文件的路径。
    pub target_path: PathBuf,
    /// 已安装文件的大小，已由校验确认。
    pub final_size_bytes: u64,
    /// 校验计算出的、小写十六进制的 SHA-256。
    pub sha256: String,
    /// 来自既有 `.part` 而非网络的字节数。
    pub resumed_from_bytes: u64,
    /// 本次调用从网络拉取的字节数。
    pub bytes_transferred: u64,
    /// 目标是否本就已通过校验，从而完全没有发生传输。
    pub reused_existing_file: bool,
    /// 从调用开始到响应体完全落盘的墙钟时间，不含校验哈希那一趟（那是
    /// [`verify_elapsed`](Self::verify_elapsed)），也不含磁盘预检。当因为复用了
    /// 一个已校验文件、或安装了一个完整的 `.part` 而没有发生传输时为零。
    pub elapsed: Duration,
    /// 本次调用所跑的校验哈希一趟的墙钟时间，无论它是针对刚传输的字节、续传的
    /// `.part`，还是已经就位的文件。
    pub verify_elapsed: Duration,
}

/// 磁盘预检，作为一个 trait，使测试能够伪造已满的磁盘。
///
/// 生产实现是 [`SystemSpaceProbe`]；测试使用 [`FixedSpaceProbe`] 来表示"这个卷还有
/// 3 字节可用"，而无需真的创建这样一个卷。这里的注入并非偷偷塞进 API 的测试脚手架：
/// 自行管理配额（存档文件预算、容器）的调用方可以提供自己的答案，而 fetcher 并不关心
/// 这个数字从哪里来。
pub trait SpaceProbe: Send + Sync {
    /// 报告在 `directory` 所在的卷上是否还能容纳 `required_bytes` 这么多字节。
    ///
    /// # 错误
    ///
    /// 当目录不存在时返回 [`IntegrityError::TargetMissing`]，或当卷拒绝作答时返回
    /// [`IntegrityError::SpaceQueryFailed`]。
    fn available_for(
        &self,
        directory: &Path,
        required_bytes: u64,
    ) -> Result<DiskSpaceReport, IntegrityError>;
}

/// 向操作系统询问该卷的可用空间。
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

/// 无论卷实际情况如何，都报告同样数字的探针。
///
/// 测试用它在不写入一个字节的情况下到达 [`FetchError::InsufficientSpace`]；
/// 在生产中，执行自己预算的调用方也可以使用它。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedSpaceProbe {
    /// 报告为可用的字节数。
    pub available_bytes: u64,
    /// 报告为该卷总大小的字节数。
    pub total_bytes: u64,
}

impl FixedSpaceProbe {
    /// 一个报告在 `total_bytes` 中 `available_bytes` 可用的探针。
    pub fn new(available_bytes: u64, total_bytes: u64) -> Self {
        Self {
            available_bytes,
            total_bytes,
        }
    }

    /// 一个用于几乎没有剩余空间的卷的探针。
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
        // 即便在假探针里，目录缺失仍是真实故障：假的是那个数字，
        // 而不是假装路径存在。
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

/// 下载模型文件：`.part`、续传、校验、重命名。
///
/// 一个 fetcher 拥有一个 HTTP 客户端，因此每个应用构造一个并复用它；正是这个客户端
/// 维持着连接池和 TLS 会话缓存。它是 `Send + Sync` 的，因此一个 fetcher 可以服务
/// 多个工作线程。
pub struct ModelFetcher {
    client: reqwest::blocking::Client,
    space: Box<dyn SpaceProbe>,
}

impl ModelFetcher {
    /// 向操作系统询问可用空间的 fetcher。
    ///
    /// # 错误
    ///
    /// 当 HTTP/TLS 客户端无法构建时返回 [`FetchError::ClientBuildFailed`]
    /// （例如读不到任何系统信任库）。
    pub fn new() -> Result<Self, FetchError> {
        Self::with_space_probe(Box::new(SystemSpaceProbe))
    }

    /// 磁盘预检为 `space` 的 fetcher。
    ///
    /// # 错误
    ///
    /// 当 HTTP/TLS 客户端无法构建时返回 [`FetchError::ClientBuildFailed`]。
    pub fn with_space_probe(space: Box<dyn SpaceProbe>) -> Result<Self, FetchError> {
        let client = reqwest::blocking::Client::builder()
            // 默认本就跟随十次重定向；在这里显式写出，使这个上限成为本 crate
            // 的决定，而不是某个依赖的静默默认值。一个重定向到 CDN 的模型镜像
            // 是很正常的。
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|error| FetchError::ClientBuildFailed {
                detail: error.to_string(),
            })?;
        Ok(Self { client, space })
    }

    /// 拉取 `request` 并安装到 `request.target_path`。
    ///
    /// 这一流程的顺序，以及每一步为何处在这个位置：
    ///
    /// 1. 校验 url 和期望值。一次下载需要大小和摘要两者，因此缺少其中一半的期望值
    ///    会在任何网络流量之前被拒绝（[`FetchError::ExpectationIncomplete`]）。
    /// 2. 若目标已经通过校验，则什么都不做，结果里 [`FetchOutcome::reused_existing_file`]
    ///    为真。这让重复调用没有意外——尤其是，UI 重试时的第二次调用无法用一次新的
    ///    下载替换掉一个好文件。
    /// 3. 测量早先尝试留下的 `.part`。一个完整的 `.part` 会被校验并安装，完全不碰
    ///    网络；一个损坏的则被删除。
    /// 4. 磁盘预检按缺失字节加上 [`FetchLimits::reserve_bytes`] 请求空间，并在写入
    ///    第一个字节*之前*以 [`FetchError::InsufficientSpace`] 失败。
    /// 5. 当存在前缀时，请求带上 `Range: bytes=<n>-` 发出。`206` 表示继续写这个文件；
    ///    `200` 表示服务器忽略了区间，于是 `.part` 被截断、文件从第一个字节重新拉取
    ///    （对一个不提供区间的服务器无法续传，而把完整响应体追加到前缀上会损坏文件）。
    /// 6. 响应体通过一个 [`FETCH_CHUNK_BYTES`] 缓冲区流式写入 `.part`，在每个分块
    ///    之间检查取消令牌和字节预算。
    /// 7. 完成的 `.part` 交给 [`verify_model_file`]——按整个文件校验大小*和*摘要，
    ///    无论是否用了区间。失败时 `.part` 会被**删除**，错误里携带校验报告：一个
    ///    损坏的前缀会悄悄毒害之后每一次续传，而诊断信息（期望值与实际摘要）已在错误
    ///    中，因此保留几吉字节已知有问题的字节毫无意义。
    /// 8. 只有通过校验的 `.part` 才被重命名到目标上。重命名即提交点：在此之前旧文件
    ///    完好无损，在此之后新文件完整就位。
    ///
    /// # 错误
    ///
    /// 返回 [`FetchError`]，其 [`wire_code`](FetchError::wire_code) 是来自一组封闭
    /// 集合的稳定字符串。被中断的传输（[`FetchError::Cancelled`]、
    /// [`FetchError::Timeout`]、[`FetchError::Truncated`]、
    /// [`FetchError::ByteCapExceeded`]）会保留 `.part`，以便下次调用续传；一次失败的
    /// 校验则会删除它；先前安装的目标永远不会因一次失败的调用而被修改。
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

        // (2) 已安装的文件优先于一切：因为 UI 重试了按钮就重新下载一个好模型，
        // 纯属浪费。
        if let Some(report) = installed_report(&target, &expected)? {
            let _ = fs::remove_file(&part); // 残留的 .part 永远用不上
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

        // (3) 之前的尝试在磁盘上留下了多少？
        let mut resumed_from = part_length(&part);
        if resumed_from > expected_bytes {
            // 比目标文件还长：它不可能是目标文件的前缀。（服务器发得比声明的大小还多，
            // 来自另一个模型的 .part，或被手工编辑过的文件。）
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
            // 完整但错误的 .part 作为前缀毫无价值，反正也要重新拉取；
            // 删掉它，好让这次重启是诚实的。
            remove_part(&part)?;
            resumed_from = 0;
        }

        // (4) 在写入之前，先为仍缺失的部分加上余量确认有空间。
        let remaining = expected_bytes.saturating_sub(resumed_from);
        let required = remaining.saturating_add(request.limits.reserve_bytes);
        let space = self
            .space
            .available_for(&directory, required)
            .map_err(FetchError::Integrity)?;
        if !space.enough() {
            return Err(FetchError::InsufficientSpace(space));
        }

        // (5) 请求剩下的部分，并决定如何处理这个回答。
        let mut builder = self.client.get(&request.url);
        if let Some(stall) = request.limits.stall_timeout {
            // 逐次读取的时限：`reqwest` 的阻塞客户端会把请求超时应用到每一次响应体
            // 读取上，因此这是一个停滞检测器，而不是总预算。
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
                // 服务器忽略了 `Range`（或根本没有）。`.part` 里已有的内容都没用了：
                // 把完整响应体追加到前缀上会得到一个长度和内容都错误的文件。
                // 显式地从零重新开始。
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

        // 告知调用方的前缀是实际使用的那一个：一次重启报告为零，这样 UI 不会宣称
        // 一次并未发生的续传。
        let resumed_from = if offset == 0 { 0 } else { resumed_from };

        // (6) 把响应体流式写入 `.part`。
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
        drop(sink); // 校验前关闭：别让半写的句柄挡路

        // 提前结束的响应体就是截断，无论传输层把它报告为错误还是干净的流结束：两种
        // 情况下文件都不是那个模型，`.part` 是一个有效前缀，而给它做哈希只会花十秒钟
        // 去证明字节计数早已说明的事实。
        let received_total = offset.saturating_add(transferred);
        if received_total < expected_bytes {
            return Err(FetchError::Truncated {
                expected_bytes,
                received_bytes: received_total,
                detail: String::from("the connection ended before the declared body did"),
            });
        }

        // (7) 校验整个文件，而不只是刚刚到达的部分。
        let verify_started = Instant::now();
        let report = verify_model_file(&part, &expected).map_err(FetchError::Integrity)?;
        let verify_elapsed = verify_started.elapsed();
        if !report.is_ok() {
            remove_part(&part)?;
            return Err(FetchError::VerificationFailed(Box::new(report)));
        }
        let sha256 = report.measured_sha256.unwrap_or(expected_sha256);

        // (8) 提交。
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

/// 把响应体泵成 `.part` 字节的装置。
///
/// 之所以单独做成一个结构体而不是一个九参数函数，是因为那些必须彼此一致的状态
/// （磁盘上已有多少、文件应有多大、本次运行最多还能写多少）否则很容易在调用点
/// 被写反。
struct BodySink<'a> {
    response: &'a mut reqwest::blocking::Response,
    file: &'a mut File,
    part_path: &'a Path,
    url: &'a str,
    /// 本次运行开始时文件中已有的字节数（续传偏移量）。
    already_bytes: u64,
    /// 完成后的文件必须具备的大小。
    total_bytes: u64,
    /// 本次运行最多可传输的字节数。
    cap_bytes: u64,
    stall_timeout: Option<Duration>,
    cancel: &'a CancelToken,
    on_progress: &'a mut dyn FnMut(FetchProgress),
}

impl BodySink<'_> {
    /// 把响应体拷贝到文件，返回传输的字节数。
    fn pump(&mut self) -> Result<u64, FetchError> {
        // 整个传输共用一个缓冲区：峰值内存不依赖于模型大小。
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
                    // 要求的全部内容都已到达：套接字在最后一个字节之后死掉，
                    // 不算一次失败的传输。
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
                // 只写入预算允许的部分，然后停止：`.part` 保留一个正确的前缀，
                // 之后的调用可以续传。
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

/// 给定 `expected`，应当如何对待 `target` 处的文件。
///
/// [`UpdateVerdict::UpToDate`] | [`UpdateVerdict::NeedsDownload`] |
/// [`UpdateVerdict::SizeMismatchRedownload`] |
/// [`UpdateVerdict::HashMismatchRedownload`] —— 一个封闭集合、四个 wire code，
/// 不隐含第五种状态。这个判定读取本地文件，并在大小匹配时对它做哈希；它从不碰网络，
/// 因此测试成本低，也可以安全地在正在决定是否显示"更新"的 UI 线程上调用。
///
/// # 错误
///
/// 当期望值为空（[`IntegrityError::NoExpectation`]）、格式错误
/// （[`IntegrityError::InvalidExpectation`]）、或指向一个并非文件的路径
/// （[`IntegrityError::NotAFile`]）时返回 [`FetchError::Integrity`]。文件*缺失*
/// 不是错误：那是 [`UpdateVerdict::NeedsDownload`]。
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

/// [`decide_update`] 中纯函数的一半：从校验报告得出判定。
///
/// `Missing` 和 `SizeMismatch` 无需摘要——已知文件不是那个模型——而
/// `HashMismatch` 是唯一证明"即便长度匹配也必须重新下载"的判定。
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

/// [`decide_update`] 得出的结论。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateDecision {
    /// 问题所针对的文件。
    pub target_path: PathBuf,
    /// 判定结果。
    pub verdict: UpdateVerdict,
    /// 判定背后的校验结果；当文件缺失且未计算哈希时为 `None`。
    pub report: Option<ModelFileReport>,
    /// `<target>.part` 中已被续传保留下来的字节数。
    pub partial_bytes: u64,
    /// 作出该判定所依据的期望值，保留下来以便调用方把同一个传给
    /// [`ModelFetcher::fetch`]。
    pub expected: ExpectedModelFile,
}

impl UpdateDecision {
    /// 该判定的稳定 wire code。
    pub fn wire_code(&self) -> &'static str {
        self.verdict.wire_code()
    }

    /// 是否需要下载（即除 [`UpdateVerdict::UpToDate`] 之外的任何判定）。
    pub fn needs_download(&self) -> bool {
        self.verdict.needs_download()
    }
}

/// [`decide_update`] 可以给出的四种答案。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateVerdict {
    /// 本地文件已与清单一致。
    UpToDate,
    /// 没有本地文件。
    NeedsDownload,
    /// 本地文件长度不对。
    SizeMismatchRedownload {
        /// 清单要求的长度。
        expected_bytes: u64,
        /// 文件实际具有的长度。
        actual_bytes: u64,
    },
    /// 本地文件长度正确但内容不对。
    HashMismatchRedownload {
        /// 清单要求的摘要。
        expected_sha256: String,
        /// 文件实际具有的摘要。
        actual_sha256: String,
    },
}

impl UpdateVerdict {
    /// 该判定的稳定 wire code。
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::UpToDate => CODE_UP_TO_DATE,
            Self::NeedsDownload => CODE_NEEDS_DOWNLOAD,
            Self::SizeMismatchRedownload { .. } => CODE_SIZE_MISMATCH_REDOWNLOAD,
            Self::HashMismatchRedownload { .. } => CODE_HASH_MISMATCH_REDOWNLOAD,
        }
    }

    /// 该判定是否要求下载。
    pub fn needs_download(&self) -> bool {
        !matches!(self, Self::UpToDate)
    }
}

/// 为什么一个 `206 Partial Content` 回答被拒绝。
///
/// [`FetchError::BadContentRange`] 只是一个 wire code（`bad_content_range`），
/// 但各种成因并不可互换：多段响应体是本客户端无法拼装的镜像，错误的起点是一次
/// 与其他文件发生竞争的续传，未满足的区间意味着源不再拥有那些字节，不一致的总量
/// 意味着源提供的大小与清单承诺的不同。想要做出反应——重试、重启、告知用户清单已
/// 过时——的调用方需要能把这些成因区分开，而不必从消息里读英文，因此这次拒绝携带
/// 了这样一个判别子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PartialContentProblem {
    /// 收到的 `206` 对应的请求根本不带 `Range` 头，所以响应体不是任何东西的续写。
    NoRangeRequested,
    /// 这个 `206` 不带 `Content-Range` 头，因此无从核对响应体。
    MissingHeader,
    /// 回答是 `multipart/byteranges`：一个响应体里含多个区间，本客户端拒绝拼装，
    /// 而不是错误地拼装。
    MultipartBody,
    /// 头里写的是 `bytes */total`——源没有这样的区间可给。
    UnsatisfiedRange,
    /// 头不是 `bytes <start>-<end>/<total>` 的形式。
    MalformedHeader,
    /// 响应体的起点不是 `.part` 文件的末尾。
    WrongStart,
    /// 头里的总量不是期望值所要求的大小。
    TotalDisagrees,
}

/// 一次拉取或一次更新判定为何失败。
///
/// 一个封闭集合：[`Self::wire_code`] 把每个变体映射到一个稳定的 `&'static str`，
/// 而那两个包装另一模块答案的变体（[`Self::Integrity`]、
/// [`Self::VerificationFailed`]）复用该模块的代码，而不是为同一个事实另造一套词汇。
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FetchError {
    /// 该 url 无法解析为一个绝对 url。
    #[error("bad model url {url}: {detail}")]
    InvalidUrl {
        /// 原样给出的 url。
        url: String,
        /// 它哪里不对。
        detail: String,
    },
    /// 该 url 格式正确，但不是 `http`/`https` url。
    #[error("model url {url} uses scheme {scheme:?}, but only http and https are fetched")]
    UnsupportedScheme {
        /// 原样给出的 url。
        url: String,
        /// 检测到的 scheme，已转为小写。
        scheme: String,
    },
    /// 请求下载时没有同时给出大小和摘要。
    #[error(
        "{target} was asked to be downloaded without {detail}; a download must name both the size \
         and the sha256, because otherwise a truncation or a corrupted byte cannot be detected"
    )]
    ExpectationIncomplete {
        /// 下载所针对的目标。
        target: PathBuf,
        /// 缺少的是期望值的哪一半。
        detail: &'static str,
    },
    /// 无法构建 HTTP 客户端。
    #[error("could not build the http client for model downloads: {detail}")]
    ClientBuildFailed {
        /// 客户端库的抱怨。
        detail: String,
    },
    /// 无法回答一个完整性相关的问题。
    #[error(transparent)]
    Integrity(#[from] IntegrityError),
    /// 该卷没有足够空间容纳这次下载。
    #[error(
        "not enough space for the download into {}: {required} bytes are needed, {available} are \
         available (short by {short})",
        .0.target_dir.display(),
        required = .0.required_bytes,
        available = .0.available_bytes,
        short = .0.shortfall_bytes()
    )]
    InsufficientSpace(DiskSpaceReport),
    /// 请求在 HTTP 以下层面失败：DNS、连接、TLS、套接字被重置。
    #[error("the request for {url} failed after {received_bytes} bytes: {detail}")]
    TransportFailed {
        /// 所请求的 url。
        url: String,
        /// 响应体已到达多少。
        received_bytes: u64,
        /// 传输层的抱怨。
        detail: String,
    },
    /// 传输停滞的时间超过了停滞时限。
    #[error(
        "the download from {url} received nothing for {waited_ms} ms after {received_bytes} bytes, \
         so the connection was abandoned"
    )]
    Timeout {
        /// 所请求的 url。
        url: String,
        /// 已过期的停滞时限，单位为毫秒。
        waited_ms: u64,
        /// 响应体已到达多少。
        received_bytes: u64,
    },
    /// 调用方取消了传输。
    #[error("the download was cancelled after {downloaded_bytes} bytes")]
    Cancelled {
        /// 磁盘上的字节数，保留用于续传。
        downloaded_bytes: u64,
    },
    /// 传输在响应体结束前就达到了字节预算。
    #[error(
        "the download stopped at its byte budget of {cap_bytes} bytes after \
         {downloaded_bytes} bytes were written"
    )]
    ByteCapExceeded {
        /// 被触及的预算。
        cap_bytes: u64,
        /// 磁盘上的字节数，保留用于续传。
        downloaded_bytes: u64,
    },
    /// 连接在声明的主体长度到达前就结束了。
    #[error(
        "the connection to the model source ended after {received_bytes} of {expected_bytes} bytes: \
         {detail}"
    )]
    Truncated {
        /// 文件必须具备的大小。
        expected_bytes: u64,
        /// 实际到达了多少。
        received_bytes: u64,
        /// 传输层的抱怨。
        detail: String,
    },
    /// 服务器返回的状态不可能是一个模型的响应体。
    #[error("the model source answered HTTP {status} for {url}")]
    HttpStatus {
        /// 状态码。
        status: u16,
        /// 所请求的 url。
        url: String,
    },
    /// 一个 `206` 的 `Content-Range` 与所请求的续传不符。
    ///
    /// `problem` 字段说明它是以哪种方式失败的；该变体永远不会为 `200` 产生
    /// （那是重启，而不是区间），也永远不会为一次会让重组后的文件产生歧义的拒绝
    /// 而产生。
    #[error("the model source answered 206 for {url} with Content-Range {header:?}: {detail}")]
    BadContentRange {
        /// 所请求的 url。
        url: String,
        /// 收到的头原文；若缺失则为空字符串。
        header: String,
        /// 这是哪一种不可用的回答。
        problem: PartialContentProblem,
        /// 为何被拒绝，用一句话供日志或 UI 使用。
        detail: String,
    },
    /// 完成的文件未通过校验。
    #[error(
        "the downloaded file {} did not verify ({}); the .part file was deleted and the previously \
         installed model is untouched",
        .0.path.display(),
        .0.wire_code()
    )]
    VerificationFailed(Box<ModelFileReport>),
    /// 一次本地文件操作失败。
    #[error("could not {action} at {}: {source}", path.display())]
    IoFailed {
        /// 涉及的路径。
        path: PathBuf,
        /// 当时正尝试做什么。
        action: &'static str,
        /// 操作系统的抱怨。
        #[source]
        source: io::Error,
    },
    /// 已通过校验的 `.part` 无法移动到目标上。
    #[error(
        "could not move the verified file from {} to {}: {source}",
        from.display(),
        to.display()
    )]
    RenameFailed {
        /// 已通过校验的 `.part` 文件。
        from: PathBuf,
        /// 它本该变成的路径。
        to: PathBuf,
        /// 操作系统的抱怨。
        #[source]
        source: io::Error,
    },
}

impl FetchError {
    /// 该失败的稳定 wire code。
    ///
    /// 属于本 crate 契约的一部分，由测试钉死：`app-api` 把它们映射到诊断码，
    /// 因此重命名其中一个是破坏性变更。两个被包装的情形委托给拥有该词汇的模块。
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

    /// `<target>.part` 是否仍在磁盘上、且仍是一个有效前缀。
    ///
    /// 只有当这次失败丢弃或作废了字节时才为假：一次失败的校验会删除 `.part`，因为
    /// 损坏的前缀会悄悄毒害之后每一次续传；而一个比期望文件还长的 `.part` 会在传输
    /// 开始前被删除。除此之外没有任何情况会删除它，因此被取消、停滞或截断的下载都能
    /// 廉价地重试，而被拒绝的 url 会让任何更早的 `.part` 保持原样。
    pub fn keeps_partial_file(&self) -> bool {
        !matches!(self, Self::VerificationFailed(_))
    }
}

/// 针对 `target` 的传输所使用的 `.part` 路径。
///
/// 后缀是追加到整个文件名上的（`model.gguf` → `model.gguf.part`），而不是替换
/// 扩展名，因此两个仅扩展名不同的模型不会在同一个 `.part` 文件上相撞。
pub fn part_path(target: &Path) -> PathBuf {
    let mut text = target.as_os_str().to_os_string();
    text.push(PART_SUFFIX);
    PathBuf::from(text)
}

/// 检查 `url` 是一个带主机的绝对 `http://` 或 `https://` url。
///
/// 之所以公开，是因为 UI 在提供下载按钮之前想要同一个答案：一次十秒后才因为源是
/// `ftp://…` 而失败的"下载"，体验比一个被拒绝的输入框更糟。
///
/// # 错误
///
/// 当 url 为空、非绝对、含空白或没有主机时返回 [`FetchError::InvalidUrl`]；
/// 对除 `http`/`https` 之外的任何 scheme 返回 [`FetchError::UnsupportedScheme`]。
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
    // `host:port`、`[v6]` 或 `host`——这三种情况下，可选端口之前的那部分都必须
    // 非空。（完整解析是 `reqwest` 的差事；这里只是让调用方能在下载开始前就拒绝
    // 某个输入框的检查。）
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

/// 要求期望值的两半都存在，并以规范化后的形式返回它们。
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

/// 下载到 `target` 所写入的目录。
fn working_directory(target: &Path) -> PathBuf {
    match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// 已安装文件的校验报告；当没有安装任何东西时为 `None`。
fn installed_report(
    target: &Path,
    expected: &ExpectedModelFile,
) -> Result<Option<ModelFileReport>, FetchError> {
    let report = verify_model_file(target, expected).map_err(|error| match error {
        // "那里没有文件"是安装之前的正常状态；其余每一种完整性失败
        // （一个目录、一个无法读取的文件）都是真实的。
        IntegrityError::ReadFailed { .. } => FetchError::Integrity(error),
        other => FetchError::Integrity(other),
    })?;
    if report.is_ok() {
        return Ok(Some(report));
    }
    Ok(None)
}

/// `.part` 文件的长度；没有时返回 `0`。
fn part_length(part: &Path) -> u64 {
    match fs::metadata(part) {
        Ok(metadata) if metadata.is_file() => metadata.len(),
        _ => 0,
    }
}

/// `<target>.part` 中一次续传可能保留的字节数。
fn partial_length(target: &Path, expected: &ExpectedModelFile) -> u64 {
    let length = part_length(&part_path(target));
    match expected.size_bytes {
        // 比目标文件还长的 part 不可能是它的前缀。
        Some(size_bytes) if length > size_bytes => 0,
        _ => length,
    }
}

/// 若 `.part` 文件存在则删除它。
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

/// 打开 `.part` 文件用于写入；从零重新开始时截断它。
fn open_part(part: &Path, truncate: bool) -> Result<File, FetchError> {
    let mut options = OpenOptions::new();
    options.write(true).create(true);
    if truncate {
        options.truncate(true);
    } else {
        // 用追加而非定位：即便中途有别的什么往里面追加过，文件也必须恰好是收到的字节。
        options.append(true);
    }
    options.open(part).map_err(|source| FetchError::IoFailed {
        path: part.to_path_buf(),
        action: "open the .part file for writing",
        source,
    })
}

/// 把已通过校验的 `.part` 重命名到目标上。
///
/// 在 Windows 上 `std::fs::rename` 会替换已有文件（即
/// `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)`），因此常见情况只需一次调用。
/// 当替换被拒绝时——旧模型正被打开、或为只读——回退方案是先删除再重命名；若第二步
/// 失败，旧文件会丢失，这正是它只是回退方案而非默认方案的原因。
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

/// `Content-Range` 头的文本形式；若存在且可读则返回。
fn content_range_header(response: &reqwest::blocking::Response) -> Option<String> {
    response
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

/// 响应体是否为 `multipart/byteranges`，本客户端会拒绝这种。
///
/// 仅凭媒体类型识别。一个 multipart `206` 为每个分段携带一个 `Content-Range`，
/// 而没有单个文件级的区间，因此把它当作 `.part` 文件的续写就会把一行分隔边界写进
/// 模型里。本客户端从不请求多个区间，这使得一个 multipart 回答成了对一个从未发出的
/// 请求的回复。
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

/// 一个解析后的 `Content-Range` 头。
#[derive(Debug)]
struct ParsedContentRange {
    /// 响应体的第一个字节，作为文件偏移量。
    start: u64,
    /// 响应体的最后一个字节，含端点。
    end: u64,
    /// 完整文件的大小；当头里写的是 `*` 时为 `None`。
    total: Option<u64>,
}

/// 解析 `bytes <start>-<end>/<total|*>`。
///
/// 区间单位按不区分大小写匹配，因为 RFC 9110 规定区间单位不区分大小写：一个回答
/// `Bytes 0-9/10` 的镜像并未损坏，拒绝它会把一个合法源变成一次失败的下载。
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
    // `bytes */total` 是源表示"没有这样的区间"的方式：没有 `start-end` 可读，
    // 而后面跟着的任何响应体都不是那个文件。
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

/// 校验一个 `206` 恰好从 `.part` 结束处续写。
///
/// 每个分支都只拒绝，绝不修补。一个追加到错误偏移处的响应体，或取自另一尺寸文件的
/// 响应体，会得到一个通过了长度检查却校验失败的文件——而且是在写了两遍几吉字节之后。
/// 这些检查从"没有东西可以核对响应体"一直到"数字对不上"：
///
/// 1. 在查看头之前先拒绝 multipart 响应体；
/// 2. 拒绝缺少头的响应（一个没有头的 `206` 没有锚点）；
/// 3. 把 `bytes */total` 作为未满足的区间拒绝；
/// 4. 拒绝格式错误的头，而不是只读一半；
/// 5. 拒绝起点不是 `.part` 末尾的回答；
/// 6. 拒绝总量不等于期望大小的回答；对于 `*` 总量，其结束偏移已证明源文件更长时
///    也拒绝。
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
    // 总量为 `*` 时头没有指明大小，因此结束偏移是判断源认为文件多大的唯一证据。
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

/// 对请求级的 `reqwest` 错误进行分类。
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

/// 响应体读取产生的 `io::Error` 是否为 `reqwest` 的停滞时限所致。
///
/// 阻塞客户端会挂起调用线程，并以一个包着 `reqwest::Error` 的 `io::Error` 报告超时，
/// 其 `is_timeout` 会沿 source 链查找内部标记。同时检查错误种类，是为了在万一浮现
/// 套接字层面的时限时也能覆盖到。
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
        // 发送量超过总量的服务器不能报告成 300 %。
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
        // 这些数值就是契约：`app-api` 把字符串映射到诊断码，因此重命名是破坏性
        // 变更，而不是重构。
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
        // 被拒绝的请求或一个坏状态码不会删除早先尝试留下的东西：前缀仍是一个有效的
        // 续传点。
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
        // (头, 起点, 终点, 总量)
        let table = [
            ("bytes 0-0/1", 0, 0, Some(1)),
            // RFC 9110 规定区间单位不区分大小写，因此这是来自一个把它拼成 "Bytes"
            // 的镜像的合法回答。
            ("Bytes 5000-9999/10000", 5_000, 9_999, Some(10_000)),
            // `*` 表示源不愿说明文件有多大。
            ("bytes 5-9/*", 5, 9, None),
            // 单位与区间之间的多余空白是被容忍的。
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
            // 终点在起点之前：两个偏移量，零字节。
            ("bytes 5-4/10", MalformedHeader),
            // 终点超过了同一个头所声明的大小。
            ("bytes 0-9/5", MalformedHeader),
            // 这个被赋予的形态：一个没有该区间可给的源，并不等于一个区间从字节零
            // 开始的源。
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
