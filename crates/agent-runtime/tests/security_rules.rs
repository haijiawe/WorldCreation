//! The contract's six non-negotiable rules, plus one test per reachable [`DenyCode`].
//!
//! Every test here asserts three things at once: the outcome, the refusal code, and the fact that
//! the attempt left exactly one audit record. A denial that is not traced is a bug, so the trace
//! assertion is part of every refusal test rather than a separate concern.

mod common;

use agent_runtime::{
    Acl, Approval, ApprovalScope, Budget, DenyCode, MAX_INPUT_TEXT_BYTES, MAX_STRING_BYTES,
    ToolOutcome, ToolRequest, TraceKind,
};
use common::{
    ECHO_INPUT, WRITE_INPUT, WRITE_SPEC, approval, deny_all_acl, permissive_acl, runtime,
    runtime_with, session, tick, write_approval,
};

/// Assert the outcome is a denial with the given code, and that it was traced exactly once.
fn assert_denied(outcome: &ToolOutcome, expected: DenyCode) -> String {
    match outcome {
        ToolOutcome::Denied { code, reason } => {
            assert_eq!(
                *code, expected,
                "expected {expected}, got {code} ({reason})"
            );
            assert!(!reason.is_empty(), "a denial must explain itself");
            assert!(!outcome.was_permitted());
            assert_eq!(
                outcome.decision().code(),
                Some(expected),
                "the Decision view must agree with the outcome"
            );
            reason.clone()
        }
        other => panic!("expected denial {expected}, got {other:?}"),
    }
}

/// Assert one more `ToolDenied` event than before, and return its detail.
fn assert_one_more_denial(runtime: &agent_runtime::AgentRuntime, before: usize) -> String {
    let denials: Vec<_> = runtime
        .trace()
        .iter()
        .filter(|event| event.kind == TraceKind::ToolDenied)
        .collect();
    assert_eq!(
        denials.len(),
        before + 1,
        "exactly one refusal record must be appended"
    );
    let detail = denials
        .last()
        .expect("a denial was recorded")
        .detail
        .clone();
    assert!(
        detail.contains("code="),
        "the audit detail must name the refusal code: {detail}"
    );
    detail
}

/// Count the refusals recorded so far.
fn denials(runtime: &agent_runtime::AgentRuntime) -> usize {
    runtime
        .trace()
        .iter()
        .filter(|event| event.kind == TraceKind::ToolDenied)
        .count()
}

#[test]
fn rule1_a_tool_outside_the_allow_list_is_refused() {
    let mut runtime = runtime_with(deny_all_acl(), 8, 4);
    let id = session("r1-a");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let before = denials(&runtime);
    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(1));
    let reason = assert_denied(&outcome, DenyCode::AclDenied);
    assert!(reason.contains("allow-list"), "{reason}");
    assert_one_more_denial(&runtime, before);
    assert!(
        runtime.session(&id).expect("stored").messages.is_empty(),
        "a refused call leaves no transcript entry"
    );
    assert!(
        runtime.acl().is_empty(),
        "the runtime's ACL is untouched by the attempt"
    );
}

#[test]
fn rule1_a_world_write_without_an_approval_is_refused() {
    let mut runtime = runtime();
    let id = session("r1-b");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let before = denials(&runtime);
    let outcome = runtime.call_tool(&id, ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT), tick(1));
    let reason = assert_denied(&outcome, DenyCode::NotApproved);
    assert!(reason.contains("approval"), "{reason}");
    assert_one_more_denial(&runtime, before);
    assert_eq!(
        runtime.budget(&id).expect("budget").used_writes,
        0,
        "a refused write spends no write quota"
    );
}

#[test]
fn a_tool_the_acl_allows_without_world_write_capability_is_refused() {
    let mut runtime = runtime_with(
        Acl::default().with_tool("echo").with_tool(WRITE_SPEC.name),
        8,
        4,
    );
    let id = session("r1-c");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    runtime
        .grant_approval(&id, write_approval(), tick(10))
        .expect("approval is granted");

    let before = denials(&runtime);
    let outcome = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT),
        tick(11),
    );
    assert_denied(&outcome, DenyCode::WorldWriteForbidden);
    assert_one_more_denial(&runtime, before);
    assert_eq!(
        runtime.budget(&id).expect("budget").used_writes,
        0,
        "WorldWriteForbidden is a capability gap, not a spent budget"
    );
}

