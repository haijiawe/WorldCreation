//! Side-channel storage for model-authored prose.
//!
//! # Why this is not in `WorldState`
//!
//! `state_hash` is `blake3(postcard(WorldState))` (`docs/04` S1, `jobs/JOB-0009` §5). Free
//! text produced by a model is not a function of the seed: two runs of the same world with
//! the same seed would hash differently the moment prose entered the state, and replay
//! verification would collapse. So narrative text is stored here instead — in its own
//! database file, keyed `(world_id, tick, sequence)`, with a `blake3` hash of the text.
//!
//! Three consequences, all deliberate:
//!
//! - **Additive only.** This module adds a file and a table. It does not touch the snapshot
//!   container ([`crate::snapshot`]), the save index ([`crate::saves`]) or any codec, so
//!   `SUPPORTED_SCHEMA_VERSIONS` and `SchemaVersion` are unchanged and an old world keeps
//!   loading byte for byte.
//! - **Never read by the simulation.** Nothing in the tick path opens this file; the only
//!   caller is the application layer, outside the tick (`docs/05` §4.6).
//! - **Refuses twice.** The primary key is `(world_id, tick, sequence)` and there is a
//!   second unique key on `(world_id, proposal_id)`, so both "the same slot was written
//!   twice" and "the same accepted proposal was narrated twice" are refused by the store
//!   rather than by the caller remembering to check.
//!
//! # Why a separate file and not a table beside `saves`
//!
//! The save index is a durability protocol with a schema checksum; adding a table to it
//! would mean describing prose in the same migration story as the save pointer. A separate
//! `narrative.sqlite` in the same world directory keeps the two lifecycles apart: losing the
//! side channel loses prose, never a save, and a world restored from a snapshot imports no
//! text at all.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use world_domain::{Tick, WorldId};

use crate::layout::WorldPaths;
use crate::saves::SaveError;

/// Schema version of the side-channel table.
///
/// Independent of [`crate::SUPPORTED_SCHEMA_VERSIONS`] on purpose: the snapshot payload
/// schema describes `WorldState`, and prose never enters `WorldState`, so the two version
/// numbers must never be read as one.
pub const NARRATIVE_SCHEMA_VERSION: u64 = 1;

/// The side-channel table.
///
/// `text_hash` is `blake3(text)`, so a row can be verified without the model, and a later
/// reader can tell prose that was rewritten by hand from prose that came back from a model.
const SCHEMA_DDL: &str = "CREATE TABLE IF NOT EXISTS narrative (
    world_id    BLOB    NOT NULL CHECK (length(world_id) = 16),
    tick        INTEGER NOT NULL CHECK (tick >= 0),
    sequence    INTEGER NOT NULL CHECK (sequence >= 0),
    proposal_id TEXT    NOT NULL CHECK (length(proposal_id) > 0),
    subject     TEXT    NOT NULL,
    kind        TEXT    NOT NULL,
    text        TEXT    NOT NULL CHECK (length(text) > 0),
    text_hash   BLOB    NOT NULL CHECK (length(text_hash) = 32),
    PRIMARY KEY (world_id, tick, sequence),
    UNIQUE (world_id, proposal_id)
);
";

/// Column order every reader below relies on.
const ROW_COLUMNS: &str = "world_id, tick, sequence, proposal_id, subject, kind, text, text_hash";

/// One stored piece of prose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NarrativeRow {
    /// The world the prose belongs to.
    pub world_id: WorldId,
    /// The tick the situation was observed at, i.e. the accepted proposal's `base_tick`.
    pub tick: Tick,
    /// Position within that tick, counting from zero per tick.
    pub sequence: u64,
    /// The proposal whose acceptance justified this text.
    pub proposal_id: String,
    /// The subject the prose is about, hex-encoded.
    pub subject: String,
    /// The proposal kind, so a future kind can narrate into the same table.
    pub kind: String,
    /// The prose itself.
    pub text: String,
    /// `blake3(text.as_bytes())`.
    pub text_hash: [u8; 32],
}

