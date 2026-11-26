//! The single open world session behind the §5.3 projection.
//!
//! §5.3 projects `WorldState` through this crate, and loading a world is not free: the save
//! index, the snapshot and the decoded state all cost work the UI must not repeat on every
//! page request. So this workspace keeps **at most one** [`WorldSession`] open and reopens
//! only when the selected `world_id` changes.
//!
//! # Why a thread instead of a `Mutex<WorldSession>`
//!
//! The kernel's session is deliberately single-threaded: `WorldSession` holds a
//! `SystemRegistry`, which owns `Box<dyn System>` — deliberately **not** `Send` — because
//! world state has exactly one writer and that writer is one thread. A `Mutex<WorldSession>`
//! therefore cannot be handed to Tauri as managed state (that requires `Send + Sync`), and
//! wrapping it in an `unsafe impl Send` is not available to a crate that does not use
//! `unsafe`.
//!
//! Confining the session to its own thread and talking to it over a channel keeps the
//! kernel's own invariant (one thread owns the world) instead of fighting it: the session is
//! created inside the thread, never moved across one, and never handed out. Only the §5.3
//! DTOs ([`ProjectionPage`]) and [`ApiError`] cross the channel, which is also what keeps
//! the webview boundary clean: no `WorldState`, `WorldSession` or `SaveMeta` is reachable
//! from the caller.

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

/// How long a command waits for the world thread before reporting `INTERNAL`.
///
/// A projection is a bounded read over an already-loaded state; the only way it can take
/// this long is a broken disk or a deadlocked driver, and hanging the UI window would be the
/// worse failure.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// Whether a page reused the open session or had to open one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionUse {
    /// The request hit the world that was already open.
    Reused,
    /// The request named another world, so the previous session was closed and this one opened.
    Opened,
}

impl SessionUse {
    /// The word used in the command's single `studio:` log line.
    pub const fn as_str(self) -> &'static str {
        match self {
            SessionUse::Reused => "reused",
            SessionUse::Opened => "opened",
        }
    }
}

/// One projected page plus how its session was obtained.
#[derive(Debug)]
pub struct ProjectionAnswer {
    /// The §5.3 page; the only part that reaches the webview.
    pub page: ProjectionPage,
    /// Logged by the command so a support log shows whether the session was warm.
    pub session: SessionUse,
}

/// One layer's read model plus how its session was obtained.
#[derive(Debug)]
pub struct LayerViewAnswer {
    /// The layer envelope; the only part that reaches the webview.
    pub view: WorldLayerViewDto,
    /// Logged by the command so a support log shows whether the session was warm.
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

/// 一个实体的履历，以及这份会话是怎么来的。
#[derive(Debug)]
pub struct EntityHistoryAnswer {
    /// 响应封套；只有这一部分会到 webview。
    pub history: EntityHistoryDto,
    /// 命令打日志用，支持日志里能看到会话是不是热的。
    pub session: SessionUse,
}

/// What a growth export produced plus how its session was obtained.
#[derive(Debug)]
pub struct GrowthExportAnswer {
    /// Paths, counts and reasons; the only part that reaches the webview.
    pub report: GrowthExportReport,
    /// Logged by the command so a support log shows whether the session was warm.
    pub session: SessionUse,
}

/// What one advance did plus how its session was obtained.
#[derive(Debug)]
pub struct AdvanceAnswer {
    /// Ticks, events, elapsed time and state hash; the only part that reaches the webview.
    pub report: AdvanceReport,
    /// Logged by the command so a support log shows whether the session was warm.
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

/// Owns the world thread and, through it, the one open [`WorldSession`].
///
/// It also owns the [`AiPump`], because the two are halves of one loop: the pump decides
/// what to ask the model, and the world thread is the only place a proposal can be turned
/// into a fact. Keeping them in one place is what lets `pump_ai` be one call from the
/// tick loop instead of a two-phase protocol the host would have to get right.
#[derive(Debug, Default)]
pub struct Workspace {
    data_dir: Option<PathBuf>,
    worker: Option<Worker>,
    ai: AiPump,
    narrative: NarrativeAttach,
    /// The approval queue and the `agent.sqlite` behind it, opened lazily per data directory.
    ///
    /// It is not per world: an approval is a capability grant, and the file the runtime records
    /// it in belongs to the installation (`<data_dir>/agent/agent.sqlite`), not to a save. That
    /// is why [`Self::stop`] leaves it open — closing a world does not close the queue.
    approvals: ApprovalAttach,
    /// The world the last successful [`Self::projection_query`] opened.
    ///
    /// A narrative read that does not name a world means "the one on screen", and this is what
    /// "on screen" is: the world the last projected page described. It is cleared with the
    /// worker, because a stopped thread has no open world to mean.
    current_world: Option<WorldId>,
}

impl Workspace {
    /// A workspace with no world open and no thread started.
    pub fn new() -> Self {
        Self::default()
    }

