//! 地下世界事实：帮派、秘密结社与不自由劳动（CAP-055）。
//!
//! # 本模块是什么，不是什么
//!
//! [`crate::systems::underworld_system`] 背后的事实层。帮派、秘密结社与
//! 人身依附关系都是*记录*，不是 [`crate::state::WorldState`] 的字段：`WorldState`
//! 仍停在 schema 版本 5，状态只存在于事实里。
//!
//! # 为什么需要状态机
//!
//! CAP-055 的验收标准是「身份与自由状态的迁移是合法的」。旧的
//! TypeScript 引擎只保留群体聚合量（`slaveCount`、`revoltRisk`），从没有
//! 单个 being 的状态，所以那里本来就不存在非法可言。这次移植把
//! 状态机显式写出，并拒绝非法边：
//!
//! ```
//! use world_sim::underworld::{FreedomMove, FreedomState, transition};
//!
//! // 自由者可以被束缚；被束缚的人可以被释放，也可以起事。
//! assert_eq!(transition(FreedomState::Free, FreedomMove::Bond, 0), Some(FreedomState::Bonded));
//! assert_eq!(transition(FreedomState::Bonded, FreedomMove::Manumit, 0), Some(FreedomState::Manumitted));
//! // 被释放的人第二天不能又被悄悄束缚，自由者也不能被「释放」。
//! assert_eq!(transition(FreedomState::Manumitted, FreedomMove::Bond, 0), None);
//! assert_eq!(transition(FreedomState::Free, FreedomMove::Manumit, 0), None);
//! ```
//!
//! 身份状态机是同一思路抬升一层：外人成为候补，候补成为成员，成员
//! 成为首领，上述任何一种身份都可以叛出——但叛出者永不回头，
//! 首领也不会被「晋升」两次。
//!
//! # 确定性
//!
//! 不用时钟、不用浮点、不用 [`std::collections::HashMap`]。being、帮派与结社按
//! [`std::collections::BTreeMap`] 顺序遍历，每一次掷点都来自以 being 为键的
//! [`crate::system::RngScope`] 流。

use std::collections::BTreeMap;

use world_domain::{EntityId, KindId, Tick};

use crate::state::WorldState;

/// 事实种类：一个 being 被束缚到某个持有者。
pub const EVENT_KIND_BONDED: &str = "underworld.bonded";
/// 事实种类：一个 being 从束缚中被释放。
pub const EVENT_KIND_FREED: &str = "underworld.freed";
/// 事实种类：被束缚的 being 起事。
pub const EVENT_KIND_REVOLT: &str = "underworld.revolt";
/// 事实种类：一个帮派创立。
pub const EVENT_KIND_GANG: &str = "underworld.gang";
/// 事实种类：帮派的影响力发生变动。
pub const EVENT_KIND_GANG_HIT: &str = "underworld.gang_hit";
/// 事实种类：一个秘密结社创立。
pub const EVENT_KIND_SOCIETY: &str = "underworld.society";
/// 事实种类：一个秘密结社被揭发。
pub const EVENT_KIND_EXPOSED: &str = "underworld.exposed";
/// 事实种类：一个 being 在结社内的身份发生变动。
pub const EVENT_KIND_IDENTITY: &str = "underworld.identity";

/// 账簿回看多远，单位本地年。
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// 一个 being 为活下去而接受束缚的饥饿阈值（基点）。
pub const BONDAGE_HUNGER_BP: i32 = 9_000;
/// 一个 being 接受束缚仆役时自身必须低于的饥饿阈值（基点）。
pub const PATRON_HUNGER_BP: i32 = 3_000;
/// 一条束缚关系持续多少本地天后持有者必须释放它。
pub const TERM_DAYS: u32 = 365;
/// 被释放的 being 在多少本地天内受保护、不会被再次束缚。
pub const PROTECTION_DAYS: u32 = 1_080;
/// 被束缚的 being 在一个季节内起事的概率（基点）。
pub const REVOLT_BP: i64 = 800;
/// 同一地点至少有多少被束缚者，起事才有可能。
pub const REVOLT_MIN_GROUP: usize = 2;

/// 一个本地年内创立一个帮派的概率（基点）。
pub const GANG_FOUND_BP: i64 = 500;
/// 世界能容纳多少帮派。
pub const MAX_GANGS: usize = 30;
/// 新帮派起步时的影响力。
pub const GANG_BASE_INFLUENCE: u16 = 40;
/// 一个本地年内同地点两个帮派为其火并的概率（基点）。
pub const TURF_WAR_BP: i64 = 1_000;
/// 至少多少个帮派共用一处，地盘战才有可能。
pub const TURF_MIN_GANGS: usize = 2;
/// 地盘战双方各损失的影响力。
pub const TURF_INFLUENCE_LOSS: i64 = 8;
/// 帮派首领死亡时该帮派损失的影响力。
pub const LEADER_DEATH_LOSS: i64 = 20;

/// 一个本地年内创立一个秘密结社的概率（基点）。
pub const SOCIETY_FOUND_BP: i64 = 300;
/// 世界能容纳多少秘密结社。
pub const MAX_SOCIETIES: usize = 20;
/// 新结社起步时的影响力。
pub const SOCIETY_BASE_INFLUENCE: u16 = 30;
/// 新结社起步时的隐蔽度。
pub const SOCIETY_BASE_SECRECY: u16 = 70;
/// 一个本地年内一个结社被揭发的概率（基点）。
pub const EXPOSED_BP: i64 = 1_000;
/// 一个结社被揭发时损失的隐蔽度。
pub const EXPOSED_SECRECY_LOSS: i64 = 20;
/// 一个结社被揭发时损失的影响力。
pub const EXPOSED_INFLUENCE_LOSS: i64 = 10;
/// 一个结社可携带的最高教义编码。
pub const DOCTRINE_CODE_MAX: u8 = 4;

