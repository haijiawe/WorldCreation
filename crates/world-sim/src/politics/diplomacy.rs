//! Diplomacy: envoys, marriage alliances and treaties between factions (CAP-066).
//!
//! This is the fact layer behind [`crate::systems::diplomacy_system`]. A relation is **not** a
//! field: [`crate::state::WorldState`] has no relation table and a faction has no stance, so
//! "how do factions one and two feel about each other today" is a fold over the envoy records.
//!
//! # The old table, ported
//!
//! The old engine reviewed every pair of factions once a season (`SEASON_DAYS = 90`) and could
//! take one of six actions: peace, alliance, marriage, aid, tribute and coercion. It emitted an
//! envoy fact, then separately an envoy result fact carrying the outcome. This port keeps all six
//! actions, the seasonal clock, both fact kinds, the neutral drift and the "long silence ends an
//! entente" threshold; the mutable `relations` map becomes a fold.
//!
//! # Two rules the fold encodes
//!
//! * **Relations decay toward neutral when nobody talks.** The old engine moved a pair two points
//!   toward zero every season in which nothing happened, and dropped anything warmer than
//!   neutrality after [`NO_CONTACT_THRESHOLD_SEASONS`] seasons of silence. Both are reproduced by
//!   [`DiplomacyLedger::relation_between`], a pure function of the pair's history and the day.
//! * **A treaty outlives the envoy.** A marriage or an alliance is a fact of its own with no
//!   expiry, so a fold can tell "they married in year three" from "they were friendly in year
//!   three".
//!
//! # Substitutions
//!
//! * **Wealth has no field.** `aid` and `tribute` moved money between factions in the old engine;
//!   factions have no purse here, so the action is recorded as a declared intent and the treasury
//!   effect stays with the caller — this module does not move money it cannot attribute.
//! * **Marriage needs two beings.** A royal marriage names one being from each faction
//!   ([`Marriage`]), picked deterministically as the lowest living member by
//!   [`lowest_living_member`]; no family structure is implied, because [`crate::state::Being`]
//!   has no kin.
//!
//! # Determinism
//!
//! Factions are visited in identifier order and pairs in `(low, high)` order, so the seasonal
//! review is a deterministic sweep; the only randomness is the owning system's stream keyed by the
//! pair.

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, Tick};

use crate::politics::{LEDGER_WINDOW_YEARS, event_matches, faction_at, id_at, word4};
use crate::state::WorldState;

/// Fact kind: an envoy was sent.
pub const EVENT_KIND_ENVOY_SENT: &str = "diplomacy.envoy_sent";
/// Fact kind: an envoy's mission resolved.
pub const EVENT_KIND_ENVOY_RESULT: &str = "diplomacy.envoy_result";
/// Fact kind: a marriage was agreed.
pub const EVENT_KIND_MARRIAGE: &str = "diplomacy.marriage";
/// Fact kind: a treaty was signed.
pub const EVENT_KIND_TREATY: &str = "diplomacy.treaty";

/// The local days in one season: the old engine reviewed relations once a season.
pub const SEASON_DAYS: u32 = 90;

/// How far a relation moves toward neutral in a season with no contact.
pub const NEUTRAL_DRIFT_PER_SEASON: i16 = 2;

/// How many seasons of silence cancel a relation warmer than neutrality.
pub const NO_CONTACT_THRESHOLD_SEASONS: u32 = 4;

/// The fewest factions needed before diplomacy exists at all.
pub const MIN_FACTIONS_FOR_DIPLOMACY: usize = 2;

/// The most envoy records one fold keeps.
pub const MAX_ENVOY_HISTORY: usize = 200;

/// The most marriage and treaty records one fold keeps.
pub const MAX_TREATY_HISTORY: usize = 200;

/// Envoy missions written per tick at most.
pub const MAX_ENVOYS_PER_TICK: usize = 2;

/// Marriage and treaty records written per tick at most.
pub const MAX_AGREEMENTS_PER_TICK: usize = 1;

