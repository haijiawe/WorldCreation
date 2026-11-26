//! The asynchronous AI layer (§4.6, §4.7).
//!
//! # What lives here, and why
//!
//! `world-ai` decides *what to ask* and *what an answer means*; it is synchronous and
//! IO-free. This module is the part that has to talk to a model backend without ever
//! making the simulation wait, so it owns exactly three things:
//!
//! - [`AiPump`], the per-`Workspace` state machine: a [`world_ai::queue::AiQueue`], the
//!   configured model, and the handle to the dedicated AI thread;
//! - [`AiStatusDto`], the frozen §4.7.1 status record the UI reads;
//! - [`AiPumpReport`], what one pump did, for the host's log line and the tick loop.
//!
//! # The one rule
//!
//! Nothing here blocks on a model. [`AiPump::dispatch`] only *sends*; [`AiPump::drain`]
//! only `try_recv`s. The only waiting in the whole AI path happens on the dedicated
//! thread inside `runtime`, which is the thread the simulation is allowed to ignore.
//!
//! # Why the counters are strings
//!
//! §4.7.1 rules that the four `u64` counters cross the wire as decimal strings while
//! `queued`/`in_flight` stay numbers. That is not a style choice: JSON numbers are
//! doubles on the web side, and a lifetime counter that silently rounds at 2^53 is a
//! support ticket nobody can reproduce. The DTO renders them with `to_string` and the UI
//! keeps them as strings.

pub mod pump;
mod runtime;

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use model_client::ModelPort;
use serde::Serialize;
use ts_rs::TS;
use world_ai::fallback::fallback_proposal;
use world_ai::narrative::{narrative_request, parse_narrative_reply};
use world_ai::proposal::{parse_reply_intent, proposal_from_response};
use world_ai::queue::{AiQueue, AiQueueSettings};
use world_domain::{PROPOSAL_KIND_BEING_ACTION, ProposalEnvelope, Tick};

use crate::error::{ApiError, ErrorCode};
use runtime::{AiEvent, AiThread};

pub use pump::{AiContext, Submission, submit_candidates};

/// The error code recorded when a request could not even be handed to the runtime.
const MODEL_UNAVAILABLE_CODE: &str = "MODEL_UNAVAILABLE";

/// Requests planned by the tick path carry the lowest priority: a human's explicit
/// question must always win over background cognition.
const PROPOSAL_PRIORITY: u8 = 0;

/// The frozen §4.7.1 status record.
///
/// Field names, their case and the four string counters are a contract with the UI;
/// see `docs` §4.7.1 and `packages/contracts`. Adding a field is allowed, renaming or
/// removing one is a breaking change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AiStatusDto {
    /// Whether the player has switched AI proposals on.
    pub enabled: bool,
    /// One of `disabled`, `no_model`, `ready`, `degraded`, `failing`.
    ///
    /// A `String` rather than an enum because that is what the UI decodes (see
    /// `apps/studio/src/ai/modes.ts`); the closed set is enforced by
    /// [`world_ai::status::AiMode`], which produces this value.
    pub mode: String,
    /// Requests admitted by the queue but not yet handed to the transport.
    pub queued: u32,
    /// Requests currently awaiting a model answer.
    pub in_flight: u32,
    /// Model proposals the simulation applied, as a decimal string.
    pub proposals_accepted: String,
    /// Model proposals the simulation refused, as a decimal string.
    pub proposals_rejected: String,
    /// Proposals that arrived after their expiry tick, as a decimal string.
    pub proposals_expired: String,
    /// Requests the queue refused to plan (full, over budget, duplicate), as a decimal
    /// string.
    pub requests_dropped: String,
    /// The last error code the model side reported, if any.
    pub last_error: Option<String>,
    /// The configured model id, if a model is configured.
    pub model_id: Option<String>,
    /// How long the last answered request took, as measured *by the model side*.
    ///
    /// `Option<u64>` per §4.7.1. It is the backend's own latency reading, never a
    /// wall-clock measurement taken on the tick path: a timing reading in the tick path
    /// would make the simulation non-deterministic.
    ///
    /// The TypeScript override is deliberate: `ts-rs` renders `u64` as `bigint`, but this
    /// field crosses the wire as a JSON *number* (serde_json already emits one, and a
    /// millisecond latency is far below 2^53). The four lifetime counters stay decimal
    /// strings because they can exceed that bound; this one cannot.
    #[ts(type = "number | null")]
    pub last_latency_ms: Option<u64>,
}

