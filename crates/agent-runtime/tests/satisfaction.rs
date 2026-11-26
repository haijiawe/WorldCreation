//! Integration tests for the satisfaction store: CAP-118 (user satisfaction feedback and
//! statistics), pure-logic side.
//!
//! What is pinned:
//!
//! * an entry is refused unless the rating is present and inside `1..=5`, and the checks run in a
//!   frozen order (a missing rating outranks an empty session);
//! * the store is bounded: past [`MAX_SATISFACTION_ENTRIES`] the oldest entry is evicted and the
//!   eviction is counted, so "bounded" is observable rather than implied;
//! * statistics are computed over a caller-supplied half-open tick window, from an array histogram,
//!   so the result cannot depend on insertion order or hash iteration;
//! * deserialisation re-validates, so a hand-edited payload cannot smuggle a 0-rating or an
//!   oversized comment into the store.

use std::collections::BTreeSet;

use agent_runtime::{
    MAX_SATISFACTION_COMMENT_BYTES, MAX_SATISFACTION_ENTRIES, MAX_SATISFACTION_SESSION_BYTES,
    RATING_BUCKETS, RATING_MAX, RATING_MIN, Rating, SatisfactionEntry, SatisfactionError,
    SatisfactionErrorCode, SatisfactionLog, SatisfactionStats, SatisfactionWindow,
};
use world_domain::Tick;

/// A tick from a plain number, so the tests read as timeline positions.
fn tick(value: u64) -> Tick {
    Tick::new(value)
}

/// A log holding one entry per rating, at ticks 1..=5.
fn rated_log() -> SatisfactionLog {
    let mut log = SatisfactionLog::new();
    for rating in RATING_MIN..=RATING_MAX {
        log.submit(tick(u64::from(rating)), "session-a", Some(rating), "")
            .expect("a validated rating is accepted");
    }
    log
}

#[test]
fn rating_accepts_exactly_one_through_five() {
    for value in 0..=RATING_MAX + 1 {
        let accepted = Rating::new(value);
        match value {
            RATING_MIN..=RATING_MAX => {
                let rating = accepted.expect("an in-range rating is accepted");
                assert_eq!(rating.get(), value);
            }
            _ => {
                let error = accepted.expect_err("an out-of-range rating is refused");
                assert_eq!(error.code(), SatisfactionErrorCode::RatingOutOfRange);
            }
        }
    }
    assert_eq!(Rating::MIN.get(), RATING_MIN);
    assert_eq!(Rating::MAX.get(), RATING_MAX);
    assert_eq!(Rating::try_from(3_u8).expect("3 is a rating").get(), 3);
    assert!(Rating::try_from(0_u8).is_err());
    assert_eq!(u8::from(Rating::MAX), RATING_MAX);
}

#[test]
fn entry_checks_the_rating_before_the_session() {
    // Both fields are broken; the frozen order reports the rating, which is the required one.
    let error =
        SatisfactionEntry::new(tick(1), "", None, "").expect_err("a missing rating is refused");
    assert_eq!(error.code(), SatisfactionErrorCode::MissingRating);
    assert!(error.detail().contains("rating"));
}

#[test]
fn entry_validates_session_and_comment_bounds() {
    let empty_session = SatisfactionEntry::new(tick(1), "   ", Some(3), "")
        .expect_err("a blank session is refused");
    assert_eq!(empty_session.code(), SatisfactionErrorCode::EmptySession);

    let long_session = SatisfactionEntry::new(
        tick(1),
        "s".repeat(MAX_SATISFACTION_SESSION_BYTES + 1),
        Some(3),
        "",
    )
    .expect_err("an oversized session is refused");
    assert_eq!(long_session.code(), SatisfactionErrorCode::FieldTooLong);

    let long_comment = SatisfactionEntry::new(
        tick(1),
        "session-a",
        Some(3),
        "c".repeat(MAX_SATISFACTION_COMMENT_BYTES + 1),
    )
    .expect_err("an oversized comment is refused");
    assert_eq!(long_comment.code(), SatisfactionErrorCode::FieldTooLong);

    // Exactly at the limit is accepted: the bound is inclusive.
    let at_limit = SatisfactionEntry::new(
        tick(1),
        "session-a",
        Some(3),
        "c".repeat(MAX_SATISFACTION_COMMENT_BYTES),
    )
    .expect("a comment exactly at the limit is accepted");
    assert_eq!(at_limit.comment().len(), MAX_SATISFACTION_COMMENT_BYTES);
    assert_eq!(at_limit.session(), "session-a");
    assert_eq!(at_limit.rating().get(), 3);
    assert_eq!(at_limit.tick(), tick(1));
}