impl NarrativeRow {
    /// Builds a row for `text`, hashing it.
    #[must_use]
    pub fn new(
        world_id: WorldId,
        tick: Tick,
        sequence: u64,
        proposal_id: impl Into<String>,
        subject: impl Into<String>,
        kind: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        let text = text.into();
        let text_hash = *blake3::hash(text.as_bytes()).as_bytes();
        Self {
            world_id,
            tick,
            sequence,
            proposal_id: proposal_id.into(),
            subject: subject.into(),
            kind: kind.into(),
            text,
            text_hash,
        }
    }

    /// `true` when the stored hash matches the stored text.
    #[must_use]
    pub fn is_intact(&self) -> bool {
        *blake3::hash(self.text.as_bytes()).as_bytes() == self.text_hash
    }
}

/// Everything that can go wrong in the side channel.
#[derive(Debug, thiserror::Error)]
pub enum NarrativeError {
    /// A row already exists for this `(world_id, tick, sequence)` or this `(world_id,
    /// proposal_id)`.
    ///
    /// One variant for both keys because the remedy is the same: the text was already
    /// attached where it belongs, and a second row would duplicate it.
    #[error(
        "narrative already stored for world {world_id:?} at tick {tick:?} slot {sequence} (proposal {proposal_id})"
    )]
    Duplicate {
        /// The world involved.
        world_id: WorldId,
        /// The tick of the refused row.
        tick: Tick,
        /// The sequence of the refused row.
        sequence: u64,
        /// The proposal that was already narrated.
        proposal_id: String,
    },
    /// The database itself failed.
    #[error(transparent)]
    Store(#[from] SaveError),
}

impl NarrativeError {
    /// A stable, greppable code for logs, counters and error assertions.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Duplicate { .. } => "DUPLICATE_NARRATIVE",
            Self::Store(_) => "NARRATIVE_STORE_UNAVAILABLE",
        }
    }
}

/// A SQLite table of model-authored prose, one database per world directory.
pub struct NarrativeStore {
    conn: Connection,
    path: Option<PathBuf>,
}

