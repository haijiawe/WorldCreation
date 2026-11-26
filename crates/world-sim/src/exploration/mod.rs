//! The exploration layer: dungeons, quests, sea routes, colonies and first contact (CAP-069).
//!
//! This module is the fact layer behind two systems in [`crate::systems`]:
//!
//! * [`crate::systems::exploration_system`] (id 33) — dungeons in the wild and the missions that
//!   send beings at them: [`dungeon`] and [`quest`];
//! * [`crate::systems::frontier_system`] (id 34) — the far frontier: sea routes, off-world
//!   colonies, first contact with another species and the expeditions that go looking for them:
//!   [`frontier`].
//!
//! # Why facts, not fields
//!
//! [`crate::state::WorldState`] has regions with a climate and locations with a food stock. It
//! has no place to put a dungeon, no quest board, no sea chart, no colony and no alien race. Those
//! are all *things that came to exist on a day*, which is exactly what the event log is for, so
//! every one of them becomes a fixed-length fact and every question about them becomes a fold.
//!
//! The consequence is stated plainly: a dungeon is not a place you can walk into. It is a record
//! that says a place was found, by whom, and how dangerous it looked. The layers above can project
//! it; the simulation cannot teleport a being into it, because no entity was created.
//!
//! # What this layer inherits, and what it loses
//!
//! The old engines kept `dungeons[]`, `quests[]`, `routes[]`, `colonies[]`, `alienRaces[]` and
//! `expeditions[]` as mutable arrays with generated string ids, and every one of them ended at
//! `recordNarrative` rather than on the event bus. What survives here:
//!
//! * **the probabilities and caps** are the old numbers, in basis points, and named after the old
//!   constants ([`DUNGEON_DISCOVER_PROBABILITY_BP`], [`MAX_DUNGEONS`], …);
//! * **the shape of each record** survives as the payload layout, field for field, except that
//!   the opaque string ids become `u64` derived from the discovering day and subject;
//! * **the pairing** of an opening fact with its closing fact is kept (a dungeon is discovered and
//!   later delved; a quest is posted and later closed), so a fold can tell "found and forgotten"
//!   from "found and finished".
//!
//! What does not survive, and is not pretended to:
//!
//! * **names are not generated here.** The old engines picked Chinese prefixes and suffixes from
//!   literal arrays. Naming is [`crate::society::compose_name`]'s job for beings and the content
//!   pack's job for everything else; inventing a second naming scheme inside a fold layer would
//!   put unversioned text into the event log.
//! * **difficulty, safety, tech level and attitude are small integers with a closed code set**,
//!   not the old free-form numbers, because a fold that reads an arbitrary `number` cannot
//!   validate a replay.
//! * **no narrative prose.** The old engines emitted a title and a description for each event;
//!   here the prose belongs to the narrative bypass (D-NARR-1), and only the facts land in
//!   [`crate::state::Narrative`].
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Every collection is a `BTreeMap` or a
//! `Vec` whose order is set by an explicit sort key, every loop is bounded by a `MAX_*` constant,
//! and the only randomness is the owning system's `world_rng` stream keyed by the entity the
//! decision is about.

pub mod dungeon;
pub mod frontier;
pub mod quest;

pub use dungeon::{Delve, Dungeon, DungeonLedger, DungeonTier};
pub use frontier::{Colony, Contact, Expedition, FrontierLedger, Route, RouteKind, Stance};
pub use quest::{Quest, QuestClose, QuestLedger, QuestOutcome};

/// The scale basis points are counted in: 10,000 is one whole.
pub const BP_SCALE: i32 = 10_000;

/// How many days one year holds in the shipped calendar, used to bucket expectations.
pub const DEFAULT_DAYS_PER_YEAR: u32 = 90;

/// The chance per season that a dungeon is found in the wild (the old
/// `DUNGEON_DISCOVER_PROBABILITY = 0.08`).
pub const DUNGEON_DISCOVER_PROBABILITY_BP: i32 = 800;

