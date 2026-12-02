//! 一个世界存档数据的规范磁盘布局（`docs/05` §9.1）。
//!
//! ```text
//! <app_data>/worlds/<world_id>/
//! ├─ world.sqlite
//! ├─ narrative.sqlite        (side channel, see [`NARRATIVE_FILE`])
//! ├─ growth/journal.jsonl    (growth export, see [`GROWTH_DIR`])
//! ├─ growth/names.json
//! ├─ snapshots/<blake3>.wcsnap
//! ├─ inputs/<first>-<last>.wcin
//! ├─ exports/
//! ├─ logs/
//! └─ artifacts/
//! ```
//!
//! 偏差：`narrative.sqlite` 与 `narrative-archive.bin` 都没有出现在上面的目录树中，
//! 因为两者都是在 `docs/05` 9.1 写成之后才引入的。前者是散文旁路
//! （JOB-0009）；后者是叙事日志的归档前缀（JOB-0073，
//! OPEN-25）。下面的契约测试只断言 `docs/05` 保证的名字，因此既不固定
//! 哪个字面量；每个文件各有自己的测试。
//!
//! # 本模块为何存在
//!
//! 那棵目录树里的名字只属于一个 crate：本 crate。`docs/dependency-rules.json`
//! 给 `world-store` 指定了 `database_scope: world_only`，这意味着没有其它模块可以打开
//! 世界数据库——而 `just check-boundaries` 强制了更强的形式：没有其它
//! 模块甚至可以*命名*那个数据库文件。
//!
//! 这条规则是对的，但过去让调用方没有合法方式来构造他们必须传给
//! [`crate::SqliteSaveSink::open`] 的路径。结果可以预料：`studio-host` 和
//! `worldctl` 各自声明了 `const INDEX_FILE: &str = "world.sqlite"`，重复了
//! 所有者 crate 已有的知识，边界检查器把两者都标了出来。重复
//! 字面量才是真正的缺陷；检查器只是发现了它。
//!
//! 因此布局只在这里定义一次，调用方使用 [`WorldPaths`]。如果布局将来改变，
//! 只改一处，所有调用方随之更新。

use std::path::{Path, PathBuf};

/// 应用数据根下为每个世界存放一个目录的目录。
pub const WORLDS_DIR: &str = "worlds";

/// 每个世界的 SQLite 存档索引，相对于世界目录。
///
/// 这是整个工作区中唯一写下这个名称的地方。为何如此重要，见模块文档。
///
pub const WORLD_INDEX_FILE: &str = "world.sqlite";

/// 每个世界用于存放模型生成散文的旁路，相对于世界目录。
///
/// 与 [`WORLD_INDEX_FILE`] 不同，这个文件是**增量的**：它不包含模拟读取的任何内容，
/// 因此没有它的世界目录仍是完整的世界，删除它只丢散文而不丢存档。
/// 散文为何不能放进 `WorldState`，见 [`crate::narrative`]。
///
/// 偏差：`docs/05` §9.1 画上面的目录树时没有这个文件，因为旁路是在该文档之后
/// 才引入的；该说明记录在
/// `jobs/JOB-0009-being-and-narrative/verification.md` §11。下面的契约测试只断言
/// `docs/05` 保证的名字，因此这里没有它。
pub const NARRATIVE_FILE: &str = "narrative.sqlite";

/// 应用数据根下存放 agent 运行时自身文件的目录。
///
/// 刻意不放在 `worlds/` 之下：agent 数据库属于应用，而不属于某一个
/// 世界；`docs/05` §9.3 给它单独的文件，这样丢失 agent 旁路永远不会
/// 连带毁掉世界存档。
pub const AGENT_DIR: &str = "agent";