/// The coldest a relation can be.
pub const RELATION_MIN: i16 = -100;

/// The warmest a relation can be.
pub const RELATION_MAX: i16 = 100;

/// The relation at or below which a pair is hostile.
pub const HOSTILE_THRESHOLD: i16 = -25;

/// The relation at or above which a pair is friendly.
pub const FRIENDLY_THRESHOLD: i16 = 40;

/// The relation at or above which an alliance becomes possible.
pub const ALLIANCE_THRESHOLD: i16 = 60;

/// Payload length of an envoy being sent: pair, action, day.
pub const ENVOY_LEN: usize = 16 + 16 + 1 + 4;

/// Payload length of an envoy result: pair, result, day.
pub const ENVOY_RESULT_LEN: usize = 16 + 16 + 1 + 4;

/// Payload length of a marriage: pair, two beings, day.
pub const MARRIAGE_LEN: usize = 16 + 16 + 16 + 16 + 4;

/// Payload length of a treaty: pair, action, day.
pub const TREATY_LEN: usize = 16 + 16 + 1 + 4;

/// What an envoy is sent to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiplomacyAction {
    /// Propose or confirm peace.
    Peace,
    /// Propose a standing alliance.
    Alliance,
    /// Propose a marriage.
    Marriage,
    /// Offer material aid.
    Aid,
    /// Offer tribute.
    Tribute,
    /// Demand submission under threat.
    Coerce,
}

impl DiplomacyAction {
    /// Every variant, in code order.
    pub const ALL: [Self; 6] = [
        Self::Peace,
        Self::Alliance,
        Self::Marriage,
        Self::Aid,
        Self::Tribute,
        Self::Coerce,
    ];

    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Peace => 0,
            Self::Alliance => 1,
            Self::Marriage => 2,
            Self::Aid => 3,
            Self::Tribute => 4,
            Self::Coerce => 5,
        }
    }

    /// Decode a byte code, or `None` outside the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Peace),
            1 => Some(Self::Alliance),
            2 => Some(Self::Marriage),
            3 => Some(Self::Aid),
            4 => Some(Self::Tribute),
            5 => Some(Self::Coerce),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Peace => "peace",
            Self::Alliance => "alliance",
            Self::Marriage => "marriage",
            Self::Aid => "aid",
            Self::Tribute => "tribute",
            Self::Coerce => "coerce",
        }
    }

    /// The relation change this action applies when it lands.
    ///
    /// Coercion is the only action that costs standing; aid and tribute are modest gains; an
    /// alliance or a marriage is the strongest short of nothing at all. The numbers are the old
    /// engine's intent expressed in one place rather than scattered through a switch.
    pub const fn relation_delta(self) -> i16 {
        match self {
            Self::Peace => 8,
            Self::Alliance => 20,
            Self::Marriage => 25,
            Self::Aid => 12,
            Self::Tribute => 6,
            Self::Coerce => -18,
        }
    }
}

/// How an envoy's mission ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EnvoyResult {
    /// The other side agreed.
    Accepted,
    /// The other side declined.
    Refused,
    /// The envoy never arrived.
    Lost,
}

impl EnvoyResult {
    /// Every variant, in code order.
    pub const ALL: [Self; 3] = [Self::Accepted, Self::Refused, Self::Lost];

    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Accepted => 0,
            Self::Refused => 1,
            Self::Lost => 2,
        }
    }

    /// Decode a byte code, or `None` outside the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Accepted),
            1 => Some(Self::Refused),
            2 => Some(Self::Lost),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Refused => "refused",
            Self::Lost => "lost",
        }
    }

    /// Whether the mission changed anything.
    pub const fn landed(self) -> bool {
        matches!(self, Self::Accepted)
    }
}

/// One envoy mission: `from` sent `to` an `action` on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Envoy {
    /// The sending faction; always the lower identifier of the pair.
    pub from: EntityId,
    /// The receiving faction; always the higher identifier of the pair.
    pub to: EntityId,
    /// What the envoy was sent to do.
    pub action: DiplomacyAction,
    /// The local day of the mission.
    pub day: u32,
}

