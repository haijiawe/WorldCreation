//! The power rung: how far a world has pushed its engines, and what it takes to push further
//! (CAP-046).
//!
//! The old engine held `steamPowerLevel` as a bare `number` in a store and raised it on a 4%
//! roll, refusing the raise while `inventions.length < powerLevel * 3`. Here the rung is a
//! **fact** — `industry.power_upgrade` — and the current rung is the last one filed, so a replay
//! reaches the same answer and a reader can date every rung.
//!
//! The five labels are the old `POWER_LEVEL_LABELS`, kept as stable text on the type rather than
//! as Chinese prose in the log: the label is a *name for a rung*, and names for display belong to
//! the narrative bypass (D-NARR-1). What lands in the event log is the integer code.

use world_domain::{EntityId, EventEnvelope};

use crate::industry::{half_at, word4_at};

/// The fact kind for "the world moved up one power rung".
pub const EVENT_KIND_POWER_UPGRADE: &str = "industry.power_upgrade";

/// Payload length of a power rung: level(1) + day(4) = 5 bytes.
pub const POWER_LEN: usize = 1 + 4;

/// The lowest rung: hand tools and boiling water.
pub const MIN_POWER_LEVEL: u8 = 1;

/// The highest rung the old engine knew: the electric age.
pub const MAX_POWER_LEVEL: u8 = 5;

/// The fact kind of a power rung, resolved.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid
/// [`world_domain::KindId`].
pub fn upgraded_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_POWER_UPGRADE)
}

/// How far a world has pushed its engines.
///
/// The old `POWER_LEVEL_LABELS` are `as_str`: a rung is a *name* for a stage of engineering, not
/// a free-form number, so the decoder refuses a code outside `1..=5` rather than clamping it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PowerLevel {
    /// Rung 1 — early steam (the old "初级蒸汽").
    EarlySteam = 1,
    /// Rung 2 — high-pressure steam (the old "高压蒸汽").
    HighPressure = 2,
    /// Rung 3 — the compound engine (the old "复合蒸汽机").
    Compound = 3,
    /// Rung 4 — electro-steam (the old "电磁蒸汽混合").
    ElectroSteam = 4,
    /// Rung 5 — the electric age (the old "电力时代").
    ElectricAge = 5,
}

impl PowerLevel {
    /// The lowest rung.
    pub const FIRST: Self = Self::EarlySteam;

    /// The highest rung.
    pub const LAST: Self = Self::ElectricAge;

    /// Every rung, lowest first.
    pub const ALL: [Self; 5] = [
        Self::EarlySteam,
        Self::HighPressure,
        Self::Compound,
        Self::ElectroSteam,
        Self::ElectricAge,
    ];

    /// The wire code, `1..=5`.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code, or `None` outside `1..=5`.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::EarlySteam),
            2 => Some(Self::HighPressure),
            3 => Some(Self::Compound),
            4 => Some(Self::ElectroSteam),
            5 => Some(Self::ElectricAge),
            _ => None,
        }
    }

    /// The stable English name used in projections and tests.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EarlySteam => "early_steam",
            Self::HighPressure => "high_pressure_steam",
            Self::Compound => "compound_engine",
            Self::ElectroSteam => "electro_steam",
            Self::ElectricAge => "electric_age",
        }
    }

    /// The rung above this one, or `None` at [`Self::LAST`].
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        if self.code() >= MAX_POWER_LEVEL {
            return None;
        }
        Self::from_code(self.code() + 1)
    }

    /// Every rung up to and including this one. The prefix is defined once, in [`Self::ALL`].
    #[must_use]
    pub fn reached(self) -> &'static [Self] {
        let end = self.code() as usize;
        &Self::ALL[..end]
    }
}

/// Clamp an arbitrary rating into `1..=`[`MAX_POWER_LEVEL`], refusing zero explicitly.
///
/// The old engine declared `powerLevel: 1 | 2 | 3 | 4 | 5` and then assigned it from a store
/// typed `any`; a zero would have made `powerLevel * 3` zero and let the first upgrade through
/// unconditionally.
///
/// There is deliberately **no** separate `if rating == 0` branch: `0` falls through to the
/// wildcard arm and lands on [`PowerLevel::FIRST`] anyway, so a guard for it would be a branch
/// no assertion could distinguish from its absence — a mutation of it survives every test, which
/// is how this was found. The rule lives in one place, the wildcard, and the test pins the rule.
#[must_use]
pub const fn level_of(rating: u8) -> PowerLevel {
    if rating >= MAX_POWER_LEVEL {
        return PowerLevel::LAST;
    }
    match PowerLevel::from_code(rating) {
        Some(level) => level,
        None => PowerLevel::FIRST,
    }
}

/// A world that moved up to `level` on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PowerRung {
    /// The rung reached.
    pub level: PowerLevel,
    /// The local day it was reached.
    pub day: u32,
}

impl PowerRung {
    /// Encode this fact as payload bytes: level(1) + day(4).
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(POWER_LEN);
        payload.push(self.level.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a power rung, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_POWER_UPGRADE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != POWER_LEN {
            return None;
        }
        Some(Self {
            level: PowerLevel::from_code(payload[0])?,
            day: u32::from_le_bytes(word4_at(payload, 1)?),
        })
    }
}

/// Every power rung a world has climbed, in the order it climbed them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PowerLedger {
    rungs: Vec<PowerRung>,
}

impl PowerLedger {
    /// Fold the ledger from a committed log.
    #[must_use]
    pub fn fold(state: &crate::state::WorldState) -> Self {
        Self::from_events(&state.narrative.events)
    }

