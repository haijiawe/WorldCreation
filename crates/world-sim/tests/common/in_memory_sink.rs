//! An in-memory [`SaveSink`] for the session persistence tests.
//!
//! The store lives behind `Rc<RefCell<..>>` so a test can keep a [`InMemorySinkHandle`] while the
//! session owns the sink. That is what makes the interesting cases reachable:
//!
//! * inject a failure at `write_snapshot` or `commit_pointer` and watch the session react;
//! * inspect the bytes that were written, without any file system;
//! * commit a *forged* generation whose payload is valid postcard but contradicts history, to
//!   prove that `WorldSession::load_generation` reports a divergence instead of adopting it.
//!
//! It also enforces the invariants the frozen `SaveSink` contract puts on a real sink, so a
//! session bug (a reused generation, a pointer before its bytes) fails a test here:
//!
//! * `write_snapshot` never touches the index;
//! * `commit_pointer` refuses a generation that is not above every committed generation for that
//!   world, and refuses a pointer whose snapshot was never written;
//! * `read_snapshot` verifies the recorded length and `blake3` hash of the payload.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use world_domain::{Revision, SchemaVersion, Tick, WorldId};
use world_store::saves::{SaveError, SaveMeta, SaveSink, SnapshotRef};

/// Everything the fake keeps, behind one `RefCell`.
#[derive(Debug, Default)]
struct Store {
    /// Snapshot payloads by path.
    snapshots: BTreeMap<String, Vec<u8>>,
    /// Committed saves in commit order (oldest first).
    index: Vec<SaveMeta>,
    /// Fail the next and every later `write_snapshot` call.
    fail_write_snapshot: bool,
    /// Fail the next and every later `commit_pointer` call.
    fail_commit_pointer: bool,
    /// Fail the next and every later `read_snapshot` call.
    fail_read_snapshot: bool,
    /// Fail the next and every later `archive` call.
    fail_archive: bool,
    /// Archived records, in append order, with the chain digest they produced.
    archive: Vec<world_store::archive::ArchivedEvent>,
    /// The chain digest of `archive`, as the state would record it.
    archive_digest: [u8; 32],
    /// Snapshot bytes handed to `write_snapshot`, including ones never committed.
    writes: usize,
    /// Successful `commit_pointer` calls.
    commits: usize,
    /// `read_snapshot` calls, successful or not.
    reads: usize,
    /// `latest_save` / `previous_save` / `saves` calls.
    index_reads: usize,
}

/// A [`SaveSink`] that keeps saves in memory and can be told to fail on purpose.
///
/// Clone it (cheaply: the store is shared) to hand the same saves to a second session.
#[derive(Clone, Debug, Default)]
pub struct InMemorySink {
    store: Rc<RefCell<Store>>,
}

impl InMemorySink {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A handle to the same store, for a test that wants to inspect or poison it.
    #[must_use]
    pub fn handle(&self) -> InMemorySinkHandle {
        InMemorySinkHandle {
            store: Rc::clone(&self.store),
        }
    }

    /// How many snapshots were written, how many saves were committed, and how many snapshots
    /// were read.
    #[must_use]
    pub fn counts(&self) -> SinkCounts {
        let store = self.store.borrow();
        SinkCounts {
            writes: store.writes,
            commits: store.commits,
            reads: store.reads,
            index_reads: store.index_reads,
        }
    }
}

