//! Retention: what the log drops, what it must never drop, and what that is worth (JOB-0048).
//!
//! [`world_sim::retention`] 是纯策略模块，其单元测试锁定了 kind 表。本文件
//! 锁定四条主张，它们让 retention 策略值得存在，而不是一个数据丢失缺陷：
//!
//! * **a durable fact survives any budget** — `keep = 0` still keeps every war, dynasty, disaster
//!   以及锚点事件，因为它们在状态中没有别的去处；
//! * **the budget bounds the derived kinds and nothing else** — the newest `keep` contacts and
//!   tick 摘要留下，其余丢弃；
//! * **order is preserved and the sequence numbers are untouched** — pruning is a filter, not a
//!   重新编号，因此每个存活事件都保留它提交时所用的 `EventSequence`；
//! * **it is worth doing** — a real world driven by the shipped registry loses most of its log to
//!   该策略之下，不丢失任何一条 durable 事实。

mod common;

use std::collections::BTreeSet;

use world_domain::{EventActor, EventEnvelope, EventId, KindId, Payload, Tick};

use world_sim::retention::{DERIVED_KEEP, Retention, derived_kinds, plan, prune, retention_of};
use world_sim::state::WorldState;

/// Every event in the log, oldest first, as `(kind, sequence)` pairs.
fn shape(state: &WorldState) -> Vec<(String, u32)> {
    state
        .narrative
        .events
        .iter()
        .map(|event| (event.kind().as_str().to_string(), event.sequence().get()))
        .collect()
}

/// 向日志追加一条事实，如同某个系统写入的那样，并推进序列号。
fn plant(state: &mut WorldState, kind: &str) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        EventId::new(format!("planted_{}", sequence.get())).expect("event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        KindId::new(kind).expect("kind"),
        EventActor::System(world_domain::SystemId::new(37)),
        world_sim::state::WorldState::default()
            .physical
            .primary_planet
            .unwrap_or_else(|| primary(state)),
        Payload::new(Vec::new()),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("sequence room");
}

