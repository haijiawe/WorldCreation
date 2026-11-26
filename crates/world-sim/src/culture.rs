//! Culture facts: works of art, buildings, festivals and performances (CAP-060).
//!
//! # What this module is, and what it is not
//!
//! The fact layer behind [`crate::systems::culture_system`]. A work, a building, a festival and a
//! performance are all *records* in the narrative log, not [`crate::state::WorldState`] fields, so
//! the world schema stays at version 5.
//!
//! # Why the lifecycles are stated as machines
//!
//! CAP-060's acceptance criterion is "works and buildings have a lifecycle and references". Two
//! things have to be true and testable:
//!
//! * a building only ever moves forward through its phases, and its level only ever rises;
//! * a work may only reference a work that is *strictly older and still extant*, so the reference
//!   graph cannot contain a cycle — not because a cycle is detected, but because the ordering
//!   makes one unrepresentable.
//!
//! ```
//! use world_sim::culture::{BuildingPhase, building_transition};
//!
//! assert!(building_transition(BuildingPhase::Planned, BuildingPhase::Building));
//! assert!(building_transition(BuildingPhase::Building, BuildingPhase::Done));
//! assert!(building_transition(BuildingPhase::Done, BuildingPhase::Derelict));
//! // Nothing is ever un-built, and a ruin never rises again.
//! assert!(!building_transition(BuildingPhase::Done, BuildingPhase::Planned));
//! assert!(!building_transition(BuildingPhase::Derelict, BuildingPhase::Building));
//! ```
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Works, buildings and festivals are visited
//! in [`std::collections::BTreeMap`] order, every probability is integer basis points, and the
//! rounding of every roll is stated once in [`roll_in_range`].

use std::collections::BTreeMap;

use world_domain::{EntityId, KindId, Tick};

use crate::state::WorldState;

/// Fact kind: a work was created.
pub const EVENT_KIND_WORK: &str = "culture.work";
/// Fact kind: a work left circulation.
pub const EVENT_KIND_WORK_RETIRED: &str = "culture.work_retired";
/// Fact kind: a work cited an older work.
pub const EVENT_KIND_REFERENCE: &str = "culture.reference";
/// Fact kind: a building was founded.
pub const EVENT_KIND_BUILDING: &str = "culture.building";
/// Fact kind: a building moved through its lifecycle or changed level.
pub const EVENT_KIND_BUILDING_STATE: &str = "culture.building_state";
/// Fact kind: a festival was held.
pub const EVENT_KIND_FESTIVAL: &str = "culture.festival";
/// Fact kind: a work was performed.
pub const EVENT_KIND_PERFORMANCE: &str = "culture.performance";

/// How far back the ledger reads, in local years.
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// How many works the world holds at once.
pub const MAX_WORKS: usize = 50;
/// How many buildings one place holds.
pub const MAX_BUILDINGS_PER_LOCATION: usize = 8;
/// The highest building level.
pub const MAX_BUILDING_LEVEL: u8 = 5;
/// The level at which an upgrade is worth narrating.
pub const UPGRADE_NOTIFY_MIN_LEVEL: u8 = 3;
/// The lowest and highest quality a work may carry.
pub const QUALITY_MIN: u8 = 1;
/// The highest quality a work may carry.
pub const QUALITY_MAX: u8 = 5;
/// At or above this quality a work lifts the local atmosphere by two instead of one.
pub const HIGH_QUALITY_THRESHOLD: u8 = 4;
/// The highest spread a work may carry.
pub const SPREAD_CAP: u8 = 100;
/// Spread a work loses each local year.
pub const WORK_SPREAD_DECAY_PER_YEAR: u8 = 2;
/// Spread above which the spread is worth narrating as its own fact.
pub const SPREAD_EVENT_THRESHOLD: u8 = 80;
/// Spread contributed per point of quality when a work is first made.
pub const SPREAD_QUALITY_FACTOR: u16 = 17;

/// Base chance (basis points) that an eligible being creates a work in a local year.
pub const BASE_CREATE_BP: i64 = 1_200;
/// The cap applied last to a creation chance.
pub const MAX_CREATE_BP: i64 = 6_000;
/// Extra chance (basis points) while the settlement is in a cultural boom.
pub const ERA_BOOST_BP: i64 = 600;
/// Multiplier numerator for a festival year (1.5x on the basis-point chance).
pub const FESTIVAL_CREATE_NUMERATOR: i64 = 3;
/// Multiplier denominator for a festival year.
pub const FESTIVAL_CREATE_DENOMINATOR: i64 = 2;
/// Atmosphere above which creation is easier.
pub const ATMOSPHERE_BOOST_THRESHOLD: u8 = 70;
/// Multiplier numerator for a high-atmosphere settlement (1.2x).
pub const ATMOSPHERE_CREATE_NUMERATOR: i64 = 6;
/// Multiplier denominator for a high-atmosphere settlement.
pub const ATMOSPHERE_CREATE_DENOMINATOR: i64 = 5;
/// Chance (basis points) that a creation is a once-in-a-generation masterpiece.
pub const MASTERPIECE_BP: i64 = 2_000;
/// Chance (basis points) that a work is performed in a local year.
pub const PERFORMANCE_BP: i64 = 500;
/// Chance (basis points) that a festival day provokes a performance.
pub const FESTIVAL_PERFORMANCE_BP: i64 = 3_000;
/// Popularity a new performance starts with.
pub const ART_DEFAULT_POPULARITY: u8 = 30;

/// Base chance (basis points) that a place builds, per local season.
pub const BUILD_BASE_BP: i64 = 2_200;
/// The cap applied last to a building chance.
pub const MAX_BUILD_BP: i64 = 8_500;
/// How much a full food surplus adds to the building chance, per percent (x1.4 total).
pub const BUILD_SURPLUS_WEIGHT_NUMERATOR: i64 = 14;
/// Denominator of the surplus weight.
pub const BUILD_SURPLUS_WEIGHT_DENOMINATOR: i64 = 10;
/// Extra building chance (basis points) while the settlement is booming.
pub const BUILD_BOOM_BONUS_BP: i64 = 300;

/// The default local atmosphere of a settlement.
pub const ATMOSPHERE_INITIAL: u8 = 50;
/// The highest atmosphere.
pub const ATMOSPHERE_CAP: u8 = 100;
/// Atmosphere a settlement loses each local year.
pub const ATMOSPHERE_DECAY_PER_YEAR: u8 = 1;

/// How many festivals a local year holds.
pub const FESTIVALS_PER_YEAR: usize = 4;
/// The festival index of the spring rite.
pub const FESTIVAL_SPRING: u8 = 0;
/// The festival index of the midsummer rite.
pub const FESTIVAL_MIDSUMMER: u8 = 1;
/// The festival index of the harvest rite.
pub const FESTIVAL_HARVEST: u8 = 2;
/// The festival index of the winter rite.
pub const FESTIVAL_WINTER: u8 = 3;
/// The highest festival index.
pub const FESTIVAL_CODE_MAX: u8 = 3;

