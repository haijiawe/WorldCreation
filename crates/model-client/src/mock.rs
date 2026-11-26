//! A scripted, deterministic stand-in for a real model.
//!
//! Owned by the `model-port` subagent (contract §5).
//!
//! `world-ai` and `app-api` tests must not need a model, a socket or a clock:
//! they need *this exact reply now*, then *that failure next*. [`MockModelPort`]
//! is a queue of answers consumed in call order. Every request it sees is kept,
//! so a test can assert afterwards what was asked and in which order
//! ([`MockModelPort::calls`]).
//!
//! Two behaviours matter beyond simple scripting:
//!
//! * An exhausted script is [`ModelError::Unavailable`] with a reason saying so,
//!   never a panic — the queue draining is a normal end-of-test condition.
//! * [`MockStep::Pending`] (and [`MockModelPort::with_pending`]) models a model
//!   that *never answers*. The call parks on the cancel token and returns
//!   [`ModelError::Cancelled`] when it fires. That is the fixture for
//!   "a stuck model does not stall the tick": if the host's pump blocks on the
//!   port, this step hangs the test instead of passing quietly.
//!
//! The pending path needs a Tokio runtime with a time driver (any
//! `#[tokio::test]` has one), because noticing cancellation means waiting for
//! it; nothing else in this module is time-dependent.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;

use crate::llama::wait_for_cancel;
use crate::port::{CancelToken, ModelPort};
use crate::types::{FinishReason, Latency, ModelError, ModelHealth, ModelRequest, ModelResponse};

/// The model name [`MockModelPort::from_texts`] reports as the author.
pub const MOCK_MODEL_ID: &str = "mock-model";

/// The config id [`MockModelPort::from_texts`] reports: `<model>@<base>` shaped,
/// like the real adapter's, so callers that print it are exercised too.
pub const MOCK_CONFIG_ID: &str = "mock-model@mock://local";

/// One scripted step.
#[derive(Debug, Clone)]
pub enum MockStep {
    /// Answer at once with this outcome (a reply or a scripted failure).
    Reply(Result<ModelResponse, ModelError>),
    /// Never answer: hold the call until the cancel token fires, then return
    /// [`ModelError::Cancelled`]. Ignores the request's `timeout_ms` on purpose —
    /// a stuck model is stuck, not slow.
    Pending,
}

/// A queue-driven [`ModelPort`] with no network and no clock.
#[derive(Debug)]
pub struct MockModelPort {
    /// Everything mutable, behind one lock so the `&self` trait methods work.
    inner: Mutex<Inner>,
}

/// The mutable half of a [`MockModelPort`].
#[derive(Debug)]
struct Inner {
    /// Answers not handed out yet, in order.
    steps: VecDeque<MockStep>,
    /// Every request `complete` saw, in order.
    calls: Vec<ModelRequest>,
    /// When set, every call is pending regardless of `steps`
    /// (see [`MockModelPort::with_pending`]).
    always_pending: bool,
}

impl MockModelPort {
    /// Script the port with a list of outcomes, consumed in call order.
    ///
    /// Each `Ok` reply has its empty `request_id` filled from the request that
    /// consumed it; a non-empty id is left alone, so a test can also script a
    /// deliberately mismatched reply.
    pub fn new(responses: Vec<Result<ModelResponse, ModelError>>) -> Self {
        Self::with_steps(responses.into_iter().map(MockStep::Reply))
    }

    /// Script the port with raw [`MockStep`]s, so "then it hangs" is expressible.
    pub fn with_steps(steps: impl IntoIterator<Item = MockStep>) -> Self {
        Self {
            inner: Mutex::new(Inner {
                steps: steps.into_iter().collect(),
                calls: Vec::new(),
                always_pending: false,
            }),
        }
    }

    /// Script the port with plain text replies, one per call.
    ///
    /// Replies are [`FinishReason::Stop`] with zero usage and latency, authored
    /// by [`MOCK_MODEL_ID`] at [`MOCK_CONFIG_ID`].
    pub fn from_texts(texts: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::with_steps(
            texts
                .into_iter()
                .map(|text| MockStep::Reply(Ok(text_response(text.into())))),
        )
    }

    /// A port where *every* call hangs until it is cancelled.
    ///
    /// This is the "model never answers" fixture for `app-api`: a stuck port
    /// must not stall the tick. Unlike a single [`MockStep::Pending`] entry,
    /// which is consumed once, this applies to every call the port ever sees.
    pub fn with_pending() -> Self {
        let port = Self::with_steps(std::iter::empty());
        port.lock().always_pending = true;
        port
    }

    /// Every request this port has seen, in call order.
    ///
    /// Recorded *before* the answer is handed out, so a request that is still
    /// pending already shows up here — that is how a test proves the host really
    /// did ask before giving up.
    pub fn calls(&self) -> Vec<ModelRequest> {
        self.lock().calls.clone()
    }

    /// How many scripted answers are still waiting to be consumed.
    pub fn remaining(&self) -> usize {
        self.lock().steps.len()
    }

    /// Lock the state, surviving a poisoned lock: a panic in one test's call
    /// must not turn the next call into a panic of its own.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[async_trait]
impl ModelPort for MockModelPort {
    async fn complete(
        &self,
        req: ModelRequest,
        cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError> {
        let (step, seen) = {
            let mut inner = self.lock();
            inner.calls.push(req.clone());
            let seen = inner.calls.len();
            let step = if inner.always_pending {
                Some(MockStep::Pending)
            } else {
                inner.steps.pop_front()
            };
            (step, seen)
        };

        match step {
            None => Err(ModelError::Unavailable {
                detail: format!(
                    "the mock model script is exhausted after {seen} call(s); there is no scripted answer for request {}",
                    req.request_id
                ),
            }),
            Some(MockStep::Pending) => {
                wait_for_cancel(&cancel).await;
                Err(ModelError::Cancelled)
            }
            Some(MockStep::Reply(outcome)) => outcome.map(|mut response| {
                if response.request_id.is_empty() {
                    response.request_id = req.request_id.clone();
                }
                response
            }),
        }
    }

    async fn health(&self) -> ModelHealth {
        // A scripted port is always "up": its script is not a model's health.
        ModelHealth {
            ready: true,
            model_id: Some(String::from(MOCK_MODEL_ID)),
            context_tokens: None,
            detail: String::from("mock model: scripted replies, no network"),
        }
    }
}

/// A plain text reply as [`MockModelPort::from_texts`] builds it.
fn text_response(text: String) -> ModelResponse {
    ModelResponse {
        request_id: String::new(),
        text,
        usage: Default::default(),
        finish: FinishReason::Stop,
        model_id: String::from(MOCK_MODEL_ID),
        config_id: String::from(MOCK_CONFIG_ID),
        latency: Latency::default(),
    }
}
