//! Life-cycle facts: education, psychology, medical care and death cascades (CAP-053).
//!
//! # What this module is, and what it is not
//!
//! This is the fact layer behind [`crate::systems::life_cycle_system`]. There is no
//! `education`, `trauma`, `illness` or `health` field in [`crate::state::WorldState`], and
//! adding one would change the postcard layout of every snapshot and force the kernel
//! vectors and the golden worlds to be regenerated. Instead, every life-cycle fact is an
//! event in [`crate::state::Narrative`], exactly the way [`crate::law`] records a verdict and
//! [`crate::information`] records a message. The state schema stays at version 5, and both
//! capabilities remain replayable and auditable: the log *is* the record.
//!
//! The module owns the payload codecs, the numeric rules ported from the old TypeScript
//! engines (`life/EducationEngine.ts`, `life/PsychologyEngine.ts`, `life/medicalLogic.ts`,
//! `life/DeathCascadeEngine.ts`) and the [`LifeLedger`] that reads the facts back. It owns no
//! scheduling and no [`crate::change::ChangeSet`]; that is the system's job.
//!
//! # The chain these facts describe
//!
//! One tick can only ever record a link, never a jump: a death is recorded by
//! [`crate::systems::needs_system`] as `being.died`; the cascade here reads that fact and
//! records bereavement, a bereaved being may then carry a trauma, a being that carries a
//! trauma or is exhausted is in low mood, a being in low mood may fall ill, and an ill being
//! may be treated. That gives CAP-053's "lifecycle monotone" a checkable meaning:
//!
//! * education is a **ladder**: a being's ladder value never decreases, and at most one
//!   attempt is recorded per school window;
//! * a trauma or an illness is **opened once and closed once**, and a close always follows its
//!   open;
//! * death is **terminal**: no fact in this module resurrects anybody, and a cascade fact is
//!   only ever written for a being that already has a `being.died` fact;
//! * a medical record **chains**: every visit names the patient's previous visit, the chain is
//!   acyclic and strictly ordered in time, so "医疗记录可追溯" is a walk over the log.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Beings are visited in
//! [`std::collections::BTreeMap`] order, facts are visited in ascending
//! [`world_domain::EventSequence`] order, every cap is a `const`, and all draws come from a
//! [`crate::system::RngScope`] stream keyed by `(world seed, system id, being, purpose, tick)`
//! — never from an ambient random source.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EventActor, KindId, Tick};

use crate::state::WorldState;

/// Fact kind: a being attended a school window. Payload: [`EducationRecord`].
pub const EVENT_KIND_EDUCATION: &str = "life.education";
/// Fact kind: a trauma opened. Payload: [`Trauma`].
pub const EVENT_KIND_TRAUMA: &str = "life.trauma";
/// Fact kind: a trauma closed. Payload: [`Recovery`].
pub const EVENT_KIND_TRAUMA_RECOVERED: &str = "life.trauma_recovered";
/// Fact kind: an illness opened. Payload: [`Illness`].
pub const EVENT_KIND_ILLNESS: &str = "life.illness";
/// Fact kind: an illness closed. Payload: [`Recovery`].
pub const EVENT_KIND_ILLNESS_HEALED: &str = "life.illness_healed";
/// Fact kind: a medical visit. Payload: [`MedicalVisit`].
pub const EVENT_KIND_MEDICAL: &str = "life.medical";
/// Fact kind: a death cascade. Payload: [`Cascade`].
pub const EVENT_KIND_CASCADE: &str = "life.cascade";

/// The `being.died` fact this module reacts to (published by the needs system).
pub const EVENT_KIND_DEATH: &str = "being.died";

/// Local days per school window: one local year, so a being is schooled at most once a year.
pub const DAYS_PER_SCHOOL_WINDOW: u32 = 360;

/// Local days per season, the window a season-scoped judgement dedupes on.
pub const DAYS_PER_SEASON: u32 = 90;

/// How far back the ledger reads the log, in local years.
///
/// A fact log grows without bound, and a system that walked all of it every tick would make
/// the tick cost quadratic in the length of the world's history. Twelve local years is longer
/// than any trauma ([`TRAUMA_MAX_DAYS`]), the manumission term and the education ladder a being
/// can still be attending, and it is the same kind of bounded window
/// [`crate::information`] uses for a message's lifetime.
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// Chance (basis points) that an eligible being attends school in one window.
pub const EDUCATION_PROBABILITY_BP: i64 = 3_000;
/// Chance (basis points) that an attendance ends in failure rather than promotion.
///
/// The old engine folded fate modifiers into this number; this tree has no fate channel that a
/// fact-only system may read, so the base rate stands on its own.
pub const EDUCATION_DROP_OUT_BP: i64 = 1_500;
/// The highest rung of the education ladder.
pub const EDUCATION_LADDER_MAX: u8 = 5;
/// Energy (basis points) a being needs before it is well enough to attend school.
pub const EDUCATION_MIN_ENERGY_BP: i64 = 2_000;

/// Chance (basis points) that a bereaved being carries a trauma home.
pub const DEATH_TRAUMA_BP: i64 = 3_000;
/// Shortest trauma, in local days (`TRAUMA_MIN_DAYS` in the old engine).
pub const TRAUMA_MIN_DAYS: u32 = 30;
/// Longest trauma, in local days (`TRAUMA_MAX_DAYS` in the old engine).
pub const TRAUMA_MAX_DAYS: u32 = 360;

