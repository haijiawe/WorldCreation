//! 叙事应答：模型的散文，在有任何东西能存下它之前先被校验。
//!
//! # 本模块决定什么
//!
//! 一次叙事请求在单次调用中向一个 being 要两样东西：它想采取的意图，
//! 以及一句描述此刻的散文。意图不是新机制 —— 它走的是同一个
//! [`crate::proposal`] 路径和同一个
//! [`world_domain::PROPOSAL_KIND_BEING_ACTION`] 信封，与普通 proposal 无异，因此模拟
//! 依然是唯一决定该 being 是否行动的环节。本模块只补充应答的另一半，
//! 并判定它是否*格式良好*。
//!
//! 格式良好在这里检查，早于 proposal 被构造，更早于任何东西被存储：
//! 一条不是「带字符串 `intent` 与一个非空、有界、纯文本 `text` 的 JSON 对象」的应答
//! 会被整条拒绝。整条拒绝是刻意的 —— 散文不可用的应答，
//! 其意图也出自一个没有遵循指令的模型，
//! 对那个 tick 而言确定性回退决策是更好的答案。
//!
//! # 本模块绝不能做的事
//!
//! * 它不存散文。存储位于 `world-store` 的旁路通道，因为本 crate
//!   必须保持无 IO（`docs/dependency-rules.json`）。
//! * 它不把散文放进 proposal 载荷。载荷是冻结的约 24 字节
//!   `BeingActionPayload`；把散文放进去会改变 `postcard(WorldState)`，从而改变
//!   `state_hash`，同一个种子就无法再重放。散文走在 proposal 旁边，而不是
//!   放在里面。
//! * 它不信任后端的停止原因。一条应答可用，当且仅当它能被解析并通过
//!   这里的检查，绝不是因为某个后端说它自然停止了。

use model_client::{ChatMessage, ChatRole, JsonSchemaSpec, ModelRequest, Sampling};
use serde_json::Value;
use world_domain::BeingIntent;

use crate::context::ContextView;
use crate::proposal::{AiProposalError, parse_reply_intent};

/// 本次构建可接受的最长散文，单位为 UTF-8 字节。
///
/// 一句场景描写。这个上限的存在，是为了让失控的生成不会变成旁路通道里的
/// 一兆字节文本，也让大小限制成为 schema 的性质，
/// 而不是取决于谁记得去检查。英文大约 4–8 个印刷句，远超一句话所需；
/// 要点是硬性上界，而不是精打细算的贴合。
pub const NARRATIVE_MAX_BYTES: usize = 1_024;

/// 一次叙事应答的 token 预算。
///
/// 比 [`PROPOSAL_MAX_TOKENS`] 大，因为答案现在包含一句话；又足够小，
/// 使得一个开始漫谈的模型会被截断，而不是继续计费。
pub const NARRATIVE_MAX_TOKENS: u32 = 160;

/// 受限解码 schema 时后端回显的名称。
pub const NARRATIVE_SCHEMA_NAME: &str = "being_narrative";

/// 一条可用的叙事应答：哪个意图，以及描述它的那句话。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NarrativeReply {
    /// 该 being 选中的意图。仍然只是一个 proposal：由模拟决定。
    pub intent: BeingIntent,
    /// 散文，已去掉首尾空白。
    pub text: String,
}

impl NarrativeReply {
    /// 散文的 UTF-8 字节长度 —— [`NARRATIVE_MAX_BYTES`] 所约束的那个数。
    #[must_use]
    pub fn text_bytes(&self) -> usize {
        self.text.len()
    }
}

