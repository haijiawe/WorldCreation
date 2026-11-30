//! `.wcdiag` 诊断包（CAP-114 剩余部分）。
//!
//! 诊断包是用户随缺陷报告附上的东西：计数器、最近的
//! 错误环、一份进程采样、应用版本、平台以及开关状态。它
//! 是**本地证据**，因此必须可以安全交付：所有文本内容都会经过
//! [`Redactor`] 处理，成品文档还会再清洗一次并重新解析，
//! 以证明清洗没有破坏它。
//!
//! # 布局
//!
//! ```text
//! <destination>.wcdiag/
//! ├── diagnostics.json   # the payload described by `DiagnosticsReport`
//! └── manifest.json      # per-file sha256 + a hash binding this manifest's own `files[]`
//! ```
//!
//! 清单**没有时间戳、没有 tick、没有 world id**——与
//! `.wcexport` 家族做出的决定相同：包必须能从其输入逐字节复现，因此
//! 无论导出两次还是移动文件，都不会改变它的身份。
//!
//! 写入复用导出暂存路径（`export::write_artifact`）：一个同级暂存
//! 目录先填 payload、最后填 `manifest.json`，然后重命名到位，因此
//! 以 `.wcdiag` 命名的目录总是完整的。

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::ApiError;
use crate::export::{audit_error, hash, manifest, paths};

use super::errors::{RecentErrorDto, recent_errors};
use super::metrics::{MetricCount, global as global_metrics};
use super::ops::snapshot as operations_snapshot;
use super::redact::{RedactionReport, Redactor};
use super::sample::{ProcessSample, sample_session};
use super::switch;

/// 包布局的版本（这两个文件及其含义）。
pub const PACKAGE_SCHEMA_VERSION: u32 = 1;

/// 包内 `diagnostics.json` 文档的版本。
pub const DIAGNOSTICS_SCHEMA_VERSION: u32 = 1;

/// 诊断包的 `package_kind`。
pub const PACKAGE_KIND: &str = "diagnostics";

/// payload 文件名。
pub const DIAGNOSTICS_FILE: &str = "diagnostics.json";

/// 清单文件名（与导出家族共用）。
pub const MANIFEST_FILE: &str = "manifest.json";

/// 诊断包目录携带的后缀。
pub const PACKAGE_SUFFIX: &str = ".wcdiag";

/// 计算 `content_hash` 所依据文本的前缀。
///
/// 有意与 `wcexport/1` 区分：一个家族的哈希绝不能通过另一个家族的校验，
/// 否则在包种类之间拷贝的清单就不会被发现。
const CONTENT_HASH_PREFIX: &str = "wcdiag/1";

/// 拒绝原因：目标已存在。
pub const REASON_DESTINATION_EXISTS: &str = "destination-exists";

/// 拒绝原因：`diagnostics.enabled` 为 false。
pub const REASON_DISABLED: &str = "diagnostics-disabled";

/// [`export_diagnostics`] 可能用以拒绝的每个原因，外加它从导出家族
/// 复用的五个路径安全原因。
///
/// 这五个路径安全字符串不在这里重复拼写：它们来自
/// [`paths::RejectReason::as_str`]，因此那里的重命名会让这个列表失败，
/// 而不是悄悄分叉出两套词汇。
pub fn package_reasons() -> [&'static str; 7] {
    [
        paths::RejectReason::CaseCollision.as_str(),
        REASON_DESTINATION_EXISTS,
        REASON_DISABLED,
        paths::RejectReason::NotADirectory.as_str(),
        paths::RejectReason::PathEscape.as_str(),
        paths::RejectReason::Symlink.as_str(),
        paths::RejectReason::TooLarge.as_str(),
    ]
}

/// 写入包中的版本字符串。
pub fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// payload 的 `redaction` 块。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RedactionSummary {
    /// 整个文档中替换了多少处文本片段。
    pub applied: u64,
    /// 触发了哪些规则，按应用顺序、已去重。
    pub rules: Vec<String>,
}