impl Envoy {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ENVOY_LEN);
        payload.extend_from_slice(&self.from.raw().to_le_bytes());
        payload.extend_from_slice(&self.to.raw().to_le_bytes());
        payload.push(self.action.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an envoy, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_ENVOY_SENT, ENVOY_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let from = faction_at(payload, 0)?;
        let to = faction_at(payload, 16)?;
        if from >= to {
            return None;
        }
        Some(Self {
            from,
            to,
            action: DiplomacyAction::from_code(payload[32])?,
            day: u32::from_le_bytes(word4(payload, 33)),
        })
    }

    /// Whether the mission was between `a` and `b`, in either direction.
    pub fn involves(&self, a: EntityId, b: EntityId) -> bool {
        (self.from == a && self.to == b) || (self.from == b && self.to == a)
    }
}

/// One envoy result: the mission between two factions ended as `result` on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EnvoyOutcome {
    /// The pair, low identifier first.
    pub pair: (EntityId, EntityId),
    /// How the mission ended.
    pub result: EnvoyResult,
    /// The local day of the outcome.
    pub day: u32,
}

impl EnvoyOutcome {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ENVOY_RESULT_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.push(self.result.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an outcome, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_ENVOY_RESULT, ENVOY_RESULT_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let first = faction_at(payload, 0)?;
        let second = faction_at(payload, 16)?;
        if first >= second {
            return None;
        }
        Some(Self {
            pair: (first, second),
            result: EnvoyResult::from_code(payload[32])?,
            day: u32::from_le_bytes(word4(payload, 33)),
        })
    }

    /// Whether this outcome is about the pair `(a, b)` in either direction.
    pub fn about(&self, a: EntityId, b: EntityId) -> bool {
        (self.pair.0 == a && self.pair.1 == b) || (self.pair.0 == b && self.pair.1 == a)
    }
}

/// One marriage between two factions, naming one being from each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Marriage {
    /// The pair, low identifier first.
    pub pair: (EntityId, EntityId),
    /// The being offered by the low faction.
    pub first: EntityId,
    /// The being offered by the high faction.
    pub second: EntityId,
    /// The local day of the marriage.
    pub day: u32,
}

impl Marriage {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(MARRIAGE_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.extend_from_slice(&self.first.raw().to_le_bytes());
        payload.extend_from_slice(&self.second.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a marriage, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_MARRIAGE, MARRIAGE_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let first_faction = faction_at(payload, 0)?;
        let second_faction = faction_at(payload, 16)?;
        if first_faction >= second_faction {
            return None;
        }
        let first = id_at(payload, 32)?;
        let second = id_at(payload, 48)?;
        if first.kind() != EntityKind::Being
            || second.kind() != EntityKind::Being
            || first == second
        {
            return None;
        }
        Some(Self {
            pair: (first_faction, second_faction),
            first,
            second,
            day: u32::from_le_bytes(word4(payload, 64)),
        })
    }

    /// Whether this marriage joins the pair `(a, b)` in either direction.
    pub fn joins(&self, a: EntityId, b: EntityId) -> bool {
        (self.pair.0 == a && self.pair.1 == b) || (self.pair.0 == b && self.pair.1 == a)
    }
}

/// One standing treaty between two factions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Treaty {
    /// The pair, low identifier first.
    pub pair: (EntityId, EntityId),
    /// Which kind of treaty this is.
    pub action: DiplomacyAction,
    /// The local day it was signed.
    pub day: u32,
}

