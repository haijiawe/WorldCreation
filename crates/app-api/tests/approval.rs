//! The approval queue reaches the product, and a decision still is not a grant (JOB-0039).
//!
//! `agent-runtime` was a fully tested library that no product path depended on. `docs/09`
//! OPEN-22 decides how that changes: `app-api` depends on it and exposes a narrow interface.
//! This file covers that interface, and the one property that would be dangerous to get wrong:
//!
//! | property | test |
//! |---|---|
//! | an approval is *not* on record until the caller grants it — the queue decides, the caller grants | [`a_queue_decision_never_grants_anything_by_itself`] |
//! | after the caller grants the very same approval, the world write is permitted | [`a_granted_approval_lets_the_world_write_through`] |
//! | a denial is recorded as a denial, never as an approval | [`a_refusal_is_recorded_as_a_refusal`] |
//! | a full audit log refuses new work rather than dropping history | [`a_full_audit_log_refuses_new_work`] |
//! | every refusal carries a stable `details.reason` and no new `ErrorCode` variant | [`every_refusal_keeps_the_frozen_error_surface`] |
//! | the queue page never hides how much waits | [`the_batch_never_hides_how_much_waits`] |
//!
//! The runtime here is a real [`agent_runtime::AgentRuntime`] with a real tool registry and a
//! real ACL; only the world itself is absent, because a permitted `spawn_entity` call in this
//! slice returns a stub output rather than a mutation (wiring the two is the next slice).

use agent_runtime::{
    Acl, AgentRuntime, AgentSessionId, AgentTool, Approval, ApprovalQueueError, Budget,
    DenialReason, ToolContext, ToolError, ToolOutcome, ToolOutput, ToolRegistry, ToolSpec,
};
use serde_json::Value;
use world_domain::Tick;

use app_api::ErrorCode;
use app_api::approval::{
    APPROVAL_TOOL_NAMES, ApprovalDecideRequest, ApprovalService, ApprovalSubmitRequest,
    REASON_UNKNOWN_DECISION, REASON_UNKNOWN_DENIAL_REASON, REASON_UNKNOWN_TOOL, denial_from_code,
};

const ECHO_SCHEMA: &str = r#"{
  "type": "object",
  "properties": { "message": { "type": "string", "minLength": 1, "maxLength": 4096 } },
  "required": ["message"],
  "additionalProperties": false
}"#;

const WRITE_SCHEMA: &str = r#"{
  "type": "object",
  "properties": { "name": { "type": "string", "minLength": 1, "maxLength": 64 } },
  "required": ["name"],
  "additionalProperties": false
}"#;

/// The read-only tool the approval table exposes.
static ECHO_SPEC: ToolSpec = ToolSpec {
    name: "echo",
    description: "Echo the message back to the caller.",
    requires_approval: false,
    writes_world: false,
    schema_json: ECHO_SCHEMA,
};

/// The world-writing tool that actually needs an operator's answer.
static WRITE_SPEC: ToolSpec = ToolSpec {
    name: "spawn_entity",
    description: "Spawn one entity in the world.",
    requires_approval: true,
    writes_world: true,
    schema_json: WRITE_SCHEMA,
};

struct Echo;

impl AgentTool for Echo {
    fn spec(&self) -> &'static ToolSpec {
        &ECHO_SPEC
    }

    fn call(&self, input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        let message = input
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("<missing>");
        Ok(ToolOutput::new(message))
    }
}

/// Reports whether the approval reached it, which must only happen for permitted calls.
struct SpawnEntity;

impl AgentTool for SpawnEntity {
    fn spec(&self) -> &'static ToolSpec {
        &WRITE_SPEC
    }

    fn call(&self, input: &Value, ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        let name = input
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("<missing>");
        Ok(ToolOutput::new(format!(
            "spawned {name} approved={}",
            ctx.approval.is_some()
        )))
    }
}

fn runtime() -> AgentRuntime {
    let mut tools = ToolRegistry::new();
    tools.register(Box::new(Echo)).expect("echo registers");
    tools
        .register(Box::new(SpawnEntity))
        .expect("spawn_entity registers");
    let acl = Acl::default()
        .with_tool(ECHO_SPEC.name)
        .with_tool(WRITE_SPEC.name)
        .with_world_writes();
    AgentRuntime::new(acl, Budget::new(32, 8), tools)
}

fn session() -> AgentSessionId {
    AgentSessionId::try_new("job-0039").expect("a valid session id")
}

fn tick(at: u64) -> Tick {
    Tick::new(at)
}

fn request(tool: &str, granted_at: u64, expires_at: u64) -> ApprovalSubmitRequest {
    ApprovalSubmitRequest {
        tool: tool.to_owned(),
        granted_at,
        expires_at,
        scope: "one_shot".to_owned(),
        note: "agent wants to write the world".to_owned(),
    }
}