/// `.wcdiag` 包的 payload：维护者了解进程当时在做什么所需的全部信息，
/// 且不含用户输入的任何内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticsReport {
    /// 本文档的布局版本。
    pub schema_version: u32,
    /// 恒为 [`PACKAGE_KIND`]。
    pub package_kind: String,
    /// 生成该包的应用版本。
    pub app_version: String,
    /// 计数器、错误环和采样的传输版本。
    pub diagnostics_schema_version: u32,
    /// 构建报告时计数是否开启。
    pub enabled: bool,
    /// 来自进程采样的平台字符串。
    pub platform: String,
    /// 恰好 [`super::metrics::Metric::ALL`] 行，按名称排序。
    pub metrics: Vec<MetricCount>,
    /// 恰好 [`super::ops::DiagnosticsOp::ALL`] 行，按名称排序。
    pub operations: Vec<MetricCount>,
    /// 一份时间点进程采样。
    pub sample: ProcessSample,
    /// 最近的错误环，最早的在前，最多 [`super::MAX_RECENT_ERRORS`] 行。
    pub errors: Vec<RecentErrorDto>,
    /// 本进程采集到的资源读数，最早的在前。
    ///
    /// 尚未采样任何内容时为空，这是诚实的答案，而不是编造的
    /// 零：说“没有读数”的支持粘贴仍指向采样器，而说
    /// “0 字节常驻”的则什么都指不出。
    pub resource_samples: Vec<super::sampling::Sample>,
    /// 清洗对本文档做了什么。
    pub redaction: RedactionSummary,
}

impl DiagnosticsReport {
    /// 按名称读取一个计数器值（来自任一区块）。
    pub fn counter(&self, name: &str) -> Option<&str> {
        self.metrics
            .iter()
            .chain(self.operations.iter())
            .find(|row| row.name == name)
            .map(|row| row.value.as_str())
    }
}

/// 包清单中记录的一个文件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageFile {
    /// 相对于包目录的路径。
    pub path: String,
    /// 文件字节的小写十六进制 SHA-256。
    pub sha256: String,
    /// 文件长度（字节）。
    pub bytes: u64,
}

/// `.wcdiag` 包的清单。
///
/// 有意不含时间：没有 `exported_at`、没有 `exported_at_tick`、没有主机名。两个
/// 由相同输入构建的包会如出一辙地描述自身。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageManifest {
    /// 清单的布局版本。
    pub schema_version: u32,
    /// 恒为 [`PACKAGE_KIND`]。
    pub package_kind: String,
    /// 生成该包的应用版本。
    pub app_version: String,
    /// payload 文档的传输版本。
    pub diagnostics_schema_version: u32,
    /// 绑定本清单自身 `files[]` 的 SHA-256。
    pub content_hash: String,
    /// payload 文件，按路径排序（绝不包括清单自身）。
    pub files: Vec<PackageFile>,
}

impl PackageManifest {
    /// 构建清单并计算其 `content_hash`。
    pub fn new(
        package_kind: &str,
        app_version: &str,
        diagnostics_schema_version: u32,
        files: Vec<PackageFile>,
    ) -> Self {
        let content_hash = Self::compute_content_hash(
            package_kind,
            app_version,
            diagnostics_schema_version,
            &files,
        );
        Self {
            schema_version: PACKAGE_SCHEMA_VERSION,
            package_kind: package_kind.to_owned(),
            app_version: app_version.to_owned(),
            diagnostics_schema_version,
            content_hash,
            files,
        }
    }