/// Chance (basis points) that a being in low mood falls ill.
pub const ILLNESS_PROBABILITY_BP: i64 = 3_000;
/// Local days an illness must last before self-healing is even considered.
pub const ILLNESS_MIN_DURATION_DAYS: u32 = 60;
/// Chance (basis points) that a being ill for long enough and no longer in low mood self-heals.
pub const ILLNESS_SELF_HEAL_BP: i64 = 1_000;
/// Energy (basis points) below which a being counts as being in low mood.
pub const LOW_MOOD_ENERGY_BP: i64 = 3_000;

/// Base failure rate of a medical visit, in basis points.
pub const MEDICAL_FAIL_BASE_BP: i64 = 6_000;
/// Failure rate removed per point of facility level, in basis points.
pub const MEDICAL_FAIL_PER_LEVEL_BP: i64 = 1_000;
/// Basis points of health one point of facility level restores.
pub const MEDICAL_RESTORE_PER_LEVEL: i64 = 4;
/// Extra health restored by a lucky visit, in health points (`0..=2`).
pub const MEDICAL_JITTER: u32 = 3;
/// Local days before the same patient may be seen again.
pub const MEDICAL_COOLDOWN_DAYS: u32 = 7;
/// The lowest facility level a settlement can have.
pub const MEDICAL_LEVEL_MIN: u8 = 1;
/// The highest facility level a settlement can have.
pub const MEDICAL_LEVEL_MAX: u8 = 5;
/// Food capacity (grams) that buys one point of facility level.
pub const MEDICAL_LEVEL_GRAIN_STEP: i64 = 20_000;

/// The most beings one death cascade names as bereaved.
pub const MAX_MOURNERS: usize = 8;

/// The most facts of each family one tick may append.
pub const MAX_EDUCATION_PER_TICK: usize = 2;
/// The most trauma facts one tick may append.
pub const MAX_TRAUMA_PER_TICK: usize = 2;
/// The most recovery facts one tick may append.
pub const MAX_RECOVERY_PER_TICK: usize = 2;
/// The most illness facts one tick may append.
pub const MAX_ILLNESS_PER_TICK: usize = 2;
/// The most medical visits one tick may append.
pub const MAX_MEDICAL_PER_TICK: usize = 2;
/// The most cascade facts one tick may append.
pub const MAX_CASCADE_PER_TICK: usize = 2;

/// Header length of an [`EducationRecord`] payload.
pub const EDUCATION_LEN: usize = 16 + 4 + 1 + 1 + 1;
/// Largest [`EducationRecord`] payload.
pub const MAX_EDUCATION_PAYLOAD_LEN: usize = EDUCATION_LEN;
/// Header length of a [`Trauma`] payload.
pub const TRAUMA_LEN: usize = 16 + 1 + 4 + 4;
/// Largest [`Trauma`] payload.
pub const MAX_TRAUMA_PAYLOAD_LEN: usize = TRAUMA_LEN;
/// Header length of a [`Recovery`] payload.
pub const RECOVERY_LEN: usize = 16 + 1 + 1 + 4;
/// Largest [`Recovery`] payload.
pub const MAX_RECOVERY_PAYLOAD_LEN: usize = RECOVERY_LEN;
/// Header length of an [`Illness`] payload.
pub const ILLNESS_LEN: usize = 16 + 1 + 1 + 4;
/// Largest [`Illness`] payload.
pub const MAX_ILLNESS_PAYLOAD_LEN: usize = ILLNESS_LEN;
/// Header length of a [`MedicalVisit`] payload.
pub const MEDICAL_LEN: usize = 8 + 16 + 1 + 1 + 1 + 4 + 8;
/// Largest [`MedicalVisit`] payload.
pub const MAX_MEDICAL_PAYLOAD_LEN: usize = MEDICAL_LEN;
/// Header length of a [`Cascade`] payload.
pub const CASCADE_HEADER_LEN: usize = 16 + 2;
/// Largest [`Cascade`] payload.
pub const MAX_CASCADE_PAYLOAD_LEN: usize = CASCADE_HEADER_LEN + 16 * MAX_MOURNERS;

/// Why a life-cycle record was written.
///
/// The variants are a closed set on purpose: a payload code that is not one of these is a
/// corrupt fact, and the decoder says so by refusing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cause {
    /// The being grieved somebody who died where it lives.
    Bereavement,
    /// The being was already carrying an open trauma.
    PriorTrauma,
    /// The being was exhausted rather than grieving.
    Exhaustion,
    /// A bereavement cascade was opened for a death.
    Death,
}

impl Cause {
    /// The stable byte code of the variant.
    pub const fn code(self) -> u8 {
        match self {
            Self::Bereavement => 0,
            Self::PriorTrauma => 1,
            Self::Exhaustion => 2,
            Self::Death => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Bereavement),
            1 => Some(Self::PriorTrauma),
            2 => Some(Self::Exhaustion),
            3 => Some(Self::Death),
            _ => None,
        }
    }

    /// The stable text form, for logs and error messages.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bereavement => "bereavement",
            Self::PriorTrauma => "prior_trauma",
            Self::Exhaustion => "exhaustion",
            Self::Death => "death",
        }
    }
}

/// What kind of trauma a being carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TraumaKind {
    /// Grief that will not settle.
    Grief,
    /// Fear that outlives the danger.
    Fear,
    /// Rage that has nowhere to go.
    Rage,
}

impl TraumaKind {
    /// The stable byte code of the variant.
    pub const fn code(self) -> u8 {
        match self {
            Self::Grief => 0,
            Self::Fear => 1,
            Self::Rage => 2,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Grief),
            1 => Some(Self::Fear),
            2 => Some(Self::Rage),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Grief => "grief",
            Self::Fear => "fear",
            Self::Rage => "rage",
        }
    }
}