/// The most facts of one family one tick may append.
pub const MAX_WORKS_PER_TICK: usize = 2;
/// The most retirements one tick may append.
pub const MAX_RETIREMENTS_PER_TICK: usize = 2;
/// The most references one tick may append.
pub const MAX_REFERENCES_PER_TICK: usize = 2;
/// The most buildings one tick may found.
pub const MAX_BUILDINGS_PER_TICK: usize = 2;
/// The most building moves one tick may append.
pub const MAX_BUILDING_STATES_PER_TICK: usize = 2;
/// The most festivals one tick may hold.
pub const MAX_FESTIVALS_PER_TICK: usize = 1;
/// The most performances one tick may append.
pub const MAX_PERFORMANCES_PER_TICK: usize = 2;

/// Header length of a [`Work`] payload.
pub const WORK_LEN: usize = 8 + 16 + 1 + 1 + 1 + 4;
/// Largest [`Work`] payload.
pub const MAX_WORK_PAYLOAD_LEN: usize = WORK_LEN;
/// Length of a [`WorkRetired`] payload.
pub const WORK_RETIRED_LEN: usize = 8 + 4;
/// Largest [`WorkRetired`] payload.
pub const MAX_WORK_RETIRED_PAYLOAD_LEN: usize = WORK_RETIRED_LEN;
/// Length of a [`Reference`] payload.
pub const REFERENCE_LEN: usize = 8 + 8 + 4;
/// Largest [`Reference`] payload.
pub const MAX_REFERENCE_PAYLOAD_LEN: usize = REFERENCE_LEN;
/// Length of a [`Building`] payload.
pub const BUILDING_LEN: usize = 8 + 16 + 1 + 4;
/// Largest [`Building`] payload.
pub const MAX_BUILDING_PAYLOAD_LEN: usize = BUILDING_LEN;
/// Length of a [`BuildingState`] payload.
pub const BUILDING_STATE_LEN: usize = 8 + 1 + 1 + 4;
/// Largest [`BuildingState`] payload.
pub const MAX_BUILDING_STATE_PAYLOAD_LEN: usize = BUILDING_STATE_LEN;
/// Length of a [`Festival`] payload.
pub const FESTIVAL_LEN: usize = 8 + 1 + 4 + 2 + 4;
/// Largest [`Festival`] payload.
pub const MAX_FESTIVAL_PAYLOAD_LEN: usize = FESTIVAL_LEN;
/// Length of a [`Performance`] payload.
pub const PERFORMANCE_LEN: usize = 8 + 8 + 16 + 4;
/// Largest [`Performance`] payload.
pub const MAX_PERFORMANCE_PAYLOAD_LEN: usize = PERFORMANCE_LEN;

/// What kind of work a work is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkDomain {
    /// Poetry and letters.
    Poetry,
    /// Painting and calligraphy.
    Painting,
    /// Music.
    Music,
    /// Martial arts.
    Martial,
    /// Craft.
    Craft,
}

impl WorkDomain {
    /// The stable byte code of the domain.
    pub const fn code(self) -> u8 {
        match self {
            Self::Poetry => 0,
            Self::Painting => 1,
            Self::Music => 2,
            Self::Martial => 3,
            Self::Craft => 4,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Poetry),
            1 => Some(Self::Painting),
            2 => Some(Self::Music),
            3 => Some(Self::Martial),
            4 => Some(Self::Craft),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Poetry => "poetry",
            Self::Painting => "painting",
            Self::Music => "music",
            Self::Martial => "martial",
            Self::Craft => "craft",
        }
    }

    /// The domain a being at a place works in, derived from that place's own record.
    ///
    /// The world has no craft or guild field to read, so the domain is a pure function of the
    /// settlement's food capacity: a large settlement supports letters and painting, a small one
    /// supports martial practice and craft.
    pub const fn of_place(food_capacity: i64) -> Self {
        if food_capacity >= 60_000 {
            Self::Painting
        } else if food_capacity >= 40_000 {
            Self::Poetry
        } else if food_capacity >= 20_000 {
            Self::Music
        } else if food_capacity >= 10_000 {
            Self::Craft
        } else {
            Self::Martial
        }
    }
}

/// Whether a work is in circulation or has left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkState {
    /// In circulation.
    Created,
    /// Out of circulation; nothing new may cite it.
    Retired,
}

impl WorkState {
    /// The stable byte code of the state.
    pub const fn code(self) -> u8 {
        match self {
            Self::Created => 0,
            Self::Retired => 1,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Created),
            1 => Some(Self::Retired),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Retired => "retired",
        }
    }
}

/// The phase of a building's life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuildingPhase {
    /// Sited, not started.
    Planned,
    /// Under construction.
    Building,
    /// Standing and usable.
    Done,
    /// A ruin.
    Derelict,
}

impl BuildingPhase {
    /// The stable byte code of the phase.
    pub const fn code(self) -> u8 {
        match self {
            Self::Planned => 0,
            Self::Building => 1,
            Self::Done => 2,
            Self::Derelict => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Planned),
            1 => Some(Self::Building),
            2 => Some(Self::Done),
            3 => Some(Self::Derelict),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Building => "building",
            Self::Done => "done",
            Self::Derelict => "derelict",
        }
    }
}

/// Whether a building may move from one phase to another.
///
/// Four edges only: siting starts work, work finishes, a standing building falls into ruin, and
/// abandoned work becomes a ruin as well. Nothing is un-built and no ruin rises again.
pub const fn building_transition(from: BuildingPhase, to: BuildingPhase) -> bool {
    matches!(
        (from, to),
        (BuildingPhase::Planned, BuildingPhase::Building)
            | (BuildingPhase::Building, BuildingPhase::Done)
            | (BuildingPhase::Building, BuildingPhase::Derelict)
            | (BuildingPhase::Done, BuildingPhase::Derelict)
    )
}

/// Whether a work may move from one state to another.
///
/// A work is created and later retired; there is no second act.
pub const fn work_transition(from: WorkState, to: WorkState) -> bool {
    matches!((from, to), (WorkState::Created, WorkState::Retired))
}

/// One work of art, as committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Work {
    /// The work's identifier.
    pub work_id: u64,
    /// The being that made it.
    pub author: EntityId,
    /// What kind of work it is.
    pub domain: WorkDomain,
    /// Its quality, `1..=5`.
    pub quality: u8,
    /// Its spread, `0..=100`.
    pub spread: u8,
    /// The local day it was made.
    pub day: u32,
}

