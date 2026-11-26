//! Inventions: what a workshop produced, and how much it is supposed to help (CAP-046).
//!
//! The old engine kept `steamInventions: SteamInvention[]` with
//! `{ id, name, type, inventorBeingId, powerReq 1..5, efficiency 20..100, year }`, filed one on
//! an 8% yearly roll, and used `inventions.length` as the price of a power upgrade. Three of those
//! fields do not survive as they were:
//!
//! * **`name` is dropped.** It was built from `INVENTION_NAME_PARTS_A` × `_B` (Chinese prefixes
//!   and suffixes). Naming belongs to the content pack and the narrative bypass (D-NARR-1);
//!   a fold layer that invented its own scheme would put unversioned text in the event log.
//! * **`type` is a closed set** ([`InventionType`]) instead of a bare string, so a decoder can
//!   refuse a value it does not know.
//! * **`efficiency 20..100` becomes basis points** (`0..=10_000`), because every other proportion
//!   in this kernel is in basis points and a second scale would eventually be mixed up with it.
//!
//! # What an invention does, and what it does not
//!
//! It does **not** change production. The old `efficiency` number was decoration — no consumer
//! ever read it — and pretending otherwise here would mean rewriting a recipe table on every
//! invention. It survives as a fact so a projection can draw it, and the one thing it *does*
//! change is the price of the next power rung ([`crate::industry::inventions_required_for`]).
//!
//! The `power_req` of the old record is kept as [`Invention::level`]: the rung the world had to
//! be at for the invention to be possible. It is a fact about the world's capability at the time,
//! not a second gate, because the rung already gates the roll that produced it.

use world_domain::{EntityId, EntityKind, EventEnvelope};

use crate::industry::power::PowerLevel;
use crate::industry::{half_at, word_at, word4_at};

/// The fact kind for "an invention was filed".
pub const EVENT_KIND_INVENTION: &str = "industry.invention";

/// Payload length of an invention: id(8) + inventor(16) + kind(1) + level(1) + efficiency_bp(2)
/// + day(4) = 32 bytes.
pub const INVENTION_LEN: usize = 8 + 16 + 1 + 1 + 2 + 4;

/// The fewest basis points of efficiency an invention may carry.
///
/// The old engine's floor was `20` out of `100`, that is 2,000 basis points. A value below it
/// would describe an invention that makes things worse, which is not what the roll produces.
pub const MIN_EFFICIENCY_BP: i32 = 2_000;

/// The most basis points of efficiency an invention may carry: the old ceiling of `100`.
pub const MAX_EFFICIENCY_BP: i32 = 10_000;

/// The fact kind of an invention, resolved.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid
/// [`world_domain::KindId`].
pub fn invented_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_INVENTION)
}

/// What an invention is — the old `INVENTION_TYPES`, closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InventionType {
    /// A source of motion.
    PowerDevice = 0,
    /// A tool for a craft.
    CraftTooling = 1,
    /// A way to move force from here to there.
    Transmission = 2,
    /// A way to measure.
    Instrument = 3,
    /// A machine that builds.
    EngineeringMachine = 4,
}

impl InventionType {
    /// Every type, in wire-code order.
    pub const ALL: [Self; 5] = [
        Self::PowerDevice,
        Self::CraftTooling,
        Self::Transmission,
        Self::Instrument,
        Self::EngineeringMachine,
    ];

    /// The wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::PowerDevice => 0,
            Self::CraftTooling => 1,
            Self::Transmission => 2,
            Self::Instrument => 3,
            Self::EngineeringMachine => 4,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::PowerDevice),
            1 => Some(Self::CraftTooling),
            2 => Some(Self::Transmission),
            3 => Some(Self::Instrument),
            4 => Some(Self::EngineeringMachine),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PowerDevice => "power_device",
            Self::CraftTooling => "craft_tooling",
            Self::Transmission => "transmission",
            Self::Instrument => "instrument",
            Self::EngineeringMachine => "engineering_machine",
        }
    }

    /// Choose a type from a bounded roll, so the choice is a pure function of the roll.
    #[must_use]
    pub const fn for_roll(roll: u32) -> Self {
        match roll % 5 {
            0 => Self::PowerDevice,
            1 => Self::CraftTooling,
            2 => Self::Transmission,
            3 => Self::Instrument,
            _ => Self::EngineeringMachine,
        }
    }
}

/// An invention a being filed on a day, at the power rung the world had then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Invention {
    /// Stable identifier, [`crate::industry::invention_id`]`(day, inventor)`.
    pub invention_id: u64,
    /// The being who filed it.
    pub inventor: EntityId,
    /// What it is.
    pub kind: InventionType,
    /// The power rung the world had to be at for it to be possible.
    pub level: PowerLevel,
    /// How much it is supposed to help, in basis points of the old `efficiency`.
    pub efficiency_bp: i32,
    /// The local day it was filed.
    pub day: u32,
}

