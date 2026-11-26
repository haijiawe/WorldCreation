//! The dynasty cycle: four phases, the mandate of heaven, civil war and succession (CAP-067).
//!
//! This is the fact layer behind [`crate::systems::dynasty_system`]. The old engine kept a single
//! mutable dynasty object — `phase`, `power`, `treasury`, `mandateScore`, `eraName` — and advanced
//! it in place. [`crate::state::WorldState`] has no such object: [`crate::state::Polity`] carries a
//! schema version and a treasury, a faction carries a name and a membership, and nothing carries a
//! phase or a mandate.
//!
//! # What replaces the mutable object
//!
//! Four fact kinds, one per transition, and a fold that reconstructs the object from them:
//!
//! * [`EVENT_KIND_ASCENDED`] — a dynasty came to power, with the power it took office at;
//! * [`EVENT_KIND_TURN`] — a phase change from one phase to the next;
//! * [`EVENT_KIND_MANDATE`] — the mandate moved, and why;
//! * [`EVENT_KIND_EXTINCT`] — the dynasty fell, and why;
//! * [`EVENT_KIND_SUCCESSOR`] — the mandate passed to another faction.
//!
//! A phase is therefore `last turn's target, or Founding if there was none`; the mandate is
//! `last mandate fact, grown by the monthly rule`, and nothing about the cycle can be altered by a
//! restart, because a restart cannot rewrite a committed fact.
//!
//! # Two rules that need history
//!
//! The old engine declined a dynasty when `power` had dropped by thirty from where it stood, which
//! is a **derivative over time**, not a level. A fold has the history to compute it: the ascension
//! fact records the power the dynasty began at, and the current power comes from
//! [`crate::politics::power_score`]. The same is true of lavishness — one roll a year against the
//! mandate — which the owning system performs once per year behind the day gate.
//!
//! # Substitutions
//!
//! * **Power is derived.** Standings are the faction's member strength ([`crate::politics::power_score`]),
//!   not a number the engine nudges.
//! * **Treasury is the world's, not the dynasty's.** The old engine's `treasury` was the dynasty's
//!   purse; here it is [`crate::state::Polity::treasury`], shared with the market levy. A dynasty
//!   is poor when the world is poor — a semantic downgrade, recorded here rather than hidden.
//! * **Mood is absent.** The old engine raised the mood of dynasty members for thirty days after a
//!   change of house. [`crate::state::Being`] has no mood field, so the aftermath is recorded as a
//!   [`EVENT_KIND_SUCCESSOR`] fact and nothing downstream reads it yet.
//!
//! # Determinism
//!
//! Every list is ordered by committed sequence, every loop is capped, and the only randomness is
//! the owning system's stream keyed by the dynasty's faction.

use world_domain::{EntityId, EventEnvelope, Tick};

use crate::politics::{
    BP_SCALE, LEDGER_WINDOW_YEARS, event_matches, faction_at, half, id_at, word4,
};
use crate::state::WorldState;

/// Fact kind: a dynasty came to power.
pub const EVENT_KIND_ASCENDED: &str = "politics.dynasty_ascended";
/// Fact kind: a dynasty changed phase.
pub const EVENT_KIND_TURN: &str = "politics.dynasty_turn";
/// Fact kind: the mandate moved.
pub const EVENT_KIND_MANDATE: &str = "politics.mandate";
/// Fact kind: a dynasty fell.
pub const EVENT_KIND_EXTINCT: &str = "politics.dynasty_extinct";
/// Fact kind: the mandate passed to another house.
pub const EVENT_KIND_SUCCESSOR: &str = "politics.successor";
/// Fact kind: a civil war settled which house rules.
pub const EVENT_KIND_CIVIL_WAR: &str = "politics.civil_war";

/// Payload length of an ascension: faction, era, day, power.
pub const ASCENSION_LEN: usize = 16 + 1 + 4 + 1;

/// Payload length of a turn: faction, from, to, day, power.
pub const TURN_LEN: usize = 16 + 1 + 1 + 4 + 1;

/// Payload length of a mandate fact: faction, points, cause, day.
pub const MANDATE_LEN: usize = 16 + 2 + 1 + 4;

/// Payload length of an extinction: faction, cause, day.
pub const EXTINCTION_LEN: usize = 16 + 1 + 4;

/// Payload length of a succession: outgoing faction, incoming faction, day.
pub const SUCCESSION_LEN: usize = 16 + 16 + 4;