#[test]
fn rule2_an_expired_approval_is_refused_and_leaves_an_expiry_record() {
    let mut runtime = runtime();
    let id = session("r2-a");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let expired = approval(WRITE_SPEC.name, 0, 10, ApprovalScope::Repeating);
    runtime
        .grant_approval(&id, expired, tick(0))
        .expect("approval is granted");

    let before = denials(&runtime);
    let outcome = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&expired),
        tick(10),
    );
    let reason = assert_denied(&outcome, DenyCode::NotApproved);
    assert!(reason.contains("expired"), "{reason}");
    assert_one_more_denial(&runtime, before);
    assert_eq!(
        runtime
            .trace()
            .iter()
            .filter(|event| event.kind == TraceKind::ApprovalExpired)
            .count(),
        1,
        "the trace must record the expiry itself, not only the refusal"
    );
    assert_eq!(
        runtime.budget(&id).expect("budget").used_writes,
        0,
        "an expired approval authorises nothing"
    );
}

#[test]
fn rule2_the_expiry_tick_itself_is_already_expired_but_the_previous_tick_is_not() {
    let mut runtime = runtime();
    let id = session("r2-b");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let window = approval(WRITE_SPEC.name, 10, 20, ApprovalScope::Repeating);
    runtime
        .grant_approval(&id, window, tick(10))
        .expect("approval is granted");

    assert!(
        window.covers(tick(19)),
        "the last valid tick is inside the half-open window"
    );
    assert!(window.is_expired_at(tick(20)));

    let allowed = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&window),
        tick(19),
    );
    assert!(allowed.was_permitted(), "tick 19 is inside the window");

    let denied = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&window),
        tick(20),
    );
    assert_denied(&denied, DenyCode::NotApproved);
}

#[test]
fn rule2_a_one_shot_approval_is_spent_by_the_call_it_authorises() {
    let mut runtime = runtime();
    let id = session("r2-c");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let once = write_approval();
    runtime
        .grant_approval(&id, once, tick(10))
        .expect("approval is granted");
    assert!(
        runtime.is_approval_registered(&id, &once),
        "a granted approval must be queryable"
    );

    let first = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&once),
        tick(11),
    );
    assert!(first.was_permitted());

    let before = denials(&runtime);
    let replay = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&once),
        tick(12),
    );
    let reason = assert_denied(&replay, DenyCode::NotApproved);
    assert!(
        reason.contains("spent") || reason.contains("one-shot"),
        "{reason}"
    );
    assert_one_more_denial(&runtime, before);

    runtime
        .grant_approval(&id, once, tick(13))
        .expect("a replay of the grant is accepted");
    let still_spent = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&once),
        tick(14),
    );
    assert_denied(&still_spent, DenyCode::NotApproved);
    assert_eq!(
        runtime.budget(&id).expect("budget").used_writes,
        1,
        "exactly one write got through"
    );
}

#[test]
fn rule2_a_repeating_approval_covers_every_call_in_its_window() {
    let mut runtime = runtime();
    let id = session("r2-d");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let repeating = approval(WRITE_SPEC.name, 10, 30, ApprovalScope::Repeating);
    runtime
        .grant_approval(&id, repeating, tick(10))
        .expect("approval is granted");

    for moment in [10u64, 20, 29] {
        let outcome = runtime.call_tool(
            &id,
            ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&repeating),
            tick(moment),
        );
        assert!(
            outcome.was_permitted(),
            "tick {moment} is inside the window"
        );
    }
    assert_eq!(runtime.budget(&id).expect("budget").used_writes, 3);
}

#[test]
fn rule2_an_approval_for_another_tool_covers_nothing() {
    let mut runtime = runtime();
    let id = session("r2-e");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let wrong = approval("echo", 0, 30, ApprovalScope::Repeating);
    runtime
        .grant_approval(&id, wrong, tick(0))
        .expect("approval is granted");

    let before = denials(&runtime);
    let outcome = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&wrong),
        tick(1),
    );
    let reason = assert_denied(&outcome, DenyCode::NotApproved);
    assert!(reason.contains("different tool"), "{reason}");
    assert_one_more_denial(&runtime, before);
}

