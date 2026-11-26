//! The industrial layer: workshops, inventions and the power rung they unlock (CAP-046).
//!
//! This module is the fact layer behind [`crate::systems::industry_system`] (id 37), the
//! replacement for the old `SteamMachineryEngine`.
//!
//! # What the old engine did
//!
//! It kept three mutable arrays in `engineStateStore` — `steamWorkshops`, `steamInventions`
//! and a single `steamPowerLevel` — and advanced them on a **game-year** cadence: an
//! invention roll at 8%, a workshop expansion at 10%, and a power upgrade at 4% *only when*
//! `inventions.length >= powerLevel * 3`. Two event handlers fed it: a training milestone and
//! a city founding.
//!
//! # What it did not do, however its header read
//!
//! The file's doc comment promised `steam.invention`, `steam.workshop_expanded` and
//! `steam.power_upgrade` on the world event bus. **There is no `emit` call anywhere in it.**
//! Every outcome went to `recordNarrative` instead, so nothing downstream could ever have
//! subscribed to those three names — the same dead-subscription shape that bit this port twice
//! already (`construction.city_built`, `tech.breakthrough`). That is why the fact kinds here are
//! new names rather than the promised ones: `industry.workshop_founded`,
//! `industry.workshop_expanded`, `industry.invention` and `industry.power_upgrade`.
//!
//! # How it works here
//!
//! Every one of the three things the old engine kept as state is a *thing that happened on a
//! day*, so each becomes a fixed-length fact and every question about it becomes a fold:
//!
//! * a workshop exists because `industry.workshop_founded` was filed ([`workshop`]);
//! * it is bigger because `industry.workshop_expanded` was filed;
//! * an invention exists because `industry.invention` was filed ([`invention`]);
//! * the world is at a power rung because `industry.power_upgrade` was filed ([`power`]).
//!
//! The consequences are stated rather than hidden:
//!
//! * **a workshop is not an entity.** Nothing can be sent to it and `WorldState::has_entity`
//!   knows nothing about it, so a workshop cannot be an event subject — its facts are filed
//!   under the location it stands on, which does exist.
//! * **inventions do not change production.** The old `efficiency` field was decoration: no
//!   consumer ever read it. It survives as a fact ([`Invention::efficiency_bp`]) so a projection
//!   can draw it, and this layer does not pretend it moves a single gram.
//! * **no names.** The old engine built Chinese names out of `INVENTION_NAME_PARTS_A`/`_B`.
//!   Naming belongs to the content pack and the narrative bypass (D-NARR-1); a fold layer that
//!   invented its own naming scheme would put unversioned text into the event log.
//! * **closed integer sets, not free-form numbers.** The old `scale 1..5`, `powerLevel 1..5`,
//!   `powerReq 1..5` and `efficiency 20..100` become [`workshop::WorkshopScale`],
//!   [`power::PowerLevel`] and a basis-point efficiency, because a decoder that accepts an
//!   arbitrary number cannot validate a replay.
//!
//! # The gates, which is the whole point
//!
//! CAP-046's acceptance is "technology threshold, resource constraint", and neither is
//! invented here:
//!
//! * the **technology** gate is [`crate::society::TechNode::SteamPower`] — the ladder this
//!   kernel already runs (`technology_system`, id 13) has to have discovered it first;
//! * the **resource** gate is the location's own food stock and market: a workshop needs a
//!   settled place with something to work with, which is what
//!   [`workshop::has_materials`] decides.
//!
//! A world that never discovers steam therefore never builds a workshop, no matter how many
//! beings stand in it.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Identifiers are
//! [`crate::exploration::artifact_id`] outputs of the day and the subject, so two replays of
//! one world reach the same workshop; every collection is a `BTreeMap` or an explicitly sorted
//! `Vec`; every loop is bounded by a `MAX_*` constant; and the only randomness is the owning
//! system's `world_rng` stream keyed per location or per being.

pub mod invention;
pub mod power;
pub mod workshop;

pub use invention::{Invention, InventionLedger, InventionType};
pub use power::{
    MAX_POWER_LEVEL, MIN_POWER_LEVEL, PowerLedger, PowerLevel, PowerRung, level_of, rung_from_bytes,
};
pub use workshop::{Expansion, Specialty, Workshop, WorkshopLedger, WorkshopScale, has_materials};

use world_domain::EntityId;

/// The scale basis points are counted in: 10,000 is one whole.
pub const BP_SCALE: i32 = 10_000;

/// The old world ceiling `MAX_WORKSHOPS = 30`.
pub const MAX_WORKSHOPS: usize = 30;

/// The old world ceiling `MAX_INVENTIONS = 50`.
pub const MAX_INVENTIONS: usize = 50;

/// The old `INVENTION_PROBABILITY = 0.08`, rolled once a year.
pub const INVENTION_PROBABILITY_BP: i32 = 800;

/// The old `WORKSHOP_EXPAND_PROBABILITY = 0.1`, rolled once a year.
pub const WORKSHOP_EXPAND_PROBABILITY_BP: i32 = 1_000;

/// The old `POWER_UPGRADE_PROBABILITY = 0.04`, rolled once a year.
pub const POWER_UPGRADE_PROBABILITY_BP: i32 = 400;

