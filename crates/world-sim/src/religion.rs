//! Religion facts: sects, conversions, conflicts, deification and the dharma era (CAP-061).
//!
//! # What this module is, and what it is not
//!
//! The fact layer behind [`crate::systems::religion_system`]. A sect, a conversion, a conflict
//! between two sects, a deified ancestor and a turn of the dharma era are all *records in the
//! narrative log*, not [`crate::state::WorldState`] fields, so the world schema stays at
//! version 5 and every snapshot layout is untouched.
//!
//! The port replaces `apps/desktop/.../culture/ReligionEngine.ts` of the old project. Its data
//! model had a mutable `influence` counter per sect plus a `conflictEmittedRegions` set that was
//! cleared on a yearly timer. Neither can be a state field here, so both are **derived**: a
//! sect's influence at any day is a pure function of its founding record and the conversions
//! committed since, and "was this conflict already narrated this year?" is a question answered by
//! scanning the log rather than by remembering a flag.
//!
//! # The two acceptance criteria, and where they are enforced
//!
//! CAP-061 is judged on "教派冲突不重复" and "信仰状态可追溯".
//!
//! * **A conflict is not repeated.** [`Conflict`] stores its pair in canonical order
//!   (`a < b`) and the decoder refuses a record where it is not, so two orderings of one pair
//!   cannot both exist in the log. [`ReligionLedger::conflicted`] answers whether the pair was
//!   already narrated in a given local year, and the system asks it before every write. The
//!   deduplication therefore survives a restart, a replay and a ledger window that has rolled
//!   forward — unlike the old engine's per-sect `Set` that lived only in memory.
//! * **The belief state is traceable.** [`ReligionLedger::belief_in`] returns every sect's
//!   influence in a region at a day, and [`ReligionLedger::influence_at`] returns it world-wide.
//!   Both are folds over committed facts: an auditor who re-reads the log reaches the same number
//!   without trusting this crate.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Regions, sects and the dead are visited in
//! [`std::collections::BTreeMap`] / ascending-identifier order, every probability is integer basis
//! points, and the decay curve is a table of per-mille integers rather than a `pow`.

use std::collections::BTreeMap;

use world_domain::{EntityId, Tick};

use crate::state::WorldState;

/// The fact kind of a sect founding.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid
/// [`world_domain::KindId`].
pub fn sect_founded_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_SECT_FOUNDED)
}

/// The fact kind of a conversion.
///
/// # Errors
///
/// See [`sect_founded_kind`].
pub fn conversion_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CONVERSION)
}

/// The fact kind of a conflict.
///
/// # Errors
///
/// See [`sect_founded_kind`].
pub fn conflict_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CONFLICT)
}

/// The fact kind of a deification.
///
/// # Errors
///
/// See [`sect_founded_kind`].
pub fn deity_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_DEITY_ASCENDED)
}

/// The fact kind of a dharma turn.
///
/// # Errors
///
/// See [`sect_founded_kind`].
pub fn dharma_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_DHARMA)
}

/// Fact kind: a sect was founded.
pub const EVENT_KIND_SECT_FOUNDED: &str = "religion.sect_founded";
/// Fact kind: a sect gained influence in one region.
pub const EVENT_KIND_CONVERSION: &str = "religion.conversion";
/// Fact kind: two sects came into conflict in one region.
pub const EVENT_KIND_CONFLICT: &str = "religion.conflict";
/// Fact kind: a being was deified.
pub const EVENT_KIND_DEITY_ASCENDED: &str = "religion.deity_ascended";
/// Fact kind: the dharma era turned.
pub const EVENT_KIND_DHARMA: &str = "religion.dharma";

/// How far back the ledger reads, in local years.
///
/// A faith outlives the twelve-year window the culture module uses: a sect founded a generation
/// ago is still the sect people belong to, and dropping its founding record would make its
/// derived influence jump.
pub const LEDGER_WINDOW_YEARS: u64 = 48;

/// How many sects a world may hold at once (the old engine's `MAX_SECTS`).
pub const MAX_SECTS: usize = 12;
/// How many deified beings a world may hold at once.
pub const MAX_DEITIES: usize = 16;
/// The highest influence a sect may carry.
pub const MAX_INFLUENCE: u8 = 100;
/// Influence a sect needs before it can be a party to a conflict (old `CONFLICT_MIN_INFLUENCE`).
pub const CONFLICT_MIN_INFLUENCE: u8 = 25;
/// The competitiveness window, in per-mille of the larger influence (old `0.35`).
pub const COMPETITIVENESS_WINDOW_PER_MILLE: u16 = 350;
/// A sect younger than this many years carries the "liability of newness" heavier decay.
pub const SECT_NEWBORN_YEARS: u32 = 8;
/// Base chance (basis points) that a region founds a sect in a local year.
pub const BASE_FOUND_BP: i64 = 1_500;
/// The floor applied to a founding chance.
pub const MIN_FOUND_BP: i64 = 200;
/// Base chance (basis points) that a sect converts a region in a local year.
pub const BASE_CONVERT_BP: i64 = 800;
/// The cap applied to a conversion chance (old `0.4`).
pub const MAX_CONVERT_BP: i64 = 4_000;
/// Wisdom at or above which a being counts as prestigious (old `HIGH_PRESTIGE_WISDOM`).
pub const HIGH_PRESTIGE_WISDOM: u8 = 70;
/// Influence a deification adds to the sect that carried the being.
pub const DEIFY_INFLUENCE_BONUS: u8 = 10;
/// Numerator of the dharma-ending founding multiplier (old `1.8`).
pub const DHARMA_FOUND_NUMERATOR: i64 = 18;
/// Denominator of the dharma-ending founding multiplier.
pub const DHARMA_FOUND_DENOMINATOR: i64 = 10;
/// Numerator of the dharma-ending spread multiplier (old `1.5`).
pub const DHARMA_SPREAD_NUMERATOR: i64 = 15;
/// Denominator of the dharma-ending spread multiplier.
pub const DHARMA_SPREAD_DENOMINATOR: i64 = 10;
/// Numerator of the famine founding multiplier (old `PLAGUE_FOUND_MULTIPLIER`).
pub const FAMINE_FOUND_NUMERATOR: i64 = 13;
/// Denominator of the famine founding multiplier.
pub const FAMINE_FOUND_DENOMINATOR: i64 = 10;
/// Numerator of the famine spread multiplier (old `PLAGUE_SPREAD_MULTIPLIER`).
pub const FAMINE_SPREAD_NUMERATOR: i64 = 15;
/// Denominator of the famine spread multiplier.
pub const FAMINE_SPREAD_DENOMINATOR: i64 = 10;
/// Numerator of the multiplier when both the dharma ends and the world starves (old `2`).
pub const BOTH_BOOST_NUMERATOR: i64 = 2;
/// Denominator of the both-boost multiplier.
pub const BOTH_BOOST_DENOMINATOR: i64 = 1;
/// Total sect influence at which founding stops being easier (old `max(0.2, 1 - total/150)`).
pub const TOTAL_INFLUENCE_SATURATION: i64 = 150;
/// The floor of the saturation factor, in per-mille (old `0.2`).
pub const SATURATION_FLOOR_PER_MILLE: i64 = 200;
/// The most sects one tick may found.
pub const MAX_SECTS_PER_TICK: usize = 1;
/// The most conversions one tick may append.
pub const MAX_CONVERSIONS_PER_TICK: usize = 4;
/// The most conflicts one tick may append.
pub const MAX_CONFLICTS_PER_TICK: usize = 2;
/// The most deifications one tick may append.
pub const MAX_DEITIES_PER_TICK: usize = 1;
/// The most dharma facts one tick may append.
pub const MAX_DHARMA_PER_TICK: usize = 1;