impl Treaty {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TREATY_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.push(self.action.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a treaty, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_TREATY, TREATY_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let first = faction_at(payload, 0)?;
        let second = faction_at(payload, 16)?;
        if first >= second {
            return None;
        }
        let action = DiplomacyAction::from_code(payload[32])?;
        // Only peace and alliance are standing agreements; the other four are missions, and
        // filing a raid as a treaty would let it outlive its own envoy.
        if !matches!(action, DiplomacyAction::Peace | DiplomacyAction::Alliance) {
            return None;
        }
        Some(Self {
            pair: (first, second),
            action,
            day: u32::from_le_bytes(word4(payload, 33)),
        })
    }
}

/// A relation between two factions, clamped to [`RELATION_MIN`]`..=`[`RELATION_MAX`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Relation(i16);

impl Relation {
    /// The neutral relation.
    pub const NEUTRAL: Self = Self(0);

    /// Build a relation, clamping into the legal range rather than refusing.
    pub const fn new(points: i16) -> Self {
        if points < RELATION_MIN {
            Self(RELATION_MIN)
        } else if points > RELATION_MAX {
            Self(RELATION_MAX)
        } else {
            Self(points)
        }
    }

    /// The points on the scale.
    pub const fn points(self) -> i16 {
        self.0
    }

    /// Move `step` points toward neutral, never overshooting.
    pub const fn drift_toward_neutral(self, step: i16) -> Self {
        let step = if step < 0 { 0 } else { step };
        if self.0 == 0 {
            return Self::NEUTRAL;
        }
        if self.0 > 0 {
            Self::new(self.0.saturating_sub(step))
        } else {
            Self::new(self.0.saturating_add(step))
        }
    }

    /// Whether this relation is hostile.
    pub const fn hostile(self) -> bool {
        self.0 <= HOSTILE_THRESHOLD
    }

    /// Whether this relation is friendly.
    pub const fn friendly(self) -> bool {
        self.0 >= FRIENDLY_THRESHOLD
    }

    /// Whether an alliance is possible at this relation.
    pub const fn alliance_ready(self) -> bool {
        self.0 >= ALLIANCE_THRESHOLD
    }
}

/// The pair key: the smaller identifier first, so `(a, b)` and `(b, a)` fold together.
pub fn pair_key(a: EntityId, b: EntityId) -> (EntityId, EntityId) {
    if a <= b { (a, b) } else { (b, a) }
}

/// The ledger folded from the committed log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiplomacyLedger {
    /// Every envoy mission in committed order.
    pub envoys: Vec<Envoy>,
    /// Every envoy outcome in committed order.
    pub outcomes: Vec<EnvoyOutcome>,
    /// Every marriage in committed order.
    pub marriages: Vec<Marriage>,
    /// Every treaty in committed order.
    pub treaties: Vec<Treaty>,
    /// The last local day each pair was in contact.
    pub last_contact: BTreeMap<(EntityId, EntityId), u32>,
}

impl DiplomacyLedger {
    /// The relation between two factions on local day `day`.
    ///
    /// The value is the sum of every landed mission up to `day`, minus the drift of every season
    /// since the last contact, clamped to the legal range. A pair silent for
    /// [`NO_CONTACT_THRESHOLD_SEASONS`] seasons reads as neutral whatever it once was.
    pub fn relation_between(&self, a: EntityId, b: EntityId, day: u32) -> Relation {
        let pair = pair_key(a, b);
        let mut points: i16 = 0;
        for outcome in &self.outcomes {
            if outcome.about(pair.0, pair.1) && outcome.day <= day && outcome.result.landed() {
                points = points.saturating_add(self.action_delta_for(pair, outcome.day));
            }
        }
        let last = self.last_contact.get(&pair).copied().unwrap_or(0);
        let seasons_silent = seasons_between(last, day);
        if seasons_silent >= NO_CONTACT_THRESHOLD_SEASONS {
            return Relation::NEUTRAL;
        }
        let drift = i16::try_from(seasons_silent).unwrap_or(i16::MAX);
        Relation::new(points).drift_toward_neutral(drift.saturating_mul(NEUTRAL_DRIFT_PER_SEASON))
    }

