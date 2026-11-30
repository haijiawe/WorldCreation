//! 保存接缝：持久化端口及其实现。
//!
//! `world-sim` 不得触碰数据库或文件。有两条规则强制这一点：
//! 确定性扫描禁止 tick 路径上的 IO，而 `docs/dependency-rules.json`
//! 禁止该 crate 内使用 `rusqlite`（`world-store` 拥有数据库，见其
//! `database_scope`）。因此端口放在这里，紧邻容器格式与它所描述的索引，
//! `world-sim` 中的会话驱动它，却无需知道 SQLite 的存在。
//! [`sqlite::SqliteSaveSink`] 就是该实现：容器
//! 保存字节，索引表保存指针，而本模块定义两者之间的
//! 接缝。
//!
//! # 两步提交以及顺序为何固定
//!
//! 一次保存是两个操作，绝不是一个：
//!
//! 1. [`SaveSink::write_snapshot`] 把快照字节写到按内容寻址的路径，
//!    返回一个 [`SnapshotRef`] 描述落盘的内容。
//! 2. [`SaveSink::commit_pointer`] 在一个事务中记录该快照现在是
//!    世界当前的存档。
//!
//! 指针在字节**之后**提交，因为快照才是真相，而指针只是它的索引：
//! 指向不存在字节的指针无法恢复，而
//! 没有指针的字节只是一个孤儿，后续清理可以丢弃。`docs/04-contracts-and-verification.md`
//! 中的 `S1` 会在这两步之间杀死进程，而世界仍必须能从上一代加载。
//!
//!
//! 保留上一代是契约的一部分，而非锦上添花：它让崩溃窗口无需日志即可存活。
//! 因此 [`SaveSink::latest_save`] 与 [`SaveSink::previous_save`] 是两个不同的问题，
//! 一个无法区分它们的 sink 就无法实现 S1。
//!
//!
//! # 顺序不变量，以及由谁强制
//!
//! 上面的顺序是 sink **必须强制**的规则，而不是信任调用方遵守的约定。
//! [`SaveSink::commit_pointer`] 接受调用方构造的 [`SaveMeta`]，因此在记录指针之前，
//! 它必须证明指针所描述的字节确实存在：
//! `meta.snapshot.path` 处的文件必须存在，其载荷长度必须等于
//! `meta.snapshot.payload_len`，且其载荷必须哈希为 `meta.snapshot.payload_hash`。
//! 任一检查失败时，sink 必须以 [`SaveError::PointerWithoutBytes`] 拒绝，
//! 并保持索引不变——包括代次计数器，这样修复字节后可以在同一代次重试提交。
//!
//! 这种拒绝把文字上的顺序变成一个性质：存在的指针意味着其字节在提交时存在且匹配，
//! 因此读取方唯一需要挺过的崩溃是“字节已归档，指针尚未写入”。
//!
//!
//! 绑定依据的是**内容**，而非来源。[`SnapshotRef`] 不携带令牌，因此任何 sink 都无法
//! 判断一个 [`SaveMeta`] 是否来自它自己的 [`SaveSink::write_snapshot`]；它也
//! 不需要这么做。它接受的 meta 必须描述磁盘上的字节，而手工组装、但确实描述了这些字节的 meta，
//! 与 sink 自己产生的 meta 同样可信。一个不指向任何东西、或指向不同字节的 meta，
//! 无论来自哪里都会被拒绝。
//!
//! # 保留下限
//!
//! [`SaveSink::previous_save`] 承载关键职责，因此 trait 设定了下限，而不是把保留策略
//! 留给实现：只要曾提交过第二代，至少 [`MINIMUM_RETAINED_GENERATIONS`] 代
//! 必须保持可读——当前一代及其紧邻的上一代。
//! sink 可以保留更多（SQLite sink 保留三代），但不得为了省空间裁剪上一代，
//! 因为那一代正是 `S1` 在写字节与提交指针之间发生崩溃后要加载的。
//! 一个只保留最新行的 sink 会满足本契约的其它每一句话，却仍会丢失世界。
//!
//!
//! # 已知限制：失败的 `commit_pointer` 结果未知
//!
//! 两阶段提交无法让第二阶段从调用方视角看是原子的：指针提交可能在事务已提交**之后**失败。
//! [`sqlite::SqliteSaveSink`] 就有一个实例：它用 `synchronous=FULL` 提交行，
//! 然后把 pragma 放宽回 `NORMAL`；如果第二步失败，即使行已持久化，`commit_pointer` 也会返回错误。
//! 因此 [`SaveError`] 目前**没有** `UnknownOutcome` 变体，调用方不得把
//! “`commit_pointer` 返回错误”解读为“指针没有移动”。
//!
//!
//! 之所以推迟，是因为在关键之处答案目前可恢复：唯一能在失败提交后存活的调用方是会话，
//! 它的恢复路径（`load_generation` / `load_previous`）在再次保存前会通过
//! [`SaveSink::latest_save`] 重新读取索引。
//! 这次重读回答了问题——代次要么前进了，要么没有——所以一个专用变体不会携带调用方尚无法获得的信息，
//! 代价却是每个 sink 都必须处理的新公开变体。代价是一条已经失败的路径上多一次索引读取。
//!
//!
//!
//! 当调用方必须**在不重读索引的情况下**区分“未提交”与“可能已提交”时，该变体就成为必需：
//! 一个不得重复写快照的重试循环、一个实际已保存时不得提供“重试”的 UI，或
//! 一个不再持有可读索引句柄的写入方。
//! 当这样的调用方出现时，添加 `SaveError::UnknownOutcome { path, reason }`，在
//! [`SaveError::is_retryable`] 中将其标记为**不可重试**（盲目重试可能双重提交），
//! 并要求重试前重读索引。在那之前，缺失是刻意的，记录在这里，
//! 而不是藏在泛化的 [`SaveError::Index`] 背后，这样下一个读者遇到这个缺口时会带着推理。
//!
//!

