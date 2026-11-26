//! Factions: when a society is large enough to split, and how strong each part is.
//!
//! Faction strength is *derived*, never stored as truth. There is no member table: a being
//! belongs to the faction whose rank its id falls in
//! ([`crate::society::partition_members`]), so membership cannot drift away from the census.
//! This system is what keeps the stored [`crate::society::Faction::strength`] in step with that
//! derivation.
//!
//! # When a faction forms
//!
//! One new faction per run at most, and only while
//!
//! ```text
//! factions.len() < min(MAX_FACTIONS, population_total / FACTION_FORMATION_POPULATION)
//! ```
//!
//! so the first hundred beings live under no faction at all, the second hundred form the first
//! one, and the count saturates at [`MAX_FACTIONS`]. Forming one per run rather than all at once
//! keeps the political map readable: a run reports "a faction appeared", not "seven did".
//!
//! # What it writes
//!
//! At most one [`Mutation::AddFaction`] — a faction founded in this tick, with the strength its
//! members already give it — plus one [`Mutation::SetFactionStrength`] per existing faction whose
//! derived strength no longer equals the stored one. Both are skipped when nothing changed, so a
//! quiet world produces an empty change set.
//!
//! # Faction ids
//!
//! Being ids are derived from the beings already in [`crate::state::Society::beings`] because births are
//! the only growing population. Factions are few and bounded by [`MAX_FACTIONS`], so their ids are
//! simply "one past the highest faction counter in the map" — still a pure function of the state,
//! with no clock, no hash and no runtime counter.

use world_domain::{
    Cadence, EntityId, EntityKind, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::society::{
    FACTION_FORMATION_POPULATION, MAX_FACTIONS, NAME_SYLLABLES, NAME_SYLLABLES_PER_NAME,
    compose_name, partition_members, population_total, strength_for_members,
};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// Identifier of the faction system.
pub const SYSTEM_ID: SystemId = SystemId::new(12);

/// How often faction membership is re-derived, in ticks: twice a day at the default clock.
pub const RUN_EVERY_TICKS: u32 = 12;

/// Cadence of the faction system.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// Number of syllables drawn per faction name.
const SYLLABLE_COUNT: u32 = NAME_SYLLABLES.len() as u32;

/// Static description of the faction system.
///
/// It reads and writes only the society: membership is a function of the being ids, so there is
/// nothing to read from anywhere else.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society],
    &[StateLens::Society],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Forms factions and keeps their strength equal to the strength of their members.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FactionSystem;

impl FactionSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for FactionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let state = cx.state;
        let existing = state.society.factions.len();
        let total = if existing < desired_factions(state) {
            let id = next_faction_id(state)?;
            let count = existing + 1;
            let rank = existing;
            let members = partition_members(state, rank, count);
            let name = faction_name(cx, id)?;
            out.push(Mutation::AddFaction {
                id,
                name,
                founded_tick: cx.tick,
                strength: strength_for_members(members),
            });
            count
        } else {
            existing
        };

        // One membership total for the whole run: after a formation every existing faction has
        // fewer members than it did (the modulus changed), so they are all re-derived together
        // rather than leaving the map half-updated.
        if total == 0 {
            return Ok(());
        }
        for (index, faction) in state.society.factions.values().enumerate() {
            let members = partition_members(state, index, total);
            let strength = strength_for_members(members);
            if strength != faction.strength {
                out.push(Mutation::SetFactionStrength {
                    id: faction.id,
                    strength,
                });
            }
        }
        Ok(())
    }
}

/// How many factions this population should have, ignoring how many it already has.
fn desired_factions(state: &WorldState) -> usize {
    let by_population = population_total(state) / FACTION_FORMATION_POPULATION;
    let by_population = usize::try_from(by_population).unwrap_or(usize::MAX);
    by_population.min(MAX_FACTIONS)
}

/// One past the highest faction counter in the map, as a faction-kind id.
///
/// A faction map that is empty (or holds only ids of counters `1..=n`) yields `n + 1`: dense ids
/// with no holes, rebuilt from the state alone on load.
fn next_faction_id(state: &WorldState) -> Result<EntityId, SystemError> {
    let highest = state
        .society
        .factions
        .keys()
        .map(|id| id.counter())
        .max()
        .unwrap_or(0);
    let counter = highest.saturating_add(1);
    EntityId::from_parts(EntityKind::Faction, counter).map_err(|source| SystemError::Failed {
        system: SYSTEM_ID,
        detail: format!("cannot mint a faction id for counter {counter}: {source}"),
    })
}

