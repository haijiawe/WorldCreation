//! 供宿主驱动的待审批队列：提交、列出、批准、拒绝。
//!
//! # 为什么它与 [`crate::approval`] 并存
//!
//! [`crate::approval::ApprovalLedger`] 只回答一个问题——*这份确切的授权是否交接过？*——而且是
//! 在事后、针对派发路径来回答。它对「*正等待人工裁决*的请求」毫无概念：那里没有可列出的东西，
//! 没有可拒绝的东西，一次拒绝也不留下任何记录。
//!
//! 宿主需要的是另一半。`docs/08-security-capabilities.md` §6 要求有审批 UI，让操作者看到
//! 有哪些在等待并作出同意或否定；这样的 UI 无法建立在唯一结果只有「已授权」的台账上。因此
//! 本模块建模请求的生命周期，并把**拒绝提升为一等结果**，而非「授权缺失」：
//!
//! * 每个请求在等待期间都可见（[`ApprovalQueue::pending`]）；
//! * 批准与拒绝都记录进只追加的 [`ApprovalQueue::audit`]；
//! * 拒绝携带一个来自封闭词表的理由（[`DenialReason`]）——操作者一旦拒绝就必须说明原因，
//!   而该理由会保留在审计轨迹里。
//!
//! 队列是*状态*的权威，不是*权限*的权威。在这里批准一个请求本身并不放行一次调用：宿主仍须
//! 把产生的 [`Approval`] 交给 [`AgentRuntime::grant_approval`](crate::AgentRuntime::grant_approval)，
//! 那是唯一会写入台账的路径。把两者分开是有意为之——一个能直接写台账的审批 UI，会成为第二种
//! 未经审计的授权途径。
//!
//! # 无时钟、无 IO
//!
//! `agent-runtime` 是 `io_free` 的（见 `docs/dependency-rules.json`）：本模块从不读取时钟。
//! 每个时间戳都是调用方提供的 [`Tick`]，因此用相同参数重放会得到相同的队列。过期由
//! [`Approval::is_expired_at`] 判定，采用半开区间——过期时刻本身即视为已过期。
//!
//! # 有意设上限
//!
//! 无上限的队列是恶意 agent 能触发的内存泄漏，无上限的审计日志则是话痨 agent 能触发的磁盘
//! 泄漏。两者都有上限：
//!
//! * 最多 [`MAX_PENDING`] 个待处理请求——超出上限的提交返回 [`ApprovalQueueError::QueueFull`]；
//! * 每个请求的理由说明最多 [`MAX_NOTE_BYTES`] 字节——更长的说明返回
//!   [`ApprovalQueueError::TextTooLong`]；
//! * 最多 [`MAX_AUDIT`] 条审计记录——无法记录的提交返回
//!   [`ApprovalQueueError::AuditFull`]，且**不记录、不改变任何东西**。
//!
//! 审计上限按严格的方向执行：无法被审计的请求会被*拒绝*，绝不会被接受后又被悄悄从轨迹中丢弃。
//! 丢弃历史正是那种会在最关键的时刻让审计变得毫无价值的失效模式。

use core::fmt;

use world_domain::Tick;

use crate::approval::Approval;

/// 同一时间最多有多少个请求在等待裁决。
pub const MAX_PENDING: usize = 256;

/// 一个请求最多可携带多少字节的理由说明。
pub const MAX_NOTE_BYTES: usize = 512;

/// 队列最多保留多少条审计记录。
pub const MAX_AUDIT: usize = 1024;

/// 一个请求在其生命周期中所处的位置。
///
/// `Expired` 是由时钟而非某个裁决到达的终态：一个窗口在任何人处理之前就已关闭的请求，
/// 之后既不能被批准也不能被拒绝，因为批准它等于授予一个已经失效的权限。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ApprovalRequestState {
    /// 等待操作者。唯一可以由裁决改变的状态。
    Pending,
    /// 操作者已同意。
    Approved,
    /// 操作者已拒绝，并附一个 [`DenialReason`]。
    Denied,
    /// 在授权窗口关闭前无人处理。
    Expired,
}

impl ApprovalRequestState {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 4] = [Self::Pending, Self::Approved, Self::Denied, Self::Expired];

    /// 用于轨迹和宿主线格式的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
        }
    }

    /// 是否已不可再施加任何裁决。
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        !matches!(self, Self::Pending)
    }
}

