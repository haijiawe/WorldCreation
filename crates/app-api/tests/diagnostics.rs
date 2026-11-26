//! Integration tests for the diagnostics seam: process sampling (CAP-114, §4.3),
//! counters and the recent-error ring (CAP-115, §4.4).
//!
//! The unit tests inside the module cover each rule in isolation. This file covers the
//! seam the host and the panel actually use: the serialized shapes, real numbers from
//! *this* process, and the promise that an outbound diagnostic string never carries a
//! user name, a drive letter, a credential or a URL password.

use std::sync::Mutex;
use std::time::Duration;

use app_api::diagnostics::{
    DiagnosticsSession, MAX_ERROR_MESSAGE_CHARS, MAX_RECENT_ERRORS, Metric, Metrics,
    MetricsSnapshot, ProcessSample, Redactor, cpu_percent_milli, recent_errors, record_error,
    record_error_fields, reset_recent_errors, sample_process, sampling_supported,
};
use app_api::error::{ApiError, ErrorCode};

/// The error ring is process-wide. Cargo runs tests of one binary on parallel threads, so
/// every test that touches it takes this lock: without it, one test's `reset` would race
/// another test's assertions and the failure would look like a logic bug.
static RING_LOCK: Mutex<()> = Mutex::new(());

fn lock_ring() -> std::sync::MutexGuard<'static, ()> {
    RING_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A Windows drive-letter path (`C:\...` or `C:/...`) anywhere in the text.
fn contains_drive_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(3).enumerate().any(|(at, window)| {
        window[0].is_ascii_alphabetic()
            && window[1] == b':'
            && matches!(window[2], b'\\' | b'/')
            // `https://` also has a letter before `:/`; a real drive letter stands alone.
            && (at == 0 || !bytes[at - 1].is_ascii_alphanumeric())
    })
}

fn parse_u64(field: Option<&str>, what: &str) -> u64 {
    field
        .unwrap_or_else(|| panic!("{what} must be reported on this platform"))
        .parse()
        .unwrap_or_else(|error| panic!("{what} must be a decimal string: {error}"))
}

/// Real sampling, on the platform the tests run on: the numbers come from this process.
#[test]
fn a_process_sample_reports_this_process() {
    let sample = sample_process();

    assert_eq!(sample.platform, std::env::consts::OS);
    if !sampling_supported() {
        assert!(
            sample.unavailable_reason.is_some(),
            "an unsupported platform must say why instead of reporting zeros"
        );
        return;
    }

    assert!(
        sample.unavailable_reason.is_none(),
        "a supported platform must not report a reason: {:?}",
        sample.unavailable_reason
    );
    let rss = parse_u64(sample.rss_bytes.as_deref(), "rss_bytes");
    assert!(
        rss > 1_048_576,
        "the test binary maps more than 1 MiB, got {rss}"
    );
    let threads = parse_u64(sample.thread_count.as_deref(), "thread_count");
    assert!(
        threads >= 1,
        "the test itself runs on a thread, got {threads}"
    );
    let handles = parse_u64(sample.handle_count.as_deref(), "handle_count");
    assert!(
        handles >= 1,
        "the process owns at least one handle, got {handles}"
    );
    let cpu_ms = parse_u64(sample.cpu_time_ms.as_deref(), "cpu_time_ms");
    assert!(
        cpu_ms < 86_400_000,
        "cumulative cpu time is small, got {cpu_ms}"
    );
    assert!(
        sample.cpu_percent_milli.is_none(),
        "a bare sample has no session window, so it must not invent a percentage"
    );
}

/// The wire shape: every field the panel reads is present and round-trips, and an unknown
/// field is rejected rather than silently dropped.
#[test]
fn a_process_sample_serializes_with_every_wire_field() {
    let sample = sample_process();
    let json = serde_json::to_value(&sample).expect("ProcessSample is Serialize");
    let object = json.as_object().expect("a sample is a JSON object");

    for field in [
        "platform",
        "rss_bytes",
        "handle_count",
        "thread_count",
        "cpu_time_ms",
        "cpu_percent_milli",
        "unavailable_reason",
    ] {
        assert!(
            object.contains_key(field),
            "the wire shape is missing {field}"
        );
    }

    let decoded: ProcessSample =
        serde_json::from_value(json.clone()).expect("a serialized sample decodes again");
    assert_eq!(decoded, sample);

    let mut tampered = json;
    tampered
        .as_object_mut()
        .expect("object")
        .insert("latency_histogram".to_owned(), serde_json::Value::Null);
    assert!(
        serde_json::from_value::<ProcessSample>(tampered).is_err(),
        "unknown fields must be rejected, so a latency histogram cannot sneak into the shape"
    );
}

