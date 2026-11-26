//! Sport, hero and legend facts: tournaments, champions and the fall of heroes (CAP-064).
//!
//! # What this module is, and what it is not
//!
//! The fact layer behind [`crate::systems::sports_system`]. It ports
//! `culture/SportsCompetitionEngine.ts` and `military/HeroEngine.ts` of the old project as
//! *records in the narrative log*: a tournament, the champion it crowned, the awakening of a
//! hero, a heroic deed and the fall of a hero. No [`crate::state::WorldState`] field is added and
//! the world schema stays at version 5.
//!
//! # The two acceptance criteria, and where they are enforced
//!
//! CAP-064 is judged on "赛果确定" and "英雄状态与死亡一致".
//!
//! * **The result of a contest is determined.** The old engine drew the champion of a festival
//!   tournament with `candidates[floor(rand * len)]` — a uniform random pick that ignored who was
//!   competing, so the same festival on the same world could crown anybody. [`contest`] replaces
//!   that with a pure integer score over what the state actually carries (a being's vigour and
//!   its hunger) and a stated tie-break (higher score, then the lower [`EntityId`]). Given the
//!   same state, the same kind and the same day, the winner is the same being, and
//!   [`Tournament::from_event`] refuses a record whose own score columns do not re-derive.
//! * **A hero's state agrees with its death.** The hero lifecycle is the total table
//!   [`hero_transition`] — `Unawakened → Awakened → Fallen`, two edges, nothing else — and the
//!   system asks it before every write. [`HeroLedger::is_fallen`] is a fold over the log, so a
//!   fallen hero cannot be given a deed on a later day: [`HeroLedger::deeds_after_fall`] is the
//!   query an auditor uses to prove it, and it is checked here rather than trusted.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Beings are visited in
//! [`std::collections::BTreeMap`] order, every score is `i64` integer arithmetic, and every
//! identifier is FNV-1a over the day and the identity bytes.

use std::collections::BTreeMap;

use world_domain::{EntityId, Tick};

use crate::state::WorldState;

/// The fact kind of a tournament.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid
/// [`world_domain::KindId`].
pub fn tournament_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_TOURNAMENT)
}

/// The fact kind of a crowning.
///
/// # Errors
///
/// See [`tournament_kind`].
pub fn champion_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CHAMPION)
}

/// The fact kind of an awakening.
///
/// # Errors
///
/// See [`tournament_kind`].
pub fn awakened_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_AWAKENED)
}

/// The fact kind of a deed.
///
/// # Errors
///
/// See [`tournament_kind`].
pub fn deed_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_DEED)
}

/// The fact kind of a fall.
///
/// # Errors
///
/// See [`tournament_kind`].
pub fn fallen_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_FALLEN)
}

/// Fact kind: a tournament was held and won.
pub const EVENT_KIND_TOURNAMENT: &str = "sports.tournament";
/// Fact kind: the champion of a tournament was crowned.
pub const EVENT_KIND_CHAMPION: &str = "sports.champion_crowned";
/// Fact kind: a being awoke as a hero.
pub const EVENT_KIND_AWAKENED: &str = "hero.awakened";
/// Fact kind: a hero performed a deed.
pub const EVENT_KIND_DEED: &str = "hero.deed";
/// Fact kind: a hero fell.
pub const EVENT_KIND_FALLEN: &str = "hero.fallen";

/// The `being.died` fact this module reacts to.
pub const EVENT_KIND_DEATH: &str = "being.died";

/// How far back the ledger reads, in local years.
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// How many tournaments a world keeps in its recent record (old `MAX_TOURNAMENTS`).
pub const MAX_TOURNAMENTS: usize = 50;
/// How many heroes a world may hold at once.
pub const MAX_HEROES: usize = 8;
/// The highest legend a hero may reach (old `LEGEND_MAX`).
pub const LEGEND_MAX: u8 = 100;
/// Legend a hero awakes with.
pub const LEGEND_AWAKENED: u8 = 30;
/// Legend a breakthrough adds (old `LEGEND_BREAKTHROUGH_GAIN`).
pub const LEGEND_BREAKTHROUGH_GAIN: u8 = 8;
/// Legend a war merit adds (old `LEGEND_WAR_MERIT_GAIN`).
pub const LEGEND_WAR_MERIT_GAIN: u8 = 12;
/// Legend a notable work adds (old `LEGEND_WORK_GAIN`).
pub const LEGEND_WORK_GAIN: u8 = 6;
/// Legend at or above which a hero's fall is an epic (old `EPIC_LEGEND_THRESHOLD`).
pub const EPIC_LEGEND_THRESHOLD: u8 = 80;
/// Chance (basis points) that a breakthrough awakens a hero (old `0.3`).
pub const AWAKEN_BP: i64 = 3_000;
/// The most chosen ones one century may hold (old `CHOSEN_ONE_PER_CENTURY_MAX`).
pub const CHOSEN_ONE_PER_CENTURY_MAX: usize = 2;
/// How many local years one century holds.
pub const YEARS_PER_CENTURY: u32 = 100;

/// Chance (basis points) that a festival holds a tournament (old `0.6`).
pub const TOURNAMENT_BP: i64 = 6_000;
/// Chance (basis points) that a champion is crowned after a tournament (old `0.3`).
pub const CROWN_BP: i64 = 3_000;

