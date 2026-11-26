//! Underworld facts: gangs, secret societies and unfree labour (CAP-055).
//!
//! # What this module is, and what it is not
//!
//! The fact layer behind [`crate::systems::underworld_system`]. A gang, a secret society and a
//! bond of servitude are all *records*, not [`crate::state::WorldState`] fields: `WorldState`
//! stays at schema version 5, and the facts are the only place a status lives.
//!
//! # Why a status machine at all
//!
//! CAP-055's acceptance criterion is "identity and freedom transitions are legal". The old
//! TypeScript engines kept only a group aggregate (`slaveCount`, `revoltRisk`) and never had a
//! per-being status, so nothing in them could be illegal in the first place. This port states
//! the machine explicitly and refuses the illegal edges:
//!
//! ```
//! use world_sim::underworld::{FreedomMove, FreedomState, transition};
//!
//! // A free person can be bound; a bound person can be freed or can revolt.
//! assert_eq!(transition(FreedomState::Free, FreedomMove::Bond, 0), Some(FreedomState::Bonded));
//! assert_eq!(transition(FreedomState::Bonded, FreedomMove::Manumit, 0), Some(FreedomState::Manumitted));
//! // A freed person cannot be quietly re-bound the next day, and a free person cannot be freed.
//! assert_eq!(transition(FreedomState::Manumitted, FreedomMove::Bond, 0), None);
//! assert_eq!(transition(FreedomState::Free, FreedomMove::Manumit, 0), None);
//! ```
//!
//! The identity machine is the same idea one level up: an outsider becomes an initiate, an
//! initiate a member, a member a leader, and any of those can defect — but a defector never
//! comes back, and a leader is never "promoted" twice.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Beings, gangs and societies are visited
//! in [`std::collections::BTreeMap`] order, and every draw comes from a
//! [`crate::system::RngScope`] stream keyed by a being.

use std::collections::BTreeMap;

use world_domain::{EntityId, KindId, Tick};

use crate::state::WorldState;

/// Fact kind: a being was bound to a holder.
pub const EVENT_KIND_BONDED: &str = "underworld.bonded";
/// Fact kind: a being was released from a bond.
pub const EVENT_KIND_FREED: &str = "underworld.freed";
/// Fact kind: a bound being revolted.
pub const EVENT_KIND_REVOLT: &str = "underworld.revolt";
/// Fact kind: a gang was founded.
pub const EVENT_KIND_GANG: &str = "underworld.gang";
/// Fact kind: a gang's influence moved.
pub const EVENT_KIND_GANG_HIT: &str = "underworld.gang_hit";
/// Fact kind: a secret society was founded.
pub const EVENT_KIND_SOCIETY: &str = "underworld.society";
/// Fact kind: a secret society was exposed.
pub const EVENT_KIND_EXPOSED: &str = "underworld.exposed";
/// Fact kind: a being's identity inside a society moved.
pub const EVENT_KIND_IDENTITY: &str = "underworld.identity";

/// How far back the ledger reads, in local years.
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// Hunger (basis points) at which a being will accept a bond to survive.
pub const BONDAGE_HUNGER_BP: i32 = 9_000;
/// Hunger (basis points) a being must be under to take a bondservant on.
pub const PATRON_HUNGER_BP: i32 = 3_000;
/// Local days a bond runs before the holder must release it.
pub const TERM_DAYS: u32 = 360;
/// Local days a released being is protected from being bound again.
pub const PROTECTION_DAYS: u32 = 1_080;
/// Chance (basis points) that a bound being revolts in a season.
pub const REVOLT_BP: i64 = 800;
/// How many bound beings at one place it takes before a revolt is possible at all.
pub const REVOLT_MIN_GROUP: usize = 2;

/// Chance (basis points) that a gang is founded in a local year.
pub const GANG_FOUND_BP: i64 = 500;
/// How many gangs the world will hold.
pub const MAX_GANGS: usize = 30;
/// Influence a new gang starts with.
pub const GANG_BASE_INFLUENCE: u16 = 40;
/// Chance (basis points) that two gangs at one place fight over it, in a local year.
pub const TURF_WAR_BP: i64 = 1_000;
/// How many gangs must share a place before a turf war is possible.
pub const TURF_MIN_GANGS: usize = 2;
/// Influence both sides of a turf war lose.
pub const TURF_INFLUENCE_LOSS: i64 = 8;
/// Influence a gang loses when its leader dies.
pub const LEADER_DEATH_LOSS: i64 = 20;