/// Payload length of a civil war: winner, loser, day.
pub const CIVIL_WAR_LEN: usize = 16 + 16 + 4;

/// The lowest mandate.
pub const MANDATE_MIN: u16 = 0;

/// The highest mandate.
pub const MANDATE_MAX: u16 = 100;

/// How much mandate a month of orderly rule restores.
pub const MANDATE_GROWTH_PER_MONTH: u16 = 5;

/// The mandate a house banks on the day it takes power.
///
/// The mandate is a fold: [`DynastyLedger::mandate_of`] grows it from the last recorded point,
/// and a house with no recorded mandate reads [`MANDATE_MIN`], which is also the extinction
/// threshold. A founding therefore has to seed the ledger, or every dynasty would be extinct on
/// the morning after it ascended. Three months of orderly rule is the founding bank.
pub const MANDATE_FOUNDING: u16 = MANDATE_GROWTH_PER_MONTH * 3;

/// The old engine's month, in local days.
pub const DAYS_PER_MONTH: u32 = 30;

/// The per-mille chance a year of splendour squanders the mandate.
pub const LAVISHNESS_PROBABILITY_BP: i64 = 1_000;

/// How much mandate a year of splendour costs.
pub const LAVISHNESS_COST: u16 = 10;

/// How much mandate a dynasty can spend to survive one collapse.
pub const MANDATE_RELIEF_COST: u16 = 30;

/// The mandate a dynasty must hold before it can spend relief at all.
pub const MANDATE_RELIEF_MIN: u16 = 80;

/// The standing a house needs before it can take the throne.
pub const FOUNDING_POWER: u8 = 40;

/// The treasury a house needs before it can take the throne.
pub const FOUNDING_TREASURY: i64 = 60;

/// The standing at which a dynasty is considered in its prime.
pub const FLOURISHING_POWER: u8 = 60;

/// The mandate a dynasty needs to be considered in its prime.
pub const FLOURISHING_MANDATE: u16 = 60;

/// How far standing must fall from the ascension level before decline.
pub const DECLINE_POWER_DROP: u8 = 30;

/// The treasury below which a dynasty is in decline.
pub const DECLINE_TREASURY: i64 = 30;

/// The standing below which a dynasty falls.
pub const EXTINCT_POWER: u8 = 10;

/// How many days of turmoil follow a change of house.
pub const TURMOIL_DAYS: u32 = 30;

/// Turns a single tick may record.
pub const MAX_TURNS_PER_TICK: usize = 1;

/// The most records of one kind a fold keeps.
pub const MAX_RECORDS_PER_KIND: usize = 2_048;

/// The era names a new house may take, indexed deterministically.
pub const ERA_NAMES: [&str; 8] = [
    "Kaiyuan",
    "Tianbao",
    "Yongle",
    "Zhengtong",
    "Shaowu",
    "Chongzhen",
    "Kangxi",
    "Xianfeng",
];

/// The phase of a dynasty cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DynastyPhase {
    /// The house has just taken power.
    Founding,
    /// The house is at its height.
    Flourishing,
    /// The house is losing its grip.
    Declining,
    /// The house has fallen.
    Extinct,
}

impl DynastyPhase {
    /// Every phase, in cycle order.
    pub const ALL: [Self; 4] = [
        Self::Founding,
        Self::Flourishing,
        Self::Declining,
        Self::Extinct,
    ];

    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Founding => 0,
            Self::Flourishing => 1,
            Self::Declining => 2,
            Self::Extinct => 3,
        }
    }

    /// Decode a byte code, or `None` outside the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Founding),
            1 => Some(Self::Flourishing),
            2 => Some(Self::Declining),
            3 => Some(Self::Extinct),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Founding => "founding",
            Self::Flourishing => "flourishing",
            Self::Declining => "declining",
            Self::Extinct => "extinct",
        }
    }

    /// Whether the house still rules.
    pub const fn is_living(self) -> bool {
        !matches!(self, Self::Extinct)
    }
}

/// Why a dynasty changed phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DynastyCause {
    /// The house reached its prime.
    Prime,
    /// Standing collapsed from the ascension level.
    PowerCollapse,
    /// The world ran out of money.
    EmptyTreasury,
    /// The ruling faction dissolved.
    FactionDissolved,
    /// The mandate ran out.
    MandateExhausted,
}

