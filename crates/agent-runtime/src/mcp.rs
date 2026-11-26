//! MCP servers as a capability declaration (CAP-103, policy side).
//!
//! This module is the **policy** half of the MCP client. It decides *whether* a server may be
//! registered and *whether* one of its tools may be called; it never starts a process, never
//! touches a pipe and never waits on anything. The IO half lives in [`mcp_client`], which this
//! crate depends on for the abstract `ServerSpec` / `McpDispatch` types only. Keeping the split
//! this way is what lets `agent-runtime` stay `io_free: true`: the boundary rule is a text scan of
//! this crate's own sources, and nothing here names a process, a socket or a file.
//!
//! # Registration is a declaration, and a declaration can be refused
//!
//! Registering a server derives the capabilities the server *necessarily* wants from its spec:
//!
//! - [`Capability::Process`] always — the client spawns a child process, so a server is by
//!   definition a process request;
//! - [`Capability::Network`] listing `spec.allowed_hosts()`, when the spec allowlists any host;
//! - [`Capability::Filesystem`] with [`FsScope::Scratch`], when the spec allows any directory.
//!
//! Those requests are measured against the registry's [`CapabilityGrant`] through
//! [`CapabilityRegistry::adjudicate`], exactly like a plugin manifest is. A server that wants more
//! than the grant permits is refused with the **existing**
//! [`ManifestErrorCode::PermissionNotGranted`] code and leaves nothing behind: the server map is
//! only written after the decision, so there is no half registration to leak a call into.
//!
//! # Every gate is audited
//!
//! Registration and every `tools/call` gate append [`CapabilityAuditEvent`]s to a bounded
//! [`CapabilityAuditLog`], so a refusal is visible after the fact and not just as a returned
//! error. The audit `tool` field is `mcp:<server id>` at registration and `mcp:<server id>/<tool>`
//! at call time, which is what lets one log cover both plugins and MCP servers without a second
//! vocabulary.
//!
//! # The gate cannot be skipped
//!
//! [`McpServerRegistry::authorize_tools_call`] returns a [`McpCallPermit`], and the only way to
//! hand a call to a serviced connection is [`McpCallPermit::dispatch`]. A caller that wants to
//! dispatch therefore has to hold a permit, which can only come from an allowed, audited gate.
//! [`McpServerRegistry::call_tool`] is the same thing in one step.
//!
//! # What this module does not do
//!
//! It does not supervise a running server (liveness, restarts, health probes), it does not own the
//! child process, and it does not re-validate a live server's behaviour. Those are the client's
//! job; this module only decides who may start one and who may talk to it.

use std::collections::BTreeMap;
use std::fmt;

use mcp_client::{
    MAX_TOOL_NAME_BYTES, McpDispatch, McpError, McpToolCall, ServerSpec, ToolCallResult,
};
use serde_json::Value;
use world_domain::Tick;

use crate::capability::{
    Capability, CapabilityAuditLog, CapabilityGrant, CapabilityRegistry, CapabilitySet, FsScope,
};
use crate::plugin::{ManifestError, ManifestErrorCode};

/// How many MCP servers one registry may hold.
pub const MAX_MCP_SERVERS: usize = 16;

/// The longest accepted server id.
pub const MAX_MCP_SERVER_ID_BYTES: usize = 64;

/// The longest accepted tool name.
///
/// Re-exported from the client rather than restated, so the client's frame and the policy cannot
/// disagree about what a legal tool name is.
pub const MAX_MCP_TOOL_NAME_BYTES: usize = MAX_TOOL_NAME_BYTES;

/// The audit `tool` prefix for MCP records.
const AUDIT_PREFIX: &str = "mcp:";

/// Whether `id` is an acceptable server id: 1..=[`MAX_MCP_SERVER_ID_BYTES`] bytes of ASCII
/// lowercase, digits, `_` and `-`, not starting with a digit or `-`.
#[must_use]
fn is_valid_server_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_MCP_SERVER_ID_BYTES {
        return false;
    }
    let Some(first) = bytes.first() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    bytes.iter().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_' || *byte == b'-'
    })
}

