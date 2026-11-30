//! 保存索引的世界目录：把一个数据目录读成 §5.3 的世界摘要。
//!
//! `app-api` 拥有契约（[`WorldSummary`]、[`WorldCatalog`]），因此也拥有
//! 填充它的适配器：把 `world-store` 维护的保存索引变成
//! UI 列出的摘要。Tauri 宿主只剩命令管道——它指定
//! 数据目录，调用 [`SaveIndexCatalog::open`]，再把目录交给
//! [`crate::list_worlds`]。磁盘布局——应用数据根下每个世界一个目录，
//! 各自持有自己的保存索引以及该索引所依据的快照目录
//! ——属于 `world-store`：本模块向 [`world_store::WorldPaths`] 索取
//! 路径，自己从不拼写它们。
//!
//! 索引根里的每个条目对应一个世界。每份摘要来自该世界的*最新*
//! 保存，经由文档化的接缝解码（索引走 `world_store::SqliteSaveSink`，
//! 状态走 `world_sim::WorldSession`），因此目录报告的是世界真正的名称、
//! tick 与 revision，而不是文件名碰巧写着的东西。
//!
//! 这里任何东西都不得略过一条记录：§5.3 规则 11 使“列表里少了一个世界”
//! 成为用户无法报告的 bug，因此不是世界 id 的目录、没有索引的
//! 世界、损坏的索引，以及无法解码的快照，全都变成 `INTERNAL`，并
//! 点名出问题的路径。

use std::path::{Path, PathBuf};

use world_domain::WorldId;
use world_sim::WorldSession;
use world_store::{CommandLog, DecisionLog, SqliteSaveSink, WORLDS_DIR, WorldPaths};

use crate::error::ApiError;
use crate::projection::{WorldCatalog, WorldSummary};

/// `<data_dir>/worlds`：目录所枚举的根。
pub(crate) fn worlds_root(data_dir: &Path) -> PathBuf {
    data_dir.join(WORLDS_DIR)
}

/// `<data_dir>/worlds/<world_id>`：一个世界在磁盘上拥有的路径（§9.1）。
///
/// 目录名是 id 的小写十六进制形式——与 §5.3 放在
/// wire 上的形式相同——因此世界的目录与其 `world_id` 是同一个字符串。里面驻留哪个文件、
/// 哪些子目录是 `world-store` 的事，不是调用方的事。
pub(crate) fn world_paths(data_dir: &Path, world_id: WorldId) -> WorldPaths {
    WorldPaths::under_data_dir(data_dir, &world_id.to_hex())
}

/// 一个数据目录下所有世界的保存索引，已完成校验。
///
/// 构造是可失败的那一半（[`SaveIndexCatalog::open`]）；它实现的 [`WorldCatalog`]
/// trait 按契约不会失败，因此当 [`crate::list_worlds`]
/// 看到它时，已没有什么还能失败。`app-api` 仍会重新校验并排序——
/// 那是契约检查，而不是在信任重复劳动。
#[derive(Debug, Clone)]
pub struct SaveIndexCatalog {
    worlds: Vec<WorldSummary>,
}

impl SaveIndexCatalog {
    /// 枚举索引根，并为每个世界解码一份摘要。
    ///
    /// 索引根缺失意味着“这个 profile 还没有世界”，并给出空
    /// 目录；其余任何失败都是 `INTERNAL`。
    ///
    /// # Errors
    ///
    /// 当索引根无法读取、某个条目不是世界 id、某个世界没有保存索引、索引无法
    /// 打开、该世界没有保存、或最新快照无法解码时，
    /// 返回带 [`crate::ErrorCode::Internal`] 的 [`ApiError`]。
    pub fn open(data_dir: impl AsRef<Path>, correlation_id: &str) -> Result<Self, ApiError> {
        let worlds = scan(data_dir.as_ref(), correlation_id)?;
        Ok(Self { worlds })
    }
}