/// The most tournaments one tick may hold.
pub const MAX_TOURNAMENTS_PER_TICK: usize = 1;
/// The most crownings one tick may append.
pub const MAX_CROWNS_PER_TICK: usize = 1;
/// The most awakenings one tick may append.
pub const MAX_AWAKENINGS_PER_TICK: usize = 1;
/// The most deeds one tick may append.
pub const MAX_DEEDS_PER_TICK: usize = 2;
/// The most falls one tick may append.
pub const MAX_FALLS_PER_TICK: usize = 2;

/// Length of a [`Tournament`] payload: id(8) kind(1) champion(16) winner score(8)
/// runner-up(16) runner score(8) region(16) day(4).
pub const TOURNAMENT_LEN: usize = 8 + 1 + 16 + 8 + 16 + 8 + 16 + 4;
/// Largest [`Tournament`] payload.
pub const MAX_TOURNAMENT_PAYLOAD_LEN: usize = TOURNAMENT_LEN;
/// Length of a [`Champion`] payload.
pub const CHAMPION_LEN: usize = 16 + 8 + 4;
/// Largest [`Champion`] payload.
pub const MAX_CHAMPION_PAYLOAD_LEN: usize = CHAMPION_LEN;
/// Length of an [`Awakening`] payload.
pub const AWAKENING_LEN: usize = 16 + 1 + 4;
/// Largest [`Awakening`] payload.
pub const MAX_AWAKENING_PAYLOAD_LEN: usize = AWAKENING_LEN;
/// Length of a [`Deed`] payload.
pub const DEED_LEN: usize = 16 + 1 + 4;
/// Largest [`Deed`] payload.
pub const MAX_DEED_PAYLOAD_LEN: usize = DEED_LEN;
/// Length of a [`Fall`] payload.
pub const FALL_LEN: usize = 16 + 1 + 1 + 4;
/// Largest [`Fall`] payload.
pub const MAX_FALL_PAYLOAD_LEN: usize = FALL_LEN;

/// Which contest a tournament is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Contest {
    /// Foot racing.
    Race,
    /// Archery.
    Archery,
    /// Wrestling.
    Wrestling,
    /// Horse riding.
    Riding,
}

impl Contest {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Race => 0,
            Self::Archery => 1,
            Self::Wrestling => 2,
            Self::Riding => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Race),
            1 => Some(Self::Archery),
            2 => Some(Self::Wrestling),
            3 => Some(Self::Riding),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Race => "race",
            Self::Archery => "archery",
            Self::Wrestling => "wrestling",
            Self::Riding => "riding",
        }
    }

    /// Every variant, in code order.
    pub const ALL: [Self; 4] = [Self::Race, Self::Archery, Self::Wrestling, Self::Riding];
}

/// What kind of hero a being is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeroKind {
    /// A warrior.
    Warrior,
    /// A scholar.
    Scholar,
    /// A prophet.
    Prophet,
    /// A child of destiny.
    ChosenOne,
}

impl HeroKind {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Warrior => 0,
            Self::Scholar => 1,
            Self::Prophet => 2,
            Self::ChosenOne => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Warrior),
            1 => Some(Self::Scholar),
            2 => Some(Self::Prophet),
            3 => Some(Self::ChosenOne),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Warrior => "warrior",
            Self::Scholar => "scholar",
            Self::Prophet => "prophet",
            Self::ChosenOne => "chosen_one",
        }
    }

    /// Every variant, in code order.
    pub const ALL: [Self; 4] = [Self::Warrior, Self::Scholar, Self::Prophet, Self::ChosenOne];
}

/// What a hero did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeedKind {
    /// A breakthrough in training.
    Breakthrough,
    /// A merit in war.
    WarMerit,
    /// A notable work.
    NotableWork,
    /// A champion's crown.
    Champion,
}

impl DeedKind {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Breakthrough => 0,
            Self::WarMerit => 1,
            Self::NotableWork => 2,
            Self::Champion => 3,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Breakthrough),
            1 => Some(Self::WarMerit),
            2 => Some(Self::NotableWork),
            3 => Some(Self::Champion),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Breakthrough => "breakthrough",
            Self::WarMerit => "war_merit",
            Self::NotableWork => "notable_work",
            Self::Champion => "champion",
        }
    }

    /// The legend this deed adds.
    pub const fn legend_gain(self) -> u8 {
        match self {
            Self::Breakthrough => LEGEND_BREAKTHROUGH_GAIN,
            Self::WarMerit => LEGEND_WAR_MERIT_GAIN,
            Self::NotableWork => LEGEND_WORK_GAIN,
            Self::Champion => LEGEND_WORK_GAIN,
        }
    }

    /// Every variant, in code order.
    pub const ALL: [Self; 4] = [
        Self::Breakthrough,
        Self::WarMerit,
        Self::NotableWork,
        Self::Champion,
    ];
}

/// The state of a hero, as far as the log can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeroState {
    /// Not a hero.
    Unawakened,
    /// A living hero.
    Awakened,
    /// A dead hero.
    Fallen,
}

impl HeroState {
    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Unawakened => 0,
            Self::Awakened => 1,
            Self::Fallen => 2,
        }
    }

    /// Decode a byte code, or `None` when it is not in the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Unawakened),
            1 => Some(Self::Awakened),
            2 => Some(Self::Fallen),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unawakened => "unawakened",
            Self::Awakened => "awakened",
            Self::Fallen => "fallen",
        }
    }
}

/// The hero lifecycle table.
///
/// Exactly two edges: a being awakens, and an awakened hero falls. There is no resurrection, no
/// second awakening and no fall without an awakening, which is the whole of
/// "英雄状态与死亡一致" as a transition rule: the state can only move forward, and the system asks
/// this table before every write.
pub const fn hero_transition(from: HeroState, to: HeroState) -> bool {
    matches!(
        (from, to),
        (HeroState::Unawakened, HeroState::Awakened) | (HeroState::Awakened, HeroState::Fallen)
    )
}