/// Length of a [`Sect`] payload: id(8) founder(16) region(16) alignment(1) influence(1)
/// region influence(1) day(4).
pub const SECT_LEN: usize = 8 + 16 + 16 + 1 + 1 + 1 + 4;
/// Largest [`Sect`] payload.
pub const MAX_SECT_PAYLOAD_LEN: usize = SECT_LEN;
/// Length of a [`Conversion`] payload.
pub const CONVERSION_LEN: usize = 8 + 16 + 1 + 4;
/// Largest [`Conversion`] payload.
pub const MAX_CONVERSION_PAYLOAD_LEN: usize = CONVERSION_LEN;
/// Length of a [`Conflict`] payload.
pub const CONFLICT_LEN: usize = 8 + 8 + 16 + 4 + 4;
/// Largest [`Conflict`] payload.
pub const MAX_CONFLICT_PAYLOAD_LEN: usize = CONFLICT_LEN;
/// Length of a [`Deity`] payload.
pub const DEITY_LEN: usize = 16 + 8 + 4;
/// Largest [`Deity`] payload.
pub const MAX_DEITY_PAYLOAD_LEN: usize = DEITY_LEN;
/// Length of a [`DharmaShift`] payload.
pub const DHARMA_LEN: usize = 1 + 4;
/// Largest [`DharmaShift`] payload.
pub const MAX_DHARMA_PAYLOAD_LEN: usize = DHARMA_LEN;

/// The moral alignment of a sect.
///
/// The old engine used the three Chinese strings `正` / `邪` / `中立`; the closed set is the same,
/// the stable text form is English so the kind and payload stay ASCII like every other fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Alignment {
    /// A righteous sect.
    Righteous,
    /// A wicked sect.
    Wicked,
    /// Neither.
    Neutral,
}

impl Alignment {
    /// The stable byte code of the alignment.
    pub const fn code(self) -> u8 {
        match self {
            Self::Righteous => 0,
            Self::Wicked => 1,
            Self::Neutral => 2,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Righteous),
            1 => Some(Self::Wicked),
            2 => Some(Self::Neutral),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Righteous => "righteous",
            Self::Wicked => "wicked",
            Self::Neutral => "neutral",
        }
    }

    /// Whether the two alignments are opposed, which is the only pair that may conflict.
    pub const fn opposes(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Righteous, Self::Wicked) | (Self::Wicked, Self::Righteous)
        )
    }
}

/// The phase of the dharma era.
///
/// The old engine only ever set `isDharmaEndingEra = true` and never cleared it, so an era of
/// decline was permanent. This machine can leave the decline: a prosperous year turns the era
/// back. That is a deliberate behaviour difference and is recorded in the job's
/// `verification.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DharmaPhase {
    /// The teaching is alive.
    Flourishing,
    /// The teaching is ending.
    Declining,
}

impl DharmaPhase {
    /// The stable byte code of the phase.
    pub const fn code(self) -> u8 {
        match self {
            Self::Flourishing => 0,
            Self::Declining => 1,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Flourishing),
            1 => Some(Self::Declining),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flourishing => "flourishing",
            Self::Declining => "declining",
        }
    }
}

/// What the world currently says about the health of the teaching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DharmaSignal {
    /// Somebody is starving somewhere.
    Famine,
    /// A faction has grown strong enough to fight.
    Unrest,
    /// Nothing is wrong.
    Prosperity,
}

impl DharmaSignal {
    /// The stable byte code of the signal.
    pub const fn code(self) -> u8 {
        match self {
            Self::Famine => 0,
            Self::Unrest => 1,
            Self::Prosperity => 2,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Famine),
            1 => Some(Self::Unrest),
            2 => Some(Self::Prosperity),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Famine => "famine",
            Self::Unrest => "unrest",
            Self::Prosperity => "prosperity",
        }
    }
}

/// The dharma transition table.
///
/// Exactly three edges, and no self edge: a starving or warring world ends the teaching, and a
/// prosperous one restores it. Any other (phase, signal) pair is a no-op, which is why the
/// function returns `None` rather than the unchanged phase — a fold over the log can then tell
/// "nothing happened" from "the era turned and turned back".
pub const fn dharma_transition(from: DharmaPhase, signal: DharmaSignal) -> Option<DharmaPhase> {
    match (from, signal) {
        (DharmaPhase::Flourishing, DharmaSignal::Famine)
        | (DharmaPhase::Flourishing, DharmaSignal::Unrest) => Some(DharmaPhase::Declining),
        (DharmaPhase::Declining, DharmaSignal::Prosperity) => Some(DharmaPhase::Flourishing),
        (DharmaPhase::Flourishing, DharmaSignal::Prosperity)
        | (DharmaPhase::Declining, DharmaSignal::Famine)
        | (DharmaPhase::Declining, DharmaSignal::Unrest) => None,
    }
}

/// One sect, as committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sect {
    /// The sect's stable identifier.
    pub sect_id: u64,
    /// The being that founded it.
    pub founder: EntityId,
    /// The region it was founded in.
    pub region: EntityId,
    /// Its alignment.
    pub alignment: Alignment,
    /// Its world-wide influence at founding, `0..=100`.
    pub influence: u8,
    /// Its influence in the founding region, `0..=100`.
    pub region_influence: u8,
    /// The local day it was founded.
    pub founded_day: u32,
}

impl Sect {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(SECT_LEN);
        payload.extend_from_slice(&self.sect_id.to_le_bytes());
        payload.extend_from_slice(&self.founder.raw().to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.alignment.code());
        payload.push(self.influence);
        payload.push(self.region_influence);
        payload.extend_from_slice(&self.founded_day.to_le_bytes());
        payload
    }

    /// Decode a sect fact, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_SECT_FOUNDED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != SECT_LEN {
            return None;
        }
        let influence = payload[41];
        let region_influence = payload[42];
        if influence > MAX_INFLUENCE || region_influence > MAX_INFLUENCE {
            return None;
        }
        Some(Self {
            sect_id: u64::from_le_bytes(word(payload, 0)),
            founder: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 24))).ok()?,
            alignment: Alignment::from_code(payload[40])?,
            influence,
            region_influence,
            founded_day: u32::from_le_bytes(word4(payload, 43)),
        })
    }
}

/// One conversion: `sect_id` gained `gain` influence in `region` on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Conversion {
    /// The sect that gained.
    pub sect_id: u64,
    /// The region it gained in.
    pub region: EntityId,
    /// The influence gained, `1..=100`.
    pub gain: u8,
    /// The local day it happened.
    pub day: u32,
}

