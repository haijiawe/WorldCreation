//! SQLite implementation of the save port.
//!
//! [`SqliteSaveSink`] owns the world's durable save index. Two stores, one commit:
//!
//! * **Bytes** live in the snapshot container under [`SqliteSaveSink::snapshot_root`],
//!   content addressed and written atomically (temp → fsync → verify → rename → verify).
//!   A snapshot file is never modified in place: a new payload is a new file. The orphan a
//!   crash leaves behind is therefore harmless and is cleaned up out of band, never as part
//!   of the pointer commit.
//! * **The pointer** lives in SQLite: one row per `(world_id, generation)`, plus the
//!   monotonic generation counter that tells the runtime which payload is current.
//!
//! ```text
//! SaveSink::write_snapshot()  → new file under snapshot_root     (index untouched)
//! SaveSink::commit_pointer()  → verify those bytes, then publish them in one transaction
//! ```
//!
//! # Storage choices
//!
//! * `world_id` is stored as its 16 raw bytes (`BLOB`), not as 32 characters of hex. It is
//!   exactly the value that round-trips through [`SaveMeta`], it is half the size of the
//!   text form, and `CHECK (length(world_id) = 16)` makes a truncated key unrepresentable.
//!   Hex is produced only for display and for the on-disk directory name, which stays
//!   human readable.
//! * `snapshot_path` is stored **relative to `snapshot_root`** (forward slashes, no drive
//!   letter, no leading separator). An absolute path embeds a machine and a user profile, so
//!   a save that must survive being moved to another machine must not store one.
//!   [`SqliteSaveSink::resolve`] refuses any path that tries to leave the root.
//! * The snapshot path is content addressed
//!   (`<world_id hex>/<blake3(payload)>.wcsnap`, relative to the snapshot root), so writing
//!   the same bytes twice is idempotent and retrying after a crash cannot corrupt a good
//!   file. The world directory keeps two worlds served by one index from ever sharing a file,
//!   so a later per-world cleanup cannot delete bytes another world still points at. See
//!   [`SqliteSaveSink::open`] for how this maps onto the `<world_dir>/snapshots/` layout of
//!   `docs/05-domain-runtime-contracts.md` §9.1.
//!
//! # Generation and retention
//!
//! [`SaveSink::commit_pointer`] assigns `generation = max(generation) + 1` for the world
//! inside the same transaction that inserts the row; a [`SaveMeta::generation`] of `0` means
//! "assign one", and any other value must already be the next generation or the commit is
//! refused as stale instead of silently branching the save history. The previous generation
//! is always retained: only the newest [`RETAINED_GENERATIONS`] rows survive a commit, and
//! the older *files* are left to the separate cleanup step so the pointer commit never has to
//! delete bytes it may still be asked to describe. Three is one more than the
//! [`MINIMUM_RETAINED_GENERATIONS`](crate::saves::MINIMUM_RETAINED_GENERATIONS) floor the port
//! requires, so the fallback generation is never the one a cleanup comparison is about to take
//! away.
//!
//! # Durability, and what this sink actually does
//!
//! SQLite runs with `journal_mode=WAL`, `synchronous=NORMAL`, `busy_timeout=5000`,
//! `foreign_keys=ON`, `page_size=8192` and `mmap_size=256 MiB`, as `docs/10` §8 requires. The
//! pointer commit is escalated to `synchronous=FULL` for the duration of its transaction and
//! restored afterwards, so the update that makes a save "current" is durable before success
//! is reported. The bytes are already on disk before the pointer is written, so the only
//! window a crash can expose is "file exists, no row points at it": the previous generation
//! still reads back.
//!
//! That summary used to be the whole story. Verified against the code, it splits into three
//! steps, and only the first two are unconditional:
//!
//! * **File contents** — `crate::snapshot::write_snapshot` creates a temporary sibling, writes
//!   it, `flush`es it, calls `sync_all` on it, re-reads it to verify the header and payload
//!   hash, renames it over the target, and verifies the target again. So the payload bytes are
//!   on stable storage before [`SaveSink::write_snapshot`] returns; this sink adds **no**
//!   second flush of the file.
//! * **The rename's directory entry** — a rename is only durable once the containing directory
//!   is fsynced on platforms that need it. `sync_parent_dir` does that after the container
//!   write on unix; the Windows deviation is described below.
//! * **The pointer row** — committed inside one `BEGIN IMMEDIATE` transaction with
//!   `synchronous=FULL`, so a crash either leaves the previous row current or the new one.
//!
//! Before the pointer row is written, the sink also *re-reads the snapshot and checks it
//! against the [`SaveMeta`]* (see `verify_pointer_bytes`): the file must exist, its payload
//! length must equal `meta.snapshot.payload_len`, and its payload must hash to
//! `meta.snapshot.payload_hash`. A meta that does not describe the bytes on disk is refused
//! with [`SaveError::PointerWithoutBytes`] before the transaction starts, so a bad pointer
//! neither commits nor consumes a generation. Because the check reads the filesystem and is
//! not a lock, it proves the bytes were there at the instant of the check, not that nothing
//! deletes them afterwards; nothing in this sink deletes committed bytes (cleanup is a
//! separate step), so the residual window belongs to cleanup bugs, not to the save path.
//!
//! # The Windows deviation, stated plainly
//!
//! `std::fs::rename` on Windows is `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` and `std` exposes
//! no way to flush the directory entry: `FlushFileBuffers` on a directory handle needs
//! `FILE_FLAG_BACKUP_SEMANTICS` and `unsafe`, and this crate is `#![forbid(unsafe_code)]`.
//! `sync_parent_dir` is therefore a no-op there while it fsyncs the directory on unix. What
//! remains is a narrow but real gap: a power loss can, in principle, lose the rename's
//! directory entry *after* the pointer row was committed with `synchronous=FULL`, leaving an
//! index row that names a file which is no longer there — exactly the "pointer without bytes"
//! state the port's ordering is supposed to make impossible. It is reported here rather than
//! papered over because it is the one place where this sink is weaker than the trait text it
//! implements; the mitigation that exists is retention (the previous generation is still
//! committed and still loadable, and it precedes the lost one), not a guarantee about the
//! newest save.

