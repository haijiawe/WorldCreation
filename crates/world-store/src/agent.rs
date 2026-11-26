//! Durable storage for the agent runtime's approval queue (`<app_data>/agent/agent.sqlite`).
//!
//! # What this module is, and what it is not
//!
//! This module writes rows and reads them back. It decides nothing: there is no `approve` or
//! `deny` here, no state machine and no clock. Those live in
//! `agent_runtime::ApprovalQueue`, where they are already tested. A store that could move a row
//! from `pending` to `approved` on its own would be a second, unaudited way to grant a tool call,
//! which is exactly the property `jobs/JOB-0039-agent-runtime-wiring` exists to protect.
//!
//! # Why the owner is `world-store` and not `agent-runtime`
//!
//! `docs/dependency-rules.json` gives the runtime `io_free: true` and no driver at all, and
//! `app-api` is explicitly forbidden `rusqlite`. SQLite therefore may only be opened by this
//! crate, so this is where the handle lives (see [`crate::layout::AGENT_DB_FILE`]).
//!
//! The consequence worth stating plainly: because [`agent_runtime::ApprovalQueue`] keeps its
//! fields private and offers no row-injection constructor, a queue cannot be *loaded* from here.
//! It has to be *replayed* through the same public operations the host called the first time
//! (submit, then decide). That is deliberate — a persisted row cannot become an approval the
//! runtime never saw granted, because restoring state means re-running the real transition.
//!
//! # Schema discipline
//!
//! Same rule as the save index ([`crate::saves::sqlite`]): `schema_migrations` records
//! `AGENT_SCHEMA_VERSION` together with a `blake3` checksum of the DDL text, and a database whose
//! recorded version or checksum disagrees with this build is refused at open time instead of
//! being written to. A database that already holds tables this crate does not own is refused
//! too, so a foreign file is never silently adopted and never silently replaced.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::layout::AgentPaths;
use crate::saves::SaveError;

/// Schema version recorded in `schema_migrations` for the layout below.
pub const AGENT_SCHEMA_VERSION: u32 = 1;

/// The states a stored approval row may carry.
///
/// Mirrors `agent_runtime::ApprovalRequestState::as_str` exactly. The literal is repeated rather
/// than imported because `world-store` must not depend on `agent-runtime` (the edge runs
/// `app-api` → both), and because the database has to refuse a state it does not know even when
/// the caller is something other than this build.
pub const AGENT_APPROVAL_STATES: [&str; 4] = ["pending", "approved", "denied", "expired"];

/// The scopes a stored approval row may carry, mirroring `agent_runtime::ApprovalScope`.
pub const AGENT_APPROVAL_SCOPES: [&str; 2] = ["one_shot", "repeating"];

/// The approval table plus the migration ledger the rest of this crate already uses.
///
/// The `CHECK`s are the invariants a row must satisfy to *be* an approval row, so a caller that
/// gets one of them wrong is refused by the database rather than only by Rust. The two paired
/// checks say the same thing from both sides: a row is open exactly while its `decided_at` is
/// null, and only a denied row carries a denial code.
const SCHEMA_DDL: &str = "CREATE TABLE IF NOT EXISTS agent_approvals (
    id           INTEGER PRIMARY KEY CHECK (id >= 0),
    tool         TEXT    NOT NULL CHECK (length(tool) > 0),
    scope        TEXT    NOT NULL CHECK (scope IN ('one_shot', 'repeating')),
    granted_at   INTEGER NOT NULL CHECK (granted_at >= 0),
    expires_at   INTEGER NOT NULL CHECK (expires_at > granted_at),
    requested_at INTEGER NOT NULL CHECK (requested_at >= 0),
    note         TEXT    NOT NULL,
    state        TEXT    NOT NULL CHECK (state IN ('pending', 'approved', 'denied', 'expired')),
    decided_at   INTEGER CHECK (decided_at IS NULL OR decided_at >= 0),
    denial       TEXT,
    CHECK ((state = 'pending') = (decided_at IS NULL)),
    CHECK (denial IS NULL OR state = 'denied')
);

CREATE TABLE IF NOT EXISTS schema_migrations (
    version    INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    checksum   TEXT NOT NULL
);
";

/// Column order every reader below relies on.
const ROW_COLUMNS: &str =
    "id, tool, scope, granted_at, expires_at, requested_at, note, state, decided_at, denial";

