//! 运行时：会话、每次工具调用都要穿过的门禁链，以及审计轨迹。
//!
//! # 唯一入口
//!
//! `agent-runtime` 是外部 agent 抵达这个世界的唯一途径（契约 §1）。因此 agent 拥有的每一项
//! 能力都归结为 [`AgentRuntime::call_tool`]，这也正是这一函数承载契约 §4 全部六条不可协商
//! 规则的原因，也是它被写成一条显式、有序的门禁链、而非一组钩子的原因。
//!
//! # 门禁链，按顺序
//!
//! 1. **会话门禁** —— 会话必须存在且仍处于打开状态。已关闭的会话不接受任何东西：
//!    不接受消息、不接受审批、不接受调用。
//! 2. **未知工具** —— 名称必须存在于 [`ToolRegistry`] 中。该注册表在启动时已校验，
//!    因此这一步也保证该名称存在可用的 schema。
//! 3. **大小门禁** —— 原始参数文本不得超过
//!    [`MAX_INPUT_TEXT_BYTES`]。
//! 4. **解析门禁** —— 文本必须先是合法 JSON，否则什么都无法校验。
//! 5. **不可信输入门禁** —— 不允许超过 8 KiB 的字符串，不允许嵌套深于 16（规则 4）。
//! 6. **Schema 门禁** —— 参数必须满足工具声明的 schema。
//! 7. **预算门禁** —— 以纯函数 `would_exceed` 询问，因此被拒绝的调用不消耗任何东西
//!    （规则 3）。
//! 8. **ACL 门禁** —— 默认拒绝：未被显式允许的工具即 `AclDenied`（规则 1）。
//! 9. **世界写入门禁** —— 写入类工具还需要 ACL 的世界写入能力；
//!    没有该能力则代码为 `WorldWriteForbidden`。
//! 10. **能力门禁** —— 工具声明的能力（网络主机、文件系统作用域、进程）必须各自落在宿主的
//!     [`CapabilityGrant`] 之内；落在范围之外的声明会被拒绝。每个请求无论获准还是被拒，都会
//!     追加到能力审计日志，这正是“工具被允许”与“工具被拒绝”都留在记录中的原因。
//!     拒绝以 `AclDenied` 上报，并在原因中带上闭合的能力代码
//!     （`capability=<label> code=<code>`），因为 [`DenyCode`] 已冻结为七个值；
//!     机器可读的代码是审计事件的 `code` 字段，而不是那段原因文本。
//! 11. **审批门禁** —— 需要审批的工具，需要一个同时满足以下条件的审批：(a) 经由本运行时、
//!     为本会话授予，(b) 指向本工具，(c) 在本 tick 生效，且 (d) 仍有配额。
//!     过期即 `NotApproved`，外加一条单独的 `ApprovalExpired` 事件（规则 2）。
//! 12. **提交** —— 只有到这时才消耗预算与审批配额、写入 `ToolCalled` 事件，
//!     并调用工具。
//!
//! 这个顺序有两个刻意为之的特性：
//!
//! * 门禁 1–9 只读取状态，7–11 是纯谓词。它们之间唯一的副作用是
//!   追加能力审计，那是记录决定而非改变决定。提交之前没有任何调用方依赖的东西
//!   会被改动：不消耗预算，也不消耗审批配额，因此一次拒绝让会话保持原样。
//! * 预算在 ACL 与审批之前检查。已经耗尽预算的会话，无论它还获准做什么，
//!   都会因为这个原因被拒绝，这让拒绝易于解释：运维看到“预算”就去开一个新会话，
//!   而不是去追一个并不存在的权限问题。
//!
//! # 每次拒绝都有轨迹
//!
//! 规则 6：每次拒绝恰好追加一条 `ToolDenied` 事件，过期的审批会在它之前紧接着追加
//! `ApprovalExpired`。因此 [`AgentRuntime::trace_hash`] 在每次拒绝时都会变化；
//! 测试对此作了断言，而不是凭空相信它。
//!
//! # 只读策略（规则 5）
//!
//! ACL 与预算可查询 —— [`AgentRuntime::acl`]、[`AgentRuntime::budget_limits`] 和
//! [`AgentRuntime::budget`] 只交出共享引用。`Acl` 完全没有 `&mut` 变更方法，
//! 唯一的预算变更是一个 `pub(crate)` 预留，由门禁链在已经批准该调用之后执行。
//! 从 [`AgentTool`](crate::AgentTool)（它只看得到一个 [`ToolContext`]）可达的任何东西都碰不到
//! 这两者。这正是规则 5 对这一片的要求：当后续的某个切片加入自我改进循环时，
//! 并不存在可被放宽的写入句柄，于是“自我改进无法改变权限”保持为一条结构性属性，
//! 而不是一个评审时的承诺。