impl DynastyCause {
    /// Every cause, in code order.
    pub const ALL: [Self; 5] = [
        Self::Prime,
        Self::PowerCollapse,
        Self::EmptyTreasury,
        Self::FactionDissolved,
        Self::MandateExhausted,
    ];

    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Prime => 0,
            Self::PowerCollapse => 1,
            Self::EmptyTreasury => 2,
            Self::FactionDissolved => 3,
            Self::MandateExhausted => 4,
        }
    }

    /// Decode a byte code, or `None` outside the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Prime),
            1 => Some(Self::PowerCollapse),
            2 => Some(Self::EmptyTreasury),
            3 => Some(Self::FactionDissolved),
            4 => Some(Self::MandateExhausted),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Prime => "prime",
            Self::PowerCollapse => "power-collapse",
            Self::EmptyTreasury => "empty-treasury",
            Self::FactionDissolved => "faction-dissolved",
            Self::MandateExhausted => "mandate-exhausted",
        }
    }
}

/// Why the mandate moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MandateCause {
    /// Monthly orderly rule restored part of it.
    Growth,
    /// A year of splendour spent part of it.
    Lavishness,
    /// The dynasty paid to survive a collapse.
    Relief,
}

impl MandateCause {
    /// Every cause, in code order.
    pub const ALL: [Self; 3] = [Self::Growth, Self::Lavishness, Self::Relief];

    /// The stable byte code.
    pub const fn code(self) -> u8 {
        match self {
            Self::Growth => 0,
            Self::Lavishness => 1,
            Self::Relief => 2,
        }
    }

    /// Decode a byte code, or `None` outside the closed set.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Growth),
            1 => Some(Self::Lavishness),
            2 => Some(Self::Relief),
            _ => None,
        }
    }

    /// The stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Growth => "growth",
            Self::Lavishness => "lavishness",
            Self::Relief => "relief",
        }
    }

    /// Whether this change moves the mandate up.
    pub const fn raises(self) -> bool {
        matches!(self, Self::Growth)
    }
}

/// A house taking power: which faction, which era name, on what day, from what standing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dynastic {
    /// The ruling faction.
    pub faction: EntityId,
    /// The index into [`ERA_NAMES`].
    pub era: u8,
    /// The local day the house took power.
    pub day: u32,
    /// The standing it took office at.
    pub power: u8,
}

impl Dynastic {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ASCENSION_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.push(self.era);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.power);
        payload
    }

    /// Decode an ascension, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_ASCENDED, ASCENSION_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let faction = faction_at(payload, 0)?;
        let era = payload[16];
        if usize::from(era) >= ERA_NAMES.len() {
            return None;
        }
        let day = u32::from_le_bytes(word4(payload, 17));
        let power = payload[21];
        if power > 100 {
            return None;
        }
        Some(Self {
            faction,
            era,
            day,
            power,
        })
    }

    /// The era name this house took.
    pub fn era_name(&self) -> &'static str {
        ERA_NAMES.get(usize::from(self.era)).copied().unwrap_or("")
    }
}

/// A phase change: from `from` to `to` on `day`, at the standing then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DynastyTurn {
    /// The dynasty that turned.
    pub faction: EntityId,
    /// The phase it left.
    pub from: DynastyPhase,
    /// The phase it entered.
    pub to: DynastyPhase,
    /// The local day of the turn.
    pub day: u32,
    /// The standing at the turn.
    pub power: u8,
}

impl DynastyTurn {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TURN_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.push(self.from.code());
        payload.push(self.to.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.power);
        payload
    }

    /// Decode a turn, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_TURN, TURN_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let faction = faction_at(payload, 0)?;
        let from = DynastyPhase::from_code(payload[16])?;
        let to = DynastyPhase::from_code(payload[17])?;
        // The cycle only runs forward: primary successions go up a phase, and nothing re-enters
        // Founding except a brand new house, which is an ascension rather than a turn.
        if to <= from || to == DynastyPhase::Founding {
            return None;
        }
        let day = u32::from_le_bytes(word4(payload, 18));
        let power = payload[22];
        if power > 100 {
            return None;
        }
        Some(Self {
            faction,
            from,
            to,
            day,
            power,
        })
    }
}

/// The mandate of a house at a moment, and why it last moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mandate {
    /// The dynasty the mandate belongs to.
    pub faction: EntityId,
    /// Mandate points, `0..=100`.
    pub points: u16,
    /// Why the mandate last moved.
    pub cause: MandateCause,
    /// The local day of the movement.
    pub day: u32,
}

