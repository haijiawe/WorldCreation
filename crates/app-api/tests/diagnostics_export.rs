//! The `.wcdiag` package on disk (JOB-0030 §6.2/§6.3).
//!
//! These tests do what a support engineer does: export a package, read the bytes, and
//! check that nothing a user would not send lives inside it. The redaction test is the
//! important one — it plants a real leaky error in the recent-error ring (a Windows
//! profile path, a model path, a URL with a password and an API key) and then scans the
//! finished `diagnostics.json` for every one of those spans, so an export that skips the
//! redactor fails here instead of leaking in the field.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use app_api::diagnostics::{
    DIAGNOSTICS_FILE, MANIFEST_FILE, PACKAGE_KIND, REASON_DESTINATION_EXISTS, Redactor,
    app_version, build_report, export_diagnostics, export_diagnostics_with, package_reasons,
    read_package, record_error_fields, set_enabled,
};
use app_api::{ApiError, ErrorCode};

/// Serialises the tests here: they flip the process-wide switch and plant rows in the
/// process-wide error ring, both of which every other test in this binary can observe.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Restores the switch even if the test panics, so one failure does not cascade.
struct SwitchOff;

impl SwitchOff {
    fn engage() -> Self {
        assert!(set_enabled(false), "the switch was on before this test");
        Self
    }
}

impl Drop for SwitchOff {
    fn drop(&mut self) {
        set_enabled(true);
    }
}

