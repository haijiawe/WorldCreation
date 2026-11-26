//! What happens when the server dies, writes half a frame, writes nonsense, or writes too much.
//!
//! A crash is an outcome, never a panic: every test here asserts a closed code and, where a client
//! is still in hand, that [`ClientState::Dead`] is visible and further calls are refused.

mod support;

use mcp_client::{ClientState, McpClient, WireCode};
use serde_json::json;
use std::time::Duration;
use support::{spec, start};

#[test]
fn a_server_that_dies_mid_session_leaves_a_dead_client_that_refuses_calls() {
    let mut client = start("expire");
    assert_eq!(client.state(), ClientState::Ready);

    let error = client
        .list_tools()
        .expect_err("the fixture exits instead of answering tools/list");
    assert_eq!(error.code(), Some(WireCode::ProcessExited));
    assert_eq!(client.state(), ClientState::Dead);
    assert_eq!(
        client.death().expect("a recorded death").code(),
        WireCode::ProcessExited
    );

    for _ in 0..2 {
        let refused = client
            .call_tool("echo", json!({"text": "after the crash"}))
            .expect_err("a dead client accepts nothing");
        assert_eq!(refused.code(), Some(WireCode::AlreadyDead));
    }
    assert!(
        client.shutdown().is_none(),
        "shutting down a client that already died is not an error"
    );
    assert_eq!(client.state(), ClientState::Dead);
}

#[test]
fn a_server_that_dies_before_answering_the_handshake_is_a_start_failure() {
    let error = McpClient::start(spec("crash")).expect_err("the fixture exits 7 on initialize");
    assert_eq!(error.code(), Some(WireCode::ProcessExited));
    assert!(error.ends_connection());
}

#[test]
fn a_server_that_dies_before_reading_anything_is_a_start_failure() {
    let error = McpClient::start(spec("dies")).expect_err("the fixture exits 9 before reading");
    assert_eq!(error.code(), Some(WireCode::ProcessExited));
}

#[test]
fn half_a_frame_is_a_broken_frame_not_a_hang() {
    let error =
        McpClient::start(spec("half")).expect_err("the fixture writes half a reply, then exits");
    assert_eq!(error.code(), Some(WireCode::BrokenFrame));
    assert!(
        error
            .detail()
            .is_some_and(|detail| detail.contains("mid-frame")),
        "the failure names the half frame: {error}"
    );
}

#[test]
fn a_line_that_is_not_json_is_malformed_json() {
    let error = McpClient::start(spec("garbage")).expect_err("the fixture writes nonsense");
    assert_eq!(error.code(), Some(WireCode::MalformedJson));
    assert!(
        error
            .detail()
            .is_some_and(|detail| detail.contains("this is not JSON at all")),
        "the offending frame is quoted: {error}"
    );
}

#[test]
fn a_frame_past_the_cap_is_refused_and_kills_the_server() {
    let mut client = McpClient::start(
        spec("big")
            .with_max_frame_bytes(256)
            .with_call_timeout(Duration::from_secs(5)),
    )
    .expect("the handshake fits under the cap");

    let error = client
        .call_tool("echo", json!({"text": "make it big"}))
        .expect_err("the fixture answers with several kilobytes");
    assert_eq!(error.code(), Some(WireCode::FrameTooLarge));
    assert!(
        error
            .detail()
            .is_some_and(|detail| detail.contains("256 byte cap")),
        "the cap that was exceeded is named: {error}"
    );
    assert_eq!(client.state(), ClientState::Dead);
    let after = client
        .call_tool("echo", json!({"text": "again"}))
        .expect_err("the client is dead");
    assert_eq!(after.code(), Some(WireCode::AlreadyDead));
}

#[test]
fn every_crash_code_ends_the_connection() {
    for code in [
        WireCode::SpawnFailed,
        WireCode::ProcessExited,
        WireCode::BrokenFrame,
        WireCode::FrameTooLarge,
        WireCode::MalformedJson,
        WireCode::UnexpectedPayload,
    ] {
        assert!(code.ends_connection(), "{code} must end the connection");
    }
}
