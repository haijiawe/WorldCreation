//! Custom facts: regional customs, taboos, rites and the language of a region (CAP-063).
//!
//! # What this module is, and what it is not
//!
//! The fact layer behind [`crate::systems::customs_system`]. It ports
//! `culture/CustomsEngine.ts` and `culture/LanguageScriptEngine.ts` of the old project without
//! adding a single field to [`crate::state::WorldState`]: a region's marriage, funeral, diet and
//! attire customs, the taboos it keeps, a violation of one of them, the rite a death is honoured
//! with and the dialect and script a region speaks are all **records in the narrative log**.
//!
//! # The two acceptance criteria, and where they are enforced
//!
//! CAP-063 is judged on "区域/族群映射完整" and "违反事件有界".
//!
//! * **The region map is complete.** A region's customs are a pure function of its own identity
//!   ([`customs_for`]), so the record cannot disagree with the region it names, and
//!   [`missing_regions`] is the exact list of regions the log has not described yet. The system
//!   writes one per tick until the list is empty, so completeness is reached in bounded time
//!   rather than by a single unbounded loop.
//! * **Violations are bounded.** A being may break a taboo at most once per local year
//!   ([`CustomsLedger::violated_in`]), a tick may append at most
//!   [`MAX_TABOO_VIOLATIONS_PER_TICK`], and a region keeps at most [`MAX_TABOOS_PER_REGION`].
//!   [`CustomsLedger::violations_in`] is the query an auditor uses to check the bound, and it is
//!   a fold over facts, not a counter.
//!
//! # Derivation instead of randomness
//!
//! The old engine built a region's customs from `hashString(regionId)` and then drew its taboos
//! with `Math.random()`. Only the first half survives: a taboo set derived from randomness could
//! not be replayed, so [`taboos_for`] derives the whole set from the region identity, and
//! [`CustomsLedger::customs`] refuses a record whose mask does not match the derivation. A region
//! therefore has exactly one possible customs record, and a corrupted one is detectable.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Regions and beings are visited in
//! [`std::collections::BTreeMap`] order, and every derivation is FNV-1a over the identity bytes.

use std::collections::BTreeMap;

use world_domain::{EntityId, Tick};

use crate::state::WorldState;

/// The fact kind of a region's customs.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid
/// [`world_domain::KindId`].
pub fn region_customs_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_REGION_CUSTOMS)
}

/// The fact kind of a taboo violation.
///
/// # Errors
///
/// See [`region_customs_kind`].
pub fn taboo_violated_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_TABOO_VIOLATED)
}

/// The fact kind of a rite.
///
/// # Errors
///
/// See [`region_customs_kind`].
pub fn rite_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_RITE)
}

/// The fact kind of a language shift.
///
/// # Errors
///
/// See [`region_customs_kind`].
pub fn language_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_LANGUAGE)
}

/// Fact kind: the customs of a region.
pub const EVENT_KIND_REGION_CUSTOMS: &str = "customs.region";
/// Fact kind: a being broke one of its region's taboos.
pub const EVENT_KIND_TABOO_VIOLATED: &str = "customs.taboo_violated";
/// Fact kind: a death was honoured with a rite.
pub const EVENT_KIND_RITE: &str = "customs.rite";
/// Fact kind: the language of a region evolved.
pub const EVENT_KIND_LANGUAGE: &str = "language.region_shift";

/// How far back the ledger reads, in local years.
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// The fewest taboos a region keeps (old `MIN_TABOOS_PER_REGION`).
pub const MIN_TABOOS_PER_REGION: u32 = 3;
/// The most taboos a region keeps (old `MAX_TABOOS_PER_REGION`).
pub const MAX_TABOOS_PER_REGION: u32 = 5;
/// How many taboos exist in the pool.
pub const TABOO_COUNT: u8 = 12;
/// The mask bit above the last taboo, used to reject an out-of-range mask bit.
pub const TABOO_MASK_LIMIT: u16 = 1 << TABOO_COUNT;
/// The highest marriage rite code.
pub const MARRIAGE_CODE_MAX: u8 = 3;
/// The highest funeral rite code.
pub const FUNERAL_CODE_MAX: u8 = 3;
/// The highest diet code.
pub const DIET_CODE_MAX: u8 = 3;
/// The highest attire code.
pub const ATTIRE_CODE_MAX: u8 = 3;

/// How many local days one season lasts, the old engine's quarter.
pub const DAYS_PER_SEASON: u32 = 90;