pub mod sqlite;

use world_domain::{Revision, SchemaVersion, Tick, WorldId};

pub use sqlite::SqliteSaveSink;

/// 每个 [`SaveSink`] 都必须遵守的保留下限。
///
/// 只要某个世界曾提交过第二代，最新一代及其紧邻的上一代都必须保持可读：
/// [`SaveSink::latest_save`] 与 [`SaveSink::previous_save`] 对该世界都必须返回 `Some`。
/// 保留更多是允许的——[`sqlite::RETAINED_GENERATIONS`] 是 3——但保留更少违反契约，
/// 因为上一代是让两步提交中的崩溃窗口得以存活的退路（见模块文档）。
///
///
pub const MINIMUM_RETAINED_GENERATIONS: usize = 2;

/// 一个已落盘的快照。
///
/// 哈希作用于**未压缩载荷**，与 `world-store` 的容器格式一致
/// （见 `docs/05-domain-runtime-contracts.md` §9.2），因此读取方无需知道是哪个编解码器
/// 产生的，也能校验字节。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotRef {
    /// 快照文件路径，相对于保存根目录。
    pub path: String,
    /// 未压缩载荷的 `blake3`。
    pub payload_hash: [u8; 32],
    /// 载荷字节长度，不含任何容器封装。
    pub payload_len: u64,
    /// 载荷写入时使用的 schema 版本。
    pub schema_version: SchemaVersion,
}

/// 存档索引的一行：某个世界的当前快照是哪个，以及在哪里。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveMeta {
    /// 该存档所属的世界。
    pub world_id: WorldId,
    /// 拍摄快照时的 tick。
    pub tick: Tick,
    /// 拍摄快照时世界所处的修订号。
    pub revision: Revision,
    /// 字节所在位置。
    pub snapshot: SnapshotRef,
    /// 世界内单调递增的存档计数器，从 1 开始。
    ///
    /// 不是时间戳：tick 路径不得读取时钟，而“哪个存档更新”必须只凭索引就能回答。
    ///
    pub generation: u64,
}

