//! Tests for [`world_ai::status`]: the five modes and the snapshot a host shows.
//!
//! The contract fixes the mode set and the classification order; everything
//! else here is about the snapshot being a faithful copy of the queue's facts.

mod common;

use world_ai::queue::{AiCounters, AiQueueSettings};
use world_ai::status::{AiMode, AiStatusSnapshot, FAILING_AFTER_CONSECUTIVE_FAILURES};

#[test]
fn every_mode_has_a_distinct_name() {
    assert_eq!(AiMode::ALL.len(), 5);
    let mut names: Vec<&str> = AiMode::ALL.iter().map(|mode| mode.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), AiMode::ALL.len());
    for mode in AiMode::ALL {
        assert_eq!(mode.to_string(), mode.as_str());
    }
}

#[test]
fn disabled_wins_over_every_other_fact() {
    assert_eq!(
        AiStatusSnapshot::classify(false, Some("mock-model"), Some("MODEL_TIMEOUT"), 9),
        AiMode::Disabled
    );
    assert!(
        !AiStatusSnapshot::classify(false, Some("mock-model"), None, 0).is_serving(),
        "a disabled sidecar serves nothing, however healthy it looks"
    );
}

#[test]
fn a_missing_model_is_no_model_not_failing() {
    assert_eq!(
        AiStatusSnapshot::classify(true, None, Some("MODEL_MISSING"), 5),
        AiMode::NoModel
    );
    assert_eq!(
        AiStatusSnapshot::classify(true, Some(""), None, 0),
        AiMode::NoModel,
        "an empty model id is a missing model"
    );
}

#[test]
fn three_consecutive_failures_are_failing() {
    assert_eq!(
        AiStatusSnapshot::classify(
            true,
            Some("mock-model"),
            Some("MODEL_TIMEOUT"),
            FAILING_AFTER_CONSECUTIVE_FAILURES
        ),
        AiMode::Failing
    );
    assert_eq!(
        AiStatusSnapshot::classify(true, Some("mock-model"), Some("MODEL_TIMEOUT"), 2),
        AiMode::Degraded,
        "two failures is a bad day, not a dead sidecar"
    );
}

#[test]
fn a_single_failure_is_degraded() {
    assert_eq!(
        AiStatusSnapshot::classify(true, Some("mock-model"), Some("MODEL_TIMEOUT"), 1),
        AiMode::Degraded
    );
    assert!(AiMode::Degraded.is_serving(), "degraded still answers");
}

#[test]
fn a_healthy_sidecar_is_ready() {
    assert_eq!(
        AiStatusSnapshot::classify(true, Some("mock-model"), None, 0),
        AiMode::Ready
    );
    assert!(AiMode::Ready.is_serving());
}

#[test]
fn only_ready_and_degraded_serve() {
    assert!(AiMode::Ready.is_serving());
    assert!(AiMode::Degraded.is_serving());
    assert!(!AiMode::Disabled.is_serving());
    assert!(!AiMode::NoModel.is_serving());
    assert!(!AiMode::Failing.is_serving());
}

#[test]
fn from_queue_copies_the_counters_verbatim() {
    let counters = AiCounters {
        queued: 2,
        in_flight: 1,
        accepted: 30,
        rejected: 3,
        expired: 4,
        dropped: 5,
        last_latency_ms: Some(321),
    };
    let settings = AiQueueSettings {
        enabled: true,
        ..AiQueueSettings::default()
    };
    let snapshot = AiStatusSnapshot::from_queue(&counters, &settings, Some("mock-model"), None, 0);

    assert!(snapshot.enabled);
    assert_eq!(snapshot.mode, AiMode::Ready);
    assert_eq!(snapshot.queued, 2);
    assert_eq!(snapshot.in_flight, 1);
    assert_eq!(snapshot.accepted, 30);
    assert_eq!(snapshot.rejected, 3);
    assert_eq!(snapshot.expired, 4);
    assert_eq!(snapshot.dropped, 5);
    assert_eq!(snapshot.last_latency_ms, Some(321));
    assert_eq!(snapshot.model_id.as_deref(), Some("mock-model"));
    assert!(snapshot.last_error.is_none());
    assert_eq!(
        snapshot.to_string(),
        "ai: ready (queued 2, in flight 1, accepted 30, rejected 3, expired 4, dropped 5)"
    );
}

#[test]
fn from_queue_reports_the_disabled_setting() {
    let counters = AiCounters::default();
    let settings = AiQueueSettings::default();
    let snapshot = AiStatusSnapshot::from_queue(&counters, &settings, Some("mock-model"), None, 0);
    assert!(!snapshot.enabled);
    assert_eq!(snapshot.mode, AiMode::Disabled);
    assert!(!snapshot.is_serving());
}

#[test]
fn a_failing_snapshot_keeps_the_error_text() {
    let counters = AiCounters::default();
    let settings = AiQueueSettings {
        enabled: true,
        ..AiQueueSettings::default()
    };
    let snapshot = AiStatusSnapshot::from_queue(
        &counters,
        &settings,
        Some("mock-model"),
        Some("MODEL_BAD_RESPONSE"),
        FAILING_AFTER_CONSECUTIVE_FAILURES,
    );
    assert_eq!(snapshot.mode, AiMode::Failing);
    assert_eq!(
        snapshot.last_error.as_deref(),
        Some("MODEL_BAD_RESPONSE"),
        "the operator needs the reason, not just the state"
    );
    assert!(!snapshot.is_serving());
}
