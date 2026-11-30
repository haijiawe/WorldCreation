//! `world-ai` 集成测试共用的 fixture。
//!
//! 这里的一切都刻意是纯数据：被测的 crate 是确定性的，
//! 因此一个 fixture 就是一个值，绝不是带隐藏状态的构造器。

#![allow(dead_code)]

use model_client::{ChatRole, FinishReason, Latency, ModelResponse, Usage};
use world_ai::context::{ContextBeingView, ContextView};
use world_domain::{BeingIntent, EntityId, EntityKind, Tick, WorldId};

/// 固定的世界 id，使依赖标识符的断言保持稳定。
pub fn world_id() -> WorldId {
    WorldId::from_bytes([0x11; 16])
}

/// 一个带给定计数器的 being id。
pub fn being(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("a non-zero counter is a valid being")
}

/// 默认对象的一个固定的、非零的因果指纹。
///
/// 生产中模拟用 `subject_fingerprint` 计算它。测试
/// 只需要一个不派生自 [`ContextBeingView`] 的稳定值，这样
/// 视图一侧的改动就不可能让某个断言碰巧通过。
pub const SUBJECT_STATE_HASH: [u8; 32] = [0x5A; 32];

/// 默认上下文所描述的对象。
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

/// 在 [`Tick::new(7)`] 处、所有意图都合法的上下文。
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

/// 同一个上下文，但只有给定的那些意图合法。
pub fn context_allowing(intents: &[BeingIntent]) -> ContextView {
    let mut view = context();
    view.legal_intents = intents.to_vec();
    view
}

/// 一条格式良好的应答，其文本为 `text`。
///
/// 刻意用 `FinishReason::Unknown`：云端网关在每条应答上都省略 `stop_reason`，
/// 因此这才是生产实际见到的形状。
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

/// 一条说明 `intent` 并报告 `finish` 的应答。
pub fn response_with_intent(intent: BeingIntent, finish: FinishReason) -> ModelResponse {
    let mut reply = response(&format!("{{\"intent\":\"{}\"}}", intent.as_str()));
    reply.finish = finish;
    reply
}

/// 一条请求的各条消息文本，按顺序。
pub fn message_texts(messages: &[model_client::ChatMessage]) -> Vec<&str> {
    messages
        .iter()
        .map(|message| message.content.as_str())
        .collect()
}

/// 是否有任何消息带有 `role`。
pub fn has_role(messages: &[model_client::ChatMessage], role: ChatRole) -> bool {
    messages.iter().any(|message| message.role == role)
}