use core::fmt;
use std::collections::BTreeMap;

use serde_json::Value;
use world_domain::Tick;

use crate::acl::Acl;
use crate::approval::{Approval, ApprovalLedger, ApprovalVerdict};
use crate::budget::Budget;
use crate::capability::{
    CapabilityAuditEvent, CapabilityAuditLog, CapabilityGrant, CapabilityRegistry, CapabilitySet,
};
use crate::decision::{Decision, DenyCode};
use crate::error::{AgentError, ToolError};
use crate::message::{AgentRole, MAX_MESSAGE_BYTES, ToolCall};
use crate::session::{AgentSession, AgentSessionId};
use crate::tool::{ToolContext, ToolOutput, ToolRegistry};
use crate::trace::{TraceEvent, TraceKind, TraceLog};
use crate::untrusted::{MAX_INPUT_TEXT_BYTES, check_value};

/// 不可信工具名在轨迹详情中最多可显示的长度。
const MAX_REPORTED_TOOL_NAME: usize = 48;

/// 调用方请求的内容：一次工具调用，参数为 agent 产生它们时的原样。
///
/// 参数保持为原始 JSON *文本*，而非 `serde_json::Value`，这样运行时可以在解析器触碰之前
/// 先限定所收到内容的体积。文本只在 [`AgentRuntime::call_tool`] 内部转成 `Value`，
/// 绝不在会话记录中转换：权威状态是文本，`serde_json` 只是工具输入的编解码器（契约 §6）。
#[derive(Debug, Clone, Copy)]
pub struct ToolRequest<'a> {
    /// agent 请求的工具名。不可信：它可能是任何东西。
    pub tool: &'a str,
    /// 参数，即来自 agent 的原始 JSON 文本。
    pub input_json: &'a str,
    /// 调用方认为可以授权本次调用的审批。
    ///
    /// 这是一个*声明*，而非凭证：只有当运行时的账本显示
    /// 相同的审批是经由本运行时、为本会话授予时，它才会采信。一个把
    /// “已批准”写进自己对话记录的模型，无法凭空造出一个审批。
    pub approval: Option<&'a Approval>,
}

impl<'a> ToolRequest<'a> {
    /// 一次不声明任何审批的调用。
    #[must_use]
    pub const fn new(tool: &'a str, input_json: &'a str) -> Self {
        Self {
            tool,
            input_json,
            approval: None,
        }
    }

    /// 同一次调用，声明 `approval`。
    #[must_use]
    pub const fn with_approval(mut self, approval: &'a Approval) -> Self {
        self.approval = Some(approval);
        self
    }
}

/// 一次已派发的工具调用的结果。
///
/// 拒绝是一种正常结果，而非 Rust 错误：运行时*本就应该*拒绝，如果一个调用方去匹配
/// `Result`，就会把“agent 要了它不该有的东西”与“这个运行时坏了”混为一谈。
/// [`ToolOutcome::decision`] 把同样的区分表达为冻结的 [`Decision`] 类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOutcome {
    /// 调用通过了每一道门禁、执行并产生了输出。该输出同时会作为一条 `Tool` 消息
    /// 追加到对话记录中。
    Allowed {
        /// 工具返回的内容。
        output: ToolOutput,
    },
    /// 调用被允许并已派发，但工具本身失败了。预算与任何一次性审批都已消耗：
    /// 调用发生了，只是没有成功。
    Failed {
        /// 工具的错误。
        error: ToolError,
    },
    /// 调用在抵达工具之前就被拒绝。没有消耗任何东西。
    Denied {
        /// 是哪条规则拒绝了它。
        code: DenyCode,
        /// 一段简短说明，供阅读轨迹的运维人员查看。
        reason: String,
    },
}

