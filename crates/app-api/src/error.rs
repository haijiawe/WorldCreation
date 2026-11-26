//! Stable error surface of the application API.
//!
//! These codes are part of the public contract: the UI, the CLI and the tests all
//! match on them. Adding a variant is a contract change; renaming one is a break.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Stable, machine-readable error codes.
///
/// Serialized in SCREAMING_SNAKE_CASE on purpose: they are wire values, not display text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// The caller passed an argument that is structurally wrong or out of range.
    InvalidArgument,
    /// The capability check rejected the call.
    PermissionDenied,
    /// A model proposal arrived for a tick it no longer applies to.
    StaleProposal,
    /// The model backend is not available (offline, crashed, not configured).
    ModelUnavailable,
    /// The simulation cannot keep up with the requested speed.
    Backpressure,
    /// A snapshot failed its integrity check.
    SnapshotCorrupt,
    /// The caller's `expected_revision` no longer matches the live revision.
    ///
    /// See `docs/05-domain-runtime-contracts.md` §6.1: the command envelope
    /// carries `expected_revision`, and a mismatch means the caller decided
    /// against a world state that has since moved on.
    StaleRevision,
    /// The snapshot was written by a `schema_version` this build cannot read.
    ///
    /// See `docs/10-performance-budgets-and-transport.md` §2.4: unknown versions
    /// are rejected, never guessed at field by field. Reading it needs a newer
    /// build or a migration, not a retry.
    SnapshotVersionUnsupported,
    /// A projection payload exceeded the transport budget for its view.
    ///
    /// See `docs/10-performance-budgets-and-transport.md` §3: the caller degrades
    /// to a paged / windowed request for the same data.
    ProjectionPayloadTooLarge,
    /// Anything else. Detail lives in `message`, never in the code.
    Internal,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::InvalidArgument => "INVALID_ARGUMENT",
            ErrorCode::PermissionDenied => "PERMISSION_DENIED",
            ErrorCode::StaleProposal => "STALE_PROPOSAL",
            ErrorCode::ModelUnavailable => "MODEL_UNAVAILABLE",
            ErrorCode::Backpressure => "BACKPRESSURE",
            ErrorCode::SnapshotCorrupt => "SNAPSHOT_CORRUPT",
            ErrorCode::StaleRevision => "STALE_REVISION",
            ErrorCode::SnapshotVersionUnsupported => "SNAPSHOT_VERSION_UNSUPPORTED",
            ErrorCode::ProjectionPayloadTooLarge => "PROJECTION_PAYLOAD_TOO_LARGE",
            ErrorCode::Internal => "INTERNAL",
        }
    }

    /// Whether a UI may retry the *same logical request* after refreshing its
    /// local view, or whether the code is terminal for that request.
    ///
    /// The dividing line is deliberate and narrow: a code is retryable only when
    /// the caller can deterministically rebuild a valid request from information
    /// the failure itself points at — a fresher `Revision`, a smaller page —
    /// without a new authoritative decision. Anything that needs a new decision
    /// (new proposal content, a new capability grant, a newer build) must go back
    /// through the user or the planner, otherwise an automatic retry loop would
    /// spin forever against a condition that cannot change.
    ///
    /// This is frozen data, not policy an implementation may reinterpret; a UI
    /// that retries a terminal code is out of contract.
    ///
    /// | code | retryable | why |
    /// | --- | --- | --- |
    /// | `INVALID_ARGUMENT` | no | validation is deterministic; the same request fails again |
    /// | `PERMISSION_DENIED` | no | a capability grant does not appear by waiting |
    /// | `STALE_PROPOSAL` | no | a proposal is tied to `base_tick`/`context_hash`; re-sending it is re-deciding, and auto-retry would loop (`docs/05` §6.2) |
    /// | `MODEL_UNAVAILABLE` | yes | backend outage is transient; retry once it is back |
    /// | `BACKPRESSURE` | yes | the simulation is behind, not wrong; retry later or slower |
    /// | `SNAPSHOT_CORRUPT` | no | re-reading the same bytes re-fails; recovery is falling back to the previous verified generation, not a retry (`docs/10` §2.3) |
    /// | `STALE_REVISION` | yes | the documented path is "refresh, then retry the command with the new `expected_revision`" (`docs/05` §6.1) |
    /// | `SNAPSHOT_VERSION_UNSUPPORTED` | no | needs a newer build or a migration, not time (`docs/10` §2.4) |
    /// | `PROJECTION_PAYLOAD_TOO_LARGE` | yes | the documented fallback is a paged/windowed request for the same data (`docs/10` §3) |
    /// | `INTERNAL` | no | unclassified by construction: a blind retry is a guess, so the UI surfaces it instead |
    pub const fn is_retryable(self) -> bool {
        match self {
            ErrorCode::ModelUnavailable
            | ErrorCode::Backpressure
            | ErrorCode::StaleRevision
            | ErrorCode::ProjectionPayloadTooLarge => true,
            ErrorCode::InvalidArgument
            | ErrorCode::PermissionDenied
            | ErrorCode::StaleProposal
            | ErrorCode::SnapshotCorrupt
            | ErrorCode::SnapshotVersionUnsupported
            | ErrorCode::Internal => false,
        }
    }
}

