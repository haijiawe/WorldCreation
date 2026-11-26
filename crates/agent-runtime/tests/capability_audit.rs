//! The capability gate at runtime: a tool's declared capabilities are adjudicated against the
//! host's grant, every request leaves an audit record, and a refusal both denies the call and
//! appends the ordinary trace entry — the two records are written by the same code path, so a
//! refusal cannot be silent in one and visible in the other.

mod common;

use agent_runtime::{
    Acl, AgentRuntime, AgentTool, Budget, CapabilityAuditEvent, CapabilityAuditVerdict,
    CapabilityError, CapabilityGrant, CapabilitySet, DenyCode, FsScope, ToolContext, ToolError,
    ToolOutcome, ToolOutput, ToolRegistry, ToolRequest, ToolSpec, TraceKind,
};
use common::{ECHO_INPUT, ECHO_SCHEMA, session, tick};

/// Schema of [`FETCH_SPEC`].
const FETCH_SCHEMA: &str = r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "fetch_url",
  "description": "Fetch one URL.",
  "type": "object",
  "properties": { "url": { "type": "string", "minLength": 1, "maxLength": 2048 } },
  "required": ["url"],
  "additionalProperties": false
}"#;

/// The tool whose capabilities matter in this file. It does not itself understand scope: the
/// point of the gate is that the capability decision happens before any tool code runs.
static FETCH_SPEC: ToolSpec = ToolSpec {
    name: "fetch_url",
    description: "Fetch one URL from an allowlisted host.",
    requires_approval: false,
    writes_world: false,
    schema_json: FETCH_SCHEMA,
};

/// Another capability-declaring tool, so isolation between tools can be observed.
static GIT_SPEC: ToolSpec = ToolSpec {
    name: "git_clone",
    description: "Clone a repository from an allowlisted host.",
    requires_approval: false,
    writes_world: false,
    schema_json: FETCH_SCHEMA,
};

/// A tool that never runs; only the gate in front of it is under test.
struct Stub(&'static ToolSpec);

impl AgentTool for Stub {
    fn spec(&self) -> &'static ToolSpec {
        self.0
    }

    fn call(
        &self,
        _input: &serde_json::Value,
        _ctx: &ToolContext<'_>,
    ) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::new("stub"))
    }
}

const FETCH_INPUT: &str = r#"{"url":"https://api.github.com/repos"}"#;

/// A registry holding the two capability-declaring tools plus `echo`, and a permissive ACL for all
/// three. The ACL is deliberately not the thing under test: capability refusals must not need the
/// ACL to refuse anything.
fn registry() -> ToolRegistry {
    let mut tools = ToolRegistry::new();
    tools
        .register(Box::new(Stub(&FETCH_SPEC)))
        .expect("fetch_url registers");
    tools
        .register(Box::new(Stub(&GIT_SPEC)))
        .expect("git_clone registers");
    tools
        .register(Box::new(Stub(&ECHO_SPEC_SHIM)))
        .expect("echo registers");
    tools
}

/// A second echo spec, because `common::ECHO_SPEC` is not exported as a static name worth aliasing
/// here: the tests only need a tool with no declared capability.
static ECHO_SPEC_SHIM: ToolSpec = ToolSpec {
    name: "echo",
    description: "Echo the message back to the caller.",
    requires_approval: false,
    writes_world: false,
    schema_json: ECHO_SCHEMA,
};

fn acl() -> Acl {
    Acl::default()
        .with_tool(FETCH_SPEC.name)
        .with_tool(GIT_SPEC.name)
        .with_tool(ECHO_SPEC_SHIM.name)
}

/// A runtime with a roomy budget, the fixture tools, and the given capability grant.
fn runtime(grant: CapabilityGrant) -> AgentRuntime {
    AgentRuntime::new(acl(), Budget::new(32, 8), registry()).with_capability_grant(grant)
}

fn grant_allowing(host: &str) -> CapabilityGrant {
    CapabilityGrant::deny_all()
        .allow_host(host)
        .expect("the fixture host is a valid rule")
}

fn declared_network(hosts: &[&str]) -> CapabilitySet {
    CapabilitySet::network(hosts.iter().map(|host| (*host).to_owned()).collect())
        .expect("the fixture hosts are valid")
}

fn refusal_reason(outcome: &ToolOutcome) -> (DenyCode, &str) {
    let ToolOutcome::Denied { code, reason } = outcome else {
        panic!("expected a refusal, got {outcome:?}");
    };
    (*code, reason.as_str())
}

/// A tool with no declared capability is not affected by the gate at all: the gate is inert until
/// something declares a capability, which is what keeps every pre-existing call path unchanged.
#[test]
fn a_tool_that_declares_nothing_pays_nothing() {
    let mut runtime = runtime(CapabilityGrant::deny_all());
    let id = session("cap-1");
    runtime.open_session(id.clone(), tick(0)).expect("opens");

    let outcome = runtime.call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(5));
    assert!(
        outcome.was_permitted(),
        "echo needs no capability: {outcome:?}"
    );
    assert!(runtime.capability_audit().is_empty());
}