/// 一条叙事应答为何被拒绝。
#[derive(Debug, thiserror::Error)]
pub enum NarrativeError {
    /// 应答不是 JSON 对象，或某个必需字段类型不符。
    #[error("narrative reply is not a JSON object with a string intent and text: {reason}")]
    Schema {
        /// 错在哪里，按形状而非内容描述。
        reason: String,
    },
    /// 去掉首尾空白之后散文为空。
    #[error("narrative reply carried no prose")]
    Empty,
    /// 散文超出 [`NARRATIVE_MAX_BYTES`]。
    #[error("narrative prose is {bytes} bytes, over the {limit}-byte limit")]
    TooLarge {
        /// 实际大小。
        bytes: usize,
        /// 配置的上限。
        limit: usize,
    },
    /// 散文含有不是换行或制表符的控制字符。
    ///
    /// 散文是人要读的文本。NUL 存进 SQLite 的 `TEXT` 列会被截断，
    /// 以及 C0 的其余部分都不是一部编年史该承载的东西，因此该应答
    /// 与其悄悄清洗，不如拒绝：清洗会让两份不同的模型输出
    /// 存成同样的字节。
    #[error("narrative prose contains the control character {code:#04x}")]
    ControlCharacter {
        /// 违规的那个码位。
        code: u32,
    },
    /// 应答中意图那一半不可用。
    #[error(transparent)]
    Intent(#[from] AiProposalError),
}

impl NarrativeError {
    /// 供日志、计数器与错误断言使用的稳定、可 grep 的代码。
    ///
    /// 这两个新代码属于本模块；其余一律委托给
    /// [`AiProposalError::code`]，好让坏的 `intent` 保持它原有的拼写。
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Schema { .. } | Self::Empty | Self::ControlCharacter { .. } => {
                "NARRATIVE_SCHEMA_INVALID"
            }
            Self::TooLarge { .. } => "NARRATIVE_TOO_LARGE",
            Self::Intent(error) => error.code(),
        }
    }
}

/// 解析一条叙事应答，并对照本次构建的 schema 校验它。
///
/// 检查顺序：它是 JSON 对象；`text` 是字符串；去空白后的散文非空；
/// 至多 [`NARRATIVE_MAX_BYTES`] 字节；不含控制字符；且 `intent` 命名了一个
/// 已知意图（经由 [`parse_reply_intent`]，因此可接受的拼写与
/// 普通 proposal 完全一致，未知的多余字段仍被容忍）。
///
/// # 错误
///
/// 返回描述第一个失败检查的 [`NarrativeError`]。绝不返回被清洗或
/// 被截断的应答：拒绝就是拒绝。
pub fn parse_narrative_reply(text: &str) -> Result<NarrativeReply, NarrativeError> {
    let value: Value = serde_json::from_str(text).map_err(|error| NarrativeError::Schema {
        reason: format!("not JSON: {error}"),
    })?;
    let Value::Object(fields) = &value else {
        return Err(NarrativeError::Schema {
            reason: format!("expected a JSON object, got {}", kind_of(&value)),
        });
    };
    let Some(raw) = fields.get("text") else {
        return Err(NarrativeError::Schema {
            reason: "missing the \"text\" field".to_owned(),
        });
    };
    let Value::String(raw) = raw else {
        return Err(NarrativeError::Schema {
            reason: format!("\"text\" must be a string, got {}", kind_of(raw)),
        });
    };

    let prose = raw.trim();
    if prose.is_empty() {
        return Err(NarrativeError::Empty);
    }
    if prose.len() > NARRATIVE_MAX_BYTES {
        return Err(NarrativeError::TooLarge {
            bytes: prose.len(),
            limit: NARRATIVE_MAX_BYTES,
        });
    }
    if let Some(character) = prose
        .chars()
        .find(|character| character.is_control() && *character != '\n' && *character != '\t')
    {
        return Err(NarrativeError::ControlCharacter {
            code: u32::from(character),
        });
    }

    Ok(NarrativeReply {
        intent: parse_reply_intent(text)?,
        text: prose.to_owned(),
    })
}

/// 叙事应答的推理请求。
///
/// 与 [`ContextView::to_request`] 相同的视图、相同的元数据键、相同的贪心采样，但
/// prompt 要求两个字段，并附带 `json_schema`，使得支持受限
/// 解码的后端（本地 `llama-server`）无法输出别的东西。忽略
/// `json_schema` 的后端仍会得到由 [`parse_narrative_reply`] 校验的完整应答，这正是
/// 它可以安全地发往任何地方的原因。
#[must_use]
pub fn narrative_request(
    view: &ContextView,
    request_id: &str,
    model: &str,
    timeout_ms: u64,
    priority: u8,
) -> ModelRequest {
    let mut request = view.to_request(request_id, model, timeout_ms, priority);
    request.sampling = Sampling::greedy(NARRATIVE_MAX_TOKENS);
    request.messages = vec![
        ChatMessage {
            role: ChatRole::System,
            content: system_prompt(view),
        },
        ChatMessage {
            role: ChatRole::User,
            content: user_prompt(view),
        },
    ];
    request.json_schema = Some(JsonSchemaSpec {
        name: NARRATIVE_SCHEMA_NAME.to_owned(),
        schema: reply_schema(),
        strict: true,
    });
    request
}

