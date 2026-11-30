//! `agent-runtime` 集成测试的共享夹具。
//!
//! 这个 crate 自己的 `test_support` 模块故意是 crate 私有的，所以这些测试自己构建
//! tools from the *public* seam only — exactly what an out-of-tree tool author would have. A
//! 无法针对公开 API 写出的夹具，意味着这个边界不可用。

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

/// [`ECHO_SPEC`] 的 schema：一个必填短字符串，不允许额外属性。
pub const ECHO_SCHEMA: &str = r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "echo",
  "description": "Repeat a message.",
  "type": "object",
  "properties": { "message": { "type": "string", "minLength": 1, "maxLength": 4096 } },
  "required": ["message"],
  "additionalProperties": false
}"#;

/// 一个只读工具，它不需要任何审批。
pub static ECHO_SPEC: ToolSpec = ToolSpec {
    name: "echo",
    description: "Echo the message back to the caller.",
    requires_approval: false,
    writes_world: false,
    schema_json: ECHO_SCHEMA,
};

/// [`WRITE_SPEC`] 的 schema：一个必填短字符串，不允许额外属性。
pub const WRITE_SCHEMA: &str = r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "spawn_entity",
  "type": "object",
  "properties": { "name": { "type": "string", "minLength": 1, "maxLength": 64 } },
  "required": ["name"],
  "additionalProperties": false
}"#;

/// 一个会改动世界的工具，所以所有关于审批的规则都适用于它。
pub static WRITE_SPEC: ToolSpec = ToolSpec {
    name: "spawn_entity",
    description: "Spawn one entity in the world.",
    requires_approval: true,
    writes_world: true,
    schema_json: WRITE_SCHEMA,
};

/// [`BOOM_SPEC`] 的 schema：空对象。
pub const BOOM_SCHEMA: &str = r#"{
  "type": "object",
  "properties": { "message": { "type": "string" } },
  "additionalProperties": false
}"#;

/// 一个总是失败的工具，用来走“已许可但失败”的结果。
pub static BOOM_SPEC: ToolSpec = ToolSpec {
    name: "boom",
    description: "Always fails.",
    requires_approval: false,
    writes_world: false,
    schema_json: BOOM_SCHEMA,
};

/// 回显 `session`、`tick` 和消息，让测试能证明上下文被贯穿传递了。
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

/// 报告审批有没有到达它，而这只应发生在已批准的调用上。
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

/// 总是返回工具级错误。
pub struct Boom;

impl AgentTool for Boom {
    fn spec(&self) -> &'static ToolSpec {
        &BOOM_SPEC
    }

    fn call(&self, _input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        Err(ToolError::new("boom", "the tool deliberately failed"))
    }
}

/// 一个持有全部夹具工具的注册表。
pub fn registry() -> ToolRegistry {
    let mut tools = ToolRegistry::new();
    tools.register(Box::new(Echo)).expect("echo registers");
    tools
        .register(Box::new(SpawnEntity))
        .expect("spawn_entity registers");
    tools.register(Box::new(Boom)).expect("boom registers");
    tools
}

/// 一个什么都不允许的 ACL：默认拒绝的基线。
pub fn deny_all_acl() -> Acl {
    Acl::default()
}

/// 这些测试用的最宽 ACL：允许每个夹具工具，授予世界写入。
pub fn permissive_acl() -> Acl {
    Acl::default()
        .with_tool(ECHO_SPEC.name)
        .with_tool(WRITE_SPEC.name)
        .with_tool(BOOM_SPEC.name)
        .with_world_writes()
}

/// 从一个字面量得到的 session id，字面量非法则 panic。
pub fn session(text: &str) -> AgentSessionId {
    AgentSessionId::try_new(text).expect("fixture session id is valid")
}

/// 一个带给定策略、预算足够一般测试使用的 runtime。
pub fn runtime_with(acl: Acl, calls: u32, writes: u32) -> AgentRuntime {
    AgentRuntime::new(acl, Budget::new(calls, writes), registry())
}

/// 常见形态：宽松 ACL、充裕预算。
pub fn runtime() -> AgentRuntime {
    runtime_with(permissive_acl(), 32, 8)
}

/// tick 简写。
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

/// write 工具接受的 JSON 输入。
pub const WRITE_INPUT: &str = r#"{"name":"tree"}"#;

/// echo 工具接受的 JSON 输入。
pub const ECHO_INPUT: &str = r#"{"message":"hello"}"#;