/// Two samples in one session: a percentage exists, it stays inside the machine's ceiling,
/// and the cumulative CPU time only moves forward.
#[test]
fn two_samples_in_one_session_report_a_bounded_percentage() {
    if !sampling_supported() {
        return;
    }

    let session = DiagnosticsSession::start();
    // Burn CPU so the window has something to average, and let the window grow past 1 ms.
    let mut accumulator: u64 = 0;
    for index in 0..2_000_000u64 {
        accumulator = accumulator.wrapping_add(index.rotate_left(7));
    }
    assert_ne!(accumulator, 0);
    std::thread::sleep(Duration::from_millis(25));

    let first = session.sample();
    let first_percent = parse_u64(first.cpu_percent_milli.as_deref(), "the first percentage");
    let first_cpu = parse_u64(first.cpu_time_ms.as_deref(), "the first cpu_time_ms");

    std::thread::sleep(Duration::from_millis(25));
    let second = session.sample();
    let second_percent = parse_u64(second.cpu_percent_milli.as_deref(), "the second percentage");
    let second_cpu = parse_u64(second.cpu_time_ms.as_deref(), "the second cpu_time_ms");

    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let ceiling = 100_000u64.saturating_mul(cores as u64);
    assert!(
        first_percent <= ceiling,
        "the average cannot exceed 100 % of each of {cores} cores, got {first_percent}"
    );
    assert!(
        second_percent <= ceiling,
        "the average cannot exceed 100 % of each of {cores} cores, got {second_percent}"
    );
    assert!(
        second_cpu >= first_cpu,
        "cumulative cpu time cannot go backwards: {first_cpu} then {second_cpu}"
    );
}

/// The boundary the percentage formula must not cross: a zero-length window has no rate.
#[test]
fn a_zero_length_window_yields_no_percentage_and_does_not_panic() {
    assert_eq!(cpu_percent_milli(0, 0), None);
    assert_eq!(
        cpu_percent_milli(5, 0),
        None,
        "no window, no denominator, no number"
    );
    assert_eq!(cpu_percent_milli(5, 1_000), Some("500".to_owned()));
    assert_eq!(cpu_percent_milli(1_000, 1_000), Some("100000".to_owned()));

    // A session sampled immediately after `start` may still be inside the first millisecond;
    // that must produce `None` (or a real number), never a division panic.
    let session = DiagnosticsSession::start();
    let immediate = session.sample();
    if let Some(percent) = immediate.cpu_percent_milli.as_deref() {
        let _: u64 = percent
            .parse()
            .expect("a reported percentage is a decimal string");
    }
}

/// An error context as a real log line would carry it: a user profile, a model path, a
/// credential and a `base_url` password. This is the input the redaction test protects.
fn leaky_context() -> String {
    concat!(
        r"failed to open C:\Users\alice_dev\AppData\Roaming\WorldCreation\logs\session.log: ",
        r"Access is denied (os error 5); while loading model ",
        r"D:\Profiles\alice_dev\models\Qwen3-8B.gguf for base_url=",
        r"https://alice:hunter2@proxy.example.com/v1 with api_key=",
        r"sk-ant-api03-QWERTYUIOPASDFGH12345",
    )
    .to_owned()
}

/// Control: without redaction the same text really does carry the user name and the drive
/// paths, so the assertions below are not vacuous.
#[test]
fn the_raw_context_would_leak_without_redaction() {
    let context = leaky_context();
    assert!(
        context.contains("alice_dev"),
        "the user name is in the input"
    );
    assert!(
        contains_drive_path(&context),
        "the input carries absolute drive paths"
    );
    assert!(
        context.contains("hunter2"),
        "the input carries a url password"
    );
    assert!(
        context.contains("QWERTYUIOPASDFGH"),
        "the input carries an api key"
    );
}