impl SaveSink for InMemorySink {
    fn archive(
        &mut self,
        _world_id: WorldId,
        records: &[world_store::archive::ArchivedEvent],
    ) -> Result<[u8; 32], SaveError> {
        let mut store = self.store.borrow_mut();
        if store.fail_archive {
            return Err(SaveError::Archive {
                path: "in-memory".to_string(),
                reason: "archive failure injected by the test".to_string(),
            });
        }
        if records.is_empty() {
            return Ok(store.archive_digest);
        }
        // Gaps are normal (only durable events are archived), so the rule is strictly ascending
        // past the watermark, exactly as `ArchiveFile::append` enforces it on a real file.
        let mut previous = store.archive.last().map(|last| last.sequence);
        for record in records {
            if let Some(previous) = previous
                && record.sequence <= previous
            {
                return Err(SaveError::Archive {
                    path: "in-memory".to_string(),
                    reason: format!(
                        "out of order: sequence {} is not above {previous}",
                        record.sequence
                    ),
                });
            }
            previous = Some(record.sequence);
        }
        let mut digest = store.archive_digest;
        for record in records {
            digest = world_store::archive::chain_step(&digest, &record.encode());
            store.archive.push(record.clone());
        }
        store.archive_digest = digest;
        Ok(digest)
    }

    fn read_archive(
        &self,
        _world_id: WorldId,
    ) -> Result<Option<Vec<world_store::archive::ArchivedEvent>>, SaveError> {
        let store = self.store.borrow();
        if store.archive.is_empty() {
            return Ok(None);
        }
        Ok(Some(store.archive.clone()))
    }

    fn write_snapshot(
        &mut self,
        world_id: WorldId,
        tick: Tick,
        revision: Revision,
        payload: &[u8],
    ) -> Result<SnapshotRef, SaveError> {
        let mut store = self.store.borrow_mut();
        if store.fail_write_snapshot {
            return Err(SaveError::Io {
                path: "in-memory".to_string(),
                reason: "write_snapshot failure injected by the test".to_string(),
            });
        }
        let path = format!("snapshots/{}/{:04}.wcsnap", world_id.to_hex(), store.writes);
        store.writes += 1;
        let snapshot = SnapshotRef {
            path: path.clone(),
            payload_hash: blake3::hash(payload).into(),
            payload_len: payload.len() as u64,
            schema_version: SchemaVersion::CURRENT,
        };
        store.snapshots.insert(path, payload.to_vec());
        let _ = (tick, revision);
        Ok(snapshot)
    }

    fn commit_pointer(&mut self, meta: &SaveMeta) -> Result<(), SaveError> {
        let mut store = self.store.borrow_mut();
        if store.fail_commit_pointer {
            return Err(SaveError::Io {
                path: "in-memory".to_string(),
                reason: "commit_pointer failure injected by the test".to_string(),
            });
        }
        if !store.snapshots.contains_key(&meta.snapshot.path) {
            return Err(SaveError::Corrupt {
                reason: format!(
                    "the pointer for generation {} names snapshot `{}`, which was never written",
                    meta.generation, meta.snapshot.path
                ),
            });
        }
        if let Some(previous) = store
            .index
            .iter()
            .rev()
            .find(|committed| committed.world_id == meta.world_id)
            && meta.generation <= previous.generation
        {
            return Err(SaveError::Index {
                reason: format!(
                    "generation {} is not above the last committed generation {}",
                    meta.generation, previous.generation
                ),
            });
        }
        store.commits += 1;
        store.index.push(meta.clone());
        Ok(())
    }

    fn read_snapshot(&self, meta: &SaveMeta) -> Result<Vec<u8>, SaveError> {
        let mut store = self.store.borrow_mut();
        store.reads += 1;
        if store.fail_read_snapshot {
            return Err(SaveError::Io {
                path: meta.snapshot.path.clone(),
                reason: "read_snapshot failure injected by the test".to_string(),
            });
        }
        let payload = store
            .snapshots
            .get(&meta.snapshot.path)
            .ok_or(SaveError::NotFound {
                world: meta.world_id,
            })?;
        if payload.len() as u64 != meta.snapshot.payload_len {
            return Err(SaveError::Corrupt {
                reason: format!(
                    "snapshot `{}` is {} bytes, the index says {}",
                    meta.snapshot.path,
                    payload.len(),
                    meta.snapshot.payload_len
                ),
            });
        }
        if blake3::hash(payload).as_bytes() != &meta.snapshot.payload_hash {
            return Err(SaveError::Corrupt {
                reason: format!(
                    "snapshot `{}` does not hash to the recorded payload hash",
                    meta.snapshot.path
                ),
            });
        }
        Ok(payload.clone())
    }

