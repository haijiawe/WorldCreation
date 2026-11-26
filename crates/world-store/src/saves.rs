//! The save seam: the persistence port and its implementation.
//!
//! `world-sim` must not touch a database or a file. Two rules force that: the
//! determinism scan forbids IO on the tick path, and `docs/dependency-rules.json`
//! forbids `rusqlite` inside that crate (`world-store` owns the database, see its
//! `database_scope`). So the port lives here, next to the container format and the
//! index it describes, and the session in `world-sim` drives it without knowing that
//! SQLite exists. [`sqlite::SqliteSaveSink`] is that implementation: the container
//! holds the bytes, the index table holds the pointer, and this module defines the
//! seam between them.
//!
//! # The two-step commit and why the order is fixed
//!
//! A save is two operations, never one:
//!
//! 1. [`SaveSink::write_snapshot`] writes the snapshot bytes to their content-addressed
//!    path and returns a [`SnapshotRef`] describing what landed on disk.
//! 2. [`SaveSink::commit_pointer`] records, in one transaction, that this snapshot is now
//!    the world's current save.
//!
//! The pointer is committed **after** the bytes because a snapshot is the truth and the
//! pointer only indexes it: a pointer to bytes that do not exist is unrecoverable, while
//! bytes with no pointer are merely an orphan a later cleanup can drop. `S1` in
//! `docs/04-contracts-and-verification.md` kills the process between these two steps, and
//! the world must still load from the previous generation.
//!
//! Keeping the previous generation is part of the contract, not a nicety: it is what makes
//! the crash window survivable without a journal. [`SaveSink::latest_save`] and
//! [`SaveSink::previous_save`] are therefore separate questions, and a sink that cannot
//! tell them apart cannot implement S1.
//!
//! # The ordering invariant, and who enforces it
//!
//! The order above is a rule a sink **must enforce**, not a convention the caller is trusted
//! to honour. [`SaveSink::commit_pointer`] takes a caller-built [`SaveMeta`], so before it
//! records a pointer it must prove that the bytes the pointer describes are actually there:
//! the file at `meta.snapshot.path` must exist, its payload length must equal
//! `meta.snapshot.payload_len`, and its payload must hash to `meta.snapshot.payload_hash`.
//! When any of those checks fails the sink must refuse with
//! [`SaveError::PointerWithoutBytes`] and leave the index untouched — including the
//! generation counter, so a refused commit can be retried at the same generation once the
//! bytes are fixed. That refusal is what turns the prose ordering into a property: a pointer
//! that is present implies its bytes were present and matched when it was committed, so the
//! only crash a reader has to survive is "bytes filed, pointer not written yet".
//!
//! Binding is by **content**, not by provenance. A [`SnapshotRef`] carries no token, so no
//! sink can tell whether a [`SaveMeta`] came from its own [`SaveSink::write_snapshot`]; it
//! does not need to. A meta it accepts must describe bytes on disk, and a meta assembled by
//! hand that does describe them is exactly as trustworthy as one the sink produced. A meta
//! that names nothing, or names different bytes, is refused no matter where it came from.
//!
//! # Retention floor
//!
//! [`SaveSink::previous_save`] is load-bearing, so the trait sets a floor instead of leaving
//! retention to the implementation: whenever a second generation has ever been committed, at
//! least [`MINIMUM_RETAINED_GENERATIONS`] generations stay readable — the current one and the
//! one immediately before it. A sink may keep more (the SQLite sink keeps three); it may not
//! prune the previous generation to save space, because that generation is what `S1` loads
//! after a crash between writing bytes and committing the pointer. A sink that kept only the
//! newest row would satisfy every other sentence of this contract and still lose the world.
//!
//! # Known limitation: a failed `commit_pointer` has an unknown outcome
//!
//! Two-phase commit cannot make its second phase atomic from the caller's point of view: a
//! pointer commitment can fail *after* the transaction has committed. [`sqlite::SqliteSaveSink`]
//! has a live example — it commits the row with `synchronous=FULL`, then relaxes the pragma
//! back to `NORMAL`; if that second step fails, `commit_pointer` returns an error even though
//! the row is durable. [`SaveError`] therefore has **no** `UnknownOutcome` variant yet, and a
//! caller must not read "`commit_pointer` returned an error" as "the pointer did not move".
//!
//! It is deferred because the answer is currently recoverable where it matters: the only
//! caller that survives a failed commit is the session, whose recovery path
//! (`load_generation` / `load_previous`) re-reads the index through [`SaveSink::latest_save`]
//! before it can save again. That re-read answers the question — the generation either
//! advanced or it did not — so a dedicated variant would carry no information the caller
//! cannot already obtain, at the cost of a new public variant every sink must handle. The
//! price is one extra index read on a path that has already failed.
//!
//! The variant becomes necessary when a caller must distinguish "did not commit" from "may
//! have committed" **without** re-reading the index: a retry loop that must not write the
//! snapshot twice, a UI that must not offer "retry" when the save in fact landed, or a writer
//! that no longer holds a readable index handle. When that caller appears, add
//! `SaveError::UnknownOutcome { path, reason }`, mark it **non-retryable** in
//! [`SaveError::is_retryable`] (a blind retry can double-commit), and require an index re-read
//! before any retry. Until then the absence is deliberate and is recorded here rather than
//! hidden behind a generic [`SaveError::Index`], so the next reader meets the gap with the
//! reasoning attached.