/// Chance (basis points) that a secret society is founded in a local year.
pub const SOCIETY_FOUND_BP: i64 = 300;
/// How many secret societies the world will hold.
pub const MAX_SOCIETIES: usize = 20;
/// Influence a new society starts with.
pub const SOCIETY_BASE_INFLUENCE: u16 = 30;
/// Secrecy a new society starts with.
pub const SOCIETY_BASE_SECRECY: u16 = 70;
/// Chance (basis points) that a society is exposed in a local year.
pub const EXPOSED_BP: i64 = 1_000;
/// Secrecy a society loses when it is exposed.
pub const EXPOSED_SECRECY_LOSS: i64 = 20;
/// Influence a society loses when it is exposed.
pub const EXPOSED_INFLUENCE_LOSS: i64 = 10;
/// The highest doctrine code a society may carry.
pub const DOCTRINE_CODE_MAX: u8 = 4;

/// The most facts of one family one tick may append.
pub const MAX_BONDED_PER_TICK: usize = 2;
/// The most releases one tick may append.
pub const MAX_FREED_PER_TICK: usize = 2;
/// The most revolts one tick may append.
pub const MAX_REVOLT_PER_TICK: usize = 2;
/// The most gang hits one tick may append.
pub const MAX_GANG_HITS_PER_TICK: usize = 2;
/// The most exposures one tick may append.
pub const MAX_EXPOSED_PER_TICK: usize = 1;
/// The most foundings one tick may append.
pub const MAX_FOUNDINGS_PER_TICK: usize = 2;

/// Header length of a [`Bond`] payload.
pub const BONDED_LEN: usize = 16 + 16 + 4;
/// Largest [`Bond`] payload.
pub const MAX_BONDED_PAYLOAD_LEN: usize = BONDED_LEN;
/// Header length of a [`Release`] payload.
pub const FREED_LEN: usize = 16 + 4 + 1;
/// Largest [`Release`] payload.
pub const MAX_FREED_PAYLOAD_LEN: usize = FREED_LEN;
/// Header length of a [`Revolt`] payload.
pub const REVOLT_LEN: usize = 16 + 4;
/// Largest [`Revolt`] payload.
pub const MAX_REVOLT_PAYLOAD_LEN: usize = REVOLT_LEN;
/// Header length of a [`Gang`] payload.
pub const GANG_LEN: usize = 8 + 16 + 16 + 2 + 4;
/// Largest [`Gang`] payload.
pub const MAX_GANG_PAYLOAD_LEN: usize = GANG_LEN;
/// Header length of a [`GangHit`] payload.
pub const GANG_HIT_LEN: usize = 8 + 2 + 1;
/// Largest [`GangHit`] payload.
pub const MAX_GANG_HIT_PAYLOAD_LEN: usize = GANG_HIT_LEN;
/// Header length of a [`Society`] payload.
pub const SOCIETY_LEN: usize = 8 + 16 + 1 + 2 + 2 + 4;
/// Largest [`Society`] payload.
pub const MAX_SOCIETY_PAYLOAD_LEN: usize = SOCIETY_LEN;
/// Header length of a [`SocietyExposed`] payload.
pub const EXPOSED_LEN: usize = 8 + 2 + 2 + 4;
/// Largest [`SocietyExposed`] payload.
pub const MAX_EXPOSED_PAYLOAD_LEN: usize = EXPOSED_LEN;
/// Header length of an [`IdentityFact`] payload.
pub const IDENTITY_LEN: usize = 16 + 8 + 1 + 4;
/// Largest [`IdentityFact`] payload.
pub const MAX_IDENTITY_PAYLOAD_LEN: usize = IDENTITY_LEN;

/// Whether a being owes service, owes nothing, is in open revolt, or was released.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FreedomState {
    /// Owes no service.
    Free,
    /// Owes service to a holder.
    Bonded,
    /// In open revolt against the bond.
    Rebel,
    /// Released by the holder, and protected from being bound again for a while.
    Manumitted,
}

