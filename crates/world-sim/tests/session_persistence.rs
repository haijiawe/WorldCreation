//! 跨过存档 port 的流程：写快照、重新加载、回放。
//!
//! 这里每个测试都在 [`InMemorySink`] 上驱动 [`WorldSession`]，它是对
//! 已冻结的 [`world_store::saves::SaveSink`] port 的真实实现，而不是 mock：它执行同样的
//! invariants a file-backed sink must (bytes before pointer, monotonic generations, payload hash
//! and length verified on read), so a session bug shows up here as a failed save rather than as a
//! 后来才发现世界损坏。
//!
//! 这些测试承载的规则是 JOB-0004 §5.1 里需要存储的那些：
//!
//! * rule 2 — the snapshot payload is `postcard(WorldState)` and its `blake3` equals `state_hash`;
//! * rule 3 — save then load is lossless, hash for hash;
//! * rule 6 — a replay over a chain of saves reproduces every hash, and a save that contradicts
//!   历史在其 tick 上被报告为分歧。

mod common;

use common::in_memory_sink::InMemorySink;
use common::{registry, run_ticks, sample_state};
use world_domain::{Revision, SchemaVersion, Tick, WorldId};
use world_sim::state::WorldState;
use world_sim::{Fingerprint, SessionError, SessionState, SinkStep, WorldSession, state_hash};
use world_store::Codec;
use world_store::saves::SaveError;

/// 每个测试都构建的世界：`sample_state` 从种子推导出世界 id。
const SEED: u64 = 7;

fn world_id(seed: u64) -> WorldId {
    sample_state(seed).meta.world_id
}

/// 一个在夹具世界上、处于 `Ready` 的 session。
fn session(seed: u64, sink: InMemorySink) -> WorldSession<InMemorySink> {
    WorldSession::new(sample_state(seed), registry(), sink)
}

fn encoded(world: &WorldState) -> Vec<u8> {
    Codec::Postcard
        .serialize(world)
        .expect("a world is postcard-serialisable")
}

fn decoded(payload: &[u8]) -> WorldState {
    Codec::Postcard
        .deserialize(payload)
        .expect("payload is a postcard world")
}

/// A payload that decodes to a world that is *not* the one the session advanced to: same tick, same
/// 形状相同，只有一个字符串不同。这就是损坏的回放输入长什么样——容器和
/// 哈希都是一致的，只有内容与历史相悖。
fn tampered_payload(payload: &[u8]) -> Vec<u8> {
    let mut world = decoded(payload);
    world.meta.name.push_str(" (tampered)");
    encoded(&world)
}

// ------------------------------------------------------------------ 规则 2：payload 用 postcard

#[test]
fn the_snapshot_payload_is_the_postcard_world_and_hashes_to_state_hash() {
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(SEED, sink);
    let saved_world = session.world().clone();

    let meta = session.save().expect("save succeeds");

    let payload = handle.payload_of(meta.generation).expect("the bytes exist");
    // byte-identical to `postcard(WorldState)`, with the raw codec, not the crate helper
    assert_eq!(payload, postcard::to_allocvec(&saved_world).unwrap());
    assert_eq!(decoded(&payload), saved_world);
    // `payload_hash` 是未压缩 payload 的 `blake3`，并且等于 `state_hash`
    assert_eq!(
        meta.snapshot.payload_hash,
        *blake3::hash(&payload).as_bytes()
    );
    assert_eq!(meta.snapshot.payload_hash, state_hash(&saved_world));
    assert_eq!(meta.snapshot.payload_len, payload.len() as u64);
    assert_eq!(meta.snapshot.schema_version, SchemaVersion::CURRENT);
    // 指针描述的是被保存的那个世界，而不是别的某个 tick
    assert_eq!(meta.world_id, saved_world.meta.world_id);
    assert_eq!(meta.tick, saved_world.meta.tick);
    assert_eq!(meta.revision, saved_world.meta.revision);
}

// ------------------------------------------------------------------ rule 3: save -> load is lossless