#[test]
fn rule2_an_approval_that_never_came_through_the_runtime_covers_nothing() {
    let mut runtime = runtime();
    let id = session("r2-f");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let forged = approval(WRITE_SPEC.name, 0, 30, ApprovalScope::Repeating);
    assert!(
        !runtime.is_approval_registered(&id, &forged),
        "nothing has been granted yet"
    );

    let before = denials(&runtime);
    let outcome = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&forged),
        tick(1),
    );
    let reason = assert_denied(&outcome, DenyCode::NotApproved);
    assert!(reason.contains("not granted"), "{reason}");
    assert_one_more_denial(&runtime, before);
}

#[test]
fn rule2_an_approval_that_is_not_in_effect_yet_covers_nothing() {
    let mut runtime = runtime();
    let id = session("r2-g");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let future = approval(WRITE_SPEC.name, 10, 30, ApprovalScope::Repeating);
    runtime
        .grant_approval(&id, future, tick(10))
        .expect("approval is granted");

    let before = denials(&runtime);
    let outcome = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&future),
        tick(9),
    );
    let reason = assert_denied(&outcome, DenyCode::NotApproved);
    assert!(reason.contains("not in effect"), "{reason}");
    assert_one_more_denial(&runtime, before);
}

#[test]
fn an_approval_window_may_not_be_empty() {
    let error = Approval::new(WRITE_SPEC.name, tick(10), tick(10), ApprovalScope::OneShot)
        .expect_err("granted == expires is an empty window");
    assert!(error.to_string().contains("approval"), "{error}");
}

#[test]
fn an_approved_world_write_succeeds_and_spends_one_call_and_one_write() {
    let mut runtime = runtime();
    let id = session("ok-a");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let once = write_approval();
    runtime
        .grant_approval(&id, once, tick(10))
        .expect("approval is granted");

    let outcome = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&once),
        tick(11),
    );
    match &outcome {
        ToolOutcome::Allowed { output } => {
            assert_eq!(output.text, "spawned tree approved=true");
        }
        other => panic!("expected an allowed write, got {other:?}"),
    }
    let budget = runtime.budget(&id).expect("budget");
    assert_eq!(budget.used_calls, 1);
    assert_eq!(budget.used_writes, 1);
    assert_eq!(budget.calls_remaining(), 31);
    assert_eq!(budget.writes_remaining(), 7);
}

#[test]
fn rule3_an_exhausted_budget_refuses_the_call_and_spends_nothing() {
    let mut runtime = runtime_with(permissive_acl(), 1, 4);
    let id = session("r3-a");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let first = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(1));
    assert!(first.was_permitted(), "the single permitted call succeeds");

    let before_used = runtime.budget(&id).expect("budget").used_calls;
    let before_denials = denials(&runtime);
    let refused = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(2));
    let reason = assert_denied(&refused, DenyCode::BudgetExceeded);
    assert!(reason.contains("budget"), "{reason}");
    assert_one_more_denial(&runtime, before_denials);

    let budget = runtime.budget(&id).expect("budget");
    assert_eq!(
        budget.used_calls, before_used,
        "a budget refusal must not advance used_calls"
    );
    assert_eq!(budget.used_writes, 0);
    assert!(budget.would_exceed(false), "the budget is still exhausted");
}

#[test]
fn rule3_a_zero_budget_refuses_the_very_first_call_and_keeps_the_counters_at_zero() {
    let mut runtime = runtime_with(permissive_acl(), 0, 0);
    let id = session("r3-b");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(1));
    assert_denied(&outcome, DenyCode::BudgetExceeded);

    let budget = runtime.budget(&id).expect("budget");
    assert_eq!(budget.used_calls, 0);
    assert_eq!(budget.used_writes, 0);
    assert_eq!(budget.calls_remaining(), 0);
    assert_eq!(budget.writes_remaining(), 0);
}

#[test]
fn rule3_the_write_budget_is_enforced_separately_from_the_call_budget() {
    let mut runtime = runtime_with(permissive_acl(), 8, 1);
    let id = session("r3-c");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let repeating = approval(WRITE_SPEC.name, 0, 100, ApprovalScope::Repeating);
    runtime
        .grant_approval(&id, repeating, tick(0))
        .expect("approval is granted");

    let first = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&repeating),
        tick(1),
    );
    assert!(first.was_permitted());

    let refused = runtime.call_tool(
        &id,
        ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT).with_approval(&repeating),
        tick(2),
    );
    assert_denied(&refused, DenyCode::BudgetExceeded);

    let budget = runtime.budget(&id).expect("budget");
    assert_eq!(budget.used_writes, 1, "the refused write did not count");
    assert_eq!(budget.used_calls, 1, "the refused call did not count");
    assert!(budget.writes_remaining() == 0);
    assert_eq!(budget.calls_remaining(), 7);
}