    /// The relation change of the mission that landed on `day` for `pair`, or zero if none did.
    fn action_delta_for(&self, pair: (EntityId, EntityId), day: u32) -> i16 {
        self.envoys
            .iter()
            .find(|envoy| envoy.day == day && envoy.from == pair.0 && envoy.to == pair.1)
            .map_or(0, |envoy| envoy.action.relation_delta())
    }

    /// Whether the pair has a standing peace treaty.
    pub fn at_peace(&self, a: EntityId, b: EntityId) -> bool {
        let pair = pair_key(a, b);
        self.treaties
            .iter()
            .any(|treaty| treaty.pair == pair && treaty.action == DiplomacyAction::Peace)
    }

    /// Whether the pair is allied.
    pub fn allied(&self, a: EntityId, b: EntityId) -> bool {
        let pair = pair_key(a, b);
        self.treaties
            .iter()
            .any(|treaty| treaty.pair == pair && treaty.action == DiplomacyAction::Alliance)
    }

    /// Whether the pair is joined by a marriage.
    pub fn married(&self, a: EntityId, b: EntityId) -> bool {
        self.marriages.iter().any(|marriage| marriage.joins(a, b))
    }

    /// Whether the pair already sent an envoy in the local year starting at `year_start_day`.
    pub fn envoy_this_year(
        &self,
        a: EntityId,
        b: EntityId,
        year_start_day: u32,
        days_per_year: u32,
    ) -> bool {
        self.envoys.iter().any(|envoy| {
            envoy.involves(a, b)
                && envoy.day >= year_start_day
                && envoy.day < year_start_day.saturating_add(days_per_year)
        })
    }

    /// Every pair that sent an envoy in the local year starting at `year_start_day`.
    pub fn contacted_in(
        &self,
        year_start_day: u32,
        days_per_year: u32,
    ) -> Vec<(EntityId, EntityId)> {
        let end = year_start_day.saturating_add(days_per_year);
        let mut pairs: Vec<(EntityId, EntityId)> = self
            .envoys
            .iter()
            .filter(|envoy| envoy.day >= year_start_day && envoy.day < end)
            .map(|envoy| (envoy.from, envoy.to))
            .collect();
        pairs.sort_unstable();
        pairs.dedup();
        pairs
    }

    /// Every pair that has never been in contact, low identifier first.
    pub fn uncontacted(&self, factions: &[EntityId]) -> Vec<(EntityId, EntityId)> {
        let mut pairs = Vec::new();
        for (index, first) in factions.iter().enumerate() {
            for second in factions.iter().skip(index + 1) {
                let pair = pair_key(*first, *second);
                if !self.last_contact.contains_key(&pair) {
                    pairs.push(pair);
                }
            }
        }
        pairs
    }
}

/// How many whole seasons separate `from_day` and `to_day`.
pub const fn seasons_between(from_day: u32, to_day: u32) -> u32 {
    let days = to_day.saturating_sub(from_day);
    days / SEASON_DAYS
}

/// Whether local day `day` is the first day of a season.
///
/// The clock has four seasons a year, so the review happens on every quarter boundary of the local
/// calendar, including the first day of the year.
pub fn is_season_start(day: u32, days_per_year: u32) -> bool {
    if days_per_year == 0 {
        return false;
    }
    let day_of_year = day % days_per_year;
    day_of_year.is_multiple_of(SEASON_DAYS)
}

/// The lowest living member of `faction`, or `None` when it has none.
pub fn lowest_living_member(state: &WorldState, faction: EntityId) -> Option<EntityId> {
    if crate::society::faction_members(state, faction) == 0 {
        return None;
    }
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .filter(|being| crate::society::faction_of(state, being.id) == Some(faction))
        .map(|being| being.id)
        .min()
}

/// The fact kind of an envoy being sent.
///
/// # Errors
///
/// See [`EVENT_KIND_ENVOY_SENT`](EVENT_KIND_ENVOY_SENT).
pub fn envoy_sent_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_ENVOY_SENT)
}