impl Invention {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(INVENTION_LEN);
        payload.extend_from_slice(&self.invention_id.to_le_bytes());
        payload.extend_from_slice(&self.inventor.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.push(self.level.code());
        // Basis points are `i32`, but the accepted range is `0..=10_000`, so two bytes carry it.
        let efficiency = u16::try_from(self.efficiency_bp).unwrap_or(0);
        payload.extend_from_slice(&efficiency.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an invention fact, or `None` when the kind, length or a value is wrong.
    ///
    /// The efficiency range is enforced on the way *in*: a record outside
    /// [`MIN_EFFICIENCY_BP`]`..=`[`MAX_EFFICIENCY_BP`] is refused rather than clamped, because a
    /// decoder that clamps hides a corrupt log.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_INVENTION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != INVENTION_LEN {
            return None;
        }
        let inventor = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if inventor.kind() != EntityKind::Being {
            return None;
        }
        let efficiency_bp = i32::from(u16::from_le_bytes(half_at(payload, 26)?));
        if !(MIN_EFFICIENCY_BP..=MAX_EFFICIENCY_BP).contains(&efficiency_bp) {
            return None;
        }
        Some(Self {
            invention_id: u64::from_le_bytes(word_at(payload, 0)?),
            inventor,
            kind: InventionType::from_code(*payload.get(24)?)?,
            level: PowerLevel::from_code(*payload.get(25)?)?,
            efficiency_bp,
            day: u32::from_le_bytes(word4_at(payload, 28)?),
        })
    }

    /// Whether the efficiency is inside the range this layer writes.
    #[must_use]
    pub const fn efficiency_is_in_range(&self) -> bool {
        self.efficiency_bp >= MIN_EFFICIENCY_BP && self.efficiency_bp <= MAX_EFFICIENCY_BP
    }
}

/// Every invention a world has filed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InventionLedger {
    inventions: Vec<Invention>,
}

impl InventionLedger {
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
            if let Some(invention) = Invention::from_event(event) {
                ledger.file(invention);
            }
        }
        ledger
    }

    /// Record an invention. Refused once the world is at
    /// [`crate::industry::MAX_INVENTIONS`], unless the identifier is already known.
    pub fn file(&mut self, invention: Invention) -> bool {
        if self.inventions.len() >= crate::industry::MAX_INVENTIONS
            && !self
                .inventions
                .iter()
                .any(|entry| entry.invention_id == invention.invention_id)
        {
            return false;
        }
        if !invention.efficiency_is_in_range() {
            return false;
        }
        self.inventions.push(invention);
        true
    }

    /// The inventions, in the order they were filed.
    #[must_use]
    pub fn inventions(&self) -> &[Invention] {
        &self.inventions
    }

    /// How many inventions exist. This is the number the power gate reads.
    #[must_use]
    pub fn count(&self) -> usize {
        self.inventions.len()
    }

    /// Whether the world is at its invention ceiling.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.inventions.len() >= crate::industry::MAX_INVENTIONS
    }

    /// The inventions of one type, in filing order.
    #[must_use]
    pub fn by_kind(&self, kind: InventionType) -> Vec<Invention> {
        self.inventions
            .iter()
            .filter(|invention| invention.kind == kind)
            .copied()
            .collect()
    }

    /// The inventions one being filed, in filing order.
    #[must_use]
    pub fn of_inventor(&self, inventor: EntityId) -> Vec<Invention> {
        self.inventions
            .iter()
            .filter(|invention| invention.inventor == inventor)
            .copied()
            .collect()
    }

    /// Whether a being has already invented anything. The yearly roll picks a different being
    /// once the previous one has filed, so one person does not hold every patent.
    #[must_use]
    pub fn has_invented(&self, inventor: EntityId) -> bool {
        self.inventions
            .iter()
            .any(|invention| invention.inventor == inventor)
    }

    /// The mean efficiency, in basis points, or `None` in a world with no inventions.
    #[must_use]
    pub fn mean_efficiency_bp(&self) -> Option<i32> {
        if self.inventions.is_empty() {
            return None;
        }
        let total: i64 = self
            .inventions
            .iter()
            .map(|invention| i64::from(invention.efficiency_bp))
            .sum();
        let count = i64::try_from(self.inventions.len()).unwrap_or(1).max(1);
        i32::try_from(total / count).ok()
    }
}

fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick, WorldId,
    };

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
    }

    fn envelope(sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(EVENT_KIND_INVENTION).expect("valid kind"),
            EventActor::System(SystemId::new(37)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn invention(day: u32, who: EntityId) -> Invention {
        Invention {
            invention_id: crate::industry::invention_id(day, who),
            inventor: who,
            kind: InventionType::PowerDevice,
            level: PowerLevel::HighPressure,
            efficiency_bp: 6_000,
            day,
        }
    }

    #[test]
    fn types_round_trip_and_refuse_the_outside() {
        for kind in InventionType::ALL {
            assert_eq!(InventionType::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
        }
        assert_eq!(InventionType::from_code(5), None);
        let mut seen = std::collections::BTreeSet::new();
        for roll in 0..25 {
            seen.insert(InventionType::for_roll(roll));
        }
        assert_eq!(seen.len(), InventionType::ALL.len());
    }

    #[test]
    fn an_invention_round_trips_and_refuses_a_wrong_shape() {
        let filed = invention(40, being(1));
        assert_eq!(
            Invention::from_event(&envelope(1, being(1), filed.to_payload())),
            Some(filed)
        );
        let mut short = filed.to_payload();
        short.pop();
        assert_eq!(Invention::from_event(&envelope(1, being(1), short)), None);
        let mut bad_kind = filed.to_payload();
        bad_kind[24] = 9;
        assert_eq!(
            Invention::from_event(&envelope(1, being(1), bad_kind)),
            None
        );
        let mut bad_level = filed.to_payload();
        bad_level[25] = 0;
        assert_eq!(
            Invention::from_event(&envelope(1, being(1), bad_level)),
            None
        );
        // An inventor that is not a being is refused: only people invent.
        let mut bad_inventor = filed.to_payload();
        bad_inventor[8..24].copy_from_slice(
            &EntityId::from_parts(EntityKind::Location, 1)
                .expect("location")
                .raw()
                .to_le_bytes(),
        );
        assert_eq!(
            Invention::from_event(&envelope(1, being(1), bad_inventor)),
            None
        );
    }

    #[test]
    fn an_efficiency_outside_the_range_is_refused_rather_than_clamped() {
        let filed = invention(40, being(1));
        // Below the old floor of 20/100: refused on decode.
        let mut too_low = filed.to_payload();
        too_low[26..28].copy_from_slice(&(MIN_EFFICIENCY_BP as u16 - 1).to_le_bytes());
        assert_eq!(Invention::from_event(&envelope(1, being(1), too_low)), None);
        // At the floor and at the ceiling: accepted.
        let mut at_floor = filed.to_payload();
        at_floor[26..28].copy_from_slice(&(MIN_EFFICIENCY_BP as u16).to_le_bytes());
        assert!(Invention::from_event(&envelope(1, being(1), at_floor)).is_some());
        let mut at_ceiling = filed.to_payload();
        at_ceiling[26..28].copy_from_slice(&(MAX_EFFICIENCY_BP as u16).to_le_bytes());
        assert!(Invention::from_event(&envelope(1, being(1), at_ceiling)).is_some());
    }

    #[test]
    fn the_ledger_counts_files_and_refuses_out_of_range_records() {
        let mut ledger = InventionLedger::default();
        assert_eq!(ledger.count(), 0);
        assert_eq!(ledger.mean_efficiency_bp(), None);
        let first = invention(40, being(1));
        assert!(ledger.file(first));
        assert!(ledger.has_invented(being(1)));
        assert!(!ledger.has_invented(being(2)));
        assert_eq!(ledger.by_kind(InventionType::PowerDevice).len(), 1);
        assert_eq!(ledger.by_kind(InventionType::Transmission).len(), 0);
        assert_eq!(ledger.of_inventor(being(1)).len(), 1);

        // A record outside the range cannot be filed even if it is handed in directly.
        let mut broken = invention(41, being(2));
        broken.efficiency_bp = 1;
        assert!(!ledger.file(broken));
        assert_eq!(ledger.count(), 1);

        let second = Invention {
            invention_id: crate::industry::invention_id(42, being(2)),
            efficiency_bp: 8_000,
            ..invention(42, being(2))
        };
        assert!(ledger.file(second));
        assert_eq!(ledger.mean_efficiency_bp(), Some(7_000));
    }

    #[test]
    fn the_ceiling_is_enforced_at_the_file() {
        let mut ledger = InventionLedger::default();
        for day in 0..crate::industry::MAX_INVENTIONS as u32 {
            assert!(ledger.file(invention(day, being(u128::from(day) + 1))));
        }
        assert!(ledger.is_full());
        // A new invention is refused...
        assert!(!ledger.file(invention(500, being(9_999))));
        assert_eq!(ledger.count(), crate::industry::MAX_INVENTIONS);
    }
}