#[test]
fn save_then_open_is_lossless_hash_for_hash() {
    let seed = 21;
    let sink = InMemorySink::new();
    let mut session = session(seed, sink.clone());
    session.start().unwrap();
    session.advance(7).unwrap();
    let before = session.world().clone();
    let before_hash = state_hash(&before);

    let meta = session.save().expect("save succeeds");
    assert_eq!(meta.tick, before.meta.tick);
    assert_eq!(meta.revision, before.meta.revision);

    let mut reopened = WorldSession::open(world_id(seed), registry(), sink).expect("open");
    assert_eq!(reopened.state(), SessionState::Ready);
    assert_eq!(reopened.world(), &before);
    assert_eq!(state_hash(reopened.world()), before_hash);
    assert_eq!(reopened.tick(), before.meta.tick);
    assert_eq!(reopened.last_save().map(|meta| meta.generation), Some(1));
    // generation 高水位来自索引，所以下一次存档不会撞上
    assert_eq!(reopened.save().unwrap().generation, 2);
}

#[test]
fn saving_is_allowed_from_ready_running_and_paused_and_returns_to_that_state() {
    let seed = 22;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink);

    session.save().expect("Ready saves");
    assert_eq!(session.state(), SessionState::Ready);

    session.start().unwrap();
    session.advance(2).unwrap();
    session.save().expect("Running saves");
    assert_eq!(session.state(), SessionState::Running);

    session.pause().unwrap();
    session.save().expect("Paused saves");
    assert_eq!(session.state(), SessionState::Paused);

    assert_eq!(handle.generations(), vec![3, 2, 1]);
    assert_eq!(session.last_save().map(|meta| meta.generation), Some(3));
}

// ------------------------------------------------------------------ opening

#[test]
fn open_without_a_save_reports_not_found() {
    let seed = 23;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let error = WorldSession::open(world_id(seed), registry(), sink).expect_err("nothing to load");
    match error {
        SessionError::Save { step, source } => {
            assert_eq!(step, SinkStep::ReadIndex);
            assert!(matches!(source, SaveError::NotFound { world } if world == world_id(seed)));
        }
        other => panic!("expected a Save error, got {other:?}"),
    }
    assert_eq!(handle.counts().writes, 0);
    assert_eq!(handle.counts().commits, 0);
}

// ------------------------------------------------------------------ 崩溃窗口

#[test]
fn the_crash_window_is_recoverable_with_load_previous() {
    let seed = 24;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink);

    session.start().unwrap();
    session.advance(3).unwrap();
    let first = session.world().clone();
    let gen1 = session.save().unwrap();
    session.advance(4).unwrap();
    let second = session.world().clone();
    let gen2 = session.save().unwrap();
    assert_eq!((gen1.generation, gen2.generation), (1, 2));
    assert_eq!(handle.latest_generation(), Some(2));

    let loaded = session
        .load_previous()
        .expect("generation 1 is still there");
    assert_eq!(loaded.generation, 1);
    assert_eq!(session.state(), SessionState::Ready);
    assert_eq!(session.world(), &first);
    assert_eq!(state_hash(session.world()), state_hash(&first));
    assert_ne!(state_hash(&first), state_hash(&second));

    // 恢复不得把 sink 已经有的 generation 交给 session
    let next = session.save().expect("save after a rollback");
    assert_eq!(next.generation, 3);
    assert_eq!(handle.generations(), vec![3, 2, 1]);
    assert_eq!(session.world(), &first);
}

#[test]
fn a_fresh_session_adopting_an_older_generation_cannot_reuse_a_newer_generation() {
    let seed = 36;
    let sink = InMemorySink::new();
    let handle = sink.handle();

    let mut writer = session(seed, sink.clone());
    writer.start().unwrap();
    writer.advance(2).unwrap();
    let first = writer.world().clone();
    writer.save().unwrap();
    writer.advance(2).unwrap();
    writer.save().unwrap();
    assert_eq!(handle.generations(), vec![2, 1]);

    // 一个从未写过那些存档的 session：它的 generation 计数器从 1 开始，所以恢复
    // generation 1 不能让下一次存档撞上仍存在于
    // the index. Only a sink that enforces monotonic generations (as a real one must) notices.
    let mut reader = session(seed, sink.clone());
    let loaded = reader.load_previous().expect("generation 1 is still there");
    assert_eq!(loaded.generation, 1);
    assert_eq!(reader.world(), &first);

    let next = reader.save().expect("a save after a rollback must succeed");
    assert_eq!(next.generation, 3, "the high-water mark is the newest save");
    assert_eq!(handle.generations(), vec![3, 2, 1]);
    assert_eq!(reader.state(), SessionState::Ready);
}