/// The grant covers the declared capability: the call proceeds, and the request is still audited
/// as granted. An audit log that only recorded refusals would make a granted capability
/// unprovable after the fact.
#[test]
fn a_covered_capability_is_admitted_and_recorded_as_granted() {
    let mut runtime = runtime(grant_allowing("api.github.com"));
    runtime
        .declare_capabilities(FETCH_SPEC.name, declared_network(&["api.github.com"]))
        .expect("the tool is registered");

    let id = session("cap-2");
    runtime.open_session(id.clone(), tick(0)).expect("opens");

    let outcome = runtime.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(7));
    assert!(
        outcome.was_permitted(),
        "expected the call through: {outcome:?}"
    );

    let audit = runtime.capability_audit();
    assert_eq!(audit.len(), 1, "one record per requested capability");
    let record = &audit[0];
    assert_eq!(record.sequence, 1);
    assert_eq!(record.tick, 7);
    assert_eq!(record.session, "cap-2");
    assert_eq!(record.tool, "fetch_url");
    assert_eq!(record.capability, "network:api.github.com");
    assert_eq!(record.verdict, CapabilityAuditVerdict::Granted);
    assert_eq!(record.code, CapabilityAuditEvent::GRANTED_CODE);
    assert!(!record.is_denied());
}

/// The default grant is denial: a tool that declares a host the host layer never allowed is
/// refused, the refusal carries a closed code, and both audit and trace record it.
#[test]
fn an_undeclared_capability_is_refused_and_audited() {
    let mut runtime = runtime(CapabilityGrant::deny_all());
    runtime
        .declare_capabilities(FETCH_SPEC.name, declared_network(&["api.github.com"]))
        .expect("the tool is registered");

    let id = session("cap-3");
    runtime.open_session(id.clone(), tick(0)).expect("opens");

    let outcome = runtime.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(9));
    let (code, reason) = refusal_reason(&outcome);
    assert_eq!(code, DenyCode::AclDenied);
    assert_eq!(code.as_str(), "acl_denied");
    assert!(
        reason.contains("capability=network:api.github.com"),
        "the reason names the refused capability: {reason}"
    );
    assert!(
        reason.contains("code=network_not_allowlisted"),
        "the reason carries the closed capability code: {reason}"
    );

    let audit = runtime.capability_audit();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].verdict, CapabilityAuditVerdict::Denied);
    assert_eq!(audit[0].code, "network_not_allowlisted");

    // The ordinary trace records the refusal too, with the same session and tool: the two records
    // are written by the same call, so neither can be skipped alone.
    let denied: Vec<_> = runtime
        .trace()
        .iter()
        .filter(|event| event.kind == TraceKind::ToolDenied)
        .collect();
    assert_eq!(denied.len(), 1, "exactly one refusal trace entry");
    assert!(denied[0].detail.contains("session=cap-3 tool=fetch_url"));
    assert!(denied[0].detail.contains("code=acl_denied"));
}

/// A mutation guard: if the audit append is removed, or the audit log is not consulted at all, this
/// test fails on the record count even though the tool gate itself still refuses.
#[test]
fn every_requested_capability_leaves_exactly_one_record() {
    let set = declared_network(&["api.github.com"])
        .union(CapabilitySet::filesystem(FsScope::Scratch).expect("a scope capability is valid"))
        .expect("union of distinct capability kinds is valid");

    let mut runtime = runtime(grant_allowing("api.github.com"));
    runtime
        .declare_capabilities(FETCH_SPEC.name, set)
        .expect("the tool is registered");

    let id = session("cap-4");
    runtime.open_session(id.clone(), tick(0)).expect("opens");

    // Two requests, two capabilities each, and only the filesystem one is ungranted.
    let _ = runtime.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(11));
    let _ = runtime.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(12));

    let audit = runtime.capability_audit();
    assert_eq!(audit.len(), 4, "two capabilities per request, two requests");
    assert_eq!(
        audit
            .iter()
            .map(|record| record.sequence)
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4],
        "sequence numbers are gapless and monotonic"
    );
    assert_eq!(audit[0].capability, "network:api.github.com");
    assert_eq!(audit[0].verdict, CapabilityAuditVerdict::Granted);
    assert_eq!(audit[1].capability, "filesystem:scratch");
    assert_eq!(audit[1].verdict, CapabilityAuditVerdict::Denied);
    assert_eq!(audit[1].code, "filesystem_not_granted");
}