impl Mandate {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(MANDATE_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.extend_from_slice(&self.points.to_le_bytes());
        payload.push(self.cause.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a mandate fact, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_MANDATE, MANDATE_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let faction = faction_at(payload, 0)?;
        let points = u16::from_le_bytes(half(payload, 16));
        if points > MANDATE_MAX {
            return None;
        }
        Some(Self {
            faction,
            points,
            cause: MandateCause::from_code(payload[18])?,
            day: u32::from_le_bytes(word4(payload, 19)),
        })
    }
}

/// A dynasty falling, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fall {
    /// The dynasty that fell.
    pub faction: EntityId,
    /// Why it fell.
    pub cause: DynastyCause,
    /// The local day it fell.
    pub day: u32,
}

impl Fall {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXTINCTION_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.push(self.cause.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a fall, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_EXTINCT, EXTINCTION_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let faction = faction_at(payload, 0)?;
        let cause = DynastyCause::from_code(payload[16])?;
        if cause == DynastyCause::Prime {
            return None;
        }
        Some(Self {
            faction,
            cause,
            day: u32::from_le_bytes(word4(payload, 17)),
        })
    }
}

/// The mandate passing from one house to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Succession {
    /// The house that lost the mandate.
    pub from: EntityId,
    /// The house that took it.
    pub to: EntityId,
    /// The local day of the change.
    pub day: u32,
}

impl Succession {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(SUCCESSION_LEN);
        payload.extend_from_slice(&self.from.raw().to_le_bytes());
        payload.extend_from_slice(&self.to.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a succession, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_SUCCESSOR, SUCCESSION_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let from = faction_at(payload, 0)?;
        let to = faction_at(payload, 16)?;
        if from == to {
            return None;
        }
        Some(Self {
            from,
            to,
            day: u32::from_le_bytes(word4(payload, 32)),
        })
    }
}

/// A civil war between two houses: who won, who lost, when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CivilWar {
    /// The house that won.
    pub winner: EntityId,
    /// The house that lost.
    pub loser: EntityId,
    /// The local day it ended.
    pub day: u32,
}

impl CivilWar {
    /// Encode this fact as payload bytes.
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CIVIL_WAR_LEN);
        payload.extend_from_slice(&self.winner.raw().to_le_bytes());
        payload.extend_from_slice(&self.loser.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a civil war, or `None` when the kind, length or a value is wrong.
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_CIVIL_WAR, CIVIL_WAR_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let winner = faction_at(payload, 0)?;
        let loser = faction_at(payload, 16)?;
        if winner == loser {
            return None;
        }
        Some(Self {
            winner,
            loser,
            day: u32::from_le_bytes(word4(payload, 32)),
        })
    }
}

/// The state of a dynasty at one moment, folded out of the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DynastySignal {
    /// The dynasty this describes.
    pub faction: EntityId,
    /// Its phase.
    pub phase: DynastyPhase,
    /// Its mandate.
    pub mandate: u16,
    /// Its current standing.
    pub power: u8,
    /// The standing it took office at.
    pub founded_power: u8,
    /// The era name index.
    pub era: u8,
}

impl DynastySignal {
    /// How far standing has fallen from the ascension level.
    pub fn power_drop(&self) -> u8 {
        self.founded_power.saturating_sub(self.power)
    }

    /// Whether the house still rules.
    pub fn is_living(&self) -> bool {
        self.phase.is_living()
    }
}

/// The dynasty ledger folded from the committed log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DynastyLedger {
    /// Every ascension in committed order.
    pub ascensions: Vec<Dynastic>,
    /// Every turn in committed order.
    pub turns: Vec<DynastyTurn>,
    /// Every mandate fact in committed order.
    pub mandates: Vec<Mandate>,
    /// Every fall in committed order.
    pub falls: Vec<Fall>,
    /// Every succession in committed order.
    pub successions: Vec<Succession>,
    /// Every civil war in committed order.
    pub civil_wars: Vec<CivilWar>,
}

impl DynastyLedger {
    /// The ruling house, or `None` when nobody has taken power yet.
    pub fn current(&self) -> Option<EntityId> {
        self.ascensions
            .iter()
            .rev()
            .map(|ascension| ascension.faction)
            .find(|faction| !self.is_extinct(*faction))
    }

    /// The ascension of `faction`, if it ever took power.
    pub fn ascension_of(&self, faction: EntityId) -> Option<Dynastic> {
        self.ascensions
            .iter()
            .find(|ascension| ascension.faction == faction)
            .copied()
    }

