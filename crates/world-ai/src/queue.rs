//! The bounded, deterministic gate in front of the sidecar.
//!
//! # Why this module exists
//!
//! The simulation ticks far faster than a model answers, so "a being wants a
//! decision" and "a request is sent" cannot be the same event. Without one owner of
//! that difference the process either floods the backend or silently stops asking
//! questions after the first slow tick. This module is that owner: it decides which
//! requests are admitted, which are dropped and *why*, and it keeps the counters an
//! operator needs to see that decision.
//!
//! # Boundary
//!
//! * Admission only. The queue does not call the model, does not parse replies and
//!   does not build proposals; `app-api` drives it with
//!   [`ContextView::to_request`](crate::context::ContextView::to_request) and
//!   [`crate::proposal`], then reports the outcome back through
//!   [`AiQueue::on_started`], [`AiQueue::record_model_response`] and
//!   [`AiQueue::on_failed`].
//! * No clock, no thread, no timer. `plan_tick` is advanced by the caller passing
//!   the tick and the world day; that makes a replay of a session produce the same
//!   admission decisions and the same identifiers.
//! * `last_latency_ms` is *reported* by the backend in
//!   [`model_client::ModelResponse::latency`] and copied here verbatim. This crate
//!   never measures elapsed time, so the number cannot become a second, unstated
//!   clock.
//!
//! # Deduplication
//!
//! A key is `(world, subject, kind)`. A key already planned this tick, already
//! queued, or already in flight is dropped as
//! [`QueueDropReason::DuplicateInFlight`]: one being gets at most one pending
//! decision, so a late reply cannot overwrite a newer intention and a burst of
//! ticks cannot multiply a subject's request budget.

use std::collections::BTreeMap;

use model_client::ModelResponse;
use thiserror::Error;
use world_domain::{EntityId, PROPOSAL_KIND_BEING_ACTION, Tick, WorldId};

use crate::context::ContextView;
use crate::status::AiStatusSnapshot;

/// How many queue events are retained when the caller never drains them.
///
/// A generous bound rather than unbounded growth: a host that forgets to drain
/// loses the oldest events instead of growing without limit, and the counters —
/// which are what decisions are audited by — remain exact.
pub const MAX_RECORDED_EVENTS: usize = 4096;

/// The identity a request is deduplicated by.
///
/// `kind` is a plain string so the queue never has to depend on the proposal
/// vocabulary; the only kind this crate ever plans is
/// [`PROPOSAL_KIND_BEING_ACTION`], which callers should pass.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestKey {
    /// The world the request is about.
    pub world_id: WorldId,
    /// The subject the request decides for.
    pub subject_id: EntityId,
    /// What is being asked for. Proposal kind identifier, never free text.
    pub kind: String,
}

impl RequestKey {
    /// Build a deduplication key.
    #[must_use]
    pub fn new(world_id: WorldId, subject_id: EntityId, kind: impl Into<String>) -> Self {
        Self {
            world_id,
            subject_id,
            kind: kind.into(),
        }
    }

    /// The proposal kind this crate plans, as the conventional key value.
    #[must_use]
    pub fn being_action(world_id: WorldId, subject_id: EntityId) -> Self {
        Self::new(world_id, subject_id, PROPOSAL_KIND_BEING_ACTION)
    }
}

/// A request the queue admitted, ready for `app-api` to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedRequest {
    /// What the request is for, and the key later deduplication uses.
    pub key: RequestKey,
    /// The correlation id to put on the [`model_client::ModelRequest`].
    ///
    /// Deterministic from the key, the tick and how many requests this queue has
    /// issued, so a replay of the same plan produces the same ids.
    pub request_id: String,
}

