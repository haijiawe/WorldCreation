//! The far frontier: sea routes, off-world colonies, first contact and expeditions (CAP-069).
//!
//! The old `MaritimeNavigationEngine` and `InterstellarEngine` kept `routes[]`, `colonies[]`,
//! `alienRaces[]` and `expeditions[]` as mutable arrays, generated Chinese names from literal
//! pools, and ended every output at `recordNarrative` rather than on the event bus. Here each of
//! those becomes a fixed-length fact and every question becomes a fold.
//!
//! # What is deliberately missing
//!
//! * **Names.** `PLANET_NAME_PARTS_A/B` and `ALIEN_NAME_PARTS_A/B` were Chinese string pools. Prose
//!   belongs to the narrative bypass (D-NARR-1); a colony here is a record with a derived
//!   identifier, not a string.
//! * **Resources as text.** `COLONY_RESOURCES = ["钛矿", "氦-3", …]` becomes a closed
//!   [`ResourceKind`] code, because a fold cannot validate free text.
//! * **Attitudes as text.** `ALIEN_ATTITUDES = ["友好", "中立", "警惕", "敌对", "未知"]` becomes
//!   a closed [`Stance`] code with the same five meanings.
//! * **A colony as an entity.** `WorldState::has_entity` knows nothing about it, so a colony
//!   cannot be walked to. What the fact records is that a settlement was founded, where, with how
//!   many people and on what.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Every identifier is [`crate::exploration::artifact_id`] of
//! the day and the subject, every loop is bounded by a `MAX_*` constant, and the fold visits
//! records in identifier order.

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, KindId, Tick};

use crate::state::WorldState;

/// Fact kind: a sea route was charted.
pub const EVENT_KIND_ROUTE: &str = "exploration.route_charted";
/// Fact kind: a colony was founded.
pub const EVENT_KIND_COLONY: &str = "exploration.colony_founded";
/// Fact kind: another species was met.
pub const EVENT_KIND_CONTACT: &str = "exploration.first_contact";
/// Fact kind: an expedition departed.
pub const EVENT_KIND_EXPEDITION: &str = "exploration.expedition_launched";

/// Payload length of a route: id(8) + from(16) + to(16) + safety(1) + kind(1) + day(4).
pub const ROUTE_LEN: usize = 8 + 16 + 16 + 1 + 1 + 4;
/// Payload length of a colony: id(8) + mother(16) + resource(1) + population(4) + day(4).
pub const COLONY_LEN: usize = 8 + 16 + 1 + 4 + 4;
/// Payload length of a contact: id(8) + tech(1) + stance(1) + day(4).
pub const CONTACT_LEN: usize = 8 + 1 + 1 + 4;
/// Payload length of an expedition: id(8) + leader(16) + destination(16) + day(4).
pub const EXPEDITION_LEN: usize = 8 + 16 + 16 + 4;

/// Alias kept for symmetry with the other fact modules.
pub const MAX_ROUTE_PAYLOAD_LEN: usize = ROUTE_LEN;
/// Alias kept for symmetry with the other fact modules.
pub const MAX_COLONY_PAYLOAD_LEN: usize = COLONY_LEN;
/// Alias kept for symmetry with the other fact modules.
pub const MAX_CONTACT_PAYLOAD_LEN: usize = CONTACT_LEN;
/// Alias kept for symmetry with the other fact modules.
pub const MAX_EXPEDITION_PAYLOAD_LEN: usize = EXPEDITION_LEN;

/// The fact kind of a route.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid
/// [`world_domain::KindId`].
pub fn route_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_ROUTE)
}

/// The fact kind of a colony.
///
/// # Errors
///
/// See [`route_kind`].
pub fn colony_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_COLONY)
}

/// The fact kind of a first contact.
///
/// # Errors
///
/// See [`route_kind`].
pub fn contact_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_CONTACT)
}

/// The fact kind of an expedition.
///
/// # Errors
///
/// See [`route_kind`].
pub fn expedition_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_EXPEDITION)
}

/// Why a route was charted — the two old triggers, as a closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RouteKind {
    /// A treaty opened the way (the old 40% trigger).
    Treaty = 0,
    /// A hero sailed out and found it (the old 10% trigger).
    Voyage = 1,
}

impl RouteKind {
    /// Every kind.
    pub const ALL: [Self; 2] = [Self::Treaty, Self::Voyage];

