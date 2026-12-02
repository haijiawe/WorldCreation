//! §5.3 投影背后的那个唯一的开放世界会话。
//!
//! §5.3 通过本 crate 投影 `WorldState`，而加载一个世界并不便宜：存档索引、快照和
//! 解码后的状态都要花功夫，UI 不能每收到一次页面请求就重复一遍。所以这个工作区
//! 保持**至多一个** [`WorldSession`] 打开，只有选中的 `world_id` 变了才重开。
//!
//! # 为什么用线程而不是 `Mutex<WorldSession>`
//!
//! 内核的会话是刻意做成单线程的：`WorldSession` 持有一个 `SystemRegistry`，它拥有
//! `Box<dyn System>` —— 刻意**不是** `Send` —— 因为世界状态恰好只有一个写者，而这个
//! 写者就是一个线程。所以 `Mutex<WorldSession>` 无法作为托管状态交给 Tauri（那要求
//! `Send + Sync`），而把它包进 `unsafe impl Send` 对一个不使用 `unsafe` 的 crate
//! 又不可用。
//!
//! 把会话限制在它自己的线程里、通过通道与它对话，是顺着内核自己的不变量（一个线程
//! 拥有世界）走，而不是去对抗它：会话在线程内部创建，从不跨线程移动，也从不外借。
//! 跨通道的只有 §5.3 的 DTO（[`ProjectionPage`]）和 [`ApiError`]，这也正是让
//! webview 边界保持干净的原因：调用方够不到任何 `WorldState`、`WorldSession` 或
//! `SaveMeta`。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use world_content::{ContentOrigin, ContentPack};
use world_domain::{ProposalEnvelope, Tick, WorldId};
use world_sim::WorldSession;
use world_store::archive::{ArchiveError, ArchiveFile};
use world_store::{NarrativeStore, SqliteSaveSink, WorldPaths};

use crate::advance::AdvanceReport;
use crate::ai::{
    AiContext, AiModel, AiPump, AiPumpReport, AiStatusDto, PendingNarrative, Submission,
};
use crate::approval::{
    ApprovalBatch, ApprovalDecideRequest, ApprovalDecisionDto, ApprovalSubmitRequest,
};
use crate::approval_host::{ApprovalAttach, ApprovalHost};
use crate::catalog::{open_world_session, world_paths};
use crate::content::{CreatedWorldReport, check_dataset_compatibility, load_pack};
use crate::error::ApiError;
use crate::export::import::WorldInstall;
use crate::growth::{GrowthExportReport, GrowthExportRequest};
use crate::history::{EntityHistoryDto, HistoryRequest};
use crate::layer_view::{LayerKind, LayerViewRequest, WorldLayerViewDto};
use crate::narrative::{
    NarratedCandidate, NarrativeAttach, NarrativeBatch, NarrativeRequest, empty_narrative_batch,
    store_unavailable, submit_narrated, world_not_found,
};
use crate::projection::{ProjectionPage, ProjectionRequest};
use crate::state_view::{StateLayerKind, StateViewRequest, WorldStateViewDto};

/// 一条命令等待世界线程多久之后报 `INTERNAL`。
///
/// 一次投影是对已经加载好的状态做有界读取；它能花这么久，只可能是磁盘坏了或驱动
/// 死锁，而把 UI 窗口挂住会是更糟的失败。
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// 一次分页是复用了已打开的会话，还是不得不开一个。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionUse {
    /// 请求命中的是已经打开的那个世界。
    Reused,
    /// 请求点名的是另一个世界，于是上一个会话被关掉、这个被打开。
    Opened,
}

impl SessionUse {
    /// 命令那条唯一的 `studio:` 日志行里用到的词。
    pub const fn as_str(self) -> &'static str {
        match self {
            SessionUse::Reused => "reused",
            SessionUse::Opened => "opened",
        }
    }
}

/// 一块投影页面，以及它的会话是怎么来的。
#[derive(Debug)]
pub struct ProjectionAnswer {
    /// §5.3 页面；唯一会到 webview 的部分。
    pub page: ProjectionPage,
    /// 命令打日志用，支持日志里能看到会话是不是热的。
    pub session: SessionUse,
}

/// 一个层的读模型，以及它的会话是怎么来的。
#[derive(Debug)]
pub struct LayerViewAnswer {
    /// 层封套；唯一会到 webview 的部分。
    pub view: WorldLayerViewDto,
    /// 命令打日志用，支持日志里能看到会话是不是热的。
    pub session: SessionUse,
}

/// 一块当前状态的读模型，以及这份会话是怎么来的。
#[derive(Debug)]
pub struct StateViewAnswer {
    /// 响应封套；只有这一部分会到 webview。
    pub view: WorldStateViewDto,
    /// 命令打日志用，支持日志里能看到会话是不是热的。
    pub session: SessionUse,
}

/// 一屏天空（公历/节气/月相/各城日照），以及这份会话是怎么来的。
#[derive(Debug)]
pub struct SkyViewAnswer {
    /// 响应封套；只有这一部分会到 webview。
    pub view: crate::sky::SkyViewDto,
    /// 命令打日志用，支持日志里能看到会话是不是热的。
    pub session: SessionUse,
}

/// 一个实体的履历，以及这份会话是怎么来的。
#[derive(Debug)]
pub struct EntityHistoryAnswer {
    /// 响应封套；只有这一部分会到 webview。
    pub history: EntityHistoryDto,
    /// 命令打日志用，支持日志里能看到会话是不是热的。
    pub session: SessionUse,
}

/// 一次成长导出产出了什么，以及它的会话是怎么来的。
#[derive(Debug)]
pub struct GrowthExportAnswer {
    /// 路径、计数和原因；唯一会到 webview 的部分。
    pub report: GrowthExportReport,
    /// 命令打日志用，支持日志里能看到会话是不是热的。
    pub session: SessionUse,
}

/// 一次玩家命令的裁决，以及它的会话是怎么来的。
#[derive(Debug)]
pub struct PlayerCommandAnswer {
    /// 接受或拒绝的结果；唯一会到 webview 的部分。
    pub result: crate::command::PlayerCommandResult,
    /// 命令打日志用，支持日志里能看到会话是不是热的。
    pub session: SessionUse,
}

/// 一次推进做了什么，以及它的会话是怎么来的。
#[derive(Debug)]
pub struct AdvanceAnswer {
    /// 回合数、事件、耗时和状态哈希；唯一会到 webview 的部分。
    pub report: AdvanceReport,
    /// 命令打日志用，支持日志里能看到会话是不是热的。
    pub session: SessionUse,
}

/// 一次用内容包建世界的结果，以及这条会话是怎么来的。
#[derive(Debug)]
pub struct CreatedWorldAnswer {
    /// 新世界的坐标与摘要；只有这一部分会到 webview。
    pub report: CreatedWorldReport,
    /// 命令打日志用：建世界必然是新开会话，写"opened"。
    pub session: SessionUse,
}

/// 拥有世界线程，并通过它拥有那个唯一打开的 [`WorldSession`]。
///
/// 它也拥有 [`AiPump`]，因为两者是同一个循环的两半：pump 决定要问模型什么，而世界
/// 线程是唯一能把一个 proposal 变成事实的地方。把它们放在一起，正是 `pump_ai` 能从
/// tick 循环里一次调用完成，而不是变成一个宿主必须自己搞对的两阶段协议的原因。
#[derive(Debug, Default)]
pub struct Workspace {
    data_dir: Option<PathBuf>,
    worker: Option<Worker>,
    ai: AiPump,
    narrative: NarrativeAttach,
    /// 审批队列及其背后的 `agent.sqlite`，按数据目录惰性打开。
    ///
    /// 它不是按世界的：一次审批是一份能力授予，而运行时记录它的那个文件属于这次安装
    /// （`<data_dir>/agent/agent.sqlite`），不属于某个存档。正因如此 [`Self::stop`] 才把它
    /// 留着打开 —— 关掉一个世界并不会关掉这个队列。
    approvals: ApprovalAttach,
    /// 上一次成功的 [`Self::projection_query`] 打开的那个世界。
    ///
    /// 一次没有点名世界的叙事读取，意思就是「屏幕上那个」，而这就是「屏幕上」的含义：
    /// 上一块投影页面所描述的世界。它随 worker 一起清空，因为一个已停止的线程没有打开的
    /// 世界可指。
    current_world: Option<WorldId>,
}

impl Workspace {
    /// 一个没有打开世界、也没有启动线程的工作区。
    pub fn new() -> Self {
        Self::default()
    }

    /// 这个打开的线程所属的数据目录（如果有的话）。
    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    /// 用一份内容包建出一个世界，并让它成为当前会话（JOB-0105）。
    ///
    /// # 为什么建世界也走世界线程
    ///
    /// 建世界的结果不是一个 DTO，而是一个已经打开的 [WorldSession]：它必须在世界线程上
    /// 创建，并且从创建那一刻起只属于这个线程。若在调用方建好再搬进线程，同一个会话就跨了
    /// 线程，内核「世界只有一个写线程」的前提当场失效。
    ///
    /// # 失败的建世界不留痕
    ///
    /// 生成与 materialise 只碰内存；目录一旦建出来就由守卫看着，落盘之后任何一步失败都会把
    /// 新目录删掉，所以失败不会在 worlds/ 下留下一个打不开的世界。
    ///
    /// # 错误
    ///
    /// [ApiError]，含：
    /// - [crate::ErrorCode::InvalidArgument] 当种子不是十进制 u64（details.reason =
    ///   "unusable-seed"）、档案名不认识（"unknown-archetype"）、内容包不存在或读不出来
    ///   （"unknown-content-pack" / "content-pack-unreadable"）、内容包的 dataset_version 与本
    ///   build 不兼容（"dataset-version-incompatible"）、点名的命名预设不存在（"unknown-ruleset"，
    ///   见 [`crate::materialise::REASON_UNKNOWN_RULESET`]），或这个世界已经存在；
    /// - [crate::ErrorCode::Internal] 当生成、materialise、落盘或重开失败，或世界线程已停止
    ///   或超时。
    // 参数逐个对应 IPC 命令的字段，多一层「选项结构体」只会让两边的对应关系更难读。
    #[allow(clippy::too_many_arguments)]
    pub fn create_world(
        &mut self,
        data_dir: &Path,
        archetype: &str,
        seed: &str,
        name: Option<&str>,
        content_pack: Option<&str>,
        ruleset: Option<&str>,
        correlation_id: &str,
    ) -> Result<CreatedWorldAnswer, ApiError> {
        let role = crate::access::current_role();
        if !role.can_write() {
            return Err(crate::access::denied(
                role,
                "create a world",
                correlation_id,
            ));
        }
        self.ensure_worker(data_dir, correlation_id)?;

        let Some(worker) = self.worker.as_ref() else {
            return Err(ApiError::internal(
                "the world session worker is not running",
                correlation_id,
            ));
        };

        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::CreateWorld {
                archetype: archetype.to_owned(),
                seed: seed.to_owned(),
                name: name.map(str::to_owned),
                content_pack: content_pack.map(str::to_owned),
                ruleset: ruleset.map(str::to_owned),
                correlation_id: correlation_id.to_string(),
                reply,
            })
            .map_err(|_| {
                ApiError::internal(
                    "the world session worker stopped accepting requests",
                    correlation_id,
                )
            })?;