#[test]
fn store_evicts_the_oldest_entry_when_full() {
    let mut log = SatisfactionLog::new();
    let total = MAX_SATISFACTION_ENTRIES + 1;
    for index in 0..total {
        log.submit(tick(index as u64), "session-a", Some(3), "")
            .expect("each submission is valid");
    }
    assert_eq!(log.len(), MAX_SATISFACTION_ENTRIES);
    assert_eq!(log.dropped(), 1);
    assert_eq!(
        log.entries().first().expect("the store is full").tick(),
        tick(1),
        "the oldest entry is the one that was evicted"
    );
    assert_eq!(
        log.last().expect("the store is full").tick(),
        tick(u64::try_from(total - 1).expect("fits"))
    );
}

#[test]
fn a_refused_submission_leaves_the_store_untouched() {
    let mut log = SatisfactionLog::new();
    log.submit(tick(1), "session-a", Some(4), "good")
        .expect("a valid submission is accepted");
    let before = log.clone();

    let refused = log
        .submit(tick(2), "session-a", Some(0), "")
        .expect_err("rating 0 is refused");
    assert_eq!(refused.code(), SatisfactionErrorCode::RatingOutOfRange);
    assert_eq!(log, before);

    let refused = log
        .submit(tick(3), "session-a", None, "")
        .expect_err("a missing rating is refused");
    assert_eq!(refused.code(), SatisfactionErrorCode::MissingRating);
    assert_eq!(log, before);
}

#[test]
fn windows_are_half_open() {
    let window = SatisfactionWindow::new(tick(10), tick(30)).expect("a forward window is valid");
    assert!(window.contains(tick(10)));
    assert!(window.contains(tick(29)));
    assert!(!window.contains(tick(30)), "the end tick is excluded");
    assert!(!window.contains(tick(9)));
    assert_eq!(window.span(), 20);

    let empty = SatisfactionWindow::new(tick(10), tick(10)).expect("an empty window is valid");
    assert!(empty.is_empty());
    assert!(!empty.contains(tick(10)));

    let backwards =
        SatisfactionWindow::new(tick(30), tick(10)).expect_err("a backwards window is refused");
    assert_eq!(backwards.code(), SatisfactionErrorCode::BackwardsWindow);
}

#[test]
fn adjacent_windows_tile_without_double_counting() {
    let log = rated_log();
    let left = SatisfactionWindow::new(tick(1), tick(3)).expect("forward window");
    let right = SatisfactionWindow::new(tick(3), tick(6)).expect("forward window");
    let whole = SatisfactionWindow::new(tick(1), tick(6)).expect("forward window");

    let left_stats = log.stats_in(left);
    let right_stats = log.stats_in(right);
    let whole_stats = log.stats_in(whole);

    assert_eq!(left_stats.count, 2, "ticks 1 and 2");
    assert_eq!(right_stats.count, 3, "ticks 3, 4 and 5");
    assert_eq!(whole_stats.count, 5);
    assert_eq!(left_stats.count + right_stats.count, whole_stats.count);
    for bucket in 0..RATING_BUCKETS {
        assert_eq!(
            left_stats.histogram[bucket] + right_stats.histogram[bucket],
            whole_stats.histogram[bucket]
        );
    }
}