/// agent 运行时自身的 SQLite 数据库，相对于 [`AGENT_DIR`]。
///
/// 这是整个工作区中唯一写下这个名称的地方，原因与 [`WORLD_INDEX_FILE`] 相同：
/// 调用方中的第二份字面量正是边界检查器要发现的缺陷。
/// 调用方使用 [`AgentPaths::database`]。
///
/// 偏差：`docs/05` §9.3 只承诺 agent 在世界目录之外拥有*一个*数据库，
/// 而 `docs/09` OPEN-22 让本批次声明所有者。这里记录的所有者是 `world-store`——
/// 唯一被允许打开 SQLite 的模块
/// （`docs/dependency-rules.json`：`world-store` 是唯一的 `world_only` 作用域，而
/// `agent-runtime` 是 `io_free`）。这对运行时的意义见 [`crate::agent`]。
pub const AGENT_DB_FILE: &str = "agent.sqlite";

/// 应用数据根下存放用户自定义内容包的目录名（JOB-0105）。
///
/// 和 [`WORLDS_DIR`]、[`AGENT_DIR`] 平级，**不**放在某个世界目录里面：一个内容包可以
/// 被多个世界共用，而一个世界目录只能表达"这个世界的存档"，把包塞进去会让"删掉一个世界"
/// 顺带删掉别人正在用的定义。
///
/// 这里只写目录名，不决定目录里怎么排布：内容包自身的文件清单由 `world-content` 的
/// `manifest.json` 说了算，本 crate 不解析它，也不碰它。
pub const CONTENT_PACKS_DIR: &str = "content-packs";

/// 存放按内容寻址的快照文件的子目录，相对于世界目录。
pub const SNAPSHOT_DIR: &str = "snapshots";

/// 存放重放输入段的子目录，相对于世界目录。
pub const INPUT_DIR: &str = "inputs";

/// 存放本地访问控制的子目录，相对于世界目录。
///
/// 它保存的是“谁能写这个世界”的本地声明，不是世界状态；删除它只会回到 R63 的
/// 进程级角色，不会改变任何快照或命令日志。
pub const ACCESS_DIR: &str = "access";

/// 世界本地用户目录的文件名，位于 [`ACCESS_DIR`]。
pub const ACCESS_USERS_FILE: &str = "users.json";

/// 存放面向用户的导出文件的子目录，相对于世界目录。
pub const EXPORT_DIR: &str = "exports";

/// 存放每个世界日志的子目录，相对于世界目录。
pub const LOG_DIR: &str = "logs";

/// 存放派生制品的子目录，相对于世界目录。
pub const ARTIFACT_DIR: &str = "artifacts";

/// 存放成长日志导出的子目录，相对于世界目录。
///
/// 与 [`EXPORT_DIR`] 一样，这个目录不包含模拟读取的任何内容：它是为应用之外的
/// 读取者（训练流水线的 `growth.py`）写的，因此没有它的世界目录仍是完整的世界，
/// 删除它也不会丢存档。它是目录而不是单个文件，因为日志从不单独出现——
/// 没有名称索引它就没有意义，消费者把两者作为一个归档一起读取
/// （`read_growth_archive`）。
pub const GROWTH_DIR: &str = "growth";

/// 成长日志，每行一条 JSON 记录，相对于 [`GROWTH_DIR`]。
///
/// 名称不是随意的：消费者会在传给它的归档目录下递归匹配 `*.jsonl`，
/// 而 `names.json` 会以该精确名称从同一目录读取。
pub const GROWTH_JOURNAL_FILE: &str = "journal.jsonl";

/// 成长日志旁边的标识符索引，相对于 [`GROWTH_DIR`]。
///
/// 它承载日志记录不得重复拼写的真实名称：消费者从整个归档构建一份
/// 脱敏字典，逐记录拷贝既更大，又会成为
/// 第二个真相来源。
pub const GROWTH_NAMES_FILE: &str = "names.json";

/// 快照文件的扩展名（`docs/10` §2.3 描述的容器）。
pub const SNAPSHOT_SUFFIX: &str = ".wcsnap";

/// 重放输入段的扩展名。
pub const INPUT_SUFFIX: &str = ".wcin";