/// What kind of illness a being carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IllnessKind {
    /// Frenzy.
    Frenzy,
    /// Dullness.
    Dullness,
    /// Fixed suspicion.
    Obsession,
}

impl IllnessKind {
    /// The stable byte code of the variant.
    pub const fn code(self) -> u8 {
        match self {
            Self::Frenzy => 0,
            Self::Dullness => 1,
            Self::Obsession => 2,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Frenzy),
            1 => Some(Self::Dullness),
            2 => Some(Self::Obsession),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Frenzy => "frenzy",
            Self::Dullness => "dullness",
            Self::Obsession => "obsession",
        }
    }
}

/// What became of a medical visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VisitOutcome {
    /// The illness closed.
    Cured,
    /// The illness stayed open.
    Failed,
}

impl VisitOutcome {
    /// The stable byte code of the variant.
    pub const fn code(self) -> u8 {
        match self {
            Self::Cured => 0,
            Self::Failed => 1,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Cured),
            1 => Some(Self::Failed),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cured => "cured",
            Self::Failed => "failed",
        }
    }
}

/// One school attendance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EducationRecord {
    /// The being that attended.
    pub being: EntityId,
    /// The school window, counted in local years since the epoch.
    pub window: u32,
    /// The rung reached after this attendance; never lower than the previous rung.
    pub ladder: u8,
    /// Whether the attendance promoted the being (`true`) or ended in failure (`false`).
    pub promoted: bool,
    /// The subject taught, as a small code (`0..=4`).
    pub subject: u8,
}

/// One trauma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Trauma {
    /// The being that carries it.
    pub being: EntityId,
    /// What kind of trauma it is.
    pub kind: TraumaKind,
    /// The local day the trauma opened.
    pub start_day: u32,
    /// The local day the trauma closes.
    pub end_day: u32,
}

/// Which family a [`Recovery`] closes.
///
/// Trauma kinds and illness kinds are both numbered from zero, so a recovery has to say which
/// numbering it is speaking if a closed trauma is not to silently close an unrelated illness of
/// the same code. The fact kind already distinguishes the two; this code makes the payload say it
/// too, and [`Recovery::from_event`] refuses a payload that disagrees with its own fact kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RecoveryFamily {
    /// A trauma closed.
    Trauma,
    /// An illness closed.
    Illness,
}

impl RecoveryFamily {
    /// The stable byte code of the family.
    pub const fn code(self) -> u8 {
        match self {
            Self::Trauma => 0,
            Self::Illness => 1,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Trauma),
            1 => Some(Self::Illness),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trauma => "trauma",
            Self::Illness => "illness",
        }
    }
}

/// One closure of a trauma or an illness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Recovery {
    /// The being that recovered.
    pub being: EntityId,
    /// Which family of record closed.
    pub family: RecoveryFamily,
    /// Kind code within [`Recovery::family`].
    pub kind: u8,
    /// The local day the record closed.
    pub day: u32,
}

/// One illness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Illness {
    /// The being that carries it.
    pub being: EntityId,
    /// What kind of illness it is.
    pub kind: IllnessKind,
    /// Severity, `1..=4`.
    pub severity: u8,
    /// The local day the illness opened.
    pub onset_day: u32,
}

/// One medical visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MedicalVisit {
    /// The visit's identifier, derived from the fact sequence that committed it.
    pub visit_id: u64,
    /// The being that was seen.
    pub patient: EntityId,
    /// The facility level of the settlement the visit happened in, `1..=5`.
    pub level: u8,
    /// What the visit achieved.
    pub outcome: VisitOutcome,
    /// The severity of the illness that was seen, `1..=4`.
    pub severity: u8,
    /// The local day of the visit.
    pub day: u32,
    /// The patient's previous visit, or `0` when this is the first one in the ledger window.
    pub prev_visit: u64,
}

/// One death cascade: who died and who grieves at the place it died.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cascade {
    /// The being that died.
    pub deceased: EntityId,
    /// The living beings at the same location, ascending, capped at [`MAX_MOURNERS`].
    pub mourners: Vec<EntityId>,
}

impl EducationRecord {
    /// Encode this record as fact payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EDUCATION_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.window.to_le_bytes());
        payload.push(self.ladder);
        payload.push(u8::from(self.promoted));
        payload.push(self.subject);
        payload
    }

    /// Decode a fact, or `None` when the kind, length or a code is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_EDUCATION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != EDUCATION_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            window: u32::from_le_bytes(word4(payload, 16)),
            ladder: payload[20],
            promoted: payload[21] != 0,
            subject: payload[22],
        })
    }
}

impl Trauma {
    /// Encode this record as fact payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TRAUMA_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.start_day.to_le_bytes());
        payload.extend_from_slice(&self.end_day.to_le_bytes());
        payload
    }

    /// Decode a fact, or `None` when the kind, length or a code is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_TRAUMA {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != TRAUMA_LEN {
            return None;
        }
        let start_day = u32::from_le_bytes(word4(payload, 17));
        let end_day = u32::from_le_bytes(word4(payload, 21));
        if end_day < start_day {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            kind: TraumaKind::from_code(payload[16])?,
            start_day,
            end_day,
        })
    }

    /// Whether the trauma is still open at `day`.
    pub const fn is_open_at(&self, day: u32) -> bool {
        day < self.end_day
    }
}

