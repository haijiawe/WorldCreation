//! 模型生成散文的旁路存储。
//!
//! # 为何不放在 `WorldState` 中
//!
//! `state_hash` 是 `blake3(postcard(WorldState))`（`docs/04` S1、`jobs/JOB-0009` §5）。模型产生的
//! 自由文本不是种子的函数：同一个世界用同一种子跑两次，
//! 一旦散文进入状态，哈希就会不同，重放校验随之失效。
//! 因此叙事文本改为存在这里——放在独立的
//! 数据库文件中，以 `(world_id, tick, sequence)` 为键，并带文本的 `blake3` 哈希。
//!
//! 三个后果，全是有意为之：
//!
//! - **仅增量的。** 本模块新增一个文件和一张表。它不触碰快照
//!   容器（[`crate::snapshot`]）、存档索引（[`crate::saves`]）或任何编解码器，因此
//!   `SUPPORTED_SCHEMA_VERSIONS` 与 `SchemaVersion` 不变，旧世界仍能逐字节
//!   加载。
//! - **模拟永不读取。** tick 路径上没有任何代码打开这个文件；唯一的
//!   调用方是应用层，在 tick 之外（`docs/05` §4.6）。
//! - **双重拒绝。** 主键是 `(world_id, tick, sequence)`，另有
//!   第二个唯一键 `(world_id, proposal_id)`，因此“同一槽位被写了
//!   两次”和“同一已接受提案被叙述了两次”都由存储层拒绝，
//!   而不依赖调用方记得去检查。
//!
//! # 为何用单独文件而不是 `saves` 旁边的一张表
//!
//! 存档索引是带 schema 校验和的持久化协议；往里加一张表
//! 意味着要把散文和存档指针写进同一段迁移历史。同一世界目录下的独立
//! `narrative.sqlite` 让两者生命周期分离：丢失
//! 旁路只会丢散文，绝不丢存档；从快照恢复的世界完全不导入
//! 文本。

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use world_domain::{Tick, WorldId};

use crate::layout::WorldPaths;
use crate::saves::SaveError;

/// 旁路表的 schema 版本。
///
/// 刻意独立于 [`crate::SUPPORTED_SCHEMA_VERSIONS`]：快照载荷
/// schema 描述的是 `WorldState`，而散文从不进入 `WorldState`，因此这两个版本
/// 号绝不能被当作同一个。
pub const NARRATIVE_SCHEMA_VERSION: u64 = 1;

/// 旁路表。
///
/// `text_hash` 是 `blake3(text)`，因此无需模型即可校验一行，后来的
/// 读取者能分辨手工改写的散文与模型返回的散文。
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

/// 下面每个读取器都依赖的列顺序。
const ROW_COLUMNS: &str = "world_id, tick, sequence, proposal_id, subject, kind, text, text_hash";

/// 一条存储的散文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NarrativeRow {
    /// 散文所属的世界。
    pub world_id: WorldId,
    /// 观察到该情境的 tick，即已接受提案的 `base_tick`。
    pub tick: Tick,
    /// 该 tick 内的位置，每个 tick 从 0 计数。
    pub sequence: u64,
    /// 其接受为此文本提供依据的提案。
    pub proposal_id: String,
    /// 散文所描述主体，十六进制编码。
    pub subject: String,
    /// 提案种类，便于未来新种类写入同一张表。
    pub kind: String,
    /// 散文正文。
    pub text: String,
    /// `blake3(text.as_bytes())`。
    pub text_hash: [u8; 32],
}

impl NarrativeRow {
    /// 为 `text` 构造一行并计算其哈希。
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

    /// 存储哈希与存储文本一致时返回 `true`。
    #[must_use]
    pub fn is_intact(&self) -> bool {
        *blake3::hash(self.text.as_bytes()).as_bytes() == self.text_hash
    }
}

/// 旁路中可能出错的一切。
#[derive(Debug, thiserror::Error)]
pub enum NarrativeError {
    /// 该 `(world_id, tick, sequence)` 或 `(world_id,
    /// proposal_id)` 已有一行。
    ///
    /// 两种键共用一个变体，因为补救方式相同：文本已经
    /// 附加在它该在的位置，第二行只会造成重复。
    #[error(
        "narrative already stored for world {world_id:?} at tick {tick:?} slot {sequence} (proposal {proposal_id})"
    )]
    Duplicate {
        /// 涉及的世界。
        world_id: WorldId,
        /// 被拒绝行的 tick。
        tick: Tick,
        /// 被拒绝行的序号。
        sequence: u64,
        /// 已被叙述的提案。
        proposal_id: String,
    },
    /// 数据库本身失败。
    #[error(transparent)]
    Store(#[from] SaveError),
}

impl NarrativeError {
    /// 用于日志、计数器和错误断言的稳定、可 grep 的编码。
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Duplicate { .. } => "DUPLICATE_NARRATIVE",
            Self::Store(_) => "NARRATIVE_STORE_UNAVAILABLE",
        }
    }
}

