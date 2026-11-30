//! 把一条模型应答变成一个经过校验的 proposal。
//!
//! # 本模块为何存在
//!
//! 模型的应答是不可信文本。模拟只有在它被证明是*这个世界真正可以采取的
//! 一个决策*之后才能消费它：单个已知意图、且该意图原本就在菜单上，
//! 转成冻结的 18 字节 being-action 载荷，并包进一个
//! 指明它所回答的确切上下文的信封。
//! 在这里（而不是在 `app-api`、也不是在 `world-sim`）做这件事，
//! 把「文本到了」与「世界变了」之间的边界留在一个可审计的函数里。
//!
//! # 边界
//!
//! * 本模块从不真正发起调用；[`crate::context::ContextView::to_request`]
//!   只是描述它。sidecar 往返由 `app-api` 拥有。
//! * 它从不修改世界：信封是递给 proposal 入口的一条*请求*；
//!   由模拟决定是否接受它。
//! * 它从不读取时钟。`now` 由外部传入，因此重放的消息在任何机器上
//!   都产生同一个判定。
//!
//! # 什么算可用
//!
//! 只有三件事，且顺序如下：应答是 JSON；它带有 `intent`
//! 字段，其取值是封闭枚举的拼写之一；且该意图在
//! [`crate::context::ContextView::legal_intents`] 之中。传输层自己的 `finish`
//! 字段被刻意不予采信：本项目对接的网关对每条应答都报
//! `Unknown`，而一次干净的停止也可能带着垃圾。
//! 可用性是字节的性质，而不是传输层对字节的
//! 看法。
//!
//! # 信封的 `context_hash`
//!
//! 信封原样携带 [`crate::context::ContextView::subject_state_hash`]。
//! 该值是模拟对对象物理记录的因果指纹 —— 由它的 `subject_fingerprint`
//! 计算，并由调用方交给本 crate。它绝不是
//! [`ContextBeingView::fingerprint`](crate::context::ContextBeingView::fingerprint)：
//! 那一个哈希的是 prompt 一侧的摘要，而模拟在 proposal 落地时会重算
//! 自己的指纹，字节不一致就拒绝该 proposal。由视图派生哈希构造的信封
//! 按构造方式就是过期的。

use model_client::ModelResponse;
use thiserror::Error;
use world_domain::{
    BeingActionPayload, BeingIntent, ContextHash, KindId, PROPOSAL_KIND_BEING_ACTION, Payload,
    ProposalEnvelope, ProposalId, Source, Tick,
};

use crate::context::ContextView;

/// 调用方不覆盖时，proposal 的过期时长，单位为逻辑 tick。
///
/// 在项目默认 tick 速率下，六十 tick 是一个游戏内小时。过期以
/// tick 而非墙钟秒计数（OPEN-20）：暂停或加速的世界，不得让一个决策
/// 以不同于世界自身变老的速度变得陈旧。
pub const DEFAULT_EXPIRY_TICKS: u32 = 60;

/// 一条应答为何无法成为 proposal。
///
/// 每个变体都有名字，好让调用方一一映射到遥测计数器；没有任何
/// 变体把自由文本消息当作*它唯一的含义* —— `detail` 字段
/// 只供日志使用，绝不用于控制流。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AiProposalError {
    /// 应答没有携带任何文本，或后端报告补全 token 数为零。
    #[error("the model returned an empty completion (request {request_id})")]
    EmptyCompletion {
        /// 该空应答所属的请求。
        request_id: String,
    },
    /// 响应没有回显关联 id，因此无法归属。
    #[error("the model response carries no request id")]
    MissingRequestId,
    /// 应答文本不是 JSON 对象。
    #[error("the model reply is not a JSON object: {detail}")]
    MalformedJson {
        /// 解析器诊断信息，仅供日志。
        detail: String,
    },
    /// 该 JSON 对象没有 `intent` 字段。
    #[error("the model reply has no `intent` field")]
    MissingIntent,
    /// `intent` 字段存在，但不是字符串。
    #[error("the model reply's `intent` field is {found}, not a string")]
    IntentNotString {
        /// 实际遇到的 JSON 类型。
        found: &'static str,
    },
    /// `intent` 字符串不属于封闭枚举的任何一种拼写。
    #[error("`{found}` is not a known intent")]
    UnknownIntent {
        /// 模型使用的拼写。
        found: String,
    },
    /// 应答中的意图与调用方从它解出的意图不一致。
    #[error("the caller claimed {claimed:?} but the reply says {found:?}")]
    IntentMismatch {
        /// 调用方传入的意图。
        claimed: BeingIntent,
        /// 从应答文本中解析出的意图。
        found: BeingIntent,
    },
    /// 应答命名的意图不在本 tick 的合法集合内。
    #[error("{intent:?} was not one of the intents this context allows")]
    IntentNotAllowed {
        /// 被拒绝的意图。
        intent: BeingIntent,
    },
    /// 应答到达时，其 proposal 已经过期。
    #[error("the reply arrived at tick {now} but expired at tick {expires_at_tick}")]
    Expired {
        /// 处理该应答时所处的 tick。
        now: Tick,
        /// 该 proposal 本应过期的 tick。
        expires_at_tick: Tick,
    },
    /// 过期 tick 无法表示。
    #[error("tick overflow: {base} + {delta} ticks is not representable")]
    TickOverflow {
        /// 取该上下文时的基准 tick。
        base: Tick,
        /// 请求的存活时长，单位为 tick。
        delta: u32,
    },
    /// 派生出的 proposal id 不是合法标识符。
    #[error("derived proposal id is invalid: {detail}")]
    InvalidProposalId {
        /// 标识符错误，仅供日志。
        detail: String,
    },
    /// proposal 种类不是合法的种类标识符。
    #[error("proposal kind is invalid: {detail}")]
    InvalidKind {
        /// 标识符错误，仅供日志。
        detail: String,
    },
    /// 信封构造器拒绝了拼装好的各部分。
    #[error("the simulation rejected the proposal envelope: {detail}")]
    InvalidEnvelope {
        /// 领域错误，仅供日志。
        detail: String,
    },
}

