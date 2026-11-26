//! Scheduling: cadence decides *when* a system runs, stage decides *in what order*.

mod common;

use world_domain::{SystemId, Tick};
use world_sim::advance_once;

/// The resource system is the only batch-1 system with a cadence other than 1.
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

    // Everything else runs every tick: eleven further ticks by tick 11.
    let calendar = state
        .system_state
        .last_run(SystemId::new(1))
        .expect("calendar ran");
    assert_eq!(calendar, Tick::new(11));
}

#[test]
fn stage_order_is_respected() {
    // Register the later stage first on purpose: order must come from `Stage`, not from the
    // order the caller happened to box the systems in.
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

    // Within one stage, ascending `SystemId` decides.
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
    // Exactly tick 6, not merely "some tick other than 0": a run record that says 1, 3 or 7
    // would mean the cadence is not being honoured, and `assert_ne!(.., Tick(0))` cannot
    // tell those apart.
    assert_eq!(
        state.system_state.last_run(RESOURCE_ID),
        Some(Tick::new(6)),
        "the resource system must record exactly its tick-6 run"
    );

    // A cadence is not a one-off. Tick 7 is inside the next six-tick window, so the system
    // must not run again there...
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

    // Tick 12 is the next due tick, so the run record moves — proving the system repeats
    // rather than having run once.
    advance_once(&mut state, &registry).expect("tick 12");
    assert_eq!(state.meta.tick, Tick::new(13));
    assert_eq!(
        state.system_state.last_run(RESOURCE_ID),
        Some(Tick::new(12)),
        "a cadence-6 system must run again at tick 12"
    );
}