    /// The wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code, or `None` outside `0..=1`.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Treaty),
            1 => Some(Self::Voyage),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Treaty => "treaty",
            Self::Voyage => "voyage",
        }
    }
}

/// What a colony was founded to extract — the old `COLONY_RESOURCES` as a closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceKind {
    /// Ore.
    Ore = 0,
    /// Helium-3.
    Helium = 1,
    /// Rare metals.
    RareMetal = 2,
    /// Antimatter.
    Antimatter = 3,
    /// Crystal.
    Crystal = 4,
    /// Biomass.
    Biomass = 5,
    /// Water ice.
    WaterIce = 6,
    /// Rare earths.
    RareEarth = 7,
}

impl ResourceKind {
    /// Every resource.
    pub const ALL: [Self; 8] = [
        Self::Ore,
        Self::Helium,
        Self::RareMetal,
        Self::Antimatter,
        Self::Crystal,
        Self::Biomass,
        Self::WaterIce,
        Self::RareEarth,
    ];

    /// The wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code, or `None` outside `0..=7`.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Ore),
            1 => Some(Self::Helium),
            2 => Some(Self::RareMetal),
            3 => Some(Self::Antimatter),
            4 => Some(Self::Crystal),
            5 => Some(Self::Biomass),
            6 => Some(Self::WaterIce),
            7 => Some(Self::RareEarth),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ore => "ore",
            Self::Helium => "helium_3",
            Self::RareMetal => "rare_metal",
            Self::Antimatter => "antimatter",
            Self::Crystal => "crystal",
            Self::Biomass => "biomass",
            Self::WaterIce => "water_ice",
            Self::RareEarth => "rare_earth",
        }
    }
}

/// How another species regards the world — the old `ALIEN_ATTITUDES` as a closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stance {
    /// Friendly.
    Friendly = 0,
    /// Neutral.
    Neutral = 1,
    /// Wary.
    Wary = 2,
    /// Hostile.
    Hostile = 3,
    /// Unknown.
    Unknown = 4,
}

impl Stance {
    /// Every stance.
    pub const ALL: [Self; 5] = [
        Self::Friendly,
        Self::Neutral,
        Self::Wary,
        Self::Hostile,
        Self::Unknown,
    ];

    /// The wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code, or `None` outside `0..=4`.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Friendly),
            1 => Some(Self::Neutral),
            2 => Some(Self::Wary),
            3 => Some(Self::Hostile),
            4 => Some(Self::Unknown),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Friendly => "friendly",
            Self::Neutral => "neutral",
            Self::Wary => "wary",
            Self::Hostile => "hostile",
            Self::Unknown => "unknown",
        }
    }

    /// Whether this species would trade rather than fight.
    #[must_use]
    pub const fn is_amicable(self) -> bool {
        matches!(self, Self::Friendly | Self::Neutral)
    }
}

/// A sea route between two locations, charted on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Route {
    /// The stable identifier.
    pub route_id: u64,
    /// The location it leaves from.
    pub from: EntityId,
    /// The location it reaches.
    pub to: EntityId,
    /// How safe it is rated, `0..=`[`crate::exploration::MAX_ROUTE_SAFETY`].
    pub safety: u8,
    /// Why it was charted.
    pub kind: RouteKind,
    /// The local day it was charted.
    pub day: u32,
}

impl Route {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ROUTE_LEN);
        payload.extend_from_slice(&self.route_id.to_le_bytes());
        payload.extend_from_slice(&self.from.raw().to_le_bytes());
        payload.extend_from_slice(&self.to.raw().to_le_bytes());
        payload.push(self.safety);
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a route fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_ROUTE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != ROUTE_LEN {
            return None;
        }
        let from = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        let to = EntityId::from_raw(u128::from_le_bytes(block(payload, 24))).ok()?;
        if from.kind() != EntityKind::Location || to.kind() != EntityKind::Location {
            return None;
        }
        if from == to {
            return None;
        }
        if payload[40] > crate::exploration::MAX_ROUTE_SAFETY {
            return None;
        }
        Some(Self {
            route_id: u64::from_le_bytes(word(payload, 0)),
            from,
            to,
            safety: payload[40],
            kind: RouteKind::from_code(payload[41])?,
            day: u32::from_le_bytes(word4(payload, 42)),
        })
    }
}

