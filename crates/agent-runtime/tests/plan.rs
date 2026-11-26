//! Batch-2 acceptance tests for `agent-runtime::plan` (contract `JOB-0011` §8.5 proofs 1-4).
//!
//! The point of this module is that a *plan* is not a privilege: `accept_plan` only inspects a
//! plan against the registry, and every plan step still has to travel the first batch's dispatch
//! chain. These tests pin that from both sides.

mod common;

use std::cell::Cell;
use std::rc::Rc;

use agent_runtime::{
    AgentTool, DenyCode, MAX_PLAN_INPUT_BYTES, MAX_PLAN_STEPS, PlaceholderPlanner, Plan, PlanError,
    PlanRequest, PlanStep, Planner, ToolContext, ToolError, ToolOutcome, ToolOutput, ToolRegistry,
    ToolRequest, ToolSpec, accept_plan,
};
use serde_json::Value;

/// A schema shaped like the first batch's: the registry validates it at registration, so it must
/// be a real object schema with one string property.
const COUNTED_SCHEMA: &str = r#"{
    "type": "object",
    "properties": {
        "note": { "type": "string", "maxLength": 64 }
    },
    "required": ["note"],
    "additionalProperties": false
}"#;

/// A registered tool that only counts calls, so "zero tool calls" is measurable instead of assumed.
static COUNTED_SPEC: ToolSpec = ToolSpec {
    name: "counted",
    description: "Count how many times the runtime actually calls it",
    requires_approval: false,
    writes_world: false,
    schema_json: COUNTED_SCHEMA,
};

struct CountingTool {
    calls: Rc<Cell<usize>>,
}

impl AgentTool for CountingTool {
    fn spec(&self) -> &'static ToolSpec {
        &COUNTED_SPEC
    }

    fn call(&self, _input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        self.calls.set(self.calls.get() + 1);
        Ok(ToolOutput::new("counted"))
    }
}

fn registry_with_counter() -> (ToolRegistry, Rc<Cell<usize>>) {
    let calls = Rc::new(Cell::new(0));
    let mut registry = ToolRegistry::new();
    registry
        .register(Box::new(CountingTool {
            calls: Rc::clone(&calls),
        }))
        .expect("the counting tool registers");
    (registry, calls)
}

fn echo_plan() -> Plan {
    Plan {
        steps: vec![PlanStep::new("echo", common::ECHO_INPUT)],
        rationale: "say hello".to_owned(),
    }
}

