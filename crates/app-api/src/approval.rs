//! 审批队列与产品之间的窄接口。
//!
//! # 为什么要存在这个模块
//!
//! `agent-runtime` 此前没有调用方：它是一个经过完整测试的库，但产品路径上没有任何东西
//! 依赖它，所以它内部的每一项能力（工具注册表、ACL、预算、能力审计、MCP、场景、编年史、
//! 群聊）在构造上都无法被触及。`docs/09` 的 OPEN-22 决定了如何改变这一点：**`app-api`
//! 依赖 `agent-runtime` 并暴露一个窄接口；UI 绝不直接驱动运行时。** 本模块就是那个接口，
//! 对应人类操作者会接触到的唯一部分：审批队列。
//!
//! # 本模块存在的目的：守住这条不变量
//!
//! **队列里的一次决定不等于一次授权。** `ApprovalService::decide` 只记录操作者回答了一个
//! 请求；它 *不会* 把得到的 [`Approval`] 推入任何 [`agent_runtime::AgentRuntime`]。授权始终
//! 是调用方用自己的运行时句柄（[`AgentRuntime::grant_approval`]）发起的、明确的、单独的
//! 调用，正是这一点防止「审批 UI 直接写进了账本」变成第二条没有审计追踪的授权路径。集成
//! 测试证明了它：经由本服务审批通过之后，在调用方把审批交出去之前，运行时会把这个审批
//! 报告为 *未* 注册。
//!
//! # 为什么用工具表而不是 `String`
//!
//! 在冻结的 `agent-runtime` API 里，[`Approval::tool`] 是 `&'static str`，这是刻意的：一个
//! 工具无法把自己改名成它并未被授予的权限。因此，用一个经由 IPC 到达的请求所构造的审批，
//! 必须对着编译期表（[`APPROVAL_TOOL_NAMES`]）解析，表外的名字会被拒绝，而不是被悄悄映射
//! 成别的东西。当后续某个切片注册一个工具时，它的名字要在同一次改动里加到这里——编译器
//! 让这两份列表保持诚实。
//!
//! # 错误码
//!
//! `ErrorCode` 是一个冻结的、由十个变体构成的封闭集合（`packages/contracts` 里有一份孪生
//! 列表），所以本模块不新增任何变体。每个新的失败都携带 [`crate::ErrorCode::InvalidArgument`]
//! 外加一个稳定的 `details.reason`，凡是已经存在 `agent-runtime` 线码的地方就原样复用。唯一
//! 的例外是 [`ApprovalQueueError::QueueFull`]，它是一个货真价实的「队列暂时满了，请重试」
//! 状况，因此报告 [`crate::ErrorCode::Backpressure`]，好让 UI 知道重试就是文档给出的补救。
//!
//! # 本次切片未交付的内容
//!
//! 没有持久化（队列在内存里，和运行时自己的账本一样），宿主上没有 IPC 命令，没有 UI 面板，
//! 队列的回答也没有接进实时的模型回合。那些属于下一个切片；本切片只让队列变得 *可达*，
//! 并证明那条不变量。

use agent_runtime::{
    Approval, ApprovalDecision, ApprovalQueue, ApprovalQueueError, ApprovalRequestState,
    ApprovalScope, DenialReason,
};
use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::error::{ApiError, ErrorCode};

/// 审批列表在请求省略 `limit` 时所采用的 `limit`。
pub const DEFAULT_APPROVAL_LIMIT: u32 = 200;

/// 审批列表会返回的最大页。更大的请求会被夹取，而不是被拒绝：读者要的行数超过上限时，
/// 就尽量多给它。
pub const MAX_APPROVAL_LIMIT: u32 = 1000;

/// 工具名不在 [`APPROVAL_TOOL_NAMES`] 内时使用的稳定 `details.reason`。
pub const REASON_UNKNOWN_TOOL: &str = "unknown-tool";

/// 作用域不在 [`ApprovalScope`] 的两个线名内时使用的稳定 `details.reason`。
pub const REASON_UNKNOWN_SCOPE: &str = "unknown-scope";