impl std::fmt::Debug for NarrativeStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NarrativeStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl NarrativeStore {
    /// Opens (or creates) the side channel at `db_path` and applies the schema.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the database cannot be opened or configured;
    /// [`SaveError::Io`] when the parent directory cannot be created.
    pub fn open(db_path: &Path) -> Result<Self, SaveError> {
        if let Some(parent) = db_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|source| SaveError::Io {
                path: db_path.display().to_string(),
                reason: source.to_string(),
            })?;
        }
        let conn = Connection::open(db_path).map_err(index_error)?;
        configure(&conn, true)?;
        apply_schema(&conn)?;
        Ok(Self {
            conn,
            path: Some(db_path.to_path_buf()),
        })
    }

    /// Opens the side channel that belongs to `paths` (`<world_dir>/narrative.sqlite`).
    ///
    /// # Errors
    ///
    /// As [`NarrativeStore::open`].
    pub fn open_for(paths: &WorldPaths) -> Result<Self, SaveError> {
        Self::open(&paths.narratives())
    }

    /// An in-memory store, for tests that only care about the table's behaviour.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the schema cannot be applied.
    pub fn open_in_memory() -> Result<Self, SaveError> {
        let conn = Connection::open_in_memory().map_err(index_error)?;
        configure(&conn, false)?;
        apply_schema(&conn)?;
        Ok(Self { conn, path: None })
    }

    /// Where this store lives, when it is on disk.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Stores one row, refusing a slot or a proposal that already has text.
    ///
    /// # Errors
    ///
    /// [`NarrativeError::Duplicate`] when either unique key is already taken;
    /// [`NarrativeError::Store`] when the write fails.
    pub fn append(&mut self, row: &NarrativeRow) -> Result<(), NarrativeError> {
        let written = self.conn.execute(
            "INSERT INTO narrative (world_id, tick, sequence, proposal_id, subject, kind, text, text_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                row.world_id.as_bytes().as_slice(),
                sql_u64(row.tick.get()),
                sql_u64(row.sequence),
                row.proposal_id,
                row.subject,
                row.kind,
                row.text,
                row.text_hash.as_slice(),
            ],
        );
        match written {
            Ok(1) => Ok(()),
            Ok(other) => Err(NarrativeError::Store(SaveError::Index {
                reason: format!("one narrative insert reported {other} rows"),
            })),
            Err(error) if is_unique_violation(&error) => Err(NarrativeError::Duplicate {
                world_id: row.world_id,
                tick: row.tick,
                sequence: row.sequence,
                proposal_id: row.proposal_id.clone(),
            }),
            Err(error) => Err(NarrativeError::Store(index_error(error))),
        }
    }

    /// The next free sequence for `(world, tick)`, i.e. `max(sequence) + 1`.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the query fails.
    pub fn next_sequence(&self, world_id: WorldId, tick: Tick) -> Result<u64, SaveError> {
        let next: Option<i64> = self
            .conn
            .query_row(
                "SELECT MAX(sequence) FROM narrative WHERE world_id = ?1 AND tick = ?2",
                params![world_id.as_bytes().as_slice(), sql_u64(tick.get())],
                |row| row.get(0),
            )
            .map_err(index_error)?;
        Ok(next.map_or(0, |value| {
            u64::try_from(value).unwrap_or(0).saturating_add(1)
        }))
    }

    /// Every row stored for one tick, in sequence order.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the query or a row decode fails.
    pub fn rows_for_tick(
        &self,
        world_id: WorldId,
        tick: Tick,
    ) -> Result<Vec<NarrativeRow>, SaveError> {
        self.query(
            &format!("SELECT {ROW_COLUMNS} FROM narrative WHERE world_id = ?1 AND tick = ?2 ORDER BY sequence ASC"),
            params![world_id.as_bytes().as_slice(), sql_u64(tick.get())],
        )
    }

    /// Every row stored for one world, in `(tick, sequence)` order.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the query or a row decode fails.
    pub fn rows_for_world(&self, world_id: WorldId) -> Result<Vec<NarrativeRow>, SaveError> {
        self.query(
            &format!("SELECT {ROW_COLUMNS} FROM narrative WHERE world_id = ?1 ORDER BY tick ASC, sequence ASC"),
            params![world_id.as_bytes().as_slice()],
        )
    }

    /// How many rows one world has.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the query fails.
    pub fn count(&self, world_id: WorldId) -> Result<u64, SaveError> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM narrative WHERE world_id = ?1",
                params![world_id.as_bytes().as_slice()],
                |row| row.get(0),
            )
            .map_err(index_error)?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// Has one proposal already been narrated?
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the query fails.
    pub fn contains_proposal(
        &self,
        world_id: WorldId,
        proposal_id: &str,
    ) -> Result<bool, SaveError> {
        let mut statement = self
            .conn
            .prepare("SELECT 1 FROM narrative WHERE world_id = ?1 AND proposal_id = ?2 LIMIT 1")
            .map_err(index_error)?;
        let mut rows = statement
            .query(params![world_id.as_bytes().as_slice(), proposal_id])
            .map_err(index_error)?;
        Ok(rows.next().map_err(index_error)?.is_some())
    }

    /// Runs one row query.
    fn query(
        &self,
        sql: &str,
        parameters: impl rusqlite::Params,
    ) -> Result<Vec<NarrativeRow>, SaveError> {
        let mut statement = self.conn.prepare(sql).map_err(index_error)?;
        let mut rows = statement.query(parameters).map_err(index_error)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(index_error)? {
            out.push(row_to_narrative(row)?);
        }
        Ok(out)
    }
}

/// Decodes one row in [`ROW_COLUMNS`] order.
fn row_to_narrative(row: &rusqlite::Row<'_>) -> Result<NarrativeRow, SaveError> {
    let raw: Vec<u8> = row.get(0).map_err(index_error)?;
    let world_id = WorldId::from_bytes(array_16(&raw, "world_id")?);
    let tick = Tick::new(u64::try_from(row.get::<_, i64>(1).map_err(index_error)?).unwrap_or(0));
    let sequence = u64::try_from(row.get::<_, i64>(2).map_err(index_error)?).unwrap_or(0);
    let proposal_id: String = row.get(3).map_err(index_error)?;
    let subject: String = row.get(4).map_err(index_error)?;
    let kind: String = row.get(5).map_err(index_error)?;
    let text: String = row.get(6).map_err(index_error)?;
    let hash: Vec<u8> = row.get(7).map_err(index_error)?;
    Ok(NarrativeRow {
        world_id,
        tick,
        sequence,
        proposal_id,
        subject,
        kind,
        text,
        text_hash: array_32(&hash, "text_hash")?,
    })
}