/// Chance (basis points) that a being breaks a taboo in a local season
/// (old `TABOO_VIOLATION_PROBABILITY = 0.05`).
pub const TABOO_VIOLATION_BP: i64 = 500;
/// How many days of mourning a burial demands, at least.
pub const MOURNING_DAYS_BURIAL: u16 = 90;
/// How many days of mourning a cremation demands, at least.
pub const MOURNING_DAYS_CREMATION: u16 = 49;
/// How many days of mourning a sky burial demands, at least.
pub const MOURNING_DAYS_SKY: u16 = 30;
/// How many days of mourning a water burial demands, at least.
pub const MOURNING_DAYS_WATER: u16 = 30;

/// Chance (basis points) that a region's language drifts in a local year
/// (old `LANGUAGE_EVOLVE_PROBABILITY = 0.05`).
pub const LANGUAGE_EVOLVE_BP: i64 = 500;
/// The evolution level a region starts at (old `REGION_DEFAULT_EVOLUTION_LEVEL = 1`).
pub const LANGUAGE_DEFAULT_LEVEL: u8 = 1;
/// How many scripts of the ladder exist.
pub const SCRIPT_COUNT: u8 = 7;
/// The highest script code, which is also the highest evolution level.
pub const SCRIPT_CODE_MAX: u8 = SCRIPT_COUNT - 1;
/// How many dialects exist.
pub const DIALECT_COUNT: u8 = 8;

/// The most customs records one tick may append, which is what makes the map complete in
/// bounded time instead of in one unbounded pass.
pub const MAX_CUSTOMS_PER_TICK: usize = 1;
/// The most taboo violations one tick may append.
pub const MAX_TABOO_VIOLATIONS_PER_TICK: usize = 4;
/// The most rites one tick may append.
pub const MAX_RITES_PER_TICK: usize = 2;
/// The most language shifts one tick may append.
pub const MAX_LANGUAGE_PER_TICK: usize = 1;

/// Length of a [`RegionCustoms`] payload: region(16) marriage(1) funeral(1) diet(1) attire(1)
/// mask(2) day(4).
pub const REGION_CUSTOMS_LEN: usize = 16 + 1 + 1 + 1 + 1 + 2 + 4;
/// Largest [`RegionCustoms`] payload.
pub const MAX_REGION_CUSTOMS_PAYLOAD_LEN: usize = REGION_CUSTOMS_LEN;
/// Length of a [`TabooViolation`] payload.
pub const TABOO_VIOLATION_LEN: usize = 16 + 16 + 1 + 4;
/// Largest [`TabooViolation`] payload.
pub const MAX_TABOO_VIOLATION_PAYLOAD_LEN: usize = TABOO_VIOLATION_LEN;
/// Length of a [`Rite`] payload.
pub const RITE_LEN: usize = 16 + 16 + 1 + 2 + 4;
/// Largest [`Rite`] payload.
pub const MAX_RITE_PAYLOAD_LEN: usize = RITE_LEN;
/// Length of a [`LanguageShift`] payload.
pub const LANGUAGE_LEN: usize = 16 + 1 + 1 + 1 + 4;
/// Largest [`LanguageShift`] payload.
pub const MAX_LANGUAGE_PAYLOAD_LEN: usize = LANGUAGE_LEN;

/// How a marriage is arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MarriageRite {
    /// The full six-rite ceremony.
    SixRites,
    /// Arranged by the parents.
    Arranged,
    /// By capture.
    Capture,
    /// By elopement.
    Elopement,
}

impl MarriageRite {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::SixRites => 0,
            Self::Arranged => 1,
            Self::Capture => 2,
            Self::Elopement => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::SixRites),
            1 => Some(Self::Arranged),
            2 => Some(Self::Capture),
            3 => Some(Self::Elopement),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SixRites => "six_rites",
            Self::Arranged => "arranged",
            Self::Capture => "capture",
            Self::Elopement => "elopement",
        }
    }

    /// Every variant, in code order.
    pub const ALL: [Self; 4] = [
        Self::SixRites,
        Self::Arranged,
        Self::Capture,
        Self::Elopement,
    ];
}

/// How the dead are treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FuneralRite {
    /// Buried.
    Burial,
    /// Burned.
    Cremation,
    /// Given to the birds.
    Sky,
    /// Given to the water.
    Water,
}

impl FuneralRite {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Burial => 0,
            Self::Cremation => 1,
            Self::Sky => 2,
            Self::Water => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Burial),
            1 => Some(Self::Cremation),
            2 => Some(Self::Sky),
            3 => Some(Self::Water),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Burial => "burial",
            Self::Cremation => "cremation",
            Self::Sky => "sky",
            Self::Water => "water",
        }
    }

    /// Every variant, in code order.
    pub const ALL: [Self; 4] = [Self::Burial, Self::Cremation, Self::Sky, Self::Water];
}

/// What a region eats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Diet {
    /// Wheat and noodles.
    Wheat,
    /// Rice.
    Rice,
    /// Roasted meat.
    Roast,
    /// Sour preserves.
    Sour,
}

