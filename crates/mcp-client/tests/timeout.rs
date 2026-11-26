//! The three budgets: starting, one call, and doing nothing.
//!
//! Each test asserts a *bound*, never a stopwatch: it checks that the client gave up inside the
//! window it was given and that the process it gave up on is gone.

mod support;

use mcp_client::{ClientState, McpClient, WireCode};
use serde_json::json;
use std::time::{Duration, Instant};
use support::{process_is_running, spec, start, wait_until};

/// Slack for comparing an elapsed duration with a budget the same machine produced.
const SLACK: Duration = Duration::from_millis(5);

#[test]
fn a_call_that_is_never_answered_times_out_and_takes_the_process_with_it() {
    let budget = Duration::from_millis(400);
    let mut client = McpClient::start(spec("mute").with_call_timeout(budget))
        .expect("the handshake is answered");
    let pid = client.pid();

    let started = Instant::now();
    let error = client
        .call_tool("echo", json!({"text": "never"}))
        .expect_err("the fixture never answers tools/*");
    let elapsed = started.elapsed();

    assert_eq!(error.code(), Some(WireCode::CallTimeout));
    assert!(
        elapsed + SLACK >= budget,
        "the budget was not cut short: {elapsed:?} against {budget:?}"
    );
    assert!(
        elapsed < Duration::from_secs(10),
        "a timeout is a bound, not a hope: {elapsed:?}"
    );
    assert_eq!(client.state(), ClientState::Dead);
    assert_eq!(
        client.death().expect("a recorded death").code(),
        WireCode::CallTimeout
    );
    assert!(
        !process_is_running(pid),
        "a timed-out server is killed and reaped, not left as a zombie"
    );

    let afterwards = client
        .call_tool("echo", json!({"text": "again"}))
        .expect_err("a dead client accepts nothing");
    assert_eq!(afterwards.code(), Some(WireCode::AlreadyDead));
}

#[test]
fn a_server_too_slow_to_handshake_is_killed_at_the_start_budget() {
    let budget = Duration::from_millis(400);
    let started = Instant::now();
    let error = McpClient::start(spec("slow").with_start_timeout(budget))
        .expect_err("the fixture sleeps for three seconds before reading");
    let elapsed = started.elapsed();

    assert_eq!(error.code(), Some(WireCode::StartTimeout));
    assert!(
        elapsed + SLACK >= budget,
        "the start budget was not cut short: {elapsed:?} against {budget:?}"
    );
    assert!(
        elapsed < Duration::from_secs(3),
        "the client gave up before the fixture's own three-second sleep ended: {elapsed:?}"
    );
}

#[test]
fn an_idle_server_is_killed_after_its_idle_budget() {
    let mut client = McpClient::start(spec("ok").with_idle_timeout(Duration::from_millis(300)))
        .expect("the handshake is answered");
    let pid = client.pid();

    wait_until("the idle budget to run out", || {
        client.state() == ClientState::Dead
    });

    assert_eq!(
        client.death().expect("a recorded death").code(),
        WireCode::IdleTimeout
    );
    assert!(
        !process_is_running(pid),
        "an idle server is killed and reaped, not left as a zombie"
    );
}

#[test]
fn dropping_a_live_client_kills_its_server() {
    let client = start("ok");
    let pid = client.pid();
    assert!(
        process_is_running(pid),
        "the fixture is running to start with"
    );
    drop(client);
    wait_until("the dropped client's server to be gone", || {
        !process_is_running(pid)
    });
}