impl Work {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(WORK_LEN);
        payload.extend_from_slice(&self.work_id.to_le_bytes());
        payload.extend_from_slice(&self.author.raw().to_le_bytes());
        payload.push(self.domain.code());
        payload.push(self.quality);
        payload.push(self.spread);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a work fact.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_WORK {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != WORK_LEN {
            return None;
        }
        let quality = payload[25];
        let spread = payload[26];
        if !(QUALITY_MIN..=QUALITY_MAX).contains(&quality) || spread > SPREAD_CAP {
            return None;
        }
        Some(Self {
            work_id: u64::from_le_bytes(word(payload, 0)),
            author: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            domain: WorkDomain::from_code(payload[24])?,
            quality,
            spread,
            day: u32::from_le_bytes(word4(payload, 27)),
        })
    }
}

/// One retirement of a work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkRetired {
    /// The work that left circulation.
    pub work_id: u64,
    /// The local day it did.
    pub day: u32,
}

impl WorkRetired {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(WORK_RETIRED_LEN);
        payload.extend_from_slice(&self.work_id.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a retirement fact.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_WORK_RETIRED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != WORK_RETIRED_LEN {
            return None;
        }
        Some(Self {
            work_id: u64::from_le_bytes(word(payload, 0)),
            day: u32::from_le_bytes(word4(payload, 8)),
        })
    }
}

/// One citation of an older work by a newer one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reference {
    /// The citing work.
    pub work_id: u64,
    /// The work cited.
    pub cited_id: u64,
    /// The local day of the citation.
    pub day: u32,
}

impl Reference {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REFERENCE_LEN);
        payload.extend_from_slice(&self.work_id.to_le_bytes());
        payload.extend_from_slice(&self.cited_id.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a citation fact.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_REFERENCE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != REFERENCE_LEN {
            return None;
        }
        Some(Self {
            work_id: u64::from_le_bytes(word(payload, 0)),
            cited_id: u64::from_le_bytes(word(payload, 8)),
            day: u32::from_le_bytes(word4(payload, 16)),
        })
    }

    /// Whether the citation is legal against `ledger`: stricter and still extant.
    ///
    /// This is the whole of CAP-060's "references" requirement: a citation must point at a work
    /// that already existed and had not been retired, so the reference graph is acyclic by
    /// construction rather than by search.
    pub fn is_legal(&self, ledger: &CultureLedger) -> bool {
        if self.cited_id >= self.work_id {
            return false;
        }
        let Some(cited) = ledger.works.get(&self.cited_id) else {
            return false;
        };
        if !ledger.is_live(cited.work_id) {
            return false;
        }
        cited.day <= self.day
    }
}

/// One building, as founded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Building {
    /// The building's identifier.
    pub building_id: u64,
    /// The place it stands at.
    pub location: EntityId,
    /// Its level, `1..=5`.
    pub level: u8,
    /// The local day it was sited.
    pub day: u32,
}

impl Building {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(BUILDING_LEN);
        payload.extend_from_slice(&self.building_id.to_le_bytes());
        payload.extend_from_slice(&self.location.raw().to_le_bytes());
        payload.push(self.level);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a building fact.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_BUILDING {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != BUILDING_LEN {
            return None;
        }
        let level = payload[24];
        if !(1..=MAX_BUILDING_LEVEL).contains(&level) {
            return None;
        }
        Some(Self {
            building_id: u64::from_le_bytes(word(payload, 0)),
            location: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            level,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// One move in a building's lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BuildingState {
    /// The building that moved.
    pub building_id: u64,
    /// Its phase after the move.
    pub phase: BuildingPhase,
    /// Its level after the move, `1..=5`.
    pub level: u8,
    /// The local day of the move.
    pub day: u32,
}

impl BuildingState {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(BUILDING_STATE_LEN);
        payload.extend_from_slice(&self.building_id.to_le_bytes());
        payload.push(self.phase.code());
        payload.push(self.level);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a building state fact.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_BUILDING_STATE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != BUILDING_STATE_LEN {
            return None;
        }
        let level = payload[9];
        if !(1..=MAX_BUILDING_LEVEL).contains(&level) {
            return None;
        }
        Some(Self {
            building_id: u64::from_le_bytes(word(payload, 0)),
            phase: BuildingPhase::from_code(payload[8])?,
            level,
            day: u32::from_le_bytes(word4(payload, 10)),
        })
    }
}

/// One festival held at one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Festival {
    /// The festival's identifier for that year.
    pub festival_id: u64,
    /// Which of the year's rites it is.
    pub index: u8,
    /// The local year it fell in.
    pub year: u32,
    /// How many living beings attended.
    pub attendance: u16,
    /// The local day it was held.
    pub day: u32,
}

impl Festival {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(FESTIVAL_LEN);
        payload.extend_from_slice(&self.festival_id.to_le_bytes());
        payload.push(self.index);
        payload.extend_from_slice(&self.year.to_le_bytes());
        payload.extend_from_slice(&self.attendance.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a festival fact.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_FESTIVAL {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != FESTIVAL_LEN {
            return None;
        }
        if payload[8] > FESTIVAL_CODE_MAX {
            return None;
        }
        Some(Self {
            festival_id: u64::from_le_bytes(word(payload, 0)),
            index: payload[8],
            year: u32::from_le_bytes(word4(payload, 9)),
            attendance: u16::from_le_bytes(word2(payload, 13)),
            day: u32::from_le_bytes(word4(payload, 15)),
        })
    }

    /// The festival index that falls on `day_of_year`, if any.
    pub fn index_of_day(day_of_year: u32, days_per_year: u32) -> Option<u8> {
        if days_per_year == 0 {
            return None;
        }
        let quarter = days_per_year / 4;
        if quarter == 0 {
            return None;
        }
        for index in 0..FESTIVALS_PER_YEAR {
            let offset = u32::try_from(index).ok()?.saturating_mul(quarter);
            if day_of_year == offset {
                return u8::try_from(index).ok();
            }
        }
        None
    }
}

/// One performance of a work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Performance {
    /// The performance's identifier.
    pub performance_id: u64,
    /// The work performed.
    pub work_id: u64,
    /// The being that performed it.
    pub performer: EntityId,
    /// The local day of the performance.
    pub day: u32,
}

impl Performance {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(PERFORMANCE_LEN);
        payload.extend_from_slice(&self.performance_id.to_le_bytes());
        payload.extend_from_slice(&self.work_id.to_le_bytes());
        payload.extend_from_slice(&self.performer.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a performance fact.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_PERFORMANCE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != PERFORMANCE_LEN {
            return None;
        }
        Some(Self {
            performance_id: u64::from_le_bytes(word(payload, 0)),
            work_id: u64::from_le_bytes(word(payload, 8)),
            performer: EntityId::from_raw(u128::from_le_bytes(block(payload, 16))).ok()?,
            day: u32::from_le_bytes(word4(payload, 32)),
        })
    }
}

/// The fact kind of a work.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid [`KindId`].
pub fn work_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_WORK)
}