    /// 对包的身份做哈希：种类、版本、payload schema 以及每个文件。
    ///
    /// 各行按路径排序，因此文件顺序无法改变哈希，而前导前缀
    /// 使本家族与 `wcexport/1` 保持区分。
    pub fn compute_content_hash(
        package_kind: &str,
        app_version: &str,
        diagnostics_schema_version: u32,
        files: &[PackageFile],
    ) -> String {
        let mut text = String::from(CONTENT_HASH_PREFIX);
        text.push('\n');
        text.push_str(package_kind);
        text.push('\n');
        text.push_str(app_version);
        text.push('\n');
        text.push_str(&diagnostics_schema_version.to_string());
        text.push('\n');

        let mut sorted: Vec<&PackageFile> = files.iter().collect();
        sorted.sort_by(|left, right| left.path.cmp(&right.path));
        for file in sorted {
            text.push_str(&file.path);
            text.push('\t');
            text.push_str(&file.sha256);
            text.push('\t');
            text.push_str(&file.bytes.to_string());
            text.push('\n');
        }
        crate::sha256_hex(text.as_bytes())
    }

    /// 本清单*应当*携带的哈希，由它自身的字段重新计算。
    pub fn expected_content_hash(&self) -> String {
        Self::compute_content_hash(
            &self.package_kind,
            &self.app_version,
            self.diagnostics_schema_version,
            &self.files,
        )
    }

    /// 将清单序列化为带结尾换行的美化 JSON。
    pub fn to_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// 解析并校验清单。
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let document: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("manifest.json does not parse: {error}"))?;
        document.validate()?;
        Ok(document)
    }

    /// 检查清单可被采信前必须满足的不变量。
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != PACKAGE_SCHEMA_VERSION {
            return Err(format!(
                "manifest.json has unsupported schema_version {} (this build writes {PACKAGE_SCHEMA_VERSION})",
                self.schema_version
            ));
        }
        if self.package_kind != PACKAGE_KIND {
            return Err(format!(
                "manifest.json package_kind {:?} is not {PACKAGE_KIND:?}",
                self.package_kind
            ));
        }
        if self.diagnostics_schema_version != DIAGNOSTICS_SCHEMA_VERSION {
            return Err(format!(
                "manifest.json has unsupported diagnostics_schema_version {}",
                self.diagnostics_schema_version
            ));
        }
        if self.files.is_empty() {
            return Err("manifest.json lists no files".to_owned());
        }
        if !manifest::is_lower_hex(&self.content_hash, 64) {
            return Err("manifest.json content_hash is not 64 lowercase hex digits".to_owned());
        }
        if self.expected_content_hash() != self.content_hash {
            return Err("manifest.json content_hash does not match its own files[]".to_owned());
        }
        for file in &self.files {
            if file.path == MANIFEST_FILE {
                return Err("manifest.json must not list itself in files[]".to_owned());
            }
            paths::validate_relative(&file.path).map_err(|rejection| {
                format!("manifest.json lists {:?}: {rejection:?}", file.path)
            })?;
            if !manifest::is_lower_hex(&file.sha256, 64) {
                return Err(format!(
                    "manifest.json entry {:?} has a malformed sha256",
                    file.path
                ));
            }
        }
        Ok(())
    }
}

/// 一次导出产生的结果，供宿主与面板使用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticsExportReport {
    /// 清单的布局版本。
    pub schema_version: u32,
    /// 恒为 [`PACKAGE_KIND`]。
    pub package_kind: String,
    /// 写入包中的应用版本。
    pub app_version: String,
    /// 成品包的目录，按宿主书写的原样。
    pub directory: String,
    /// 来自清单的 `content_hash`。
    pub content_hash: String,
    /// 包目录中的文件，包含 `manifest.json`。
    pub file_count: u32,
    /// 这些文件的总字节数，以十进制字符串表示。
    pub bytes_written: String,
    /// 构建包时计数是否开启。
    pub enabled: bool,
    /// 清洗替换了多少处文本片段。
    pub redactions: u64,
    /// 生成该包的那次调用的关联 id。
    pub correlation_id: String,
}

/// 一次清洗过程的累计总量。
#[derive(Debug, Default)]
struct RedactionTally {
    applied: u64,
    rules: Vec<&'static str>,
}