        let answer = match answers.recv_timeout(REPLY_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::internal(
                format!(
                    "the world session did not answer within {} ms",
                    REPLY_TIMEOUT.as_millis()
                ),
                correlation_id,
            )),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::internal(
                "the world session worker stopped before answering",
                correlation_id,
            )),
        }?;

        // 新世界的 id 就在报告里：建完它必然已经是当前会话，不需要再投影一次才知道。
        if let Ok(world_id) = WorldId::from_hex(&answer.report.world_id) {
            self.current_world = Some(world_id);
        }
        // 计数口径与 advance_world 一致：闭集里没有「建世界」这一项，而建世界确实拿到并留下
        // 了一个打开的会话，所以记 WorldOpen。
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }
    /// 投影一块页面，只在 `request.world_id` 变化时才重开会话。
    ///
    /// # 错误
    ///
    /// [`ApiError`]，含：
    /// - [`crate::ErrorCode::InvalidArgument`]：`world_id` 缺失/格式错/不存在，
    ///   或任何 `app-api` 自己拒绝的请求（view、limit、cursor、过期 revision）；
    /// - [`crate::ErrorCode::ProjectionPayloadTooLarge`]：§5.3 第 8 条规则适用时；
    /// - [`crate::ErrorCode::Internal`]：会话打不开、世界线程已停止，
    ///   或超过 [`REPLY_TIMEOUT`] 仍未作答。
    pub fn projection_query(
        &mut self,
        data_dir: &Path,
        request: &ProjectionRequest,
        correlation_id: &str,
    ) -> Result<ProjectionAnswer, ApiError> {
        self.ensure_worker(data_dir, correlation_id)?;

        let Some(worker) = self.worker.as_ref() else {
            return Err(ApiError::internal(
                "the world session worker is not running",
                correlation_id,
            ));
        };

        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::Project {
                request: request.clone(),
                correlation_id: correlation_id.to_string(),
                reply,
            })
            .map_err(|_| {
                ApiError::internal(
                    "the world session worker stopped accepting requests",
                    correlation_id,
                )
            })?;

        let answer = match answers.recv_timeout(REPLY_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::internal(
                format!(
                    "the world session did not answer within {} ms",
                    REPLY_TIMEOUT.as_millis()
                ),
                correlation_id,
            )),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::internal(
                "the world session worker stopped before answering",
                correlation_id,
            )),
        }?;

        // 页面才是「现在开着哪个世界」的权威：它来自刚打开它的那个线程，所以一次省略了
        // `world_id` 的叙事读取不可能与面板所说的相矛盾。
        if let Ok(world_id) = WorldId::from_hex(&answer.page.world_id) {
            self.current_world = Some(world_id);
        }
        // 计数接缝：刚刚通过工作区打开了一个世界。这个 op 与 `projection.pages` 分开，
        // 是因为当用户报告世界始终没出现时，「应用打开了世界」和「应用造出了一块页面」
        // 回答的是不同的问题。
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// 读取一个层的读模型（政治、军事、探索、舞台、工业或文化）。
    ///
    /// 这就是换了一种 fold 的 [`Self::projection_query`]：同一个 worker、同一条
    /// 「同一个世界就复用会话，换世界才重开」的规则、同一个 [`REPLY_TIMEOUT`]、同样的错误形状。
    /// fold 本身是 [`crate::views`] 的 —— 世界线程只在它已经打开的那个会话上选择运行六个里的
    /// 哪一个。
    ///
    /// # 错误
    ///
    /// [`ApiError`]，含：
    /// - [`crate::ErrorCode::InvalidArgument`]，`details.reason = "unknown-layer"`，当 `layer`
    ///   不在 [`crate::layer_view::LayerKind::NAMES`] 里；外加 projection 报告的那一套
    ///   `world_id` 缺失/格式错/不存在错误；
    /// - [`crate::ErrorCode::Internal`]：会话打不开、世界线程已停止，
    ///   或超过 [`REPLY_TIMEOUT`] 仍未作答。
    pub fn layer_view(
        &mut self,
        data_dir: &Path,
        request: &LayerViewRequest,
        correlation_id: &str,
    ) -> Result<LayerViewAnswer, ApiError> {
        self.ensure_worker(data_dir, correlation_id)?;

        let Some(worker) = self.worker.as_ref() else {
            return Err(ApiError::internal(
                "the world session worker is not running",
                correlation_id,
            ));
        };

        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::LayerView {
                request: request.clone(),
                correlation_id: correlation_id.to_string(),
                reply,
            })
            .map_err(|_| {
                ApiError::internal(
                    "the world session worker stopped accepting requests",
                    correlation_id,
                )
            })?;

        let answer = match answers.recv_timeout(REPLY_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::internal(
                format!(
                    "the world session did not answer within {} ms",
                    REPLY_TIMEOUT.as_millis()
                ),
                correlation_id,
            )),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::internal(
                "the world session worker stopped before answering",
                correlation_id,
            )),
        }?;

        // 与投影同样的两个副作用，理由也相同：答案说的是线程实际 fold 的那个世界，所以它才是
        // 「现在开着谁」的权威；而一次层读取把世界打开，对诊断计数器来说仍然是一次
        // 「应用打开了世界」。
        if let Ok(world_id) = WorldId::from_hex(&answer.view.world_id) {
            self.current_world = Some(world_id);
        }
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// 读取四块当前状态中的一块（`world_state_view`）。
    ///
    /// 走的是和 [`Workspace::layer_view`] 同一条路：同一个工作线程、同一个
    /// [`REPLY_TIMEOUT`]、同一条「同一个世界就复用会话，换世界才重开」的规则，连成功后的
    /// 两个副作用都相同。差别只在读模型本身：这里读内存里的权威状态，不 fold 事件日志，
    /// 所以没有 coverage，也不会因为日志被裁剪而少东西。
    ///
    /// # 错误
    ///
    /// [`ApiError`]：
    /// - [`crate::ErrorCode::InvalidArgument`]，`layer` 不在
    ///   [`StateLayerKind::NAMES`] 里（`details.reason = "unknown-layer"`），或者 `world_id`
    ///   缺失/格式错/不存在——与 projection、layer view 完全同一套错误路径；
    /// - [`crate::ErrorCode::Internal`]，会话打不开、世界线程已停，或超过 [`REPLY_TIMEOUT`]。
    pub fn state_view(
        &mut self,
        data_dir: &Path,
        request: &StateViewRequest,
        correlation_id: &str,
    ) -> Result<StateViewAnswer, ApiError> {
        self.ensure_worker(data_dir, correlation_id)?;

        let Some(worker) = self.worker.as_ref() else {
            return Err(ApiError::internal(
                "the world session worker is not running",
                correlation_id,
            ));
        };

        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::StateView {
                request: request.clone(),
                correlation_id: correlation_id.to_string(),
                reply,
            })
            .map_err(|_| {
                ApiError::internal(
                    "the world session worker stopped accepting requests",
                    correlation_id,
                )
            })?;

        let answer = match answers.recv_timeout(REPLY_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::internal(
                format!(
                    "the world session did not answer within {} ms",
                    REPLY_TIMEOUT.as_millis()
                ),
                correlation_id,
            )),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::internal(
                "the world session worker stopped before answering",
                correlation_id,
            )),
        }?;

        // 与 projection / layer view 同样的两个副作用：答案说的是线程实际读到的世界，所以它
        // 才是「现在开着谁」的权威；而一次读模型命令把世界打开，对诊断计数器来说仍然是一次
        // 「应用打开了世界」。
        if let Ok(world_id) = WorldId::from_hex(&answer.view.world_id) {
            self.current_world = Some(world_id);
        }
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// 读一屏天空（R37）：公历时刻、节气、月相与各城日照。
    ///
    /// 与 [`Workspace::state_view`] 同一条会话路径、同一套错误码、同样的两个副作用；
    /// 差别只在读的东西：不是那五层之一，而是同一份状态的公历与天文投影。
    ///
    /// # Errors
    ///
    /// - [`crate::ErrorCode::InvalidArgument`]：`world_id` 缺失、格式错或不存在——与
    ///   projection、layer view、state view 完全同一套错误路径；
    /// - [`crate::ErrorCode::Internal`]：会话打不开、世界线程已停、超过 [`REPLY_TIMEOUT`]，
    ///   或世界历不是 24 小时本地日（消息里带底层原因）。
    pub fn sky_view(
        &mut self,
        data_dir: &Path,
        world_id: &str,
        correlation_id: &str,
    ) -> Result<SkyViewAnswer, ApiError> {
        let world_id = parse_world_id(world_id, correlation_id)?;
        self.ensure_worker(data_dir, correlation_id)?;

        let Some(worker) = self.worker.as_ref() else {
            return Err(ApiError::internal(
                "the world session worker is not running",
                correlation_id,
            ));
        };

        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::SkyView {
                world_id,
                correlation_id: correlation_id.to_string(),
                reply,
            })
            .map_err(|_| {
                ApiError::internal(
                    "the world session worker stopped accepting requests",
                    correlation_id,
                )
            })?;

        let answer = match answers.recv_timeout(REPLY_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::internal(
                format!(
                    "the world session did not answer within {} ms",
                    REPLY_TIMEOUT.as_millis()
                ),
                correlation_id,
            )),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::internal(
                "the world session worker stopped before answering",
                correlation_id,
            )),
        }?;

        // 与 projection / layer view / state view 同样的两个副作用。
        if let Ok(world_id) = WorldId::from_hex(&answer.view.world_id) {
            self.current_world = Some(world_id);
        }
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// 按实体读一段履历（JOB-0109），答案回在 `reply` 上。
    ///
    /// 走的是和 [`Workspace::state_view`] 同一条路：同一个工作线程、同一个 [`REPLY_TIMEOUT`]、
    /// 同一条「同一个世界就复用会话，换世界才重开」的规则。差别只在数据来源多了归档一层：
    /// 活事件日志只留最近一段，更早的行按实体过滤只能顺序扫归档文件。
    ///
    /// # 错误
    ///
    /// [`ApiError`]：
    /// - [`crate::ErrorCode::InvalidArgument`]，`entity_id` 缺失或不是 base32
    ///   （`details.reason = "invalid-entity-id"`）、`limit` 越界
    ///   （`details.reason = "limit-out-of-range"`）、实体不在这个世界里
    ///   （`details.reason = "unknown-entity"`），或者 `world_id` 缺失/格式错/不存在；
    /// - [`crate::ErrorCode::Internal`]，会话打不开、世界线程已停，或超过 [`REPLY_TIMEOUT`]。
    pub fn entity_history(
        &mut self,
        data_dir: &Path,
        request: &HistoryRequest,
        correlation_id: &str,
    ) -> Result<EntityHistoryAnswer, ApiError> {
        self.ensure_worker(data_dir, correlation_id)?;

        let Some(worker) = self.worker.as_ref() else {
            return Err(ApiError::internal(
                "the world session worker is not running",
                correlation_id,
            ));
        };

        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::EntityHistory {
                request: request.clone(),
                correlation_id: correlation_id.to_string(),
                reply,
            })
            .map_err(|_| {
                ApiError::internal(
                    "the world session worker stopped accepting requests",
                    correlation_id,
                )
            })?;

        let answer = match answers.recv_timeout(REPLY_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::internal(
                format!(
                    "the world session did not answer within {} ms",
                    REPLY_TIMEOUT.as_millis()
                ),
                correlation_id,
            )),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::internal(
                "the world session worker stopped before answering",
                correlation_id,
            )),
        }?;

        // 与 state view 相同的两个副作用：答案说的是线程实际读到的世界，所以它才是「现在开着
        // 谁」的权威；而一次读模型命令把世界打开，对诊断计数器来说仍然是一次「应用打开了世界」。
        if let Ok(world_id) = WorldId::from_hex(&answer.history.world_id) {
            self.current_world = Some(world_id);
        }
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// 把一个世界的散文副通道写进它的成长日志（JOB-0063）。
    ///
    /// 导出需要世界的*状态*来点名它写到的那些人、并判断哪些行才真的是关于某个 being 的，
    /// 而状态只存在于世界线程上。所以这里和投影一样走同一个 worker，同一条
    /// 「同一个世界就复用会话，换世界才重开」的规则，同一个 [`REPLY_TIMEOUT`]。
    ///
    /// 文件落在会话之外：`journal.jsonl` 和 `names.json` 是对已存散文的投影，所以写它们
    /// 不改变任何世界，也不需要存档。
    ///
    /// # 错误
    ///
    /// [`ApiError`]，含：
    /// - [`crate::ErrorCode::InvalidArgument`]：`world_id` 缺失、格式错或不存在，
    ///   包括请求省略它且此前什么都还没投影时的「没有世界打开」；
    /// - [`crate::ErrorCode::Internal`]：副通道存在却读不出来、导出目录写不进去
    ///   （`details.reason = "growth-dir-unwritable"`），或世界线程已停止、超时。
    pub fn growth_export(
        &mut self,
        data_dir: &Path,
        request: &GrowthExportRequest,
        correlation_id: &str,
    ) -> Result<GrowthExportAnswer, ApiError> {
        let world_id = self.narrative_world(request.world_id.as_deref(), correlation_id)?;
        self.ensure_worker(data_dir, correlation_id)?;

        let Some(worker) = self.worker.as_ref() else {
            return Err(ApiError::internal(
                "the world session worker is not running",
                correlation_id,
            ));
        };

        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::GrowthExport {
                world_id,
                correlation_id: correlation_id.to_string(),
                reply,
            })
            .map_err(|_| {
                ApiError::internal(
                    "the world session worker stopped accepting requests",
                    correlation_id,
                )
            })?;

        let answer = match answers.recv_timeout(REPLY_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::internal(
                format!(
                    "the world session did not answer within {} ms",
                    REPLY_TIMEOUT.as_millis()
                ),
                correlation_id,
            )),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::internal(
                "the world session worker stopped before answering",
                correlation_id,
            )),
        }?;

        // 通过一个会话做导出，仍然算「应用打开了世界」：那些让支持日志变得可用的计数器
        // 应该说明这一点，理由和一次层读取相同。
        self.current_world = Some(world_id);
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// 把一个世界的时钟推进 `ticks` 个回合（JOB-0064）。
    ///
    /// 这是唯一移动时钟的命令，而且必须发生在这里：状态属于世界线程，而 [`crate::advance`]
    /// 必须在每一次投影都会读的那个 [`WorldSession`] 上运行，否则 UI 读到的会是一个并非真正
    /// 推进过的世界。
    ///
    /// # 为什么先校验回合数
    ///
    /// [`crate::advance::check_ticks`] 里的拒绝是在 worker 启动**之前**、世界打开之前求值的，
    /// 所以一个要求回合数过多的请求完全没有任何副作用：不 spawn 线程、不读存档索引、不恢复
    /// 会话、不跑任何 tick。这才是「被拒绝，且世界没有动」的字面含义，而不是事后去查 tick 得出
    /// 的。世界线程还会自己再查一遍，所以一个不知怎么溜过前一道关的超大请求仍然会被拒绝。
    ///
    /// # 错误
    ///
    /// [`ApiError`]，含：
    /// - [`crate::ErrorCode::InvalidArgument`]：`world_id` 缺失、格式错或不存在，
    ///   包括请求省略它且此前什么都还没投影时的「没有世界打开」；
    /// - [`crate::ErrorCode::InvalidArgument`]，`details.reason = "advance_too_many_ticks"` 或
    ///   `"advance_zero_ticks"`，当回合数落在 `1..=ADVANCE_MAX_TICKS` 之外；
    /// - [`crate::ErrorCode::Internal`]：世界线程已停止、超时、会话无法恢复、内核拒绝某个
    ///   tick，或推进之后的存档失败（消息会说明回合已跑过但并未持久化）；命令输入日志
    ///   写失败也在这里，消息会说明世界没有推进。
    pub fn advance_world(
        &mut self,
        data_dir: &Path,
        world_id: Option<&str>,
        ticks: u32,
        correlation_id: &str,
    ) -> Result<AdvanceAnswer, ApiError> {
        // 在 worker 之前、在打开之前：被拒绝的回合数不能留下任何痕迹。
        crate::advance::check_ticks(ticks, correlation_id)?;

        let world_id = self.narrative_world(world_id, correlation_id)?;
        // 每世界身份是唯一写入门禁：用户目录不存在时退化为 R63 的进程级角色；
        // 存在时缺 token、错 token 或 observer 都直接拒绝。进程级角色不再是额外上限，
        // 否则同一个世界在 CLI 与 Studio 会得到不同的授权结果。
        let identity = crate::access::resolve_identity(
            world_paths(data_dir, world_id).root(),
            correlation_id,
        )?;
        if !identity.can_write() {
            return Err(crate::access::denied_identity(
                &identity,
                "advance a world",
                correlation_id,
            ));
        }
        self.ensure_worker(data_dir, correlation_id)?;

        let Some(worker) = self.worker.as_ref() else {
            return Err(ApiError::internal(
                "the world session worker is not running",
                correlation_id,
            ));
        };

        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::Advance {
                world_id,
                identity,
                ticks,
                correlation_id: correlation_id.to_string(),
                reply,
            })
            .map_err(|_| {
                ApiError::internal(
                    "the world session worker stopped accepting requests",
                    correlation_id,
                )
            })?;

        let answer = match answers.recv_timeout(REPLY_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::internal(
                format!(
                    "the world session did not answer within {} ms; advance_world answers inside \
                     its own {} ms deadline, so a miss here means the world thread is stuck",
                    REPLY_TIMEOUT.as_millis(),
                    crate::advance::ADVANCE_DEADLINE.as_millis()
                ),
                correlation_id,
            )),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::internal(
                "the world session worker stopped before answering",
                correlation_id,
            )),
        }?;

        self.current_world = Some(world_id);
        // 封闭的 op 集合里没有「advance」这一项，而这个集合是刻意封闭的，所以这里记成它同时
        // 也是的东西：该命令取得了一个世界会话，而且它保持打开。
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// 向已打开的世界提交一条玩家命令（R31）。
    ///
    /// 命令只在下一个 tick 落地：`ACCEPTED` 表示已排队，世界线程保留着会话，所以
    /// 随后的一次 [`Self::advance_world`] 会把它写进世界。本命令自己不写状态、
    /// 也不保存 —— 它只把一条输入交给同一线程里那个会话。
    ///
    /// # 错误
    ///
    /// 世界不存在或请求字段不合法时是 [`crate::ErrorCode::InvalidArgument`]；
    /// 线程未运行或超时是 [`crate::ErrorCode::Internal`]。
    pub fn submit_player_command(
        &mut self,
        data_dir: &Path,
        world_id: Option<&str>,
        request: crate::command::PlayerCommandRequest,
        correlation_id: &str,
    ) -> Result<PlayerCommandAnswer, ApiError> {
        let world_id = self.narrative_world(world_id, correlation_id)?;
        let identity = crate::access::resolve_identity(
            world_paths(data_dir, world_id).root(),
            correlation_id,
        )?;
        self.ensure_worker(data_dir, correlation_id)?;

        let Some(worker) = self.worker.as_ref() else {
            return Err(ApiError::internal(
                "the world session worker is not running",
                correlation_id,
            ));
        };

        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::PlayerInput {
                world_id,
                identity,
                request: Box::new(request),
                correlation_id: correlation_id.to_string(),
                reply,
            })
            .map_err(|_| {
                ApiError::internal(
                    "the world session worker stopped accepting requests",
                    correlation_id,
                )
            })?;

        let answer = match answers.recv_timeout(REPLY_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::internal(
                format!(
                    "the world session did not answer within {} ms",
                    REPLY_TIMEOUT.as_millis()
                ),
                correlation_id,
            )),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::internal(
                "the world session worker stopped before answering",
                correlation_id,
            )),
        }?;

        self.current_world = Some(world_id);
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// 读取一个世界叙事副通道的一页（JOB-0025，§3.2）。
    ///
    /// 这是 [`crate::narrative::submit_narrated`] 所写通道的读的一半。它只在一次查询的
    /// 期间打开副通道，随后又关掉：散文就是散文，与是否恰好有一个世界会话打开无关，所以
    /// 这次读取不要求工作区持有会话，也从不去碰世界线程。
    ///
    /// # 没有副通道的世界
    ///
    /// 一个从不叙事的世界没有 `narrative.sqlite`，而这并不是失败：答案就是一块空页面。
    /// 读取也不能创建这个文件 —— 写者只在一回合确实带着散文时才打开副通道，而一次读取若
    /// 物化出一个空数据库，光是看它一眼就会改变用户的数据目录。
    ///
    /// # 错误
    ///
    /// [`ApiError`]，含：
    /// - [`crate::ErrorCode::InvalidArgument`]，`details.reason = "world-not-found"`，当
    ///   `world_id` 缺失、格式错或不存在，包括请求省略它且此前什么都还没投影时的
    ///   「没有世界打开」；
    /// - [`crate::ErrorCode::Internal`]，`details.reason = NARRATIVE_STORE_UNAVAILABLE`，当
    ///   副通道存在却无法作为 store 打开；
    /// - [`crate::ErrorCode::Internal`]，携带 store 自己的消息，当读取失败时。
    pub fn narrative_query(
        &mut self,
        data_dir: &Path,
        request: &NarrativeRequest,
        correlation_id: &str,
    ) -> Result<NarrativeBatch, ApiError> {
        let world_id = self.narrative_world(request.world_id.as_deref(), correlation_id)?;
        let tick = request.tick.map(Tick::new);
        let paths = world_paths(data_dir, world_id);

        // 存在性是目录的规则，与 `open_requested_world` 用的是同一条，所以一次叙事读取和一次
        // 投影对「那个世界不存在」的含义是一致的。
        let index = paths.index();
        if !index.is_file() {
            return Err(world_not_found(
                format!(
                    "unknown world_id {:?}: no save index at {}",
                    world_id.to_hex(),
                    index.display()
                ),
                correlation_id,
            ));
        }

        let db = paths.narratives();
        if !db.is_file() {
            return Ok(empty_narrative_batch(world_id, tick));
        }

        let store = NarrativeStore::open(&db).map_err(|error| {
            store_unavailable(
                format!(
                    "cannot open the narrative side channel {}: {error}",
                    db.display()
                ),
                correlation_id,
            )
        })?;

        crate::narrative::narrative_batch(
            world_id,
            tick,
            request.limit,
            Some(&store),
            correlation_id,
        )
    }

    /// 把一个审批排入队列，并记录在 `<data_dir>/agent/agent.sqlite` 里。
    ///
    /// 排队不是授予：这里返回新请求的 id 和状态，而该请求变成一份能力的唯一途径，是在
    /// 一次单独的 [`Self::approval_decide`] 批准它之后经 [`ApprovalService::granted_approval`]。
    /// 这里什么也不碰世界线程，所以即使没有世界打开也能排一个审批 —— 队列比会话活得久。
    ///
    /// # 错误
    ///
    /// [`crate::ErrorCode::InvalidArgument`]，`details.reason` 为队列自己的某个码，对应未知的
    /// 工具/范围/决定、空的时间窗或已满的队列；[`crate::ErrorCode::Internal`]，
    /// `details.reason = AGENT_STORE_UNAVAILABLE`，当请求写不进磁盘时。
    pub fn approval_submit(
        &mut self,
        data_dir: &Path,
        request: &ApprovalSubmitRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let host = self.ensure_approvals(data_dir, correlation_id)?;
        host.submit(request.clone(), correlation_id)
    }

    /// 审批队列的当前一页，从已打开的数据库读取。
    ///
    /// # 错误
    ///
    /// [`crate::ErrorCode::Internal`]，`details.reason = AGENT_STORE_UNAVAILABLE`，当数据库
    /// 打不开时；除此之外这一页本身不会失败。
    pub fn approval_list(
        &mut self,
        data_dir: &Path,
        limit: Option<u32>,
        correlation_id: &str,
    ) -> Result<ApprovalBatch, ApiError> {
        let host = self.ensure_approvals(data_dir, correlation_id)?;
        Ok(host.batch(limit))
    }

    /// 批准或拒绝一个排队的请求，并记录这个决定。
    ///
    /// 批准本身仍然不授予任何东西：它把请求移到 `approved`，随后那次工具运行必须在它需要的
    /// 那个 tick 向服务索要这份授予。
    ///
    /// # 错误
    ///
    /// [`crate::ErrorCode::InvalidArgument`]，`details.reason` 来自队列，对应未知的 id、
    /// 已决定过的请求、wire 未定义的判决词，或缺失/意外的拒绝理由；
    /// [`crate::ErrorCode::Internal`]，`details.reason = AGENT_STORE_UNAVAILABLE`，当决定写不进时。
    pub fn approval_decide(
        &mut self,
        data_dir: &Path,
        request: &ApprovalDecideRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let host = self.ensure_approvals(data_dir, correlation_id)?;
        host.decide(request.clone(), correlation_id)
    }

    /// 为 `data_dir` 打开（或复用）审批队列。
    ///
    /// 与 [`Self::ensure_worker`] 同一条纪律：打开的数据库只在数据目录不变时才复用，换一个
    /// 目录会先关掉旧的，所以两套安装永远不会混在一个队列里。打开是惰性的，所以一条从不
    /// 提及审批的命令永远不会创建这个文件。
    fn ensure_approvals(
        &mut self,
        data_dir: &Path,
        correlation_id: &str,
    ) -> Result<&mut ApprovalHost, ApiError> {
        if self.approvals.host().is_none() || self.approvals.data_dir() != Some(data_dir) {
            let host = ApprovalHost::open(data_dir, correlation_id)?;
            self.approvals.attach(data_dir, host);
        }
        self.approvals
            .host_mut()
            .ok_or_else(|| ApiError::internal("the approval queue is not open", correlation_id))
    }

    /// 解析一次叙事读取点名的世界，默认取屏幕上那个。
    fn narrative_world(
        &self,
        requested: Option<&str>,
        correlation_id: &str,
    ) -> Result<WorldId, ApiError> {
        match requested.map(str::trim).filter(|text| !text.is_empty()) {
            // 格式错的 id 同样点不出任何世界，所以它拿到的理由与一个没有存档索引支撑的合法
            // id 相同：面板的补救办法（另选一个世界）是一样的。
            Some(text) => parse_world_id(text, correlation_id)
                .map_err(|error| world_not_found(error.message, correlation_id)),
            None => self.current_world.ok_or_else(|| {
                world_not_found(
                    "no world is open and the request named none; select a world or pass world_id",
                    correlation_id,
                )
            }),
        }
    }

    /// 为 `data_dir` 启动世界线程，替换掉绑定到另一个目录的那个。
    fn ensure_worker(&mut self, data_dir: &Path, correlation_id: &str) -> Result<(), ApiError> {
        if self.worker.is_some() && self.data_dir() == Some(data_dir) {
            return Ok(());
        }
        self.stop();
        self.worker = Some(Worker::spawn(data_dir.to_path_buf(), correlation_id)?);
        self.data_dir = Some(data_dir.to_path_buf());
        Ok(())
    }

    /// 通过停止世界线程来关闭已打开的会话（如果有的话）。
    ///
    /// AI 运行时线程刻意存活下来：切换世界不能拆掉一个已经在飞行中的模型请求，而重开的
    /// 世界沿用同一份队列计数器，所以面板不会每次切世界就重置。
    pub fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
        self.data_dir = None;
        self.current_world = None;
    }

    /// AI 面板的快照（§4.7.1）。从不碰模型。
    pub fn ai_status(&self) -> AiStatusDto {
        self.ai.status()
    }

    /// 启用或禁用 AI proposal，返回变更后的快照。
    ///
    /// # 错误
    ///
    /// [`ApiError`]，含 [`crate::ErrorCode::Internal`]，当 AI 运行时线程无法启动时；
    /// 或 [`crate::ErrorCode::InvalidArgument`]，当 `enabled` 为 true 而队列设置无效时。
    pub fn set_ai_enabled(&mut self, enabled: bool) -> Result<AiStatusDto, ApiError> {
        self.ai.set_enabled(enabled)
    }

    /// 安装模型后端（或移除它）。`None` 让 pump 进入 `no_model`。
    pub fn set_ai_model(&mut self, model: Option<AiModel>) {
        self.ai.set_model(model);
    }

    /// 替换 AI 队列的上限（它们来自应用设置）。
    ///
    /// # 错误
    ///
    /// [`ApiError`]，含 [`crate::ErrorCode::InvalidArgument`]，当某个上限为零时。
    pub fn set_ai_queue_settings(
        &mut self,
        settings: world_ai::queue::AiQueueSettings,
    ) -> Result<AiStatusDto, ApiError> {
        self.ai.reconfigure(settings)
    }

    /// pump 当前正在驱动的模型 id（如果有的话）。
    pub fn ai_model_id(&self) -> Option<&str> {
        self.ai.model_id()
    }

    /// 一步非阻塞的 AI 推进：提交已完成的，然后至多规划一个 tick 的工作。
    ///
    /// tick 循环每个 tick 调用它一次（§4.6）。它从不等待模型：已完成的响应用 `try_recv`
    /// 收走，仍然在外的请求就让它继续在飞行中，直到之后的某次调用。*可能*阻塞的是世界线程
    /// 的往返，那就是 [`Workspace::projection_query`] 早已支付过的、有界且无模型的等待。
    pub fn pump_ai(&mut self, tick: Tick, world_day: u32) -> AiPumpReport {
        let mut report = AiPumpReport::default();
        let mut envelopes = self.ai.take_deferred();
        report.completed = self.ai.drain(tick, &mut envelopes);

        // 没有完成的、也没有能启动的：让这个 tick 不付任何往返，这样一个被禁用或没有模型的
        // pump 每个 tick 只花一个分支。
        if envelopes.is_empty() && !self.ai.can_dispatch() {
            return report;
        }

        // 把每一句收上来的话与它所佐证的 envelope 配对。配对按 proposal id 进行，而 `world-ai`
        // 是确定性地推导出这个 id 的，所以一句话永远只会伴随它为之写下的那个决定一起走。
        // 一个其 envelope 没能在收拢中存活下来的句子（兜底 proposal 没有散文）就不配对了。
        let pending = self.ai.take_pending_narratives();
        let candidates = pair_narratives(envelopes, pending);

        let max_contexts = self.ai.max_contexts();
        let Some(answer) = self.ai_turn(&candidates, tick, max_contexts) else {
            // 世界线程没有作答。把这些决定留到之后的 tick，而不是丢掉一个队列已经记为完成的
            // 决定 —— 并让句子跟着它们一起留下，否则之后的 tick 会把散文存到另一个 proposal 名下。
            let (envelopes, pending) = unpair_narratives(candidates);
            self.ai.defer(envelopes);
            self.ai.restore_pending_narratives(pending);
            return report;
        };
        self.ai.record_outcomes(answer.submission);
        report.submitted = answer.submission.submitted;
        report.accepted = answer.submission.accepted;
        report.rejected = answer.submission.rejected;
        report.expired = answer.submission.expired;
        report.planned = self.ai.dispatch(&answer.contexts, tick, world_day);
        self.narrative.attached = self
            .narrative
            .attached
            .saturating_add(answer.attach.attached);
        self.narrative.refused = self.narrative.refused.saturating_add(answer.attach.refused);
        if answer.attach.last_code.is_some() {
            self.narrative.last_code = answer.attach.last_code;
        }
        report
    }

    /// 为模型 pump 打开或关闭叙事模式。
    ///
    /// 默认关闭：见 [`AiPump::set_narrative`]。打开它改变的是向模型索要什么，而绝不是世界
    /// 被允许对答案做什么。
    pub fn set_ai_narrative(&mut self, enabled: bool) {
        self.ai.set_narrative(enabled);
    }

    /// 叙事模式是否打开。
    #[must_use]
    pub fn ai_narrative(&self) -> bool {
        self.ai.narrative()
    }

    /// 这个工作区自创建以来附上了或拒绝了多少散文。
    ///
    /// 是累计的而非每 tick 的，因为它描述的是副通道，而副通道也是累计的。它刻意*不*属于
    /// 已冻结的 §4.7.1 状态记录：那些计数器描述的是 proposal，而散文是一种附加，不是决定。
    #[must_use]
    pub fn narrative_report(&self) -> NarrativeAttach {
        self.narrative.clone()
    }

    /// 把一轮 AI 交给世界线程：提交 proposal，收集上下文。
    ///
    /// `None` 表示没有活着的世界线程，于是没有什么可决定的。
    fn ai_turn(
        &self,
        candidates: &[NarratedCandidate],
        tick: Tick,
        max_contexts: usize,
    ) -> Option<AiPumpAnswer> {
        let worker = self.worker.as_ref()?;
        let (reply, answers) = mpsc::sync_channel(1);
        worker
            .requests
            .send(Command::AiPump {
                candidates: candidates.to_vec(),
                tick,
                max_contexts,
                reply,
            })
            .ok()?;
        answers.recv_timeout(REPLY_TIMEOUT).ok()
    }
}