    /// The data directory the open thread belongs to, if any.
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
    /// # Errors
    ///
    /// [ApiError] with:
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
    /// Projects one page, reopening the session only when `request.world_id` changes.
    ///
    /// # Errors
    ///
    /// [`ApiError`] with:
    /// - [`crate::ErrorCode::InvalidArgument`] for a missing/malformed/unknown `world_id`
    ///   or any request `app-api` itself rejects (view, limit, cursor, stale revision);
    /// - [`crate::ErrorCode::ProjectionPayloadTooLarge`] when §5.3 rule 8 applies;
    /// - [`crate::ErrorCode::Internal`] when the session cannot be opened, the world
    ///   thread has stopped, or it fails to answer within [`REPLY_TIMEOUT`].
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

        // The page is the authority on which world is open: it comes from the thread that just
        // opened it, so a narrative read that omits `world_id` cannot disagree with the panel.
        if let Ok(world_id) = WorldId::from_hex(&answer.page.world_id) {
            self.current_world = Some(world_id);
        }
        // Counting seam: a world was just opened through the workspace. The op is separate
        // from `projection.pages` because "the app opened a world" and "the app built a page"
        // answer different questions when a user reports that the world never appeared.
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// Reads one layer's read model (politics, military, exploration, stage, industry or
    /// culture).
    ///
    /// This is [`Self::projection_query`] with a different fold: same worker, same
    /// reopen-only-on-a-world-change rule, same [`REPLY_TIMEOUT`], same error shapes. The fold
    /// itself is [`crate::views`]'s — the world thread only chooses which of the six to run, on
    /// the session it already has open.
    ///
    /// # Errors
    ///
    /// [`ApiError`] with:
    /// - [`crate::ErrorCode::InvalidArgument`] and `details.reason = "unknown-layer"` for a
    ///   `layer` outside [`crate::layer_view::LayerKind::NAMES`], plus the same
    ///   missing/malformed/unknown `world_id` errors a projection reports;
    /// - [`crate::ErrorCode::Internal`] when the session cannot be opened, the world thread has
    ///   stopped, or it fails to answer within [`REPLY_TIMEOUT`].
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

        // Same two side effects as a projection, for the same reasons: the answer names the world
        // the thread actually folded, so it is the authority on what is open, and opening a world
        // through a layer read is still "the app opened a world" to the diagnostics counters.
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
    /// # Errors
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

    /// 按实体读一段履历（JOB-0109），答案回在 `reply` 上。
    ///
    /// 走的是和 [`Workspace::state_view`] 同一条路：同一个工作线程、同一个 [`REPLY_TIMEOUT`]、
    /// 同一条「同一个世界就复用会话，换世界才重开」的规则。差别只在数据来源多了归档一层：
    /// 活事件日志只留最近一段，更早的行按实体过滤只能顺序扫归档文件。
    ///
    /// # Errors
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

    /// Writes one world's prose side channel into its growth journal (JOB-0063).
    ///
    /// The export needs the world *state* to name the people it writes about and to decide which
    /// rows are about a being at all, and the state exists only on the world thread. So this goes
    /// through the same worker as a projection, with the same reopen-only-on-a-world-change rule
    /// and the same [`REPLY_TIMEOUT`].
    ///
    /// The files land outside the session: `journal.jsonl` and `names.json` are a projection of
    /// stored prose, so writing them changes no world and needs no save.
    ///
    /// # Errors
    ///
    /// [`ApiError`] with:
    /// - [`crate::ErrorCode::InvalidArgument`] for a missing, malformed or unknown `world_id`,
    ///   including "no world is open" when the request omits it and nothing has been projected;
    /// - [`crate::ErrorCode::Internal`] when the side channel exists but cannot be read, when the
    ///   export directory cannot be written (`details.reason = "growth-dir-unwritable"`), or when
    ///   the world thread has stopped or times out.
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