/// 一条叙事应答必须满足的 JSON Schema。
///
/// 两个字段都是必需的，且不描述其它字段；`additionalProperties` 保持开放，因为
/// 解析器容忍多余字段（[`parse_reply_intent`] 一直如此），而一个
/// 禁止它们的 schema 会拒绝解析器本可接受的应答。
#[must_use]
pub fn reply_schema() -> Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "intent": { "type": "string" },
            "text": { "type": "string", "minLength": 1, "maxLength": NARRATIVE_MAX_BYTES },
        },
        "required": ["intent", "text"],
    })
}

/// 固定指令，包含确切的合法意图拼写。
fn system_prompt(view: &ContextView) -> String {
    let names = view.allowed_intent_names();
    let allowed = if names.is_empty() {
        "none (no action is currently allowed)".to_owned()
    } else {
        names.join(", ")
    };
    format!(
        "You are the mind of a being in a simulated world. Decide what the being tries to do this \
         tick, and describe the moment in the being's own voice.\n\
         Reply with exactly one JSON object and nothing else: \
         {{\"intent\": \"<intent>\", \"text\": \"<one sentence, at most {NARRATIVE_MAX_BYTES} characters>\"}}.\n\
         Allowed intents, spelled exactly: {allowed}.\n\
         The \"text\" is one plain sentence of prose, first person, present tense. \
         Do not add other fields, explanations, code fences or trailing text."
    )
}

/// 状态描述。不含任何实体内部标识。
fn user_prompt(view: &ContextView) -> String {
    let state = serde_json::json!({
        "tick": view.tick.get(),
        "hour": view.subject.hour,
        "day_of_year": view.subject.day_of_year,
        "nearby_beings": view.subject.nearby_beings,
        "allowed_intents": view.allowed_intent_names(),
        "being": {
            "name": view.subject.name,
            "location": view.subject.location_name,
            "hunger_bp": view.subject.hunger_bp,
            "energy_bp": view.subject.energy_bp,
            "alive": view.subject.alive,
        },
    });
    format!(
        "The world around the being right now:\n{state}\n\
         Answer with one JSON object holding \"intent\" and \"text\"."
    )
}

