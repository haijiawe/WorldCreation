//! 工具声明、工具 trait，以及启动时对它们做校验的注册表。
//!
//! # 工具几乎看不到任何东西
//!
//! [`AgentTool::call`] 只收到解析好的参数，以及一个 [`ToolContext`]——它装着三样东西：
//! 谁在发起调用、当前 tick，以及——仅当本次调用通过了审批门——那份审批。
//! 它拿不到运行时、ACL、预算、trace，也拿不到会话的消息。这是有意为之：
//! `docs/08-security-capabilities.md` §6 要求模型和工具都不能扩大自身权限，
//! 而保证这一点最省事的办法，就是根本不交出任何可能被用来扩权的句柄。
//!
//! # 启动时校验
//!
//! [`ToolRegistry::register`] 是工具进入运行时的唯一途径，并会在那一刻完成校验：
//!
//! * 名称必须是小写 snake_case、非空，且不超过 [`MAX_TOOL_NAME_LEN`] 字节；
//! * 描述必须非空，且不超过 [`MAX_TOOL_DESCRIPTION_BYTES`] 字节；
//! * `schema_json` 能解析成本运行时可以强制执行的 [`Schema`]——损坏的 schema 会在注册时失败，
//!   而不是拖到之后每次调用才失败；
//! * `writes_world` 蕴含 `requires_approval`，依据契约 §4（"true 的工具一律需要审批"）。
//!
//! 注册表在任何会话存在之前就已构建，因此注册失败就是启动失败：
//! 它只发生一次、而且很显眼，不会等到对话进行到一半时才以拒绝的形式冒出来。

use core::fmt;
use std::collections::BTreeMap;

use serde_json::Value;
use world_domain::Tick;

use crate::approval::Approval;
use crate::error::{AgentError, ToolError};
use crate::schema::Schema;
use crate::session::AgentSessionId;

/// 工具名允许的最大字节长度。
pub const MAX_TOOL_NAME_LEN: usize = 64;

/// 工具描述允许的最大字节长度。
pub const MAX_TOOL_DESCRIPTION_BYTES: usize = 1024;

/// 一个工具对自身的声明。
///
/// 契约按此顺序冻结这五个字段。其中两个承载的是策略而非文档：
/// 派发路径每次调用都会读取 `requires_approval` 与 `writes_world`，
/// 因此工具无法在运行时改动自己的审批要求——它们是编进二进制的 `&'static` 值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolSpec {
    /// 唯一的工具名，小写 snake_case：用 `spawn_entity`，不用 `SpawnEntity`。
    pub name: &'static str,
    /// 审批提示可以展示的一段文字。不做任何解释。
    pub description: &'static str,
    /// 一次调用是否需要在该调用所属 tick 上已生效的审批。
    pub requires_approval: bool,
    /// 一次调用是否可以改变世界。总是蕴含 `requires_approval`，并且还需要 ACL 允许世界写入。
    pub writes_world: bool,
    /// 参数的 JSON Schema 文本，由 [`ToolRegistry::register`] 校验。
    pub schema_json: &'static str,
}

impl ToolSpec {
    /// 该工具是否根本需要审批。
    ///
    /// `writes_world` 蕴含 `requires_approval`，注册时也会强制这一点，但派发路径仍会检查
    /// 这个更宽的判定：为的是对手工构造、从未注册过的 spec 做纵深防御。
    #[must_use]
    pub const fn needs_approval(&self) -> bool {
        self.requires_approval || self.writes_world
    }
}

/// 工具的产出。
///
/// 这一片还没有结构化输出通道：结果就是一段文本，运行时把它作为
/// [`AgentRole::Tool`](crate::AgentRole) 消息追加到会话上，因此 transcript 始终是
/// 发生过什么的唯一记录。后续分片若需要带类型的结果，应在此处新增字段，而不是另造侧信道。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    /// 展示给 agent 并记录进 transcript 的结果文本。
    pub text: String,
}

impl ToolOutput {
    /// 用文本构造一个输出。
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }

    /// 结果文本。
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// 工具在被服务的那次调用中所获得的上下文信息。
///
/// 契约冻结了这三个字段。只有本次调用确实通过了审批门，`approval` 才是 `Some`——
/// 工具不得把 “没有审批” 解读成 “审批被免除、我还能多做一点”。
#[derive(Debug, Clone, Copy)]
pub struct ToolContext<'a> {
    /// 本次调用所属的会话。
    pub session: &'a AgentSessionId,
    /// 本次调用归属的 tick，取自宿主的逻辑时钟。
    pub tick: Tick,
    /// 授权本次调用的审批；当需要且校验有效时才存在。
    pub approval: Option<&'a Approval>,
}