/// The fact kind of an envoy result.
///
/// # Errors
///
/// See [`EVENT_KIND_ENVOY_RESULT`](EVENT_KIND_ENVOY_RESULT).
pub fn envoy_result_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_ENVOY_RESULT)
}

/// The fact kind of a marriage.
///
/// # Errors
///
/// See [`EVENT_KIND_MARRIAGE`](EVENT_KIND_MARRIAGE).
pub fn marriage_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_MARRIAGE)
}

/// The fact kind of a treaty.
///
/// # Errors
///
/// See [`EVENT_KIND_TREATY`](EVENT_KIND_TREATY).
pub fn treaty_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_TREATY)
}
/// Fold the diplomacy ledger from `state`'s committed log.
///
/// Envoy traffic is a flow fact read only inside [`LEDGER_WINDOW_YEARS`] of `now`; marriages and
/// treaties are permanent and read for the whole log. Each list keeps at most its `MAX_*` newest
/// records.
pub fn ledger(state: &WorldState, now: Tick) -> DiplomacyLedger {
    let days_per_year = u32::try_from(crate::culture::days_per_year(state)).unwrap_or(u32::MAX);
    let day_now = crate::culture::day_of(state, now);
    let window = u32::try_from(LEDGER_WINDOW_YEARS)
        .unwrap_or(u32::MAX)
        .saturating_mul(days_per_year);
    let window_start = day_now.saturating_sub(window);

    let mut folded = DiplomacyLedger::default();
    for event in &state.narrative.events {
        match event.kind().as_str() {
            EVENT_KIND_ENVOY_SENT => {
                if let Some(envoy) = Envoy::from_event(event)
                    && envoy.day >= window_start
                {
                    {
                        folded
                            .last_contact
                            .entry(pair_key(envoy.from, envoy.to))
                            .and_modify(|day| *day = (*day).max(envoy.day))
                            .or_insert(envoy.day);
                        folded.envoys.push(envoy);
                    }
                }
            }
            EVENT_KIND_ENVOY_RESULT => {
                if let Some(outcome) = EnvoyOutcome::from_event(event)
                    && outcome.day >= window_start
                {
                    folded.outcomes.push(outcome);
                }
            }
            EVENT_KIND_MARRIAGE => {
                if let Some(marriage) = Marriage::from_event(event) {
                    folded.marriages.push(marriage);
                }
            }
            EVENT_KIND_TREATY => {
                if let Some(treaty) = Treaty::from_event(event) {
                    folded.treaties.push(treaty);
                }
            }
            _ => {}
        }
    }
    trim_to_newest(&mut folded.envoys, MAX_ENVOY_HISTORY);
    trim_to_newest(&mut folded.outcomes, MAX_ENVOY_HISTORY);
    trim_to_newest(&mut folded.marriages, MAX_TREATY_HISTORY);
    trim_to_newest(&mut folded.treaties, MAX_TREATY_HISTORY);
    folded
}

