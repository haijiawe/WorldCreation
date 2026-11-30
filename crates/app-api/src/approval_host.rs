//! 带文件落盘的审批队列（JOB-0039 下一片：持久化 + 宿主可达）。
//!
//! # 模块形态
//!
//! [`ApprovalService`] 是冻结的内存接口：它拥有一个
//! `agent_runtime::ApprovalQueue`，并在线格式类型与运行时类型之间做转换。它
//! 从不碰磁盘。[`ApprovalHost`] 用 `world_store::AgentStore` 包住它，并让
//! 两者保持同步，从而：
//!
//! - 运行时接受的提交，在调用方被告知成功之前就已写入磁盘，且
//! - 运行时作出的决定，在调用方被告知成功之前就已写入磁盘。
//!
//! 穿越本模块的线格式类型就是 `approval` 已经冻结的那批。这里不新增任何
//! 字段，尤其不会把运行时句柄交给调用方：到达队列的唯一途径是
//! [`ApprovalService`]，其 `granted_approval` 是*唯一*能授权一次工具调用的东西，
//! 且它要求队列先已批准该 id。存一行记录无法凭空造出这样的授权——存储只记录
//! 队列已经说过的内容。
//!
//! # 为什么重新打开是重放而不是加载行
//!
//! `agent_runtime::ApprovalQueue` 按设计让请求保持私有，且没有接受行数据的构造函数
//! ——可被注入的持久化行，等于不经 `decide` 所写的审计痕迹就伪造一个已决审批。
//! 因此 [`ApprovalHost::open`] 通过按 id 顺序重新执行上一会话做过的同样公开调用
//! 来恢复队列——先 `submit`，再对有决定的行执行 `decide`。重放期间队列分配的 id
//! 会与存储的 id 比对，因此行对不上的数据库会被拒绝，而不是被悄悄重新编号。
//!
//! 有一个后果值得说明，因为它在计数器里可见：重新打开后的 `audit_total`
//! 计入重放的转变（每次提交一条、每次决定一条），正是上一会话队列所计的数。
//! 既无杜撰，也无丢失。
//!
//! # 错误接口
//!
//! `ErrorCode` 冻结为十个变体（`crates/app-api/src/error.rs`），本模块不新增
//! 任何一个。无法打开或重放的数据库是 [`crate::error::ErrorCode::Internal`]，其
//! `details.reason` 为 [`REASON_AGENT_STORE_UNAVAILABLE`] 或 [`REASON_AGENT_STORE_INCONSISTENT`]，
//! 与 [`crate::narrative`] 用于自身侧信道的形状相同。

use std::path::{Path, PathBuf};

use world_store::agent::{AgentApprovalRow, AgentStore};
use world_store::layout::AgentPaths;

use crate::approval::{
    ApprovalBatch, ApprovalDecideRequest, ApprovalDecisionDto, ApprovalRequestDto, ApprovalService,
    ApprovalSubmitRequest,
};
use crate::error::ApiError;

/// 用于无法打开、读取或写入的 `agent.sqlite` 的稳定 `details.reason`。
pub const REASON_AGENT_STORE_UNAVAILABLE: &str = "AGENT_STORE_UNAVAILABLE";

/// 用于行数据与其声称的队列不符的数据库的稳定 `details.reason`。
pub const REASON_AGENT_STORE_INCONSISTENT: &str = "AGENT_STORE_INCONSISTENT";

/// 审批队列，以及它所镜像到的数据库。
pub struct ApprovalHost {
    service: ApprovalService,
    store: AgentStore,
    path: PathBuf,
}

impl std::fmt::Debug for ApprovalHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApprovalHost")
            .field("path", &self.path)
            .field("pending", &self.service.queue().pending_count())
            .field("total", &self.service.queue().len())
            .finish_non_exhaustive()
    }
}

impl ApprovalHost {
    /// 打开 `<data_dir>/agent/agent.sqlite` 并恢复其中持有的队列。
    ///
    /// # 错误
    ///
    /// 当文件无法打开（schema 不对、外来文件、不可读）时，为 [`crate::error::ErrorCode::Internal`]，
    /// 且携带 [`REASON_AGENT_STORE_UNAVAILABLE`]；当它能打开但其行无法重放成同一个队列时，
    /// 携带 [`REASON_AGENT_STORE_INCONSISTENT`]。
    pub fn open(data_dir: &Path, correlation_id: &str) -> Result<Self, ApiError> {
        let paths = AgentPaths::under_data_dir(data_dir);
        let path = paths.database();
        let store = AgentStore::open_for(&paths)
            .map_err(|error| unavailable(&path, &error, correlation_id))?;
        let mut host = Self {
            service: ApprovalService::new(),
            store,
            path,
        };
        host.restore(correlation_id)?;
        Ok(host)
    }