/// What one [`crate::workspace::Workspace::pump_ai`] call did.
///
/// Deliberately not exported to TypeScript: §4.7 ruling B says `submitted` has no wire
/// field and the UI must not display it. The host logs this instead.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AiPumpReport {
    /// Requests the queue planned this tick.
    pub planned: u32,
    /// Model answers drained this tick, successful or not.
    pub completed: u32,
    /// Proposals the simulation decided on this tick.
    pub submitted: u32,
    /// Proposals the simulation applied.
    pub accepted: u32,
    /// Proposals the simulation refused.
    pub rejected: u32,
    /// Proposals that arrived stale.
    pub expired: u32,
}

/// A configured model backend.
///
/// The port is shared (`Arc`) because the AI thread runs each call as its own task; the
/// id is what the queue reports as `model_id` and what the request is addressed to.
#[derive(Clone)]
pub struct AiModel {
    model_id: String,
    port: Arc<dyn ModelPort>,
}

impl AiModel {
    /// Wraps a port under the model id requests should name.
    pub fn new(model_id: impl Into<String>, port: Arc<dyn ModelPort>) -> Self {
        Self {
            model_id: model_id.into(),
            port,
        }
    }

    /// The model id requests are addressed to.
    #[must_use]
    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    /// The transport.
    fn port(&self) -> Arc<dyn ModelPort> {
        Arc::clone(&self.port)
    }
}

impl fmt::Debug for AiModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiModel")
            .field("model_id", &self.model_id)
            .finish_non_exhaustive()
    }
}

/// A sentence the model wrote, waiting to be paired with the envelope it justifies.
///
/// The prose is held here rather than inside the [`ProposalEnvelope`] on purpose: the
/// envelope is what crosses into `world-sim`, and text that crosses with it would land in
/// `postcard(WorldState)` and change `state_hash` for the same seed. Pairing happens by
/// [`Self::proposal_id`], which `world-ai` derives deterministically from the context, the
/// request id and the intent, so the pairing cannot silently attach prose to a different
/// decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingNarrative {
    /// The proposal this text describes.
    pub proposal_id: String,
    /// The prose, already schema-checked and size-checked.
    pub text: String,
}

/// The asynchronous half of one workspace: queue, model and the AI thread's handle.
///
/// Created once per [`crate::workspace::Workspace`] and driven once per tick by
/// `pump_ai`. The thread is started here, at construction, and never from the tick path:
/// a tick must not be allowed to pay for building a runtime.
pub struct AiPump {
    queue: AiQueue,
    model: Option<AiModel>,
    thread: Option<AiThread>,
    completed: Option<Receiver<AiEvent>>,
    startup_error: Option<String>,
    deferred: Vec<ProposalEnvelope>,
    narrative: bool,
    pending_narrative: Vec<PendingNarrative>,
}

impl Default for AiPump {
    fn default() -> Self {
        Self::new(AiQueueSettings::default())
    }
}

impl fmt::Debug for AiPump {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiPump")
            .field("queue", &self.queue.settings())
            .field("model", &self.model)
            .field("thread", &self.thread)
            .field("deferred", &self.deferred.len())
            .field("startup_error", &self.startup_error)
            .field("narrative", &self.narrative)
            .field("pending_narrative", &self.pending_narrative.len())
            .finish_non_exhaustive()
    }
}

