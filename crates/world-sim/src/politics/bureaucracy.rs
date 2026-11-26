//! Bureaucracy: offices, examinations, reviews, corruption and party strife (CAP-065).
//!
//! This is the ledger behind [`crate::systems::bureaucracy_system`]. An office is a **fact**, not
//! a [`crate::state::WorldState`] field: the state carries no `rank`, no `office` and no
//! `loyalty`, and adding one would move [`world_domain::SchemaVersion`]. "Who holds which grade
//! today" is therefore a fold over the appointment and removal records, and a replay reaches the
//! same answer.
//!
//! # The old table, and the four substitutions
//!
//! The old court had nine grades (`GRADE_MAX = 9`), entered at the bottom by an examination every
//! third year, moved one grade a year by a review of the top and bottom fifth, and drained by
//! embezzlement. The port keeps the grade axis, the examination interval, the review shares and
//! the corruption roll. It documents — rather than hides — what it could not keep:
//!
//! * **Age has no field.** The old engine examined candidates aged eighteen to thirty-five and
//!   seated nobody before thirty. [`crate::state::Being`] has hunger, energy, a place and a name,
//!   so candidacy is vigour plus "holds no office", and the age window is **not** modelled. This
//!   is a semantic downgrade: two candidates with equal vigour are indistinguishable.
//! * **Literacy has no field.** Scholarship is sustained vigour, reusing
//!   [`crate::life::EDUCATION_MIN_ENERGY_BP`], the same proxy the life-cycle layer uses.
//! * **Power has no field.** The old `faction.power -= 10` on party strife has nothing to write.
//!   Strife is filed as a fact and its effect is left to whoever derives standing — here the
//!   census ([`crate::politics::power_score`]) — so the port cannot pretend a penalty landed.
//! * **Rank within a grade** (`RANK_MAX = 18`) is dropped: it was a sorting detail no rule could
//!   observe in a fold.
//!
//! # The property the capability is judged on
//!
//! "科举、任免、考核都有确定规则" — each is a closed table over the grade axis and each record
//! carries the day it happened, so an auditor can replay the rule without knowing the calendar.
//! [`promote`] and [`demote`] are total over `GRADE_MIN..=GRADE_MAX`, and every transition is a
//! fact rather than a mutation of a hidden counter.

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, Tick};

use crate::politics::{
    GRADE_MAX, GRADE_MIN, LEDGER_WINDOW_YEARS, event_matches, faction_at, half, id_at, word, word4,
};
use crate::state::WorldState;

/// Fact kind: a being was appointed to a grade.
pub const EVENT_KIND_APPOINTMENT: &str = "politics.appointment";
/// Fact kind: a being lost an office.
pub const EVENT_KIND_REMOVAL: &str = "politics.removal";
/// Fact kind: a being sat an examination and scored.
pub const EVENT_KIND_EXAM: &str = "politics.exam";
/// Fact kind: an official's annual review moved them.
pub const EVENT_KIND_REVIEW: &str = "politics.review";
/// Fact kind: an official took public money.
pub const EVENT_KIND_CORRUPTION: &str = "politics.corruption";
/// Fact kind: party strife inside a faction.
pub const EVENT_KIND_FACTIONALISM: &str = "politics.factionalism";

/// The local years between two examinations: the old engine examined every third year.
pub const EXAM_INTERVAL_YEARS: u32 = 3;

/// The share of ranked examinees that gets seated, in per-mille.
pub const EXAM_TOP_PER_MILLE: u16 = 100;

/// The share of officials an annual review promotes, in per-mille.
pub const REVIEW_TOP_PER_MILLE: u16 = 200;

/// The share of officials an annual review demotes, in per-mille.
pub const REVIEW_BOTTOM_PER_MILLE: u16 = 200;

/// The yearly chance an official takes public money, in basis points.
pub const CORRUPTION_PROBABILITY_BP: i64 = 3_000;

/// The share of embezzlements that is discovered, in basis points.
pub const CORRUPTION_CAUGHT_BP: i64 = 1_000;

/// The least one embezzlement moves, in treasury minor units.
pub const CORRUPTION_MIN_AMOUNT: i64 = 10;

/// The most one embezzlement moves, in treasury minor units.
pub const CORRUPTION_MAX_AMOUNT: i64 = 50;