/// 一个世界存档数据的已解析路径。
///
/// 从世界目录（[`WorldPaths::new`]）或应用数据根加世界 id（[`WorldPaths::under_data_dir`]）
/// 构造一次，然后把 `index()` / `snapshots()` 传给 [`crate::SqliteSaveSink::open`]。
/// 这里不触碰文件系统：创建目录是调用方的职责，
/// 因为只想*读取*已有世界的调用方不该创建一个世界。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldPaths {
    root: PathBuf,
}

impl WorldPaths {
    /// 指向一个已有的世界目录。
    ///
    /// 该目录不会被创建，也不要求它已经存在。
    #[must_use]
    pub fn new(world_dir: impl Into<PathBuf>) -> Self {
        Self {
            root: world_dir.into(),
        }
    }

    /// 指向 `<data_dir>/worlds/<world_id>`。
    ///
    /// `world_id` 是磁盘上使用的十六进制形式（`world_domain::WorldId::to_hex`），不是原始
    /// 字节：目录名是稳定的、便于人工 diff 的形式。
    #[must_use]
    pub fn under_data_dir(data_dir: impl AsRef<Path>, world_id: &str) -> Self {
        Self::new(data_dir.as_ref().join(WORLDS_DIR).join(world_id))
    }

    /// 世界自身的目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/world.sqlite`——存档索引。传给 [`crate::SqliteSaveSink::open`]。
    #[must_use]
    pub fn index(&self) -> PathBuf {
        self.root.join(WORLD_INDEX_FILE)
    }

    /// `<root>/snapshots`——快照目录。传给 [`crate::SqliteSaveSink::open`]。
    #[must_use]
    pub fn snapshots(&self) -> PathBuf {
        self.root.join(SNAPSHOT_DIR)
    }

    /// `<root>/narrative.sqlite`——模型生成散文的旁路。
    ///
    /// 传给 [`crate::NarrativeStore::open`]。刻意不放进 [`Self::index`]：存档
    /// 索引是有自身 schema 历史的持久化协议，散文绝不能
    /// 连带毁掉存档。
    #[must_use]
    pub fn narratives(&self) -> PathBuf {
        self.root.join(NARRATIVE_FILE)
    }

    /// `<root>/narrative-archive.bin`——叙事日志的归档前缀。
    ///
    /// 传给 [`crate::ArchiveFile::open_or_create`]。该名字放在
    /// [`crate::archive::ARCHIVE_FILE`]，好让本方法与打开它的读取方不会
    /// 分歧；没有其它模块拼出它，正如 [`Self::index`]。
    ///
    /// 归档既不是快照也不是旁路：它保存世界仍拥有但不再保存在内存中的事件。
    /// 丢失它会丢失可重放的历史，因此它放在存档索引旁边，
    /// 而不是 `artifacts/` 或 `exports/` 中。
    #[must_use]
    pub fn archive(&self) -> PathBuf {
        self.root.join(crate::archive::ARCHIVE_FILE)
    }

    /// `<root>/narrative-archive.idx`——归档旁边的块索引。
    ///
    /// 派生数据：可随时删除，下一个读取器会通过对归档的一次扫描从归档本身重建它。
    /// 它存在是为了让历史分页不必存在。
    #[must_use]
    pub fn archive_index(&self) -> PathBuf {
        self.root.join(crate::archive::INDEX_FILE)
    }

    /// `<root>/inputs`——重放输入段。
    #[must_use]
    pub fn inputs(&self) -> PathBuf {
        self.root.join(INPUT_DIR)
    }

    /// `<root>/access/users.json`——世界本地用户目录（R67）。
    ///
    /// 这是可选的旁路：文件不存在时，调用方沿用进程级 `WORLD_ACCESS_ROLE`。
    #[must_use]
    pub fn access_users(&self) -> PathBuf {
        self.root.join(ACCESS_DIR).join(ACCESS_USERS_FILE)
    }

    /// `<root>/exports`——面向用户的导出。
    #[must_use]
    pub fn exports(&self) -> PathBuf {
        self.root.join(EXPORT_DIR)
    }

    /// `<root>/logs`——每个世界的日志。
    #[must_use]
    pub fn logs(&self) -> PathBuf {
        self.root.join(LOG_DIR)
    }

