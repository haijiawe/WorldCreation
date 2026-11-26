//! Tool declarations, the tool trait, and the registry that validates them at startup.
//!
//! # A tool sees almost nothing
//!
//! [`AgentTool::call`] receives the parsed arguments and a [`ToolContext`] holding three things:
//! which session is calling, the current tick, and — only when this call passed an approval
//! gate — the approval. It does not receive the runtime, the ACL, the budget, the trace, or the
//! session's messages. That is deliberate: `docs/08-security-capabilities.md` §6 requires that
//! neither the model nor a tool can widen its own authority, and the cheapest way to guarantee
//! that is to never hand out a handle that could.
//!
//! # Startup validation
//!
//! [`ToolRegistry::register`] is the only way a tool enters the runtime, and it validates at
//! that moment:
//!
//! * the name is lowercase snake_case, non-empty, and at most [`MAX_TOOL_NAME_LEN`] bytes;
//! * the description is non-empty and at most [`MAX_TOOL_DESCRIPTION_BYTES`] bytes;
//! * `schema_json` parses into a [`Schema`] this runtime can enforce — a broken schema fails
//!   registration rather than every later call;
//! * `writes_world` implies `requires_approval`, per contract §4 ("true 的工具一律需要审批").
//!
//! A registry is built before any session exists, so registration failures are startup
//! failures: they happen once, loudly, instead of surfacing as a denial in the middle of a
//! conversation.

use core::fmt;
use std::collections::BTreeMap;

use serde_json::Value;
use world_domain::Tick;

use crate::approval::Approval;
use crate::error::{AgentError, ToolError};
use crate::schema::Schema;
use crate::session::AgentSessionId;

/// Maximum length of a tool name in bytes.
pub const MAX_TOOL_NAME_LEN: usize = 64;

/// Maximum length of a tool description in bytes.
pub const MAX_TOOL_DESCRIPTION_BYTES: usize = 1024;

/// What a tool declares about itself.
///
/// The contract freezes these five fields in this order. Two of them carry policy, not
/// documentation: `requires_approval` and `writes_world` are read by the dispatch path on every
/// call, so a tool cannot change its own approval requirements at run time — they are
/// `&'static` values baked into the binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolSpec {
    /// Unique tool name, lowercase snake_case: `spawn_entity`, not `SpawnEntity`.
    pub name: &'static str,
    /// One paragraph an approval prompt can show. Not interpreted.
    pub description: &'static str,
    /// Whether a call needs an approval that is in effect at the call's tick.
    pub requires_approval: bool,
    /// Whether a call may change the world. Always implies `requires_approval`, and needs the
    /// ACL to allow world writes as well.
    pub writes_world: bool,
    /// JSON Schema text for the arguments, validated by [`ToolRegistry::register`].
    pub schema_json: &'static str,
}

impl ToolSpec {
    /// Whether this tool needs an approval at all.
    ///
    /// `writes_world` implies `requires_approval` and registration enforces it, but the
    /// dispatch path checks this widened predicate anyway: defence in depth for a spec that was
    /// constructed by hand and never registered.
    #[must_use]
    pub const fn needs_approval(&self) -> bool {
        self.requires_approval || self.writes_world
    }
}

/// What a tool produced.
///
/// This slice has no structured output channel: the result is text that the runtime appends to
/// the session as a [`AgentRole::Tool`](crate::AgentRole) message, so the transcript stays the
/// single record of what happened. A later slice that needs typed results should add a field
/// here rather than inventing a side channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    /// The result text shown to the agent and recorded in the transcript.
    pub text: String,
}

impl ToolOutput {
    /// Build an output from its text.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }

    /// The result text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// What a tool is told about the call it is serving.
///
/// The contract freezes these three fields. `approval` is `Some` only when this call actually
/// passed an approval gate — a tool must not read "no approval" as "approval was waived and I
/// may do more".
#[derive(Debug, Clone, Copy)]
pub struct ToolContext<'a> {
    /// The session the call belongs to.
    pub session: &'a AgentSessionId,
    /// The tick the call is attributed to, taken from the host's logical clock.
    pub tick: Tick,
    /// The approval that authorised this call, if one was required and found valid.
    pub approval: Option<&'a Approval>,
}

impl<'a> ToolContext<'a> {
    /// Build a context. The runtime does this; tools only read it.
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

/// One callable tool.
///
/// Implementations are stateless with respect to policy: they cannot see the ACL, the budget or
/// the trace, and they must not panic (a panic unwinds out of the runtime; the trace has already
/// recorded the attempt, but the caller gets no [`ToolOutput`]).
pub trait AgentTool {
    /// The tool's frozen declaration.
    fn spec(&self) -> &'static ToolSpec;

    /// Run the tool on already-validated arguments.
    ///
    /// By the time this is called the name is known, the arguments parsed, depth-checked and
    /// schema-validated, the budget reserved, the ACL consulted and any approval verified.
    /// A tool therefore only needs to handle its own domain failures.
    fn call(&self, input: &Value, ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError>;
}

/// A tool plus the schema parsed from its spec at registration.
struct RegisteredTool {
    tool: Box<dyn AgentTool>,
    schema: Schema,
}

/// The startup registry: name to tool, with each schema already validated.
pub struct ToolRegistry {
    tools: BTreeMap<&'static str, RegisteredTool>,
}

impl ToolRegistry {
    /// An empty registry. Every call is [`DenyCode::UnknownTool`](crate::DenyCode::UnknownTool)
    /// until something is registered.
    #[must_use]
    pub fn new() -> Self {
        Self {
            tools: BTreeMap::new(),
        }
    }

    /// Validate and register one tool.
    ///
    /// # Errors
    ///
    /// * [`AgentError::InvalidToolSpec`] when the name, description or schema is unusable, or
    ///   when `writes_world` is set without `requires_approval`;
    /// * [`AgentError::DuplicateTool`] when the name is already registered (a duplicate would
    ///   make "which implementation ran" unanswerable from the trace alone).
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

    /// Look a tool up by name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&dyn AgentTool> {
        self.tools.get(name).map(|entry| entry.tool.as_ref())
    }

    /// The validated schema for a registered tool.
    #[must_use]
    pub fn schema(&self, name: &str) -> Option<&Schema> {
        self.tools.get(name).map(|entry| &entry.schema)
    }

    /// The frozen spec for a registered tool.
    #[must_use]
    pub fn spec(&self, name: &str) -> Option<&'static ToolSpec> {
        self.tools.get(name).map(|entry| entry.tool.spec())
    }

    /// Every registered spec, in name order. Read-only view for diagnostics and UI.
    pub fn specs(&self) -> impl Iterator<Item = &'static ToolSpec> + '_ {
        self.tools.values().map(|entry| entry.tool.spec())
    }

    /// How many tools are registered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tools.len()
    }

    /// Whether nothing is registered.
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

/// Validate a spec and return the schema it declares.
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

/// Whether `name` is `[a-z][a-z0-9_]{0,63}`.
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
    //! Tool fixtures shared by this module's tests and the integration tests' helpers.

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