/// 一个 tick 最多追加的同一族事实条数。
pub const MAX_BONDED_PER_TICK: usize = 2;
/// 一个 tick 最多追加的释放条数。
pub const MAX_FREED_PER_TICK: usize = 2;
/// 一个 tick 最多追加的起事条数。
pub const MAX_REVOLT_PER_TICK: usize = 2;
/// 一个 tick 最多追加的帮派事件条数。
pub const MAX_GANG_HITS_PER_TICK: usize = 2;
/// 一个 tick 最多追加的揭发条数。
pub const MAX_EXPOSED_PER_TICK: usize = 1;
/// 一个 tick 最多追加的创立条数。
pub const MAX_FOUNDINGS_PER_TICK: usize = 2;

/// [`Bond`] 载荷的头长度。
pub const BONDED_LEN: usize = 16 + 16 + 4;
/// 最大的 [`Bond`] 载荷。
pub const MAX_BONDED_PAYLOAD_LEN: usize = BONDED_LEN;
/// [`Release`] 载荷的头长度。
pub const FREED_LEN: usize = 16 + 4 + 1;
/// 最大的 [`Release`] 载荷。
pub const MAX_FREED_PAYLOAD_LEN: usize = FREED_LEN;
/// [`Revolt`] 载荷的头长度。
pub const REVOLT_LEN: usize = 16 + 4;
/// 最大的 [`Revolt`] 载荷。
pub const MAX_REVOLT_PAYLOAD_LEN: usize = REVOLT_LEN;
/// [`Gang`] 载荷的头长度。
pub const GANG_LEN: usize = 8 + 16 + 16 + 2 + 4;
/// 最大的 [`Gang`] 载荷。
pub const MAX_GANG_PAYLOAD_LEN: usize = GANG_LEN;
/// [`GangHit`] 载荷的头长度。
pub const GANG_HIT_LEN: usize = 8 + 2 + 1;
/// 最大的 [`GangHit`] 载荷。
pub const MAX_GANG_HIT_PAYLOAD_LEN: usize = GANG_HIT_LEN;
/// [`Society`] 载荷的头长度。
pub const SOCIETY_LEN: usize = 8 + 16 + 1 + 2 + 2 + 4;
/// 最大的 [`Society`] 载荷。
pub const MAX_SOCIETY_PAYLOAD_LEN: usize = SOCIETY_LEN;
/// [`SocietyExposed`] 载荷的头长度。
pub const EXPOSED_LEN: usize = 8 + 2 + 2 + 4;
/// 最大的 [`SocietyExposed`] 载荷。
pub const MAX_EXPOSED_PAYLOAD_LEN: usize = EXPOSED_LEN;
/// [`IdentityFact`] 载荷的头长度。
pub const IDENTITY_LEN: usize = 16 + 8 + 1 + 4;
/// 最大的 [`IdentityFact`] 载荷。
pub const MAX_IDENTITY_PAYLOAD_LEN: usize = IDENTITY_LEN;

/// 一个 being 是负有劳役、不负劳役、公开起事，还是已被释放。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FreedomState {
    /// 不负任何劳役。
    Free,
    /// 对持有者负有劳役。
    Bonded,
    /// 公开起事，反抗这条束缚。
    Rebel,
    /// 由持有者释放，并在一段时间内受保护、不会被再次束缚。
    Manumitted,
}

impl FreedomState {
    /// 该状态的稳定字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Free => 0,
            Self::Bonded => 1,
            Self::Rebel => 2,
            Self::Manumitted => 3,
        }
    }

    /// 解码字节编码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Free),
            1 => Some(Self::Bonded),
            2 => Some(Self::Rebel),
            3 => Some(Self::Manumitted),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Bonded => "bonded",
            Self::Rebel => "rebel",
            Self::Manumitted => "manumitted",
        }
    }
}

/// 一次离开某个自由状态的变动。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FreedomMove {
    /// 把某人束缚为仆役。
    Bond,
    /// 起身反抗一条束缚。
    Revolt,
    /// 释放一个被束缚的 being。
    Manumit,
    /// 把已被释放的 being 再次束缚。
    Rebind,
}

impl FreedomMove {
    /// 该变动的稳定字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Bond => 0,
            Self::Revolt => 1,
            Self::Manumit => 2,
            Self::Rebind => 3,
        }
    }

    /// 解码字节编码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Bond),
            1 => Some(Self::Revolt),
            2 => Some(Self::Manumit),
            3 => Some(Self::Rebind),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bond => "bond",
            Self::Revolt => "revolt",
            Self::Manumit => "manumit",
            Self::Rebind => "rebind",
        }
    }
}

/// 把一个变动施加到自由状态上；该边非法时返回 `None`。
///
/// `days_since_manumission` 只在再次束缚时被查询，而它在 [`PROTECTION_DAYS`]
/// 之后才重新合法。其余各边都忽略它，所以不记录释放日期的调用方
/// 仍能得到状态机其余部分的完整迁移表。
pub const fn transition(
    from: FreedomState,
    movement: FreedomMove,
    days_since_manumission: u32,
) -> Option<FreedomState> {
    match (from, movement) {
        (FreedomState::Free, FreedomMove::Bond) => Some(FreedomState::Bonded),
        (FreedomState::Bonded, FreedomMove::Revolt) => Some(FreedomState::Rebel),
        (FreedomState::Bonded, FreedomMove::Manumit) => Some(FreedomState::Manumitted),
        (FreedomState::Rebel, FreedomMove::Manumit) => Some(FreedomState::Manumitted),
        (FreedomState::Manumitted, FreedomMove::Rebind) => {
            if days_since_manumission >= PROTECTION_DAYS {
                Some(FreedomState::Bonded)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// 一个 being 在结社中的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdentityState {
    /// 不在该结社中。
    Outsider,
    /// 正在接受入社考察。
    Initiate,
    /// 正式成员。
    Member,
    /// 首领。
    Leader,
    /// 已离开；叛出者永不回头。
    Defected,
}

impl IdentityState {
    /// 该状态的稳定字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Outsider => 0,
            Self::Initiate => 1,
            Self::Member => 2,
            Self::Leader => 3,
            Self::Defected => 4,
        }
    }

    /// 解码字节编码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Outsider),
            1 => Some(Self::Initiate),
            2 => Some(Self::Member),
            3 => Some(Self::Leader),
            4 => Some(Self::Defected),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Outsider => "outsider",
            Self::Initiate => "initiate",
            Self::Member => "member",
            Self::Leader => "leader",
            Self::Defected => "defected",
        }
    }
}