/// A colony founded off-world on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Colony {
    /// The stable identifier.
    pub colony_id: u64,
    /// The home region it was sent from.
    pub mother: EntityId,
    /// What it was founded to extract.
    pub resource: ResourceKind,
    /// How many settlers it holds.
    pub population: u32,
    /// The local day it was founded.
    pub day: u32,
}

impl Colony {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(COLONY_LEN);
        payload.extend_from_slice(&self.colony_id.to_le_bytes());
        payload.extend_from_slice(&self.mother.raw().to_le_bytes());
        payload.push(self.resource.code());
        payload.extend_from_slice(&self.population.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a colony fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_COLONY {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != COLONY_LEN {
            return None;
        }
        let mother = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if mother.kind() != EntityKind::Region {
            return None;
        }
        Some(Self {
            colony_id: u64::from_le_bytes(word(payload, 0)),
            mother,
            resource: ResourceKind::from_code(payload[24])?,
            population: u32::from_le_bytes(word4(payload, 25)),
            day: u32::from_le_bytes(word4(payload, 29)),
        })
    }
}

/// Another species met for the first time on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Contact {
    /// The stable identifier of the species, as this world names it.
    pub race_id: u64,
    /// How advanced it is rated, `0..=`[`crate::exploration::MAX_TECH_LEVEL`].
    pub tech_level: u8,
    /// How it regards the world.
    pub stance: Stance,
    /// The local day it was met.
    pub day: u32,
}

impl Contact {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CONTACT_LEN);
        payload.extend_from_slice(&self.race_id.to_le_bytes());
        payload.push(self.tech_level);
        payload.push(self.stance.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a contact fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CONTACT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CONTACT_LEN {
            return None;
        }
        if payload[8] > crate::exploration::MAX_TECH_LEVEL {
            return None;
        }
        Some(Self {
            race_id: u64::from_le_bytes(word(payload, 0)),
            tech_level: payload[8],
            stance: Stance::from_code(payload[9])?,
            day: u32::from_le_bytes(word4(payload, 10)),
        })
    }
}

/// An expedition that departed on `day`, led by `leader`, aimed at `destination`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Expedition {
    /// The stable identifier.
    pub expedition_id: u64,
    /// The being that leads it.
    pub leader: EntityId,
    /// The region it is aimed at.
    pub destination: EntityId,
    /// The local day it departed.
    pub day: u32,
}

impl Expedition {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXPEDITION_LEN);
        payload.extend_from_slice(&self.expedition_id.to_le_bytes());
        payload.extend_from_slice(&self.leader.raw().to_le_bytes());
        payload.extend_from_slice(&self.destination.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode an expedition fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_EXPEDITION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != EXPEDITION_LEN {
            return None;
        }
        let leader = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        let destination = EntityId::from_raw(u128::from_le_bytes(block(payload, 24))).ok()?;
        if leader.kind() != EntityKind::Being || destination.kind() != EntityKind::Region {
            return None;
        }
        Some(Self {
            expedition_id: u64::from_le_bytes(word(payload, 0)),
            leader,
            destination,
            day: u32::from_le_bytes(word4(payload, 40)),
        })
    }
}

/// Everything the frontier has found, in four folds and their ceilings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrontierLedger {
    routes: BTreeMap<u64, Route>,
    colonies: BTreeMap<u64, Colony>,
    contacts: BTreeMap<u64, Contact>,
    expeditions: Vec<Expedition>,
}