impl AiPump {
    /// Builds the pump and starts its AI thread.
    ///
    /// A runtime that cannot be built leaves the pump in a *degraded but safe* state: the
    /// simulation still runs, `status` still answers, and `set_enabled(true)` reports the
    /// failure instead of pretending the AI works.
    #[must_use]
    pub fn new(settings: AiQueueSettings) -> Self {
        let mut pump = Self {
            queue: AiQueue::new(settings),
            model: None,
            thread: None,
            completed: None,
            startup_error: None,
            deferred: Vec::new(),
            narrative: false,
            pending_narrative: Vec::new(),
        };

        match AiThread::spawn() {
            Ok((thread, completed)) => {
                pump.thread = Some(thread);
                pump.completed = Some(completed);
            }
            Err(reason) => pump.startup_error = Some(reason),
        }

        pump
    }

    /// The frozen status record.
    #[must_use]
    pub fn status(&self) -> AiStatusDto {
        let snapshot = self.queue.snapshot(self.model_id());
        AiStatusDto {
            enabled: snapshot.enabled,
            mode: snapshot.mode.as_str().to_owned(),
            queued: snapshot.queued,
            in_flight: snapshot.in_flight,
            proposals_accepted: snapshot.accepted.to_string(),
            proposals_rejected: snapshot.rejected.to_string(),
            proposals_expired: snapshot.expired.to_string(),
            requests_dropped: snapshot.dropped.to_string(),
            last_error: snapshot.last_error.clone(),
            model_id: snapshot.model_id.clone(),
            last_latency_ms: snapshot.last_latency_ms.map(u64::from),
        }
    }

    /// Switches planning on or off.
    ///
    /// # Errors
    ///
    /// - `INTERNAL` when the AI thread could not be started at all: enabling a layer that
    ///   cannot run would be a lie.
    /// - `INVALID_ARGUMENT` when the queue settings are unusable (a zero limit).
    pub fn set_enabled(&mut self, enabled: bool) -> Result<AiStatusDto, ApiError> {
        if enabled && let Some(reason) = &self.startup_error {
            return Err(ApiError::new(
                ErrorCode::Internal,
                format!("the ai runtime is unavailable: {reason}"),
                "",
            ));
        }

        self.queue.set_enabled(enabled).map_err(|error| {
            ApiError::new(
                ErrorCode::InvalidArgument,
                format!("cannot set the ai queue enabled flag: {error}"),
                "",
            )
        })?;

        Ok(self.status())
    }

    /// Installs (or removes) the model backend.
    pub fn set_model(&mut self, model: Option<AiModel>) {
        self.model = model;
    }

    /// Replaces the queue limits, keeping the model and the thread.
    ///
    /// Limits come from the application settings, so they can change while the app runs.
    /// The counters start over with the new queue: they describe the queue that is now in
    /// use, not the one that was retired. Requests still in flight are forgotten by the
    /// queue (their answers arrive for an unknown id and are ignored), which is why this
    /// is a configuration step rather than something the tick path does.
    ///
    /// # Errors
    ///
    /// [`crate::ErrorCode::InvalidArgument`] when a limit is zero.
    pub fn reconfigure(&mut self, settings: AiQueueSettings) -> Result<AiStatusDto, ApiError> {
        settings.validate().map_err(|error| {
            ApiError::new(
                ErrorCode::InvalidArgument,
                format!("cannot configure the ai queue: {error}"),
                "",
            )
        })?;
        self.queue = AiQueue::new(settings);
        Ok(self.status())
    }

    /// The configured model id, if any.
    #[must_use]
    pub fn model_id(&self) -> Option<&str> {
        self.model.as_ref().map(AiModel::model_id)
    }