impl AiProposalError {
    /// 供日志与计数器使用的稳定、可 grep 的代码。
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyCompletion { .. } => "AI_EMPTY_COMPLETION",
            Self::MissingRequestId => "AI_MISSING_REQUEST_ID",
            Self::MalformedJson { .. } => "AI_MALFORMED_JSON",
            Self::MissingIntent => "AI_MISSING_INTENT",
            Self::IntentNotString { .. } => "AI_INTENT_NOT_STRING",
            Self::UnknownIntent { .. } => "AI_UNKNOWN_INTENT",
            Self::IntentMismatch { .. } => "AI_INTENT_MISMATCH",
            Self::IntentNotAllowed { .. } => "AI_INTENT_NOT_ALLOWED",
            Self::Expired { .. } => "AI_PROPOSAL_EXPIRED",
            Self::TickOverflow { .. } => "AI_TICK_OVERFLOW",
            Self::InvalidProposalId { .. } => "AI_INVALID_PROPOSAL_ID",
            Self::InvalidKind { .. } => "AI_INVALID_KIND",
            Self::InvalidEnvelope { .. } => "AI_INVALID_ENVELOPE",
        }
    }
}

/// 从一条模型应答中解码出冻结决策。
///
/// 刻意严格：外层值必须是 JSON *object*，`intent` 必须
/// 存在且为字符串，且该字符串必须与某个 [`BeingIntent`] 拼写完全相同
/// —— 不做大小写折叠，不做去空白。一个回答 `"Intent"` 或
/// `" idle"` 的模型会被告知其答案不可用，而不是被悄悄换成
/// 一个与它写下的不同的意图。
///
/// 未知的多余字段被容忍：应答是一条线索通道，未来的
/// 提供方可能加入我们并不关心的元数据。
pub fn parse_reply_intent(text: &str) -> Result<BeingIntent, AiProposalError> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| AiProposalError::MalformedJson {
            detail: error.to_string(),
        })?;

    let serde_json::Value::Object(object) = value else {
        return Err(AiProposalError::MalformedJson {
            detail: format!("the reply is a {}, not an object", json_kind(&value)),
        });
    };

    let Some(field) = object.get("intent") else {
        return Err(AiProposalError::MissingIntent);
    };

    let serde_json::Value::String(spelling) = field else {
        return Err(AiProposalError::IntentNotString {
            found: json_kind(field),
        });
    };

    BeingIntent::parse(spelling).ok_or_else(|| AiProposalError::UnknownIntent {
        found: spelling.clone(),
    })
}

/// 构造一条应答所支撑的 proposal，使用默认过期时间。
///
/// 见 [`proposal_from_response_with_expiry`]；本函数是在
/// [`DEFAULT_EXPIRY_TICKS`] 下的同一操作。
pub fn proposal_from_response(
    ctx: &ContextView,
    resp: &ModelResponse,
    intent: BeingIntent,
    now: Tick,
) -> Result<ProposalEnvelope, AiProposalError> {
    proposal_from_response_with_expiry(ctx, resp, intent, now, DEFAULT_EXPIRY_TICKS)
}

