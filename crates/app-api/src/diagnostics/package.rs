//! The `.wcdiag` diagnostics package (CAP-114 remainder).
//!
//! A diagnostics package is what a user attaches to a bug report: counters, the recent
//! error ring, one process sample, the app version, the platform, and the switch state. It
//! is **local evidence**, so it must be safe to hand over: everything textual passes through
//! [`Redactor`] on the way in, and the finished document is scrubbed once more and re-parsed
//! to prove the scrub did not corrupt it.
//!
//! # Layout
//!
//! ```text
//! <destination>.wcdiag/
//! ├── diagnostics.json   # the payload described by `DiagnosticsReport`
//! └── manifest.json      # per-file sha256 + a hash binding this manifest's own `files[]`
//! ```
//!
//! The manifest has **no timestamp, no tick and no world id** — the same decision the
//! `.wcexport` family made: a package must be reproducible byte-for-byte from its inputs, so
//! neither exporting twice nor moving the file changes its identity.
//!
//! Writing reuses the export staging path (`export::write_artifact`): a sibling staging
//! directory is filled payload-first and `manifest.json`-last, then renamed into place, so a
//! directory under the `.wcdiag` name is always complete.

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

/// Version of the package layout (the two files and their meaning).
pub const PACKAGE_SCHEMA_VERSION: u32 = 1;

/// Version of the `diagnostics.json` document inside the package.
pub const DIAGNOSTICS_SCHEMA_VERSION: u32 = 1;

/// The `package_kind` of a diagnostics package.
pub const PACKAGE_KIND: &str = "diagnostics";

/// The payload file name.
pub const DIAGNOSTICS_FILE: &str = "diagnostics.json";

/// The manifest file name (shared with the export family).
pub const MANIFEST_FILE: &str = "manifest.json";

/// The suffix a diagnostics package directory carries.
pub const PACKAGE_SUFFIX: &str = ".wcdiag";

/// Prefix of the text `content_hash` is computed over.
///
/// Distinct from `wcexport/1` on purpose: a hash from one family must never validate as a
/// hash from the other, or a manifest copied between package kinds would go unnoticed.
const CONTENT_HASH_PREFIX: &str = "wcdiag/1";

/// Refusal: the destination already exists.
pub const REASON_DESTINATION_EXISTS: &str = "destination-exists";

/// Refusal: `diagnostics.enabled` is false.
pub const REASON_DISABLED: &str = "diagnostics-disabled";

/// Every reason [`export_diagnostics`] can refuse with, plus the five path-safety reasons it
/// reuses from the export family.
///
/// The five path-safety strings are not re-spelled here: they come from
/// [`paths::RejectReason::as_str`], so a rename there fails this list instead of silently
/// forking the vocabulary.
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

/// The version string written into the package.
pub fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The `redaction` block of the payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RedactionSummary {
    /// How many spans were replaced across the whole document.
    pub applied: u64,
    /// Which rules fired, in application order, de-duplicated.
    pub rules: Vec<String>,
}

/// The payload of a `.wcdiag` package: everything a maintainer needs to see what the process
/// was doing, and nothing the user typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticsReport {
    /// Layout version of this document.
    pub schema_version: u32,
    /// Always [`PACKAGE_KIND`].
    pub package_kind: String,
    /// App version that produced the package.
    pub app_version: String,
    /// Wire version of the counters, the ring and the sample.
    pub diagnostics_schema_version: u32,
    /// Whether counting was on when the report was built.
    pub enabled: bool,
    /// The platform string from the process sample.
    pub platform: String,
    /// Exactly [`super::metrics::Metric::ALL`] rows, sorted by name.
    pub metrics: Vec<MetricCount>,
    /// Exactly [`super::ops::DiagnosticsOp::ALL`] rows, sorted by name.
    pub operations: Vec<MetricCount>,
    /// One point-in-time process sample.
    pub sample: ProcessSample,
    /// The recent error ring, oldest first, at most [`super::MAX_RECENT_ERRORS`] rows.
    pub errors: Vec<RecentErrorDto>,
    /// The resource readings this process has taken, oldest first.
    ///
    /// Empty when nothing has been sampled yet, which is the honest answer rather than a fabricated
    /// zero: a support paste that says "no readings" points at the sampler, while one that says
    /// "0 bytes resident" points at nothing.
    pub resource_samples: Vec<super::sampling::Sample>,
    /// What redaction did to this document.
    pub redaction: RedactionSummary,
}

impl DiagnosticsReport {
    /// Reads one counter value by name (from either block).
    pub fn counter(&self, name: &str) -> Option<&str> {
        self.metrics
            .iter()
            .chain(self.operations.iter())
            .find(|row| row.name == name)
            .map(|row| row.value.as_str())
    }
}

/// One file recorded in a package manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageFile {
    /// Path relative to the package directory.
    pub path: String,
    /// Lowercase hex SHA-256 of the file's bytes.
    pub sha256: String,
    /// Length of the file in bytes.
    pub bytes: u64,
}

/// The manifest of a `.wcdiag` package.
///
/// Deliberately free of time: no `exported_at`, no `exported_at_tick`, no host name. Two
/// packages built from the same inputs describe themselves identically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageManifest {
    /// Layout version of the manifest.
    pub schema_version: u32,
    /// Always [`PACKAGE_KIND`].
    pub package_kind: String,
    /// App version that produced the package.
    pub app_version: String,
    /// Wire version of the payload document.
    pub diagnostics_schema_version: u32,
    /// SHA-256 binding this manifest's own `files[]`.
    pub content_hash: String,
    /// Payload files, sorted by path (never the manifest itself).
    pub files: Vec<PackageFile>,
}

