//! What the AI sidecar is currently doing, as one small struct.
//!
//! # Why this module exists
//!
//! A host has to answer one question on a dashboard and in a health check: *is the
//! sidecar usable right now, and if not, why not?* The answer is a fold over a few
//! facts the queue already tracks plus the model id `app-api` selected. Computing it
//! here — instead of at each dashboard — means the "degraded" threshold is defined
//! once and cannot drift between the CLI, the TUI and any future web view.
//!
//! # Boundary
//!
//! * Read-only: [`AiStatusSnapshot`] is a value, never live state. Nothing here can
//!   start, stop or retune a request.
//! * It contains no clock reading and no timing: the latency it reports is the one
//!   the backend measured, copied through from [`crate::queue::AiCounters`].
//! * It names a *mode*, not a promise. `Ready` with a failing streak is
//!   contradictory by construction, which is exactly why the classification order
//!   below is fixed and tested.

use std::fmt;

use crate::queue::{AiCounters, AiQueueSettings};

/// How many consecutive failures move the sidecar from `Degraded` to `Failing`.
///
/// Three: one failure is noise, two is a bad patch of ticks, three is a sidecar that
/// is not coming back on its own.
pub const FAILING_AFTER_CONSECUTIVE_FAILURES: u32 = 3;

/// What the sidecar is doing, as one of five named states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AiMode {
    /// AI planning is switched off by configuration.
    Disabled,
    /// AI is switched on but no model is configured, so nothing can be sent.
    NoModel,
    /// A model is configured and the most recent attempt succeeded.
    Ready,
    /// A model is configured; the most recent attempt failed, but the streak is
    /// short enough that a retry is still reasonable.
    Degraded,
    /// A model is configured and failures have repeated: retries are no longer
    /// expected to help without intervention.
    Failing,
}

impl AiMode {
    /// Every mode, from least to most available.
    pub const ALL: [Self; 5] = [
        Self::Disabled,
        Self::NoModel,
        Self::Degraded,
        Self::Failing,
        Self::Ready,
    ];

    /// Stable snake_case name for logs, metrics and the status line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::NoModel => "no_model",
            Self::Ready => "ready",
            Self::Degraded => "degraded",
            Self::Failing => "failing",
        }
    }

    /// Whether the sidecar can serve a request in this mode.
    ///
    /// `Degraded` counts as serving: a failed attempt does not make the next one
    /// impossible.
    #[must_use]
    pub const fn is_serving(self) -> bool {
        matches!(self, Self::Ready | Self::Degraded)
    }
}

impl fmt::Display for AiMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One immutable status reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiStatusSnapshot {
    /// Whether AI planning is switched on.
    pub enabled: bool,
    /// The classified mode; derived from the fields below by [`Self::classify`].
    pub mode: AiMode,
    /// Requests admitted but not yet handed to the transport.
    pub queued: u32,
    /// Requests handed to the transport and not yet finished.
    pub in_flight: u32,
    /// Model proposals the simulation accepted.
    pub accepted: u64,
    /// Model proposals the simulation rejected.
    pub rejected: u64,
    /// Model proposals that arrived stale.
    pub expired: u64,
    /// Requests the queue refused to admit.
    pub dropped: u64,
    /// The most recent failure code, if any.
    pub last_error: Option<String>,
    /// The model identifier in use, if one was selected.
    pub model_id: Option<String>,
    /// The backend-reported total latency of the most recent response.
    pub last_latency_ms: Option<u32>,
}

impl AiStatusSnapshot {
    /// Classify the mode from the facts a host actually has.
    ///
    /// The order is the specification: a disabled sidecar is `Disabled` even if its
    /// history is full of failures; a missing model is `NoModel` rather than
    /// `Failing`, because no amount of retrying will find a model. Only then does
    /// the failure streak decide between `Failing` and `Degraded`, and `Ready`
    /// requires no failure at all since the last success.
    #[must_use]
    pub fn classify(
        enabled: bool,
        model_id: Option<&str>,
        last_error: Option<&str>,
        consecutive_failures: u32,
    ) -> AiMode {
        if !enabled {
            return AiMode::Disabled;
        }
        match model_id {
            None => return AiMode::NoModel,
            Some("") => return AiMode::NoModel,
            Some(_) => {}
        }
        if consecutive_failures >= FAILING_AFTER_CONSECUTIVE_FAILURES {
            return AiMode::Failing;
        }
        if last_error.is_some() {
            return AiMode::Degraded;
        }
        AiMode::Ready
    }

    /// Build a snapshot from a queue's counters and settings.
    #[must_use]
    pub fn from_queue(
        counters: &AiCounters,
        settings: &AiQueueSettings,
        model_id: Option<&str>,
        last_error: Option<&str>,
        consecutive_failures: u32,
    ) -> Self {
        Self {
            enabled: settings.enabled,
            mode: Self::classify(settings.enabled, model_id, last_error, consecutive_failures),
            queued: counters.queued,
            in_flight: counters.in_flight,
            accepted: counters.accepted,
            rejected: counters.rejected,
            expired: counters.expired,
            dropped: counters.dropped,
            last_error: last_error.map(ToOwned::to_owned),
            model_id: model_id.map(ToOwned::to_owned),
            last_latency_ms: counters.last_latency_ms,
        }
    }

    /// Whether the sidecar can serve a request now.
    #[must_use]
    pub fn is_serving(&self) -> bool {
        self.mode.is_serving()
    }
}

impl fmt::Display for AiStatusSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "ai: {} (queued {}, in flight {}, accepted {}, rejected {}, expired {}, dropped {})",
            self.mode,
            self.queued,
            self.in_flight,
            self.accepted,
            self.rejected,
            self.expired,
            self.dropped
        )
    }
}
