//! Shared fixtures for the `agent-runtime` integration tests.
//!
//! The crate's own `test_support` module is crate-private on purpose, so these tests build their
//! tools from the *public* seam only — exactly what an out-of-tree tool author would have. A
//! fixture that cannot be written against the public API would mean the boundary is not usable.

#![allow(
    dead_code,
    reason = "shared fixture module: each test binary uses a subset"
)]

use agent_runtime::{
    Acl, AgentRuntime, AgentSessionId, AgentTool, Approval, ApprovalScope, Budget, ToolContext,
    ToolError, ToolOutput, ToolRegistry, ToolSpec,
};
use serde_json::Value;
use world_domain::Tick;

/// Schema of [`ECHO_SPEC`]: one required short string, no extra properties.
pub const ECHO_SCHEMA: &str = r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "echo",
  "description": "Repeat a message.",
  "type": "object",
  "properties": { "message": { "type": "string", "minLength": 1, "maxLength": 4096 } },
  "required": ["message"],
  "additionalProperties": false
}"#;

/// A read-only tool that nothing about it needs an approval.
pub static ECHO_SPEC: ToolSpec = ToolSpec {
    name: "echo",
    description: "Echo the message back to the caller.",
    requires_approval: false,
    writes_world: false,
    schema_json: ECHO_SCHEMA,
};

/// Schema of [`WRITE_SPEC`]: one required short string, no extra properties.
pub const WRITE_SCHEMA: &str = r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "spawn_entity",
  "type": "object",
  "properties": { "name": { "type": "string", "minLength": 1, "maxLength": 64 } },
  "required": ["name"],
  "additionalProperties": false
}"#;

/// A tool that mutates the world, so every rule about approvals applies to it.
pub static WRITE_SPEC: ToolSpec = ToolSpec {
    name: "spawn_entity",
    description: "Spawn one entity in the world.",
    requires_approval: true,
    writes_world: true,
    schema_json: WRITE_SCHEMA,
};

/// Schema of [`BOOM_SPEC`]: an empty object.
pub const BOOM_SCHEMA: &str = r#"{
  "type": "object",
  "properties": { "message": { "type": "string" } },
  "additionalProperties": false
}"#;

/// A tool that always fails, to exercise the "permitted but failed" outcome.
pub static BOOM_SPEC: ToolSpec = ToolSpec {
    name: "boom",
    description: "Always fails.",
    requires_approval: false,
    writes_world: false,
    schema_json: BOOM_SCHEMA,
};

/// Echoes `session`, `tick` and the message, so a test can prove the context was threaded.
pub struct Echo;

impl AgentTool for Echo {
    fn spec(&self) -> &'static ToolSpec {
        &ECHO_SPEC
    }

    fn call(&self, input: &Value, ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        let message = input
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("<missing>");
        Ok(ToolOutput::new(format!(
            "{}|{}|{}",
            ctx.session,
            ctx.tick.get(),
            message
        )))
    }
}

/// Reports whether an approval reached it, which must only happen for approved calls.
pub struct SpawnEntity;

impl AgentTool for SpawnEntity {
    fn spec(&self) -> &'static ToolSpec {
        &WRITE_SPEC
    }

    fn call(&self, input: &Value, ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        let name = input
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("<missing>");
        let approved = ctx.approval.is_some();
        Ok(ToolOutput::new(format!(
            "spawned {name} approved={approved}"
        )))
    }
}

/// Always returns a tool-level error.
pub struct Boom;

impl AgentTool for Boom {
    fn spec(&self) -> &'static ToolSpec {
        &BOOM_SPEC
    }

    fn call(&self, _input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        Err(ToolError::new("boom", "the tool deliberately failed"))
    }
}

/// A registry holding every fixture tool.
pub fn registry() -> ToolRegistry {
    let mut tools = ToolRegistry::new();
    tools.register(Box::new(Echo)).expect("echo registers");
    tools
        .register(Box::new(SpawnEntity))
        .expect("spawn_entity registers");
    tools.register(Box::new(Boom)).expect("boom registers");
    tools
}

/// An ACL that allows nothing at all: the default-deny baseline.
pub fn deny_all_acl() -> Acl {
    Acl::default()
}

/// The widest ACL these tests use: every fixture tool allowed, world writes granted.
pub fn permissive_acl() -> Acl {
    Acl::default()
        .with_tool(ECHO_SPEC.name)
        .with_tool(WRITE_SPEC.name)
        .with_tool(BOOM_SPEC.name)
        .with_world_writes()
}

/// A session id from a literal, panicking if the literal is invalid.
pub fn session(text: &str) -> AgentSessionId {
    AgentSessionId::try_new(text).expect("fixture session id is valid")
}

/// A runtime with the given policy and a budget large enough for the average test.
pub fn runtime_with(acl: Acl, calls: u32, writes: u32) -> AgentRuntime {
    AgentRuntime::new(acl, Budget::new(calls, writes), registry())
}

/// The common shape: permissive ACL, roomy budget.
pub fn runtime() -> AgentRuntime {
    runtime_with(permissive_acl(), 32, 8)
}

/// Tick shorthand.
pub fn tick(value: u64) -> Tick {
    Tick::new(value)
}

/// An approval covering `tool` over `[granted, expires)`.
pub fn approval(tool: &'static str, granted: u64, expires: u64, scope: ApprovalScope) -> Approval {
    Approval::new(tool, tick(granted), tick(expires), scope)
        .expect("fixture approval window is valid")
}

/// A one-shot approval for the write tool over `[10, 20)`.
pub fn write_approval() -> Approval {
    approval(WRITE_SPEC.name, 10, 20, ApprovalScope::OneShot)
}

/// The JSON input the write tool accepts.
pub const WRITE_INPUT: &str = r#"{"name":"tree"}"#;

/// The JSON input the echo tool accepts.
pub const ECHO_INPUT: &str = r#"{"message":"hello"}"#;