/// 请求的时间窗已经为空时使用的稳定 `details.reason`。
pub const REASON_EMPTY_WINDOW: &str = "empty-window";

/// 决定词不在 `approve`/`deny` 内时使用的稳定 `details.reason`。
pub const REASON_UNKNOWN_DECISION: &str = "unknown-decision";

/// 拒绝的原因码不在 [`DenialReason`] 内时使用的稳定 `details.reason`。
pub const REASON_UNKNOWN_DENIAL_REASON: &str = "unknown-denial-reason";

/// 操作者可能被请求批准的工具名。
///
/// 在编译期冻结，因为 [`Approval::tool`] 是 `&'static str`。这里的每个名字都是
/// `agent-runtime` 能够承载的工具（`ToolRegistry` 按同一个名字注册），所以对表外名字的
/// 审批即使被记录下来也无法兑现。
///
/// 列表以本工作区今天声明的工具打头：`echo` 和 `spawn_entity`
/// （`crates/agent-runtime/src/tool.rs` 中只读与世界写入的参考工具），
/// `content_generation` / `continuity_check` / `research_assistant` / `frontend_tools`
/// （内容技能），以及 `fetch_url`（能力审计锚定的网络工具）。新增一个工具意味着在同一次
/// 改动里把它加到这里，同时也加进注册表。
pub const APPROVAL_TOOL_NAMES: [&str; 7] = [
    "echo",
    "spawn_entity",
    "content_generation",
    "continuity_check",
    "research_assistant",
    "frontend_tools",
    "fetch_url",
];

/// 一个操作者请求，按其经由线缆到达时的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalSubmitRequest {
    /// 这次审批将覆盖的工具；必须位于 [`APPROVAL_TOOL_NAMES`] 内。
    pub tool: String,
    /// 审批开始生效的 tick。
    pub granted_at: u64,
    /// 审批失效的 tick（`at >= this` 即为已过期）。
    pub expires_at: u64,
    /// `one_shot` 或 `repeating`。
    pub scope: String,
    /// 提示中要告诉操作者被请求的内容。受队列长度约束。
    pub note: String,
}

/// 一个操作者决定，按其经由线缆到达时的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalDecideRequest {
    /// 由 [`ApprovalService::submit`] 返回的队列 id。
    pub id: u64,
    /// `approve` 或 `deny`。
    pub decision: String,
    /// 做出这次决定的 tick。
    pub at: u64,
    /// 拒绝原因的线码；`deny` 时必须提供，`approve` 时会被拒绝。
    pub reason: Option<String>,
}

/// 一个请求，按 UI 渲染它时的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequestDto {
    /// 队列 id。
    pub id: u64,
    /// 审批覆盖的工具。
    pub tool: String,
    /// `one_shot` 或 `repeating`。
    pub scope: String,
    /// 请求审批时所在的 tick。
    pub granted_at: u64,
    /// 它失效的 tick。
    pub expires_at: u64,
    /// `pending` / `approved` / `denied` / `expired`。
    pub state: String,
    /// 它被决定的时刻，如果已决定的话。
    pub decided_at: Option<u64>,
    /// 拒绝的线码，如果被拒绝的话。
    pub denial: Option<String>,
    /// 操作者的备注。
    pub note: String,
}

/// 队列的一页，外加这一页不会改动的那些总数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalBatch {
    /// 至多「有效 `limit`」条请求，按 id 顺序。
    pub rows: Vec<ApprovalRequestDto>,
    /// 队列里的每一个请求，无论是否已决定。不随 `limit` 变动。
    pub total: usize,
    /// 其中还有多少仍在等待回答。
    pub pending: usize,
    /// 存在多少条审计记录。满日志会拒绝新工作，`/audit` 就是其原因。
    pub audit_total: usize,
    /// `rows` 是否比 `total` 短。
    pub truncated: bool,
}

