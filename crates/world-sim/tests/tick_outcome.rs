//! `TickOutcome` 必须描述刚刚发生的那个 tick，而不是猜测。

mod common;

use world_domain::{
    BasisPoints, Cadence, EntityId, EntityKind, EventActor, KindId, Revision, SchemaVersion, Stage,
    StateLens, SystemId, SystemMetaDescriptor, Tick,
};
use world_sim::projection::state_hash;
use world_sim::{
    ChangeSet, EventDraft, Mutation, SimError, System, SystemContext, SystemError, SystemRegistry,
    WorldState, advance_once,
};

/// 早期系统运行在 [`Stage::Sense`] 里，做一次完全合法的写入外加一个合法事件。
const EARLY_ID: SystemId = SystemId::new(100);
/// 早期系统被允许运行到完成时写入的那个饥饿。
const EARLY_HUNGER: i32 = 1_234;
/// 晚期系统在 [`Stage::CommitFacts`] 里失败，此时早期系统已经运行过。
const LATE_ID: SystemId = SystemId::new(101);

const EARLY_META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    EARLY_ID,
    Stage::Sense,
    &[StateLens::Society],
    &[StateLens::Society],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

const LATE_META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    LATE_ID,
    Stage::CommitFacts,
    &[StateLens::Narrative],
    &[StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// 落下一次合法的饥饿写入和一个合法事件：这里没有任何东西会被应用器拒绝。
struct ValidEarlySystem;

impl System for ValidEarlySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &EARLY_META
    }

    fn run(&self, _cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let subject = common::beings()[0];
        out.push(Mutation::SetBeingHunger {
            id: subject,
            value: BasisPoints::new(EARLY_HUNGER),
        });
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(
                KindId::new("test.early").expect("a well-formed event kind"),
                EventActor::System(EARLY_ID),
                subject,
            ),
        });
        Ok(())
    }
}

/// 每个 tick 都失败，在排在 [`ValidEarlySystem`] 之后的阶段里。
struct FailingLateSystem;

impl System for FailingLateSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &LATE_META
    }

    fn run(&self, _cx: &SystemContext<'_>, _out: &mut ChangeSet) -> Result<(), SystemError> {
        Err(SystemError::Failed {
            system: LATE_ID,
            detail: "the late system always fails".to_owned(),
        })
    }
}

#[test]
fn tick_outcome_reports_counts() {
    let mut state = common::sample_state(51);
    let registry = common::registry();

    for _ in 0..24 {
        let before_tick = state.meta.tick;
        let before_revision = state.meta.revision;
        let before_events = state.narrative.events.len();
        let before_hash = state_hash(&state);

        let outcome = advance_once(&mut state, &registry).expect("tick");

        // 时间在两个维度上都恰好前进了一。
        assert_eq!(outcome.tick, before_tick.next());
        assert_eq!(
            outcome.revision,
            before_revision.checked_next().expect("room")
        );
        assert_eq!(state.meta.tick, outcome.tick);
        assert_eq!(state.meta.revision, outcome.revision);

        // 报告的事件数是这个 tick 追加的事件数。
        let appended = state.narrative.events.len() - before_events;
        assert_eq!(
            outcome.events, appended,
            "outcome.events must equal the events actually appended"
        );
        assert!(outcome.events > 0, "every tick appends at least a digest");

        // 报告的变更数是正的，且等于按阶段的操作计数，
        // which are operation counts rather than elapsed time (clocks are forbidden here).
        assert!(
            outcome.mutations > 0,
            "a tick that mutates nothing is suspicious"
        );
        let per_stage: u64 = outcome.stage_timings.iter().map(|(_, ops)| *ops).sum();
        assert_eq!(
            per_stage, outcome.mutations as u64,
            "the per-stage operation counts must add up to the mutation count"
        );
        assert_ne!(
            state_hash(&state),
            before_hash,
            "a tick that changed nothing would make the counts meaningless"
        );

        // 每个阶段各出现一次，按升序，且只在它们运行时出现。
        let mut previous = None;
        for (stage, ops) in &outcome.stage_timings {
            if let Some(last) = previous {
                assert!(last < *stage, "stages must be reported in ascending order");
            }
            previous = Some(*stage);
            assert!(*ops > 0, "a stage with no mutations should not be reported");
        }
    }

    assert_eq!(state.meta.tick, Tick::new(24));
    assert_eq!(state.meta.revision, Revision::new(24));
}