impl fmt::Display for ApprovalRequestState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 操作者作出的裁决。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Decision {
    /// 放行该调用。宿主随后必须把该批准授予运行时。
    Approve,
    /// 拒绝该调用。必须给出理由——见 [`ApprovalQueue::decide`]。
    Deny,
}

impl Decision {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 2] = [Self::Approve, Self::Deny];

    /// 稳定的小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Deny => "deny",
        }
    }
}

/// 操作者拒绝某请求的原因。
///
/// 有意做成封闭集合：「它被拒绝了」不是一个操作者半年后还能据以行动的解释，而自由文本又无法被
/// 检索。六种理由覆盖了宿主实际能够区分的各种情形。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DenialReason {
    /// 操作者只是拒绝了这一次特定的调用。
    OperatorDeclined,
    /// 世界策略禁止该工具，无论由谁提出。
    PolicyForbidden,
    /// 请求索取了超出其范围的东西（另一个工具、另一个世界、更长的时长）。
    OutOfScope,
    /// 该调用会以操作者认为风险过高、不宜无人值守放行的方式写入。
    RiskTooHigh,
    /// 会话已花光这份批准原本会授权的预算。
    BudgetSpent,
    /// 请求所指的世界已不存在，或从未存在。
    StaleWorld,
}

impl DenialReason {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 6] = [
        Self::OperatorDeclined,
        Self::PolicyForbidden,
        Self::OutOfScope,
        Self::RiskTooHigh,
        Self::BudgetSpent,
        Self::StaleWorld,
    ];

    /// 稳定、适合日志的线格式代码。
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::OperatorDeclined => "approval_operator_declined",
            Self::PolicyForbidden => "approval_policy_forbidden",
            Self::OutOfScope => "approval_out_of_scope",
            Self::RiskTooHigh => "approval_risk_too_high",
            Self::BudgetSpent => "approval_budget_spent",
            Self::StaleWorld => "approval_stale_world",
        }
    }
}

impl fmt::Display for DenialReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

/// 对队列的某次操作被拒绝的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ApprovalQueueError {
    /// 没有请求携带该 id。
    NotFound,
    /// 该请求不在待处理状态：它已被裁决，或已过期。
    AlreadyDecided,
    /// 已有 [`MAX_PENDING`] 个请求在等待。
    QueueFull,
    /// 理由说明长于 [`MAX_NOTE_BYTES`]。
    TextTooLong,
    /// 尝试裁决时授权的窗口已经关闭。该请求现在是 [`ApprovalRequestState::Expired`]，
    /// 且永远不能再被批准。
    Expired,
    /// 记录该条目会使审计超出 [`MAX_AUDIT`]。未做任何改动。
    AuditFull,
    /// 给出了 [`Decision::Deny`] 却没有提供 [`DenialReason`]。
    MissingReason,
    /// 给了 [`Decision::Approve`] 一个 [`DenialReason`]，二者自相矛盾。
    UnexpectedReason,
}

impl ApprovalQueueError {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 8] = [
        Self::NotFound,
        Self::AlreadyDecided,
        Self::QueueFull,
        Self::TextTooLong,
        Self::Expired,
        Self::AuditFull,
        Self::MissingReason,
        Self::UnexpectedReason,
    ];

    /// 稳定、适合日志的线格式代码。
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotFound => "approval_queue_not_found",
            Self::AlreadyDecided => "approval_queue_already_decided",
            Self::QueueFull => "approval_queue_full",
            Self::TextTooLong => "approval_queue_text_too_long",
            Self::Expired => "approval_queue_expired",
            Self::AuditFull => "approval_queue_audit_full",
            Self::MissingReason => "approval_queue_missing_reason",
            Self::UnexpectedReason => "approval_queue_unexpected_reason",
        }
    }
}

impl fmt::Display for ApprovalQueueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for ApprovalQueueError {}

/// 一个正在等待（或已经得到）操作者答复的请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    id: u64,
    approval: Approval,
    requested_at: Tick,
    note: String,
    state: ApprovalRequestState,
    decided_at: Option<Tick>,
    denial: Option<DenialReason>,
}

impl ApprovalRequest {
    /// 队列分配的 id。请求在整个生命周期内保持稳定，且从不复用。
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// 正请操作者放行的这份授权。
    #[must_use]
    pub const fn approval(&self) -> &Approval {
        &self.approval
    }