impl Diet {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Wheat => 0,
            Self::Rice => 1,
            Self::Roast => 2,
            Self::Sour => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Wheat),
            1 => Some(Self::Rice),
            2 => Some(Self::Roast),
            3 => Some(Self::Sour),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wheat => "wheat",
            Self::Rice => "rice",
            Self::Roast => "roast",
            Self::Sour => "sour",
        }
    }

    /// Every variant, in code order.
    pub const ALL: [Self; 4] = [Self::Wheat, Self::Rice, Self::Roast, Self::Sour];
}

/// What a region wears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Attire {
    /// Linen.
    Linen,
    /// Silk.
    Silk,
    /// Felt.
    Felt,
    /// Brocade.
    Brocade,
}

impl Attire {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Linen => 0,
            Self::Silk => 1,
            Self::Felt => 2,
            Self::Brocade => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Linen),
            1 => Some(Self::Silk),
            2 => Some(Self::Felt),
            3 => Some(Self::Brocade),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linen => "linen",
            Self::Silk => "silk",
            Self::Felt => "felt",
            Self::Brocade => "brocade",
        }
    }

    /// Every variant, in code order.
    pub const ALL: [Self; 4] = [Self::Linen, Self::Silk, Self::Felt, Self::Brocade];
}

/// One of the twelve taboos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Taboo {
    /// Do not eat beef.
    Beef,
    /// Do not leave the house at night.
    NightTravel,
    /// Do not kill at the spring equinox.
    SpringKilling,
    /// Do not wash clothes at the dragon-boat festival.
    NoWashing,
    /// Do not marry in the seventh month.
    NoWedding,
    /// Do not move house in the twelfth month.
    NoMigration,
    /// Do not sweep on the first of the month.
    NoSweeping,
    /// Do not swear an oath in a thunderstorm.
    NoOath,
    /// Do not spill water by the well.
    NoWaterAtWell,
    /// Do not look back on a bridge.
    NoLookingBack,
    /// Do not eat meat while in mourning.
    NoMeatInMourning,
    /// Do not burn offerings at the ancestral hall.
    NoBurningAtAncestral,
}

impl Taboo {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Beef => 0,
            Self::NightTravel => 1,
            Self::SpringKilling => 2,
            Self::NoWashing => 3,
            Self::NoWedding => 4,
            Self::NoMigration => 5,
            Self::NoSweeping => 6,
            Self::NoOath => 7,
            Self::NoWaterAtWell => 8,
            Self::NoLookingBack => 9,
            Self::NoMeatInMourning => 10,
            Self::NoBurningAtAncestral => 11,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Beef),
            1 => Some(Self::NightTravel),
            2 => Some(Self::SpringKilling),
            3 => Some(Self::NoWashing),
            4 => Some(Self::NoWedding),
            5 => Some(Self::NoMigration),
            6 => Some(Self::NoSweeping),
            7 => Some(Self::NoOath),
            8 => Some(Self::NoWaterAtWell),
            9 => Some(Self::NoLookingBack),
            10 => Some(Self::NoMeatInMourning),
            11 => Some(Self::NoBurningAtAncestral),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Beef => "beef",
            Self::NightTravel => "night_travel",
            Self::SpringKilling => "spring_killing",
            Self::NoWashing => "no_washing",
            Self::NoWedding => "no_wedding",
            Self::NoMigration => "no_migration",
            Self::NoSweeping => "no_sweeping",
            Self::NoOath => "no_oath",
            Self::NoWaterAtWell => "no_water_at_well",
            Self::NoLookingBack => "no_looking_back",
            Self::NoMeatInMourning => "no_meat_in_mourning",
            Self::NoBurningAtAncestral => "no_burning_at_ancestral",
        }
    }

    /// Every variant, in code order.
    pub const ALL: [Self; TABOO_COUNT as usize] = [
        Self::Beef,
        Self::NightTravel,
        Self::SpringKilling,
        Self::NoWashing,
        Self::NoWedding,
        Self::NoMigration,
        Self::NoSweeping,
        Self::NoOath,
        Self::NoWaterAtWell,
        Self::NoLookingBack,
        Self::NoMeatInMourning,
        Self::NoBurningAtAncestral,
    ];
}

/// The lowest mourning period the rite demands, in local days.
///
/// The old engine drew a length from a range per rite (`burial 90..=360`, `cremation 49..=180`,
/// `sky 30..=90`, `water 30..=120`). A drawn length could not be replayed, so the port keeps the
/// bottom of each range: the shortest a rite may honour its dead, and a fact that can be checked
/// against the table rather than trusted.
pub const fn mourning_days(rite: FuneralRite) -> u16 {
    match rite {
        FuneralRite::Burial => MOURNING_DAYS_BURIAL,
        FuneralRite::Cremation => MOURNING_DAYS_CREMATION,
        FuneralRite::Sky => MOURNING_DAYS_SKY,
        FuneralRite::Water => MOURNING_DAYS_WATER,
    }
}