/// One approval request exactly as it is stored.
///
/// Field-for-field the wire shape of `app_api::ApprovalRequestDto`, minus the parts the queue
/// derives (`total`, `pending`, `audit_total`): those are computed from the rows, never stored,
/// so a counter cannot drift away from the rows it counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentApprovalRow {
    /// Queue id, allocated by the runtime's queue (which numbers the first request `0`).
    pub id: u64,
    /// The tool the approval would permit.
    pub tool: String,
    /// `one_shot` or `repeating` (`agent_runtime::ApprovalScope::as_str`).
    pub scope: String,
    /// First tick the approval covers.
    pub granted_at: u64,
    /// First tick it no longer covers (half-open window).
    pub expires_at: u64,
    /// Tick the request was submitted at.
    pub requested_at: u64,
    /// The operator-facing note the request was submitted with.
    pub note: String,
    /// `pending`, `approved`, `denied` or `expired`.
    pub state: String,
    /// When it stopped being pending; `None` while pending.
    pub decided_at: Option<u64>,
    /// The denial code, present exactly when the state is `denied`.
    pub denial: Option<String>,
}

impl AgentApprovalRow {
    /// Checks the invariants the DDL also enforces, with messages a caller can act on.
    ///
    /// # Errors
    ///
    /// [`SaveError::Corrupt`] when a field is outside the vocabulary the column allows.
    pub fn validate(&self) -> Result<(), SaveError> {
        // The queue numbers requests from zero: `agent_runtime::ApprovalQueue::new` starts
        // `next_id` at 0 and hands that id to the first submission, so zero is a valid id and
        // only a negative one (which the DDL refuses) can be wrong.
        if self.tool.trim().is_empty() {
            return Err(corrupt("agent approval tool must not be empty"));
        }
        if !AGENT_APPROVAL_SCOPES.contains(&self.scope.as_str()) {
            return Err(corrupt(format!(
                "agent approval scope {:?} is not one of {AGENT_APPROVAL_SCOPES:?}",
                self.scope
            )));
        }
        if !AGENT_APPROVAL_STATES.contains(&self.state.as_str()) {
            return Err(corrupt(format!(
                "agent approval state {:?} is not one of {AGENT_APPROVAL_STATES:?}",
                self.state
            )));
        }
        if self.expires_at <= self.granted_at {
            return Err(corrupt(format!(
                "agent approval window {granted_at}..{expires_at} is empty",
                granted_at = self.granted_at,
                expires_at = self.expires_at
            )));
        }
        if (self.state == "pending") == self.decided_at.is_some() {
            return Err(corrupt(format!(
                "agent approval {id} is {state} but decided_at is {decided_at:?}",
                id = self.id,
                state = self.state,
                decided_at = self.decided_at
            )));
        }
        if self.denial.is_some() != (self.state == "denied") {
            return Err(corrupt(format!(
                "agent approval {id} is {state} but denial is {denial:?}",
                id = self.id,
                state = self.state,
                denial = self.denial
            )));
        }
        Ok(())
    }
}

/// The approval queue's database.
pub struct AgentStore {
    conn: Connection,
    path: Option<PathBuf>,
}

impl std::fmt::Debug for AgentStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl AgentStore {
    /// Opens (or creates) the agent database at `db_path` and applies the schema.
    ///
    /// The parent directory is created when missing. An existing file is opened and its recorded
    /// schema version and checksum are verified; a file that already holds tables this crate does
    /// not own is refused.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the file is not a database, belongs to another schema, or cannot
    /// be configured; [`SaveError::Io`] when the parent directory cannot be created.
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

    /// Opens the database that belongs to `paths` (`<app_data>/agent/agent.sqlite`).
    ///
    /// # Errors
    ///
    /// As [`AgentStore::open`].
    pub fn open_for(paths: &AgentPaths) -> Result<Self, SaveError> {
        Self::open(&paths.database())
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

    /// The schema version recorded in the database.
    #[must_use]
    pub const fn schema_version(&self) -> u32 {
        AGENT_SCHEMA_VERSION
    }

    /// Writes one row, replacing any row with the same id.
    ///
    /// Replacing is the honest operation for this table: the runtime's queue owns the id, and a
    /// decision mutates the row the queue already handed out. Refusing the second write would
    /// make "record the decision" fail exactly when a decision has been taken.
    ///
    /// # Errors
    ///
    /// [`SaveError::Corrupt`] when the row breaks the table's invariants;
    /// [`SaveError::Index`] when the write itself fails.
    pub fn save(&self, row: &AgentApprovalRow) -> Result<(), SaveError> {
        row.validate()?;
        let written = self
            .conn
            .execute(
                "INSERT OR REPLACE INTO agent_approvals
                 (id, tool, scope, granted_at, expires_at, requested_at, note, state, decided_at, denial)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    sql_u64(row.id),
                    row.tool,
                    row.scope,
                    sql_u64(row.granted_at),
                    sql_u64(row.expires_at),
                    sql_u64(row.requested_at),
                    row.note,
                    row.state,
                    row.decided_at.map(sql_u64),
                    row.denial,
                ],
            )
            .map_err(index_error)?;
        if written == 1 {
            Ok(())
        } else {
            Err(SaveError::Index {
                reason: format!("one agent approval write reported {written} rows"),
            })
        }
    }