/// 一个在 `state` 中存在的 subject，供预置事件使用。
fn primary(state: &WorldState) -> world_domain::EntityId {
    state
        .physical
        .primary_planet
        .or_else(|| state.physical.regions.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
        .expect("the arm builds at least one entity")
}

/// 一个只含一个 region 和一个 location 的世界，使预置事实有合法的 subject。
fn seeded() -> WorldState {
    use world_domain::{EntityKind, Grams};
    let mut state = WorldState::default();
    state.meta.world_seed = 48;
    let region = world_domain::EntityId::from_parts(EntityKind::Region, 1).expect("region");
    let location = world_domain::EntityId::from_parts(EntityKind::Location, 1).expect("location");
    state.physical.regions.insert(
        region,
        world_sim::state::Region {
            id: region,
            name: "r".to_string(),
            climate_code: 8,
            food_capacity: Grams::new(1_000),
            x: 0,
            y: 0,
        },
    );
    state.physical.locations.insert(
        location,
        world_sim::state::Location {
            id: location,
            region,
            name: "l".to_string(),
            food_stock: Grams::new(500),
            food_capacity: Grams::new(1_000),
            regen_per_tick: Grams::ZERO,
        },
    );
    state
}

/// 一个日志，含 `contacts` 条 contact 事件，每十个事件插入一条 durable 事实。
fn interleaved(contacts: usize, durable_every: usize) -> WorldState {
    let mut state = seeded();
    for index in 0..contacts {
        plant(&mut state, "being.contact");
        plant(&mut state, "narrative.tick_digest");
        if durable_every > 0 && index % durable_every == 0 {
            plant(&mut state, "politics.dynasty_ascended");
            plant(&mut state, "military.war");
            plant(&mut state, "fate.anchor_due");
        }
    }
    state
}

#[test]
fn archive_moves_history_into_a_fold_mirror_instead_of_losing_it() {
    use world_sim::retention::{DURABLE_KEEP, commit_archive, plan_archive};

    let mut state = seeded();
    for kind in [
        "exploration.dungeon_discovered",
        "exploration.dungeon_delved",
        "exploration.quest_posted",
        "exploration.quest_closed",
        "exploration.route_charted",
        "exploration.colony_founded",
        "exploration.first_contact",
        "exploration.expedition_launched",
    ] {
        plant(&mut state, kind);
    }
    for _ in 0..=DURABLE_KEEP {
        plant(&mut state, "being.durable_fact");
    }
    let planted = state.narrative.events.len();
    assert_eq!(planted, DURABLE_KEEP + 9);

    let plan = plan_archive(&state, DURABLE_KEEP, DERIVED_KEEP)
        .expect("nine durable events overflow the budget");
    assert_eq!(plan.archived.len(), 9);
    assert_eq!(plan.dropped_derived, 0);
    commit_archive(&mut state, &plan);

    assert_eq!(
        state.narrative.events.len(),
        DURABLE_KEEP,
        "the live log should hold exactly the durable budget"
    );
    assert_eq!(
        state.narrative.history.as_slice(),
        plan.archived.as_slice(),
        "the memory mirror must hold exactly what left the live log"
    );
    let folded: Vec<u32> = state
        .narrative
        .folded_events()
        .map(|event| event.sequence().get())
        .collect();
    assert_eq!(
        folded.len(),
        planted,
        "a fold reader lost an archived event"
    );
    assert!(
        folded.windows(2).all(|pair| pair[0] < pair[1]),
        "the archived mirror and live log are not in sequence order"
    );
    assert_eq!(state.narrative.archived_through, plan.through);
    assert_eq!(state.narrative.archive_digest, plan.digest);
}

#[test]
fn a_durable_fact_survives_any_budget() {
    // The property the module exists to guarantee. `keep = 0` is the adversarial input: it asks
    // 让策略丢弃一切它被允许丢弃的东西。
    let mut state = interleaved(50, 5);
    let durable_before: Vec<(String, u32)> = shape(&state)
        .into_iter()
        .filter(|(kind, _)| retention_of(kind) == Retention::Durable)
        .collect();
    assert!(
        !durable_before.is_empty(),
        "the arm must plant durable facts or it proves nothing"
    );

    let executed = prune(&mut state, 0);
    assert!(executed.drop > 0, "a budget of zero must drop something");

    let durable_after: Vec<(String, u32)> = shape(&state)
        .into_iter()
        .filter(|(kind, _)| retention_of(kind) == Retention::Durable)
        .collect();
    assert_eq!(
        durable_after, durable_before,
        "a durable fact was dropped, or its sequence was changed"
    );
    // 并且每个 derived 事件都已消失，因为预算为零。
    let derived_left = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    assert_eq!(derived_left, 0);
}

#[test]
fn the_budget_keeps_the_newest_of_each_derived_kind() {
    let mut state = interleaved(40, 8);
    let all = shape(&state);
    let contacts_before: Vec<u32> = all
        .iter()
        .filter(|(kind, _)| kind == "being.contact")
        .map(|(_, sequence)| *sequence)
        .collect();
    let digests_before: Vec<u32> = all
        .iter()
        .filter(|(kind, _)| kind == "narrative.tick_digest")
        .map(|(_, sequence)| *sequence)
        .collect();
    assert_eq!(contacts_before.len(), 40);
    assert_eq!(digests_before.len(), 40);

    let executed = prune(&mut state, 10);
    assert_eq!(
        executed.drop, 60,
        "forty contacts and forty digests, ten each kept"
    );

    let after = shape(&state);
    let contacts_after: Vec<u32> = after
        .iter()
        .filter(|(kind, _)| kind == "being.contact")
        .map(|(_, sequence)| *sequence)
        .collect();
    let digests_after: Vec<u32> = after
        .iter()
        .filter(|(kind, _)| kind == "narrative.tick_digest")
        .map(|(_, sequence)| *sequence)
        .collect();
    // 每种最新的十条，按提交顺序排列。
    assert_eq!(contacts_after, contacts_before[30..].to_vec());
    assert_eq!(digests_after, digests_before[30..].to_vec());
}

#[test]
fn pruning_filters_and_never_renumbers() {
    let mut state = interleaved(30, 6);
    let before: Vec<u32> = state
        .narrative
        .events
        .iter()
        .map(|event| event.sequence().get())
        .collect();
    let next_before = state.narrative.next_sequence;
    prune(&mut state, 4);
    let after: Vec<u32> = state
        .narrative
        .events
        .iter()
        .map(|event| event.sequence().get())
        .collect();

    // 存活的序列号是原序列的子序列：顺序保留，无一虚构。
    let mut cursor = 0usize;
    for sequence in &after {
        while cursor < before.len() && before[cursor] != *sequence {
            cursor += 1;
        }
        assert!(
            cursor < before.len(),
            "sequence {sequence} was invented by pruning"
        );
        cursor += 1;
    }
    assert!(
        after.len() < before.len(),
        "the arm must actually drop something"
    );
    // 下一个序列号未被改动：prune 删除历史，而不回拨时间。
    assert_eq!(state.narrative.next_sequence, next_before);
    // 并且存活序列严格递增，这是日志自身的不变量。
    for pair in after.windows(2) {
        assert!(pair[0] < pair[1]);
    }
}

#[test]
fn a_log_under_budget_is_untouched() {
    let mut state = interleaved(5, 0);
    let before = shape(&state);
    let executed = prune(&mut state, DERIVED_KEEP);
    assert!(executed.is_noop());
    assert_eq!(shape(&state), before);
    // 并且 plan 与执行结果一致。
    let computed = plan(&state.narrative.events, DERIVED_KEEP);
    assert_eq!(computed.drop, 0);
    assert_eq!(computed.keep(), state.narrative.events.len());
}

#[test]
fn a_real_world_loses_most_of_its_log_and_no_history() {
    // 为策略提供依据的测量：驱动出货的 registry 跑几百个
    // tick，看看单次 prune 要付出多少代价。
    use world_sim::{SystemRegistry, advance_once};

    let mut state = seeded();
    // 一个人群，让 contact 事件真正触发。
    for counter in 1..=40u128 {
        let id = world_domain::EntityId::from_parts(world_domain::EntityKind::Being, counter)
            .expect("being");
        state.society.beings.insert(
            id,
            world_sim::state::Being {
                id,
                name: format!("b{counter}"),
                location: world_sim::state::WorldState::default()
                    .physical
                    .locations
                    .keys()
                    .next()
                    .copied()
                    .unwrap_or_else(|| primary(&state)),
                hunger: world_domain::BasisPoints::new(1_000),
                energy: world_domain::BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    // 把人群指向该分支自己的 location。
    let home = primary(&state);
    for being in state.society.beings.values_mut() {
        being.location = home;
    }

    let registry: SystemRegistry = world_sim::systems::default_registry().expect("registry");
    for _ in 0..200 {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    let before_total = state.narrative.events.len();
    let durable_before: BTreeSet<u32> = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .map(|event| event.sequence().get())
        .collect();
    assert!(
        before_total > DERIVED_KEEP,
        "the arm must exceed the budget"
    );

    // 四十个 being 跑两百个 tick 产生的 contact 事件，比跑四百个 tick 的
    // 分支更少，因此预算必须按该分支实际产生的量来设，而不是设在
    // `DERIVED_KEEP`，那是按数千个 being 的世界定量的。被测的性质
    // 是「durable 事实存活」，而只有当 prune 真的删掉了
    // 东西时它才有意义，因此这里的预算取 derived 总量的八分之一。
    let derived_before = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    assert!(
        derived_before > 8,
        "the arm needs enough derived events to prune: {derived_before}"
    );
    let budget = derived_before / 8;

    let executed = prune(&mut state, budget);
    assert!(
        executed.drop > 0,
        "the arm pruned nothing at budget {budget}"
    );
    let durable_after: BTreeSet<u32> = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .map(|event| event.sequence().get())
        .collect();
    assert_eq!(
        durable_after, durable_before,
        "pruning a driven world lost history"
    );
    // 被删掉的大多是 derived，日志现在按每个 derived kind 的预算受限。
    let derived_after = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    // 上界是「预算 × 派生种类数」而不是「预算 × 2」：这个测试数的是**全部**派生事件，
    // 而 `prune` 的预算是**每一类**各一份。R7a 之前恰好只有两类（being.contact 与
    // narrative.tick_digest），所以写成 2 与写成种类数当时是同一个数；现在 seir.census
    // 是第三类，写死的 2 会把一条正确的行为判成失败。改成 `derived_kinds().len()` 是让
    // 断言继续表达它本来就在表达的那条不变量，而不是放宽它。
    assert!(
        derived_after <= budget * derived_kinds().len(),
        "derived events are not bounded: {derived_after} left at budget {budget} x {} kind(s)",
        derived_kinds().len()
    );
    assert!(executed.drop > 0);
}

#[test]
fn a_second_prune_is_a_noop() {
    // 幂等性：每个 tick 都调用 prune 的调用方，在第一次之后不应再付出代价。
    let mut state = interleaved(60, 10);
    let first = prune(&mut state, 5);
    assert!(first.drop > 0);
    let snapshot = shape(&state);
    let second = prune(&mut state, 5);
    assert!(second.is_noop(), "pruning twice dropped more: {second:?}");
    assert_eq!(shape(&state), snapshot);
}

#[test]
fn the_plan_predicts_what_prune_does_not_just_how_much() {
    // `plan` 是试运行，所以它的 `drop` 计数必须等于 `prune` 随后删除的数量，而
    // prediction must be the *newest* events, not merely the right number of them. Counting
    // 正向而非反向遍历会给出相同总数却保留最旧的，这正是
    // 只看计数不足以作为断言的缘故。
    let mut state = interleaved(40, 8);
    let before = shape(&state);
    let predicted = plan(&state.narrative.events, 6);
    assert!(predicted.drop > 0);

    let executed = prune(&mut state, 6);
    assert_eq!(
        executed, predicted,
        "the dry run and the execution disagree"
    );
    assert_eq!(state.narrative.events.len(), predicted.keep());

    // 存活项恰好是每个 derived kind 的尾部加上所有 durable 事件，按顺序排列。
    let mut kept_contacts = 0usize;
    let mut kept_digests = 0usize;
    let mut tail: Vec<(String, u32)> = Vec::new();
    for (kind, sequence) in before.iter().rev() {
        if retention_of(kind) != Retention::Derived {
            continue;
        }
        let counter = if kind == "being.contact" {
            &mut kept_contacts
        } else {
            &mut kept_digests
        };
        *counter += 1;
        if *counter <= 6 {
            tail.push((kind.clone(), *sequence));
        }
    }
    let tail: Vec<(String, u32)> = tail.into_iter().rev().collect();
    let derived_after: Vec<(String, u32)> = shape(&state)
        .into_iter()
        .filter(|(kind, _)| retention_of(kind) == Retention::Derived)
        .collect();
    assert_eq!(
        derived_after, tail,
        "the surviving derived events are not the newest ones"
    );
}

#[test]
fn the_session_prunes_and_a_driven_session_stays_bounded() {
    // 接线分支：`prune` 的正确性若无人调用便一文不值。这里驱动一个真实的
    // `WorldSession` 跑得足够远，使其日志本会超出预算，然后检查它并未超出。
    //
    // It uses the shared fixture in `tests/common/` rather than a hand-built world: that world is
    // 已知会 tick 的，这在这里很重要——一个跑零个 tick 的分支会满足下面每一条
    // 「有界」断言，却什么也没有证明。因此该分支首先断言它
    // 确实推进了。
    use crate::common::in_memory_sink::InMemorySink;
    use crate::common::sample_state;
    use world_sim::session::WorldSession;

    let mut session = WorldSession::new(
        sample_state(48),
        world_sim::systems::default_registry().expect("the shipped registry"),
        InMemorySink::new(),
    );
    // 会话以 `Ready` 开始，在启动前拒绝推进；proposals 的
    // 夹具也这样做。
    session.start().expect("a fresh session starts");
    // 运行超过预算所能容纳的 tick 数，使未 prune 的日志不可能被忽略。
    let ticks = u64::try_from(DERIVED_KEEP).unwrap_or(1) * 2;
    let mut advanced = 0u64;
    for _ in 0..ticks {
        if session.advance(1).is_err() {
            break;
        }
        advanced += 1;
    }
    // R66 之后会话只在日边界裁剪，调用结束不再兜底裁一次；把世界推到
    // 下一个日边界，才能让「预算」这条断言看到裁剪后的稳定上界，而不是
    // 半天内多出来的最多 `ticks_per_day - 1` 条。
    let period = u64::from(session.world().rules.ticks_per_day.max(1));
    let mut guard = 0u64;
    while !session.world().meta.tick.get().is_multiple_of(period) && guard < period {
        if session.advance(1).is_err() {
            break;
        }
        advanced += 1;
        guard += 1;
    }
    assert!(
        advanced > 0,
        "the arm advanced no ticks at all, so it proves nothing about pruning"
    );
    let log = &session.world().narrative.events;
    let derived = log
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    // 同一条不变量：预算按种类各算一份，所以上界是 `DERIVED_KEEP × 派生种类数`。
    assert!(
        derived <= DERIVED_KEEP * derived_kinds().len(),
        "the session's log is not bounded: {derived} derived events after {advanced} ticks \
         at a per-kind budget of {DERIVED_KEEP} over {} kind(s)",
        derived_kinds().len()
    );
    // 清晰的判别器：`narrative_system` 每个 tick 恰好写一条 `narrative.tick_digest`，
    // tick, so an unpruned session log holds *exactly* `advanced` of them. Anything fewer means
    // 前提是 retention 过程真的跑过。改为比较整个日志长度什么也证明不了——其中大
    // 部分都是必须保留的 durable 历史。
    let digests = log
        .iter()
        .filter(|event| event.kind().as_str() == "narrative.tick_digest")
        .count();
    let ticks = usize::try_from(advanced).unwrap_or(usize::MAX);
    assert!(
        digests < ticks,
        "the session filed one digest per tick and kept all {digests} of them for {ticks} ticks, \
         so it never pruned"
    );
    assert!(
        digests <= DERIVED_KEEP,
        "the digest kind is not bounded: {digests} kept at a budget of {DERIVED_KEEP}"
    );
}

#[test]
fn the_default_kind_survives_a_world_that_never_classified_it() {
    // 反向分支：一个从未有人听说的 kind 必须表现得像 durable 一样。如果
    // 表的默认值有朝一日翻转，失败的就是这个分支。
    let mut state = seeded();
    let subject = primary(&state);
    for kind in [
        "some.future.kind",
        "being.contact_attempt",
        "politics.unknown",
    ] {
        plant(&mut state, kind);
    }
    assert_eq!(state.narrative.events.len(), 3);
    let executed = prune(&mut state, 0);
    assert!(
        executed.is_noop(),
        "an unclassified kind was treated as droppable"
    );
    assert_eq!(state.narrative.events.len(), 3);
    for event in &state.narrative.events {
        assert_eq!(event.subject(), subject);
    }
    assert_eq!(Tick::ZERO, state.meta.tick);
}

// ------------------------------------------------------------- the archive (OPEN-25)

/// 会话归档分支：durable 日志超过 `DURABLE_KEEP` 的世界，必须在写出快照之前把
/// 最旧的 durable 事实移入归档。
///
/// 这是以测量而非断言形式给出的对账标准：
/// sink 收到的记录数等于离开活跃日志的 durable 事件数，而
/// 状态最终声称的摘要，正是那些记录产生的摘要。
#[test]
fn the_session_archives_the_oldest_durable_events_before_saving() {
    use crate::common::in_memory_sink::InMemorySink;
    use world_sim::retention::{DURABLE_KEEP, commit_archive, plan_archive};
    use world_sim::session::WorldSession;

    let mut state = seeded();
    let planted = DURABLE_KEEP + 500;
    for _ in 0..planted {
        plant(&mut state, "being.durable_fact");
    }
    let before = state.narrative.events.len();
    assert_eq!(before, planted);

    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session =
        WorldSession::new(state, world_sim::systems::default_registry().unwrap(), sink);
    session.start().expect("a fresh session starts");
    session
        .save()
        .expect("the archive is written and the save succeeds");

    let world = session.world();
    assert_eq!(
        world.narrative.events.len(),
        DURABLE_KEEP,
        "the live log should hold exactly the durable budget"
    );
    assert_ne!(
        world.narrative.archive_digest, [0u8; 32],
        "the world claims no archive but events left the log"
    );
    let archived = handle.archived();
    assert_eq!(
        archived.len(),
        before - DURABLE_KEEP,
        "the archive holds a different number of records than the log lost"
    );
    assert_eq!(
        world.narrative.archive_digest,
        handle.archive_digest(),
        "the state claims a digest the sink's archive does not carry"
    );
    assert_eq!(
        world.narrative.archived_through.get(),
        archived.last().unwrap().sequence,
        "the watermark is not the last archived sequence"
    );

    // 该主张仅凭记录即可验证，回放所做的正是这件事。
    let mut digest = world_store::archive::EMPTY_DIGEST;
    for record in &archived {
        digest = world_store::archive::chain_step(&digest, &record.encode());
    }
    assert_eq!(digest, world.narrative.archive_digest);

    // 第二次保存若没有可归档的内容，不得移动边界。
    let after_first = world.narrative.archive_digest;
    session.save().expect("a second save succeeds");
    assert_eq!(session.world().narrative.archive_digest, after_first);
    assert_eq!(handle.archived().len(), archived.len());

    // And the plan/commit pair is still a pure function: planning the archived world again
    // 返回空，因为没有内容超过上限。
    assert!(plan_archive(session.world(), DURABLE_KEEP, DERIVED_KEEP).is_none());
    let _ = commit_archive;
}

/// 失败分支：如果归档无法写入，保存会以 `SinkStep::Archive` 中止，
/// 世界保持原样——不声称摘要，也不丢事件。
#[test]
fn a_failed_archive_write_leaves_the_world_untouched() {
    use crate::common::in_memory_sink::InMemorySink;
    use world_sim::SessionError;
    use world_sim::SinkStep;
    use world_sim::retention::DURABLE_KEEP;
    use world_sim::session::WorldSession;

    let mut state = seeded();
    for _ in 0..(DURABLE_KEEP + 200) {
        plant(&mut state, "being.durable_fact");
    }
    let before = state.clone();
    let log_before = before.narrative.events.len();

    let sink = InMemorySink::new();
    let handle = sink.handle();
    handle.fail_archive(true);
    let mut session =
        WorldSession::new(state, world_sim::systems::default_registry().unwrap(), sink);
    session.start().expect("a fresh session starts");

    let error = session.save().expect_err("the save must fail");
    match error {
        SessionError::Save {
            step: SinkStep::Archive,
            ..
        } => {}
        other => panic!("expected an archive failure, got {other}"),
    }
    let world = session.world();
    assert_eq!(
        world.narrative.events.len(),
        log_before,
        "the live log lost events even though the archive write failed"
    );
    assert_eq!(
        world.narrative.archive_digest, [0u8; 32],
        "the world claims an archive the file does not contain"
    );
    assert!(handle.archived().is_empty(), "records were archived anyway");
    assert_eq!(
        handle.counts().commits,
        0,
        "a snapshot was committed despite the archive failure"
    );
}

/// 回放分支：归档丢失了一条记录的世界必须拒绝加载。
///
/// 这是 OPEN-25 中「绝不降级以跳过检查」的那一半。活跃日志完好，
/// 快照仍可解码；唯一不对的是被移除的前缀比
/// 状态所声称的更短，仅这一点就必须阻止回放——否则被静默截断的归档会
/// 看起来与一个从未持有该记录的归档一模一样。
#[test]
fn a_lost_archived_record_stops_replay() {
    use crate::common::in_memory_sink::InMemorySink;
    use world_sim::SessionError;
    use world_sim::SinkStep;
    use world_sim::retention::DURABLE_KEEP;
    use world_sim::session::WorldSession;

    let mut state = seeded();
    for _ in 0..(DURABLE_KEEP + 300) {
        plant(&mut state, "being.durable_fact");
    }
    let world_id = state.meta.world_id;

    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = WorldSession::new(
        state,
        world_sim::systems::default_registry().unwrap(),
        sink.clone(),
    );
    session.start().expect("a fresh session starts");
    session.save().expect("the save archives the prefix");
    let archived = handle.archived();
    assert!(
        archived.len() > 1,
        "the test needs at least two archived records to drop one"
    );

    // 一条归档记录消失，如同文件被截断或只复制了一部分。
    handle.drop_archived(archived[0].sequence);
    let error = WorldSession::open(
        world_id,
        world_sim::systems::default_registry().unwrap(),
        sink.clone(),
    )
    .expect_err("a world whose archive lost a record must not load");
    match error {
        SessionError::Save {
            step: SinkStep::ReadArchive,
            source,
        } => {
            let text = source.to_string();
            assert!(
                text.contains("does not match"),
                "the failure should be an archive mismatch, got: {text}"
            );
        }
        other => panic!("expected an archive mismatch, got {other}"),
    }

    // 而当整个归档都不见了，消息指向缺失的文件，而不是不匹配：一个世界
    // 声称自己拥有归档的世界绝不能像没有归档那样加载。
    handle.clear_archive();
    let error = WorldSession::open(
        world_id,
        world_sim::systems::default_registry().unwrap(),
        sink,
    )
    .expect_err("a world claiming an absent archive must not load");
    match error {
        SessionError::Save {
            step: SinkStep::ReadArchive,
            source,
        } => {
            let text = source.to_string();
            assert!(
                text.contains("claims an archive that is not on disk"),
                "the missing-file failure lost its message: {text}"
            );
        }
        other => panic!("expected an archive-not-on-disk failure, got {other}"),
    }
}

/// 回放分支的重建：一次保存所持久化的归档状态，可以仅从
/// 未归档的日志重建出来。
///
/// `worldctl replay` 从最旧的保存重新模拟，因此它到达较晚一次保存的 tick 时，
/// durable 前缀仍在活跃日志中，而已记录的快照早已把
/// 该前缀移入了文件。[`WorldSession::settle_archive`] 在内存中重放该事务；
/// this test pins that the reconstruction is exact  same live log, same watermark, same digest,
/// 得到相同的 state hash，因为任何不足都会让一次诚实的回放看起来像分叉。
#[test]
fn settle_archive_reconstructs_the_state_a_save_persisted() {
    use crate::common::in_memory_sink::InMemorySink;
    use world_sim::projection::state_hash;
    use world_sim::retention::DURABLE_KEEP;
    use world_sim::session::WorldSession;

    let mut state = seeded();
    for _ in 0..(DURABLE_KEEP + 400) {
        plant(&mut state, "being.durable_fact");
        // 交错出现的 derived 事件不得改变重建出的边界。
        plant(&mut state, "being.contact");
    }
    let pristine = state.clone();

    let sink = InMemorySink::new();
    let mut saved = WorldSession::new(
        state,
        world_sim::systems::default_registry().unwrap(),
        sink.clone(),
    );
    saved.start().expect("a fresh session starts");
    saved.save().expect("the save archives the prefix");
    let archived_state = saved.world();
    assert_ne!(
        archived_state.narrative.archive_digest, [0u8; 32],
        "the save was supposed to archive"
    );

    // 回放所做的事：从归档前的日志出发，重建该事务。
    let mut replayed = WorldSession::new(
        pristine,
        world_sim::systems::default_registry().unwrap(),
        sink,
    );
    let moved = replayed.settle_archive();
    assert!(
        moved > 0,
        "the reconstruction archived nothing, so it could not reproduce the saved state"
    );

    let reconstructed = replayed.world();
    assert_eq!(
        reconstructed.narrative.archive_digest, archived_state.narrative.archive_digest,
        "the reconstructed chain digest differs from the one the save wrote"
    );
    assert_eq!(
        reconstructed.narrative.archived_through, archived_state.narrative.archived_through,
        "the reconstructed watermark differs from the recorded one"
    );
    assert_eq!(
        state_hash(reconstructed),
        state_hash(archived_state),
        "the reconstructed world is not the world that was persisted"
    );
}
