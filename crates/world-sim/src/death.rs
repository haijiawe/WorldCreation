//! 死亡原因账本：`being.died` 保持 12 字节 payload，另发一条 1 字节原因事件。
//!
//! 一条死亡事实仍然只有 [`crate::systems::chronicle_system::EVENT_KIND_BEING_DIED`]
//! 这一个“人死了”的权威事件；原因不塞进死亡 payload，而是**同 subject、同 tick、紧邻**
//! 追加 [`EVENT_KIND_DEATH_CAUSE`]。这样：
//!
//! * 旧消费者（chronicle、生活连锁、信息、体育、app-api）不需要改读法；
//! * 想知道死因的查询按 `subject + tick` 关联两条事件；
//! * `SchemaVersion` 不因新增一个动态 kind 而升，旧快照仍可读；
//! * 没有原因的生产路径会在同一 change set 里补上，避免“死了但不知道为什么”。
//!
//! 原因码只描述**通道**，不描述概率模型：`Natural` 是年龄别全因死亡抽中，`OldAge`
//! 是到固定寿数，`Fate` 是命理寿元（R18）到点，`Disease` 是 SEIR 病程（R23），
//! `Maternal` 是产后一日内的孕产妇死亡、`Infant` 是一岁内婴儿死亡（R29）。

use world_domain::{EntityId, EventActor, KindId, Payload, SystemId};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;

/// 死亡原因事件的 kind。
pub const EVENT_KIND_DEATH_CAUSE: &str = "being.death_cause";

/// 死亡原因 payload 的固定长度：一个字节的原因码。
pub const DEATH_CAUSE_PAYLOAD_LEN: usize = 1;

/// 一条死亡的显式原因码。
///
/// 码值写进事件 payload；`Unknown` 只用于读取旧事件或无法归类的历史，不由生产路径产生。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DeathCause {
    /// 旧事件或无法归类；生产路径不得使用。
    Unknown = 0,
    /// 饥饿达到阈值。
    Hunger = 1,
    /// 到 `lifespan_days` 寿终。
    OldAge = 2,
    /// 年龄别全因死亡率抽中。
    Natural = 3,
    /// 战斗伤亡。
    War = 4,
    /// 地下城致命结果。
    Exploration = 5,
    /// 疾病；由 SEIR 病程经 `being.death_cause` 合并（R23）。
    Disease = 6,
    /// 命理寿元到点；R18 默认自然死亡的唯一通道。
    Fate = 7,
    /// 孕产妇死亡；产后一日内由 Aging 抽中（R29）。
    Maternal = 8,
    /// 婴儿死亡；一岁内每日风险由 Aging 抽中（R29）。
    Infant = 9,
}

impl DeathCause {
    /// 写进事件 payload 的稳定码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 从 payload 码读回原因；未知码返回 [`DeathCause::Unknown`]。
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Hunger,
            2 => Self::OldAge,
            3 => Self::Natural,
            4 => Self::War,
            5 => Self::Exploration,
            6 => Self::Disease,
            7 => Self::Fate,
            8 => Self::Maternal,
            9 => Self::Infant,
            _ => Self::Unknown,
        }
    }

    /// 人和文档使用的短名；不写进事件。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Hunger => "hunger",
            Self::OldAge => "old_age",
            Self::Natural => "natural",
            Self::War => "war",
            Self::Exploration => "exploration",
            Self::Disease => "disease",
            Self::Fate => "fate",
            Self::Maternal => "maternal",
            Self::Infant => "infant",
        }
    }
}

/// 在 `being.died` 之后追加一条同 subject、同 tick 的死亡原因事件。
///
/// 调用方必须先把死亡事件推进 `out`，再调用本函数；本函数不检查顺序，只负责构造事件。
/// `KindId` 解析失败时返回 `SystemError::InvalidChange`，整个 change set 不会被落地。
///
/// # Errors
///
/// `being.death_cause` 不是合法 kind 时返回 [`SystemError::InvalidChange`]。
pub fn append_death_cause(
    out: &mut ChangeSet,
    system: SystemId,
    subject: EntityId,
    cause: DeathCause,
) -> Result<(), SystemError> {
    let kind =
        KindId::new(EVENT_KIND_DEATH_CAUSE).map_err(|source| SystemError::InvalidChange {
            system,
            detail: source.to_string(),
        })?;
    let mut payload = Vec::with_capacity(DEATH_CAUSE_PAYLOAD_LEN);
    payload.push(cause.code());
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind, EventActor::System(system), subject)
            .with_payload(Payload::new(payload)),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind, SystemId};

    use super::*;

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("being id")
    }

    #[test]
    fn codes_round_trip_and_unknown_is_zero() {
        for cause in [
            DeathCause::Unknown,
            DeathCause::Hunger,
            DeathCause::OldAge,
            DeathCause::Natural,
            DeathCause::War,
            DeathCause::Exploration,
            DeathCause::Disease,
            DeathCause::Fate,
            DeathCause::Maternal,
            DeathCause::Infant,
        ] {
            assert_eq!(DeathCause::from_code(cause.code()), cause);
        }
        assert_eq!(DeathCause::Unknown.code(), 0);
        assert_eq!(DeathCause::from_code(255), DeathCause::Unknown);
    }

    #[test]
    fn names_are_stable_and_unique() {
        let names = [
            DeathCause::Unknown.as_str(),
            DeathCause::Hunger.as_str(),
            DeathCause::OldAge.as_str(),
            DeathCause::Natural.as_str(),
            DeathCause::War.as_str(),
            DeathCause::Exploration.as_str(),
            DeathCause::Disease.as_str(),
            DeathCause::Fate.as_str(),
            DeathCause::Maternal.as_str(),
            DeathCause::Infant.as_str(),
        ];
        for (index, name) in names.iter().enumerate() {
            assert!(!name.is_empty());
            assert!(
                !names[..index].contains(name),
                "duplicate cause name {name}"
            );
        }
    }

    #[test]
    fn cause_event_is_one_byte_and_has_the_same_subject() {
        let mut out = ChangeSet::new();
        append_death_cause(&mut out, SystemId::new(46), being(7), DeathCause::OldAge)
            .expect("kind");
        assert_eq!(out.len(), 1);
        let event = &out.as_slice()[0];
        let Mutation::AppendEvent { draft } = event else {
            panic!("expected event");
        };
        assert_eq!(draft.kind.as_str(), EVENT_KIND_DEATH_CAUSE);
        assert_eq!(draft.subject, being(7));
        assert_eq!(draft.payload.len(), DEATH_CAUSE_PAYLOAD_LEN);
        assert_eq!(draft.payload.as_bytes(), &[DeathCause::OldAge.code()]);
    }
}