        // Exporting through a session is still "the app opened a world": the counters that make a
        // support log usable should say so, for the same reason a layer read does.
        self.current_world = Some(world_id);
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// Advances one world's clock by `ticks` ticks (JOB-0064).
    ///
    /// This is the only command that moves a clock, and it has to happen here: the state belongs
    /// to the world thread, and [`crate::advance`] must run on the very [`WorldSession`] every
    /// projection reads, or the UI would be reading a world that is not the one that moved.
    ///
    /// # Why the tick count is checked before anything else
    ///
    /// The refusal in [`crate::advance::check_ticks`] is evaluated **before** the worker is
    /// started and before a world is opened, so a request that asks for too many ticks has no
    /// side effect at all: no thread is spawned, no save index is read, no session is resumed and
    /// no tick runs. That is what "refused, and the world did not move" means literally rather
    /// than by inspection of the tick afterwards. The world thread checks again on its own, so an
    /// oversized request that somehow reached it would still be refused.
    ///
    /// # Errors
    ///
    /// [`ApiError`] with:
    /// - [`crate::ErrorCode::InvalidArgument`] for a missing, malformed or unknown `world_id`,
    ///   including "no world is open" when the request omits it and nothing has been projected;
    /// - [`crate::ErrorCode::InvalidArgument`] and `details.reason = "advance_too_many_ticks"` or
    ///   `"advance_zero_ticks"` for a tick count outside `1..=ADVANCE_MAX_TICKS`;
    /// - [`crate::ErrorCode::Internal`] when the world thread has stopped, when it times out, when
    ///   the session cannot be resumed, when the kernel refuses a tick, or when the save after the
    ///   ticks fails (the message says the ticks ran but are not durable).
    pub fn advance_world(
        &mut self,
        data_dir: &Path,
        world_id: Option<&str>,
        ticks: u32,
        correlation_id: &str,
    ) -> Result<AdvanceAnswer, ApiError> {
        // Before the worker, before the open: a refused count must leave no trace.
        crate::advance::check_ticks(ticks, correlation_id)?;

        let world_id = self.narrative_world(world_id, correlation_id)?;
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
        // The closed op set has no "advance" counter and the set is deliberately closed, so this
        // counts as what it also is: the command obtained a world session and it stayed open.
        crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldOpen);
        Ok(answer)
    }