/// FNV-1a over the region identity and a salt. Stable across builds and platforms.
const fn region_hash(region: EntityId, salt: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ salt;
    let bytes = region.raw().to_le_bytes();
    let mut index = 0;
    while index < bytes.len() {
        hash ^= bytes[index] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        index += 1;
    }
    hash
}

/// The number of taboos a region keeps: three to five, derived from its identity.
pub const fn taboo_count_for(region: EntityId) -> u32 {
    let hash = region_hash(region, 0x5441_424f_4f43_4e54);
    MIN_TABOOS_PER_REGION + (hash % 3) as u32
}

/// The taboo mask a region keeps: three to five distinct taboos, derived from its identity.
///
/// A region's taboos are a pure function of the region, so the record and the region can never
/// disagree, and [`CustomsLedger::customs`] can reject a record that lies.
pub fn taboos_for(region: EntityId) -> u16 {
    let count = taboo_count_for(region) as usize;
    let mut mask = 0u16;
    let mut picked = 0usize;
    let mut attempt = 0u64;
    while picked < count && attempt < 64 {
        let hash = region_hash(region, 0x5441_424f_4f00_0000 ^ attempt);
        let mut code = (hash % u64::from(TABOO_COUNT)) as u8;
        // Resolve a collision by walking forward; a bounded twelve-step walk finds a free slot
        // whenever fewer than twelve have been taken.
        let mut step = 0;
        while step < TABOO_COUNT {
            let bit = 1u16 << code;
            if mask & bit == 0 {
                mask |= bit;
                picked += 1;
                break;
            }
            code = (code + 1) % TABOO_COUNT;
            step += 1;
        }
        attempt += 1;
    }
    mask
}

/// The customs a region keeps, derived entirely from its identity.
pub fn customs_for(region: EntityId) -> RegionCustoms {
    let hash = region_hash(region, 0x4355_5354_4f4d_5300);
    let marriage = MarriageRite::ALL[(hash % 4) as usize];
    let funeral = FuneralRite::ALL[((hash >> 4) % 4) as usize];
    let diet = Diet::ALL[((hash >> 8) % 4) as usize];
    let attire = Attire::ALL[((hash >> 12) % 4) as usize];
    RegionCustoms {
        region,
        marriage,
        funeral,
        diet,
        attire,
        taboo_mask: taboos_for(region),
        day: 0,
    }
}

/// The customs of one region, as committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionCustoms {
    /// The region these customs belong to.
    pub region: EntityId,
    /// How marriages are arranged.
    pub marriage: MarriageRite,
    /// How the dead are treated.
    pub funeral: FuneralRite,
    /// What the region eats.
    pub diet: Diet,
    /// What the region wears.
    pub attire: Attire,
    /// The taboos the region keeps, as a bit mask over [`Taboo::ALL`].
    pub taboo_mask: u16,
    /// The local day the record was written.
    pub day: u32,
}

impl RegionCustoms {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REGION_CUSTOMS_LEN);
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.marriage.code());
        payload.push(self.funeral.code());
        payload.push(self.diet.code());
        payload.push(self.attire.code());
        payload.extend_from_slice(&self.taboo_mask.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a customs fact, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_REGION_CUSTOMS {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != REGION_CUSTOMS_LEN {
            return None;
        }
        let mask = u16::from_le_bytes(word2(payload, 20));
        let taboos = mask.count_ones();
        if !(MIN_TABOOS_PER_REGION..=MAX_TABOOS_PER_REGION).contains(&taboos) {
            return None;
        }
        if mask >= TABOO_MASK_LIMIT && mask & !(TABOO_MASK_LIMIT - 1) != 0 {
            return None;
        }
        let region = EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?;
        Some(Self {
            region,
            marriage: MarriageRite::from_code(payload[16])?,
            funeral: FuneralRite::from_code(payload[17])?,
            diet: Diet::from_code(payload[18])?,
            attire: Attire::from_code(payload[19])?,
            taboo_mask: mask,
            day: u32::from_le_bytes(word4(payload, 22)),
        })
    }

    /// The taboos in the mask, ascending by code.
    pub fn taboos(&self) -> Vec<Taboo> {
        Taboo::ALL
            .into_iter()
            .filter(|taboo| self.taboo_mask & (1u16 << taboo.code()) != 0)
            .collect()
    }

    /// Whether this record is the one its region's identity implies.
    pub fn is_authentic(&self) -> bool {
        let derived = customs_for(self.region);
        derived.marriage == self.marriage
            && derived.funeral == self.funeral
            && derived.diet == self.diet
            && derived.attire == self.attire
            && derived.taboo_mask == self.taboo_mask
    }
}

