//! Technology: one rung of the ladder per run, and only the next one.
//!
//! The ladder is a prefix ([`crate::society::TechNode`]): a rung is discoverable when every
//! rung below it already is. That check lives in the applier, which refuses a jump — this
//! system is the producer side of the same rule and simply asks for
//! [`crate::society::next_undiscovered`], so it cannot skip a step either.
//!
//! # Two gates, both readable
//!
//! * **Population** — [`crate::society::tech_population_requirement`]: a rung needs enough
//!   people to have been tried somewhere.
//! * **Contact** — [`crate::society::TECH_CONTACT_POPULATION`]: at least one location must hold
//!   that many living beings. Twenty isolated hermits do not invent agriculture; twenty people
//!   in one valley do. This is the "discovery needs contact" gate, and it is why a
//!   thinly-spread population stalls while a dense one advances.
//!
//! # What it writes
//!
//! At most one [`Mutation::DiscoverTech`] per run. One rung per run, not one rung per tick:
//! the discovery is a fact with a tick attached ([`crate::state::Civilization`] records when the
//! stage rose), and a run that discovered four rungs would make "when did this world learn to
//! write?" unanswerable.
//!
//! The system reads the physical world only to insist that the crowd is standing somewhere the
//! world actually has: a being whose `location` is not in `physical.locations` is not a place a
//! discovery can be attributed to.

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::society::{
    TECH_CONTACT_POPULATION, TechNode, next_undiscovered, population_total,
    tech_population_requirement,
};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// Identifier of the technology system.
pub const SYSTEM_ID: SystemId = SystemId::new(13);

/// How often discovery is attempted, in ticks: once a day at the default clock.
pub const RUN_EVERY_TICKS: u32 = 24;

/// Cadence of the technology system.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// Static description of the technology system.
///
/// It reads the society (who is alive and where), the physical world (which of those places
/// exist) and the civilization (what is already known), and writes only the civilization.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Civilization,
    ],
    &[StateLens::Civilization],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Discovers the next rung of the technology ladder when the world is ready for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TechnologySystem;

impl TechnologySystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for TechnologySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let Some(tech) = next_undiscovered(cx.state) else {
            return Ok(());
        };
        if population_total(cx.state) < tech_population_requirement(tech) {
            return Ok(());
        }
        if !has_contact(cx.state) {
            return Ok(());
        }
        out.push(Mutation::DiscoverTech { tech });
        Ok(())
    }
}

/// Returns `true` when some location in the world holds at least
/// [`TECH_CONTACT_POPULATION`] living beings.
fn has_contact(state: &WorldState) -> bool {
    let mut crowd: BTreeMap<EntityId, u32> = BTreeMap::new();
    for being in state.society.beings.values() {
        if !being.alive || !state.physical.locations.contains_key(&being.location) {
            continue;
        }
        let count = crowd.entry(being.location).or_insert(0);
        *count = count.saturating_add(1);
    }
    crowd
        .values()
        .any(|count| *count >= TECH_CONTACT_POPULATION)
}