/// The old world ceiling `MAX_DUNGEONS = 30`.
pub const MAX_DUNGEONS: usize = 30;

/// The chance per season that a hero finishing a delve also reports a ruin
/// (the old `GEOGRAPHY_RUIN_PROBABILITY = 0.3`).
pub const RUIN_REPORT_PROBABILITY_BP: i32 = 3_000;

/// The chance per month that a mission is posted (the old `QUEST_POST_PROBABILITY = 0.05`).
pub const QUEST_POST_PROBABILITY_BP: i32 = 500;

/// The old world ceiling `MAX_QUESTS = 50`.
pub const MAX_QUESTS: usize = 50;

/// The chance that a breakthrough closes a mission already aimed at that being
/// (the old `BREAKTHROUGH_COMPLETE_PROBABILITY = 0.2`).
pub const QUEST_CLOSE_PROBABILITY_BP: i32 = 2_000;

/// The chance per event that signing a treaty opens a sea route
/// (the old `TREATY_ROUTE_PROBABILITY = 0.4`).
pub const ROUTE_DISCOVER_PROBABILITY_BP: i32 = 4_000;

/// The old world ceiling `MAX_ROUTES = 50`.
pub const MAX_ROUTES: usize = 50;

/// The chance per year that a colony is founded (the old `COLONY_FOUND_PROBABILITY = 0.04`).
pub const COLONY_FOUND_PROBABILITY_BP: i32 = 400;

/// The old world ceiling `MAX_COLONIES = 20`.
pub const MAX_COLONIES: usize = 20;

/// The chance per year that an expedition departs (the old `EXPEDITION_PROBABILITY = 0.05`).
pub const EXPEDITION_PROBABILITY_BP: i32 = 500;

/// The old world ceiling `MAX_EXPEDITIONS = 25`.
pub const MAX_EXPEDITIONS: usize = 25;

/// The chance per year that first contact happens (the old `FIRST_CONTACT_PROBABILITY = 0.03`).
pub const FIRST_CONTACT_PROBABILITY_BP: i32 = 300;

/// The old world ceiling `MAX_ALIEN_RACES = 15`.
pub const MAX_ALIEN_RACES: usize = 15;

/// At most this many dungeons may be discovered in one tick.
pub const MAX_DISCOVERIES_PER_TICK: usize = 1;

/// At most this many quests may be posted in one tick.
pub const MAX_QUESTS_PER_TICK: usize = 1;

/// At most this many routes, colonies, contacts and expeditions may each land in one tick.
pub const MAX_FRONTIER_PER_TICK: usize = 1;

/// How deep a dungeon may be rated. Tier 0 is the shallowest.
pub const MAX_DUNGEON_TIER: u8 = 5;

/// How safe a sea route may be rated. Safety 0 is the most dangerous.
pub const MAX_ROUTE_SAFETY: u8 = 5;

/// How high an alien species' technology may be rated.
pub const MAX_TECH_LEVEL: u8 = 5;

/// The fewest living beings a world needs before anybody goes exploring.
pub const MIN_BEINGS_TO_EXPLORE: u32 = 2;

/// The fewest locations a world needs before a sea route between two of them makes sense.
pub const MIN_LOCATIONS_FOR_ROUTES: u32 = 2;

/// A stable identifier for a discovered thing.
///
/// The old engines used `` `dungeon_${generateId()}` `` — opaque, unmatchable across a replay.
/// Here the identifier is a fold of the day it was found and the subject that found it, so the
/// same world replayed twice reaches the same identifier, and two different days never collide.
#[must_use]
pub fn artifact_id(kind: u8, day: u32, subject: EntityId) -> u64 {
    let mut hash = u64::from(kind) << 56;
    hash |= u64::from(day) << 24;
    hash |= (subject.raw() as u64) & 0x00ff_ffff;
    hash
}