impl WorldCatalog for SaveIndexCatalog {
    fn worlds(&self) -> Vec<WorldSummary> {
        self.worlds.clone()
    }
}

/// 读取索引根，并每个世界目录返回一份摘要。
fn scan(data_dir: &Path, correlation_id: &str) -> Result<Vec<WorldSummary>, ApiError> {
    let root = worlds_root(data_dir);
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        // 还没有世界是合法状态，不是损坏状态。
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(ApiError::internal(
                format!(
                    "cannot read the world index root {}: {error}",
                    root.display()
                ),
                correlation_id,
            ));
        }
    };

    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot read an entry of the world index root {}: {error}",
                    root.display()
                ),
                correlation_id,
            )
        })?;
        names.push(entry.file_name());
    }
    // 顺序确定，因此损坏的目录始终归咎于同一条首记录。
    names.sort();

    let mut worlds = Vec::with_capacity(names.len());
    for name in names {
        let name = name.to_string_lossy().into_owned();
        let world_id = WorldId::from_hex(&name).map_err(|source| {
            ApiError::internal(
                format!(
                    "world index entry {name:?} in {} is not a world id: {source}",
                    root.display()
                ),
                correlation_id,
            )
        })?;
        worlds.push(load_summary(data_dir, world_id, correlation_id)?);
    }
    Ok(worlds)
}

