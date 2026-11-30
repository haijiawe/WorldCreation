//! app-api crate 测试用的 fixture。
//!
//! catalog 与投影工作区面对的是*真实的*文件：磁盘上的一个保存索引、
//! 它背后的一个快照、把它们解码出来的那个会话。若某个 fixture 把这些都桩掉，
//! 测的就是另一个程序，所以这些辅助函数通过
//! 文档登记过的接缝写出真实的世界，再让被测代码把它们读回来。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use world_domain::{Revision, Tick, WorldId};
use world_sim::{WorldSession, WorldState};
use world_store::SqliteSaveSink;

use crate::catalog::world_paths;

/// 一个会自己删除的临时 app data 目录。
///
/// 以测试名命名，这样失败后残留的目录可追溯，并且
/// 加上 pid 加一个计数器作为后缀，让并行的测试二进制不会撞名。
#[derive(Debug)]
pub struct TempDataDir {
    path: PathBuf,
}

impl TempDataDir {
    /// 为 `label` 创建一个空的 data 目录。
    pub fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = format!(
            "app-api-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create the temporary data dir");
        Self { path }
    }

    /// 宿主会拿到的那个 data 目录。
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        // 尽力而为：泄漏的临时目录不能让刚刚通过的测试失败。
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// 写出一个带单次已提交保存的世界。
///
/// 它走的是 `WorldSession::new` + `save`，也就是产品所用的同一条路径，因此
/// 产生的索引/快照对，就是真实世界在磁盘上的样子。
pub fn seed_world(
    data_dir: &Path,
    world_id: WorldId,
    name: &str,
    tick: u64,
    revision: u64,
) -> PathBuf {
    seed_world_with(data_dir, world_id, name, tick, revision, |_| {})
}

/// 写出一个带单次已提交保存的世界，并允许调用方填充状态。
///
/// `populate` 在保存提交之前运行，所以它加进去的东西都会出现在
/// 生产读取方看到的快照里。它之所以存在，是因为 `WorldState::default()` 没有居民：
/// 任何要找 *being* 的东西都需要 fixture，而 fixture 必须走与真实
/// 世界相同的保存路径，否则测试证明的就是另一个
/// program.
pub fn seed_world_with(
    data_dir: &Path,
    world_id: WorldId,
    name: &str,
    tick: u64,
    revision: u64,
    populate: impl FnOnce(&mut WorldState),
) -> PathBuf {
    let paths = world_paths(data_dir, world_id);
    let sink =
        SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open a fresh save index");

    let mut world = WorldState::default();
    world.meta.world_id = world_id;
    world.meta.name = name.to_string();
    world.meta.tick = Tick::new(tick);
    world.meta.revision = Revision::new(revision);
    populate(&mut world);

    let registry = world_sim::default_registry().expect("build the default registry");
    let mut session = WorldSession::new(world, registry, sink);
    session.save().expect("commit the seed save");

    world_paths(data_dir, world_id).index()
}

/// 把某个世界的最新保存加载成一个活会话，供需要状态本身的测试使用。
pub fn load_world(data_dir: &Path, world_id: WorldId) -> WorldSession<SqliteSaveSink> {
    let paths = world_paths(data_dir, world_id);
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
        .expect("open the seeded save index");
    let registry = world_sim::default_registry().expect("build the default registry");
    WorldSession::open(world_id, registry, sink).expect("reopen the seeded world")
}
