//! 冻结的接缝：后续切片、UI 或审计方被允许依赖的类型。
//!
//! These tests fail if a field is renamed, reordered, added, or if a type changes shape (for
//! example if [`Decision`] were flattened into a `bool`). They are deliberately boring and
//! 故意逐字写：契约 `JOB-0011` §4 冻结此界面，因此测试把它拼出来。

mod common;

use agent_runtime::{
    Acl, AgentMessage, AgentRole, AgentRuntime, AgentSession, AgentSessionId, AgentTool, Approval,
    ApprovalScope, Budget, Decision, DenyCode, ToolCall, ToolContext, ToolOutput, ToolRegistry,
    ToolSpec, TraceEvent, TraceKind, encode_trace, trace_hash,
};
use std::fs;
use std::mem::size_of;
use std::path::Path;
use world_domain::Tick;

#[test]
fn the_frozen_structs_still_have_exactly_these_fields() {
    let id = AgentSessionId::try_new("frozen").expect("valid id");

    // 以点名每个字段的方式构造：改名或删除会编译失败，新增
    // 必填字段也会编译失败。
    let session = AgentSession {
        id: id.clone(),
        opened_at_tick: Tick::ZERO,
        closed_at_tick: None,
        messages: Vec::new(),
        next_sequence: 0,
    };
    assert_eq!(session.id, id);
    assert_eq!(session.next_sequence, 0);

    let message = AgentMessage {
        sequence: 0,
        role: AgentRole::User,
        text: "hi".to_owned(),
        tool_call: Some(ToolCall {
            tool: "echo".to_owned(),
            input_json: "{}".to_owned(),
        }),
    };
    let AgentMessage {
        sequence,
        role,
        text,
        tool_call,
    } = message;
    assert_eq!((sequence, role, text.as_str()), (0, AgentRole::User, "hi"));
    assert!(tool_call.is_some());

    let spec = ToolSpec {
        name: "frozen",
        description: "Frozen spec.",
        requires_approval: false,
        writes_world: false,
        schema_json: common::ECHO_SCHEMA,
    };
    let ToolSpec {
        name,
        description,
        requires_approval,
        writes_world,
        schema_json,
    } = spec;
    assert_eq!(name, "frozen");
    assert_eq!(description, "Frozen spec.");
    assert!(!requires_approval);
    assert!(!writes_world);
    assert_eq!(schema_json, common::ECHO_SCHEMA);

    let approval = Approval {
        tool: "spawn_entity",
        granted_at_tick: Tick::ZERO,
        expires_at_tick: Tick::new(10),
        scope: ApprovalScope::OneShot,
    };
    let Approval {
        tool,
        granted_at_tick,
        expires_at_tick,
        scope,
    } = approval;
    assert_eq!(tool, "spawn_entity");
    assert_eq!(granted_at_tick.get(), 0);
    assert_eq!(expires_at_tick.get(), 10);
    assert_eq!(scope, ApprovalScope::OneShot);

    let budget = Budget {
        max_calls_per_session: 2,
        max_writes_per_session: 1,
        used_calls: 0,
        used_writes: 0,
    };
    let Budget {
        max_calls_per_session,
        max_writes_per_session,
        used_calls,
        used_writes,
    } = budget;
    assert_eq!((max_calls_per_session, max_writes_per_session), (2, 1));
    assert_eq!((used_calls, used_writes), (0, 0));

    let event = TraceEvent {
        sequence: 0,
        tick: Tick::ZERO,
        kind: TraceKind::SessionOpened,
        detail: "session=frozen".to_owned(),
    };
    let TraceEvent {
        sequence,
        tick,
        kind,
        detail,
    } = event;
    assert_eq!(
        (sequence, tick.get(), kind),
        (0, 0, TraceKind::SessionOpened)
    );
    assert_eq!(detail, "session=frozen");

    let context = ToolContext {
        session: &id,
        tick: Tick::ZERO,
        approval: None,
    };
    assert_eq!(context.session.as_str(), "frozen");
    assert!(context.approval.is_none());

    let output = ToolOutput {
        text: "done".to_owned(),
    };
    assert_eq!(output.text, "done");
}

/// The field names of a struct declared in `src/<file>`, in declaration order.
///
/// `offset_of!` cannot pin declaration order: under the default `repr(Rust)` layout the compiler
/// is free to reorder fields, so the offsets only pin *layout*, not the contract's field order.
/// 声明顺序正是 serde 序列化的顺序，也是读者看到的顺序，因此它从
/// 源文本本身读取。
fn declared_fields(file: &str, declaration: &str) -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file);
    let text =
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let marker = format!("pub struct {declaration} {{");
    let start = text
        .find(&marker)
        .unwrap_or_else(|| panic!("{declaration} is declared in {file}"));
    let body = &text[start + marker.len()..];
    let end = body
        .find("\n}")
        .unwrap_or_else(|| panic!("{declaration} has a closing brace"));
    body[..end]
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix("pub ")?;
            // `pub(crate)` fields still count; they are part of the same order.
            let rest = rest.strip_prefix("(crate) ").unwrap_or(rest);
            let name = rest.split(':').next()?.trim();
            (!name.is_empty()).then(|| name.to_owned())
        })
        .collect()
}