impl Recovery {
    /// Encode this record as fact payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(RECOVERY_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.family.code());
        payload.push(self.kind);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a fact of either recovery kind, or `None` when the kind or length is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        let family = match event.kind().as_str() {
            EVENT_KIND_TRAUMA_RECOVERED => RecoveryFamily::Trauma,
            EVENT_KIND_ILLNESS_HEALED => RecoveryFamily::Illness,
            _ => return None,
        };
        let payload = event.payload().as_bytes();
        if payload.len() != RECOVERY_LEN {
            return None;
        }
        if RecoveryFamily::from_code(payload[16])? != family {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            family,
            kind: payload[17],
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

impl Illness {
    /// Encode this record as fact payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ILLNESS_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.push(self.severity);
        payload.extend_from_slice(&self.onset_day.to_le_bytes());
        payload
    }

    /// Decode a fact, or `None` when the kind, length or a code is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_ILLNESS {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != ILLNESS_LEN {
            return None;
        }
        let severity = payload[17];
        if !(1..=4).contains(&severity) {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            kind: IllnessKind::from_code(payload[16])?,
            severity,
            onset_day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

impl MedicalVisit {
    /// Encode this record as fact payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(MEDICAL_LEN);
        payload.extend_from_slice(&self.visit_id.to_le_bytes());
        payload.extend_from_slice(&self.patient.raw().to_le_bytes());
        payload.push(self.level);
        payload.push(self.outcome.code());
        payload.push(self.severity);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.extend_from_slice(&self.prev_visit.to_le_bytes());
        payload
    }

    /// Decode a fact, or `None` when the kind, length or a code is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_MEDICAL {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != MEDICAL_LEN {
            return None;
        }
        let level = payload[24];
        if !(MEDICAL_LEVEL_MIN..=MEDICAL_LEVEL_MAX).contains(&level) {
            return None;
        }
        let severity = payload[26];
        if !(1..=4).contains(&severity) {
            return None;
        }
        Some(Self {
            visit_id: u64::from_le_bytes(word(payload, 0)),
            patient: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            level,
            outcome: VisitOutcome::from_code(payload[25])?,
            severity,
            day: u32::from_le_bytes(word4(payload, 27)),
            prev_visit: u64::from_le_bytes(word(payload, 31)),
        })
    }
}

impl Cascade {
    /// Encode this record as fact payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mourners: Vec<EntityId> = self.mourners.iter().copied().take(MAX_MOURNERS).collect();
        let mut payload = Vec::with_capacity(CASCADE_HEADER_LEN + 16 * mourners.len());
        payload.extend_from_slice(&self.deceased.raw().to_le_bytes());
        payload.extend_from_slice(&(mourners.len() as u16).to_le_bytes());
        for mourner in &mourners {
            payload.extend_from_slice(&mourner.raw().to_le_bytes());
        }
        payload
    }

    /// Decode a fact, or `None` when the kind, length or count is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CASCADE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() < CASCADE_HEADER_LEN || payload.len() > MAX_CASCADE_PAYLOAD_LEN {
            return None;
        }
        let count = usize::from(u16::from_le_bytes(word2(payload, 16)));
        if count > MAX_MOURNERS || payload.len() != CASCADE_HEADER_LEN + 16 * count {
            return None;
        }
        let mut mourners = Vec::with_capacity(count);
        for index in 0..count {
            let offset = CASCADE_HEADER_LEN + 16 * index;
            mourners.push(EntityId::from_raw(u128::from_le_bytes(block(payload, offset))).ok()?);
        }
        Some(Self {
            deceased: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            mourners,
        })
    }
}

/// The fact kind of an education record.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is empty or too long; the
/// string is a `const`, so this is a contract check, not a runtime condition.
pub fn education_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_EDUCATION)
}

/// The fact kind of a trauma.
///
/// # Errors
///
/// See [`education_kind`].
pub fn trauma_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_TRAUMA)
}

/// The fact kind of a trauma closure.
///
/// # Errors
///
/// See [`education_kind`].
pub fn trauma_recovered_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_TRAUMA_RECOVERED)
}

/// The fact kind of an illness.
///
/// # Errors
///
/// See [`education_kind`].
pub fn illness_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_ILLNESS)
}

/// The fact kind of an illness closure.
///
/// # Errors
///
/// See [`education_kind`].
pub fn illness_healed_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_ILLNESS_HEALED)
}

/// The fact kind of a medical visit.
///
/// # Errors
///
/// See [`education_kind`].
pub fn medical_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_MEDICAL)
}

/// The fact kind of a death cascade.
///
/// # Errors
///
/// See [`education_kind`].
pub fn cascade_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_CASCADE)
}

/// How many ticks one local day lasts, from the world clock.
///
/// A clock with a zero day length is a corrupt state, and it would make every division here
/// undefined, so the world's own rule day length is substituted rather than panicking in a
/// system (JOB-0114: the rule, not the compile-time constant).
pub fn ticks_per_day(state: &WorldState) -> u64 {
    let day = u64::from(state.meta.clock.day_length_ticks);
    if day == 0 {
        return u64::from(state.rules.ticks_per_day);
    }
    day
}

/// How many ticks one local year lasts, from the world clock.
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
    let day = tick.get() / ticks_per_day(state);
    u32::try_from(day).unwrap_or(u32::MAX)
}

/// The school window (one local year) a tick falls in.
pub fn school_window_of(state: &WorldState, tick: Tick) -> u32 {
    let window = tick.get() / ticks_per_year(state);
    u32::try_from(window).unwrap_or(u32::MAX)
}