/// 一次离开某个身份状态的变动。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdentityMove {
    /// 收一个外人作候补。
    Recruit,
    /// 把候补提升为成员。
    Promote,
    /// 取得或继续保有领导地位。
    Lead,
    /// 离开该结社。
    Defect,
    /// 把候补退回外人。
    Expel,
}

impl IdentityMove {
    /// 该变动的稳定字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Recruit => 0,
            Self::Promote => 1,
            Self::Lead => 2,
            Self::Defect => 3,
            Self::Expel => 4,
        }
    }

    /// 解码字节编码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Recruit),
            1 => Some(Self::Promote),
            2 => Some(Self::Lead),
            3 => Some(Self::Defect),
            4 => Some(Self::Expel),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Recruit => "recruit",
            Self::Promote => "promote",
            Self::Lead => "lead",
            Self::Defect => "defect",
            Self::Expel => "expel",
        }
    }
}

/// 把一个变动施加到身份状态上；该边非法时返回 `None`。
pub const fn identity_transition(
    from: IdentityState,
    movement: IdentityMove,
) -> Option<IdentityState> {
    match (from, movement) {
        (IdentityState::Outsider, IdentityMove::Recruit) => Some(IdentityState::Initiate),
        (IdentityState::Outsider, IdentityMove::Lead) => Some(IdentityState::Leader),
        (IdentityState::Initiate, IdentityMove::Promote) => Some(IdentityState::Member),
        (IdentityState::Initiate, IdentityMove::Expel) => Some(IdentityState::Outsider),
        (IdentityState::Member, IdentityMove::Lead) => Some(IdentityState::Leader),
        (IdentityState::Leader, IdentityMove::Defect) => Some(IdentityState::Defected),
        (IdentityState::Member, IdentityMove::Defect) => Some(IdentityState::Defected),
        (IdentityState::Initiate, IdentityMove::Defect) => Some(IdentityState::Defected),
        _ => None,
    }
}

/// 一个 being 被释放的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReleaseReason {
    /// 期限已到。
    TermServed,
    /// 该 being 起事并赢得了自由。
    Revolt,
}

impl ReleaseReason {
    /// 该原因的稳定字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::TermServed => 0,
            Self::Revolt => 1,
        }
    }

    /// 解码字节编码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::TermServed),
            1 => Some(Self::Revolt),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TermServed => "term_served",
            Self::Revolt => "revolt",
        }
    }
}

/// 一个帮派影响力变动的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GangCause {
    /// 一场地盘战。
    TurfWar,
    /// 首领死亡。
    LeaderDeath,
}

impl GangCause {
    /// 该原因的稳定字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::TurfWar => 0,
            Self::LeaderDeath => 1,
        }
    }

    /// 解码字节编码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::TurfWar),
            1 => Some(Self::LeaderDeath),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TurfWar => "turf_war",
            Self::LeaderDeath => "leader_death",
        }
    }
}

/// 一条确定某个 being 自由状态的事实。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Servitude {
    /// 状态发生变动的 being。
    pub being: EntityId,
    /// 束缚时为持有者；其余情况为该 being 自身。
    pub holder: EntityId,
    /// 变动后的状态。
    pub state: FreedomState,
    /// 该事实提交时的本地日。
    pub day: u32,
    /// 释放时的原因。
    pub reason: ReleaseReason,
}

impl Servitude {
    /// 把束缚编码为事实载荷字节。
    pub fn bond_payload(being: EntityId, holder: EntityId, day: u32) -> Vec<u8> {
        let mut payload = Vec::with_capacity(BONDED_LEN);
        payload.extend_from_slice(&being.raw().to_le_bytes());
        payload.extend_from_slice(&holder.raw().to_le_bytes());
        payload.extend_from_slice(&day.to_le_bytes());
        payload
    }

    /// 解码一条束缚事实。
    pub fn from_bond(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_BONDED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != BONDED_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            holder: EntityId::from_raw(u128::from_le_bytes(block(payload, 16))).ok()?,
            state: FreedomState::Bonded,
            day: u32::from_le_bytes(word4(payload, 32)),
            reason: ReleaseReason::TermServed,
        })
    }

    /// 把释放编码为事实载荷字节。
    pub fn release_payload(being: EntityId, day: u32, reason: ReleaseReason) -> Vec<u8> {
        let mut payload = Vec::with_capacity(FREED_LEN);
        payload.extend_from_slice(&being.raw().to_le_bytes());
        payload.extend_from_slice(&day.to_le_bytes());
        payload.push(reason.code());
        payload
    }

    /// 解码一条释放事实。
    pub fn from_release(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_FREED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != FREED_LEN {
            return None;
        }
        let reason = ReleaseReason::from_code(payload[20])?;
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            holder: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            state: FreedomState::Manumitted,
            day: u32::from_le_bytes(word4(payload, 16)),
            reason,
        })
    }

    /// 把起事编码为事实载荷字节。
    pub fn revolt_payload(being: EntityId, day: u32) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REVOLT_LEN);
        payload.extend_from_slice(&being.raw().to_le_bytes());
        payload.extend_from_slice(&day.to_le_bytes());
        payload
    }

    /// 解码一条起事事实。
    pub fn from_revolt(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_REVOLT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != REVOLT_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            holder: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            state: FreedomState::Rebel,
            day: u32::from_le_bytes(word4(payload, 16)),
            reason: ReleaseReason::Revolt,
        })
    }
}