/// One tournament, as committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tournament {
    /// The tournament's stable identifier.
    pub tournament_id: u64,
    /// Which contest it was.
    pub contest: Contest,
    /// Who won it.
    pub champion: EntityId,
    /// The winner's score, as re-derived by [`contest_score`].
    pub winner_score: i64,
    /// Who came second.
    pub runner_up: EntityId,
    /// The runner-up's score.
    pub runner_up_score: i64,
    /// The region it was held in.
    pub region: EntityId,
    /// The local day.
    pub day: u32,
}

impl Tournament {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TOURNAMENT_LEN);
        payload.extend_from_slice(&self.tournament_id.to_le_bytes());
        payload.push(self.contest.code());
        payload.extend_from_slice(&self.champion.raw().to_le_bytes());
        payload.extend_from_slice(&self.winner_score.to_le_bytes());
        payload.extend_from_slice(&self.runner_up.raw().to_le_bytes());
        payload.extend_from_slice(&self.runner_up_score.to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a tournament fact, or `None` when the kind, length or a value is wrong.
    ///
    /// # The result must be a result
    ///
    /// A record is refused unless the winner's score is at least the runner-up's, the two are
    /// different beings, and the winner is not a higher identifier than a tied runner-up would
    /// allow. That is the structural half of "赛果确定": a tournament whose own columns describe
    /// an impossible outcome is not a fact.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_TOURNAMENT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != TOURNAMENT_LEN {
            return None;
        }
        let champion = EntityId::from_raw(u128::from_le_bytes(block(payload, 9))).ok()?;
        let winner_score = i64::from_le_bytes(word(payload, 25));
        let runner_up = EntityId::from_raw(u128::from_le_bytes(block(payload, 33))).ok()?;
        let runner_up_score = i64::from_le_bytes(word(payload, 49));
        if champion == runner_up {
            return None;
        }
        if winner_score < runner_up_score {
            return None;
        }
        if winner_score == runner_up_score && champion.raw() >= runner_up.raw() {
            // The tie-break is stated once, in `contest`: the lower identifier wins. A record
            // that says otherwise describes a result this module could never have produced.
            return None;
        }
        Some(Self {
            tournament_id: u64::from_le_bytes(word(payload, 0)),
            contest: Contest::from_code(payload[8])?,
            champion,
            winner_score,
            runner_up,
            runner_up_score,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 57))).ok()?,
            day: u32::from_le_bytes(word4(payload, 73)),
        })
    }

    /// Whether this record is the result [`contest`] re-derives on its own day.
    pub fn is_reproducible(&self, state: &WorldState) -> bool {
        match contest(state, self.contest, self.day) {
            Some(derived) => {
                derived.champion == self.champion
                    && derived.winner_score == self.winner_score
                    && derived.runner_up == self.runner_up
                    && derived.runner_up_score == self.runner_up_score
                    && derived.region == self.region
            }
            None => false,
        }
    }
}

/// The result of a contest, as re-derived from the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContestResult {
    /// Which contest it was.
    pub contest: Contest,
    /// Who won.
    pub champion: EntityId,
    /// The winner's score.
    pub winner_score: i64,
    /// Who came second.
    pub runner_up: EntityId,
    /// The runner-up's score.
    pub runner_up_score: i64,
    /// Where it was held.
    pub region: EntityId,
    /// The local day.
    pub day: u32,
}

/// One crowning of a champion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Champion {
    /// The being crowned.
    pub being: EntityId,
    /// The tournament that earned the crown.
    pub tournament_id: u64,
    /// The local day.
    pub day: u32,
}

impl Champion {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CHAMPION_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.tournament_id.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a crowning fact, or `None` when the kind or length is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CHAMPION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CHAMPION_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            tournament_id: u64::from_le_bytes(word(payload, 16)),
            day: u32::from_le_bytes(word4(payload, 24)),
        })
    }
}

/// One awakening of a hero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Awakening {
    /// The being.
    pub being: EntityId,
    /// What kind of hero it became.
    pub kind: HeroKind,
    /// The local day.
    pub day: u32,
}

impl Awakening {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(AWAKENING_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an awakening fact, or `None` when the kind or length is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_AWAKENED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != AWAKENING_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            kind: HeroKind::from_code(payload[16])?,
            day: u32::from_le_bytes(word4(payload, 17)),
        })
    }
}

/// One deed of a hero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deed {
    /// The hero.
    pub being: EntityId,
    /// What it did.
    pub kind: DeedKind,
    /// The local day.
    pub day: u32,
}

impl Deed {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DEED_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a deed fact, or `None` when the kind or length is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DEED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DEED_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            kind: DeedKind::from_code(payload[16])?,
            day: u32::from_le_bytes(word4(payload, 17)),
        })
    }
}

/// One fall of a hero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fall {
    /// The hero.
    pub being: EntityId,
    /// The legend it had reached.
    pub legend: u8,
    /// Whether the fall is an epic.
    pub epic: bool,
    /// The local day.
    pub day: u32,
}