pub mod sqlite;

use world_domain::{Revision, SchemaVersion, Tick, WorldId};

pub use sqlite::SqliteSaveSink;

/// The retention floor every [`SaveSink`] must honour.
///
/// Whenever a world has ever committed a second generation, the latest generation and the one
/// immediately before it must both stay readable: [`SaveSink::latest_save`] and
/// [`SaveSink::previous_save`] must both answer `Some` for that world. Keeping more is
/// allowed — [`sqlite::RETAINED_GENERATIONS`] is three — but keeping fewer is a contract
/// violation, because the previous generation is the fallback that makes the crash window in
/// the two-step commit survivable (see the module documentation).
pub const MINIMUM_RETAINED_GENERATIONS: usize = 2;

/// A snapshot that has landed on disk.
///
/// The hash is over the **uncompressed payload**, matching `world-store`'s container
/// format (see `docs/05-domain-runtime-contracts.md` §9.2), so a reader can verify the
/// bytes without knowing which codec produced them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotRef {
    /// Path of the snapshot file, relative to the save root.
    pub path: String,
    /// `blake3` of the uncompressed payload.
    pub payload_hash: [u8; 32],
    /// Payload length in bytes, before any container framing.
    pub payload_len: u64,
    /// Schema version the payload was written with.
    pub schema_version: SchemaVersion,
}

/// One row of the save index: which snapshot is current for a world, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveMeta {
    /// The world this save belongs to.
    pub world_id: WorldId,
    /// The tick the snapshot was taken at.
    pub tick: Tick,
    /// The revision the world stood at when the snapshot was taken.
    pub revision: Revision,
    /// Where the bytes are.
    pub snapshot: SnapshotRef,
    /// Monotonic save counter within the world, starting at 1.
    ///
    /// Not a timestamp: the tick path may not read a clock, and "which save is newer" must
    /// be answerable from the index alone.
    pub generation: u64,
}

