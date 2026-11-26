//! End-to-end tests for the SQLite save index and its snapshot files.
//!
//! Each test owns a fresh temporary directory (never the repository): a save test that
//! pollutes the working tree is a test that breaks the next build, and a test that reuses a
//! database cannot prove the generation counter came from disk rather than memory.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use world_domain::{Revision, SchemaVersion, Tick, WorldId};
use world_store::saves::sqlite::RETAINED_GENERATIONS;
use world_store::{
    MINIMUM_RETAINED_GENERATIONS, SaveError, SaveMeta, SaveSink, SnapshotRef, SqliteSaveSink,
};

/// Distinguishes concurrent tests inside one process.
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A temporary world directory: `world.sqlite` plus the `snapshots/` root next to it.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "world-store-saves-{}-{label}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create scratch directory");
        Self { root }
    }

    fn database(&self) -> PathBuf {
        self.root.join("world").join("world.sqlite")
    }

    fn snapshot_root(&self) -> PathBuf {
        self.root.join("world").join("snapshots")
    }

    fn open(&self) -> SqliteSaveSink {
        SqliteSaveSink::open(&self.database(), &self.snapshot_root()).expect("open save index")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a still-open WAL file can hold the directory on Windows and the OS
        // cleans the temp directory eventually. Never panic from a destructor.
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Writes `payload` and commits it, letting the sink assign the generation.
fn save(sink: &mut SqliteSaveSink, world: WorldId, payload: &[u8]) -> SaveMeta {
    let tick = Tick::new(payload.len() as u64);
    let revision = Revision::new(payload.len() as u64 * 10);
    let snapshot = sink
        .write_snapshot(world, tick, revision, payload)
        .expect("write snapshot");
    let pending = SaveMeta {
        world_id: world,
        tick,
        revision,
        snapshot,
        generation: 0,
    };
    sink.commit_pointer(&pending).expect("commit pointer");
    sink.latest_save(world)
        .expect("read back the committed save")
        .expect("a committed save is the latest save")
}

/// (a) Every field of a `SaveMeta` survives a round trip through the database, including the
/// 32-byte hash and the root-relative path.
#[test]
fn meta_round_trips_through_the_index() {
    let scratch = Scratch::new("round-trip");
    let mut sink = scratch.open();
    let world = WorldId::from_bytes([0xAB; 16]);
    let payload = b"the world at tick 120";

    let snapshot = sink
        .write_snapshot(world, Tick::new(120), Revision::new(42), payload)
        .expect("write snapshot");
    assert_eq!(snapshot.schema_version, SchemaVersion::CURRENT);
    assert_eq!(snapshot.payload_len, payload.len() as u64);
    assert_eq!(snapshot.payload_hash, *blake3::hash(payload).as_bytes());

    // A content-addressed, root-relative path: portable between machines and user profiles.
    let world_prefix = format!("{}/", world.to_hex());
    assert!(
        snapshot.path.starts_with(&world_prefix),
        "{} must live in its world's directory {world_prefix}",
        snapshot.path
    );
    assert_eq!(
        PathBuf::from(&snapshot.path).components().count(),
        2,
        "{} is <world>/<blake3>.wcsnap and nothing deeper",
        snapshot.path
    );
    assert!(snapshot.path.ends_with(".wcsnap"), "{}", snapshot.path);
    assert!(!snapshot.path.contains('\\'), "{}", snapshot.path);
    assert!(
        !PathBuf::from(&snapshot.path).is_absolute(),
        "{}",
        snapshot.path
    );
    assert!(
        scratch.snapshot_root().join(&snapshot.path).is_file(),
        "the payload must be on disk at {}",
        snapshot.path
    );

    let pending = SaveMeta {
        world_id: world,
        tick: Tick::new(120),
        revision: Revision::new(42),
        snapshot: snapshot.clone(),
        generation: 0,
    };
    sink.commit_pointer(&pending).expect("commit pointer");

    let stored = sink
        .latest_save(world)
        .expect("read the index")
        .expect("one save");
    assert_eq!(stored.world_id, world);
    assert_eq!(stored.tick, Tick::new(120));
    assert_eq!(stored.revision, Revision::new(42));
    assert_eq!(stored.generation, 1);
    assert_eq!(stored.snapshot, snapshot, "path, hash, length and schema");
    assert_eq!(
        stored.snapshot.payload_hash,
        *blake3::hash(payload).as_bytes()
    );
    assert_eq!(sink.read_snapshot(&stored).expect("read payload"), payload);
}

/// (b) Generations increase monotonically per world, worlds are independent, and a caller
/// that pre-sets a stale generation is refused without disturbing the previous save.
#[test]
fn generations_are_monotonic_per_world_and_worlds_are_independent() {
    let scratch = Scratch::new("generations");
    let mut sink = scratch.open();
    let alpha = WorldId::from_bytes([0x01; 16]);
    let beta = WorldId::from_bytes([0x02; 16]);

    for expected in 1..=3_u64 {
        let saved = save(&mut sink, alpha, format!("alpha {expected}").as_bytes());
        assert_eq!(saved.generation, expected);
    }
    for expected in 1..=2_u64 {
        let saved = save(&mut sink, beta, format!("beta {expected}").as_bytes());
        assert_eq!(saved.generation, expected, "beta has its own counter");
    }

    assert_eq!(sink.latest_save(alpha).unwrap().unwrap().generation, 3);
    assert_eq!(sink.latest_save(beta).unwrap().unwrap().generation, 2);

    // A save built against generation 3 cannot be committed after alpha reached 3: the next
    // generation is 4, and silently branching the history is not allowed.
    let payload = b"stale generation";
    let snapshot = sink
        .write_snapshot(alpha, Tick::new(9), Revision::new(9), payload)
        .expect("write snapshot");
    let stale = SaveMeta {
        world_id: alpha,
        tick: Tick::new(9),
        revision: Revision::new(9),
        snapshot,
        generation: 3,
    };
    let error = sink.commit_pointer(&stale).expect_err("stale commit");
    assert!(matches!(error, SaveError::Index { .. }), "got {error:?}");

    // The refusal left the index exactly as it was.
    let latest = sink.latest_save(alpha).unwrap().expect("previous save");
    assert_eq!(latest.generation, 3);
    assert_eq!(sink.saves(alpha).unwrap().len(), 3);

    // And a pre-set generation that is exactly next is accepted.
    let snapshot = sink
        .write_snapshot(alpha, Tick::new(10), Revision::new(10), b"generation four")
        .expect("write snapshot");
    let exact = SaveMeta {
        world_id: alpha,
        tick: Tick::new(10),
        revision: Revision::new(10),
        snapshot,
        generation: 4,
    };
    sink.commit_pointer(&exact)
        .expect("commit exact generation");
    assert_eq!(sink.latest_save(alpha).unwrap().unwrap().generation, 4);
}

/// (c) Only the newest three generations are retained and `previous_save` is generation N-1.
#[test]
fn only_the_newest_three_generations_are_retained() {
    let scratch = Scratch::new("retention");
    let mut sink = scratch.open();
    let world = WorldId::from_bytes([0x33; 16]);

    let mut committed = Vec::new();
    for index in 1..=5 {
        committed.push(save(
            &mut sink,
            world,
            format!("generation {index}").as_bytes(),
        ));
    }

    let latest = sink.latest_save(world).unwrap().expect("latest");
    assert_eq!(latest.generation, 5);
    assert_eq!(latest, committed[4]);

    let previous = sink.previous_save(world).unwrap().expect("previous");
    assert_eq!(previous.generation, 4, "previous is N-1");
    assert_eq!(previous, committed[3]);
    assert_eq!(sink.read_snapshot(&previous).unwrap(), b"generation 4");

    let retained = sink.saves(world).unwrap();
    let generations: Vec<u64> = retained.iter().map(|meta| meta.generation).collect();
    assert_eq!(
        generations,
        vec![5, 4, 3],
        "newest first, newest three only"
    );

    // The files of the dropped generations are not deleted by the pointer commit; cleanup is
    // a separate step, so a commit never destroys bytes another reader may still hold.
    for generation in 1..=2 {
        let path = scratch
            .snapshot_root()
            .join(&committed[generation - 1].snapshot.path);
        assert!(
            path.is_file(),
            "snapshot file for generation {generation} stays"
        );
    }
}

/// (d) The crash window: `write_snapshot` succeeded but `commit_pointer` never ran. The world
/// must still load from the previous generation, and the new file is just an orphan.
#[test]
fn a_save_written_without_a_pointer_commit_is_an_orphan() {
    let scratch = Scratch::new("crash-window");
    let world = WorldId::from_bytes([0x44; 16]);

    let previous = {
        let mut sink = scratch.open();
        let previous = save(&mut sink, world, b"the committed generation");
        assert_eq!(previous.generation, 1);

        // Exactly what a crash between the two steps leaves behind: the bytes landed, the
        // pointer transaction never started.
        let orphan = sink
            .write_snapshot(
                world,
                Tick::new(2),
                Revision::new(2),
                b"the orphaned generation",
            )
            .expect("write snapshot");
        assert_ne!(orphan.path, previous.snapshot.path);
        assert!(scratch.snapshot_root().join(&orphan.path).is_file());
        previous
    };

    // Reopen as a restarted process would; the crash is simulated by never committing.
    let sink = scratch.open();
    let latest = sink
        .latest_save(world)
        .unwrap()
        .expect("previous generation");
    assert_eq!(latest.generation, 1);
    assert_eq!(latest, previous);
    assert_eq!(
        sink.read_snapshot(&latest)
            .expect("previous generation reads"),
        b"the committed generation"
    );
    assert_eq!(
        sink.saves(world).unwrap().len(),
        1,
        "the orphan must not be indexed"
    );
}

/// (e) `read_snapshot` refuses tampered bytes, and the correct file still reads back identical.
#[test]
fn tampered_snapshot_bytes_are_refused() {
    let scratch = Scratch::new("tamper");
    let mut sink = scratch.open();
    let world = WorldId::from_bytes([0x55; 16]);
    let payload = b"the payload that must survive tampering";
    let meta = save(&mut sink, world, payload);
    let path = scratch.snapshot_root().join(&meta.snapshot.path);
    let pristine = std::fs::read(&path).expect("read snapshot file");

    // The container's own payload hash catches a flipped byte...
    let mut flipped = pristine.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 0xFF;
    std::fs::write(&path, &flipped).expect("write tampered file");
    let error = sink.read_snapshot(&meta).expect_err("flipped byte");
    assert!(
        matches!(error, SaveError::Corrupt { .. }),
        "a flipped byte must be Corrupt, got {error:?}"
    );

    // ...and restoring the bytes restores a byte-identical read.
    std::fs::write(&path, &pristine).expect("restore file");
    assert_eq!(sink.read_snapshot(&meta).unwrap(), payload);

    // A *valid* container holding different bytes passes the container check, so only the
    // hash recorded in the index can refuse it: the pointer must describe the bytes.
    let other = sink
        .write_snapshot(
            world,
            Tick::new(77),
            Revision::new(77),
            b"a different payload that is still a valid snapshot",
        )
        .expect("write second snapshot");
    assert_ne!(other.path, meta.snapshot.path);
    std::fs::copy(scratch.snapshot_root().join(&other.path), &path).expect("swap files");
    let error = sink.read_snapshot(&meta).expect_err("swapped snapshot");
    assert!(
        matches!(error, SaveError::Corrupt { .. }),
        "a valid container that is not the recorded one must be Corrupt, got {error:?}"
    );

    std::fs::write(&path, &pristine).expect("restore file");
    assert_eq!(sink.read_snapshot(&meta).unwrap(), payload);
}

/// (f) A snapshot written with a schema version this build does not read is refused by
/// version, not guessed at.
#[test]
fn unsupported_schema_is_refused() {
    let scratch = Scratch::new("schema");
    let mut sink = scratch.open();
    let world = WorldId::from_bytes([0x66; 16]);
    let payload = b"payload written for a future schema";
    let snapshot = sink
        .write_snapshot(world, Tick::new(1), Revision::new(1), payload)
        .expect("write snapshot");

    let readable = SaveMeta {
        world_id: world,
        tick: Tick::new(1),
        revision: Revision::new(1),
        snapshot: snapshot.clone(),
        generation: 1,
    };
    assert_eq!(sink.read_snapshot(&readable).unwrap(), payload);

    // Patch the header's `schema_version` field (offset 11, u32 little-endian: magic 8,
    // format_version 2, codec 1). The payload hash still verifies, so only the version check
    // can refuse these bytes.
    // 「未来的版本」必须是**当前不支持**的那个：JOB-0087 把 9 变成了自己支持的版本，
    // 写死 9 会让这条用例从「拒绝未来的快照」变成「拒绝自己刚写的快照」。从 CURRENT 派生，
    // 每次升版本都不用再来改这里。
    let future_version = SchemaVersion::CURRENT.get() + 1;
    let path = scratch.snapshot_root().join(&snapshot.path);
    let mut bytes = std::fs::read(&path).expect("read snapshot file");
    bytes[11..15].copy_from_slice(&future_version.to_le_bytes());
    std::fs::write(&path, &bytes).expect("write patched file");

    let future = SaveMeta {
        snapshot: SnapshotRef {
            schema_version: SchemaVersion::new(future_version),
            ..snapshot
        },
        ..readable
    };
    match sink.read_snapshot(&future) {
        Err(SaveError::UnsupportedSchema { found, supported }) => {
            assert_eq!(found, future_version);
            // Derived, never a literal: `SUPPORTED_SCHEMA_VERSIONS` follows
            // `SchemaVersion::CURRENT`, and a hard-coded number here turns every
            // payload-layout change into a mystery failure in a save test.
            assert_eq!(supported, SchemaVersion::CURRENT.get());
        }
        other => panic!("expected UnsupportedSchema, got {other:?}"),
    }
}

/// (g) An unknown world has no save; a missing snapshot file is an IO error naming the path.
#[test]
fn unknown_world_and_missing_file() {
    let scratch = Scratch::new("missing");
    let mut sink = scratch.open();
    let known = WorldId::from_bytes([0x77; 16]);
    let unknown = WorldId::from_bytes([0xEE; 16]);

    assert!(sink.latest_save(unknown).unwrap().is_none());
    assert!(sink.previous_save(unknown).unwrap().is_none());
    assert!(sink.saves(unknown).unwrap().is_empty());

    save(&mut sink, known, b"a save that exists");
    assert!(
        sink.previous_save(known).unwrap().is_none(),
        "a world with one generation has no previous save"
    );

    let missing = SaveMeta {
        world_id: known,
        tick: Tick::ZERO,
        revision: Revision::ZERO,
        snapshot: SnapshotRef {
            path: "77777777777777777777777777777777/missing.wcsnap".to_owned(),
            payload_hash: [0; 32],
            payload_len: 7,
            schema_version: SchemaVersion::CURRENT,
        },
        generation: 9,
    };
    let error = sink.read_snapshot(&missing).expect_err("missing file");
    assert!(
        matches!(error, SaveError::Io { .. } | SaveError::NotFound { .. }),
        "missing file must be Io or NotFound, got {error:?}"
    );
    let message = error.to_string();
    assert!(
        message.contains("missing.wcsnap"),
        "the error must name the path: {message}"
    );

    // A path that escapes the snapshot root is an index bug, refused before any IO.
    let escaping = SaveMeta {
        snapshot: SnapshotRef {
            path: "../outside.wcsnap".to_owned(),
            ..missing.snapshot
        },
        ..missing
    };
    assert!(matches!(
        sink.read_snapshot(&escaping).expect_err("escape"),
        SaveError::Index { .. }
    ));
}

/// (h) A second sink on the same database file sees the same saves: the index is durable
/// state, not a process-local cache.
#[test]
fn reopening_the_database_sees_the_same_saves() {
    let scratch = Scratch::new("reopen");
    let world = WorldId::from_bytes([0x88; 16]);

    let first = {
        let mut sink = scratch.open();
        save(&mut sink, world, b"durable across reopen")
    };

    {
        let mut sink = scratch.open();
        let latest = sink
            .latest_save(world)
            .unwrap()
            .expect("row survived reopen");
        assert_eq!(latest, first);
        assert_eq!(
            sink.read_snapshot(&latest).unwrap(),
            b"durable across reopen"
        );

        // The generation counter is read from the database too, so the next commit continues
        // the sequence instead of restarting at 1.
        let second = save(&mut sink, world, b"second process, second generation");
        assert_eq!(second.generation, 2);
    }

    let sink = scratch.open();
    let retained = sink.saves(world).unwrap();
    assert_eq!(
        retained
            .iter()
            .map(|meta| meta.generation)
            .collect::<Vec<_>>(),
        vec![2, 1]
    );
}

/// (i) The ordering invariant is enforced, not assumed: a pointer whose bytes do not exist is
/// refused before the transaction starts, so nothing is committed and no generation is burned.
#[test]
fn a_pointer_without_bytes_is_refused_and_commits_nothing() {
    let scratch = Scratch::new("pointer-missing");
    let mut sink = scratch.open();
    let world = WorldId::from_bytes([0x11; 16]);
    let payload = b"never written";

    let phantom = SaveMeta {
        world_id: world,
        tick: Tick::new(1),
        revision: Revision::ZERO,
        snapshot: SnapshotRef {
            path: format!("{}/never-written.wcsnap", world.to_hex()),
            payload_hash: *blake3::hash(payload).as_bytes(),
            payload_len: payload.len() as u64,
            schema_version: SchemaVersion::CURRENT,
        },
        generation: 0,
    };
    let error = sink
        .commit_pointer(&phantom)
        .expect_err("a pointer over absent bytes must be refused");
    match &error {
        SaveError::PointerWithoutBytes { path, reason } => {
            assert!(path.ends_with("never-written.wcsnap"), "path = {path}");
            assert!(
                reason.contains("does not exist"),
                "the refusal must say the bytes are absent: {reason}"
            );
        }
        other => panic!("expected PointerWithoutBytes, got {other:?}"),
    }
    assert!(
        !error.is_retryable(),
        "a missing snapshot is not something a retry can fix"
    );
    assert!(
        sink.saves(world).unwrap().is_empty(),
        "a refused pointer must not create a row"
    );
    assert!(sink.latest_save(world).unwrap().is_none());

    // The refusal burned no generation: the first real save is still generation 1.
    let committed = save(&mut sink, world, b"real bytes");
    assert_eq!(committed.generation, 1);
}

/// (j) A pointer whose recorded payload length disagrees with the bytes is refused, in either
/// direction, even though the file is a perfectly valid snapshot.
#[test]
fn a_pointer_whose_length_disagrees_with_its_bytes_is_refused() {
    let scratch = Scratch::new("pointer-length");
    let mut sink = scratch.open();
    let world = WorldId::from_bytes([0x22; 16]);
    let payload = b"eighteen bytes now!";
    let snapshot = sink
        .write_snapshot(world, Tick::ZERO, Revision::ZERO, payload)
        .expect("write snapshot");
    assert_eq!(snapshot.payload_len, payload.len() as u64);

    for wrong_len in [snapshot.payload_len + 1, snapshot.payload_len - 1] {
        let mut meta = SaveMeta {
            world_id: world,
            tick: Tick::ZERO,
            revision: Revision::ZERO,
            snapshot: snapshot.clone(),
            generation: 0,
        };
        meta.snapshot.payload_len = wrong_len;
        let error = sink
            .commit_pointer(&meta)
            .expect_err("a pointer that disagrees about length must be refused");
        match &error {
            SaveError::PointerWithoutBytes { reason, .. } => {
                assert!(
                    reason.contains(&snapshot.payload_len.to_string()),
                    "the refusal must name the bytes' length: {reason}"
                );
                assert!(
                    reason.contains(&wrong_len.to_string()),
                    "the refusal must name the recorded length: {reason}"
                );
            }
            other => panic!("expected PointerWithoutBytes, got {other:?}"),
        }
        assert!(!error.is_retryable(), "a length disagreement is terminal");
        assert!(
            sink.saves(world).unwrap().is_empty(),
            "a refused pointer must not create a row"
        );
    }
}

/// (k) A pointer whose recorded hash disagrees with the bytes is refused even when the file is
/// a valid snapshot of exactly the same length: length alone is not identity.
#[test]
fn a_pointer_whose_hash_disagrees_with_its_bytes_is_refused() {
    let scratch = Scratch::new("pointer-hash");
    let mut sink = scratch.open();
    let world = WorldId::from_bytes([0x33; 16]);
    let original = b"AAAAAAAAAAAAAAAA";
    let impostor = b"BBBBBBBBBBBBBBBB";
    assert_eq!(original.len(), impostor.len());

    let snapshot = sink
        .write_snapshot(world, Tick::ZERO, Revision::ZERO, original)
        .expect("write the original snapshot");
    let other = sink
        .write_snapshot(world, Tick::ZERO, Revision::ZERO, impostor)
        .expect("write the impostor snapshot");

    // Put the impostor's bytes where the pointer names its file: same length, valid container,
    // different payload. Only the hash can tell the difference.
    let target = scratch.snapshot_root().join(&snapshot.path);
    let impostor_bytes =
        std::fs::read(scratch.snapshot_root().join(&other.path)).expect("read impostor bytes");
    std::fs::write(&target, impostor_bytes).expect("overwrite the pointer's file");

    let meta = SaveMeta {
        world_id: world,
        tick: Tick::ZERO,
        revision: Revision::ZERO,
        snapshot,
        generation: 0,
    };
    let error = sink
        .commit_pointer(&meta)
        .expect_err("a pointer that disagrees about content must be refused");
    match &error {
        SaveError::PointerWithoutBytes { reason, .. } => {
            assert!(
                reason.contains("holds payload"),
                "the refusal must say what the bytes are: {reason}"
            );
        }
        other => panic!("expected PointerWithoutBytes, got {other:?}"),
    }
    assert!(!error.is_retryable(), "a hash disagreement is terminal");
    assert!(
        sink.saves(world).unwrap().is_empty(),
        "a refused pointer must not create a row"
    );
}

/// (l) Control: a legitimate pointer commits and reads back, and one assembled by hand from the
/// real bytes commits too. Binding is by content, not by provenance: a `SnapshotRef` carries no
/// token, so what the sink verifies is the file, not where the meta came from.
#[test]
fn a_legitimate_pointer_commits_and_is_readable() {
    let scratch = Scratch::new("pointer-control");
    let mut sink = scratch.open();
    let world = WorldId::from_bytes([0x44; 16]);
    let payload = b"the real payload";

    let snapshot = sink
        .write_snapshot(world, Tick::new(3), Revision::new(9), payload)
        .expect("write snapshot");
    let meta = SaveMeta {
        world_id: world,
        tick: Tick::new(3),
        revision: Revision::new(9),
        snapshot: snapshot.clone(),
        generation: 0,
    };
    sink.commit_pointer(&meta)
        .expect("a pointer that describes its bytes must commit");
    let latest = sink.latest_save(world).unwrap().expect("committed save");
    assert_eq!(latest.generation, 1);
    assert_eq!(sink.read_snapshot(&latest).unwrap(), payload);

    // Rebuild the meta from scratch instead of reusing the returned `SnapshotRef`.
    let hand_built = SaveMeta {
        world_id: world,
        tick: Tick::new(4),
        revision: Revision::new(10),
        snapshot: SnapshotRef {
            path: snapshot.path.clone(),
            payload_hash: *blake3::hash(payload).as_bytes(),
            payload_len: payload.len() as u64,
            schema_version: SchemaVersion::CURRENT,
        },
        generation: 0,
    };
    sink.commit_pointer(&hand_built)
        .expect("content, not provenance, is what the sink verifies");
    assert_eq!(sink.latest_save(world).unwrap().unwrap().generation, 2);
    assert_eq!(sink.saves(world).unwrap().len(), 2);

    // A pointer that lies about the schema version is a disagreement like any other.
    let mut lying = hand_built.clone();
    lying.snapshot.schema_version = SchemaVersion::new(SchemaVersion::CURRENT.get() + 1);
    let error = sink
        .commit_pointer(&lying)
        .expect_err("a pointer that disagrees about schema must be refused");
    assert!(
        matches!(error, SaveError::PointerWithoutBytes { .. }),
        "expected PointerWithoutBytes, got {error:?}"
    );
    assert_eq!(
        sink.saves(world).unwrap().len(),
        2,
        "a refusal must not add a row"
    );
}

/// (m) The retention floor the port requires and the exact policy this sink has: however many
/// saves a world takes, the two newest generations both read back and the third one back is
/// gone.
#[test]
fn the_two_newest_generations_survive_and_the_third_back_is_gone() {
    let scratch = Scratch::new("retention-floor");
    let mut sink = scratch.open();
    let world = WorldId::from_bytes([0x55; 16]);
    let payloads: [&[u8]; 6] = [
        b"generation one",
        b"generation two",
        b"generation three",
        b"generation four",
        b"generation five",
        b"generation six",
    ];
    for (index, payload) in payloads.iter().enumerate() {
        let meta = save(&mut sink, world, payload);
        assert_eq!(meta.generation, index as u64 + 1);
    }

    // The floor, proved by reading the bytes through the two questions the port asks.
    let latest = sink
        .latest_save(world)
        .unwrap()
        .expect("a latest generation");
    let previous = sink
        .previous_save(world)
        .unwrap()
        .expect("the previous generation must be retained: the port requires at least two");
    assert_eq!(latest.generation, 6);
    assert_eq!(previous.generation, 5);
    assert_eq!(sink.read_snapshot(&latest).unwrap(), payloads[5]);
    assert_eq!(sink.read_snapshot(&previous).unwrap(), payloads[4]);

    // The exact policy on top of that floor.
    let retained = sink.saves(world).unwrap();
    assert_eq!(
        retained
            .iter()
            .map(|meta| meta.generation)
            .collect::<Vec<_>>(),
        vec![6, 5, 4],
        "this sink keeps exactly RETAINED_GENERATIONS rows"
    );
    assert_eq!(retained.len(), RETAINED_GENERATIONS);
    assert!(
        retained.len() >= MINIMUM_RETAINED_GENERATIONS,
        "the sink must keep at least the port's floor"
    );
    assert!(
        !retained.iter().any(|meta| meta.generation <= 3),
        "the third generation back is gone"
    );
}
