//! Workshops: where a settlement keeps its engines (CAP-046).
//!
//! The old engine kept `steamWorkshops: SteamWorkshop[]` with
//! `{ id, locationId, ownerBeingId, scale 1..5, specialty, powerLevel }`, expanded one of them on a
//! 10% yearly roll, and founded a new one on a 50% roll when a city appeared. Here a workshop is
//! two facts — it was founded, and later it got bigger — and every question about it is a fold.
//!
//! The consequence is stated rather than hidden: **a workshop is not an entity.** Nothing can be
//! sent to it, and [`crate::state::WorldState::has_entity`] does not know it exists, so a workshop
//! can never be an event subject. Its facts are filed under the *location* it stands on, which
//! does exist, and the workshop carries its own stable `u64` so the two facts can be paired.
//!
//! # The resource gate
//!
//! The old engine founded workshops purely on a coin flip: a city of ten people with an empty
//! larder got a workshop at the same odds as a rich one. CAP-046's acceptance asks for a resource
//! constraint, so [`has_materials`] requires a location to hold at least
//! [`crate::industry::MIN_FOOD_FOR_WORKSHOP`] grams before a workshop may be founded there. A roll
//! that lands on a starving town files nothing, and the next year tries again.

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope};

use crate::state::WorldState;

/// Fact kind: a workshop was founded at a location.
pub const EVENT_KIND_WORKSHOP_FOUNDED: &str = "industry.workshop_founded";
/// Fact kind: an existing workshop grew by one scale step.
pub const EVENT_KIND_WORKSHOP_EXPANDED: &str = "industry.workshop_expanded";

/// Payload length of a founding: id(8) + location(16) + founder(16) + scale(1) + specialty(1)
/// + day(4) = 46 bytes.
pub const WORKSHOP_LEN: usize = 8 + 16 + 16 + 1 + 1 + 4;

/// Payload length of an expansion: id(8) + location(16) + scale(1) + day(4) = 29 bytes.
pub const EXPANSION_LEN: usize = 8 + 16 + 1 + 4;

/// The fact kind of a founding.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid
/// [`world_domain::KindId`].
pub fn founded_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_WORKSHOP_FOUNDED)
}

/// The fact kind of an expansion.
///
/// # Errors
///
/// See [`founded_kind`].
pub fn expanded_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_WORKSHOP_EXPANDED)
}

/// How big a workshop is, `1..=5`. The old `scale 1..5` as a closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkshopScale {
    /// A single bench.
    Bench = 1,
    /// A shed.
    Shed = 2,
    /// A works.
    Works = 3,
    /// A manufactory.
    Manufactory = 4,
    /// A complex.
    Complex = 5,
}

impl WorkshopScale {
    /// The lowest scale a founding may carry.
    pub const LOWEST: Self = Self::Bench;

    /// The highest scale a workshop can reach.
    pub const HIGHEST: Self = Self::Complex;

    /// Every scale, smallest first.
    pub const ALL: [Self; 5] = [
        Self::Bench,
        Self::Shed,
        Self::Works,
        Self::Manufactory,
        Self::Complex,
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
            1 => Some(Self::Bench),
            2 => Some(Self::Shed),
            3 => Some(Self::Works),
            4 => Some(Self::Manufactory),
            5 => Some(Self::Complex),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bench => "bench",
            Self::Shed => "shed",
            Self::Works => "works",
            Self::Manufactory => "manufactory",
            Self::Complex => "complex",
        }
    }

    /// One step up, or `None` at [`Self::HIGHEST`].
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        if self.code() >= Self::HIGHEST.code() {
            return None;
        }
        Self::from_code(self.code() + 1)
    }

    /// How many beings a workshop of this scale can occupy.
    ///
    /// The old engine had no such reading; it used `scale` only as a display number. Deriving a
    /// workforce makes the scale load-bearing instead of decorative, and it is the number a
    /// projection would draw.
    #[must_use]
    pub const fn workforce(self) -> u32 {
        match self {
            Self::Bench => 1,
            Self::Shed => 2,
            Self::Works => 4,
            Self::Manufactory => 8,
            Self::Complex => 16,
        }
    }
}