/// Everything that can go wrong while saving or loading.
///
/// Every variant has a decided retry classification, exposed through
/// [`SaveError::is_retryable`]; a new variant that does not make that decision fails to
/// compile in this crate's tests.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// A snapshot I/O operation failed for a reason the OS reports as permanent: a missing
    /// file, access denied, a full disk.
    #[error("snapshot io failed for {path}: {reason}")]
    Io {
        /// Path involved.
        path: String,
        /// Underlying reason.
        reason: String,
    },
    /// An I/O or index operation failed for a reason that can clear on its own: a sharing or
    /// lock violation, an interrupted or would-block call, or a busy database.
    ///
    /// This is the one retryable variant. Retrying the same operation may succeed without any
    /// other change; every other variant describes a state that has to be fixed first.
    ///
    /// Retryable does **not** mean "safe to re-run `commit_pointer` blindly": a commit that
    /// reported an error may already have landed. Re-read the index before retrying; see the
    /// module's known-limitation note.
    #[error("save step failed transiently for {path}: {reason}; retrying may succeed")]
    Transient {
        /// Path, or the name of the store, involved.
        path: String,
        /// Underlying reason, including the OS error kind.
        reason: String,
    },
    /// The container was written or corrupt in a way the store rejected.
    #[error("snapshot rejected: {reason}")]
    Corrupt {
        /// Underlying reason.
        reason: String,
    },
    /// The index (database) failed in a way that a retry will not fix: a schema mismatch, a
    /// corrupt row, a stale generation.
    #[error("save index failed: {reason}")]
    Index {
        /// Underlying reason.
        reason: String,
    },
    /// No save exists for the world.
    #[error("no save for world {world}")]
    NotFound {
        /// The world asked for.
        world: WorldId,
    },
    /// The snapshot is older than this build can read.
    #[error("snapshot schema {found} is not supported (supported: up to {supported})")]
    UnsupportedSchema {
        /// Version found in the container.
        found: u32,
        /// Highest version this build reads.
        supported: u32,
    },
    /// The pointer does not describe bytes that exist and match, so it was not recorded.
    ///
    /// Returned by [`SaveSink::commit_pointer`] when the snapshot file is missing, when its
    /// payload length disagrees with the [`SnapshotRef`], or when its payload does not hash to
    /// the recorded hash. It names the pointer's path rather than the resolved file so a
    /// caller can compare it with the [`SaveMeta`] it passed in, and it is terminal: the bytes
    /// have to be written (or the meta corrected) before the same commit can succeed.
    #[error("refusing to commit a pointer for {path}: {reason}")]
    PointerWithoutBytes {
        /// The pointer's snapshot path, as recorded in the [`SaveMeta`].
        path: String,
        /// Which check failed and what the bytes actually contain.
        reason: String,
    },
    /// The narrative archive could not be written, so the save was abandoned.
    ///
    /// Returned by [`SaveSink::archive`] when the file cannot be created, appended to or
    /// verified. It is deliberately **not** a snapshot failure: the state was not mutated
    /// (archive is a plan/commit pair, and the commit only runs after this call succeeds), so
    /// the world is exactly as loadable as it was before the attempt and the save can be retried
    /// once the archive path is writable again.
    #[error("narrative archive failed for {path}: {reason}")]
    Archive {
        /// The archive path involved.
        path: String,
        /// Underlying reason, including which check failed.
        reason: String,
    },
}

impl SaveError {
    /// Whether retrying the *same* operation can succeed without any other change.
    ///
    /// The classification is decided when the error is built, because the evidence — the OS
    /// error kind, the SQLite result code — is gone by the time a caller sees only the error.
    /// The rule, variant by variant:
    ///
    /// | Variant | Retryable | Why |
    /// | --- | --- | --- |
    /// | [`SaveError::Transient`] | yes | a lock, sharing violation, interrupted call or busy index: the other party can go away |
    /// | [`SaveError::Io`] | no | the OS called it permanent (missing file, access denied, full disk) |
    /// | [`SaveError::Corrupt`] | no | bad bytes do not heal |
    /// | [`SaveError::Index`] | no | structural: schema mismatch, corrupt row, stale generation |
    /// | [`SaveError::NotFound`] | no | there is no save to retry against |
    /// | [`SaveError::UnsupportedSchema`] | no | this build cannot read it, however often it tries |
    /// | [`SaveError::PointerWithoutBytes`] | no | the pointer does not describe bytes that exist and match |
    /// | [`SaveError::Archive`] | no | the archive path, the file's world id or its chain has to be fixed first; the save can still be retried once it is |
    ///
    /// Retryable means "the operation may succeed later", not "re-run it now": a retryable
    /// failure of [`SaveSink::commit_pointer`] may still have committed, so re-read the index
    /// first (see the module's known-limitation note).
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Transient { .. })
    }
}