/// **唯一的清洗收口点。**
///
/// payload 和成品文档的每个文本字段都经过这里。只留这一个
/// 函数，就让“包已清洗”只需在一行处保证，而不必依赖十五个
/// 可能各自被遗忘的调用点。
fn scrub(redactor: &Redactor, text: &str, tally: &mut RedactionTally) -> String {
    let (scrubbed, report) = redactor.redact(text);
    tally.absorb(&report);
    scrubbed
}

impl RedactionTally {
    fn absorb(&mut self, report: &RedactionReport) {
        self.applied = self.applied.saturating_add(report.applied);
        for rule in &report.rules {
            if !self.rules.contains(rule) {
                self.rules.push(rule);
            }
        }
    }

    fn summary(&self) -> RedactionSummary {
        RedactionSummary {
            applied: self.applied,
            rules: self.rules.iter().map(|rule| (*rule).to_owned()).collect(),
        }
    }
}

/// 从进程级状态构建报告，使用环境提供的清洗器。
pub fn build_report() -> DiagnosticsReport {
    build_report_with(app_version(), &Redactor::from_environment())
}

/// 构建报告，由调用方提供版本和清洗器。
///
/// 清洗器作为参数传入，因为包过滤器必须能在不依赖
/// 机器真实 profile 路径的情况下被测试。
pub fn build_report_with(version: &str, redactor: &Redactor) -> DiagnosticsReport {
    let mut tally = RedactionTally::default();
    let sample = sample_session();
    // 每份报告取一次资源读数，就在这里取，而不是用定时器：一个永远
    // 采样的后台线程是没人要求的进程活动，而支持粘贴只需要
    // 用户使用应用期间存在的那段窗口。构建报告本身就是采样点，
    // 因此包中的数字就是被请求那一刻的数字。
    let _ = super::sampling::record_sample();

    let mut report = DiagnosticsReport {
        schema_version: DIAGNOSTICS_SCHEMA_VERSION,
        package_kind: PACKAGE_KIND.to_owned(),
        app_version: version.to_owned(),
        diagnostics_schema_version: DIAGNOSTICS_SCHEMA_VERSION,
        enabled: switch::enabled(),
        platform: sample.platform.clone(),
        metrics: global_metrics().snapshot().metrics,
        operations: operations_snapshot().operations,
        sample,
        errors: recent_errors(),
        resource_samples: super::sampling::recent_samples(),
        redaction: RedactionSummary::default(),
    };

    scrub_report(&mut report, redactor, &mut tally);
    report.redaction = tally.summary();
    report
}

/// 通过 [`scrub`] 清洗报告的每个自由文本字段。
fn scrub_report(report: &mut DiagnosticsReport, redactor: &Redactor, tally: &mut RedactionTally) {
    report.package_kind = scrub(redactor, &report.package_kind, tally);
    report.app_version = scrub(redactor, &report.app_version, tally);
    scrub_sample(&mut report.sample, redactor, tally);

    for row in report
        .metrics
        .iter_mut()
        .chain(report.operations.iter_mut())
    {
        row.name = scrub(redactor, &row.name, tally);
        row.value = scrub(redactor, &row.value, tally);
    }
    for error in &mut report.errors {
        error.code = scrub(redactor, &error.code, tally);
        error.correlation_id = scrub(redactor, &error.correlation_id, tally);
        error.source = scrub(redactor, &error.source, tally);
        error.message = scrub(redactor, &error.message, tally);
    }
}

fn scrub_sample(sample: &mut ProcessSample, redactor: &Redactor, tally: &mut RedactionTally) {
    sample.platform = scrub(redactor, &sample.platform, tally);
    for field in [
        &mut sample.rss_bytes,
        &mut sample.handle_count,
        &mut sample.thread_count,
        &mut sample.cpu_time_ms,
        &mut sample.cpu_percent_milli,
        &mut sample.unavailable_reason,
    ]
    .into_iter()
    .flatten()
    {
        *field = scrub(redactor, field, tally);
    }
}