/// A partially granted declaration refuses the whole call, and the reason names the first
/// ungranted capability rather than a vague "not allowed".
#[test]
fn a_partly_granted_declaration_refuses_the_call() {
    let set = declared_network(&["api.github.com"])
        .union(CapabilitySet::process().expect("process is a valid capability"))
        .expect("union is valid");

    let mut runtime = runtime(grant_allowing("api.github.com"));
    runtime
        .declare_capabilities(FETCH_SPEC.name, set)
        .expect("the tool is registered");

    let id = session("cap-5");
    runtime.open_session(id.clone(), tick(0)).expect("opens");

    let outcome = runtime.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(13));
    let (_, reason) = refusal_reason(&outcome);
    assert!(
        reason.contains("capability=process") && reason.contains("code=process_not_granted"),
        "the offending capability is named: {reason}"
    );

    // Both capabilities were adjudicated and both recorded, including the one that would have been
    // granted: the log describes what was asked for, not only what failed.
    assert_eq!(runtime.capability_audit().len(), 2);
    assert_eq!(
        runtime.capability_audit()[0].verdict,
        CapabilityAuditVerdict::Granted
    );
    assert_eq!(
        runtime.capability_audit()[1].verdict,
        CapabilityAuditVerdict::Denied
    );
}

/// A declaration is not a permission: the same declaration is admitted under a grant that covers it
/// and refused under one that does not. There is no cache and no "was allowed once" — the gate
/// re-adjudicates on every call, which is why a narrower grant is a narrower tool.
#[test]
fn a_declaration_alone_never_grants_anything() {
    let id = session("cap-6");

    let mut wide = runtime(grant_allowing("api.github.com"));
    wide.declare_capabilities(FETCH_SPEC.name, declared_network(&["api.github.com"]))
        .expect("fetch_url is registered");
    wide.open_session(id.clone(), tick(0)).expect("opens");
    assert!(
        wide.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(14))
            .was_permitted()
    );

    // Same declaration, narrower host grant.
    let mut narrow = runtime(grant_allowing("gitlab.example.com"));
    narrow
        .declare_capabilities(FETCH_SPEC.name, declared_network(&["api.github.com"]))
        .expect("fetch_url is registered");
    narrow.open_session(id.clone(), tick(0)).expect("opens");
    let outcome = narrow.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(15));
    let (code, reason) = refusal_reason(&outcome);
    assert_eq!(code, DenyCode::AclDenied);
    assert!(reason.contains("code=network_not_allowlisted"), "{reason}");

    // A runtime with the deny-all grant refuses the same declaration too.
    let mut denied = runtime(CapabilityGrant::deny_all());
    denied
        .declare_capabilities(FETCH_SPEC.name, declared_network(&["api.github.com"]))
        .expect("fetch_url is registered");
    denied.open_session(id.clone(), tick(0)).expect("opens");
    let outcome = denied.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(16));
    refusal_reason(&outcome);
    assert_eq!(denied.capability_audit().len(), 1);
    assert_eq!(
        denied.capability_audit()[0].verdict,
        CapabilityAuditVerdict::Denied
    );
}

/// One tool's declaration does not leak into another tool, even when the second tool asks for the
/// same host: the declaration is keyed by tool name.
#[test]
fn one_tools_declaration_does_not_cover_another() {
    let mut runtime = runtime(grant_allowing("api.github.com"));
    runtime
        .declare_capabilities(FETCH_SPEC.name, declared_network(&["api.github.com"]))
        .expect("fetch_url is registered");

    let id = session("cap-7");
    runtime.open_session(id.clone(), tick(0)).expect("opens");

    // git_clone declared nothing, so it is admitted — declaring nothing is the cheapest option and
    // must not be contagious in either direction.
    let outcome = runtime.call_tool(&id, ToolRequest::new("git_clone", FETCH_INPUT), tick(16));
    assert!(outcome.was_permitted(), "{outcome:?}");
    assert!(runtime.capability_audit().is_empty());

    // fetch_url is still adjudicated against its own declaration.
    let outcome = runtime.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(17));
    assert!(outcome.was_permitted(), "{outcome:?}");
    assert_eq!(runtime.capability_audit().len(), 1);
}

/// Declaring capabilities for a tool that is not registered is an error rather than a silently
/// stored declaration: a declaration for a nonexistent tool would be a latent permission.
#[test]
fn declaring_for_an_unregistered_tool_is_an_error() {
    let mut runtime = runtime(CapabilityGrant::deny_all());
    let error = runtime
        .declare_capabilities("not_a_tool", CapabilitySet::process().expect("valid"))
        .expect_err("an unregistered tool cannot receive a declaration");
    assert!(
        matches!(error, agent_runtime::AgentError::InvalidToolSpec { tool, .. } if tool == "not_a_tool"),
        "got {error:?}"
    );
    assert!(runtime.capabilities().is_empty());
}