/// 保存或加载时可能出错的一切。
///
/// 每个变体都有确定的重试分类，通过 [`SaveError::is_retryable`] 暴露；
/// 未做出该决定的新变体会在本 crate 的测试中编译失败。
///
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// 快照 IO 操作因 OS 报告为永久性的原因失败：文件缺失、
    /// 拒绝访问或磁盘已满。
    #[error("snapshot io failed for {path}: {reason}")]
    Io {
        /// 涉及的路径。
        path: String,
        /// 底层原因。
        reason: String,
    },
    /// IO 或索引操作因可能自行消除的原因失败：共享或锁冲突、
    /// 被中断或会阻塞的调用，或数据库繁忙。
    ///
    /// 这是唯一可重试的变体。重试同一操作可能无需任何其它改变就成功；
    /// 其它每个变体都描述一个必须先修复的状态。
    ///
    /// 可重试**不**意味着“可以盲目重跑 `commit_pointer`”：报告错误的提交可能已经生效。
    /// 重试前请重读索引；见模块的已知限制说明。
    ///
    #[error("save step failed transiently for {path}: {reason}; retrying may succeed")]
    Transient {
        /// 涉及的路径，或存储名称。
        path: String,
        /// 底层原因，包括 OS 错误种类。
        reason: String,
    },
    /// 容器被以存储层拒绝的方式写入或损坏。
    #[error("snapshot rejected: {reason}")]
    Corrupt {
        /// 底层原因。
        reason: String,
    },
    /// 索引（数据库）以重试无法修复的方式失败：schema 不匹配、损坏的行、过期的代次。
    ///
    #[error("save index failed: {reason}")]
    Index {
        /// 底层原因。
        reason: String,
    },
    /// 该世界没有存档。
    #[error("no save for world {world}")]
    NotFound {
        /// 被查询的世界。
        world: WorldId,
    },
    /// 快照比本构建能读取的版本更旧。
    #[error("snapshot schema {found} is not supported (supported: up to {supported})")]
    UnsupportedSchema {
        /// 容器中发现的版本。
        found: u32,
        /// 本构建能读取的最高版本。
        supported: u32,
    },
    /// 指针未描述存在且匹配的字节，因此未被记录。
    ///
    /// 当快照文件缺失、其载荷长度与 [`SnapshotRef`] 不一致，或其载荷未哈希为记录的哈希时，
    /// [`SaveSink::commit_pointer`] 返回此错误。它命名的是指针的路径而非解析后的文件，
    /// 以便调用方与其传入的 [`SaveMeta`] 比较；它是终态错误：必须写入字节
    /// （或修正 meta）后同一提交才能成功。
    ///
    #[error("refusing to commit a pointer for {path}: {reason}")]
    PointerWithoutBytes {
        /// 指针的快照路径，如 [`SaveMeta`] 中记录。
        path: String,
        /// 哪项检查失败以及字节实际包含什么。
        reason: String,
    },
    /// 叙事归档无法写入，因此放弃本次保存。
    ///
    /// 当文件无法创建、追加或校验时，[`SaveSink::archive`] 返回此错误。
    /// 它刻意**不是**快照失败：状态未被修改（归档是 plan/commit 对，提交只在本次调用成功后运行），
    /// 因此世界的可加载性与尝试前完全相同；归档路径恢复可写后可以重试保存。
    ///
    ///
    #[error("narrative archive failed for {path}: {reason}")]
    Archive {
        /// 涉及的归档路径。
        path: String,
        /// 底层原因，包括哪项检查失败。
        reason: String,
    },
}