/// 将报告序列化为写入 `diagnostics.json` 的字节。
///
/// 成品文档还会作为**字节**再清洗一次并重新解析，因此即使字段级
/// 处理漏掉了什么，磁盘上的文件也是已清洗的，而破坏 JSON 的清洗
/// 会在这里被捕获，而不是由用户捕获。
fn payload_bytes(
    report: &DiagnosticsReport,
    redactor: &Redactor,
    correlation_id: &str,
) -> Result<Vec<u8>, ApiError> {
    let mut bytes = serde_json::to_vec_pretty(report).map_err(|error| {
        ApiError::internal(
            format!("cannot serialize the diagnostics report: {error}"),
            correlation_id,
        )
    })?;
    let text = String::from_utf8(bytes).map_err(|error| {
        ApiError::internal(
            format!("the serialized diagnostics report is not UTF-8: {error}"),
            correlation_id,
        )
    })?;

    let mut tally = RedactionTally::default();
    let mut scrubbed = scrub(redactor, &text, &mut tally);
    // 结尾一个换行，和清单一样：包中的文本文件应该像文本文件那样结尾，
    // 而且这个额外字节位于所有 JSON token 之外，因此不会被清洗。
    if !scrubbed.ends_with('\n') {
        scrubbed.push('\n');
    }
    bytes = scrubbed.into_bytes();

    // 重新解析是证明字节级清洗只替换了字符串*内部*文本的依据。
    serde_json::from_slice::<DiagnosticsReport>(&bytes).map_err(|error| {
        ApiError::internal(
            format!("the redacted diagnostics report no longer parses as JSON: {error}"),
            correlation_id,
        )
    })?;
    Ok(bytes)
}

/// 为某个封闭原因码构建拒绝错误。
fn reason_error(reason: &str, message: String, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(message, correlation_id).with_details(json!({ "reason": reason }))
}

/// 拒绝已存在、是符号链接、或不在真实目录内的目标。
fn check_destination(destination: &Path, correlation_id: &str) -> Result<(), ApiError> {
    match fs::symlink_metadata(destination) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                Err(reason_error(
                    paths::RejectReason::Symlink.as_str(),
                    format!(
                        "diagnostics package destination {} is a symbolic link; refusing to write through it",
                        destination.display()
                    ),
                    correlation_id,
                ))
            } else {
                Err(reason_error(
                    REASON_DESTINATION_EXISTS,
                    format!(
                        "diagnostics package destination {} already exists; delete it before exporting",
                        destination.display()
                    ),
                    correlation_id,
                ))
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = destination
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .ok_or_else(|| {
                    reason_error(
                        paths::RejectReason::NotADirectory.as_str(),
                        format!(
                            "diagnostics package destination {} is not a path inside a directory",
                            destination.display()
                        ),
                        correlation_id,
                    )
                })?;
            if !parent.is_dir() {
                return Err(reason_error(
                    paths::RejectReason::NotADirectory.as_str(),
                    format!(
                        "diagnostics package parent {} is not an existing directory",
                        parent.display()
                    ),
                    correlation_id,
                ));
            }
            Ok(())
        }
        Err(error) => Err(ApiError::internal(
            format!(
                "cannot inspect the diagnostics package destination {}: {error}",
                destination.display()
            ),
            correlation_id,
        )),
    }
}

/// 校验将要写入的文件名和大小。
fn check_payload(payload: &[(&str, &[u8])], correlation_id: &str) -> Result<(), ApiError> {
    let names: Vec<&str> = payload.iter().map(|(name, _)| *name).collect();
    for name in &names {
        paths::validate_relative(name).map_err(|rejection| {
            audit_error(
                paths::Audit::Rejected(rejection),
                "diagnostics package",
                correlation_id,
            )
        })?;
    }
    paths::check_case_collisions(names.iter().copied()).map_err(|rejection| {
        audit_error(
            paths::Audit::Rejected(rejection),
            "diagnostics package",
            correlation_id,
        )
    })?;

    let mut total: u64 = 0;
    for (name, bytes) in payload {
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        paths::check_file_size(name, length).map_err(|rejection| {
            audit_error(
                paths::Audit::Rejected(rejection),
                "diagnostics package",
                correlation_id,
            )
        })?;
        total = total.saturating_add(length);
    }
    paths::check_total_size(total).map_err(|rejection| {
        audit_error(
            paths::Audit::Rejected(rejection),
            "diagnostics package",
            correlation_id,
        )
    })?;
    Ok(())
}