#[test]
fn statistics_are_exact_and_order_independent() {
    let forward = rated_log();
    let mut backward = SatisfactionLog::new();
    for rating in (RATING_MIN..=RATING_MAX).rev() {
        backward
            .submit(tick(u64::from(rating)), "session-a", Some(rating), "")
            .expect("a validated rating is accepted");
    }

    let window = SatisfactionWindow::new(tick(0), tick(10)).expect("forward window");
    let forward_stats = forward.stats_in(window);
    let backward_stats = backward.stats_in(window);

    assert_eq!(forward_stats, backward_stats, "aggregation is order-free");
    assert_eq!(forward_stats.count, 5);
    assert_eq!(
        forward_stats.mean_milli_rating, 3_000,
        "mean of 1..=5 is 3.0"
    );
    assert_eq!(
        forward_stats.p50,
        Some(Rating::new(3).expect("3 is a rating"))
    );
    assert_eq!(forward_stats.p90, Some(Rating::MAX));
    assert_eq!(forward_stats.min, Some(Rating::MIN));
    assert_eq!(forward_stats.max, Some(Rating::MAX));
    assert_eq!(forward_stats.histogram, [1, 1, 1, 1, 1]);
    let bucketed: u32 = forward_stats.histogram.iter().sum();
    assert_eq!(
        bucketed, forward_stats.count,
        "the histogram covers every entry"
    );

    // A window with no entries is empty, not a zero-filled accident.
    let empty_window = SatisfactionWindow::new(tick(100), tick(200)).expect("forward window");
    let empty_stats = forward.stats_in(empty_window);
    assert_eq!(empty_stats, SatisfactionStats::empty());
    assert!(empty_stats.is_empty());
    assert_eq!(empty_stats.count, 0);
    assert_eq!(empty_stats.mean_milli_rating, 0);
    assert_eq!(empty_stats.p50, None);
    assert_eq!(empty_stats.p90, None);
    assert_eq!(empty_stats.min, None);
    assert_eq!(empty_stats.max, None);
    assert_eq!(empty_stats.histogram, [0; RATING_BUCKETS]);
}

#[test]
fn percentile_uses_nearest_rank() {
    let mut log = SatisfactionLog::new();
    // Ten entries: eight 1s and two 5s. Nearest rank puts p50 on the 5th (a 1) and p90 on the 9th
    // (a 5), which distinguishes nearest-rank from any interpolation.
    for index in 0..8 {
        log.submit(tick(index), "session-a", Some(1), "")
            .expect("valid");
    }
    for index in 8..10 {
        log.submit(tick(index), "session-a", Some(5), "")
            .expect("valid");
    }
    let window = SatisfactionWindow::new(tick(0), tick(10)).expect("forward window");
    let stats = log.stats_in(window);
    assert_eq!(stats.count, 10);
    assert_eq!(stats.p50, Some(Rating::new(1).expect("valid")));
    assert_eq!(stats.p90, Some(Rating::new(5).expect("valid")));
    // mean = (8*1 + 2*5) / 10 = 1.8
    assert_eq!(stats.mean_milli_rating, 1_800);
}