/// What a workshop specialises in — the old `WORKSHOP_SPECIALTIES`, closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Specialty {
    /// Machine building.
    Mechanical = 0,
    /// Steam power.
    SteamPower = 1,
    /// Gear cutting.
    Gearcraft = 2,
    /// Bronze forging.
    BronzeForging = 3,
    /// Precision instruments.
    PrecisionInstruments = 4,
}

impl Specialty {
    /// Every speciality, in wire-code order.
    pub const ALL: [Self; 5] = [
        Self::Mechanical,
        Self::SteamPower,
        Self::Gearcraft,
        Self::BronzeForging,
        Self::PrecisionInstruments,
    ];

    /// The wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Mechanical => 0,
            Self::SteamPower => 1,
            Self::Gearcraft => 2,
            Self::BronzeForging => 3,
            Self::PrecisionInstruments => 4,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Mechanical),
            1 => Some(Self::SteamPower),
            2 => Some(Self::Gearcraft),
            3 => Some(Self::BronzeForging),
            4 => Some(Self::PrecisionInstruments),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mechanical => "mechanical",
            Self::SteamPower => "steam_power",
            Self::Gearcraft => "gearcraft",
            Self::BronzeForging => "bronze_forging",
            Self::PrecisionInstruments => "precision_instruments",
        }
    }

    /// Choose a speciality from a bounded roll, so the choice is a pure function of the roll.
    #[must_use]
    pub const fn for_roll(roll: u32) -> Self {
        match roll % 5 {
            0 => Self::Mechanical,
            1 => Self::SteamPower,
            2 => Self::Gearcraft,
            3 => Self::BronzeForging,
            _ => Self::PrecisionInstruments,
        }
    }
}

/// A workshop that was founded at a location by a being on a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Workshop {
    /// Stable identifier, [`crate::industry::workshop_id`]`(day, location)`.
    pub workshop_id: u64,
    /// The location it stands on.
    pub location: EntityId,
    /// The being who put it up.
    pub founder: EntityId,
    /// How big it started.
    pub scale: WorkshopScale,
    /// What it makes.
    pub specialty: Specialty,
    /// The local day it was founded.
    pub day: u32,
}

impl Workshop {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(WORKSHOP_LEN);
        payload.extend_from_slice(&self.workshop_id.to_le_bytes());
        payload.extend_from_slice(&self.location.raw().to_le_bytes());
        payload.extend_from_slice(&self.founder.raw().to_le_bytes());
        payload.push(self.scale.code());
        payload.push(self.specialty.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a founding fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_WORKSHOP_FOUNDED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != WORKSHOP_LEN {
            return None;
        }
        let location = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if location.kind() != EntityKind::Location {
            return None;
        }
        let founder = EntityId::from_raw(u128::from_le_bytes(block(payload, 24))).ok()?;
        if founder.kind() != EntityKind::Being {
            return None;
        }
        Some(Self {
            workshop_id: u64::from_le_bytes(word_at(payload, 0)?),
            location,
            founder,
            scale: WorkshopScale::from_code(*payload.get(40)?)?,
            specialty: Specialty::from_code(*payload.get(41)?)?,
            day: u32::from_le_bytes(word4_at(payload, 42)?),
        })
    }
}

/// A workshop that grew by one scale step on a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Expansion {
    /// The workshop that grew.
    pub workshop_id: u64,
    /// The location it stands on, repeated so the fact stands alone.
    pub location: EntityId,
    /// The scale it reached.
    pub scale: WorkshopScale,
    /// The local day it happened.
    pub day: u32,
}

impl Expansion {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXPANSION_LEN);
        payload.extend_from_slice(&self.workshop_id.to_le_bytes());
        payload.extend_from_slice(&self.location.raw().to_le_bytes());
        payload.push(self.scale.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an expansion fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_WORKSHOP_EXPANDED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != EXPANSION_LEN {
            return None;
        }
        let location = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if location.kind() != EntityKind::Location {
            return None;
        }
        Some(Self {
            workshop_id: u64::from_le_bytes(word_at(payload, 0)?),
            location,
            scale: WorkshopScale::from_code(*payload.get(24)?)?,
            day: u32::from_le_bytes(word4_at(payload, 25)?),
        })
    }
}