    /// Whether planning is switched on.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.queue.settings().enabled
    }

    /// Whether a tick could actually send anything: enabled, a model, and a live thread.
    #[must_use]
    pub fn can_dispatch(&self) -> bool {
        self.is_enabled() && self.model.is_some() && self.thread.is_some()
    }

    /// How many subjects one tick may plan for.
    #[must_use]
    pub fn max_contexts(&self) -> usize {
        usize::try_from(self.queue.settings().max_queue_depth).unwrap_or(0)
    }

    /// Takes back the proposals the previous tick could not hand to the simulation.
    ///
    /// A proposal is produced (possibly as a fallback) before it can be submitted, so a
    /// tick that ends between those two steps must not lose it.
    #[must_use]
    pub fn take_deferred(&mut self) -> Vec<ProposalEnvelope> {
        std::mem::take(&mut self.deferred)
    }

    /// Puts proposals back for a later tick.
    ///
    /// Used when the world thread could not answer this tick: the queue has already
    /// recorded those decisions as complete, so dropping them here would quietly lose a
    /// decision the counters have counted.
    pub fn defer(&mut self, candidates: Vec<ProposalEnvelope>) {
        self.deferred.extend(candidates);
    }

    /// Switches narrative mode: one call now answers with an intent *and* a sentence.
    ///
    /// Off by default, and off is the historical behaviour: the prompt asks for an intent
    /// only, the reply parser is [`parse_reply_intent`], and no side channel is opened. That
    /// keeps every existing world and every existing test byte-identical, and it makes the
    /// extra cost (a bigger prompt, a bigger reply, a second database file) something a
    /// player opts into rather than a silent change to an old save.
    pub fn set_narrative(&mut self, enabled: bool) {
        self.narrative = enabled;
    }

    /// Whether narrative mode is on.
    #[must_use]
    pub fn narrative(&self) -> bool {
        self.narrative
    }

    /// Takes the sentences drained this tick, for pairing with their envelopes.
    #[must_use]
    pub fn take_pending_narratives(&mut self) -> Vec<PendingNarrative> {
        std::mem::take(&mut self.pending_narrative)
    }

    /// Puts sentences back when their envelopes could not be submitted this tick.
    ///
    /// Symmetric with [`Self::defer`]: the pair must travel together, or a later tick would
    /// submit a proposal whose prose was dropped, or store prose for a proposal that was
    /// never submitted.
    pub fn restore_pending_narratives(&mut self, pending: Vec<PendingNarrative>) {
        self.pending_narrative.extend(pending);
    }

    /// Drains finished model calls, non-blocking, and turns each into a proposal.
    ///
    /// This is the only place a model answer becomes a proposal. A backend failure is not
    /// an error here: it becomes a deterministic local proposal, exactly like a refusal
    /// to plan does (§4.6). The original error code is kept on the queue so `last_error`
    /// still says why the model is being skipped.
    ///
    /// Returns how many answers were drained.
    pub fn drain(&mut self, tick: Tick, candidates: &mut Vec<ProposalEnvelope>) -> u32 {
        // Collect first, then process: the receiver borrows `self` immutably, and processing an
        // answer can now touch more of the pump than the queue (the narrative branch stashes a
        // sentence). Draining to a `Vec` keeps the borrow short and the order of answers exact.
        let mut events = Vec::new();
        if let Some(completed) = self.completed.as_ref() {
            while let Ok(event) = completed.try_recv() {
                events.push(event);
            }
        }

        let drained = u32::try_from(events.len()).unwrap_or(u32::MAX);
        for event in events {
            let view = event.context.view();
            match &event.result {
                Ok(response) => {
                    // The latency recorded here is the backend's own reading, which is
                    // what §4.7.1 asks for: the tick path never times anything.
                    self.queue
                        .record_model_response(&event.request_id, response);
                    if self.narrative {
                        self.drain_narrative(
                            view,
                            response,
                            &event.request_id,
                            event.context.world_seed(),
                            tick,
                            candidates,
                        );
                        continue;
                    }
                    match parse_reply_intent(&response.text) {
                        Ok(intent) => match proposal_from_response(view, response, intent, tick) {
                            Ok(proposal) => candidates.push(proposal),
                            Err(error) => {
                                self.queue.on_failed(&event.request_id, error.code());
                                candidates.push(fallback_proposal(
                                    view,
                                    event.context.world_seed(),
                                    tick,
                                ));
                            }
                        },
                        Err(error) => {
                            self.queue.on_failed(&event.request_id, error.code());
                            candidates.push(fallback_proposal(
                                view,
                                event.context.world_seed(),
                                tick,
                            ));
                        }
                    }
                }
                Err(error) => {
                    self.queue.on_failed(&event.request_id, error.code());
                    candidates.push(fallback_proposal(view, event.context.world_seed(), tick));
                }
            }
        }

        drained
    }

    /// Turns one narrative answer into a proposal plus its pending sentence.
    ///
    /// A refusal is total: no envelope *and* no prose, and the deterministic fallback keeps
    /// the tick moving. That is deliberate — a reply whose prose is unusable came from a
    /// model that did not follow the instruction, so its intent is not worth trusting either,
    /// and a half-used reply would be impossible to explain afterwards.
    fn drain_narrative(
        &mut self,
        view: &world_ai::context::ContextView,
        response: &model_client::ModelResponse,
        request_id: &str,
        world_seed: u64,
        tick: Tick,
        candidates: &mut Vec<ProposalEnvelope>,
    ) {
        let reply = match parse_narrative_reply(&response.text) {
            Ok(reply) => reply,
            Err(error) => {
                self.queue.on_failed(request_id, error.code());
                candidates.push(fallback_proposal(view, world_seed, tick));
                return;
            }
        };
        match proposal_from_response(view, response, reply.intent, tick) {
            Ok(proposal) => {
                // Stash before the push so the two never drift apart: the envelope and its
                // sentence are produced by the same reply, in the same step.
                self.pending_narrative.push(PendingNarrative {
                    proposal_id: proposal.proposal_id().as_str().to_owned(),
                    text: reply.text,
                });
                candidates.push(proposal);
            }
            Err(error) => {
                self.queue.on_failed(request_id, error.code());
                candidates.push(fallback_proposal(view, world_seed, tick));
            }
        }
    }

    /// Plans requests for `contexts` and hands them to the AI thread.
    ///
    /// Never blocks and never waits: the send is non-blocking, and a queue that refuses
    /// to plan (full, over budget, duplicate) simply counts a drop. Returns how many
    /// requests were planned.
    pub fn dispatch(&mut self, contexts: &[AiContext], tick: Tick, world_day: u32) -> u32 {
        let Some(model) = self.model.clone() else {
            return 0;
        };
        if !self.queue.settings().enabled {
            return 0;
        }
        let Some(thread) = self.thread.as_ref() else {
            return 0;
        };
        let timeout_ms = self.queue.settings().request_timeout_ms;

        let mut planned = 0;
        for context in contexts {
            // `can_start` is the in-flight budget; `plan_tick` owns the remaining
            // refusals. Checking it first is what keeps a planned-but-undispatched
            // request from sitting in the queue forever.
            if !self.queue.can_start() {
                break;
            }
            for request in
                self.queue
                    .plan_tick(context.view(), PROPOSAL_KIND_BEING_ACTION, world_day)
            {
                planned += 1;
                let model_request = if self.narrative {
                    narrative_request(
                        context.view(),
                        &request.request_id,
                        model.model_id(),
                        timeout_ms,
                        PROPOSAL_PRIORITY,
                    )
                } else {
                    context.view().to_request(
                        &request.request_id,
                        model.model_id(),
                        timeout_ms,
                        PROPOSAL_PRIORITY,
                    )
                };
                self.queue.on_started(&request.request_id);

                if !thread.complete(model.port(), model_request, context.clone(), timeout_ms) {
                    // The thread is gone: count the failure and fall back locally so the
                    // world still moves.
                    self.queue
                        .on_failed(&request.request_id, MODEL_UNAVAILABLE_CODE);
                    self.deferred.push(fallback_proposal(
                        context.view(),
                        context.world_seed(),
                        tick,
                    ));
                }
            }
        }

        planned
    }

    /// Records what the simulation decided about the proposals of one tick.
    pub fn record_outcomes(&mut self, submission: Submission) {
        for _ in 0..submission.accepted {
            self.queue.record_accepted();
        }
        for _ in 0..submission.rejected {
            self.queue.record_rejected();
        }
        for _ in 0..submission.expired {
            self.queue.record_expired();
        }
    }

    /// Stops the AI thread.
    pub fn shutdown(&mut self) {
        if let Some(mut thread) = self.thread.take() {
            thread.shutdown();
        }
        self.completed = None;
    }
}