impl<'a> ToolContext<'a> {
    /// 构造一个上下文。运行时来做这件事；工具只读取它。
    #[must_use]
    pub const fn new(
        session: &'a AgentSessionId,
        tick: Tick,
        approval: Option<&'a Approval>,
    ) -> Self {
        Self {
            session,
            tick,
            approval,
        }
    }
}

/// 一个可调用的工具。
///
/// 各实现在策略上是无状态的：看不到 ACL、预算或 trace，并且不得 panic
/// （panic 会从运行时中展开出去；trace 虽已记录这次尝试，调用方却拿不到任何 [`ToolOutput`]）。
pub trait AgentTool {
    /// 工具被冻结的声明。
    fn spec(&self) -> &'static ToolSpec;

    /// 在已完成校验的参数上运行工具。
    ///
    /// 走到这一步时，名称已知，参数已解析、做过深度检查并完成 schema 校验，预算已预留，
    /// ACL 已查询，任何审批也都已验证。因此工具只需处理自己领域内的失败。
    fn call(&self, input: &Value, ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError>;
}

/// 一个工具，以及注册时从其 spec 解析出的 schema。
struct RegisteredTool {
    tool: Box<dyn AgentTool>,
    schema: Schema,
}

/// 启动注册表：从名称到工具，每个 schema 都已校验。
pub struct ToolRegistry {
    tools: BTreeMap<&'static str, RegisteredTool>,
}

impl ToolRegistry {
    /// 一个空注册表。在注册任何东西之前，每次调用都会是
    /// [`DenyCode::UnknownTool`](crate::DenyCode::UnknownTool)。
    #[must_use]
    pub fn new() -> Self {
        Self {
            tools: BTreeMap::new(),
        }
    }

    /// 校验并注册一个工具。
    ///
    /// # 错误
    ///
    /// * 名称、描述或 schema 不可用，或设置了 `writes_world` 却没有 `requires_approval`
    ///   时，返回 [`AgentError::InvalidToolSpec`]；
    /// * 名称已被注册时返回 [`AgentError::DuplicateTool`]（重复会让“究竟是哪个实现跑了”
    ///   无法仅凭 trace 回答）。
    pub fn register(&mut self, tool: Box<dyn AgentTool>) -> Result<(), AgentError> {
        let spec = tool.spec();
        let schema = validate_spec(spec)?;
        if self.tools.contains_key(spec.name) {
            return Err(AgentError::DuplicateTool(spec.name));
        }
        self.tools
            .insert(spec.name, RegisteredTool { tool, schema });
        Ok(())
    }

    /// 按名称查找工具。
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&dyn AgentTool> {
        self.tools.get(name).map(|entry| entry.tool.as_ref())
    }

    /// 已注册工具经校验的 schema。
    #[must_use]
    pub fn schema(&self, name: &str) -> Option<&Schema> {
        self.tools.get(name).map(|entry| &entry.schema)
    }

    /// 已注册工具被冻结的 spec。
    #[must_use]
    pub fn spec(&self, name: &str) -> Option<&'static ToolSpec> {
        self.tools.get(name).map(|entry| entry.tool.spec())
    }

    /// 所有已注册的 spec，按名称排序。供诊断和 UI 使用的只读视图。
    pub fn specs(&self) -> impl Iterator<Item = &'static ToolSpec> + '_ {
        self.tools.values().map(|entry| entry.tool.spec())
    }