/// The yearly chance of party strife inside one faction, in basis points.
pub const FACTIONALISM_PROBABILITY_BP: i64 = 3_000;

/// How many factions must exist before party strife is possible at all.
pub const FACTIONALISM_MIN_FACTIONS: usize = 4;

/// The most officials the bureaucracy holds at once.
pub const MAX_OFFICIALS: usize = 500;

/// The most examination records one fold keeps.
pub const MAX_EXAM_HISTORY: usize = 100;

/// The most records one fold keeps per flow kind (examinations, reviews, embezzlements, strife).
pub const MAX_RECORDS_PER_KIND: usize = 4_096;

/// Examinations written per tick at most.
pub const MAX_EXAMS_PER_TICK: usize = 4;

/// Appointments written per tick at most.
pub const MAX_APPOINTMENTS_PER_TICK: usize = 4;

/// Removals written per tick at most.
pub const MAX_REMOVALS_PER_TICK: usize = 2;

/// Reviews written per tick at most.
pub const MAX_REVIEWS_PER_TICK: usize = 4;

/// Embezzlements written per tick at most.
pub const MAX_CORRUPTION_PER_TICK: usize = 2;

/// Party-strife records written per tick at most.
pub const MAX_FACTIONALISM_PER_TICK: usize = 1;

/// Payload length of an appointment.
pub const APPOINTMENT_LEN: usize = 16 + 1 + 1 + 4;
/// Payload length of a removal.
pub const REMOVAL_LEN: usize = 16 + 1 + 4;
/// Payload length of an examination.
pub const EXAM_LEN: usize = 16 + 1 + 2 + 4;
/// Payload length of a review.
pub const REVIEW_LEN: usize = 16 + 1 + 1 + 4;
/// Payload length of an embezzlement.
pub const CORRUPTION_LEN: usize = 16 + 8 + 1 + 4;
/// Payload length of a party-strife record.
pub const FACTIONALISM_LEN: usize = 16 + 2 + 4;
/// Payload length of a fact holding one identifier and one day.
pub const ID_DAY_LEN: usize = 16 + 4;

/// Which ladder an office belongs to.
///
/// The old world had two: a court (`皇帝` down to `衙役`) and a sect (`掌门` down to `杂役`). The
/// grade axis is shared, so the path is a one-byte tag rather than a second table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OfficePath {
    /// The imperial court.
    Court,
    /// A sect's internal hierarchy.
    Cultivation,
}

impl OfficePath {
    /// Every variant, in code order.
    pub const ALL: [Self; 2] = [Self::Court, Self::Cultivation];

    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Court => 0,
            Self::Cultivation => 1,
        }
    }

    /// Decode a byte code, or `None` outside the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Court),
            1 => Some(Self::Cultivation),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Court => "court",
            Self::Cultivation => "cultivation",
        }
    }
}

/// Why an office was lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RemovalCause {
    /// The annual review demoted past the last grade.
    Demoted,
    /// The being died.
    Died,
    /// The law layer recorded a conviction.
    Convicted,
    /// The being resigned.
    Resigned,
    /// The dynastic cycle swept the office away.
    Dynasty,
}

impl RemovalCause {
    /// Every variant, in code order.
    pub const ALL: [Self; 5] = [
        Self::Demoted,
        Self::Died,
        Self::Convicted,
        Self::Resigned,
        Self::Dynasty,
    ];

    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Demoted => 0,
            Self::Died => 1,
            Self::Convicted => 2,
            Self::Resigned => 3,
            Self::Dynasty => 4,
        }
    }

    /// Decode a byte code, or `None` outside the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Demoted),
            1 => Some(Self::Died),
            2 => Some(Self::Convicted),
            3 => Some(Self::Resigned),
            4 => Some(Self::Dynasty),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Demoted => "demoted",
            Self::Died => "died",
            Self::Convicted => "convicted",
            Self::Resigned => "resigned",
            Self::Dynasty => "dynasty",
        }
    }
}

/// One appointment: `being` holds `grade` on `path` from `day` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Appointment {
    /// The office holder.
    pub being: EntityId,
    /// The grade; grade one is the highest office.
    pub grade: u8,
    /// Which ladder.
    pub path: OfficePath,
    /// The local day of the appointment.
    pub day: u32,
}

