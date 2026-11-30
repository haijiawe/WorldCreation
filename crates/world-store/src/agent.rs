//! agent runtime 审批队列的持久存储（`<app_data>/agent/agent.sqlite`）。
//!
//! # 本模块是什么，不是什么
//!
//! 本模块只写入行并读回。它不做任何决定：这里没有 `approve` 或
//! `deny`，没有状态机，也没有时钟。那些在
//! `agent_runtime::ApprovalQueue` 中，那里已经对其做了测试。一个能自行把行
//! 从 `pending` 改成 `approved` 的存储，将成为授予工具调用的第二个未经审计的途径，
//! 而这正是 `jobs/JOB-0039-agent-runtime-wiring` 要保护的性质。
//!
//! # 为何所有者是 `world-store` 而不是 `agent-runtime`
//!
//! `docs/dependency-rules.json` 规定运行时 `io_free: true` 且完全没有驱动，而
//! `app-api` 明确禁止使用 `rusqlite`。因此 SQLite 只能由本 crate 打开，
//! 所以句柄放在这里（见 [`crate::layout::AGENT_DB_FILE`]）。
//!
//! 值得明说的后果是：由于 [`agent_runtime::ApprovalQueue`] 将其
//! 字段保持私有且不提供行注入构造函数，队列无法从这里*加载*。
//! 它必须通过宿主首次调用时相同的公开操作来*重放*
//! （先提交，再裁决）。这是刻意的——持久化的行不能变成一个运行时
//! 从未见过被授予的审批，因为恢复状态意味着重新执行真实的转换。
//!
//! # Schema 纪律
//!
//! 与存档索引（[`crate::saves::sqlite`]）规则相同：`schema_migrations` 记录
//! `AGENT_SCHEMA_VERSION` 以及 DDL 文本的 `blake3` 校验和；记录的版本或校验和与本构建不符的数据库
//! 会在打开时被拒绝，而不是被写入。
//! 已含有本 crate 不拥有的表的数据库同样被拒绝，
//! 因此外部文件绝不会被静默采纳，也绝不会被静默替换。

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::layout::AgentPaths;
use crate::saves::SaveError;

/// 下面布局在 `schema_migrations` 中记录的 schema 版本。
pub const AGENT_SCHEMA_VERSION: u32 = 1;

/// 存储的审批行可以具有的状态。
///
/// 与 `agent_runtime::ApprovalRequestState::as_str` 完全一致。这里重复字面量而非
/// 导入，是因为 `world-store` 不得依赖 `agent-runtime`（依赖边是 `app-api` → 两者），
/// 也因为即使调用方不是本构建，数据库也必须拒绝它不认识的状态。
///
pub const AGENT_APPROVAL_STATES: [&str; 4] = ["pending", "approved", "denied", "expired"];

/// 存储的审批行可以具有的作用域，对应 `agent_runtime::ApprovalScope`。
pub const AGENT_APPROVAL_SCOPES: [&str; 2] = ["one_shot", "repeating"];

/// 审批表，加上本 crate 其余部分已在使用的迁移账本。
///
/// 这些 `CHECK` 是一行要*成为*审批行必须满足的不变量，因此写错的调用方
/// 会被数据库拒绝，而不仅仅是被 Rust 拒绝。成对的两个
/// 检查从两侧表达同一件事：一行当且仅当 `decided_at` 为 null 时是开放的，
/// 且只有被拒绝的行才带有拒绝码。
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

/// 下面每个读取器都依赖的列顺序。
const ROW_COLUMNS: &str =
    "id, tool, scope, granted_at, expires_at, requested_at, note, state, decided_at, denial";

/// 一条审批请求，与其存储形式完全一致。
///
/// 逐字段对应 `app_api::ApprovalRequestDto` 的线形状，去掉队列
/// 派生的部分（`total`、`pending`、`audit_total`）：那些由行计算得出，绝不存储，
/// 因此计数器不会与其计数的行发生漂移。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentApprovalRow {
    /// 队列 id，由运行时队列分配（首个请求编号为 `0`）。
    pub id: u64,
    /// 该审批允许的工具。
    pub tool: String,
    /// `one_shot` 或 `repeating`（`agent_runtime::ApprovalScope::as_str`）。
    pub scope: String,
    /// 审批覆盖的第一个 tick。
    pub granted_at: u64,
    /// 不再覆盖的第一个 tick（半开区间）。
    pub expires_at: u64,
    /// 请求提交的 tick。
    pub requested_at: u64,
    /// 提交请求时附带的、面向操作者的备注。
    pub note: String,
    /// `pending`、`approved`、`denied` 或 `expired`。
    pub state: String,
    /// 停止处于 pending 的时刻；pending 期间为 `None`。
    pub decided_at: Option<u64>,
    /// 拒绝码，仅当状态为 `denied` 时存在。
    pub denial: Option<String>,
}