/// submit 或 decide 的回答：发生了什么变化，以及变化之后的总数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalDecisionDto {
    /// 队列 id，不受决定更改，也不受幂等重提交更改。
    pub id: u64,
    /// 调用之后请求的状态。
    pub state: String,
    /// 当 `state == "denied"` 时拒绝的线码。
    pub denial: Option<String>,
    /// 调用之后队列中的请求数。
    pub total: usize,
    /// 调用之后仍待处理的请求数。
    pub pending: usize,
    /// 调用之后的审计记录数。
    pub audit_total: usize,
    /// 本次调用过期的条目数，供 [`ApprovalService::expire_due`] 使用；其余情况为零。
    pub expired: usize,
}

/// 一次请求的有效页大小：省略时用默认值，为零或过大时用上限值。
#[must_use]
pub fn approval_limit(limit: Option<u32>) -> u32 {
    match limit {
        None | Some(0) => DEFAULT_APPROVAL_LIMIT,
        Some(requested) => requested.min(MAX_APPROVAL_LIMIT),
    }
}

/// 对着冻结的表解析一个线缆工具名。
///
/// 表外的名字返回 `None`：对未知工具的审批无法构造，因为 [`Approval::tool`] 是
/// `&'static str`，而从运行期文本凭空造出一个 `'static` 字符串，正是本 crate 拒绝做的
/// 那种放宽。
#[must_use]
pub fn static_tool_name(name: &str) -> Option<&'static str> {
    APPROVAL_TOOL_NAMES
        .iter()
        .find(|candidate| **candidate == name)
        .copied()
}

/// 一个线缆词所指的作用域。
///
/// 手工匹配而不是经由 `ALL` 表，因为 `ApprovalScope` 没有这样的表：冻结的
/// `agent-runtime` API 只暴露那两个变体及其线名，别无他物。穷尽的 `match` 让在此新增第三个
/// 作用域变成编译错误。
#[must_use]
pub fn parse_scope(scope: &str) -> Option<ApprovalScope> {
    match scope {
        "one_shot" => Some(ApprovalScope::OneShot),
        "repeating" => Some(ApprovalScope::Repeating),
        _ => None,
    }
}

/// 一个线缆码所指的拒绝原因。
#[must_use]
pub fn denial_from_code(code: &str) -> Option<DenialReason> {
    DenialReason::ALL
        .iter()
        .find(|candidate| candidate.code() == code)
        .copied()
}

/// 一个线缆词所指的决定。
#[must_use]
pub fn decision_from_wire(word: &str) -> Option<ApprovalDecision> {
    ApprovalDecision::ALL
        .iter()
        .find(|candidate| candidate.as_str() == word)
        .copied()
}

/// 渲染一个请求。
fn request_dto(request: &agent_runtime::ApprovalRequest) -> ApprovalRequestDto {
    let approval = request.approval();
    ApprovalRequestDto {
        id: request.id(),
        tool: approval.tool.to_owned(),
        scope: approval.scope.as_str().to_owned(),
        granted_at: approval.granted_at_tick.get(),
        expires_at: approval.expires_at_tick.get(),
        state: request.state().as_str().to_owned(),
        decided_at: request.decided_at().map(Tick::get),
        denial: request.denial().map(DenialReason::code).map(str::to_owned),
        note: request.note().to_owned(),
    }
}

/// 把一次队列失败映射到冻结的错误面上。
///
/// `QueueFull` 是唯一可重试的情形；其余都是调用方的错误，保持 `INVALID_ARGUMENT` 并以队列
/// 自己的线码作为 `details.reason`，好让 UI 能基于稳定的字符串分支，而不是基于消息文本。
fn queue_error(error: ApprovalQueueError, correlation_id: &str) -> ApiError {
    let code = if error == ApprovalQueueError::QueueFull {
        ErrorCode::Backpressure
    } else {
        ErrorCode::InvalidArgument
    };
    ApiError::new(
        code,
        format!("the approval queue refused the request: {error}"),
        correlation_id,
    )
    .with_details(serde_json::json!({ "reason": error.code() }))
}

/// 带一个冻结原因的无效参数。
fn invalid(reason: &str, detail: impl AsRef<str>, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(format!("{}: {}", detail.as_ref(), reason), correlation_id)
        .with_details(serde_json::json!({ "reason": reason }))
}

