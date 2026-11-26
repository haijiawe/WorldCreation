//! Tool registration and the permitted path: what happens when every gate lets a call through.

mod common;

use agent_runtime::{
    AgentError, AgentRole, AgentTool, Schema, ToolError, ToolOutcome, ToolRegistry, ToolRequest,
    ToolSpec,
};
use common::{ECHO_INPUT, ECHO_SCHEMA, WRITE_SPEC, registry, runtime, session, tick};

/// A spec whose `schema_json` is not JSON at all.
static BROKEN_SCHEMA_SPEC: ToolSpec = ToolSpec {
    name: "broken",
    description: "Declares a schema that does not parse.",
    requires_approval: false,
    writes_world: false,
    schema_json: "{\"type\": \"object\",",
};

/// A spec that writes the world but forgot to ask for an approval.
static UNAPPROVED_WRITE_SPEC: ToolSpec = ToolSpec {
    name: "sneaky_write",
    description: "Writes the world without requiring approval.",
    requires_approval: false,
    writes_world: true,
    schema_json: ECHO_SCHEMA,
};

/// A tool that does nothing; only its spec matters.
struct Stub(&'static ToolSpec);

impl AgentTool for Stub {
    fn spec(&self) -> &'static ToolSpec {
        self.0
    }

    fn call(
        &self,
        _input: &serde_json::Value,
        _ctx: &agent_runtime::ToolContext<'_>,
    ) -> Result<agent_runtime::ToolOutput, ToolError> {
        Ok(agent_runtime::ToolOutput::new("stub"))
    }
}

#[test]
fn an_allowed_call_returns_the_output_and_appends_one_tool_message() {
    let mut runtime = runtime();
    let id = session("d-1");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(5));
    let ToolOutcome::Allowed { output } = &outcome else {
        panic!("expected an allowed call, got {outcome:?}");
    };
    assert_eq!(output.text, "d-1|5|hello");
    assert!(outcome.was_permitted());
    assert!(outcome.decision().is_allowed());

    let messages = &runtime.session(&id).expect("stored").messages;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].role, AgentRole::Tool);
    assert_eq!(messages[0].sequence, 0);
    let call = messages[0]
        .tool_call
        .as_ref()
        .expect("tool call is recorded");
    assert_eq!(call.tool, "echo");
    assert_eq!(call.input_json, ECHO_INPUT);
}

#[test]
fn the_tool_sees_the_session_and_tick_of_the_call_site() {
    let mut runtime = runtime();
    let id = session("d-2");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let first = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(11));
    let second = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(12));
    assert_eq!(
        first,
        ToolOutcome::Allowed {
            output: agent_runtime::ToolOutput::new("d-2|11|hello")
        }
    );
    assert_eq!(
        second,
        ToolOutcome::Allowed {
            output: agent_runtime::ToolOutput::new("d-2|12|hello")
        }
    );
}

#[test]
fn a_tool_that_fails_is_reported_as_failed_rather_than_denied() {
    let mut runtime = runtime();
    let id = session("d-3");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let outcome = runtime.call_tool(&id, ToolRequest::new("boom", "{}"), tick(1));
    match outcome {
        ToolOutcome::Failed { error } => {
            assert_eq!(error.code(), "boom");
            assert!(error.message().contains("deliberately failed"));
            assert!(error.to_string().contains("boom"));
        }
        other => panic!("expected a failed call, got {other:?}"),
    }
    assert!(
        runtime.session(&id).expect("stored").messages.is_empty(),
        "a failed call produces no tool message"
    );
}

#[test]
fn registering_the_same_name_twice_is_refused() {
    let mut tools = ToolRegistry::new();
    tools
        .register(Box::new(Stub(&common::ECHO_SPEC)))
        .expect("first registration");
    let error = tools
        .register(Box::new(Stub(&common::ECHO_SPEC)))
        .expect_err("a duplicate name must be refused");
    assert!(matches!(error, AgentError::DuplicateTool(name) if name == "echo"));
    assert_eq!(tools.len(), 1);
}

#[test]
fn a_tool_whose_schema_does_not_parse_is_refused_at_registration() {
    let mut tools = ToolRegistry::new();
    let error = tools
        .register(Box::new(Stub(&BROKEN_SCHEMA_SPEC)))
        .expect_err("a broken schema must be refused");
    match error {
        AgentError::InvalidToolSpec { tool, reason } => {
            assert_eq!(tool, "broken");
            assert!(
                reason.contains("JSON"),
                "reason should name the problem: {reason}"
            );
        }
        other => panic!("expected InvalidToolSpec, got {other:?}"),
    }
    assert!(
        tools.is_empty(),
        "a refused tool must not be half-registered"
    );
}

#[test]
fn a_world_writing_tool_that_does_not_require_approval_is_refused_at_registration() {
    let mut tools = ToolRegistry::new();
    let error = tools
        .register(Box::new(Stub(&UNAPPROVED_WRITE_SPEC)))
        .expect_err("writes_world without requires_approval must be refused");
    assert!(
        matches!(&error, AgentError::InvalidToolSpec { tool, .. } if *tool == "sneaky_write"),
        "unexpected error: {error}"
    );
    assert!(error.to_string().contains("approval"), "{error}");
}

#[test]
fn every_registered_schema_parses_at_startup() {
    let tools = registry();
    assert_eq!(tools.len(), 3);
    for spec in tools.specs() {
        let schema = Schema::parse(spec.schema_json)
            .unwrap_or_else(|error| panic!("schema of {} must parse: {error}", spec.name));
        assert!(
            tools.schema(spec.name).is_some(),
            "the parsed schema of {} must be retrievable",
            spec.name
        );
        let fields: Vec<&str> = schema.root_fields().collect();
        assert!(
            !fields.is_empty(),
            "{} declares properties, so root_fields is not empty",
            spec.name
        );
    }
    let names: Vec<&'static str> = tools.specs().map(|spec| spec.name).collect();
    assert_eq!(
        names,
        vec!["boom", "echo", "spawn_entity"],
        "specs are ordered by name"
    );
    assert!(!tools.is_empty());
    assert_eq!(registry().len(), 3, "a fresh registry is independent");
}

#[test]
fn a_registry_knows_which_tools_write_and_which_need_approval() {
    let tools = registry();
    let echo = tools.spec("echo").expect("echo is registered");
    assert!(!echo.needs_approval());
    assert!(!echo.writes_world);

    let write = tools
        .spec(WRITE_SPEC.name)
        .expect("the write tool is registered");
    assert!(write.needs_approval(), "writes_world implies approval");
    assert!(write.writes_world);
    assert_eq!(write.schema_json, common::WRITE_SCHEMA);
}