#[test]
fn serde_round_trips_and_revalidates() {
    let log = rated_log();
    let encoded = serde_json::to_string(&log).expect("a log serialises");
    let decoded: SatisfactionLog = serde_json::from_str(&encoded).expect("a valid log parses");
    assert_eq!(decoded, log);
    assert_eq!(
        serde_json::to_string(&decoded).expect("re-encodes"),
        encoded,
        "round-trip is byte-stable"
    );

    let entry = SatisfactionEntry::new(tick(7), "session-b", Some(2), "fine").expect("valid entry");
    let entry_json = serde_json::to_string(&entry).expect("an entry serialises");
    let entry_back: SatisfactionEntry =
        serde_json::from_str(&entry_json).expect("a valid entry parses");
    assert_eq!(entry_back, entry);

    for rating in [0_u8, RATING_MAX + 1] {
        let payload = format!(r#"{{"tick":1,"session":"s","rating":{rating},"comment":""}}"#);
        let error = serde_json::from_str::<SatisfactionEntry>(&payload)
            .expect_err("an out-of-range rating is refused on the way in");
        assert!(
            error
                .to_string()
                .contains(SatisfactionErrorCode::RatingOutOfRange.as_str()),
            "unexpected error: {error}"
        );
    }

    let payload = format!(
        r#"{{"tick":1,"session":"s","rating":3,"comment":"{}"}}"#,
        "c".repeat(MAX_SATISFACTION_COMMENT_BYTES + 1)
    );
    let error = serde_json::from_str::<SatisfactionEntry>(&payload)
        .expect_err("an oversized comment is refused on the way in");
    assert!(
        error
            .to_string()
            .contains(SatisfactionErrorCode::FieldTooLong.as_str()),
        "unexpected error: {error}"
    );
}

#[test]
fn a_persisted_log_larger_than_the_bound_is_refused() {
    let entries = (0..=MAX_SATISFACTION_ENTRIES)
        .map(|index| format!(r#"{{"tick":{index},"session":"s","rating":3,"comment":""}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let payload = format!(r#"{{"entries":[{entries}],"dropped":0}}"#);
    let error = serde_json::from_str::<SatisfactionLog>(&payload)
        .expect_err("a payload above the bound is refused rather than truncated");
    assert!(
        error
            .to_string()
            .contains(SatisfactionErrorCode::TooManyEntries.as_str()),
        "unexpected error: {error}"
    );
}

#[test]
fn every_error_code_is_reachable() {
    let mut seen: BTreeSet<SatisfactionErrorCode> = BTreeSet::new();
    let mut record = |label: &'static str, error: SatisfactionError| {
        seen.insert(error.code());
        let _ = label;
    };

    record(
        "missing rating",
        SatisfactionEntry::new(tick(1), "session-a", None, "").expect_err("missing rating"),
    );
    record(
        "rating out of range",
        SatisfactionEntry::new(tick(1), "session-a", Some(RATING_MAX + 1), "")
            .expect_err("out of range"),
    );
    record(
        "blank session",
        SatisfactionEntry::new(tick(1), " ", Some(3), "").expect_err("blank session"),
    );
    record(
        "oversized session",
        SatisfactionEntry::new(
            tick(1),
            "s".repeat(MAX_SATISFACTION_SESSION_BYTES + 1),
            Some(3),
            "",
        )
        .expect_err("oversized session"),
    );
    record(
        "control character",
        SatisfactionEntry::new(tick(1), "session-a", Some(3), "a\u{7}b")
            .expect_err("control character"),
    );
    record(
        "forbidden markup",
        SatisfactionEntry::new(tick(1), "session-a", Some(3), "<script>alert(1)</script>")
            .expect_err("forbidden markup"),
    );
    record(
        "backwards window",
        SatisfactionWindow::new(tick(2), tick(1)).expect_err("backwards window"),
    );

    // [`SatisfactionErrorCode::TooManyEntries`] is only reachable through deserialisation: the
    // in-memory store evicts instead of refusing, so the bound is enforced on the way in from a
    // payload. The code string comes from the real error, which is what makes this reachability and
    // not a construction.
    let entries = (0..=MAX_SATISFACTION_ENTRIES)
        .map(|index| format!(r#"{{"tick":{index},"session":"s","rating":3,"comment":""}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let payload = format!(r#"{{"entries":[{entries}],"dropped":0}}"#);
    let error = serde_json::from_str::<SatisfactionLog>(&payload)
        .expect_err("a payload above the bound is refused");
    let text = error.to_string();
    let expected = SatisfactionErrorCode::TooManyEntries;
    assert!(text.contains(expected.as_str()), "unexpected error: {text}");
    seen.insert(expected);

    let all: BTreeSet<SatisfactionErrorCode> = SatisfactionErrorCode::ALL.iter().copied().collect();
    assert_eq!(seen, all, "every declared code is reachable");
    assert_eq!(all.len(), 8);
}