/// 把收上来的句子与它们所属的 envelope 配对。
///
/// `world-ai` 把一句话藏到它推导出的 proposal id 下，而同一个 id 也在 envelope 上，所以这
/// 是在一个模型无法影响的键上做 join。一个没有 envelope 的句子会被丢弃：世界从未接受那个
/// proposal，于是没有什么可描述的。
fn pair_narratives(
    envelopes: Vec<ProposalEnvelope>,
    pending: Vec<PendingNarrative>,
) -> Vec<NarratedCandidate> {
    envelopes
        .into_iter()
        .map(|envelope| {
            let text = pending
                .iter()
                .find(|entry| entry.proposal_id == envelope.proposal_id().as_str())
                .map(|entry| entry.text.clone());
            match text {
                Some(text) => NarratedCandidate::narrated(envelope, text),
                None => NarratedCandidate::plain(envelope),
            }
        })
        .collect()
}

/// 把候选们拆回 [`AiPump`] 保存的那两半。
fn unpair_narratives(
    candidates: Vec<NarratedCandidate>,
) -> (Vec<ProposalEnvelope>, Vec<PendingNarrative>) {
    let mut envelopes = Vec::with_capacity(candidates.len());
    let mut pending = Vec::new();
    for candidate in candidates {
        let (envelope, text) = candidate.into_parts();
        if let Some(text) = text {
            pending.push(PendingNarrative {
                proposal_id: envelope.proposal_id().as_str().to_owned(),
                text,
            });
        }
        envelopes.push(envelope);
    }
    (envelopes, pending)
}