impl ToolOutcome {
    /// 该调用是否被允许抵达工具。
    #[must_use]
    pub const fn was_permitted(&self) -> bool {
        !matches!(self, Self::Denied { .. })
    }

    /// 此结果对应的冻结 [`Decision`] 视图。
    #[must_use]
    pub fn decision(&self) -> Decision {
        match self {
            Self::Denied { code, reason } => Decision::deny(*code, reason.clone()),
            Self::Allowed { .. } | Self::Failed { .. } => Decision::Allow,
        }
    }
}

impl fmt::Display for ToolOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Allowed { output } => write!(formatter, "allowed: {} bytes", output.text.len()),
            Self::Failed { error } => write!(formatter, "failed: {error}"),
            Self::Denied { code, reason } => write!(formatter, "denied {code}: {reason}"),
        }
    }
}

/// 每个会话的状态：对话记录、其预算，以及其审批。
struct SessionState {
    session: AgentSession,
    budget: Budget,
    approvals: ApprovalLedger,
}

/// 一个世界的 agent 边界。
///
/// 以固定策略（`acl`、预算上限、工具注册表）构建一次。它拥有会话与
/// 轨迹；每次操作都由宿主传入 tick，而不是由运行时去读时钟，
/// 因此重放一段已记录的 tick 序列是确定性的。
pub struct AgentRuntime {
    acl: Acl,
    budget_limits: Budget,
    tools: ToolRegistry,
    sessions: BTreeMap<AgentSessionId, SessionState>,
    trace: TraceLog,
    capabilities: CapabilityRegistry,
    capability_audit: CapabilityAuditLog,
}

impl AgentRuntime {
    /// 构建一个运行时。
    ///
    /// `budget` 提供每会话的上限；其 `used_*` 计数器会被忽略，因为每个会话都以未消耗的
    /// 预算开始。用 `Default` 构建的运行时——全拒绝的 ACL、空注册表——拒绝一切，
    /// 这正是它应有的静息状态。
    ///
    /// 能力授权初始为 [`CapabilityGrant::deny_all`]，因此声明了任何能力的工具都会被拒绝，
    /// 直到宿主用 [`Self::with_capability_grant`] 装入一份授权。这就是默认拒绝的默认：
    /// 忘记授权是一种拒绝，而不是一种许可。
    #[must_use]
    pub fn new(acl: Acl, budget: Budget, tools: ToolRegistry) -> Self {
        Self {
            acl,
            budget_limits: Budget::new(budget.max_calls_per_session, budget.max_writes_per_session),
            tools,
            sessions: BTreeMap::new(),
            trace: TraceLog::new(),
            capabilities: CapabilityRegistry::new(CapabilityGrant::deny_all()),
            capability_audit: CapabilityAuditLog::new(),
        }
    }

    /// 装入宿主的能力授权。
    ///
    /// 这是一个构建器步骤而非 setter：授权是运行时构建时所用策略的一部分，调用之后，
    /// 从工具可达的任何东西都无法移动它（规则 5）。已记录的声明会在下一次调用时重新裁决，
    /// 因此在这里收窄授权，就会收窄那些工具可做的事——不存在“曾被允许过”的缓存。
    #[must_use]
    pub fn with_capability_grant(mut self, grant: CapabilityGrant) -> Self {
        self.capabilities = CapabilityRegistry::new(grant);
        self
    }

    /// 记录某个已注册工具声明它需要什么。
    ///
    /// # Errors
    ///
    /// 若 `tool` 未注册，则返回 [`AgentError::InvalidToolSpec`]。为一个不存在的工具声明能力，
    /// 会在审计日志里留下一条任何调用都无法产生的记录，所以这里在声明时就拒绝。
    pub fn declare_capabilities(
        &mut self,
        tool: &'static str,
        capabilities: CapabilitySet,
    ) -> Result<(), AgentError> {
        if self.tools.spec(tool).is_none() {
            return Err(AgentError::InvalidToolSpec {
                tool,
                reason: "tool is not registered".to_owned(),
            });
        }
        self.capabilities.declare(tool, capabilities);
        Ok(())
    }