    /// 请求到达的时间。
    #[must_use]
    pub const fn requested_at(&self) -> Tick {
        self.requested_at
    }

    /// 请求方的理由说明，上限为 [`MAX_NOTE_BYTES`]。
    #[must_use]
    pub fn note(&self) -> &str {
        &self.note
    }

    /// 请求在其生命周期中所处的位置。
    #[must_use]
    pub const fn state(&self) -> ApprovalRequestState {
        self.state
    }

    /// 被裁决的时间（若已裁决）。
    #[must_use]
    pub const fn decided_at(&self) -> Option<Tick> {
        self.decided_at
    }

    /// 被拒绝的原因（若被拒绝）。
    #[must_use]
    pub const fn denial(&self) -> Option<DenialReason> {
        self.denial
    }

    /// 该请求是否仍可被处理。
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        matches!(self.state, ApprovalRequestState::Pending)
    }
}

/// 一条审计记录所记录的事件类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AuditKind {
    /// 一个请求到达。
    Submitted,
    /// 操作者批准了它。
    Approved,
    /// 操作者拒绝了它，并附理由。
    Denied,
    /// 其窗口关闭时无人处理。
    Expired,
}

impl AuditKind {
    /// 稳定的小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Submitted => "submitted",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
        }
    }
}

/// 关于队列的一条追加事实。条目永不编辑或删除。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditEntry {
    id: u64,
    kind: AuditKind,
    at: Tick,
    denial: Option<DenialReason>,
}

impl AuditEntry {
    /// 该条目所涉及的请求。
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// 发生了什么。
    #[must_use]
    pub const fn kind(&self) -> AuditKind {
        self.kind
    }

    /// 何时发生的。
    #[must_use]
    pub const fn at(&self) -> Tick {
        self.at
    }

    /// 拒绝时的拒绝理由。对 [`AuditKind::Denied`] 恒为 `Some`，其余情况恒不为。
    #[must_use]
    pub const fn denial(&self) -> Option<DenialReason> {
        self.denial
    }
}

/// 队列本身：待处理请求、已裁决请求，以及两者的审计轨迹。
///
/// 请求在被裁决后仍会保留，好让 [`get`](Self::get) 能在操作者点击很久之后回答「请求 3 后来怎样了？」。
/// 因此最坏情况下该列表受 [`MAX_AUDIT`] 而非 [`MAX_PENDING`] 约束；UI 应当渲染的是
/// [`pending`](Self::pending)。
#[derive(Debug, Clone, Default)]
pub struct ApprovalQueue {
    next_id: u64,
    requests: Vec<ApprovalRequest>,
    audit: Vec<AuditEntry>,
}

impl ApprovalQueue {
    /// 空队列：没有待处理项，没有审计记录。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 提交一个请求供操作者裁决。
    ///
    /// 提交一个已处于待处理状态的授权是幂等的：返回已有的 id，而不是生成第二个请求，这样
    /// 反复重试的调用方无法用重复项淹没 UI。
    ///
    /// # 错误
    ///
    /// * 当 `note` 超过 [`MAX_NOTE_BYTES`] 时返回 [`ApprovalQueueError::TextTooLong`]；
    /// * 当已有 [`MAX_PENDING`] 个请求在等待时返回 [`ApprovalQueueError::QueueFull`]；
    /// * 当条目无法记录时返回 [`ApprovalQueueError::AuditFull`]。这种情况下不做任何改动——
    ///   无法被审计的请求不被接受。
    pub fn submit(
        &mut self,
        approval: Approval,
        requested_at: Tick,
        note: &str,
    ) -> Result<u64, ApprovalQueueError> {
        if note.len() > MAX_NOTE_BYTES {
            return Err(ApprovalQueueError::TextTooLong);
        }
        if let Some(existing) = self
            .requests
            .iter()
            .find(|request| request.is_pending() && request.approval == approval)
        {
            return Ok(existing.id);
        }
        if self.pending_count() >= MAX_PENDING {
            return Err(ApprovalQueueError::QueueFull);
        }
        // 只给*这一条*条目留空间还不够：被接受的请求之后必须仍然可裁决，而裁决它还会再写一条条目。
        // 若接纳一个其裁决永远无法被记录的请求，它就会永远停留在 `Pending`——在 UI 中显示为可操作，
        // 而每次点击都返回 `AuditFull`。因此这道守卫为每个等待中的请求保留一个位置，
        // 再为当前正在提交的请求的裁决额外保留一个。
        if self.audit.len() + self.pending_count() + 2 > MAX_AUDIT {
            return Err(ApprovalQueueError::AuditFull);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.requests.push(ApprovalRequest {
            id,
            approval,
            requested_at,
            note: note.to_owned(),
            state: ApprovalRequestState::Pending,
            decided_at: None,
            denial: None,
        });
        self.audit.push(AuditEntry {
            id,
            kind: AuditKind::Submitted,
            at: requested_at,
            denial: None,
        });
        Ok(id)
    }

    /// 所有仍在等待的请求，最旧的在前。
    #[must_use]
    pub fn pending(&self) -> Vec<&ApprovalRequest> {
        self.requests
            .iter()
            .filter(|request| request.is_pending())
            .collect()
    }

    /// 有多少个请求在等待。
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.requests.iter().filter(|r| r.is_pending()).count()
    }