    /// Every stored row, in queue-id order.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the query fails; [`SaveError::Corrupt`] when a column holds a
    /// value that is not a valid row.
    pub fn rows(&self) -> Result<Vec<AgentApprovalRow>, SaveError> {
        let mut statement = self
            .conn
            .prepare(&format!(
                "SELECT {ROW_COLUMNS} FROM agent_approvals ORDER BY id ASC"
            ))
            .map_err(index_error)?;
        let raw = statement
            .query_map([], raw_row)
            .map_err(index_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(index_error)?;
        raw.into_iter().map(RawRow::into_row).collect()
    }

    /// One stored row, when it exists.
    ///
    /// # Errors
    ///
    /// As [`AgentStore::rows`].
    pub fn row(&self, id: u64) -> Result<Option<AgentApprovalRow>, SaveError> {
        let raw: Option<RawRow> = self
            .conn
            .query_row(
                &format!("SELECT {ROW_COLUMNS} FROM agent_approvals WHERE id = ?1"),
                params![sql_u64(id)],
                raw_row,
            )
            .optional()
            .map_err(index_error)?;
        raw.map(RawRow::into_row).transpose()
    }

    /// How many rows are stored.
    ///
    /// # Errors
    ///
    /// [`SaveError::Index`] when the query fails.
    pub fn count(&self) -> Result<u64, SaveError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM agent_approvals", [], |row| row.get(0))
            .map_err(index_error)?;
        u64::try_from(count).map_err(|_| corrupt(format!("agent approval count is {count}")))
    }
}

/// A row exactly as the driver hands it over, before the `u64` conversion.
struct RawRow {
    id: i64,
    tool: String,
    scope: String,
    granted_at: i64,
    expires_at: i64,
    requested_at: i64,
    note: String,
    state: String,
    decided_at: Option<i64>,
    denial: Option<String>,
}

impl RawRow {
    fn into_row(self) -> Result<AgentApprovalRow, SaveError> {
        Ok(AgentApprovalRow {
            id: out_u64(self.id, "id")?,
            tool: self.tool,
            scope: self.scope,
            granted_at: out_u64(self.granted_at, "granted_at")?,
            expires_at: out_u64(self.expires_at, "expires_at")?,
            requested_at: out_u64(self.requested_at, "requested_at")?,
            note: self.note,
            state: self.state,
            decided_at: self
                .decided_at
                .map(|value| out_u64(value, "decided_at"))
                .transpose()?,
            denial: self.denial,
        })
    }
}

/// Reads the [`ROW_COLUMNS`] shape.
fn raw_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawRow> {
    Ok(RawRow {
        id: row.get(0)?,
        tool: row.get(1)?,
        scope: row.get(2)?,
        granted_at: row.get(3)?,
        expires_at: row.get(4)?,
        requested_at: row.get(5)?,
        note: row.get(6)?,
        state: row.get(7)?,
        decided_at: row.get(8)?,
        denial: row.get(9)?,
    })
}

/// Applies the pragmas an on-disk agent database needs.
fn configure(conn: &Connection, on_disk: bool) -> Result<(), SaveError> {
    // The page size is fixed by the first page, and setting it on a reopened database in WAL
    // mode is an error rather than a no-op, so it is only worth setting on a brand-new file.
    let page_count: i64 = conn
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .map_err(index_error)?;
    if page_count == 0 {
        conn.execute_batch("PRAGMA page_size = 8192;")
            .map_err(index_error)?;
    }
    conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON;")
        .map_err(index_error)?;
    if on_disk {
        // Same reasoning as the save index (`docs/10` §8): one writer, occasional readers, and a
        // crash must not lose a decision that was already reported as written.
        conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        })
        .map_err(index_error)?;
        conn.execute_batch("PRAGMA synchronous = NORMAL;")
            .map_err(index_error)?;
    }
    Ok(())
}