/// §4.3: no user name, no drive-letter path, no credential and no URL password may leave.
#[test]
fn redaction_removes_the_user_name_every_drive_path_and_every_credential() {
    let context = leaky_context();
    let (redacted, report) = Redactor::new().redact(&context);

    assert!(
        !redacted.contains("alice_dev"),
        "the user name must not survive redaction: {redacted}"
    );
    assert!(
        !contains_drive_path(&redacted),
        "no drive-letter path may survive redaction: {redacted}"
    );
    assert!(
        !redacted.contains("C:\\Users") && !redacted.contains("D:\\Profiles"),
        "the profile directories must be replaced: {redacted}"
    );
    assert!(
        !redacted.contains("hunter2"),
        "the url password must not survive: {redacted}"
    );
    assert!(
        !redacted.contains("QWERTYUIOPASDFGH"),
        "the api key must not survive: {redacted}"
    );

    assert!(
        redacted.contains("%USERPROFILE%"),
        "the home rule must have fired, leaving a placeholder: {redacted}"
    );
    assert!(
        redacted.contains("%MODEL_DIR%/Qwen3-8B.gguf"),
        "the model file stays findable without its absolute path: {redacted}"
    );
    assert!(
        redacted.contains("%REDACTED%"),
        "the credential placeholder is present: {redacted}"
    );
    assert!(
        redacted.contains("%USERINFO%"),
        "the userinfo placeholder is present: {redacted}"
    );
    assert!(
        report.applied >= 4,
        "each rule should fire at least once, got {report:?}"
    );
}

/// Redaction is a one-way pass: a second pass over its own output must change nothing, or
/// an export that redacts twice would corrupt the placeholders.
#[test]
fn redaction_is_idempotent_and_leaves_ordinary_text_alone() {
    let (once, _) = Redactor::new().redact(&leaky_context());
    let (twice, second) = Redactor::new().redact(&once);
    assert_eq!(
        once, twice,
        "the second pass must not rewrite the placeholders"
    );
    assert_eq!(second.applied, 0, "nothing left to redact: {second:?}");

    let (plain, report) = Redactor::new().redact("tick 42 advanced 3 days in 12 ms");
    assert_eq!(plain, "tick 42 advanced 3 days in 12 ms");
    assert_eq!(report.applied, 0);
}

/// CAP-115: the ring exports the same stable code string the caller saw, and the rest of
/// the entry is data the ring owns — an `ApiError`'s `details` never leaks into it.
#[test]
fn the_error_ring_exports_stable_codes_and_immutable_fields() {
    let _guard = lock_ring();
    reset_recent_errors();

    let error = ApiError::new(
        ErrorCode::ProjectionPayloadTooLarge,
        "projection page is 4 MiB",
        "corr-abc",
    )
    .with_details(
        serde_json::json!({"path": r"C:\Users\alice_dev\secret.bin", "limit": 4_194_304}),
    );
    record_error(&error, "projection_query");

    let ring = recent_errors();
    assert_eq!(ring.len(), 1);
    let entry = &ring[0];
    assert_eq!(entry.code, "PROJECTION_PAYLOAD_TOO_LARGE");
    assert_eq!(entry.code, ErrorCode::ProjectionPayloadTooLarge.as_str());
    assert_eq!(entry.correlation_id, "corr-abc");
    assert_eq!(entry.source, "projection_query");
    assert_eq!(entry.message, "projection page is 4 MiB");
    assert!(
        !entry.message.contains("secret.bin"),
        "an ApiError's details are not part of the ring entry"
    );

    let json = serde_json::to_value(entry).expect("RecentErrorDto is Serialize");
    let object = json.as_object().expect("an entry is an object");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["code", "correlation_id", "message", "source"]);
}

/// Adding a variant is allowed; renaming or re-casing one is not. This pins the ten wire
/// strings the UI and the CLI match on.
#[test]
fn every_error_code_keeps_its_wire_string() {
    let cases = [
        (ErrorCode::InvalidArgument, "INVALID_ARGUMENT"),
        (ErrorCode::PermissionDenied, "PERMISSION_DENIED"),
        (ErrorCode::StaleProposal, "STALE_PROPOSAL"),
        (ErrorCode::ModelUnavailable, "MODEL_UNAVAILABLE"),
        (ErrorCode::Backpressure, "BACKPRESSURE"),
        (ErrorCode::SnapshotCorrupt, "SNAPSHOT_CORRUPT"),
        (ErrorCode::StaleRevision, "STALE_REVISION"),
        (
            ErrorCode::SnapshotVersionUnsupported,
            "SNAPSHOT_VERSION_UNSUPPORTED",
        ),
        (
            ErrorCode::ProjectionPayloadTooLarge,
            "PROJECTION_PAYLOAD_TOO_LARGE",
        ),
        (ErrorCode::Internal, "INTERNAL"),
    ];
    for (code, wire) in cases {
        assert_eq!(code.as_str(), wire);
        assert!(
            wire.chars().all(|character| character.is_ascii_uppercase()
                || character.is_ascii_digit()
                || character == '_'),
            "{wire} is not SCREAMING_SNAKE_CASE"
        );
        let encoded = serde_json::to_value(code).expect("ErrorCode is Serialize");
        assert_eq!(encoded, serde_json::Value::String(wire.to_owned()));
    }
}