impl Drop for AiPump {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use model_client::Latency;
    use model_client::mock::MockModelPort;
    use world_ai::queue::AiQueueSettings;

    #[test]
    fn a_fresh_pump_is_disabled_with_no_model() {
        let pump = AiPump::new(AiQueueSettings::default());
        let status = pump.status();

        assert!(!status.enabled);
        assert_eq!(status.mode, "disabled");
        assert_eq!(status.queued, 0);
        assert_eq!(status.in_flight, 0);
        assert_eq!(status.proposals_accepted, "0");
        assert_eq!(status.proposals_rejected, "0");
        assert_eq!(status.proposals_expired, "0");
        assert_eq!(status.requests_dropped, "0");
        assert!(status.last_error.is_none());
        assert!(status.model_id.is_none());
        assert!(status.last_latency_ms.is_none());
    }

    #[test]
    fn enabling_without_a_model_reports_no_model() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        let status = pump.set_enabled(true).expect("the queue accepts enabling");

        assert!(status.enabled);
        assert_eq!(
            status.mode, "no_model",
            "a switched-on queue without a model must not claim to be ready"
        );
        assert!(pump.set_enabled(false).is_ok());
    }

    #[test]
    fn counters_cross_the_wire_as_decimal_strings() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        pump.record_outcomes(Submission {
            submitted: 6,
            accepted: 1,
            rejected: 2,
            expired: 3,
        });

        let status = pump.status();
        assert_eq!(status.proposals_accepted, "1");
        assert_eq!(status.proposals_rejected, "2");
        assert_eq!(status.proposals_expired, "3");
        assert_eq!(
            status.queued, 0_u32,
            "the queue fields stay numbers, not strings"
        );
        assert_eq!(status.in_flight, 0_u32);
    }

    #[test]
    fn a_backend_latency_reading_reaches_the_dto_as_a_u64() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        // Drive the counter the way the drain path does, through the queue's own
        // response record, so this test pins the widening, not a literal.
        let response = model_client::ModelResponse {
            request_id: "req-0".to_string(),
            text: "{\"intent\":\"idle\"}".to_string(),
            usage: model_client::Usage {
                prompt_tokens: 1,
                completion_tokens: 1,
            },
            finish: model_client::FinishReason::Stop,
            model_id: "mock-model".to_string(),
            config_id: "mock-model@mock://local".to_string(),
            latency: Latency {
                enqueue_ms: 0,
                ttft_ms: 1,
                total_ms: 2_138,
            },
        };
        pump.queue.record_model_response("req-0", &response);

        assert_eq!(pump.status().last_latency_ms, Some(2_138_u64));
    }

    #[test]
    fn a_model_id_only_appears_once_a_model_is_installed() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        assert!(pump.status().model_id.is_none());

        let port = Arc::new(MockModelPort::from_texts(["{\"intent\":\"idle\"}"]));
        pump.set_model(Some(AiModel::new("mock-model", port)));

        assert_eq!(pump.status().model_id.as_deref(), Some("mock-model"));
        assert_eq!(
            pump.status().mode,
            "disabled",
            "installing a model does not switch planning on"
        );
    }

    #[test]
    fn dispatch_does_nothing_when_disabled() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        pump.set_model(Some(AiModel::new(
            "mock-model",
            Arc::new(MockModelPort::from_texts(["{\"intent\":\"idle\"}"])),
        )));

        assert_eq!(
            pump.dispatch(&[], Tick::new(10), 1),
            0,
            "a disabled queue plans nothing"
        );
        assert_eq!(pump.status().requests_dropped, "0");
        assert_eq!(pump.status().in_flight, 0);
    }

    #[test]
    fn an_empty_world_has_no_subjects_to_plan_for() {
        let contexts = AiContext::for_world(&world_sim::WorldState::default(), Tick::new(10), 8);
        assert!(
            contexts.is_empty(),
            "a world without beings must yield no model requests"
        );
    }
}