/// The fact kind of a retirement.
///
/// # Errors
///
/// See [`work_kind`].
pub fn work_retired_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_WORK_RETIRED)
}

/// The fact kind of a citation.
///
/// # Errors
///
/// See [`work_kind`].
pub fn reference_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_REFERENCE)
}

/// The fact kind of a building founding.
///
/// # Errors
///
/// See [`work_kind`].
pub fn building_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_BUILDING)
}

/// The fact kind of a building move.
///
/// # Errors
///
/// See [`work_kind`].
pub fn building_state_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_BUILDING_STATE)
}

/// The fact kind of a festival.
///
/// # Errors
///
/// See [`work_kind`].
pub fn festival_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_FESTIVAL)
}

/// The fact kind of a performance.
///
/// # Errors
///
/// See [`work_kind`].
pub fn performance_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_PERFORMANCE)
}

/// Roll a value into `min..=max` from a basis-point roll, inclusive at both ends.
///
/// The `+1` is load-bearing: without it the top of every range is unreachable, which is exactly
/// the off-by-one the old TypeScript helper documented and kept.
pub const fn roll_in_range(roll_bp: i32, min: u8, max: u8) -> u8 {
    if max <= min {
        return min;
    }
    let span = (max - min) as i32 + 1;
    let roll = if roll_bp < 0 { 0 } else { roll_bp };
    let roll = if roll > 10_000 { 10_000 } else { roll };
    let offset = ((roll as i64 * span as i64) / 10_001) as u8;
    let value = min.saturating_add(offset);
    if value > max { max } else { value }
}

/// The quality of a new work, `1..=5`.
pub const fn roll_quality(masterpiece: bool, roll_bp: i32) -> u8 {
    if masterpiece {
        roll_in_range(roll_bp, 3, 5)
    } else {
        roll_in_range(roll_bp, 1, 5)
    }
}

/// The spread a new work starts with, `0..=100`.
pub const fn initial_spread(quality: u8, roll_bp: i32) -> u8 {
    let base = (quality as u16).saturating_mul(SPREAD_QUALITY_FACTOR);
    let jitter = roll_in_range(roll_bp, 0, 9) as u16;
    let total = base.saturating_add(jitter);
    if total > SPREAD_CAP as u16 {
        SPREAD_CAP
    } else {
        total as u8
    }
}

/// The creation chance (basis points) of a being at a place.
///
/// Every multiplier is applied as an integer ratio and the cap is applied **last**, so a boosted
/// being cannot exceed [`MAX_CREATE_BP`] and the ordering of the adjustments cannot change the
/// ceiling.
pub const fn create_chance_bp(era_boost: bool, festival: bool, atmosphere: u8) -> i64 {
    let mut chance = BASE_CREATE_BP;
    if era_boost {
        chance += ERA_BOOST_BP;
    }
    if festival {
        chance = chance * FESTIVAL_CREATE_NUMERATOR / FESTIVAL_CREATE_DENOMINATOR;
    }
    if atmosphere > ATMOSPHERE_BOOST_THRESHOLD {
        chance = chance * ATMOSPHERE_CREATE_NUMERATOR / ATMOSPHERE_CREATE_DENOMINATOR;
    }
    if chance > MAX_CREATE_BP {
        MAX_CREATE_BP
    } else if chance < 0 {
        0
    } else {
        chance
    }
}

/// The building chance (basis points) of a place, given its food surplus and whether it booms.
///
/// `surplus_bp` is the place's stock as a fraction of its capacity, in basis points; it is clamped
/// to `0..=10_000` so a hoarding settlement cannot buy unlimited construction.
pub const fn build_chance_bp(surplus_bp: i64, boom: bool) -> i64 {
    let surplus = if surplus_bp < 0 {
        0
    } else if surplus_bp > 10_000 {
        10_000
    } else {
        surplus_bp
    };
    let mut chance = BUILD_BASE_BP
        + surplus * BUILD_SURPLUS_WEIGHT_NUMERATOR / BUILD_SURPLUS_WEIGHT_DENOMINATOR / 100;
    if boom {
        chance += BUILD_BOOM_BONUS_BP;
    }
    if chance > MAX_BUILD_BP {
        MAX_BUILD_BP
    } else if chance < 0 {
        0
    } else {
        chance
    }
}

/// The atmosphere a settlement gains when a work of `quality` is made.
pub const fn atmosphere_after_creation(atmosphere: u8, quality: u8) -> u8 {
    let gain = if quality >= HIGH_QUALITY_THRESHOLD {
        2
    } else {
        1
    };
    let raised = atmosphere.saturating_add(gain);
    if raised > ATMOSPHERE_CAP {
        ATMOSPHERE_CAP
    } else {
        raised
    }
}

/// The atmosphere a settlement loses in one local year.
pub const fn atmosphere_after_year(atmosphere: u8) -> u8 {
    atmosphere.saturating_sub(ATMOSPHERE_DECAY_PER_YEAR)
}

/// The spread a work loses in one local year.
pub const fn spread_after_year(spread: u8) -> u8 {
    spread.saturating_sub(WORK_SPREAD_DECAY_PER_YEAR)
}

/// Whether a work's spread is worth narrating as its own fact.
pub const fn should_narrate_spread(spread: u8, already_narrated: bool) -> bool {
    spread > SPREAD_EVENT_THRESHOLD && !already_narrated
}

/// Whether a work of `level` may be upgraded again.
pub const fn may_upgrade(level: u8) -> bool {
    level < MAX_BUILDING_LEVEL
}

