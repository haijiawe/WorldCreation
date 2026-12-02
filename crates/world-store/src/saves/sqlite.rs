//! 保存端口的 SQLite 实现。
//!
//! [`SqliteSaveSink`] 拥有世界的持久化存档索引。两种存储，一次提交：
//!
//! * **字节**保存在 [`SqliteSaveSink::snapshot_root`] 下的快照容器中，
//!   按内容寻址并原子写入（临时文件 → fsync → 校验 → 重命名 → 校验）。
//!   快照文件从不被原地修改：新载荷就是新文件。因此崩溃留下的孤立文件无害，
//!   它们由带外清理处理，绝不作为提交过程的一部分。
//!
//! * **指针**保存在 SQLite 中：每个 `(world_id, generation)` 一行，另有
//!   单调递增的代次计数器，告诉运行时哪个载荷是当前存档。
//!
//! ```text
//! SaveSink::write_snapshot()  → new file under snapshot_root     (index untouched)
//! SaveSink::commit_pointer()  → verify those bytes, then publish them in one transaction
//! ```
//!
//! # 存储选择
//!
//! * `world_id` 存为 16 个原始字节（`BLOB`），而非 32 个十六进制字符。它
//!   正是通过 [`SaveMeta`] 往返的值，尺寸只有文本形式的一半，
//!   而 `CHECK (length(world_id) = 16)` 让截断的键无法表示。
//!   十六进制只在显示和磁盘目录名处生成，后者保持
//!   人类可读。
//! * `snapshot_path` 存为**相对于 `snapshot_root`** 的路径（正斜杠、无盘符、
//!   无前导分隔符）。绝对路径嵌入了机器和用户配置，因此
//!   必须能跨机器移动的存档绝不能存储绝对路径。
//!   [`SqliteSaveSink::resolve`] 拒绝任何试图越出根目录的路径。
//! * 快照路径按内容寻址
//!   （`<world_id hex>/<blake3(payload)>.wcsnap`，相对于快照根），因此写入
//!   相同字节两次是幂等的，崩溃后重试不会损坏好文件。
//!   世界目录确保由同一索引服务的两个世界永不共享文件，
//!   因此后续按世界清理不会删除另一个世界仍指向的字节。关于这如何映射到
//!   `docs/05-domain-runtime-contracts.md` §9.1 的 `<world_dir>/snapshots/` 布局，见
//!   [`SqliteSaveSink::open`]。
//!
//! # 代次与保留
//!
//! [`SaveSink::commit_pointer`] 在插入行的同一事务中为该世界分配
//! 下一个代次；[`SaveMeta::generation`] 为 `0` 表示“自动分配一个”，
//! 而任何其他值必须已经是下一个代次，否则提交会以过期为由被拒绝，
//! 而不是静默地分叉出另一条存档历史。上一代始终保留：一次提交后只有
//! 最新的 [`RETAINED_GENERATIONS`] 行存活，更早的*文件*留给单独的清理步骤，
//! 因此指针提交永远不必删除它可能仍被要求描述的那些字节。三就是
//! 端口要求的 [`MINIMUM_RETAINED_GENERATIONS`](crate::saves::MINIMUM_RETAINED_GENERATIONS)
//! 下限再加一，因此兜底的那一代永远不会恰好是某次清理比较即将拿走的那一代。
//!
//! # 持久化，以及本 sink 实际做了什么
//!
//! SQLite 以 `journal_mode=WAL`、`synchronous=NORMAL`、`busy_timeout=5000`、
//! `foreign_keys=ON`、`page_size=8192` 和 `mmap_size=256 MiB` 运行，符合 `docs/10` §8 要求。
//! 指针提交在其事务期间提升为 `synchronous=FULL`，之后恢复，
//! 因此让存档变为“当前”的更新在报告成功前已持久化。
//! 字节在写指针前已在磁盘上，因此崩溃唯一可能暴露的窗口是“文件存在，无行指向它”：
//! 上一代仍可读回。
//!
//! 这段概述曾被认为是全部。对照代码核实后，它分成三步，
//! 只有前两步是无条件的：
//!
//! * **文件内容**——`crate::snapshot::write_snapshot` 创建临时同级文件，写入、
//!   `flush`、`sync_all`，重新读取以校验头和载荷哈希，重命名覆盖目标，再校验目标。
//!   因此载荷字节在 [`SaveSink::write_snapshot`] 返回前已位于稳定存储；
//!   本 sink **不**再对文件做第二次 flush。
//!
//! * **重命名的目录项**——在需要它的平台上，只有目录被 fsync 后重命名才持久。
//!   在 unix 上 `sync_parent_dir` 在容器写入后做这件事；Windows 偏差见下文。
//!
//! * **指针行**——在 `synchronous=FULL` 的单个 `BEGIN IMMEDIATE` 事务内提交，
//!   因此崩溃要么留下旧行为当前，要么留下新行为当前。
//!
//! 在写指针行之前，sink 还会*重新读取快照并按 [`SaveMeta`] 校验*（见 `verify_pointer_bytes`）：
//! 文件必须存在，其载荷长度必须等于 `meta.snapshot.payload_len`，
//! 其载荷必须哈希为 `meta.snapshot.payload_hash`。
//! 不描述磁盘字节的 meta 会在事务开始前以 [`SaveError::PointerWithoutBytes`] 拒绝，
//! 因此坏指针既不提交也不消耗代次。
//! 因为该检查读取文件系统且不是锁，它证明字节在检查瞬间存在，而非之后无人删除；
//! 本 sink 中没有任何东西删除已提交字节（清理是单独步骤），
//! 因此残余窗口属于清理缺陷，而非保存路径。
//!
//! # 明确说明 Windows 偏差
//!
//! Windows 上的 `std::fs::rename` 是 `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`，而 `std` 没有
//! 刷新目录项的途径：对目录句柄做 `FlushFileBuffers` 需要 `FILE_FLAG_BACKUP_SEMANTICS` 和
//! `unsafe`，而本 crate 是 `#![forbid(unsafe_code)]`。
//! 因此 `sync_parent_dir` 在那里是空操作，而在 unix 上 fsync 目录。剩下的是一个狭窄但真实的缺口：
//! 断电原则上可能在指针行以 `synchronous=FULL` 提交**之后**丢失重命名的目录项，
//! 留下指向已不存在文件的索引行——正是端口顺序本应使之不可能的“有指针无字节”状态。
//! 这里如实报告而非粉饰，因为这是本 sink 弱于其所实现 trait 文本的唯一点；
//! 已有的缓解是保留（上一代仍提交且仍可加载，且它先于丢失的那一代），
//! 而不是对最新存档的保证。