    fn latest_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
        let mut store = self.store.borrow_mut();
        store.index_reads += 1;
        Ok(store
            .index
            .iter()
            .rev()
            .find(|meta| meta.world_id == world_id)
            .cloned())
    }

    fn previous_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
        let mut store = self.store.borrow_mut();
        store.index_reads += 1;
        Ok(store
            .index
            .iter()
            .rev()
            .filter(|meta| meta.world_id == world_id)
            .nth(1)
            .cloned())
    }

    fn saves(&self, world_id: WorldId) -> Result<Vec<SaveMeta>, SaveError> {
        let mut store = self.store.borrow_mut();
        store.index_reads += 1;
        Ok(store
            .index
            .iter()
            .rev()
            .filter(|meta| meta.world_id == world_id)
            .cloned()
            .collect())
    }
}

/// Call counters for a test that wants to assert what the session actually did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SinkCounts {
    /// `write_snapshot` calls, including snapshots that were never committed.
    pub writes: usize,
    /// Successful `commit_pointer` calls.
    pub commits: usize,
    /// `read_snapshot` calls.
    pub reads: usize,
    /// `latest_save` / `previous_save` / `saves` calls.
    pub index_reads: usize,
}

/// A test-side handle on an [`InMemorySink`]'s store.
#[derive(Clone, Debug)]
pub struct InMemorySinkHandle {
    store: Rc<RefCell<Store>>,
}

impl InMemorySinkHandle {
    /// A sink over the same store, for a second session.
    #[must_use]
    pub fn sink(&self) -> InMemorySink {
        InMemorySink {
            store: Rc::clone(&self.store),
        }
    }

    /// Makes every later `write_snapshot` fail (or stop failing).
    pub fn fail_write_snapshot(&self, fail: bool) {
        self.store.borrow_mut().fail_write_snapshot = fail;
    }

    /// Makes every later `commit_pointer` fail (or stop failing).
    pub fn fail_commit_pointer(&self, fail: bool) {
        self.store.borrow_mut().fail_commit_pointer = fail;
    }

    /// Makes every later `read_snapshot` fail (or stop failing).
    pub fn fail_read_snapshot(&self, fail: bool) {
        self.store.borrow_mut().fail_read_snapshot = fail;
    }

    /// Makes every later `archive` call fail (or stop failing).
    pub fn fail_archive(&self, fail: bool) {
        self.store.borrow_mut().fail_archive = fail;
    }

    /// The archived records, in append order.
    #[must_use]
    pub fn archived(&self) -> Vec<world_store::archive::ArchivedEvent> {
        self.store.borrow().archive.clone()
    }

    /// The chain digest the sink's archive currently carries.
    #[must_use]
    pub fn archive_digest(&self) -> [u8; 32] {
        self.store.borrow().archive_digest
    }

    /// Removes the archived record with `sequence`, as a lost or truncated archive would.
    ///
    /// The chain digest is deliberately left alone: the point of the test that uses this is that
    /// a world claiming an archive that no longer holds the claimed records must not load, and a
    /// silently-recomputed digest would hide exactly that.
    ///
    /// # Panics
    ///
    /// Panics when no record has that sequence, so a test cannot pass by deleting nothing.
    pub fn drop_archived(&self, sequence: u32) {
        let mut store = self.store.borrow_mut();
        let before = store.archive.len();
        store.archive.retain(|record| record.sequence != sequence);
        assert_eq!(
            store.archive.len(),
            before - 1,
            "no archived record with sequence {sequence}"
        );
    }

    /// Removes every archived record, as a deleted archive file would (the state still claims it).
    pub fn clear_archive(&self) {
        let mut store = self.store.borrow_mut();
        store.archive.clear();
    }