impl Drop for Workspace {
    fn drop(&mut self) {
        // 在此 join 意味着会话的快照句柄会在进程退出或数据目录移动之前释放，而不是等操作
        // 系统什么时候高兴才释放。
        self.stop();
    }
}

/// 世界线程接受的东西。
enum Command {
    /// 投影一块页面，在 `reply` 上作答。
    Project {
        request: ProjectionRequest,
        correlation_id: String,
        reply: SyncSender<Result<ProjectionAnswer, ApiError>>,
    },
    /// fold 一个层的读模型，在 `reply` 上作答。
    LayerView {
        request: LayerViewRequest,
        correlation_id: String,
        reply: SyncSender<Result<LayerViewAnswer, ApiError>>,
    },
    /// 读一块当前状态并回在 `reply` 上。
    StateView {
        request: StateViewRequest,
        correlation_id: String,
        reply: SyncSender<Result<StateViewAnswer, ApiError>>,
    },
    /// 读一屏天空并回在 `reply` 上（R37）。
    SkyView {
        world_id: WorldId,
        correlation_id: String,
        reply: SyncSender<Result<SkyViewAnswer, ApiError>>,
    },
    /// 读一个实体这一生的履历并回在 `reply` 上（JOB-0109）。
    EntityHistory {
        request: HistoryRequest,
        correlation_id: String,
        reply: SyncSender<Result<EntityHistoryAnswer, ApiError>>,
    },
    /// 导出一个世界的成长日志，在 `reply` 上作答。
    GrowthExport {
        world_id: WorldId,
        correlation_id: String,
        reply: SyncSender<Result<GrowthExportAnswer, ApiError>>,
    },
    /// 在一个世界上跑 `ticks` 个 tick，在 `reply` 上作答。
    ///
    /// 唯一会写的命令；其它每一条都只是观察这个命令让会话保持 `Running` 的状态。
    Advance {
        world_id: WorldId,
        identity: crate::access::Identity,
        ticks: u32,
        correlation_id: String,
        reply: SyncSender<Result<AdvanceAnswer, ApiError>>,
    },
    /// 提交一条玩家命令（R31）：只排队，不移动时钟、不保存。
    PlayerInput {
        world_id: WorldId,
        identity: crate::access::Identity,
        request: Box<crate::command::PlayerCommandRequest>,
        correlation_id: String,
        reply: SyncSender<Result<PlayerCommandAnswer, ApiError>>,
    },
    /// 用指定内容包建出一个世界，建好后直接成为当前会话。
    CreateWorld {
        archetype: String,
        seed: String,
        name: Option<String>,
        content_pack: Option<String>,
        /// 内容包里的哪套命名预设（JOB-0121）；`None` 表示按包的 `rules` 段或默认值。
        ruleset: Option<String>,
        correlation_id: String,
        reply: SyncSender<Result<CreatedWorldAnswer, ApiError>>,
    },
    /// 提交已完成的 AI proposal，然后报告这个 tick 可能问到的主题。
    AiPump {
        candidates: Vec<NarratedCandidate>,
        tick: Tick,
        max_contexts: usize,
        reply: SyncSender<AiPumpAnswer>,
    },
    /// 关闭会话并退出线程。
    Stop,
}

/// 一轮 AI 产出了什么：会话收下的 proposal，以及要问到的主题。
#[derive(Debug, Default)]
struct AiPumpAnswer {
    submission: Submission,
    attach: NarrativeAttach,
    contexts: Vec<AiContext>,
}

/// 世界线程的句柄。
#[derive(Debug)]
struct Worker {
    requests: Sender<Command>,
    thread: JoinHandle<()>,
}

impl Worker {
    fn spawn(data_dir: PathBuf, correlation_id: &str) -> Result<Self, ApiError> {
        let (requests, inbox) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("studio-world-session".to_string())
            .spawn(move || serve(&data_dir, &inbox))
            .map_err(|error| {
                ApiError::internal(
                    format!("cannot start the world session thread: {error}"),
                    correlation_id,
                )
            })?;
        Ok(Self { requests, thread })
    }

    fn stop(self) {
        let _ = self.requests.send(Command::Stop);
        // 一个 panic 的世界线程已经通过断开的通道告诉了调用方；join 的错误本身没有更多
        // 可说的。
        let _ = self.thread.join();
    }
}

/// 世界线程：拥有会话，一次回答一个投影。
fn serve(data_dir: &Path, inbox: &Receiver<Command>) {
    let mut open: Option<OpenWorld> = None;
    while let Ok(command) = inbox.recv() {
        match command {
            Command::Stop => break,
            Command::Project {
                request,
                correlation_id,
                reply,
            } => {
                let answer = project(data_dir, &mut open, &request, &correlation_id);
                // 接收端被丢弃意味着调用方已放弃（超时）；答案无人使用。
                let _ = reply.send(answer);
            }
            Command::LayerView {
                request,
                correlation_id,
                reply,
            } => {
                let answer = layer_view_of(data_dir, &mut open, &request, &correlation_id);
                // 接收端被丢弃意味着调用方已放弃（超时）；答案无人使用。
                let _ = reply.send(answer);
            }
            Command::StateView {
                request,
                correlation_id,
                reply,
            } => {
                let answer = state_view_of(data_dir, &mut open, &request, &correlation_id);
                // 接收端被丢弃意味着调用方已放弃（超时）；答案无人使用。
                let _ = reply.send(answer);
            }
            Command::SkyView {
                world_id,
                correlation_id,
                reply,
            } => {
                let answer = sky_view_of(data_dir, &mut open, world_id, &correlation_id);
                // 接收端被丢弃意味着调用方已放弃（超时）；答案无人使用。
                let _ = reply.send(answer);
            }
            Command::EntityHistory {
                request,
                correlation_id,
                reply,
            } => {
                let answer = entity_history_of(data_dir, &mut open, &request, &correlation_id);
                // 接收端被丢弃意味着调用方已放弃（超时）；答案无人使用。
                let _ = reply.send(answer);
            }
            Command::GrowthExport {
                world_id,
                correlation_id,
                reply,
            } => {
                let answer = growth_export_of(data_dir, &mut open, world_id, &correlation_id);
                // 接收端被丢弃意味着调用方已放弃（超时）；答案无人使用。
                let _ = reply.send(answer);
            }
            Command::Advance {
                world_id,
                identity,
                ticks,
                correlation_id,
                reply,
            } => {
                let answer = advance_of(
                    data_dir,
                    &mut open,
                    world_id,
                    &identity,
                    ticks,
                    &correlation_id,
                );
                // 接收端被丢弃意味着调用方已放弃（超时）；答案无人使用，
                // 而它跑过的那些 ticks 仍然被保存 —— 一个已提交的 tick 就是事实，即便调用方
                // 早已不再听，也不会为了对齐听到的结果而回滚任何 tick。
                let _ = reply.send(answer);
            }
            Command::PlayerInput {
                world_id,
                identity,
                request,
                correlation_id,
                reply,
            } => {
                let answer = player_command_of(
                    data_dir,
                    &mut open,
                    world_id,
                    &identity,
                    *request,
                    &correlation_id,
                );
                let _ = reply.send(answer);
            }
            Command::CreateWorld {
                archetype,
                seed,
                name,
                content_pack,
                ruleset,
                correlation_id,
                reply,
            } => {
                let answer = create_world_of(
                    data_dir,
                    &mut open,
                    &archetype,
                    &seed,
                    name.as_deref(),
                    content_pack.as_deref(),
                    ruleset.as_deref(),
                    &correlation_id,
                );
                // 一个被丢弃的接收端意味着调用方已放弃（超时）；它与「世界没建成」是两件事：
                // 建成的世界已经落盘，删掉它会让一次成功的写入变成一次消失的文件。
                let _ = reply.send(answer);
            }
            Command::AiPump {
                candidates,
                tick,
                max_contexts,
                reply,
            } => {
                let answer = ai_world_turn(&mut open, &candidates, data_dir, tick, max_contexts);
                // 接收端被丢弃意味着调用方已放弃（超时）；答案无人使用。
                let _ = reply.send(answer);
            }
        }
    }
    // `open` 在此 drop：会话及其索引句柄在这个线程上释放。
}