use std::fs;
use std::path::{Component, Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use world_domain::{Revision, SchemaVersion, Tick, WorldId};

use crate::error::SnapshotError;
use crate::saves::{SaveError, SaveMeta, SaveSink, SnapshotRef};

/// 为下文的布局记录在 `schema_migrations` 中的版本号。
pub const INDEX_SCHEMA_VERSION: u32 = 1;

/// 一次提交后一个世界保留多少代。最新的一代是当前存档，
/// 前一代是两步提交之间发生崩溃时必须能找回的兜底，第三代则
/// 让清理步骤有可比较的参照，而不必与写入者抢跑。
///
/// 这是对端口要求的
/// [`MINIMUM_RETAINED_GENERATIONS`](crate::saves::MINIMUM_RETAINED_GENERATIONS) 下限（为二）
/// 的具体回答：sink 至少保留两代，而本实现保留三代。
pub const RETAINED_GENERATIONS: usize = 3;

/// 编译期证明具体策略满足端口下限：若有人把 [`RETAINED_GENERATIONS`]
/// 降到最低值以下，本 crate 会编译失败，而不是悄悄违反
/// `SaveSink` 契约。
const _: () = assert!(RETAINED_GENERATIONS >= crate::saves::MINIMUM_RETAINED_GENERATIONS);

/// 保存索引的布局。`docs/05-domain-runtime-contracts.md` §9.3 命名了这两张表。
///
/// `schema_migrations` 中的 `checksum` 是对这段确切文本计算的 `blake3`，因此由布局不同的
/// 构建所创建的索引会在打开时被检测出来，而不是稍后以令人困惑的
/// 解码错误失败。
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

/// 下文每个行读取器都依赖的列顺序。
const META_COLUMNS: &str = "world_id, generation, tick, revision, schema_version, snapshot_path, payload_hash, payload_len";

/// 一个 [`SaveSink`]：索引是 SQLite 数据库，字节是快照文件。
///
/// 该 sink 是一个薄封装：它从不编码载荷（调用方直接给出字节），
/// 也从不解释载荷。它的存在是为了让 `docs/04` `S1` 的两步保存协议
/// 可存活，这意味着字节写入走容器写入器，而指针写入走
/// 恰好一个事务。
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
    /// 在 `db_path` 处打开（或创建）保存索引，并确保 `snapshot_root` 存在。
    ///
    /// 两个路径缺失时都会被创建：数据库文件及其父目录，以及
    /// 快照根。已有的数据库会被重新打开并检查其 schema 版本。
    ///
    /// `snapshot_root` 是直接存放快照文件的目录，每个世界一个
    /// `<world_id hex>/` 子目录。`docs/05-domain-runtime-contracts.md` §9.1
    /// 把一个世界布置为 `<world_dir>/world.sqlite` 加上 `<world_dir>/snapshots/<blake3>.wcsnap`，
    /// 因此按该布局打开的运行时会在此处传入 `<world_dir>/snapshots`；世界
    /// 子目录是唯一的额外一层，它的存在是因为一个索引可能容纳多个
    /// 世界。记录的 snapshot 路径相对于此根，而非绝对路径，因此整个
    /// 世界目录可在机器和用户配置之间移动。
    ///
    /// # 错误
    ///
    /// 当数据库不可用、无法切换到 WAL，或由索引 schema 不同的构建所写入时，
    /// 返回 [`SaveError::Index`]；当某个目录无法创建时，
    /// 返回 [`SaveError::Io`]。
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

    /// 让 sink 指向显式的叙事存档文件。
    ///
    /// [`Self::open`] 默认使用 `<snapshot_root>/../narrative-archive.bin`，
    /// 这正是 [`crate::WorldPaths::archive`] 对标准世界布局返回的路径。若调用方
    /// 是在非标准目录上打开索引，则显式传入存档路径，
    /// 好让该文件仍落在它所描述的世界旁边。
    #[must_use]
    pub fn with_archive_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.archive_path = path.into();
        self
    }

    /// 本 sink 追加写入的叙事存档文件。
    #[must_use]
    pub fn archive_path(&self) -> &Path {
        &self.archive_path
    }

    /// 索引中记录的 snapshot 路径所相对的目录。
    #[must_use]
    pub fn snapshot_root(&self) -> &Path {
        &self.snapshot_root
    }

    /// 把一个索引相对的 snapshot 路径解析到快照根之下。
    ///
    /// 索引只存储根以下的路径；其他任何形式（绝对路径、
    /// `..` 逃逸、盘符前缀）都会被报告为损坏的索引，而不是被解析，
    /// 因为跟随后会读到世界目录之外。
    ///
    /// # 错误
    ///
    /// 当 `relative` 不是根目录内的普通相对路径时，返回 [`SaveError::Index`]。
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
        // 容器写入器已自行 fsync 了文件；仍留在写回缓存里的
        // 是重命名所创建的目录项，因此在平台需要的地方让它持久
        // （在 Windows 上是已有文档说明的空操作，见模块文档）。
        sync_parent_dir(&path)?;
        // 路径地址与容器头必须对这些字节是什么达成一致。
        debug_assert_eq!(commit.content_hash, *payload_hash.as_bytes());
        Ok(SnapshotRef {
            path: relative,
            payload_hash: commit.content_hash,
            payload_len: commit.payload_len,
            schema_version: SchemaVersion::new(commit.schema_version),
        })
    }

    fn commit_pointer(&mut self, meta: &SaveMeta) -> Result<(), SaveError> {
        // 强制端口所记录的顺序：只有当字节存在且与指针匹配时，才能记录该指针。
        // 这一步在事务*之前*运行，因此拒绝时不可能提交一行
        // 或消耗掉一个代次。
        self.verify_pointer_bytes(meta)?;
        // `docs/10` §8：流式写入时用 NORMAL，指针提交时用 FULL，这样让存档
        // 变为当前的索引更新会在报告成功前落盘。
        self.set_synchronous(Synchronous::Full)?;
        let outcome = self.commit_pointer_transaction(meta);
        // 即使提交失败也要恢复连接的默认值：保持 FULL 会
        // 在本进程余下的时间里悄悄拖慢之后的每次写入。
        let restored = self.set_synchronous(Synchronous::Normal);
        match (outcome, restored) {
            (Err(error), _) => Err(error),
            // 行已提交，但 pragma 恢复失败：存档*确实*已持久，却告诉
            // 调用方它失败了。这就是 `saves` 模块文档所解释的未知结果
            // 情形；也正因如此，调用方必须重新读取索引，
            // 而不能假设失败的提交没有落地。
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
    /// 证明某个 [`SaveMeta`] 所指向的字节存在，且正是它所描述的字节。
    ///
    /// [`SaveSink::commit_pointer`] 接收由调用方构建的 meta，因此端口的
    /// 顺序不变量在这里才真正落实。三种拒绝情形都会报为
    /// [`SaveError::PointerWithoutBytes`]：
    ///
    /// * 快照文件不存在；
    /// * 其载荷长度不等于 `meta.snapshot.payload_len`；
    /// * 其载荷的哈希不等于 `meta.snapshot.payload_hash`。
    ///
    /// 同一个变体也涵盖完全无法作为容器读回的文件（magic 错误、
    /// 头里谎报长度、schema 不受支持）：无论原因如何，该指针
    /// 都不描述可读的字节。操作系统归类为可重试的失败
    /// （共享冲突、被中断的读取）则报为
    /// [`SaveError::Transient`]——“无法查看”与“看过了，
    /// 而字节不在那里”不是同一个结论。
    ///
    /// 匹配以内容为准而非以来源为准：一个 [`SnapshotRef`] 不携带令牌，因此
    /// 由真实文件手工拼出（相同路径、长度和哈希）的 meta 会被接受，
    /// 而来自 [`SaveSink::write_snapshot`]、但文件已被替换或截断的 meta 会被
    /// 拒绝。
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
            // “无法查看”与“看过了，而字节不对”是两种不同的结论：
            // 操作系统失败并不能说明指针是否匹配。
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

    /// [`SaveSink::commit_pointer`] 背后的那一个事务。
    ///
    /// `BEGIN IMMEDIATE` 在读取代次之前就取得写锁，因此两个写入者
    /// 不可能都观察到 `max(generation)` 然后插入同一个下一代次。下文任何
    /// 错误（包括插入本身）都会回滚整个事务，并让
    /// 上一代保持原样。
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

        // 保留最新的 `RETAINED_GENERATIONS` 行：本次提交加上它之前的两次。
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

/// 要求连接使用哪个 SQLite synchronous 级别。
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

/// 应用 `docs/10` §8 对保存索引要求的 pragmas。
fn configure(conn: &Connection) -> Result<(), SaveError> {
    // 首页一旦存在，页大小就固定了，而在 WAL 模式下对已重新打开的
    // 数据库设置它会报错而非无操作，因此只有在全新的文件上（`page_count = 0`）
    // 才值得设置。本构建创建的每个索引都从 8192 开始。
    let page_count: i64 = conn
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .map_err(index_error)?;
    if page_count == 0 {
        conn.execute_batch("PRAGMA page_size = 8192;")
            .map_err(index_error)?;
    }

    // 正是 WAL 让读取者在提交进行中仍能保留上一个指针，
    // 也正因如此，单事务的指针提交对读取者而言是原子的。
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

/// 创建表，并检查所记录的索引 schema 版本/校验和。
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

/// DDL 文本的 `blake3`，记录在 `schema_migrations` 中。
fn schema_checksum() -> String {
    blake3::hash(SCHEMA_DDL.as_bytes()).to_hex().to_string()
}

/// 载荷写入所用的、按内容寻址且相对于根的路径。
///
/// 两个组成部分：世界目录（十六进制、人类可读）和载荷的 `blake3`。
fn snapshot_relative_path(world_id: WorldId, payload_hash: &[u8; 32]) -> String {
    format!(
        "{}/{}.wcsnap",
        world_id.to_hex(),
        blake3::Hash::from(*payload_hash).to_hex()
    )
}

/// 把 `relative` 拼接到 `root` 之下，拒绝任何可能解析到其外部的路径。
fn resolve_relative(root: &Path, relative: &str) -> Result<PathBuf, SaveError> {
    // 索引可能在 Windows 上写、在 Linux 上读，因此盘符前缀必须按字符串拒绝：
    // 在 Unix 上 `Path::new("C:/...")` 只是一个普通相对路径，`components()` 不会
    // 把它识别成 Prefix，单靠组件遍历会放过跨平台逃逸。
    let has_drive_prefix = {
        let bytes = relative.as_bytes();
        bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
    };
    if has_drive_prefix || relative.contains('\\') {
        return Err(SaveError::Index {
            reason: format!(
                "snapshot path {relative:?} is not a plain relative path; the index must only store paths below the snapshot root"
            ),
        });
    }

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

/// 按 [`META_COLUMNS`] 的顺序从一行重建一个 [`SaveMeta`]。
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

/// 在平台需要的地方，让安装 `path` 的那次重命名变为持久。
///
/// 容器写入器已对文件执行过 `flush` 和 `sync_all`；重命名所创建的目录项
/// 是独立的元数据，只有对目录做 fsync 才能强制持久。在 Windows 上 `std`
/// 无法为此打开目录（`FILE_FLAG_BACKUP_SEMANTICS` 需要 `unsafe`，而本
/// crate 禁止它），因此该调用在那里是空操作，残余风险见模块
/// 文档。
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

/// 通过 [`crate::IoFailure`] 对操作系统失败分类，这样锁或共享冲突
/// 绝不会被报为永久错误（反之亦然）。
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
    // 数据库繁忙或被锁是争用，而非损坏：持锁的写入者可以完成，
    // 因此同一次提交重试时可能成功。索引的其他问题都是
    // 重试仍会再次遇到的结构性失败。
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

/// 把容器失败映射到端口错误，并保留它属于哪种情形。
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

        // 绝对路径、带盘符路径、父级相对路径、当前目录路径和空路径都
        // 试图离开根目录，而且每一个都是索引 bug，而不是一次读取。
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
        // 相同载荷，相同路径：崩溃后重试写入不会分叉出另一个文件。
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
        // 共享冲突或被中断的读取并不能说明字节是否正确，
        // 因此不能被报为对快照的永久性定论。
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

        // 索引争用同理：繁忙的写入者可以完成。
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

        // 索引自身的损坏不是争用：它保持为终态。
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

        // 布局更新的构建会记录更高的版本：拒绝写入，而不是写入
        // 另一个构建无法读取的行。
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

        // 版本相同、布局文本不同：校验和能抓住它。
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
