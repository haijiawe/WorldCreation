//! The MCP gate, exercised through the public surface of the crate and nothing else.
//!
//! This file is part of an `io_free` module, so it stays in memory on purpose: the dispatcher below
//! is a recorder, not a process. That is the point of the split — the policy is testable without a
//! single pipe, and the pipe is tested in `mcp-client`.

use agent_runtime::{
    CapabilityGrant, FsScope, MAX_MCP_SERVERS, ManifestErrorCode, McpCallError, McpServerRegistry,
};
use mcp_client::{McpDispatch, McpError, McpToolCall, ServerSpec, ToolCallResult, WireCode};
use serde_json::{Value, json};
use world_domain::Tick;

/// A dispatcher that remembers what it was asked and answers with a canned result.
#[derive(Debug, Default)]
struct Recorder {
    calls: Vec<(String, Value)>,
    reply: Option<Value>,
}

impl Recorder {
    fn replying(reply: Value) -> Self {
        Self {
            calls: Vec::new(),
            reply: Some(reply),
        }
    }
}

impl McpDispatch for Recorder {
    fn dispatch_tool_call(&mut self, call: &McpToolCall) -> Result<ToolCallResult, McpError> {
        self.calls
            .push((call.name().to_owned(), call.arguments().clone()));
        Ok(ToolCallResult::from_raw(
            self.reply.clone().unwrap_or_else(|| json!({"ok": true})),
        ))
    }
}

/// A dispatcher that fails the way a dead connection fails.
#[derive(Debug)]
struct Broken;

impl McpDispatch for Broken {
    fn dispatch_tool_call(&mut self, _call: &McpToolCall) -> Result<ToolCallResult, McpError> {
        Err(McpError::wire(
            WireCode::ProcessExited,
            "the server exited with exit status: 3",
        ))
    }
}

fn fixture_root() -> std::path::PathBuf {
    if cfg!(windows) {
        std::path::PathBuf::from("C:\\mcp\\fixture")
    } else {
        std::path::PathBuf::from("/opt/mcp/fixture")
    }
}

fn fixture_spec() -> ServerSpec {
    let root = fixture_root();
    let executable = if cfg!(windows) {
        root.join("fake-mcp-server.exe")
    } else {
        root.join("fake-mcp-server")
    };
    ServerSpec::new(executable, root)
}

fn permissive() -> CapabilityGrant {
    CapabilityGrant::deny_all()
        .allow_process()
        .allow_scope(FsScope::Scratch)
}

#[test]
fn a_server_that_wants_more_than_it_is_granted_is_refused_with_the_existing_code() {
    let mut registry = McpServerRegistry::new(CapabilityGrant::deny_all());
    let error = registry
        .register(Tick::ZERO, "s1", "demo", fixture_spec())
        .expect_err("nothing is granted");

    assert_eq!(error.code(), ManifestErrorCode::PermissionNotGranted);
    assert!(
        error
            .detail()
            .is_some_and(|detail| detail.contains("code=filesystem_not_granted")),
        "the refusal names the first capability the grant refuses: {error}"
    );
    assert_eq!(registry.len(), 0, "no half registration");
    assert!(!registry.is_registered("demo"));
    assert_eq!(
        registry.audit().count_denied(),
        2,
        "both refused capabilities are audited, not just the reported one"
    );
    assert!(registry.audit().last().expect("an event").is_denied());
}

#[test]
fn a_granted_server_reaches_the_dispatcher_exactly_once() {
    let mut registry = McpServerRegistry::new(permissive());
    registry
        .register(Tick::ZERO, "s1", "demo", fixture_spec())
        .expect("process and a directory are granted");
    assert_eq!(registry.ids(), vec!["demo"]);

    let mut recorder = Recorder::replying(json!({"content": []}));
    let result = registry
        .call_tool(
            Tick::new(5),
            "s1",
            "demo",
            "echo",
            json!({"text": "hi"}),
            &mut recorder,
        )
        .expect("the gate admits the call");

    assert_eq!(result.raw(), &json!({"content": []}));
    assert_eq!(recorder.calls.len(), 1);
    assert_eq!(recorder.calls[0].0, "echo");
    assert_eq!(recorder.calls[0].1, json!({"text": "hi"}));
    assert_eq!(
        registry.audit().last().expect("an event").tool,
        "mcp:demo/echo"
    );
}