impl Appointment {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(APPOINTMENT_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.grade);
        payload.push(self.path.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an appointment, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_APPOINTMENT, APPOINTMENT_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let grade = payload[16];
        if !(GRADE_MIN..=GRADE_MAX).contains(&grade) {
            return None;
        }
        let being = id_at(payload, 0)?;
        if being.kind() != EntityKind::Being {
            return None;
        }
        Some(Self {
            being,
            grade,
            path: OfficePath::from_code(payload[17])?,
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

/// One removal: `being` lost an office on `day` for `cause`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Removal {
    /// The former office holder.
    pub being: EntityId,
    /// Why the office was lost.
    pub cause: RemovalCause,
    /// The local day of the removal.
    pub day: u32,
}

impl Removal {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REMOVAL_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.cause.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a removal, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_REMOVAL, REMOVAL_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        Some(Self {
            being: id_at(payload, 0)?,
            cause: RemovalCause::from_code(payload[16])?,
            day: u32::from_le_bytes(word4(payload, 17)),
        })
    }
}

/// One examination: `being` scored `score` per-mille and was seated at `grade`, or not at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Exam {
    /// The examinee.
    pub being: EntityId,
    /// The grade they were seated at; zero means "failed".
    pub grade: u8,
    /// The score, `0..=1_000` per-mille.
    pub score: u16,
    /// The local day of the examination.
    pub day: u32,
}

impl Exam {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXAM_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.grade);
        payload.extend_from_slice(&self.score.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an examination, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_EXAM, EXAM_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let grade = payload[16];
        if grade != 0 && !(GRADE_MIN..=GRADE_MAX).contains(&grade) {
            return None;
        }
        let score = u16::from_le_bytes(half(payload, 17));
        if score > 1_000 {
            return None;
        }
        Some(Self {
            being: id_at(payload, 0)?,
            grade,
            score,
            day: u32::from_le_bytes(word4(payload, 19)),
        })
    }

    /// Whether the examination seated the being.
    pub const fn seated(&self) -> bool {
        self.grade != 0
    }
}

/// One annual review: `being` moved from `before` to `after` on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Review {
    /// The reviewed official.
    pub being: EntityId,
    /// The grade held before the review.
    pub before: u8,
    /// The grade held after it; equal to `before` when nothing moved.
    pub after: u8,
    /// The local day of the review.
    pub day: u32,
}

impl Review {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REVIEW_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.before);
        payload.push(self.after);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a review, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_REVIEW, REVIEW_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let before = payload[16];
        let after = payload[17];
        if !(GRADE_MIN..=GRADE_MAX).contains(&before) || !(GRADE_MIN..=GRADE_MAX).contains(&after) {
            return None;
        }
        Some(Self {
            being: id_at(payload, 0)?,
            before,
            after,
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }

    /// Whether the review left the official where they were.
    pub const fn unchanged(&self) -> bool {
        self.before == self.after
    }
}

/// One embezzlement: `being` moved `amount` out of the treasury on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Corruption {
    /// The official who took the money.
    pub being: EntityId,
    /// How much left the treasury, in minor units.
    pub amount: i64,
    /// Whether it was discovered.
    pub caught: bool,
    /// The local day it happened.
    pub day: u32,
}

