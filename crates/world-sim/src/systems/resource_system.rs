//! Resources: food regenerates where it grows and is eaten where beings live.
//!
//! Every sixth tick each location recovers `regen_per_tick` grams, clamped at its
//! capacity, and then each living being standing there harvests one gram if any is
//! available. A meal lowers hunger by [`FEED_RELIEF`] and raises energy by
//! [`ENERGY_PER_MEAL`], both clamped.
//!
//! The system is a read-modify-write over two aggregates, so it computes the whole tick's
//! effect in local maps and then emits one mutation per changed field. That keeps the
//! change set internally consistent (no field is written twice) and keeps the result
//! independent of visit order: locations and beings are walked in ascending
//! [`world_domain::EntityId`] order because both maps are [`std::collections::BTreeMap`]s.

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

/// Identifier of the resource system.
pub const SYSTEM_ID: SystemId = SystemId::new(4);

/// How often the resource system runs, in ticks.
pub const RUN_EVERY_TICKS: u32 = 6;

/// Cadence of the resource system: once every six ticks.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// Grams a single being eats per run when food is available.
pub const HARVEST_PER_BEING: Grams = Grams::new(1);

/// Hunger relief one meal provides, in basis points.
pub const FEED_RELIEF: BasisPoints = BasisPoints::new(400);

/// Energy one meal provides, in basis points.
pub const ENERGY_PER_MEAL: BasisPoints = BasisPoints::new(100);

/// Static description of the resource system.
///
/// A read-modify-write over both aggregates it touches: it reads the food stocks
/// ([`StateLens::Physical`]) and the beings standing on them ([`StateLens::Society`]), and
/// writes both back.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Physical, StateLens::Society],
    &[StateLens::Physical, StateLens::Society],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Regenerates food and feeds the beings standing on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceSystem;

impl ResourceSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ResourceSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // Plan phase: local maps hold this tick's intended values.
        let mut stock: BTreeMap<EntityId, Grams> = BTreeMap::new();
        for (id, location) in &cx.state.physical.locations {
            let regenerated = location
                .food_stock
                .get()
                .saturating_add(location.regen_per_tick.get())
                .min(location.food_capacity.get())
                .max(0);
            stock.insert(*id, Grams::new(regenerated));
        }

        let mut fed: BTreeMap<EntityId, (BasisPoints, BasisPoints)> = BTreeMap::new();
        for being in cx.state.society.beings.values() {
            if !being.alive || being.hunger <= BasisPoints::ZERO {
                continue;
            }
            let Some(available) = stock.get_mut(&being.location) else {
                continue;
            };
            if *available < HARVEST_PER_BEING {
                continue;
            }
            *available = Grams::new(available.get().saturating_sub(HARVEST_PER_BEING.get()));
            let hunger = being
                .hunger
                .get()
                .saturating_sub(FEED_RELIEF.get())
                .max(BasisPoints::ZERO.get());
            let energy = being
                .energy
                .get()
                .saturating_add(ENERGY_PER_MEAL.get())
                .min(BasisPoints::HUNDRED_PERCENT.get());
            fed.insert(
                being.id,
                (BasisPoints::new(hunger), BasisPoints::new(energy)),
            );
        }

        // Emit phase: one mutation per changed field, in ascending id order.
        for (id, value) in &stock {
            let Some(location) = cx.state.physical.locations.get(id) else {
                continue;
            };
            if *value != location.food_stock {
                out.push(Mutation::SetFoodStock {
                    id: *id,
                    value: *value,
                });
            }
        }
        for (id, (hunger, energy)) in &fed {
            let Some(being) = cx.state.society.beings.get(id) else {
                continue;
            };
            if *hunger != being.hunger {
                out.push(Mutation::SetBeingHunger {
                    id: *id,
                    value: *hunger,
                });
            }
            if *energy != being.energy {
                out.push(Mutation::SetBeingEnergy {
                    id: *id,
                    value: *energy,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityKind, Tick};

    use super::*;
    use crate::state::{Being, Location, Physical, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state(stock: i64, capacity: i64, regen: i64, hunger: i32, energy: i32) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let location = id(EntityKind::Location, 1);
        let being = id(EntityKind::Being, 1);
        let mut state = WorldState {
            physical: Physical {
                primary_planet: None,
                regions: BTreeMap::new(),
                locations: [(
                    location,
                    Location {
                        id: location,
                        region,
                        name: "L".to_owned(),
                        food_stock: Grams::new(stock),
                        food_capacity: Grams::new(capacity),
                        regen_per_tick: Grams::new(regen),
                    },
                )]
                .into_iter()
                .collect(),
            },
            ..WorldState::default()
        };
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "B".to_owned(),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(energy),
                alive: true,
            },
        );
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::ZERO),
            events: &[],
        }
    }

    #[test]
    fn food_regenerates_and_clamps_at_capacity() {
        let state = state(95, 100, 10, 0, 0);
        let mut changes = ChangeSet::new();
        ResourceSystem::new()
            .run(&context(&state), &mut changes)
            .expect("resource run");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes.as_slice()[0].after_text(), "food_stock=100");
    }

    #[test]
    fn a_meal_lowers_hunger_and_raises_energy() {
        let state = state(10, 100, 0, 1_000, 1_000);
        let mut changes = ChangeSet::new();
        ResourceSystem::new()
            .run(&context(&state), &mut changes)
            .expect("resource run");
        assert_eq!(changes.len(), 3);
        assert_eq!(changes.as_slice()[0].after_text(), "food_stock=9");
        assert_eq!(changes.as_slice()[1].after_text(), "hunger=600");
        assert_eq!(changes.as_slice()[2].after_text(), "energy=1100");
    }

    #[test]
    fn no_food_means_no_meal() {
        let state = state(0, 100, 0, 5_000, 5_000);
        let mut changes = ChangeSet::new();
        ResourceSystem::new()
            .run(&context(&state), &mut changes)
            .expect("resource run");
        assert!(changes.is_empty());
    }

    #[test]
    fn the_registry_accepts_the_resource_system_with_its_six_tick_cadence() {
        // `assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS)` on its own is a tautology:
        // `CADENCE` is built from that very constant. What the kernel actually depends on is
        // that a *registry* accepts this descriptor and keeps the six-tick interval, because
        // that is the value the tick driver schedules against.
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(ResourceSystem::new())])
            .expect("the resource descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.cadence.ticks(), RUN_EVERY_TICKS);

        // And it really is a batch cadence rather than every tick, otherwise the assertion
        // above would hold trivially for a system that runs constantly.
        assert_ne!(
            meta.cadence,
            Cadence::EVERY_TICK,
            "a cadence-6 system must not be scheduled on every tick"
        );
        assert!(
            meta.cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS)))
        );
        assert!(
            !meta
                .cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS - 1)))
        );
    }
}