/// The old `TRAIN_MILESTONE_INVENTION_PROBABILITY = 0.3`.
pub const TRAIN_MILESTONE_INVENTION_PROBABILITY_BP: i32 = 3_000;

/// The old `CITY_BUILT_WORKSHOP_PROBABILITY = 0.5`.
pub const CITY_FOUNDED_WORKSHOP_PROBABILITY_BP: i32 = 5_000;

/// How many inventions a rung needs before the next one may be attempted.
///
/// The old rule was `inventions.length >= powerLevel * 3`; it is kept as a multiplication
/// rather than a table so the two cannot drift.
#[must_use]
pub const fn inventions_required_for(level: PowerLevel) -> usize {
    (level.code() as usize) * 3
}

/// The fewest living beings a location needs before a workshop is worth founding there.
pub const MIN_BEINGS_FOR_WORKSHOP: u32 = 3;

/// The fewest grams of food a location must hold for a workshop to be founded on it.
///
/// The old engine had no resource gate at all — it founded workshops purely on a coin flip.
/// This is the constraint CAP-046 asks for: a settlement with an empty larder has no surplus
/// labour to put into a workshop, whatever the roll said.
pub const MIN_FOOD_FOR_WORKSHOP: i64 = 20;

/// At most this many workshops may be founded in one tick.
pub const MAX_FOUNDINGS_PER_TICK: usize = 1;

/// At most this many workshops may be expanded in one tick.
pub const MAX_EXPANSIONS_PER_TICK: usize = 1;

/// At most this many inventions may be filed in one tick.
pub const MAX_INVENTIONS_PER_TICK: usize = 1;

/// At most this many power rungs may rise in one tick.
pub const MAX_UPGRADES_PER_TICK: usize = 1;

/// The identifier class of a workshop.
pub const ARTIFACT_WORKSHOP: u8 = 1;

/// The identifier class of an invention.
pub const ARTIFACT_INVENTION: u8 = 2;

/// A stable identifier for a workshop founded on `day` at `location`.
///
/// The old engine used `` `steam_workshop_${generateId()}` `` — opaque, and therefore different
/// on every replay. This is a fold of the day and the place, so the same world replayed twice
/// reaches the same workshop and two different days never collide.
#[must_use]
pub fn workshop_id(day: u32, location: EntityId) -> u64 {
    crate::exploration::artifact_id(ARTIFACT_WORKSHOP, day, location)
}

/// A stable identifier for an invention filed on `day` by `inventor`.
#[must_use]
pub fn invention_id(day: u32, inventor: EntityId) -> u64 {
    crate::exploration::artifact_id(ARTIFACT_INVENTION, day, inventor)
}

/// Read one 2-byte little-endian half-word out of a payload, or `None` when it is short.
#[must_use]
pub(crate) fn half_at(payload: &[u8], offset: usize) -> Option<[u8; 2]> {
    let end = offset.checked_add(2)?;
    let slice = payload.get(offset..end)?;
    let mut out = [0u8; 2];
    out.copy_from_slice(slice);
    Some(out)
}

/// Read one 4-byte little-endian word out of a payload, or `None` when it is short.
#[must_use]
pub(crate) fn word4_at(payload: &[u8], offset: usize) -> Option<[u8; 4]> {
    let end = offset.checked_add(4)?;
    let slice = payload.get(offset..end)?;
    let mut out = [0u8; 4];
    out.copy_from_slice(slice);
    Some(out)
}

/// Read one 8-byte little-endian word out of a payload, or `None` when it is short.
#[must_use]
pub(crate) fn word_at(payload: &[u8], offset: usize) -> Option<[u8; 8]> {
    let end = offset.checked_add(8)?;
    let slice = payload.get(offset..end)?;
    let mut out = [0u8; 8];
    out.copy_from_slice(slice);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EntityKind;

    fn location(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("valid identifier")
    }

    #[test]
    fn identifiers_are_a_pure_function_of_the_day_and_the_subject() {
        assert_eq!(workshop_id(40, location(3)), workshop_id(40, location(3)));
        assert_ne!(workshop_id(40, location(3)), workshop_id(41, location(3)));
        assert_ne!(workshop_id(40, location(3)), workshop_id(40, location(4)));
        // The two classes never collide even on the same day and subject.
        assert_ne!(workshop_id(40, location(3)), invention_id(40, location(3)));
    }

    #[test]
    fn a_rung_needs_three_inventions_per_level() {
        assert_eq!(inventions_required_for(PowerLevel::FIRST), 3);
        assert_eq!(inventions_required_for(PowerLevel::LAST), 15);
    }

    #[test]
    fn short_payloads_are_refused_rather_than_panicking() {
        let empty: &[u8] = &[];
        assert_eq!(half_at(empty, 0), None);
        assert_eq!(word4_at(empty, 0), None);
        assert_eq!(word_at(empty, 0), None);
        // A read that starts inside a long payload but runs off its end is refused too.
        let four = [0u8, 1, 2, 3];
        assert_eq!(half_at(&four, 3), None);
        assert_eq!(word4_at(&four, 1), None);
        assert_eq!(word_at(&four, 0), None);
        assert_eq!(half_at(&four, 0), Some([0, 1]));
        assert_eq!(word4_at(&four, 0), Some([0, 1, 2, 3]));
    }
}