impl Conversion {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CONVERSION_LEN);
        payload.extend_from_slice(&self.sect_id.to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.gain);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a conversion fact, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CONVERSION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CONVERSION_LEN {
            return None;
        }
        let gain = payload[24];
        if !(1..=MAX_INFLUENCE).contains(&gain) {
            return None;
        }
        Some(Self {
            sect_id: u64::from_le_bytes(word(payload, 0)),
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            gain,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// One narrated conflict between two sects in one region.
///
/// The pair is stored in canonical order (`a < b`). That is the structural half of "教派冲突不重复":
/// the two orderings of one pair are not two records, and [`Conflict::from_event`] refuses a
/// payload that tries to introduce the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Conflict {
    /// The lower sect identifier.
    pub a: u64,
    /// The higher sect identifier.
    pub b: u64,
    /// The region the two compete in.
    pub region: EntityId,
    /// The local day.
    pub day: u32,
    /// The local year, carried so the deduplication does not need the calendar.
    pub year: u32,
}

impl Conflict {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CONFLICT_LEN);
        payload.extend_from_slice(&self.a.to_le_bytes());
        payload.extend_from_slice(&self.b.to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.extend_from_slice(&self.year.to_le_bytes());
        payload
    }

    /// Decode a conflict fact, or `None` when the kind, length or the ordering is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CONFLICT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CONFLICT_LEN {
            return None;
        }
        let a = u64::from_le_bytes(word(payload, 0));
        let b = u64::from_le_bytes(word(payload, 8));
        if a >= b {
            return None;
        }
        Some(Self {
            a,
            b,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 16))).ok()?,
            day: u32::from_le_bytes(word4(payload, 32)),
            year: u32::from_le_bytes(word4(payload, 36)),
        })
    }

    /// Whether this record is the one for `(a, b, year)`, in either argument order.
    pub fn matches(&self, a: u64, b: u64, year: u32) -> bool {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        self.a == lo && self.b == hi && self.year == year
    }
}

/// One deification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deity {
    /// The being that was deified.
    pub being: EntityId,
    /// The sect that carried the cult, or [`NO_SECT`].
    pub sect_id: u64,
    /// The local day.
    pub day: u32,
}

/// The sect identifier used when a deification has no carrier sect.
pub const NO_SECT: u64 = 0;

impl Deity {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DEITY_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.sect_id.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a deification fact, or `None` when the kind or length is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DEITY_ASCENDED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DEITY_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            sect_id: u64::from_le_bytes(word(payload, 16)),
            day: u32::from_le_bytes(word4(payload, 24)),
        })
    }
}

/// One turn of the dharma era.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DharmaShift {
    /// The phase the era turned to.
    pub phase: DharmaPhase,
    /// The local day.
    pub day: u32,
}

impl DharmaShift {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DHARMA_LEN);
        payload.push(self.phase.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a dharma fact, or `None` when the kind, length or phase code is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DHARMA {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DHARMA_LEN {
            return None;
        }
        Some(Self {
            phase: DharmaPhase::from_code(payload[0])?,
            day: u32::from_le_bytes(word4(payload, 1)),
        })
    }
}

/// The religion facts visible at `now`.
#[derive(Debug, Clone, Default)]
pub struct ReligionLedger {
    /// Every sect by identifier.
    pub sects: BTreeMap<u64, Sect>,
    /// Every conversion in committed order.
    pub conversions: Vec<Conversion>,
    /// Every conflict in committed order.
    pub conflicts: Vec<Conflict>,
    /// Every deification by being.
    pub deities: BTreeMap<EntityId, Deity>,
    /// The latest dharma phase and the day it turned.
    pub dharma: Option<DharmaShift>,
}

impl ReligionLedger {
    /// The sect with `sect_id`.
    pub fn sect(&self, sect_id: u64) -> Option<Sect> {
        self.sects.get(&sect_id).copied()
    }

    /// The sect the being founded, if it founded one.
    pub fn sect_founded_by(&self, being: EntityId) -> Option<Sect> {
        self.sects
            .values()
            .find(|sect| sect.founder == being)
            .copied()
    }

    /// Whether the being has already been deified.
    pub fn is_deified(&self, being: EntityId) -> bool {
        self.deities.contains_key(&being)
    }

    /// Every conflict narrated in `year`, ascending.
    pub fn conflicts_in(&self, year: u32) -> Vec<Conflict> {
        self.conflicts
            .iter()
            .copied()
            .filter(|conflict| conflict.year == year)
            .collect()
    }

    /// Whether `(a, b)` has already conflicted in `year`.
    ///
    /// This is the whole of "教派冲突不重复": the answer is a fold over committed facts, so it
    /// survives a restart and a replay, and it does not need a mutable per-sect set.
    pub fn conflicted(&self, a: u64, b: u64, year: u32) -> bool {
        self.conflicts
            .iter()
            .any(|conflict| conflict.matches(a, b, year))
    }

    /// The current dharma phase; [`DharmaPhase::Flourishing`] before the first fact.
    pub fn phase(&self) -> DharmaPhase {
        self.dharma
            .map_or(DharmaPhase::Flourishing, |shift| shift.phase)
    }

    /// Whether a sect was already founded in `region` in the local year of `day`.
    ///
    /// The old engine founded at most one sect per region per game year; the rule is derived
    /// from the founding records rather than remembered in a per-region flag.
    pub fn region_founded_this_year(&self, region: EntityId, days_per_year: u32, day: u32) -> bool {
        let year = year_of_day(days_per_year, day);
        self.sects.values().any(|sect| {
            sect.region == region && year_of_day(days_per_year, sect.founded_day) == year
        })
    }

    /// Whether `sect_id` already gained ground in the local year of `day`.
    pub fn converted_this_year(&self, sect_id: u64, days_per_year: u32, day: u32) -> bool {
        let year = year_of_day(days_per_year, day);
        self.conversions.iter().any(|conversion| {
            conversion.sect_id == sect_id && year_of_day(days_per_year, conversion.day) == year
        })
    }

    /// The influence `sect_id` carries in `region` on local day `day`.
    ///
    /// The founding record contributes its regional figure, every conversion in that region adds
    /// its gain, a deification carried by this sect adds [`DEIFY_INFLUENCE_BONUS`], and the decay
    /// of the sect's age is subtracted. Clamped to `0..=100`.
    pub fn region_influence_at(
        &self,
        sect_id: u64,
        region: EntityId,
        days_per_year: u32,
        day: u32,
    ) -> i64 {
        let Some(sect) = self.sects.get(&sect_id).copied() else {
            return 0;
        };
        if day < sect.founded_day {
            return 0;
        }
        let mut raw = 0i64;
        if sect.region == region {
            raw += i64::from(sect.region_influence);
        }
        for conversion in &self.conversions {
            if conversion.sect_id == sect_id && conversion.region == region && conversion.day <= day
            {
                raw += i64::from(conversion.gain);
            }
        }
        // A deified ancestor is the sect's own claim to legitimacy, so the cult it carries adds
        // its bonus to that sect's regional standing.
        for deity in self.deities.values() {
            if deity.sect_id == sect_id && deity.day <= day {
                raw += i64::from(DEIFY_INFLUENCE_BONUS);
            }
        }
        raw = raw.saturating_sub(i64::from(decay_points(
            days_per_year,
            sect.founded_day,
            day,
        )));
        raw.clamp(0, i64::from(MAX_INFLUENCE))
    }