/// Every workshop a world has built, with the scale each has reached.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkshopLedger {
    workshops: BTreeMap<u64, Workshop>,
}

impl WorkshopLedger {
    /// Fold the ledger from a committed log.
    ///
    /// Foundings come first in the log by construction (a workshop cannot be expanded before it
    /// exists), so one pass is enough; an expansion naming an unknown workshop is ignored rather
    /// than inventing a founding for it.
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        Self::from_events(&state.narrative.events)
    }

    /// Fold the ledger from an explicit event slice.
    #[must_use]
    pub fn from_events(events: &[EventEnvelope]) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(workshop) = Workshop::from_event(event) {
                ledger.found(workshop);
            } else if let Some(expansion) = Expansion::from_event(event) {
                ledger.expand(expansion);
            }
        }
        ledger
    }

    /// Record a founding. Refused once the world is at [`crate::industry::MAX_WORKSHOPS`],
    /// unless the identifier is already known (a re-fold must not lose it).
    pub fn found(&mut self, workshop: Workshop) -> bool {
        if self.workshops.len() >= crate::industry::MAX_WORKSHOPS
            && !self.workshops.contains_key(&workshop.workshop_id)
        {
            return false;
        }
        self.workshops.insert(workshop.workshop_id, workshop);
        true
    }

    /// Record an expansion. Refused when the workshop is unknown or the scale does not rise.
    pub fn expand(&mut self, expansion: Expansion) -> bool {
        let Some(workshop) = self.workshops.get_mut(&expansion.workshop_id) else {
            return false;
        };
        if expansion.scale <= workshop.scale {
            return false;
        }
        workshop.scale = expansion.scale;
        true
    }

    /// The workshops, in identifier order.
    #[must_use]
    pub fn workshops(&self) -> Vec<Workshop> {
        self.workshops.values().copied().collect()
    }

    /// How many workshops exist.
    #[must_use]
    pub fn count(&self) -> usize {
        self.workshops.len()
    }

    /// Whether the world is at its workshop ceiling.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.workshops.len() >= crate::industry::MAX_WORKSHOPS
    }

    /// The workshop with that identifier, if it exists.
    #[must_use]
    pub fn workshop(&self, workshop_id: u64) -> Option<Workshop> {
        self.workshops.get(&workshop_id).copied()
    }

    /// The workshops standing at one location, in identifier order.
    #[must_use]
    pub fn of_location(&self, location: EntityId) -> Vec<Workshop> {
        self.workshops
            .values()
            .filter(|workshop| workshop.location == location)
            .copied()
            .collect()
    }

    /// Whether a location already holds a workshop.
    #[must_use]
    pub fn has_one_at(&self, location: EntityId) -> bool {
        self.workshops
            .values()
            .any(|workshop| workshop.location == location)
    }

    /// The biggest workshop, ties broken by the smaller identifier so the answer is unique.
    #[must_use]
    pub fn largest(&self) -> Option<Workshop> {
        self.workshops
            .values()
            .max_by_key(|workshop| (workshop.scale, std::cmp::Reverse(workshop.workshop_id)))
            .copied()
    }

    /// The smallest workshop that can still grow, ties broken by the smaller identifier.
    ///
    /// Expansion picks the *smallest* rather than the largest: a world with one manufactory and
    /// one bench should grow the bench, or the ceiling is reached by the first workshop and the
    /// rest never move.
    #[must_use]
    pub fn smallest_growable(&self) -> Option<Workshop> {
        self.workshops
            .values()
            .filter(|workshop| workshop.scale.next().is_some())
            .min_by_key(|workshop| (workshop.scale, workshop.workshop_id))
            .copied()
    }

    /// The specialities in use, ascending.
    #[must_use]
    pub fn specialities(&self) -> Vec<Specialty> {
        let mut seen: Vec<Specialty> = self
            .workshops
            .values()
            .map(|workshop| workshop.specialty)
            .collect();
        seen.sort_unstable();
        seen.dedup();
        seen
    }
}