/// Creates the tables and checks the recorded schema version/checksum.
///
/// A database that already contains tables this crate does not own is refused before anything is
/// created: the alternative is adopting a foreign file, applying `IF NOT EXISTS` over somebody
/// else's tables and then reporting the result as an agent database.
fn apply_schema(conn: &Connection) -> Result<(), SaveError> {
    let existing = user_tables(conn)?;
    if !existing.is_empty() && !existing.iter().any(|name| name == "schema_migrations") {
        return Err(SaveError::Index {
            reason: format!(
                "file already holds tables this build does not own ({existing:?}); refusing to treat it as an agent database"
            ),
        });
    }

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

    let current = i64::from(AGENT_SCHEMA_VERSION);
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
                        "agent database is at schema v{version}, this build understands up to v{current}; refusing to write a newer database"
                    ),
                });
            }
            if version < current {
                return Err(SaveError::Index {
                    reason: format!(
                        "agent database is at schema v{version} but this build requires v{current}; no migration path is implemented yet"
                    ),
                });
            }
            if checksum != schema_checksum() {
                return Err(SaveError::Index {
                    reason: format!(
                        "agent database schema v{version} was created with checksum {checksum}, this build expects {}; the layout changed without a schema version bump",
                        schema_checksum()
                    ),
                });
            }
        }
    }

    transaction.commit().map_err(index_error)
}