    /// The world-wide influence `sect_id` carries on local day `day`.
    pub fn influence_at(&self, sect_id: u64, days_per_year: u32, day: u32) -> i64 {
        let Some(sect) = self.sects.get(&sect_id).copied() else {
            return 0;
        };
        if day < sect.founded_day {
            return 0;
        }
        let mut raw = i64::from(sect.influence);
        for conversion in &self.conversions {
            if conversion.sect_id == sect_id && conversion.day <= day {
                raw = raw.saturating_add(i64::from(conversion.gain) / 2);
            }
        }
        raw = raw.saturating_sub(i64::from(decay_points(
            days_per_year,
            sect.founded_day,
            day,
        )));
        raw.clamp(0, i64::from(MAX_INFLUENCE))
    }

    /// The belief state of `region` on local day `day`: every sect with influence there,
    /// ascending by sect identifier.
    ///
    /// This is the "信仰状态可追溯" query. It reads facts only.
    pub fn belief_in(&self, region: EntityId, days_per_year: u32, day: u32) -> Vec<(u64, i64)> {
        let mut belief = Vec::new();
        for sect_id in self.sects.keys().copied() {
            let influence = self.region_influence_at(sect_id, region, days_per_year, day);
            if influence > 0 {
                belief.push((sect_id, influence));
            }
        }
        belief
    }

    /// The total world-wide influence of every sect on local day `day`.
    pub fn total_influence(&self, days_per_year: u32, day: u32) -> i64 {
        self.sects
            .keys()
            .map(|sect_id| self.influence_at(*sect_id, days_per_year, day))
            .sum()
    }
}

/// The per-mille of one influence point a sect loses in its `age_years`-th year.
///
/// This is the old engine's [`sectYearlyDecay`](crate) curve in integers: `2500` per-mille (2.5
/// points) at age zero, falling linearly to `1000` (one point) at
/// [`SECT_NEWBORN_YEARS`], and one point a year forever after.
pub const fn decay_per_mille(age_years: u32) -> u16 {
    if age_years >= SECT_NEWBORN_YEARS {
        return 1_000;
    }
    let span = SECT_NEWBORN_YEARS;
    let fall = (2_500u32 - 1_000) * age_years / span;
    (2_500u32 - fall) as u16
}

/// The whole influence a sect founded on local day `founded_day` has lost by local day `day`.
pub fn decay_points(days_per_year: u32, founded_day: u32, day: u32) -> u32 {
    let years = crate::culture::years_between(days_per_year, founded_day, day);
    let mut per_mille = 0u32;
    for age in 0..years {
        per_mille = per_mille.saturating_add(u32::from(decay_per_mille(age)));
    }
    per_mille / 1_000
}

/// The local year a local day falls in.
///
/// A day counter rather than a tick: every rule in this module is quoted per local year, and the
/// facts carry the day so an auditor can re-derive the year without the calendar.
pub const fn year_of_day(days_per_year: u32, day: u32) -> u32 {
    if days_per_year == 0 {
        return 0;
    }
    day / days_per_year
}

/// The chance (basis points) that a being is deified, given whether a sect carries it.
///
/// A faithful integer port of the old `deifyProbability`: the base is `3500` (carrier) or `300`
/// (no carrier) basis points, scaled by `(60 + max(0, wisdom - 70)) / 60` and capped at certainty.
pub const fn deify_probability_bp(has_carrier_sect: bool, wisdom: u8) -> i64 {
    let base: i64 = if has_carrier_sect { 3_500 } else { 300 };
    let above = if wisdom > HIGH_PRESTIGE_WISDOM {
        (wisdom - HIGH_PRESTIGE_WISDOM) as i64
    } else {
        0
    };
    let scaled = base.saturating_mul(60i64.saturating_add(above)) / 60;
    if scaled > 10_000 { 10_000 } else { scaled }
}

/// Whether two sect influences are close enough, and both large enough, to be rivals.
///
/// The old `isCompetitivePair`: both at least [`CONFLICT_MIN_INFLUENCE`], and the difference no
/// more than thirty-five percent of the larger.
pub fn is_competitive_pair(influence_a: u8, influence_b: u8) -> bool {
    if influence_a < CONFLICT_MIN_INFLUENCE || influence_b < CONFLICT_MIN_INFLUENCE {
        return false;
    }
    let large = i64::from(influence_a.max(influence_b));
    let difference = i64::from(influence_a.max(influence_b) - influence_a.min(influence_b));
    if large <= 0 {
        return false;
    }
    difference.saturating_mul(1_000)
        <= large.saturating_mul(i64::from(COMPETITIVENESS_WINDOW_PER_MILLE))
}

/// The founding chance (basis points) for a region.
///
/// The old rule is `0.15 * dharma * plague * max(0.2, 1 - total_influence / 150)`, with the
/// plague factor replaced here by famine: the new state has no plague flag, but it does have
/// settlements with an empty granary, which is what the old engine's plague year meant for a
/// region.
pub const fn founding_chance_bp(dharma_ending: bool, famine: bool, total_influence: i64) -> i64 {
    let mut chance = BASE_FOUND_BP;
    if dharma_ending {
        chance = chance.saturating_mul(DHARMA_FOUND_NUMERATOR) / DHARMA_FOUND_DENOMINATOR;
    }
    if famine {
        chance = chance.saturating_mul(FAMINE_FOUND_NUMERATOR) / FAMINE_FOUND_DENOMINATOR;
    }
    if dharma_ending && famine {
        chance = chance.saturating_mul(BOTH_BOOST_NUMERATOR) / BOTH_BOOST_DENOMINATOR;
    }
    let saturation = if total_influence <= 0 {
        1_000
    } else {
        let fallen = 1_000 - total_influence.saturating_mul(1_000) / TOTAL_INFLUENCE_SATURATION;
        if fallen < SATURATION_FLOOR_PER_MILLE {
            SATURATION_FLOOR_PER_MILLE
        } else {
            fallen
        }
    };
    let scaled = chance.saturating_mul(saturation) / 1_000;
    if scaled < MIN_FOUND_BP {
        MIN_FOUND_BP
    } else {
        scaled
    }
}

/// The conversion chance (basis points) for a sect in a region.
///
/// The old rule is `min(0.4, 0.08 * multiplier * pop_factor)`, where the multiplier is the dharma
/// one and the pop factor grows with the settlement. The population factor is replaced by the
/// crowd standing on the region's places, which is what the state can actually count.
pub fn conversion_chance_bp(dharma_ending: bool, famine: bool, crowd: u32) -> i64 {
    let mut chance = BASE_CONVERT_BP;
    if dharma_ending {
        chance = chance.saturating_mul(DHARMA_SPREAD_NUMERATOR) / DHARMA_SPREAD_DENOMINATOR;
    }
    if famine {
        chance = chance.saturating_mul(FAMINE_SPREAD_NUMERATOR) / FAMINE_SPREAD_DENOMINATOR;
    }
    if dharma_ending && famine {
        chance = chance.saturating_mul(BOTH_BOOST_NUMERATOR) / BOTH_BOOST_DENOMINATOR;
    }
    let crowd = i64::from(crowd).clamp(1, 1_000);
    // `1 + log10(crowd) / 5` in the old engine; `10..=1000` people give at most two.
    let factor = 1_000 + crowd.min(1_000) / 5;
    let scaled = chance.saturating_mul(factor) / 1_000;
    scaled.min(MAX_CONVERT_BP)
}

