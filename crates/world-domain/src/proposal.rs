//! `being_action` 提案载荷：外部模型被允许要求人物做什么。
//!
//! # 为何放在 `world-domain` 而不是 `world-ai`
//!
//! 该载荷是三方之间*冻结的线契约*的一部分，这三方绝不能靠巧合达成一致：
//! 解释模型回复的 AI 层、落地已接受提案的模拟层、以及多年后重放它的归档层。
//! 若类型归其中任何一方所有，对另外两方就会悄然漂移。
//!
//! # 为何用固定字节布局而非自描述格式
//!
//! 编码恰好 18 字节，且*不允许*随意图集合增长：载荷保存在 `ProposalEnvelope.payload` 中，
//! 按哈希比较，并从输入段重放。postcard/JSON 编码会把 schema 放进字节，
//! 使“同一提案”依赖于序列化器版本。`world-domain` 按设计也没有序列化器依赖，
//! 而该载荷太小，不足以成为第一个例外。
//!
//! 布局（大端，定宽）：
//!
//! | 偏移 | 宽度 | 字段 |
//! | --- | --- | --- |
//! | 0 | 1 | `BEING_ACTION_SCHEMA_VERSION` |
//! | 1 | 16 | 主体人物的 `EntityId::raw()` |
//! | 17 | 1 | [`BeingIntent`] 编码 |
//!
//! 任何其它长度都会被拒绝，而不是部分解析：一个“基本能用”的截断载荷，
//! 正是一年后归档变得不可读的原因。

use crate::error::{DomainError, PayloadDefect};
use crate::id::EntityId;

/// 人物动作对应的 [`crate::ProposalEnvelope`] 必须携带的 `kind` 字符串。
///
/// 这是第一版 AI 循环唯一理解的提案种类。模型属于不可信输入，因此未知种类一律拒绝，
/// 绝不做尽力而为的解释。
pub const PROPOSAL_KIND_BEING_ACTION: &str = "being_action";

/// [`BeingActionPayload`] 的线格式 schema 版本。
///
/// 提升该版本属于对已存载荷的破坏性变更，必须同时提供一个仍能理解旧版本的解码器。
pub const BEING_ACTION_SCHEMA_VERSION: u8 = 1;

/// [`BeingActionPayload`] 编码后的总字节长度。
pub const BEING_ACTION_PAYLOAD_LEN: usize = 18;

/// 模型要求某个人物在本 tick 做什么。
///
/// 刻意设计为封闭枚举：`docs/05` 禁止任意由模型编写的表达式进入模拟，
/// 因为自由格式的指令无法界定边界、无法重放，也无法向玩家解释。新增变体属于契约变更。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BeingIntent {
    /// 本 tick 不执行任何动作。
    Idle,
    /// 觅食：朝可用食物最多的位置移动。
    Forage,
    /// 休息：不移动，饥饿度下降、体力上升。
    Rest,
    /// 迁移：不改变行为，只更换位置。
    Move,
    /// 社交：朝人口最多的位置移动。
    Socialize,
}

impl BeingIntent {
    /// 所有意图，按线编码顺序排列。用于穷举测试。
    pub const ALL: [Self; 5] = [
        Self::Idle,
        Self::Forage,
        Self::Rest,
        Self::Move,
        Self::Socialize,
    ];

    /// 稳定的线编码。绝不要重新分配已有编号：归档的提案依赖它解码。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Forage => 1,
            Self::Rest => 2,
            Self::Move => 3,
            Self::Socialize => 4,
        }
    }

    /// 稳定的文本形式，用于提示词、日志与投影。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Forage => "forage",
            Self::Rest => "rest",
            Self::Move => "move",
            Self::Socialize => "socialize",
        }
    }

    /// [`Self::code`] 的逆操作。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Idle),
            1 => Some(Self::Forage),
            2 => Some(Self::Rest),
            3 => Some(Self::Move),
            4 => Some(Self::Socialize),
            _ => None,
        }
    }

    /// [`Self::as_str`] 的逆操作，只接受精确的小写拼写。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|intent| intent.as_str() == text)
    }
}