    /// Reads a page of a world's narrative side channel (JOB-0025, §3.2).
    ///
    /// This is the read half of the channel [`crate::narrative::submit_narrated`] writes. It
    /// opens the side channel for the length of one query and closes it again: prose is prose
    /// whether or not a world session happens to be open, so the read does not require the
    /// workspace to hold a session and never touches the world thread.
    ///
    /// # A world with no side channel
    ///
    /// A world that never narrated has no `narrative.sqlite`, and that is not a failure: the
    /// answer is an empty page. Reading must not create the file either — the writer only opens
    /// the side channel when a turn actually carries prose, and a read that materialised an
    /// empty database would change the user's data directory just by looking at it.
    ///
    /// # Errors
    ///
    /// [`ApiError`] with:
    /// - [`crate::ErrorCode::InvalidArgument`] and `details.reason = "world-not-found"` for a
    ///   missing, malformed or unknown `world_id`, including "no world is open" when the request
    ///   omits it and nothing has been projected yet;
    /// - [`crate::ErrorCode::Internal`] and `details.reason = NARRATIVE_STORE_UNAVAILABLE` when
    ///   the side channel exists but cannot be opened as a store;
    /// - [`crate::ErrorCode::Internal`] with the store's own message when a read fails.
    pub fn narrative_query(
        &mut self,
        data_dir: &Path,
        request: &NarrativeRequest,
        correlation_id: &str,
    ) -> Result<NarrativeBatch, ApiError> {
        let world_id = self.narrative_world(request.world_id.as_deref(), correlation_id)?;
        let tick = request.tick.map(Tick::new);
        let paths = world_paths(data_dir, world_id);

        // Existence is the catalog's rule, the same one `open_requested_world` applies, so a
        // narrative read and a projection agree on what "that world does not exist" means.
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

    /// Queues one approval and records it in `<data_dir>/agent/agent.sqlite`.
    ///
    /// Queueing is not granting: this returns the new request's id and state, and the only way
    /// that request becomes a capability is [`ApprovalService::granted_approval`] after a
    /// separate [`Self::approval_decide`] approved it. Nothing here touches the world thread, so
    /// an approval can be queued while no world is open — the queue outlives the session.
    ///
    /// # Errors
    ///
    /// [`crate::ErrorCode::InvalidArgument`] with `details.reason` one of the queue's own codes
    /// for an unknown tool/scope/decision, an empty time window or a full queue;
    /// [`crate::ErrorCode::Internal`] with `details.reason = AGENT_STORE_UNAVAILABLE` when the
    /// request could not be written to disk.
    pub fn approval_submit(
        &mut self,
        data_dir: &Path,
        request: &ApprovalSubmitRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let host = self.ensure_approvals(data_dir, correlation_id)?;
        host.submit(request.clone(), correlation_id)
    }

    /// The approval queue's current page, read from the open database.
    ///
    /// # Errors
    ///
    /// [`crate::ErrorCode::Internal`] with `details.reason = AGENT_STORE_UNAVAILABLE` when the
    /// database cannot be opened; the page itself never fails beyond that.
    pub fn approval_list(
        &mut self,
        data_dir: &Path,
        limit: Option<u32>,
        correlation_id: &str,
    ) -> Result<ApprovalBatch, ApiError> {
        let host = self.ensure_approvals(data_dir, correlation_id)?;
        Ok(host.batch(limit))
    }

    /// Approves or denies one queued request and records the decision.
    ///
    /// Approving still grants nothing on its own: it moves the request to `approved`, and the
    /// tool run that follows must ask the service for the grant at the tick it needs it.
    ///
    /// # Errors
    ///
    /// [`crate::ErrorCode::InvalidArgument`] with `details.reason` from the queue for an unknown
    /// id, an already decided request, a decision word the wire does not define, or a missing /
    /// unexpected denial reason; [`crate::ErrorCode::Internal`] with
    /// `details.reason = AGENT_STORE_UNAVAILABLE` when the decision could not be written.
    pub fn approval_decide(
        &mut self,
        data_dir: &Path,
        request: &ApprovalDecideRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let host = self.ensure_approvals(data_dir, correlation_id)?;
        host.decide(request.clone(), correlation_id)
    }

    /// Opens (or reuses) the approval queue for `data_dir`.
    ///
    /// Same discipline as [`Self::ensure_worker`]: an open database is reused only while the data
    /// directory is unchanged, and a different directory closes the old one first, so two
    /// installations are never mixed in one queue. Opening is lazy, so a command that never
    /// mentions approvals never creates the file.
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

    /// Resolves the world a narrative read names, defaulting to the world on screen.
    fn narrative_world(
        &self,
        requested: Option<&str>,
        correlation_id: &str,
    ) -> Result<WorldId, ApiError> {
        match requested.map(str::trim).filter(|text| !text.is_empty()) {
            // A malformed id names no world either, so it gets the same reason as a valid id
            // that no save index backs: the panel's remedy (pick another world) is the same.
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

    /// Starts the world thread for `data_dir`, replacing one bound to another directory.
    fn ensure_worker(&mut self, data_dir: &Path, correlation_id: &str) -> Result<(), ApiError> {
        if self.worker.is_some() && self.data_dir() == Some(data_dir) {
            return Ok(());
        }
        self.stop();
        self.worker = Some(Worker::spawn(data_dir.to_path_buf(), correlation_id)?);
        self.data_dir = Some(data_dir.to_path_buf());
        Ok(())
    }

    /// Closes the open session (if any) by stopping the world thread.
    ///
    /// The AI runtime thread deliberately survives: switching worlds must not tear down a
    /// model request that is already in flight, and a reopened world keeps the same queue
    /// counters so the panel does not reset on every world switch.
    pub fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
        self.data_dir = None;
        self.current_world = None;
    }

    /// The AI panel's snapshot (§4.7.1). Never touches the model.
    pub fn ai_status(&self) -> AiStatusDto {
        self.ai.status()
    }

    /// Enables or disables AI proposals, returning the snapshot after the change.
    ///
    /// # Errors
    ///
    /// [`ApiError`] with [`crate::ErrorCode::Internal`] when the AI runtime thread could not
    /// be started, or [`crate::ErrorCode::InvalidArgument`] when `enabled` is true and the
    /// queue settings are invalid.
    pub fn set_ai_enabled(&mut self, enabled: bool) -> Result<AiStatusDto, ApiError> {
        self.ai.set_enabled(enabled)
    }

    /// Installs the model backend (or removes it). `None` puts the pump in `no_model`.
    pub fn set_ai_model(&mut self, model: Option<AiModel>) {
        self.ai.set_model(model);
    }

    /// Replaces the AI queue limits (they come from the application settings).
    ///
    /// # Errors
    ///
    /// [`ApiError`] with [`crate::ErrorCode::InvalidArgument`] when a limit is zero.
    pub fn set_ai_queue_settings(
        &mut self,
        settings: world_ai::queue::AiQueueSettings,
    ) -> Result<AiStatusDto, ApiError> {
        self.ai.reconfigure(settings)
    }

    /// The model id the pump is currently driving, if any.
    pub fn ai_model_id(&self) -> Option<&str> {
        self.ai.model_id()
    }

    /// One non-blocking AI step: submit what finished, then plan at most one tick of work.
    ///
    /// The tick loop calls this once per tick (§4.6). It never waits for the model: finished
    /// responses are collected with `try_recv`, and a request that is still out simply stays
    /// in flight until a later call. What *can* block is the world thread round trip, which
    /// is the same bounded, model-free wait [`Workspace::projection_query`] already pays.
    pub fn pump_ai(&mut self, tick: Tick, world_day: u32) -> AiPumpReport {
        let mut report = AiPumpReport::default();
        let mut envelopes = self.ai.take_deferred();
        report.completed = self.ai.drain(tick, &mut envelopes);

        // Nothing finished and nothing can be started: keep the tick free of any round trip,
        // so a disabled or model-less pump costs one branch per tick.
        if envelopes.is_empty() && !self.ai.can_dispatch() {
            return report;
        }

        // Pair each drained sentence with the envelope it justifies. Pairing is by proposal id,
        // which `world-ai` derives deterministically, so a sentence can only ever travel with
        // the decision it was written for. A sentence whose envelope did not survive the drain
        // (a fallback proposal has no prose) is simply not paired.
        let pending = self.ai.take_pending_narratives();
        let candidates = pair_narratives(envelopes, pending);

        let max_contexts = self.ai.max_contexts();
        let Some(answer) = self.ai_turn(&candidates, tick, max_contexts) else {
            // The world thread did not answer. Keep the decisions for a later tick instead of
            // dropping a decision the queue has already recorded as complete — and keep the
            // sentences with them, or a later tick would store prose for a different proposal.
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

    /// Switches narrative mode on or off for the model pump.
    ///
    /// Off by default: see [`AiPump::set_narrative`]. Turning it on changes what the model is
    /// asked for, never what the world is allowed to do with the answer.
    pub fn set_ai_narrative(&mut self, enabled: bool) {
        self.ai.set_narrative(enabled);
    }

    /// Whether narrative mode is on.
    #[must_use]
    pub fn ai_narrative(&self) -> bool {
        self.ai.narrative()
    }

    /// How much prose this workspace has attached or refused since it was created.
    ///
    /// Cumulative rather than per-tick because it describes the side channel, which is
    /// cumulative too. It is deliberately *not* part of the frozen §4.7.1 status record: the
    /// counters describe proposals, and prose is an attachment, not a decision.
    #[must_use]
    pub fn narrative_report(&self) -> NarrativeAttach {
        self.narrative.clone()
    }

    /// Hands one AI turn to the world thread: submit proposals, collect contexts.
    ///
    /// `None` means there is no live world thread, so there is nothing to decide about.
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

/// Pairs drained sentences with the envelopes they belong to.
///
/// `world-ai` stashes a sentence under the proposal id it derived, and the same id is on the
/// envelope, so this is a join on a key the model cannot influence. A sentence with no envelope
/// is dropped: the world never accepted that proposal, so there is nothing to describe.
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

/// Splits the candidates back into the two halves [`AiPump`] keeps.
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
        // Joining here means the session's snapshot handles are released before the process
        // exits or the data directory moves, rather than whenever the OS gets to it.
        self.stop();
    }
}

/// What the world thread accepts.
enum Command {
    /// Project one page and answer on `reply`.
    Project {
        request: ProjectionRequest,
        correlation_id: String,
        reply: SyncSender<Result<ProjectionAnswer, ApiError>>,
    },
    /// Fold one layer's read model and answer on `reply`.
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
    /// 读一个实体这一生的履历并回在 `reply` 上（JOB-0109）。
    EntityHistory {
        request: HistoryRequest,
        correlation_id: String,
        reply: SyncSender<Result<EntityHistoryAnswer, ApiError>>,
    },
    /// Export one world's growth journal and answer on `reply`.
    GrowthExport {
        world_id: WorldId,
        correlation_id: String,
        reply: SyncSender<Result<GrowthExportAnswer, ApiError>>,
    },
    /// Run `ticks` ticks on one world and answer on `reply`.
    ///
    /// The only command that writes; every other one observes the session this one leaves
    /// `Running`.
    Advance {
        world_id: WorldId,
        ticks: u32,
        correlation_id: String,
        reply: SyncSender<Result<AdvanceAnswer, ApiError>>,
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
    /// Submit finished AI proposals, then report the subjects a tick could ask about.
    AiPump {
        candidates: Vec<NarratedCandidate>,
        tick: Tick,
        max_contexts: usize,
        reply: SyncSender<AiPumpAnswer>,
    },
    /// Close the session and exit the thread.
    Stop,
}

/// What one AI turn produced: the proposals the session took, and the subjects to ask about.
#[derive(Debug, Default)]
struct AiPumpAnswer {
    submission: Submission,
    attach: NarrativeAttach,
    contexts: Vec<AiContext>,
}

/// Handle to the world thread.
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
        // A panicking world thread already told the caller through a disconnected channel;
        // the join error itself has nothing to add.
        let _ = self.thread.join();
    }
}

/// The world thread: owns the session, answers one projection at a time.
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
                // A dropped receiver means the caller gave up (timeout); the answer is unused.
                let _ = reply.send(answer);
            }
            Command::LayerView {
                request,
                correlation_id,
                reply,
            } => {
                let answer = layer_view_of(data_dir, &mut open, &request, &correlation_id);
                // A dropped receiver means the caller gave up (timeout); the answer is unused.
                let _ = reply.send(answer);
            }
            Command::StateView {
                request,
                correlation_id,
                reply,
            } => {
                let answer = state_view_of(data_dir, &mut open, &request, &correlation_id);
                // A dropped receiver means the caller gave up (timeout); the answer is unused.
                let _ = reply.send(answer);
            }
            Command::EntityHistory {
                request,
                correlation_id,
                reply,
            } => {
                let answer = entity_history_of(data_dir, &mut open, &request, &correlation_id);
                // A dropped receiver means the caller gave up (timeout); the answer is unused.
                let _ = reply.send(answer);
            }
            Command::GrowthExport {
                world_id,
                correlation_id,
                reply,
            } => {
                let answer = growth_export_of(data_dir, &mut open, world_id, &correlation_id);
                // A dropped receiver means the caller gave up (timeout); the answer is unused.
                let _ = reply.send(answer);
            }
            Command::Advance {
                world_id,
                ticks,
                correlation_id,
                reply,
            } => {
                let answer = advance_of(data_dir, &mut open, world_id, ticks, &correlation_id);
                // A dropped receiver means the caller gave up (timeout); the answer is unused,
                // and the ticks it ran are still saved — a committed tick is a fact even when the
                // caller stopped listening, and no tick is rolled back to match what was heard.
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
                // A dropped receiver means the caller gave up (timeout); the answer is unused.
                let _ = reply.send(answer);
            }
        }
    }
    // `open` drops here: the session and its index handle are released on this thread.
}

