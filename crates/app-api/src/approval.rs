//! The narrow interface between the approval queue and the product.
//!
//! # Why this module exists
//!
//! `agent-runtime` had no caller: it was a fully tested library that nothing in the product
//! path depended on, so every capability inside it (tool registry, ACL, budget, capability
//! audit, MCP, scenes, chronicles, group chat) was unreachable by construction. `docs/09`
//! OPEN-22 decides how that changes: **`app-api` depends on `agent-runtime` and exposes a
//! narrow interface; the UI never drives the runtime directly.** This module is that
//! interface for the one part that a human operator touches: the approval queue.
//!
//! # The invariant this module exists to keep
//!
//! **A queue decision is not a grant.** `ApprovalService::decide` records that an operator
//! answered a request; it does *not* push the resulting [`Approval`] into any
//! [`agent_runtime::AgentRuntime`]. Granting stays an explicit, separate call the caller makes
//! with its own runtime handle ([`AgentRuntime::grant_approval`]), which is what keeps "the
//! approval UI wrote straight into the ledger" from becoming a second authorisation path with
//! no audit trail. The integration tests prove it: after an approve through this service, the
//! runtime reports the approval as *not* registered until the caller hands it over.
//!
//! # Why a tool table instead of a `String`
//!
//! [`Approval::tool`] is a `&'static str` in the frozen `agent-runtime` API, and deliberately
//! so: a tool cannot rename itself into a permission it was not granted. An approval built
//! from a request that arrived over IPC therefore has to be resolved against a compile-time
//! table ([`APPROVAL_TOOL_NAMES`]), and a name outside it is refused rather than silently
//! mapped to something else. When a later slice registers a tool, its name is added here in
//! the same change — the compiler keeps the two lists honest.
//!
//! # Error codes
//!
//! `ErrorCode` is a frozen closed set of ten variants (a twin list lives in
//! `packages/contracts`), so this module adds no variant. Every new failure carries
//! [`crate::ErrorCode::InvalidArgument`] plus a stable `details.reason`, using the
//! `agent-runtime` wire codes verbatim where one already exists. The one exception is
//! [`ApprovalQueueError::QueueFull`], which is a genuine "the queue is momentarily full, ask
//! again" condition and therefore reports [`crate::ErrorCode::Backpressure`] so the UI knows a
//! retry is the documented remedy.
//!
//! # Not delivered in this slice
//!
//! No persistence (the queue is in memory, like the runtime's own ledger), no IPC command on
//! the host, no UI panel, and no wiring of the queue's answers into a live model turn. Those
//! are the next slice; this one makes the queue *reachable* and proves the invariant.

use agent_runtime::{
    Approval, ApprovalDecision, ApprovalQueue, ApprovalQueueError, ApprovalRequestState,
    ApprovalScope, DenialReason,
};
use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::error::{ApiError, ErrorCode};

/// The `limit` an approval listing gets when the request omits one.
pub const DEFAULT_APPROVAL_LIMIT: u32 = 200;

/// The largest page an approval listing will return. Larger requests are clamped, not refused:
/// a reader asking for more rows than the cap wants as many as it can get.
pub const MAX_APPROVAL_LIMIT: u32 = 1000;

/// Stable `details.reason` for a tool name outside [`APPROVAL_TOOL_NAMES`].
pub const REASON_UNKNOWN_TOOL: &str = "unknown-tool";

/// Stable `details.reason` for a scope outside [`ApprovalScope`]'s two wire names.
pub const REASON_UNKNOWN_SCOPE: &str = "unknown-scope";

/// Stable `details.reason` for a request whose window is already empty.
pub const REASON_EMPTY_WINDOW: &str = "empty-window";

/// Stable `details.reason` for a decision word outside `approve`/`deny`.
pub const REASON_UNKNOWN_DECISION: &str = "unknown-decision";

/// Stable `details.reason` for a denial whose reason code is outside [`DenialReason`].
pub const REASON_UNKNOWN_DENIAL_REASON: &str = "unknown-denial-reason";

/// The tool names an operator may be asked to approve.
///
/// Frozen at compile time because [`Approval::tool`] is a `&'static str`. Every name here is
/// a tool `agent-runtime` can carry (`ToolRegistry` registers by the same name), so an
/// approval for a name outside this list could not be honoured even if it were recorded.
///
/// The list starts with the tools this workspace declares today: `echo` and `spawn_entity`
/// (the read-only and world-writing reference tools in `crates/agent-runtime/src/tool.rs`),
/// `content_generation` / `continuity_check` / `research_assistant` / `frontend_tools` (the
/// content skills), and `fetch_url` (the network tool the capability audit pins). Adding a
/// tool means adding it here and to the registry in the same change.
pub const APPROVAL_TOOL_NAMES: [&str; 7] = [
    "echo",
    "spawn_entity",
    "content_generation",
    "continuity_check",
    "research_assistant",
    "frontend_tools",
    "fetch_url",
];