/// 提交已完成的 proposal，然后报告这个 tick 可能问到的主题。
///
/// 两半都需要会话，所以它们在这个线程上一起发生。没有世界打开时既无可提交也无从询问，
/// 于是答案为空而不是报错：一个闲置的应用仍然会得到一份格式良好的报告。
fn ai_world_turn(
    open: &mut Option<OpenWorld>,
    candidates: &[NarratedCandidate],
    data_dir: &Path,
    tick: Tick,
    max_contexts: usize,
) -> AiPumpAnswer {
    let Some(current) = open.as_mut() else {
        return AiPumpAnswer::default();
    };

    // 惰性打开副通道，且只在这一回合确实带着散文时。一回合全是兜底（默认模式，或回答得
    // 很糟的模型）就根本不创建文件，这正是让一个非叙事世界在磁盘上和状态里都保持字节一致的
    // 原因。
    let needs_store = candidates.iter().any(NarratedCandidate::has_text);
    if needs_store && current.narratives.is_none() {
        let path = world_paths(data_dir, current.world_id).narratives();
        match NarrativeStore::open(&path) {
            Ok(store) => current.narratives = Some(store),
            // 打不开的副通道不能阻止世界前进：proposal 仍然会在下面被提交，而每一句话都会被
            // 以 `NARRATIVE_STORE_UNAVAILABLE` 拒绝，并报告给调用方。
            Err(_) => current.narratives = None,
        }
    }

    let (submission, attach) = submit_narrated(
        &mut current.session,
        current.narratives.as_mut(),
        candidates,
    );
    let contexts = AiContext::for_world(current.session.world(), tick, max_contexts);
    AiPumpAnswer {
        submission,
        attach,
        contexts,
    }
}

/// 那个唯一打开的会话，以及它所属的世界。
#[derive(Debug)]
struct OpenWorld {
    world_id: WorldId,
    session: WorldSession<SqliteSaveSink>,
    /// 这个世界的散文副通道，在第一次叙事回合时打开。
    narratives: Option<NarrativeStore>,
}