    /// The phase of `faction`: the last turn it entered, else Founding.
    pub fn phase_of(&self, faction: EntityId) -> Option<DynastyPhase> {
        self.ascension_of(faction)?;
        let mut phase = DynastyPhase::Founding;
        for turn in &self.turns {
            if turn.faction == faction {
                phase = turn.to;
            }
        }
        Some(phase)
    }

    /// Whether `faction` has fallen.
    pub fn is_extinct(&self, faction: EntityId) -> bool {
        self.falls.iter().any(|fall| fall.faction == faction)
    }

    /// Why `faction` fell, if it did.
    pub fn fall_of(&self, faction: EntityId) -> Option<Fall> {
        self.falls
            .iter()
            .find(|fall| fall.faction == faction)
            .copied()
    }

    /// The last mandate fact of `faction`.
    pub fn last_mandate_of(&self, faction: EntityId) -> Option<Mandate> {
        self.mandates
            .iter()
            .rev()
            .find(|mandate| mandate.faction == faction)
            .copied()
    }

    /// The mandate of `faction` on local day `day`: its last fact, grown monthly, capped.
    ///
    /// Growth is capped at [`MANDATE_MAX`], so a long peace cannot bank more mandate than the
    /// scale allows; spending is never undone by growth, which is why this is a fold and not a
    /// running total.
    pub fn mandate_of(&self, faction: EntityId, day: u32) -> u16 {
        let Some(last) = self.last_mandate_of(faction) else {
            return MANDATE_MIN;
        };
        let grown = mandate_growth(day.saturating_sub(last.day));
        if last.cause.raises() {
            last.points.saturating_add(grown).min(MANDATE_MAX)
        } else {
            // After a spend or a squander the mandate starts recovering from the new level.
            last.points.saturating_add(grown).min(MANDATE_MAX)
        }
    }

    /// The last succession, if the mandate ever changed hands.
    pub fn last_succession(&self) -> Option<Succession> {
        self.successions.last().copied()
    }

    /// Every house that has fallen, ascending by the day it fell.
    pub fn fallen(&self) -> Vec<(EntityId, u32)> {
        self.falls
            .iter()
            .map(|fall| (fall.faction, fall.day))
            .collect()
    }

    /// The signal for `faction` on local day `day`, or `None` when it never took power.
    pub fn signal(&self, faction: EntityId, power: u8, day: u32) -> Option<DynastySignal> {
        let ascension = self.ascension_of(faction)?;
        Some(DynastySignal {
            faction,
            phase: self.phase_of(faction).unwrap_or(DynastyPhase::Founding),
            mandate: self.mandate_of(faction, day),
            power,
            founded_power: ascension.power,
            era: ascension.era,
        })
    }
}

/// The mandate a dynasty regains over `days` of orderly rule, capped per month.
pub const fn mandate_growth(days: u32) -> u16 {
    let months = (days / DAYS_PER_MONTH) as u16;
    let grown = months.saturating_mul(MANDATE_GROWTH_PER_MONTH);
    if grown > MANDATE_MAX {
        MANDATE_MAX
    } else {
        grown
    }
}

/// Whether `power` and `treasury` are enough for a new house to take the throne.
pub const fn can_found(power: u8, treasury: i64) -> bool {
    power >= FOUNDING_POWER && treasury >= FOUNDING_TREASURY
}

/// Whether a dynasty in its prime may be called flourishing.
pub const fn can_flourish(power: u8, mandate: u16) -> bool {
    power >= FLOURISHING_POWER && mandate >= FLOURISHING_MANDATE
}

/// Whether a dynasty has fallen far enough to be extinct.
pub const fn should_fall(power: u8, treasury: i64, mandate: u16) -> Option<DynastyCause> {
    if mandate == MANDATE_MIN {
        return Some(DynastyCause::MandateExhausted);
    }
    if power < EXTINCT_POWER {
        return Some(DynastyCause::PowerCollapse);
    }
    if treasury < DECLINE_TREASURY {
        return None;
    }
    None
}

/// Whether a dynasty has slipped into decline: standing down by [`DECLINE_POWER_DROP`] from
/// where it stood, or the world's treasury under [`DECLINE_TREASURY`].
pub const fn should_decline(founded_power: u8, power: u8, treasury: i64) -> Option<DynastyCause> {
    if treasury < DECLINE_TREASURY {
        return Some(DynastyCause::EmptyTreasury);
    }
    if founded_power.saturating_sub(power) >= DECLINE_POWER_DROP {
        return Some(DynastyCause::PowerCollapse);
    }
    None
}

/// Whether a dynasty may spend mandate to survive one collapse.
pub const fn can_pay_relief(mandate: u16) -> bool {
    mandate >= MANDATE_RELIEF_MIN
}