#[test]
fn budget_exhaustion_is_checked_before_the_acl_and_approval_gates() {
    let mut runtime = runtime_with(deny_all_acl(), 0, 0);
    let id = session("r3-d");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(1));
    assert_denied(&outcome, DenyCode::BudgetExceeded);
    let unapproved_write =
        runtime.call_tool(&id, ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT), tick(2));
    assert_denied(&unapproved_write, DenyCode::BudgetExceeded);
}

#[test]
fn an_unknown_tool_is_refused_before_the_acl_is_consulted() {
    let mut runtime = runtime_with(deny_all_acl(), 8, 4);
    let id = session("r4-a");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let before = denials(&runtime);
    let outcome = runtime.call_tool(&id, ToolRequest::new("no_such_tool", "{}"), tick(1));
    let reason = assert_denied(&outcome, DenyCode::UnknownTool);
    assert!(reason.contains("not registered"), "{reason}");
    let detail = assert_one_more_denial(&runtime, before);
    assert!(
        detail.contains("no_such_tool"),
        "the trace names the tool the agent asked for: {detail}"
    );
}

#[test]
fn rule4_input_over_the_total_size_limit_is_refused_as_untrusted() {
    let mut runtime = runtime();
    let id = session("r4-a");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let huge = format!("{{\"message\":\"{}\"}}", "a".repeat(MAX_INPUT_TEXT_BYTES));
    assert!(huge.len() > MAX_INPUT_TEXT_BYTES);

    let before = denials(&runtime);
    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", &huge), tick(1));
    assert_denied(&outcome, DenyCode::UntrustedInput);
    assert_one_more_denial(&runtime, before);
}

#[test]
fn rule4_a_string_over_eight_kib_is_refused_as_untrusted() {
    let mut runtime = runtime();
    let id = session("r4-b");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let long = format!("{{\"message\":\"{}\"}}", "a".repeat(MAX_STRING_BYTES + 1));
    assert!(
        long.len() < MAX_INPUT_TEXT_BYTES,
        "sized so the string gate is what fires"
    );

    let before = denials(&runtime);
    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", &long), tick(1));
    let reason = assert_denied(&outcome, DenyCode::UntrustedInput);
    assert!(
        reason.contains("string") || reason.contains("8192"),
        "{reason}"
    );
    assert_one_more_denial(&runtime, before);
}

#[test]
fn rule4_nesting_deeper_than_sixteen_is_refused_as_untrusted() {
    let mut runtime = runtime();
    let id = session("r4-c");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let deep = format!("{}{}", "[".repeat(20), "]".repeat(20));

    let before = denials(&runtime);
    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", &deep), tick(1));
    let reason = assert_denied(&outcome, DenyCode::UntrustedInput);
    assert!(
        reason.contains("depth") || reason.contains("nest"),
        "{reason}"
    );
    assert_one_more_denial(&runtime, before);
}

#[test]
fn input_that_is_not_json_is_refused_as_a_schema_error() {
    let mut runtime = runtime();
    let id = session("r5-a");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let before = denials(&runtime);
    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", "{not json"), tick(1));
    assert_denied(&outcome, DenyCode::SchemaInvalid);
    assert_one_more_denial(&runtime, before);
}

#[test]
fn input_that_violates_the_tool_schema_is_refused() {
    let mut runtime = runtime();
    let id = session("r5-b");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    for bad in [
        r#"{"message":42}"#,
        r#"{}"#,
        r#"{"message":"ok","extra":1}"#,
        r#"{"message":""}"#,
    ] {
        let before = denials(&runtime);
        let outcome = runtime.call_tool(&id, ToolRequest::new("echo", bad), tick(1));
        assert_denied(&outcome, DenyCode::SchemaInvalid);
        assert_one_more_denial(&runtime, before);
    }
    assert!(runtime.session(&id).expect("stored").messages.is_empty());
}

#[test]
fn a_closed_session_refuses_every_call_and_every_mutation() {
    let mut runtime = runtime();
    let id = session("r6-a");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    runtime.close_session(&id, tick(1)).expect("session closes");

    let before = denials(&runtime);
    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(2));
    let reason = assert_denied(&outcome, DenyCode::AclDenied);
    assert!(reason.contains("closed"), "{reason}");
    assert_one_more_denial(&runtime, before);

    let repeating = approval(WRITE_SPEC.name, 0, 100, ApprovalScope::Repeating);
    assert!(
        runtime
            .append_message(&id, agent_runtime::AgentRole::User, "hi", None, tick(2))
            .is_err(),
        "a closed session takes no messages"
    );
    assert!(
        runtime.grant_approval(&id, repeating, tick(2)).is_err(),
        "a closed session takes no approvals"
    );
    assert!(
        !runtime.is_approval_registered(&id, &repeating),
        "the refused grant left no record"
    );
}