/// Submits the finished proposals, then reports the subjects this tick could ask about.
///
/// Both halves need the session, which is why they happen together on this thread. With no
/// world open there is nothing to submit to and nothing to ask about, so the answer is empty
/// rather than an error: an idle app still gets a well-formed report.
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

    // Open the side channel lazily and only when this turn actually carries prose. A turn of
    // fallbacks (the default mode, or a model that answered badly) creates no file at all,
    // which is what keeps a non-narrative world byte-identical on disk as well as in state.
    let needs_store = candidates.iter().any(NarratedCandidate::has_text);
    if needs_store && current.narratives.is_none() {
        let path = world_paths(data_dir, current.world_id).narratives();
        match NarrativeStore::open(&path) {
            Ok(store) => current.narratives = Some(store),
            // A side channel that cannot be opened must not stop the world from moving: the
            // proposals are still submitted below, and every sentence is refused with
            // `NARRATIVE_STORE_UNAVAILABLE` and reported to the caller.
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

/// The one open session, with the world it belongs to.
#[derive(Debug)]
struct OpenWorld {
    world_id: WorldId,
    session: WorldSession<SqliteSaveSink>,
    /// The prose side channel for this world, opened on first narrating turn.
    narratives: Option<NarrativeStore>,
}

/// Reuses or replaces the open session, then projects the page.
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

    // `projection_query_with_history` is the §5.3 entry point that lets the host's logged id
    // and the UI's error id be the same string. Only `event_feed` can page past the live log,
    // so only that view pays for opening the archive (JOB-0090).
    let mut archive = if request.view == "event_feed" {
        open_event_archive(data_dir, current.world_id, correlation_id)?
    } else {
        None
    };
    // The archive is read through the projection's narrow trait, not as an `ArchiveFile`:
    // the projection layer must not learn about file formats, only about "older rows".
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

/// Opens the world's archive so `event_feed` can page past the live log (JOB-0090).
///
/// The archive is optional by design: a world that never retained anything has no file, and
/// that is not an error — it means the live log is the whole history. A file that exists but
/// cannot be read *is* an error: the difference between "the history ends here" and "the
/// history cannot be read" must not be swallowed, or the feed silently lies about the past.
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
/// Reuses or replaces the open session, then folds one layer's read model.
///
/// The layer name is validated before the world id on purpose: a typo in `layer` must not open
/// a save file, let alone a whole session, before it is rejected. Both checks are cheap, but
/// only the order decides whether the expensive one can be skipped.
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
        // The session, not the request, is the authority on which world is open: the reuse
        // check above guarantees they agree, but the answer states which one it folded.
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

/// Reuses or replaces the open session, then reads one entity's history (JOB-0109).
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

/// Reuses or replaces the open session, then writes that world's growth journal.
///
/// The export reads the side channel through [`crate::growth::growth_export`], which decides
/// "no side channel yet" itself: a world that never narrated gets an empty journal and the
/// `narrative-store-missing` reason, not an error and not an empty `narrative.sqlite` left behind.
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
        // The session, not the request, is the authority on which world was exported.
        report: crate::growth::growth_export(data_dir, current.session.world(), current.world_id)?,
        session: used,
    })
}