/// 复用或替换已打开的会话，然后投影这一页。
fn project(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    request: &ProjectionRequest,
    correlation_id: &str,
) -> Result<ProjectionAnswer, ApiError> {
    let world_id = parse_world_id(&request.world_id, correlation_id)?;
    let used = open_world(data_dir, open, world_id, correlation_id)?;

    let Some(current) = open.as_ref() else {
        return Err(ApiError::internal(
            "the world session disappeared before the page could be built",
            correlation_id,
        ));
    };

    // `projection_query_with_history` 是 §5.3 的入口，它让宿主打日志用的 id 和 UI 报错用的 id
    // 是同一个字符串。只有 `event_feed` 能翻到活日志之前，所以只有那个视图会为打开归档付出
    // 代价（JOB-0090）。
    let mut archive = if request.view == "event_feed" {
        open_event_archive(data_dir, current.world_id, correlation_id)?
    } else {
        None
    };
    // 归档通过投影那个窄 trait 读取，而不是作为 `ArchiveFile`：投影层不该知道文件格式，
    // 只知道「更早的行」。
    let history: Option<&mut (dyn crate::projection::EventHistory + 'static)> = archive
        .as_mut()
        .map(|open| open as &mut (dyn crate::projection::EventHistory + 'static));
    let page = crate::projection::projection_query_with_history(
        current.session.world(),
        request,
        history,
        correlation_id,
    )?;

    Ok(ProjectionAnswer {
        page,
        session: used,
    })
}

/// 打开世界的归档，好让 `event_feed` 能翻到活日志之前（JOB-0090）。
///
/// 归档按设计是可选的：一个从不保留任何东西的世界没有文件，而那不是错误 —— 它只意味着
/// 活日志就是全部历史。存在却读不出来的文件*才*是错误：「历史到此为止」和「历史读不出来」
/// 之间的区别不能被吞掉，否则这条流会对过去默默说谎。
fn open_event_archive(
    data_dir: &Path,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<Option<ArchiveFile>, ApiError> {
    let path = WorldPaths::under_data_dir(data_dir, &world_id.to_hex()).archive();
    match ArchiveFile::open(&path, world_id) {
        Ok(archive) => Ok(Some(archive)),
        Err(ArchiveError::Io(source)) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ApiError::internal(
            format!("archive at {} cannot be read: {source}", path.display()),
            correlation_id,
        )),
    }
}
/// 复用或替换已打开的会话，然后 fold 一个层的读模型。
///
/// 层名先于 world id 校验是有意为之：一个写错的 `layer` 在被拒绝之前，不该打开存档文件，
/// 更不该建起一个整会话。两个校验都很便宜，但只有顺序能决定贵的那个能不能被跳过。
fn layer_view_of(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    request: &LayerViewRequest,
    correlation_id: &str,
) -> Result<LayerViewAnswer, ApiError> {
    let layer = LayerKind::parse(&request.layer)
        .ok_or_else(|| LayerKind::unknown_layer(&request.layer, correlation_id))?;
    let world_id = parse_world_id(&request.world_id, correlation_id)?;
    let used = open_world(data_dir, open, world_id, correlation_id)?;

    let Some(current) = open.as_ref() else {
        return Err(ApiError::internal(
            "the world session disappeared before the read model could be built",
            correlation_id,
        ));
    };

    Ok(LayerViewAnswer {
        // 权威是会话而不是请求：上面的复用检查保证两者一致，但答案要说的正是「fold 的是
        // 哪一个」。
        view: crate::layer_view::layer_view_dto(layer, current.world_id, current.session.world()),
        session: used,
    })
}

/// 复用或替换已打开的会话，然后读一块当前状态。
///
/// 和 [`layer_view_of`] 一样，层名先于 world id 校验：写错的层名不该先把存档文件打开、
/// 更不该先建一个整会话再被拒。两个校验都很便宜，但只有顺序能决定贵的那个能不能被跳过。
fn state_view_of(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    request: &StateViewRequest,
    correlation_id: &str,
) -> Result<StateViewAnswer, ApiError> {
    let layer = StateLayerKind::parse(&request.layer)
        .ok_or_else(|| StateLayerKind::unknown_layer(&request.layer, correlation_id))?;
    let world_id = parse_world_id(&request.world_id, correlation_id)?;
    let used = open_world(data_dir, open, world_id, correlation_id)?;

    let Some(current) = open.as_ref() else {
        return Err(ApiError::internal(
            "the world session disappeared before the read model could be built",
            correlation_id,
        ));
    };

    Ok(StateViewAnswer {
        // 权威是会话而不是请求：上面的复用检查保证两者一致，但答案要说的正是「读的是哪一个」。
        view: crate::state_view::state_view_dto(layer, current.world_id, current.session.world()),
        session: used,
    })
}

/// 复用或替换已打开的会话，然后读一屏天空（R37）。
fn sky_view_of(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<SkyViewAnswer, ApiError> {
    let used = open_world(data_dir, open, world_id, correlation_id)?;

    let Some(current) = open.as_ref() else {
        return Err(ApiError::internal(
            "the world session disappeared before the sky could be projected",
            correlation_id,
        ));
    };

    // 48 小时日之类的世界历在这里是显式失败，而不是截断成 24 小时：这不是参数错误，
    // 而是这个世界的历法不支持节气/月相，所以走 internal 并把底层原因带出来。
    let view = crate::sky::sky_view_dto(&current.world_id.to_hex(), current.session.world())
        .map_err(|error| {
            ApiError::internal(format!("sky projection failed: {error}"), correlation_id)
        })?;

    Ok(SkyViewAnswer {
        view,
        session: used,
    })
}

/// 复用或替换已打开的会话，然后读一个实体这一生的履历（JOB-0109）。
///
/// 实体 id 先于 world id 校验，理由与 [`state_view_of`] 相同：写错的 id 不该先把存档文件
/// 打开、更不该先建一个整会话再被拒。实体是否存在只有进了世界才查得了，所以那条判断留到
/// [`crate::history::entity_history`] 里。
///
/// 归档是可选来源：没有归档文件不是错误，只说明能查到的历史只剩活日志那一段；存在却打不开
/// 的归档则要如实报错，否则「到此为止」和「读不出来」就混成一件了——与 event_feed 同一条规矩。
fn entity_history_of(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    request: &HistoryRequest,
    correlation_id: &str,
) -> Result<EntityHistoryAnswer, ApiError> {
    crate::history::parse_entity_id(&request.entity_id, correlation_id)?;
    let world_id = parse_world_id(&request.world_id, correlation_id)?;
    let used = open_world(data_dir, open, world_id, correlation_id)?;

    let Some(current) = open.as_ref() else {
        return Err(ApiError::internal(
            "the world session disappeared before the history could be read",
            correlation_id,
        ));
    };

    let mut archive = open_event_archive(data_dir, current.world_id, correlation_id)?;
    let reader: Option<&mut (dyn crate::projection::EventHistory + 'static)> = archive
        .as_mut()
        .map(|open| open as &mut (dyn crate::projection::EventHistory + 'static));
    let history =
        crate::history::entity_history(current.session.world(), request, reader, correlation_id)?;

    Ok(EntityHistoryAnswer {
        history,
        session: used,
    })
}

/// 复用或替换已打开的会话，然后写那个世界的成长日志。
///
/// 导出通过 [`crate::growth::growth_export`] 读取副通道，它自己判定「还没有副通道」：一个
/// 从不叙事的世界会得到一份空日志和 `narrative-store-missing` 的理由，而不是一个错误，
/// 也不会留下一个空的 `narrative.sqlite`。
fn growth_export_of(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<GrowthExportAnswer, ApiError> {
    let used = open_world(data_dir, open, world_id, correlation_id)?;

    let Some(current) = open.as_ref() else {
        return Err(ApiError::internal(
            "the world session disappeared before the growth journal could be written",
            correlation_id,
        ));
    };

    Ok(GrowthExportAnswer {
        // 权威是会话而不是请求，说的是导出的是哪一个世界。
        report: crate::growth::growth_export(data_dir, current.session.world(), current.world_id)?,
        session: used,
    })
}

/// 打开或复用会话，然后在它上面跑 ticks 并保存一次。
///
/// `current.session` 必须是 `&mut`：这是本 crate 里唯一一处给世界线程的会话一个可变借用、
/// 用来移动时钟的地方。其它一切地方都通过 `&` 读 [`OpenWorld::session`]。
///
/// 被拒绝的回合数在 [`open_world`] 之前就返回，所以请求既不会打开存档文件，也不会碰已经
/// 打开的那个会话 —— 它点名的世界纹丝不动，而这正是原子性测试通过比较 ticks 而非相信本
/// 注释所断言的东西。
fn advance_of(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    world_id: WorldId,
    identity: &crate::access::Identity,
    ticks: u32,
    correlation_id: &str,
) -> Result<AdvanceAnswer, ApiError> {
    if !identity.can_write() {
        return Err(crate::access::denied_identity(
            identity,
            "advance a world",
            correlation_id,
        ));
    }
    crate::advance::check_ticks(ticks, correlation_id)?;
    let used = open_world(data_dir, open, world_id, correlation_id)?;

    let Some(current) = open.as_mut() else {
        return Err(ApiError::internal(
            "the world session disappeared before it could be advanced",
            correlation_id,
        ));
    };

    // 先把本会话的裁决与命令输入追加进日志，再推进并保存：两者都是“将被这次提交
    // 落地”的旁证。写失败时世界不动；领先快照的尾巴由打开世界时的
    // `load_committed(快照 tick)` 过滤。
    crate::command::record_command_decisions(
        world_paths(data_dir, world_id).root(),
        &current.session,
    )
    .map_err(|error| {
        ApiError::internal(
            format!("世界没有推进：命令裁决台账没有写进去：{error}"),
            correlation_id,
        )
    })?;
    crate::command::record_command_history(
        world_paths(data_dir, world_id).root(),
        &current.session,
    )
    .map_err(|error| {
        ApiError::internal(
            format!("世界没有推进：命令输入日志没有写进去：{error}"),
            correlation_id,
        )
    })?;

    let result = crate::advance::advance_requested(&mut current.session, ticks, correlation_id)?;

    Ok(AdvanceAnswer {
        report: result,
        session: used,
    })
}

/// 打开或复用会话，然后把一条玩家命令交给它排队（R31）。
///
/// 与 [`advance_of`] 共用同一份会话：命令排的队正是下一次推进要落地的队。这也是
/// 命令队列不跨进程的原因 —— 它活在会话里，而不是存档里（OPEN-48）。
fn player_command_of(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    world_id: WorldId,
    identity: &crate::access::Identity,
    request: crate::command::PlayerCommandRequest,
    correlation_id: &str,
) -> Result<PlayerCommandAnswer, ApiError> {
    let used = open_world(data_dir, open, world_id, correlation_id)?;
    let Some(current) = open.as_mut() else {
        return Err(ApiError::internal(
            "the world session disappeared before the command could be handed over",
            correlation_id,
        ));
    };
    let mut request = request;
    request.world_id = world_id.to_hex();
    Ok(PlayerCommandAnswer {
        result: crate::command::submit_player_command_authenticated(
            world_paths(data_dir, world_id).root(),
            identity,
            &mut current.session,
            &request,
            correlation_id,
        )?,
        session: used,
    })
}

/// 用内容包生成世界、落盘，并把新会话装进世界线程。
///
/// 生成与 materialise 只碰内存，所以它们失败时没有任何副作用；目录建出来之后才需要守卫。
/// 建好的会话不「重开」：它就是最终要服务投影的那一个，保存一次之后直接放进 OpenWorld，
/// 于是「建世界」到「第一个页面」之间没有第二次解码。
// 参数与 [`WorldSessions::create_world`] 一一对应，所以同样放行参数个数。
#[allow(clippy::too_many_arguments)]
fn create_world_of(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    archetype: &str,
    seed: &str,
    name: Option<&str>,
    content_pack: Option<&str>,
    ruleset: Option<&str>,
    correlation_id: &str,
) -> Result<CreatedWorldAnswer, ApiError> {
    // 先做两件纯内存的校验：写错的种子和写错的档案名不该碰到磁盘上的内容包。
    let seed = parse_seed(seed, correlation_id)?;
    let archetype = crate::materialise::parse_archetype(archetype, correlation_id)?;

    let (pack, pack_label, pack_origin) = world_pack(data_dir, content_pack, correlation_id)?;

    let generated =
        crate::materialise::generate_with_pack(archetype, seed, name, &pack, correlation_id)?;
    // 点的哪套预设由物化决定：它在包里找不到就报 "unknown-ruleset"，并把可用编号列出来
    // （JOB-0121）。规则本身与世界一起落在 `state.rules`，编号落在 `state.world_ruleset`。
    let state = crate::materialise::materialise_with_pack_and_ruleset(
        &generated,
        &pack,
        ruleset,
        correlation_id,
    )?;
    // 先算摘要再交给会话：save() 之后状态归会话所有，而摘要说的正是「这一刻的状态」。
    let state_hash = crate::export::hash::to_hex(&world_sim::state_hash(&state));

    let world_id = generated.world_id;
    let paths = world_paths(data_dir, world_id);
    if paths.root().exists() {
        return Err(ApiError::invalid_argument(
            format!(
                "世界 {} 已经存在（{}）；世界 id 是生成输出的摘要，撞上意味着该换一个种子",
                world_id.to_hex(),
                paths.root().display()
            ),
            correlation_id,
        ));
    }

    paths.create_save_dirs().map_err(|error| {
        ApiError::internal(
            format!("世界目录 {} 建不出来：{error}", paths.root().display()),
            correlation_id,
        )
    })?;
    let mut install = WorldInstall::arm(paths.root().to_path_buf());

    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).map_err(|error| {
        ApiError::internal(
            format!(
                "新建世界的存档索引 {} 打不开：{error}",
                paths.index().display()
            ),
            correlation_id,
        )
    })?;
    let registry = world_sim::default_registry().map_err(|error| {
        ApiError::internal(format!("系统注册表建不出来：{error}"), correlation_id)
    })?;
    let mut session = WorldSession::new(state, registry, sink);
    let meta = session.save().map_err(|error| {
        ApiError::internal(
            format!("新世界的第一份存档写不进去：{error}"),
            correlation_id,
        )
    })?;
    install.disarm();

    let report = CreatedWorldReport {
        world_id: world_id.to_hex(),
        // 世界名以状态为准：生成器可能给了一个名字，也可能按档案自己起了一个。
        name: session.world().meta.name.clone(),
        tick: meta.tick.get().to_string(),
        revision: meta.revision.get().to_string(),
        directory: paths.root().display().to_string(),
        content_pack: pack_label,
        content_origin: pack_origin,
        state_hash,
        correlation_id: correlation_id.to_owned(),
    };

    // 直接接管会话：上一个世界在这里被丢掉，与 open_world 的「先关后开」是同一条规则。
    *open = Some(OpenWorld {
        world_id,
        session,
        narratives: None,
    });

    Ok(CreatedWorldAnswer {
        report,
        session: SessionUse::Opened,
    })
}

/// 把 wire 上送来的十进制种子解析成 u64。
///
/// 只负责「是不是一个十进制无符号 64 位整数」；「这个种子能不能用」由生成器判定，
/// 那里才是种子合同（一基句柄，而不是随机抽签）的定义处。
fn parse_seed(text: &str, correlation_id: &str) -> Result<u64, ApiError> {
    text.trim().parse::<u64>().map_err(|error| {
        ApiError::invalid_argument(
            format!("种子 {text:?} 不是十进制无符号 64 位整数：{error}"),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": crate::materialise::REASON_UNUSABLE_SEED }))
    })
}

/// 建世界要用的内容包，以及报告里写的「用的哪个包」和「包从哪来」。
///
/// 两个字符串都从包里算出来而不是从请求里抄一遍，免得请求说 user、包其实是内置包。
/// 兼容性判断也只在这里做一次：不兼容的包生成出来的世界会缺字段，错误会推迟到几十个 tick
/// 之后才以另一种形状暴露。
fn world_pack(
    data_dir: &Path,
    content_pack: Option<&str>,
    correlation_id: &str,
) -> Result<(ContentPack, String, String), ApiError> {
    let requested = content_pack.map(str::trim).filter(|id| !id.is_empty());
    let (pack, label) = match requested {
        Some(pack_id) => {
            let pack = load_pack(data_dir, pack_id, correlation_id)?;
            check_dataset_compatibility(pack.dataset_version().get(), correlation_id)?;
            (pack, pack_id.to_owned())
        }
        None => {
            let pack = ContentPack::embedded()
                .map_err(|error| {
                    ApiError::internal(format!("内置内容包读不出来：{error}"), correlation_id)
                        .with_details(serde_json::json!({
                            "reason": crate::materialise::REASON_CONTENT_UNAVAILABLE,
                        }))
                })?
                .clone();
            (pack, "builtin".to_owned())
        }
    };
    let origin = match pack.content_origin() {
        ContentOrigin::User => "user",
        ContentOrigin::Builtin => "builtin",
    };
    Ok((pack, label, origin.to_owned()))
}
/// 在世界线程上打开 `world_id`，或复用一个已经持有它的会话。
///
/// 返回这是一次复用还是一次打开，命令据此打日志：工作区的唯一规则是至多存在一个会话，
/// 所以换世界必须在加载下一个*之前*丢掉上一个会话 —— 于是一次失败的加载会什么也不留，
/// 而不是在一个要求另一个世界的请求之下让旧世界继续活着。
fn open_world(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<SessionUse, ApiError> {
    if matches!(open, Some(current) if current.world_id == world_id) {
        return Ok(SessionUse::Reused);
    }

    *open = None;
    let session = open_requested_world(data_dir, world_id, correlation_id)?;
    *open = Some(OpenWorld {
        world_id,
        session,
        narratives: None,
    });
    Ok(SessionUse::Opened)
}

/// 在碰磁盘之前校验 UI 发来的 id。
///
/// `app-api` 会对着已加载的状态做同样的检查，但调用方必须先把 id 解析成一个目录，所以
/// 它等不到投影开口。这里的措辞照搬投影自己的措辞，好让用户对同一个错误只看到一套说法。
fn parse_world_id(text: &str, correlation_id: &str) -> Result<WorldId, ApiError> {
    if text.trim().is_empty() {
        return Err(ApiError::invalid_argument(
            "missing world_id; the request must name the world to project",
            correlation_id,
        ));
    }
    WorldId::from_hex(text).map_err(|source| {
        ApiError::invalid_argument(
            format!("malformed world_id {text:?}: {source}"),
            correlation_id,
        )
    })
}

/// 打开一个请求点名的世界，区分「没有这个世界」与「世界坏了」。
///
/// 目录里没有的 world id 是调用方的错误（`INVALID_ARGUMENT`：UI 拿着一份过期的列表）。
/// 其它一切 —— 读不出的索引、解码不了的快照 —— 都是 `INTERNAL`，因为没有哪个用户操作能修好它。
fn open_requested_world(
    data_dir: &Path,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<WorldSession<SqliteSaveSink>, ApiError> {
    let index = world_paths(data_dir, world_id).index();
    if !index.is_file() {
        return Err(ApiError::invalid_argument(
            format!(
                "unknown world_id {:?}: no save index at {}",
                world_id.to_hex(),
                index.display()
            ),
            correlation_id,
        ));
    }
    open_world_session(data_dir, world_id, correlation_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer_view::{LayerView, REASON_UNKNOWN_LAYER};
    use crate::test_support::{TempDataDir, load_world, seed_world, seed_world_with};
    use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Revision, Tick};
    use world_sim::projection::state_hash;
    use world_sim::state::{Being, Location, Region};
    use world_store::CommandLog;

    fn world(byte: u8) -> WorldId {
        WorldId::from_bytes([byte; 16])
    }

    fn request(world_id: WorldId, view: &str) -> ProjectionRequest {
        ProjectionRequest {
            world_id: world_id.to_hex(),
            view: view.to_string(),
            cursor: None,
            limit: None,
        }
    }

    #[test]
    fn a_page_reuses_the_open_session_and_reopens_on_a_world_change() {
        let data_dir = TempDataDir::new("workspace-reopen");
        let first = world(0x51);
        let second = world(0x52);
        seed_world(data_dir.path(), first, "First", 5, 2);
        seed_world(data_dir.path(), second, "Second", 6, 3);

        let mut workspace = Workspace::new();
        assert_eq!(workspace.data_dir(), None);

        let opened = workspace
            .projection_query(data_dir.path(), &request(first, "world_overview"), "corr-1")
            .expect("first world projects");
        assert_eq!(opened.session, SessionUse::Opened);
        assert_eq!(opened.page.world_id, first.to_hex());
        assert_eq!(workspace.data_dir(), Some(data_dir.path()));

        let reused = workspace
            .projection_query(data_dir.path(), &request(first, "being_list"), "corr-2")
            .expect("same world projects again");
        assert_eq!(reused.session, SessionUse::Reused, "same world stays open");

        let switched = workspace
            .projection_query(
                data_dir.path(),
                &request(second, "world_overview"),
                "corr-3",
            )
            .expect("second world projects");
        assert_eq!(switched.session, SessionUse::Opened, "world change reopens");
        assert_eq!(switched.page.world_id, second.to_hex());
        assert_eq!(
            switched.page.revision,
            Revision::new(3).to_string(),
            "the page reports the world that is now open"
        );

        workspace.stop();
        assert_eq!(workspace.data_dir(), None);
    }

    /// 换世界必须在尝试打开下一个*之前*丢掉已打开的会话。
    ///
    /// 这个顺序可以通过一次失败的切换观察到：如果在加载新世界时上一个会话仍然开着，那么一次
    /// 失败的加载会把它留在打开状态，再次请求旧世界就会是一次*复用*。它必须是一次打开，因为
    /// 「永不持有两个会话」意味着加载失败时旧的已经没了。
    #[test]
    fn a_failed_world_change_leaves_no_session_open() {
        let data_dir = TempDataDir::new("workspace-drop-first");
        let first = world(0x61);
        let broken = world(0x62);
        seed_world(data_dir.path(), first, "First", 3, 1);

        // 一条目录记录，它的存档索引存在却打不开：这个世界是坏了而不是不存在，所以这次切换
        // 在丢弃之后以 INTERNAL 失败。
        let broken_paths = world_paths(data_dir.path(), broken);
        std::fs::create_dir_all(broken_paths.root()).expect("create the broken world dir");
        std::fs::write(broken_paths.index(), b"not a database").expect("write the corrupt index");

        let mut workspace = Workspace::new();
        let opened = workspace
            .projection_query(data_dir.path(), &request(first, "world_overview"), "corr-1")
            .expect("the good world opens");
        assert_eq!(opened.session, SessionUse::Opened);

        let error = workspace
            .projection_query(
                data_dir.path(),
                &request(broken, "world_overview"),
                "corr-2",
            )
            .expect_err("the broken world must fail the switch");
        assert_eq!(error.code.as_str(), "INTERNAL");
        assert_eq!(error.correlation_id, "corr-2");

        let reopened = workspace
            .projection_query(data_dir.path(), &request(first, "world_overview"), "corr-3")
            .expect("the good world still projects");
        assert_eq!(
            reopened.session,
            SessionUse::Opened,
            "a failed switch must not leave the previous session open: two sessions would \
             then exist and the failed load would have been attempted alongside a live one"
        );
    }

    #[test]
    fn a_page_does_not_carry_the_world_state_across_the_channel() {
        // 跨线程边界的 DTO 正是 §5.3 的封套：世界自己的类型（WorldState、SaveMeta）在这里
        // 没有 wire 形态。
        let data_dir = TempDataDir::new("workspace-dto");
        let world_id = world(0x53);
        seed_world(data_dir.path(), world_id, "Envelope", 8, 4);

        let mut workspace = Workspace::new();
        let page = workspace
            .projection_query(
                data_dir.path(),
                &request(world_id, "world_overview"),
                "corr-dto",
            )
            .expect("projects")
            .page;

        let wire = serde_json::to_value(&page).expect("page serializes");
        let mut fields: Vec<&str> = wire
            .as_object()
            .expect("page is an object")
            .keys()
            .map(String::as_str)
            .collect();
        // `serde_json::Map` 默认对键排序，所以按名字集合来比较。
        fields.sort_unstable();
        let mut expected = vec![
            "world_id",
            "view",
            "revision",
            "reset",
            "rows",
            "next_cursor",
            "projection_hash",
        ];
        expected.sort_unstable();
        assert_eq!(
            fields, expected,
            "only the §5.3 envelope crosses the boundary"
        );
    }

    #[test]
    fn empty_world_id_is_invalid_argument() {
        let data_dir = TempDataDir::new("workspace-empty-id");
        let mut workspace = Workspace::new();
        let mut request = request(world(0x54), "world_overview");
        request.world_id = "   ".to_string();

        let error = workspace
            .projection_query(data_dir.path(), &request, "corr-empty")
            .expect_err("an empty world_id cannot name a world");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(error.correlation_id, "corr-empty");
    }

    #[test]
    fn malformed_world_id_is_invalid_argument() {
        let data_dir = TempDataDir::new("workspace-bad-id");
        let mut workspace = Workspace::new();
        let mut request = request(world(0x55), "world_overview");
        request.world_id = "WID_NOT_HEX".to_string();

        let error = workspace
            .projection_query(data_dir.path(), &request, "corr-bad-id")
            .expect_err("a non-hex id cannot name a world");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert!(
            error.message.contains("malformed world_id"),
            "message: {}",
            error.message
        );
    }

    #[test]
    fn unknown_world_id_is_invalid_argument() {
        let data_dir = TempDataDir::new("workspace-unknown");
        let mut workspace = Workspace::new();

        let error = workspace
            .projection_query(
                data_dir.path(),
                &request(world(0x56), "world_overview"),
                "corr-unknown",
            )
            .expect_err("a world that is not on disk cannot be projected");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert!(
            error.message.contains("unknown world_id"),
            "message: {}",
            error.message
        );
    }

    #[test]
    fn request_errors_keep_the_host_correlation_id() {
        let data_dir = TempDataDir::new("workspace-cid");
        let world_id = world(0x57);
        seed_world(data_dir.path(), world_id, "Ids", 2, 1);

        let mut workspace = Workspace::new();
        let error = workspace
            .projection_query(
                data_dir.path(),
                &request(world_id, "not_a_view"),
                "corr-view",
            )
            .expect_err("an unknown view must fail");

        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(
            error.correlation_id, "corr-view",
            "the UI error and the studio log line must be joinable"
        );
        assert!(
            error.message.contains("not_a_view"),
            "message: {}",
            error.message
        );
    }

    #[test]
    fn a_fresh_workspace_opens_the_latest_save() {
        let data_dir = TempDataDir::new("workspace-latest");
        let world_id = world(0x58);
        seed_world(data_dir.path(), world_id, "Latest", 11, 6);

        let mut workspace = Workspace::new();
        let page = workspace
            .projection_query(
                data_dir.path(),
                &request(world_id, "world_overview"),
                "corr-latest",
            )
            .expect("projects")
            .page;

        assert_eq!(page.view, "world_overview");
        assert_eq!(page.revision, Revision::new(6).to_string());
        assert_eq!(page.rows.len(), 1, "one world overview row");
        let row = serde_json::to_value(&page.rows[0]).expect("the overview row serializes");
        assert_eq!(
            row["tick"],
            serde_json::json!("11"),
            "the page reports the saved tick as a decimal string"
        );
    }

    /// 来自 job 的验收标准：工作区的页面，必须与 §5.3 投影在同一状态上被直接调用时返回的
    /// 页面相同 —— 对每个视图，无论是结构体还是 wire 形态。
    #[test]
    fn projection_query_matches_app_api_on_the_same_state() {
        let data_dir = TempDataDir::new("workspace-parity");
        let world_id = world(0x42);
        seed_world(data_dir.path(), world_id, "Parity", 17, 4);

        let session = load_world(data_dir.path(), world_id);
        let mut workspace = Workspace::new();

        for view in ["world_overview", "being_list", "event_feed"] {
            let page_request = request(world_id, view);

            let direct = crate::projection_query(session.world(), &page_request)
                .expect("the projection reads the loaded state");
            let hosted = workspace
                .projection_query(data_dir.path(), &page_request, "corr-parity")
                .expect("the workspace projects the same world")
                .page;

            assert_eq!(hosted, direct, "view {view} must not diverge from app_api");
            assert_eq!(
                serde_json::to_value(&hosted).expect("hosted page serializes"),
                serde_json::to_value(&direct).expect("direct page serializes"),
                "the wire form of view {view} must be identical"
            );
        }
    }

    /// 投影是一次读。如果它推进或保存了世界，每次页面请求都会悄悄改变下一次返回的内容。
    #[test]
    fn projection_query_leaves_the_world_untouched() {
        let data_dir = TempDataDir::new("workspace-readonly");
        let world_id = world(0x59);
        seed_world(data_dir.path(), world_id, "Read Only", 30, 9);

        let session = load_world(data_dir.path(), world_id);
        let before = state_hash(session.world());

        let mut workspace = Workspace::new();
        for view in ["world_overview", "being_list", "event_feed"] {
            workspace
                .projection_query(data_dir.path(), &request(world_id, view), "corr-readonly")
                .expect("projects");
        }

        assert_eq!(
            state_hash(session.world()),
            before,
            "the world state must be byte-identical after projecting"
        );

        // 投影也不能提交存档或推进时间：目录仍然报告种子设置的 tick 和 revision。
        let catalog = crate::catalog::SaveIndexCatalog::open(data_dir.path(), "corr-readonly-list")
            .expect("catalog");
        let listed = crate::list_worlds(&catalog).expect("lists");
        assert_eq!(listed.len(), 1);
        assert_eq!(
            listed[0].revision, "9",
            "a projection must not commit a new save"
        );
        assert_eq!(listed[0].tick, "30", "a projection must not advance time");
    }

    /// 层读取的验收标准：世界线程作答的内容，必须与层自己的入口在同一状态上返回的内容相同
    /// —— 对全部六个层，无论是结构体还是 wire 形态。这里一旦漂移，就意味着 UI 展示的世界
    /// 与 fold 出来的世界不同。
    #[test]
    fn layer_view_matches_app_api_on_the_same_state() {
        let data_dir = TempDataDir::new("workspace-layer-parity");
        let world_id = world(0x61);
        seed_world(data_dir.path(), world_id, "Layers", 17, 4);

        let session = load_world(data_dir.path(), world_id);
        let state = session.world();
        let now = state.meta.tick;
        let expected = [
            (
                LayerKind::Politics,
                LayerView::Politics(Box::new(crate::views::politics::politics_view(state, now))),
            ),
            (
                LayerKind::Military,
                LayerView::Military(Box::new(crate::views::military::military_view(state))),
            ),
            (
                LayerKind::Exploration,
                LayerView::Exploration(Box::new(crate::views::exploration::exploration_view(
                    state,
                ))),
            ),
            (
                LayerKind::Stage,
                LayerView::Stage(Box::new(crate::views::stage::stage_view(state, now))),
            ),
            (
                LayerKind::Industry,
                LayerView::Industry(Box::new(crate::views::industry::industry_view(state))),
            ),
            (
                LayerKind::Culture,
                LayerView::Culture(Box::new(crate::views::culture::culture_view(state))),
            ),
        ];

        let mut workspace = Workspace::new();
        for (kind, direct) in expected {
            let hosted = workspace
                .layer_view(
                    data_dir.path(),
                    &LayerViewRequest {
                        world_id: world_id.to_hex(),
                        layer: kind.as_str().to_string(),
                    },
                    "corr-layer-parity",
                )
                .expect("the workspace folds every layer")
                .view;

            assert_eq!(hosted.layer, kind.as_str());
            assert_eq!(hosted.world_id, world_id.to_hex());
            assert_eq!(
                hosted.tick, "17",
                "the answer reports the saved tick as a decimal string"
            );
            assert_eq!(
                hosted.view,
                direct,
                "layer {} must not diverge from app_api",
                kind.as_str()
            );
            assert_eq!(
                serde_json::to_value(&hosted.view).expect("hosted view serializes"),
                serde_json::to_value(&direct).expect("direct view serializes"),
                "the wire form of layer {} must be identical",
                kind.as_str()
            );
        }
    }

    #[test]
    fn layer_view_reuses_a_warm_session_and_reopens_on_a_world_change() {
        let data_dir = TempDataDir::new("workspace-layer-session");
        let first = world(0x62);
        let second = world(0x63);
        seed_world(data_dir.path(), first, "First", 3, 1);
        seed_world(data_dir.path(), second, "Second", 5, 2);

        let mut workspace = Workspace::new();
        let mut ask = |world_id: WorldId, layer: &str| {
            workspace
                .layer_view(
                    data_dir.path(),
                    &LayerViewRequest {
                        world_id: world_id.to_hex(),
                        layer: layer.to_string(),
                    },
                    "corr-layer-session",
                )
                .expect("folds")
        };

        assert_eq!(
            ask(first, "military").session.as_str(),
            "opened",
            "the first read has to open the world"
        );
        assert_eq!(
            ask(first, "politics").session.as_str(),
            "reused",
            "a second layer of the same world must not reload it"
        );
        let switched = ask(second, "industry");
        assert_eq!(
            switched.session.as_str(),
            "opened",
            "a different world must replace the session"
        );
        assert_eq!(switched.view.world_id, second.to_hex());
        assert_eq!(
            ask(second, "exploration").session.as_str(),
            "reused",
            "the replacement session is warm too"
        );
    }

    /// `layer` 里的一个笔误是调用方最便宜的错误，必须在存档被打开之前就作答：无论那个世界
    /// 是否存在，未知层的裁决都相同。
    #[test]
    fn an_unknown_layer_is_rejected_before_the_world_is_opened() {
        let data_dir = TempDataDir::new("workspace-layer-unknown");
        let mut workspace = Workspace::new();

        let error = workspace
            .layer_view(
                data_dir.path(),
                &LayerViewRequest {
                    // 也刻意让它在磁盘上不存在：失败的原因必须是这个层。
                    world_id: world(0x64).to_hex(),
                    layer: "politix".to_string(),
                },
                "corr-layer-unknown",
            )
            .expect_err("an unknown layer cannot be folded");

        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(error.correlation_id, "corr-layer-unknown");
        assert!(
            error.message.contains("politix"),
            "message: {}",
            error.message
        );
        let details = error.details.expect("the reason is a stable detail");
        assert_eq!(details["reason"], serde_json::json!(REASON_UNKNOWN_LAYER));
    }

    /// 层读取是一次读。如果它推进或保存了世界，之后每一页都会在回答一个用户从未推进过的世界。
    #[test]
    fn layer_view_leaves_the_world_untouched() {
        let data_dir = TempDataDir::new("workspace-layer-readonly");
        let world_id = world(0x65);
        seed_world(data_dir.path(), world_id, "Untouched", 30, 9);

        let session = load_world(data_dir.path(), world_id);
        let before = state_hash(session.world());

        let mut workspace = Workspace::new();
        for kind in LayerKind::ALL {
            workspace
                .layer_view(
                    data_dir.path(),
                    &LayerViewRequest {
                        world_id: world_id.to_hex(),
                        layer: kind.as_str().to_string(),
                    },
                    "corr-layer-readonly",
                )
                .expect("folds");
        }

        assert_eq!(
            state_hash(session.world()),
            before,
            "the world state must be byte-identical after reading every layer"
        );

        let catalog =
            crate::catalog::SaveIndexCatalog::open(data_dir.path(), "corr-layer-readonly-list")
                .expect("catalog");
        let listed = crate::list_worlds(&catalog).expect("lists");
        assert_eq!(listed.len(), 1);
        assert_eq!(
            listed[0].revision, "9",
            "a layer read must not commit a new save"
        );
        assert_eq!(listed[0].tick, "30", "a layer read must not advance time");
    }

    #[test]
    fn a_layer_answer_does_not_carry_the_world_state_across_the_channel() {
        let data_dir = TempDataDir::new("workspace-layer-dto");
        let world_id = world(0x66);
        seed_world(data_dir.path(), world_id, "Envelope", 8, 4);

        let mut workspace = Workspace::new();
        let answer = workspace
            .layer_view(
                data_dir.path(),
                &LayerViewRequest {
                    world_id: world_id.to_hex(),
                    layer: "stage".to_string(),
                },
                "corr-layer-dto",
            )
            .expect("folds")
            .view;

        let wire = serde_json::to_value(&answer).expect("the answer serializes");
        let mut fields: Vec<&str> = wire
            .as_object()
            .expect("the answer is an object")
            .keys()
            .map(String::as_str)
            .collect();
        fields.sort_unstable();
        let mut expected = vec!["layer", "world_id", "tick", "coverage", "view"];
        expected.sort_unstable();
        assert_eq!(fields, expected, "only the envelope crosses the boundary");
        assert!(
            wire["view"].get("coverage").is_some(),
            "the layer keeps the coverage block it was built with"
        );
    }

    #[test]
    fn reply_timeout_is_long_enough_to_be_a_failure_not_a_slow_page() {
        // 投影是一次内存读取；任何接近这个上界的耗时都说明机器坏了。
        assert!(REPLY_TIMEOUT >= Duration::from_secs(5));
        assert_eq!(SessionUse::Reused.as_str(), "reused");
        assert_eq!(SessionUse::Opened.as_str(), "opened");
    }

    #[test]
    fn tick_and_revision_helpers_agree_with_the_domain_types() {
        // 守住 fixture：一个错的 `Tick` 会让上面每条断言都失去意义。
        assert_eq!(Tick::new(42).to_string(), "42");
        assert_eq!(Revision::new(7).to_string(), "7");
    }

    /// 用内置内容包新建的世界必须真的落盘，并且立刻就是工作区的当前会话：建完之后读一次
    /// 分页，只能算复用，不能算重新打开。
    #[test]
    fn a_world_created_from_the_builtin_pack_lands_on_disk_and_becomes_the_open_session() {
        let data_dir = TempDataDir::new("workspace-create-world");
        let mut workspace = Workspace::new();
        let answer = workspace
            .create_world(
                data_dir.path(),
                "realistic_earth",
                "11",
                Some("试验世界"),
                None,
                None,
                "corr-create",
            )
            .expect("内置内容包可以建出世界");

        assert_eq!(answer.session, SessionUse::Opened);
        let report = &answer.report;
        assert_eq!(report.name, "试验世界");
        assert_eq!(report.content_pack, "builtin", "没有点名内容包时用内置包");
        assert_eq!(report.content_origin, "builtin");
        assert_eq!(report.tick, "0", "新世界从第 0 回合开始");
        assert_eq!(report.revision, "0", "也从第 0 版开始");
        assert_eq!(report.correlation_id, "corr-create");
        assert_eq!(report.state_hash.len(), 64, "状态摘要是 32 字节的十六进制");

        let world_id = WorldId::from_hex(&report.world_id).expect("world_id 是十六进制");
        let paths = crate::catalog::world_paths(data_dir.path(), world_id);
        assert!(paths.index().is_file(), "存档索引必须已经落到盘上");
        assert_eq!(
            PathBuf::from(&report.directory),
            paths.root(),
            "报告里的目录就是这次落盘的落点"
        );

        let reused = workspace
            .projection_query(
                data_dir.path(),
                &request(world_id, "world_overview"),
                "corr-after",
            )
            .expect("刚建的世界可以立刻分页");
        assert_eq!(
            reused.session,
            SessionUse::Reused,
            "建世界已经装上了会话，第一次读不该再开一次"
        );
        workspace.stop();
    }

    /// 点名了一个不存在的内容包，错误必须发生在写盘之前：数据目录里不该多出半个世界。
    #[test]
    fn creating_a_world_with_an_unknown_pack_leaves_no_world_behind() {
        let data_dir = TempDataDir::new("workspace-create-world-unknown-pack");
        let mut workspace = Workspace::new();
        let error = workspace
            .create_world(
                data_dir.path(),
                "realistic_earth",
                "7",
                None,
                Some("no-such-pack"),
                None,
                "corr-missing",
            )
            .expect_err("不存在的内容包不能建世界");
        assert_eq!(error.code, crate::ErrorCode::InvalidArgument);
        assert_eq!(
            error
                .details
                .as_ref()
                .and_then(|details| details.get("reason"))
                .and_then(|reason| reason.as_str()),
            Some(crate::content::REASON_CONTENT_PACK_UNKNOWN)
        );

        let worlds = data_dir.path().join(world_store::WORLDS_DIR);
        let leftovers = if worlds.is_dir() {
            std::fs::read_dir(&worlds)
                .expect("列出 worlds 目录")
                .count()
        } else {
            0
        };
        assert_eq!(leftovers, 0, "失败之后不该留下任何世界目录");
        workspace.stop();
    }

    /// 克隆出来的用户包建出的世界必须把来源记成 user：这是内容包身份唯一能带进存档的地方。
    #[test]
    fn a_world_created_from_a_cloned_pack_records_the_user_origin() {
        let data_dir = TempDataDir::new("workspace-create-world-user-pack");
        let mut workspace = Workspace::new();
        crate::content::create_pack(
            data_dir.path(),
            &crate::content::CreateContentPackRequest {
                pack_id: "demo-pack".to_string(),
                source: "builtin".to_string(),
            },
            "corr-pack",
        )
        .expect("克隆内置包");

        let answer = workspace
            .create_world(
                data_dir.path(),
                "high_fantasy",
                "5",
                None,
                Some("demo-pack"),
                None,
                "corr-user",
            )
            .expect("用户内容包可以建出世界");
        assert_eq!(answer.report.content_pack, "demo-pack");
        assert_eq!(answer.report.content_origin, "user");

        let world_id = WorldId::from_hex(&answer.report.world_id).expect("world_id 是十六进制");
        let session = load_world(data_dir.path(), world_id);
        assert_eq!(
            session.world().meta.content_origin,
            world_sim::state::CONTENT_ORIGIN_USER,
            "存档里的来源必须标成用户包"
        );
        workspace.stop();
    }

    /// 建世界时点名一套预设：规则按它变，世界记下用的是哪一套，而且这份记忆落盘之后还在
    /// （JOB-0121）。存档能不能记住，恰恰是这条特性最后的落点。
    #[test]
    fn a_world_created_with_a_ruleset_remembers_it_on_disk() {
        let data_dir = TempDataDir::new("workspace-create-world-ruleset");
        let mut workspace = Workspace::new();
        let answer = workspace
            .create_world(
                data_dir.path(),
                "realistic_earth",
                "11",
                Some("严酷世界"),
                None,
                Some("harsh"),
                "corr-harsh",
            )
            .expect("内置包的严酷预设可以建世界");
        assert_eq!(answer.session, SessionUse::Opened);

        let world_id = WorldId::from_hex(&answer.report.world_id).expect("world_id 是十六进制");
        let session = load_world(data_dir.path(), world_id);
        assert_eq!(
            session.world().world_ruleset.as_deref(),
            Some("harsh"),
            "存档里必须记着用的是哪套预设"
        );
        assert_eq!(
            session.world().rules.hunger_per_tick_bp,
            world_domain::BasisPoints::new(100),
            "严酷预设把饥饿翻倍"
        );
        assert_eq!(session.world().rules.relief_grant, 10, "严酷预设把赈济砍半");
        workspace.stop();
    }

    /// 点名一套包里没有的预设：报 "unknown-ruleset"，而且一个字都不落盘（JOB-0121）。
    #[test]
    fn creating_a_world_with_an_unknown_ruleset_leaves_no_world_behind() {
        let data_dir = TempDataDir::new("workspace-create-world-unknown-ruleset");
        let mut workspace = Workspace::new();
        let error = workspace
            .create_world(
                data_dir.path(),
                "realistic_earth",
                "7",
                None,
                None,
                Some("gentle"),
                "corr-unknown-ruleset",
            )
            .expect_err("包里没有这套预设");

        assert_eq!(error.code, crate::ErrorCode::InvalidArgument);
        assert_eq!(
            error
                .details
                .as_ref()
                .and_then(|details| details.get("reason"))
                .and_then(|reason| reason.as_str()),
            Some(crate::materialise::REASON_UNKNOWN_RULESET)
        );
        assert!(error.message.contains("harsh"), "{}", error.message);

        let worlds = data_dir.path().join(world_store::WORLDS_DIR);
        let leftovers = if worlds.is_dir() {
            std::fs::read_dir(&worlds)
                .expect("列出 worlds 目录")
                .count()
        } else {
            0
        };
        assert_eq!(leftovers, 0, "失败之后不该留下任何世界目录");
        workspace.stop();
    }

    fn order_request(
        world_id: WorldId,
        command_id: &str,
        being: EntityId,
    ) -> crate::command::PlayerCommandRequest {
        crate::command::PlayerCommandRequest {
            world_id: world_id.to_hex(),
            command_id: command_id.to_owned(),
            expected_revision: None,
            kind: "order_being".to_owned(),
            location: None,
            region: None,
            censorship_bp: None,
            tax_bp: None,
            being: Some(being.to_base32()),
            amount: None,
            intent: Some("forage".to_owned()),
            field: None,
            value: None,
            parcel: None,
            improved_bp: None,
            practice: None,
        }
    }

    fn seed_one_person_world(data_dir: &std::path::Path, world_id: WorldId) -> EntityId {
        let region_id = EntityId::from_parts(EntityKind::Region, 1).expect("region id");
        let location_id = EntityId::from_parts(EntityKind::Location, 1).expect("location id");
        let being_id = EntityId::from_parts(EntityKind::Being, 1).expect("being id");
        seed_world_with(data_dir, world_id, "Command Log", 0, 0, |state| {
            state.physical.primary_planet =
                Some(EntityId::from_parts(EntityKind::Planet, 1).expect("planet id"));
            state.physical.regions.insert(
                region_id,
                Region {
                    id: region_id,
                    name: "Region".to_owned(),
                    climate_code: 0,
                    food_capacity: Grams::new(1_000_000),
                    x: 0,
                    y: 0,
                },
            );
            state.physical.locations.insert(
                location_id,
                Location {
                    id: location_id,
                    region: region_id,
                    name: "Site".to_owned(),
                    food_stock: Grams::new(10_000),
                    food_capacity: Grams::new(1_000_000),
                    regen_per_tick: Grams::new(10),
                },
            );
            state.society.beings.insert(
                being_id,
                Being {
                    id: being_id,
                    name: "A".to_owned(),
                    location: location_id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        });
        being_id
    }

    #[test]
    fn advance_world_records_submitted_commands_before_the_advance() {
        let data_dir = TempDataDir::new("workspace-command-log");
        let world_id = world(0x71);
        let being_id = seed_one_person_world(data_dir.path(), world_id);
        let log = CommandLog::new(world_paths(data_dir.path(), world_id).root());

        let mut workspace = Workspace::new();
        let first = workspace
            .submit_player_command(
                data_dir.path(),
                Some(&world_id.to_hex()),
                order_request(world_id, "cmd-log-1", being_id),
                "corr-command-log-1",
            )
            .expect("the command is queued");
        assert!(first.result.accepted);
        assert!(!log.exists(), "提交只排队，日志要等推进开始之前才写");

        let retry = workspace
            .submit_player_command(
                data_dir.path(),
                Some(&world_id.to_hex()),
                order_request(world_id, "cmd-log-1", being_id),
                "corr-command-log-2",
            )
            .expect("the same command id is idempotent");
        assert_eq!(retry.result, first.result);

        let advanced = workspace
            .advance_world(
                data_dir.path(),
                Some(&world_id.to_hex()),
                1,
                "corr-command-log-3",
            )
            .expect("the queued command lands and saves");
        assert_eq!(advanced.report.to_tick, "1");
        let recorded = log.load().expect("the command log is readable");
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].command_id().as_str(), "cmd-log-1");

        // 没有新命令的推进不重复写：日志是输入历史，不是每 tick 的流水。
        workspace
            .advance_world(
                data_dir.path(),
                Some(&world_id.to_hex()),
                1,
                "corr-command-log-4",
            )
            .expect("a quiet tick still saves");
        assert_eq!(log.load().expect("still readable").len(), 1);

        // 被拒绝的命令也写 command.rejected，因此同样进日志。
        let unknown = EntityId::from_parts(EntityKind::Being, 999).expect("unknown being id");
        let rejected = workspace
            .submit_player_command(
                data_dir.path(),
                Some(&world_id.to_hex()),
                order_request(world_id, "cmd-log-2", unknown),
                "corr-command-log-5",
            )
            .expect("a rejected command is still answered");
        assert!(!rejected.result.accepted);
        workspace
            .advance_world(
                data_dir.path(),
                Some(&world_id.to_hex()),
                1,
                "corr-command-log-6",
            )
            .expect("the rejection is saved with the tick");
        let recorded = log.load().expect("the log has both commands");
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[1].command_id().as_str(), "cmd-log-2");
        workspace.stop();
    }

    #[test]
    fn advancing_a_world_without_commands_does_not_create_a_command_log() {
        let data_dir = TempDataDir::new("workspace-command-log-empty");
        let world_id = world(0x72);
        seed_world(data_dir.path(), world_id, "No Commands", 0, 0);
        let log = CommandLog::new(world_paths(data_dir.path(), world_id).root());

        let mut workspace = Workspace::new();
        workspace
            .advance_world(
                data_dir.path(),
                Some(&world_id.to_hex()),
                1,
                "corr-command-log-empty",
            )
            .expect("a command-free world advances");
        assert!(!log.exists(), "没有命令就不该造出空日志文件");
        workspace.stop();
    }

    #[test]
    fn a_command_log_write_failure_leaves_the_world_at_its_tick() {
        let data_dir = TempDataDir::new("workspace-command-log-failure");
        let world_id = world(0x73);
        let being_id = seed_one_person_world(data_dir.path(), world_id);

        let mut workspace = Workspace::new();
        let submitted = workspace
            .submit_player_command(
                data_dir.path(),
                Some(&world_id.to_hex()),
                order_request(world_id, "cmd-log-failure", being_id),
                "corr-command-log-failure-1",
            )
            .expect("the command is queued");
        assert!(submitted.result.accepted);

        // 把日志路径变成目录，`record_command_history` 的读取/追加必然失败。
        let log_path = world_paths(data_dir.path(), world_id)
            .root()
            .join("inputs")
            .join(world_store::COMMAND_LOG_FILE);
        std::fs::create_dir_all(&log_path).expect("造一个不可写的日志路径");

        let error = workspace
            .advance_world(
                data_dir.path(),
                Some(&world_id.to_hex()),
                1,
                "corr-command-log-failure-2",
            )
            .expect_err("日志写不进去时推进必须失败");
        assert!(
            error.message.contains("世界没有推进"),
            "错误必须说明世界没动：{}",
            error.message
        );

        // 磁盘上的快照仍停在 tick 0；这条命令没有被保存。坏日志本身会拒绝打开，
        // 先移走它，才能读到那份没被推进的存档。
        std::fs::remove_dir_all(&log_path).expect("移走不可写的日志路径");
        let session = crate::catalog::open_world_session(
            data_dir.path(),
            world_id,
            "corr-command-log-failure-3",
        )
        .expect("世界仍能打开");
        assert_eq!(session.tick(), Tick::new(0));
        workspace.stop();
    }

    #[test]
    fn reopening_a_world_returns_the_original_command_decision() {
        let data_dir = TempDataDir::new("workspace-command-log-reopen");
        let world_id = world(0x73);
        let being_id = seed_one_person_world(data_dir.path(), world_id);
        let request = order_request(world_id, "cmd-reopen-1", being_id);

        let mut first = Workspace::new();
        let accepted = first
            .submit_player_command(
                data_dir.path(),
                Some(&world_id.to_hex()),
                request.clone(),
                "corr-command-reopen-1",
            )
            .expect("the first submission is queued");
        assert!(accepted.result.accepted);
        first
            .advance_world(
                data_dir.path(),
                Some(&world_id.to_hex()),
                1,
                "corr-command-reopen-2",
            )
            .expect("the command lands and the decision log is written");
        first.stop();

        let decisions =
            world_store::DecisionLog::new(world_paths(data_dir.path(), world_id).root())
                .load()
                .expect("the decision log is readable");
        assert_eq!(decisions.len(), 1);
        assert!(decisions[0].decision.is_accepted());

        let mut second = Workspace::new();
        let replayed = second
            .submit_player_command(
                data_dir.path(),
                Some(&world_id.to_hex()),
                request,
                "corr-command-reopen-3",
            )
            .expect("a known id returns its original decision");
        assert!(replayed.result.accepted);
        assert_eq!(replayed.result.code, "ACCEPTED");
        assert_eq!(
            replayed.result.commands_applied, 0,
            "返回原裁决不是一次新裁决"
        );
        second.stop();
    }
}