    /// Call counters.
    #[must_use]
    pub fn counts(&self) -> SinkCounts {
        self.store.borrow().counts()
    }

    /// The committed saves, newest first.
    #[must_use]
    pub fn saves(&self) -> Vec<SaveMeta> {
        let store = self.store.borrow();
        store.index.iter().rev().cloned().collect()
    }

    /// The committed generations, newest first.
    #[must_use]
    pub fn generations(&self) -> Vec<u64> {
        self.saves()
            .into_iter()
            .map(|meta| meta.generation)
            .collect()
    }

    /// The newest committed generation, if any.
    #[must_use]
    pub fn latest_generation(&self) -> Option<u64> {
        self.generations().first().copied()
    }

    /// The committed save for `generation`, if it was committed.
    #[must_use]
    pub fn save(&self, generation: u64) -> Option<SaveMeta> {
        self.saves()
            .into_iter()
            .find(|meta| meta.generation == generation)
    }

    /// The exact bytes committed for `generation`.
    #[must_use]
    pub fn payload_of(&self, generation: u64) -> Option<Vec<u8>> {
        let save = self.save(generation)?;
        self.store
            .borrow()
            .snapshots
            .get(&save.snapshot.path)
            .cloned()
    }

    /// Every snapshot path ever written, including orphans of a failed `commit_pointer`.
    #[must_use]
    pub fn snapshot_paths(&self) -> Vec<String> {
        self.store.borrow().snapshots.keys().cloned().collect()
    }

    /// Commits `generation` with arbitrary bytes and a *consistent* payload hash, bypassing the
    /// failure toggles and the monotonic-generation check.
    ///
    /// This is the "corrupted replay input" hook: the sink and the container are intact, the
    /// payload hashes to what the pointer claims, and only the decoded world is wrong. A session
    /// that trusts the index alone would adopt it.
    pub fn forge_save(
        &self,
        generation: u64,
        tick: Tick,
        revision: Revision,
        payload: Vec<u8>,
    ) -> SaveMeta {
        let world_id = self
            .store
            .borrow()
            .index
            .last()
            .map_or_else(|| WorldId::from_bytes([0; 16]), |meta| meta.world_id);
        self.forge_save_for(world_id, generation, tick, revision, payload)
    }

    /// Commits `generation` for `world_id` with arbitrary bytes, for a test that forges before any
    /// real save exists.
    pub fn forge_save_for(
        &self,
        world_id: WorldId,
        generation: u64,
        tick: Tick,
        revision: Revision,
        payload: Vec<u8>,
    ) -> SaveMeta {
        let mut store = self.store.borrow_mut();
        let path = format!(
            "snapshots/{}/forged-{generation:04}.wcsnap",
            world_id.to_hex()
        );
        let snapshot = SnapshotRef {
            path: path.clone(),
            payload_hash: blake3::hash(&payload).into(),
            payload_len: payload.len() as u64,
            schema_version: SchemaVersion::CURRENT,
        };
        store.snapshots.insert(path, payload);
        let meta = SaveMeta {
            world_id,
            tick,
            revision,
            snapshot,
            generation,
        };
        store.index.push(meta.clone());
        meta
    }

    /// Corrupts the stored bytes of a committed generation *without* updating the recorded hash,
    /// so a real sink would reject them.
    pub fn corrupt_payload(&self, generation: u64, byte_index: usize) {
        let Some(save) = self.save(generation) else {
            return;
        };
        let mut store = self.store.borrow_mut();
        if let Some(payload) = store.snapshots.get_mut(&save.snapshot.path)
            && byte_index < payload.len()
        {
            payload[byte_index] ^= 0xff;
        }
    }
}

impl Store {
    fn counts(&self) -> SinkCounts {
        SinkCounts {
            writes: self.writes,
            commits: self.commits,
            reads: self.reads,
            index_reads: self.index_reads,
        }
    }
}