/// The persistence port the session drives.
///
/// Implementors own the bytes and the index; the session owns the state machine. A sink is
/// allowed to be slow (S1 measures crash behaviour, not throughput) but must be exact: a
/// successful [`Self::commit_pointer`] means the save is durable and loadable.
///
/// # Implementor obligations
///
/// These are requirements on the sink, not advice to the caller:
///
/// 1. **Bytes before pointer, durably.** [`Self::write_snapshot`] must not return until the
///    snapshot bytes are on stable storage (see its documentation for the exact obligation),
///    and [`Self::commit_pointer`] must record the pointer only afterwards.
/// 2. **Verify the pointer against the bytes.** [`Self::commit_pointer`] must refuse a
///    [`SaveMeta`] whose snapshot file is missing, whose length disagrees with
///    `meta.snapshot.payload_len`, or whose bytes do not hash to `meta.snapshot.payload_hash`
///    — with [`SaveError::PointerWithoutBytes`], leaving the index unchanged.
/// 3. **Keep a floor of two generations.** [`MINIMUM_RETAINED_GENERATIONS`] is a contract, not
///    a target; see [`Self::previous_save`].
/// 4. **Classify failures honestly.** Dispatch every failure onto the
///    [`SaveError::is_retryable`] table rather than reporting a transient lock as permanent or
///    a permanent failure as retryable.
pub trait SaveSink {
    /// Reads this world's archived narrative records, if the sink keeps an archive.
    ///
    /// The session calls this while loading a snapshot and refuses to adopt a world whose
    /// `archive_digest` is not reproduced by these records: an archive that is claimed but
    /// unreadable is a world that cannot be replayed, and silently continuing would delete
    /// history (OPEN-25).
    ///
    /// `None` means "there is no archive file", which is only acceptable when the state claims
    /// no archive at all (`narrative.archive_digest == [0; 32]`). The caller makes that
    /// distinction; returning `Ok(None)` for a file that exists but belongs to another world is
    /// not allowed — that is [`SaveError::Archive`].
    ///
    /// # Errors
    ///
    /// [`SaveError::Archive`] when the file exists but cannot be read or verified structurally.
    ///
    /// The default implementation answers `None`: it is the matching half of the default
    /// [`Self::archive`] refusal, and the caller's digest check keeps it honest.
    fn read_archive(
        &self,
        _world_id: WorldId,
    ) -> Result<Option<Vec<crate::archive::ArchivedEvent>>, SaveError> {
        Ok(None)
    }

    /// Writes `payload` as a snapshot and returns where it landed.
    ///
    /// Must not modify the index: a snapshot that is written but never committed is an
    /// orphan by design.
    ///
    /// # Durability obligation
    ///
    /// This call must not return a [`SnapshotRef`] until every byte of the snapshot is on
    /// **stable storage**: write the container, flush it, `sync_all`/`fsync` the file, and
    /// fsync the containing directory as well on platforms where a rename's directory entry is
    /// not durable without it. [`sqlite::SqliteSaveSink`] gets the file-level fsync from the
    /// container writer and adds the directory fsync on unix; its module documentation states
    /// the one deviation the Windows target leaves.
    ///
    /// A returned [`SnapshotRef`] is therefore a promise that the bytes survive a power loss.
    /// That promise is what lets [`Self::commit_pointer`] define a successful save as "durable
    /// and loadable": the pointer is written second, and it is only meaningful if the first
    /// step cannot be undone by losing power.
    ///
    /// The failure this prevents is specific and unrecoverable: a pointer committed to a
    /// snapshot whose bytes were still in a write-back cache when the machine lost power
    /// leaves the index naming a file that is absent or truncated after reboot — *pointer
    /// present, bytes absent*. The ordering alone does not prevent that; the ordering plus
    /// this obligation does, because "bytes with no pointer" is a harmless orphan while a
    /// pointer to missing bytes is a lost world.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError`] when the bytes cannot be written or the container rejects them.
    fn write_snapshot(
        &mut self,
        world_id: WorldId,
        tick: Tick,
        revision: Revision,
        payload: &[u8],
    ) -> Result<SnapshotRef, SaveError>;

    /// Appends `records` to this world's narrative archive file and returns the chain digest
    /// the file now carries.
    ///
    /// This is the durable half of retention: the narrative log keeps a bounded live tail and
    /// the oldest durable events move here instead of being dropped (OPEN-25). The session
    /// calls this **before** it mutates the state, so a failure here leaves the world exactly
    /// as loadable as it was: see [`SaveError::Archive`].
    ///
    /// # What the sink must guarantee
    ///
    /// 1. The records are appended to a file opened through [`crate::archive`], not written
    ///    anew: [`crate::archive::ArchiveFile::open_or_create`] refuses a file that belongs to
    ///    another world, so a wrong or corrupted archive surfaces as an error instead of
    ///    silently restarting the chain.
    /// 2. The returned digest is the digest **after** the append, and the file's header
    ///    watermark covers the last record in `records`. The caller compares it with the digest
    ///    it computed for the same records and refuses to commit an archive the file does not
    ///    contain.
    /// 3. The bytes are on stable storage before the call returns, for the same reason
    ///    [`Self::write_snapshot`] owes that: the state will claim this digest and a replay
    ///    that cannot find the records is a failure, not a degraded mode.
    ///
    /// An empty `records` slice must not create the file; the caller only calls this when it
    /// has something to archive.
    ///
    /// # Errors
    ///
    /// [`SaveError::Archive`] when the file cannot be opened, appended to or verified.
    ///
    /// The default implementation refuses: a sink that does not persist archives must not be
    /// used for a world whose live log outgrows its bound, because the alternative — claiming
    /// a digest for records that were never written — is exactly what the policy forbids.
    fn archive(
        &mut self,
        _world_id: WorldId,
        _records: &[crate::archive::ArchivedEvent],
    ) -> Result<[u8; 32], SaveError> {
        Err(SaveError::Archive {
            path: String::new(),
            reason: "this sink does not persist the narrative archive".to_owned(),
        })
    }