/// A unique scratch directory that deletes itself.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "app-api-diagnostics-export-{label}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create scratch directory");
        Self { root }
    }

    fn join(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn reason_of(error: &ApiError) -> Option<&str> {
    error
        .details
        .as_ref()
        .and_then(|details| details.get("reason"))
        .and_then(|reason| reason.as_str())
}

/// The exact text the existing diagnostics tests use as their leaky fixture: a profile
/// path, a model path, a URL carrying a password, and an API key.
const LEAKY_CONTEXT: &str = concat!(
    "cannot read C:\\Users\\alice_dev\\AppData\\Roaming\\WorldCreation\\logs\\session.log; ",
    "model D:\\Profiles\\alice_dev\\models\\Qwen3-8B.gguf; ",
    "endpoint https://alice:hunter2@proxy.example.com/v1; ",
    "key sk-ant-api03-QWERTYUIOPASDFGH12345",
);

#[test]
fn a_package_holds_one_payload_and_a_self_describing_manifest() {
    let _guard = serial();
    let scratch = Scratch::new("shape");
    let destination = scratch.join("shape.wcdiag");

    let report = export_diagnostics(&destination, "diag-export-shape").expect("export");
    assert_eq!(report.package_kind, PACKAGE_KIND);
    assert_eq!(report.schema_version, 1);
    assert_eq!(report.correlation_id, "diag-export-shape");
    assert_eq!(report.app_version, app_version());
    assert!(report.enabled, "counting was on, so the package says so");
    assert_eq!(
        report.file_count, 2,
        "the package directory holds the payload and the manifest"
    );

    let on_disk: u64 = fs::read(destination.join(DIAGNOSTICS_FILE))
        .expect("read payload")
        .len() as u64
        + fs::read(destination.join(MANIFEST_FILE))
            .expect("read manifest")
            .len() as u64;
    assert_eq!(report.bytes_written, on_disk.to_string());

    let (document, manifest) = read_package(&destination).expect("the package reads back");
    assert_eq!(manifest.package_kind, PACKAGE_KIND);
    assert_eq!(manifest.content_hash, report.content_hash);
    assert_eq!(manifest.expected_content_hash(), manifest.content_hash);
    assert_eq!(
        manifest.files.len(),
        1,
        "the manifest lists payload files only: it cannot hash itself"
    );
    assert_eq!(manifest.files[0].path, DIAGNOSTICS_FILE);
    assert_eq!(manifest.files[0].bytes, document_bytes(&destination));

    assert_eq!(document.schema_version, 1);
    assert_eq!(document.metrics.len(), 8, "the §4.4 counter set");
    assert_eq!(document.operations.len(), 6, "the lifecycle counter set");
    assert!(document.errors.len() <= 20, "the ring is bounded");
    assert!(
        !document.platform.is_empty(),
        "the package names its platform"
    );
}

fn document_bytes(destination: &Path) -> u64 {
    fs::read(destination.join(DIAGNOSTICS_FILE))
        .expect("read payload")
        .len() as u64
}

#[test]
fn the_package_carries_no_user_profile_no_absolute_path_and_no_key() {
    let _guard = serial();
    // Plant the leaky context in the ring, as a real command would after a failure.
    record_error_fields(
        "INVALID_ARGUMENT",
        LEAKY_CONTEXT,
        "diag-export-leak",
        "diagnostics_export_test",
    );

    let scratch = Scratch::new("redaction");
    let destination = scratch.join("redaction.wcdiag");
    let redactor = Redactor::new().with_home("C:\\Users\\alice_dev");
    let report = export_diagnostics_with(
        &destination,
        app_version(),
        "diag-export-redaction",
        &redactor,
    )
    .expect("export");
    assert!(
        report.redactions > 0,
        "the planted context had to be redacted; nothing was replaced"
    );

    let payload = fs::read_to_string(destination.join(DIAGNOSTICS_FILE)).expect("read payload");
    // The model *file name* is deliberately kept: the redactor replaces the directory a
    // user chose (`%MODEL_DIR%/`), which is the identifying part, not the model's own name.
    // What must never survive is the profile, the model directory, the password and the key.
    for leak in [
        "alice_dev",
        "hunter2",
        "sk-ant-api03",
        "C:\\Users",
        "D:\\Profiles",
    ] {
        assert!(
            !payload.contains(leak),
            "{leak:?} survived into diagnostics.json:\n{payload}"
        );
    }
    assert!(
        payload.contains("%USERPROFILE%"),
        "the profile path must be replaced by the documented placeholder"
    );
    assert!(
        payload.contains("%REDACTED%"),
        "the api key must be replaced by the documented placeholder"
    );
    // A package that no longer parses is not a package; the export already proved this,
    // but read it back so the assertion lives next to the bytes it is about.
    read_package(&destination).expect("the redacted package still parses");
}

#[test]
fn a_second_export_to_the_same_path_is_refused() {
    let _guard = serial();
    let scratch = Scratch::new("exists");
    let destination = scratch.join("exists.wcdiag");
    export_diagnostics(&destination, "diag-export-first").expect("first export");
    let payload_before = fs::read(destination.join(DIAGNOSTICS_FILE)).expect("read payload");

    let error = export_diagnostics(&destination, "diag-export-second")
        .expect_err("a package is never overwritten in place");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(reason_of(&error), Some(REASON_DESTINATION_EXISTS));
    assert_eq!(error.correlation_id, "diag-export-second");
    assert_eq!(
        fs::read(destination.join(DIAGNOSTICS_FILE)).expect("read payload"),
        payload_before,
        "a refused export must not rewrite the package it refused to overwrite"
    );
}

#[test]
fn a_destination_whose_parent_does_not_exist_is_refused() {
    let _guard = serial();
    let scratch = Scratch::new("no-parent");
    let destination = scratch.join("missing").join("nowhere.wcdiag");

    let error = export_diagnostics(&destination, "diag-export-no-parent")
        .expect_err("the parent directory has to exist");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(reason_of(&error), Some("not-a-directory"));
    assert!(!destination.exists());
}

#[test]
fn a_disabled_switch_refuses_the_export_and_writes_nothing() {
    let _guard = serial();
    let scratch = Scratch::new("disabled");
    let destination = scratch.join("disabled.wcdiag");
    let _off = SwitchOff::engage();

    let error = export_diagnostics(&destination, "diag-export-disabled")
        .expect_err("a disabled switch refuses the export");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(reason_of(&error), Some("diagnostics-disabled"));
    assert!(
        !destination.exists(),
        "a refused export must not leave a package behind"
    );
}

#[test]
fn a_report_built_while_disabled_says_so() {
    let _guard = serial();
    let _off = SwitchOff::engage();
    let report = build_report();
    assert!(
        !report.enabled,
        "the package has to carry the switch state, or support cannot tell \
         'nothing happened' from 'counting was off'"
    );
}

#[test]
fn the_reason_code_closed_set_is_the_frozen_seven() {
    assert_eq!(
        package_reasons(),
        [
            "case-collision",
            "destination-exists",
            "diagnostics-disabled",
            "not-a-directory",
            "path-escape",
            "symlink",
            "too-large",
        ]
    );
}

#[test]
fn a_tampered_payload_is_caught_when_the_package_is_read_back() {
    let _guard = serial();
    let scratch = Scratch::new("tamper");
    let destination = scratch.join("tamper.wcdiag");
    export_diagnostics(&destination, "diag-export-tamper").expect("export");

    let path = destination.join(DIAGNOSTICS_FILE);
    let mut bytes = fs::read(&path).expect("read payload");
    bytes.push(b'\n');
    fs::write(&path, &bytes).expect("tamper with the payload");

    let error = read_package(&destination).expect_err("the manifest no longer describes it");
    assert!(
        error.contains("digest") || error.contains("bytes"),
        "unexpected message: {error}"
    );
}

#[test]
fn a_directory_junction_at_the_destination_is_refused_as_a_symlink() {
    let _guard = serial();
    let scratch = Scratch::new("junction");
    let target = scratch.join("target");
    fs::create_dir_all(&target).expect("create junction target");
    let destination = scratch.join("linked.wcdiag");

    // Creating a real directory junction needs cmd.exe; where that is unavailable the test
    // reports it rather than passing silently (the same convention the export tests use).
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&destination)
        .arg(&target)
        .status();
    let created = matches!(&status, Ok(status) if status.success()) && destination.exists();
    if !created {
        eprintln!(
            "UNAVAILABLE: could not create a directory junction at {}; skipping the symlink case",
            destination.display()
        );
        return;
    }

    let error = export_diagnostics(&destination, "diag-export-junction")
        .expect_err("a junction is refused, never followed");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(reason_of(&error), Some("symlink"));
}