impl FrontierLedger {
    /// Fold the ledger from a committed log.
    ///
    /// All four fact kinds are permanent, so the fold reads the whole log. Ceilings are enforced
    /// at the write side; a fold that meets more than the ceiling keeps what the log holds rather
    /// than truncating it, because dropping a committed fact would make a replay disagree with
    /// itself.
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        Self::from_events(&state.narrative.events)
    }

    /// Fold the ledger from an explicit event slice.
    #[must_use]
    pub fn from_events(events: &[EventEnvelope]) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(route) = Route::from_event(event) {
                ledger.routes.insert(route.route_id, route);
            } else if let Some(colony) = Colony::from_event(event) {
                ledger.colonies.insert(colony.colony_id, colony);
            } else if let Some(contact) = Contact::from_event(event) {
                ledger.contacts.insert(contact.race_id, contact);
            } else if let Some(expedition) = Expedition::from_event(event) {
                ledger.expeditions.push(expedition);
            }
        }
        ledger
    }

    /// Record a route. Returns `false` when the ceiling is already reached.
    pub fn chart(&mut self, route: Route) -> bool {
        if self.routes.len() >= crate::exploration::MAX_ROUTES
            && !self.routes.contains_key(&route.route_id)
        {
            return false;
        }
        self.routes.insert(route.route_id, route);
        true
    }

    /// Record a colony. Returns `false` when the ceiling is already reached.
    pub fn settle(&mut self, colony: Colony) -> bool {
        if self.colonies.len() >= crate::exploration::MAX_COLONIES
            && !self.colonies.contains_key(&colony.colony_id)
        {
            return false;
        }
        self.colonies.insert(colony.colony_id, colony);
        true
    }

    /// Record a first contact. Returns `false` when the ceiling is already reached.
    pub fn meet(&mut self, contact: Contact) -> bool {
        if self.contacts.len() >= crate::exploration::MAX_ALIEN_RACES
            && !self.contacts.contains_key(&contact.race_id)
        {
            return false;
        }
        self.contacts.insert(contact.race_id, contact);
        true
    }

    /// Record an expedition. Returns `false` when the ceiling is already reached.
    pub fn launch(&mut self, expedition: Expedition) -> bool {
        if self.expeditions.len() >= crate::exploration::MAX_EXPEDITIONS {
            return false;
        }
        self.expeditions.push(expedition);
        true
    }

    /// The routes, in identifier order.
    #[must_use]
    pub fn routes(&self) -> Vec<Route> {
        self.routes.values().copied().collect()
    }

    /// The colonies, in identifier order.
    #[must_use]
    pub fn colonies(&self) -> Vec<Colony> {
        self.colonies.values().copied().collect()
    }

    /// The species met, in identifier order.
    #[must_use]
    pub fn contacts(&self) -> Vec<Contact> {
        self.contacts.values().copied().collect()
    }

    /// The expeditions, in log order.
    #[must_use]
    pub fn expeditions(&self) -> &[Expedition] {
        &self.expeditions
    }

    /// How many routes were charted.
    #[must_use]
    pub fn route_count(&self) -> usize {
        self.routes.len()
    }

    /// How many colonies were founded.
    #[must_use]
    pub fn colony_count(&self) -> usize {
        self.colonies.len()
    }

    /// How many species were met.
    #[must_use]
    pub fn contact_count(&self) -> usize {
        self.contacts.len()
    }

    /// How many expeditions departed.
    #[must_use]
    pub fn expedition_count(&self) -> usize {
        self.expeditions.len()
    }

    /// Whether a route already exists between two locations, in either direction.
    #[must_use]
    pub fn route_between(&self, first: EntityId, second: EntityId) -> Option<Route> {
        self.routes
            .values()
            .find(|route| {
                (route.from == first && route.to == second)
                    || (route.from == second && route.to == first)
            })
            .copied()
    }

    /// Every location reachable from `origin` over one route, in location-identifier order.
    #[must_use]
    pub fn neighbours_of(&self, origin: EntityId) -> Vec<EntityId> {
        let mut out: Vec<EntityId> = self
            .routes
            .values()
            .flat_map(|route| {
                if route.from == origin {
                    vec![route.to]
                } else if route.to == origin {
                    vec![route.from]
                } else {
                    Vec::new()
                }
            })
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The most dangerous route charted, if any.
    #[must_use]
    pub fn most_dangerous_route(&self) -> Option<Route> {
        self.routes
            .values()
            .min_by_key(|route| (route.safety, route.route_id))
            .copied()
    }

    /// The largest colony, if any.
    #[must_use]
    pub fn largest_colony(&self) -> Option<Colony> {
        self.colonies
            .values()
            .max_by_key(|colony| (colony.population, std::cmp::Reverse(colony.colony_id)))
            .copied()
    }

    /// How many colonies a home region has sent out.
    #[must_use]
    pub fn colonies_of(&self, mother: EntityId) -> Vec<Colony> {
        self.colonies
            .values()
            .filter(|colony| colony.mother == mother)
            .copied()
            .collect()
    }

    /// Total off-world population, saturating rather than wrapping.
    #[must_use]
    pub fn colonial_population(&self) -> u32 {
        self.colonies.values().fold(0u32, |total, colony| {
            total.saturating_add(colony.population)
        })
    }

    /// The most advanced species met, if any.
    #[must_use]
    pub fn most_advanced_contact(&self) -> Option<Contact> {
        self.contacts
            .values()
            .max_by_key(|contact| (contact.tech_level, std::cmp::Reverse(contact.race_id)))
            .copied()
    }

    /// Species that would trade rather than fight, in identifier order.
    #[must_use]
    pub fn amicable_contacts(&self) -> Vec<Contact> {
        self.contacts
            .values()
            .filter(|contact| contact.stance.is_amicable())
            .copied()
            .collect()
    }

    /// The expeditions one being has led, in log order.
    #[must_use]
    pub fn led_by(&self, leader: EntityId) -> Vec<Expedition> {
        self.expeditions
            .iter()
            .filter(|expedition| expedition.leader == leader)
            .copied()
            .collect()
    }

    /// Whether the frontier is at any of its ceilings.
    #[must_use]
    pub fn any_ceiling_reached(&self) -> bool {
        self.routes.len() >= crate::exploration::MAX_ROUTES
            || self.colonies.len() >= crate::exploration::MAX_COLONIES
            || self.contacts.len() >= crate::exploration::MAX_ALIEN_RACES
            || self.expeditions.len() >= crate::exploration::MAX_EXPEDITIONS
    }
}