/// The season (one quarter of a local year) a tick falls in.
pub fn season_of(state: &WorldState, tick: Tick) -> u32 {
    let season_days = u64::from(DAYS_PER_SEASON);
    let days = u64::from(day_of(state, tick));
    u32::try_from(days / season_days).unwrap_or(u32::MAX)
}

/// The school window a record was written in, in local years.
pub fn education_window(state: &WorldState, event: &world_domain::EventEnvelope) -> Option<u32> {
    let _ = state;
    EducationRecord::from_event(event).map(|record| record.window)
}

/// The duration a trauma drawn from `roll` lasts, in local days.
///
/// The `+ 1` is load-bearing: without it the maximum is unreachable and the top end of the
/// range is empty, exactly the trap the old engine's `rollInRange` warns about.
pub fn roll_trauma_days(roll: u32) -> u32 {
    let span = TRAUMA_MAX_DAYS - TRAUMA_MIN_DAYS + 1;
    TRAUMA_MIN_DAYS + (roll % span)
}

/// The severity an illness drawn from `roll` has, `1..=4`.
pub fn roll_illness_severity(roll: u32) -> u8 {
    let severity = 1 + (roll % 4);
    u8::try_from(severity).unwrap_or(4)
}

/// Whether a roll in basis points triggers at `probability`.
///
/// Strictly below: at exactly the threshold nothing happens, so a 30% chance stays 30%.
pub const fn triggers(roll: i64, probability_bp: i64) -> bool {
    roll < probability_bp
}

/// The facility level of a settlement, from its food capacity.
///
/// The old engine read the location *type*; this tree's [`crate::state::Location`] has no type
/// field, so capacity stands in for "how big a settlement this is": a bigger place can keep a
/// better healer. The result is clamped to [`MEDICAL_LEVEL_MIN`]`..=`[`MEDICAL_LEVEL_MAX`].
pub fn medical_level(food_capacity: world_domain::Grams) -> u8 {
    let capacity = food_capacity.get().max(0);
    let step = MEDICAL_LEVEL_GRAIN_STEP.max(1);
    let level = MEDICAL_LEVEL_MIN as i64 + capacity / step;
    let level = level.clamp(i64::from(MEDICAL_LEVEL_MIN), i64::from(MEDICAL_LEVEL_MAX));
    u8::try_from(level).unwrap_or(MEDICAL_LEVEL_MIN)
}

/// The failure rate of a visit, in basis points: `(fail_base - level) * per_level`, clamped.
///
/// The clamp is double-sided on purpose. A high level makes failure *less* likely, and a level
/// past the base rate must floor at zero rather than wrap into a probability above one.
pub fn medical_fail_bp(level: u8) -> i64 {
    let raw = (MEDICAL_FAIL_BASE_BP - i64::from(level) * MEDICAL_FAIL_PER_LEVEL_BP).max(0);
    raw.min(BasisPoints::SCALE)
}

/// The health a successful visit restores, in health points.
pub fn medical_restore(level: u8, jitter: u32) -> i64 {
    i64::from(level) * MEDICAL_RESTORE_PER_LEVEL + i64::from(jitter % MEDICAL_JITTER)
}

/// Health points a [`BasisPoints`] energy reading corresponds to, `0..=100`.
pub fn energy_health(energy: BasisPoints) -> i64 {
    i64::from(energy.get() / 100).clamp(0, 100)
}

/// Whether a being is in low mood: exhausted, or carrying an open trauma.
pub fn in_low_mood(energy: BasisPoints, open_traumas: usize) -> bool {
    open_traumas > 0 || i64::from(energy.get()) < LOW_MOOD_ENERGY_BP
}

/// Whether a being is eligible to attend school in `window`.
///
/// The old engine gated on age, life stage and mortality; this tree's
/// [`crate::state::Being`] has none of those, so the gate is "alive and not exhausted".
pub fn education_eligible(being: &crate::state::Being, energy_floor: i64) -> bool {
    being.alive && i64::from(being.energy.get()) >= energy_floor
}

/// The subject code a being studies, from a draw in `0..5`.
pub fn subject_of(roll: u32) -> u8 {
    u8::try_from(roll % 5).unwrap_or(0)
}

/// The rung a promotion reaches: never below the rung the being already holds.
pub const fn promote_ladder(current: u8, roll: u32) -> u8 {
    let candidate = 1 + (roll % (EDUCATION_LADDER_MAX as u32)) as u8;
    if candidate > current {
        candidate
    } else {
        current
    }
}