/// The number of whole years a day counter has accumulated, given a day length.
#[must_use]
pub const fn year_of_day(day: u32, days_per_year: u32) -> u32 {
    if days_per_year == 0 {
        return 0;
    }
    day / days_per_year
}

/// The number of whole seasons (four per year) a day counter has accumulated.
#[must_use]
pub const fn season_of_day(day: u32, days_per_year: u32) -> u32 {
    if days_per_year < 4 {
        return 0;
    }
    day / (days_per_year / 4)
}

/// The number of whole months (twelve per year) a day counter has accumulated.
#[must_use]
pub const fn month_of_day(day: u32, days_per_year: u32) -> u32 {
    if days_per_year < 12 {
        return 0;
    }
    day / (days_per_year / 12)
}

/// Clamp a rating into `1..=`[`MAX_DUNGEON_TIER`], refusing zero explicitly.
#[must_use]
pub const fn tier_of(rating: u8) -> u8 {
    if rating == 0 {
        return 1;
    }
    if rating > MAX_DUNGEON_TIER {
        return MAX_DUNGEON_TIER;
    }
    rating
}

/// Clamp a rating into `0..=`[`MAX_ROUTE_SAFETY`].
#[must_use]
pub const fn safety_of(rating: u8) -> u8 {
    if rating > MAX_ROUTE_SAFETY {
        return MAX_ROUTE_SAFETY;
    }
    rating
}

/// Clamp a rating into `0..=`[`MAX_TECH_LEVEL`].
#[must_use]
pub const fn tech_of(rating: u8) -> u8 {
    if rating > MAX_TECH_LEVEL {
        return MAX_TECH_LEVEL;
    }
    rating
}

use world_domain::EntityId;

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EntityKind;

    fn subject() -> EntityId {
        EntityId::from_parts(EntityKind::Region, 3).expect("valid identifier")
    }

    #[test]
    fn identifiers_are_a_pure_function_of_kind_day_and_subject() {
        let id = artifact_id(1, 40, subject());
        assert_eq!(id, artifact_id(1, 40, subject()));
        assert_ne!(id, artifact_id(2, 40, subject()));
        assert_ne!(id, artifact_id(1, 41, subject()));
        assert_ne!(
            id,
            artifact_id(
                1,
                40,
                EntityId::from_parts(EntityKind::Region, 4).expect("valid")
            )
        );
    }

    #[test]
    fn buckets_divide_and_survive_a_zero_day_length() {
        assert_eq!(year_of_day(0, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(year_of_day(89, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(year_of_day(90, DEFAULT_DAYS_PER_YEAR), 1);
        // 90 days per year is 22 days per season and 7 days per month.
        assert_eq!(season_of_day(0, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(season_of_day(21, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(season_of_day(22, DEFAULT_DAYS_PER_YEAR), 1);
        assert_eq!(season_of_day(67, DEFAULT_DAYS_PER_YEAR), 3);
        assert_eq!(month_of_day(0, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(month_of_day(6, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(month_of_day(7, DEFAULT_DAYS_PER_YEAR), 1);
        assert_eq!(month_of_day(83, DEFAULT_DAYS_PER_YEAR), 11);
        assert_eq!(season_of_day(7, 3), 0);
        assert_eq!(month_of_day(7, 11), 0);
        assert_eq!(year_of_day(7, 0), 0);
        assert_eq!(season_of_day(7, 0), 0);
        assert_eq!(month_of_day(7, 0), 0);
    }

    #[test]
    fn ratings_are_clamped_to_their_closed_ranges() {
        assert_eq!(tier_of(0), 1);
        assert_eq!(tier_of(3), 3);
        assert_eq!(tier_of(200), MAX_DUNGEON_TIER);
        assert_eq!(safety_of(0), 0);
        assert_eq!(safety_of(200), MAX_ROUTE_SAFETY);
        assert_eq!(tech_of(0), 0);
        assert_eq!(tech_of(200), MAX_TECH_LEVEL);
    }
}
