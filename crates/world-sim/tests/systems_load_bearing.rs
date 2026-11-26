//! Every system must change the world; a system that does nothing is dead weight.
//!
//! The test removes one system at a time, runs the same fixture for 100 ticks and compares
//! the world against the full run. A system that is not load bearing would leave the world
//! untouched.
//!
//! The comparison deliberately ignores [`world_sim::SystemState::last_run`]: the driver
//! records a `SetLastRun` mutation for every system that ran, so a system whose `run` body
//! was emptied would still perturb the state hash through that bookkeeping alone. Hashing a
//! copy with the bookkeeping cleared means only *world content* can make a system load
//! bearing, which is what the contract asks for.

mod common;

use world_domain::{SystemId, Tick};
use world_sim::WorldState;
use world_sim::projection::state_hash;

const TICKS: u32 = 100;

/// Hashes the world content, leaving out the driver's own run bookkeeping.
fn content_hash(state: &WorldState) -> [u8; 32] {
    let mut copy = state.clone();
    copy.system_state.last_run.clear();
    state_hash(&copy)
}

fn content_hash_without(id: SystemId) -> [u8; 32] {
    let mut state = common::sample_state(31);
    let registry = common::registry_without(id);
    common::run_ticks(&mut state, &registry, TICKS);
    content_hash(&state)
}

#[test]
fn each_system_is_load_bearing() {
    let mut baseline_state = common::sample_state(31);
    let baseline_registry = common::registry();
    common::run_ticks(&mut baseline_state, &baseline_registry, TICKS);
    let baseline = content_hash(&baseline_state);
    assert_eq!(
        baseline_state.meta.tick,
        Tick::new(u64::from(TICKS)),
        "the baseline really advanced"
    );

    let systems = [
        (SystemId::new(1), "calendar_system"),
        (SystemId::new(2), "needs_system"),
        (SystemId::new(3), "movement_system"),
        (SystemId::new(4), "resource_system"),
        (SystemId::new(5), "contact_system"),
        (SystemId::new(6), "narrative_system"),
    ];

    let mut dead = Vec::new();
    for (id, name) in systems {
        let without = content_hash_without(id);
        if without == baseline {
            dead.push(format!("{name} (id {id})"));
        }
    }

    assert!(
        dead.is_empty(),
        "these systems changed nothing in {TICKS} ticks: {dead:?}"
    );
    assert_eq!(dead.len(), 0, "all six systems must be load bearing");
}

#[test]
fn removing_a_system_keeps_the_rest_deterministic() {
    // The reduced registries must be as deterministic as the full one, otherwise the
    // comparison above could be explained by leftover non-determinism.
    for id in 1..=6 {
        let id = SystemId::new(id);
        let mut left = common::sample_state(32);
        let mut right = common::sample_state(32);
        let registry = common::registry_without(id);
        common::run_ticks(&mut left, &registry, 30);
        common::run_ticks(&mut right, &registry, 30);
        assert_eq!(state_hash(&left), state_hash(&right), "registry minus {id}");
    }
}