    /// 能力声明，以及用来衡量它们的授权。只读：规则 5。
    #[must_use]
    pub fn capabilities(&self) -> &CapabilityRegistry {
        &self.capabilities
    }

    /// 迄今为止审计过的每个能力请求，最早的在前。
    #[must_use]
    pub fn capability_audit(&self) -> &[CapabilityAuditEvent] {
        self.capability_audit.events()
    }

    /// 对能力审计日志的摘要。
    #[must_use]
    pub fn capability_audit_hash(&self) -> [u8; 32] {
        self.capability_audit.hash()
    }

    /// 当前生效的 ACL。只读：规则 5。
    #[must_use]
    pub fn acl(&self) -> &Acl {
        &self.acl
    }

    /// 每个会话开始时的预算。只读：规则 5。
    #[must_use]
    pub fn budget_limits(&self) -> &Budget {
        &self.budget_limits
    }

    /// 单个会话的预算计数器，供运维排查某会话为何卡住。
    #[must_use]
    pub fn budget(&self, session: &AgentSessionId) -> Option<&Budget> {
        self.sessions.get(session).map(|state| &state.budget)
    }

    /// 已注册的工具，包含其已校验的 schema。
    #[must_use]
    pub fn tools(&self) -> &ToolRegistry {
        &self.tools
    }

    /// 按顺序排列的审计轨迹。
    #[must_use]
    pub fn trace(&self) -> &[TraceEvent] {
        self.trace.events()
    }

    /// 对审计轨迹的摘要。
    #[must_use]
    pub fn trace_hash(&self) -> [u8; 32] {
        self.trace.hash()
    }

    /// 单个会话的记录，包含对话记录。
    #[must_use]
    pub fn session(&self, id: &AgentSessionId) -> Option<&AgentSession> {
        self.sessions.get(id).map(|state| &state.session)
    }

    /// 本运行时迄今打开过多少个会话。
    #[must_use]
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    /// 某个会话是否存在且仍处于打开状态。
    #[must_use]
    pub fn is_open(&self, id: &AgentSessionId) -> bool {
        self.sessions
            .get(id)
            .is_some_and(|state| !state.session.is_closed())
    }

    /// 打开一个会话，带有未消耗的预算和空的审批账本。
    ///
    /// # Errors
    ///
    /// 若该 id 已被占用，则返回 [`AgentError::SessionAlreadyOpen`]。关闭之后复用同一个 id
    /// 也会被拒绝：否则第一个会话的轨迹将无法与第二个区分。
    pub fn open_session(
        &mut self,
        id: AgentSessionId,
        tick: Tick,
    ) -> Result<&AgentSession, AgentError> {
        if self.sessions.contains_key(&id) {
            return Err(AgentError::SessionAlreadyOpen(id));
        }
        self.trace.push(
            tick,
            TraceKind::SessionOpened,
            format!("session={id} tick={}", tick.get()),
        );
        let state = SessionState {
            session: AgentSession::open(id.clone(), tick),
            budget: self.budget_limits,
            approvals: ApprovalLedger::new(),
        };
        self.sessions.insert(id.clone(), state);
        Ok(&self.sessions[&id].session)
    }

    /// 向会话的对话记录追加一条消息。
    ///
    /// 这是面向宿主的入口，用于 `User` 与 `Assistant` 消息；工具的结果由
    /// [`Self::call_tool`] 追加。两者都经过同样的长度检查和同一条
    /// `MessageAppended` 轨迹事件，因此对话记录与轨迹不会彼此漂移。
    ///
    /// # Errors
    ///
    /// 返回 [`AgentError::UnknownSession`]、[`AgentError::SessionClosed`]，或
    /// [`AgentError::MessageTooLong`]。
    pub fn append_message(
        &mut self,
        id: &AgentSessionId,
        role: AgentRole,
        text: impl Into<String>,
        tool_call: Option<ToolCall>,
        tick: Tick,
    ) -> Result<u64, AgentError> {
        let text = text.into();
        let role_name = role.as_str();
        let sequence = {
            let state = self
                .sessions
                .get_mut(id)
                .ok_or_else(|| AgentError::UnknownSession(id.clone()))?;
            state.session.append(role, text, tool_call)?
        };
        self.trace.push(
            tick,
            TraceKind::MessageAppended,
            format!("session={id} sequence={sequence} role={role_name}"),
        );
        Ok(sequence)
    }