#[test]
fn load_generation_restores_an_older_save() {
    let seed = 25;
    let sink = InMemorySink::new();
    let mut session = session(seed, sink);
    session.start().unwrap();
    session.advance(2).unwrap();
    let first = session.world().clone();
    session.save().unwrap();
    session.advance(2).unwrap();
    session.save().unwrap();

    let meta = session.load_generation(1).unwrap();
    assert_eq!(meta.generation, 1);
    assert_eq!(session.world(), &first);
    assert_eq!(session.state(), SessionState::Ready);

    let error = session.load_generation(99).expect_err("no such generation");
    assert!(matches!(
        error,
        SessionError::Save {
            step: SinkStep::ReadIndex,
            source: SaveError::NotFound { .. }
        }
    ));
    assert_eq!(session.world(), &first);
}

// ------------------------------------------------------------------ 故障注入

#[test]
fn a_failed_write_snapshot_fails_the_session_and_keeps_the_world() {
    let seed = 26;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink);

    session.start().unwrap();
    session.advance(2).unwrap();
    let saved = session.world().clone();
    session.save().unwrap();
    session.advance(3).unwrap();
    let unsaved = session.world().clone();

    handle.fail_write_snapshot(true);
    let error = session.save().expect_err("write_snapshot was told to fail");
    match error {
        SessionError::Save { step, source } => {
            assert_eq!(step, SinkStep::WriteSnapshot);
            assert!(matches!(source, SaveError::Io { .. }));
        }
        other => panic!("expected a Save error at write_snapshot, got {other:?}"),
    }
    // session 失败了，但没有东西丢失或被推进
    assert_eq!(session.state(), SessionState::Failed);
    assert_eq!(session.world(), &unsaved);
    assert_eq!(state_hash(session.world()), state_hash(&unsaved));
    assert_eq!(handle.counts().commits, 1, "the pointer was never touched");
    assert_eq!(handle.generations(), vec![1]);

    // 恢复：最后一个好的 generation 仍然可加载
    handle.fail_write_snapshot(false);
    let meta = session.load_generation(1).expect("recovery from Failed");
    assert_eq!(meta.generation, 1);
    assert_eq!(session.state(), SessionState::Ready);
    assert_eq!(session.world(), &saved);
    assert_eq!(session.save().unwrap().generation, 2);
}

#[test]
fn a_failed_commit_pointer_keeps_the_previous_generation_authoritative() {
    let seed = 27;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink);

    session.start().unwrap();
    session.advance(2).unwrap();
    let saved = session.world().clone();
    session.save().unwrap();
    session.advance(3).unwrap();
    let unsaved = session.world().clone();

    handle.fail_commit_pointer(true);
    let error = session.save().expect_err("commit_pointer was told to fail");
    match error {
        SessionError::Save { step, source } => {
            assert_eq!(step, SinkStep::CommitPointer);
            assert!(matches!(source, SaveError::Io { .. }));
        }
        other => panic!("expected a Save error at commit_pointer, got {other:?}"),
    }
    assert_eq!(session.state(), SessionState::Failed);
    assert_eq!(session.world(), &unsaved);
    // 字节已经写出，但指针从未移动：索引仍然恰好有一次存档
    assert_eq!(handle.counts().writes, 2);
    assert_eq!(handle.counts().commits, 1);
    assert_eq!(handle.counts().reads, 0);
    assert_eq!(handle.generations(), vec![1]);
    assert_eq!(
        handle.snapshot_paths().len(),
        2,
        "the orphan bytes stayed put"
    );

    handle.fail_commit_pointer(false);
    let meta = session.load_generation(1).expect("recovery from Failed");
    assert_eq!(session.world(), &saved);
    assert_eq!(meta.generation, 1);
    assert_eq!(session.save().unwrap().generation, 2);
}

#[test]
fn a_corrupt_payload_is_reported_as_a_read_failure_and_not_adopted() {
    let seed = 28;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink);
    let world = session.world().clone();
    session.save().unwrap();

    handle.corrupt_payload(1, 17);
    let error = session
        .load_generation(1)
        .expect_err("the payload no longer hashes");
    match error {
        SessionError::Save { step, source } => {
            assert_eq!(step, SinkStep::ReadSnapshot);
            assert!(matches!(source, SaveError::Corrupt { .. }));
        }
        other => panic!("expected a Save error at read_snapshot, got {other:?}"),
    }
    assert_eq!(session.state(), SessionState::Ready);
    assert_eq!(session.world(), &world);
}

#[test]
fn bytes_that_are_not_a_world_are_reported_as_a_decode_error() {
    let seed = 29;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let id = world_id(seed);
    handle.forge_save_for(
        id,
        1,
        Tick::ZERO,
        Revision::ZERO,
        b"not a postcard world".to_vec(),
    );

    let error = WorldSession::open(id, registry(), sink).expect_err("not a world");
    match error {
        SessionError::Decode { detail } => {
            assert!(!detail.is_empty(), "the detail names the codec")
        }
        other => panic!("expected a Decode error, got {other:?}"),
    }
}