/// A 16-byte column.
fn array_16(bytes: &[u8], field: &str) -> Result<[u8; 16], SaveError> {
    bytes.try_into().map_err(|_| SaveError::Corrupt {
        reason: format!("narrative {field} is {} bytes, expected 16", bytes.len()),
    })
}

/// A 32-byte column.
fn array_32(bytes: &[u8], field: &str) -> Result<[u8; 32], SaveError> {
    bytes.try_into().map_err(|_| SaveError::Corrupt {
        reason: format!("narrative {field} is {} bytes, expected 32", bytes.len()),
    })
}

/// Applies the pragmas this table needs; WAL only where it makes sense.
fn configure(conn: &Connection, on_disk: bool) -> Result<(), SaveError> {
    conn.execute_batch("PRAGMA busy_timeout = 5000;")
        .map_err(index_error)?;
    if on_disk {
        // Same reasoning as the save index (`docs/10` §8): one writer, occasional readers,
        // and a crash must not lose a row that was already reported as written.
        conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        })
        .map_err(index_error)?;
        conn.execute_batch("PRAGMA synchronous = NORMAL;")
            .map_err(index_error)?;
    }
    Ok(())
}

/// Creates the table when missing.
fn apply_schema(conn: &Connection) -> Result<(), SaveError> {
    conn.execute_batch(SCHEMA_DDL).map_err(index_error)
}

/// `true` when SQLite refused the row because of a uniqueness constraint.
fn is_unique_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if failure.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

/// Maps a driver error the same way the save index does.
fn index_error(error: rusqlite::Error) -> SaveError {
    SaveError::Index {
        reason: error.to_string(),
    }
}

