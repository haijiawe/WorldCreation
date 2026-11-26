//! The recent-error ring behind the error panel (CAP-115, §4.4).
//!
//! # One source of errors
//!
//! §4.4 rules that the error panel must not invent a second error source: it reads the
//! counters plus the last N errors *that were actually surfaced*, and nothing else.
//! [`record_error`] is therefore called from the host's single `log_failure` seam (every
//! command failure) and from [`crate::ai`] when a model call fails, so the ring cannot
//! disagree with what the user saw and what the log line says.
//!
//! # What is stored, and what is not
//!
//! The ring stores the error *as the caller saw it*: code, correlation id, the source
//! that produced it, and a bounded message. It stores no clock reading (a diagnostic
//! record must not become a time source) and it redacts nothing at insertion time:
//! redaction happens once, at export, over every outbound byte (see [`super::redact`]).
//! Inserting the raw text keeps one authority for redaction instead of two.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// How many errors the panel keeps. §4.4 says "the last N"; `20` is the frozen N.
pub const MAX_RECENT_ERRORS: usize = 20;

/// A message longer than this is cut: the ring is a support aid, not a log sink.
pub const MAX_ERROR_MESSAGE_CHARS: usize = 512;

/// The suffix appended when a message had to be cut.
const TRUNCATION_SUFFIX: &str = "...";

/// One error as the panel sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecentErrorDto {
    /// Stable `SCREAMING_SNAKE_CASE` code (`PROJECTION_PAYLOAD_TOO_LARGE`, ...).
    pub code: String,
    /// The correlation id the caller got in its envelope.
    pub correlation_id: String,
    /// The command or layer that reported it (`projection_query`, `ai.drain`, ...).
    pub source: String,
    /// The message, bounded to [`MAX_ERROR_MESSAGE_CHARS`] characters.
    pub message: String,
}

static RECENT: Mutex<VecDeque<RecentErrorDto>> = Mutex::new(VecDeque::new());

/// Records one error for the panel, evicting the oldest when full.
pub fn record_error(error: &ApiError, source: &str) {
    record_error_fields(
        error.code.as_str(),
        &error.message,
        &error.correlation_id,
        source,
    );
}

/// Records one error from its parts.
///
/// [`record_error`] is the normal entry point; this exists for the AI layer, whose
/// failure is a `ModelError` first and an `ApiError` only if it reaches the seam.
pub fn record_error_fields(code: &str, message: &str, correlation_id: &str, source: &str) {
    let entry = RecentErrorDto {
        code: code.to_owned(),
        correlation_id: correlation_id.to_owned(),
        source: source.to_owned(),
        message: truncate_message(message),
    };

    let mut ring = lock();
    if ring.len() == MAX_RECENT_ERRORS {
        let _ = ring.pop_front();
    }
    ring.push_back(entry);
}

/// The ring in arrival order, oldest first.
#[must_use]
pub fn recent_errors() -> Vec<RecentErrorDto> {
    lock().iter().cloned().collect()
}

/// Empties the ring.
///
/// The host clears it when the user starts a fresh diagnostic session; the tests clear
/// it so a delta assertion cannot be polluted by an earlier test in the same binary.
pub fn reset_recent_errors() {
    lock().clear();
}

fn truncate_message(message: &str) -> String {
    if message.chars().count() <= MAX_ERROR_MESSAGE_CHARS {
        return message.to_owned();
    }
    let mut cut: String = message.chars().take(MAX_ERROR_MESSAGE_CHARS).collect();
    cut.push_str(TRUNCATION_SUFFIX);
    cut
}

/// A poisoned lock must not turn a diagnostic write into a panic: the ring is
/// best-effort telemetry, so the data is recovered instead of unwrapped.
fn lock() -> std::sync::MutexGuard<'static, VecDeque<RecentErrorDto>> {
    RECENT.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ring is process-wide, and Rust runs a binary's tests on parallel threads:
    /// each test here takes this lock so a reset/observe pair cannot interleave with
    /// the next test's writes.
    static RING_LOCK: Mutex<()> = Mutex::new(());

    fn ring() -> std::sync::MutexGuard<'static, ()> {
        RING_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    #[test]
    fn a_recorded_error_keeps_its_code_and_correlation_id() {
        let _guard = ring();
        reset_recent_errors();
        let error = ApiError::internal("boom", "studio-abc-1");
        record_error(&error, "projection_query");

        let entries = recent_errors();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].code, "INTERNAL");
        assert_eq!(entries[0].correlation_id, "studio-abc-1");
        assert_eq!(entries[0].source, "projection_query");
        assert_eq!(entries[0].message, "boom");
    }

    #[test]
    fn the_ring_keeps_arrival_order_and_evicts_the_oldest() {
        let _guard = ring();
        reset_recent_errors();
        for index in 0..(MAX_RECENT_ERRORS + 3) {
            record_error_fields(
                "INTERNAL",
                &format!("error-{index}"),
                &format!("cid-{index}"),
                "test",
            );
        }

        let entries = recent_errors();
        assert_eq!(entries.len(), MAX_RECENT_ERRORS);
        assert_eq!(
            entries.first().map(|entry| entry.message.as_str()),
            Some("error-3"),
            "the three oldest entries must be gone"
        );
        let newest = format!("error-{}", MAX_RECENT_ERRORS + 2);
        assert_eq!(
            entries.last().map(|entry| entry.message.as_str()),
            Some(newest.as_str())
        );
    }

    #[test]
    fn a_long_message_is_cut_at_the_documented_bound() {
        let _guard = ring();
        reset_recent_errors();
        let long = "x".repeat(MAX_ERROR_MESSAGE_CHARS + 40);
        record_error_fields("INTERNAL", &long, "cid", "test");

        let entries = recent_errors();
        let message = &entries[0].message;
        assert!(
            message.chars().count() <= MAX_ERROR_MESSAGE_CHARS + TRUNCATION_SUFFIX.len(),
            "message must stay bounded, got {} chars",
            message.chars().count()
        );
        assert!(message.ends_with(TRUNCATION_SUFFIX));
    }

    #[test]
    fn a_message_at_the_bound_is_not_marked_as_truncated() {
        let _guard = ring();
        reset_recent_errors();
        let exact = "y".repeat(MAX_ERROR_MESSAGE_CHARS);
        record_error_fields("INTERNAL", &exact, "cid", "test");

        assert_eq!(recent_errors()[0].message, exact);
    }
}