/// 审批队列在产品侧的拥有者。
///
/// 只持有队列，别的什么都不持有。它从不持有运行时、账本或工具，正是这一点让
/// [`Self::decide`] 在构造上（而非靠纪律）就无法授予任何东西。
pub struct ApprovalService {
    queue: ApprovalQueue,
}

impl ApprovalService {
    /// 一个空队列。
    #[must_use]
    pub fn new() -> Self {
        Self {
            queue: ApprovalQueue::new(),
        }
    }

    /// 服务背后的队列，供需要其原始形态的诊断使用。
    #[must_use]
    pub fn queue(&self) -> &ApprovalQueue {
        &self.queue
    }

    /// 提交一个请求，供操作者回答。
    ///
    /// # 错误
    ///
    /// * 当工具不在 [`APPROVAL_TOOL_NAMES`] 内时，[`crate::ErrorCode::InvalidArgument`]
    ///   并带 `details.reason = "unknown-tool"`；
    /// * 同样地，带 `"unknown-scope"` / `"empty-window"`；
    /// * 当备注过长、审计日志已满，或请求已经被决定时，用队列自己的线码；
    /// * 当 `MAX_PENDING` 个请求已经在等待时，[`crate::ErrorCode::Backpressure`] 并带
    ///   `"approval_queue_full"`——这一种值得重试。
    pub fn submit(
        &mut self,
        request: ApprovalSubmitRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let tool = static_tool_name(&request.tool).ok_or_else(|| {
            invalid(
                REASON_UNKNOWN_TOOL,
                format!("the approval names the tool {}", request.tool),
                correlation_id,
            )
        })?;
        let scope = parse_scope(&request.scope).ok_or_else(|| {
            invalid(
                REASON_UNKNOWN_SCOPE,
                format!("the approval names the scope {}", request.scope),
                correlation_id,
            )
        })?;
        let granted = Tick::new(request.granted_at);
        let expires = Tick::new(request.expires_at);
        let approval = Approval::new(tool, granted, expires, scope).map_err(|_| {
            invalid(
                REASON_EMPTY_WINDOW,
                format!(
                    "the approval window [{}, {}) is empty",
                    granted.get(),
                    expires.get()
                ),
                correlation_id,
            )
        })?;
        let id = self
            .queue
            .submit(approval, granted, &request.note)
            .map_err(|error| queue_error(error, correlation_id))?;
        Ok(self.answer(id, 0))
    }

    /// 队列的一页，按 id 顺序。
    ///
    /// `total` 和 `pending` 是真实计数，所以一页永远不会隐藏有多少在等待。
    #[must_use]
    pub fn batch(&self, limit: Option<u32>) -> ApprovalBatch {
        let limit = approval_limit(limit) as usize;
        let requests = self.queue.requests();
        let total = requests.len();
        let rows: Vec<ApprovalRequestDto> = requests.iter().take(limit).map(request_dto).collect();
        ApprovalBatch {
            truncated: rows.len() < total,
            rows,
            total,
            pending: self.queue.pending_count(),
            audit_total: self.queue.audit().len(),
        }
    }

    /// 回答一个请求。
    ///
    /// **这不会授予任何东西。** 返回的 [`ApprovalDecisionDto`] 只记录操作者的回答；把
    /// [`Approval`] 推入运行时是一个单独的 [`agent_runtime::AgentRuntime::grant_approval`]
    /// 调用，由调用方用自己的句柄发起。
    ///
    /// # 错误
    ///
    /// * 词不在 `approve`/`deny` 内时为 `"unknown-decision"`；
    /// * 原因码不在 [`DenialReason`] 内时为 `"unknown-denial-reason"`；
    /// * 未知 id、已决定的请求、拒绝时缺少原因、审批时带了原因、已过期的请求或已满的日志，
    ///   则用队列自己的线码。
    pub fn decide(
        &mut self,
        request: ApprovalDecideRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let decision = decision_from_wire(&request.decision).ok_or_else(|| {
            invalid(
                REASON_UNKNOWN_DECISION,
                format!("the decision is {}", request.decision),
                correlation_id,
            )
        })?;
        let reason = match request.reason.as_deref() {
            None => None,
            Some(code) => Some(denial_from_code(code).ok_or_else(|| {
                invalid(
                    REASON_UNKNOWN_DENIAL_REASON,
                    format!("the denial reason is {code}"),
                    correlation_id,
                )
            })?),
        };
        self.queue
            .decide(request.id, decision, Tick::new(request.at), reason)
            .map_err(|error| queue_error(error, correlation_id))?;
        Ok(self.answer(request.id, 0))
    }