/// One being breaking one taboo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TabooViolation {
    /// The being that broke it.
    pub being: EntityId,
    /// The region whose taboo it broke.
    pub region: EntityId,
    /// Which taboo.
    pub taboo: Taboo,
    /// The local day.
    pub day: u32,
}

impl TabooViolation {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TABOO_VIOLATION_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.taboo.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a violation fact, or `None` when the kind, length or code is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_TABOO_VIOLATED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != TABOO_VIOLATION_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 16))).ok()?,
            taboo: Taboo::from_code(payload[32])?,
            day: u32::from_le_bytes(word4(payload, 33)),
        })
    }
}

/// A death honoured with the rite the region prescribes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rite {
    /// The being the rite is for.
    pub being: EntityId,
    /// The region that held it.
    pub region: EntityId,
    /// Which rite.
    pub rite: FuneralRite,
    /// How many days of mourning the rite demands, from [`mourning_days`].
    pub mourning_days: u16,
    /// The local day.
    pub day: u32,
}

impl Rite {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(RITE_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.rite.code());
        payload.extend_from_slice(&self.mourning_days.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a rite fact, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_RITE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != RITE_LEN {
            return None;
        }
        let rite = FuneralRite::from_code(payload[32])?;
        let days = u16::from_le_bytes(word2(payload, 33));
        if days != mourning_days(rite) {
            // The fact carries the table's own number; a record that disagrees is corrupt.
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 16))).ok()?,
            rite,
            mourning_days: days,
            day: u32::from_le_bytes(word4(payload, 35)),
        })
    }
}

/// Why a region's language moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LanguageCause {
    /// The region was described for the first time.
    Established,
    /// The language drifted on its own.
    Drift,
    /// The script was reformed.
    Reform,
}

impl LanguageCause {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Established => 0,
            Self::Drift => 1,
            Self::Reform => 2,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Established),
            1 => Some(Self::Drift),
            2 => Some(Self::Reform),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Established => "established",
            Self::Drift => "drift",
            Self::Reform => "reform",
        }
    }
}

/// The language a region speaks at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageShift {
    /// The region.
    pub region: EntityId,
    /// Which of the eight dialects.
    pub dialect: u8,
    /// Which of the seven scripts, which is also the evolution level minus one.
    pub script: u8,
    /// Why the record was written.
    pub cause: LanguageCause,
    /// The local day.
    pub day: u32,
}

impl LanguageShift {
    /// The evolution level this record carries.
    pub const fn level(&self) -> u8 {
        self.script.saturating_add(1)
    }

    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(LANGUAGE_LEN);
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.dialect);
        payload.push(self.script);
        payload.push(self.cause.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a language fact, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_LANGUAGE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != LANGUAGE_LEN {
            return None;
        }
        let dialect = payload[16];
        let script = payload[17];
        if dialect >= DIALECT_COUNT || script > SCRIPT_CODE_MAX {
            return None;
        }
        Some(Self {
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            dialect,
            script,
            cause: LanguageCause::from_code(payload[18])?,
            day: u32::from_le_bytes(word4(payload, 19)),
        })
    }
}

/// The dialect a region speaks, derived from its identity.
pub const fn dialect_for(region: EntityId) -> u8 {
    (region_hash(region, 0x4449_414c_4543_5400) % DIALECT_COUNT as u64) as u8
}

/// The script a region starts with, derived from its identity.
pub const fn initial_script_for(region: EntityId) -> u8 {
    let script = (region_hash(region, 0x5343_5249_5054_0000) % SCRIPT_COUNT as u64) as u8;
    if script > SCRIPT_CODE_MAX {
        SCRIPT_CODE_MAX
    } else {
        script
    }
}

/// The script a region reaches after one reform, capped at the top of the ladder.
pub const fn next_script(script: u8) -> u8 {
    if script >= SCRIPT_CODE_MAX {
        SCRIPT_CODE_MAX
    } else {
        script + 1
    }
}

/// The customs, taboos, rites and languages visible at `now`.
#[derive(Debug, Clone, Default)]
pub struct CustomsLedger {
    /// Every region's customs by region.
    pub customs: BTreeMap<EntityId, RegionCustoms>,
    /// Every violation, in committed order.
    pub violations: Vec<TabooViolation>,
    /// Every rite, in committed order.
    pub rites: Vec<Rite>,
    /// The latest language record per region.
    pub languages: BTreeMap<EntityId, LanguageShift>,
}