impl SaveError {
    /// 重试*同一*操作是否能在无其它改变的情况下成功。
    ///
    /// 分类在错误构造时就已决定，因为证据（OS 错误种类、SQLite 结果码）在调用方只看到错误时已不复存在。
    /// 逐变体规则：
    ///
    ///
    /// | 变体 | 可重试 | 原因 |
    /// | --- | --- | --- |
    /// | [`SaveError::Transient`] | 是 | 锁、共享冲突、中断的调用或繁忙索引：另一方可能消失 |
    /// | [`SaveError::Io`] | 否 | OS 判定为永久（文件缺失、拒绝访问、磁盘已满） |
    /// | [`SaveError::Corrupt`] | 否 | 坏字节不会自愈 |
    /// | [`SaveError::Index`] | 否 | 结构性：schema 不匹配、损坏行、过期代次 |
    /// | [`SaveError::NotFound`] | 否 | 没有可重试的存档 |
    /// | [`SaveError::UnsupportedSchema`] | 否 | 无论重试多少次本构建都读不了 |
    /// | [`SaveError::PointerWithoutBytes`] | 否 | 指针未描述存在且匹配的字节 |
    /// | [`SaveError::Archive`] | 否 | 必须先修复归档路径、文件的世界 id 或其链；修复后保存仍可重试 |
    ///
    /// 可重试意味着“操作以后可能成功”，而不是“现在重跑”：[`SaveSink::commit_pointer`] 的可重试失败
    /// 可能仍已提交，因此请先重读索引（见模块的已知限制说明）。
    ///
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Transient { .. })
    }
}

/// 会话驱动的持久化端口。
///
/// 实现者拥有字节与索引；会话拥有状态机。sink 可以慢（S1 测的是崩溃行为，而非吞吐量），
/// 但必须精确：成功的 [`Self::commit_pointer`] 意味着存档已持久化且可加载。
///
///
/// # 实现者义务
///
/// 这些是对 sink 的要求，而非给调用方的建议：
///
/// 1. **字节先于指针，且持久化。** [`Self::write_snapshot`] 在快照字节进入稳定存储前不得返回
///    （确切义务见其文档），而 [`Self::commit_pointer`] 只能在此之后记录指针。
///
/// 2. **用字节校验指针。** [`Self::commit_pointer`] 必须拒绝以下 [`SaveMeta`]：快照文件缺失、
///    长度与 `meta.snapshot.payload_len` 不一致，或字节未哈希为 `meta.snapshot.payload_hash`
///    ——以 [`SaveError::PointerWithoutBytes`] 拒绝，并保持索引不变。
///
/// 3. **保持至少两代。** [`MINIMUM_RETAINED_GENERATIONS`] 是契约而非目标；见 [`Self::previous_save`]。
///
/// 4. **诚实地分类失败。** 把每个失败分派到 [`SaveError::is_retryable`] 表，
///    而不是把瞬时锁报成永久、或把永久失败报成可重试。
///
pub trait SaveSink {
    /// 读取本世界归档的叙事事件记录，前提是该 sink 维护了归档。
    ///
    /// 会话在加载快照时调用它，并拒绝采纳一个 `archive_digest` 无法由这些记录重现的世界：
    /// 一个声称存在却读不出的归档，就是一个无法回放的世界，静默继续会删除历史（OPEN-25）。
    ///
    /// `None` 表示“没有归档文件”，只有在状态完全未声明归档时才可接受
    /// （`narrative.archive_digest == [0; 32]`）。这个区分由调用方完成；
    /// 对于一个存在但属于其它世界的文件返回 `Ok(None)` 是不允许的——那应报 [`SaveError::Archive`]。
    ///
    /// # 错误
    ///
    /// 当文件存在但无法读取或无法通过结构校验时，返回 [`SaveError::Archive`]。
    ///
    /// 默认实现返回 `None`：它是默认 [`Self::archive`] 拒绝行为的对应一半，
    /// 而调用方的摘要校验保证它不会被滥用。
    fn read_archive(
        &self,
        _world_id: WorldId,
    ) -> Result<Option<Vec<crate::archive::ArchivedEvent>>, SaveError> {
        Ok(None)
    }