    /// 为一个会话授予审批。
    ///
    /// 审批本身由宿主构建——一次 UI 点击、一份策略文件——再交到这里；
    /// 从 agent 的文本到本方法没有任何通路。授予是幂等的，且绝不会
    /// 重新激活已消耗的一次性配额，因此重放的授予无法再发出第二个许可。
    ///
    /// # Errors
    ///
    /// 返回 [`AgentError::UnknownSession`] 或 [`AgentError::SessionClosed`]。
    pub fn grant_approval(
        &mut self,
        id: &AgentSessionId,
        approval: Approval,
        tick: Tick,
    ) -> Result<(), AgentError> {
        {
            let state = self
                .sessions
                .get_mut(id)
                .ok_or_else(|| AgentError::UnknownSession(id.clone()))?;
            if state.session.is_closed() {
                return Err(AgentError::SessionClosed(id.clone()));
            }
            state.approvals.grant(approval);
        }
        self.trace.push(
            tick,
            TraceKind::ApprovalGranted,
            format!("session={id} approval={}", approval.fingerprint()),
        );
        Ok(())
    }

    /// 关闭一个会话。与之相关的一切都被撤销：此后的消息、审批和调用都会被
    /// 拒绝，它的一次性审批也永远无法被消耗。
    ///
    /// # Errors
    ///
    /// 返回 [`AgentError::UnknownSession`]，或若它本就已关闭则返回 [`AgentError::SessionClosed`]。
    pub fn close_session(&mut self, id: &AgentSessionId, tick: Tick) -> Result<(), AgentError> {
        {
            let state = self
                .sessions
                .get_mut(id)
                .ok_or_else(|| AgentError::UnknownSession(id.clone()))?;
            state.session.close(tick)?;
        }
        self.trace.push(
            tick,
            TraceKind::SessionClosed,
            format!("session={id} tick={}", tick.get()),
        );
        Ok(())
    }

    /// 只读查询：这个确切的审批是否已在某个会话的记录中？
    ///
    /// 它回答的是“这个许可是否曾被交给运行时”，而不是“本次调用是否可以继续” ——
    /// 过期、世界写入能力和一次性消耗仍由 [`Self::call_tool`] 强制执行。
    /// 与 [`Self::acl`] 和 [`Self::budget`] 一样，它接受 `&self` 且没有配套的 setter，
    /// 因此面向 agent 的调用方可以查看权限，却永远无法放宽它们（契约规则 5）。
    #[must_use]
    pub fn is_approval_registered(&self, id: &AgentSessionId, approval: &Approval) -> bool {
        self.sessions
            .get(id)
            .is_some_and(|state| state.approvals.is_granted(approval))
    }