fn decide(id: u64, decision: &str, at: u64, reason: Option<&str>) -> ApprovalDecideRequest {
    ApprovalDecideRequest {
        id,
        decision: decision.to_owned(),
        at,
        reason: reason.map(str::to_owned),
    }
}

#[test]
fn a_queue_decision_never_grants_anything_by_itself() {
    let mut service = ApprovalService::new();
    let mut runtime = runtime();
    let id = session();
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    service
        .submit(request("spawn_entity", 10, 30), "corr-1")
        .expect("submit");
    let answer = service
        .decide(decide(0, "approve", 12, None), "corr-1b")
        .expect("approve");
    assert_eq!(answer.state, "approved");

    let approval = service.granted_approval(0).expect("the approved approval");
    assert!(
        !runtime.is_approval_registered(&id, &approval),
        "the operator's answer must not reach the runtime's ledger on its own"
    );

    // Without the hand-over, the world write is refused — the decision alone buys nothing.
    let before = runtime.trace().len();
    let refused = runtime.call_tool(
        &id,
        agent_runtime::ToolRequest::new(WRITE_SPEC.name, "{\"name\":\"tree\"}"),
        tick(11),
    );
    assert!(
        !refused.was_permitted(),
        "a queue answer alone must not permit a world write"
    );
    assert!(
        runtime.trace().len() > before,
        "the refusal is traced, so it is not silent"
    );

    // The explicit second step is what grants it.
    runtime
        .grant_approval(&id, approval, tick(11))
        .expect("the caller grants it");
    assert!(
        runtime.is_approval_registered(&id, &approval),
        "granting through the runtime is the only thing that registers an approval"
    );
}

#[test]
fn a_granted_approval_lets_the_world_write_through() {
    let mut service = ApprovalService::new();
    let mut runtime = runtime();
    let id = session();
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    service
        .submit(request("spawn_entity", 10, 30), "corr-2")
        .expect("submit");
    service
        .decide(decide(0, "approve", 12, None), "corr-2b")
        .expect("approve");
    let approval = service.granted_approval(0).expect("granted");
    runtime
        .grant_approval(&id, approval, tick(12))
        .expect("grant");

    let outcome = runtime.call_tool(
        &id,
        agent_runtime::ToolRequest::new(WRITE_SPEC.name, "{\"name\":\"tree\"}")
            .with_approval(&approval),
        tick(13),
    );
    match outcome {
        ToolOutcome::Allowed { output } => {
            assert_eq!(output.text, "spawned tree approved=true");
        }
        other => panic!("expected the approved write to run, got {other:?}"),
    }
    let budget = runtime.budget(&id).expect("budget");
    assert_eq!(budget.used_writes, 1, "one world write was spent");
}

#[test]
fn a_refusal_is_recorded_as_a_refusal() {
    let mut service = ApprovalService::new();
    service
        .submit(request("spawn_entity", 10, 30), "corr-3")
        .expect("submit");
    let answer = service
        .decide(
            decide(0, "deny", 12, Some(DenialReason::PolicyForbidden.code())),
            "corr-3b",
        )
        .expect("deny");
    assert_eq!(answer.state, "denied");
    assert_eq!(
        answer.denial.as_deref(),
        Some(DenialReason::PolicyForbidden.code())
    );
    let row = service.request(0).expect("row");
    assert_eq!(row.state, "denied");
    assert_eq!(
        row.denial.as_deref(),
        Some(DenialReason::PolicyForbidden.code())
    );
    assert!(
        service.granted_approval(0).is_none(),
        "a denied request hands out no approval at all"
    );
    // The audit records the refusal as a refusal, not as an approval that happened to fail.
    let audit = service.queue().audit();
    let last = audit.last().expect("an audit entry");
    assert_eq!(last.id(), 0);
    assert_eq!(
        last.kind().as_str(),
        "denied",
        "a denial must be audited as denied"
    );
}

#[test]
fn a_full_audit_log_refuses_new_work() {
    // A pending request cannot outlive MAX_PENDING, and the audit grows only when a request
    // is submitted or decided. So the log fills the way real work fills it: one request in, one
    // answer out, until there is no room left for "admit plus its own decision".
    let mut service = ApprovalService::new();
    let mut error = None;
    for cycle in 0..700u64 {
        let granted = 10 + cycle;
        let refused = service.submit(request("echo", granted, granted + 5), "corr-4");
        let id = match refused {
            Ok(answer) => answer.id,
            Err(refusal) => {
                error = Some(refusal);
                break;
            }
        };
        service
            .decide(decide(id, "approve", granted + 1, None), "corr-4b")
            .expect("the admitted request must always be decidable");
    }
    let error = error.expect("a full audit log must eventually refuse");
    assert_eq!(
        error.details.as_ref().expect("details")["reason"],
        ApprovalQueueError::AuditFull.code(),
        "the refusal must be the audit log, not the pending cap"
    );
    let after = service.batch(None);
    assert_eq!(
        after.audit_total,
        after.total * 2,
        "two entries per answered request: submit + decision, and none ever dropped"
    );
    assert_eq!(
        after.pending, 0,
        "every request that was admitted was answerable, which is the slot reservation"
    );
    assert_eq!(after.total, after.audit_total / 2);
}