/// The stable, order-independent identifier of a medical visit.
///
/// This is the same shape [`crate::information::message_id_for`] uses: a deterministic hash of
/// the committing sequence and a family tag, so a visit is identified by the fact that wrote
/// it and two different facts can never collide by construction of the sequence.
pub const fn visit_id_for(sequence: world_domain::EventSequence, patient: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= sequence.get() as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (patient.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x4c49_4645;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// The life-cycle facts visible at `now`.
///
/// Reading is bounded to [`LEDGER_WINDOW_YEARS`] local years, and every collection is ordered:
/// beings and kinds by [`EntityId`], records by the sequence of the fact that wrote them.
#[derive(Debug, Clone, Default)]
pub struct LifeLedger {
    /// Education attempts per being, in committed order.
    pub education: BTreeMap<EntityId, Vec<EducationRecord>>,
    /// Every trauma per being, in committed order, closed or not.
    pub traumas: BTreeMap<EntityId, Vec<Trauma>>,
    /// Every illness per being, in committed order, closed or not.
    pub illnesses: BTreeMap<EntityId, Vec<Illness>>,
    /// Medical visits per patient, in committed order.
    pub visits: BTreeMap<EntityId, Vec<MedicalVisit>>,
    /// Which trauma/illness opens have been closed, keyed by `(being, family, kind)`.
    pub closed: BTreeSet<(EntityId, u8, u8)>,
    /// Which deaths already have a cascade fact.
    pub cascaded: BTreeSet<EntityId>,
}

impl LifeLedger {
    /// The rung a being has reached, or `0` when it never attended school.
    pub fn ladder(&self, being: EntityId) -> u8 {
        self.education
            .get(&being)
            .and_then(|records| records.last())
            .map_or(0, |record| record.ladder)
    }

    /// Whether the being already attended school in `window`.
    pub fn attended_in(&self, being: EntityId, window: u32) -> bool {
        self.education
            .get(&being)
            .is_some_and(|records| records.iter().any(|record| record.window == window))
    }

    /// The traumas of a being that are still open at `day`, in committed order.
    pub fn open_traumas(&self, being: EntityId, day: u32) -> Vec<Trauma> {
        self.traumas
            .get(&being)
            .map(|records| {
                records
                    .iter()
                    .copied()
                    .filter(|trauma| {
                        trauma.is_open_at(day)
                            && !self.closed.contains(&(
                                being,
                                RecoveryFamily::Trauma.code(),
                                trauma.kind.code(),
                            ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The illnesses of a being that are still open at `day`, in committed order.
    pub fn open_illnesses(&self, being: EntityId, day: u32) -> Vec<Illness> {
        self.illnesses
            .get(&being)
            .map(|records| {
                records
                    .iter()
                    .copied()
                    .filter(|illness| {
                        day >= illness.onset_day
                            && !self.closed.contains(&(
                                being,
                                RecoveryFamily::Illness.code(),
                                illness.kind.code(),
                            ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The patient's latest visit, or `None` when it has never been seen in the window.
    pub fn last_visit(&self, patient: EntityId) -> Option<MedicalVisit> {
        self.visits
            .get(&patient)
            .and_then(|records| records.last())
            .copied()
    }

    /// Whether the being already has a cascade fact.
    pub fn has_cascade(&self, deceased: EntityId) -> bool {
        self.cascaded.contains(&deceased)
    }

    /// The number of education attempts the ledger holds, for tests.
    pub fn education_count(&self) -> usize {
        self.education.values().map(Vec::len).sum()
    }
}

/// Rebuild the ledger from the facts in the narrative log.
///
/// The window starts [`LEDGER_WINDOW_YEARS`] local years before `now`; facts older than that are
/// outside the ledger's view, which is the trade-off that keeps a tick's cost bounded.
pub fn ledger(state: &WorldState, now: Tick) -> LifeLedger {
    let mut ledger = LifeLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(ticks_per_year(state)));
    let start = state
        .narrative
        .events
        .partition_point(|event| event.tick().get() < window_start);
    for event in &state.narrative.events[start..] {
        if let Some(record) = EducationRecord::from_event(event) {
            ledger
                .education
                .entry(record.being)
                .or_default()
                .push(record);
        } else if let Some(trauma) = Trauma::from_event(event) {
            ledger.traumas.entry(trauma.being).or_default().push(trauma);
        } else if let Some(illness) = Illness::from_event(event) {
            ledger
                .illnesses
                .entry(illness.being)
                .or_default()
                .push(illness);
        } else if let Some(visit) = MedicalVisit::from_event(event) {
            ledger.visits.entry(visit.patient).or_default().push(visit);
        } else if let Some(recovery) = Recovery::from_event(event) {
            ledger
                .closed
                .insert((recovery.being, recovery.family.code(), recovery.kind));
        } else if let Some(cascade) = Cascade::from_event(event) {
            ledger.cascaded.insert(cascade.deceased);
        }
    }
    ledger
}

/// The living beings that share a location with `subject`, ascending.
///
/// This is the mourner set of a death cascade and the audience of a festival. It is capped at
/// `cap` so one crowded place cannot make a tick's change set unbounded.
pub fn co_located_living(state: &WorldState, subject: EntityId, cap: usize) -> Vec<EntityId> {
    let Some(being) = state.society.beings.get(&subject) else {
        return Vec::new();
    };
    let location = being.location;
    state
        .society
        .beings
        .values()
        .filter(|other| other.id != subject && other.alive && other.location == location)
        .map(|other| other.id)
        .take(cap)
        .collect()
}

/// The death events of the current tick, in committed order.
///
/// A death is a fact the needs system already committed this tick; this module reacts to it
/// rather than inventing one.
pub fn deaths_this_tick(
    events: &[world_domain::EventEnvelope],
) -> Vec<&world_domain::EventEnvelope> {
    events
        .iter()
        .filter(|event| event.kind().as_str() == EVENT_KIND_DEATH)
        .collect()
}

/// The payload a cascade writes, given the deceased and its mourners.
pub fn cascade_for(state: &WorldState, deceased: EntityId) -> Cascade {
    Cascade {
        deceased,
        mourners: co_located_living(state, deceased, MAX_MOURNERS),
    }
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

/// The actor a fact of this module is committed under. Kept here so tests build the same
/// envelope the applier would.
pub const fn actor(system: world_domain::SystemId) -> EventActor {
    EventActor::System(system)
}

/// Silence an unused-import warning while keeping the re-export honest for downstream modules.
const _: fn(EntityId) -> u128 = EntityId::raw;

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityKind, EventEnvelope, EventId, EventSequence, Payload, SystemId, WorldId,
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
            EventActor::System(SystemId::new(22)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn an_education_record_round_trips_through_its_payload() {
        let record = EducationRecord {
            being: id(EntityKind::Being, 7),
            window: 3,
            ladder: 4,
            promoted: true,
            subject: 2,
        };
        let event = envelope(EVENT_KIND_EDUCATION, 1, record.being, record.to_payload());
        assert_eq!(EducationRecord::from_event(&event), Some(record));
    }

    #[test]
    fn an_education_record_of_the_wrong_kind_is_rejected() {
        let record = EducationRecord {
            being: id(EntityKind::Being, 7),
            window: 0,
            ladder: 0,
            promoted: false,
            subject: 0,
        };
        let event = envelope(EVENT_KIND_ILLNESS, 1, record.being, record.to_payload());
        assert_eq!(EducationRecord::from_event(&event), None);
    }

    #[test]
    fn a_truncated_payload_is_rejected_rather_than_guessed() {
        let event = envelope(EVENT_KIND_TRAUMA, 1, id(EntityKind::Being, 1), vec![0u8; 3]);
        assert_eq!(Trauma::from_event(&event), None);
    }

    #[test]
    fn an_unknown_trauma_code_is_rejected() {
        let mut payload = Trauma {
            being: id(EntityKind::Being, 1),
            kind: TraumaKind::Grief,
            start_day: 10,
            end_day: 20,
        }
        .to_payload();
        payload[16] = 9;
        let event = envelope(EVENT_KIND_TRAUMA, 1, id(EntityKind::Being, 1), payload);
        assert_eq!(Trauma::from_event(&event), None);
    }

    #[test]
    fn a_recovery_round_trips_under_both_fact_kinds() {
        let being = id(EntityKind::Being, 2);
        let trauma = Recovery {
            being,
            family: RecoveryFamily::Trauma,
            kind: TraumaKind::Grief.code(),
            day: 40,
        };
        let event = envelope(EVENT_KIND_TRAUMA_RECOVERED, 1, being, trauma.to_payload());
        assert_eq!(Recovery::from_event(&event), Some(trauma));

        let illness = Recovery {
            being,
            family: RecoveryFamily::Illness,
            kind: IllnessKind::Frenzy.code(),
            day: 41,
        };
        let event = envelope(EVENT_KIND_ILLNESS_HEALED, 2, being, illness.to_payload());
        assert_eq!(Recovery::from_event(&event), Some(illness));
    }

    #[test]
    fn a_recovery_whose_family_disagrees_with_its_fact_kind_is_rejected() {
        let being = id(EntityKind::Being, 2);
        let recovery = Recovery {
            being,
            family: RecoveryFamily::Trauma,
            kind: TraumaKind::Fear.code(),
            day: 40,
        };
        // The payload claims a trauma, the fact kind claims an illness: neither may win silently.
        let event = envelope(EVENT_KIND_ILLNESS_HEALED, 1, being, recovery.to_payload());
        assert_eq!(Recovery::from_event(&event), None);

        let mut payload = recovery.to_payload();
        payload[16] = 7;
        let event = envelope(EVENT_KIND_TRAUMA_RECOVERED, 2, being, payload);
        assert_eq!(Recovery::from_event(&event), None);
    }

    #[test]
    fn a_closed_trauma_does_not_close_an_illness_of_the_same_code() {
        let being = id(EntityKind::Being, 3);
        let mut ledger = LifeLedger::default();
        ledger.traumas.insert(
            being,
            vec![Trauma {
                being,
                kind: TraumaKind::Grief,
                start_day: 0,
                end_day: 30,
            }],
        );
        ledger.illnesses.insert(
            being,
            vec![Illness {
                being,
                kind: IllnessKind::Frenzy,
                severity: 2,
                onset_day: 5,
            }],
        );
        // Both kinds carry code 0. Closing the trauma must leave the illness open.
        ledger
            .closed
            .insert((being, RecoveryFamily::Trauma.code(), 0));
        assert!(ledger.open_traumas(being, 10).is_empty());
        assert_eq!(ledger.open_illnesses(being, 10).len(), 1);

        // And the other way around.
        let mut ledger = LifeLedger::default();
        ledger.traumas.insert(
            being,
            vec![Trauma {
                being,
                kind: TraumaKind::Grief,
                start_day: 0,
                end_day: 30,
            }],
        );
        ledger.illnesses.insert(
            being,
            vec![Illness {
                being,
                kind: IllnessKind::Frenzy,
                severity: 2,
                onset_day: 5,
            }],
        );
        ledger
            .closed
            .insert((being, RecoveryFamily::Illness.code(), 0));
        assert_eq!(ledger.open_traumas(being, 10).len(), 1);
        assert!(ledger.open_illnesses(being, 10).is_empty());
    }

    #[test]
    fn a_trauma_that_ends_before_it_starts_is_rejected() {
        let mut payload = Trauma {
            being: id(EntityKind::Being, 1),
            kind: TraumaKind::Fear,
            start_day: 20,
            end_day: 20,
        }
        .to_payload();
        payload[21..25].copy_from_slice(&10u32.to_le_bytes());
        let event = envelope(EVENT_KIND_TRAUMA, 1, id(EntityKind::Being, 1), payload);
        assert_eq!(Trauma::from_event(&event), None);
    }

    #[test]
    fn a_medical_visit_round_trips_and_chains() {
        let visit = MedicalVisit {
            visit_id: 11,
            patient: id(EntityKind::Being, 3),
            level: 4,
            outcome: VisitOutcome::Cured,
            severity: 2,
            day: 40,
            prev_visit: 9,
        };
        let event = envelope(EVENT_KIND_MEDICAL, 1, visit.patient, visit.to_payload());
        assert_eq!(MedicalVisit::from_event(&event), Some(visit));
    }

    #[test]
    fn a_medical_visit_outside_the_level_range_is_rejected() {
        let mut payload = MedicalVisit {
            visit_id: 1,
            patient: id(EntityKind::Being, 3),
            level: 5,
            outcome: VisitOutcome::Failed,
            severity: 1,
            day: 1,
            prev_visit: 0,
        }
        .to_payload();
        payload[24] = 0;
        let event = envelope(EVENT_KIND_MEDICAL, 1, id(EntityKind::Being, 3), payload);
        assert_eq!(MedicalVisit::from_event(&event), None);
    }

    #[test]
    fn a_cascade_round_trips_with_its_mourners() {
        let cascade = Cascade {
            deceased: id(EntityKind::Being, 1),
            mourners: vec![id(EntityKind::Being, 2), id(EntityKind::Being, 3)],
        };
        let event = envelope(
            EVENT_KIND_CASCADE,
            1,
            cascade.deceased,
            cascade.to_payload(),
        );
        assert_eq!(Cascade::from_event(&event), Some(cascade));
    }

    #[test]
    fn a_cascade_that_promises_more_mourners_than_it_carries_is_rejected() {
        let cascade = Cascade {
            deceased: id(EntityKind::Being, 1),
            mourners: vec![id(EntityKind::Being, 2)],
        };
        let mut payload = cascade.to_payload();
        payload[16..18].copy_from_slice(&3u16.to_le_bytes());
        let event = envelope(EVENT_KIND_CASCADE, 1, cascade.deceased, payload);
        assert_eq!(Cascade::from_event(&event), None);
    }

    #[test]
    fn every_closed_code_set_round_trips_and_rejects_the_sentinel() {
        for code in 0..=3 {
            assert_eq!(Cause::from_code(code).map(Cause::code), Some(code));
        }
        assert_eq!(Cause::from_code(4), None);
        for code in 0..=2 {
            assert_eq!(
                TraumaKind::from_code(code).map(TraumaKind::code),
                Some(code)
            );
            assert_eq!(
                IllnessKind::from_code(code).map(IllnessKind::code),
                Some(code)
            );
        }
        assert_eq!(TraumaKind::from_code(3), None);
        assert_eq!(IllnessKind::from_code(3), None);
        for code in 0..=1 {
            assert_eq!(
                VisitOutcome::from_code(code).map(VisitOutcome::code),
                Some(code)
            );
        }
        assert_eq!(VisitOutcome::from_code(2), None);
    }

    #[test]
    fn the_trauma_range_reaches_both_ends() {
        assert_eq!(roll_trauma_days(0), TRAUMA_MIN_DAYS);
        assert_eq!(
            roll_trauma_days(TRAUMA_MAX_DAYS - TRAUMA_MIN_DAYS),
            TRAUMA_MAX_DAYS
        );
        for roll in 0..1_000u32 {
            let days = roll_trauma_days(roll);
            assert!((TRAUMA_MIN_DAYS..=TRAUMA_MAX_DAYS).contains(&days));
        }
    }

    #[test]
    fn the_severity_range_reaches_both_ends() {
        assert_eq!(roll_illness_severity(0), 1);
        assert_eq!(roll_illness_severity(3), 4);
        for roll in 0..1_000u32 {
            assert!((1..=4).contains(&roll_illness_severity(roll)));
        }
    }

    #[test]
    fn a_roll_exactly_at_the_threshold_does_not_trigger() {
        assert!(triggers(2_999, EDUCATION_PROBABILITY_BP));
        assert!(!triggers(3_000, EDUCATION_PROBABILITY_BP));
    }

    #[test]
    fn the_medical_failure_rate_falls_with_the_facility_and_floors_at_zero() {
        assert_eq!(medical_fail_bp(1), 5_000);
        assert_eq!(medical_fail_bp(5), 1_000);
        assert_eq!(medical_fail_bp(MEDICAL_LEVEL_MAX), 1_000);
        for level in MEDICAL_LEVEL_MIN..=MEDICAL_LEVEL_MAX {
            let rate = medical_fail_bp(level);
            assert!(rate >= 0);
            assert!(rate <= BasisPoints::SCALE);
        }
        assert!(medical_fail_bp(5) < medical_fail_bp(1));
    }

    #[test]
    fn the_facility_level_saturates_at_both_ends() {
        assert_eq!(
            medical_level(world_domain::Grams::new(0)),
            MEDICAL_LEVEL_MIN
        );
        assert_eq!(
            medical_level(world_domain::Grams::new(MEDICAL_LEVEL_GRAIN_STEP * 100)),
            MEDICAL_LEVEL_MAX
        );
    }

    #[test]
    fn the_education_ladder_never_falls() {
        let mut current = 0u8;
        for roll in 0..200u32 {
            let next = promote_ladder(current, roll);
            assert!(next >= current, "the ladder fell from {current} to {next}");
            current = next;
        }
        assert_eq!(promote_ladder(5, 0), 5);
    }

    #[test]
    fn a_visit_id_is_stable_and_distinguishes_sequences() {
        let patient = id(EntityKind::Being, 3);
        let first = visit_id_for(EventSequence::new(1), patient);
        let second = visit_id_for(EventSequence::new(2), patient);
        assert_eq!(first, visit_id_for(EventSequence::new(1), patient));
        assert_ne!(first, second);
        assert_ne!(first, 0);
    }
}