/// 将诊断包导出到 `destination`，使用环境提供的清洗器。
///
/// `destination` 按约定须以 `.wcdiag` 结尾，但这并非强制：名字由宿主决定，
/// 而一个写 `foo.wcdiag` 和一个写 `foo` 的调用方会得到相同的字节。
///
/// # 错误
///
/// - [`crate::error::ErrorCode::InvalidArgument`]，其 `details.reason` 为
///   [`package_reasons`] 之一，当诊断被禁用、目标存在、或包
///   未通过路径安全检查时；
/// - [`crate::error::ErrorCode::Internal`]，当写入或自校验失败时。
pub fn export_diagnostics(
    destination: &Path,
    correlation_id: &str,
) -> Result<DiagnosticsExportReport, ApiError> {
    export_diagnostics_with(
        destination,
        app_version(),
        correlation_id,
        &Redactor::from_environment(),
    )
}

/// 以显式版本和清洗器导出诊断包。
pub fn export_diagnostics_with(
    destination: &Path,
    version: &str,
    correlation_id: &str,
    redactor: &Redactor,
) -> Result<DiagnosticsExportReport, ApiError> {
    if !switch::enabled() {
        return Err(reason_error(
            REASON_DISABLED,
            "diagnostics are disabled (diagnostics.enabled = false); nothing was exported"
                .to_owned(),
            correlation_id,
        ));
    }

    check_destination(destination, correlation_id)?;

    let report = build_report_with(version, redactor);
    let payload_bytes = payload_bytes(&report, redactor, correlation_id)?;
    let payload: [(&str, &[u8]); 1] = [(DIAGNOSTICS_FILE, payload_bytes.as_slice())];
    check_payload(&payload, correlation_id)?;

    let files = vec![PackageFile {
        path: DIAGNOSTICS_FILE.to_owned(),
        sha256: crate::sha256_hex(&payload_bytes),
        bytes: u64::try_from(payload_bytes.len()).unwrap_or(u64::MAX),
    }];
    let manifest = PackageManifest::new(PACKAGE_KIND, version, DIAGNOSTICS_SCHEMA_VERSION, files);
    let manifest_bytes = manifest.to_bytes().map_err(|error| {
        ApiError::internal(
            format!("cannot serialize the diagnostics manifest: {error}"),
            correlation_id,
        )
    })?;

    crate::export::write_artifact(destination, &payload, &manifest_bytes, correlation_id)?;
    verify_package(destination, correlation_id)?;

    let total = u64::try_from(payload_bytes.len())
        .unwrap_or(u64::MAX)
        .saturating_add(u64::try_from(manifest_bytes.len()).unwrap_or(u64::MAX));

    Ok(DiagnosticsExportReport {
        schema_version: PACKAGE_SCHEMA_VERSION,
        package_kind: PACKAGE_KIND.to_owned(),
        app_version: version.to_owned(),
        directory: destination.display().to_string(),
        content_hash: manifest.content_hash,
        file_count: 2,
        bytes_written: total.to_string(),
        enabled: report.enabled,
        redactions: report.redaction.applied,
        correlation_id: correlation_id.to_owned(),
    })
}