/// Something that happened to a request.
///
/// Reported in order through [`AiQueue::drain_events`]. `Accepted`, `Rejected` and
/// `Expired` are *proposal* outcomes and are counted in
/// [`AiCounters`] rather than repeated as events: a proposal intake already logs
/// them, and duplicating a per-proposal event here would double the volume of the
/// busiest channel for no new information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiQueueEvent {
    /// A request was admitted and is now queued.
    Submitted {
        /// What was submitted.
        key: RequestKey,
        /// The admitted request's correlation id.
        request_id: String,
    },
    /// A request was not admitted.
    Dropped {
        /// What was refused.
        key: RequestKey,
        /// Why.
        reason: QueueDropReason,
    },
    /// A queued request was handed to the transport.
    Started {
        /// The request's correlation id.
        request_id: String,
    },
    /// A request's round trip finished, successfully or not.
    Completed {
        /// The request's correlation id.
        request_id: String,
    },
    /// A request failed before a proposal could be built.
    Failed {
        /// The request's correlation id.
        request_id: String,
        /// Stable failure code, as reported by the caller.
        code: String,
    },
}

impl AiQueueEvent {
    /// A stable, greppable code for logs.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Submitted { .. } => "submitted",
            Self::Dropped { .. } => "dropped",
            Self::Started { .. } => "started",
            Self::Completed { .. } => "completed",
            Self::Failed { .. } => "failed",
        }
    }

    /// The request id the event concerns, when it has one.
    ///
    /// `Dropped` reports the key instead: there is no request id, because the
    /// request was never admitted.
    #[must_use]
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Submitted { request_id, .. }
            | Self::Started { request_id }
            | Self::Completed { request_id }
            | Self::Failed { request_id, .. } => Some(request_id),
            Self::Dropped { .. } => None,
        }
    }
}

/// Why a request was not admitted.
///
/// Five reasons, each independently reachable, each with its own counter meaning.
/// They are the whole vocabulary of "we chose not to ask"; a caller that cannot say
/// which one applies has not finished deciding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QueueDropReason {
    /// This subject already has a request pending for this kind.
    DuplicateInFlight,
    /// This tick's request budget is spent.
    PerTickBudgetExhausted,
    /// This world day's request budget is spent.
    WorldDayBudgetExhausted,
    /// The outstanding queue (queued plus in flight) is at its depth bound.
    QueueFull,
    /// AI is switched off.
    NotEnabled,
}

impl QueueDropReason {
    /// Every reason, in the order they are checked for a fresh request.
    pub const ALL: [Self; 5] = [
        Self::NotEnabled,
        Self::DuplicateInFlight,
        Self::QueueFull,
        Self::PerTickBudgetExhausted,
        Self::WorldDayBudgetExhausted,
    ];

    /// Stable snake_case name for logs and counters.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DuplicateInFlight => "duplicate_in_flight",
            Self::PerTickBudgetExhausted => "per_tick_budget_exhausted",
            Self::WorldDayBudgetExhausted => "world_day_budget_exhausted",
            Self::QueueFull => "queue_full",
            Self::NotEnabled => "not_enabled",
        }
    }
}

/// The admission limits.
///
/// Defaults are the contract's: two requests in flight, eight a tick, 240 a world
/// day, a depth of 64, a twenty-second transport timeout and a sixty-tick proposal
/// life. `enabled` defaults to `false` so a host must opt in explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct AiQueueSettings {
    /// Whether AI planning is switched on at all.
    pub enabled: bool,
    /// How many requests the transport may hold outstanding at once.
    ///
    /// Not an admission budget: it is exposed through [`AiQueue::can_start`] so
    /// the runner stops pulling from the queue instead of dropping work the
    /// budgets already paid for.
    pub max_in_flight: u32,
    /// How many requests may be admitted per tick.
    pub max_requests_per_tick: u32,
    /// How many requests may be admitted per world day.
    pub max_requests_per_world_day: u32,
    /// How many requests may be queued or in flight at once.
    pub max_queue_depth: u32,
    /// Transport timeout to put on each request, in milliseconds.
    pub request_timeout_ms: u64,
    /// How long a proposal stays valid, in ticks.
    pub expiry_ticks: u32,
}