/// The threshold a basis-point roll must stay under for a year of splendour to squander the
/// mandate.
///
/// The roll is drawn on the [`crate::politics::BP_SCALE`] scale, and the constant is already on
/// that scale, so this is the identity that makes the unit explicit rather than a conversion.
pub const fn lavishness_threshold_bp() -> i64 {
    let _ = BP_SCALE;
    LAVISHNESS_PROBABILITY_BP
}

/// The era index a new house takes, deterministic in the day and the faction.
pub fn era_for(day: u32, faction: EntityId) -> u8 {
    let mixed = u64::from(day).wrapping_add(faction.raw() as u64 % 8);
    u8::try_from(mixed % ERA_NAMES.len() as u64).unwrap_or(0)
}

/// The fact kind of an ascension.
///
/// # Errors
///
/// See [`EVENT_KIND_ASCENDED`](EVENT_KIND_ASCENDED).
pub fn ascension_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_ASCENDED)
}

/// The fact kind of a dynastic turn.
///
/// # Errors
///
/// See [`EVENT_KIND_TURN`](EVENT_KIND_TURN).
pub fn turn_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_TURN)
}

/// The fact kind of a mandate.
///
/// # Errors
///
/// See [`EVENT_KIND_MANDATE`](EVENT_KIND_MANDATE).
pub fn mandate_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_MANDATE)
}

/// The fact kind of an extinction.
///
/// # Errors
///
/// See [`EVENT_KIND_EXTINCT`](EVENT_KIND_EXTINCT).
pub fn fall_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_EXTINCT)
}

/// The fact kind of a succession.
///
/// # Errors
///
/// See [`EVENT_KIND_SUCCESSOR`](EVENT_KIND_SUCCESSOR).
pub fn succession_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_SUCCESSOR)
}

/// The fact kind of a civil war.
///
/// # Errors
///
/// See [`EVENT_KIND_CIVIL_WAR`](EVENT_KIND_CIVIL_WAR).
pub fn civil_war_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CIVIL_WAR)
}
/// Fold the dynasty ledger from `state`'s committed log.
///
/// Ascensions, turns, falls and successions are permanent; mandate facts are read inside
/// [`LEDGER_WINDOW_YEARS`] of `now` because the build-up rule makes older ones superseded. Each
/// list keeps at most [`MAX_RECORDS_PER_KIND`] newest records.
pub fn ledger(state: &WorldState, now: Tick) -> DynastyLedger {
    let days_per_year = u32::try_from(crate::culture::days_per_year(state)).unwrap_or(u32::MAX);
    let day_now = crate::culture::day_of(state, now);
    let window = u32::try_from(LEDGER_WINDOW_YEARS)
        .unwrap_or(u32::MAX)
        .saturating_mul(days_per_year);
    let window_start = day_now.saturating_sub(window);

    let mut folded = DynastyLedger::default();
    for event in &state.narrative.events {
        match event.kind().as_str() {
            EVENT_KIND_ASCENDED => {
                if let Some(ascension) = Dynastic::from_event(event) {
                    folded.ascensions.push(ascension);
                }
            }
            EVENT_KIND_TURN => {
                if let Some(turn) = DynastyTurn::from_event(event) {
                    folded.turns.push(turn);
                }
            }
            EVENT_KIND_MANDATE => {
                if let Some(mandate) = Mandate::from_event(event)
                    && mandate.day >= window_start
                {
                    folded.mandates.push(mandate);
                }
            }
            EVENT_KIND_EXTINCT => {
                if let Some(fall) = Fall::from_event(event) {
                    folded.falls.push(fall);
                }
            }
            EVENT_KIND_SUCCESSOR => {
                if let Some(succession) = Succession::from_event(event) {
                    folded.successions.push(succession);
                }
            }
            EVENT_KIND_CIVIL_WAR => {
                if let Some(war) = CivilWar::from_event(event) {
                    folded.civil_wars.push(war);
                }
            }
            _ => {}
        }
    }
    trim_to_newest(&mut folded.ascensions, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.turns, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.mandates, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.falls, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.successions, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.civil_wars, MAX_RECORDS_PER_KIND);
    folded
}

/// Keep only the newest `cap` records of `list`.
fn trim_to_newest<T>(list: &mut Vec<T>, cap: usize) {
    let excess = list.len().saturating_sub(cap);
    if excess > 0 {
        list.drain(..excess);
    }
}

