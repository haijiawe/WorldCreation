//! Flows that cross the save port: write a snapshot, reload it, replay it.
//!
//! Every test here drives a [`WorldSession`] over [`InMemorySink`], which is a real implementation
//! of the frozen [`world_store::saves::SaveSink`] port rather than a mock: it enforces the same
//! invariants a file-backed sink must (bytes before pointer, monotonic generations, payload hash
//! and length verified on read), so a session bug shows up here as a failed save rather than as a
//! corrupt world discovered later.
//!
//! The rules these tests carry are the ones from JOB-0004 §5.1 that need storage:
//!
//! * rule 2 — the snapshot payload is `postcard(WorldState)` and its `blake3` equals `state_hash`;
//! * rule 3 — save then load is lossless, hash for hash;
//! * rule 6 — a replay over a chain of saves reproduces every hash, and a save that contradicts
//!   history is reported as a divergence at its tick.

mod common;

use common::in_memory_sink::InMemorySink;
use common::{registry, run_ticks, sample_state};
use world_domain::{Revision, SchemaVersion, Tick, WorldId};
use world_sim::state::WorldState;
use world_sim::{Fingerprint, SessionError, SessionState, SinkStep, WorldSession, state_hash};
use world_store::Codec;
use world_store::saves::SaveError;

/// The world every test builds: `sample_state` derives the world id from the seed.
const SEED: u64 = 7;

fn world_id(seed: u64) -> WorldId {
    sample_state(seed).meta.world_id
}

/// A session over the fixture world, in `Ready`.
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
/// shape, one different string. This is what a corrupted replay input looks like — the container and
/// the hash are consistent, only the contents contradict history.
fn tampered_payload(payload: &[u8]) -> Vec<u8> {
    let mut world = decoded(payload);
    world.meta.name.push_str(" (tampered)");
    encoded(&world)
}

// ------------------------------------------------------------------ rule 2: payload is postcard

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
    // `payload_hash` is `blake3` of the uncompressed payload and equals `state_hash`
    assert_eq!(
        meta.snapshot.payload_hash,
        *blake3::hash(&payload).as_bytes()
    );
    assert_eq!(meta.snapshot.payload_hash, state_hash(&saved_world));
    assert_eq!(meta.snapshot.payload_len, payload.len() as u64);
    assert_eq!(meta.snapshot.schema_version, SchemaVersion::CURRENT);
    // the pointer describes the world that was saved, not some other tick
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
    // the generation high-water mark came from the index, so the next save cannot collide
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

// ------------------------------------------------------------------ crash window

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

    // recovery must not hand the session a generation the sink already has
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

    // A session that never wrote those saves: its generation counter starts at 1, so restoring
    // generation 1 must not make the next save collide with the generation 2 that still exists in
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

// ------------------------------------------------------------------ failure injection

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
    // the session failed, but nothing was lost or advanced
    assert_eq!(session.state(), SessionState::Failed);
    assert_eq!(session.world(), &unsaved);
    assert_eq!(state_hash(session.world()), state_hash(&unsaved));
    assert_eq!(handle.counts().commits, 1, "the pointer was never touched");
    assert_eq!(handle.generations(), vec![1]);

    // recovery: the last good generation is still loadable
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
    // the bytes were written but the pointer never moved: the index still has exactly one save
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

// ------------------------------------------------------------------ rule 6: replay

#[test]
fn replay_over_a_chain_of_saves_reproduces_every_saved_hash() {
    let seed = 31;
    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = session(seed, sink.clone());
    session.start().unwrap();

    // The same fixture and the same systems, advanced independently: the reference for every hash.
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
            // save at the first three boundaries; the last segment stays unsaved on purpose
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

    // replay the whole trace: same hashes, same revision, and it agrees with the saved chain
    let report = session.replay_to(Tick::new(u64::from(total))).unwrap();
    assert_eq!(report.baseline_tick, Tick::ZERO);
    assert_eq!(report.target_tick, Tick::new(u64::from(total)));
    assert_eq!(report.ticks_compared, total);
    assert_eq!(report.final_hash, Fingerprint::of(&reference));
    assert_eq!(report.final_revision, reference.meta.revision);
    assert!(report.first_divergence.is_none());

    // replay to an interior save boundary reproduces *that* payload's hash, so the chain of saves
    // and the replay agree tick by tick rather than only at the end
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
    // indistinguishable from advancing straight through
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

    // A valid save as far as the sink is concerned: known path, matching length and hash, and the
    // payload decodes to a plausible world at the same tick. Only its contents contradict history.
    let tampered = tampered_payload(&genuine);
    let tampered_hash = blake3::hash(&tampered).into();
    let forged = handle.forge_save(2, live.meta.tick, live.meta.revision, tampered);
    assert_eq!(forged.world_id, live.meta.world_id);
    // the forged save is internally consistent: the same bytes the sink will read back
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
    // a divergence is not adopted: the session keeps the world it advanced to, and stays usable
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
    // ticks before the loaded snapshot are outside the verifiable window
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
    // closing is not a save: no bytes were written behind the host's back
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