/// Composes a name for the faction `id`.
fn faction_name(cx: &SystemContext<'_>, id: EntityId) -> Result<String, SystemError> {
    let mut stream = cx.rng.stream(id, Purpose::Faction);
    let mut syllables = [0u32; NAME_SYLLABLES_PER_NAME];
    for slot in &mut syllables {
        *slot = stream
            .next_u32_below(SYLLABLE_COUNT)
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?;
    }
    Ok(compose_name(&syllables))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{BasisPoints, Tick};

    use super::*;
    use crate::society::Faction;
    use crate::state::Being;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn being(counter: u128) -> (EntityId, Being) {
        let being_id = id(EntityKind::Being, counter);
        (
            being_id,
            Being {
                id: being_id,
                name: format!("being {counter}"),
                location: id(EntityKind::Location, 1),
                hunger: BasisPoints::new(0),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        )
    }

    /// A world of `beings` living beings and `factions` factions with `strength` each.
    fn state(beings: u32, factions: usize, strength: BasisPoints) -> WorldState {
        let mut state = WorldState::default();
        for counter in 1..=u128::from(beings) {
            let (being_id, record) = being(counter);
            state.society.beings.insert(being_id, record);
        }
        let mut created = BTreeMap::new();
        for index in 1..=factions {
            let faction_id = id(EntityKind::Faction, index as u128);
            created.insert(
                faction_id,
                Faction {
                    id: faction_id,
                    name: format!("faction {index}"),
                    founded_tick: Tick::ZERO,
                    strength,
                },
            );
        }
        state.society.factions = created;
        state
    }

    fn context(state: &WorldState, tick: u64) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: Tick::new(tick),
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::new(tick)),
            events: &[],
        }
    }

    fn run(state: &WorldState, tick: u64) -> ChangeSet {
        let mut changes = ChangeSet::new();
        FactionSystem::new()
            .run(&context(state, tick), &mut changes)
            .expect("faction run");
        changes
    }

    fn formed(changes: &ChangeSet) -> Option<(EntityId, BasisPoints, Tick)> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::AddFaction {
                id,
                strength,
                founded_tick,
                ..
            } => Some((*id, *strength, *founded_tick)),
            _ => None,
        })
    }

    fn strengths(changes: &ChangeSet) -> Vec<(EntityId, BasisPoints)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetFactionStrength { id, strength } => Some((*id, *strength)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn no_faction_forms_below_the_formation_population() {
        let state = state(99, 0, BasisPoints::new(0));
        assert!(run(&state, 12).is_empty(), "ninety-nine is not a society");
    }

    #[test]
    fn one_faction_forms_at_the_formation_population() {
        let state = state(100, 0, BasisPoints::new(0));
        let changes = run(&state, 12);
        let (faction_id, strength, founded) = formed(&changes).expect("the first faction forms");
        assert_eq!(faction_id.kind(), EntityKind::Faction);
        assert_eq!(faction_id.counter(), 1);
        assert_eq!(founded, Tick::new(12), "founded in the tick it appears");
        assert_eq!(
            strength,
            strength_for_members(100),
            "strength comes from the hundred members"
        );
        assert!(
            strengths(&changes).is_empty(),
            "a fresh faction needs no rewrite"
        );
    }

    #[test]
    fn only_one_faction_forms_per_run() {
        // Five hundred beings would allow five factions; the run adds exactly one.
        let state = state(500, 0, BasisPoints::new(0));
        let changes = run(&state, 12);
        let added = changes
            .iter()
            .filter(|mutation| matches!(mutation, Mutation::AddFaction { .. }))
            .count();
        assert_eq!(added, 1);
    }

    #[test]
    fn the_faction_count_saturates_at_the_cap() {
        let state = state(10_000, MAX_FACTIONS, BasisPoints::HUNDRED_PERCENT);
        let changes = run(&state, 12);
        assert!(formed(&changes).is_none(), "the cap is already reached");
    }

    #[test]
    fn faction_ids_continue_after_the_existing_ones() {
        // Three factions already exist, so the fourth takes counter four.
        let state = state(400, 3, BasisPoints::HUNDRED_PERCENT);
        let (faction_id, _, _) = formed(&run(&state, 12)).expect("a fourth faction forms");
        assert_eq!(faction_id.counter(), 4);
    }

    #[test]
    fn strength_is_recomputed_when_it_no_longer_matches_the_members() {
        // Twenty-nine beings over three factions: residues split 9 / 10 / 10.
        let state = state(29, 3, BasisPoints::new(1));
        let changes = run(&state, 12);
        assert!(
            formed(&changes).is_none(),
            "three factions is already the quota"
        );
        assert_eq!(
            strengths(&changes),
            vec![
                (id(EntityKind::Faction, 1), strength_for_members(9)),
                (id(EntityKind::Faction, 2), strength_for_members(10)),
                (id(EntityKind::Faction, 3), strength_for_members(10)),
            ],
            "each faction's strength is its own members, not the average"
        );
        assert_eq!(strength_for_members(9), BasisPoints::new(2_250));
        assert_eq!(strength_for_members(10), BasisPoints::new(2_500));
    }

    #[test]
    fn a_matching_strength_is_not_rewritten() {
        // Same world as above, but the stored strengths already equal the derivation.
        let mut state = state(29, 3, BasisPoints::new(0));
        for (index, faction) in state.society.factions.values_mut().enumerate() {
            faction.strength = strength_for_members(if index == 0 { 9 } else { 10 });
        }
        assert!(
            run(&state, 12).is_empty(),
            "nothing changed, nothing to write"
        );
    }

    #[test]
    fn strength_saturates_at_full() {
        // A hundred members would be 25 000 basis points, so the stored value is the cap.
        let state = state(100, 1, BasisPoints::new(0));
        let changes = run(&state, 12);
        assert_eq!(
            strengths(&changes),
            vec![(id(EntityKind::Faction, 1), BasisPoints::HUNDRED_PERCENT)]
        );
        assert_eq!(strength_for_members(100), BasisPoints::HUNDRED_PERCENT);
    }

    #[test]
    fn the_registry_accepts_the_faction_system_with_its_half_day_cadence() {
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(FactionSystem::new())])
            .expect("one valid system");
        assert_eq!(registry.len(), 1);
        assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS);
        let system = FactionSystem::new();
        assert!(
            !system.meta().parallel_safe,
            "membership rewrites are not parallel safe"
        );
    }
}