    /// Fold the ledger from an explicit event slice.
    #[must_use]
    pub fn from_events(events: &[EventEnvelope]) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(rung) = PowerRung::from_event(event) {
                ledger.climb(rung);
            }
        }
        ledger
    }

    /// Record a rung. A rung is only accepted when it is *above* the current one: the old engine
    /// only ever raised the level, and a log that lowers it did not come from this crate.
    pub fn climb(&mut self, rung: PowerRung) -> bool {
        if rung.level <= self.current() {
            return false;
        }
        self.rungs.push(rung);
        true
    }

    /// The current rung: the last one filed, or [`PowerLevel::FIRST`] in a world that never
    /// climbed. A world starts at the first rung rather than at nothing because the old engine's
    /// `powerLevel` was initialised to 1 and every consumer read it as "at least one".
    #[must_use]
    pub fn current(&self) -> PowerLevel {
        self.rungs
            .last()
            .map_or(PowerLevel::FIRST, |rung| rung.level)
    }

    /// The rungs climbed, lowest first.
    #[must_use]
    pub fn rungs(&self) -> &[PowerRung] {
        &self.rungs
    }

    /// Whether the world is at the top rung.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.current() >= PowerLevel::LAST
    }

    /// The day the world reached `level`, if it did.
    #[must_use]
    pub fn reached_on(&self, level: PowerLevel) -> Option<u32> {
        self.rungs
            .iter()
            .find(|rung| rung.level == level)
            .map(|rung| rung.day)
    }

    /// The rung the world would climb next, ignoring the price of climbing it.
    #[must_use]
    pub fn next(&self) -> Option<PowerLevel> {
        self.current().next()
    }
}

/// Read a rung out of a payload without an envelope, for callers holding raw bytes.
#[must_use]
pub fn rung_from_bytes(payload: &[u8]) -> Option<PowerRung> {
    if payload.len() != POWER_LEN {
        return None;
    }
    let _ = half_at(payload, 0);
    Some(PowerRung {
        level: PowerLevel::from_code(payload[0])?,
        day: u32::from_le_bytes(word4_at(payload, 1)?),
    })
}

/// The subject a world-wide power rung is filed under.
///
/// A rung is about the world, and an event subject must name an entity that exists, so the
/// lowest region carries it — the same anchor the religion, information and politics layers use.
#[must_use]
pub fn world_subject(state: &crate::state::WorldState) -> Option<EntityId> {
    crate::politics::world_subject(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick, WorldId,
    };

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(world_domain::EntityKind::Region, counter).expect("valid identifier")
    }

    fn envelope(sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(EVENT_KIND_POWER_UPGRADE).expect("valid kind"),
            EventActor::System(SystemId::new(37)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn rungs_round_trip_and_refuse_the_outside() {
        for level in PowerLevel::ALL {
            assert_eq!(PowerLevel::from_code(level.code()), Some(level));
            assert!(!level.as_str().is_empty());
            assert_eq!(level.reached().last(), Some(&level));
        }
        assert_eq!(PowerLevel::from_code(0), None);
        assert_eq!(PowerLevel::from_code(6), None);
        assert_eq!(PowerLevel::FIRST.next(), Some(PowerLevel::HighPressure));
        assert_eq!(PowerLevel::LAST.next(), None);
    }

    #[test]
    fn a_zero_rating_is_the_first_rung_not_an_unpriced_upgrade() {
        // The old engine's `powerLevel * 3` gate reads zero as "free"; clamping defeats that.
        assert_eq!(level_of(0), PowerLevel::FIRST);
        assert_eq!(level_of(3), PowerLevel::Compound);
        assert_eq!(level_of(200), PowerLevel::LAST);
    }

    #[test]
    fn a_rung_round_trips_and_refuses_a_wrong_shape() {
        let rung = PowerRung {
            level: PowerLevel::Compound,
            day: 400,
        };
        assert_eq!(
            PowerRung::from_event(&envelope(1, region(1), rung.to_payload())),
            Some(rung)
        );
        let mut short = rung.to_payload();
        short.pop();
        assert_eq!(PowerRung::from_event(&envelope(1, region(1), short)), None);
        let mut bad = rung.to_payload();
        bad[0] = 9;
        assert_eq!(PowerRung::from_event(&envelope(1, region(1), bad)), None);
        assert_eq!(rung_from_bytes(&rung.to_payload()), Some(rung));
        assert_eq!(rung_from_bytes(&[]), None);
    }

    #[test]
    fn the_ledger_only_ever_climbs() {
        let mut ledger = PowerLedger::default();
        assert_eq!(ledger.current(), PowerLevel::FIRST);
        assert!(ledger.climb(PowerRung {
            level: PowerLevel::HighPressure,
            day: 400
        }));
        assert!(ledger.climb(PowerRung {
            level: PowerLevel::Compound,
            day: 800
        }));
        // Lower and equal rungs are refused outright.
        assert!(!ledger.climb(PowerRung {
            level: PowerLevel::Compound,
            day: 900
        }));
        assert!(!ledger.climb(PowerRung {
            level: PowerLevel::EarlySteam,
            day: 900
        }));
        assert_eq!(ledger.current(), PowerLevel::Compound);
        assert_eq!(ledger.reached_on(PowerLevel::Compound), Some(800));
        assert_eq!(ledger.reached_on(PowerLevel::ElectroSteam), None);
        assert_eq!(ledger.next(), Some(PowerLevel::ElectroSteam));
        assert!(!ledger.is_complete());
    }

    #[test]
    fn the_top_rung_has_nowhere_to_go() {
        let mut ledger = PowerLedger::default();
        for (offset, level) in PowerLevel::ALL.into_iter().skip(1).enumerate() {
            assert!(ledger.climb(PowerRung {
                level,
                day: 400 * (offset as u32 + 1)
            }));
        }
        assert!(ledger.is_complete());
        assert_eq!(ledger.next(), None);
    }
}