use std::fs;
use std::path::{Component, Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use world_domain::{Revision, SchemaVersion, Tick, WorldId};

use crate::error::SnapshotError;
use crate::saves::{SaveError, SaveMeta, SaveSink, SnapshotRef};

/// Version recorded in `schema_migrations` for the layout below.
pub const INDEX_SCHEMA_VERSION: u32 = 1;

/// How many generations a world keeps after a commit. The newest generation is the current
/// save, the one before it is the fallback a crash between the two commit steps must find, and
/// the third gives the cleanup step something to compare against without racing a writer.
///
/// This is the concrete answer to the port's
/// [`MINIMUM_RETAINED_GENERATIONS`](crate::saves::MINIMUM_RETAINED_GENERATIONS) floor of two:
/// a sink must keep at least two, and this one keeps three.
pub const RETAINED_GENERATIONS: usize = 3;

/// Compile-time proof that the concrete policy meets the port's floor: if someone lowers
/// [`RETAINED_GENERATIONS`] below the minimum, the crate stops compiling instead of quietly
/// violating the `SaveSink` contract.
const _: () = assert!(RETAINED_GENERATIONS >= crate::saves::MINIMUM_RETAINED_GENERATIONS);

/// The save index layout. `docs/05-domain-runtime-contracts.md` §9.3 names both tables.
///
/// `checksum` in `schema_migrations` is `blake3` over this exact text, so an index created by
/// a build with a different layout is detected at open time instead of failing later as a
/// confusing decode error.
const SCHEMA_DDL: &str = "CREATE TABLE IF NOT EXISTS saves (
    world_id       BLOB    NOT NULL CHECK (length(world_id) = 16),
    generation     INTEGER NOT NULL CHECK (generation >= 1),
    tick           INTEGER NOT NULL CHECK (tick >= 0),
    revision       INTEGER NOT NULL CHECK (revision >= 0),
    schema_version INTEGER NOT NULL CHECK (schema_version >= 0),
    snapshot_path  TEXT    NOT NULL,
    payload_hash   BLOB    NOT NULL CHECK (length(payload_hash) = 32),
    payload_len    INTEGER NOT NULL CHECK (payload_len >= 0),
    PRIMARY KEY (world_id, generation)
);

CREATE TABLE IF NOT EXISTS schema_migrations (
    version    INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    checksum   TEXT NOT NULL
);
";

/// Column order every row reader below relies on.
const META_COLUMNS: &str = "world_id, generation, tick, revision, schema_version, snapshot_path, payload_hash, payload_len";

/// A [`SaveSink`] whose index is a SQLite database and whose bytes are snapshot files.
///
/// The sink is a thin wrapper: it never encodes a payload (the caller hands over bytes) and
/// never interprets one. It exists to make the two-step save protocol of `docs/04` `S1`
/// survivable, which means byte writes go through the container writer and pointer writes go
/// through exactly one transaction.
pub struct SqliteSaveSink {
    conn: Connection,
    snapshot_root: PathBuf,
    archive_path: PathBuf,
}

impl std::fmt::Debug for SqliteSaveSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteSaveSink")
            .field("snapshot_root", &self.snapshot_root)
            .finish_non_exhaustive()
    }
}