/// One operator request as it arrives over the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalSubmitRequest {
    /// The tool the approval would cover; must be in [`APPROVAL_TOOL_NAMES`].
    pub tool: String,
    /// The tick the approval takes effect at.
    pub granted_at: u64,
    /// The tick the approval stops being valid at (`at >= this` is expired).
    pub expires_at: u64,
    /// `one_shot` or `repeating`.
    pub scope: String,
    /// What the operator is being asked, for the prompt. Bounded by the queue.
    pub note: String,
}

/// One operator decision as it arrives over the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalDecideRequest {
    /// The queue id returned by [`ApprovalService::submit`].
    pub id: u64,
    /// `approve` or `deny`.
    pub decision: String,
    /// The tick the decision is made at.
    pub at: u64,
    /// The denial reason's wire code; required for `deny`, refused for `approve`.
    pub reason: Option<String>,
}

/// One request as the UI renders it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequestDto {
    /// The queue id.
    pub id: u64,
    /// The tool the approval covers.
    pub tool: String,
    /// `one_shot` or `repeating`.
    pub scope: String,
    /// The tick the approval was asked for.
    pub granted_at: u64,
    /// The tick it stops being valid at.
    pub expires_at: u64,
    /// `pending` / `approved` / `denied` / `expired`.
    pub state: String,
    /// When it was decided, if it was.
    pub decided_at: Option<u64>,
    /// The denial's wire code, if it was denied.
    pub denial: Option<String>,
    /// The operator's note.
    pub note: String,
}

/// A page of the queue, plus the totals the page does not move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalBatch {
    /// At most the effective `limit` requests, in id order.
    pub rows: Vec<ApprovalRequestDto>,
    /// Every request in the queue, decided or not. Does not move with `limit`.
    pub total: usize,
    /// How many of them still wait for an answer.
    pub pending: usize,
    /// How many audit entries exist. `/audit` is the reason a full log refuses new work.
    pub audit_total: usize,
    /// Whether `rows` is shorter than `total`.
    pub truncated: bool,
}

/// The answer to a submit or a decide: what changed, and the totals after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalDecisionDto {
    /// The queue id, unchanged by decisions and idempotent resubmissions.
    pub id: u64,
    /// The request's state after the call.
    pub state: String,
    /// The denial's wire code when `state == "denied"`.
    pub denial: Option<String>,
    /// Requests in the queue after the call.
    pub total: usize,
    /// Requests still pending after the call.
    pub pending: usize,
    /// Audit entries after the call.
    pub audit_total: usize,
    /// Entries this call expired, for [`ApprovalService::expire_due`]; zero otherwise.
    pub expired: usize,
}

/// The effective page size for a request: default when omitted, cap when zero or too large.
#[must_use]
pub fn approval_limit(limit: Option<u32>) -> u32 {
    match limit {
        None | Some(0) => DEFAULT_APPROVAL_LIMIT,
        Some(requested) => requested.min(MAX_APPROVAL_LIMIT),
    }
}

/// Resolve a wire tool name against the frozen table.
///
/// Returns `None` for a name outside it: an approval for an unknown tool cannot be built
/// because [`Approval::tool`] is `&'static str`, and inventing a `'static` string from runtime
/// text is exactly the kind of widening this crate refuses to do.
#[must_use]
pub fn static_tool_name(name: &str) -> Option<&'static str> {
    APPROVAL_TOOL_NAMES
        .iter()
        .find(|candidate| **candidate == name)
        .copied()
}

/// The scope a wire word names.
///
/// Matched by hand rather than through an `ALL` table because `ApprovalScope` has none: the
/// frozen `agent-runtime` API exposes the two variants and their wire names, nothing else.
/// The exhaustive `match` is what makes adding a third scope a compile error here.
#[must_use]
pub fn parse_scope(scope: &str) -> Option<ApprovalScope> {
    match scope {
        "one_shot" => Some(ApprovalScope::OneShot),
        "repeating" => Some(ApprovalScope::Repeating),
        _ => None,
    }
}