/// The single error shape returned across the process boundary.
///
/// `correlation_id` lets a user-visible failure be traced back to one log record;
/// it is always present, including in nested causes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    pub correlation_id: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub details: Option<serde_json::Value>,
}

impl ApiError {
    pub fn new(
        code: ErrorCode,
        message: impl Into<String>,
        correlation_id: impl Into<String>,
    ) -> Self {
        ApiError {
            code,
            message: message.into(),
            correlation_id: correlation_id.into(),
            details: None,
        }
    }

    pub fn invalid_argument(message: impl Into<String>, correlation_id: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgument, message, correlation_id)
    }

    pub fn internal(message: impl Into<String>, correlation_id: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message, correlation_id)
    }

    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} [{}]: {}",
            self.code.as_str(),
            self.correlation_id,
            self.message
        )
    }
}

impl std::error::Error for ApiError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_serialize_as_wire_values() {
        let json = serde_json::to_string(&ErrorCode::StaleProposal).expect("serialize");
        assert_eq!(json, "\"STALE_PROPOSAL\"");
        let json = serde_json::to_string(&ErrorCode::InvalidArgument).expect("serialize");
        assert_eq!(json, "\"INVALID_ARGUMENT\"");
    }

    #[test]
    fn api_error_omits_absent_details() {
        let err = ApiError::invalid_argument("bad view_mode", "corr-1");
        let value = serde_json::to_value(&err).expect("serialize");
        assert!(value.get("details").is_none());
        assert_eq!(value["code"], "INVALID_ARGUMENT");
        assert_eq!(value["correlation_id"], "corr-1");
    }

    #[test]
    fn display_carries_code_and_correlation_id() {
        let err = ApiError::new(ErrorCode::Backpressure, "tick budget exceeded", "corr-9");
        let text = err.to_string();
        assert!(text.contains("BACKPRESSURE"));
        assert!(text.contains("corr-9"));
    }

    /// Every code with its frozen wire string, in declaration order. This table
    /// is the Rust-side twin of `FROZEN_ERROR_CODES` in
    /// `packages/contracts/src/contract.test.ts`: the wire vocabulary may only
    /// change when a human edits both lists on purpose.
    const FROZEN_WIRE_CODES: [(ErrorCode, &str); 10] = [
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

    #[test]
    fn every_code_has_one_distinct_frozen_wire_string() {
        assert_eq!(FROZEN_WIRE_CODES.len(), 10, "the vocabulary has ten codes");
        for (code, wire) in FROZEN_WIRE_CODES {
            assert_eq!(code.as_str(), wire, "as_str() for {code:?}");
            let json = serde_json::to_string(&code).expect("serialize");
            assert_eq!(json, format!("\"{wire}\""), "serde wire value for {code:?}");
        }
        let mut wires: Vec<&str> = FROZEN_WIRE_CODES.iter().map(|(_, wire)| *wire).collect();
        wires.sort_unstable();
        wires.dedup();
        assert_eq!(wires.len(), 10, "no two codes may share a wire string");
    }

    #[test]
    fn wire_strings_round_trip_back_to_their_variant() {
        // The UI sends these strings back; a typo in `as_str` or in the serde
        // rename would turn an accepted request into a parse failure.
        for (code, wire) in FROZEN_WIRE_CODES {
            let parsed: ErrorCode =
                serde_json::from_value(serde_json::Value::String(wire.to_owned()))
                    .expect("deserialize");
            assert_eq!(parsed, code, "{wire} must parse back to {code:?}");
        }
    }

    #[test]
    fn retry_classification_is_frozen() {
        // Retryable + terminal must partition all ten codes: the table in
        // `is_retryable`'s docs and this assertion have to move together.
        let retryable = [
            ErrorCode::ModelUnavailable,
            ErrorCode::Backpressure,
            ErrorCode::StaleRevision,
            ErrorCode::ProjectionPayloadTooLarge,
        ];
        for (code, _) in FROZEN_WIRE_CODES {
            assert_eq!(
                code.is_retryable(),
                retryable.contains(&code),
                "is_retryable() for {code:?}"
            );
        }
        assert_eq!(
            FROZEN_WIRE_CODES
                .iter()
                .filter(|(code, _)| code.is_retryable())
                .count(),
            retryable.len(),
            "four of the ten codes are retryable after a refresh"
        );
    }
}