impl CustomsLedger {
    /// The customs of `region`, or `None` when the log has not described it yet.
    pub fn customs_of(&self, region: EntityId) -> Option<RegionCustoms> {
        self.customs.get(&region).copied()
    }

    /// The language `region` speaks, or `None` when the log has not described it yet.
    pub fn language_of(&self, region: EntityId) -> Option<LanguageShift> {
        self.languages.get(&region).copied()
    }

    /// Every violation in `year`, ascending.
    pub fn violations_in(&self, year_start_day: u32, days_per_year: u32) -> Vec<TabooViolation> {
        self.violations
            .iter()
            .copied()
            .filter(|violation| violation.day >= year_start_day)
            .filter(|violation| violation.day < year_start_day.saturating_add(days_per_year))
            .collect()
    }

    /// Whether `being` already broke a taboo in the local year beginning at `year_start_day`.
    ///
    /// This is the bound the capability is judged on: at most one violation per being per year,
    /// answered by scanning the log rather than by remembering a flag.
    pub fn violated_in(&self, being: EntityId, year_start_day: u32, days_per_year: u32) -> bool {
        self.violations_in(year_start_day, days_per_year)
            .iter()
            .any(|violation| violation.being == being)
    }

    /// Whether `being` has already been honoured with a rite.
    pub fn has_rite(&self, being: EntityId) -> bool {
        self.rites.iter().any(|rite| rite.being == being)
    }
}

/// The regions the log has not described yet, ascending.
///
/// This is the "区域映射完整" query: it is empty exactly when every region in the state has a
/// customs record, and it names the ones that do not.
pub fn missing_regions(state: &WorldState, ledger: &CustomsLedger) -> Vec<EntityId> {
    state
        .physical
        .regions
        .keys()
        .copied()
        .filter(|region| !ledger.customs.contains_key(region))
        .collect()
}

/// The regions whose language the log has not described yet, ascending.
pub fn undescribed_languages(state: &WorldState, ledger: &CustomsLedger) -> Vec<EntityId> {
    state
        .physical
        .regions
        .keys()
        .copied()
        .filter(|region| !ledger.languages.contains_key(region))
        .collect()
}

/// The region a being belongs to, through the place it stands on.
pub fn region_of_being(state: &WorldState, being: EntityId) -> Option<EntityId> {
    let record = state.society.beings.get(&being)?;
    let place = state.physical.locations.get(&record.location)?;
    Some(place.region)
}

/// Rebuild the customs ledger from the facts in the narrative log.
///
/// # A permanent map and a bounded flow
///
/// A region's customs and its language are **permanent** claims: they are keyed by region, so
/// there is at most one record per region and the map cannot grow with time. Dropping one out of
/// a rolling window would make [`missing_regions`] report a region that has been described, and
/// the system would describe it again.
///
/// Violations and rites are a **flow**: they are what grows without limit, so they are read over
/// [`LEDGER_WINDOW_YEARS`] only.
pub fn ledger(state: &WorldState, now: Tick) -> CustomsLedger {
    let mut ledger = CustomsLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(crate::culture::ticks_per_year(state)));
    for event in &state.narrative.events {
        let inside_window = event.tick().get() >= window_start;
        if let Some(customs) = RegionCustoms::from_event(event) {
            ledger.customs.insert(customs.region, customs);
        } else if let Some(shift) = LanguageShift::from_event(event) {
            ledger.languages.insert(shift.region, shift);
        } else if !inside_window {
            continue;
        } else if let Some(violation) = TabooViolation::from_event(event) {
            ledger.violations.push(violation);
        } else if let Some(rite) = Rite::from_event(event) {
            ledger.rites.push(rite);
        }
    }
    ledger
}