/// 重新读取成品包，并证明其清单准确描述了它。
fn verify_package(destination: &Path, correlation_id: &str) -> Result<(), ApiError> {
    let manifest_path = destination.join(MANIFEST_FILE);
    let bytes = fs::read(&manifest_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot re-read the written diagnostics manifest {}: {error}",
                manifest_path.display()
            ),
            correlation_id,
        )
    })?;
    let document = PackageManifest::parse(&bytes).map_err(|error| {
        ApiError::internal(
            format!("the written diagnostics package does not validate: {error}"),
            correlation_id,
        )
    })?;
    if !destination.join(DIAGNOSTICS_FILE).is_file() {
        return Err(ApiError::internal(
            format!(
                "the written diagnostics package is missing {}",
                DIAGNOSTICS_FILE
            ),
            correlation_id,
        ));
    }
    for entry in &document.files {
        let path = destination.join(&entry.path);
        let (digest, length) = hash::sha256_file_hex(&path).map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot verify the written diagnostics entry {}: {error}",
                    path.display()
                ),
                correlation_id,
            )
        })?;
        if digest != entry.sha256 || length != entry.bytes {
            return Err(ApiError::internal(
                format!(
                    "the written diagnostics entry {:?} does not match its manifest.json record ({length} bytes / {digest})",
                    entry.path
                ),
                correlation_id,
            ));
        }
    }
    Ok(())
}

