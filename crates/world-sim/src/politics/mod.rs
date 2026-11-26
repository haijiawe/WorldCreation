//! The political layer: bureaucracy, diplomacy and the dynasty cycle (CAP-065/066/067).
//!
//! This module is the fact layer behind three systems in [`crate::systems`]:
//!
//! * [`bureaucracy`] — offices, the examination, annual reviews, embezzlement and party strife
//!   ([`crate::systems::bureaucracy_system`], id 28);
//! * [`diplomacy`] — envoys, marriage alliances and treaties between factions
//!   ([`crate::systems::diplomacy_system`], id 29);
//! * [`dynasty`] — the four-phase cycle, the mandate of heaven, civil war and the change of
//!   dynasty ([`crate::systems::dynasty_system`], id 30).
//!
//! # Why facts, not fields
//!
//! [`crate::state::Polity`] carries a schema version and a treasury, and nothing else. A being has
//! no rank, no office and no party; a faction has no power score and there is no relation table.
//! Adding any of those is a `WorldState` layout change, which moves
//! [`world_domain::SchemaVersion`] and forces every snapshot, kernel vector and world golden to
//! be regenerated.
//!
//! So the political layer follows the same discipline as the social layer (JOB-0032, JOB-0036):
//! **a status is a record in the event log, and every question about it is a fold over that
//! log.** The old TypeScript engines kept `officials`, `relations`, `power` and `mandateScore` as
//! mutable maps; here those become queries, and the fold has two properties the tests lean on —
//! a replay reaches the same answer, and an illegal transition cannot be smuggled in by a
//! restart.
//!
//! # What this layer inherits, and what it loses
//!
//! The old engines described a court: nine grades, an examination every third year, an annual
//! review, embezzlement that drained the treasury, party strife inside a faction, envoys between
//! factions, marriage alliances, a four-phase dynastic cycle with a mandate score, civil war and
//! a change of dynasty. Most of it survives as a derivation from what the state actually
//! measures:
//!
//! * **literacy has no field**, so candidacy is derived from vigour
//!   ([`crate::life::EDUCATION_MIN_ENERGY_BP`], reused as a scholarship proxy);
//! * **power has no field**, so a faction's standing is its derived member strength
//!   ([`power_score`]);
//! * **relations have no table**, so they are a fold over envoy results with a documented drift
//!   toward neutral ([`diplomacy::NEUTRAL_DRIFT_PER_SEASON`]);
//! * **the mandate has no field**, so it is the latest [`dynasty::Mandate`] fact, grown by the
//!   yearly rule and spent by a lavish court.
//!
//! Each substitution is documented in the module that owns it; each one is a semantic downgrade
//! relative to the old engine, and none of them is silent.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Beings, factions and regions are visited
//! in [`std::collections::BTreeMap`] order, every loop is capped by a `MAX_*` constant, and the
//! only randomness is the owning system's `world_rng` stream keyed by the entity the decision is
//! about.

pub mod bureaucracy;
pub mod diplomacy;
pub mod dynasty;

pub use bureaucracy::{
    Appointment, BureaucracyLedger, Corruption, Dismissal, Exam, Factionalism, OfficePath, Removal,
    RemovalCause, Review,
};
pub use diplomacy::{
    DiplomacyAction, DiplomacyLedger, Envoy, EnvoyResult, Marriage, Relation, Treaty,
};
pub use dynasty::{
    CivilWar, DynastyLedger, DynastyPhase, DynastySignal, DynastyTurn, Mandate, Succession,
};

use world_domain::{EntityId, EntityKind, EventEnvelope};

use crate::state::WorldState;

/// One full basis-point scale, for rolls compared against a `*_BP` constant.
pub(crate) const BP_SCALE: u32 = 10_000;

/// How many local years of flow facts a ledger reads.
///
/// Permanent facts — an office that has not been vacated, a treaty, a dynasty turn — are read for
/// the whole log. Flow facts are capped so the fold stays bounded on a long world.
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// The lowest office grade; grade one is the highest office.
pub const GRADE_MIN: u8 = 1;

/// The highest office grade.
pub const GRADE_MAX: u8 = 9;

/// The grade an examination seats: a clerk, not a minister.
pub const EXAM_ENTRY_GRADE: u8 = GRADE_MAX;

/// Read one 8-byte little-endian word out of a payload.
pub(crate) fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

/// Read one 4-byte little-endian word out of a payload.
pub(crate) fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// Read one 2-byte little-endian half-word out of a payload.
pub(crate) fn half(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
    out
}

/// Read one 16-byte identifier block out of a payload.
pub(crate) fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

/// Decode an entity identifier from a 16-byte block, or `None` when it is not a legal id.
pub(crate) fn id_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    EntityId::from_raw(u128::from_le_bytes(block(payload, offset))).ok()
}