impl SqliteSaveSink {
    /// Opens (or creates) the save index at `db_path` and makes sure `snapshot_root` exists.
    ///
    /// Both paths are created when missing: the database file and its parent directory, and
    /// the snapshot root. Existing databases are reopened and their schema version checked.
    ///
    /// `snapshot_root` is the directory that directly holds snapshot files, one
    /// `<world_id hex>/` subdirectory per world. `docs/05-domain-runtime-contracts.md` §9.1
    /// lays a world out as `<world_dir>/world.sqlite` plus `<world_dir>/snapshots/<blake3>.wcsnap`,
    /// so a runtime opening that layout passes `<world_dir>/snapshots` here; the world
    /// subdirectory is the only addition, and it exists because one index may hold several
    /// worlds. Recorded snapshot paths are relative to this root, never absolute, so the whole
    /// world directory stays movable between machines and user profiles.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the database is unusable, cannot switch to WAL, or was written
    /// by a build with a different index schema; [`SaveError::Io`] when a directory cannot be
    /// created.
    pub fn open(db_path: &Path, snapshot_root: &Path) -> Result<Self, SaveError> {
        ensure_dir(snapshot_root)?;
        if let Some(parent) = db_path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_dir(parent)?;
        }
        let conn = Connection::open(db_path).map_err(index_error)?;
        configure(&conn)?;
        apply_schema(&conn)?;
        let archive_path = snapshot_root
            .parent()
            .map(|root| root.join(crate::archive::ARCHIVE_FILE))
            .unwrap_or_else(|| snapshot_root.join(crate::archive::ARCHIVE_FILE));
        Ok(Self {
            conn,
            snapshot_root: snapshot_root.to_path_buf(),
            archive_path,
        })
    }

    /// Points the sink at an explicit narrative-archive file.
    ///
    /// [`Self::open`] defaults to `<snapshot_root>/../narrative-archive.bin`, which is what
    /// [`crate::WorldPaths::archive`] returns for the standard world layout. A caller that
    /// opened the index against a non-standard directory passes the archive path explicitly so
    /// the file still lands beside the world it describes.
    #[must_use]
    pub fn with_archive_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.archive_path = path.into();
        self
    }

    /// The narrative-archive file this sink appends to.
    #[must_use]
    pub fn archive_path(&self) -> &Path {
        &self.archive_path
    }

    /// The directory snapshot paths recorded in the index are relative to.
    #[must_use]
    pub fn snapshot_root(&self) -> &Path {
        &self.snapshot_root
    }

    /// Resolves an index-relative snapshot path against the snapshot root.
    ///
    /// The index only ever stores paths below the root; anything else (absolute paths,
    /// `..` escapes, drive prefixes) is reported as a corrupt index rather than resolved,
    /// because following it would read outside the world directory.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when `relative` is not a plain relative path inside the root.
    pub fn resolve(&self, relative: &str) -> Result<PathBuf, SaveError> {
        resolve_relative(&self.snapshot_root, relative)
    }

    fn set_synchronous(&self, mode: Synchronous) -> Result<(), SaveError> {
        self.conn.execute_batch(mode.pragma()).map_err(index_error)
    }

    fn query_metas(&self, tail: &str, world_id: WorldId) -> Result<Vec<SaveMeta>, SaveError> {
        let sql = format!("SELECT {META_COLUMNS} FROM saves WHERE world_id = ?1 {tail}");
        let mut statement = self.conn.prepare(&sql).map_err(index_error)?;
        let mut rows = statement
            .query(params![world_id.as_bytes().as_slice()])
            .map_err(index_error)?;
        let mut metas = Vec::new();
        while let Some(row) = rows.next().map_err(index_error)? {
            metas.push(row_to_meta(row)?);
        }
        Ok(metas)
    }
}

impl SaveSink for SqliteSaveSink {
    fn archive(
        &mut self,
        world_id: WorldId,
        records: &[crate::archive::ArchivedEvent],
    ) -> Result<[u8; 32], SaveError> {
        if records.is_empty() {
            return Ok(crate::archive::EMPTY_DIGEST);
        }
        let path = self.archive_path.clone();
        let mut file =
            crate::archive::ArchiveFile::open_or_create(&path, world_id).map_err(|error| {
                SaveError::Archive {
                    path: path.display().to_string(),
                    reason: error.to_string(),
                }
            })?;
        file.append(records).map_err(|error| SaveError::Archive {
            path: path.display().to_string(),
            reason: error.to_string(),
        })
    }

    fn read_archive(
        &self,
        world_id: WorldId,
    ) -> Result<Option<Vec<crate::archive::ArchivedEvent>>, SaveError> {
        if !self.archive_path.exists() {
            return Ok(None);
        }
        let path = self.archive_path.clone();
        let archive = crate::archive::ArchiveFile::open(&path, world_id).map_err(|error| {
            SaveError::Archive {
                path: path.display().to_string(),
                reason: error.to_string(),
            }
        })?;
        archive
            .read_all()
            .map(Some)
            .map_err(|error| SaveError::Archive {
                path: path.display().to_string(),
                reason: error.to_string(),
            })
    }

    fn write_snapshot(
        &mut self,
        world_id: WorldId,
        _tick: Tick,
        _revision: Revision,
        payload: &[u8],
    ) -> Result<SnapshotRef, SaveError> {
        let payload_hash = blake3::hash(payload);
        let relative = snapshot_relative_path(world_id, payload_hash.as_bytes());
        let path = self.resolve(&relative)?;
        if let Some(parent) = path.parent() {
            ensure_dir(parent)?;
        }
        let commit = crate::snapshot::write_snapshot(
            &path,
            payload,
            SchemaVersion::CURRENT.get(),
            crate::DEFAULT_CODEC,
        )
        .map_err(snapshot_error)?;
        // The container writer has fsynced the file itself; what is still in a write-back cache
        // is the directory entry the rename created, so make that durable where the platform
        // needs it (a documented no-op on Windows, see the module documentation).
        sync_parent_dir(&path)?;
        // The path address and the container header must agree on what these bytes are.
        debug_assert_eq!(commit.content_hash, *payload_hash.as_bytes());
        Ok(SnapshotRef {
            path: relative,
            payload_hash: commit.content_hash,
            payload_len: commit.payload_len,
            schema_version: SchemaVersion::new(commit.schema_version),
        })
    }

