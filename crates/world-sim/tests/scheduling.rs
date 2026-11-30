//! Scheduling: cadence decides *when* a system runs, stage decides *in what order*.

mod common;

use world_domain::{SystemId, Tick};
use world_sim::advance_once;

/// 资源系统是第 1 批中唯一节奏不为 1 的系统。
const RESOURCE_ID: SystemId = SystemId::new(4);

#[test]
fn cadence_runs_every_nth_tick() {
    let mut state = common::sample_state(21);
    let registry = common::registry();

    let mut runs = Vec::new();
    for _ in 0..12 {
        let before = state.system_state.last_run(RESOURCE_ID);
        advance_once(&mut state, &registry).expect("tick");
        let after = state
            .system_state
            .last_run(RESOURCE_ID)
            .expect("the resource system has run at least once");
        if Some(after) != before {
            runs.push(after.get());
        }
    }

    assert_eq!(
        runs,
        vec![Tick::ZERO.get(), 6],
        "a cadence-6 system runs at tick 0 and tick 6 only"
    );

    // 其余一切每个 tick 都运行：到第 11 个 tick 又跑了十一次。
    let calendar = state
        .system_state
        .last_run(SystemId::new(1))
        .expect("calendar ran");
    assert_eq!(calendar, Tick::new(11));
}

#[test]
fn stage_order_is_respected() {
    // 故意先注册较晚的阶段：顺序必须来自 `Stage`，而不是来自
    // 调用方碰巧把系统装箱的顺序。
    let log = common::CallLog::default();
    let early = common::RecorderSystem::with_log(
        SystemId::new(50),
        world_domain::Stage::DecideLocal,
        "decide_local",
        common::CallLog::clone(&log),
    );
    let late = common::RecorderSystem::with_log(
        SystemId::new(51),
        world_domain::Stage::Sense,
        "sense",
        common::CallLog::clone(&log),
    );
    let registry = world_sim::SystemRegistry::new(vec![Box::new(early), Box::new(late)])
        .expect("both recorders are valid");

    let mut state = common::sample_state(22);
    advance_once(&mut state, &registry).expect("tick");

    assert_eq!(
        log.borrow().as_slice(),
        ["sense", "decide_local"],
        "Sense must run before DecideLocal regardless of registration order"
    );

    // 同一阶段内，按 `SystemId` 升序决定。
    log.borrow_mut().clear();
    let first = common::RecorderSystem::with_log(
        SystemId::new(7),
        world_domain::Stage::ResolveDomains,
        "seven",
        common::CallLog::clone(&log),
    );
    let second = common::RecorderSystem::with_log(
        SystemId::new(9),
        world_domain::Stage::ResolveDomains,
        "nine",
        common::CallLog::clone(&log),
    );
    let registry = world_sim::SystemRegistry::new(vec![Box::new(second), Box::new(first)])
        .expect("both recorders are valid");
    advance_once(&mut state, &registry).expect("tick");
    assert_eq!(log.borrow().as_slice(), ["seven", "nine"]);
}

#[test]
fn a_cadence_six_system_skips_the_ticks_in_between() {
    let mut state = common::sample_state(23);
    let registry = common::registry();

    advance_once(&mut state, &registry).expect("tick 0");
    let food_after_zero = common::food(&state, common::locations()[0]);

    // Ticks 1..=5 must not touch food: only the resource system writes `food_stock`.
    for _ in 0..5 {
        advance_once(&mut state, &registry).expect("tick");
    }
    assert_eq!(
        common::food(&state, common::locations()[0]),
        food_after_zero,
        "food changed on a tick the resource system was not due"
    );

    advance_once(&mut state, &registry).expect("tick 6");
    // 恰好是第 6 个 tick，而不只是「某个非 0 的 tick」：一条写着 1、3 或 7 的运行记录
    // would mean the cadence is not being honoured, and `assert_ne!(.., Tick(0))` cannot
    // 才能把它们区分开。
    assert_eq!(
        state.system_state.last_run(RESOURCE_ID),
        Some(Tick::new(6)),
        "the resource system must record exactly its tick-6 run"
    );

    // 节奏不是一次性的。第 7 个 tick 落在下一个六 tick 窗口内，因此系统
    // 在那里不得再次运行……
    advance_once(&mut state, &registry).expect("tick 7");
    assert_eq!(state.meta.tick, Tick::new(8));
    assert_eq!(
        state.system_state.last_run(RESOURCE_ID),
        Some(Tick::new(6)),
        "a cadence-6 system must not run again at tick 7"
    );

    // ...and ticks 8..=11 are still inside it.
    for _ in 0..4 {
        advance_once(&mut state, &registry).expect("tick");
    }
    assert_eq!(state.meta.tick, Tick::new(12));
    assert_eq!(
        state.system_state.last_run(RESOURCE_ID),
        Some(Tick::new(6)),
        "a cadence-6 system must not run between ticks 7 and 11"
    );

    // 第 12 个 tick 是下一个到期 tick，因此运行记录会移动——证明系统是重复运行
    // 而不是只跑过一次。
    advance_once(&mut state, &registry).expect("tick 12");
    assert_eq!(state.meta.tick, Tick::new(13));
    assert_eq!(
        state.system_state.last_run(RESOURCE_ID),
        Some(Tick::new(12)),
        "a cadence-6 system must run again at tick 12"
    );
}