/// The tick a fact was committed at, for callers that need to bucket by day.
#[must_use]
pub fn day_of(state: &WorldState, now: Tick) -> u32 {
    crate::culture::day_of(state, now)
}

fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EventActor, EventId, EventSequence, Payload, SystemId, WorldId};

    fn location(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("valid identifier")
    }

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("valid identifier")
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
            EventActor::System(SystemId::new(34)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn every_code_set_round_trips_and_refuses_the_outside() {
        for kind in RouteKind::ALL {
            assert_eq!(RouteKind::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
        }
        assert_eq!(RouteKind::from_code(2), None);
        for resource in ResourceKind::ALL {
            assert_eq!(ResourceKind::from_code(resource.code()), Some(resource));
            assert!(!resource.as_str().is_empty());
        }
        assert_eq!(ResourceKind::from_code(8), None);
        for stance in Stance::ALL {
            assert_eq!(Stance::from_code(stance.code()), Some(stance));
            assert!(!stance.as_str().is_empty());
        }
        assert_eq!(Stance::from_code(5), None);
        assert!(Stance::Friendly.is_amicable());
        assert!(Stance::Neutral.is_amicable());
        assert!(!Stance::Wary.is_amicable());
        assert!(!Stance::Hostile.is_amicable());
        assert!(!Stance::Unknown.is_amicable());
    }

    #[test]
    fn a_route_round_trips_and_refuses_a_wrong_shape() {
        let route = Route {
            route_id: 3,
            from: location(1),
            to: location(2),
            safety: 2,
            kind: RouteKind::Treaty,
            day: 30,
        };
        assert_eq!(
            Route::from_event(&envelope(
                EVENT_KIND_ROUTE,
                1,
                location(1),
                route.to_payload()
            )),
            Some(route)
        );
        assert_eq!(
            Route::from_event(&envelope(
                EVENT_KIND_COLONY,
                1,
                location(1),
                route.to_payload()
            )),
            None
        );
        let mut self_loop = route.to_payload();
        self_loop[24..40].copy_from_slice(&location(1).raw().to_le_bytes());
        assert_eq!(
            Route::from_event(&envelope(EVENT_KIND_ROUTE, 1, location(1), self_loop)),
            None
        );
        let mut bad_ends = route.to_payload();
        bad_ends[8..24].copy_from_slice(&region(1).raw().to_le_bytes());
        assert_eq!(
            Route::from_event(&envelope(EVENT_KIND_ROUTE, 1, location(1), bad_ends)),
            None
        );
        let mut bad_safety = route.to_payload();
        bad_safety[40] = crate::exploration::MAX_ROUTE_SAFETY + 1;
        assert_eq!(
            Route::from_event(&envelope(EVENT_KIND_ROUTE, 1, location(1), bad_safety)),
            None
        );
        let mut bad_kind = route.to_payload();
        bad_kind[41] = 4;
        assert_eq!(
            Route::from_event(&envelope(EVENT_KIND_ROUTE, 1, location(1), bad_kind)),
            None
        );
    }

    #[test]
    fn a_colony_round_trips_and_refuses_a_wrong_shape() {
        let colony = Colony {
            colony_id: 11,
            mother: region(1),
            resource: ResourceKind::Helium,
            population: 42,
            day: 200,
        };
        assert_eq!(
            Colony::from_event(&envelope(
                EVENT_KIND_COLONY,
                1,
                region(1),
                colony.to_payload()
            )),
            Some(colony)
        );
        let mut bad_resource = colony.to_payload();
        bad_resource[24] = 9;
        assert_eq!(
            Colony::from_event(&envelope(EVENT_KIND_COLONY, 1, region(1), bad_resource)),
            None
        );
        let mut bad_mother = colony.to_payload();
        bad_mother[8..24].copy_from_slice(&location(1).raw().to_le_bytes());
        assert_eq!(
            Colony::from_event(&envelope(EVENT_KIND_COLONY, 1, region(1), bad_mother)),
            None
        );
        let mut short = colony.to_payload();
        short.pop();
        assert_eq!(
            Colony::from_event(&envelope(EVENT_KIND_COLONY, 1, region(1), short)),
            None
        );
    }

    #[test]
    fn a_contact_round_trips_and_refuses_a_wrong_shape() {
        let contact = Contact {
            race_id: 5,
            tech_level: 3,
            stance: Stance::Wary,
            day: 500,
        };
        assert_eq!(
            Contact::from_event(&envelope(
                EVENT_KIND_CONTACT,
                1,
                region(1),
                contact.to_payload()
            )),
            Some(contact)
        );
        let mut bad_tech = contact.to_payload();
        bad_tech[8] = crate::exploration::MAX_TECH_LEVEL + 1;
        assert_eq!(
            Contact::from_event(&envelope(EVENT_KIND_CONTACT, 1, region(1), bad_tech)),
            None
        );
        let mut bad_stance = contact.to_payload();
        bad_stance[9] = 9;
        assert_eq!(
            Contact::from_event(&envelope(EVENT_KIND_CONTACT, 1, region(1), bad_stance)),
            None
        );
    }

    #[test]
    fn an_expedition_round_trips_and_refuses_a_wrong_shape() {
        let expedition = Expedition {
            expedition_id: 9,
            leader: being(4),
            destination: region(2),
            day: 300,
        };
        assert_eq!(
            Expedition::from_event(&envelope(
                EVENT_KIND_EXPEDITION,
                1,
                being(4),
                expedition.to_payload()
            )),
            Some(expedition)
        );
        let mut bad_leader = expedition.to_payload();
        bad_leader[8..24].copy_from_slice(&region(4).raw().to_le_bytes());
        assert_eq!(
            Expedition::from_event(&envelope(EVENT_KIND_EXPEDITION, 1, being(4), bad_leader)),
            None
        );
        let mut bad_destination = expedition.to_payload();
        bad_destination[24..40].copy_from_slice(&being(2).raw().to_le_bytes());
        assert_eq!(
            Expedition::from_event(&envelope(
                EVENT_KIND_EXPEDITION,
                1,
                being(4),
                bad_destination
            )),
            None
        );
    }

    #[test]
    fn the_fold_separates_the_four_kinds_and_answers_the_old_queries() {
        let route = Route {
            route_id: 1,
            from: location(1),
            to: location(2),
            safety: 4,
            kind: RouteKind::Voyage,
            day: 10,
        };
        let other = Route {
            route_id: 2,
            from: location(3),
            to: location(4),
            safety: 1,
            kind: RouteKind::Treaty,
            day: 20,
        };
        let colony = Colony {
            colony_id: 3,
            mother: region(1),
            resource: ResourceKind::Ore,
            population: 60,
            day: 30,
        };
        let smaller = Colony {
            colony_id: 4,
            mother: region(1),
            resource: ResourceKind::Crystal,
            population: 20,
            day: 31,
        };
        let contact = Contact {
            race_id: 5,
            tech_level: 4,
            stance: Stance::Friendly,
            day: 40,
        };
        let hostile = Contact {
            race_id: 6,
            tech_level: 2,
            stance: Stance::Hostile,
            day: 41,
        };
        let expedition = Expedition {
            expedition_id: 7,
            leader: being(8),
            destination: region(2),
            day: 50,
        };
        let events = vec![
            envelope(EVENT_KIND_ROUTE, 1, location(1), route.to_payload()),
            envelope(EVENT_KIND_ROUTE, 2, location(3), other.to_payload()),
            envelope(EVENT_KIND_COLONY, 3, region(1), colony.to_payload()),
            envelope(EVENT_KIND_COLONY, 4, region(1), smaller.to_payload()),
            envelope(EVENT_KIND_CONTACT, 5, region(1), contact.to_payload()),
            envelope(EVENT_KIND_CONTACT, 6, region(1), hostile.to_payload()),
            envelope(EVENT_KIND_EXPEDITION, 7, being(8), expedition.to_payload()),
        ];
        let ledger = FrontierLedger::from_events(&events);
        assert_eq!(ledger.route_count(), 2);
        assert_eq!(ledger.colony_count(), 2);
        assert_eq!(ledger.contact_count(), 2);
        assert_eq!(ledger.expedition_count(), 1);
        assert_eq!(ledger.route_between(location(1), location(2)), Some(route));
        assert_eq!(ledger.route_between(location(2), location(1)), Some(route));
        assert_eq!(ledger.neighbours_of(location(1)), vec![location(2)]);
        assert_eq!(ledger.neighbours_of(location(9)), Vec::<EntityId>::new());
        assert_eq!(ledger.most_dangerous_route(), Some(other));
        assert_eq!(ledger.largest_colony(), Some(colony));
        assert_eq!(ledger.colonies_of(region(1)), vec![colony, smaller]);
        assert_eq!(ledger.colonial_population(), 80);
        assert_eq!(ledger.most_advanced_contact(), Some(contact));
        assert_eq!(ledger.amicable_contacts(), vec![contact]);
        assert_eq!(ledger.led_by(being(8)), vec![expedition]);
        assert!(!ledger.any_ceiling_reached());
    }

    #[test]
    fn every_ceiling_refuses_the_write_past_it_but_keeps_known_records() {
        let mut ledger = FrontierLedger::default();
        for counter in 1..=crate::exploration::MAX_ROUTES as u128 {
            assert!(ledger.chart(Route {
                route_id: counter as u64,
                from: location(counter),
                to: location(counter * 2),
                safety: 3,
                kind: RouteKind::Treaty,
                day: counter as u32,
            }));
        }
        assert_eq!(ledger.route_count(), crate::exploration::MAX_ROUTES);
        let known = Route {
            route_id: 1,
            from: location(1),
            to: location(2),
            safety: 3,
            kind: RouteKind::Treaty,
            day: 1,
        };
        assert!(ledger.chart(known));
        assert_eq!(ledger.route_count(), crate::exploration::MAX_ROUTES);
        assert!(!ledger.chart(Route {
            route_id: 9999,
            from: location(5),
            to: location(6),
            safety: 3,
            kind: RouteKind::Voyage,
            day: 9,
        }));

        let mut colonies = FrontierLedger::default();
        for counter in 1..=crate::exploration::MAX_COLONIES as u128 {
            assert!(colonies.settle(Colony {
                colony_id: counter as u64,
                mother: region(counter),
                resource: ResourceKind::Ore,
                population: 10,
                day: counter as u32,
            }));
        }
        assert!(!colonies.settle(Colony {
            colony_id: 9999,
            mother: region(1),
            resource: ResourceKind::Ore,
            population: 10,
            day: 9,
        }));

        let mut contacts = FrontierLedger::default();
        for counter in 1..=crate::exploration::MAX_ALIEN_RACES as u128 {
            assert!(contacts.meet(Contact {
                race_id: counter as u64,
                tech_level: 2,
                stance: Stance::Neutral,
                day: counter as u32,
            }));
        }
        assert!(!contacts.meet(Contact {
            race_id: 9999,
            tech_level: 2,
            stance: Stance::Neutral,
            day: 9,
        }));

        let mut expeditions = FrontierLedger::default();
        for counter in 1..=crate::exploration::MAX_EXPEDITIONS as u128 {
            assert!(expeditions.launch(Expedition {
                expedition_id: counter as u64,
                leader: being(counter),
                destination: region(1),
                day: counter as u32,
            }));
        }
        assert!(!expeditions.launch(Expedition {
            expedition_id: 9999,
            leader: being(1),
            destination: region(1),
            day: 9,
        }));
        assert!(expeditions.any_ceiling_reached());
    }

    #[test]
    fn today_is_read_from_the_calendar_not_the_host() {
        let state = WorldState::default();
        assert_eq!(day_of(&state, Tick::ZERO), 0);
    }
}