impl AgentApprovalRow {
    /// 检查 DDL 也强制的不变量，附带调用方可据以处理的消息。
    ///
    /// # Errors
    ///
    /// 字段超出列允许的词汇表时返回 [`SaveError::Corrupt`]。
    pub fn validate(&self) -> Result<(), SaveError> {
        // 队列从零开始给请求编号：`agent_runtime::ApprovalQueue::new` 将
        // `next_id` 设为 0 并把该 id 交给第一次提交，因此 0 是合法 id，
        // 只有负数（DDL 会拒绝）才是错的。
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

/// 审批队列的数据库。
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
    /// 在 `db_path` 打开（或创建）agent 数据库并应用 schema。
    ///
    /// 父目录不存在时创建。已有文件会被打开，并校验其记录的
    /// schema 版本与校验和；已含有本 crate 不拥有的表的数据库
    /// 会被拒绝。
    ///
    /// # Errors
    ///
    /// 文件不是数据库、属于其它 schema 或无法配置时返回 [`SaveError::Index`]；
    /// 父目录无法创建时返回 [`SaveError::Io`]。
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

    /// 打开属于 `paths` 的数据库（`<app_data>/agent/agent.sqlite`）。
    ///
    /// # Errors
    ///
    /// 同 [`AgentStore::open`]。
    pub fn open_for(paths: &AgentPaths) -> Result<Self, SaveError> {
        Self::open(&paths.database())
    }

    /// 内存存储，供只关心表行为的测试使用。
    ///
    /// # Errors
    ///
    /// schema 无法应用时返回 [`SaveError::Index`]。
    pub fn open_in_memory() -> Result<Self, SaveError> {
        let conn = Connection::open_in_memory().map_err(index_error)?;
        configure(&conn, false)?;
        apply_schema(&conn)?;
        Ok(Self { conn, path: None })
    }

    /// 该存储在磁盘上时的位置。
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// 数据库中记录的 schema 版本。
    #[must_use]
    pub const fn schema_version(&self) -> u32 {
        AGENT_SCHEMA_VERSION
    }

    /// 写入一行，替换 id 相同的任意行。
    ///
    /// 替换是这张表诚实的做法：运行时的队列拥有 id，而一次
    /// 裁决会修改队列已经交出的那一行。拒绝第二次写入会
    /// 让“记录裁决”恰好在裁决已经作出时失败。
    ///
    /// # Errors
    ///
    /// 行违反表不变量时返回 [`SaveError::Corrupt`]；
    /// 写入本身失败时返回 [`SaveError::Index`]。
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

    /// 所有存储的行，按队列 id 顺序。
    ///
    /// # Errors
    ///
    /// 查询失败时返回 [`SaveError::Index`]；某列持有无效行值时返回 [`SaveError::Corrupt`]。
    ///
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

    /// 一条存储的行（如果存在）。
    ///
    /// # Errors
    ///
    /// 同 [`AgentStore::rows`]。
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

    /// 存储了多少行。
    ///
    /// # Errors
    ///
    /// 查询失败时返回 [`SaveError::Index`]。
    pub fn count(&self) -> Result<u64, SaveError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM agent_approvals", [], |row| row.get(0))
            .map_err(index_error)?;
        u64::try_from(count).map_err(|_| corrupt(format!("agent approval count is {count}")))
    }
}

/// 驱动原样交出的一行，尚未做 `u64` 转换。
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

/// 读取 [`ROW_COLUMNS`] 形状。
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

/// 应用磁盘上 agent 数据库需要的 pragma。
fn configure(conn: &Connection, on_disk: bool) -> Result<(), SaveError> {
    // 页大小由第一页固定，在 WAL 模式下对已重新打开的数据库设置它是错误而非空操作，
    // 因此只值得在全新文件上设置。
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
        // 与存档索引同理（`docs/10` §8）：一个写入者、偶尔的读取者，
        // 且崩溃不得丢失已报告为写入成功的裁决。
        conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        })
        .map_err(index_error)?;
        conn.execute_batch("PRAGMA synchronous = NORMAL;")
            .map_err(index_error)?;
    }
    Ok(())
}

/// 创建表并检查记录的 schema 版本/校验和。
///
/// 已含有本 crate 不拥有的表的数据库会在创建任何东西之前被拒绝：
/// 另一种做法是采纳外部文件，在别人的表上应用 `IF NOT EXISTS`，
/// 然后把结果当作 agent 数据库上报。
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

/// 文件中已有的非 SQLite 表的名称。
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

/// DDL 文本的 `blake3`，记录在 `schema_migrations` 中。
fn schema_checksum() -> String {
    blake3::hash(SCHEMA_DDL.as_bytes()).to_hex().to_string()
}

/// 把计数器列存为 `i64`，超过 `i64::MAX` 时饱和（与存档索引同理：
/// `rusqlite` 只为 `i64` 实现 `ToSql`，且超过 `i64::MAX` 的 tick 不是本构建能表示的世界）。
///
fn sql_u64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// 把存储的整数转回 `u64`，拒绝负值而非将其回绕。
fn out_u64(value: i64, field: &str) -> Result<u64, SaveError> {
    u64::try_from(value)
        .map_err(|_| corrupt(format!("agent approval {field} is negative ({value})")))
}

/// 损坏行错误。
fn corrupt(reason: impl Into<String>) -> SaveError {
    SaveError::Corrupt {
        reason: reason.into(),
    }
}

/// 以与存档索引相同的方式映射驱动错误。
fn index_error(error: rusqlite::Error) -> SaveError {
    SaveError::Index {
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 区分同一进程内创建的临时目录；关于为何不用时钟，见
    /// [`crate::narrative`] 中的相同辅助说明。
    static SCRATCH_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    use std::sync::atomic::Ordering;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "world-store-agent-{}-{}-{label}",
            std::process::id(),
            SCRATCH_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        // Windows 会复用进程 id，上一次运行的同名目录可能还存着带 `saves` 表的旧数据库；
        // 不清掉就会把“外部库被拒绝”的用例变成“建表冲突”。与 `archive` 的 scratch 一致。
        let _ = std::fs::remove_dir_all(&dir);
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
            // 别人的数据库：真正的 SQLite，含有本构建不拥有的表。
            let conn = Connection::open(&path).expect("create a foreign database");
            conn.execute_batch("CREATE TABLE saves (world_id BLOB NOT NULL);")
                .expect("create a foreign table");
        }

        let error = AgentStore::open(&path).expect_err("a foreign database must be refused");
        assert!(
            error.to_string().contains("does not own"),
            "the refusal must say why, got {error}"
        );

        // 而且它必须仍是原来的文件，不是本构建替换出来的东西。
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