/// 模型发出的请求，要求某个人物执行一个封闭集合内的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeingActionPayload {
    schema_version: u8,
    being_id: EntityId,
    intent: BeingIntent,
}

impl BeingActionPayload {
    /// 以当前 schema 版本构造载荷。
    #[must_use]
    pub const fn new(being_id: EntityId, intent: BeingIntent) -> Self {
        Self {
            schema_version: BEING_ACTION_SCHEMA_VERSION,
            being_id,
            intent,
        }
    }

    /// 作为主体的人物。
    #[must_use]
    pub const fn being_id(self) -> EntityId {
        self.being_id
    }

    /// 请求的意图。
    #[must_use]
    pub const fn intent(self) -> BeingIntent {
        self.intent
    }

    /// 该载荷解码自（或创建于）的 schema 版本。
    #[must_use]
    pub const fn schema_version(self) -> u8 {
        self.schema_version
    }

    /// 编码为模块文档中描述的冻结 18 字节布局。
    #[must_use]
    pub fn to_bytes(self) -> [u8; BEING_ACTION_PAYLOAD_LEN] {
        let mut out = [0u8; BEING_ACTION_PAYLOAD_LEN];
        out[0] = self.schema_version;
        out[1..17].copy_from_slice(&self.being_id.raw().to_be_bytes());
        out[17] = self.intent.code();
        out
    }

