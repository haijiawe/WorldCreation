//! Contact: beings that share a location notice each other.
//!
//! Each tick the living beings are grouped by location (ascending [`EntityId`] within a
//! location) and the first few pairs are recorded as `being.contact` events. The number of
//! pairs per tick is capped at [`MAX_CONTACT_PAIRS_PER_TICK`], so the cost is bounded even
//! when a location holds hundreds of beings: this system never walks all O(n²) pairs.
//!
//! The pairing order is fixed by entity id — no randomness decides *who* meets whom. The
//! stream drawn per location only colours the payload (a 0..1000 "intensity"), which is
//! what makes two worlds with different seeds tell different stories even though their
//! structure is identical.

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

/// Identifier of the contact system.
pub const SYSTEM_ID: SystemId = SystemId::new(5);

/// Event kind emitted for a pair of beings sharing a location.
pub const EVENT_KIND_CONTACT: &str = "being.contact";

/// Upper bound of contact events one tick may produce.
pub const MAX_CONTACT_PAIRS_PER_TICK: usize = 4;

/// Static description of the contact system.
///
/// It groups the living beings ([`StateLens::Society`]) by location and records the pairs
/// as events ([`StateLens::Narrative`]); it reads no other lens.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::Sense,
    &[StateLens::Society],
    &[StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// Records contact between beings that share a location.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContactSystem;

impl ContactSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ContactSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let mut by_location: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        for being in cx.state.society.beings.values() {
            if being.alive {
                by_location
                    .entry(being.location)
                    .or_default()
                    .push(being.id);
            }
        }

        let kind =
            KindId::new(EVENT_KIND_CONTACT).map_err(|source| SystemError::InvalidChange {
                system: SYSTEM_ID,
                detail: source.to_string(),
            })?;

        let mut remaining = MAX_CONTACT_PAIRS_PER_TICK;
        for (location, members) in &by_location {
            if remaining == 0 {
                break;
            }
            let mut stream = cx.rng.stream(*location, Purpose::Event);
            let mut index = 0;
            while index + 1 < members.len() && remaining > 0 {
                let first = members[index];
                let second = members[index + 1];
                let strength = stream
                    .next_u32_below(1_000)
                    .map_err(|source| SystemError::Rng {
                        system: SYSTEM_ID,
                        source,
                    })?;

                let mut payload = Vec::with_capacity(36);
                payload.extend_from_slice(&first.raw().to_le_bytes());
                payload.extend_from_slice(&second.raw().to_le_bytes());
                payload.extend_from_slice(&strength.to_le_bytes());

                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), first)
                        .with_payload(Payload::new(payload)),
                });
                remaining -= 1;
                index += 2;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Grams, Tick};

    use super::*;
    use crate::state::{Being, Location, Physical, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state(beings: &[(u128, bool)], per_location: u128) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let location = id(EntityKind::Location, per_location);
        let mut state = WorldState::default();
        state.meta.world_seed = 7;
        state.physical = Physical {
            primary_planet: None,
            regions: BTreeMap::new(),
            locations: [(
                location,
                Location {
                    id: location,
                    region,
                    name: "L".to_owned(),
                    food_stock: Grams::new(10),
                    food_capacity: Grams::new(10),
                    regen_per_tick: Grams::ZERO,
                },
            )]
            .into_iter()
            .collect(),
        };
        for (counter, alive) in beings {
            let being = id(EntityKind::Being, *counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("B{counter}"),
                    location,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: *alive,
                },
            );
        }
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
    fn pairs_beings_in_ascending_id_order() {
        let state = state(&[(1, true), (2, true), (3, true)], 1);
        let mut changes = ChangeSet::new();
        ContactSystem::new()
            .run(&context(&state), &mut changes)
            .expect("contact run");
        assert_eq!(changes.len(), 1, "three beings make one pair");
        let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
            panic!("expected an appended event");
        };
        assert_eq!(draft.subject, id(EntityKind::Being, 1));
        assert_eq!(draft.payload.len(), 36);
    }

    #[test]
    fn the_pair_cap_is_respected() {
        let beings: Vec<(u128, bool)> = (1..=40).map(|counter| (counter, true)).collect();
        let state = state(&beings, 1);
        let mut changes = ChangeSet::new();
        ContactSystem::new()
            .run(&context(&state), &mut changes)
            .expect("contact run");
        assert_eq!(changes.len(), MAX_CONTACT_PAIRS_PER_TICK);
    }

    #[test]
    fn dead_beings_do_not_meet() {
        let state = state(&[(1, true), (2, false)], 1);
        let mut changes = ChangeSet::new();
        ContactSystem::new()
            .run(&context(&state), &mut changes)
            .expect("contact run");
        assert!(changes.is_empty());
    }

    #[test]
    fn the_intensity_depends_on_the_seed() {
        let mut payloads = Vec::new();
        for seed in [7u64, 8u64] {
            let mut state = state(&[(1, true), (2, true)], 1);
            state.meta.world_seed = seed;
            let mut changes = ChangeSet::new();
            ContactSystem::new()
                .run(&context(&state), &mut changes)
                .expect("contact run");
            let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
                panic!("expected an appended event");
            };
            payloads.push(draft.payload.to_hex());
        }
        assert_ne!(payloads[0], payloads[1]);
    }
}
