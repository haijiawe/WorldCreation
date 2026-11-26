//! Diagnostics: process sampling, counters, the recent-error ring and the `.wcdiag` package
//! (CAP-114 / CAP-115).
//!
//! # What lives here, and why it is one module
//!
//! Three frozen seams of the release contract meet in this module:
//!
//! * [`sample`] — §4.3: resident set size, handle count, thread count and cumulative CPU
//!   time, plus the explicit [`DiagnosticsSession`] that is the only thing allowed to
//!   turn cumulative CPU time into a percentage. It reads no wall clock.
//! * [`metrics`] — §4.4: the eight counters, as `AtomicU64`s, plus the reproducible
//!   [`MetricsSnapshot`] the error panel renders. Latency histograms are deliberately
//!   impossible to express here.
//! * [`errors`] — §4.4: the last twenty errors that were actually surfaced, so the panel
//!   cannot invent a second error source.
//! * [`redact`] — §4.3: the one redaction authority. Nothing in this module redacts at
//!   insertion time; every outbound byte goes through [`Redactor::redact`] once, at
//!   export.
//!
//! Three seams were added by JOB-0030 on top of that base:
//!
//! * [`switch`] — `diagnostics.enabled`: the gate production code counts through. Off means
//!   [`record`] is a no-op and [`package::export_diagnostics`] refuses with a stable reason;
//!   the error ring keeps working, because a fault is evidence the user asked for by
//!   reporting it.
//! * [`ops`] — six lifecycle counters (`world.list`, `world.open`, `projection.query`,
//!   `world.export`, `world.import`, `narrative.query`). They are a separate closed set
//!   because the §4.4 metric set is frozen at eight and none of those eight can say "the
//!   user pressed export".
//! * [`package`] — the `.wcdiag` package: one `diagnostics.json` payload plus a
//!   `manifest.json` with per-file digests and no timestamp anywhere.
//!
//! # Why the exports are re-exported at the module root
//!
//! The host command layer (`studio-host`) and the UI contract generator both spell these
//! types; a single stable path (`app_api::diagnostics::ProcessSample`) keeps the host from
//! reaching into a submodule that is free to be reorganized.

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
        // One compile-time assertion per exported type: if a re-export disappears, this
        // stops compiling, which is a louder failure than a runtime miss. A generic sink
        // keeps the check from needing either a seventeen-element tuple (which trips
        // `clippy::type_complexity`) or seventeen arguments (`too_many_arguments`).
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