/// The influence a conversion grants, from a basis-point roll.
pub const fn conversion_gain(roll_bp: i32) -> u8 {
    // Old engine: `max(1, floor(5 * multiplier))`, multiplier >= 1.
    let roll = if roll_bp < 0 { 0 } else { roll_bp as u32 };
    1u8.saturating_add((roll % 5) as u8)
}

/// The wisdom the world can attribute to a being: its vigour, `40..=100`.
///
/// [`crate::state::Being`] has no wisdom, charisma or age field and must not grow one. What it has
/// is `energy`, which is the closest thing the state carries to a being's standing: an exhausted
/// being is not a sage. The mapping is stated once here so an auditor can reproduce it.
pub fn wisdom_of(energy_bp: i32) -> u8 {
    let energy = energy_bp.clamp(0, 10_000);
    let span = i64::from(energy).saturating_mul(60) / 10_000;
    u8::try_from((40i64 + span).clamp(0, 100)).unwrap_or(40)
}

/// The alignment a founder's identity implies.
///
/// The old engine assigned alignments at random. There is no alignment field in the state, so the
/// alignment is a stable function of the founder's identifier: the same being always founds the
/// same kind of sect, which is what makes the record replayable.
pub const fn alignment_for(founder: EntityId) -> Alignment {
    match founder.raw() % 3 {
        0 => Alignment::Righteous,
        1 => Alignment::Wicked,
        _ => Alignment::Neutral,
    }
}

/// The stable identifier of a sect founded in `region` on local day `day`.
pub const fn sect_id_for(day: u32, region: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (region.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x5345_4354;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// The dharma signal the world state implies.
pub fn dharma_signal(state: &WorldState) -> DharmaSignal {
    let starving = state
        .physical
        .locations
        .values()
        .any(|place| place.food_capacity.get() > 0 && place.food_stock.get() <= 0);
    if starving {
        return DharmaSignal::Famine;
    }
    let unrest = state
        .society
        .factions
        .values()
        .any(|faction| faction.strength.get() >= 7_500);
    if unrest {
        return DharmaSignal::Unrest;
    }
    DharmaSignal::Prosperity
}

/// Whether any place in the world has an empty granary, the new state's stand-in for a plague.
pub fn famine(state: &WorldState) -> bool {
    state
        .physical
        .locations
        .values()
        .any(|place| place.food_capacity.get() > 0 && place.food_stock.get() <= 0)
}

/// Rebuild the religion ledger from the facts in the narrative log.
///
/// # A permanent core and a bounded flow
///
/// A sect, a deification and a dharma turn are **permanent** claims: a sect that fell out of a
/// rolling window would look like it had never been founded, and could be founded again in the
/// same region under a new identifier. They are therefore read from the whole log.
///
/// Conversions and conflicts are a **flow**: they are what a window has to bound, because they
/// are the events that grow without limit. The window is what keeps a long-lived world from
/// folding an unbounded number of them on every tick.
pub fn ledger(state: &WorldState, now: Tick) -> ReligionLedger {
    let mut ledger = ReligionLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(crate::culture::ticks_per_year(state)));
    for event in &state.narrative.events {
        let inside_window = event.tick().get() >= window_start;
        if let Some(sect) = Sect::from_event(event) {
            ledger.sects.insert(sect.sect_id, sect);
        } else if let Some(deity) = Deity::from_event(event) {
            ledger.deities.insert(deity.being, deity);
        } else if let Some(shift) = DharmaShift::from_event(event) {
            ledger.dharma = Some(shift);
        } else if !inside_window {
            continue;
        } else if let Some(conversion) = Conversion::from_event(event) {
            ledger.conversions.push(conversion);
        } else if let Some(conflict) = Conflict::from_event(event) {
            ledger.conflicts.push(conflict);
        }
    }
    ledger
}

/// Every deification in the whole log, ascending by being.
///
/// Separate from [`ledger`] so the deification arm can bound itself on a permanent count without
/// folding conversions and conflicts over the whole log every tick.
pub fn deifications(state: &WorldState) -> Vec<Deity> {
    state
        .narrative
        .events
        .iter()
        .filter_map(Deity::from_event)
        .collect()
}

/// The being that would found a sect in `region`: the lowest living being standing there.
///
/// The founder must be a real being, because a founding is filed under the region and names the
/// founder in its payload; a region with nobody in it cannot found a faith.
pub fn founder_in(state: &WorldState, region: EntityId) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .find(|being| {
            being.alive
                && state
                    .physical
                    .locations
                    .get(&being.location)
                    .is_some_and(|place| place.region == region)
        })
        .map(|being| being.id)
}

/// The entity a world-wide fact is filed under: the lowest region.
///
/// A dharma turn belongs to the world rather than to one place, but every fact needs an entity to
/// hang from, and [`WorldState::has_entity`] only knows beings, places, regions and the ecology.
/// Filing it under the lowest region makes the subject stable across a replay.
pub fn world_subject(state: &WorldState) -> Option<EntityId> {
    state.physical.regions.keys().next().copied()
}