/// Stores a counter column as `i64`.
///
/// SQLite integers are signed, and `rusqlite` deliberately implements `ToSql` for `i64` rather
/// than `u64` so no value can silently wrap. A tick beyond `i64::MAX` is not a world this build
/// can represent anyway (`Tick` is a `u64` but the clock is a calendar), so saturating is the
/// honest mapping: it keeps the write infallible and can never produce a *smaller* key.
fn sql_u64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Distinguishes scratch directories created within one process.
    ///
    /// A clock would do the same job, but the boundary check forbids reading one here: a test
    /// that names its directory after `SystemTime::now()` is not reproducible, and the crate
    /// lints for that. The process id separates concurrent test binaries, this counter separates
    /// the tests inside one binary.
    static SCRATCH_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    use std::sync::atomic::Ordering;

    fn world() -> WorldId {
        WorldId::from_bytes([0x11; 16])
    }

    fn row(tick: u64, sequence: u64, proposal: &str, text: &str) -> NarrativeRow {
        NarrativeRow::new(
            world(),
            Tick::new(tick),
            sequence,
            proposal,
            "being-1",
            "being_action",
            text,
        )
    }

    #[test]
    fn a_row_round_trips_with_its_hash() {
        let mut store = NarrativeStore::open_in_memory().expect("open an in-memory store");
        let stored = row(7, 0, "proposal-a", "Ayla kneels by the river and drinks.");
        store.append(&stored).expect("append one row");

        let rows = store
            .rows_for_tick(world(), Tick::new(7))
            .expect("read the tick back");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0], stored);
        assert!(rows[0].is_intact(), "the stored hash must match the text");
        assert_eq!(
            rows[0].text_hash,
            *blake3::hash(stored.text.as_bytes()).as_bytes()
        );
        assert_eq!(store.count(world()).expect("count"), 1);
    }

    #[test]
    fn the_same_slot_is_refused() {
        let mut store = NarrativeStore::open_in_memory().expect("open an in-memory store");
        store
            .append(&row(7, 0, "proposal-a", "first"))
            .expect("append one row");

        let error = store
            .append(&row(7, 0, "proposal-b", "second"))
            .expect_err("the same (world, tick, sequence) must be refused");
        assert_eq!(error.code(), "DUPLICATE_NARRATIVE", "{error}");
        assert_eq!(store.count(world()).expect("count"), 1);
    }

    #[test]
    fn the_same_proposal_is_refused_even_in_a_new_slot() {
        let mut store = NarrativeStore::open_in_memory().expect("open an in-memory store");
        store
            .append(&row(7, 0, "proposal-a", "first"))
            .expect("append one row");

        let error = store
            .append(&row(7, 1, "proposal-a", "the same proposal, a second time"))
            .expect_err("one proposal must justify at most one piece of prose");
        assert_eq!(error.code(), "DUPLICATE_NARRATIVE", "{error}");
        assert_eq!(store.count(world()).expect("count"), 1);
        assert!(
            store
                .contains_proposal(world(), "proposal-a")
                .expect("look the proposal up")
        );
    }

    #[test]
    fn sequences_are_per_tick_and_allocated_after_the_highest_one() {
        let mut store = NarrativeStore::open_in_memory().expect("open an in-memory store");
        assert_eq!(
            store
                .next_sequence(world(), Tick::new(7))
                .expect("first slot"),
            0
        );
        store
            .append(&row(7, 0, "proposal-a", "first"))
            .expect("append one row");
        assert_eq!(
            store
                .next_sequence(world(), Tick::new(7))
                .expect("second slot"),
            1
        );
        assert_eq!(
            store
                .next_sequence(world(), Tick::new(8))
                .expect("a new tick starts at zero"),
            0
        );
    }

    #[test]
    fn rows_come_back_per_tick_and_per_world_in_order() {
        let mut store = NarrativeStore::open_in_memory().expect("open an in-memory store");
        store.append(&row(7, 1, "p-7-1", "second")).expect("append");
        store.append(&row(7, 0, "p-7-0", "first")).expect("append");
        store
            .append(&row(8, 0, "p-8-0", "later tick"))
            .expect("append");

        let tick_seven = store
            .rows_for_tick(world(), Tick::new(7))
            .expect("read tick 7");
        let sequences: Vec<u64> = tick_seven.iter().map(|entry| entry.sequence).collect();
        assert_eq!(
            sequences,
            vec![0, 1],
            "rows must come back in sequence order"
        );

        let everything = store.rows_for_world(world()).expect("read the world");
        let keys: Vec<(u64, u64)> = everything
            .iter()
            .map(|entry| (entry.tick.get(), entry.sequence))
            .collect();
        assert_eq!(keys, vec![(7, 0), (7, 1), (8, 0)]);
        assert_eq!(
            store
                .count(WorldId::from_bytes([0x22; 16]))
                .expect("other world"),
            0
        );
    }

    #[test]
    fn an_on_disk_store_survives_reopening() {
        let dir = std::env::temp_dir().join(format!(
            "world-store-narrative-{}-{}",
            std::process::id(),
            SCRATCH_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("narrative.sqlite");

        {
            let mut store = NarrativeStore::open(&path).expect("create the side channel");
            store
                .append(&row(7, 0, "proposal-a", "Ayla rests by the fire."))
                .expect("append one row");
        }

        let reopened = NarrativeStore::open(&path).expect("reopen the side channel");
        let rows = reopened
            .rows_for_world(world())
            .expect("read the world back");
        assert_eq!(rows.len(), 1, "the row must survive a reopen");
        assert_eq!(rows[0].text, "Ayla rests by the fire.");
        assert!(rows[0].is_intact());
        assert_eq!(reopened.path(), Some(path.as_path()));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_layout_file_lives_beside_the_save_index() {
        let paths = WorldPaths::new(std::path::Path::new("data/worlds/abc"));
        assert_eq!(
            paths.narratives(),
            PathBuf::from("data/worlds/abc/narrative.sqlite")
        );
        assert_ne!(paths.narratives(), paths.index());
    }
}