    /// Records `meta` as the world's current save, in one transaction.
    ///
    /// # Ordering invariant (enforced, not assumed)
    ///
    /// `meta` is caller-built, so this call is where the ordering stops being a convention. A
    /// sink **must verify the pointer against the bytes before it records it**: the snapshot at
    /// `meta.snapshot.path` must exist, its payload length must equal
    /// `meta.snapshot.payload_len`, and its payload must hash to `meta.snapshot.payload_hash`.
    /// If any check fails the sink must refuse with [`SaveError::PointerWithoutBytes`] and
    /// leave the index unchanged — in particular it must not consume a generation, so the same
    /// commit can succeed later once the bytes are written.
    ///
    /// Verification binds by content, not by provenance: see the module documentation.
    ///
    /// # Errors
    ///
    /// [`SaveError::PointerWithoutBytes`] when the bytes are missing or disagree with the
    /// pointer; [`SaveError::Index`] when the index cannot be updated;
    /// [`SaveError::Transient`] when the check itself could not complete for a retryable reason.
    ///
    /// A failed call does **not** mean "did not commit": see the module's known-limitation note
    /// before retrying.
    fn commit_pointer(&mut self, meta: &SaveMeta) -> Result<(), SaveError>;

    /// Reads the payload of a save.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::NotFound`] when the snapshot is missing,
    /// [`SaveError::UnsupportedSchema`] when it is too new, and [`SaveError::Corrupt`] when
    /// the hash does not match the recorded one.
    fn read_snapshot(&self, meta: &SaveMeta) -> Result<Vec<u8>, SaveError>;

    /// The current save for a world, if any.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::Index`] when the index cannot be read.
    fn latest_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError>;

    /// The generation before the current one, whenever one has ever been committed.
    ///
    /// This is what makes the crash window between writing bytes and committing the pointer
    /// survivable; see the module documentation.
    ///
    /// # Retention floor
    ///
    /// `None` means "this world has never committed two generations", never "the previous
    /// generation was pruned". A conforming sink keeps at least
    /// [`MINIMUM_RETAINED_GENERATIONS`] generations readable: the current one and the one
    /// before it.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::Index`] when the index cannot be read.
    fn previous_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError>;

    /// Every retained save for a world, newest first.
    ///
    /// Starts with [`Self::latest_save`] and contains [`Self::previous_save`] as long as two
    /// generations are retained, so the retention floor is observable here too.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::Index`] when the index cannot be read.
    fn saves(&self, world_id: WorldId) -> Result<Vec<SaveMeta>, SaveError>;
}

#[cfg(test)]
mod tests {
    use super::{MINIMUM_RETAINED_GENERATIONS, SaveError, SaveMeta, SnapshotRef};
    use world_domain::{Revision, SchemaVersion, Tick, WorldId};

    fn meta(generation: u64) -> SaveMeta {
        SaveMeta {
            world_id: WorldId::from_bytes([7; 16]),
            tick: Tick::new(120),
            revision: Revision::new(generation),
            snapshot: SnapshotRef {
                path: format!("snapshots/{generation}.wcsnap"),
                payload_hash: [generation as u8; 32],
                payload_len: 1_024,
                schema_version: SchemaVersion::CURRENT,
            },
            generation,
        }
    }

    /// `SaveMeta` is a data carrier: two saves at the same generation are the same save.
    #[test]
    fn save_meta_compares_by_its_fields() {
        assert_eq!(meta(1), meta(1));
        assert_ne!(meta(1), meta(2));
    }

    /// The error type must say which world or path failed, because a save failure surfaces
    /// in a UI that has to tell the user something actionable.
    #[test]
    fn errors_name_the_thing_that_failed() {
        let message = SaveError::NotFound {
            world: WorldId::from_bytes([3; 16]),
        }
        .to_string();
        assert!(message.starts_with("no save for world "), "{message}");

        let message = SaveError::Io {
            path: "snapshots/a.wcsnap".to_owned(),
            reason: "sharing violation".to_owned(),
        }
        .to_string();
        assert!(message.contains("snapshots/a.wcsnap"), "{message}");
        assert!(message.contains("sharing violation"), "{message}");
    }