impl FreedomState {
    /// The stable byte code of the state.
    pub const fn code(self) -> u8 {
        match self {
            Self::Free => 0,
            Self::Bonded => 1,
            Self::Rebel => 2,
            Self::Manumitted => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Free),
            1 => Some(Self::Bonded),
            2 => Some(Self::Rebel),
            3 => Some(Self::Manumitted),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Bonded => "bonded",
            Self::Rebel => "rebel",
            Self::Manumitted => "manumitted",
        }
    }
}

/// A movement out of a freedom state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FreedomMove {
    /// Bind somebody into service.
    Bond,
    /// Rise against a bond.
    Revolt,
    /// Release a bonded being.
    Manumit,
    /// Bind a released being again.
    Rebind,
}

impl FreedomMove {
    /// The stable byte code of the move.
    pub const fn code(self) -> u8 {
        match self {
            Self::Bond => 0,
            Self::Revolt => 1,
            Self::Manumit => 2,
            Self::Rebind => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Bond),
            1 => Some(Self::Revolt),
            2 => Some(Self::Manumit),
            3 => Some(Self::Rebind),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bond => "bond",
            Self::Revolt => "revolt",
            Self::Manumit => "manumit",
            Self::Rebind => "rebind",
        }
    }
}

/// Apply a movement to a freedom state, or `None` when the edge is illegal.
///
/// `days_since_manumission` is only consulted for a re-bind, which is legal again after
/// [`PROTECTION_DAYS`]. Every other edge ignores it, so a caller that does not track release
/// dates still gets a total table for the rest of the machine.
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

/// Where a being stands inside a society.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdentityState {
    /// Not in the society.
    Outsider,
    /// Being tested for membership.
    Initiate,
    /// A full member.
    Member,
    /// The leader.
    Leader,
    /// Left it; a defector never returns.
    Defected,
}

impl IdentityState {
    /// The stable byte code of the state.
    pub const fn code(self) -> u8 {
        match self {
            Self::Outsider => 0,
            Self::Initiate => 1,
            Self::Member => 2,
            Self::Leader => 3,
            Self::Defected => 4,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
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

    /// The stable text form.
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

/// A movement out of an identity state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdentityMove {
    /// Take an outsider on as an initiate.
    Recruit,
    /// Raise an initiate to member.
    Promote,
    /// Take or keep the leadership.
    Lead,
    /// Leave the society.
    Defect,
    /// Drop an initiate back to outsider.
    Expel,
}

impl IdentityMove {
    /// The stable byte code of the move.
    pub const fn code(self) -> u8 {
        match self {
            Self::Recruit => 0,
            Self::Promote => 1,
            Self::Lead => 2,
            Self::Defect => 3,
            Self::Expel => 4,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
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

    /// The stable text form.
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

/// Apply a movement to an identity state, or `None` when the edge is illegal.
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

/// Why a being was released.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReleaseReason {
    /// The term ran out.
    TermServed,
    /// The being revolted and won its freedom.
    Revolt,
}

impl ReleaseReason {
    /// The stable byte code of the reason.
    pub const fn code(self) -> u8 {
        match self {
            Self::TermServed => 0,
            Self::Revolt => 1,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::TermServed),
            1 => Some(Self::Revolt),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TermServed => "term_served",
            Self::Revolt => "revolt",
        }
    }
}

/// Why a gang's influence moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GangCause {
    /// A turf war.
    TurfWar,
    /// The leader died.
    LeaderDeath,
}

impl GangCause {
    /// The stable byte code of the cause.
    pub const fn code(self) -> u8 {
        match self {
            Self::TurfWar => 0,
            Self::LeaderDeath => 1,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::TurfWar),
            1 => Some(Self::LeaderDeath),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TurfWar => "turf_war",
            Self::LeaderDeath => "leader_death",
        }
    }
}

/// One fact that fixes a being's freedom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Servitude {
    /// The being whose status moved.
    pub being: EntityId,
    /// The holder, for a bond; the being itself otherwise.
    pub holder: EntityId,
    /// The state after the move.
    pub state: FreedomState,
    /// The local day the fact was committed.
    pub day: u32,
    /// The reason, for a release.
    pub reason: ReleaseReason,
}