    /// 按 id 查找请求，无论其状态如何。
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&ApprovalRequest> {
        self.requests.iter().find(|request| request.id == id)
    }

    /// 所有曾提交过的请求，最旧的在前。受 [`MAX_AUDIT`] 约束。
    #[must_use]
    pub fn requests(&self) -> &[ApprovalRequest] {
        &self.requests
    }

    /// 只追加的审计轨迹。
    #[must_use]
    pub fn audit(&self) -> &[AuditEntry] {
        &self.audit
    }

    /// 有多少个请求曾提交过。
    #[must_use]
    pub fn len(&self) -> usize {
        self.requests.len()
    }

    /// 是否从未提交过任何请求。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.requests.is_empty()
    }

    /// 批准一个待处理请求。
    ///
    /// # 错误
    ///
    /// id 未知时返回 [`ApprovalQueueError::NotFound`]，请求已处于终态时返回
    /// [`AlreadyDecided`](ApprovalQueueError::AlreadyDecided)，窗口已关闭时返回
    /// [`Expired`](ApprovalQueueError::Expired)——此时请求被标记为过期，且该拒绝会被审计。
    pub fn approve(&mut self, id: u64, at: Tick) -> Result<(), ApprovalQueueError> {
        self.decide(id, Decision::Approve, at, None)
    }

    /// 拒绝一个待处理请求。理由为必填，并会保留在审计轨迹中。
    ///
    /// # 错误
    ///
    /// 同 [`approve`](Self::approve)，另外若 `reason` 为 [`None`] 则返回
    /// [`ApprovalQueueError::MissingReason`]。
    pub fn deny(
        &mut self,
        id: u64,
        at: Tick,
        reason: DenialReason,
    ) -> Result<(), ApprovalQueueError> {
        self.decide(id, Decision::Deny, at, Some(reason))
    }

    /// 施加一个操作者裁决。
    ///
    /// `reason` 必须与 [`Decision::Deny`] 一同给出，且对 [`Decision::Approve`] 必须缺省；
    /// 不匹配时会被拒绝而非被悄悄纠正，因为猜测会在审计轨迹中替操作者说话。
    ///
    /// # 错误
    ///
    /// 见 [`approve`](Self::approve) 与 [`deny`](Self::deny)。
    pub fn decide(
        &mut self,
        id: u64,
        decision: Decision,
        at: Tick,
        reason: Option<DenialReason>,
    ) -> Result<(), ApprovalQueueError> {
        // 优先级：先检查请求的身份与生命周期，再检查调用的形态。一个第二次请求拒绝 9 号请求的
        // 调用方应当得知「已裁决」，而不是「你忘了理由」——理由只对一个能够被施加的裁决才有意义，
        // 先报告形态问题会掩盖「什么都无法改变」这一事实。
        let position = self
            .requests
            .iter()
            .position(|request| request.id == id)
            .ok_or(ApprovalQueueError::NotFound)?;

        if self.requests[position].state.is_terminal() {
            return Err(ApprovalQueueError::AlreadyDecided);
        }

        match (decision, reason) {
            (Decision::Deny, None) => return Err(ApprovalQueueError::MissingReason),
            (Decision::Approve, Some(_)) => return Err(ApprovalQueueError::UnexpectedReason),
            _ => {}
        }

        if self.requests[position].approval.is_expired_at(at) {
            if self.audit.len() >= MAX_AUDIT {
                return Err(ApprovalQueueError::AuditFull);
            }
            self.requests[position].state = ApprovalRequestState::Expired;
            self.requests[position].decided_at = Some(at);
            self.audit.push(AuditEntry {
                id,
                kind: AuditKind::Expired,
                at,
                denial: None,
            });
            return Err(ApprovalQueueError::Expired);
        }

        if self.audit.len() >= MAX_AUDIT {
            return Err(ApprovalQueueError::AuditFull);
        }

        let (state, kind) = match decision {
            Decision::Approve => (ApprovalRequestState::Approved, AuditKind::Approved),
            Decision::Deny => (ApprovalRequestState::Denied, AuditKind::Denied),
        };
        self.requests[position].state = state;
        self.requests[position].decided_at = Some(at);
        self.requests[position].denial = reason;
        self.audit.push(AuditEntry {
            id,
            kind,
            at,
            denial: reason,
        });
        Ok(())
    }

    /// 把所有在 `at` 时刻窗口已关闭的待处理请求标记为过期，并返回标记的数量。
    ///
    /// 这是宿主在其 tick 循环中执行的清扫；没有它，一个无人点击的请求会永远留在
    /// [`pending`](Self::pending) 中，并在 UI 里显示为仍可操作。
    ///
    /// # 错误
    ///
    /// 当这些过期无法全部被记录时返回 [`ApprovalQueueError::AuditFull`]。此时**不标记任何东西**——
    /// 队列保持原样，而不是在没有轨迹的情况下部分过期。
    pub fn expire_due(&mut self, at: Tick) -> Result<usize, ApprovalQueueError> {
        let due: Vec<u64> = self
            .requests
            .iter()
            .filter(|request| request.is_pending() && request.approval.is_expired_at(at))
            .map(|request| request.id)
            .collect();
        if due.is_empty() {
            return Ok(0);
        }
        if self.audit.len() + due.len() > MAX_AUDIT {
            return Err(ApprovalQueueError::AuditFull);
        }
        for id in &due {
            if let Some(request) = self.requests.iter_mut().find(|r| r.id == *id) {
                request.state = ApprovalRequestState::Expired;
                request.decided_at = Some(at);
            }
            self.audit.push(AuditEntry {
                id: *id,
                kind: AuditKind::Expired,
                at,
                denial: None,
            });
        }
        Ok(due.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::approval::ApprovalScope;

    fn approval(granted: u64, expires: u64) -> Approval {
        Approval::new(
            "spawn_entity",
            Tick::new(granted),
            Tick::new(expires),
            ApprovalScope::OneShot,
        )
        .expect("valid window")
    }

    fn queued() -> (ApprovalQueue, u64) {
        let mut queue = ApprovalQueue::new();
        let id = queue
            .submit(approval(1, 10), Tick::new(1), "please")
            .expect("room");
        (queue, id)
    }

    #[test]
    fn a_fresh_queue_is_empty_and_has_nothing_pending() {
        let queue = ApprovalQueue::new();
        assert!(queue.is_empty());
        assert_eq!(queue.len(), 0);
        assert_eq!(queue.pending_count(), 0);
        assert!(queue.pending().is_empty());
        assert!(queue.audit().is_empty());
    }

    #[test]
    fn submitting_records_a_pending_request_and_an_audit_entry() {
        let (queue, id) = queued();
        assert_eq!(id, 0);
        let request = queue.get(id).expect("submitted");
        assert_eq!(request.state(), ApprovalRequestState::Pending);
        assert!(request.is_pending());
        assert_eq!(request.note(), "please");
        assert_eq!(request.requested_at(), Tick::new(1));
        assert_eq!(request.decided_at(), None);
        assert_eq!(request.denial(), None);
        assert_eq!(queue.audit().len(), 1);
        assert_eq!(queue.audit()[0].kind(), AuditKind::Submitted);
        assert_eq!(queue.pending_count(), 1);
    }

    #[test]
    fn ids_are_never_reused_even_after_a_request_is_decided() {
        let (mut queue, first) = queued();
        queue.approve(first, Tick::new(2)).expect("pending");
        let second = queue
            .submit(approval(2, 20), Tick::new(2), "again")
            .expect("room");
        assert_ne!(first, second);
        assert_eq!(second, 1);
    }

    #[test]
    fn submitting_the_same_pending_approval_twice_returns_the_same_id() {
        let (mut queue, first) = queued();
        let again = queue
            .submit(approval(1, 10), Tick::new(1), "duplicate")
            .expect("idempotent");
        assert_eq!(again, first, "a retry must not create a second request");
        assert_eq!(queue.pending_count(), 1);
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.audit().len(), 1, "the retry is not a second event");
    }

    #[test]
    fn approving_moves_the_request_to_approved_and_audits_it() {
        let (mut queue, id) = queued();
        queue.approve(id, Tick::new(2)).expect("pending");
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Approved);
        assert_eq!(request.decided_at(), Some(Tick::new(2)));
        assert_eq!(request.denial(), None);
        assert!(queue.pending().is_empty());
        assert_eq!(queue.audit().len(), 2);
        assert_eq!(queue.audit()[1].kind(), AuditKind::Approved);
        assert_eq!(queue.audit()[1].denial(), None);
    }

    #[test]
    fn denying_recorded_with_a_reason_so_the_refusal_survives() {
        let (mut queue, id) = queued();
        queue
            .deny(id, Tick::new(3), DenialReason::RiskTooHigh)
            .expect("pending");
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Denied);
        assert_eq!(request.denial(), Some(DenialReason::RiskTooHigh));
        assert_eq!(request.decided_at(), Some(Tick::new(3)));
        let last = *queue.audit().last().expect("audited");
        assert_eq!(last.kind(), AuditKind::Denied);
        assert_eq!(last.denial(), Some(DenialReason::RiskTooHigh));
        assert!(queue.pending().is_empty());
    }

    #[test]
    fn a_denial_without_a_reason_is_refused_and_leaves_the_request_pending() {
        let (mut queue, id) = queued();
        let error = queue
            .decide(id, Decision::Deny, Tick::new(3), None)
            .expect_err("a denial must say why");
        assert_eq!(error, ApprovalQueueError::MissingReason);
        assert_eq!(
            queue.get(id).expect("known").state(),
            ApprovalRequestState::Pending,
            "a refused call must not move the request"
        );
        assert_eq!(queue.audit().len(), 1);
    }

    #[test]
    fn an_approval_that_carries_a_denial_reason_is_refused_as_contradictory() {
        let (mut queue, id) = queued();
        let error = queue
            .decide(
                id,
                Decision::Approve,
                Tick::new(3),
                Some(DenialReason::OperatorDeclined),
            )
            .expect_err("approval and denial cannot both be true");
        assert_eq!(error, ApprovalQueueError::UnexpectedReason);
        assert_eq!(
            queue.get(id).expect("known").state(),
            ApprovalRequestState::Pending
        );
    }

    #[test]
    fn deciding_twice_is_refused_and_the_first_decision_stands() {
        let (mut queue, id) = queued();
        queue.approve(id, Tick::new(2)).expect("pending");
        let error = queue
            .deny(id, Tick::new(3), DenialReason::OperatorDeclined)
            .expect_err("already decided");
        assert_eq!(error, ApprovalQueueError::AlreadyDecided);
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Approved);
        assert_eq!(request.decided_at(), Some(Tick::new(2)));
        assert_eq!(request.denial(), None);
        assert_eq!(queue.audit().len(), 2, "the refused denial left no trace");
    }

    #[test]
    fn an_expired_window_cannot_be_approved_and_becomes_expired() {
        let (mut queue, id) = queued();
        let error = queue
            .approve(id, Tick::new(10))
            .expect_err("the expiry tick itself is expired");
        assert_eq!(error, ApprovalQueueError::Expired);
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Expired);
        assert_eq!(request.decided_at(), Some(Tick::new(10)));
        assert_eq!(
            queue.audit().last().expect("audited").kind(),
            AuditKind::Expired
        );
        let again = queue
            .approve(id, Tick::new(11))
            .expect_err("expired is terminal");
        assert_eq!(again, ApprovalQueueError::AlreadyDecided);
    }

    #[test]
    fn the_approval_window_is_half_open_so_the_last_valid_tick_still_works() {
        let (mut queue, id) = queued();
        queue
            .approve(id, Tick::new(9))
            .expect("tick 9 < expires 10");
        assert_eq!(
            queue.get(id).expect("known").state(),
            ApprovalRequestState::Approved
        );
    }

    #[test]
    fn an_unknown_id_is_not_found() {
        let (mut queue, _id) = queued();
        assert_eq!(
            queue
                .approve(99, Tick::new(2))
                .expect_err("no such request"),
            ApprovalQueueError::NotFound
        );
        assert_eq!(
            queue
                .deny(99, Tick::new(2), DenialReason::StaleWorld)
                .expect_err("no such request"),
            ApprovalQueueError::NotFound
        );
    }

    #[test]
    fn an_over_long_note_is_refused() {
        let mut queue = ApprovalQueue::new();
        let note = "x".repeat(MAX_NOTE_BYTES + 1);
        let error = queue
            .submit(approval(1, 10), Tick::new(1), &note)
            .expect_err("too long");
        assert_eq!(error, ApprovalQueueError::TextTooLong);
        assert!(queue.is_empty());
        let exact = "x".repeat(MAX_NOTE_BYTES);
        queue
            .submit(approval(1, 10), Tick::new(1), &exact)
            .expect("the cap itself is allowed");
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn the_pending_queue_is_capped() {
        let mut queue = ApprovalQueue::new();
        for index in 0..MAX_PENDING {
            let granted = u64::try_from(index).expect("small");
            queue
                .submit(approval(granted, granted + 100), Tick::new(granted), "")
                .expect("room");
        }
        assert_eq!(queue.pending_count(), MAX_PENDING);
        let error = queue
            .submit(approval(9_000, 9_100), Tick::new(9_000), "")
            .expect_err("full");
        assert_eq!(error, ApprovalQueueError::QueueFull);
        assert_eq!(
            queue.pending_count(),
            MAX_PENDING,
            "the refusal added nothing"
        );
    }

    #[test]
    fn a_decided_request_frees_a_pending_slot() {
        let mut queue = ApprovalQueue::new();
        for index in 0..MAX_PENDING {
            let granted = u64::try_from(index).expect("small");
            queue
                .submit(approval(granted, granted + 100), Tick::new(granted), "")
                .expect("room");
        }
        queue.approve(0, Tick::new(0)).expect("pending");
        assert_eq!(queue.pending_count(), MAX_PENDING - 1);
        queue
            .submit(approval(9_000, 9_100), Tick::new(1), "")
            .expect("a decided request frees its slot");
    }

    #[test]
    fn the_audit_cap_refuses_rather_than_dropping_history() {
        let mut queue = ApprovalQueue::new();
        // 通过成对地提交与裁决，把审计填到只差上限一条。
        for index in 0..(MAX_AUDIT / 2) {
            let granted = u64::try_from(index).expect("small");
            let id = queue
                .submit(approval(granted, granted + 100_000), Tick::new(granted), "")
                .expect("room");
            queue.approve(id, Tick::new(granted)).expect("pending");
        }
        assert_eq!(queue.audit().len(), MAX_AUDIT);
        assert_eq!(queue.len(), MAX_AUDIT / 2, "no request was dropped");
        let error = queue
            .submit(approval(9_000, 9_100), Tick::new(9_000), "")
            .expect_err("the audit cannot grow");
        assert_eq!(error, ApprovalQueueError::AuditFull);
        assert_eq!(queue.audit().len(), MAX_AUDIT, "history is untouched");
        assert_eq!(queue.len(), MAX_AUDIT / 2);
    }

    /// `submit` 为裁决预留空间而不只为自身预留的原因。
    ///
    /// 若它接纳了一个其裁决永远无法被审计的请求，该请求就会永远留在 `pending()` 中：UI 会不断
    /// 提供它，而每次点击都会返回 `AuditFull`。一个永远无法被裁决的请求比一次被拒绝的提交更糟，
    /// 因此队列拒绝创建这样的请求。
    #[test]
    fn a_request_that_is_admitted_can_always_be_decided() {
        let mut queue = ApprovalQueue::new();
        // 恰好留下守卫所预留的空间：一次提交加一次裁决。
        let rounds = (MAX_AUDIT - 2) / 2;
        for index in 0..rounds {
            let granted = u64::try_from(index).expect("small");
            let id = queue
                .submit(approval(granted, granted + 100_000), Tick::new(granted), "")
                .expect("room");
            queue.approve(id, Tick::new(granted)).expect("pending");
        }
        assert_eq!(queue.audit().len(), rounds * 2);

        let last = queue
            .submit(approval(9_000, 9_100), Tick::new(9_000), "")
            .expect("the guard keeps room for exactly this pair");
        assert_eq!(
            queue.submit(approval(9_200, 9_300), Tick::new(9_200), ""),
            Err(ApprovalQueueError::AuditFull),
            "a second pending request would push its own decision out of the log"
        );
        queue
            .approve(last, Tick::new(9_050))
            .expect("an admitted request is always decidable");
        assert_eq!(queue.audit().len(), MAX_AUDIT, "the log is now full");
        assert_eq!(queue.pending_count(), 0, "nothing is left stranded");
    }

    #[test]
    fn expire_due_sweeps_only_the_pending_requests_whose_window_closed() {
        let mut queue = ApprovalQueue::new();
        let short = queue
            .submit(approval(1, 5), Tick::new(1), "short")
            .expect("room");
        let long = queue
            .submit(approval(1, 50), Tick::new(1), "long")
            .expect("room");
        assert_eq!(queue.expire_due(Tick::new(5)).expect("room"), 1);
        assert_eq!(
            queue.get(short).expect("known").state(),
            ApprovalRequestState::Expired
        );
        assert_eq!(
            queue.get(long).expect("known").state(),
            ApprovalRequestState::Pending
        );
        assert_eq!(queue.pending_count(), 1);
        assert_eq!(queue.expire_due(Tick::new(6)).expect("room"), 0);
    }

    #[test]
    fn expire_due_never_touches_a_decided_request() {
        let (mut queue, id) = queued();
        queue
            .deny(id, Tick::new(2), DenialReason::PolicyForbidden)
            .expect("pending");
        assert_eq!(queue.expire_due(Tick::new(50)).expect("room"), 0);
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Denied);
        assert_eq!(request.denial(), Some(DenialReason::PolicyForbidden));
    }

    #[test]
    fn every_denial_reason_has_a_distinct_non_empty_code() {
        let mut seen: Vec<&'static str> = DenialReason::ALL.iter().map(|r| r.code()).collect();
        assert_eq!(seen.len(), 6);
        seen.sort_unstable();
        let before = seen.len();
        seen.dedup();
        assert_eq!(seen.len(), before, "two reasons share a wire code");
        assert!(seen.iter().all(|code| !code.is_empty()));
    }

    #[test]
    fn every_queue_error_has_a_distinct_non_empty_code() {
        let mut seen: Vec<&'static str> =
            ApprovalQueueError::ALL.iter().map(|e| e.code()).collect();
        assert_eq!(seen.len(), 8);
        seen.sort_unstable();
        let before = seen.len();
        seen.dedup();
        assert_eq!(seen.len(), before, "two errors share a wire code");
        assert!(seen.iter().all(|code| !code.is_empty()));
    }

    #[test]
    fn every_request_state_is_reachable_and_only_pending_is_not_terminal() {
        let (mut queue, approved) = queued();
        queue.approve(approved, Tick::new(2)).expect("pending");
        let denied = queue
            .submit(approval(2, 20), Tick::new(2), "")
            .expect("room");
        queue
            .deny(denied, Tick::new(3), DenialReason::OperatorDeclined)
            .expect("pending");
        let expired = queue
            .submit(approval(3, 30), Tick::new(3), "")
            .expect("room");
        let still_pending = queue
            .submit(approval(4, 400), Tick::new(4), "")
            .expect("room");
        queue.expire_due(Tick::new(30)).expect("room");
        let states: Vec<ApprovalRequestState> = [approved, denied, expired, still_pending]
            .iter()
            .map(|id| queue.get(*id).expect("known").state())
            .collect();
        assert_eq!(
            states,
            vec![
                ApprovalRequestState::Approved,
                ApprovalRequestState::Denied,
                ApprovalRequestState::Expired,
                ApprovalRequestState::Pending,
            ]
        );
        assert!(!ApprovalRequestState::Pending.is_terminal());
        for state in ApprovalRequestState::ALL {
            if state != ApprovalRequestState::Pending {
                assert!(state.is_terminal(), "{state} must be terminal");
            }
        }
    }
}