/// 把一个世界的最新保存解码成 UI 列出的 §5.3 摘要。
fn load_summary(
    data_dir: &Path,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<WorldSummary, ApiError> {
    let hex = world_id.to_hex();
    let index = world_paths(data_dir, world_id).index();
    if !index.is_file() {
        return Err(ApiError::internal(
            format!(
                "world {hex} has no save index at {}; the directory is a catalog record but \
                 nothing can be read from it",
                index.display()
            ),
            correlation_id,
        ));
    }

    let session = open_world_session(data_dir, world_id, correlation_id)?;
    let world = session.world();

    // 索引记录与它所指向的快照必须一致。若不一致，这一对
    // 就是由保存协议之外的东西拼成的，UI 显示的 tick
    // 会是猜测，因此它被报告而不是被渲染。
    if let Some(record) = session.last_save()
        && (record.tick != world.meta.tick || record.revision != world.meta.revision)
    {
        return Err(ApiError::internal(
            format!(
                "world {hex} disagrees with its own save index: index records tick={} revision={}, \
                 snapshot holds tick={} revision={}",
                record.tick, record.revision, world.meta.tick, world.meta.revision
            ),
            correlation_id,
        ));
    }

    Ok(WorldSummary {
        world_id: hex,
        name: world.meta.name.clone(),
        tick: world.meta.tick.to_string(),
        revision: world.meta.revision.to_string(),
    })
}

/// 打开一个世界的保存索引。
///
/// # Errors
///
/// 当索引文件无法打开时（数据库损坏、目录不可用、索引 schema 不受支持），
/// 返回带 [`crate::ErrorCode::Internal`] 的 [`ApiError`]。
pub(crate) fn open_sink(
    data_dir: &Path,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<SqliteSaveSink, ApiError> {
    let paths = world_paths(data_dir, world_id);
    let db_path = paths.index();
    let snapshots = paths.snapshots();
    SqliteSaveSink::open(&db_path, &snapshots).map_err(|source| {
        ApiError::internal(
            format!(
                "cannot open the save index {} for world {}: {source}",
                db_path.display(),
                world_id.to_hex()
            ),
            correlation_id,
        )
    })
}

/// 把一个世界的最新保存加载为活会话。
///
/// 返回的会话归调用方所有；这里不缓存它（投影工作区
/// 至多保持一个打开，见 [`crate::workspace`]）。
///
/// # Errors
///
/// 当注册表无法构建、索引无法打开、世界没有保存、
/// 快照无法解码，或快照所含的世界与其目录不一致时，
/// 返回带 [`crate::ErrorCode::Internal`] 的 [`ApiError`]。
pub(crate) fn open_world_session(
    data_dir: &Path,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<WorldSession<SqliteSaveSink>, ApiError> {
    let hex = world_id.to_hex();
    let sink = open_sink(data_dir, world_id, correlation_id)?;
    let registry = world_sim::default_registry().map_err(|source| {
        ApiError::internal(
            format!("cannot build the system registry for world {hex}: {source}"),
            correlation_id,
        )
    })?;
    let mut session = WorldSession::open(world_id, registry, sink).map_err(|source| {
        ApiError::internal(
            format!(
                "cannot load world {hex} from {}: {source}",
                world_paths(data_dir, world_id).root().display()
            ),
            correlation_id,
        )
    })?;

    let held = session.world().meta.world_id;
    if held != world_id {
        return Err(ApiError::internal(
            format!(
                "world directory {} holds world {} instead of {hex}",
                world_paths(data_dir, world_id).root().display(),
                held.to_hex()
            ),
            correlation_id,
        ));
    }

    // R60/R62：命令日志是输入历史，不是世界状态。打开时注入，`replay_to` 与
    // `submit_command` 的跨进程重复 id 检查才能看见它；日志缺失是“没有命令”，
    // 损坏则拒绝打开，不能静默当成空历史。
    //
    // 只注入 `issued_at_tick < 快照 tick` 的记录：日志追加在保存之前，崩溃后
    // 日志可能领先快照；快照 tick 是提交水位，领先的记录不能当成已落地的输入。
    let log = CommandLog::new(world_paths(data_dir, world_id).root());
    if log.exists() {
        let history = log.load_committed(session.tick()).map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot read the command log at {}: {error}",
                    log.path().display()
                ),
                correlation_id,
            )
        })?;
        session.attach_command_history(history);
    }

    // R63：裁决台账与命令日志同一水位。重启后同一个 command_id 返回第一次的
    // ACCEPTED/拒绝码，而不是 DUPLICATE_COMMAND；坏台账拒绝打开，不能静默丢裁决。
    let decisions = DecisionLog::new(world_paths(data_dir, world_id).root());
    if decisions.exists() {
        let committed = decisions.load_committed(session.tick()).map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot read the command decision log at {}: {error}",
                    decisions.path().display()
                ),
                correlation_id,
            )
        })?;
        session.attach_command_decisions(committed);
    }

    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDataDir, seed_world};

    fn world(byte: u8) -> WorldId {
        WorldId::from_bytes([byte; 16])
    }

    #[test]
    fn empty_index_root_lists_no_worlds() {
        let data_dir = TempDataDir::new("catalog-empty");

        // 根尚不存在：一个新的 profile，而非失败。
        let catalog = SaveIndexCatalog::open(data_dir.path(), "corr-empty").expect("empty catalog");
        assert!(catalog.worlds().is_empty());

        // 存在的空根行为相同。
        std::fs::create_dir_all(worlds_root(data_dir.path())).expect("create index root");
        let catalog = SaveIndexCatalog::open(data_dir.path(), "corr-empty").expect("empty catalog");
        assert!(catalog.worlds().is_empty());
        assert!(
            crate::list_worlds(&catalog)
                .expect("valid catalog")
                .is_empty()
        );
    }

    #[test]
    fn one_world_is_listed_with_its_decoded_name_and_clock() {
        let data_dir = TempDataDir::new("catalog-one");
        let world_id = world(0x11);
        seed_world(data_dir.path(), world_id, "Verdant Reach", 42, 7);

        let catalog = SaveIndexCatalog::open(data_dir.path(), "corr-one").expect("catalog");
        assert_eq!(
            catalog.worlds(),
            vec![WorldSummary {
                world_id: world_id.to_hex(),
                name: "Verdant Reach".to_string(),
                tick: "42".to_string(),
                revision: "7".to_string(),
            }]
        );

        // 同样的记录通过 `app-api` 的校验，排序后原样存活。
        let listed = crate::list_worlds(&catalog).expect("contract-valid records");
        assert_eq!(listed, catalog.worlds());
    }

    #[test]
    fn every_world_in_the_index_is_listed_once_sorted_by_world_id() {
        let data_dir = TempDataDir::new("catalog-two");
        let low = world(0x01);
        let high = world(0xfe);
        seed_world(data_dir.path(), high, "Later", 3, 1);
        seed_world(data_dir.path(), low, "Earlier", 9, 2);

        let catalog = SaveIndexCatalog::open(data_dir.path(), "corr-two").expect("catalog");
        let listed = crate::list_worlds(&catalog).expect("contract-valid records");

        assert_eq!(listed.len(), 2, "a missing world is a bug, not a skip");
        assert_eq!(listed[0].world_id, low.to_hex());
        assert_eq!(listed[1].world_id, high.to_hex());
        assert_eq!(listed[0].name, "Earlier");
        assert_eq!(listed[0].tick, "9");
    }

    #[test]
    fn corrupt_index_record_is_internal() {
        let data_dir = TempDataDir::new("catalog-corrupt");
        let world_id = world(0x33);
        let index = world_paths(data_dir.path(), world_id).index();
        std::fs::create_dir_all(index.parent().expect("world dir")).expect("create world dir");
        std::fs::write(&index, b"this is not a sqlite database").expect("write garbage index");

        let error = SaveIndexCatalog::open(data_dir.path(), "corr-corrupt")
            .expect_err("a corrupt index must not be skipped");

        assert_eq!(error.code.as_str(), "INTERNAL");
        assert_eq!(error.correlation_id, "corr-corrupt");
        assert!(
            error.message.contains(&world_id.to_hex()),
            "message must name the world: {}",
            error.message
        );
    }

    #[test]
    fn directory_that_is_not_a_world_id_is_internal() {
        let data_dir = TempDataDir::new("catalog-bad-name");
        let bogus = worlds_root(data_dir.path()).join("not-a-world");
        std::fs::create_dir_all(&bogus).expect("create bogus entry");

        let error = SaveIndexCatalog::open(data_dir.path(), "corr-name")
            .expect_err("an unknown directory must not be skipped");
        assert_eq!(error.code.as_str(), "INTERNAL");
        assert!(
            error.message.contains("not-a-world"),
            "message: {}",
            error.message
        );
    }

    #[test]
    fn world_without_a_save_index_is_internal() {
        let data_dir = TempDataDir::new("catalog-no-index");
        let world_id = world(0x44);
        std::fs::create_dir_all(world_paths(data_dir.path(), world_id).root())
            .expect("create world dir");

        let error = SaveIndexCatalog::open(data_dir.path(), "corr-no-index")
            .expect_err("a world with no index must not be listed");
        assert_eq!(error.code.as_str(), "INTERNAL");
        assert!(
            error.message.contains(world_store::WORLD_INDEX_FILE),
            "message must name the missing file: {}",
            error.message
        );
    }

    #[test]
    fn a_world_lives_under_the_data_dir_named_by_its_hex_id() {
        let data_dir = Path::new(r"C:\data\studio");
        let world_id = world(0xab);
        let paths = world_paths(data_dir, world_id);

        // 目录名就是 id，形式与 §5.3 放在
        // wire 上的小写十六进制相同。里面驻留什么文件与子目录是 `world-store` 的契约，因此
        // 该测试断言本 crate 不发明自己的布局。
        assert_eq!(paths.root(), worlds_root(data_dir).join(world_id.to_hex()));
        assert_eq!(
            paths.index(),
            paths.root().join(world_store::WORLD_INDEX_FILE)
        );
        assert_eq!(
            paths.snapshots(),
            paths.root().join(world_store::SNAPSHOT_DIR)
        );
    }
}