    /// `<root>/artifacts`——派生制品。
    #[must_use]
    pub fn artifacts(&self) -> PathBuf {
        self.root.join(ARTIFACT_DIR)
    }

    /// `<root>/growth`——成长日志导出及其名称索引。
    ///
    /// 该目录是日志及其名称文件所在之处，因此两个名字由拥有布局的 crate 拼接，
    /// 而不是由导出器拼接。这里不创建任何东西：从未导出过的世界没有这样的目录，
    /// 正如 `exports/`。
    #[must_use]
    pub fn growth_dir(&self) -> PathBuf {
        self.root.join(GROWTH_DIR)
    }

    /// 创建本 crate 会写入的布局中的每个目录（root、`snapshots`）。
    ///
    /// `inputs/`、`exports/`、`logs/` 和 `artifacts/` 属于其它写入方，因此这里不创建它们；
    /// 一个从未运行的 crate 不应留下暗示它运行过的目录。
    ///
    /// # Errors
    ///
    /// 目录无法创建时返回底层的 [`std::io::Error`]。
    pub fn create_save_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        std::fs::create_dir_all(self.snapshots())?;
        Ok(())
    }
}

/// agent 运行时自身数据的已解析路径（`<app_data>/agent/`）。
///
/// 与 [`WorldPaths`] 对应，用于那个不属于世界的数据库：审批队列的文件。
/// 这里同样不触碰文件系统，原因与 [`WorldPaths`] 相同：
/// 只想报告文件*将*在哪里的调用方不应创建它。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPaths {
    root: PathBuf,
}