    /// 内存中的宿主，供不得触碰磁盘的调用方使用（测试、试运行）。
    ///
    /// # 错误
    ///
    /// 当 SQLite 无法在内存中准备时，为 [`crate::error::ErrorCode::Internal`]，
    /// 且携带 [`REASON_AGENT_STORE_UNAVAILABLE`]。
    pub fn open_in_memory(correlation_id: &str) -> Result<Self, ApiError> {
        let store = AgentStore::open_in_memory()
            .map_err(|error| unavailable(Path::new(":memory:"), &error, correlation_id))?;
        Ok(Self {
            service: ApprovalService::new(),
            store,
            path: PathBuf::from(":memory:"),
        })
    }

    /// 队列所镜像到的位置。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 窄接口服务，供只评估一次授权是否有效的调用方使用。
    #[must_use]
    pub fn service(&self) -> &ApprovalService {
        &self.service
    }

    /// 队列分页，完全按 [`ApprovalService::batch`] 构建的样子返回。
    #[must_use]
    pub fn batch(&self, limit: Option<u32>) -> ApprovalBatch {
        self.service.batch(limit)
    }

    /// 将一个审批入队，然后记录它。
    ///
    /// 写入发生在本函数返回之前，因此看到 `Ok` 的调用方可以依赖该行在崩溃后依然存在。
    /// 写失败会作为错误上报，即便队列已经接受了该请求：调用方绝不能相信一个并不持久的
    /// 队列。
    ///
    /// # 错误
    ///
    /// [`ApprovalService::submit`] 拒绝的任何情况（未知工具、未知作用域、空窗口、
    /// 队列已满），外加行无法写入时的 [`REASON_AGENT_STORE_UNAVAILABLE`]。
    pub fn submit(
        &mut self,
        request: ApprovalSubmitRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let answer = self.service.submit(request, correlation_id)?;
        self.persist(answer.id, correlation_id)?;
        Ok(answer)
    }

    /// 决定一个审批，然后记录该决定。
    ///
    /// 在此批准仍然不授予任何东西：授权来自
    /// [`ApprovalService::granted_approval`]，由即将运行该工具的一方调用。
    ///
    /// # 错误
    ///
    /// [`ApprovalService::decide`] 拒绝的任何情况（未知 id、已决定、缺失或
    /// 意外的拒绝原因），外加行无法写入时的 [`REASON_AGENT_STORE_UNAVAILABLE`]。
    pub fn decide(
        &mut self,
        request: ApprovalDecideRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let answer = self.service.decide(request, correlation_id)?;
        self.persist(answer.id, correlation_id)?;
        Ok(answer)
    }

    /// 使所有在 `at` 时窗口已关闭的请求过期，并逐个记录。
    ///
    /// # 错误
    ///
    /// [`ApprovalService::expire_due`] 拒绝的任何情况，外加某行无法写入时的
    /// [`REASON_AGENT_STORE_UNAVAILABLE`]。
    pub fn expire_due(
        &mut self,
        at: u64,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let answer = self.service.expire_due(at, correlation_id)?;
        // `expire_due` 报告它使多少条过期；每个这样的 id 现在都已终结，所以持久化
        // 所有尚未落盘的终结行。读取队列比猜测哪些 id 变了更便宜、也更诚实。
        for row in self.service.queue().requests() {
            if row.state().is_terminal() {
                self.persist(row.id(), correlation_id)?;
            }
        }
        Ok(answer)
    }

    /// 写入 `id` 对应的行，否则大声失败。
    fn persist(&self, id: u64, correlation_id: &str) -> Result<(), ApiError> {
        let request = self
            .service
            .request(id)
            .ok_or_else(|| inconsistent(id, correlation_id))?;
        let row = row_of(&request);
        self.store
            .save(&row)
            .map_err(|error| unavailable(&self.path, &error, correlation_id))
    }