    /// 将 `payload` 作为一个快照写入，并返回它落盘的位置。
    ///
    /// 不得修改索引：已写入但从未提交的快照，按设计就是一个孤儿。
    ///
    /// # 持久化义务
    ///
    /// 在快照的每一个字节都进入**稳定存储**之前，本次调用不得返回 [`SnapshotRef`]：
    /// 写入容器、冲刷它、对文件执行 `sync_all`/`fsync`，并在“重命名的目录项
    /// 离开它就不持久”的平台上，同样 fsync 所在目录。
    /// [`sqlite::SqliteSaveSink`] 从容器写入器获得文件级 fsync，并在 unix 上补上目录 fsync；
    /// 它在模块文档中说明了 Windows 目标留下的那一处偏差。
    ///
    /// 因此返回一个 [`SnapshotRef`] 就是一份承诺：这些字节能在断电后存活。
    /// 正是这份承诺，让 [`Self::commit_pointer`] 得以把“保存成功”定义为“已持久化且可加载”：
    /// 指针在第二步写入，而只有当第一步不会因断电而被撤销时，它才有意义。
    ///
    /// 它防范的是一种具体且不可恢复的失败：若提交指针时，快照字节在机器断电时仍在
    /// 写回缓存中，重启后索引就会指向一个缺失或被截断的文件——*指针在、字节没了*。
    /// 仅靠顺序无法防范这一点；顺序加上本义务才能，因为“有字节而无指针”只是一个
    /// 无害的孤儿，而“指向缺失字节的指针”则是一个丢失的世界。
    ///
    /// # 错误
    ///
    /// 当字节无法写入或容器拒绝它们时，返回 [`SaveError`]。
    fn write_snapshot(
        &mut self,
        world_id: WorldId,
        tick: Tick,
        revision: Revision,
        payload: &[u8],
    ) -> Result<SnapshotRef, SaveError>;

    /// 将 `records` 追加到本世界的叙事归档文件，并返回该文件现在携带的链摘要。
    ///
    /// 这是保留策略中负责持久化的一半：叙事日志只保留有界的活跃尾部，
    /// 最旧的持久事件转移到这里而非被丢弃（OPEN-25）。会话在改动状态**之前**调用它，
    /// 因此这里的失败会让世界的可加载性与之前完全一致：见 [`SaveError::Archive`]。
    ///
    /// # sink 必须保证什么
    ///
    /// 1. 记录通过 [`crate::archive`] 打开的文件追加，而不是另起炉灶重写：
    ///    [`crate::archive::ArchiveFile::open_or_create`] 会拒绝属于其它世界的文件，
    ///    因此一个错误或损坏的归档会以错误形式浮现，而不是悄悄重启链。
    /// 2. 返回的摘要是追加**之后**的摘要，且文件的头部水位覆盖 `records` 中的最后一条记录。
    ///    调用方会拿它与自己针对同一批记录算出的摘要比对，并拒绝提交文件并不包含的归档。
    /// 3. 在调用返回前，字节已在稳定存储上，原因与 [`Self::write_snapshot`] 承担该义务相同：
    ///    状态将声明这个摘要，而一个找不到这些记录的回放就是失败，不是降级模式。
    ///
    /// 空的 `records` 切片不得创建文件；只有当确有内容要归档时，调用方才调用它。
    ///
    /// # 错误
    ///
    /// 当文件无法打开、追加或校验时，返回 [`SaveError::Archive`]。
    ///
    /// 默认实现会拒绝：不持久化归档的 sink 不得用于活跃日志超出其上限的世界，
    /// 因为另一条路——为从未写入的记录声明一个摘要——正是策略所禁止的。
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