#[test]
fn narrowing_the_grant_stops_the_next_call_before_the_dispatcher() {
    let mut registry = McpServerRegistry::new(permissive());
    registry
        .register(Tick::ZERO, "s1", "demo", fixture_spec())
        .expect("registration is permitted");
    registry.set_grant(CapabilityGrant::deny_all());

    let mut recorder = Recorder::default();
    let error = registry
        .call_tool(Tick::new(6), "s1", "demo", "echo", json!({}), &mut recorder)
        .expect_err("nothing is permitted any more");

    assert!(error.is_refused(), "the refusal comes from the gate");
    assert_eq!(
        error.refusal().expect("a refusal").code(),
        ManifestErrorCode::PermissionNotGranted
    );
    assert!(recorder.calls.is_empty(), "nothing reached the server");
    assert_eq!(registry.len(), 1, "narrowing does not unregister");
}

#[test]
fn a_dispatch_failure_is_not_a_refusal() {
    let mut registry = McpServerRegistry::new(permissive());
    registry
        .register(Tick::ZERO, "s1", "demo", fixture_spec())
        .expect("registration is permitted");

    let error = registry
        .call_tool(Tick::new(7), "s1", "demo", "echo", json!({}), &mut Broken)
        .expect_err("the dispatcher fails");
    assert!(!error.is_refused());
    match error {
        McpCallError::Dispatch(inner) => assert_eq!(inner.code(), Some(WireCode::ProcessExited)),
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn the_gate_audits_every_capability_it_decides_on() {
    let mut registry = McpServerRegistry::new(permissive());
    registry
        .register(Tick::ZERO, "s1", "demo", fixture_spec())
        .expect("registration is permitted");
    // Two capabilities were granted at registration: the directory and the process.
    assert_eq!(registry.audit().len(), 2);
    let before = registry.audit().hash();

    let mut recorder = Recorder::default();
    registry
        .call_tool(Tick::new(8), "s1", "demo", "echo", json!({}), &mut recorder)
        .expect("the gate admits the call");

    assert_eq!(registry.audit().len(), 4, "the call is audited too");
    assert_ne!(registry.audit().hash(), before, "the audit log is digests");
    assert_eq!(registry.audit().count_denied(), 0);
}

#[test]
fn an_unknown_server_and_an_unknown_tool_are_refused_before_any_dispatch() {
    let mut registry = McpServerRegistry::new(permissive());
    registry
        .register(Tick::ZERO, "s1", "demo", fixture_spec())
        .expect("registration is permitted");

    let missing = registry
        .authorize_tools_call(Tick::ZERO, "s1", "nobody", "echo")
        .expect_err("no such server");
    assert_eq!(missing.code(), ManifestErrorCode::MissingField);

    let long_name = "t".repeat(agent_runtime::MAX_MCP_TOOL_NAME_BYTES + 1);
    let overlong = registry
        .authorize_tools_call(Tick::ZERO, "s1", "demo", &long_name)
        .expect_err("the name is too long for a frame");
    assert_eq!(overlong.code(), ManifestErrorCode::InvalidName);
}

#[test]
fn the_registry_holds_a_bounded_number_of_servers() {
    let mut registry = McpServerRegistry::new(permissive());
    for index in 0..MAX_MCP_SERVERS {
        registry
            .register(Tick::ZERO, "s1", &format!("server_{index}"), fixture_spec())
            .expect("the registry has room");
    }
    let error = registry
        .register(Tick::ZERO, "s1", "one_too_many", fixture_spec())
        .expect_err("the registry is full");
    assert_eq!(error.code(), ManifestErrorCode::TooLarge);
    assert_eq!(registry.len(), MAX_MCP_SERVERS);
}