    /// 按 id 顺序重放已存储的行来重建队列。
    fn restore(&mut self, correlation_id: &str) -> Result<(), ApiError> {
        let rows = self
            .store
            .rows()
            .map_err(|error| unavailable(&self.path, &error, correlation_id))?;

        for row in rows {
            let submitted = self.service.submit(
                ApprovalSubmitRequest {
                    tool: row.tool.clone(),
                    granted_at: row.granted_at,
                    expires_at: row.expires_at,
                    scope: row.scope.clone(),
                    note: row.note.clone(),
                },
                correlation_id,
            )?;
            if submitted.id != row.id {
                return Err(inconsistent(row.id, correlation_id));
            }
            if row.state == "pending" {
                continue;
            }

            // 重新执行该决定，正是这使其成为恢复而非注入：
            // 队列会重新推导状态，窗口已关闭的审批会回来成 `expired`
            // ——这就是为什么比较的是期望状态，而不是假设它。
            let at = row
                .decided_at
                .ok_or_else(|| inconsistent(row.id, correlation_id))?;
            let decided = self.service.decide(
                ApprovalDecideRequest {
                    id: row.id,
                    decision: if row.state == "denied" {
                        "deny"
                    } else {
                        "approve"
                    }
                    .to_string(),
                    at,
                    reason: row.denial.clone(),
                },
                correlation_id,
            );
            let restored = self.service.request(row.id).map(|dto| dto.state);
            if restored.as_deref() != Some(row.state.as_str()) {
                return Err(match decided {
                    Ok(_) => inconsistent(row.id, correlation_id),
                    Err(error) => error,
                });
            }
        }
        Ok(())
    }
}

/// 一条线格式请求的存储形态。
fn row_of(request: &ApprovalRequestDto) -> AgentApprovalRow {
    AgentApprovalRow {
        id: request.id,
        tool: request.tool.clone(),
        scope: request.scope.clone(),
        granted_at: request.granted_at,
        expires_at: request.expires_at,
        requested_at: request.granted_at,
        note: request.note.clone(),
        state: request.state.clone(),
        decided_at: request.decided_at,
        denial: request.denial.clone(),
    }
}

/// 存储失败，按冻结错误接口所能表达的方式呈现。
fn unavailable(path: &Path, source: &impl std::fmt::Display, correlation_id: &str) -> ApiError {
    ApiError::internal(
        format!("agent database {} cannot be used: {source}", path.display()),
        correlation_id,
    )
    .with_details(serde_json::json!({ "reason": REASON_AGENT_STORE_UNAVAILABLE }))
}

/// 行数据与其声称描述的队列不符的数据库。
fn inconsistent(id: u64, correlation_id: &str) -> ApiError {
    ApiError::internal(
        format!("agent database row {id} does not replay into the queue it was written from"),
        correlation_id,
    )
    .with_details(serde_json::json!({ "reason": REASON_AGENT_STORE_INCONSISTENT }))
}

/// 本工作区针对一个数据目录保持打开的队列。
///
/// 对齐 [`crate::narrative`] 的 attach 记录与 worker 的 `ensure_worker` 纪律：
/// 只有当数据目录相同时才复用已打开的数据库，且打开是惰性的，因此一条从不触碰审批的
/// 命令永远不会创建 `agent.sqlite`。
#[derive(Debug, Default)]
pub struct ApprovalAttach {
    data_dir: Option<PathBuf>,
    host: Option<ApprovalHost>,
}

impl ApprovalAttach {
    /// 尚未打开任何数据库。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 已打开数据库所属的数据目录，当有数据库打开时。
    #[must_use]
    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    /// 已打开数据库所在的位置，当有数据库打开时。
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.host.as_ref().map(ApprovalHost::path)
    }

    /// 已打开的数据库，当有数据库打开时。
    #[must_use]
    pub fn host(&self) -> Option<&ApprovalHost> {
        self.host.as_ref()
    }

    /// 已打开的数据库，可变借用。
    pub fn host_mut(&mut self) -> Option<&mut ApprovalHost> {
        self.host.as_mut()
    }

    /// 将 `host` 记为 `data_dir` 对应的数据库，并丢弃此前打开的任何数据库。
    pub fn attach(&mut self, data_dir: &Path, host: ApprovalHost) {
        self.data_dir = Some(data_dir.to_path_buf());
        self.host = Some(host);
    }

    /// 忘记已打开的数据库（文件留在原处）。
    pub fn detach(&mut self) {
        self.data_dir = None;
        self.host = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_attach_opens_nothing() {
        let attach = ApprovalAttach::new();
        assert!(attach.data_dir().is_none());
        assert!(attach.path().is_none());
        assert!(attach.host().is_none());
    }

    #[test]
    fn the_row_carries_the_window_and_the_note_across() {
        let request = ApprovalRequestDto {
            id: 3,
            tool: "spawn_entity".to_string(),
            scope: "one_shot".to_string(),
            granted_at: 4,
            expires_at: 8,
            state: "pending".to_string(),
            decided_at: None,
            denial: None,
            note: "one being".to_string(),
        };
        let row = row_of(&request);
        assert_eq!(row.id, 3);
        assert_eq!(row.tool, "spawn_entity");
        assert_eq!(row.requested_at, 4);
        assert_eq!(row.note, "one being");
        row.validate().expect("the row must be a valid row");
    }
}