impl PackageManifest {
    /// Builds a manifest and computes its `content_hash`.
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

    /// Hashes the identity of a package: kind, version, payload schema and every file.
    ///
    /// Rows are sorted by path so file order cannot change the hash, and the leading prefix
    /// keeps this family distinct from `wcexport/1`.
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

    /// The hash this manifest *should* carry, recomputed from its own fields.
    pub fn expected_content_hash(&self) -> String {
        Self::compute_content_hash(
            &self.package_kind,
            &self.app_version,
            self.diagnostics_schema_version,
            &self.files,
        )
    }

    /// Serializes the manifest as pretty JSON with a trailing newline.
    pub fn to_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Parses and validates a manifest.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let document: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("manifest.json does not parse: {error}"))?;
        document.validate()?;
        Ok(document)
    }

    /// Checks the invariants a manifest must satisfy to be believed.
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

/// What one export produced, for the host and the panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticsExportReport {
    /// Layout version of the manifest.
    pub schema_version: u32,
    /// Always [`PACKAGE_KIND`].
    pub package_kind: String,
    /// App version written into the package.
    pub app_version: String,
    /// Directory of the finished package, as the host spelled it.
    pub directory: String,
    /// `content_hash` from the manifest.
    pub content_hash: String,
    /// Files in the package directory, including `manifest.json`.
    pub file_count: u32,
    /// Total bytes of those files, as a decimal string.
    pub bytes_written: String,
    /// Whether counting was on when the package was built.
    pub enabled: bool,
    /// How many spans redaction replaced.
    pub redactions: u64,
    /// Correlation id of the call that produced the package.
    pub correlation_id: String,
}

/// Running totals of one redaction pass.
#[derive(Debug, Default)]
struct RedactionTally {
    applied: u64,
    rules: Vec<&'static str>,
}

/// **The single redaction choke point.**
///
/// Every textual field of the payload and the finished document pass through here. Keeping
/// it to one function is what makes "the package is redacted" a property of one line instead
/// of a property of fifteen call sites that can each be forgotten.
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

/// Builds a report from the process-wide state, using the environment's redactor.
pub fn build_report() -> DiagnosticsReport {
    build_report_with(app_version(), &Redactor::from_environment())
}

/// Builds a report, letting the caller supply the version and the redactor.
///
/// The redactor is a parameter because the package filter must be testable without depending
/// on the machine's real profile path.
pub fn build_report_with(version: &str, redactor: &Redactor) -> DiagnosticsReport {
    let mut tally = RedactionTally::default();
    let sample = sample_session();
    // One resource reading per report, taken here rather than on a timer: a background thread that
    // sampled forever would be process activity nobody asked for, and a support paste only ever
    // needs the window that existed while the user was using the app. Building the report IS the
    // sampling point, so the number in the package is the number at the moment it was asked for.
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

/// Scrub every free-text field of a report through [`scrub`].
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

/// Serializes a report to the bytes that go into `diagnostics.json`.
///
/// The finished document is scrubbed once more as **bytes** and re-parsed, so the file on
/// disk is redacted even if a field-level pass missed something, and a scrub that broke the
/// JSON is caught here instead of by the user.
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
    // One trailing newline, like the manifest: a text file in a package should end like a
    // text file, and the extra byte is outside every JSON token so it cannot be redacted.
    if !scrubbed.ends_with('\n') {
        scrubbed.push('\n');
    }
    bytes = scrubbed.into_bytes();

    // Re-parsing is the proof that the byte-level scrub only replaced text *inside* strings.
    serde_json::from_slice::<DiagnosticsReport>(&bytes).map_err(|error| {
        ApiError::internal(
            format!("the redacted diagnostics report no longer parses as JSON: {error}"),
            correlation_id,
        )
    })?;
    Ok(bytes)
}

/// Builds the refusal for one of the closed reason codes.
fn reason_error(reason: &str, message: String, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(message, correlation_id).with_details(json!({ "reason": reason }))
}

/// Refuses a destination that exists, is a symlink, or is not inside a real directory.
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

/// Validates the names and sizes of the files that will be written.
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

/// Exports a diagnostics package to `destination`, using the environment's redactor.
///
/// `destination` must end in `.wcdiag` by convention, not by enforcement: the host decides
/// the name, and a caller that writes `foo.wcdiag` and `foo` gets the same bytes.
///
/// # Errors
///
/// - [`crate::error::ErrorCode::InvalidArgument`] with `details.reason` = one of
///   [`package_reasons`] when diagnostics are disabled, the destination exists, or the
///   package fails a path-safety check;
/// - [`crate::error::ErrorCode::Internal`] when the write or the self-verification fails.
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

/// Exports a diagnostics package with an explicit version and redactor.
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

/// Re-reads a finished package and proves its manifest describes it exactly.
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

/// Reads a written package back into its two parts, for tests and for support tooling.
pub fn read_package(destination: &Path) -> Result<(DiagnosticsReport, PackageManifest), String> {
    let manifest_bytes = fs::read(destination.join(MANIFEST_FILE))
        .map_err(|error| format!("cannot read manifest.json: {error}"))?;
    let manifest = PackageManifest::parse(&manifest_bytes)?;
    manifest.validate()?;
    // The manifest has to describe the bytes on disk, not just itself: a package a user
    // mailed in is only trustworthy if each listed digest still matches its file.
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
        // The registries are process-wide and other tests in this binary record into them,
        // so this test pins the *shape* (both blocks present, in the frozen order) instead
        // of the values, which `tests/diagnostics_production.rs` measures as deltas.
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