/// Whether a location has the surplus to support a workshop.
///
/// Two readings, both from the state rather than from a store: the location must hold at least
/// [`crate::industry::MIN_FOOD_FOR_WORKSHOP`] grams, and there must be enough people there to
/// staff it. The old engine checked neither.
#[must_use]
pub fn has_materials(state: &WorldState, location: EntityId) -> bool {
    let Some(entry) = state.physical.locations.get(&location) else {
        return false;
    };
    if entry.food_stock.get() < crate::industry::MIN_FOOD_FOR_WORKSHOP {
        return false;
    }
    crate::society::population_at(state, location) >= crate::industry::MIN_BEINGS_FOR_WORKSHOP
}

fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

use crate::industry::{word_at, word4_at};

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EventActor, EventId, EventSequence, Grams, KindId, Payload, SystemId, Tick, WorldId,
    };

    fn location(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("valid identifier")
    }

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("valid kind"),
            EventActor::System(SystemId::new(37)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn workshop(day: u32, at: EntityId) -> Workshop {
        Workshop {
            workshop_id: crate::industry::workshop_id(day, at),
            location: at,
            founder: being(1),
            scale: WorkshopScale::Bench,
            specialty: Specialty::SteamPower,
            day,
        }
    }

    #[test]
    fn scales_and_specialities_round_trip_and_refuse_the_outside() {
        for scale in WorkshopScale::ALL {
            assert_eq!(WorkshopScale::from_code(scale.code()), Some(scale));
            assert!(!scale.as_str().is_empty());
        }
        assert_eq!(WorkshopScale::from_code(0), None);
        assert_eq!(WorkshopScale::from_code(6), None);
        for specialty in Specialty::ALL {
            assert_eq!(Specialty::from_code(specialty.code()), Some(specialty));
            assert!(!specialty.as_str().is_empty());
        }
        assert_eq!(Specialty::from_code(5), None);
        // Every roll lands inside the closed set, and all five are reachable.
        let mut seen = std::collections::BTreeSet::new();
        for roll in 0..25 {
            seen.insert(Specialty::for_roll(roll));
        }
        assert_eq!(seen.len(), Specialty::ALL.len());
    }

    #[test]
    fn a_bigger_workshop_holds_more_people_and_stops_growing() {
        let mut previous = 0;
        for scale in WorkshopScale::ALL {
            assert!(scale.workforce() > previous);
            previous = scale.workforce();
        }
        assert_eq!(WorkshopScale::LOWEST.next(), Some(WorkshopScale::Shed));
        assert_eq!(WorkshopScale::HIGHEST.next(), None);
    }

    #[test]
    fn a_founding_round_trips_and_refuses_a_wrong_shape() {
        let built = workshop(40, location(3));
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_FOUNDED,
                1,
                built.location,
                built.to_payload()
            )),
            Some(built)
        );
        // The other kind is not this fact.
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_EXPANDED,
                1,
                built.location,
                built.to_payload()
            )),
            None
        );
        let mut short = built.to_payload();
        short.pop();
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_FOUNDED,
                1,
                built.location,
                short
            )),
            None
        );
        let mut bad_scale = built.to_payload();
        bad_scale[40] = 9;
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_FOUNDED,
                1,
                built.location,
                bad_scale
            )),
            None
        );
        // A founder that is not a being is refused: only beings build.
        let mut bad_founder = built.to_payload();
        bad_founder[24..40].copy_from_slice(&location(9).raw().to_le_bytes());
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_FOUNDED,
                1,
                built.location,
                bad_founder
            )),
            None
        );
    }

    #[test]
    fn an_expansion_round_trips() {
        let expansion = Expansion {
            workshop_id: crate::industry::workshop_id(40, location(3)),
            location: location(3),
            scale: WorkshopScale::Works,
            day: 400,
        };
        assert_eq!(
            Expansion::from_event(&envelope(
                EVENT_KIND_WORKSHOP_EXPANDED,
                1,
                location(3),
                expansion.to_payload()
            )),
            Some(expansion)
        );
        let mut short = expansion.to_payload();
        short.pop();
        assert_eq!(
            Expansion::from_event(&envelope(
                EVENT_KIND_WORKSHOP_EXPANDED,
                1,
                location(3),
                short
            )),
            None
        );
    }

    #[test]
    fn the_ledger_grows_only_upward_and_only_for_known_workshops() {
        let mut ledger = WorkshopLedger::default();
        let built = workshop(40, location(3));
        assert!(ledger.found(built));
        assert_eq!(ledger.count(), 1);
        assert!(ledger.has_one_at(location(3)));
        assert!(!ledger.has_one_at(location(4)));

        // An expansion naming an unknown workshop is refused rather than invented.
        assert!(!ledger.expand(Expansion {
            workshop_id: 999,
            location: location(3),
            scale: WorkshopScale::Shed,
            day: 41,
        }));
        // A rise lands; the same size or a smaller one does not.
        assert!(ledger.expand(Expansion {
            workshop_id: built.workshop_id,
            location: location(3),
            scale: WorkshopScale::Shed,
            day: 41,
        }));
        assert!(!ledger.expand(Expansion {
            workshop_id: built.workshop_id,
            location: location(3),
            scale: WorkshopScale::Shed,
            day: 42,
        }));
        assert_eq!(
            ledger.workshop(built.workshop_id).map(|entry| entry.scale),
            Some(WorkshopScale::Shed)
        );
    }

    #[test]
    fn expansion_picks_the_smallest_growable_not_the_biggest() {
        let mut ledger = WorkshopLedger::default();
        let small = workshop(40, location(1));
        let big = Workshop {
            workshop_id: crate::industry::workshop_id(41, location(2)),
            location: location(2),
            founder: being(1),
            scale: WorkshopScale::Manufactory,
            specialty: Specialty::Gearcraft,
            day: 41,
        };
        assert!(ledger.found(small));
        assert!(ledger.found(big));
        assert_eq!(
            ledger.largest().map(|entry| entry.scale),
            Some(WorkshopScale::Manufactory)
        );
        assert_eq!(
            ledger.smallest_growable().map(|entry| entry.workshop_id),
            Some(small.workshop_id)
        );
        assert_eq!(ledger.specialities().len(), 2);
    }

    #[test]
    fn a_location_without_surplus_gets_no_workshop() {
        use crate::state::{Being, Location, Physical, Region, WorldState};
        use world_domain::BasisPoints;

        let mut state = WorldState::default();
        let region = EntityId::from_parts(EntityKind::Region, 1).expect("region");
        let at = location(1);
        state.physical = Physical {
            primary_planet: None,
            regions: [(
                region,
                Region {
                    id: region,
                    name: "r".to_string(),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            )]
            .into_iter()
            .collect(),
            locations: [(
                at,
                Location {
                    id: at,
                    region,
                    name: "l".to_string(),
                    food_stock: Grams::new(crate::industry::MIN_FOOD_FOR_WORKSHOP - 1),
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::ZERO,
                },
            )]
            .into_iter()
            .collect(),
        };
        for counter in 1..=crate::industry::MIN_BEINGS_FOR_WORKSHOP as u128 {
            let id = being(counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("b{counter}"),
                    location: at,
                    hunger: BasisPoints::new(1_000),
                    energy: BasisPoints::new(9_000),
                    alive: true,
                },
            );
        }
        // Enough people, too little food.
        assert!(!has_materials(&state, at));
        // Fill the larder and the same place qualifies.
        if let Some(entry) = state.physical.locations.get_mut(&at) {
            entry.food_stock = Grams::new(crate::industry::MIN_FOOD_FOR_WORKSHOP);
        }
        assert!(has_materials(&state, at));
        // Empty the town and the food alone is not enough.
        for counter in 1..=crate::industry::MIN_BEINGS_FOR_WORKSHOP as u128 {
            if let Some(entry) = state.society.beings.get_mut(&being(counter)) {
                entry.alive = false;
            }
        }
        assert!(!has_materials(&state, at));
    }
}