    fn commit_pointer(&mut self, meta: &SaveMeta) -> Result<(), SaveError> {
        // Enforce the ordering the port documents: a pointer may only be recorded for bytes
        // that exist and match it. This runs *before* the transaction so a refusal cannot
        // commit a row or burn a generation.
        self.verify_pointer_bytes(meta)?;
        // `docs/10` §8: NORMAL while streaming writes, FULL for the pointer commit, so the
        // index update that makes a save current is on disk before success is reported.
        self.set_synchronous(Synchronous::Full)?;
        let outcome = self.commit_pointer_transaction(meta);
        // Restore the connection default even when the commit failed: leaving FULL on would
        // silently slow every later write for the rest of the process.
        let restored = self.set_synchronous(Synchronous::Normal);
        match (outcome, restored) {
            (Err(error), _) => Err(error),
            // The row committed, but the pragma restore failed: the save *is* durable and the
            // caller is told it failed. This is the unknown-outcome case the module
            // documentation of `saves` explains; it is why a caller must re-read the index
            // instead of assuming a failed commit did not land.
            (Ok(()), Err(error)) => Err(error),
            (Ok(()), Ok(())) => Ok(()),
        }
    }

    fn read_snapshot(&self, meta: &SaveMeta) -> Result<Vec<u8>, SaveError> {
        let path = self.resolve(&meta.snapshot.path)?;
        let snapshot = crate::snapshot::read_snapshot(&path).map_err(snapshot_error)?;
        let found_hash = snapshot.content_hash();
        if found_hash != meta.snapshot.payload_hash {
            return Err(SaveError::Corrupt {
                reason: format!(
                    "snapshot {} holds payload {} but the save index records {}; refusing bytes the pointer does not describe",
                    meta.snapshot.path,
                    hex_hash(&found_hash),
                    hex_hash(&meta.snapshot.payload_hash)
                ),
            });
        }
        let found_schema = snapshot.schema_version();
        if found_schema != meta.snapshot.schema_version.get() {
            return Err(SaveError::Corrupt {
                reason: format!(
                    "snapshot {} is schema v{found_schema} but the save index records v{}",
                    meta.snapshot.path,
                    meta.snapshot.schema_version.get()
                ),
            });
        }
        Ok(snapshot.into_payload())
    }

    fn latest_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
        let mut metas = self.query_metas("ORDER BY generation DESC LIMIT 1", world_id)?;
        Ok(metas.pop())
    }

    fn previous_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
        let mut metas = self.query_metas("ORDER BY generation DESC LIMIT 1 OFFSET 1", world_id)?;
        Ok(metas.pop())
    }

    fn saves(&self, world_id: WorldId) -> Result<Vec<SaveMeta>, SaveError> {
        self.query_metas("ORDER BY generation DESC", world_id)
    }
}

impl SqliteSaveSink {
    /// Proves that the bytes a [`SaveMeta`] points at exist and are the bytes it describes.
    ///
    /// [`SaveSink::commit_pointer`] takes a caller-built meta, so this is where the port's
    /// ordering invariant becomes real. Three refusals are reported as
    /// [`SaveError::PointerWithoutBytes`]:
    ///
    /// * the snapshot file does not exist;
    /// * its payload length is not `meta.snapshot.payload_len`;
    /// * its payload does not hash to `meta.snapshot.payload_hash`.
    ///
    /// The same variant also covers a file that cannot be read back as a container at all (bad
    /// magic, a header that lies about its length, an unsupported schema): the pointer does
    /// not describe readable bytes, whatever the reason. A failure the OS classifies as
    /// retryable (a sharing violation, an interrupted read) is reported as
    /// [`SaveError::Transient`] instead — "could not look" is not the same verdict as "looked,
    /// and the bytes are not there".
    ///
    /// Matching is by content rather than provenance: a [`SnapshotRef`] carries no token, so a
    /// meta assembled by hand from the real file (same path, length and hash) is accepted, and
    /// a meta from [`SaveSink::write_snapshot`] whose file was replaced or truncated is
    /// refused.
    fn verify_pointer_bytes(&self, meta: &SaveMeta) -> Result<(), SaveError> {
        let path = self.resolve(&meta.snapshot.path)?;
        let file_len = match fs::metadata(&path) {
            Ok(metadata) => metadata.len(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(SaveError::PointerWithoutBytes {
                    path: meta.snapshot.path.clone(),
                    reason: format!(
                        "snapshot file {} does not exist; bytes must be durable before their pointer is committed",
                        path.display()
                    ),
                });
            }
            Err(error) => return Err(classified_io("read snapshot metadata", &path, error)),
        };
        if file_len < crate::HEADER_LEN as u64 {
            return Err(SaveError::PointerWithoutBytes {
                path: meta.snapshot.path.clone(),
                reason: format!(
                    "snapshot file {} is {file_len} bytes, shorter than the {}-byte container header, so it cannot hold the payload the pointer describes",
                    path.display(),
                    crate::HEADER_LEN
                ),
            });
        }

        let snapshot = match crate::snapshot::read_snapshot(&path) {
            Ok(snapshot) => snapshot,
            // "Could not look" is a different verdict from "looked, and the bytes are wrong":
            // an OS failure says nothing about whether the pointer matches.
            Err(SnapshotError::Io(failure)) => {
                let reason = failure.to_string();
                if failure.is_retryable() {
                    return Err(SaveError::Transient {
                        path: meta.snapshot.path.clone(),
                        reason,
                    });
                }
                return Err(SaveError::Io {
                    path: meta.snapshot.path.clone(),
                    reason,
                });
            }
            Err(error) => {
                return Err(SaveError::PointerWithoutBytes {
                    path: meta.snapshot.path.clone(),
                    reason: format!(
                        "snapshot file {} cannot be read back as the bytes this pointer describes: {error}",
                        path.display()
                    ),
                });
            }
        };

        let found_len = snapshot.header().payload_len;
        if found_len != meta.snapshot.payload_len {
            return Err(SaveError::PointerWithoutBytes {
                path: meta.snapshot.path.clone(),
                reason: format!(
                    "snapshot file {} holds {found_len} payload bytes but the pointer records {}; refusing a pointer that disagrees with its bytes",
                    path.display(),
                    meta.snapshot.payload_len
                ),
            });
        }
        let found_hash = snapshot.content_hash();
        if found_hash != meta.snapshot.payload_hash {
            return Err(SaveError::PointerWithoutBytes {
                path: meta.snapshot.path.clone(),
                reason: format!(
                    "snapshot file {} holds payload {} but the pointer records {}; refusing bytes the pointer does not describe",
                    path.display(),
                    hex_hash(&found_hash),
                    hex_hash(&meta.snapshot.payload_hash)
                ),
            });
        }
        let found_schema = snapshot.schema_version();
        if found_schema != meta.snapshot.schema_version.get() {
            return Err(SaveError::PointerWithoutBytes {
                path: meta.snapshot.path.clone(),
                reason: format!(
                    "snapshot file {} is schema v{found_schema} but the pointer records v{}",
                    path.display(),
                    meta.snapshot.schema_version.get()
                ),
            });
        }
        Ok(())
    }