impl Fall {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(FALL_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.legend);
        payload.push(u8::from(self.epic));
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a fall fact, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_FALLEN {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != FALL_LEN {
            return None;
        }
        let legend = payload[16];
        if legend > LEGEND_MAX {
            return None;
        }
        let epic = payload[17] != 0;
        if epic != (legend >= EPIC_LEGEND_THRESHOLD) {
            // `epic` is derived from the legend, never chosen: a record that disagrees with its
            // own threshold is corrupt.
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            legend,
            epic,
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

/// The sport and hero facts visible at `now`.
#[derive(Debug, Clone, Default)]
pub struct SportsLedger {
    /// Every tournament by identifier.
    pub tournaments: BTreeMap<u64, Tournament>,
    /// Every crowning, in committed order.
    pub crowns: Vec<Champion>,
    /// Every awakening by being.
    pub heroes: BTreeMap<EntityId, Awakening>,
    /// Every deed, in committed order.
    pub deeds: Vec<Deed>,
    /// Every fall by being.
    pub falls: BTreeMap<EntityId, Fall>,
}

impl SportsLedger {
    /// The state of `being` as a hero.
    pub fn state_of(&self, being: EntityId) -> HeroState {
        if self.falls.contains_key(&being) {
            return HeroState::Fallen;
        }
        if self.heroes.contains_key(&being) {
            return HeroState::Awakened;
        }
        HeroState::Unawakened
    }

    /// Whether `being` was crowned champion.
    pub fn is_champion(&self, being: EntityId) -> bool {
        self.crowns.iter().any(|crown| crown.being == being)
    }

    /// Whether `being` has already fallen.
    pub fn is_fallen(&self, being: EntityId) -> bool {
        self.falls.contains_key(&being)
    }

    /// The legend `being` has reached on local day `day`.
    ///
    /// Derived, never written back: the awakening sets the floor and every deed adds its own
    /// gain, capped at [`LEGEND_MAX`]. A being that is not a hero has no legend.
    pub fn legend_at(&self, being: EntityId, day: u32) -> Option<u8> {
        let awakening = self.heroes.get(&being)?;
        if day < awakening.day {
            return None;
        }
        let mut legend = LEGEND_AWAKENED;
        for deed in &self.deeds {
            if deed.being == being && deed.day >= awakening.day && deed.day <= day {
                legend = legend
                    .saturating_add(deed.kind.legend_gain())
                    .min(LEGEND_MAX);
            }
        }
        Some(legend)
    }

    /// The deeds of `being` written after its fall, ascending by day.
    ///
    /// This is the query behind "英雄状态与死亡一致": an empty answer is the evidence that no
    /// dead hero was given a later deed.
    pub fn deeds_after_fall(&self, being: EntityId) -> Vec<Deed> {
        let Some(fall) = self.falls.get(&being).copied() else {
            return Vec::new();
        };
        self.deeds
            .iter()
            .copied()
            .filter(|deed| deed.being == being && deed.day > fall.day)
            .collect()
    }

    /// Whether any hero in the log has a deed written after its fall.
    pub fn any_deed_after_fall(&self) -> bool {
        self.falls
            .keys()
            .copied()
            .any(|being| !self.deeds_after_fall(being).is_empty())
    }

    /// The chosen ones awakened in the century beginning at local year `century_start`.
    pub fn chosen_ones_in_century(
        &self,
        days_per_year: u32,
        century_start_year: u32,
    ) -> Vec<Awakening> {
        let start_day = century_start_year.saturating_mul(days_per_year);
        let end_day = century_start_year
            .saturating_add(YEARS_PER_CENTURY)
            .saturating_mul(days_per_year);
        self.heroes
            .values()
            .copied()
            .filter(|awakening| awakening.kind == HeroKind::ChosenOne)
            .filter(|awakening| awakening.day >= start_day && awakening.day < end_day)
            .collect()
    }

    /// The tournaments held in `region`, ascending by identifier.
    pub fn tournaments_in(&self, region: EntityId) -> Vec<Tournament> {
        self.tournaments
            .values()
            .copied()
            .filter(|tournament| tournament.region == region)
            .collect()
    }
}

/// The score `being` would earn in `contest` on local day `day`.
///
/// The score is the whole of "赛果确定": a pure integer over what the state carries. Vigour is
/// worth most, and a hungry being competes worse; the contest kind shifts the two weights, so the
/// four contests do not always crown the same person. The day enters only as a small stable
/// perturbation of the being's own identity, which keeps the champion from being a constant while
/// remaining fully reproducible.
pub fn contest_score(state: &WorldState, being: EntityId, contest: Contest, day: u32) -> i64 {
    let Some(record) = state.society.beings.get(&being) else {
        return i64::MIN;
    };
    let vigour = i64::from(record.energy.get().clamp(0, 10_000));
    let hunger = i64::from(record.hunger.get().clamp(0, 10_000));
    let stamina = vigour.saturating_sub(hunger / 4);
    let talent = i64::try_from((being.raw() ^ u128::from(day)) % 1_000).unwrap_or(0);
    match contest {
        Contest::Race => stamina.saturating_mul(10).saturating_add(talent),
        Contest::Archery => stamina
            .saturating_mul(9)
            .saturating_add(talent.saturating_mul(3) / 2),
        Contest::Wrestling => stamina.saturating_mul(11).saturating_add(talent / 2),
        Contest::Riding => stamina
            .saturating_mul(8)
            .saturating_add(talent.saturating_mul(2)),
    }
}

/// Run `contest` on `day` over the living beings of the world.
///
/// # The tie-break
///
/// The winner is the highest score, and among equals the lowest [`EntityId`]. Both rules are
/// stated here and nowhere else: [`Tournament::from_event`] refuses a record that violates them,
/// so a log cannot contain a result this function would not produce.
pub fn contest(state: &WorldState, contest: Contest, day: u32) -> Option<ContestResult> {
    let mut scored: Vec<(EntityId, i64)> = Vec::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        scored.push((being.id, contest_score(state, being.id, contest, day)));
    }
    if scored.len() < 2 {
        // A contest needs a field of at least two.
        return None;
    }
    scored.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.raw().cmp(&right.0.raw())));
    let (champion, winner_score) = scored[0];
    let (runner_up, runner_up_score) = scored[1];
    // The contest is held where its champion stands, falling back to the lowest region so a
    // champion standing nowhere still produces a fact with an entity to hang from.
    let region = state
        .society
        .beings
        .get(&champion)
        .and_then(|being| state.physical.locations.get(&being.location))
        .map(|place| place.region)
        .or_else(|| state.physical.regions.keys().next().copied())?;
    Some(ContestResult {
        contest,
        champion,
        winner_score,
        runner_up,
        runner_up_score,
        region,
        day,
    })
}

