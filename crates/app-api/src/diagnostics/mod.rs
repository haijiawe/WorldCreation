//! 诊断：进程采样、计数器、近期错误环与 `.wcdiag` 包
//! （CAP-114 / CAP-115）。
//!
//! # 这里有什么，以及为什么它是一个模块
//!
//! 发布契约的三个冻结接缝在此汇合：
//!
//! * [`sample`]——§4.3：常驻内存集大小、句柄数、线程数与累计 CPU
//!   时间，加上显式的 [`DiagnosticsSession`]，它是唯一被允许
//!   把累计 CPU 时间变成百分比的东西。它不读墙钟。
//! * [`metrics`]——§4.4：八个计数器，以 `AtomicU64` 表示，加上错误面板所渲染的
//!   可复现 [`MetricsSnapshot`]。延迟直方图在这里被刻意
//!   设计成无法表达。
//! * [`errors`]——§4.4：最后二十条确实浮现过的错误，因此面板
//!   不可能发明第二个错误来源。
//! * [`redact`]——§4.3：唯一的脱敏权威。本模块中没有任何东西在
//!   插入时脱敏；每一条出站字节都在导出时经过 [`Redactor::redact`]
//!   export.
//!
//! 在这层基础之上，JOB-0030 追加了三个接缝：
//!
//! * [`switch`]——`diagnostics.enabled`：生产代码借以计数的门禁。关闭意味着
//!   [`record`] 是空操作，且 [`package::export_diagnostics`] 以稳定原因拒绝；
//!   错误环继续工作，因为一次故障是用户通过上报它所要的
//!   上报它所要的证据。
//! * [`ops`]——六个生命周期计数器（`world.list`、`world.open`、`projection.query`、
//!   `world.export`、`world.import`、`narrative.query`）。它们是独立的闭集，
//!   因为 §4.4 的指标集冻结在八个，而那八个中没有一个能说「用户按了
//!   导出」。
//! * [`package`]——`.wcdiag` 包：一个 `diagnostics.json` payload 加一个
//!   `manifest.json`，后者带逐文件 digest，且任何地方都没有时间戳。
//!
//! # 为什么这些导出在模块根部被再导出
//!
//! 宿主命令层（`studio-host`）与 UI 契约生成器都拼写这些
//! 类型；一条稳定的路径（`app_api::diagnostics::ProcessSample`）让宿主不必
//! 伸进一个随时可被重组的子模块。

pub mod errors;
pub mod metrics;
pub mod ops;
pub mod package;
pub mod redact;
pub mod sample;
pub mod sampling;
pub mod switch;

pub use errors::{
    MAX_ERROR_MESSAGE_CHARS, MAX_RECENT_ERRORS, RecentErrorDto, recent_errors, record_error,
    record_error_fields, reset_recent_errors,
};
pub use metrics::{Metric, MetricCount, Metrics, MetricsSnapshot, global as global_metrics};
pub use ops::{DiagnosticsOp, Operations, OperationsSnapshot, global as global_operations};
pub use package::{
    DIAGNOSTICS_FILE, DIAGNOSTICS_SCHEMA_VERSION, DiagnosticsExportReport, DiagnosticsReport,
    MANIFEST_FILE, PACKAGE_KIND, PACKAGE_SCHEMA_VERSION, PACKAGE_SUFFIX, PackageFile,
    PackageManifest, REASON_DESTINATION_EXISTS, RedactionSummary, app_version, build_report,
    build_report_with, export_diagnostics, export_diagnostics_with, package_reasons, read_package,
};
pub use redact::{
    KEY_PLACEHOLDER, MODEL_PLACEHOLDER, RULE_API_KEY, RULE_BASE_URL_USERINFO, RULE_MODEL_PATH,
    RULE_USER_PROFILE, RedactionReport, Redactor, USER_PLACEHOLDER, USERINFO_PLACEHOLDER,
};
pub use sample::{
    DiagnosticsSession, ProcessSample, cpu_percent_milli, sample_process, sample_session,
    sampling_supported, session,
};
pub use switch::{
    ENV_VARIABLE, enabled, parse_override, record, record_by, record_op, set_enabled,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_public_type_is_reachable_from_the_module_root() {
        // 每个导出类型一条编译期断言：如果一个再导出消失，这里
        // 就不再编译，这比运行期漏掉更响亮。一个泛型 sink
        // 让该检查既不需要一个十七元素的元组（会触发
        // `clippy::type_complexity`），也不需要十七个参数（`too_many_arguments`）。
        fn assert_type<T>(_: T) {}

        let sample: ProcessSample = sample_process();
        let session: DiagnosticsSession = DiagnosticsSession::start();
        let metrics: Metrics = Metrics::new();
        let operations: Operations = Operations::new();

        assert_type(session);
        assert_type(Metric::ModelCalls);
        assert_type(MetricsSnapshot::default());
        assert_type(MetricCount {
            name: Metric::ModelCalls.name().to_owned(),
            value: "0".to_owned(),
        });
        assert_type(RecentErrorDto {
            code: "INTERNAL".to_owned(),
            correlation_id: "corr".to_owned(),
            source: "test".to_owned(),
            message: String::new(),
        });
        assert_type(Redactor::new());
        assert_type(RedactionReport::default());
        assert_type(OperationsSnapshot::default());
        assert_type(DiagnosticsOp::WorldOpen);
        assert_type(build_report_with("0.0.0", &Redactor::new()));
        assert_type(PackageManifest::new(
            PACKAGE_KIND,
            "0.0.0",
            DIAGNOSTICS_SCHEMA_VERSION,
            Vec::new(),
        ));
        assert_type(PackageFile {
            path: DIAGNOSTICS_FILE.to_owned(),
            sha256: "0".repeat(64),
            bytes: 0,
        });
        assert_type(DiagnosticsExportReport {
            schema_version: PACKAGE_SCHEMA_VERSION,
            package_kind: PACKAGE_KIND.to_owned(),
            app_version: "0.0.0".to_owned(),
            directory: String::new(),
            content_hash: "0".repeat(64),
            file_count: 0,
            bytes_written: "0".to_owned(),
            enabled: true,
            redactions: 0,
            correlation_id: "corr".to_owned(),
        });
        assert_type(RedactionSummary::default());

        assert!(sampling_supported() || sample.unavailable_reason.is_some());
        assert_eq!(
            metrics.get(Metric::ModelCalls),
            metrics.get(Metric::ModelCalls)
        );
        assert_eq!(
            global_metrics().get(Metric::ModelCalls),
            global_metrics().get(Metric::ModelCalls)
        );
        let (text, report) = Redactor::new().redact("plain text");
        assert_eq!(text, "plain text");
        assert_eq!(report.applied, 0);
        assert_eq!(cpu_percent_milli(0, 0), None);
        assert_eq!(operations.get(DiagnosticsOp::WorldList), 0);
        assert!(package_reasons().contains(&REASON_DESTINATION_EXISTS));
    }
}