    /// 在一个事务中把 `meta` 记录为世界的当前存档。
    ///
    /// # 顺序不变量（强制而非假设）
    ///
    /// `meta` 由调用方构造，因此本次调用正是顺序不再只是约定的地方。
    /// sink **必须在记录指针之前用字节校验它**：`meta.snapshot.path` 处的快照必须存在，
    /// 其载荷长度必须等于 `meta.snapshot.payload_len`，且其载荷必须哈希为 `meta.snapshot.payload_hash`。
    /// 任一检查失败时，sink 必须以 [`SaveError::PointerWithoutBytes`] 拒绝，并保持索引不变——
    /// 尤其是它不得消耗一代次，这样字节写入后同一次提交日后仍可成功。
    ///
    /// 校验依据的是内容，而非来源：见模块文档。
    ///
    /// # 错误
    ///
    /// 当字节缺失或与指针不符时返回 [`SaveError::PointerWithoutBytes`]；
    /// 当索引无法更新时返回 [`SaveError::Index`]；
    /// 当检查本身因可重试原因无法完成时返回 [`SaveError::Transient`]。
    ///
    /// 调用失败**并不**意味着“未提交”：重试前请先看模块的已知限制说明。
    fn commit_pointer(&mut self, meta: &SaveMeta) -> Result<(), SaveError>;

    /// 读取某个存档的载荷。
    ///
    /// # 错误
    ///
    /// 当快照缺失时返回 [`SaveError::NotFound`]，当其版本过新时返回
    /// [`SaveError::UnsupportedSchema`]，当哈希与记录的不一致时返回 [`SaveError::Corrupt`]。
    fn read_snapshot(&self, meta: &SaveMeta) -> Result<Vec<u8>, SaveError>;

    /// 某个世界的当前存档，若存在的话。
    ///
    /// # 错误
    ///
    /// 当索引无法读取时返回 [`SaveError::Index`]。
    fn latest_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError>;

    /// 当前一代之前的那一代，只要曾经提交过。
    ///
    /// 正是它让“写字节”与“提交指针”之间的崩溃窗口可以存活；见模块文档。
    ///
    /// # 保留下限
    ///
    /// `None` 表示“本世界从未提交过两代”，而不是“上一代已被裁剪”。
    /// 一个合规的 sink 至少保持 [`MINIMUM_RETAINED_GENERATIONS`] 代可读：
    /// 当前一代及其紧邻的上一代。
    ///
    /// # 错误
    ///
    /// 当索引无法读取时返回 [`SaveError::Index`]。
    fn previous_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError>;

    /// 某个世界保留的每一个存档，最新的在前。
    ///
    /// 以 [`Self::latest_save`] 打头，只要保留了两代就包含 [`Self::previous_save`]，
    /// 因此保留下限在这里同样可观测。
    ///
    /// # 错误
    ///
    /// 当索引无法读取时返回 [`SaveError::Index`]。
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

    /// `SaveMeta` 是数据载体：同一代次的两个存档就是同一个存档。
    #[test]
    fn save_meta_compares_by_its_fields() {
        assert_eq!(meta(1), meta(1));
        assert_ne!(meta(1), meta(2));
    }

    /// 错误类型必须指明哪个世界或路径失败了，因为保存失败会反映到界面上，
    /// 而界面得告诉用户可操作的信息。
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

    /// 过新的快照必须按版本拒绝，而不是靠猜测。
    #[test]
    fn an_unsupported_schema_is_refused_by_version() {
        let message = SaveError::UnsupportedSchema {
            found: 9,
            supported: 1,
        }
        .to_string();
        assert!(message.contains('9') && message.contains('1'), "{message}");
    }

    /// 保留下限是一个真实存在的数值，而不只是注释里的一句话。出货的 sink 也满足它，
    /// 这一点在 `saves::sqlite` 中由编译期证明。
    #[test]
    fn the_retention_floor_keeps_the_previous_generation() {
        assert_eq!(MINIMUM_RETAINED_GENERATIONS, 2);
    }

    /// 每个变体都有一个已决定的重试分类，而 `is_retryable` 文档中的表格必须与之相符。
    ///
    /// 内层 `match` 是强制执行：它是穷尽的，因此向 [`SaveError`] 添加一个变体
    /// 却不确定它是否可重试，会让本测试模块无法编译。
    /// `(error, retryable, why)` 用例表把决定本身钉死，因此变体也无法悄悄改变分类。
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

    /// 一次指针拒绝必须指明它拒绝的指针是哪个，并说明哪项检查失败了，
    /// 因为调用方得决定是该重写字节，还是修正 meta。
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