/// 一次帮派创立。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Gang {
    /// 该帮派的标识。
    pub gang_id: u64,
    /// 领导它的 being。
    pub leader: EntityId,
    /// 它活动的据点。
    pub location: EntityId,
    /// 它的影响力，`0..=100`。
    pub influence: u16,
    /// 它创立时的本地日。
    pub day: u32,
}

impl Gang {
    /// 把该事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(GANG_LEN);
        payload.extend_from_slice(&self.gang_id.to_le_bytes());
        payload.extend_from_slice(&self.leader.raw().to_le_bytes());
        payload.extend_from_slice(&self.location.raw().to_le_bytes());
        payload.extend_from_slice(&self.influence.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条帮派事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_GANG {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != GANG_LEN {
            return None;
        }
        let influence = u16::from_le_bytes(word2(payload, 40));
        if influence > 100 {
            return None;
        }
        Some(Self {
            gang_id: u64::from_le_bytes(word(payload, 0)),
            leader: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            location: EntityId::from_raw(u128::from_le_bytes(block(payload, 24))).ok()?,
            influence,
            day: u32::from_le_bytes(word4(payload, 42)),
        })
    }
}

/// 帮派影响力的一次变动。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GangHit {
    /// 影响力发生变动的帮派。
    pub gang_id: u64,
    /// 变动后的影响力，`0..=100`。
    pub influence: u16,
    /// 变动的原因。
    pub cause: GangCause,
}

impl GangHit {
    /// 把该事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(GANG_HIT_LEN);
        payload.extend_from_slice(&self.gang_id.to_le_bytes());
        payload.extend_from_slice(&self.influence.to_le_bytes());
        payload.push(self.cause.code());
        payload
    }

    /// 解码一条帮派事件事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_GANG_HIT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != GANG_HIT_LEN {
            return None;
        }
        let influence = u16::from_le_bytes(word2(payload, 8));
        if influence > 100 {
            return None;
        }
        Some(Self {
            gang_id: u64::from_le_bytes(word(payload, 0)),
            influence,
            cause: GangCause::from_code(payload[10])?,
        })
    }
}

/// 一次秘密结社创立。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Society {
    /// 该结社的标识。
    pub society_id: u64,
    /// 领导它的 being。
    pub leader: EntityId,
    /// 它的教义，以一个小编码表示。
    pub doctrine: u8,
    /// 它的影响力，`0..=100`。
    pub influence: u16,
    /// 它的隐蔽度，`0..=100`。
    pub secrecy: u16,
    /// 它创立时的本地日。
    pub day: u32,
}

impl Society {
    /// 把该事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(SOCIETY_LEN);
        payload.extend_from_slice(&self.society_id.to_le_bytes());
        payload.extend_from_slice(&self.leader.raw().to_le_bytes());
        payload.push(self.doctrine);
        payload.extend_from_slice(&self.influence.to_le_bytes());
        payload.extend_from_slice(&self.secrecy.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条结社事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_SOCIETY {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != SOCIETY_LEN {
            return None;
        }
        if payload[24] > DOCTRINE_CODE_MAX {
            return None;
        }
        let influence = u16::from_le_bytes(word2(payload, 25));
        let secrecy = u16::from_le_bytes(word2(payload, 27));
        if influence > 100 || secrecy > 100 {
            return None;
        }
        Some(Self {
            society_id: u64::from_le_bytes(word(payload, 0)),
            leader: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            doctrine: payload[24],
            influence,
            secrecy,
            day: u32::from_le_bytes(word4(payload, 29)),
        })
    }
}

/// 一次秘密结社的揭发。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SocietyExposed {
    /// 被揭发的结社。
    pub society_id: u64,
    /// 揭发后它的隐蔽度。
    pub secrecy: u16,
    /// 揭发后它的影响力。
    pub influence: u16,
    /// 揭发发生时的本地日。
    pub day: u32,
}

impl SocietyExposed {
    /// 把该事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXPOSED_LEN);
        payload.extend_from_slice(&self.society_id.to_le_bytes());
        payload.extend_from_slice(&self.secrecy.to_le_bytes());
        payload.extend_from_slice(&self.influence.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条揭发事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_EXPOSED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != EXPOSED_LEN {
            return None;
        }
        let secrecy = u16::from_le_bytes(word2(payload, 8));
        let influence = u16::from_le_bytes(word2(payload, 10));
        if secrecy > 100 || influence > 100 {
            return None;
        }
        Some(Self {
            society_id: u64::from_le_bytes(word(payload, 0)),
            secrecy,
            influence,
            day: u32::from_le_bytes(word4(payload, 12)),
        })
    }
}

/// 结社内的一次身份变动。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IdentityFact {
    /// 身份发生变动的 being。
    pub being: EntityId,
    /// 它在其内部变动的那个结社。
    pub society_id: u64,
    /// 变动后的状态。
    pub state: IdentityState,
    /// 变动发生时的本地日。
    pub day: u32,
}

impl IdentityFact {
    /// 把该事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(IDENTITY_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.society_id.to_le_bytes());
        payload.push(self.state.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条身份事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_IDENTITY {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != IDENTITY_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            society_id: u64::from_le_bytes(word(payload, 16)),
            state: IdentityState::from_code(payload[24])?,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// 束缚关系的事实种类。
///
/// # 错误
///
/// 当种类字符串不是合法的 [`KindId`] 时，返回 [`world_domain::DomainError`]。
pub fn bonded_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_BONDED)
}

/// 释放事实的事实种类。
///
/// # 错误
///
/// 见 [`bonded_kind`]。
pub fn freed_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_FREED)
}