    /// A too-new snapshot must be refused by version, not guessed at.
    #[test]
    fn an_unsupported_schema_is_refused_by_version() {
        let message = SaveError::UnsupportedSchema {
            found: 9,
            supported: 1,
        }
        .to_string();
        assert!(message.contains('9') && message.contains('1'), "{message}");
    }

    /// The retention floor is a real number, not a word in a comment. That it is also met by
    /// the shipped sink is proven at compile time in `saves::sqlite`.
    #[test]
    fn the_retention_floor_keeps_the_previous_generation() {
        assert_eq!(MINIMUM_RETAINED_GENERATIONS, 2);
    }

    /// Every variant has a decided retry class, and the table in `is_retryable`'s docs must
    /// match it.
    ///
    /// The inner `match` is the enforcement: it is exhaustive, so adding a variant to
    /// [`SaveError`] without deciding whether it is retryable stops this test module from
    /// compiling. The table of `(error, retryable, why)` cases pins the decision itself, so a
    /// variant cannot silently change class either.
    #[test]
    fn every_error_variant_has_a_pinned_retry_classification() {
        fn pinned_by_exhaustive_match(error: &SaveError) -> bool {
            match error {
                SaveError::Transient { .. } => true,
                SaveError::Io { .. }
                | SaveError::Corrupt { .. }
                | SaveError::Index { .. }
                | SaveError::NotFound { .. }
                | SaveError::UnsupportedSchema { .. }
                | SaveError::PointerWithoutBytes { .. }
                | SaveError::Archive { .. } => false,
            }
        }

        let cases: [(SaveError, bool, &str); 8] = [
            (
                SaveError::Transient {
                    path: "world/snapshots/a.wcsnap".to_owned(),
                    reason: "sharing violation".to_owned(),
                },
                true,
                "a lock holder can go away",
            ),
            (
                SaveError::Io {
                    path: "world/snapshots/a.wcsnap".to_owned(),
                    reason: "access denied".to_owned(),
                },
                false,
                "the OS reports it as permanent",
            ),
            (
                SaveError::Corrupt {
                    reason: "header hash mismatch".to_owned(),
                },
                false,
                "bad bytes do not heal",
            ),
            (
                SaveError::Index {
                    reason: "stale generation".to_owned(),
                },
                false,
                "the index contradiction must be fixed",
            ),
            (
                SaveError::NotFound {
                    world: WorldId::from_bytes([1; 16]),
                },
                false,
                "nothing to retry against",
            ),
            (
                SaveError::UnsupportedSchema {
                    found: 9,
                    supported: 1,
                },
                false,
                "the build cannot read it, however often it tries",
            ),
            (
                SaveError::PointerWithoutBytes {
                    path: "world/snapshots/a.wcsnap".to_owned(),
                    reason: "snapshot file does not exist".to_owned(),
                },
                false,
                "the bytes must be written before the pointer",
            ),
            (
                SaveError::Archive {
                    path: "world/narrative-archive.bin".to_owned(),
                    reason: "the file belongs to another world".to_owned(),
                },
                false,
                "the archive path, world id or chain has to be fixed first",
            ),
        ];

        for (error, expected, why) in cases {
            assert_eq!(error.is_retryable(), expected, "{why}: {error}");
            assert_eq!(
                pinned_by_exhaustive_match(&error),
                expected,
                "the exhaustive decision disagrees with the table for {error}"
            );
        }
    }

    /// A pointer refusal must name the pointer it refused and say which check failed, because
    /// the caller has to decide whether to rewrite the bytes or fix the meta.
    #[test]
    fn a_pointer_refusal_names_the_path_and_the_failed_check() {
        let message = SaveError::PointerWithoutBytes {
            path: "world/snapshots/b.wcsnap".to_owned(),
            reason: "recorded 4096 payload bytes but the file holds 2048".to_owned(),
        }
        .to_string();
        assert!(message.contains("world/snapshots/b.wcsnap"), "{message}");
        assert!(message.contains("2048"), "{message}");
        assert!(
            !SaveError::PointerWithoutBytes {
                path: String::new(),
                reason: String::new(),
            }
            .is_retryable()
        );
    }
}