    /// 让一次工具调用穿过每一道门禁。
    ///
    /// 返回一个 [`ToolOutcome`]：拒绝是值，每一次拒绝都恰好追加了一条
    /// `ToolDenied` 轨迹事件。门禁链及其顺序见模块文档。
    pub fn call_tool(
        &mut self,
        id: &AgentSessionId,
        request: ToolRequest<'_>,
        tick: Tick,
    ) -> ToolOutcome {
        let tool_name = shorten(request.tool, MAX_REPORTED_TOOL_NAME);

        // 1. 会话门禁
        match self.sessions.get(id) {
            None => {
                return self.deny(
                    tick,
                    id,
                    &tool_name,
                    DenyCode::AclDenied,
                    "session is not open",
                );
            }
            Some(state) if state.session.is_closed() => {
                return self.deny(
                    tick,
                    id,
                    &tool_name,
                    DenyCode::AclDenied,
                    "session is closed",
                );
            }
            Some(_) => {}
        }

        // 2. 未知工具
        let Some(spec) = self.tools.spec(request.tool) else {
            return self.deny(
                tick,
                id,
                &tool_name,
                DenyCode::UnknownTool,
                "tool is not registered",
            );
        };

        // 3. 大小门禁
        if request.input_json.len() > MAX_INPUT_TEXT_BYTES {
            let reason = format!(
                "input is {} bytes, over the {MAX_INPUT_TEXT_BYTES}-byte limit",
                request.input_json.len()
            );
            return self.deny(tick, id, &tool_name, DenyCode::UntrustedInput, reason);
        }

        // 4. 解析门禁
        let input: Value = match serde_json::from_str(request.input_json) {
            Ok(value) => value,
            Err(error) => {
                let reason = format!(
                    "input is not valid JSON: {}",
                    shorten(&error.to_string(), 96)
                );
                return self.deny(tick, id, &tool_name, DenyCode::SchemaInvalid, reason);
            }
        };

        // 5. 不可信输入门禁
        let untrusted_refusal = check_value(&input).err().map(|error| error.summary());
        if let Some(reason) = untrusted_refusal {
            return self.deny(tick, id, &tool_name, DenyCode::UntrustedInput, reason);
        }

        // 6. schema 门禁
        let schema_refusal = self
            .tools
            .schema(request.tool)
            .and_then(|schema| schema.validate(&input).err())
            .map(|violation| violation.summary());
        if let Some(reason) = schema_refusal {
            return self.deny(tick, id, &tool_name, DenyCode::SchemaInvalid, reason);
        }

        // 7. 预算门禁 —— 纯函数，因此拒绝不消耗任何东西（规则 3）
        let budget_refusal = self.sessions.get(id).and_then(|state| {
            state.budget.would_exceed(spec.writes_world).then(|| {
                format!(
                    "session budget exhausted: used {} of {} calls, {} of {} writes",
                    state.budget.used_calls,
                    state.budget.max_calls_per_session,
                    state.budget.used_writes,
                    state.budget.max_writes_per_session
                )
            })
        });
        if let Some(reason) = budget_refusal {
            return self.deny(tick, id, &tool_name, DenyCode::BudgetExceeded, reason);
        }

        // 8. ACL 门禁 —— 默认拒绝（规则 1）
        if !self.acl.allows_tool(spec.name) {
            return self.deny(
                tick,
                id,
                &tool_name,
                DenyCode::AclDenied,
                "tool is not in the ACL allow-list",
            );
        }

        // 9. 世界写入能力门禁
        if spec.writes_world && !self.acl.allows_world_writes() {
            return self.deny(
                tick,
                id,
                &tool_name,
                DenyCode::WorldWriteForbidden,
                "ACL does not grant world writes",
            );
        }

        // 10. 能力门禁（CAP-094/CAP-095）—— 每个请求无论获准还是被拒都会被审计。
        // 审计会在返回拒绝之前针对所有结果写入，因此一条拒绝不可能
        // 在产生它的那些请求未入记录的情况下被记录下来。
        let mut capability_refusal: Option<String> = None;
        for outcome in &self.capabilities.adjudicate(spec.name) {
            self.capability_audit.push(
                tick,
                id.as_str(),
                spec.name,
                outcome.capability(),
                outcome.verdict(),
            );
            if capability_refusal.is_none() && !outcome.verdict().is_granted() {
                let code = outcome
                    .verdict()
                    .code()
                    .map(|code| code.as_str())
                    .unwrap_or("unknown");
                capability_refusal =
                    Some(format!("capability={} code={code}", outcome.capability()));
            }
        }
        if let Some(reason) = capability_refusal {
            return self.deny(tick, id, &tool_name, DenyCode::AclDenied, reason);
        }

        // 11. 审批门禁（规则 2）
        let mut granted: Option<Approval> = None;
        if spec.needs_approval() {
            let Some(claimed) = request.approval else {
                return self.deny(
                    tick,
                    id,
                    &tool_name,
                    DenyCode::NotApproved,
                    "tool needs an approval and none was presented",
                );
            };
            if claimed.tool != spec.name {
                return self.deny(
                    tick,
                    id,
                    &tool_name,
                    DenyCode::NotApproved,
                    "presented approval names a different tool",
                );
            }
            let verdict = self
                .sessions
                .get_mut(id)
                .map(|state| state.approvals.verify(claimed, tick));
            match verdict {
                Some(ApprovalVerdict::Valid) => granted = Some(*claimed),
                Some(ApprovalVerdict::Expired) => {
                    self.trace.push(
                        tick,
                        TraceKind::ApprovalExpired,
                        format!(
                            "session={id} tool={} expires={} tick={}",
                            spec.name,
                            claimed.expires_at_tick.get(),
                            tick.get()
                        ),
                    );
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::NotApproved,
                        "approval expired",
                    );
                }
                Some(ApprovalVerdict::NotYetValid) => {
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::NotApproved,
                        "approval is not in effect yet",
                    );
                }
                Some(ApprovalVerdict::NotGranted) => {
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::NotApproved,
                        "approval was not granted through this runtime",
                    );
                }
                Some(ApprovalVerdict::AlreadyConsumed) => {
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::NotApproved,
                        "one-shot approval was already spent",
                    );
                }
                None => {
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::AclDenied,
                        "session is not open",
                    );
                }
            }
        }

        // 12. 提交：消耗预算，记录这次尝试，调用工具。
        if let Some(state) = self.sessions.get_mut(id) {
            state.budget.reserve(spec.writes_world);
        }
        // 只有存在已声明能力时，调用记录才会列出它们，因此一个未声明任何能力的
        // 工具的详情，与本门禁存在之前逐字节相同。
        let declared = self.capabilities.declared(spec.name);
        match declared {
            Some(set) if !set.is_empty() => self.trace.push(
                tick,
                TraceKind::ToolCalled,
                format!(
                    "session={id} tool={} caps={}",
                    spec.name,
                    set.entries()
                        .iter()
                        .map(|capability| capability.audit_name())
                        .collect::<Vec<_>>()
                        .join("|")
                ),
            ),
            _ => self.trace.push(
                tick,
                TraceKind::ToolCalled,
                format!("session={id} tool={}", spec.name),
            ),
        };
        let context = ToolContext::new(id, tick, granted.as_ref());
        let result = match self.tools.get(request.tool) {
            Some(tool) => tool.call(&input, &context),
            // 不可达：同一张表在门禁 2 已查过。以工具失败而非 panic 的形式上报，
            // 因为这里一旦发生不可达的 panic 会中止宿主。
            None => Err(ToolError::new(
                "unknown_tool",
                "tool disappeared from the registry",
            )),
        };
        match result {
            Ok(output) => {
                let appended = self.append_message(
                    id,
                    AgentRole::Tool,
                    output.text.clone(),
                    Some(ToolCall {
                        tool: spec.name.to_owned(),
                        input_json: request.input_json.to_owned(),
                    }),
                    tick,
                );
                match appended {
                    Ok(_) => ToolOutcome::Allowed { output },
                    Err(error) => ToolOutcome::Failed {
                        error: ToolError::new("transcript_failure", error.to_string()),
                    },
                }
            }
            Err(error) => ToolOutcome::Failed { error },
        }
    }

    /// 记录一次拒绝并返回它。
    ///
    /// 每一条拒绝路径都经过这里，这正是规则 6 之所以机械可保的原因：
    /// 不存在返回 [`ToolOutcome::Denied`] 而不追加 `ToolDenied` 事件的方式。
    fn deny(
        &mut self,
        tick: Tick,
        id: &AgentSessionId,
        tool: &str,
        code: DenyCode,
        reason: impl Into<String>,
    ) -> ToolOutcome {
        let reason = reason.into();
        self.trace.push(
            tick,
            TraceKind::ToolDenied,
            format!(
                "session={id} tool={tool} code={} reason={}",
                code.as_str(),
                reason
            ),
        );
        ToolOutcome::Denied { code, reason }
    }
}

impl fmt::Debug for AgentRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentRuntime")
            .field("allow_list", &self.acl.allowed_tools().collect::<Vec<_>>())
            .field("allow_world_writes", &self.acl.allows_world_writes())
            .field(
                "tools",
                &self.tools.specs().map(|spec| spec.name).collect::<Vec<_>>(),
            )
            .field("sessions", &self.sessions.len())
            .field("trace_events", &self.trace.len())
            .field("capability_tools", &self.capabilities.len())
            .field("capability_audit_events", &self.capability_audit.len())
            .finish()
    }
}

/// 在字符边界上把不可信文本裁剪到一行日志能容纳的长度。
fn shorten(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut cut = max;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}...", &text[..cut])
}

// `MAX_MESSAGE_BYTES` 为构建超长消息的测试而重新导出。
const _: usize = MAX_MESSAGE_BYTES;