impl Servitude {
    /// Encode a bond as fact payload bytes.
    pub fn bond_payload(being: EntityId, holder: EntityId, day: u32) -> Vec<u8> {
        let mut payload = Vec::with_capacity(BONDED_LEN);
        payload.extend_from_slice(&being.raw().to_le_bytes());
        payload.extend_from_slice(&holder.raw().to_le_bytes());
        payload.extend_from_slice(&day.to_le_bytes());
        payload
    }

    /// Decode a bond fact.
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

    /// Encode a release as fact payload bytes.
    pub fn release_payload(being: EntityId, day: u32, reason: ReleaseReason) -> Vec<u8> {
        let mut payload = Vec::with_capacity(FREED_LEN);
        payload.extend_from_slice(&being.raw().to_le_bytes());
        payload.extend_from_slice(&day.to_le_bytes());
        payload.push(reason.code());
        payload
    }

    /// Decode a release fact.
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

    /// Encode a revolt as fact payload bytes.
    pub fn revolt_payload(being: EntityId, day: u32) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REVOLT_LEN);
        payload.extend_from_slice(&being.raw().to_le_bytes());
        payload.extend_from_slice(&day.to_le_bytes());
        payload
    }

    /// Decode a revolt fact.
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

/// One gang founding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Gang {
    /// The gang's identifier.
    pub gang_id: u64,
    /// The being that leads it.
    pub leader: EntityId,
    /// The place it works out of.
    pub location: EntityId,
    /// Its influence, `0..=100`.
    pub influence: u16,
    /// The local day it was founded.
    pub day: u32,
}

impl Gang {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(GANG_LEN);
        payload.extend_from_slice(&self.gang_id.to_le_bytes());
        payload.extend_from_slice(&self.leader.raw().to_le_bytes());
        payload.extend_from_slice(&self.location.raw().to_le_bytes());
        payload.extend_from_slice(&self.influence.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a gang fact.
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

/// One move in a gang's influence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GangHit {
    /// The gang whose influence moved.
    pub gang_id: u64,
    /// Its influence after the move, `0..=100`.
    pub influence: u16,
    /// Why it moved.
    pub cause: GangCause,
}

impl GangHit {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(GANG_HIT_LEN);
        payload.extend_from_slice(&self.gang_id.to_le_bytes());
        payload.extend_from_slice(&self.influence.to_le_bytes());
        payload.push(self.cause.code());
        payload
    }

    /// Decode a gang hit fact.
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

/// One secret society founding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Society {
    /// The society's identifier.
    pub society_id: u64,
    /// The being that leads it.
    pub leader: EntityId,
    /// Its doctrine, as a small code.
    pub doctrine: u8,
    /// Its influence, `0..=100`.
    pub influence: u16,
    /// Its secrecy, `0..=100`.
    pub secrecy: u16,
    /// The local day it was founded.
    pub day: u32,
}

impl Society {
    /// Encode this fact as payload bytes.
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

    /// Decode a society fact.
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

/// One exposure of a secret society.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SocietyExposed {
    /// The society that was exposed.
    pub society_id: u64,
    /// Its secrecy after the exposure.
    pub secrecy: u16,
    /// Its influence after the exposure.
    pub influence: u16,
    /// The local day of the exposure.
    pub day: u32,
}

impl SocietyExposed {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXPOSED_LEN);
        payload.extend_from_slice(&self.society_id.to_le_bytes());
        payload.extend_from_slice(&self.secrecy.to_le_bytes());
        payload.extend_from_slice(&self.influence.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an exposure fact.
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

/// One identity move inside a society.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IdentityFact {
    /// The being whose identity moved.
    pub being: EntityId,
    /// The society it moved inside.
    pub society_id: u64,
    /// The state after the move.
    pub state: IdentityState,
    /// The local day of the move.
    pub day: u32,
}

impl IdentityFact {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(IDENTITY_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.society_id.to_le_bytes());
        payload.push(self.state.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an identity fact.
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

/// The fact kind of a bond.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid [`KindId`].
pub fn bonded_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_BONDED)
}