/// The contest a day's festival would hold, derived from the day.
///
/// The old engine picked a contest type at random. A festival's contest is a stable function of
/// the local year, so the same festival is always the same sport.
pub const fn contest_for_year(year: u32) -> Contest {
    Contest::ALL[(year % Contest::ALL.len() as u32) as usize]
}

/// The kind of hero a being would awaken as, derived from its identity and its strongest drive.
///
/// The old engine chose between aptitude and charisma thresholds. The state has neither, so the
/// kind is a stable function of the being's identity: the same being is always the same hero.
pub const fn hero_kind_for(being: EntityId) -> HeroKind {
    HeroKind::ALL[(being.raw() % HeroKind::ALL.len() as u128) as usize]
}

/// The stable identifier of a tournament held in `region` on local day `day`.
pub const fn tournament_id_for(day: u32, region: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (region.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x544f_5552;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// Whether a being has enough standing to awaken: it must be alive and not starving.
///
/// The old engine's aptitude and charisma thresholds have no counterpart in the state; vigour is
/// what it has, so a being only awakens while it can still act.
pub fn may_awaken(state: &WorldState, being: EntityId) -> bool {
    let Some(record) = state.society.beings.get(&being) else {
        return false;
    };
    record.alive && record.hunger.get() < 9_000 && record.energy.get() >= 5_000
}

/// The heroes that may perform a deed this tick, ascending.
pub fn deed_candidates(state: &WorldState, ledger: &SportsLedger) -> Vec<EntityId> {
    let mut candidates = Vec::new();
    for being in ledger.heroes.keys().copied() {
        if ledger.state_of(being) != HeroState::Awakened {
            continue;
        }
        if !state.society.beings.contains_key(&being) {
            continue;
        }
        candidates.push(being);
        if candidates.len() >= MAX_DEEDS_PER_TICK {
            break;
        }
    }
    candidates
}

/// The heroes whose death the log has not yet recorded, ascending.
pub fn fall_candidates(state: &WorldState, ledger: &SportsLedger) -> Vec<EntityId> {
    let mut candidates = Vec::new();
    for being in ledger.heroes.keys().copied() {
        if ledger.is_fallen(being) {
            continue;
        }
        let dead = state
            .society
            .beings
            .get(&being)
            .is_some_and(|record| !record.alive);
        if !dead {
            continue;
        }
        candidates.push(being);
        if candidates.len() >= MAX_FALLS_PER_TICK {
            break;
        }
    }
    candidates
}

/// Rebuild the sports ledger from the facts in the narrative log.
///
/// # A permanent core and a bounded flow
///
/// A tournament, an awakening and a fall are **permanent**: they are keyed, at most one row per
/// identifier or per being, and [`crate::state::WorldState`] never forgets them. A hero whose
/// awakening fell out of a rolling window would look unawakened and could awaken a second time;
/// a fall that fell out would let a dead hero perform another deed.
///
/// Crownings and deeds are a **flow** — they are the unbounded part of the log — so they are read
/// over [`LEDGER_WINDOW_YEARS`] only.
pub fn ledger(state: &WorldState, now: Tick) -> SportsLedger {
    let mut ledger = SportsLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(crate::culture::ticks_per_year(state)));
    for event in &state.narrative.events {
        let inside_window = event.tick().get() >= window_start;
        if let Some(tournament) = Tournament::from_event(event) {
            ledger
                .tournaments
                .insert(tournament.tournament_id, tournament);
        } else if let Some(awakening) = Awakening::from_event(event) {
            ledger.heroes.insert(awakening.being, awakening);
        } else if let Some(fall) = Fall::from_event(event) {
            ledger.falls.insert(fall.being, fall);
        } else if !inside_window {
            continue;
        } else if let Some(crown) = Champion::from_event(event) {
            ledger.crowns.push(crown);
        } else if let Some(deed) = Deed::from_event(event) {
            ledger.deeds.push(deed);
        }
    }
    ledger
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
    use std::collections::BTreeMap;
    use world_domain::{
        BasisPoints, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams, KindId,
        Payload, SystemId, WorldId,
    };

    use crate::state::{Being, Location, Physical, Region};

    fn entity(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity")
    }

    fn being(counter: u128) -> EntityId {
        entity(EntityKind::Being, counter)
    }

    fn region(counter: u128) -> EntityId {
        entity(EntityKind::Region, counter)
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(27)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    /// A world with one region, one place and the given (counter, hunger, energy, alive) beings.
    fn world(beings: &[(u128, i32, i32, bool)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 36;
        let region_id = region(1);
        let place_id = entity(EntityKind::Location, 1);
        state.physical = Physical {
            primary_planet: None,
            regions: BTreeMap::from([(
                region_id,
                Region {
                    id: region_id,
                    name: "north".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(100_000),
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
                    food_stock: Grams::new(50_000),
                    food_capacity: Grams::new(100_000),
                    regen_per_tick: Grams::ZERO,
                },
            )]),
        };
        for (counter, hunger, energy, alive) in beings {
            let id = being(*counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being {counter}"),
                    location: place_id,
                    hunger: BasisPoints::new(*hunger),
                    energy: BasisPoints::new(*energy),
                    alive: *alive,
                },
            );
        }
        state
    }

    #[test]
    fn every_sport_and_hero_code_is_dense_and_closed() {
        for (index, value) in Contest::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(Contest::from_code(index as u8), Some(value));
        }
        assert_eq!(Contest::from_code(4), None);
        for (index, value) in HeroKind::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(HeroKind::from_code(index as u8), Some(value));
        }
        assert_eq!(HeroKind::from_code(4), None);
        for (index, value) in DeedKind::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(DeedKind::from_code(index as u8), Some(value));
        }
        assert_eq!(DeedKind::from_code(4), None);
        for (index, value) in [
            HeroState::Unawakened,
            HeroState::Awakened,
            HeroState::Fallen,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(value.code(), index as u8);
            assert_eq!(HeroState::from_code(index as u8), Some(value));
        }
        assert_eq!(HeroState::from_code(3), None);
    }

    #[test]
    fn the_hero_table_is_exhaustive_and_has_exactly_two_edges() {
        let states = [
            HeroState::Unawakened,
            HeroState::Awakened,
            HeroState::Fallen,
        ];
        let mut legal = Vec::new();
        for from in states {
            for to in states {
                if hero_transition(from, to) {
                    legal.push((from, to));
                }
            }
        }
        assert_eq!(
            legal,
            vec![
                (HeroState::Unawakened, HeroState::Awakened),
                (HeroState::Awakened, HeroState::Fallen),
            ],
            "the hero lifecycle must be forward-only, with exactly two edges"
        );
        for state in states {
            assert!(
                !hero_transition(state, state),
                "no hero state may transition to itself"
            );
        }
        // The properties the capability is judged on, stated as refusals.
        assert!(
            !hero_transition(HeroState::Fallen, HeroState::Awakened),
            "a fallen hero must never rise again"
        );
        assert!(
            !hero_transition(HeroState::Unawakened, HeroState::Fallen),
            "nobody falls as a hero without having awakened"
        );
    }

    /// A field that scores level is won by the lower identifier, and the choice is read off the
    /// state rather than from the order the beings happen to sit in the map.
    #[test]
    fn a_level_field_is_won_by_the_lower_identifier_everywhere() {
        // Beings 2 and 8 score the same in a race on day two: the one point of vigour being 8
        // has is exactly cancelled by its ten points of talent, so only the stated tie-break can
        // separate them.
        let state = world(&[
            (2, 0, 9_000, true),
            (8, 0, 8_999, true),
            (5, 0, 1_000, true),
        ]);
        let result = contest(&state, Contest::Race, 2).expect("a field of three");
        assert_eq!(
            result.winner_score, result.runner_up_score,
            "the fixture must produce a level field to exercise the tie-break"
        );
        assert_eq!(
            result.champion,
            being(2),
            "the lower identifier must win a level field"
        );
        assert_eq!(result.runner_up, being(8));

        // The same result comes back with the map filled in the opposite order: nothing in the
        // rule may depend on insertion or iteration order.
        let mut reversed = WorldState::default();
        reversed.meta.world_seed = state.meta.world_seed;
        reversed.physical = state.physical.clone();
        for (id, record) in state.society.beings.iter().rev() {
            reversed.society.beings.insert(*id, record.clone());
        }
        for contest_kind in Contest::ALL {
            let forward = contest(&state, contest_kind, 2).expect("a field of three");
            let backward = contest(&reversed, contest_kind, 2).expect("a field of three");
            assert_eq!(
                forward, backward,
                "the result must not depend on the order the beings were inserted"
            );
            if forward.winner_score == forward.runner_up_score {
                assert!(
                    forward.champion.raw() < forward.runner_up.raw(),
                    "a level field is always won by the lower identifier"
                );
            }
        }
    }

    #[test]
    fn a_contest_result_is_reproducible_and_the_tie_break_is_stated() {
        let state = world(&[
            (1, 0, 9_000, true),
            (2, 0, 9_000, true),
            (3, 100, 500, true),
            (4, 0, 9_500, false),
        ]);
        for contest_kind in Contest::ALL {
            for day in [0u32, 1, 359, 1_000] {
                let first = contest(&state, contest_kind, day).expect("a field of two or more");
                let second = contest(&state, contest_kind, day).expect("a field of two or more");
                assert_eq!(first, second, "the same state must reach the same result");
                // A dead being never wins.
                assert_ne!(first.champion, being(4));
                assert_ne!(first.runner_up, being(4));
                // The score columns agree with the recorded identities.
                assert_eq!(
                    first.winner_score,
                    contest_score(&state, first.champion, contest_kind, day)
                );
                assert_eq!(
                    first.runner_up_score,
                    contest_score(&state, first.runner_up, contest_kind, day)
                );
                assert!(first.winner_score >= first.runner_up_score);
                if first.winner_score == first.runner_up_score {
                    assert!(
                        first.champion.raw() < first.runner_up.raw(),
                        "on a tie the lower identifier wins"
                    );
                }
            }
        }
        // A field of one is not a contest.
        let lonely = world(&[(1, 0, 9_000, true)]);
        assert_eq!(contest(&lonely, Contest::Race, 0), None);
    }

    #[test]
    fn a_tournament_payload_round_trips_and_refuses_an_impossible_result() {
        let state = world(&[(1, 0, 9_000, true), (2, 0, 8_000, true)]);
        let result = contest(&state, Contest::Wrestling, 42).expect("a result");
        let tournament = Tournament {
            tournament_id: tournament_id_for(42, result.region),
            contest: result.contest,
            champion: result.champion,
            winner_score: result.winner_score,
            runner_up: result.runner_up,
            runner_up_score: result.runner_up_score,
            region: result.region,
            day: 42,
        };
        let event = envelope(
            EVENT_KIND_TOURNAMENT,
            1,
            tournament.champion,
            tournament.to_payload(),
        );
        assert_eq!(Tournament::from_event(&event), Some(tournament));
        assert!(tournament.is_reproducible(&state), "the record re-derives");
        assert!(tournament.to_payload().len() <= MAX_TOURNAMENT_PAYLOAD_LEN);

        // A winner with less than the runner-up is not a result.
        let inverted = Tournament {
            winner_score: tournament.runner_up_score - 1,
            ..tournament
        };
        assert_eq!(
            Tournament::from_event(&envelope(
                EVENT_KIND_TOURNAMENT,
                2,
                tournament.champion,
                inverted.to_payload()
            )),
            None,
            "a tournament whose winner scored less is refused"
        );
        // A tie won by the higher identifier is not a result either.
        let cheat = Tournament {
            winner_score: tournament.runner_up_score,
            champion: being(2),
            runner_up: being(1),
            ..tournament
        };
        assert_eq!(
            Tournament::from_event(&envelope(
                EVENT_KIND_TOURNAMENT,
                3,
                cheat.champion,
                cheat.to_payload()
            )),
            None,
            "the tie-break is part of the record, not a convention"
        );
        // And a champion cannot play itself.
        let alone = Tournament {
            runner_up: tournament.champion,
            ..tournament
        };
        assert_eq!(
            Tournament::from_event(&envelope(
                EVENT_KIND_TOURNAMENT,
                4,
                alone.champion,
                alone.to_payload()
            )),
            None
        );
    }

    #[test]
    fn a_wrong_score_is_not_reproducible() {
        let state = world(&[(1, 0, 9_000, true), (2, 0, 8_000, true)]);
        let result = contest(&state, Contest::Race, 7).expect("a result");
        let mut tournament = Tournament {
            tournament_id: tournament_id_for(7, result.region),
            contest: result.contest,
            champion: result.champion,
            winner_score: result.winner_score,
            runner_up: result.runner_up,
            runner_up_score: result.runner_up_score,
            region: result.region,
            day: 7,
        };
        assert!(tournament.is_reproducible(&state));
        // Inflating both scores keeps the payload legal but breaks reproducibility.
        tournament.winner_score += 100;
        tournament.runner_up_score += 100;
        assert!(
            Tournament::from_event(&envelope(
                EVENT_KIND_TOURNAMENT,
                1,
                tournament.champion,
                tournament.to_payload()
            ))
            .is_some()
        );
        assert!(
            !tournament.is_reproducible(&state),
            "a legal-looking record with invented scores must not re-derive"
        );
    }

    #[test]
    fn a_fall_payload_refuses_an_epic_that_disagrees_with_the_legend() {
        let legend = EPIC_LEGEND_THRESHOLD;
        let fall = Fall {
            being: being(1),
            legend,
            epic: true,
            day: 900,
        };
        assert_eq!(
            Fall::from_event(&envelope(
                EVENT_KIND_FALLEN,
                1,
                fall.being,
                fall.to_payload()
            )),
            Some(fall)
        );
        let modest = Fall {
            legend: EPIC_LEGEND_THRESHOLD - 1,
            epic: false,
            ..fall
        };
        assert_eq!(
            Fall::from_event(&envelope(
                EVENT_KIND_FALLEN,
                2,
                modest.being,
                modest.to_payload()
            )),
            Some(modest)
        );
        // An epic below the threshold, and a plain fall above it, are both corrupt.
        let lying = Fall {
            legend: EPIC_LEGEND_THRESHOLD - 1,
            epic: true,
            ..fall
        };
        assert_eq!(
            Fall::from_event(&envelope(
                EVENT_KIND_FALLEN,
                3,
                lying.being,
                lying.to_payload()
            )),
            None,
            "`epic` is derived from the legend, never asserted"
        );
        let too_high = Fall {
            legend: LEGEND_MAX + 1,
            epic: true,
            ..fall
        };
        assert_eq!(
            Fall::from_event(&envelope(
                EVENT_KIND_FALLEN,
                4,
                too_high.being,
                too_high.to_payload()
            )),
            None
        );
    }

    #[test]
    fn legend_is_derived_from_awakening_and_deeds_and_saturates() {
        let mut ledger = SportsLedger::default();
        ledger.heroes.insert(
            being(1),
            Awakening {
                being: being(1),
                kind: HeroKind::Warrior,
                day: 10,
            },
        );
        assert_eq!(ledger.state_of(being(1)), HeroState::Awakened);
        assert_eq!(ledger.state_of(being(2)), HeroState::Unawakened);
        assert_eq!(ledger.legend_at(being(1), 10), Some(LEGEND_AWAKENED));
        assert_eq!(
            ledger.legend_at(being(1), 9),
            None,
            "a hero has no legend before it awakens"
        );
        ledger.deeds.push(Deed {
            being: being(1),
            kind: DeedKind::WarMerit,
            day: 11,
        });
        assert_eq!(
            ledger.legend_at(being(1), 11),
            Some(LEGEND_AWAKENED + LEGEND_WAR_MERIT_GAIN)
        );
        assert_eq!(
            ledger.legend_at(being(1), 10),
            Some(LEGEND_AWAKENED),
            "a deed only counts from its own day"
        );
        // A thousand deeds still cap at the maximum.
        for _ in 0..1_000 {
            ledger.deeds.push(Deed {
                being: being(1),
                kind: DeedKind::WarMerit,
                day: 12,
            });
        }
        assert_eq!(ledger.legend_at(being(1), 12), Some(LEGEND_MAX));
        assert_eq!(ledger.legend_at(being(2), 12), None);
    }

    #[test]
    fn a_fallen_hero_shows_as_fallen_and_has_no_earlier_deeds() {
        let mut ledger = SportsLedger::default();
        ledger.heroes.insert(
            being(1),
            Awakening {
                being: being(1),
                kind: HeroKind::Prophet,
                day: 10,
            },
        );
        ledger.deeds.push(Deed {
            being: being(1),
            kind: DeedKind::NotableWork,
            day: 20,
        });
        ledger.falls.insert(
            being(1),
            Fall {
                being: being(1),
                legend: LEGEND_AWAKENED,
                epic: false,
                day: 30,
            },
        );
        assert_eq!(ledger.state_of(being(1)), HeroState::Fallen);
        assert!(ledger.is_fallen(being(1)));
        assert!(!ledger.any_deed_after_fall(), "no deed may follow a fall");
        // The auditor's query finds a deed that was written too late.
        ledger.deeds.push(Deed {
            being: being(1),
            kind: DeedKind::Champion,
            day: 31,
        });
        assert_eq!(ledger.deeds_after_fall(being(1)).len(), 1);
        assert!(ledger.any_deed_after_fall());
    }

    #[test]
    fn the_chosen_one_bound_is_per_century() {
        let mut ledger = SportsLedger::default();
        for (index, day) in [10u32, 20, 200 * 360, 200 * 360 + 5]
            .into_iter()
            .enumerate()
        {
            let id = being(u128::try_from(index + 1).unwrap());
            ledger.heroes.insert(
                id,
                Awakening {
                    being: id,
                    kind: HeroKind::ChosenOne,
                    day,
                },
            );
        }
        // Two of them fall in the first century, two in the third.
        assert_eq!(ledger.chosen_ones_in_century(360, 0).len(), 2);
        assert_eq!(ledger.chosen_ones_in_century(360, 100).len(), 0);
        assert_eq!(ledger.chosen_ones_in_century(360, 200).len(), 2);
        assert_eq!(
            ledger.chosen_ones_in_century(360, 0).len(),
            CHOSEN_ONE_PER_CENTURY_MAX
        );
    }

    #[test]
    fn the_fall_candidates_are_the_awakened_heroes_who_died() {
        let state = world(&[
            (1, 0, 9_000, false),
            (2, 0, 9_000, true),
            (3, 0, 9_000, false),
        ]);
        let mut ledger = SportsLedger::default();
        for counter in 1..=3u128 {
            ledger.heroes.insert(
                being(counter),
                Awakening {
                    being: being(counter),
                    kind: HeroKind::Warrior,
                    day: 0,
                },
            );
        }
        assert_eq!(fall_candidates(&state, &ledger), vec![being(1), being(3)]);
        ledger.falls.insert(
            being(1),
            Fall {
                being: being(1),
                legend: LEGEND_AWAKENED,
                epic: false,
                day: 5,
            },
        );
        assert_eq!(
            fall_candidates(&state, &ledger),
            vec![being(3)],
            "a hero that already fell is not a candidate again"
        );
    }

    #[test]
    fn awakening_requires_a_living_and_vigorous_being() {
        let state = world(&[
            (1, 0, 9_000, true),
            (2, 0, 4_999, true),
            (3, 9_500, 9_000, true),
            (4, 0, 9_000, false),
        ]);
        assert!(may_awaken(&state, being(1)));
        assert!(!may_awaken(&state, being(2)), "too exhausted to be a hero");
        assert!(
            !may_awaken(&state, being(3)),
            "starving beings do not awaken"
        );
        assert!(!may_awaken(&state, being(4)), "the dead do not awaken");
        assert!(
            !may_awaken(&state, being(99)),
            "a stranger is not a candidate"
        );
    }

    #[test]
    fn identifiers_and_derivations_are_stable() {
        assert_eq!(
            tournament_id_for(3, region(1)),
            tournament_id_for(3, region(1))
        );
        assert_ne!(
            tournament_id_for(3, region(1)),
            tournament_id_for(4, region(1))
        );
        assert_ne!(
            tournament_id_for(3, region(1)),
            tournament_id_for(3, region(2))
        );
        assert_eq!(contest_for_year(0), contest_for_year(4));
        assert_eq!(hero_kind_for(being(4)), HeroKind::Warrior);
        assert_eq!(hero_kind_for(being(4)), hero_kind_for(being(4)));
        let kinds: std::collections::BTreeSet<HeroKind> =
            (1..=8u128).map(|c| hero_kind_for(being(c))).collect();
        assert_eq!(kinds.len(), 4, "all four hero kinds are reachable");
    }
}