/// The ring is bounded and its message is bounded, so a runaway error source cannot grow
/// the diagnostic package without limit.
#[test]
fn the_error_ring_evicts_the_oldest_and_truncates_long_messages() {
    let _guard = lock_ring();
    reset_recent_errors();

    let total = MAX_RECENT_ERRORS + 5;
    for index in 0..total {
        record_error_fields(
            "INTERNAL",
            &format!("failure {index}"),
            &format!("corr-{index}"),
            "test",
        );
    }

    let ring = recent_errors();
    assert_eq!(ring.len(), MAX_RECENT_ERRORS, "the ring keeps its bound");
    assert_eq!(
        ring[0].correlation_id, "corr-5",
        "the five oldest entries were evicted"
    );
    assert_eq!(
        ring[ring.len() - 1].correlation_id,
        format!("corr-{}", total - 1),
        "the newest entry is last"
    );

    let long = "x".repeat(MAX_ERROR_MESSAGE_CHARS + 100);
    record_error_fields("INTERNAL", &long, "corr-long", "test");
    let entry = recent_errors().pop().expect("the ring is not empty");
    assert_eq!(
        entry.message.chars().count(),
        MAX_ERROR_MESSAGE_CHARS + 3,
        "the message is cut to the cap plus the suffix"
    );
    assert!(entry.message.ends_with("..."), "a cut message says so");
    assert!(long.starts_with(&entry.message[..MAX_ERROR_MESSAGE_CHARS]));
}

/// No input shape may panic the error seam: the panel must survive a broken caller.
#[test]
fn bad_input_never_panics() {
    let _guard = lock_ring();
    reset_recent_errors();

    record_error_fields("", "", "", "");
    record_error(&ApiError::new(ErrorCode::Internal, "", ""), "");
    let ring = recent_errors();
    assert_eq!(ring.len(), 2, "even empty fields become a bounded entry");

    assert!(Metric::parse("not.a.metric").is_none());
    assert!(Metric::parse("").is_none());

    let empty_snapshot = MetricsSnapshot::default();
    assert!(empty_snapshot.get("model.calls").is_none());
    assert!(empty_snapshot.metrics.is_empty());

    assert!(serde_json::from_str::<ProcessSample>("null").is_err());
    assert!(serde_json::from_str::<ProcessSample>(r#"{"platform": 1}"#).is_err());
}

/// CAP-115: the panel reads counters as names and decimal strings — never as timings.
#[test]
fn counters_are_names_and_values_only() {
    let metrics = Metrics::new();
    metrics.record(Metric::ModelCalls);
    metrics.record(Metric::ModelCalls);
    metrics.record_by(Metric::ModelFailures, 3);
    assert_eq!(metrics.get(Metric::ModelCalls), 2);
    assert_eq!(metrics.get(Metric::ModelFailures), 3);

    let snapshot = metrics.snapshot();
    assert_eq!(
        snapshot.metrics.len(),
        Metric::ALL.len(),
        "every counter is reported once"
    );
    assert_eq!(snapshot.get("model.calls"), Some("2"));
    assert_eq!(snapshot.get("model.failures"), Some("3"));
    assert_eq!(snapshot.get("proposal.accepted"), Some("0"));

    for (index, count) in snapshot.metrics.iter().enumerate() {
        assert_eq!(
            Some(count.name.as_str()),
            Metric::ALL.get(index).map(|metric| metric.name()),
            "the snapshot order is the closed enum's order"
        );
        let value: u64 = count.value.parse().expect("a counter is a decimal string");
        assert!(
            value <= u64::from(u32::MAX),
            "a count is not decorated with units"
        );
    }

    let json = serde_json::to_value(&snapshot).expect("MetricsSnapshot is Serialize");
    assert!(
        json.get("metrics").is_some(),
        "the wire shape is {{metrics: [...]}}"
    );
    assert!(
        json.get("latency").is_none(),
        "no timing field may exist in the shape"
    );
}