    /// The single transaction behind [`SaveSink::commit_pointer`].
    ///
    /// `BEGIN IMMEDIATE` takes the write lock before the generation is read, so two writers
    /// cannot both observe `max(generation)` and then insert the same next generation. Any
    /// error below (including the insert itself) rolls the whole transaction back and leaves
    /// the previous generation exactly as it was.
    fn commit_pointer_transaction(&mut self, meta: &SaveMeta) -> Result<(), SaveError> {
        let world_id = meta.world_id;
        let world_key: &[u8] = world_id.as_bytes().as_slice();
        let transaction = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(index_error)?;

        let newest: Option<i64> = transaction
            .query_row(
                "SELECT MAX(generation) FROM saves WHERE world_id = ?1",
                params![world_key],
                |row| row.get(0),
            )
            .map_err(index_error)?;
        let next = match newest {
            Some(newest) => newest
                .checked_add(1)
                .filter(|next| *next > 0)
                .ok_or_else(|| SaveError::Index {
                    reason: format!(
                        "generation counter for world {world_id} is exhausted at {newest}"
                    ),
                })?,
            None => 1,
        };
        let next_u64 = u64::try_from(next).map_err(|_| SaveError::Index {
            reason: format!("save index produced a negative next generation for world {world_id}"),
        })?;
        if meta.generation != 0 && meta.generation != next_u64 {
            return Err(SaveError::Index {
                reason: format!(
                    "stale generation: the save was built for generation {}, but the next generation for world {world_id} is {next_u64}",
                    meta.generation
                ),
            });
        }

        transaction
            .execute(
                "INSERT INTO saves (world_id, generation, tick, revision, schema_version, snapshot_path, payload_hash, payload_len)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    world_key,
                    next,
                    sqlite_i64(meta.tick.get(), "tick")?,
                    sqlite_i64(meta.revision.get(), "revision")?,
                    i64::from(meta.snapshot.schema_version.get()),
                    meta.snapshot.path,
                    meta.snapshot.payload_hash.as_slice(),
                    sqlite_i64(meta.snapshot.payload_len, "payload_len")?,
                ],
            )
            .map_err(index_error)?;

        // Keep the newest `RETAINED_GENERATIONS` rows: this commit plus the two before it.
        let keep_from = next.saturating_sub(RETAINED_GENERATIONS as i64 - 1);
        transaction
            .execute(
                "DELETE FROM saves WHERE world_id = ?1 AND generation < ?2",
                params![world_key, keep_from],
            )
            .map_err(index_error)?;

        transaction.commit().map_err(index_error)
    }
}

/// Which SQLite synchronous level a connection is asked to use.
#[derive(Clone, Copy)]
enum Synchronous {
    Normal,
    Full,
}

impl Synchronous {
    fn pragma(self) -> &'static str {
        match self {
            Self::Normal => "PRAGMA synchronous = NORMAL;",
            Self::Full => "PRAGMA synchronous = FULL;",
        }
    }
}