    /// 让每个在 `at` 处时间窗已关闭的请求过期。
    ///
    /// # 错误
    ///
    /// 当这批过期记录放不下时，用队列的 `AuditFull` 线码：队列要么全部记录，要么一条都不记，
    /// 所以部分过期不会让日志说谎。
    pub fn expire_due(
        &mut self,
        at: u64,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let expired = self
            .queue
            .expire_due(Tick::new(at))
            .map_err(|error| queue_error(error, correlation_id))?;
        Ok(self.answer(0, expired))
    }

    /// 一个已决定的请求将会授予的审批，前提是它已被批准。
    ///
    /// 调用方把它交给 [`agent_runtime::AgentRuntime::grant_approval`]。它刻意作为一个显式的
    /// 第二步存在：授权是调用方的行为，而不是本服务的。
    #[must_use]
    pub fn granted_approval(&self, id: u64) -> Option<Approval> {
        self.queue
            .get(id)
            .filter(|request| request.state() == ApprovalRequestState::Approved)
            .map(|request| *request.approval())
    }

    /// 按 id 取一个请求。
    #[must_use]
    pub fn request(&self, id: u64) -> Option<ApprovalRequestDto> {
        self.queue.get(id).map(request_dto)
    }

    /// 调用之后的总数，外加本次调用过期的条目数。
    fn answer(&self, id: u64, expired: usize) -> ApprovalDecisionDto {
        let state = self
            .queue
            .get(id)
            .map_or(ApprovalRequestState::Pending, |request| request.state());
        ApprovalDecisionDto {
            id,
            state: state.as_str().to_owned(),
            denial: self
                .queue
                .get(id)
                .and_then(|request| request.denial())
                .map(DenialReason::code)
                .map(str::to_owned),
            total: self.queue.len(),
            pending: self.queue.pending_count(),
            audit_total: self.queue.audit().len(),
            expired,
        }
    }
}