/// 模型生成散文的 SQLite 表，每个世界目录一个数据库。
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
    /// 在 `db_path` 打开（或创建）旁路并应用 schema。
    ///
    /// # Errors
    ///
    /// 数据库无法打开或配置时返回 [`SaveError::Index`]；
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

    /// 打开属于 `paths` 的旁路（`<world_dir>/narrative.sqlite`）。
    ///
    /// # Errors
    ///
    /// 同 [`NarrativeStore::open`]。
    pub fn open_for(paths: &WorldPaths) -> Result<Self, SaveError> {
        Self::open(&paths.narratives())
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

    /// 存储一行，拒绝已有文本的槽位或提案。
    ///
    /// # Errors
    ///
    /// 任一唯一键已被占用时返回 [`NarrativeError::Duplicate`]；
    /// 写入失败时返回 [`NarrativeError::Store`]。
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

    /// `(world, tick)` 的下一个空闲序号，即 `max(sequence) + 1`。
    ///
    /// # Errors
    ///
    /// 查询失败时返回 [`SaveError::Index`]。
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

    /// 某个 tick 存储的所有行，按序号顺序。
    ///
    /// # Errors
    ///
    /// 查询或行解码失败时返回 [`SaveError::Index`]。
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

    /// 某个世界存储的所有行，按 `(tick, sequence)` 顺序。
    ///
    /// # Errors
    ///
    /// 查询或行解码失败时返回 [`SaveError::Index`]。
    pub fn rows_for_world(&self, world_id: WorldId) -> Result<Vec<NarrativeRow>, SaveError> {
        self.query(
            &format!("SELECT {ROW_COLUMNS} FROM narrative WHERE world_id = ?1 ORDER BY tick ASC, sequence ASC"),
            params![world_id.as_bytes().as_slice()],
        )
    }

    /// 某个世界有多少行。
    ///
    /// # Errors
    ///
    /// 查询失败时返回 [`SaveError::Index`]。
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

    /// 某个提案是否已被叙述？
    ///
    /// # Errors
    ///
    /// 查询失败时返回 [`SaveError::Index`]。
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

    /// 执行一次行查询。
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

/// 按 [`ROW_COLUMNS`] 顺序解码一行。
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

/// 一个 16 字节的列。
fn array_16(bytes: &[u8], field: &str) -> Result<[u8; 16], SaveError> {
    bytes.try_into().map_err(|_| SaveError::Corrupt {
        reason: format!("narrative {field} is {} bytes, expected 16", bytes.len()),
    })
}

/// 一个 32 字节的列。
fn array_32(bytes: &[u8], field: &str) -> Result<[u8; 32], SaveError> {
    bytes.try_into().map_err(|_| SaveError::Corrupt {
        reason: format!("narrative {field} is {} bytes, expected 32", bytes.len()),
    })
}

/// 应用该表需要的 pragma；只在合理处启用 WAL。
fn configure(conn: &Connection, on_disk: bool) -> Result<(), SaveError> {
    conn.execute_batch("PRAGMA busy_timeout = 5000;")
        .map_err(index_error)?;
    if on_disk {
        // 与存档索引同理（`docs/10` §8）：一个写入者、偶尔的读取者，
        // 且崩溃不得丢失已报告为写入成功的行。
        conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        })
        .map_err(index_error)?;
        conn.execute_batch("PRAGMA synchronous = NORMAL;")
            .map_err(index_error)?;
    }
    Ok(())
}

/// 表不存在时创建它。
fn apply_schema(conn: &Connection) -> Result<(), SaveError> {
    conn.execute_batch(SCHEMA_DDL).map_err(index_error)
}

/// SQLite 因唯一性约束拒绝该行时返回 `true`。
fn is_unique_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if failure.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

/// 以与存档索引相同的方式映射驱动错误。
fn index_error(error: rusqlite::Error) -> SaveError {
    SaveError::Index {
        reason: error.to_string(),
    }
}

/// 把计数器列存为 `i64`。
///
/// SQLite 整数是有符号的，`rusqlite` 刻意只为 `i64` 实现 `ToSql` 而非 `u64`，
/// 这样任何值都不会静默回绕。超过 `i64::MAX` 的 tick 本构建本就无法表示
/// （`Tick` 是 `u64`，但时钟是日历），因此饱和是诚实的映射：
/// 它让写入不会失败，也绝不会产生*更小*的键。
fn sql_u64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 区分同一进程内创建的临时目录。
    ///
    /// 时钟也能做到，但边界检查禁止在这里读取时钟：以 `SystemTime::now()` 命名的测试不可复现，
    /// 而 crate 会对此报错。进程 id 区分并发测试二进制，计数器区分同一二进制内的测试。
    ///
    ///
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
        // 进程 id 会被复用，旧目录里的 `narrative.sqlite` 会让同一个 (tick, sequence) 第二次插入时报重复。
        let _ = std::fs::remove_dir_all(&dir);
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