/// The denial reason a wire code names.
#[must_use]
pub fn denial_from_code(code: &str) -> Option<DenialReason> {
    DenialReason::ALL
        .iter()
        .find(|candidate| candidate.code() == code)
        .copied()
}

/// The decision a wire word names.
#[must_use]
pub fn decision_from_wire(word: &str) -> Option<ApprovalDecision> {
    ApprovalDecision::ALL
        .iter()
        .find(|candidate| candidate.as_str() == word)
        .copied()
}

/// Render one request.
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

/// Map a queue failure onto the frozen error surface.
///
/// `QueueFull` is the one retryable case; everything else is the caller's mistake and keeps
/// `INVALID_ARGUMENT` with the queue's own wire code as `details.reason`, so a UI can branch
/// on a stable string instead of on a message.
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

/// An invalid argument with a frozen reason.
fn invalid(reason: &str, detail: impl AsRef<str>, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(format!("{}: {}", detail.as_ref(), reason), correlation_id)
        .with_details(serde_json::json!({ "reason": reason }))
}

/// The product-side owner of the approval queue.
///
/// Holds the queue and nothing else. It never holds a runtime, an ledger or a tool, which is
/// what makes [`Self::decide`] unable to grant anything by construction rather than by
/// discipline.
pub struct ApprovalService {
    queue: ApprovalQueue,
}

impl ApprovalService {
    /// An empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self {
            queue: ApprovalQueue::new(),
        }
    }

    /// The queue behind the service, for diagnostics that need its raw shape.
    #[must_use]
    pub fn queue(&self) -> &ApprovalQueue {
        &self.queue
    }

    /// Submit a request for an operator to answer.
    ///
    /// # Errors
    ///
    /// * [`crate::ErrorCode::InvalidArgument`] with `details.reason = "unknown-tool"` for a
    ///   tool outside [`APPROVAL_TOOL_NAMES`];
    /// * the same with `"unknown-scope"` / `"empty-window"`;
    /// * the queue's own wire code for a note that is too long, an audit log that is full, or
    ///   a request that is already decided;
    /// * [`crate::ErrorCode::Backpressure`] with `"approval_queue_full"` when `MAX_PENDING`
    ///   requests already wait — that one is worth retrying.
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

    /// One page of the queue, in id order.
    ///
    /// `total` and `pending` are the real counts, so a page never hides how much waits.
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

    /// Answer one request.
    ///
    /// **This does not grant anything.** The returned [`ApprovalDecisionDto`] records the
    /// operator's answer; pushing the [`Approval`] into a runtime is a separate
    /// [`agent_runtime::AgentRuntime::grant_approval`] call that the caller makes with its own
    /// handle.
    ///
    /// # Errors
    ///
    /// * `"unknown-decision"` for a word outside `approve`/`deny`;
    /// * `"unknown-denial-reason"` for a reason code outside [`DenialReason`];
    /// * the queue's wire codes for an unknown id, an already decided request, a missing
    ///   reason on a denial, a reason on an approval, an expired request or a full log.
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

    /// Expire every request whose window has closed at `at`.
    ///
    /// # Errors
    ///
    /// The queue's `AuditFull` wire code when the batch of expiries would not fit: the queue
    /// records all of them or none, so a partial expiry cannot leave the log lying.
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

    /// The approval a decided request would grant, if it was approved.
    ///
    /// The caller hands this to [`agent_runtime::AgentRuntime::grant_approval`]. It exists as
    /// an explicit second step on purpose: granting is the caller's act, not this service's.
    #[must_use]
    pub fn granted_approval(&self, id: u64) -> Option<Approval> {
        self.queue
            .get(id)
            .filter(|request| request.state() == ApprovalRequestState::Approved)
            .map(|request| *request.approval())
    }

    /// One request by id.
    #[must_use]
    pub fn request(&self, id: u64) -> Option<ApprovalRequestDto> {
        self.queue.get(id).map(request_dto)
    }

    /// The totals after a call, plus what the call expired.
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
        // The two wire names must stay exactly what `as_str` prints, or an approval built
        // from a JSON request would parse here and print differently on the way out.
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
        // `spawn_entity` is the reference tool that writes the world; if it ever disappeared
        // from the table the approval flow would only be able to cover read-only tools.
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
        // Two submissions of the *same* approval (same tool, window and scope) are one
        // request: a retrying caller must not be able to stack up duplicates in the UI.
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
            // A distinct window per request, because an identical one is idempotent by design
            // (see the test above) and would collapse five submissions into one request.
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