/// The fact kind of a release.
///
/// # Errors
///
/// See [`bonded_kind`].
pub fn freed_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_FREED)
}

/// The fact kind of a revolt.
///
/// # Errors
///
/// See [`bonded_kind`].
pub fn revolt_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_REVOLT)
}

/// The fact kind of a gang founding.
///
/// # Errors
///
/// See [`bonded_kind`].
pub fn gang_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_GANG)
}

/// The fact kind of a gang's influence move.
///
/// # Errors
///
/// See [`bonded_kind`].
pub fn gang_hit_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_GANG_HIT)
}

/// The fact kind of a society founding.
///
/// # Errors
///
/// See [`bonded_kind`].
pub fn society_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_SOCIETY)
}

/// The fact kind of an exposure.
///
/// # Errors
///
/// See [`bonded_kind`].
pub fn exposed_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_EXPOSED)
}

/// The fact kind of an identity move.
///
/// # Errors
///
/// See [`bonded_kind`].
pub fn identity_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_IDENTITY)
}

/// How many ticks one local day lasts.
///
/// A zero day length is a corrupt clock; the world's rule day length is substituted so a system
/// never divides by zero (JOB-0114).
pub fn ticks_per_day(state: &WorldState) -> u64 {
    let day = u64::from(state.meta.clock.day_length_ticks);
    if day == 0 {
        return u64::from(state.rules.ticks_per_day);
    }
    day
}

/// How many ticks one local year lasts.
pub fn ticks_per_year(state: &WorldState) -> u64 {
    let days = u64::from(state.meta.clock.days_per_year);
    let days = if days == 0 {
        u64::from(crate::state::DEFAULT_DAYS_PER_YEAR)
    } else {
        days
    };
    ticks_per_day(state).saturating_mul(days)
}

/// The local day a tick falls on.
pub fn day_of(state: &WorldState, tick: Tick) -> u32 {
    u32::try_from(tick.get() / ticks_per_day(state)).unwrap_or(u32::MAX)
}

/// The local year a tick falls in.
pub fn year_of(state: &WorldState, tick: Tick) -> u32 {
    u32::try_from(tick.get() / ticks_per_year(state)).unwrap_or(u32::MAX)
}

/// The season index a tick falls in, counted in local seasons since the epoch.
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