/// 将写好的包读回为它的两个部分，供测试与支持工具使用。
pub fn read_package(destination: &Path) -> Result<(DiagnosticsReport, PackageManifest), String> {
    let manifest_bytes = fs::read(destination.join(MANIFEST_FILE))
        .map_err(|error| format!("cannot read manifest.json: {error}"))?;
    let manifest = PackageManifest::parse(&manifest_bytes)?;
    manifest.validate()?;
    // 清单必须描述磁盘上的字节，而不仅仅是它自身：用户寄来的包，
    // 只有当每个列出的摘要仍与其文件匹配时才可信。
    for file in &manifest.files {
        let path = destination.join(&file.path);
        let bytes =
            fs::read(&path).map_err(|error| format!("cannot read {}: {error}", file.path))?;
        let digest = crate::sha256_hex(&bytes);
        if digest != file.sha256 {
            return Err(format!(
                "{} does not match its manifest digest ({} != {})",
                file.path, digest, file.sha256
            ));
        }
        if bytes.len() as u64 != file.bytes {
            return Err(format!(
                "{} is {} bytes, the manifest says {}",
                file.path,
                bytes.len(),
                file.bytes
            ));
        }
    }
    let payload_bytes = fs::read(destination.join(DIAGNOSTICS_FILE))
        .map_err(|error| format!("cannot read {DIAGNOSTICS_FILE}: {error}"))?;
    let report: DiagnosticsReport = serde_json::from_slice(&payload_bytes)
        .map_err(|error| format!("{DIAGNOSTICS_FILE} does not parse: {error}"))?;
    if report.schema_version != DIAGNOSTICS_SCHEMA_VERSION {
        return Err(format!(
            "{DIAGNOSTICS_FILE} has unsupported schema_version {}",
            report.schema_version
        ));
    }
    Ok((report, manifest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, sha: char, bytes: u64) -> PackageFile {
        PackageFile {
            path: path.to_owned(),
            sha256: sha.to_string().repeat(64),
            bytes,
        }
    }

    #[test]
    fn the_reason_code_closed_set_is_exactly_the_frozen_list() {
        const EXPECTED: [&str; 7] = [
            "case-collision",
            "destination-exists",
            "diagnostics-disabled",
            "not-a-directory",
            "path-escape",
            "symlink",
            "too-large",
        ];
        assert_eq!(package_reasons(), EXPECTED);
        let mut sorted = EXPECTED;
        sorted.sort_unstable();
        assert_eq!(sorted, EXPECTED, "the reason set must stay sorted");
    }

    #[test]
    fn content_hash_is_a_pure_function_of_its_inputs() {
        let files = vec![file("diagnostics.json", 'a', 10)];
        let first = PackageManifest::compute_content_hash(PACKAGE_KIND, "0.1.0", 1, &files);
        let second = PackageManifest::compute_content_hash(PACKAGE_KIND, "0.1.0", 1, &files);
        assert_eq!(first, second);
        assert!(manifest::is_lower_hex(&first, 64));
        assert_ne!(
            first,
            PackageManifest::compute_content_hash(PACKAGE_KIND, "0.1.1", 1, &files)
        );
        assert_ne!(
            first,
            PackageManifest::compute_content_hash("world", "0.1.0", 1, &files)
        );
    }

    #[test]
    fn file_order_does_not_change_the_content_hash() {
        let forward = vec![file("a.json", 'a', 1), file("b.json", 'b', 2)];
        let mut backward = forward.clone();
        backward.reverse();
        assert_eq!(
            PackageManifest::compute_content_hash(PACKAGE_KIND, "0.1.0", 1, &forward),
            PackageManifest::compute_content_hash(PACKAGE_KIND, "0.1.0", 1, &backward)
        );
    }

    #[test]
    fn a_manifest_never_carries_a_timestamp_or_a_tick() {
        let manifest = PackageManifest::new(
            PACKAGE_KIND,
            "0.1.0",
            DIAGNOSTICS_SCHEMA_VERSION,
            vec![file(DIAGNOSTICS_FILE, 'c', 5)],
        );
        let text = String::from_utf8(manifest.to_bytes().expect("serialize")).expect("utf8");
        for forbidden in ["exported_at", "tick", "timestamp", "time", "created_at"] {
            assert!(!text.contains(forbidden), "{forbidden} found in {text}");
        }
        let keys: Vec<&str> = text
            .lines()
            .filter_map(|line| line.trim().strip_prefix("\""))
            .filter_map(|line| line.split('"').next())
            .collect();
        for key in keys {
            assert!(
                [
                    "schema_version",
                    "package_kind",
                    "app_version",
                    "diagnostics_schema_version",
                    "content_hash",
                    "files",
                    "path",
                    "sha256",
                    "bytes"
                ]
                .contains(&key),
                "unexpected manifest key {key}"
            );
        }
    }

    #[test]
    fn a_tampered_content_hash_is_rejected() {
        let mut manifest = PackageManifest::new(
            PACKAGE_KIND,
            "0.1.0",
            DIAGNOSTICS_SCHEMA_VERSION,
            vec![file(DIAGNOSTICS_FILE, 'd', 7)],
        );
        manifest.content_hash = "0".repeat(64);
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn a_manifest_listing_itself_is_rejected() {
        let manifest = PackageManifest::new(
            PACKAGE_KIND,
            "0.1.0",
            DIAGNOSTICS_SCHEMA_VERSION,
            vec![file(MANIFEST_FILE, 'e', 1)],
        );
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn a_report_reads_counters_from_both_blocks() {
        // 这些注册表是进程级的，且此二进制中的其他测试会向它们记录，
        // 因此本测试固定的是*形状*（两个区块都在，且为冻结顺序）而非
        // 具体值，后者由 `tests/diagnostics_production.rs` 按增量测量。
        let report = build_report_with("0.1.0", &Redactor::new());
        let metric_names: Vec<&str> = report.metrics.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(
            metric_names,
            super::super::Metric::ALL
                .iter()
                .map(|metric| metric.name())
                .collect::<Vec<_>>()
        );
        let operation_names: Vec<&str> = report
            .operations
            .iter()
            .map(|row| row.name.as_str())
            .collect();
        assert_eq!(
            operation_names,
            super::super::ops::DiagnosticsOp::ALL
                .iter()
                .map(|operation| operation.name())
                .collect::<Vec<_>>()
        );
        assert!(report.counter("projection.pages").is_some());
        assert!(report.counter("world.open").is_some());
        assert_eq!(report.counter("world.delete"), None);
    }

    #[test]
    fn a_report_is_redacted_end_to_end() {
        let redactor = Redactor::new().with_home("C:\\Users\\alice_dev");
        let report = build_report_with("0.1.0", &redactor);
        let bytes = payload_bytes(&report, &redactor, "corr").expect("serialize");
        let text = String::from_utf8(bytes).expect("utf8");
        assert!(!text.contains("alice_dev"));
        assert!(text.ends_with('\n'));
    }
}
