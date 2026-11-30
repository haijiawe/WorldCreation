//! 供会话持久化测试使用的内存版 [`SaveSink`]。
//!
//! The store lives behind `Rc<RefCell<..>>` so a test can keep a [`InMemorySinkHandle`] while the
//! 会话持有 sink。正是这一点让那些有意思的情形变得可达：
//!
//! * inject a failure at `write_snapshot` or `commit_pointer` and watch the session react;
//! * inspect the bytes that were written, without any file system;
//! * commit a *forged* generation whose payload is valid postcard but contradicts history, to
//!   证明 `WorldSession::load_generation` 报告分叉，而不是采纳它。
//!
//! 它还强制实施冻结的 `SaveSink` 契约对真实 sink 施加的不变量，因此一个
//! session bug (a reused generation, a pointer before its bytes) fails a test here:
//!
//! * `write_snapshot` never touches the index;
//! * `commit_pointer` refuses a generation that is not above every committed generation for that
//!   世界，并拒绝指向从未写入过快照的指针；
//! * `read_snapshot` verifies the recorded length and `blake3` hash of the payload.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use world_domain::{Revision, SchemaVersion, Tick, WorldId};
use world_store::saves::{SaveError, SaveMeta, SaveSink, SnapshotRef};

/// 这个假实现保存的一切，都在一个 `RefCell` 之后。
#[derive(Debug, Default)]
struct Store {
    /// 按路径索引的快照 payload。
    snapshots: BTreeMap<String, Vec<u8>>,
    /// Committed saves in commit order (oldest first).
    index: Vec<SaveMeta>,
    /// 让下一次及之后每次 `write_snapshot` 调用失败。
    fail_write_snapshot: bool,
    /// 让下一次及之后每次 `commit_pointer` 调用失败。
    fail_commit_pointer: bool,
    /// 让下一次及之后每次 `read_snapshot` 调用失败。
    fail_read_snapshot: bool,
    /// 让下一次及之后每次 `archive` 调用失败。
    fail_archive: bool,
    /// 归档记录，按追加顺序排列，并带上它们产生的链式摘要。
    archive: Vec<world_store::archive::ArchivedEvent>,
    /// `archive` 的链式摘要，即状态会记录的那个值。
    archive_digest: [u8; 32],
    /// 交给 `write_snapshot` 的快照字节，包括从未提交的那些。
    writes: usize,
    /// 成功的 `commit_pointer` 调用。
    commits: usize,
    /// `read_snapshot` 调用，无论成功与否。
    reads: usize,
    /// `latest_save` / `previous_save` / `saves` calls.
    index_reads: usize,
}

/// 一个把保存内容留在内存中、并可被要求故意失败的 [`SaveSink`]。
///
/// Clone it (cheaply: the store is shared) to hand the same saves to a second session.
#[derive(Clone, Debug, Default)]
pub struct InMemorySink {
    store: Rc<RefCell<Store>>,
}

impl InMemorySink {
    /// 一个空的 store。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 指向同一 store 的句柄，供想要检查或污染它的测试使用。
    #[must_use]
    pub fn handle(&self) -> InMemorySinkHandle {
        InMemorySinkHandle {
            store: Rc::clone(&self.store),
        }
    }

    /// 写了多少快照、提交了多少次保存，以及读取了多少
    /// 次快照。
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
        // 越过水位线，正如 `ArchiveFile::append` 在真实文件上强制的那样。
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

/// 调用计数器，供想要断言会话究竟做了什么的测试使用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SinkCounts {
    /// `write_snapshot` 调用次数，包括从未提交的快照。
    pub writes: usize,
    /// 成功的 `commit_pointer` 调用次数。
    pub commits: usize,
    /// `read_snapshot` calls.
    pub reads: usize,
    /// `latest_save` / `previous_save` / `saves` calls.
    pub index_reads: usize,
}

/// 测试侧持有的、指向 [`InMemorySink`] store 的句柄。
#[derive(Clone, Debug)]
pub struct InMemorySinkHandle {
    store: Rc<RefCell<Store>>,
}

impl InMemorySinkHandle {
    /// 基于同一 store 的 sink，供第二个会话使用。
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

    /// 归档记录，按追加顺序排列。
    #[must_use]
    pub fn archived(&self) -> Vec<world_store::archive::ArchivedEvent> {
        self.store.borrow().archive.clone()
    }

    /// sink 的归档当前携带的链式摘要。
    #[must_use]
    pub fn archive_digest(&self) -> [u8; 32] {
        self.store.borrow().archive_digest
    }

    /// 移除序列号为 `sequence` 的归档记录，如同归档丢失或被截断。
    ///
    /// 链式摘要被有意保持不动：使用它的测试要说明的是，
    /// 一个声称的归档已不再持有其所声称记录的世界必须拒绝加载，而
    /// 被静默重算的摘要会恰好掩盖这一点。
    ///
    /// # Panics
    ///
    /// 没有记录具有该序列号时 panic，使测试无法靠什么也没删而通过。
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

    /// 调用计数器。
    #[must_use]
    pub fn counts(&self) -> SinkCounts {
        self.store.borrow().counts()
    }

    /// 已提交的保存，最新的在前。
    #[must_use]
    pub fn saves(&self) -> Vec<SaveMeta> {
        let store = self.store.borrow();
        store.index.iter().rev().cloned().collect()
    }

    /// 已提交的 generation，最新的在前。
    #[must_use]
    pub fn generations(&self) -> Vec<u64> {
        self.saves()
            .into_iter()
            .map(|meta| meta.generation)
            .collect()
    }

    /// 最新的已提交 generation，如果有的话。
    #[must_use]
    pub fn latest_generation(&self) -> Option<u64> {
        self.generations().first().copied()
    }

    /// `generation` 对应的已提交保存，前提是它被提交过。
    #[must_use]
    pub fn save(&self, generation: u64) -> Option<SaveMeta> {
        self.saves()
            .into_iter()
            .find(|meta| meta.generation == generation)
    }

    /// 为 `generation` 提交的确切字节。
    #[must_use]
    pub fn payload_of(&self, generation: u64) -> Option<Vec<u8>> {
        let save = self.save(generation)?;
        self.store
            .borrow()
            .snapshots
            .get(&save.snapshot.path)
            .cloned()
    }

    /// 所有曾写入过的快照路径，包括失败的 `commit_pointer` 留下的孤儿。
    #[must_use]
    pub fn snapshot_paths(&self) -> Vec<String> {
        self.store.borrow().snapshots.keys().cloned().collect()
    }

    /// Commits `generation` with arbitrary bytes and a *consistent* payload hash, bypassing the
    /// 失败开关与单调 generation 检查。
    ///
    /// 这是「回放输入已损坏」的钩子：sink 与容器都完好，
    /// payload 的哈希与指针所声称的一致，只有解码出的世界是错的。一个
    /// 只信任索引的会话就会采纳它。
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

    /// 用任意字节为 `world_id` 提交 `generation`，供在任何真实保存
    /// 存在之前抢先伪造的测试使用。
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
    /// 因此真实 sink 会拒绝它们。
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