impl Default for ApprovalService {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for ApprovalService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ApprovalService")
            .field("total", &self.queue.len())
            .field("pending", &self.queue.pending_count())
            .field("audit_total", &self.queue.audit().len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(tool: &str, note: &str) -> ApprovalSubmitRequest {
        ApprovalSubmitRequest {
            tool: tool.to_owned(),
            granted_at: 10,
            expires_at: 20,
            scope: "one_shot".to_owned(),
            note: note.to_owned(),
        }
    }

    #[test]
    fn the_tool_table_only_resolves_names_in_it() {
        for name in APPROVAL_TOOL_NAMES {
            assert_eq!(static_tool_name(name), Some(name));
        }
        assert_eq!(static_tool_name(""), None);
        assert_eq!(static_tool_name("ECHO"), None);
        assert_eq!(static_tool_name("echo "), None);
        assert_eq!(static_tool_name("spawn_entity\"); DROP"), None);
    }

    #[test]
    fn the_scope_words_round_trip_through_the_frozen_names() {
        assert_eq!(parse_scope("one_shot"), Some(ApprovalScope::OneShot));
        assert_eq!(parse_scope("repeating"), Some(ApprovalScope::Repeating));
        assert_eq!(parse_scope("OneShot"), None);
        assert_eq!(parse_scope("one shot"), None);
        assert_eq!(parse_scope(""), None);
        // 这两个线名必须与 `as_str` 打印的完全一致，否则一个由 JSON 请求构造的审批会在这里
        // 解析成功，却在输出时打印成别的样子。
        assert_eq!(
            parse_scope(ApprovalScope::OneShot.as_str()),
            Some(ApprovalScope::OneShot)
        );
        assert_eq!(
            parse_scope(ApprovalScope::Repeating.as_str()),
            Some(ApprovalScope::Repeating)
        );
    }

    #[test]
    fn the_denial_codes_round_trip_through_the_frozen_names() {
        for reason in DenialReason::ALL {
            assert_eq!(denial_from_code(reason.code()), Some(reason));
        }
        assert_eq!(denial_from_code("DenialReason::StaleWorld"), None);
        assert_eq!(denial_from_code(""), None);
    }

    #[test]
    fn the_decision_words_round_trip() {
        for decision in ApprovalDecision::ALL {
            assert_eq!(decision_from_wire(decision.as_str()), Some(decision));
        }
        assert_eq!(decision_from_wire("allow"), None);
        assert_eq!(decision_from_wire("Approve"), None);
    }

    #[test]
    fn the_limit_clamps_instead_of_refusing() {
        assert_eq!(approval_limit(None), DEFAULT_APPROVAL_LIMIT);
        assert_eq!(approval_limit(Some(0)), DEFAULT_APPROVAL_LIMIT);
        assert_eq!(approval_limit(Some(7)), 7);
        assert_eq!(approval_limit(Some(MAX_APPROVAL_LIMIT)), MAX_APPROVAL_LIMIT);
        assert_eq!(approval_limit(Some(1001)), MAX_APPROVAL_LIMIT);
        assert_eq!(approval_limit(Some(u32::MAX)), MAX_APPROVAL_LIMIT);
    }

    #[test]
    fn a_submitted_request_carries_its_approval_and_totals() {
        let mut service = ApprovalService::new();
        let answer = service
            .submit(request("echo", "let the agent read one event"), "corr-1")
            .expect("submit");
        assert_eq!(answer.id, 0);
        assert_eq!(answer.state, "pending");
        assert_eq!(answer.total, 1);
        assert_eq!(answer.pending, 1);
        assert_eq!(answer.audit_total, 1);
        let row = service.request(0).expect("row");
        assert_eq!(row.tool, "echo");
        assert_eq!(row.scope, "one_shot");
        assert_eq!(row.granted_at, 10);
        assert_eq!(row.expires_at, 20);
        assert_eq!(row.state, "pending");
        assert_eq!(row.decided_at, None);
        assert_eq!(row.denial, None);
    }

    #[test]
    fn a_world_writing_tool_is_the_one_that_is_worth_approving() {
        // `spawn_entity` 是写入世界的参考工具；一旦它从表里消失，审批流程就只能覆盖只读工具了。
        assert!(APPROVAL_TOOL_NAMES.contains(&"spawn_entity"));
        let mut service = ApprovalService::new();
        service
            .submit(request("spawn_entity", "add one being"), "corr-2")
            .expect("submit");
        assert_eq!(
            service.granted_approval(0),
            None,
            "a pending request grants nothing"
        );
    }

    #[test]
    fn an_unknown_tool_is_refused_rather_than_guessed() {
        let mut service = ApprovalService::new();
        let error = service
            .submit(request("rm_rf", "nope"), "corr-3")
            .expect_err("unknown tool");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.expect("details")["reason"],
            REASON_UNKNOWN_TOOL
        );
        assert_eq!(service.queue().len(), 0, "nothing was recorded");
    }

