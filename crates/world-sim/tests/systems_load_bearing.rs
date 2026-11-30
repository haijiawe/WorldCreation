//! 每个系统都必须改变世界；什么都不做的系统是死重。
//!
//! 这个测试一次移除一个系统，对同一夹具跑 100 个 tick，并把
//! 世界与完整运行相比。一个不承重的系统会让世界
//! untouched.
//!
//! 比较故意忽略 [`world_sim::SystemState::last_run`]：驱动器
//! 为每个运行过的系统记录一次 `SetLastRun` 变更，所以一个 `run` 主体
//! 被清空的系统仍会仅凭那份记账扰动态哈希。绕开它来哈希，才是在测
//! copy with the bookkeeping cleared means only *world content* can make a system load
//! 承重性，而这正是契约所要求的。

mod common;

use world_domain::{SystemId, Tick};
use world_sim::WorldState;
use world_sim::projection::state_hash;

const TICKS: u32 = 100;

/// 对世界内容做哈希，略去驱动器自己的运行记账。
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
    // 缩减后的注册表必须和完整的一样确定，否则上面的
    // 比较就可能由残留的非确定性来解释。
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
