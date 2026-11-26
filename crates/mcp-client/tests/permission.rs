//! What a server is *allowed* to see and to be: only the environment it was granted, only inside
//! the directories its spec declares, and only attached to a process guard.
//!
//! The policy half of CAP-103 (which capabilities a server may declare, and who refuses it when it
//! overreaches) lives in `agent-runtime`; these tests cover the half that touches the process.

mod support;

use mcp_client::{McpClient, McpError, ServerSpec, SpecError};
use serde_json::{Value, json};
use std::path::Path;
use support::{fixture_dir, fixture_exe, spec, start};

/// The variables these tests let a server see. Deliberately short and boring.
const WHITELIST: [&str; 3] = ["PATH", "SystemRoot", "ComSpec"];

/// Asks the fixture what it can see of its own environment and working directory.
fn report(client: &mut McpClient) -> Value {
    client
        .call_tool("whoami", json!({}))
        .expect("the fixture answers whoami")
        .raw()
        .clone()
}

/// Compares two paths the way the platform does: Windows ignores the case of a path.
fn same_path(left: &str, right: &Path) -> bool {
    if cfg!(windows) {
        left.eq_ignore_ascii_case(&right.display().to_string())
    } else {
        left == right.display().to_string()
    }
}

#[test]
fn the_child_receives_only_the_variables_the_spec_names() {
    let parent_names: Vec<String> = std::env::vars().map(|(name, _)| name).collect();
    let outsider = parent_names
        .iter()
        .find(|name| !name.starts_with('=') && !WHITELIST.contains(&name.as_str()))
        .expect("a test process has at least one variable the whitelist does not name")
        .clone();

    let whitelist: Vec<String> = WHITELIST.iter().map(|name| (*name).to_owned()).collect();
    let mut client = McpClient::start(spec("ok").with_environment_whitelist(whitelist))
        .expect("the fixture handshakes without any other variable");

    let raw = report(&mut client);
    let reported: Vec<String> = raw["fixture"]["env"]
        .as_array()
        .expect("the fixture reports its variable names")
        .iter()
        .map(|name| name.as_str().unwrap_or_default().to_owned())
        .collect();
    // Windows keeps a handful of "=C:" style entries for drive working directories; those are not
    // variables a parent chose to pass on, so they are not part of this claim.
    let named: Vec<&String> = reported
        .iter()
        .filter(|name| !name.starts_with('='))
        .collect();

    assert!(
        named.len() <= WHITELIST.len(),
        "the child inherited more than the whitelist allows: {named:?}"
    );
    for name in &named {
        assert!(
            WHITELIST.contains(&name.as_str()),
            "{name} reached the child although the spec never named it"
        );
    }
    assert!(
        !named.iter().any(|name| **name == outsider),
        "{outsider} exists in the parent and still reached the child, so the environment was \
         inherited rather than rebuilt"
    );
    if parent_names.iter().any(|name| name == "PATH") {
        assert!(
            named.iter().any(|name| *name == "PATH"),
            "a whitelisted variable that exists in the parent must be passed on"
        );
    }
}

#[test]
fn the_child_runs_in_the_directory_the_spec_names_not_the_callers() {
    let mut client = start("ok");
    let raw = report(&mut client);
    let reported = raw["fixture"]["cwd"]
        .as_str()
        .expect("the fixture reports its working directory");

    let declared = fixture_dir();
    let caller = std::env::current_dir().expect("the test process has a working directory");
    assert!(
        same_path(reported, &declared),
        "the child runs in {reported}, where the spec said {}",
        declared.display()
    );
    assert!(
        !same_path(reported, &caller),
        "the child inherited the caller's working directory ({}) instead of the declared one",
        caller.display()
    );
}

#[test]
fn the_server_is_attached_to_its_process_guard() {
    let mut client = start("ok");
    if cfg!(windows) {
        assert!(
            client.tree_guard_armed(),
            "on Windows a server must be inside its job object before it can be called"
        );
    }
    assert!(!client.list_tools().expect("still alive").is_empty());
}

#[test]
fn an_executable_outside_every_declared_directory_is_refused_before_anything_is_spawned() {
    let spec = ServerSpec::new(fixture_exe(), fixture_dir())
        .with_allowed_directories([fixture_dir().join("elsewhere")]);
    let error = McpClient::start(spec).expect_err("the fixture does not live in that directory");
    assert!(
        matches!(
            error,
            McpError::InvalidSpec(SpecError::ExecutableOutsideAllowedDirectories)
        ),
        "unexpected: {error:?}"
    );
}

#[test]
fn a_working_directory_outside_every_declared_directory_is_refused_before_spawn() {
    // The executable's directory is declared, the working directory is not. Nothing here exists on
    // disk: validation is lexical and must happen before the launcher touches the filesystem, so
    // an `invalid spec` (and not a spawn failure) is the proof that nothing was started.
    let bin = fixture_dir().join("bin");
    let spec = ServerSpec::new(bin.join("fake-mcp-server.exe"), fixture_dir())
        .with_allowed_directories([bin]);
    assert_eq!(
        spec.validate(),
        Err(SpecError::WorkingDirectoryOutsideAllowedDirectories)
    );
    let error = McpClient::start(spec).expect_err("the working directory is not declared");
    assert!(
        matches!(
            error,
            McpError::InvalidSpec(SpecError::WorkingDirectoryOutsideAllowedDirectories)
        ),
        "unexpected: {error:?}"
    );
}

#[test]
fn a_relative_or_empty_executable_is_refused() {
    let relative = ServerSpec::new(std::path::PathBuf::from("fake-mcp-server"), fixture_dir());
    assert!(matches!(
        McpClient::start(relative),
        Err(McpError::InvalidSpec(SpecError::PathNotAbsolute))
    ));

    let empty = ServerSpec::new(std::path::PathBuf::new(), fixture_dir());
    assert!(matches!(
        McpClient::start(empty),
        Err(McpError::InvalidSpec(SpecError::EmptyExecutable))
    ));
}

#[test]
fn a_declared_host_is_carried_but_this_client_never_dials_it() {
    let spec = spec("ok").with_allowed_hosts(["example.com".to_owned()]);
    assert_eq!(spec.allowed_hosts(), ["example.com".to_owned()]);
    let mut client =
        McpClient::start(spec).expect("declaring a host does not make this client dial");
    assert_eq!(
        client
            .list_tools()
            .expect("the stdio transport works")
            .len(),
        4,
        "the tool surface comes over stdio only"
    );

    let bad = spec_with_host("https://example.com");
    assert_eq!(bad.validate(), Err(SpecError::InvalidHost));
}

/// A spec whose host declaration is invalid: a scheme is not a host name.
fn spec_with_host(host: &str) -> ServerSpec {
    ServerSpec::new(fixture_exe(), fixture_dir()).with_allowed_hosts([host.to_owned()])
}