// ------------------------------------------------------------------ 规则 6：回放

#[test]
fn replay_over_a_chain_of_saves_reproduces_every_saved_hash() {
    let seed = 31;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink.clone());
    session.start().unwrap();

    // 同样的夹具、同样的系统，独立推进：作为每个哈希的参照。
    let reference_registry = registry();
    let mut reference = sample_state(seed);

    let segments: [u32; 4] = [2, 3, 4, 2];
    let mut saved_payloads = Vec::new();
    let mut saved_hashes = Vec::new();
    for (index, ticks) in segments.iter().enumerate() {
        let outcomes = session.advance(*ticks).unwrap();
        assert_eq!(outcomes.len() as u32, *ticks);
        run_ticks(&mut reference, &reference_registry, *ticks);
        assert_eq!(state_hash(session.world()), state_hash(&reference));
        if index + 1 < segments.len() {
            // 在前三个边界存档；最后一段故意不存
            let meta = session.save().unwrap();
            assert_eq!(meta.tick, reference.meta.tick);
            let payload = handle.payload_of(meta.generation).unwrap();
            let world = decoded(&payload);
            assert_eq!(world, reference, "a save is the world at that tick");
            assert_eq!(state_hash(&world), state_hash(&reference));
            saved_hashes.push(state_hash(&world));
            saved_payloads.push(payload);
        }
    }
    assert_eq!(handle.generations(), vec![3, 2, 1]);
    let total: u32 = segments.iter().sum();
    assert_eq!(session.tick(), Tick::new(u64::from(total)));
    assert_eq!(state_hash(session.world()), state_hash(&reference));

    // 回放整条轨迹：哈希相同、修订相同，并且与已保存的链一致
    let report = session.replay_to(Tick::new(u64::from(total))).unwrap();
    assert_eq!(report.baseline_tick, Tick::ZERO);
    assert_eq!(report.target_tick, Tick::new(u64::from(total)));
    assert_eq!(report.ticks_compared, total);
    assert_eq!(report.final_hash, Fingerprint::of(&reference));
    assert_eq!(report.final_revision, reference.meta.revision);
    assert!(report.first_divergence.is_none());

    // replay to an interior save boundary reproduces *that* payload's hash, so the chain of saves
    // 且回放逐 tick 一致，而不是只在末尾一致
    let report_at_first = session.replay_to(Tick::new(2)).unwrap();
    assert_eq!(report_at_first.ticks_compared, 2);
    assert_eq!(
        report_at_first.final_hash,
        Fingerprint::of(&decoded(&saved_payloads[0]))
    );
    let report_at_second = session.replay_to(Tick::new(5)).unwrap();
    assert_eq!(report_at_second.ticks_compared, 5);
    assert_eq!(
        report_at_second.final_hash,
        Fingerprint::of(&decoded(&saved_payloads[1]))
    );
    assert_eq!(
        report_at_second.final_hash,
        Fingerprint::new(saved_hashes[1])
    );

    // a replay from a reloaded snapshot continues the same history: save -> load -> advance is
    // 与一路直接推进无法区分
    let mut resumed = WorldSession::open(world_id(seed), registry(), sink).expect("open latest");
    assert_eq!(resumed.tick(), Tick::new(9));
    assert_eq!(
        state_hash(resumed.world()),
        state_hash(&decoded(&saved_payloads[2]))
    );
    resumed.start().unwrap();
    resumed.advance(2).unwrap();
    assert_eq!(state_hash(resumed.world()), state_hash(&reference));
    let resumed_report = resumed.replay_to(Tick::new(11)).unwrap();
    assert_eq!(resumed_report.baseline_tick, Tick::new(9));
    assert_eq!(resumed_report.ticks_compared, 2);
    assert_eq!(resumed_report.final_hash, Fingerprint::of(&reference));
}