impl Corruption {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CORRUPTION_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.amount.to_le_bytes());
        payload.push(u8::from(self.caught));
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an embezzlement, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_CORRUPTION, CORRUPTION_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let amount = i64::from_le_bytes(word(payload, 16));
        // JOB-0120：这里按**旧常量**校验，而不是读 `WorldRules`。规则只管系统此刻取多少
        // 金额，事件线的载荷格式（十到五十）属于已经落盘的历史记录，改了它旧存档就读不回来。
        if !(CORRUPTION_MIN_AMOUNT..=CORRUPTION_MAX_AMOUNT).contains(&amount) {
            return None;
        }
        let caught = match payload[24] {
            0 => false,
            1 => true,
            _ => return None,
        };
        Some(Self {
            being: id_at(payload, 0)?,
            amount,
            caught,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// One party-strife record: `faction` suffered a purge on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Factionalism {
    /// The faction the strife happened in.
    pub faction: EntityId,
    /// How many of its members were swept out.
    pub casualties: u16,
    /// The local day of the strife.
    pub day: u32,
}

impl Factionalism {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(FACTIONALISM_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.extend_from_slice(&self.casualties.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a strife record, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_FACTIONALISM, FACTIONALISM_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        Some(Self {
            faction: faction_at(payload, 0)?,
            casualties: u16::from_le_bytes(half(payload, 16)),
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

/// One being holding no office any more, filed under the being.
///
/// This is the record the dynasty layer writes when it sweeps a court away; it carries no cause
/// of its own because [`Removal`] already does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dismissal {
    /// The former office holder.
    pub being: EntityId,
    /// The local day of the dismissal.
    pub day: u32,
}

impl Dismissal {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ID_DAY_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a dismissal, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope, kind: &str) -> Option<Self> {
        if !event_matches(event, kind, ID_DAY_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        Some(Self {
            being: id_at(payload, 0)?,
            day: u32::from_le_bytes(word4(payload, 16)),
        })
    }
}

/// The grade one step better than `grade`, or `None` at the top.
///
/// Grade one is the highest office, so promotion is a subtraction. The function is total over
/// `GRADE_MIN..=GRADE_MAX` and is the only place the direction is expressed.
pub const fn promote(grade: u8) -> Option<u8> {
    if grade > GRADE_MIN {
        Some(grade - 1)
    } else {
        None
    }
}

/// The grade one step worse than `grade`, or `None` at the bottom.
pub const fn demote(grade: u8) -> Option<u8> {
    if grade < GRADE_MAX {
        Some(grade + 1)
    } else {
        None
    }
}

/// Whether a being is a scholar today: alive, and at least the schooling vigour floor.
///
/// This substitutes for the old engine's literacy field; see the module docs.
pub fn candidate_is_scholar(state: &WorldState, being: EntityId) -> bool {
    let Some(entry) = state.society.beings.get(&being) else {
        return false;
    };
    entry.alive && i64::from(entry.energy.get()) >= crate::life::EDUCATION_MIN_ENERGY_BP
}

/// The examination score a being would earn today, `0..=1_000` per-mille.
///
/// Vigour is the only measurable input the state carries, so the score is vigour normalised onto
/// the per-mille scale. A pure function of the state, which is what makes a replayed examination
/// produce the same grade.
pub fn exam_score(state: &WorldState, being: EntityId) -> Option<u16> {
    let entry = state.society.beings.get(&being)?;
    if !entry.alive {
        return None;
    }
    let vigour = i64::from(entry.energy.get().clamp(0, 10_000));
    Some(u16::try_from(vigour / 10).unwrap_or(0))
}

/// How many of `ranked` candidates an examination seats.
///
/// At least one when there is anyone worth seating: a rule that can seat nobody silently
/// disables the capability on a small world.
pub fn seats_for(ranked: usize) -> usize {
    let seats = ranked.saturating_mul(usize::from(EXAM_TOP_PER_MILLE)) / 1_000;
    if seats == 0 && ranked > 0 { 1 } else { seats }
}

/// How many officials an annual review promotes.
pub fn promotions_for(officials: usize) -> usize {
    officials.saturating_mul(usize::from(REVIEW_TOP_PER_MILLE)) / 1_000
}

/// How many officials an annual review demotes.
///
/// Demotions never overlap the promotions on a small court: one official reviewed twice would
/// make the record contradict itself.
pub fn demotions_for(officials: usize) -> usize {
    let share = officials.saturating_mul(usize::from(REVIEW_BOTTOM_PER_MILLE)) / 1_000;
    share.min(officials.saturating_sub(promotions_for(officials)))
}

/// Whether the local year `year` holds an examination.
pub fn is_exam_year(year: u32) -> bool {
    year.is_multiple_of(EXAM_INTERVAL_YEARS)
}

/// The ledger folded from the committed log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BureaucracyLedger {
    /// The office each serving being holds.
    pub offices: BTreeMap<EntityId, Appointment>,
    /// Every removal in committed order.
    pub removals: Vec<Removal>,
    /// Every examination in committed order.
    pub exams: Vec<Exam>,
    /// Every review in committed order.
    pub reviews: Vec<Review>,
    /// Every embezzlement in committed order.
    pub corruption: Vec<Corruption>,
    /// Every party-strife record in committed order.
    pub factionalism: Vec<Factionalism>,
}

impl BureaucracyLedger {
    /// The office `being` holds, if any.
    pub fn office_of(&self, being: EntityId) -> Option<Appointment> {
        self.offices.get(&being).copied()
    }

    /// The grade `being` holds, if any.
    pub fn grade_of(&self, being: EntityId) -> Option<u8> {
        self.offices
            .get(&being)
            .map(|appointment| appointment.grade)
    }

    /// Whether `being` holds an office.
    pub fn is_official(&self, being: EntityId) -> bool {
        self.offices.contains_key(&being)
    }

    /// Every office holder, ascending by identifier.
    pub fn officials(&self) -> Vec<EntityId> {
        self.offices.keys().copied().collect()
    }

    /// How many officials serve.
    pub fn official_count(&self) -> usize {
        self.offices.len()
    }

    /// Whether `being` already sat an examination in the local year starting at `year_start_day`.
    pub fn examined_this_year(
        &self,
        being: EntityId,
        year_start_day: u32,
        days_per_year: u32,
    ) -> bool {
        self.exams.iter().any(|exam| {
            exam.being == being
                && exam.day >= year_start_day
                && exam.day < year_start_day.saturating_add(days_per_year)
        })
    }

    /// Whether `being` was already reviewed in the local year starting at `year_start_day`.
    pub fn reviewed_this_year(
        &self,
        being: EntityId,
        year_start_day: u32,
        days_per_year: u32,
    ) -> bool {
        self.reviews.iter().any(|review| {
            review.being == being
                && review.day >= year_start_day
                && review.day < year_start_day.saturating_add(days_per_year)
        })
    }

    /// Every embezzlement in the local year starting at `year_start_day`.
    pub fn corruption_in(&self, year_start_day: u32, days_per_year: u32) -> Vec<Corruption> {
        self.corruption
            .iter()
            .copied()
            .filter(|fact| {
                fact.day >= year_start_day
                    && fact.day < year_start_day.saturating_add(days_per_year)
            })
            .collect()
    }

    /// The money embezzled in the local year starting at `year_start_day`.
    pub fn embezzled_in(&self, year_start_day: u32, days_per_year: u32) -> i64 {
        self.corruption_in(year_start_day, days_per_year)
            .iter()
            .map(|fact| fact.amount)
            .sum()
    }

    /// Every party-strife record in the local year starting at `year_start_day`.
    pub fn factionalism_in(&self, year_start_day: u32, days_per_year: u32) -> Vec<Factionalism> {
        self.factionalism
            .iter()
            .copied()
            .filter(|fact| {
                fact.day >= year_start_day
                    && fact.day < year_start_day.saturating_add(days_per_year)
            })
            .collect()
    }

    /// Whether `faction` already suffered strife in that local year.
    pub fn factionalism_in_year(
        &self,
        faction: EntityId,
        year_start_day: u32,
        days_per_year: u32,
    ) -> bool {
        self.factionalism_in(year_start_day, days_per_year)
            .iter()
            .any(|fact| fact.faction == faction)
    }

    /// Whether `being` already left office.
    pub fn removed(&self, being: EntityId) -> bool {
        self.removals.iter().any(|removal| removal.being == being)
    }
}

/// The fact kind of an appointment.
///
/// # Errors
///
/// See [`EVENT_KIND_APPOINTMENT`](EVENT_KIND_APPOINTMENT).
pub fn appointment_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_APPOINTMENT)
}

/// The fact kind of a removal.
///
/// # Errors
///
/// See [`EVENT_KIND_REMOVAL`](EVENT_KIND_REMOVAL).
pub fn removal_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_REMOVAL)
}