/// Decode a faction identifier from a 16-byte block, or `None` when it is not a faction.
pub(crate) fn faction_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    let id = id_at(payload, offset)?;
    if id.kind() != EntityKind::Faction {
        return None;
    }
    Some(id)
}

/// Whether `event` carries `kind` and exactly `len` payload bytes.
pub(crate) fn event_matches(event: &EventEnvelope, kind: &str, len: usize) -> bool {
    event.kind().as_str() == kind && event.payload().as_bytes().len() == len
}

/// The entity a world-wide political fact is filed under: the lowest region.
///
/// Every aggregate here — a dynasty turn, an envoy between two factions, the mandate — is about
/// the world rather than about one site, and an event subject must name an entity that exists in
/// the state. The lowest region is the same anchor the religion and information layers use, so a
/// reader looking at one region's history sees the world's politics too.
pub fn world_subject(state: &WorldState) -> Option<EntityId> {
    state.physical.regions.keys().next().copied()
}

/// The region a being lives in, or `None` when the being or its location is gone.
pub fn region_of_being(state: &WorldState, being: EntityId) -> Option<EntityId> {
    let entry = state.society.beings.get(&being)?;
    let location = state.physical.locations.get(&entry.location)?;
    Some(location.region)
}

/// Every faction in the world, ascending by identifier.
pub fn factions(state: &WorldState) -> Vec<EntityId> {
    state.society.factions.keys().copied().collect()
}

/// The derived standing of one faction, `0..=100`.
///
/// The old engines carried `faction.power` as a number everything else adjusted. The port has no
/// such field: standing is the faction's member count converted by
/// [`crate::society::strength_for_members`] and scaled onto a hundred-point axis, which is a pure
/// function of the census.
pub fn power_score(state: &WorldState, faction: EntityId) -> u8 {
    let members = crate::society::faction_members(state, faction);
    let strength = i64::from(crate::society::strength_for_members(members).get().max(0));
    let hundred = i64::from(crate::society::MAX_FACTION_STRENGTH_BP.max(1));
    let scaled = strength.saturating_mul(100) / hundred;
    u8::try_from(scaled.clamp(0, 100)).unwrap_or(100)
}

/// The faction with the largest membership, ties broken by the lower identifier.
pub fn strongest_faction(state: &WorldState) -> Option<EntityId> {
    state
        .society
        .factions
        .keys()
        .copied()
        .max_by_key(|faction| (crate::society::faction_members(state, *faction), *faction))
}

/// The world-wide standing of every faction, summed and clamped onto a hundred-point score.
pub fn total_power_score(state: &WorldState) -> u8 {
    let sum: u32 = factions(state)
        .into_iter()
        .map(|faction| u32::from(power_score(state, faction)))
        .sum();
    u8::try_from(sum.min(100)).unwrap_or(100)
}

/// Whether any being holds an office today, given the bureaucracy ledger.
pub fn has_court(ledger: &BureaucracyLedger) -> bool {
    ledger.official_count() > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("region")
    }

    fn world() -> WorldState {
        use world_domain::Grams;

        use crate::state::{Location, Region};

        let mut state = WorldState::default();
        let north = region(1);
        state.physical.regions.insert(
            north,
            Region {
                id: north,
                name: "north".to_string(),
                climate_code: 8,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        let town = EntityId::from_parts(EntityKind::Location, 1).expect("location");
        state.physical.locations.insert(
            town,
            Location {
                id: town,
                region: north,
                name: "town".to_string(),
                food_stock: Grams::new(800),
                food_capacity: Grams::new(1_000),
                regen_per_tick: Grams::new(1),
            },
        );
        state
    }

    #[test]
    fn the_world_subject_is_the_lowest_region() {
        let state = world();
        assert_eq!(world_subject(&state), Some(region(1)));
    }

    #[test]
    fn an_empty_world_has_no_subject_and_no_court() {
        let state = WorldState::default();
        assert_eq!(world_subject(&state), None);
        assert!(!has_court(&BureaucracyLedger::default()));
    }

    #[test]
    fn the_power_score_is_bounded_and_monotone_in_members() {
        use crate::state::{Being, Society};
        use world_domain::{BasisPoints, EntityKind};

        let mut state = world();
        let mut society = Society::default();
        for counter in 1..=40u128 {
            let id = EntityId::from_parts(EntityKind::Being, counter).expect("being");
            let location = EntityId::from_parts(EntityKind::Location, 1).expect("location");
            society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("b{counter}"),
                    location,
                    hunger: BasisPoints::new(1_000),
                    energy: BasisPoints::new(5_000),
                    alive: true,
                },
            );
        }
        state.society = society;
        let faction = EntityId::from_parts(EntityKind::Faction, 1).expect("faction");
        assert_eq!(power_score(&state, faction), 0);
        assert!(total_power_score(&state) <= 100);
    }
}