/// The stable identifier of a gang founded by `leader` in `year`.
pub const fn gang_id_for(year: u32, leader: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= year as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (leader.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x4741_4e47;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// The stable identifier of a society founded by `leader` in `year`.
pub const fn society_id_for(year: u32, leader: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= year as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (leader.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x534f_4321;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// Clamp an influence or secrecy value into `0..=100` after a signed move.
pub fn clamp_score(score: i64) -> u16 {
    u16::try_from(score.clamp(0, 100)).unwrap_or(0)
}

/// The underworld facts visible at `now`.
#[derive(Debug, Clone, Default)]
pub struct UnderworldLedger {
    /// Every servitude fact per being, in committed order.
    pub servitude: BTreeMap<EntityId, Vec<Servitude>>,
    /// Every gang by identifier.
    pub gangs: BTreeMap<u64, Gang>,
    /// Every society by identifier.
    pub societies: BTreeMap<u64, Society>,
    /// Every exposure by society.
    pub exposed: BTreeMap<u64, SocietyExposed>,
    /// Every identity fact per being, in committed order.
    pub identity: BTreeMap<EntityId, Vec<IdentityFact>>,
}

impl UnderworldLedger {
    /// The being's current freedom fact, or `None` when it never had one.
    pub fn freedom(&self, being: EntityId) -> Option<Servitude> {
        self.servitude
            .get(&being)
            .and_then(|steps| steps.last())
            .copied()
    }

    /// The being's freedom state, defaulting to [`FreedomState::Free`].
    pub fn freedom_state(&self, being: EntityId) -> FreedomState {
        self.freedom(being)
            .map_or(FreedomState::Free, |step| step.state)
    }

    /// How many local days have passed since the being was released, or `None` if it was not.
    pub fn days_since_manumission(&self, being: EntityId, day: u32) -> Option<u32> {
        let step = self.freedom(being)?;
        if step.state != FreedomState::Manumitted {
            return None;
        }
        Some(day.saturating_sub(step.day))
    }

    /// The holder the being serves, when it owes service.
    pub fn holder(&self, being: EntityId) -> Option<EntityId> {
        let step = self.freedom(being)?;
        if step.state == FreedomState::Bonded {
            Some(step.holder)
        } else {
            None
        }
    }

    /// Whether the being is bound at `day` and its term has run out.
    pub fn term_served(&self, being: EntityId, day: u32) -> bool {
        let Some(step) = self.freedom(being) else {
            return false;
        };
        step.state == FreedomState::Bonded && day.saturating_sub(step.day) >= TERM_DAYS
    }

    /// The gangs whose leader is `leader`.
    pub fn gang_of_leader(&self, leader: EntityId) -> Option<Gang> {
        self.gangs
            .values()
            .copied()
            .find(|gang| gang.leader == leader)
    }

    /// Whether the being leads a gang.
    pub fn leads_a_gang(&self, leader: EntityId) -> bool {
        self.gang_of_leader(leader).is_some()
    }

    /// Whether the being leads a secret society.
    pub fn leads_a_society(&self, leader: EntityId) -> bool {
        self.societies
            .values()
            .any(|society| society.leader == leader)
    }

    /// The identity facts of a being inside one society, in committed order.
    pub fn identity_of(&self, being: EntityId) -> &[IdentityFact] {
        self.identity.get(&being).map_or(&[], Vec::as_slice)
    }

    /// The being's identity state inside `society_id`, defaulting to outsider.
    pub fn identity_state(&self, being: EntityId, society_id: u64) -> IdentityState {
        self.identity_of(being)
            .iter()
            .rev()
            .find(|fact| fact.society_id == society_id)
            .map_or(IdentityState::Outsider, |fact| fact.state)
    }

    /// How many gangs work out of `location`.
    pub fn gangs_at(&self, location: EntityId) -> Vec<Gang> {
        self.gangs
            .values()
            .copied()
            .filter(|gang| gang.location == location)
            .collect()
    }

    /// How many bound beings are held at `location`, given the world state.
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

/// Rebuild the ledger from the facts in the narrative log.
pub fn ledger(state: &WorldState, now: Tick) -> UnderworldLedger {
    let mut ledger = UnderworldLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(ticks_per_year(state)));
    let start = state
        .narrative
        .events
        .partition_point(|event| event.tick().get() < window_start);
    for event in &state.narrative.events[start..] {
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

/// The living beings that may take a bond, ascending, with the patron that would hold them.
///
/// A being that would starve accepts service from a being at the same place that is not itself
/// starving. The patron is chosen deterministically: the lowest [`EntityId`] that qualifies.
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

/// The bound beings whose term has run out, ascending.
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

/// The bound beings that may revolt in `season`, ascending.
///
/// A revolt needs company: one bound being alone at a place has nobody to rise with, which is
/// [`REVOLT_MIN_GROUP`] and comes straight from the old engine's per-group revolt rule.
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
        // Dedupe per season on the being's own identifier, so a being cannot revolt twice in
        // one season no matter how many ticks the season holds.
        let mixed = (being.id.raw() as u32) ^ season.wrapping_mul(0x9e37_79b9);
        if mixed % 10_000 >= u32::try_from(REVOLT_BP).unwrap_or(800) {
            continue;
        }
        candidates.push(being.id);
    }
    candidates.truncate(MAX_REVOLT_PER_TICK);
    candidates
}

/// The gangs that may fight over a place where more than one works, ascending by gang id.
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

/// The living beings that may lead a new gang, ascending, and how many gangs already exist.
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

/// The living beings that may lead a new secret society, ascending.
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

/// The societies that may be exposed this tick, ascending by identifier.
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

/// Read a 8-byte little-endian word out of a payload.
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

/// Read a 4-byte little-endian word out of a payload.
fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// Read a 2-byte little-endian word out of a payload.
fn word2(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
    out
}

/// Read a 16-byte identifier out of a payload.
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