/// The fact kind of an examination.
///
/// # Errors
///
/// See [`EVENT_KIND_EXAM`](EVENT_KIND_EXAM).
pub fn exam_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_EXAM)
}

/// The fact kind of a review.
///
/// # Errors
///
/// See [`EVENT_KIND_REVIEW`](EVENT_KIND_REVIEW).
pub fn review_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_REVIEW)
}

/// The fact kind of an act of corruption.
///
/// # Errors
///
/// See [`EVENT_KIND_CORRUPTION`](EVENT_KIND_CORRUPTION).
pub fn corruption_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CORRUPTION)
}

/// The fact kind of party strife.
///
/// # Errors
///
/// See [`EVENT_KIND_FACTIONALISM`](EVENT_KIND_FACTIONALISM).
pub fn factionalism_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_FACTIONALISM)
}
/// Fold the bureaucracy ledger from `state`'s committed log.
///
/// Appointments and removals are permanent and are read for the whole log. Examinations, reviews,
/// embezzlements and strife are flow facts read only inside [`LEDGER_WINDOW_YEARS`] of `now`, and
/// each list keeps at most [`MAX_RECORDS_PER_KIND`] of the newest records, so a long world cannot
/// grow the fold without bound.
pub fn ledger(state: &WorldState, now: Tick) -> BureaucracyLedger {
    let days_per_year = crate::culture::days_per_year(state);
    let day_now = crate::culture::day_of(state, now);
    let window = u32::try_from(LEDGER_WINDOW_YEARS)
        .unwrap_or(u32::MAX)
        .saturating_mul(u32::try_from(days_per_year).unwrap_or(u32::MAX));
    let window_start = day_now.saturating_sub(window);

    let mut folded = BureaucracyLedger::default();
    for event in &state.narrative.events {
        match event.kind().as_str() {
            EVENT_KIND_APPOINTMENT => {
                if let Some(appointment) = Appointment::from_event(event) {
                    folded.offices.insert(appointment.being, appointment);
                }
            }
            EVENT_KIND_REMOVAL => {
                if let Some(removal) = Removal::from_event(event) {
                    // A removal only lands when an appointment of that being was seen first; the
                    // log is read in commit order, so this cannot disagree with the office map.
                    if folded.offices.remove(&removal.being).is_some() {
                        folded.removals.push(removal);
                    }
                }
            }
            EVENT_KIND_EXAM => {
                if let Some(exam) = Exam::from_event(event)
                    && exam.day >= window_start
                {
                    folded.exams.push(exam);
                }
            }
            EVENT_KIND_REVIEW => {
                if let Some(review) = Review::from_event(event)
                    && review.day >= window_start
                {
                    folded.reviews.push(review);
                }
            }
            EVENT_KIND_CORRUPTION => {
                if let Some(fact) = Corruption::from_event(event)
                    && fact.day >= window_start
                {
                    folded.corruption.push(fact);
                }
            }
            EVENT_KIND_FACTIONALISM => {
                if let Some(fact) = Factionalism::from_event(event)
                    && fact.day >= window_start
                {
                    folded.factionalism.push(fact);
                }
            }
            _ => {}
        }
    }
    trim_to_newest(&mut folded.exams);
    trim_to_newest(&mut folded.reviews);
    trim_to_newest(&mut folded.corruption);
    trim_to_newest(&mut folded.factionalism);
    folded
}