/// Applies the pragmas `docs/10` §8 requires for the save index.
fn configure(conn: &Connection) -> Result<(), SaveError> {
    // The page size is fixed once the first page exists, and setting it on a reopened
    // database in WAL mode is an error rather than a no-op, so it is only worth setting on a
    // brand-new file (`page_count = 0`). Every index this build creates starts at 8192.
    let page_count: i64 = conn
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .map_err(index_error)?;
    if page_count == 0 {
        conn.execute_batch("PRAGMA page_size = 8192;")
            .map_err(index_error)?;
    }

    // WAL is what lets a reader keep the previous pointer while a commit is in flight, and
    // it is what makes the single-transaction pointer commit atomic against readers.
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .map_err(index_error)?;
    if !journal_mode.eq_ignore_ascii_case("wal") {
        return Err(SaveError::Index {
            reason: format!(
                "save index cannot use WAL journal mode (journal_mode = {journal_mode}); it must live on a local writable volume"
            ),
        });
    }

    conn.execute_batch(
        "PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;
         PRAGMA foreign_keys = ON;
         PRAGMA mmap_size = 268435456;",
    )
    .map_err(index_error)
}

/// Creates the tables and checks the recorded index schema version/checksum.
fn apply_schema(conn: &Connection) -> Result<(), SaveError> {
    let transaction = conn.unchecked_transaction().map_err(index_error)?;
    transaction.execute_batch(SCHEMA_DDL).map_err(index_error)?;

    let recorded: Option<(i64, String)> = transaction
        .query_row(
            "SELECT version, checksum FROM schema_migrations ORDER BY version DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(index_error)?;

    let current = i64::from(INDEX_SCHEMA_VERSION);
    match recorded {
        None => {
            transaction
                .execute(
                    "INSERT INTO schema_migrations (version, checksum) VALUES (?1, ?2)",
                    params![current, schema_checksum()],
                )
                .map_err(index_error)?;
        }
        Some((version, checksum)) => {
            if version > current {
                return Err(SaveError::Index {
                    reason: format!(
                        "save index is at schema v{version}, this build understands up to v{current}; refusing to write a newer index"
                    ),
                });
            }
            if version < current {
                return Err(SaveError::Index {
                    reason: format!(
                        "save index is at schema v{version} but this build requires v{current}; no migration path is implemented yet"
                    ),
                });
            }
            if checksum != schema_checksum() {
                return Err(SaveError::Index {
                    reason: format!(
                        "save index schema v{version} was created with checksum {checksum}, this build expects {}; the layout changed without a schema version bump",
                        schema_checksum()
                    ),
                });
            }
        }
    }

    transaction.commit().map_err(index_error)
}

/// `blake3` of the DDL text, recorded in `schema_migrations`.
fn schema_checksum() -> String {
    blake3::hash(SCHEMA_DDL.as_bytes()).to_hex().to_string()
}

/// The content-addressed, root-relative path a payload is written to.
///
/// Two components: the world directory (hex, human readable) and the `blake3` of the payload.
fn snapshot_relative_path(world_id: WorldId, payload_hash: &[u8; 32]) -> String {
    format!(
        "{}/{}.wcsnap",
        world_id.to_hex(),
        blake3::Hash::from(*payload_hash).to_hex()
    )
}

/// Joins `relative` below `root`, refusing anything that could resolve outside it.
fn resolve_relative(root: &Path, relative: &str) -> Result<PathBuf, SaveError> {
    let mut depth = 0_usize;
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(_) => depth += 1,
            _ => {
                return Err(SaveError::Index {
                    reason: format!(
                        "snapshot path {relative:?} is not a plain relative path; the index must only store paths below the snapshot root"
                    ),
                });
            }
        }
    }
    if depth == 0 {
        return Err(SaveError::Index {
            reason: format!("snapshot path {relative:?} is empty"),
        });
    }
    Ok(root.join(relative))
}

/// Rebuilds a [`SaveMeta`] from one row in the order of [`META_COLUMNS`].
fn row_to_meta(row: &rusqlite::Row<'_>) -> Result<SaveMeta, SaveError> {
    let world_bytes: Vec<u8> = row.get(0).map_err(index_error)?;
    let world_id = world_id_from_bytes(&world_bytes)?;
    let generation = sqlite_u64(row.get(1).map_err(index_error)?, "generation")?;
    let tick = Tick::new(sqlite_u64(row.get(2).map_err(index_error)?, "tick")?);
    let revision = Revision::new(sqlite_u64(row.get(3).map_err(index_error)?, "revision")?);
    let schema_version =
        u32::try_from(row.get::<_, i64>(4).map_err(index_error)?).map_err(|_| {
            SaveError::Index {
                reason: "save index holds a schema_version outside the u32 range".to_owned(),
            }
        })?;
    let path: String = row.get(5).map_err(index_error)?;
    let hash_bytes: Vec<u8> = row.get(6).map_err(index_error)?;
    let payload_hash =
        <[u8; 32]>::try_from(hash_bytes.as_slice()).map_err(|_| SaveError::Index {
            reason: format!(
                "save index holds a {}-byte payload hash instead of 32",
                hash_bytes.len()
            ),
        })?;
    let payload_len = sqlite_u64(row.get(7).map_err(index_error)?, "payload_len")?;
    Ok(SaveMeta {
        world_id,
        tick,
        revision,
        snapshot: SnapshotRef {
            path,
            payload_hash,
            payload_len,
            schema_version: SchemaVersion::new(schema_version),
        },
        generation,
    })
}

fn world_id_from_bytes(bytes: &[u8]) -> Result<WorldId, SaveError> {
    let raw = <[u8; 16]>::try_from(bytes).map_err(|_| SaveError::Index {
        reason: format!(
            "save index holds a {}-byte world_id instead of 16",
            bytes.len()
        ),
    })?;
    Ok(WorldId::from_bytes(raw))
}