/// Keep only the newest `cap` records of `list`.
fn trim_to_newest<T>(list: &mut Vec<T>, cap: usize) {
    let excess = list.len().saturating_sub(cap);
    if excess > 0 {
        list.drain(..excess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EventActor, EventId, EventSequence, KindId, Payload, Tick, WorldId};

    fn faction(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Faction, counter).expect("faction")
    }

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("being")
    }

    fn envelope(kind: &str, payload: &[u8]) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(3),
            EventSequence::new(1),
            KindId::new(kind).expect("kind"),
            EventActor::System(crate::systems::diplomacy_system::SYSTEM_ID),
            faction(1),
            Payload::new(payload.to_vec()),
            None,
        )
    }

    #[test]
    fn the_action_table_is_closed_and_round_trips() {
        for action in DiplomacyAction::ALL {
            assert_eq!(DiplomacyAction::from_code(action.code()), Some(action));
            assert!(!action.as_str().is_empty());
        }
        assert_eq!(DiplomacyAction::from_code(6), None);
        for result in EnvoyResult::ALL {
            assert_eq!(EnvoyResult::from_code(result.code()), Some(result));
        }
        assert_eq!(EnvoyResult::from_code(3), None);
    }

    #[test]
    fn coercion_is_the_only_action_that_costs_standing() {
        for action in DiplomacyAction::ALL {
            let delta = action.relation_delta();
            if action == DiplomacyAction::Coerce {
                assert!(delta < 0);
            } else {
                assert!(delta > 0, "{} must warm the pair", action.as_str());
            }
        }
    }

    #[test]
    fn an_envoy_round_trips_and_refuses_a_reversed_pair() {
        let envoy = Envoy {
            from: faction(1),
            to: faction(2),
            action: DiplomacyAction::Aid,
            day: 40,
        };
        let payload = envoy.to_payload();
        assert_eq!(payload.len(), ENVOY_LEN);
        assert_eq!(
            Envoy::from_event(&envelope(EVENT_KIND_ENVOY_SENT, &payload)),
            Some(envoy)
        );

        let reversed = Envoy {
            from: faction(2),
            to: faction(1),
            ..envoy
        };
        assert_eq!(
            Envoy::from_event(&envelope(EVENT_KIND_ENVOY_SENT, &reversed.to_payload())),
            None,
            "the pair is stored low-first, so a high-first envoy is not a fact"
        );
    }

    #[test]
    fn a_marriage_round_trips_and_needs_two_distinct_beings() {
        let marriage = Marriage {
            pair: (faction(1), faction(2)),
            first: being(5),
            second: being(6),
            day: 40,
        };
        let payload = marriage.to_payload();
        assert_eq!(payload.len(), MARRIAGE_LEN);
        assert_eq!(
            Marriage::from_event(&envelope(EVENT_KIND_MARRIAGE, &payload)),
            Some(marriage)
        );

        let mut broken = payload.clone();
        broken[32..48].copy_from_slice(&faction(9).raw().to_le_bytes());
        assert_eq!(
            Marriage::from_event(&envelope(EVENT_KIND_MARRIAGE, &broken)),
            None,
            "a marriage names beings, not factions"
        );

        let mut same = payload;
        same[48..64].copy_from_slice(&being(5).raw().to_le_bytes());
        assert_eq!(
            Marriage::from_event(&envelope(EVENT_KIND_MARRIAGE, &same)),
            None,
            "nobody marries themselves"
        );
    }

    #[test]
    fn only_peace_and_alliance_are_treaties() {
        for action in [DiplomacyAction::Peace, DiplomacyAction::Alliance] {
            let treaty = Treaty {
                pair: (faction(1), faction(2)),
                action,
                day: 3,
            };
            assert_eq!(
                Treaty::from_event(&envelope(EVENT_KIND_TREATY, &treaty.to_payload())),
                Some(treaty)
            );
        }
        for action in [
            DiplomacyAction::Marriage,
            DiplomacyAction::Aid,
            DiplomacyAction::Tribute,
            DiplomacyAction::Coerce,
        ] {
            let treaty = Treaty {
                pair: (faction(1), faction(2)),
                action,
                day: 3,
            };
            assert_eq!(
                Treaty::from_event(&envelope(EVENT_KIND_TREATY, &treaty.to_payload())),
                None,
                "{} is a mission, not a standing treaty",
                action.as_str()
            );
        }
    }

    #[test]
    fn the_relation_scale_clamps_and_drifts_without_overshooting() {
        assert_eq!(Relation::new(500).points(), RELATION_MAX);
        assert_eq!(Relation::new(-500).points(), RELATION_MIN);
        assert_eq!(Relation::NEUTRAL.drift_toward_neutral(5).points(), 0);
        assert_eq!(Relation::new(10).drift_toward_neutral(3).points(), 7);
        assert_eq!(Relation::new(-10).drift_toward_neutral(3).points(), -7);
        assert_eq!(Relation::new(10).drift_toward_neutral(-1).points(), 10);
        assert!(Relation::new(-40).hostile());
        assert!(Relation::new(45).friendly());
        assert!(Relation::new(65).alliance_ready());
    }

    #[test]
    fn silence_cancels_a_relation() {
        let ledger = DiplomacyLedger::default();
        assert_eq!(
            ledger.relation_between(faction(1), faction(2), 0),
            Relation::NEUTRAL
        );
    }

    #[test]
    fn a_landed_mission_warms_the_pair_until_the_silence_rule_bites() {
        let envoy = Envoy {
            from: faction(1),
            to: faction(2),
            action: DiplomacyAction::Marriage,
            day: 10,
        };
        let outcome = EnvoyOutcome {
            pair: (faction(1), faction(2)),
            result: EnvoyResult::Accepted,
            day: 10,
        };
        let ledger = DiplomacyLedger {
            envoys: vec![envoy],
            outcomes: vec![outcome],
            last_contact: [(pair_key(faction(1), faction(2)), 10u32)]
                .into_iter()
                .collect(),
            ..DiplomacyLedger::default()
        };
        assert_eq!(
            ledger.relation_between(faction(1), faction(2), 10).points(),
            DiplomacyAction::Marriage.relation_delta()
        );
        // Two seasons later, four points of drift have come off.
        assert_eq!(
            ledger
                .relation_between(faction(1), faction(2), 10 + 2 * SEASON_DAYS)
                .points(),
            DiplomacyAction::Marriage.relation_delta() - 4
        );
        // Past the silence threshold the pair reads as neutral again.
        assert_eq!(
            ledger
                .relation_between(faction(1), faction(2), 10 + 5 * SEASON_DAYS)
                .points(),
            0
        );
    }

    #[test]
    fn only_an_acceptance_warms_the_pair() {
        // A refused or a lost mission is a contact that happened and changed nothing. The
        // distinction lives in `EnvoyResult::landed`, so it has to be pinned here: relaxing it to
        // "any answer" would let a snub count as a concession and no other test would notice.
        for result in EnvoyResult::ALL {
            let envoy = Envoy {
                from: faction(1),
                to: faction(2),
                action: DiplomacyAction::Alliance,
                day: 10,
            };
            let outcome = EnvoyOutcome {
                pair: (faction(1), faction(2)),
                result,
                day: 10,
            };
            let ledger = DiplomacyLedger {
                envoys: vec![envoy],
                outcomes: vec![outcome],
                last_contact: [(pair_key(faction(1), faction(2)), 10u32)]
                    .into_iter()
                    .collect(),
                ..DiplomacyLedger::default()
            };
            let points = ledger.relation_between(faction(1), faction(2), 10).points();
            let expected = if result == EnvoyResult::Accepted {
                DiplomacyAction::Alliance.relation_delta()
            } else {
                0
            };
            assert_eq!(
                points,
                expected,
                "{} must score {}",
                result.as_str(),
                expected
            );
        }
    }

    #[test]
    fn a_season_boundary_is_a_quarter_of_the_year() {
        assert!(is_season_start(0, 360));
        assert!(is_season_start(90, 360));
        assert!(is_season_start(180, 360));
        assert!(is_season_start(270, 360));
        assert!(!is_season_start(89, 360));
        assert!(!is_season_start(0, 0));
    }

    #[test]
    fn the_pair_key_is_symmetric() {
        assert_eq!(
            pair_key(faction(1), faction(2)),
            pair_key(faction(2), faction(1))
        );
        assert_eq!(pair_key(faction(1), faction(2)), (faction(1), faction(2)));
    }

    #[test]
    fn the_trim_keeps_the_newest_records() {
        let mut list: Vec<u32> = (0..(MAX_ENVOY_HISTORY as u32 + 7)).collect();
        trim_to_newest(&mut list, MAX_ENVOY_HISTORY);
        assert_eq!(list.len(), MAX_ENVOY_HISTORY);
        assert_eq!(list.first(), Some(&7));
    }
}