impl Default for AiQueueSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            max_in_flight: 2,
            max_requests_per_tick: 8,
            max_requests_per_world_day: 240,
            max_queue_depth: 64,
            request_timeout_ms: 20_000,
            expiry_ticks: crate::proposal::DEFAULT_EXPIRY_TICKS,
        }
    }
}

impl AiQueueSettings {
    /// Reject settings that cannot express at least one request.
    ///
    /// A zero depth, budget or timeout is not a policy, it is a misconfiguration
    /// that would look exactly like "the model is down". Failing here — when AI is
    /// switched on — turns that into one named error at startup instead of a
    /// silently dead channel later.
    pub fn validate(&self) -> Result<(), AiQueueError> {
        let counters = [
            ("max_in_flight", self.max_in_flight),
            ("max_requests_per_tick", self.max_requests_per_tick),
            (
                "max_requests_per_world_day",
                self.max_requests_per_world_day,
            ),
            ("max_queue_depth", self.max_queue_depth),
        ];
        for (field, value) in counters {
            if value == 0 {
                return Err(AiQueueError::ZeroLimit { field });
            }
        }
        if self.request_timeout_ms == 0 {
            return Err(AiQueueError::ZeroLimit {
                field: "request_timeout_ms",
            });
        }
        if self.expiry_ticks == 0 {
            return Err(AiQueueError::ZeroLimit {
                field: "expiry_ticks",
            });
        }
        Ok(())
    }
}

/// A snapshot of the counters a host reports on.
///
/// `queued` and `in_flight` are live gauges; the rest are monotonic since the
/// queue was created.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AiCounters {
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
    /// Requests this queue refused to admit.
    pub dropped: u64,
    /// The backend-reported total latency of the most recent response, in
    /// milliseconds. `None` until a response has been recorded.
    pub last_latency_ms: Option<u32>,
}

/// Why the queue configuration was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AiQueueError {
    /// A limit that must be positive was zero.
    #[error("`{field}` must be greater than zero")]
    ZeroLimit {
        /// The offending field.
        field: &'static str,
    },
}

/// The admission queue.
///
/// Construction cannot fail — a disabled queue with default settings is valid — but
/// enabling one validates its limits; see [`AiQueue::set_enabled`].
#[derive(Debug, Clone)]
pub struct AiQueue {
    settings: AiQueueSettings,
    queued: BTreeMap<String, RequestKey>,
    in_flight: BTreeMap<String, RequestKey>,
    counters: AiCounters,
    events: Vec<AiQueueEvent>,
    last_error: Option<String>,
    consecutive_failures: u32,
    tick: Tick,
    world_day: u32,
    planned_this_tick: u32,
    requests_this_world_day: u32,
    issued: u64,
}

impl AiQueue {
    /// A queue at [`Tick::ZERO`] with the given settings.
    #[must_use]
    pub fn new(settings: AiQueueSettings) -> Self {
        Self {
            settings,
            queued: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            counters: AiCounters::default(),
            events: Vec::new(),
            last_error: None,
            consecutive_failures: 0,
            tick: Tick::ZERO,
            world_day: 0,
            planned_this_tick: 0,
            requests_this_world_day: 0,
            issued: 0,
        }
    }

    /// The active settings.
    #[must_use]
    pub fn settings(&self) -> &AiQueueSettings {
        &self.settings
    }

