//! The handshake, the tool surface, and the traffic that is not part of a call.
//!
//! Every test here drives a real child process: the fixture server this crate builds.

mod support;

use mcp_client::{ClientState, McpClient, WireCode};
use serde_json::json;
use support::{fixture_exe, spec, start, wait_until};

#[test]
fn the_fixture_is_a_real_executable() {
    let exe = fixture_exe();
    assert!(
        exe.is_file(),
        "cargo builds the fixture server for these tests: {}",
        exe.display()
    );
}

#[test]
fn a_well_behaved_server_handshakes_lists_its_tools_and_answers_a_call() {
    let mut client = start("ok");
    assert_eq!(client.state(), ClientState::Ready);
    assert!(client.pid() > 0);

    let tools = client.list_tools().expect("tools/list answers");
    let names: Vec<&str> = tools.iter().map(|tool| tool.name()).collect();
    assert_eq!(names, ["echo", "whoami", "fail", "missing"]);
    assert!(
        tools
            .iter()
            .all(|tool| tool.input_schema().is_object() && tool.description().is_some()),
        "every tool carries a description and an object schema"
    );

    let result = client
        .call_tool("echo", json!({"text": "hello"}))
        .expect("tools/call answers");
    assert!(!result.is_error());
    assert_eq!(result.raw()["content"][0]["text"], json!("hello"));

    assert!(
        client.shutdown().is_none(),
        "a well-behaved server exits when stdin closes"
    );
    assert_eq!(client.state(), ClientState::Dead);
}

#[test]
fn a_tool_that_reports_an_error_does_not_kill_the_connection() {
    let mut client = start("ok");
    let error = client
        .call_tool("fail", json!({}))
        .expect_err("the tool refuses");
    assert_eq!(error.code(), Some(WireCode::JsonRpcError));
    assert!(
        error
            .detail()
            .is_some_and(|detail| detail.contains("the tool refused")),
        "the server's own message is carried: {error}"
    );
    assert!(!error.ends_connection());
    assert_eq!(client.state(), ClientState::Ready);
    assert!(
        !client.list_tools().expect("still alive").is_empty(),
        "a refused tool call leaves the transport intact"
    );
}

#[test]
fn an_unknown_method_is_a_message_level_failure() {
    let mut client = start("ok");
    let error = client
        .call_tool("missing", json!({}))
        .expect_err("the server answers -32601");
    assert_eq!(error.code(), Some(WireCode::UnknownMethod));
    assert!(!error.ends_connection());
    assert_eq!(client.state(), ClientState::Ready);
    assert!(!client.list_tools().expect("still alive").is_empty());
}

#[test]
fn a_protocol_version_this_client_does_not_speak_is_refused() {
    let error = McpClient::start(spec("version")).expect_err("1900-01-01 is not a revision");
    assert_eq!(error.code(), Some(WireCode::ProtocolVersionMismatch));
    assert!(error.ends_connection(), "a version mismatch is fatal");
    assert!(
        error
            .detail()
            .is_some_and(|detail| detail.contains("1900-01-01")),
        "the refused revision is named: {error}"
    );
}

#[test]
fn a_refused_handshake_is_reported_as_a_refused_handshake() {
    let error = McpClient::start(spec("refuse")).expect_err("the server says no");
    assert_eq!(error.code(), Some(WireCode::HandshakeRefused));
    assert!(
        error
            .detail()
            .is_some_and(|detail| detail.contains("no handshake for you")),
        "the server's reason is carried: {error}"
    );
}

#[test]
fn a_notification_is_counted_and_ignored() {
    let mut client = start("notify");
    wait_until("a notification to be ignored", || {
        client.state();
        client.ignored_notifications() >= 1
    });
    assert!(
        client.notices().is_empty(),
        "an ignored notification is not a problem: {:?}",
        client.notices()
    );
}

#[test]
fn a_server_request_is_answered_with_an_error_and_the_connection_survives() {
    let mut client = start("sampling");
    wait_until("the server request to be refused", || {
        client.state();
        client
            .notices()
            .iter()
            .any(|notice| notice.code() == WireCode::UnknownMethod)
    });
    assert!(
        !client.list_tools().expect("still alive").is_empty(),
        "refusing a server-to-client request does not close the transport"
    );
}

#[test]
fn a_reply_for_an_unknown_id_is_reported_and_harmless() {
    let mut client = start("stale");
    let result = client
        .call_tool("echo", json!({"text": "matched"}))
        .expect("the real reply is still matched by its id");
    assert_eq!(result.raw()["content"][0]["text"], json!("matched"));
    wait_until("the stray id to be reported", || {
        client.state();
        client
            .notices()
            .iter()
            .any(|notice| notice.code() == WireCode::UnknownResponseId)
    });
    assert_eq!(client.state(), ClientState::Ready);
}

/// A real third-party MCP server is allowed here only behind `#[ignore]` and only when the
/// environment names it: the checked-in gates must pass on a machine with no MCP server at all.
///
/// ```text
/// $env:WORLDCREATION_MCP_SERVER = "C:\path\to\server.exe"
/// $env:WORLDCREATION_MCP_CWD    = "C:\path\to\server\dir"
/// $env:WORLDCREATION_MCP_ARGS   = "--optional --arguments"   # optional, space separated
/// cargo test -p mcp-client --test handshake -- --ignored
/// ```
#[test]
#[ignore = "needs a real MCP server: set WORLDCREATION_MCP_SERVER and WORLDCREATION_MCP_CWD"]
fn a_real_third_party_server_can_be_driven_when_the_environment_names_one() {
    let executable = std::env::var_os("WORLDCREATION_MCP_SERVER")
        .expect("WORLDCREATION_MCP_SERVER must name a real MCP server executable");
    let working_directory = std::env::var_os("WORLDCREATION_MCP_CWD")
        .expect("WORLDCREATION_MCP_CWD must name the server's working directory");
    let arguments = std::env::var("WORLDCREATION_MCP_ARGS")
        .map(|names| {
            names
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let search_path = std::env::var_os("PATH").unwrap_or_default();

    let spec = mcp_client::ServerSpec::new(executable, working_directory)
        .with_arguments(arguments)
        .with_environment_whitelist(["PATH", "SystemRoot", "ComSpec"].map(str::to_owned))
        .with_start_timeout(std::time::Duration::from_secs(30))
        .with_call_timeout(std::time::Duration::from_secs(120));
    let server_directory = spec.working_directory().to_path_buf();
    let spec = spec.with_allowed_directories([server_directory]);

    let mut client = McpClient::start(spec).expect("a real server handshakes");
    assert_eq!(client.state(), ClientState::Ready);
    let tools = client.list_tools().expect("a real server lists its tools");
    println!(
        "real server tools: {:?}",
        tools.iter().map(|tool| tool.name()).collect::<Vec<_>>()
    );
    println!("PATH present in the parent: {}", !search_path.is_empty());
    assert_eq!(client.shutdown(), None);
    assert_eq!(client.state(), ClientState::Dead);
}