    /// 解码冻结的布局，拒绝任何偏差而不做猜测。
    ///
    /// # Errors
    ///
    /// 当长度错误、schema 版本未知或意图编码未注册时返回 [`DomainError::InvalidPayload`]。
    /// 区分这三者很重要：前两种是归档损坏，第三种是模型请求了不存在的东西。
    /// 当 16 字节载荷没有编码出合法标识符（计数器为零或种类未知）时，
    /// 也会传播 [`DomainError::InvalidEntityId`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError> {
        if bytes.len() != BEING_ACTION_PAYLOAD_LEN {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::WrongLength {
                    expected: BEING_ACTION_PAYLOAD_LEN,
                    found: bytes.len(),
                },
            });
        }
        let schema_version = bytes[0];
        if schema_version != BEING_ACTION_SCHEMA_VERSION {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: schema_version,
                    expected: BEING_ACTION_SCHEMA_VERSION,
                },
            });
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bytes[1..17]);
        let being_id = EntityId::from_raw(u128::from_be_bytes(raw))?;
        let code = bytes[17];
        let Some(intent) = BeingIntent::from_code(code) else {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnknownIntent { code },
            });
        };
        Ok(Self {
            schema_version,
            being_id,
            intent,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::EntityKind;

    fn being() -> EntityId {
        EntityId::from_parts(EntityKind::Being, 7).expect("valid being id")
    }

    #[test]
    fn every_intent_round_trips_through_its_wire_code() {
        for intent in BeingIntent::ALL {
            assert_eq!(BeingIntent::from_code(intent.code()), Some(intent));
            assert_eq!(BeingIntent::parse(intent.as_str()), Some(intent));
        }
    }

    #[test]
    fn intent_codes_are_frozen_and_unique() {
        let codes: Vec<u8> = BeingIntent::ALL.iter().map(|i| i.code()).collect();
        assert_eq!(codes, vec![0, 1, 2, 3, 4]);
        assert_eq!(BeingIntent::from_code(5), None);
        assert_eq!(BeingIntent::from_code(255), None);
    }

    #[test]
    fn parse_requires_the_exact_spelling() {
        assert_eq!(BeingIntent::parse("forage"), Some(BeingIntent::Forage));
        assert_eq!(BeingIntent::parse("Forage"), None);
        assert_eq!(BeingIntent::parse(" forage"), None);
        assert_eq!(BeingIntent::parse(""), None);
    }

    #[test]
    fn a_payload_is_exactly_eighteen_bytes() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Forage);
        assert_eq!(payload.to_bytes().len(), BEING_ACTION_PAYLOAD_LEN);
        assert_eq!(BEING_ACTION_PAYLOAD_LEN, 18);
    }

    #[test]
    fn a_payload_round_trips_bit_for_bit() {
        for intent in BeingIntent::ALL {
            let payload = BeingActionPayload::new(being(), intent);
            let decoded = BeingActionPayload::from_bytes(&payload.to_bytes()).expect("decodes");
            assert_eq!(decoded, payload);
            assert_eq!(decoded.being_id(), being());
            assert_eq!(decoded.intent(), intent);
            assert_eq!(decoded.schema_version(), BEING_ACTION_SCHEMA_VERSION);
        }
    }

    #[test]
    fn the_byte_layout_is_positional_and_big_endian() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Socialize);
        let bytes = payload.to_bytes();
        assert_eq!(bytes[0], BEING_ACTION_SCHEMA_VERSION);
        assert_eq!(&bytes[1..17], &being().raw().to_be_bytes());
        assert_eq!(bytes[17], 4);
    }

    #[test]
    fn a_truncated_payload_is_refused_not_partially_parsed() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Idle);
        let bytes = payload.to_bytes();
        for len in [0usize, 1, 17] {
            let err = BeingActionPayload::from_bytes(&bytes[..len]).expect_err("must reject");
            assert_eq!(
                err,
                DomainError::InvalidPayload {
                    defect: PayloadDefect::WrongLength {
                        expected: BEING_ACTION_PAYLOAD_LEN,
                        found: len,
                    },
                },
                "length {len} must be refused with the exact expected length"
            );
        }
    }

    #[test]
    fn a_trailing_byte_is_refused() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Idle);
        let mut bytes = payload.to_bytes().to_vec();
        bytes.push(0);
        assert!(BeingActionPayload::from_bytes(&bytes).is_err());
    }

    #[test]
    fn an_unknown_schema_version_is_refused() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Rest);
        let mut bytes = payload.to_bytes();
        bytes[0] = 2;
        assert_eq!(
            BeingActionPayload::from_bytes(&bytes).expect_err("must reject"),
            DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: 2,
                    expected: BEING_ACTION_SCHEMA_VERSION,
                },
            }
        );
    }

    #[test]
    fn an_unregistered_intent_code_is_refused() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Rest);
        let mut bytes = payload.to_bytes();
        bytes[17] = 99;
        assert_eq!(
            BeingActionPayload::from_bytes(&bytes).expect_err("must reject"),
            DomainError::InvalidPayload {
                defect: PayloadDefect::UnknownIntent { code: 99 },
            }
        );
    }

    #[test]
    fn a_zero_counter_subject_is_refused_as_an_invalid_identifier() {
        // 指向实体 id 0（计数器全零）的载荷不是合法主体：解码必须失败，而不是凭空造出一个人。
        let mut bytes = BeingActionPayload::new(being(), BeingIntent::Idle).to_bytes();
        bytes[1..17].copy_from_slice(&[0u8; 16]);
        let err = BeingActionPayload::from_bytes(&bytes).expect_err("must reject");
        assert!(
            matches!(err, DomainError::InvalidEntityId { .. }),
            "expected InvalidEntityId, got {err:?}"
        );
    }

    #[test]
    fn the_error_type_stays_free_of_owned_memory() {
        // `Cadence::every` 返回 Result<_, DomainError> 并在 `const` 上下文中被匹配，
        // 只有当错误类型没有析构器时才能编译。本测试是警戒线：若未来某个变体加入了 String 或 Vec，
        // 这里会停止编译并告知原因，而不是在远处才发现 E0493。
        fn assert_no_destructor<T: Copy>() {}
        assert_no_destructor::<PayloadDefect>();
    }

    #[test]
    fn the_kind_string_is_the_documented_one() {
        assert_eq!(PROPOSAL_KIND_BEING_ACTION, "being_action");
    }
}