    /// Switch planning on or off.
    ///
    /// Enabling validates the settings: a queue that cannot ever admit a request is
    /// a configuration error, not a working queue that happens to be idle.
    /// Disabling always succeeds and keeps counters, so an operator can see the
    /// history across a switch.
    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), AiQueueError> {
        if enabled && !self.settings.enabled {
            self.settings.validate()?;
        }
        self.settings.enabled = enabled;
        Ok(())
    }

    /// Whether the transport should pull another request right now.
    ///
    /// `max_in_flight` lives here rather than in [`Self::plan_tick`]: exceeding it
    /// is a reason to wait, not a reason to refuse work the budgets already paid
    /// for.
    #[must_use]
    pub fn can_start(&self) -> bool {
        self.settings.enabled && (self.in_flight.len() as u32) < self.settings.max_in_flight
    }

    /// Decide whether this context becomes a request this tick.
    ///
    /// Returns at most one request: one being is asked one question per tick. The
    /// `Vec` is there so a host can collect plans for several subjects into one
    /// stream without an `Option` dance.
    ///
    /// Refusal order is fixed — disabled, duplicate, depth, per-tick budget,
    /// per-day budget — so the same inputs always report the same reason. The
    /// world day is advanced here: a day change resets only the daily budget, and a
    /// tick change resets only the per-tick budget, so a replay that skips days
    /// cannot silently refill the tick budget.
    pub fn plan_tick(
        &mut self,
        ctx: &ContextView,
        kind: &str,
        world_day: u32,
    ) -> Vec<PlannedRequest> {
        self.observe_tick(ctx.tick, world_day);
        let key = RequestKey::new(ctx.world_id, ctx.subject.being_id, kind);

        if !self.settings.enabled {
            self.deny(key, QueueDropReason::NotEnabled);
            return Vec::new();
        }
        if self.contains_key(&key) {
            self.deny(key, QueueDropReason::DuplicateInFlight);
            return Vec::new();
        }
        let outstanding = self.queued.len() + self.in_flight.len();
        if outstanding >= self.settings.max_queue_depth as usize {
            self.deny(key, QueueDropReason::QueueFull);
            return Vec::new();
        }
        if self.planned_this_tick >= self.settings.max_requests_per_tick {
            self.deny(key, QueueDropReason::PerTickBudgetExhausted);
            return Vec::new();
        }
        if self.requests_this_world_day >= self.settings.max_requests_per_world_day {
            self.deny(key, QueueDropReason::WorldDayBudgetExhausted);
            return Vec::new();
        }

        let request_id = self.next_request_id(&key, ctx.tick);
        self.queued.insert(request_id.clone(), key.clone());
        self.planned_this_tick += 1;
        self.requests_this_world_day += 1;
        self.push_event(AiQueueEvent::Submitted {
            key: key.clone(),
            request_id: request_id.clone(),
        });
        vec![PlannedRequest { key, request_id }]
    }

    /// Mark a planned request as handed to the transport.
    ///
    /// Unknown ids are ignored: a duplicate start must not invent a request or
    /// inflate `in_flight`.
    pub fn on_started(&mut self, request_id: &str) {
        if let Some(key) = self.queued.remove(request_id) {
            self.in_flight.insert(request_id.to_owned(), key);
            self.push_event(AiQueueEvent::Started {
                request_id: request_id.to_owned(),
            });
        }
    }

    /// Mark a request as no longer outstanding, whatever its outcome.
    ///
    /// Clears the failure streak: the streak counts *consecutive* failures, and a
    /// finished round trip is evidence the sidecar is talking again.
    pub fn on_finished(&mut self, request_id: &str) {
        let from_flight = self.in_flight.remove(request_id).is_some();
        let from_queue = self.queued.remove(request_id).is_some();
        if from_flight || from_queue {
            self.consecutive_failures = 0;
            self.push_event(AiQueueEvent::Completed {
                request_id: request_id.to_owned(),
            });
        }
    }

    /// Finish a request and record the latency the backend reported.
    ///
    /// The latency is copied from [`model_client::Latency::total_ms`] verbatim and
    /// is the only way `last_latency_ms` is ever set — this crate has no clock to
    /// measure its own, and a locally measured number would quietly disagree with
    /// the backend's.
    pub fn record_model_response(&mut self, request_id: &str, response: &ModelResponse) {
        self.counters.last_latency_ms =
            Some(u32::try_from(response.latency.total_ms).unwrap_or(u32::MAX));
        self.on_finished(request_id);
    }

    /// Mark a request as failed.
    ///
    /// Recorded even for unknown ids: a failure arriving after a timeout sweep is
    /// still a fact about the sidecar, and the error text is what an operator needs
    /// to see. `code` is a stable string from the caller, never a formatted message.
    pub fn on_failed(&mut self, request_id: &str, code: &str) {
        let _ = self.in_flight.remove(request_id);
        let _ = self.queued.remove(request_id);
        self.last_error = Some(code.to_owned());
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.push_event(AiQueueEvent::Failed {
            request_id: request_id.to_owned(),
            code: code.to_owned(),
        });
    }

    /// Count a model proposal the simulation accepted.
    pub fn record_accepted(&mut self) {
        self.counters.accepted = self.counters.accepted.saturating_add(1);
    }

    /// Count a model proposal the simulation rejected.
    pub fn record_rejected(&mut self) {
        self.counters.rejected = self.counters.rejected.saturating_add(1);
    }

    /// Count a model proposal that arrived stale.
    pub fn record_expired(&mut self) {
        self.counters.expired = self.counters.expired.saturating_add(1);
    }

    /// The current counters.
    #[must_use]
    pub fn counters(&self) -> AiCounters {
        let mut counters = self.counters;
        counters.queued = u32::try_from(self.queued.len()).unwrap_or(u32::MAX);
        counters.in_flight = u32::try_from(self.in_flight.len()).unwrap_or(u32::MAX);
        counters
    }

    /// The most recent failure code, if there has been one.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// How many failures have happened since the last successful round trip.
    #[must_use]
    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    /// The events recorded so far, oldest first.
    #[must_use]
    pub fn events(&self) -> &[AiQueueEvent] {
        &self.events
    }

    /// Take the recorded events, leaving the buffer empty.
    pub fn drain_events(&mut self) -> Vec<AiQueueEvent> {
        std::mem::take(&mut self.events)
    }

    /// The status view a host publishes.
    #[must_use]
    pub fn snapshot(&self, model_id: Option<&str>) -> AiStatusSnapshot {
        AiStatusSnapshot::from_queue(
            &self.counters(),
            &self.settings,
            model_id,
            self.last_error.as_deref(),
            self.consecutive_failures,
        )
    }

    /// Advance the logical tick and world day the budgets are counted against.
    fn observe_tick(&mut self, tick: Tick, world_day: u32) {
        if tick != self.tick {
            self.tick = tick;
            self.planned_this_tick = 0;
        }
        if world_day != self.world_day {
            self.world_day = world_day;
            self.requests_this_world_day = 0;
        }
    }

    /// Whether `key` is already pending, queued or in flight.
    fn contains_key(&self, key: &RequestKey) -> bool {
        self.queued.values().any(|pending| pending == key)
            || self.in_flight.values().any(|pending| pending == key)
    }

    /// Refuse a request and record why.
    fn deny(&mut self, key: RequestKey, reason: QueueDropReason) {
        self.counters.dropped = self.counters.dropped.saturating_add(1);
        self.push_event(AiQueueEvent::Dropped { key, reason });
    }

    /// Record an event, dropping the oldest if the buffer is full.
    fn push_event(&mut self, event: AiQueueEvent) {
        if self.events.len() >= MAX_RECORDED_EVENTS {
            self.events.remove(0);
        }
        self.events.push(event);
    }

    /// Mint the correlation id for a freshly admitted request.
    fn next_request_id(&mut self, key: &RequestKey, tick: Tick) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"world-ai.request.v1");
        hasher.update(key.world_id.as_bytes());
        hasher.update(&key.subject_id.raw().to_be_bytes());
        hasher.update(key.kind.as_bytes());
        hasher.update(&tick.get().to_be_bytes());
        hasher.update(&self.issued.to_be_bytes());
        self.issued += 1;
        let hex = hasher.finalize().to_hex();
        format!("req-{}", &hex.as_str()[..24])
    }
}