/// Whether `tool` is an acceptable tool name: non-empty, at most [`MAX_MCP_TOOL_NAME_BYTES`] bytes.
#[must_use]
fn is_valid_tool_name(tool: &str) -> bool {
    !tool.is_empty() && tool.len() <= MAX_MCP_TOOL_NAME_BYTES
}

/// The capabilities a server necessarily wants, derived from its own spec.
fn required_capabilities(spec: &ServerSpec) -> Result<CapabilitySet, ManifestError> {
    let mut entries = vec![Capability::Process];
    if !spec.allowed_hosts().is_empty() {
        entries.push(Capability::Network {
            hosts: spec.allowed_hosts().to_vec(),
        });
    }
    if !spec.allowed_directories().is_empty() {
        entries.push(Capability::Filesystem {
            scope: FsScope::Scratch,
        });
    }
    CapabilitySet::try_new(entries).map_err(|error| {
        ManifestError::with_detail(
            ManifestErrorCode::Malformed,
            format!("server capability set: {}", error.as_str()),
        )
    })
}

/// A registered MCP server: its id, its launch spec, and what it declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpRegistration {
    id: String,
    spec: ServerSpec,
    capabilities: CapabilitySet,
}

impl McpRegistration {
    /// The server id the registry knows it by.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The launch spec the client will use.
    #[must_use]
    pub fn spec(&self) -> &ServerSpec {
        &self.spec
    }

    /// The capabilities this server declared at registration.
    #[must_use]
    pub fn capabilities(&self) -> &CapabilitySet {
        &self.capabilities
    }
}

/// One server's `tools/call` after it passed the gate.
///
/// Holding a permit is the proof that the gate ran and was recorded. The only way to get one is
/// [`McpServerRegistry::authorize_tools_call`], and the only thing a permit is good for is
/// [`Self::dispatch`] — so a call cannot reach a live server without passing the capability check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpCallPermit {
    server: String,
    tool: String,
}

impl McpCallPermit {
    /// The server the call is authorised for.
    #[must_use]
    pub fn server(&self) -> &str {
        &self.server
    }

    /// The tool the call is authorised for.
    #[must_use]
    pub fn tool(&self) -> &str {
        &self.tool
    }

    /// Send the call over a live connection.
    ///
    /// # Errors
    ///
    /// Returns whatever the connections returns: a wire code, a timeout, or a dead process.
    pub fn dispatch(
        self,
        dispatch: &mut dyn McpDispatch,
        arguments: Value,
    ) -> Result<ToolCallResult, McpError> {
        let call = McpToolCall::new(self.tool, arguments);
        dispatch.dispatch_tool_call(&call)
    }
}

/// Why a `tools/call` did not produce a result.
#[derive(Debug)]
pub enum McpCallError {
    /// The capability gate refused the call; nothing was sent.
    Refused(ManifestError),
    /// The gate allowed the call and the connection failed.
    Dispatch(McpError),
}

impl McpCallError {
    /// Whether the call was refused before it reached the server.
    #[must_use]
    pub const fn is_refused(&self) -> bool {
        matches!(self, Self::Refused(_))
    }

    /// The refusal, when there was one.
    #[must_use]
    pub const fn refusal(&self) -> Option<&ManifestError> {
        match self {
            Self::Refused(error) => Some(error),
            Self::Dispatch(_) => None,
        }
    }

    /// The client failure, when the gate allowed the call.
    #[must_use]
    pub const fn dispatch_error(&self) -> Option<&McpError> {
        match self {
            Self::Refused(_) => None,
            Self::Dispatch(error) => Some(error),
        }
    }
}

impl fmt::Display for McpCallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(error) => write!(formatter, "refused: {error}"),
            Self::Dispatch(error) => write!(formatter, "dispatch: {error}"),
        }
    }
}

impl std::error::Error for McpCallError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Refused(error) => Some(error),
            Self::Dispatch(error) => Some(error),
        }
    }
}