/// 构造一条应答所支撑的 proposal，使用显式过期时间。
///
/// `intent` 是调用方对同一条应答的解码结果；它必须与应答
/// 所说的内容一致，这样即便字段顺序被打乱或调用方一侧有解码 bug，也无法
/// 让信封里装一个意图、而模型要的却是另一个。
///
/// 信封的 `context_hash` 是
/// [`ContextView::subject_state_hash`] —— 模拟对该对象的因果指纹，
/// 由调用方传入并原样复制。它不是
/// [`crate::context::ContextBeingView::fingerprint`]，后者哈希的是模型看到的摘要，
/// 会让每个 proposal 在落地时都变成过期。`base_tick` 是
/// 上下文所在的 tick，因此 proposal 总是以「情况被观察到的时刻」标注日期，
/// 而不是以应答碰巧回来的时刻；`now` 只决定
/// 该应答是否已经太迟而无用。
pub fn proposal_from_response_with_expiry(
    ctx: &ContextView,
    resp: &ModelResponse,
    intent: BeingIntent,
    now: Tick,
    expiry_ticks: u32,
) -> Result<ProposalEnvelope, AiProposalError> {
    if resp.request_id.trim().is_empty() {
        return Err(AiProposalError::MissingRequestId);
    }
    if resp.text.trim().is_empty() || resp.usage.completion_tokens == 0 {
        return Err(AiProposalError::EmptyCompletion {
            request_id: resp.request_id.clone(),
        });
    }

    let found = parse_reply_intent(&resp.text)?;
    if found != intent {
        return Err(AiProposalError::IntentMismatch {
            claimed: intent,
            found,
        });
    }
    if !ctx.allows_intent(intent) {
        return Err(AiProposalError::IntentNotAllowed { intent });
    }

    let expires_at_tick =
        ctx.tick
            .checked_add(u64::from(expiry_ticks))
            .ok_or(AiProposalError::TickOverflow {
                base: ctx.tick,
                delta: expiry_ticks,
            })?;
    if now > expires_at_tick {
        return Err(AiProposalError::Expired {
            now,
            expires_at_tick,
        });
    }

    let proposal_id = derived_proposal_id(ctx, &resp.request_id, intent, "model")?;
    assemble(ctx, proposal_id, expires_at_tick, intent, Source::Model)
}

/// 围绕一个决策拼装信封。
///
/// 保持私有，好让每个生产者共享同一份「什么是格式良好的
/// proposal」的定义：种类永远是 [`PROPOSAL_KIND_BEING_ACTION`]，载荷
/// 永远是冻结的 18 字节 being-action 形式，而上下文哈希永远是
/// [`ContextView::subject_state_hash`] —— 调用方从模拟收到的因果指纹，
/// 原样复制，绝不从本 crate 的视图派生。
pub(crate) fn assemble(
    ctx: &ContextView,
    proposal_id: ProposalId,
    expires_at_tick: Tick,
    intent: BeingIntent,
    source: Source,
) -> Result<ProposalEnvelope, AiProposalError> {
    let kind =
        KindId::new(PROPOSAL_KIND_BEING_ACTION).map_err(|error| AiProposalError::InvalidKind {
            detail: error.to_string(),
        })?;
    let payload = Payload::new(BeingActionPayload::new(ctx.subject.being_id, intent).to_bytes());

    ProposalEnvelope::new(
        proposal_id,
        ctx.world_id,
        ctx.tick,
        expires_at_tick,
        ContextHash::from_bytes(ctx.subject_state_hash),
        source,
        ctx.subject.being_id,
        kind,
        payload,
    )
    .map_err(|error| AiProposalError::InvalidEnvelope {
        detail: error.to_string(),
    })
}

/// 派生 proposal 标识符。
///
/// 由标识*这一次*决策的那些东西确定：世界、对象、
/// 取上下文时的 tick、它所回答的请求、意图
/// 与生产者。没有时钟、没有熵，因此重放一条应答会得到同一个
/// id，重复的应答会在入口处相撞，而不是产生第二个
/// proposal。前缀让模型 id 与回退 id 肉眼可辨，但
/// [`ProposalEnvelope::source`] 仍是权威的判别依据。
pub(crate) fn derived_proposal_id(
    ctx: &ContextView,
    request_id: &str,
    intent: BeingIntent,
    producer: &str,
) -> Result<ProposalId, AiProposalError> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"world-ai.proposal.v1");
    hasher.update(producer.as_bytes());
    hasher.update(ctx.world_id.as_bytes());
    hasher.update(&ctx.subject.being_id.raw().to_be_bytes());
    hasher.update(&ctx.tick.get().to_be_bytes());
    hasher.update(request_id.as_bytes());
    hasher.update(&[intent.code()]);
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    let prefix = if producer == "model" { "ai" } else { "fb" };
    let text = format!("{prefix}-{}", &hex.as_str()[..32]);
    ProposalId::new(text).map_err(|error| AiProposalError::InvalidProposalId {
        detail: error.to_string(),
    })
}

/// 一个值的 JSON 类型名，用于错误消息。
fn json_kind(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "a boolean",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "an array",
        serde_json::Value::Object(_) => "an object",
    }
}