#[test]
fn a_session_that_was_never_opened_refuses_calls_without_inventing_a_transcript() {
    let mut runtime = runtime();
    let ghost = session("ghost");
    let before = denials(&runtime);
    let outcome = runtime.call_tool(&ghost, ToolRequest::new("echo", ECHO_INPUT), tick(1));
    let reason = assert_denied(&outcome, DenyCode::AclDenied);
    assert!(reason.contains("not open"), "{reason}");
    assert_one_more_denial(&runtime, before);
    assert_eq!(runtime.session_count(), 0);
    assert!(runtime.session(&ghost).is_none());
}

#[test]
fn rule5_the_permission_surface_is_read_only() {
    // Rule 5: this slice ships no self-improvement, and the shape of `Acl`/`Budget` is what keeps
    // a future one honest. There is no `&mut` accessor to widen either, so the only way to change
    // policy is to build a *new* value — which cannot be installed into a running runtime.
    let mut runtime = runtime_with(deny_all_acl(), 2, 1);
    let id = session("r5-a");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let widened = runtime.acl().clone().with_tool("echo").with_world_writes();
    assert_eq!(widened.len(), 1, "the copy is a new value");
    assert!(
        runtime.acl().is_empty(),
        "the runtime's own policy did not move"
    );

    let limits = *runtime.budget_limits();
    assert_eq!(limits.max_calls_per_session, 2);
    assert_eq!(limits.max_writes_per_session, 1);
    assert_eq!(
        limits.used_calls, 0,
        "the limits are a template, not a running tally"
    );

    // A tool sees only `ToolContext`; it holds no handle to the ACL, the budget or the trace.
    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(1));
    assert_denied(&outcome, DenyCode::AclDenied);
    assert!(
        runtime.acl().is_empty(),
        "a call cannot widen the policy it ran under"
    );
    assert_eq!(runtime.budget(&id).expect("budget").used_calls, 0);
}

#[test]
fn rule5_a_budget_is_a_copy_on_open_so_one_session_cannot_spend_another() {
    let mut runtime = runtime_with(permissive_acl(), 1, 1);
    let first = session("r5-b");
    let second = session("r5-c");
    runtime
        .open_session(first.clone(), tick(0))
        .expect("first opens");
    runtime
        .open_session(second.clone(), tick(0))
        .expect("second opens");

    assert!(
        runtime
            .call_tool(&first, ToolRequest::new("echo", ECHO_INPUT), tick(1))
            .was_permitted()
    );
    assert_denied(
        &runtime.call_tool(&first, ToolRequest::new("echo", ECHO_INPUT), tick(2)),
        DenyCode::BudgetExceeded,
    );
    assert_eq!(
        runtime.budget(&second).expect("budget").used_calls,
        0,
        "the second session still has its own budget"
    );
    assert!(
        runtime
            .call_tool(&second, ToolRequest::new("echo", ECHO_INPUT), tick(3))
            .was_permitted()
    );
}

#[test]
fn a_budget_built_from_limits_starts_with_nothing_spent() {
    let budget = Budget::new(3, 2);
    assert_eq!(budget.used_calls, 0);
    assert_eq!(budget.used_writes, 0);
    assert!(!budget.would_exceed(false));
    assert!(!budget.would_exceed(true));
    // An empty budget is not "unlimited": the very first call, read-only or writing, is refused.
    assert!(Budget::new(0, 0).would_exceed(false));
    assert!(Budget::new(0, 0).would_exceed(true));
    // A call allowance with no write allowance lets reads through and stops the first write.
    assert!(!Budget::new(1, 0).would_exceed(false));
    assert!(Budget::new(1, 0).would_exceed(true));
}