/// The MCP servers this runtime may start and talk to.
///
/// The registry owns no process and no connection. It holds declarations, decides against one
/// grant, and writes the audit log; the client owns the IO.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerRegistry {
    capabilities: CapabilityRegistry,
    servers: BTreeMap<String, McpRegistration>,
    audit: CapabilityAuditLog,
}

impl McpServerRegistry {
    /// A registry over `grant`, with no server registered and an empty audit log.
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            capabilities: CapabilityRegistry::new(grant),
            servers: BTreeMap::new(),
            audit: CapabilityAuditLog::new(),
        }
    }

    /// The grant registrations and calls are measured against.
    #[must_use]
    pub fn grant(&self) -> &CapabilityGrant {
        self.capabilities.grant()
    }

    /// Replace the grant, typically to narrow it.
    ///
    /// Existing registrations are kept and are **not** re-checked here: the next
    /// [`Self::authorize_tools_call`] re-adjudicates against the new grant and refuses what is no
    /// longer permitted, with the refusal recorded. Narrowing is therefore effective immediately
    /// at the gate, which is the property that matters.
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.capabilities.set_grant(grant);
    }

    /// The audit log of every registration and every gate.
    #[must_use]
    pub fn audit(&self) -> &CapabilityAuditLog {
        &self.audit
    }

    /// Register `spec` as `id`.
    ///
    /// The declaration is derived from `spec` and measured against the grant. Nothing is written
    /// unless the whole declaration is permitted, so a refusal never leaves a half registration.
    ///
    /// # Errors
    ///
    /// Returns a [`ManifestErrorCode::PermissionNotGranted`] when the grant does not permit what
    /// the server necessarily wants (with the refused label and deny code in the detail), and the
    /// existing manifest codes for the other refusals: an invalid id ([`ManifestErrorCode::InvalidId`]),
    /// a spec that fails its own validation ([`ManifestErrorCode::Malformed`], with the spec code in
    /// the detail), a duplicate id ([`ManifestErrorCode::DuplicatePluginId`]) and a full registry
    /// ([`ManifestErrorCode::TooLarge`]).
    ///
    /// The code vocabulary is closed and append-only, so an MCP refusal reuses the codes the
    /// plugin manifest already publishes rather than inventing a second set.
    pub fn register(
        &mut self,
        tick: Tick,
        session: &str,
        id: &str,
        spec: ServerSpec,
    ) -> Result<(), ManifestError> {
        if !is_valid_server_id(id) {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::InvalidId,
                format!("mcp server id {id:?}"),
            ));
        }
        if self.servers.len() >= MAX_MCP_SERVERS {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::TooLarge,
                format!("at most {MAX_MCP_SERVERS} mcp servers may be registered"),
            ));
        }
        if self.servers.contains_key(id) {
            return Err(ManifestError::new(ManifestErrorCode::DuplicatePluginId));
        }
        spec.validate().map_err(|error| {
            ManifestError::with_detail(
                ManifestErrorCode::Malformed,
                format!("server spec: {}", error.as_str()),
            )
        })?;
        let required = required_capabilities(&spec)?;

        // Adjudicate in a probe registry so a refusal cannot leave a declaration behind in the
        // authoritative one: the grant is identical, so the verdicts are identical.
        let key = format!("{AUDIT_PREFIX}{id}");
        let mut probe = CapabilityRegistry::new(self.capabilities.grant().clone());
        probe.declare(&key, required.clone());
        let outcomes = probe.adjudicate(&key);
        let mut refusal = None;
        for outcome in &outcomes {
            self.audit
                .push(tick, session, &key, outcome.capability(), outcome.verdict());
            if refusal.is_none() && !outcome.verdict().is_granted() {
                refusal = Some(outcome.clone());
            }
        }
        if let Some(outcome) = refusal {
            let verdict = outcome.verdict();
            let code = verdict.code().map_or("granted", |code| code.as_str());
            return Err(ManifestError::with_detail(
                ManifestErrorCode::PermissionNotGranted,
                format!("{} code={code}", outcome.capability()),
            ));
        }

        self.capabilities.declare(&key, required.clone());
        self.servers.insert(
            id.to_owned(),
            McpRegistration {
                id: id.to_owned(),
                spec,
                capabilities: required,
            },
        );
        Ok(())
    }

    /// The registration for `id`, if there is one.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&McpRegistration> {
        self.servers.get(id)
    }

    /// Whether `id` is registered.
    #[must_use]
    pub fn is_registered(&self, id: &str) -> bool {
        self.servers.contains_key(id)
    }

    /// How many servers are registered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.servers.len()
    }

    /// Whether no server is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    /// Every registered id, in sorted order.
    #[must_use]
    pub fn ids(&self) -> Vec<&str> {
        self.servers.keys().map(String::as_str).collect()
    }

    /// What `id` declared at registration.
    #[must_use]
    pub fn capabilities_of(&self, id: &str) -> Option<&CapabilitySet> {
        self.servers.get(id).map(McpRegistration::capabilities)
    }

    /// The gate in front of one `tools/call`.
    ///
    /// Re-adjudicates the server's declaration against the *current* grant, appends one audit
    /// event per request, and only then hands back a permit. A narrowed grant therefore refuses
    /// the next call even though the server was registered under a wider one.
    ///
    /// # Errors
    ///
    /// [`ManifestErrorCode::PermissionNotGranted`] when any request is denied (with the refused
    /// label and deny code in the detail); [`ManifestErrorCode::MissingField`] when the server is
    /// not registered; [`ManifestErrorCode::InvalidName`] when the tool name is empty or too long.
    pub fn authorize_tools_call(
        &mut self,
        tick: Tick,
        session: &str,
        id: &str,
        tool: &str,
    ) -> Result<McpCallPermit, ManifestError> {
        if !self.servers.contains_key(id) {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::MissingField,
                format!("no mcp server registered as {id:?}"),
            ));
        }
        if !is_valid_tool_name(tool) {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::InvalidName,
                format!("mcp tool name {tool:?}"),
            ));
        }
        let key = format!("{AUDIT_PREFIX}{id}");
        let audit_tool = format!("{key}/{tool}");
        let outcomes = self.capabilities.adjudicate(&key);
        if outcomes.is_empty() {
            // Unreachable through `register`, which always declares at least `process`. Refusing
            // rather than panicking keeps a corrupt registry a refused call, not a crash.
            return Err(ManifestError::with_detail(
                ManifestErrorCode::PermissionNotGranted,
                "server declares no capability",
            ));
        }
        let mut refusal: Option<(String, String)> = None;
        for outcome in &outcomes {
            let verdict = outcome.verdict();
            self.audit
                .push(tick, session, &audit_tool, outcome.capability(), verdict);
            if refusal.is_none() && !verdict.is_granted() {
                let code = verdict
                    .code()
                    .map_or("granted", |code| code.as_str())
                    .to_owned();
                refusal = Some((outcome.capability().to_owned(), code));
            }
        }
        if let Some((label, code)) = refusal {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::PermissionNotGranted,
                format!("{label} code={code}"),
            ));
        }
        Ok(McpCallPermit {
            server: id.to_owned(),
            tool: tool.to_owned(),
        })
    }

    /// Gate one `tools/call` and send it.
    ///
    /// # Errors
    ///
    /// [`McpCallError::Refused`] when the gate refuses (nothing was sent);
    /// [`McpCallError::Dispatch`] when the gate allowed the call and the connection failed.
    pub fn call_tool(
        &mut self,
        tick: Tick,
        session: &str,
        id: &str,
        tool: &str,
        arguments: Value,
        dispatch: &mut dyn McpDispatch,
    ) -> Result<ToolCallResult, McpCallError> {
        let permit = self
            .authorize_tools_call(tick, session, id, tool)
            .map_err(McpCallError::Refused)?;
        permit
            .dispatch(dispatch, arguments)
            .map_err(McpCallError::Dispatch)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;
    use crate::capability::CapabilityGrant;

    fn fixture_root() -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            r"C:\mcp\fixture"
        } else {
            "/opt/mcp/fixture"
        })
    }

    fn fake_executable() -> PathBuf {
        fixture_root().join(if cfg!(windows) {
            "fake-mcp-server.exe"
        } else {
            "fake-mcp-server"
        })
    }

    /// A spec that is valid on its own: absolute executable, absolute cwd, one allowed directory.
    fn fake_spec() -> ServerSpec {
        ServerSpec::new(fake_executable(), fixture_root())
    }

    /// A grant that permits a process and its own scratch directory, and nothing else.
    fn permissive_grant() -> CapabilityGrant {
        CapabilityGrant::deny_all()
            .allow_process()
            .allow_scope(FsScope::Scratch)
    }

    struct RecordingDispatch {
        calls: Vec<(String, Value)>,
        reply: Value,
    }

    impl RecordingDispatch {
        fn new() -> Self {
            Self {
                calls: Vec::new(),
                reply: json!({"content": [{"type": "text", "text": "ok"}]}),
            }
        }
    }

    impl McpDispatch for RecordingDispatch {
        fn dispatch_tool_call(&mut self, call: &McpToolCall) -> Result<ToolCallResult, McpError> {
            self.calls
                .push((call.name().to_owned(), call.arguments().clone()));
            Ok(ToolCallResult::from_raw(self.reply.clone()))
        }
    }

    #[test]
    fn a_registered_server_declares_its_process_and_its_directory() {
        let mut registry = McpServerRegistry::new(permissive_grant());
        registry
            .register(Tick::new(3), "run_1", "demo", fake_spec())
            .expect("registration is permitted");

        assert_eq!(registry.len(), 1);
        assert!(registry.is_registered("demo"));
        assert_eq!(registry.ids(), vec!["demo"]);
        let capabilities = registry.capabilities_of("demo").expect("declared");
        assert_eq!(capabilities.len(), 2);
        let kinds: Vec<&str> = capabilities
            .entries()
            .iter()
            .map(crate::capability::Capability::kind)
            .collect();
        assert_eq!(kinds, vec!["filesystem", "process"]);

        assert_eq!(registry.audit().len(), 2);
        assert_eq!(registry.audit().count_denied(), 0);
        let event = registry.audit().last().expect("an event");
        assert_eq!(event.tool, "mcp:demo");
        assert_eq!(event.tick, 3);
        assert_eq!(event.session, "run_1");
    }

    #[test]
    fn a_server_that_wants_a_process_is_refused_with_the_existing_code() {
        // The directory is granted so the *process* permission is the one that is missing: a
        // refusal always names the first capability the grant refuses, and the set is ordered.
        let grant = CapabilityGrant::deny_all().allow_scope(FsScope::Scratch);
        let mut registry = McpServerRegistry::new(grant);
        let error = registry
            .register(Tick::ZERO, "run_1", "demo", fake_spec())
            .expect_err("process is not granted");

        assert_eq!(error.code(), ManifestErrorCode::PermissionNotGranted);
        assert_eq!(
            error.detail(),
            Some("process code=process_not_granted"),
            "the detail names the refused request and its deny code"
        );

        assert!(!registry.is_registered("demo"), "no half registration");
        assert_eq!(registry.len(), 0);
        assert_eq!(registry.audit().count_denied(), 1);
        assert!(registry.audit().last().expect("an event").is_denied());
    }

    #[test]
    fn a_server_that_wants_a_host_is_refused_when_the_grant_names_none() {
        let spec = fake_spec().with_allowed_hosts(vec!["example.com".to_owned()]);
        let mut registry = McpServerRegistry::new(permissive_grant());
        let error = registry
            .register(Tick::ZERO, "run_1", "demo", spec)
            .expect_err("network is not granted");

        assert_eq!(error.code(), ManifestErrorCode::PermissionNotGranted);
        assert_eq!(
            error.detail(),
            Some("network:example.com code=network_not_allowlisted")
        );
        assert_eq!(registry.len(), 0);
    }

    #[test]
    fn a_server_that_wants_a_host_is_admitted_when_the_grant_names_it() {
        let grant = permissive_grant()
            .allow_host("example.com")
            .expect("a host rule parses");
        let spec = fake_spec().with_allowed_hosts(vec!["example.com".to_owned()]);
        let mut registry = McpServerRegistry::new(grant);
        registry
            .register(Tick::ZERO, "run_1", "demo", spec)
            .expect("the grant names the host");
        assert_eq!(registry.audit().len(), 3);
        assert_eq!(registry.audit().count_of("network:example.com"), 1);
    }

    #[test]
    fn a_duplicate_id_is_refused_and_keeps_the_first_registration() {
        let mut registry = McpServerRegistry::new(permissive_grant());
        registry
            .register(Tick::ZERO, "run_1", "demo", fake_spec())
            .expect("first registration");
        let error = registry
            .register(Tick::ZERO, "run_1", "demo", fake_spec())
            .expect_err("the id is taken");
        assert_eq!(error.code(), ManifestErrorCode::DuplicatePluginId);
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn a_server_id_that_is_not_a_snake_case_name_is_refused() {
        for id in ["", "Demo", "1demo", "-demo", "demo server"] {
            let mut registry = McpServerRegistry::new(permissive_grant());
            let error = registry
                .register(Tick::ZERO, "run_1", id, fake_spec())
                .expect_err("the id is not a name");
            assert_eq!(error.code(), ManifestErrorCode::InvalidId, "id {id:?}");
            assert_eq!(registry.len(), 0);
        }
    }

    #[test]
    fn a_spec_that_fails_its_own_validation_is_refused_as_malformed() {
        let relative = ServerSpec::new("fake-mcp-server", fixture_root());
        let mut registry = McpServerRegistry::new(permissive_grant());
        let error = registry
            .register(Tick::ZERO, "run_1", "demo", relative)
            .expect_err("a relative executable is not a spec");
        assert_eq!(error.code(), ManifestErrorCode::Malformed);
        assert!(
            error
                .detail()
                .is_some_and(|detail| detail.starts_with("server spec:")),
            "the detail carries the spec code: {error}"
        );
        assert_eq!(registry.len(), 0);
    }

    #[test]
    fn the_registry_holds_at_most_sixteen_servers() {
        let mut registry = McpServerRegistry::new(permissive_grant());
        for index in 0..MAX_MCP_SERVERS {
            registry
                .register(Tick::ZERO, "run_1", &format!("server_{index}"), fake_spec())
                .expect("within the ceiling");
        }
        assert_eq!(registry.len(), MAX_MCP_SERVERS);
        let error = registry
            .register(Tick::ZERO, "run_1", "server_overflow", fake_spec())
            .expect_err("past the ceiling");
        assert_eq!(error.code(), ManifestErrorCode::TooLarge);
        assert_eq!(registry.len(), MAX_MCP_SERVERS);
    }

    #[test]
    fn a_granted_call_reaches_the_connection_and_is_audited() {
        let mut registry = McpServerRegistry::new(permissive_grant());
        registry
            .register(Tick::ZERO, "run_1", "demo", fake_spec())
            .expect("registration is permitted");
        let before = registry.audit().hash();

        let mut dispatch = RecordingDispatch::new();
        let result = registry
            .call_tool(
                Tick::new(9),
                "run_1",
                "demo",
                "echo",
                json!({"text": "hi"}),
                &mut dispatch,
            )
            .expect("the call is permitted");

        assert_eq!(dispatch.calls.len(), 1);
        assert_eq!(dispatch.calls[0].0, "echo");
        assert_eq!(dispatch.calls[0].1, json!({"text": "hi"}));
        assert_eq!(result.raw()["content"][0]["text"], "ok");

        assert_ne!(registry.audit().hash(), before, "the gate wrote an event");
        let event = registry.audit().last().expect("an event");
        assert_eq!(event.tool, "mcp:demo/echo");
        assert_eq!(event.capability, "process");
        assert!(!event.is_denied());
        assert_eq!(event.tick, 9);
    }

    #[test]
    fn a_narrowed_grant_refuses_the_next_call_and_never_reaches_the_connection() {
        let mut registry = McpServerRegistry::new(permissive_grant());
        registry
            .register(Tick::ZERO, "run_1", "demo", fake_spec())
            .expect("registration is permitted");
        registry.set_grant(CapabilityGrant::deny_all().allow_scope(FsScope::Scratch));

        let mut dispatch = RecordingDispatch::new();
        let error = registry
            .call_tool(
                Tick::new(4),
                "run_1",
                "demo",
                "echo",
                json!({}),
                &mut dispatch,
            )
            .expect_err("the narrowed grant permits nothing");

        assert!(error.is_refused(), "the refusal is the gate, not the wire");
        let refusal = error.refusal().expect("a refusal");
        assert_eq!(refusal.code(), ManifestErrorCode::PermissionNotGranted);
        assert!(
            refusal
                .detail()
                .is_some_and(|detail| detail.contains("code=process_not_granted")),
            "the detail carries the deny code: {refusal}"
        );
        assert!(dispatch.calls.is_empty(), "nothing was sent");
        assert!(registry.audit().last().expect("an event").is_denied());
        assert_eq!(registry.audit().count_denied(), 1);
        assert_eq!(registry.len(), 1, "narrowing does not unregister");
    }

    #[test]
    fn a_permit_cannot_be_obtained_for_an_unknown_server() {
        let mut registry = McpServerRegistry::new(permissive_grant());
        let error = registry
            .authorize_tools_call(Tick::ZERO, "run_1", "nobody", "echo")
            .expect_err("no such server");
        assert_eq!(error.code(), ManifestErrorCode::MissingField);
        assert!(
            error
                .detail()
                .is_some_and(|detail| detail.contains("nobody")),
            "the detail names the server: {error}"
        );
    }

    #[test]
    fn an_empty_or_overlong_tool_name_is_refused_before_the_gate() {
        let mut registry = McpServerRegistry::new(permissive_grant());
        registry
            .register(Tick::ZERO, "run_1", "demo", fake_spec())
            .expect("registration is permitted");
        let long = "t".repeat(MAX_MCP_TOOL_NAME_BYTES + 1);
        for tool in ["", long.as_str()] {
            let error = registry
                .authorize_tools_call(Tick::ZERO, "run_1", "demo", tool)
                .expect_err("not a tool name");
            assert_eq!(error.code(), ManifestErrorCode::InvalidName);
        }
    }

    #[test]
    fn a_permit_dispatches_exactly_the_tool_it_was_granted_for() {
        let mut registry = McpServerRegistry::new(permissive_grant());
        registry
            .register(Tick::ZERO, "run_1", "demo", fake_spec())
            .expect("registration is permitted");
        let permit = registry
            .authorize_tools_call(Tick::ZERO, "run_1", "demo", "echo")
            .expect("permitted");
        assert_eq!(permit.server(), "demo");
        assert_eq!(permit.tool(), "echo");

        let mut dispatch = RecordingDispatch::new();
        permit
            .dispatch(&mut dispatch, json!({"text": "yes"}))
            .expect("the canned connection answers");
        assert_eq!(dispatch.calls.len(), 1);
        assert_eq!(dispatch.calls[0].0, "echo");
    }

    #[test]
    fn a_dispatch_failure_is_reported_as_the_connection_failing() {
        struct Refusing;
        impl McpDispatch for Refusing {
            fn dispatch_tool_call(
                &mut self,
                _call: &McpToolCall,
            ) -> Result<ToolCallResult, McpError> {
                Err(McpError::wire(
                    mcp_client::WireCode::ProcessExited,
                    "the server exited with exit status: 1",
                ))
            }
        }

        let mut registry = McpServerRegistry::new(permissive_grant());
        registry
            .register(Tick::ZERO, "run_1", "demo", fake_spec())
            .expect("registration is permitted");
        let error = registry
            .call_tool(
                Tick::ZERO,
                "run_1",
                "demo",
                "echo",
                json!({}),
                &mut Refusing,
            )
            .expect_err("the connection refuses");
        assert!(!error.is_refused());
        assert_eq!(
            error.dispatch_error().and_then(McpError::code),
            Some(mcp_client::WireCode::ProcessExited)
        );
        assert_eq!(
            error.to_string(),
            "dispatch: process_exited: the server exited with exit status: 1"
        );
    }
}
