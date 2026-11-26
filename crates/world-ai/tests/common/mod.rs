//! Shared fixtures for the `world-ai` integration tests.
//!
//! Everything here is deliberately plain data: the crate under test is
//! deterministic, so a fixture is a value, never a builder with hidden state.

#![allow(dead_code)]

use model_client::{ChatRole, FinishReason, Latency, ModelResponse, Usage};
use world_ai::context::{ContextBeingView, ContextView};
use world_domain::{BeingIntent, EntityId, EntityKind, Tick, WorldId};

/// A fixed world id, so identifier-dependent assertions are stable.
pub fn world_id() -> WorldId {
    WorldId::from_bytes([0x11; 16])
}

/// A being id with the given counter.
pub fn being(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("a non-zero counter is a valid being")
}

/// A fixed, non-zero causal fingerprint for the default subject.
///
/// In production the simulation computes this with `subject_fingerprint`. The tests
/// only need a stable value that is not derived from [`ContextBeingView`], so that a
/// change on the view side cannot accidentally make an assertion pass.
pub const SUBJECT_STATE_HASH: [u8; 32] = [0x5A; 32];

/// The subject the default context is about.
pub fn subject() -> ContextBeingView {
    ContextBeingView {
        being_id: being(1),
        name: "Ada".to_owned(),
        location_name: "Market".to_owned(),
        hunger_bp: 3_100,
        energy_bp: 6_200,
        alive: true,
        hour: 9,
        day_of_year: 33,
        nearby_beings: 2,
    }
}

/// The context at [`Tick::new(7)`] with every intent legal.
pub fn context() -> ContextView {
    ContextView {
        world_id: world_id(),
        tick: Tick::new(7),
        revision: 3,
        subject_state_hash: SUBJECT_STATE_HASH,
        subject: subject(),
        legal_intents: BeingIntent::ALL.to_vec(),
    }
}

/// The same context with only the given intents legal.
pub fn context_allowing(intents: &[BeingIntent]) -> ContextView {
    let mut view = context();
    view.legal_intents = intents.to_vec();
    view
}

/// A well formed reply whose text is `text`.
///
/// `FinishReason::Unknown` on purpose: the cloud gateway omits `stop_reason` on
/// every reply, so this is the shape production actually sees.
pub fn response(text: &str) -> ModelResponse {
    ModelResponse {
        request_id: "req-test-1".to_owned(),
        text: text.to_owned(),
        usage: Usage {
            prompt_tokens: 120,
            completion_tokens: 9,
        },
        finish: FinishReason::Unknown,
        model_id: "mock-model".to_owned(),
        config_id: "mock@local".to_owned(),
        latency: Latency {
            enqueue_ms: 1,
            ttft_ms: 4,
            total_ms: 7,
        },
    }
}

/// A reply that says `intent` and reports `finish`.
pub fn response_with_intent(intent: BeingIntent, finish: FinishReason) -> ModelResponse {
    let mut reply = response(&format!("{{\"intent\":\"{}\"}}", intent.as_str()));
    reply.finish = finish;
    reply
}

/// The message texts of a request, in order.
pub fn message_texts(messages: &[model_client::ChatMessage]) -> Vec<&str> {
    messages
        .iter()
        .map(|message| message.content.as_str())
        .collect()
}

/// Whether any message carries `role`.
pub fn has_role(messages: &[model_client::ChatMessage], role: ChatRole) -> bool {
    messages.iter().any(|message| message.role == role)
}