/// 起事事实的事实种类。
///
/// # 错误
///
/// 见 [`bonded_kind`]。
pub fn revolt_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_REVOLT)
}

/// 帮派创立事实的事实种类。
///
/// # 错误
///
/// 见 [`bonded_kind`]。
pub fn gang_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_GANG)
}

/// 帮派影响力变动事实的事实种类。
///
/// # 错误
///
/// 见 [`bonded_kind`]。
pub fn gang_hit_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_GANG_HIT)
}

/// 结社创立事实的事实种类。
///
/// # 错误
///
/// 见 [`bonded_kind`]。
pub fn society_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_SOCIETY)
}

/// 揭发事实的事实种类。
///
/// # 错误
///
/// 见 [`bonded_kind`]。
pub fn exposed_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_EXPOSED)
}

/// 身份变动事实的事实种类。
///
/// # 错误
///
/// 见 [`bonded_kind`]。
pub fn identity_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_IDENTITY)
}

/// 一个本地日持续多少个 tick。
///
/// 日长为零意味着时钟已损坏；此时替换为世界规则中的日长，使系统
/// 永远不会除以零（JOB-0114）。
pub fn ticks_per_day(state: &WorldState) -> u64 {
    let day = u64::from(state.meta.clock.day_length_ticks);
    if day == 0 {
        return u64::from(state.rules.ticks_per_day);
    }
    day
}

/// 一个本地年持续多少个 tick。
pub fn ticks_per_year(state: &WorldState) -> u64 {
    let days = u64::from(state.meta.clock.days_per_year);
    let days = if days == 0 {
        u64::from(crate::state::DEFAULT_DAYS_PER_YEAR)
    } else {
        days
    };
    ticks_per_day(state).saturating_mul(days)
}

/// 某个 tick 落在哪个本地日。
pub fn day_of(state: &WorldState, tick: Tick) -> u32 {
    u32::try_from(tick.get() / ticks_per_day(state)).unwrap_or(u32::MAX)
}

/// 某个 tick 落在哪个本地年。
pub fn year_of(state: &WorldState, tick: Tick) -> u32 {
    u32::try_from(tick.get() / ticks_per_year(state)).unwrap_or(u32::MAX)
}

/// 某个 tick 落在哪个季节序号，按自纪元起的本地季计数。
pub fn season_of(state: &WorldState, tick: Tick) -> u32 {
    let year = year_of(state, tick);
    let days = u64::from(day_of(state, tick));
    let season_days = u64::from(crate::life::DAYS_PER_SEASON);
    let within_year_days = days
        % u64::from(if state.meta.clock.days_per_year == 0 {
            crate::state::DEFAULT_DAYS_PER_YEAR
        } else {
            state.meta.clock.days_per_year
        });
    let season = u32::try_from(within_year_days / season_days).unwrap_or(0);
    year.saturating_mul(4).saturating_add(season)
}