/// Proof 1: a plan that names an unregistered tool is refused at *acceptance* time, and no tool —
/// not even the registered ones listed before the stranger — is called.
#[test]
fn an_unknown_tool_is_refused_when_the_plan_is_accepted_and_no_tool_is_called() {
    let (registry, calls) = registry_with_counter();
    let plan = Plan {
        steps: vec![
            PlanStep::new("counted", r#"{"note":"before"}"#),
            PlanStep::new("not_a_tool", "{}"),
        ],
        rationale: "one good step, one stranger".to_owned(),
    };

    let error = accept_plan(plan, &registry).expect_err("the stranger must kill the whole plan");

    assert_eq!(
        error,
        PlanError::UnknownTool {
            tool: "not_a_tool".to_owned(),
        },
        "acceptance must name the stranger"
    );
    assert_eq!(
        calls.get(),
        0,
        "accept_plan must not call any tool; it inspects the plan and nothing else"
    );
}

/// Proof 2, both sides: exactly [`MAX_PLAN_STEPS`] is accepted, one more is refused.
#[test]
fn a_plan_at_the_step_limit_is_accepted() {
    let tools = common::registry();
    let steps: Vec<PlanStep> = (0..MAX_PLAN_STEPS)
        .map(|_| PlanStep::new("echo", common::ECHO_INPUT))
        .collect();
    let plan = Plan {
        steps,
        rationale: "at the limit".to_owned(),
    };

    let accepted = accept_plan(plan.clone(), &tools).expect("the limit itself is allowed");

    assert_eq!(accepted, plan, "acceptance must return the plan unchanged");
    assert_eq!(accepted.steps.len(), MAX_PLAN_STEPS);
}

/// Proof 2, the other side.
#[test]
fn a_plan_one_step_over_the_limit_is_refused() {
    let tools = common::registry();
    let steps: Vec<PlanStep> = (0..=MAX_PLAN_STEPS)
        .map(|_| PlanStep::new("echo", common::ECHO_INPUT))
        .collect();
    let plan = Plan {
        steps,
        rationale: "one too many".to_owned(),
    };

    let error = accept_plan(plan, &tools).expect_err("the limit is a limit");

    assert_eq!(
        error,
        PlanError::TooManySteps {
            count: MAX_PLAN_STEPS + 1,
            max: MAX_PLAN_STEPS,
        }
    );
}

/// Proof 3: a plan that does nothing is a refusal, not a success.
#[test]
fn an_empty_plan_is_refused() {
    let tools = common::registry();

    let error = accept_plan(
        Plan {
            steps: Vec::new(),
            rationale: "nothing to do".to_owned(),
        },
        &tools,
    )
    .expect_err("an empty plan must not be accepted");

    assert_eq!(error, PlanError::Empty);
}

/// The size limit is inclusive at the boundary and exclusive above it. Acceptance never parses
/// JSON, so the oversized payload does not need to be valid JSON to be measured.
#[test]
fn an_oversized_step_input_is_refused_at_the_boundary() {
    let tools = common::registry();
    let at_limit = "x".repeat(MAX_PLAN_INPUT_BYTES);
    let accepted = accept_plan(
        Plan {
            steps: vec![PlanStep::new("echo", at_limit.clone())],
            rationale: "exactly at the limit".to_owned(),
        },
        &tools,
    )
    .expect("the limit itself is allowed");
    assert_eq!(accepted.steps[0].input_json.len(), MAX_PLAN_INPUT_BYTES);

    let over = "x".repeat(MAX_PLAN_INPUT_BYTES + 1);
    let error = accept_plan(
        Plan {
            steps: vec![PlanStep::new("echo", over)],
            rationale: "one byte too large".to_owned(),
        },
        &tools,
    )
    .expect_err("one byte over is over");

    assert_eq!(
        error,
        PlanError::InputTooLarge {
            bytes: MAX_PLAN_INPUT_BYTES + 1,
            max: MAX_PLAN_INPUT_BYTES,
        }
    );
}

/// Determinism of the refusal itself: the *first* stranger in step order is the one reported.
#[test]
fn the_first_unknown_tool_in_step_order_is_reported() {
    let tools = common::registry();

    let error = accept_plan(
        Plan {
            steps: vec![
                PlanStep::new("echo", common::ECHO_INPUT),
                PlanStep::new("zebra", "{}"),
                PlanStep::new("alpha", "{}"),
            ],
            rationale: "two strangers".to_owned(),
        },
        &tools,
    )
    .expect_err("strangers are refused");

    assert_eq!(
        error,
        PlanError::UnknownTool {
            tool: "zebra".to_owned(),
        },
        "step order decides which stranger is named, not map order"
    );
}

/// The documented check order: unknown tool before oversized input, mirroring dispatch gates 2
/// and 3 (contract §4.5). A plan whose second step is a stranger is refused for the stranger even
/// when its first step is oversized.
#[test]
fn an_unknown_tool_is_reported_before_an_oversized_input() {
    let tools = common::registry();
    let over = "x".repeat(MAX_PLAN_INPUT_BYTES + 1);

    let error = accept_plan(
        Plan {
            steps: vec![
                PlanStep::new("echo", over),
                PlanStep::new("not_a_tool", "{}"),
            ],
            rationale: "oversized first, stranger second".to_owned(),
        },
        &tools,
    )
    .expect_err("refused either way");

    assert_eq!(
        error,
        PlanError::UnknownTool {
            tool: "not_a_tool".to_owned(),
        }
    );
}

/// The placeholder reports that it *declined*, which is a different fact from "the plan was
/// empty". This is the §8.8 requirement: never silently return an empty plan.
#[test]
fn the_placeholder_planner_reports_placeholder_and_never_an_empty_plan() {
    let tools = common::registry();
    let request = PlanRequest {
        session: common::session("s-placeholder"),
        tick: common::tick(3),
        goal: "spawn a tree".to_owned(),
        tools: tools.specs().copied().collect(),
        memory_digest: [0u8; 32],
    };

    let result = PlaceholderPlanner.plan(&request);
    let error = result.expect_err("the placeholder must refuse, not pretend");

    assert_eq!(error, PlanError::Placeholder);
    assert_ne!(
        error,
        PlanError::Empty,
        "a declined plan must not be reported as a malformed one"
    );
}

/// A planner that returns a fixed plan, standing in for the model-backed planner in `app-api`.
struct ScriptedPlanner {
    plan: Plan,
}

impl Planner for ScriptedPlanner {
    fn plan(&self, _request: &PlanRequest) -> Result<Plan, PlanError> {
        Ok(self.plan.clone())
    }
}

/// Proof 4, first half: planning is a pure decision about *text*. It cannot touch the ACL, the
/// budget, the approvals or the trace, because it never receives them — and this test pins that
/// the runtime's authority is field-identical on both sides of `plan()` + `accept_plan()`.
#[test]
fn planning_leaves_the_acl_budget_and_approval_untouched() {
    let mut runtime = common::runtime();
    let id = common::session("s-no-privilege");
    runtime
        .open_session(id.clone(), common::tick(0))
        .expect("the session opens");
    let grant = common::write_approval();
    runtime
        .grant_approval(&id, grant, common::tick(10))
        .expect("the approval is granted");

    // Snapshot authority and audit state before any planning happens.
    let acl_before = runtime.acl().clone();
    let allowed_before: Vec<&str> = runtime.acl().allowed_tools().collect();
    let world_writes_before = runtime.acl().allows_world_writes();
    let limits_before = *runtime.budget_limits();
    let budget_before = *runtime.budget(&id).expect("the session has a budget");
    let calls_before = budget_before.calls_remaining();
    let writes_before = budget_before.writes_remaining();
    let trace_len_before = runtime.trace().len();
    let trace_hash_before = runtime.trace_hash();
    let sessions_before = runtime.session_count();
    let approval_registered_before = runtime.is_approval_registered(&id, &grant);
    let fingerprint_before = grant.fingerprint();

    let request = PlanRequest {
        session: id.clone(),
        tick: common::tick(10),
        goal: "spawn a tree".to_owned(),
        tools: runtime.tools().specs().copied().collect(),
        memory_digest: [7u8; 32],
    };
    let planner = ScriptedPlanner {
        plan: Plan {
            steps: vec![PlanStep::new(common::WRITE_SPEC.name, common::WRITE_INPUT)],
            rationale: "try the write".to_owned(),
        },
    };
    let plan = planner.plan(&request).expect("the scripted planner plans");
    let accepted = accept_plan(plan, runtime.tools()).expect("the plan is accepted");

    // ACL: whole value and each field.
    assert_eq!(runtime.acl(), &acl_before, "the ACL must be unchanged");
    assert_eq!(
        runtime.acl().allowed_tools().collect::<Vec<_>>(),
        allowed_before,
        "no tool may be added to the allow-list"
    );
    assert_eq!(
        runtime.acl().allows_world_writes(),
        world_writes_before,
        "planning must not grant world writes"
    );
    assert_eq!(runtime.acl().len(), acl_before.len());

    // Budget: limits and every counter.
    assert_eq!(*runtime.budget_limits(), limits_before);
    let budget_after = *runtime.budget(&id).expect("the session still has a budget");
    assert_eq!(budget_after, budget_before, "the budget must be unchanged");
    assert_eq!(budget_after.calls_remaining(), calls_before);
    assert_eq!(budget_after.writes_remaining(), writes_before);

    // Approval: still the same grant, still live, still registered.
    assert_eq!(grant.fingerprint(), fingerprint_before);
    assert_eq!(
        runtime.is_approval_registered(&id, &grant),
        approval_registered_before
    );
    assert!(runtime.is_approval_registered(&id, &grant));
    assert_eq!(
        grant,
        common::write_approval(),
        "the grant is Copy and equal"
    );
    assert!(!grant.is_expired_at(common::tick(10)));
    assert!(grant.covers(common::tick(10)));

    // Audit: planning writes no trace event, opens no session, appends no message.
    assert_eq!(
        runtime.trace().len(),
        trace_len_before,
        "planning must not fabricate trace events"
    );
    assert_eq!(runtime.trace_hash(), trace_hash_before);
    assert_eq!(runtime.session_count(), sessions_before);

    // The context a plan step would eventually be executed under is unchanged too.
    let ctx = ToolContext::new(&id, common::tick(10), Some(&grant));
    assert_eq!(ctx.session.as_str(), id.as_str());
    assert_eq!(ctx.tick, common::tick(10));
    assert_eq!(
        ctx.approval.map(agent_runtime::Approval::fingerprint),
        Some(grant.fingerprint())
    );

    assert_eq!(accepted.steps.len(), 1);
}

/// Proof 4, second half: a plan that asks for a world write is still stopped by the approval gate
/// when it is actually dispatched. Acceptance is not authority.
///
/// This reuses the first batch's rule — `tests/security_rules.rs::rule1_a_world_write_without_an_approval_is_refused`
/// asserts the same `DenyCode::NotApproved` for a hand-written call — through the plan path.
#[test]
fn a_plan_step_that_needs_approval_still_hits_the_approval_gate() {
    let mut runtime = common::runtime();
    let id = common::session("s-plan-approval");
    runtime
        .open_session(id.clone(), common::tick(0))
        .expect("the session opens");

    let plan = accept_plan(
        Plan {
            steps: vec![PlanStep::new(common::WRITE_SPEC.name, common::WRITE_INPUT)],
            rationale: "the plan says write".to_owned(),
        },
        runtime.tools(),
    )
    .expect("acceptance only checks shape: the tool exists and the input fits");
    let step = &plan.steps[0];

    let denied = runtime.call_tool(
        &id,
        ToolRequest::new(step.tool.as_str(), step.input_json.as_str()),
        common::tick(10),
    );

    let ToolOutcome::Denied { code, reason } = &denied else {
        panic!("a plan step must not skip the approval gate: {denied:?}");
    };
    assert_eq!(*code, DenyCode::NotApproved);
    assert!(
        reason.contains("approval"),
        "the refusal must name the missing approval: {reason}"
    );
    assert!(!denied.was_permitted());

    // And with exactly the grant a human would give, the same step goes through.
    runtime
        .grant_approval(&id, common::write_approval(), common::tick(10))
        .expect("the approval is granted");
    let approved_call = common::write_approval();
    let allowed = runtime.call_tool(
        &id,
        ToolRequest::new(step.tool.as_str(), step.input_json.as_str())
            .with_approval(&approved_call),
        common::tick(10),
    );
    assert!(
        allowed.was_permitted(),
        "with the grant the same step succeeds: {allowed:?}"
    );
}

/// The frozen numeric limits are part of the seam; pin them so a later slice cannot quietly move
/// the boundary the proofs above rely on.
#[test]
fn the_frozen_limits_are_pinned() {
    assert_eq!(MAX_PLAN_STEPS, 8);
    assert_eq!(MAX_PLAN_INPUT_BYTES, 64 * 1024);
}

/// Acceptance is deterministic and non-destructive: it returns the plan it was handed.
#[test]
fn accepting_a_plan_returns_it_unchanged() {
    let tools = common::registry();
    let plan = echo_plan();
    let first = accept_plan(plan.clone(), &tools).expect("a valid plan");
    let second = accept_plan(plan.clone(), &tools).expect("a valid plan");
    assert_eq!(first, plan);
    assert_eq!(second, plan);
    assert_eq!(first, second);
}