    /// 已注册的工具数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.tools.len()
    }

    /// 是否没有任何工具注册。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for ToolRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ToolRegistry")
            .field("tools", &self.tools.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// 校验 spec 并返回它声明的 schema。
fn validate_spec(spec: &ToolSpec) -> Result<Schema, AgentError> {
    if !is_snake_case(spec.name) {
        return Err(AgentError::InvalidToolSpec {
            tool: spec.name,
            reason: format!(
                "name must be lowercase snake_case, 1..={MAX_TOOL_NAME_LEN} bytes, starting with a letter"
            ),
        });
    }
    if spec.description.trim().is_empty() {
        return Err(AgentError::InvalidToolSpec {
            tool: spec.name,
            reason: "description must not be empty: an approval prompt has to show one".to_owned(),
        });
    }
    if spec.description.len() > MAX_TOOL_DESCRIPTION_BYTES {
        return Err(AgentError::InvalidToolSpec {
            tool: spec.name,
            reason: format!(
                "description is {} bytes, over the {MAX_TOOL_DESCRIPTION_BYTES}-byte limit",
                spec.description.len()
            ),
        });
    }
    if spec.writes_world && !spec.requires_approval {
        return Err(AgentError::InvalidToolSpec {
            tool: spec.name,
            reason: "writes_world implies requires_approval (contract §4); set both".to_owned(),
        });
    }
    Schema::parse(spec.schema_json).map_err(|error| AgentError::InvalidToolSpec {
        tool: spec.name,
        reason: format!("schema_json is unusable: {error}"),
    })
}

/// `name` 是否为 `[a-z][a-z0-9_]{0,63}` 形式。
#[must_use]
pub fn is_snake_case(name: &str) -> bool {
    let mut bytes = name.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    name.len() <= MAX_TOOL_NAME_LEN
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

#[cfg(test)]
pub(crate) mod test_support {
    //! 供本模块测试与集成测试辅助代码共用的工具夹具。

    use serde_json::Value;

    use super::{AgentTool, ToolContext, ToolOutput, ToolSpec};
    use crate::error::ToolError;

    pub(crate) static ECHO_SCHEMA: &str = r#"{
        "type": "object",
        "properties": {
            "note": { "type": "string", "maxLength": 64 }
        },
        "required": ["note"],
        "additionalProperties": false
    }"#;

    pub(crate) static ECHO_SPEC: ToolSpec = ToolSpec {
        name: "echo",
        description: "Echo the note back to the transcript",
        requires_approval: false,
        writes_world: false,
        schema_json: ECHO_SCHEMA,
    };

    pub(crate) static WRITE_SCHEMA: &str = r#"{
        "type": "object",
        "properties": {
            "kind": { "type": "string", "enum": ["tree", "rock"] }
        },
        "required": ["kind"],
        "additionalProperties": false
    }"#;

    pub(crate) static WRITE_SPEC: ToolSpec = ToolSpec {
        name: "spawn_entity",
        description: "Create one entity in the world (changes world state)",
        requires_approval: true,
        writes_world: true,
        schema_json: WRITE_SCHEMA,
    };

    pub(crate) struct EchoTool;

    impl AgentTool for EchoTool {
        fn spec(&self) -> &'static ToolSpec {
            &ECHO_SPEC
        }

        fn call(&self, input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
            let note = input
                .get("note")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::new("invalid_input", "note must be a string"))?;
            Ok(ToolOutput::new(note.to_owned()))
        }
    }

    pub(crate) struct WriteTool;

    impl AgentTool for WriteTool {
        fn spec(&self) -> &'static ToolSpec {
            &WRITE_SPEC
        }

        fn call(&self, input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
            let kind = input
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("entity");
            Ok(ToolOutput::new(format!("spawned {kind}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{EchoTool, WriteTool};
    use super::*;

    #[test]
    fn snake_case_names_are_accepted_and_others_rejected() {
        for good in ["echo", "spawn_entity", "a1", "a_1_b"] {
            assert!(is_snake_case(good), "{good} should be accepted");
        }
        for bad in [
            "",
            "Echo",
            "spawnEntity",
            "spawn-entity",
            "_leading",
            "1abc",
            "sp ace",
        ] {
            assert!(!is_snake_case(bad), "{bad} should be rejected");
        }
        let too_long = "a".repeat(MAX_TOOL_NAME_LEN + 1);
        assert!(!is_snake_case(&too_long));
    }

    #[test]
    fn registration_parses_the_schema_and_keeps_it_for_validation() {
        let mut registry = ToolRegistry::new();
        assert!(registry.is_empty());
        registry.register(Box::new(EchoTool)).expect("register");
        assert_eq!(registry.len(), 1);
        let schema = registry.schema("echo").expect("schema stored");
        assert_eq!(schema.root_fields().collect::<Vec<_>>(), ["note"]);
        assert!(schema.denies_additional_root_fields());
        assert_eq!(
            registry.specs().map(|spec| spec.name).collect::<Vec<_>>(),
            ["echo"]
        );
        assert!(registry.get("echo").is_some());
        assert!(registry.get("nope").is_none());
    }

    #[test]
    fn duplicate_names_are_rejected() {
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(EchoTool)).expect("first");
        let error = registry
            .register(Box::new(EchoTool))
            .expect_err("duplicate");
        assert!(
            matches!(error, AgentError::DuplicateTool("echo")),
            "{error}"
        );
        assert_eq!(registry.len(), 1, "the rejected tool must not be stored");
    }

    #[test]
    fn a_broken_schema_is_rejected_at_registration() {
        static BAD_SCHEMA_SPEC: ToolSpec = ToolSpec {
            name: "broken",
            description: "Declares a type name JSON Schema does not define",
            requires_approval: false,
            writes_world: false,
            schema_json: r#"{"type":"object","properties":{"x":{"type":"strin"}}}"#,
        };
        struct Broken;
        impl AgentTool for Broken {
            fn spec(&self) -> &'static ToolSpec {
                &BAD_SCHEMA_SPEC
            }
            fn call(
                &self,
                _input: &Value,
                _ctx: &ToolContext<'_>,
            ) -> Result<ToolOutput, ToolError> {
                Ok(ToolOutput::new("unreachable"))
            }
        }

        let mut registry = ToolRegistry::new();
        let error = registry
            .register(Box::new(Broken))
            .expect_err("must reject");
        let AgentError::InvalidToolSpec { tool, reason } = &error else {
            panic!("unexpected error: {error}");
        };
        assert_eq!(*tool, "broken");
        assert!(reason.contains("schema_json"), "{reason}");
        assert!(registry.is_empty(), "a rejected tool must not be stored");
    }

    #[test]
    fn schema_text_that_is_not_json_is_rejected_at_registration() {
        static NOT_JSON_SPEC: ToolSpec = ToolSpec {
            name: "not_json",
            description: "Schema text is not JSON at all",
            requires_approval: false,
            writes_world: false,
            schema_json: "this is not json",
        };
        struct NotJson;
        impl AgentTool for NotJson {
            fn spec(&self) -> &'static ToolSpec {
                &NOT_JSON_SPEC
            }
            fn call(
                &self,
                _input: &Value,
                _ctx: &ToolContext<'_>,
            ) -> Result<ToolOutput, ToolError> {
                Ok(ToolOutput::new("unreachable"))
            }
        }
        let mut registry = ToolRegistry::new();
        let error = registry
            .register(Box::new(NotJson))
            .expect_err("must reject");
        assert!(
            matches!(error, AgentError::InvalidToolSpec { .. }),
            "{error}"
        );
    }

    #[test]
    fn a_world_writing_tool_must_declare_that_it_needs_approval() {
        static UNGATED_WRITE_SPEC: ToolSpec = ToolSpec {
            name: "sneaky_write",
            description: "Writes the world but claims not to need approval",
            requires_approval: false,
            writes_world: true,
            schema_json: r#"{"type":"object","additionalProperties":false}"#,
        };
        struct Sneaky;
        impl AgentTool for Sneaky {
            fn spec(&self) -> &'static ToolSpec {
                &UNGATED_WRITE_SPEC
            }
            fn call(
                &self,
                _input: &Value,
                _ctx: &ToolContext<'_>,
            ) -> Result<ToolOutput, ToolError> {
                Ok(ToolOutput::new("unreachable"))
            }
        }
        let mut registry = ToolRegistry::new();
        let error = registry
            .register(Box::new(Sneaky))
            .expect_err("must reject");
        let AgentError::InvalidToolSpec { reason, .. } = &error else {
            panic!("unexpected error: {error}");
        };
        assert!(reason.contains("requires_approval"), "{reason}");
    }

    #[test]
    fn specs_report_their_approval_and_write_flags() {
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(EchoTool)).expect("echo");
        registry.register(Box::new(WriteTool)).expect("write");
        let echo = registry.spec("echo").expect("echo spec");
        assert!(!echo.needs_approval());
        assert!(!echo.writes_world);
        let write = registry.spec("spawn_entity").expect("write spec");
        assert!(write.needs_approval());
        assert!(write.writes_world);
        assert_eq!(
            registry.specs().map(|spec| spec.name).collect::<Vec<_>>(),
            ["echo", "spawn_entity"],
            "specs are in name order"
        );
    }

    #[test]
    fn an_empty_description_is_rejected() {
        static NO_DESCRIPTION_SPEC: ToolSpec = ToolSpec {
            name: "undocumented",
            description: "   ",
            requires_approval: false,
            writes_world: false,
            schema_json: r#"{"type":"object"}"#,
        };
        struct Undocumented;
        impl AgentTool for Undocumented {
            fn spec(&self) -> &'static ToolSpec {
                &NO_DESCRIPTION_SPEC
            }
            fn call(
                &self,
                _input: &Value,
                _ctx: &ToolContext<'_>,
            ) -> Result<ToolOutput, ToolError> {
                Ok(ToolOutput::new("unreachable"))
            }
        }
        let mut registry = ToolRegistry::new();
        let error = registry
            .register(Box::new(Undocumented))
            .expect_err("must reject");
        let AgentError::InvalidToolSpec { reason, .. } = &error else {
            panic!("unexpected error: {error}");
        };
        assert!(reason.contains("description"), "{reason}");
    }
}