/// The stable identifier of a work made by `author` on local day `day`.
pub const fn work_id_for(day: u32, author: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (author.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x574f_524b;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// The stable identifier of a building sited at `location` on local day `day`.
pub const fn building_id_for(day: u32, location: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (location.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x4255_494c;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// The stable identifier of a festival held in `year` at `index`.
pub const fn festival_id_for(year: u32, index: u8) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= year as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= index as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x4645_5354;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// The stable identifier of a performance given on local day `day`.
pub const fn performance_id_for(day: u32, work_id: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= work_id;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// How many ticks one local day lasts.
pub fn ticks_per_day(state: &WorldState) -> u64 {
    let day = u64::from(state.meta.clock.day_length_ticks);
    if day == 0 {
        return u64::from(state.rules.ticks_per_day);
    }
    day
}

/// How many ticks one local year lasts.
pub fn ticks_per_year(state: &WorldState) -> u64 {
    let days = days_per_year(state);
    ticks_per_day(state).saturating_mul(days)
}

/// How many local days one year holds.
pub fn days_per_year(state: &WorldState) -> u64 {
    let days = u64::from(state.meta.clock.days_per_year);
    if days == 0 {
        u64::from(crate::state::DEFAULT_DAYS_PER_YEAR)
    } else {
        days
    }
}

/// The local day a tick falls on.
pub fn day_of(state: &WorldState, tick: Tick) -> u32 {
    u32::try_from(tick.get() / ticks_per_day(state)).unwrap_or(u32::MAX)
}

/// The local year a tick falls in.
pub fn year_of(state: &WorldState, tick: Tick) -> u32 {
    u32::try_from(tick.get() / ticks_per_year(state)).unwrap_or(u32::MAX)
}

/// The day within the local year a tick falls on.
pub fn day_of_year(state: &WorldState, tick: Tick) -> u32 {
    let year_ticks = ticks_per_year(state);
    let within = if year_ticks == 0 {
        0
    } else {
        tick.get() % year_ticks
    };
    u32::try_from(within / ticks_per_day(state)).unwrap_or(0)
}

/// The local day a place's atmosphere currently carries, derived from its food stock.
///
/// The world has no atmosphere field, so the settlement's own stock is the proxy: a place with food
/// in store is a place with the leisure to make art.
pub fn atmosphere_of(state: &WorldState, location: EntityId) -> u8 {
    let Some(place) = state.physical.locations.get(&location) else {
        return ATMOSPHERE_INITIAL;
    };
    let capacity = place.food_capacity.get();
    if capacity <= 0 {
        return ATMOSPHERE_INITIAL;
    }
    let stock = place.food_stock.get().max(0);
    let ratio_bp = stock.saturating_mul(10_000) / capacity;
    let raised = i64::from(ATMOSPHERE_INITIAL) + ratio_bp / 4;
    u8::try_from(raised.clamp(i64::from(u8::MIN), i64::from(ATMOSPHERE_CAP)))
        .unwrap_or(ATMOSPHERE_INITIAL)
}

/// The culture facts visible at `now`.
#[derive(Debug, Clone, Default)]
pub struct CultureLedger {
    /// Every work by identifier.
    pub works: BTreeMap<u64, Work>,
    /// Every retirement by work identifier.
    pub retired: BTreeMap<u64, WorkRetired>,
    /// Every citation, in committed order.
    pub references: Vec<Reference>,
    /// Every building by identifier.
    pub buildings: BTreeMap<u64, Building>,
    /// The latest lifecycle fact per building.
    pub phases: BTreeMap<u64, BuildingState>,
    /// Every festival by identifier.
    pub festivals: BTreeMap<u64, Festival>,
    /// Every performance, in committed order.
    pub performances: Vec<Performance>,
}

impl CultureLedger {
    /// Whether a work is still in circulation.
    pub fn is_live(&self, work_id: u64) -> bool {
        self.works.contains_key(&work_id) && !self.retired.contains_key(&work_id)
    }

    /// The works still in circulation, ascending.
    pub fn live_works(&self) -> Vec<Work> {
        self.works
            .values()
            .copied()
            .filter(|work| self.is_live(work.work_id))
            .collect()
    }

    /// The works of the author that are still in circulation, ascending.
    pub fn works_of(&self, author: EntityId) -> Vec<Work> {
        self.live_works()
            .into_iter()
            .filter(|work| work.author == author)
            .collect()
    }

    /// The phase a building is in, defaulting to [`BuildingPhase::Planned`].
    pub fn phase_of(&self, building_id: u64) -> BuildingPhase {
        self.phases
            .get(&building_id)
            .map_or(BuildingPhase::Planned, |state| state.phase)
    }

    /// The level a building has reached, defaulting to its founding level.
    pub fn level_of(&self, building_id: u64) -> u8 {
        if let Some(state) = self.phases.get(&building_id) {
            return state.level;
        }
        self.buildings
            .get(&building_id)
            .map_or(1, |building| building.level)
    }

    /// The buildings at a place, ascending.
    pub fn buildings_at(&self, location: EntityId) -> Vec<Building> {
        self.buildings
            .values()
            .copied()
            .filter(|building| building.location == location)
            .collect()
    }

    /// The lowest-level standing building at a place, which is the one an upgrade raises.
    pub fn lowest_at(&self, location: EntityId) -> Option<Building> {
        self.buildings_at(location)
            .into_iter()
            .filter(|building| {
                matches!(
                    self.phase_of(building.building_id),
                    BuildingPhase::Planned | BuildingPhase::Building | BuildingPhase::Done
                )
            })
            .min_by_key(|building| (self.level_of(building.building_id), building.building_id))
    }

    /// Every citation of `work_id`, ascending by citing work.
    pub fn citations_of(&self, work_id: u64) -> Vec<Reference> {
        self.references
            .iter()
            .copied()
            .filter(|reference| reference.cited_id == work_id)
            .collect()
    }

    /// The festivals already held in `year`, ascending by index.
    pub fn festivals_in(&self, year: u32) -> Vec<Festival> {
        self.festivals
            .values()
            .copied()
            .filter(|festival| festival.year == year)
            .collect()
    }

    /// Whether the festival of `index` has already been held in `year`.
    pub fn festival_held(&self, year: u32, index: u8) -> bool {
        self.festivals_in(year)
            .iter()
            .any(|festival| festival.index == index)
    }
}

/// Rebuild the ledger from the facts in the narrative log.
pub fn ledger(state: &WorldState, now: Tick) -> CultureLedger {
    let mut ledger = CultureLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(ticks_per_year(state)));
    let start = state
        .narrative
        .events
        .partition_point(|event| event.tick().get() < window_start);
    for event in &state.narrative.events[start..] {
        if let Some(work) = Work::from_event(event) {
            ledger.works.insert(work.work_id, work);
        } else if let Some(retired) = WorkRetired::from_event(event) {
            ledger.retired.insert(retired.work_id, retired);
        } else if let Some(reference) = Reference::from_event(event) {
            ledger.references.push(reference);
        } else if let Some(building) = Building::from_event(event) {
            ledger.buildings.insert(building.building_id, building);
        } else if let Some(state_fact) = BuildingState::from_event(event) {
            ledger.phases.insert(state_fact.building_id, state_fact);
        } else if let Some(festival) = Festival::from_event(event) {
            ledger.festivals.insert(festival.festival_id, festival);
        } else if let Some(performance) = Performance::from_event(event) {
            ledger.performances.push(performance);
        }
    }
    ledger
}

/// The living beings that may create a work this year, ascending, with the place they would work at.
///
/// A creator is a living being who has not already made a work this local year. The world has no
/// age field, so the old engine's "at least twelve years old" gate cannot be reproduced; what
/// remains is that a being must be alive and have the leisure of a settled place.
pub fn creator_candidates(
    state: &WorldState,
    ledger: &CultureLedger,
    year: u32,
) -> Vec<(EntityId, EntityId)> {
    if ledger.works.len() >= MAX_WORKS {
        return Vec::new();
    }
    let year_start_day =
        year.saturating_mul(u32::try_from(days_per_year(state)).unwrap_or(u32::MAX));
    let mut candidates = Vec::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        let already = ledger
            .works_of(being.id)
            .iter()
            .any(|work| work.day >= year_start_day);
        if already {
            continue;
        }
        candidates.push((being.id, being.location));
    }
    candidates.truncate(MAX_WORKS_PER_TICK);
    candidates
}

/// How many whole local years have passed between local day `from` and local day `day`.
pub const fn years_between(days_per_year: u32, from: u32, day: u32) -> u32 {
    if days_per_year == 0 || day < from {
        return 0;
    }
    (day - from) / days_per_year
}

/// A work's spread on local day `day`, after [`WORK_SPREAD_DECAY_PER_YEAR`] a year.
///
/// The decay is derived rather than written back: the fact records the spread the work was made
/// with, and its current reach is a pure function of how long ago that was. Nothing has to rewrite
/// a work to age it, which is why the work lifecycle needs only two facts.
pub const fn spread_at(days_per_year: u32, work: &Work, day: u32) -> u8 {
    let years = years_between(days_per_year, work.day, day);
    let decayed = (years as u16).saturating_mul(WORK_SPREAD_DECAY_PER_YEAR as u16);
    if decayed >= work.spread as u16 {
        0
    } else {
        work.spread - decayed as u8
    }
}

/// The works that may be retired on `day`, ascending.
///
/// A work leaves circulation when its spread has decayed to nothing, which is the old engine's
/// removal rule expressed as a fact rather than as a silent `delete`.
pub fn retirement_candidates(ledger: &CultureLedger, days_per_year: u32, day: u32) -> Vec<u64> {
    let mut candidates: Vec<u64> = ledger
        .live_works()
        .into_iter()
        .filter(|work| spread_at(days_per_year, work, day) == 0)
        .map(|work| work.work_id)
        .collect();
    candidates.truncate(MAX_RETIREMENTS_PER_TICK);
    candidates
}

/// The citations a new work may make: older works still in circulation, ascending.
pub fn citation_candidates(ledger: &CultureLedger, citing: u64) -> Vec<u64> {
    let mut candidates: Vec<u64> = ledger
        .live_works()
        .into_iter()
        .filter(|work| work.work_id < citing)
        .map(|work| work.work_id)
        .collect();
    candidates.truncate(MAX_REFERENCES_PER_TICK);
    candidates
}

/// The places that may build this season, ascending, with the surplus they would build on.
pub fn building_candidates(state: &WorldState, ledger: &CultureLedger) -> Vec<(EntityId, i64)> {
    let mut candidates = Vec::new();
    for place in state.physical.locations.values() {
        if ledger.buildings_at(place.id).len() >= MAX_BUILDINGS_PER_LOCATION {
            continue;
        }
        let capacity = place.food_capacity.get();
        if capacity <= 0 {
            continue;
        }
        let stock = place.food_stock.get().max(0);
        let surplus_bp = stock.saturating_mul(10_000) / capacity;
        candidates.push((place.id, surplus_bp.min(10_000)));
    }
    candidates.truncate(MAX_BUILDINGS_PER_TICK);
    candidates
}

/// The buildings that are due to move on this season, ascending.
///
/// A planned site breaks ground, work in progress finishes, and a finished building that its place
/// has outgrown falls into ruin. The order is by building identifier so the choice is stable.
pub fn building_move_candidates(ledger: &CultureLedger) -> Vec<(u64, BuildingPhase)> {
    let mut candidates = Vec::new();
    for building in ledger.buildings.values() {
        let phase = ledger.phase_of(building.building_id);
        let next = match phase {
            BuildingPhase::Planned => BuildingPhase::Building,
            BuildingPhase::Building => BuildingPhase::Done,
            BuildingPhase::Done | BuildingPhase::Derelict => continue,
        };
        candidates.push((building.building_id, next));
        if candidates.len() >= MAX_BUILDING_STATES_PER_TICK {
            break;
        }
    }
    candidates
}

/// The festival due on this tick, if any.
pub fn festival_due(state: &WorldState, ledger: &CultureLedger, tick: Tick) -> Option<(u32, u8)> {
    let year = year_of(state, tick);
    let days = u32::try_from(days_per_year(state)).unwrap_or(u32::MAX);
    let index = Festival::index_of_day(day_of_year(state, tick), days)?;
    if ledger.festival_held(year, index) {
        return None;
    }
    Some((year, index))
}

/// How many living beings would attend a festival at `location`.
pub fn attendance_at(state: &WorldState, location: EntityId) -> u16 {
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == location)
        .count();
    u16::try_from(count).unwrap_or(u16::MAX)
}

/// The works that may be performed, ascending, at most [`MAX_PERFORMANCES_PER_TICK`].
pub fn performance_candidates(ledger: &CultureLedger) -> Vec<Work> {
    let mut candidates = ledger.live_works();
    candidates.truncate(MAX_PERFORMANCES_PER_TICK);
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
            EventActor::System(SystemId::new(24)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn work(work_id: u64, author: EntityId, day: u32, spread: u8) -> Work {
        Work {
            work_id,
            author,
            domain: WorkDomain::Poetry,
            quality: 4,
            spread,
            day,
        }
    }

    #[test]
    fn the_building_table_is_exhaustive_and_only_four_edges_are_legal() {
        let phases = [
            BuildingPhase::Planned,
            BuildingPhase::Building,
            BuildingPhase::Done,
            BuildingPhase::Derelict,
        ];
        let mut legal = Vec::new();
        for from in phases {
            for to in phases {
                if building_transition(from, to) {
                    legal.push((from, to));
                }
            }
        }
        assert_eq!(
            legal,
            vec![
                (BuildingPhase::Planned, BuildingPhase::Building),
                (BuildingPhase::Building, BuildingPhase::Done),
                (BuildingPhase::Building, BuildingPhase::Derelict),
                (BuildingPhase::Done, BuildingPhase::Derelict),
            ],
            "the building lifecycle must be forward-only"
        );
        for phase in phases {
            assert!(
                !building_transition(phase, phase),
                "{phase:?} must not move to itself"
            );
        }
    }

    #[test]
    fn the_work_lifecycle_is_one_way() {
        assert!(work_transition(WorkState::Created, WorkState::Retired));
        assert!(!work_transition(WorkState::Retired, WorkState::Created));
        assert!(!work_transition(WorkState::Created, WorkState::Created));
        assert!(!work_transition(WorkState::Retired, WorkState::Retired));
    }

    #[test]
    fn a_work_round_trips_and_a_bad_quality_is_rejected() {
        let author = id(EntityKind::Being, 3);
        let record = work(11, author, 8, 50);
        let event = envelope(EVENT_KIND_WORK, 1, author, record.to_payload());
        assert_eq!(Work::from_event(&event), Some(record));

        let mut payload = record.to_payload();
        payload[25] = 0;
        let event = envelope(EVENT_KIND_WORK, 1, author, payload);
        assert_eq!(Work::from_event(&event), None, "quality 0 must not decode");

        let mut payload = record.to_payload();
        payload[25] = 6;
        let event = envelope(EVENT_KIND_WORK, 1, author, payload);
        assert_eq!(Work::from_event(&event), None, "quality 6 must not decode");
    }

    #[test]
    fn a_building_round_trips_and_level_zero_is_rejected() {
        let place = id(EntityKind::Location, 2);
        let record = Building {
            building_id: 7,
            location: place,
            level: 1,
            day: 3,
        };
        let event = envelope(EVENT_KIND_BUILDING, 1, place, record.to_payload());
        assert_eq!(Building::from_event(&event), Some(record));

        let mut payload = record.to_payload();
        payload[24] = 0;
        let event = envelope(EVENT_KIND_BUILDING, 1, place, payload);
        assert_eq!(Building::from_event(&event), None);
    }

    #[test]
    fn a_building_state_round_trips_and_an_unknown_phase_is_rejected() {
        let place = id(EntityKind::Location, 2);
        let record = BuildingState {
            building_id: 7,
            phase: BuildingPhase::Done,
            level: 3,
            day: 9,
        };
        let event = envelope(EVENT_KIND_BUILDING_STATE, 1, place, record.to_payload());
        assert_eq!(BuildingState::from_event(&event), Some(record));

        let mut payload = record.to_payload();
        payload[8] = 9;
        let event = envelope(EVENT_KIND_BUILDING_STATE, 1, place, payload);
        assert_eq!(BuildingState::from_event(&event), None);
    }

    #[test]
    fn a_festival_round_trips_and_an_unknown_index_is_rejected() {
        let place = id(EntityKind::Location, 2);
        let record = Festival {
            festival_id: 5,
            index: FESTIVAL_HARVEST,
            year: 2,
            attendance: 12,
            day: 180,
        };
        let event = envelope(EVENT_KIND_FESTIVAL, 1, place, record.to_payload());
        assert_eq!(Festival::from_event(&event), Some(record));

        let mut payload = record.to_payload();
        payload[8] = FESTIVAL_CODE_MAX + 1;
        let event = envelope(EVENT_KIND_FESTIVAL, 1, place, payload);
        assert_eq!(Festival::from_event(&event), None);
    }

    #[test]
    fn a_performance_and_a_citation_round_trip() {
        let performer = id(EntityKind::Being, 4);
        let record = Performance {
            performance_id: 9,
            work_id: 11,
            performer,
            day: 20,
        };
        let event = envelope(EVENT_KIND_PERFORMANCE, 1, performer, record.to_payload());
        assert_eq!(Performance::from_event(&event), Some(record));

        let citation = Reference {
            work_id: 12,
            cited_id: 11,
            day: 21,
        };
        let event = envelope(EVENT_KIND_REFERENCE, 2, performer, citation.to_payload());
        assert_eq!(Reference::from_event(&event), Some(citation));
    }

    #[test]
    fn a_citation_must_point_strictly_backwards_and_at_a_live_work() {
        let author = id(EntityKind::Being, 3);
        let mut ledger = CultureLedger::default();
        ledger.works.insert(11, work(11, author, 8, 50));
        ledger.works.insert(12, work(12, author, 9, 50));

        let legal = Reference {
            work_id: 12,
            cited_id: 11,
            day: 10,
        };
        assert!(
            legal.is_legal(&ledger),
            "a newer work citing an older one is legal"
        );

        let forwards = Reference {
            work_id: 11,
            cited_id: 12,
            day: 10,
        };
        assert!(
            !forwards.is_legal(&ledger),
            "a work must not cite a newer one"
        );

        let itself = Reference {
            work_id: 11,
            cited_id: 11,
            day: 10,
        };
        assert!(!itself.is_legal(&ledger), "a work must not cite itself");

        let absent = Reference {
            work_id: 12,
            cited_id: 99,
            day: 10,
        };
        assert!(
            !absent.is_legal(&ledger),
            "a work must not cite an unknown work"
        );

        ledger.retired.insert(
            11,
            WorkRetired {
                work_id: 11,
                day: 9,
            },
        );
        assert!(!legal.is_legal(&ledger), "a retired work must not be cited");
    }

    #[test]
    fn the_reference_target_is_always_older_so_no_cycle_is_representable() {
        let author = id(EntityKind::Being, 3);
        let mut ledger = CultureLedger::default();
        for work_id in 1..=6u64 {
            ledger.works.insert(
                work_id,
                work(work_id, author, u32::try_from(work_id).expect("day"), 50),
            );
        }
        for work_id in 2..=6u64 {
            let previous = work_id - 1;
            let citation = Reference {
                work_id,
                cited_id: previous,
                day: u32::try_from(work_id).expect("day") + 5,
            };
            assert!(
                citation.is_legal(&ledger),
                "each step back by one must be legal"
            );
        }
        // The graph can only ever point at smaller identifiers, so a cycle would need a work to
        // cite something larger than itself, which is exactly what `is_legal` refuses.
        for work_id in 1..=6u64 {
            for cited in 1..=6u64 {
                let citation = Reference {
                    work_id,
                    cited_id: cited,
                    day: 100,
                };
                if citation.is_legal(&ledger) {
                    assert!(cited < work_id, "every legal citation must point backwards");
                }
            }
        }
    }

    #[test]
    fn roll_in_range_reaches_both_endpoints() {
        assert_eq!(roll_in_range(0, 1, 5), 1);
        assert_eq!(roll_in_range(10_000, 1, 5), 5);
        assert_eq!(roll_in_range(-100, 1, 5), 1);
        assert_eq!(roll_in_range(99_999, 1, 5), 5);
        assert_eq!(roll_in_range(0, 3, 3), 3);
    }

    #[test]
    fn quality_rolls_stay_inside_their_bands() {
        assert_eq!(roll_quality(false, 0), 1);
        assert_eq!(roll_quality(false, 10_000), 5);
        assert_eq!(roll_quality(true, 0), 3);
        assert_eq!(roll_quality(true, 10_000), 5);
        for roll in [0, 1_000, 5_000, 9_999, 10_000] {
            let normal = roll_quality(false, roll);
            assert!((1..=5).contains(&normal), "quality {normal} out of band");
            let masterpiece = roll_quality(true, roll);
            assert!(
                (3..=5).contains(&masterpiece),
                "masterpiece {masterpiece} out of band"
            );
        }
    }

    #[test]
    fn the_creation_chance_applies_the_cap_last() {
        let plain = create_chance_bp(false, false, 0);
        assert_eq!(plain, BASE_CREATE_BP);
        let boosted = create_chance_bp(true, true, 100);
        assert!(boosted > plain, "boosts must raise the chance");
        assert!(boosted <= MAX_CREATE_BP, "the cap must be applied last");
        for era in [false, true] {
            for festival in [false, true] {
                for atmosphere in [0, 50, 71, 100] {
                    let chance = create_chance_bp(era, festival, atmosphere);
                    assert!(
                        (0..=MAX_CREATE_BP).contains(&chance),
                        "{chance} escaped the cap"
                    );
                }
            }
        }
    }

    #[test]
    fn the_building_chance_is_monotone_in_surplus_and_capped() {
        let poor = build_chance_bp(0, false);
        let rich = build_chance_bp(10_000, false);
        assert!(rich > poor, "a surplus must raise the chance");
        assert!(rich <= MAX_BUILD_BP, "the cap must hold");
        assert!(
            build_chance_bp(0, true) > poor,
            "a boom must raise the chance"
        );
        for surplus in [-1_000, 0, 5_000, 10_000, 99_999] {
            for boom in [false, true] {
                let chance = build_chance_bp(surplus, boom);
                assert!(
                    (0..=MAX_BUILD_BP).contains(&chance),
                    "{chance} escaped the cap"
                );
            }
        }
    }

    #[test]
    fn spread_and_atmosphere_decay_and_saturate() {
        assert_eq!(initial_spread(QUALITY_MAX, 10_000), 94);
        assert!(initial_spread(QUALITY_MAX, 10_000) <= SPREAD_CAP);
        assert_eq!(initial_spread(1, 0), SPREAD_QUALITY_FACTOR as u8);
        assert_eq!(spread_after_year(2), 0);
        assert_eq!(spread_after_year(0), 0);
        assert_eq!(
            spread_after_year(SPREAD_CAP),
            SPREAD_CAP - WORK_SPREAD_DECAY_PER_YEAR
        );
        assert_eq!(atmosphere_after_creation(ATMOSPHERE_CAP, 5), ATMOSPHERE_CAP);
        assert_eq!(
            atmosphere_after_creation(ATMOSPHERE_CAP - 1, 5),
            ATMOSPHERE_CAP
        );
        assert_eq!(atmosphere_after_year(0), 0);
        assert!(!should_narrate_spread(SPREAD_EVENT_THRESHOLD, false));
        assert!(should_narrate_spread(SPREAD_EVENT_THRESHOLD + 1, false));
        assert!(!should_narrate_spread(SPREAD_EVENT_THRESHOLD + 1, true));
    }

    #[test]
    fn spread_decays_to_nothing_after_its_own_lifetime() {
        let author = id(EntityKind::Being, 3);
        let record = work(11, author, 0, 20);
        assert_eq!(spread_at(360, &record, 0), 20);
        assert_eq!(spread_at(360, &record, 360), 18);
        assert_eq!(spread_at(360, &record, 360 * 10), 0);
        assert_eq!(spread_at(360, &record, 360 * 99), 0);
        assert_eq!(years_between(360, 500, 100), 0);
        assert_eq!(years_between(0, 0, 100), 0);
        assert_eq!(years_between(360, 0, 720), 2);
    }

    #[test]
    fn a_work_is_retired_exactly_when_its_spread_is_gone() {
        let author = id(EntityKind::Being, 3);
        let mut ledger = CultureLedger::default();
        ledger.works.insert(11, work(11, author, 0, 20));
        assert_eq!(retirement_candidates(&ledger, 360, 0), Vec::<u64>::new());
        assert_eq!(
            retirement_candidates(&ledger, 360, 360 * 9),
            Vec::<u64>::new()
        );
        assert_eq!(retirement_candidates(&ledger, 360, 360 * 10), vec![11]);
        ledger.retired.insert(
            11,
            WorkRetired {
                work_id: 11,
                day: 3_600,
            },
        );
        assert_eq!(
            retirement_candidates(&ledger, 360, 360 * 20),
            Vec::<u64>::new(),
            "a retired work must not be retired twice"
        );
    }

    #[test]
    fn a_building_level_never_exceeds_the_cap() {
        assert!(may_upgrade(1));
        assert!(may_upgrade(MAX_BUILDING_LEVEL - 1));
        assert!(!may_upgrade(MAX_BUILDING_LEVEL));
    }

    #[test]
    fn a_festival_falls_on_the_quarter_days_and_nowhere_else() {
        assert_eq!(Festival::index_of_day(0, 360), Some(FESTIVAL_SPRING));
        assert_eq!(Festival::index_of_day(90, 360), Some(FESTIVAL_MIDSUMMER));
        assert_eq!(Festival::index_of_day(180, 360), Some(FESTIVAL_HARVEST));
        assert_eq!(Festival::index_of_day(270, 360), Some(FESTIVAL_WINTER));
        assert_eq!(Festival::index_of_day(1, 360), None);
        assert_eq!(Festival::index_of_day(359, 360), None);
        assert_eq!(Festival::index_of_day(0, 0), None);
    }

    #[test]
    fn identifiers_are_stable_and_distinct() {
        let first = id(EntityKind::Being, 1);
        let second = id(EntityKind::Being, 2);
        assert_eq!(work_id_for(3, first), work_id_for(3, first));
        assert_ne!(work_id_for(3, first), work_id_for(3, second));
        assert_ne!(work_id_for(3, first), work_id_for(4, first));
        assert_ne!(work_id_for(3, first), building_id_for(3, first));
        assert_eq!(festival_id_for(3, 0), festival_id_for(3, 0));
        assert_ne!(festival_id_for(3, 0), festival_id_for(3, 1));
        assert_ne!(festival_id_for(3, 0), festival_id_for(4, 0));
        assert_eq!(performance_id_for(3, 9), performance_id_for(3, 9));
        assert_ne!(performance_id_for(3, 9), performance_id_for(3, 8));
    }

    #[test]
    fn a_domain_is_derived_from_the_place_and_never_from_a_random_source() {
        assert_eq!(WorkDomain::of_place(0), WorkDomain::Martial);
        assert_eq!(WorkDomain::of_place(10_000), WorkDomain::Craft);
        assert_eq!(WorkDomain::of_place(20_000), WorkDomain::Music);
        assert_eq!(WorkDomain::of_place(40_000), WorkDomain::Poetry);
        assert_eq!(WorkDomain::of_place(60_000), WorkDomain::Painting);
    }
}