fn sqlite_i64(value: u64, field: &str) -> Result<i64, SaveError> {
    i64::try_from(value).map_err(|_| SaveError::Index {
        reason: format!("{field} {value} does not fit in a SQLite INTEGER"),
    })
}

fn sqlite_u64(value: i64, field: &str) -> Result<u64, SaveError> {
    u64::try_from(value).map_err(|_| SaveError::Index {
        reason: format!("save index holds a negative {field} ({value})"),
    })
}

fn ensure_dir(path: &Path) -> Result<(), SaveError> {
    fs::create_dir_all(path).map_err(|error| classified_io("create directory", path, error))
}

/// Makes the rename that installed `path` durable where the platform needs it.
///
/// The container writer has already `flush`ed and `sync_all`ed the file; the directory entry a
/// rename creates is separate metadata that only a directory fsync forces. On Windows `std`
/// cannot open a directory for that (`FILE_FLAG_BACKUP_SEMANTICS` needs `unsafe`, which this
/// crate forbids), so the call is a no-op there and the residual risk is stated in the module
/// documentation.
#[cfg(unix)]
fn sync_parent_dir(path: &Path) -> Result<(), SaveError> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let directory = fs::File::open(parent)
        .map_err(|error| classified_io("open snapshot directory", parent, error))?;
    directory
        .sync_all()
        .map_err(|error| classified_io("fsync snapshot directory", parent, error))
}

#[cfg(not(unix))]
fn sync_parent_dir(_path: &Path) -> Result<(), SaveError> {
    Ok(())
}

/// Classifies an OS failure through [`crate::IoFailure`] so a lock or a sharing violation is
/// never reported as a permanent error (and vice versa).
fn classified_io(operation: &'static str, path: &Path, error: std::io::Error) -> SaveError {
    let failure = crate::IoFailure::new(operation, path, error);
    let path = path.display().to_string();
    let reason = failure.to_string();
    if failure.is_retryable() {
        SaveError::Transient { path, reason }
    } else {
        SaveError::Io { path, reason }
    }
}

fn index_error(error: rusqlite::Error) -> SaveError {
    // A busy or locked database is contention, not corruption: the writer holding the lock can
    // finish, so the same commit may succeed on a retry. Everything else about the index is a
    // structural failure a retry will hit again.
    let retryable = error.sqlite_error_code().is_some_and(|code| {
        matches!(
            code,
            rusqlite::ErrorCode::DatabaseBusy
                | rusqlite::ErrorCode::DatabaseLocked
                | rusqlite::ErrorCode::OperationInterrupted
        )
    });
    let reason = format!("sqlite: {error}");
    if retryable {
        SaveError::Transient {
            path: "save index".to_owned(),
            reason,
        }
    } else {
        SaveError::Index { reason }
    }
}

/// Maps a container failure onto the port error, preserving which case it was.
fn snapshot_error(error: SnapshotError) -> SaveError {
    match error {
        SnapshotError::Io(failure) => {
            let path = failure.path().display().to_string();
            let reason = failure.to_string();
            if failure.is_retryable() {
                SaveError::Transient { path, reason }
            } else {
                SaveError::Io { path, reason }
            }
        }
        SnapshotError::Corrupt { .. } => SaveError::Corrupt {
            reason: error.to_string(),
        },
        SnapshotError::VersionUnsupported {
            found, supported, ..
        } => SaveError::UnsupportedSchema {
            found: u32::try_from(found).unwrap_or(u32::MAX),
            supported: supported
                .iter()
                .copied()
                .max()
                .map_or(0, |max| u32::try_from(max).unwrap_or(u32::MAX)),
        },
        SnapshotError::LengthMismatch { .. } | SnapshotError::CodecMismatch { .. } => {
            SaveError::Corrupt {
                reason: error.to_string(),
            }
        }
    }
}