/// Keep only the newest [`MAX_RECORDS_PER_KIND`] records of `list`.
fn trim_to_newest<T>(list: &mut Vec<T>) {
    let excess = list.len().saturating_sub(MAX_RECORDS_PER_KIND);
    if excess > 0 {
        list.drain(..excess);
    }
}

/// Resolve a fact kind name, or explain why it is not one.
pub fn kind_name(kind: &str) -> Result<&str, String> {
    if kind.contains('.') && !kind.starts_with('.') && !kind.ends_with('.') {
        Ok(kind)
    } else {
        Err(format!("`{kind}` is not a dotted fact kind"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grade_ladders_are_consistent() {
        assert_eq!(GRADE_MIN, 1);
        assert_eq!(GRADE_MAX, 9);
        assert_eq!(promote(2), Some(1));
        assert_eq!(demote(1), Some(2));
    }

    #[test]
    fn the_top_and_bottom_are_walled() {
        assert_eq!(promote(GRADE_MIN), None);
        assert_eq!(demote(GRADE_MAX), None);
        assert_eq!(promote(GRADE_MAX), Some(GRADE_MAX - 1));
        assert_eq!(demote(GRADE_MIN), Some(GRADE_MIN + 1));
    }

    #[test]
    fn the_payload_round_trips_are_byte_identical() {
        let being = EntityId::from_parts(EntityKind::Being, 7).expect("being");
        let appointment = Appointment {
            being,
            grade: 3,
            path: OfficePath::Court,
            day: 12,
        };
        let payload = appointment.to_payload();
        assert_eq!(payload.len(), APPOINTMENT_LEN);
        let back =
            Appointment::from_event(&envelope(EVENT_KIND_APPOINTMENT, &payload)).expect("decode");
        assert_eq!(back, appointment);
    }

    fn envelope(kind: &str, payload: &[u8]) -> EventEnvelope {
        use world_domain::{EventActor, EventId, EventSequence, KindId, Payload, Tick, WorldId};
        EventEnvelope::new(
            EventId::new("evt_1").expect("id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(3),
            EventSequence::new(1),
            KindId::new(kind).expect("kind"),
            EventActor::System(crate::systems::bureaucracy_system::SYSTEM_ID),
            EntityId::from_parts(EntityKind::Being, 7).expect("being"),
            Payload::new(payload.to_vec()),
            None,
        )
    }

    #[test]
    fn a_seated_examination_and_a_failed_one_are_distinguishable() {
        let seated = Exam {
            being: EntityId::from_parts(EntityKind::Being, 2).expect("being"),
            grade: 9,
            score: 812,
            day: 3,
        };
        assert!(seated.seated());
        let failed = Exam { grade: 0, ..seated };
        assert!(!failed.seated());
        let payload = failed.to_payload();
        assert_eq!(
            Exam::from_event(&envelope(EVENT_KIND_EXAM, &payload)),
            Some(failed)
        );
    }

    #[test]
    fn an_out_of_range_value_is_refused_rather_than_clamped() {
        let mut payload = Exam::from_event(&envelope(
            EVENT_KIND_EXAM,
            &Exam {
                being: EntityId::from_parts(EntityKind::Being, 1).expect("being"),
                grade: 9,
                score: 900,
                day: 1,
            }
            .to_payload(),
        ))
        .expect("decode")
        .to_payload();
        payload[17..19].copy_from_slice(&1_001u16.to_le_bytes());
        assert_eq!(
            Exam::from_event(&envelope(EVENT_KIND_EXAM, &payload)),
            None,
            "a score above one thousand is not a score"
        );
    }

    #[test]
    fn the_exam_seats_at_least_one_but_never_nobody() {
        assert_eq!(seats_for(0), 0);
        assert_eq!(seats_for(1), 1);
        assert_eq!(seats_for(5), 1);
        assert_eq!(seats_for(10), 1);
        assert_eq!(seats_for(1_000), 100);
        assert_eq!(seats_for(2_000), 200);
    }

    #[test]
    fn the_review_shares_cannot_overlap() {
        for officials in 0..=400usize {
            let promoted = promotions_for(officials);
            let demoted = demotions_for(officials);
            assert!(
                promoted + demoted <= officials,
                "{officials} officials cannot promote {promoted} and demote {demoted}"
            );
        }
    }

    #[test]
    fn every_third_year_is_an_examination_year() {
        assert!(is_exam_year(0));
        assert!(is_exam_year(3));
        assert!(is_exam_year(6));
        assert!(!is_exam_year(1));
        assert!(!is_exam_year(2));
    }

    #[test]
    fn the_kind_names_are_dotted() {
        for kind in [
            EVENT_KIND_APPOINTMENT,
            EVENT_KIND_REMOVAL,
            EVENT_KIND_EXAM,
            EVENT_KIND_REVIEW,
            EVENT_KIND_CORRUPTION,
            EVENT_KIND_FACTIONALISM,
        ] {
            assert_eq!(kind_name(kind), Ok(kind));
        }
        assert!(kind_name("appointment").is_err());
        assert!(kind_name(".appointment").is_err());
        assert!(kind_name("appointment.").is_err());
    }

    #[test]
    fn the_trim_keeps_the_newest_records() {
        let mut list: Vec<u32> = (0..(MAX_RECORDS_PER_KIND + 10))
            .map(|value| u32::try_from(value).expect("value"))
            .collect();
        trim_to_newest(&mut list);
        assert_eq!(list.len(), MAX_RECORDS_PER_KIND);
        assert_eq!(list.first(), Some(&10));
        assert_eq!(
            list.last(),
            Some(&u32::try_from(MAX_RECORDS_PER_KIND + 9).expect("last"))
        );
    }
}