#[test]
fn a_failing_system_rolls_the_whole_tick_back() {
    // The tick path is all-or-nothing. An early system lands a *valid* write and a *valid*
    // 事件，随后某个更晚的系统失败；整个 tick 必须被丢弃——时钟、
    // revision, the write, the event, the sequence counter and the scheduler bookkeeping.
    let mut state = common::sample_state(52);
    let registry = SystemRegistry::new(vec![
        Box::new(ValidEarlySystem),
        Box::new(FailingLateSystem),
    ])
    .expect("both test descriptors are valid");

    let before_hash = state_hash(&state);
    let before_tick = state.meta.tick;
    let before_revision = state.meta.revision;
    let before_hunger = common::hunger(&state, common::beings()[0]);
    let before_events = state.narrative.events.len();
    let before_sequence = state.narrative.next_sequence.get();

    let error = advance_once(&mut state, &registry).expect_err("the late system fails");
    assert!(
        matches!(
            error,
            SimError::System(SystemError::Failed { system, .. }) if system == LATE_ID
        ),
        "expected the late system's failure, got {error:?}"
    );

    // 时间没有动。
    assert_eq!(
        state.meta.tick, before_tick,
        "a failed tick must not advance the logical clock"
    );
    assert_eq!(
        state.meta.revision, before_revision,
        "a failed tick must not advance the revision"
    );

    // 早期系统的写入在失败前已被应用到工作克隆上；它绝不能
    // 存活到调用方的状态里。
    assert_eq!(
        common::hunger(&state, common::beings()[0]),
        before_hunger,
        "the early system's mutation survived a failed tick"
    );
    assert_eq!(
        state.narrative.events.len(),
        before_events,
        "an event survived a failed tick"
    );
    assert_eq!(
        state.narrative.next_sequence.get(),
        before_sequence,
        "the event sequence advanced on a failed tick"
    );
    assert_eq!(
        state_hash(&state),
        before_hash,
        "a failed tick must leave the world byte-identical"
    );

    // 连调度器自己的记账都不存活。
    assert_eq!(
        state.system_state.last_run(EARLY_ID),
        None,
        "the early system was recorded as having run on a failed tick"
    );
    assert_eq!(
        state.system_state.last_run(LATE_ID),
        None,
        "the failing system was recorded as having run on a failed tick"
    );

    // 对照：单独运行的早期系统确实落下了两处改变，所以上面的断言
    // 证明的是一次回滚，而不是一个什么都没做的系统。
    let mut control = common::sample_state(52);
    let early_only = SystemRegistry::new(vec![Box::new(ValidEarlySystem)])
        .expect("the early descriptor is valid");
    let outcome = advance_once(&mut control, &early_only).expect("the early system alone succeeds");
    assert_eq!(
        outcome.events, 1,
        "the early system appends exactly one event when it is allowed to run"
    );
    assert_eq!(common::hunger(&control, common::beings()[0]), EARLY_HUNGER);
    assert_eq!(control.narrative.events.len(), before_events + 1);
    assert_ne!(state_hash(&control), before_hash);
}

#[test]
fn applier_rejects_a_bad_mutation_inside_a_change_set() {
    // At the applier seam — the layer *below* the tick driver — a change set that names a
    // 一个不存在的 being 在任何东西落地之前就被拒绝，而失败不会
    // 毒害之后的 tick。这并未检验 tick 级回滚；上面的测试才检验。
    let mut state = common::sample_state(53);
    let before = state_hash(&state);

    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingHunger {
        id: EntityId::from_parts(EntityKind::Being, 4_242).expect("valid id"),
        value: BasisPoints::ZERO,
    });
    let context =
        world_sim::ApplyContext::new(state.meta.tick, SystemId::new(99), Stage::ResolveDomains);
    let error = world_sim::applier::apply(&mut state, &changes, &context);
    assert!(error.is_err());
    assert_eq!(
        state_hash(&state),
        before,
        "a rejected change set must not perturb the world"
    );

    // 而且之后一个完整的 tick 仍然可用：失败没有毒害状态。
    let registry = common::registry();
    let outcome = advance_once(&mut state, &registry).expect("tick");
    assert_eq!(outcome.tick, Tick::new(1));
    assert_ne!(state_hash(&state), before);
}

#[test]
fn tick_zero_is_the_first_tick() {
    let mut state = WorldState::default();
    assert_eq!(state.meta.tick, Tick::ZERO);
    // 一个空世界没有可以归档事件的实体，所以第一个 tick 只推进时间。
    let registry = common::registry();
    let outcome = advance_once(&mut state, &registry).expect("tick");
    assert_eq!(outcome.tick, Tick::new(1));
    assert_eq!(outcome.events, 0, "an empty world has nobody to narrate");
    assert!(
        outcome.mutations > 0,
        "each system still records that it ran"
    );
}