/// The regions a sect may be founded in, ascending, with the crowd standing there.
pub fn founding_candidates(state: &WorldState, ledger: &ReligionLedger) -> Vec<(EntityId, u32)> {
    if ledger.sects.len() >= MAX_SECTS {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for region in state.physical.regions.keys().copied() {
        let crowd = crowd_in(state, region);
        if crowd == 0 {
            // A region with nobody in it cannot found a faith.
            continue;
        }
        candidates.push((region, crowd));
    }
    candidates.truncate(MAX_SECTS_PER_TICK);
    candidates
}

/// How many living beings stand on the places of `region`.
pub fn crowd_in(state: &WorldState, region: EntityId) -> u32 {
    let places: Vec<EntityId> = state
        .physical
        .locations
        .values()
        .filter(|place| place.region == region)
        .map(|place| place.id)
        .collect();
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive && places.contains(&being.location))
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The sects that may convert a region this tick, ascending.
pub fn conversion_candidates(ledger: &ReligionLedger, day: u32) -> Vec<(u64, EntityId)> {
    let mut candidates = Vec::new();
    for sect in ledger.sects.values() {
        if day < sect.founded_day {
            continue;
        }
        candidates.push((sect.sect_id, sect.region));
        if candidates.len() >= MAX_CONVERSIONS_PER_TICK {
            break;
        }
    }
    candidates
}

/// The conflicting pairs the log implies on `day`, ascending by pair.
///
/// A pair qualifies when the two sects are opposed in alignment, both carry at least
/// [`CONFLICT_MIN_INFLUENCE`] in some region, they are competitive there, and the pair has not
/// already been narrated in this local year.
pub fn conflict_candidates(
    state: &WorldState,
    ledger: &ReligionLedger,
    days_per_year: u32,
    day: u32,
    year: u32,
) -> Vec<Conflict> {
    let mut candidates = Vec::new();
    let sect_ids: Vec<u64> = ledger.sects.keys().copied().collect();
    for (index, a) in sect_ids.iter().enumerate() {
        for b in sect_ids.iter().skip(index + 1) {
            if candidates.len() >= MAX_CONFLICTS_PER_TICK {
                return candidates;
            }
            let (Some(sect_a), Some(sect_b)) =
                (ledger.sects.get(a).copied(), ledger.sects.get(b).copied())
            else {
                continue;
            };
            if !sect_a.alignment.opposes(sect_b.alignment) {
                continue;
            }
            if ledger.conflicted(*a, *b, year) {
                continue;
            }
            for region in state.physical.regions.keys().copied() {
                let influence_a = ledger.region_influence_at(*a, region, days_per_year, day);
                let influence_b = ledger.region_influence_at(*b, region, days_per_year, day);
                let Ok(influence_a) = u8::try_from(influence_a) else {
                    continue;
                };
                let Ok(influence_b) = u8::try_from(influence_b) else {
                    continue;
                };
                if !is_competitive_pair(influence_a, influence_b) {
                    continue;
                }
                candidates.push(Conflict {
                    a: *a,
                    b: *b,
                    region,
                    day,
                    year,
                });
                break;
            }
        }
    }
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
        EntityKind, EventActor, EventEnvelope, EventId, EventSequence, KindId, Payload, SystemId,
        WorldId,
    };

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("test being")
    }

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("test region")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(25)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn closed_set<T, const N: usize>(all: [T; N], code: fn(T) -> u8, back: fn(u8) -> Option<T>)
    where
        T: Copy + std::fmt::Debug + PartialEq,
    {
        for value in all {
            assert_eq!(back(code(value)), Some(value), "a code must round-trip");
        }
        // Codes are dense: every code of every variant, plus one past the end, is covered.
        for code in 0u8..=N as u8 {
            let decoded = back(code);
            if code < N as u8 {
                assert!(decoded.is_some(), "code {code} must decode");
            } else {
                assert!(decoded.is_none(), "code {code} must be refused");
            }
        }
    }

    #[test]
    fn the_alignment_and_dharma_codes_are_dense_and_closed() {
        closed_set(
            [Alignment::Righteous, Alignment::Wicked, Alignment::Neutral],
            Alignment::code,
            Alignment::from_code,
        );
        closed_set(
            [DharmaPhase::Flourishing, DharmaPhase::Declining],
            DharmaPhase::code,
            DharmaPhase::from_code,
        );
        closed_set(
            [
                DharmaSignal::Famine,
                DharmaSignal::Unrest,
                DharmaSignal::Prosperity,
            ],
            DharmaSignal::code,
            DharmaSignal::from_code,
        );
    }

    #[test]
    fn only_opposed_alignments_may_conflict() {
        let all = [Alignment::Righteous, Alignment::Wicked, Alignment::Neutral];
        let mut opposed = Vec::new();
        for a in all {
            for b in all {
                if a.opposes(b) {
                    opposed.push((a, b));
                }
            }
        }
        assert_eq!(
            opposed,
            vec![
                (Alignment::Righteous, Alignment::Wicked),
                (Alignment::Wicked, Alignment::Righteous),
            ],
            "only the righteous/wicked pair is opposed, in both directions"
        );
    }

    #[test]
    fn the_dharma_table_is_exhaustive_and_has_exactly_three_edges() {
        let phases = [DharmaPhase::Flourishing, DharmaPhase::Declining];
        let signals = [
            DharmaSignal::Famine,
            DharmaSignal::Unrest,
            DharmaSignal::Prosperity,
        ];
        let mut legal = Vec::new();
        for from in phases {
            for signal in signals {
                if let Some(to) = dharma_transition(from, signal) {
                    legal.push((from, signal, to));
                }
            }
        }
        assert_eq!(
            legal,
            vec![
                (
                    DharmaPhase::Flourishing,
                    DharmaSignal::Famine,
                    DharmaPhase::Declining
                ),
                (
                    DharmaPhase::Flourishing,
                    DharmaSignal::Unrest,
                    DharmaPhase::Declining
                ),
                (
                    DharmaPhase::Declining,
                    DharmaSignal::Prosperity,
                    DharmaPhase::Flourishing
                ),
            ],
            "the dharma era must turn on exactly three signals"
        );
        for phase in phases {
            for signal in signals {
                if let Some(to) = dharma_transition(phase, signal) {
                    assert_ne!(
                        to, phase,
                        "the table must never return the phase it was given"
                    );
                }
            }
        }
        // The decline is not a trap: the old engine set its flag and never cleared it.
        assert_eq!(
            dharma_transition(DharmaPhase::Declining, DharmaSignal::Prosperity),
            Some(DharmaPhase::Flourishing),
            "a prosperous year must be able to restore the teaching"
        );
    }

    #[test]
    fn the_decay_curve_is_monotone_and_flattens_after_the_newborn_years() {
        let mut previous = 0u16;
        for age in 0..24u32 {
            let decay = decay_per_mille(age);
            assert!(
                (1_000..=2_500).contains(&decay),
                "decay {decay} out of range"
            );
            if age == 0 {
                assert_eq!(decay, 2_500, "a newborn sect bleeds fastest");
            }
            if age > 0 {
                assert!(
                    decay <= previous,
                    "the decay must not rise with age, age {age} gave {decay} after {previous}"
                );
            }
            if age >= SECT_NEWBORN_YEARS {
                assert_eq!(decay, 1_000, "past the newborn years the decay is flat");
            }
            previous = decay;
        }
        // The cumulative decay over eight years is the old curve integrated: well under the
        // founding influence, which is what keeps a young sect alive.
        let points = decay_points(360, 0, 8 * 360);
        assert_eq!(points, 14, "eight years of decay must cost fourteen points");
        assert_eq!(decay_points(360, 100, 100), 0, "no time, no decay");
        assert_eq!(decay_points(360, 200, 100), 0, "a day before the founding");
    }

    #[test]
    fn the_deify_port_matches_the_old_curve() {
        // No carrier, no prestige: the old 0.03.
        assert_eq!(deify_probability_bp(false, 0), 300);
        assert_eq!(deify_probability_bp(true, 0), 3_500);
        // At the prestige threshold the wisdom bonus still starts at zero.
        assert_eq!(deify_probability_bp(true, HIGH_PRESTIGE_WISDOM), 3_500);
        // Thirty points above the threshold is a factor of 1.5.
        assert_eq!(deify_probability_bp(true, 100), 5_250);
        assert_eq!(deify_probability_bp(false, 100), 450);
        // And it is monotone, and it never exceeds certainty.
        let mut previous = 0i64;
        for wisdom in 0..=100u8 {
            let chance = deify_probability_bp(true, wisdom);
            assert!(
                chance >= previous,
                "the chance must not fall as wisdom rises"
            );
            assert!(chance <= 10_000);
            previous = chance;
        }
    }

    #[test]
    fn a_pair_is_competitive_only_when_both_are_large_and_close() {
        assert!(!is_competitive_pair(24, 24), "below the floor");
        assert!(is_competitive_pair(25, 25), "exactly at the floor");
        assert!(is_competitive_pair(25, 30), "close enough");
        assert!(!is_competitive_pair(25, 60), "too far apart");
        assert!(is_competitive_pair(60, 60));
        assert!(!is_competitive_pair(0, 0));
        // Thirty-five percent of the larger is the boundary, inclusive.
        assert!(is_competitive_pair(65, 100));
        assert!(!is_competitive_pair(64, 100));
        assert!(is_competitive_pair(100, 65), "the test is symmetric");
    }

    #[test]
    fn founding_is_easier_in_a_plague_year_and_harder_in_a_devout_world() {
        let calm = founding_chance_bp(false, false, 0);
        let ending = founding_chance_bp(true, false, 0);
        let starving = founding_chance_bp(false, true, 0);
        let both = founding_chance_bp(true, true, 0);
        assert_eq!(calm, BASE_FOUND_BP);
        assert!(ending > calm, "an ending teaching founds faster");
        assert!(starving > calm, "a famine founds faster");
        assert!(both > ending && both > starving, "both boosts stack");
        // Saturation: a world already full of faith founds slowly, but never stops founding.
        let saturated = founding_chance_bp(false, false, TOTAL_INFLUENCE_SATURATION * 2);
        assert!(saturated < calm);
        assert!(saturated >= MIN_FOUND_BP);
    }

    #[test]
    fn conversion_is_capped_and_scales_with_the_crowd() {
        let empty = conversion_chance_bp(false, false, 1);
        let crowded = conversion_chance_bp(false, false, 1_000);
        assert!(crowded > empty, "a crowd converts faster than a hermit");
        assert!(crowded <= MAX_CONVERT_BP, "the cap is honoured");
        assert!(conversion_chance_bp(true, true, 1_000) <= MAX_CONVERT_BP);
        assert!((1..=5).contains(&conversion_gain(0)));
        assert!((1..=5).contains(&conversion_gain(9_999)));
        assert_eq!(conversion_gain(0), 1, "a gain is never zero");
    }

    #[test]
    fn wisdom_follows_energy_and_stays_in_range() {
        assert_eq!(wisdom_of(0), 40);
        assert_eq!(wisdom_of(10_000), 100);
        assert_eq!(wisdom_of(-5), 40, "clamped");
        assert_eq!(wisdom_of(50_000), 100, "clamped");
        let mut previous = 0u8;
        for energy in (0..=10_000).step_by(500) {
            let wisdom = wisdom_of(energy);
            assert!(wisdom >= previous);
            previous = wisdom;
        }
        assert_eq!(
            wisdom_of(5_000),
            HIGH_PRESTIGE_WISDOM,
            "half vigour is exactly the prestige threshold"
        );
    }

    #[test]
    fn a_sect_payload_round_trips_and_refuses_an_impossible_influence() {
        let sect = Sect {
            sect_id: 7,
            founder: being(1),
            region: region(1),
            alignment: Alignment::Wicked,
            influence: 30,
            region_influence: 40,
            founded_day: 12,
        };
        let event = envelope(EVENT_KIND_SECT_FOUNDED, 1, sect.founder, sect.to_payload());
        assert_eq!(Sect::from_event(&event), Some(sect));
        assert!(sect.to_payload().len() <= MAX_SECT_PAYLOAD_LEN);

        let mut too_high = sect.to_payload();
        too_high[41] = MAX_INFLUENCE + 1;
        assert_eq!(
            Sect::from_event(&envelope(
                EVENT_KIND_SECT_FOUNDED,
                2,
                sect.founder,
                too_high
            )),
            None,
            "an out-of-range influence is refused, never clamped"
        );
        let mut wrong_alignment = sect.to_payload();
        wrong_alignment[40] = 9;
        assert_eq!(
            Sect::from_event(&envelope(
                EVENT_KIND_SECT_FOUNDED,
                3,
                sect.founder,
                wrong_alignment
            )),
            None
        );
        let mut short = sect.to_payload();
        short.pop();
        assert_eq!(
            Sect::from_event(&envelope(EVENT_KIND_SECT_FOUNDED, 4, sect.founder, short)),
            None,
            "a truncated payload is refused, never silently accepted"
        );
    }

    #[test]
    fn a_conflict_payload_round_trips_and_refuses_an_unnormalised_pair() {
        let conflict = Conflict {
            a: 1,
            b: 2,
            region: region(1),
            day: 30,
            year: 1,
        };
        let event = envelope(EVENT_KIND_CONFLICT, 1, region(1), conflict.to_payload());
        assert_eq!(Conflict::from_event(&event), Some(conflict));
        assert!(conflict.matches(2, 1, 1), "the match is order-insensitive");
        assert!(!conflict.matches(1, 2, 2), "but the year is not");

        let swapped = Conflict {
            a: 2,
            b: 1,
            ..conflict
        };
        assert_eq!(
            Conflict::from_event(&envelope(
                EVENT_KIND_CONFLICT,
                2,
                region(1),
                swapped.to_payload()
            )),
            None,
            "only the canonical ordering is a record, so one pair cannot have two"
        );
        let same = Conflict { b: 1, ..conflict };
        assert_eq!(
            Conflict::from_event(&envelope(
                EVENT_KIND_CONFLICT,
                3,
                region(1),
                same.to_payload()
            )),
            None,
            "a sect cannot conflict with itself"
        );
    }

    #[test]
    fn a_conversion_of_zero_or_over_the_cap_is_refused() {
        let conversion = Conversion {
            sect_id: 4,
            region: region(1),
            gain: 3,
            day: 9,
        };
        assert_eq!(
            Conversion::from_event(&envelope(
                EVENT_KIND_CONVERSION,
                1,
                region(1),
                conversion.to_payload()
            )),
            Some(conversion)
        );
        let mut zero = conversion.to_payload();
        zero[24] = 0;
        assert_eq!(
            Conversion::from_event(&envelope(EVENT_KIND_CONVERSION, 2, region(1), zero)),
            None,
            "a conversion of nothing is not a fact"
        );
        let mut over = conversion.to_payload();
        over[24] = MAX_INFLUENCE + 1;
        assert_eq!(
            Conversion::from_event(&envelope(EVENT_KIND_CONVERSION, 3, region(1), over)),
            None
        );
    }

    #[test]
    fn a_deification_and_a_dharma_turn_round_trip() {
        let deity = Deity {
            being: being(3),
            sect_id: 2,
            day: 40,
        };
        assert_eq!(
            Deity::from_event(&envelope(
                EVENT_KIND_DEITY_ASCENDED,
                1,
                being(3),
                deity.to_payload()
            )),
            Some(deity)
        );
        let shift = DharmaShift {
            phase: DharmaPhase::Declining,
            day: 700,
        };
        assert_eq!(
            DharmaShift::from_event(&envelope(
                EVENT_KIND_DHARMA,
                2,
                being(3),
                shift.to_payload()
            )),
            Some(shift)
        );
        let mut bad = shift.to_payload();
        bad[0] = 9;
        assert_eq!(
            DharmaShift::from_event(&envelope(EVENT_KIND_DHARMA, 3, being(3), bad)),
            None
        );
    }

    #[test]
    fn a_sect_identifier_is_stable_and_region_specific() {
        assert_eq!(sect_id_for(10, region(1)), sect_id_for(10, region(1)));
        assert_ne!(sect_id_for(10, region(1)), sect_id_for(11, region(1)));
        assert_ne!(sect_id_for(10, region(1)), sect_id_for(10, region(2)));
    }

    fn ledger_of(facts: &[EventEnvelope]) -> ReligionLedger {
        let mut ledger = ReligionLedger::default();
        for event in facts {
            if let Some(sect) = Sect::from_event(event) {
                ledger.sects.insert(sect.sect_id, sect);
            } else if let Some(conversion) = Conversion::from_event(event) {
                ledger.conversions.push(conversion);
            } else if let Some(conflict) = Conflict::from_event(event) {
                ledger.conflicts.push(conflict);
            } else if let Some(shift) = DharmaShift::from_event(event) {
                ledger.dharma = Some(shift);
            }
        }
        ledger
    }

    #[test]
    fn a_sect_grows_with_conversions_decays_with_age_and_saturates() {
        let sect = Sect {
            sect_id: 1,
            founder: being(1),
            region: region(1),
            alignment: Alignment::Righteous,
            influence: 30,
            region_influence: 35,
            founded_day: 0,
        };
        let mut facts = vec![envelope(
            EVENT_KIND_SECT_FOUNDED,
            1,
            sect.founder,
            sect.to_payload(),
        )];
        for (index, day) in [0u32, 360, 720].into_iter().enumerate() {
            let conversion = Conversion {
                sect_id: 1,
                region: region(1),
                gain: 5,
                day,
            };
            facts.push(envelope(
                EVENT_KIND_CONVERSION,
                u32::try_from(index + 2).unwrap(),
                region(1),
                conversion.to_payload(),
            ));
        }
        let ledger = ledger_of(&facts);
        assert_eq!(
            ledger.influence_at(1, 360, 0),
            32,
            "at its founding the sect has its founding influence plus half of the same-day conversion"
        );
        assert_eq!(
            ledger.influence_at(1, 360, 360),
            32,
            "two conversions of five add two world-wide each, and the first year of decay takes two"
        );
        assert_eq!(
            ledger.region_influence_at(1, region(1), 360, 720),
            46,
            "the region holds its founding thirty-five plus three conversions of five minus four points of decay"
        );
        assert!(
            ledger.influence_at(1, 360, 100 * 360) < ledger.influence_at(1, 360, 720),
            "with no new conversions the sect fades"
        );
        assert!(ledger.influence_at(1, 360, 0) <= 100);
        // A sect that saturates stays at the cap rather than overflowing.
        let mut saturated = ledger.clone();
        for _ in 0..40 {
            saturated.conversions.push(Conversion {
                sect_id: 1,
                region: region(1),
                gain: 100,
                day: 0,
            });
        }
        assert_eq!(
            saturated.influence_at(1, 360, 0),
            i64::from(MAX_INFLUENCE),
            "influence saturates at the cap"
        );
        // The belief query reads the region, not the world.
        let belief = ledger.belief_in(region(1), 360, 720);
        assert_eq!(belief, vec![(1, 46)]);
        assert!(ledger.belief_in(region(2), 360, 720).is_empty());
    }

    #[test]
    fn a_conflict_is_remembered_for_its_year_only() {
        let conflict = Conflict {
            a: 1,
            b: 2,
            region: region(1),
            day: 5,
            year: 3,
        };
        let ledger = ledger_of(&[envelope(
            EVENT_KIND_CONFLICT,
            1,
            region(1),
            conflict.to_payload(),
        )]);
        assert!(ledger.conflicted(1, 2, 3));
        assert!(
            ledger.conflicted(2, 1, 3),
            "either argument order asks the same question"
        );
        assert!(
            !ledger.conflicted(1, 2, 4),
            "a new year may narrate the same rivalry again"
        );
        assert!(!ledger.conflicted(1, 3, 3));
        assert_eq!(ledger.conflicts_in(3), vec![conflict]);
        assert!(ledger.conflicts_in(4).is_empty());
    }

    #[test]
    fn the_dharma_phase_folds_and_defaults_to_flourishing() {
        let mut ledger = ReligionLedger::default();
        assert_eq!(ledger.phase(), DharmaPhase::Flourishing);
        let shift = DharmaShift {
            phase: DharmaPhase::Declining,
            day: 5,
        };
        ledger.dharma = Some(shift);
        assert_eq!(ledger.phase(), DharmaPhase::Declining);
    }

    /// A world with one region, one town and one living being standing in it: the smallest
    /// state in which `founding_candidates` has anything to offer.
    fn world_with_one_crowded_region() -> WorldState {
        use crate::state::{Being, Location, Physical, Region};
        use world_domain::{BasisPoints, Grams};

        let mut state = WorldState::default();
        let region_id = region(1);
        let place_id = EntityId::from_parts(EntityKind::Location, 1).expect("test place");
        let being_id = being(1);
        state.physical = Physical {
            primary_planet: None,
            regions: BTreeMap::from([(
                region_id,
                Region {
                    id: region_id,
                    name: "north".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000_000),
                    x: 0,
                    y: 0,
                },
            )]),
            locations: BTreeMap::from([(
                place_id,
                Location {
                    id: place_id,
                    region: region_id,
                    name: "town".to_owned(),
                    food_stock: Grams::new(1_000),
                    food_capacity: Grams::new(1_000_000),
                    regen_per_tick: Grams::ZERO,
                },
            )]),
        };
        state.society.beings.insert(
            being_id,
            Being {
                id: being_id,
                name: "founder".to_owned(),
                location: place_id,
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
        state
    }

    /// The cap is enforced where the answer is given, not only where the log is read back.
    ///
    /// The integration test drives real ticks and asserts the map never overruns the cap; a
    /// founding is a low-probability roll, so twelve years of runs never reach the ceiling and
    /// that assertion stays green even with the ceiling widened fourfold. This test pins the
    /// query itself: a full pantheon offers no candidate, and one seat below the cap offers
    /// exactly the crowded region.
    #[test]
    fn the_sect_ceiling_is_enforced_at_the_candidate_query() {
        let state = world_with_one_crowded_region();
        let mut ledger = ReligionLedger::default();
        for sect_id in 1..=u64::try_from(MAX_SECTS).expect("a small cap") {
            ledger.sects.insert(
                sect_id,
                Sect {
                    sect_id,
                    founder: being(100 + u128::from(sect_id)),
                    region: region(1),
                    alignment: Alignment::Righteous,
                    influence: 30,
                    region_influence: 30,
                    founded_day: 0,
                },
            );
        }
        assert_eq!(ledger.sects.len(), MAX_SECTS);
        assert!(
            founding_candidates(&state, &ledger).is_empty(),
            "a world already holding {MAX_SECTS} sects must not found another"
        );
        assert_eq!(crowd_in(&state, region(1)), 1, "the region is not empty");
        ledger.sects.remove(&1);
        assert_eq!(
            founding_candidates(&state, &ledger).len(),
            1,
            "one seat below the cap, the crowded region is a candidate"
        );
    }
}