impl AgentPaths {
    /// 指向 `<data_dir>/agent`。
    ///
    /// # 示例
    ///
    /// ```
    /// use std::path::{Path, PathBuf};
    ///
    /// use world_store::layout::AgentPaths;
    ///
    /// let paths = AgentPaths::under_data_dir(Path::new("data"));
    /// assert_eq!(paths.database(), PathBuf::from("data/agent/agent.sqlite"));
    /// ```
    #[must_use]
    pub fn under_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self {
            root: data_dir.as_ref().join(AGENT_DIR),
        }
    }

    /// 目录本身。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/agent.sqlite`——传给 [`crate::AgentStore::open`]。
    #[must_use]
    pub fn database(&self) -> PathBuf {
        self.root.join(AGENT_DB_FILE)
    }

    /// 创建数据库所在的目录。
    ///
    /// # Errors
    ///
    /// 目录无法创建时返回底层的 [`std::io::Error`]。
    pub fn create_dir(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_matches_the_documented_tree() {
        // `docs/05` §9.1。这些字面量就是契约；如果文档改变，这个测试就是
        // 发现它的地方，因为工作区里没有别处可以拼出它们。
        assert_eq!(WORLDS_DIR, "worlds");
        assert_eq!(WORLD_INDEX_FILE, "world.sqlite");
        assert_eq!(SNAPSHOT_DIR, "snapshots");
        assert_eq!(INPUT_DIR, "inputs");
        assert_eq!(EXPORT_DIR, "exports");
        assert_eq!(LOG_DIR, "logs");
        assert_eq!(ARTIFACT_DIR, "artifacts");
        assert_eq!(SNAPSHOT_SUFFIX, ".wcsnap");
        assert_eq!(INPUT_SUFFIX, ".wcin");
    }

    #[test]
    fn under_data_dir_puts_the_world_where_the_document_says() {
        let paths = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert_eq!(paths.root(), Path::new("data/worlds/0123456789abcdef"));
        assert_eq!(
            paths.index(),
            PathBuf::from("data/worlds/0123456789abcdef/world.sqlite")
        );
        assert_eq!(
            paths.snapshots(),
            PathBuf::from("data/worlds/0123456789abcdef/snapshots")
        );
        assert_eq!(
            paths.inputs(),
            PathBuf::from("data/worlds/0123456789abcdef/inputs")
        );
    }

    #[test]
    fn the_side_channel_is_its_own_file_beside_the_save_index() {
        let paths = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert_eq!(NARRATIVE_FILE, "narrative.sqlite");
        assert_eq!(
            paths.narratives(),
            PathBuf::from("data/worlds/0123456789abcdef/narrative.sqlite")
        );
        assert_ne!(
            paths.narratives(),
            paths.index(),
            "prose must not share a file with the save index"
        );
    }

    #[test]
    fn the_archive_sits_beside_the_save_index_and_never_in_it() {
        let paths = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert_eq!(
            paths.archive(),
            PathBuf::from("data/worlds/0123456789abcdef/narrative-archive.bin")
        );
        assert_ne!(
            paths.archive(),
            paths.index(),
            "archived history must not share a file with the save index"
        );
        assert_ne!(
            paths.archive(),
            paths.narratives(),
            "archived history must not share a file with the prose side channel"
        );
        assert_eq!(
            paths.archive().parent(),
            Some(paths.root()),
            "the archive is a sibling of world.sqlite, not a nested directory"
        );
    }

    #[test]
    fn create_save_dirs_creates_only_what_this_crate_writes() {
        let root = std::env::temp_dir().join(format!(
            "world-store-layout-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let paths = WorldPaths::new(&root);
        paths.create_save_dirs().expect("create layout dirs");
        assert!(paths.root().is_dir());
        assert!(paths.snapshots().is_dir());
        // 属于其它写入方：本 crate 不得创建它们。
        assert!(!paths.inputs().exists());
        assert!(!paths.exports().exists());
        assert!(!paths.logs().exists());
        assert!(!paths.artifacts().exists());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_growth_export_is_a_directory_beside_the_save_index() {
        let paths = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert_eq!(GROWTH_DIR, "growth");
        assert_eq!(GROWTH_JOURNAL_FILE, "journal.jsonl");
        assert_eq!(GROWTH_NAMES_FILE, "names.json");
        assert_eq!(
            paths.growth_dir(),
            PathBuf::from("data/worlds/0123456789abcdef/growth")
        );
        assert_ne!(
            paths.growth_dir(),
            paths.index(),
            "an export must never be able to take the save down with it"
        );

        // 导出器创建这个目录；本 crate 自己的存档布局不得创建，原因与不创建 `exports/`
        // 相同。
        let root = std::env::temp_dir().join(format!(
            "world-store-growth-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let scratch = WorldPaths::new(&root);
        scratch.create_save_dirs().expect("create layout dirs");
        assert!(
            !scratch.growth_dir().exists(),
            "a world that was never exported has no growth directory"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_agent_database_lives_beside_the_worlds_and_never_inside_one() {
        let agent = AgentPaths::under_data_dir(Path::new("data"));
        assert_eq!(AGENT_DIR, "agent");
        assert_eq!(AGENT_DB_FILE, "agent.sqlite");
        assert_eq!(agent.root(), Path::new("data/agent"));
        assert_eq!(
            agent.database(),
            PathBuf::from("data/agent/agent.sqlite"),
            "the approval queue's file is named in exactly one place"
        );

        let world = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert!(!agent.database().starts_with(world.root()));
        assert_ne!(agent.database(), world.index());
    }

    /// 用户自定义内容包放在应用数据根下，和 `worlds/`、`agent/` 平级。
    ///
    /// 断言三件事：字面量只在这里写一次、它不在任何世界目录里面、它和存档目录不重名。
    #[test]
    fn content_packs_live_beside_the_worlds_and_never_inside_one() {
        assert_eq!(CONTENT_PACKS_DIR, "content-packs");

        let packs = Path::new("data").join(CONTENT_PACKS_DIR);
        assert_eq!(packs, Path::new("data/content-packs"));

        // 一个包可以被多个世界共用，所以它不能挂在某一个世界目录下面：删掉那个世界
        // 就会连带删掉别的世界正在用的定义。
        let world = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert!(!packs.starts_with(world.root()));

        // 也不能和 worlds/ 撞名，否则"包"和"存档"在盘上就无法区分。
        assert_ne!(packs, Path::new("data").join(WORLDS_DIR));
    }
}