/// 由 `leader` 在 `year` 创立的帮派的稳定标识。
pub const fn gang_id_for(year: u32, leader: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= year as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (leader.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x4741_4e47;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 由 `leader` 在 `year` 创立的结社的稳定标识。
pub const fn society_id_for(year: u32, leader: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= year as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (leader.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x534f_4321;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 在有符号变动之后，把影响力或隐蔽度夹取到 `0..=100`。
pub fn clamp_score(score: i64) -> u16 {
    u16::try_from(score.clamp(0, 100)).unwrap_or(0)
}

/// 在 `now` 时刻可见的地下世界事实。
#[derive(Debug, Clone, Default)]
pub struct UnderworldLedger {
    /// 每个 being 的每条劳役事实，按提交顺序。
    pub servitude: BTreeMap<EntityId, Vec<Servitude>>,
    /// 按标识索引的每个帮派。
    pub gangs: BTreeMap<u64, Gang>,
    /// 按标识索引的每个结社。
    pub societies: BTreeMap<u64, Society>,
    /// 按结社索引的每次揭发。
    pub exposed: BTreeMap<u64, SocietyExposed>,
    /// 每个 being 的每条身份事实，按提交顺序。
    pub identity: BTreeMap<EntityId, Vec<IdentityFact>>,
}

impl UnderworldLedger {
    /// 该 being 当前的自由事实；从未有过时为 `None`。
    pub fn freedom(&self, being: EntityId) -> Option<Servitude> {
        self.servitude
            .get(&being)
            .and_then(|steps| steps.last())
            .copied()
    }

    /// 该 being 的自由状态，默认为 [`FreedomState::Free`]。
    pub fn freedom_state(&self, being: EntityId) -> FreedomState {
        self.freedom(being)
            .map_or(FreedomState::Free, |step| step.state)
    }

    /// 自该 being 被释放起过了多少本地日；未被释放过时为 `None`。
    pub fn days_since_manumission(&self, being: EntityId, day: u32) -> Option<u32> {
        let step = self.freedom(being)?;
        if step.state != FreedomState::Manumitted {
            return None;
        }
        Some(day.saturating_sub(step.day))
    }

    /// 该 being 负有劳役时的持有者。
    pub fn holder(&self, being: EntityId) -> Option<EntityId> {
        let step = self.freedom(being)?;
        if step.state == FreedomState::Bonded {
            Some(step.holder)
        } else {
            None
        }
    }

    /// 该 being 在 `day` 时是否仍被束缚且期限已到。
    pub fn term_served(&self, being: EntityId, day: u32) -> bool {
        let Some(step) = self.freedom(being) else {
            return false;
        };
        step.state == FreedomState::Bonded && day.saturating_sub(step.day) >= TERM_DAYS
    }

    /// 以 `leader` 为首的帮派。
    pub fn gang_of_leader(&self, leader: EntityId) -> Option<Gang> {
        self.gangs
            .values()
            .copied()
            .find(|gang| gang.leader == leader)
    }

    /// 该 being 是否领导一个帮派。
    pub fn leads_a_gang(&self, leader: EntityId) -> bool {
        self.gang_of_leader(leader).is_some()
    }

    /// 该 being 是否领导一个秘密结社。
    pub fn leads_a_society(&self, leader: EntityId) -> bool {
        self.societies
            .values()
            .any(|society| society.leader == leader)
    }

    /// 一个 being 在某一个结社内的身份事实，按提交顺序。
    pub fn identity_of(&self, being: EntityId) -> &[IdentityFact] {
        self.identity.get(&being).map_or(&[], Vec::as_slice)
    }

    /// 该 being 在 `society_id` 内的身份状态，默认为外人。
    pub fn identity_state(&self, being: EntityId, society_id: u64) -> IdentityState {
        self.identity_of(being)
            .iter()
            .rev()
            .find(|fact| fact.society_id == society_id)
            .map_or(IdentityState::Outsider, |fact| fact.state)
    }

    /// 有多少帮派以 `location` 为据点。
    pub fn gangs_at(&self, location: EntityId) -> Vec<Gang> {
        self.gangs
            .values()
            .copied()
            .filter(|gang| gang.location == location)
            .collect()
    }

    /// 在世界状态给定的情况下，`location` 处关押着多少被束缚者。
    pub fn bonded_at(&self, state: &WorldState, location: EntityId) -> Vec<EntityId> {
        self.servitude
            .iter()
            .filter(|(being, steps)| {
                let last = steps.last().copied();
                let bound = last.is_some_and(|step| step.state == FreedomState::Bonded);
                bound
                    && state
                        .society
                        .beings
                        .get(being)
                        .is_some_and(|record| record.location == location && record.alive)
            })
            .map(|(being, _)| *being)
            .collect()
    }
}

/// 从叙事日志中的事实重建账簿。
pub fn ledger(state: &WorldState, now: Tick) -> UnderworldLedger {
    let mut ledger = UnderworldLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(ticks_per_year(state)));
    for event in state
        .narrative
        .folded_events()
        .filter(|event| event.tick().get() >= window_start)
    {
        if let Some(step) = Servitude::from_bond(event) {
            ledger.servitude.entry(step.being).or_default().push(step);
        } else if let Some(step) = Servitude::from_release(event) {
            ledger.servitude.entry(step.being).or_default().push(step);
        } else if let Some(step) = Servitude::from_revolt(event) {
            ledger.servitude.entry(step.being).or_default().push(step);
        } else if let Some(gang) = Gang::from_event(event) {
            ledger.gangs.insert(gang.gang_id, gang);
        } else if let Some(hit) = GangHit::from_event(event) {
            if let Some(gang) = ledger.gangs.get_mut(&hit.gang_id) {
                gang.influence = hit.influence;
            }
        } else if let Some(society) = Society::from_event(event) {
            ledger.societies.insert(society.society_id, society);
        } else if let Some(exposed) = SocietyExposed::from_event(event) {
            if let Some(society) = ledger.societies.get_mut(&exposed.society_id) {
                society.secrecy = exposed.secrecy;
                society.influence = exposed.influence;
            }
            ledger.exposed.insert(exposed.society_id, exposed);
        } else if let Some(fact) = IdentityFact::from_event(event) {
            ledger.identity.entry(fact.being).or_default().push(fact);
        }
    }
    ledger
}

/// 可能接受束缚的在世 being，升序，以及会持有他们的东家。
///
/// 会饿死的 being 接受同地点另一个不会饿死的 being 的役使。
/// 东家按确定性方式挑选：最靠前且合格的 [`EntityId`]。
pub fn bonding_candidates(
    state: &WorldState,
    ledger: &UnderworldLedger,
    day: u32,
) -> Vec<(EntityId, EntityId)> {
    let mut candidates = Vec::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        if being.hunger.get() < BONDAGE_HUNGER_BP {
            continue;
        }
        let current = ledger.freedom_state(being.id);
        let allowed = match current {
            FreedomState::Free => true,
            FreedomState::Manumitted => ledger
                .days_since_manumission(being.id, day)
                .is_some_and(|days| transition(current, FreedomMove::Rebind, days).is_some()),
            FreedomState::Bonded | FreedomState::Rebel => false,
        };
        if !allowed {
            continue;
        }
        let patron = state.society.beings.values().find(|other| {
            other.id != being.id
                && other.alive
                && other.location == being.location
                && other.hunger.get() < PATRON_HUNGER_BP
        });
        if let Some(patron) = patron {
            candidates.push((being.id, patron.id));
        }
    }
    candidates.truncate(MAX_BONDED_PER_TICK);
    candidates
}

/// 期限已到的被束缚 being，升序。
pub fn manumission_candidates(
    state: &WorldState,
    ledger: &UnderworldLedger,
    day: u32,
) -> Vec<(EntityId, ReleaseReason)> {
    let mut candidates: Vec<(EntityId, ReleaseReason)> = ledger
        .servitude
        .keys()
        .copied()
        .filter(|being| {
            state
                .society
                .beings
                .get(being)
                .is_some_and(|record| record.alive)
                && ledger.term_served(*being, day)
        })
        .map(|being| (being, ReleaseReason::TermServed))
        .collect();
    candidates.truncate(MAX_FREED_PER_TICK);
    candidates
}

/// 可能在 `season` 起事的被束缚 being，升序。
///
/// 起事需要同伴：一个地点只有一个被束缚者时无人可与之共同起事，这个下限就是
/// [`REVOLT_MIN_GROUP`]，直接来自旧引擎按群体处理的起事规则。
pub fn revolt_candidates(
    state: &WorldState,
    ledger: &UnderworldLedger,
    season: u32,
) -> Vec<EntityId> {
    let mut candidates = Vec::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        if ledger.freedom_state(being.id) != FreedomState::Bonded {
            continue;
        }
        let mut group = ledger.bonded_at(state, being.location);
        if group.len() < REVOLT_MIN_GROUP {
            continue;
        }
        group.sort_unstable();
        if !group.contains(&being.id) {
            continue;
        }
        // 按 being 自身标识在每个季节内去重，这样一个 being 无论
        // 该季节容纳多少个 tick，都不会起事两次。
        let mixed = (being.id.raw() as u32) ^ season.wrapping_mul(0x9e37_79b9);
        if mixed % 10_000 >= u32::try_from(REVOLT_BP).unwrap_or(800) {
            continue;
        }
        candidates.push(being.id);
    }
    candidates.truncate(MAX_REVOLT_PER_TICK);
    candidates
}

/// 可能在不止一个帮派活动的地点火并的帮派，按帮派 id 升序。
pub fn turf_war_candidates(ledger: &UnderworldLedger) -> Vec<(u64, u64)> {
    let mut locations: Vec<EntityId> = ledger.gangs.values().map(|gang| gang.location).collect();
    locations.sort_unstable();
    locations.dedup();
    let mut pairs = Vec::new();
    for location in locations {
        let mut gangs = ledger.gangs_at(location);
        gangs.sort_by_key(|gang| gang.gang_id);
        if gangs.len() < TURF_MIN_GANGS {
            continue;
        }
        pairs.push((gangs[0].gang_id, gangs[1].gang_id));
    }
    pairs.truncate(MAX_GANG_HITS_PER_TICK);
    pairs
}

/// 可能领导新帮派的在世 being，升序，以及当前已有的帮派数。
pub fn gang_founders(state: &WorldState, ledger: &UnderworldLedger) -> Vec<EntityId> {
    if ledger.gangs.len() >= MAX_GANGS {
        return Vec::new();
    }
    state
        .society
        .beings
        .values()
        .filter(|being| {
            being.alive && !ledger.leads_a_gang(being.id) && !ledger.leads_a_society(being.id)
        })
        .map(|being| being.id)
        .collect()
}

/// 可能领导新秘密结社的在世 being，升序。
pub fn society_founders(state: &WorldState, ledger: &UnderworldLedger) -> Vec<EntityId> {
    if ledger.societies.len() >= MAX_SOCIETIES {
        return Vec::new();
    }
    state
        .society
        .beings
        .values()
        .filter(|being| {
            being.alive && !ledger.leads_a_society(being.id) && !ledger.leads_a_gang(being.id)
        })
        .map(|being| being.id)
        .collect()
}

/// 本 tick 可能被揭发的结社，按标识升序。
pub fn exposure_candidates(ledger: &UnderworldLedger) -> Vec<u64> {
    let mut candidates: Vec<u64> = ledger
        .societies
        .keys()
        .copied()
        .filter(|id| !ledger.exposed.contains_key(id))
        .collect();
    candidates.sort_unstable();
    candidates.truncate(MAX_EXPOSED_PER_TICK);
    candidates
}

/// 从载荷中读取一个 8 字节小端字。
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

/// 从载荷中读取一个 4 字节小端字。
fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// 从载荷中读取一个 2 字节小端字。
fn word2(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
    out
}

/// 从载荷中读取一个 16 字节的标识。
fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Payload, SystemId, WorldId,
    };

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("kind id"),
            EventActor::System(SystemId::new(23)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn the_freedom_table_is_exhaustive_and_legal_only_where_it_says_so() {
        let states = [
            FreedomState::Free,
            FreedomState::Bonded,
            FreedomState::Rebel,
            FreedomState::Manumitted,
        ];
        let moves = [
            FreedomMove::Bond,
            FreedomMove::Revolt,
            FreedomMove::Manumit,
            FreedomMove::Rebind,
        ];
        let mut legal = 0;
        for state in states {
            for movement in moves {
                let fresh = transition(state, movement, 0);
                let seasoned = transition(state, movement, PROTECTION_DAYS);
                if state == FreedomState::Manumitted && movement == FreedomMove::Rebind {
                    assert_eq!(fresh, None, "a fresh release must not be re-bound");
                    assert_eq!(seasoned, Some(FreedomState::Bonded));
                    legal += 1;
                    continue;
                }
                assert_eq!(
                    fresh, seasoned,
                    "the protection window leaked into {state:?}/{movement:?}"
                );
                if fresh.is_some() {
                    legal += 1;
                }
            }
        }
        assert_eq!(
            legal, 5,
            "the freedom machine must have exactly five legal edges"
        );
    }

    #[test]
    fn the_identity_table_is_exhaustive_and_a_defector_never_returns() {
        let states = [
            IdentityState::Outsider,
            IdentityState::Initiate,
            IdentityState::Member,
            IdentityState::Leader,
            IdentityState::Defected,
        ];
        let moves = [
            IdentityMove::Recruit,
            IdentityMove::Promote,
            IdentityMove::Lead,
            IdentityMove::Defect,
            IdentityMove::Expel,
        ];
        for state in states {
            for movement in moves {
                let next = identity_transition(state, movement);
                if state == IdentityState::Defected {
                    assert_eq!(next, None, "a defector must never move again");
                }
                if movement == IdentityMove::Defect {
                    let inside =
                        state != IdentityState::Outsider && state != IdentityState::Defected;
                    assert_eq!(
                        next.is_some(),
                        inside,
                        "only somebody inside the society can defect ({state:?})"
                    );
                }
            }
        }
        assert_eq!(
            identity_transition(IdentityState::Initiate, IdentityMove::Defect),
            Some(IdentityState::Defected)
        );
        assert_eq!(
            identity_transition(IdentityState::Leader, IdentityMove::Promote),
            None
        );
    }

    #[test]
    fn a_bond_round_trips_and_a_release_round_trips() {
        let being = id(EntityKind::Being, 4);
        let holder = id(EntityKind::Being, 9);
        let bond = envelope(
            EVENT_KIND_BONDED,
            1,
            being,
            Servitude::bond_payload(being, holder, 12),
        );
        let step = Servitude::from_bond(&bond).expect("bond decodes");
        assert_eq!(step.being, being);
        assert_eq!(step.holder, holder);
        assert_eq!(step.state, FreedomState::Bonded);
        assert_eq!(step.day, 12);

        let release = envelope(
            EVENT_KIND_FREED,
            2,
            being,
            Servitude::release_payload(being, 20, ReleaseReason::TermServed),
        );
        let step = Servitude::from_release(&release).expect("release decodes");
        assert_eq!(step.state, FreedomState::Manumitted);
        assert_eq!(step.reason, ReleaseReason::TermServed);
    }

    #[test]
    fn an_unknown_release_reason_is_rejected() {
        let being = id(EntityKind::Being, 4);
        let mut payload = Servitude::release_payload(being, 20, ReleaseReason::TermServed);
        payload[20] = 7;
        let event = envelope(EVENT_KIND_FREED, 2, being, payload);
        assert_eq!(Servitude::from_release(&event), None);
    }

    #[test]
    fn a_gang_round_trips_and_influence_out_of_range_is_rejected() {
        let gang = Gang {
            gang_id: 5,
            leader: id(EntityKind::Being, 1),
            location: id(EntityKind::Location, 2),
            influence: 40,
            day: 3,
        };
        let event = envelope(EVENT_KIND_GANG, 1, gang.leader, gang.to_payload());
        assert_eq!(Gang::from_event(&event), Some(gang));

        let mut payload = gang.to_payload();
        payload[40..42].copy_from_slice(&200u16.to_le_bytes());
        let event = envelope(EVENT_KIND_GANG, 1, gang.leader, payload);
        assert_eq!(Gang::from_event(&event), None);
    }

    #[test]
    fn a_society_and_an_exposure_round_trip() {
        let society = Society {
            society_id: 8,
            leader: id(EntityKind::Being, 2),
            doctrine: 3,
            influence: 30,
            secrecy: 70,
            day: 4,
        };
        let event = envelope(EVENT_KIND_SOCIETY, 1, society.leader, society.to_payload());
        assert_eq!(Society::from_event(&event), Some(society));

        let exposed = SocietyExposed {
            society_id: 8,
            secrecy: 50,
            influence: 20,
            day: 9,
        };
        let event = envelope(EVENT_KIND_EXPOSED, 2, society.leader, exposed.to_payload());
        assert_eq!(SocietyExposed::from_event(&event), Some(exposed));
    }

    #[test]
    fn a_society_with_an_unknown_doctrine_is_rejected() {
        let society = Society {
            society_id: 8,
            leader: id(EntityKind::Being, 2),
            doctrine: DOCTRINE_CODE_MAX,
            influence: 30,
            secrecy: 70,
            day: 4,
        };
        let mut payload = society.to_payload();
        payload[24] = DOCTRINE_CODE_MAX + 1;
        let event = envelope(EVENT_KIND_SOCIETY, 1, society.leader, payload);
        assert_eq!(Society::from_event(&event), None);
    }

    #[test]
    fn an_identity_fact_round_trips_and_rejects_an_unknown_state() {
        let fact = IdentityFact {
            being: id(EntityKind::Being, 3),
            society_id: 8,
            state: IdentityState::Leader,
            day: 5,
        };
        let event = envelope(EVENT_KIND_IDENTITY, 1, fact.being, fact.to_payload());
        assert_eq!(IdentityFact::from_event(&event), Some(fact));

        let mut payload = fact.to_payload();
        payload[24] = 9;
        let event = envelope(EVENT_KIND_IDENTITY, 1, fact.being, payload);
        assert_eq!(IdentityFact::from_event(&event), None);
    }

    #[test]
    fn every_closed_code_set_round_trips_and_rejects_the_sentinel() {
        for code in 0..=3 {
            assert_eq!(
                FreedomState::from_code(code).map(FreedomState::code),
                Some(code)
            );
            assert_eq!(
                FreedomMove::from_code(code).map(FreedomMove::code),
                Some(code)
            );
        }
        for code in 0..=4 {
            assert_eq!(
                IdentityState::from_code(code).map(IdentityState::code),
                Some(code)
            );
            assert_eq!(
                IdentityMove::from_code(code).map(IdentityMove::code),
                Some(code)
            );
        }
        for code in 0..=1 {
            assert_eq!(
                ReleaseReason::from_code(code).map(ReleaseReason::code),
                Some(code)
            );
            assert_eq!(GangCause::from_code(code).map(GangCause::code), Some(code));
        }
        assert_eq!(FreedomState::from_code(4), None);
        assert_eq!(IdentityState::from_code(5), None);
        assert_eq!(ReleaseReason::from_code(2), None);
        assert_eq!(GangCause::from_code(2), None);
    }

    #[test]
    fn scores_clamp_instead_of_wrapping() {
        assert_eq!(clamp_score(-8), 0);
        assert_eq!(clamp_score(42), 42);
        assert_eq!(clamp_score(100), 100);
        assert_eq!(clamp_score(101), 100);
        assert_eq!(clamp_score(i64::MAX), 100);
    }

    #[test]
    fn identifiers_are_stable_and_distinguish_leaders() {
        let first = id(EntityKind::Being, 1);
        let second = id(EntityKind::Being, 2);
        assert_eq!(gang_id_for(3, first), gang_id_for(3, first));
        assert_ne!(gang_id_for(3, first), gang_id_for(3, second));
        assert_ne!(gang_id_for(3, first), gang_id_for(4, first));
        assert_ne!(gang_id_for(3, first), society_id_for(3, first));
    }
}