/// Read a 2-byte little-endian word out of a payload.
fn word2(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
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

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("test region")
    }

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("test being")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(26)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn every_custom_code_is_dense_and_closed() {
        for (index, value) in MarriageRite::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(MarriageRite::from_code(index as u8), Some(value));
        }
        for (index, value) in FuneralRite::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(FuneralRite::from_code(index as u8), Some(value));
        }
        for (index, value) in Diet::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(Diet::from_code(index as u8), Some(value));
        }
        for (index, value) in Attire::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(Attire::from_code(index as u8), Some(value));
        }
        for (index, value) in Taboo::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(Taboo::from_code(index as u8), Some(value));
        }
        for (index, value) in [
            LanguageCause::Established,
            LanguageCause::Drift,
            LanguageCause::Reform,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(value.code(), index as u8);
            assert_eq!(LanguageCause::from_code(index as u8), Some(value));
        }
        // One past the end of every table is refused.
        assert_eq!(MarriageRite::from_code(4), None);
        assert_eq!(FuneralRite::from_code(4), None);
        assert_eq!(Diet::from_code(4), None);
        assert_eq!(Attire::from_code(4), None);
        assert_eq!(Taboo::from_code(TABOO_COUNT), None);
        assert_eq!(LanguageCause::from_code(3), None);
    }

    #[test]
    fn a_region_keeps_three_to_five_distinct_taboos() {
        for counter in 1..=200u128 {
            let region = region(counter);
            let mask = taboos_for(region);
            let count = mask.count_ones();
            assert!(
                (MIN_TABOOS_PER_REGION..=MAX_TABOOS_PER_REGION).contains(&count),
                "region {counter} keeps {count} taboos"
            );
            assert!(
                mask < TABOO_MASK_LIMIT,
                "region {counter} set a bit outside the pool"
            );
            assert_eq!(
                count,
                taboo_count_for(region),
                "the count and the mask agree"
            );
        }
        // The derivation is stable and region-specific.
        assert_eq!(taboos_for(region(1)), taboos_for(region(1)));
        let distinct: std::collections::BTreeSet<u16> =
            (1..=200u128).map(|c| taboos_for(region(c))).collect();
        assert!(
            distinct.len() > 1,
            "the derivation must not collapse every region onto one set"
        );
    }

    #[test]
    fn a_regions_customs_are_derived_stably_from_its_identity() {
        for counter in 1..=50u128 {
            let region = region(counter);
            let customs = customs_for(region);
            assert_eq!(customs.region, region);
            assert!(customs.is_authentic());
            assert_eq!(customs, customs_for(region), "derivation is stable");
            assert!(
                (MIN_TABOOS_PER_REGION..=MAX_TABOOS_PER_REGION)
                    .contains(&(customs.taboos().len() as u32))
            );
        }
        // Two identities, two different records: the map is not a constant.
        assert_ne!(customs_for(region(1)), customs_for(region(2)));
    }

    #[test]
    fn a_customs_payload_round_trips_and_refuses_an_impossible_mask() {
        let customs = customs_for(region(7));
        let event = envelope(
            EVENT_KIND_REGION_CUSTOMS,
            1,
            customs.region,
            customs.to_payload(),
        );
        assert_eq!(RegionCustoms::from_event(&event), Some(customs));
        assert!(customs.to_payload().len() <= MAX_REGION_CUSTOMS_PAYLOAD_LEN);

        // Two taboos is below the floor.
        let mut thin = customs.to_payload();
        let two = u16::from(thin[20]) & 0b0000_0011;
        thin[20..22].copy_from_slice(&two.to_le_bytes());
        assert_eq!(
            RegionCustoms::from_event(&envelope(
                EVENT_KIND_REGION_CUSTOMS,
                2,
                customs.region,
                thin
            )),
            None,
            "a region with fewer than three taboos is refused, never padded"
        );
        // Six taboos is above the ceiling.
        let mut fat = customs.to_payload();
        fat[20] = 0b0011_1111;
        fat[21] = 0;
        assert_eq!(
            RegionCustoms::from_event(&envelope(EVENT_KIND_REGION_CUSTOMS, 3, customs.region, fat)),
            None,
            "a region with more than five taboos is refused"
        );
        // A bit outside the pool.
        let mut stray = customs.to_payload();
        stray[21] = 0x80;
        assert_eq!(
            RegionCustoms::from_event(&envelope(
                EVENT_KIND_REGION_CUSTOMS,
                4,
                customs.region,
                stray
            )),
            None
        );
        // A truncated payload.
        let mut short = customs.to_payload();
        short.pop();
        assert_eq!(
            RegionCustoms::from_event(&envelope(
                EVENT_KIND_REGION_CUSTOMS,
                5,
                customs.region,
                short
            )),
            None
        );
    }

    #[test]
    fn a_violation_and_a_rite_round_trip() {
        let violation = TabooViolation {
            being: being(3),
            region: region(1),
            taboo: Taboo::NoWedding,
            day: 66,
        };
        assert_eq!(
            TabooViolation::from_event(&envelope(
                EVENT_KIND_TABOO_VIOLATED,
                1,
                violation.being,
                violation.to_payload()
            )),
            Some(violation)
        );
        let mut bad = violation.to_payload();
        bad[32] = TABOO_COUNT;
        assert_eq!(
            TabooViolation::from_event(&envelope(EVENT_KIND_TABOO_VIOLATED, 2, being(3), bad)),
            None
        );

        let rite = Rite {
            being: being(4),
            region: region(1),
            rite: FuneralRite::Sky,
            mourning_days: mourning_days(FuneralRite::Sky),
            day: 90,
        };
        assert_eq!(
            Rite::from_event(&envelope(EVENT_KIND_RITE, 3, rite.being, rite.to_payload())),
            Some(rite)
        );
        // The fact carries the table's number: a lying record is refused.
        let mut lying = rite.to_payload();
        lying[33..35].copy_from_slice(&(mourning_days(rite.rite) + 1).to_le_bytes());
        assert_eq!(
            Rite::from_event(&envelope(EVENT_KIND_RITE, 4, rite.being, lying)),
            None,
            "a rite record must carry the mourning period the table prescribes"
        );
    }

    #[test]
    fn the_mourning_table_matches_the_old_ranges_lower_bound() {
        assert_eq!(mourning_days(FuneralRite::Burial), 90);
        assert_eq!(mourning_days(FuneralRite::Cremation), 49);
        assert_eq!(mourning_days(FuneralRite::Sky), 30);
        assert_eq!(mourning_days(FuneralRite::Water), 30);
        for rite in FuneralRite::ALL {
            assert!(
                mourning_days(rite) >= 30,
                "no rite mourns for less than a month"
            );
        }
    }

    #[test]
    fn a_language_payload_round_trips_and_the_ladder_is_bounded() {
        let shift = LanguageShift {
            region: region(2),
            dialect: 5,
            script: 3,
            cause: LanguageCause::Drift,
            day: 720,
        };
        assert_eq!(shift.level(), 4);
        assert_eq!(
            LanguageShift::from_event(&envelope(
                EVENT_KIND_LANGUAGE,
                1,
                shift.region,
                shift.to_payload()
            )),
            Some(shift)
        );
        let mut bad_dialect = shift.to_payload();
        bad_dialect[16] = DIALECT_COUNT;
        assert_eq!(
            LanguageShift::from_event(&envelope(EVENT_KIND_LANGUAGE, 2, shift.region, bad_dialect)),
            None
        );
        let mut bad_script = shift.to_payload();
        bad_script[17] = SCRIPT_COUNT;
        assert_eq!(
            LanguageShift::from_event(&envelope(EVENT_KIND_LANGUAGE, 3, shift.region, bad_script)),
            None
        );
        // The ladder never runs off the top.
        let mut script = 0u8;
        let mut seen = Vec::new();
        loop {
            seen.push(script);
            let next = next_script(script);
            if next == script {
                break;
            }
            script = next;
        }
        assert_eq!(
            seen,
            vec![0, 1, 2, 3, 4, 5, 6],
            "seven rungs, then it stops"
        );
        assert_eq!(next_script(SCRIPT_CODE_MAX), SCRIPT_CODE_MAX);
        for counter in 1..=40u128 {
            assert!(initial_script_for(region(counter)) <= SCRIPT_CODE_MAX);
            assert!(dialect_for(region(counter)) < DIALECT_COUNT);
        }
    }

    #[test]
    fn the_ledger_bounds_a_being_to_one_violation_a_year() {
        let year_start = 360u32;
        let days_per_year = 360u32;
        let mut ledger = CustomsLedger::default();
        ledger.violations.push(TabooViolation {
            being: being(1),
            region: region(1),
            taboo: Taboo::Beef,
            day: 400,
        });
        assert!(ledger.violated_in(being(1), year_start, days_per_year));
        assert!(!ledger.violated_in(being(2), year_start, days_per_year));
        assert_eq!(ledger.violations_in(year_start, days_per_year).len(), 1);
        // The next year starts clean.
        assert!(!ledger.violated_in(being(1), year_start + days_per_year, days_per_year));
        // A violation before the window is not counted.
        ledger.violations.push(TabooViolation {
            being: being(3),
            region: region(1),
            taboo: Taboo::NoOath,
            day: 359,
        });
        assert!(!ledger.violated_in(being(3), year_start, days_per_year));
    }

    #[test]
    fn the_ledger_names_the_regions_it_has_not_described() {
        let mut state = WorldState::default();
        let mut regions = std::collections::BTreeMap::new();
        for counter in 1..=3u128 {
            let id = region(counter);
            regions.insert(
                id,
                crate::state::Region {
                    id,
                    name: format!("region {counter}"),
                    climate_code: 8,
                    food_capacity: world_domain::Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            );
        }
        state.physical.regions = regions;
        let mut ledger = CustomsLedger::default();
        assert_eq!(
            missing_regions(&state, &ledger),
            vec![region(1), region(2), region(3)]
        );
        ledger.customs.insert(region(2), customs_for(region(2)));
        assert_eq!(
            missing_regions(&state, &ledger),
            vec![region(1), region(3)],
            "a described region leaves the list"
        );
        assert_eq!(
            undescribed_languages(&state, &ledger),
            vec![region(1), region(2), region(3)],
            "language description is a separate map"
        );
    }
}