    #[test]
    fn an_empty_window_is_refused() {
        let mut service = ApprovalService::new();
        let mut bad = request("echo", "");
        bad.expires_at = bad.granted_at;
        let error = service.submit(bad, "corr-4").expect_err("empty window");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.expect("details")["reason"],
            REASON_EMPTY_WINDOW
        );
    }

    #[test]
    fn approving_records_the_answer_and_hands_out_the_approval() {
        let mut service = ApprovalService::new();
        service
            .submit(request("echo", "one read"), "corr-5")
            .expect("submit");
        let answer = service
            .decide(
                ApprovalDecideRequest {
                    id: 0,
                    decision: "approve".to_owned(),
                    at: 12,
                    reason: None,
                },
                "corr-6",
            )
            .expect("approve");
        assert_eq!(answer.state, "approved");
        assert_eq!(answer.denial, None);
        assert_eq!(answer.audit_total, 2, "submit + decision");
        let granted = service.granted_approval(0).expect("an approval");
        assert_eq!(granted.tool, "echo");
        assert_eq!(granted.granted_at_tick, Tick::new(10));
        assert_eq!(granted.expires_at_tick, Tick::new(20));
    }

    #[test]
    fn denying_needs_a_reason_and_a_approval_must_not_carry_one() {
        let mut service = ApprovalService::new();
        service
            .submit(request("echo", "one read"), "corr-7")
            .expect("submit");
        let missing = service
            .decide(
                ApprovalDecideRequest {
                    id: 0,
                    decision: "deny".to_owned(),
                    at: 12,
                    reason: None,
                },
                "corr-8",
            )
            .expect_err("a denial needs a reason");
        assert_eq!(
            missing.details.expect("details")["reason"],
            ApprovalQueueError::MissingReason.code()
        );
        let extra = service
            .decide(
                ApprovalDecideRequest {
                    id: 0,
                    decision: "approve".to_owned(),
                    at: 12,
                    reason: Some(DenialReason::PolicyForbidden.code().to_owned()),
                },
                "corr-9",
            )
            .expect_err("an approval must not carry a reason");
        assert_eq!(
            extra.details.expect("details")["reason"],
            ApprovalQueueError::UnexpectedReason.code()
        );
        assert_eq!(service.queue().pending_count(), 1, "still pending");
    }

    #[test]
    fn a_resubmitted_approval_is_idempotent_and_does_not_flood_the_queue() {
        // *同一个*审批的两次提交（相同工具、时间窗和作用域）算作一个请求：重试的调用方
        // 不得在 UI 里堆出重复项。
        let mut service = ApprovalService::new();
        let first = service
            .submit(request("echo", "read"), "corr-idem")
            .expect("submit");
        let second = service
            .submit(
                request("echo", "a different note, same window"),
                "corr-idem2",
            )
            .expect("resubmit");
        assert_eq!(first.id, second.id);
        assert_eq!(service.queue().len(), 1);
        assert_eq!(service.queue().pending_count(), 1);
    }

    #[test]
    fn a_batch_never_hides_how_much_waits() {
        let mut service = ApprovalService::new();
        for index in 0..5 {
            // 每个请求用各自不同的时间窗，因为完全相同的时间窗按设计是幂等的
            // （见上面的测试），会把五次提交坍缩成一个请求。
            let mut each = request("echo", &format!("read {index}"));
            each.granted_at = 10 + index;
            each.expires_at = 20 + index;
            service.submit(each, "corr-batch").expect("submit");
        }
        let page = service.batch(Some(2));
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.total, 5);
        assert_eq!(page.pending, 5);
        assert!(page.truncated);
        let whole = service.batch(Some(MAX_APPROVAL_LIMIT));
        assert_eq!(whole.rows.len(), 5);
        assert!(!whole.truncated);
    }

    #[test]
    fn expiring_a_window_stops_it_from_being_approvable() {
        let mut service = ApprovalService::new();
        service
            .submit(request("echo", "read"), "corr-exp")
            .expect("submit");
        let answer = service.expire_due(20, "corr-exp2").expect("expire");
        assert_eq!(answer.expired, 1);
        assert_eq!(service.request(0).expect("row").state, "expired");
        let late = service
            .decide(
                ApprovalDecideRequest {
                    id: 0,
                    decision: "approve".to_owned(),
                    at: 21,
                    reason: None,
                },
                "corr-exp3",
            )
            .expect_err("expired requests cannot be approved");
        assert_eq!(
            late.details.expect("details")["reason"],
            ApprovalQueueError::AlreadyDecided.code(),
            "the terminal-state check runs before the expiry check, per JOB-0037"
        );
    }
}
