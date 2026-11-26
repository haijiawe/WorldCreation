//! The closed vocabulary of runtime failures this client can report.
//!
//! One code per failure *mode*, not per call site: "the child died", "the frame was cut in half",
//! "the call outlived its budget" are four different operational facts and a caller (an audit
//! log, a retry policy, a test) must be able to tell them apart without parsing a message.
//!
//! The set is closed and stable. [`WireCode::ALL`] is the single source of truth, every code has
//! exactly one lower-snake spelling, and `the_wire_codes_are_stable` pins the spellings so a
//! rename cannot silently change what a log line or a downstream match means.

use std::fmt;

/// A closed set of wire-level failure modes.
///
/// Spec *shape* violations have their own vocabulary ([`crate::spec::SpecError`]); these are the
/// things that can only go wrong once a child process exists or is about to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WireCode {
    /// `Command::spawn` failed, or the child could not be put into the job object.
    SpawnFailed,
    /// The `initialize` handshake did not finish inside the startup budget.
    StartTimeout,
    /// A single request did not finish inside the per-call budget.
    CallTimeout,
    /// The connection was silent for longer than the idle budget, so it was torn down.
    IdleTimeout,
    /// The child exited (or closed its stdout) while the client was still using it.
    ProcessExited,
    /// A frame ended without its newline, or stdout ended mid-frame, or a frame was not UTF-8.
    BrokenFrame,
    /// A single frame exceeded the configured byte cap.
    FrameTooLarge,
    /// A complete frame was not JSON.
    MalformedJson,
    /// A complete, well-formed JSON-RPC message had the wrong shape for its kind.
    UnexpectedPayload,
    /// The `initialize` result did not carry a usable `protocolVersion`.
    HandshakeRefused,
    /// The server chose a `protocolVersion` this client does not speak.
    ProtocolVersionMismatch,
    /// The server answered a request with a JSON-RPC `error` object.
    JsonRpcError,
    /// The server sent a *request* whose method this client does not serve; it is answered with
    /// `-32601` and recorded as a [`crate::client::Notice`]. Not fatal.
    UnknownMethod,
    /// A response carried an `id` that no waiter was registered for. Not fatal.
    UnknownResponseId,
    /// The connection is already dead; further calls are refused without touching the pipe.
    AlreadyDead,
    /// Reading or writing the pipes failed at the operating-system level.
    IoError,
}

impl WireCode {
    /// Every code, in declaration order.
    pub const ALL: [Self; 16] = [
        Self::SpawnFailed,
        Self::StartTimeout,
        Self::CallTimeout,
        Self::IdleTimeout,
        Self::ProcessExited,
        Self::BrokenFrame,
        Self::FrameTooLarge,
        Self::MalformedJson,
        Self::UnexpectedPayload,
        Self::HandshakeRefused,
        Self::ProtocolVersionMismatch,
        Self::JsonRpcError,
        Self::UnknownMethod,
        Self::UnknownResponseId,
        Self::AlreadyDead,
        Self::IoError,
    ];

    /// The stable lower-snake spelling used in logs and audit records.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SpawnFailed => "spawn_failed",
            Self::StartTimeout => "start_timeout",
            Self::CallTimeout => "call_timeout",
            Self::IdleTimeout => "idle_timeout",
            Self::ProcessExited => "process_exited",
            Self::BrokenFrame => "broken_frame",
            Self::FrameTooLarge => "frame_too_large",
            Self::MalformedJson => "malformed_json",
            Self::UnexpectedPayload => "unexpected_payload",
            Self::HandshakeRefused => "handshake_refused",
            Self::ProtocolVersionMismatch => "protocol_version_mismatch",
            Self::JsonRpcError => "json_rpc_error",
            Self::UnknownMethod => "unknown_method",
            Self::UnknownResponseId => "unknown_response_id",
            Self::AlreadyDead => "already_dead",
            Self::IoError => "io_error",
        }
    }

    /// Whether observing this code means the connection can never be used again.
    ///
    /// Three codes are *message-level*: the pipe is still good, one exchange was not. A server that
    /// answers a call with a JSON-RPC error is behaving, so `json_rpc_error` must not kill the
    /// connection; a server that asks the client for a capability it does not have is answered
    /// `-32601` and the connection stays up (`unknown_method`); a stale response `id` is dropped
    /// (`unknown_response_id`). Everything else is a decision that the pipe is finished.
    pub const fn ends_connection(self) -> bool {
        !matches!(
            self,
            Self::JsonRpcError | Self::UnknownMethod | Self::UnknownResponseId
        )
    }
}

impl fmt::Display for WireCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::WireCode;
    use std::collections::BTreeSet;

    /// Frozen spellings. Changing one of these changes a log line, an audit record or a
    /// downstream `match`, so it is a breaking change and must be a visible edit to this test.
    #[test]
    fn the_wire_codes_are_stable() {
        let expected = [
            "spawn_failed",
            "start_timeout",
            "call_timeout",
            "idle_timeout",
            "process_exited",
            "broken_frame",
            "frame_too_large",
            "malformed_json",
            "unexpected_payload",
            "handshake_refused",
            "protocol_version_mismatch",
            "json_rpc_error",
            "unknown_method",
            "unknown_response_id",
            "already_dead",
            "io_error",
        ];
        assert_eq!(
            WireCode::ALL.len(),
            expected.len(),
            "a new WireCode must be added to this list too"
        );
        for (code, spelling) in WireCode::ALL.iter().zip(expected.iter()) {
            assert_eq!(
                code.as_str(),
                *spelling,
                "the closed code set and its spellings have drifted apart"
            );
            assert_eq!(
                code.to_string(),
                *spelling,
                "Display must be the spelling, not a sentence"
            );
        }
        let unique: BTreeSet<&str> = WireCode::ALL.iter().map(|code| code.as_str()).collect();
        assert_eq!(
            unique.len(),
            WireCode::ALL.len(),
            "two codes must never share a spelling"
        );
        for code in WireCode::ALL {
            assert!(
                code.as_str()
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
                "{} must stay lower_snake for log compatibility",
                code.as_str()
            );
        }
    }

    #[test]
    fn only_the_three_message_level_codes_keep_the_connection_alive() {
        for code in WireCode::ALL {
            let expected = !matches!(
                code,
                WireCode::JsonRpcError | WireCode::UnknownMethod | WireCode::UnknownResponseId
            );
            assert_eq!(
                code.ends_connection(),
                expected,
                "{} is on the wrong side of the fatal/recoverable line",
                code.as_str()
            );
        }
    }
}