/// The audit log is a digest input: the hash changes per appended record and is stable for the same
/// records, so an operator can publish `capability_audit_hash` and have it mean something.
#[test]
fn the_audit_hash_tracks_the_records() {
    let mut runtime = runtime(grant_allowing("api.github.com"));
    runtime
        .declare_capabilities(FETCH_SPEC.name, declared_network(&["api.github.com"]))
        .expect("the tool is registered");

    let id = session("cap-8");
    runtime.open_session(id.clone(), tick(0)).expect("opens");

    let empty = runtime.capability_audit_hash();
    let _ = runtime.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(18));
    let once = runtime.capability_audit_hash();
    assert_ne!(empty, once, "appending a record changes the digest");

    let _ = runtime.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(19));
    assert_ne!(once, runtime.capability_audit_hash());

    // The records carry no path component: only host and port survive into the capability label,
    // so a URL's query string cannot leak into the audit log.
    for record in runtime.capability_audit() {
        assert!(
            !record.capability.contains('/'),
            "no path in {:?}",
            record.capability
        );
        assert!(
            !record.capability.contains('?'),
            "no query in {:?}",
            record.capability
        );
    }
    assert!(
        runtime
            .capability_audit()
            .iter()
            .all(|record| record.to_json_line().contains("\"sequence\":"))
    );
}

/// Distinct capability labels are distinct: a filesystem scope and a network host never collide in
/// the audit log, so a reader can count them separately.
#[test]
fn capability_labels_are_unambiguous() {
    let set = CapabilitySet::filesystem(FsScope::Scratch)
        .expect("valid")
        .union(CapabilitySet::filesystem(FsScope::AssetRead).expect("valid"))
        .expect("distinct scopes union")
        .union(CapabilitySet::process().expect("valid"))
        .expect("distinct kinds union");

    let labels: Vec<String> = set
        .requests()
        .into_iter()
        .map(|request| request.label())
        .collect();
    assert_eq!(
        labels,
        vec![
            "filesystem:scratch".to_owned(),
            "filesystem:asset_read".to_owned(),
            "process".to_owned(),
        ]
    );
}

/// The grant is only ever shrunk by intersection: intersecting with a wider grant cannot add a rule.
#[test]
fn intersecting_grants_cannot_widen_permission() {
    let narrow = CapabilityGrant::deny_all()
        .allow_host("api.github.com")
        .expect("valid rule")
        .allow_scope(FsScope::Scratch);

    let wide = CapabilityGrant::deny_all()
        .allow_host("api.github.com")
        .expect("valid rule")
        .allow_host("evil.example.com")
        .expect("valid rule")
        .allow_scope(FsScope::Scratch)
        .allow_scope(FsScope::AssetRead)
        .allow_process();

    let intersection = wide.intersect(&narrow);
    assert!(intersection.network().names_host("api.github.com"));
    assert!(
        !intersection.network().names_host("evil.example.com"),
        "intersection must not import a host from the wider grant"
    );
    assert!(intersection.filesystem_scopes().contains(&FsScope::Scratch));
    assert!(
        !intersection
            .filesystem_scopes()
            .contains(&FsScope::AssetRead)
    );
    assert!(!intersection.allows_process());

    // And a wide grant that is missing everything the narrow one needs yields nothing.
    let nothing = CapabilityGrant::deny_all().intersect(&narrow);
    assert!(nothing.network().is_empty());
    assert!(nothing.filesystem_scopes().is_empty());
    assert!(!nothing.allows_process());
}

/// An empty network policy refuses by default, and that default is what a fresh grant uses.
#[test]
fn a_fresh_grant_is_denial_in_every_dimension() {
    let grant = CapabilityGrant::default();
    assert!(grant.network().is_empty());
    assert!(grant.network().rules().is_empty());
    assert_eq!(grant.network().len(), 0);
    assert!(grant.filesystem_scopes().is_empty());
    assert!(!grant.allows_process());

    for capability in [
        declared_network(&["api.github.com"]),
        CapabilitySet::filesystem(FsScope::AssetRead).expect("valid"),
        CapabilitySet::process().expect("valid"),
    ] {
        let (label, verdict) = grant
            .permits(&capability)
            .expect_err("the default grant permits nothing");
        assert!(!verdict.is_granted(), "{label}");
    }
}

/// Dangling capability errors still surface from the public constructors, so a caller cannot build
/// an empty or oversized declaration without noticing.
#[test]
fn declaration_bounds_are_enforced_at_construction() {
    assert_eq!(
        CapabilitySet::network(Vec::new())
            .expect_err("empty host list")
            .as_str(),
        CapabilityError::EmptyNetworkCapability.as_str()
    );
    assert_eq!(
        CapabilitySet::network(vec!["127.0.0.1".to_owned()])
            .expect_err("an IP literal is not a host rule")
            .as_str(),
        CapabilityError::InvalidHost.as_str()
    );
}