/// 为一个 JSON 值命名其种类，用于错误消息，而不回显其内容。
fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind, Tick, WorldId};

    use super::*;
    use crate::context::ContextBeingView;

    fn view() -> ContextView {
        ContextView {
            world_id: WorldId::from_bytes([0x11; 16]),
            tick: Tick::new(42),
            revision: 7,
            subject_state_hash: [0x22; 32],
            subject: ContextBeingView {
                being_id: EntityId::from_parts(EntityKind::Being, 1).expect("(Being, 1) is valid"),
                name: "Ayla".to_owned(),
                location_name: "River Camp".to_owned(),
                hunger_bp: 7_400,
                energy_bp: 3_100,
                alive: true,
                hour: 6,
                day_of_year: 12,
                nearby_beings: 2,
            },
            legal_intents: BeingIntent::ALL.to_vec(),
        }
    }

    #[test]
    fn a_combined_reply_parses_into_intent_and_prose() {
        let reply = parse_narrative_reply(
            r#"{"intent": "forage", "text": "  I kneel by the water and gather berries.  "}"#,
        )
        .expect("a well-formed reply must parse");
        assert_eq!(reply.intent, BeingIntent::Forage);
        assert_eq!(reply.text, "I kneel by the water and gather berries.");
        assert_eq!(reply.text_bytes(), reply.text.len());
    }

    #[test]
    fn prose_may_span_lines_and_keep_its_unicode() {
        let reply =
            parse_narrative_reply("{\"intent\": \"rest\", \"text\": \"I sit down.\\n夜晚来了。\"}")
                .expect("newlines and non-ASCII prose are fine");
        assert_eq!(reply.text, "I sit down.\n夜晚来了。");
    }

    #[test]
    fn a_reply_that_is_not_an_object_is_a_schema_error() {
        let error = parse_narrative_reply("[1, 2, 3]").expect_err("an array is not a reply");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
        assert!(
            error
                .to_string()
                .contains("expected a JSON object, got an array")
        );
    }

    #[test]
    fn malformed_json_is_a_schema_error() {
        let error = parse_narrative_reply("intent: forage").expect_err("not JSON");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
    }

    #[test]
    fn a_missing_text_field_is_a_schema_error() {
        let error = parse_narrative_reply(r#"{"intent": "forage"}"#).expect_err("text is required");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
        assert!(error.to_string().contains("missing"));
    }

    #[test]
    fn a_non_string_text_field_is_a_schema_error() {
        let error = parse_narrative_reply(r#"{"intent": "forage", "text": 12}"#)
            .expect_err("text must be a string");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
        assert!(error.to_string().contains("got a number"));
    }

    #[test]
    fn empty_or_whitespace_prose_is_refused() {
        let error = parse_narrative_reply(r#"{"intent": "forage", "text": "   "}"#)
            .expect_err("blank prose is not prose");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
    }

    #[test]
    fn prose_over_the_cap_is_refused_with_its_size() {
        let long = "a".repeat(NARRATIVE_MAX_BYTES + 1);
        let reply = format!("{{\"intent\": \"forage\", \"text\": \"{long}\"}}");
        let error = parse_narrative_reply(&reply).expect_err("over the cap");
        assert_eq!(error.code(), "NARRATIVE_TOO_LARGE", "{error}");
        match error {
            NarrativeError::TooLarge { bytes, limit } => {
                assert_eq!(bytes, NARRATIVE_MAX_BYTES + 1);
                assert_eq!(limit, NARRATIVE_MAX_BYTES);
            }
            other => panic!("expected TooLarge, got {other:?}"),
        }
    }

    #[test]
    fn prose_exactly_at_the_cap_is_accepted() {
        let exact = "a".repeat(NARRATIVE_MAX_BYTES);
        let reply = format!("{{\"intent\": \"forage\", \"text\": \"{exact}\"}}");
        let parsed = parse_narrative_reply(&reply).expect("the cap is inclusive");
        assert_eq!(parsed.text_bytes(), NARRATIVE_MAX_BYTES);
    }

    #[test]
    fn control_characters_are_refused_by_their_code_point() {
        let error = parse_narrative_reply("{\"intent\": \"idle\", \"text\": \"a\\u0000b\"}")
            .expect_err("NUL is not prose");
        assert_eq!(error.code(), "NARRATIVE_SCHEMA_INVALID", "{error}");
        match error {
            NarrativeError::ControlCharacter { code } => assert_eq!(code, 0),
            other => panic!("expected ControlCharacter, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_intent_keeps_the_proposal_code() {
        let error = parse_narrative_reply(r#"{"intent": "dance", "text": "I twirl."}"#)
            .expect_err("unknown intent");
        assert_eq!(error.code(), "AI_UNKNOWN_INTENT", "{error}");
    }

    #[test]
    fn extra_fields_stay_tolerated() {
        let reply = parse_narrative_reply(
            r#"{"intent": "idle", "text": "I watch the horizon.", "mood": "calm"}"#,
        )
        .expect("unknown extra fields are tolerated, as in a plain proposal");
        assert_eq!(reply.intent, BeingIntent::Idle);
        assert_eq!(reply.text, "I watch the horizon.");
    }

    #[test]
    fn the_request_asks_for_two_fields_and_constrains_decoding() {
        let request = narrative_request(&view(), "req-1", "mock-model", 5_000, 0);
        assert_eq!(request.request_id, "req-1");
        assert_eq!(request.sampling.max_tokens, NARRATIVE_MAX_TOKENS);
        assert_eq!(request.sampling.temperature_milli, 0);
        let schema = request
            .json_schema
            .expect("a narrative request constrains decoding");
        assert_eq!(schema.name, NARRATIVE_SCHEMA_NAME);
        let required = &schema.schema["required"];
        assert_eq!(required[0], "intent");
        assert_eq!(required[1], "text");

        let joined: String = request
            .messages
            .iter()
            .map(|message| message.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("\"text\""), "{joined}");
        assert!(
            joined.contains("forage"),
            "the allowed intents must be listed"
        );
        assert!(joined.contains("Ayla"), "the subject must be described");
    }

    #[test]
    fn the_prompt_is_deterministic() {
        let first = narrative_request(&view(), "req-1", "m", 1_000, 0);
        let second = narrative_request(&view(), "req-1", "m", 1_000, 0);
        assert_eq!(first.messages, second.messages);
        assert_eq!(first.json_schema, second.json_schema);
    }
}