#[test]
fn the_frozen_structs_keep_their_declaration_order() {
    // The contract freezes field *order* (it is what serde writes and what a reader of the
    // contract expects), so a reordering commit has to break a test.
    for (file, declaration, expected) in [
        (
            "session.rs",
            "AgentSession",
            &[
                "id",
                "opened_at_tick",
                "closed_at_tick",
                "messages",
                "next_sequence",
            ][..],
        ),
        (
            "message.rs",
            "AgentMessage",
            &["sequence", "role", "text", "tool_call"][..],
        ),
        (
            "tool.rs",
            "ToolSpec",
            &[
                "name",
                "description",
                "requires_approval",
                "writes_world",
                "schema_json",
            ][..],
        ),
        (
            "tool.rs",
            "ToolContext<'a>",
            &["session", "tick", "approval"][..],
        ),
        ("tool.rs", "ToolOutput", &["text"][..]),
        (
            "approval.rs",
            "Approval",
            &["tool", "granted_at_tick", "expires_at_tick", "scope"][..],
        ),
        (
            "budget.rs",
            "Budget",
            &[
                "max_calls_per_session",
                "max_writes_per_session",
                "used_calls",
                "used_writes",
            ][..],
        ),
        (
            "trace.rs",
            "TraceEvent",
            &["sequence", "tick", "kind", "detail"][..],
        ),
    ] {
        assert_eq!(
            declared_fields(file, declaration),
            expected,
            "{declaration} in src/{file} must keep the contract's field order"
        );
    }
}

#[test]
fn decision_is_an_enum_carrying_a_code_and_a_reason_not_a_bool() {
    let allow = Decision::Allow;
    let deny = Decision::Deny {
        code: DenyCode::AclDenied,
        reason: "not on the list".to_owned(),
    };

    assert!(allow.is_allowed());
    assert_eq!(allow.code(), None);
    assert!(!deny.is_allowed());
    assert_eq!(deny.code(), Some(DenyCode::AclDenied));
    assert_eq!(deny.reason(), Some("not on the list"));

    match &deny {
        Decision::Allow => panic!("a denial must not match the allow arm"),
        Decision::Deny { code, reason } => {
            assert_eq!(*code, DenyCode::AclDenied);
            assert_eq!(reason, "not on the list");
        }
    }
    assert!(
        size_of::<Decision>() > size_of::<bool>(),
        "Decision carries a reason, so it cannot be a bool"
    );
    assert_eq!(
        Decision::allow().to_string(),
        "allow",
        "the allow arm renders as a word, not a number"
    );
    assert!(deny.to_string().contains("acl_denied"));
}

#[test]
fn deny_code_has_exactly_the_seven_frozen_variants() {
    assert_eq!(DenyCode::ALL.len(), 7);
    let names: Vec<&str> = DenyCode::ALL.iter().map(|code| code.as_str()).collect();
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        unique.len(),
        7,
        "the wire names must be distinct: {names:?}"
    );

    // 把每个变体拼出来意味着改名或删除会在此处成为编译错误。
    let spelled = [
        DenyCode::UnknownTool,
        DenyCode::NotApproved,
        DenyCode::AclDenied,
        DenyCode::BudgetExceeded,
        DenyCode::SchemaInvalid,
        DenyCode::UntrustedInput,
        DenyCode::WorldWriteForbidden,
    ];
    assert_eq!(spelled, DenyCode::ALL);
    for (code, name) in DenyCode::ALL.iter().zip(names.iter()) {
        assert_eq!(code.to_string(), *name, "Display and as_str must agree");
    }
    assert_eq!(DenyCode::UnknownTool.as_str(), "unknown_tool");
    assert_eq!(DenyCode::NotApproved.as_str(), "not_approved");
    assert_eq!(DenyCode::AclDenied.as_str(), "acl_denied");
    assert_eq!(DenyCode::BudgetExceeded.as_str(), "budget_exceeded");
    assert_eq!(DenyCode::SchemaInvalid.as_str(), "schema_invalid");
    assert_eq!(DenyCode::UntrustedInput.as_str(), "untrusted_input");
    assert_eq!(
        DenyCode::WorldWriteForbidden.as_str(),
        "world_write_forbidden"
    );
}

#[test]
fn trace_hash_keeps_its_frozen_signature() {
    // 赋值给显式 fn 指针钉住签名：元数、无接收者，以及
    // 契约点名的 `[u8; 32]` 返回类型。
    let hasher: fn(&[TraceEvent]) -> [u8; 32] = trace_hash;
    let encoder: fn(&[TraceEvent]) -> Vec<u8> = encode_trace;
    let empty: &[TraceEvent] = &[];
    assert_eq!(hasher(empty), hasher(empty));
    assert_eq!(
        encoder(empty).len(),
        agent_runtime::TRACE_ENCODING_TAG.len() + 8
    );
}

#[test]
fn the_agent_tool_trait_is_object_safe_and_gets_its_context_by_reference() {
    let mut runtime = AgentRuntime::new(
        Acl::default().with_tool("echo"),
        Budget::new(4, 0),
        common::registry(),
    );
    let id = AgentSessionId::try_new("object-safe").expect("valid id");
    runtime
        .open_session(id.clone(), Tick::ZERO)
        .expect("session opens");
    let outcome = runtime.call_tool(
        &id,
        agent_runtime::ToolRequest::new("echo", common::ECHO_INPUT),
        Tick::new(1),
    );
    assert!(outcome.was_permitted());

    // The trait is used as `Box<dyn AgentTool>` inside the registry; if it stopped being
    // object-safe 的话，本测试就无法编译。
    let boxed: Box<dyn AgentTool> = Box::new(common::Echo);
    let mut registry = ToolRegistry::new();
    registry.register(boxed).expect("a boxed tool registers");
    assert_eq!(registry.len(), 1);
    assert!(registry.get("echo").is_some());
    let spec: &'static ToolSpec = registry.spec("echo").expect("spec is stored statically");
    assert_eq!(spec.name, "echo");
    assert_eq!(registry.specs().count(), 1);
}