/// The rung this world would discover next, for diagnostics and tests.
#[must_use]
pub fn pending_discovery(state: &WorldState) -> Option<TechNode> {
    let tech = next_undiscovered(state)?;
    if population_total(state) < tech_population_requirement(tech) || !has_contact(state) {
        return None;
    }
    Some(tech)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Grams, Tick};

    use super::*;
    use crate::state::{Being, Location, Physical, Region, WorldState};

    /// Capacity of a test location, in grams.
    const CAPACITY: Grams = Grams::new(600);

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    /// A world with `locations` locations, and `beings` living beings spread evenly over them.
    fn state(locations: usize, beings: u32) -> WorldState {
        let region_id = id(EntityKind::Region, 1);
        let mut state = WorldState {
            physical: Physical {
                primary_planet: None,
                regions: [(
                    region_id,
                    Region {
                        id: region_id,
                        name: "R".to_owned(),
                        climate_code: 8,
                        food_capacity: CAPACITY,
                        x: 0,
                        y: 0,
                    },
                )]
                .into_iter()
                .collect(),
                locations: (1..=locations)
                    .map(|index| {
                        let location_id = id(
                            EntityKind::Location,
                            u128::try_from(index).expect("small index"),
                        );
                        (
                            location_id,
                            Location {
                                id: location_id,
                                region: region_id,
                                name: format!("L{index}"),
                                food_stock: Grams::ZERO,
                                food_capacity: CAPACITY,
                                regen_per_tick: Grams::ZERO,
                            },
                        )
                    })
                    .collect(),
            },
            ..WorldState::default()
        };
        // Least-filled location first, so a spread population stays spread.
        let mut assigned: Vec<EntityId> = state.physical.locations.keys().copied().collect();
        assigned.reverse();
        for counter in 1..=u128::from(beings) {
            let being_id = id(EntityKind::Being, counter);
            let index = usize::try_from(counter).expect("small counter") % locations.max(1);
            state.society.beings.insert(
                being_id,
                Being {
                    id: being_id,
                    name: format!("being {counter}"),
                    location: assigned[index],
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    /// A world of `beings` all standing in one place.
    fn crowded(beings: u32) -> WorldState {
        let mut state = state(1, beings);
        let only = *state
            .physical
            .locations
            .keys()
            .next()
            .expect("one location");
        for being in state.society.beings.values_mut() {
            being.location = only;
        }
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
        TechnologySystem::new()
            .run(&context(state, tick), &mut changes)
            .expect("technology run");
        changes
    }

    fn discovery(changes: &ChangeSet) -> Option<TechNode> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::DiscoverTech { tech } => Some(*tech),
            _ => None,
        })
    }

    #[test]
    fn an_empty_world_discovers_nothing() {
        assert!(
            run(&state(1, 0), 24).is_empty(),
            "Fire needs one being to light it"
        );
    }

    #[test]
    fn the_first_rung_is_fire() {
        // Ten people in one place: past Fire's population gate and past the contact gate.
        assert_eq!(discovery(&run(&crowded(10), 24)), Some(TechNode::Fire));
    }

    #[test]
    fn a_rung_waits_for_its_population() {
        // Fire is known; Agriculture needs twenty beings and there are ten.
        let mut state = crowded(10);
        state.civilization.discovered.insert(TechNode::Fire);
        assert!(
            run(&state, 24).is_empty(),
            "ten beings do not invent agriculture"
        );
    }

    #[test]
    fn a_rung_waits_for_contact() {
        // Twenty beings, but one per location: the crowd gate is not met anywhere.
        let mut state = state(20, 20);
        state.civilization.discovered.insert(TechNode::Fire);
        assert!(
            run(&state, 24).is_empty(),
            "twenty isolated beings discover nothing"
        );
        // The same twenty in one place do.
        let mut together = crowded(20);
        together.civilization.discovered.insert(TechNode::Fire);
        assert_eq!(discovery(&run(&together, 24)), Some(TechNode::Agriculture));
    }

    #[test]
    fn the_next_undiscovered_rung_is_the_one_proposed() {
        let mut state = crowded(2_000);
        for tech in &[TechNode::Fire, TechNode::Agriculture, TechNode::Metallurgy] {
            state.civilization.discovered.insert(*tech);
        }
        assert_eq!(
            discovery(&run(&state, 24)),
            Some(TechNode::Writing),
            "the ladder is walked in order"
        );
    }

    #[test]
    fn only_one_rung_is_discovered_per_run() {
        let state = crowded(100_000);
        let changes = run(&state, 24);
        let discovered = changes
            .iter()
            .filter(|mutation| matches!(mutation, Mutation::DiscoverTech { .. }))
            .count();
        assert_eq!(discovered, 1);
    }

    #[test]
    fn a_finished_ladder_proposes_nothing() {
        let mut state = crowded(100_000);
        for &tech in TechNode::ALL {
            state.civilization.discovered.insert(tech);
        }
        assert!(run(&state, 24).is_empty(), "there is nothing left to learn");
    }

    #[test]
    fn the_contact_gate_is_the_documented_population() {
        let below = crowded(TECH_CONTACT_POPULATION - 1);
        let at = crowded(TECH_CONTACT_POPULATION);
        assert!(!has_contact(&below));
        assert!(has_contact(&at));
    }

    #[test]
    fn the_registry_accepts_the_technology_system_with_its_daily_cadence() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(TechnologySystem::new())])
                .expect("one valid system");
        assert_eq!(registry.len(), 1);
        assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS);
        let system = TechnologySystem::new();
        assert!(!system.meta().parallel_safe);
    }
}