/// Opens or reuses the session, then runs ticks on it and saves once.
///
/// `current.session` must be `&mut`: this is the only place in the crate that hands the world
/// thread's session a mutable borrow to move the clock with. Everything else reads
/// [`OpenWorld::session`] through `&`.
///
/// A refused tick count returns before [`open_world`], so the request neither opens the save file
/// nor touches the session that is already open — the world it named is untouched, which is what
/// the atomicity test asserts by comparing ticks rather than by trusting this comment.
fn advance_of(
    data_dir: &Path,
    open: &mut Option<OpenWorld>,
    world_id: WorldId,
    ticks: u32,
    correlation_id: &str,
) -> Result<AdvanceAnswer, ApiError> {
    crate::advance::check_ticks(ticks, correlation_id)?;
    let used = open_world(data_dir, open, world_id, correlation_id)?;

    let Some(current) = open.as_mut() else {
        return Err(ApiError::internal(
            "the world session disappeared before it could be advanced",
            correlation_id,
        ));
    };

    Ok(AdvanceAnswer {
        report: crate::advance::advance_requested(&mut current.session, ticks, correlation_id)?,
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
/// Opens `world_id` on the world thread, or reuses the session that already holds it.
///
/// Returns whether this was a reuse or an open, which the command logs: the single rule of
/// the workspace is that at most one session exists, so a world change must drop the previous
/// session *before* loading the next one — a failed load then leaves nothing open rather than
/// leaving the old world alive under a request that asked for a different one.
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

/// Validates the id the UI sent before touching the disk.
///
/// `app-api` performs the same checks against a loaded state, but the caller must resolve the
/// id to a directory first, so it cannot wait for the projection to speak. The wording
/// mirrors the projection's own so a user sees one vocabulary for one mistake.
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

/// Opens the world a request named, distinguishing "no such world" from "broken world".
///
/// A world id the catalog does not contain is the caller's mistake (`INVALID_ARGUMENT`: the
/// UI is holding a stale list). Everything else — an unreadable index, a snapshot that does
/// not decode — is `INTERNAL`, because no user action can fix it.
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
    use crate::test_support::{TempDataDir, load_world, seed_world};
    use world_domain::{Revision, Tick};
    use world_sim::projection::state_hash;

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

    /// A world change must drop the open session *before* it tries to open the next one.
    ///
    /// The ordering is observable through a switch that fails: if the previous session were
    /// still open while the new world was being loaded, a failed load would leave it open,
    /// and asking for the old world again would be a *reuse*. It has to be an open, because
    /// "never hold two sessions" means the old one was already gone when the load failed.
    #[test]
    fn a_failed_world_change_leaves_no_session_open() {
        let data_dir = TempDataDir::new("workspace-drop-first");
        let first = world(0x61);
        let broken = world(0x62);
        seed_world(data_dir.path(), first, "First", 3, 1);

        // A catalog record whose save index exists but cannot be opened: the world is
        // broken, not unknown, so the switch fails with INTERNAL after the drop.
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
        // The DTO that crosses the thread boundary is exactly §5.3's envelope: the world's
        // own types (WorldState, SaveMeta) have no wire form here.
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
        // `serde_json::Map` sorts its keys by default, so compare as a set of names.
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

    /// The acceptance criterion from the job: the workspace's page must be the same page
    /// the §5.3 projection returns when called directly on the same state — for every view,
    /// as a struct and on the wire.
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

    /// Projecting is a read. If it advanced or saved the world, every page request would
    /// silently change what the next one returns.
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

        // A projection must not commit a save or advance time either: the catalog still
        // reports the seeded tick and revision.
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

    /// The acceptance criterion for the layer read: what the world thread answers must be what
    /// the layer's own entry point returns on the same state — for all six layers, as a struct
    /// and on the wire. A drift here would mean the UI shows a different world than the fold.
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

    /// A typo in `layer` is the caller's cheapest mistake and must be answered before a save is
    /// opened: the unknown-layer verdict is the same whether or not the world exists.
    #[test]
    fn an_unknown_layer_is_rejected_before_the_world_is_opened() {
        let data_dir = TempDataDir::new("workspace-layer-unknown");
        let mut workspace = Workspace::new();

        let error = workspace
            .layer_view(
                data_dir.path(),
                &LayerViewRequest {
                    // Deliberately absent from disk as well: the layer must be what fails.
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

    /// A layer read is a read. If it advanced or saved the world, every later page would be
    /// answering about a world the user never advanced.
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
        // A projection is an in-memory read; anything near this bound is a broken machine.
        assert!(REPLY_TIMEOUT >= Duration::from_secs(5));
        assert_eq!(SessionUse::Reused.as_str(), "reused");
        assert_eq!(SessionUse::Opened.as_str(), "opened");
    }

    #[test]
    fn tick_and_revision_helpers_agree_with_the_domain_types() {
        // Guards the fixture: a wrong `Tick` would make every assertion above meaningless.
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
}