/// The entity a dynasty fact is filed under: the world's subject region.
pub fn world_subject(state: &WorldState) -> Option<EntityId> {
    crate::politics::world_subject(state)
}

/// Read a being identifier out of a payload block, for the tests below.
#[allow(dead_code)]
fn _being_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    id_at(payload, offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityId, EntityKind, EventActor, EventId, EventSequence, KindId, Payload, Tick, WorldId,
    };

    fn faction(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Faction, counter).expect("faction")
    }

    fn envelope(kind: &str, payload: &[u8]) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(3),
            EventSequence::new(1),
            KindId::new(kind).expect("kind"),
            EventActor::System(crate::systems::dynasty_system::SYSTEM_ID),
            faction(1),
            Payload::new(payload.to_vec()),
            None,
        )
    }

    fn house() -> EntityId {
        faction(1)
    }

    #[test]
    fn the_phase_table_is_closed_and_round_trips() {
        for phase in DynastyPhase::ALL {
            assert_eq!(DynastyPhase::from_code(phase.code()), Some(phase));
            assert!(!phase.as_str().is_empty());
        }
        assert_eq!(DynastyPhase::from_code(4), None);
        assert!(DynastyPhase::Founding.is_living());
        assert!(!DynastyPhase::Extinct.is_living());
        for cause in DynastyCause::ALL {
            assert_eq!(DynastyCause::from_code(cause.code()), Some(cause));
        }
        assert_eq!(DynastyCause::from_code(5), None);
        for cause in MandateCause::ALL {
            assert_eq!(MandateCause::from_code(cause.code()), Some(cause));
        }
        assert_eq!(MandateCause::from_code(3), None);
    }

    #[test]
    fn an_ascension_round_trips_and_keeps_the_era_inside_the_table() {
        let ascension = Dynastic {
            faction: house(),
            era: 2,
            day: 40,
            power: 44,
        };
        assert_eq!(
            Dynastic::from_event(&envelope(EVENT_KIND_ASCENDED, &ascension.to_payload())),
            Some(ascension)
        );
        assert_eq!(ascension.era_name(), ERA_NAMES[2]);

        let mut broken = ascension.to_payload();
        broken[16] = u8::try_from(ERA_NAMES.len()).expect("fits");
        assert_eq!(
            Dynastic::from_event(&envelope(EVENT_KIND_ASCENDED, &broken)),
            None,
            "an era name outside the table is not a fact"
        );
    }

    #[test]
    fn the_cycle_only_runs_forward() {
        for from in DynastyPhase::ALL {
            for to in DynastyPhase::ALL {
                let turn = DynastyTurn {
                    faction: house(),
                    from,
                    to,
                    day: 4,
                    power: 55,
                };
                let expect = to > from && to != DynastyPhase::Founding;
                assert_eq!(
                    DynastyTurn::from_event(&envelope(EVENT_KIND_TURN, &turn.to_payload()))
                        .is_some(),
                    expect,
                    "{} -> {}",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn a_mandate_fact_refuses_more_than_the_scale() {
        let mandate = Mandate {
            faction: house(),
            points: 77,
            cause: MandateCause::Growth,
            day: 12,
        };
        assert_eq!(
            Mandate::from_event(&envelope(EVENT_KIND_MANDATE, &mandate.to_payload())),
            Some(mandate)
        );

        let mut broken = mandate.to_payload();
        broken[16..18].copy_from_slice(&(MANDATE_MAX + 1).to_le_bytes());
        assert_eq!(
            Mandate::from_event(&envelope(EVENT_KIND_MANDATE, &broken)),
            None,
            "the mandate is a hundred-point scale"
        );
    }

    #[test]
    fn a_fall_needs_a_cause_that_is_not_the_prime() {
        for cause in DynastyCause::ALL {
            let fall = Fall {
                faction: house(),
                cause,
                day: 9,
            };
            let expect = cause != DynastyCause::Prime;
            assert_eq!(
                Fall::from_event(&envelope(EVENT_KIND_EXTINCT, &fall.to_payload())).is_some(),
                expect,
                "{}",
                cause.as_str()
            );
        }
    }

    #[test]
    fn a_succession_and_a_civil_war_name_two_houses() {
        let succession = Succession {
            from: faction(1),
            to: faction(2),
            day: 5,
        };
        assert_eq!(
            Succession::from_event(&envelope(EVENT_KIND_SUCCESSOR, &succession.to_payload())),
            Some(succession)
        );

        let war = CivilWar {
            winner: faction(2),
            loser: faction(1),
            day: 5,
        };
        assert_eq!(
            CivilWar::from_event(&envelope(EVENT_KIND_CIVIL_WAR, &war.to_payload())),
            Some(war)
        );

        let mut same = succession.to_payload();
        same[16..32].copy_from_slice(&faction(1).raw().to_le_bytes());
        assert_eq!(
            Succession::from_event(&envelope(EVENT_KIND_SUCCESSOR, &same)),
            None,
            "a house cannot succeed itself"
        );
    }

    #[test]
    fn the_mandate_grows_per_month_and_stops_at_the_scale() {
        assert_eq!(mandate_growth(0), 0);
        assert_eq!(mandate_growth(DAYS_PER_MONTH), MANDATE_GROWTH_PER_MONTH);
        assert_eq!(
            mandate_growth(DAYS_PER_MONTH * 3),
            MANDATE_GROWTH_PER_MONTH * 3
        );
        assert_eq!(
            mandate_growth(u32::MAX),
            MANDATE_MAX,
            "no amount of peace banks more than the scale allows"
        );
    }

    #[test]
    fn a_fold_reconstructs_the_signal_from_facts() {
        let ledger = DynastyLedger {
            ascensions: vec![Dynastic {
                faction: house(),
                era: 0,
                day: 0,
                power: 44,
            }],
            turns: vec![DynastyTurn {
                faction: house(),
                from: DynastyPhase::Founding,
                to: DynastyPhase::Flourishing,
                day: 300,
                power: 70,
            }],
            mandates: vec![Mandate {
                faction: house(),
                points: 50,
                cause: MandateCause::Growth,
                day: 300,
            }],
            ..DynastyLedger::default()
        };
        let signal = ledger.signal(house(), 70, 300).expect("a house in power");
        assert_eq!(signal.phase, DynastyPhase::Flourishing);
        assert_eq!(signal.mandate, 50);
        assert_eq!(signal.founded_power, 44);
        assert_eq!(signal.power_drop(), 0);
        assert!(signal.is_living());
        assert_eq!(ledger.current(), Some(house()));
    }

    #[test]
    fn the_founding_and_decline_thresholds_are_the_documented_ones() {
        assert!(can_found(FOUNDING_POWER, FOUNDING_TREASURY));
        assert!(!can_found(FOUNDING_POWER - 1, FOUNDING_TREASURY));
        assert!(!can_found(FOUNDING_POWER, FOUNDING_TREASURY - 1));
        assert!(can_flourish(FLOURISHING_POWER, FLOURISHING_MANDATE));
        assert!(!can_flourish(FLOURISHING_POWER - 1, FLOURISHING_MANDATE));

        assert_eq!(
            should_decline(70, 40, 100),
            Some(DynastyCause::PowerCollapse),
            "a thirty-point fall is decline"
        );
        assert_eq!(should_decline(70, 41, 100), None);
        assert_eq!(
            should_decline(70, 70, DECLINE_TREASURY - 1),
            Some(DynastyCause::EmptyTreasury)
        );
        assert_eq!(
            should_fall(EXTINCT_POWER - 1, 100, 50),
            Some(DynastyCause::PowerCollapse)
        );
        assert_eq!(should_fall(EXTINCT_POWER, 100, 50), None);
        assert_eq!(
            should_fall(EXTINCT_POWER, 100, 0),
            Some(DynastyCause::MandateExhausted)
        );
    }

    #[test]
    fn relief_needs_a_strong_mandate() {
        assert!(can_pay_relief(MANDATE_RELIEF_MIN));
        assert!(!can_pay_relief(MANDATE_RELIEF_MIN - 1));
        let cost = MANDATE_RELIEF_COST;
        let floor = MANDATE_RELIEF_MIN;
        assert!(cost < floor);
    }

    #[test]
    fn the_era_index_is_deterministic_and_inside_the_table() {
        for day in [0u32, 1, 7, 365, 9_999] {
            let era = era_for(day, house());
            assert!(usize::from(era) < ERA_NAMES.len());
            assert_eq!(era, era_for(day, house()));
        }
    }

    #[test]
    fn the_trim_keeps_the_newest_records() {
        let mut list: Vec<u32> = (0..(MAX_RECORDS_PER_KIND as u32 + 3)).collect();
        trim_to_newest(&mut list, MAX_RECORDS_PER_KIND);
        assert_eq!(list.len(), MAX_RECORDS_PER_KIND);
        assert_eq!(list.first(), Some(&3));
    }
}