/// The names of the non-SQLite tables the file already holds.
fn user_tables(conn: &Connection) -> Result<Vec<String>, SaveError> {
    let mut statement = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .map_err(index_error)?;
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(index_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(index_error)
}

/// `blake3` of the DDL text, recorded in `schema_migrations`.
fn schema_checksum() -> String {
    blake3::hash(SCHEMA_DDL.as_bytes()).to_hex().to_string()
}

/// Stores a counter column as `i64`, saturating above `i64::MAX` (same reasoning as the save
/// index: `rusqlite` implements `ToSql` for `i64` only, and a tick beyond `i64::MAX` is not a
/// world this build can represent).
fn sql_u64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Converts a stored integer back to `u64`, refusing a negative value instead of wrapping it.
fn out_u64(value: i64, field: &str) -> Result<u64, SaveError> {
    u64::try_from(value)
        .map_err(|_| corrupt(format!("agent approval {field} is negative ({value})")))
}

/// A corrupt-row error.
fn corrupt(reason: impl Into<String>) -> SaveError {
    SaveError::Corrupt {
        reason: reason.into(),
    }
}

/// Maps a driver error the same way the save index does.
fn index_error(error: rusqlite::Error) -> SaveError {
    SaveError::Index {
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Distinguishes scratch directories created within one process; see the same helper in
    /// [`crate::narrative`] for why a clock is not used.
    static SCRATCH_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    use std::sync::atomic::Ordering;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "world-store-agent-{}-{}-{label}",
            std::process::id(),
            SCRATCH_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        dir
    }

    fn pending(id: u64) -> AgentApprovalRow {
        AgentApprovalRow {
            id,
            tool: "spawn_entity".to_string(),
            scope: "one_shot".to_string(),
            granted_at: 5,
            expires_at: 9,
            requested_at: 5,
            note: "one entity, please".to_string(),
            state: "pending".to_string(),
            decided_at: None,
            denial: None,
        }
    }

    #[test]
    fn a_row_round_trips_with_its_state() {
        let store = AgentStore::open_in_memory().expect("open an in-memory store");
        let row = pending(1);
        store.save(&row).expect("write one row");

        assert_eq!(store.rows().expect("read the rows back"), vec![row.clone()]);
        assert_eq!(store.row(1).expect("read one row"), Some(row));
        assert_eq!(store.row(2).expect("a missing row"), None);
        assert_eq!(store.count().expect("count"), 1);
        assert_eq!(store.path(), None);
    }

    #[test]
    fn a_decision_replaces_the_pending_row_instead_of_adding_one() {
        let store = AgentStore::open_in_memory().expect("open an in-memory store");
        store.save(&pending(1)).expect("write the pending row");

        let mut decided = pending(1);
        decided.state = "denied".to_string();
        decided.decided_at = Some(6);
        decided.denial = Some("approval_operator_declined".to_string());
        store.save(&decided).expect("record the decision");

        assert_eq!(store.count().expect("count"), 1, "the id is the key");
        assert_eq!(store.row(1).expect("read it back"), Some(decided));
    }

    #[test]
    fn rows_that_cannot_be_approvals_are_refused_before_the_database_sees_them() {
        let store = AgentStore::open_in_memory().expect("open an in-memory store");

        let mut no_window = pending(1);
        no_window.expires_at = no_window.granted_at;
        let error = store.save(&no_window).expect_err("empty window");
        assert!(error.to_string().contains("empty"), "{error}");
        assert!(!error.is_retryable(), "a bad row does not heal on retry");

        let mut unknown_state = pending(2);
        unknown_state.state = "granted".to_string();
        unknown_state.decided_at = Some(6);
        assert!(store.save(&unknown_state).is_err());

        let mut pending_with_time = pending(3);
        pending_with_time.decided_at = Some(6);
        assert!(
            store.save(&pending_with_time).is_err(),
            "a pending row must not claim it was decided"
        );

        let mut undecided_denial = pending(4);
        undecided_denial.denial = Some("approval_operator_declined".to_string());
        assert!(
            store.save(&undecided_denial).is_err(),
            "only a denied row carries a denial code"
        );

        assert_eq!(store.count().expect("nothing was written"), 0);
    }

    #[test]
    fn an_on_disk_store_survives_reopening() {
        let dir = scratch("reopen");
        let path = dir.join("agent.sqlite");

        {
            let store = AgentStore::open(&path).expect("create the agent database");
            store.save(&pending(1)).expect("write a pending row");
            let mut decided = pending(2);
            decided.state = "approved".to_string();
            decided.decided_at = Some(6);
            store.save(&decided).expect("write a decided row");
            assert_eq!(store.path(), Some(path.as_path()));
        }

        let reopened = AgentStore::open(&path).expect("reopen the agent database");
        let rows = reopened.rows().expect("read the rows back");
        assert_eq!(rows.len(), 2, "both rows must survive the reopen");
        assert_eq!(rows[0], pending(1));
        assert_eq!(rows[1].state, "approved");
        assert_eq!(reopened.schema_version(), AGENT_SCHEMA_VERSION);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_foreign_database_is_refused_rather_than_adopted() {
        let dir = scratch("foreign");
        let path = dir.join("agent.sqlite");
        {
            // Something else's database: real SQLite, tables this build does not own.
            let conn = Connection::open(&path).expect("create a foreign database");
            conn.execute_batch("CREATE TABLE saves (world_id BLOB NOT NULL);")
                .expect("create a foreign table");
        }

        let error = AgentStore::open(&path).expect_err("a foreign database must be refused");
        assert!(
            error.to_string().contains("does not own"),
            "the refusal must say why, got {error}"
        );

        // And it must still be the file it was, not something this build replaced.
        let conn = Connection::open(&path).expect("the foreign file is still a database");
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .expect("query")
            .query_map([], |row| row.get(0))
            .expect("map")
            .collect::<Result<_, _>>()
            .expect("collect");
        assert_eq!(tables, vec!["saves".to_string()]);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_that_is_not_a_database_is_refused() {
        let dir = scratch("garbage");
        let path = dir.join("agent.sqlite");
        std::fs::write(&path, b"this is a text file, not a database\n").expect("write garbage");

        let error = AgentStore::open(&path).expect_err("garbage must be refused");
        assert!(
            error.to_string().contains("not a database") || error.to_string().contains("index"),
            "garbage must be refused with a database error, got {error}"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_database_written_by_a_newer_schema_is_refused() {
        let dir = scratch("newer");
        let path = dir.join("agent.sqlite");
        {
            let store = AgentStore::open(&path).expect("create the agent database");
            store.save(&pending(1)).expect("write a row");
            store
                .conn
                .execute(
                    "UPDATE schema_migrations SET version = ?1",
                    params![i64::from(AGENT_SCHEMA_VERSION) + 1],
                )
                .expect("bump the recorded version");
        }

        let error = AgentStore::open(&path).expect_err("a newer schema must be refused");
        assert!(error.to_string().contains("refusing to write"), "{error}");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_schema_checksum_is_a_stable_blake3_hex_digest() {
        let checksum = schema_checksum();
        assert_eq!(checksum.len(), 64);
        assert!(checksum.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(checksum, schema_checksum());
    }

    #[test]
    fn the_database_lives_where_the_layout_says() {
        let dir = scratch("layout");
        let paths = AgentPaths::under_data_dir(&dir);
        let store = AgentStore::open_for(&paths).expect("open through the layout");
        assert_eq!(store.path(), Some(paths.database().as_path()));
        std::fs::remove_dir_all(&dir).ok();
    }
}