fn hex_hash(hash: &[u8; 32]) -> String {
    blake3::Hash::from(*hash).to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use rusqlite::Connection;
    use world_domain::WorldId;

    use super::{
        INDEX_SCHEMA_VERSION, SqliteSaveSink, resolve_relative, schema_checksum,
        snapshot_relative_path, sqlite_i64, sqlite_u64,
    };
    use crate::error::{Field, IoFailure, SnapshotError};
    use crate::saves::SaveError;

    #[test]
    fn relative_paths_are_accepted_and_escapes_are_refused() {
        let root = Path::new("world");
        assert_eq!(
            resolve_relative(root, "snapshots/ab/file.wcsnap").unwrap(),
            root.join("snapshots/ab/file.wcsnap")
        );

        // Absolute, drive-prefixed, parent-relative, current-directory and empty paths all
        // try to leave the root, and every one of them is an index bug, not a read.
        for bad in [
            "C:/windows/evil.wcsnap",
            "/absolute/file.wcsnap",
            "snapshots/../../escape.wcsnap",
            "./file.wcsnap",
            "",
        ] {
            let error = resolve_relative(root, bad).unwrap_err();
            assert!(
                matches!(error, SaveError::Index { .. }),
                "{bad:?} must be refused, got {error:?}"
            );
        }
    }

    #[test]
    fn snapshot_paths_are_content_addressed_and_relative() {
        let world = WorldId::from_bytes([0x2a; 16]);
        let hash = [0x5c; 32];
        let relative = snapshot_relative_path(world, &hash);
        assert!(relative.ends_with(".wcsnap"));
        assert_eq!(
            relative,
            "2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a/5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c.wcsnap"
        );
        assert!(!Path::new(&relative).is_absolute());
        // Same payload, same path: retrying a write after a crash cannot fork the file.
        assert_eq!(relative, snapshot_relative_path(world, &hash));
    }

    #[test]
    fn container_failures_keep_their_case_when_mapped() {
        let io = SnapshotError::Io(IoFailure::new(
            "read",
            Path::new("world/snapshots/x.wcsnap"),
            std::io::Error::new(std::io::ErrorKind::NotFound, "missing"),
        ));
        match super::snapshot_error(io) {
            SaveError::Io { path, reason } => {
                assert!(path.contains("x.wcsnap"), "path = {path}");
                assert!(reason.contains("missing"), "reason = {reason}");
            }
            other => panic!("expected SaveError::Io, got {other:?}"),
        }

        let corrupt = SnapshotError::Corrupt {
            field: Field::PayloadHash,
            detail: "hash mismatch".to_owned(),
        };
        assert!(matches!(
            super::snapshot_error(corrupt),
            SaveError::Corrupt { .. }
        ));

        let unsupported = SnapshotError::VersionUnsupported {
            field: Field::SchemaVersion,
            found: 9,
            supported: vec![1],
        };
        match super::snapshot_error(unsupported) {
            SaveError::UnsupportedSchema { found, supported } => {
                assert_eq!((found, supported), (9, 1));
            }
            other => panic!("expected SaveError::UnsupportedSchema, got {other:?}"),
        }
    }

    #[test]
    fn transient_failures_are_classified_as_retryable_but_structural_ones_are_not() {
        // A sharing violation or an interrupted read says nothing about whether the bytes are
        // right, so it must not be reported as a permanent verdict on the snapshot.
        let interrupted = SnapshotError::Io(IoFailure::new(
            "read",
            Path::new("world/snapshots/x.wcsnap"),
            std::io::Error::new(std::io::ErrorKind::Interrupted, "interrupted"),
        ));
        match super::snapshot_error(interrupted) {
            SaveError::Transient { path, reason } => {
                assert!(path.contains("x.wcsnap"), "path = {path}");
                assert!(reason.contains("interrupted"), "reason = {reason}");
            }
            other => panic!("an interrupted read must be retryable, got {other:?}"),
        }

        // The same goes for index contention: a busy writer can finish.
        let busy = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code: rusqlite::ErrorCode::DatabaseBusy,
                extended_code: 5,
            },
            Some("database is locked".to_owned()),
        );
        match super::index_error(busy) {
            SaveError::Transient { path, .. } => assert_eq!(path, "save index"),
            other => panic!("a busy index must be retryable, got {other:?}"),
        }

        // Corruption of the index itself is not contention: it stays terminal.
        let structural = super::index_error(rusqlite::Error::InvalidQuery);
        assert!(matches!(structural, SaveError::Index { .. }));
        assert!(!structural.is_retryable());
    }

    #[test]
    fn integer_columns_refuse_values_sqlite_cannot_hold() {
        assert_eq!(sqlite_i64(0, "tick").unwrap(), 0);
        assert_eq!(
            sqlite_i64(u64::from(u32::MAX), "tick").unwrap(),
            4_294_967_295
        );
        assert!(sqlite_i64(u64::MAX, "tick").is_err());
        assert_eq!(sqlite_u64(7, "tick").unwrap(), 7);
        assert!(sqlite_u64(-1, "tick").is_err());
    }

    #[test]
    fn schema_checksum_is_a_stable_blake3_hex_digest() {
        let checksum = schema_checksum();
        assert_eq!(checksum.len(), 64);
        assert!(checksum.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(checksum, schema_checksum());
    }

    #[test]
    fn an_index_from_another_build_is_refused_at_open() {
        let root =
            std::env::temp_dir().join(format!("world-store-index-mismatch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let snapshots = root.join("snapshots");
        let db = root.join("world.sqlite");
        drop(SqliteSaveSink::open(&db, &snapshots).expect("create the index"));

        // A build with a newer layout records a higher version: refuse instead of writing
        // rows the other build cannot read.
        {
            let conn = Connection::open(&db).expect("raw connection");
            conn.execute(
                "UPDATE schema_migrations SET version = ?1",
                [i64::from(INDEX_SCHEMA_VERSION) + 1],
            )
            .expect("bump the recorded version");
        }
        let error = SqliteSaveSink::open(&db, &snapshots).expect_err("newer index version");
        assert!(
            matches!(error, SaveError::Index { .. }),
            "a newer index version must be refused, got {error:?}"
        );

        // Same version, different layout text: the checksum catches it.
        {
            let conn = Connection::open(&db).expect("raw connection");
            conn.execute(
                "UPDATE schema_migrations SET version = ?1, checksum = 'not-the-ddl'",
                [i64::from(INDEX_SCHEMA_VERSION)],
            )
            .expect("corrupt the checksum");
        }
        let error = SqliteSaveSink::open(&db, &snapshots).expect_err("wrong checksum");
        assert!(
            matches!(error, SaveError::Index { .. }),
            "a mismatched schema checksum must be refused, got {error:?}"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