#[test]
fn every_refusal_keeps_the_frozen_error_surface() {
    let mut service = ApprovalService::new();

    let unknown_tool = service
        .submit(request("rm_rf", 10, 30), "corr-5")
        .expect_err("an unknown tool is refused");
    assert_eq!(unknown_tool.code, ErrorCode::InvalidArgument);
    assert_eq!(
        unknown_tool.details.expect("details")["reason"],
        REASON_UNKNOWN_TOOL
    );

    let unknown_decision = service
        .decide(decide(0, "allow", 12, None), "corr-5b")
        .expect_err("an unknown decision word is refused");
    assert_eq!(unknown_decision.code, ErrorCode::InvalidArgument);
    assert_eq!(
        unknown_decision.details.expect("details")["reason"],
        REASON_UNKNOWN_DECISION
    );

    let unknown_reason = service
        .decide(decide(0, "deny", 12, Some("because")), "corr-5c")
        .expect_err("an unknown denial reason is refused");
    assert_eq!(unknown_reason.code, ErrorCode::InvalidArgument);
    assert_eq!(
        unknown_reason.details.expect("details")["reason"],
        REASON_UNKNOWN_DENIAL_REASON
    );

    // The queue's own wire codes are reused verbatim, so a UI can branch on them.
    let missing = service
        .decide(decide(0, "deny", 12, None), "corr-5d")
        .expect_err("an unknown id is refused");
    assert_eq!(
        missing.details.expect("details")["reason"],
        ApprovalQueueError::NotFound.code()
    );

    // And every name in the table resolves, which is what keeps a declared tool usable.
    for name in APPROVAL_TOOL_NAMES {
        assert!(
            app_api::static_tool_name(name).is_some(),
            "{name} must resolve from the frozen table"
        );
    }
    // Every denial reason the contract names has a wire code this layer accepts.
    for reason in DenialReason::ALL {
        assert_eq!(denial_from_code(reason.code()), Some(reason));
    }
}

#[test]
fn the_batch_never_hides_how_much_waits() {
    let mut service = ApprovalService::new();
    for index in 0..3 {
        let granted = 10 + index;
        service
            .submit(request("echo", granted, granted + 5), "corr-6")
            .expect("submit");
    }
    let page = service.batch(Some(1));
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.total, 3);
    assert_eq!(page.pending, 3);
    assert!(page.truncated);
    let whole = service.batch(None);
    assert_eq!(whole.rows.len(), 3);
    assert!(!whole.truncated);
    assert_eq!(
        whole.audit_total, 3,
        "one audit entry per submission, and none lost"
    );
}

/// The wire shape the UI will render must survive a JSON round trip unchanged.
#[test]
fn the_wire_shape_round_trips() {
    let mut service = ApprovalService::new();
    service
        .submit(request("spawn_entity", 10, 30), "corr-7")
        .expect("submit");
    let batch = service.batch(None);
    let encoded = serde_json::to_string(&batch).expect("serialize");
    let decoded: app_api::ApprovalBatch = serde_json::from_str(&encoded).expect("deserialize");
    assert_eq!(decoded, batch);
    let request = serde_json::to_string(&ApprovalSubmitRequest {
        tool: "echo".to_owned(),
        granted_at: 5,
        expires_at: 9,
        scope: "repeating".to_owned(),
        note: String::new(),
    })
    .expect("serialize");
    let parsed: ApprovalSubmitRequest = serde_json::from_str(&request).expect("parse");
    assert_eq!(parsed.tool, "echo");
    assert_eq!(parsed.scope, "repeating");
}

/// `Approval::tool` is `&'static str` in the frozen runtime API; the table is what makes an
/// approval constructible from a wire request at all.
#[test]
fn the_table_covers_the_writing_tool() {
    assert!(app_api::static_tool_name("spawn_entity").is_some());
    let approval = Approval::new(
        app_api::static_tool_name("spawn_entity").expect("table"),
        tick(1),
        tick(9),
        agent_runtime::ApprovalScope::OneShot,
    )
    .expect("a non-empty window");
    assert_eq!(approval.tool, "spawn_entity");
}