#[test]
fn a_save_that_contradicts_history_is_a_replay_divergence_at_its_tick() {
    let seed = 32;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink);
    session.start().unwrap();
    session.advance(4).unwrap();

    let live = session.world().clone();
    let live_hash = state_hash(&live);
    let meta = session.save().unwrap();
    let genuine = handle.payload_of(meta.generation).unwrap();

    // 就 sink 而言是合法存档：已知路径、长度与哈希都匹配，而且
    // payload 能解出一个同一 tick 上看似合理的世界。只有它的内容与历史相悖。
    let tampered = tampered_payload(&genuine);
    let tampered_hash = blake3::hash(&tampered).into();
    let forged = handle.forge_save(2, live.meta.tick, live.meta.revision, tampered);
    assert_eq!(forged.world_id, live.meta.world_id);
    // 伪造的存档内部自洽：与 sink 将读回的字节完全相同
    assert_eq!(handle.payload_of(2).unwrap(), tampered_payload(&genuine));

    let error = session
        .load_generation(2)
        .expect_err("history must not be rewritten");
    match error {
        SessionError::ReplayDiverged { divergence } => {
            assert_eq!(divergence.tick, Tick::new(4), "the tick that diverged");
            assert_eq!(divergence.expected, Fingerprint::new(live_hash));
            assert_eq!(divergence.actual, Fingerprint::new(tampered_hash));
            assert_ne!(divergence.expected, divergence.actual);
        }
        other => panic!("expected ReplayDiverged, got {other:?}"),
    }
    // 分歧不会被采纳：session 保留它推进到的那个世界，并且保持可用
    assert_eq!(session.state(), SessionState::Running);
    assert_eq!(session.world(), &live);
    assert_eq!(state_hash(session.world()), live_hash);
    assert_eq!(session.load_generation(1).unwrap().generation, 1);
    assert_eq!(session.state(), SessionState::Ready);
    assert_eq!(session.world(), &live);
}

#[test]
fn a_resumed_session_replays_the_ticks_it_advanced_since_the_load() {
    let seed = 33;
    let sink = InMemorySink::new();
    let mut session = session(seed, sink.clone());
    session.start().unwrap();
    session.advance(3).unwrap();
    session.save().unwrap();

    let mut resumed = WorldSession::open(world_id(seed), registry(), sink).expect("open");
    assert_eq!(resumed.tick(), Tick::new(3));
    resumed.start().unwrap();
    resumed.advance(3).unwrap();
    let live = state_hash(resumed.world());

    let report = resumed.replay_to(Tick::new(6)).unwrap();
    assert_eq!(report.baseline_tick, Tick::new(3));
    assert_eq!(report.ticks_compared, 3);
    assert_eq!(report.final_hash, Fingerprint::new(live));
    // 加载快照之前的 tick 在可验证窗口之外
    let error = resumed
        .replay_to(Tick::new(2))
        .expect_err("before the baseline");
    assert!(matches!(error, SessionError::ReplayOutOfRange { .. }));
}

// ------------------------------------------------------------------ close

#[test]
fn close_never_flushes_and_is_terminal() {
    let seed = 34;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink);
    session.start().unwrap();
    session.advance(5).unwrap();
    let world = session.world().clone();

    session.close().unwrap();
    assert_eq!(session.state(), SessionState::Closed);
    // 关闭不是存档：没有在宿主背后写出任何字节
    assert_eq!(handle.counts().writes, 0);
    assert_eq!(handle.counts().commits, 0);
    assert_eq!(session.world(), &world);
    session.close().unwrap();

    assert!(matches!(
        session.save(),
        Err(SessionError::IllegalTransition {
            from: SessionState::Closed,
            to: SessionState::Saving
        })
    ));
    assert!(matches!(
        session.advance(1),
        Err(SessionError::IllegalTransition {
            from: SessionState::Closed,
            ..
        })
    ));
    assert_eq!(session.state(), SessionState::Closed);
}

#[test]
fn a_failing_snapshot_read_fails_the_load_and_keeps_the_world() {
    let seed = 35;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink.clone());
    session.start().unwrap();
    session.advance(2).unwrap();
    session.save().unwrap();
    let world = session.world().clone();

    handle.fail_read_snapshot(true);
    let error = session
        .load_generation(1)
        .expect_err("the payload cannot be read");
    match error {
        SessionError::Save { step, source } => {
            assert_eq!(step, SinkStep::ReadSnapshot);
            assert!(matches!(source, SaveError::Io { .. }));
        }
        other => panic!("expected a Save error at read_snapshot, got {other:?}"),
    }
    assert_eq!(session.state(), SessionState::Running);
    assert_eq!(session.world(), &world);

    let error = WorldSession::open(world_id(seed), registry(), sink).expect_err("open fails too");
    assert!(matches!(
        error,
        SessionError::Save {
            step: SinkStep::ReadSnapshot,
            ..
        }
    ));
}
