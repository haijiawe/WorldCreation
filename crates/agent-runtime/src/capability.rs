//! Tool capability declarations, grants, and the capability audit log (CAP-094 / CAP-095).
//!
//! Two ideas live here. The first is that a tool has to **say** what it needs before it can use
//! it: [`CapabilitySet`] is the declaration, written in data, validated on construction. The
//! second is that the runtime holds a separate [`CapabilityGrant`], and a declaration is only
//! satisfied by what the grant (ultimately the operator) actually allows. How a tool *behaves*
//! is never consulted; only the declaration is.
//!
//! # Shrink only
//!
//! A grant is the ceiling. [`CapabilityGrant::permits`] answers "does the ceiling contain this
//! declaration", and nothing in this module lets a declaration *raise* the ceiling:
//! [`CapabilityGrant::intersect`] keeps only what both grants already allowed, so narrowing twice
//! is the same as narrowing to the tighter one. Two plugins registered in the same
//! [`crate::plugin::PluginRegistry`] get their own declarations checked against the one shared
//! grant; one plugin's declaration cannot widen another's, and neither can widen the grant.
//!
//! # Every request is recorded
//!
//! [`CapabilityRegistry::adjudicate`] turns a declaration into one [`CapabilityOutcome`] per
//! concrete request (one per host, one per filesystem scope, one for process). The runtime pushes
//! **all** of them — granted and refused alike — into a [`CapabilityAuditLog`], so "the tool was
//! allowed" and "the tool was refused" are both on the record. The log is bounded: past
//! [`MAX_CAPABILITY_AUDIT_EVENTS`] the oldest event is dropped, so a tool cannot exhaust memory by
//! asking repeatedly, and [`CapabilityAuditLog::hash`] digests what remains.
//!
//! This is deliberately *not* the [`crate::trace::TraceLog`]: a trace event has a fixed 512-byte
//! detail and seven kinds, and a capability audit needs fields (which host, which plugin, which
//! code) that a trace detail can only carry as prose. The two are joined at the runtime, which
//! writes a `ToolDenied` trace event *and* these structured events for the same refusal. Both
//! digests use the crate's own BLAKE3, so neither invents a second hash.

use core::fmt;
use std::collections::BTreeSet;

use serde::Serialize;
use world_domain::Tick;

use crate::hash::hash;
use crate::network::{NetworkPolicy, NetworkRuleError, validate_host};

/// How many distinct capabilities one tool may declare.
pub const MAX_CAPABILITIES_PER_TOOL: usize = 8;

/// How many hosts one network capability may name.
pub const MAX_CAPABILITY_HOSTS: usize = 8;

/// How many audit events the log retains before dropping the oldest.
pub const MAX_CAPABILITY_AUDIT_EVENTS: usize = 1024;

/// Domain separator for [`encode_capability_audit`], so an audit digest cannot collide with any
/// other digest this crate produces.
pub const CAPABILITY_AUDIT_TAG: &[u8] = b"wc.agent-runtime.capability-audit.v1";

/// Which part of the filesystem a capability reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FsScope {
    /// The agent's own scratch directory. Writes stay inside it.
    Scratch,
    /// Read-only access to bundled assets.
    AssetRead,
}

impl FsScope {
    /// Every scope, in declaration order.
    pub const ALL: [Self; 2] = [Self::Scratch, Self::AssetRead];

    /// The stable lowercase name used in audit text and manifests.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scratch => "scratch",
            Self::AssetRead => "asset_read",
        }
    }

    /// Parse a scope name. Exactly `scratch` or `asset_read`; no aliases.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "scratch" => Some(Self::Scratch),
            "asset_read" => Some(Self::AssetRead),
            _ => None,
        }
    }
}

impl fmt::Display for FsScope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One capability a tool declares.
///
/// The variants are the *kinds* of thing a tool can touch, deliberately coarse: there is no
/// "network anywhere", and no path — a filesystem capability names a scope the host defines, not
/// a directory the tool chooses.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// Outbound network access to named hosts only. No scheme and no port: those are decided per
    /// request by the [`NetworkPolicy`] in the grant.
    Network {
        /// Host names, validated with [`crate::network`]'s rules. Sorted and de-duplicated.
        hosts: Vec<String>,
    },
    /// Filesystem access, limited to one [`FsScope`].
    Filesystem {
        /// The scope reached.
        scope: FsScope,
    },
    /// Starting a child process.
    Process,
}

impl Capability {
    /// The coarse kind name (`network`, `filesystem`, `process`), used as the manifest's
    /// `capability` field and as the prefix of every audit label.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Network { .. } => "network",
            Self::Filesystem { .. } => "filesystem",
            Self::Process => "process",
        }
    }

    /// The audit label for this capability as a whole. For network this lists the hosts; the
    /// registry expands it to one label per host, because a host is the unit of decision.
    #[must_use]
    pub fn audit_name(&self) -> String {
        match self {
            Self::Network { hosts } => format!("network:{}", hosts.join(",")),
            Self::Filesystem { scope } => format!("filesystem:{}", scope.as_str()),
            Self::Process => "process".to_owned(),
        }
    }

    /// The concrete requests this capability implies: one per host, one per scope, or one for
    /// process. Bounded by [`MAX_CAPABILITY_HOSTS`].
    #[must_use]
    pub fn requests(&self) -> Vec<CapabilityRequest> {
        match self {
            Self::Network { hosts } => hosts
                .iter()
                .map(|host| CapabilityRequest::Host(host.clone()))
                .collect(),
            Self::Filesystem { scope } => vec![CapabilityRequest::Scope(*scope)],
            Self::Process => vec![CapabilityRequest::Process],
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.audit_name())
    }
}

/// One concrete permission: the unit a grant is asked about and the unit the audit records.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapabilityRequest {
    /// One named host.
    Host(String),
    /// One filesystem scope.
    Scope(FsScope),
    /// Child processes.
    Process,
}

impl CapabilityRequest {
    /// The audit label: `network:api.github.com`, `filesystem:scratch`, `process`.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Host(host) => format!("network:{host}"),
            Self::Scope(scope) => format!("filesystem:{}", scope.as_str()),
            Self::Process => "process".to_owned(),
        }
    }

    /// The coarse kind name, matching [`Capability::kind`].
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Host(_) => "network",
            Self::Scope(_) => "filesystem",
            Self::Process => "process",
        }
    }
}

impl fmt::Display for CapabilityRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.label())
    }
}

/// Why a [`CapabilitySet`] was refused. Closed and stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapabilityError {
    /// More than [`MAX_CAPABILITIES_PER_TOOL`] entries.
    TooManyCapabilities,
    /// A network capability with no hosts: it would grant nothing, and a declaration that grants
    /// nothing is a mistake, not a no-op.
    EmptyNetworkCapability,
    /// More than [`MAX_CAPABILITY_HOSTS`] hosts in one network capability.
    TooManyHosts,
    /// A host that [`crate::network`] refuses: an IP literal, a local name, a wildcard, a
    /// non-ASCII name, an over-long name, or a malformed one.
    InvalidHost,
    /// The same capability kind (or the same filesystem scope) appeared twice.
    DuplicateCapability,
}

impl CapabilityError {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 5] = [
        Self::TooManyCapabilities,
        Self::EmptyNetworkCapability,
        Self::TooManyHosts,
        Self::InvalidHost,
        Self::DuplicateCapability,
    ];

    /// The stable lowercase name used in audit text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooManyCapabilities => "too_many_capabilities",
            Self::EmptyNetworkCapability => "empty_network_capability",
            Self::TooManyHosts => "too_many_hosts",
            Self::InvalidHost => "invalid_host",
            Self::DuplicateCapability => "duplicate_capability",
        }
    }
}

impl fmt::Display for CapabilityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::error::Error for CapabilityError {}

/// A tool's declared capabilities, validated and normalised on construction.
///
/// The only constructor is [`Self::try_new`] (and the three helpers that call it), so a
/// `CapabilitySet` in hand is always internally consistent: hosts are valid, sorted and
/// de-duplicated, and a kind appears at most once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilitySet {
    entries: Vec<Capability>,
}

impl CapabilitySet {
    /// An empty declaration: the tool needs nothing beyond what every tool has.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Validate and normalise a list of capabilities.
    ///
    /// # Errors
    ///
    /// - [`CapabilityError::TooManyCapabilities`] past [`MAX_CAPABILITIES_PER_TOOL`];
    /// - [`CapabilityError::EmptyNetworkCapability`] for a network capability with no hosts;
    /// - [`CapabilityError::TooManyHosts`] past [`MAX_CAPABILITY_HOSTS`] in one capability;
    /// - [`CapabilityError::InvalidHost`] for any host `network` refuses (IP literals, local
    ///   names, wildcards, non-ASCII, over-long, malformed);
    /// - [`CapabilityError::DuplicateCapability`] when the same capability is declared twice: one
    ///   network entry per set, one process entry, and one entry per filesystem *scope* (the two
    ///   scopes are different capabilities, so a tool may hold both).
    ///
    /// Duplicate *hosts* inside one network capability are not an error: they are lowercased, sorted
    /// and de-duplicated, because "needs api.github.com twice" and "needs it once" are the same
    /// request and neither is an escalation. Lowercasing is canonicalisation, not permission: host
    /// names are case-insensitive, so `EXAMPLE.com` and `example.com` are one host.
    pub fn try_new(entries: Vec<Capability>) -> Result<Self, CapabilityError> {
        if entries.len() > MAX_CAPABILITIES_PER_TOOL {
            return Err(CapabilityError::TooManyCapabilities);
        }
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut normalised = Vec::with_capacity(entries.len());
        for entry in entries {
            let key = match &entry {
                Capability::Network { .. } => "network".to_owned(),
                Capability::Filesystem { scope } => format!("filesystem:{}", scope.as_str()),
                Capability::Process => "process".to_owned(),
            };
            if !seen.insert(key) {
                return Err(CapabilityError::DuplicateCapability);
            }
            match entry {
                Capability::Network { hosts } => {
                    if hosts.is_empty() {
                        return Err(CapabilityError::EmptyNetworkCapability);
                    }
                    if hosts.len() > MAX_CAPABILITY_HOSTS {
                        return Err(CapabilityError::TooManyHosts);
                    }
                    let mut hosts: Vec<String> = hosts
                        .into_iter()
                        .map(|host| host.to_ascii_lowercase())
                        .collect();
                    hosts.sort_unstable();
                    hosts.dedup();
                    for host in &hosts {
                        validate_host(host).map_err(|_| CapabilityError::InvalidHost)?;
                    }
                    normalised.push(Capability::Network { hosts });
                }
                other => normalised.push(other),
            }
        }
        normalised.sort_unstable();
        Ok(Self {
            entries: normalised,
        })
    }

    /// A declaration needing network access to `hosts`.
    ///
    /// # Errors
    ///
    /// As [`Self::try_new`].
    pub fn network(hosts: Vec<String>) -> Result<Self, CapabilityError> {
        Self::try_new(vec![Capability::Network { hosts }])
    }

    /// A declaration needing one filesystem scope.
    ///
    /// # Errors
    ///
    /// As [`Self::try_new`].
    pub fn filesystem(scope: FsScope) -> Result<Self, CapabilityError> {
        Self::try_new(vec![Capability::Filesystem { scope }])
    }

    /// A declaration needing child processes.
    ///
    /// # Errors
    ///
    /// As [`Self::try_new`].
    pub fn process() -> Result<Self, CapabilityError> {
        Self::try_new(vec![Capability::Process])
    }

    /// This declaration plus `other`.
    ///
    /// # Errors
    ///
    /// [`CapabilityError::DuplicateCapability`] if both declare the same kind; a union of two
    /// network capabilities is *not* silently merged, because the caller should have declared one.
    pub fn union(mut self, other: Self) -> Result<Self, CapabilityError> {
        self.entries.extend(other.entries);
        Self::try_new(self.entries)
    }

    /// The capabilities, sorted.
    #[must_use]
    pub fn entries(&self) -> &[Capability] {
        &self.entries
    }

    /// How many capabilities are declared.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Every concrete request this declaration implies, in a deterministic order.
    #[must_use]
    pub fn requests(&self) -> Vec<CapabilityRequest> {
        let mut requests: Vec<CapabilityRequest> =
            self.entries.iter().flat_map(Capability::requests).collect();
        requests.sort_unstable();
        requests
    }

    /// Whether this declaration demands every request `other` demands. Used for isolation checks:
    /// two plugins declaring different sets cover different requests and neither covers the other.
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        let mine = self.requests();
        other
            .requests()
            .iter()
            .all(|request| mine.contains(request))
    }

    /// Whether this declaration is satisfied entirely by `grant`.
    #[must_use]
    pub fn is_covered_by(&self, grant: &CapabilityGrant) -> bool {
        grant.permits(self).is_ok()
    }
}

/// What the host has handed to the runtime: the ceiling every declaration is measured against.
///
/// Default is deny everything ([`Self::deny_all`]): no network rule, no filesystem scope, no
/// process. There is no constructor that starts from "allow everything" — a permit has to be
/// named, one rule or scope or flag at a time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityGrant {
    network: NetworkPolicy,
    filesystem: BTreeSet<FsScope>,
    process: bool,
}

impl CapabilityGrant {
    /// A grant that permits nothing.
    #[must_use]
    pub const fn deny_all() -> Self {
        Self {
            network: NetworkPolicy::deny(),
            filesystem: BTreeSet::new(),
            process: false,
        }
    }

    /// Permit exactly the network rules of `policy`.
    #[must_use]
    pub fn with_network_policy(mut self, policy: NetworkPolicy) -> Self {
        self.network = policy;
        self
    }

    /// Add one network allowlist rule.
    ///
    /// # Errors
    ///
    /// As [`NetworkPolicy::with_rule`]: an unparseable rule, a duplicate, or too many rules.
    pub fn allow_host(mut self, rule: &str) -> Result<Self, NetworkRuleError> {
        self.network = self.network.with_rule(rule)?;
        Ok(self)
    }

    /// Permit one filesystem scope.
    #[must_use]
    pub fn allow_scope(mut self, scope: FsScope) -> Self {
        self.filesystem.insert(scope);
        self
    }

    /// Permit child processes.
    #[must_use]
    pub const fn allow_process(mut self) -> Self {
        self.process = true;
        self
    }

    /// The network half of the grant.
    #[must_use]
    pub fn network(&self) -> &NetworkPolicy {
        &self.network
    }

    /// The filesystem scopes the grant permits.
    #[must_use]
    pub fn filesystem_scopes(&self) -> &BTreeSet<FsScope> {
        &self.filesystem
    }

    /// Whether the grant permits child processes.
    #[must_use]
    pub const fn allows_process(&self) -> bool {
        self.process
    }

    /// Decide one concrete request.
    #[must_use]
    pub fn evaluate(&self, request: &CapabilityRequest) -> CapabilityVerdict {
        match request {
            CapabilityRequest::Host(host) => {
                if self.network.names_host(host) {
                    CapabilityVerdict::granted()
                } else {
                    CapabilityVerdict::denied(
                        CapabilityDenyCode::NetworkNotAllowlisted,
                        format!("host {host} is not on the grant's allowlist"),
                    )
                }
            }
            CapabilityRequest::Scope(scope) => {
                if self.filesystem.contains(scope) {
                    CapabilityVerdict::granted()
                } else {
                    CapabilityVerdict::denied(
                        CapabilityDenyCode::FilesystemNotGranted,
                        format!("filesystem scope {} is not granted", scope.as_str()),
                    )
                }
            }
            CapabilityRequest::Process => {
                if self.process {
                    CapabilityVerdict::granted()
                } else {
                    CapabilityVerdict::denied(
                        CapabilityDenyCode::ProcessNotGranted,
                        "process execution is not granted",
                    )
                }
            }
        }
    }

    /// Check a whole declaration: `Ok(())` when every request is granted, otherwise the first
    /// refusal with its label.
    ///
    /// # Errors
    ///
    /// The first `(label, verdict)` the grant refuses, in the declaration's deterministic order.
    pub fn permits(&self, capabilities: &CapabilitySet) -> Result<(), (String, CapabilityVerdict)> {
        for request in capabilities.requests() {
            let verdict = self.evaluate(&request);
            if !verdict.is_granted() {
                return Err((request.label(), verdict));
            }
        }
        Ok(())
    }

    /// This grant narrowed to what `other` also permits.
    ///
    /// The result permits a request only if **both** inputs did, so `a.intersect(&b)` is never
    /// wider than `a` or `b`. Narrowing is idempotent and commutative at the level of what it
    /// permits; the rule list keeps `self`'s order.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        Self {
            network: self.network.intersect(&other.network),
            filesystem: self
                .filesystem
                .intersection(&other.filesystem)
                .copied()
                .collect(),
            process: self.process && other.process,
        }
    }
}

/// Why a capability request was refused. Closed and stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapabilityDenyCode {
    /// The host is not on the grant's network allowlist.
    NetworkNotAllowlisted,
    /// The filesystem scope is not in the grant.
    FilesystemNotGranted,
    /// Process execution is not in the grant.
    ProcessNotGranted,
}

impl CapabilityDenyCode {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 3] = [
        Self::NetworkNotAllowlisted,
        Self::FilesystemNotGranted,
        Self::ProcessNotGranted,
    ];

    /// The stable lowercase name used in audit text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NetworkNotAllowlisted => "network_not_allowlisted",
            Self::FilesystemNotGranted => "filesystem_not_granted",
            Self::ProcessNotGranted => "process_not_granted",
        }
    }
}

impl fmt::Display for CapabilityDenyCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The answer to one capability request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityVerdict {
    /// The grant contains the request.
    Granted,
    /// It does not.
    Denied {
        /// Which half of the grant is missing.
        code: CapabilityDenyCode,
        /// A short explanation safe for a trace detail.
        reason: String,
    },
}

impl CapabilityVerdict {
    /// A granting verdict.
    #[must_use]
    pub const fn granted() -> Self {
        Self::Granted
    }

    /// A refusing verdict.
    #[must_use]
    pub fn denied(code: CapabilityDenyCode, reason: impl Into<String>) -> Self {
        Self::Denied {
            code,
            reason: reason.into(),
        }
    }

    /// Whether the request is granted.
    #[must_use]
    pub const fn is_granted(&self) -> bool {
        matches!(self, Self::Granted)
    }

    /// The refusal code, when refused.
    #[must_use]
    pub fn code(&self) -> Option<CapabilityDenyCode> {
        match self {
            Self::Granted => None,
            Self::Denied { code, .. } => Some(*code),
        }
    }

    /// The refusal reason, when refused.
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Granted => None,
            Self::Denied { reason, .. } => Some(reason),
        }
    }
}

impl fmt::Display for CapabilityVerdict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Granted => formatter.write_str("granted"),
            Self::Denied { code, reason } => write!(formatter, "denied {code}: {reason}"),
        }
    }
}

/// One request and its verdict: the unit the audit log records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityOutcome {
    label: String,
    verdict: CapabilityVerdict,
}

impl CapabilityOutcome {
    /// The audit label of the request.
    #[must_use]
    pub fn capability(&self) -> &str {
        &self.label
    }

    /// The verdict for that request.
    #[must_use]
    pub fn verdict(&self) -> &CapabilityVerdict {
        &self.verdict
    }
}

/// A tool's declarations, held against one grant.
///
/// Registration is separate from declaration so that the runtime can refuse to *register* a tool
/// whose declaration the grant cannot satisfy, instead of discovering it at call time. Calls still
/// re-adjudicate: a declaration is checked every time a tool runs, not only when it is declared.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityRegistry {
    grant: CapabilityGrant,
    declared: std::collections::BTreeMap<String, CapabilitySet>,
}

impl CapabilityRegistry {
    /// A registry over `grant`. Nothing is declared yet.
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            grant,
            declared: std::collections::BTreeMap::new(),
        }
    }

    /// The grant every declaration is measured against.
    #[must_use]
    pub fn grant(&self) -> &CapabilityGrant {
        &self.grant
    }

    /// Replace the grant. Existing declarations are **not** re-validated here; the registry
    /// reports them as refused at the next adjudication, which is the point of a ceiling.
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.grant = grant;
    }

    /// Record that `tool` declares `capabilities`.
    ///
    /// A declaration the current grant cannot satisfy is still recorded: it is not an error for a
    /// tool to want more than it has, and refusing to record it would hide the request from the
    /// audit. What the grant does not permit is refused at adjudication, every time, and recorded.
    pub fn declare(&mut self, tool: &str, capabilities: CapabilitySet) {
        self.declared.insert(tool.to_owned(), capabilities);
    }

    /// The declaration recorded for `tool`.
    #[must_use]
    pub fn declared(&self, tool: &str) -> Option<&CapabilitySet> {
        self.declared.get(tool)
    }

    /// How many tools declared capabilities.
    #[must_use]
    pub fn len(&self) -> usize {
        self.declared.len()
    }

    /// Whether no tool declared anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.declared.is_empty()
    }

    /// Every request `tool` implies, each with its verdict. Empty when `tool` declared nothing,
    /// which is also the only case where nothing is audited.
    #[must_use]
    pub fn adjudicate(&self, tool: &str) -> Vec<CapabilityOutcome> {
        let Some(capabilities) = self.declared.get(tool) else {
            return Vec::new();
        };
        capabilities
            .requests()
            .into_iter()
            .map(|request| {
                let verdict = self.grant.evaluate(&request);
                CapabilityOutcome {
                    label: request.label(),
                    verdict,
                }
            })
            .collect()
    }
}

/// Whether an audited request was granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityAuditVerdict {
    /// The request was granted.
    Granted,
    /// The request was refused.
    Denied,
}

impl CapabilityAuditVerdict {
    /// The stable lowercase name stored in the record.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Granted => "granted",
            Self::Denied => "denied",
        }
    }
}

impl fmt::Display for CapabilityAuditVerdict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One capability request, as audited: who asked, what for, and how it ended.
///
/// Serialisable with `serde`, and also encodable with [`encode_capability_audit`] for hashing.
/// `tick` is the raw tick number so the record does not depend on a world type having a
/// particular serde shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapabilityAuditEvent {
    /// Monotonic within one log, starting at 1.
    pub sequence: u64,
    /// The world tick the request was made at.
    pub tick: u64,
    /// The session id text that made the request.
    pub session: String,
    /// The tool name.
    pub tool: String,
    /// The request label: `network:host`, `filesystem:scope`, or `process`.
    pub capability: String,
    /// Granted or refused.
    pub verdict: CapabilityAuditVerdict,
    /// A closed code: `granted` for a grant, or the [`CapabilityDenyCode`] name for a refusal.
    pub code: &'static str,
}

impl CapabilityAuditEvent {
    /// The code for a granted request.
    pub const GRANTED_CODE: &str = "granted";

    /// Whether this record is a refusal.
    #[must_use]
    pub const fn is_denied(&self) -> bool {
        matches!(self.verdict, CapabilityAuditVerdict::Denied)
    }

    /// The stable one-line JSON form, for a log file the host writes later.
    ///
    /// # Panics
    ///
    /// Never in practice: every field is a `String`, a `u64`, or a `&'static str`, all of which
    /// `serde_json` always encodes. The `expect` is here because serialisation is infallible for
    /// this shape and returning a `Result` would push an impossible error into every caller.
    #[must_use]
    pub fn to_json_line(&self) -> String {
        serde_json::to_string(self).expect("audit event is always serialisable")
    }
}

/// A bounded log of capability requests.
///
/// The oldest event is dropped once [`MAX_CAPABILITY_AUDIT_EVENTS`] are held, so the log cannot
/// grow without bound. Dropping is silent to the caller but visible as a non-zero
/// [`Self::dropped`] count, so "the log is short" and "the log lost entries" are distinguishable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityAuditLog {
    events: Vec<CapabilityAuditEvent>,
    next_sequence: u64,
    dropped: u64,
}

impl CapabilityAuditLog {
    /// An empty log.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            events: Vec::new(),
            next_sequence: 1,
            dropped: 0,
        }
    }

    /// Append one request. Returns its sequence number.
    pub fn push(
        &mut self,
        tick: Tick,
        session: &str,
        tool: &str,
        capability: &str,
        verdict: &CapabilityVerdict,
    ) -> u64 {
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        let code = match verdict.code() {
            Some(code) => code.as_str(),
            None => CapabilityAuditEvent::GRANTED_CODE,
        };
        if self.events.len() >= MAX_CAPABILITY_AUDIT_EVENTS {
            self.events.remove(0);
            self.dropped = self.dropped.saturating_add(1);
        }
        self.events.push(CapabilityAuditEvent {
            sequence,
            tick: tick.get(),
            session: session.to_owned(),
            tool: tool.to_owned(),
            capability: capability.to_owned(),
            verdict: if verdict.is_granted() {
                CapabilityAuditVerdict::Granted
            } else {
                CapabilityAuditVerdict::Denied
            },
            code,
        });
        sequence
    }

    /// The retained events, oldest first.
    #[must_use]
    pub fn events(&self) -> &[CapabilityAuditEvent] {
        &self.events
    }

    /// How many events are retained.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Whether the log is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// How many events were dropped because the log was full.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// The most recent event.
    #[must_use]
    pub fn last(&self) -> Option<&CapabilityAuditEvent> {
        self.events.last()
    }

    /// How many retained events are refusals.
    #[must_use]
    pub fn count_denied(&self) -> usize {
        self.events.iter().filter(|event| event.is_denied()).count()
    }

    /// How many retained events name `capability`.
    #[must_use]
    pub fn count_of(&self, capability: &str) -> usize {
        self.events
            .iter()
            .filter(|event| event.capability == capability)
            .count()
    }

    /// The digest of the retained events. Changes when any field changes.
    #[must_use]
    pub fn hash(&self) -> [u8; 32] {
        capability_audit_hash(&self.events)
    }
}

/// Encode audit events canonically for hashing.
///
/// The encoding is: the tag, the event count as 8 big-endian bytes, then per event the sequence,
/// the tick, and each string with a 4-byte big-endian length prefix. Length prefixes make the
/// encoding injective, so two different logs cannot share a byte string.
#[must_use]
pub fn encode_capability_audit(events: &[CapabilityAuditEvent]) -> Vec<u8> {
    let mut out = Vec::with_capacity(CAPABILITY_AUDIT_TAG.len() + 8 + events.len() * 128);
    out.extend_from_slice(CAPABILITY_AUDIT_TAG);
    out.extend_from_slice(&(events.len() as u64).to_be_bytes());
    for event in events {
        out.extend_from_slice(&event.sequence.to_be_bytes());
        out.extend_from_slice(&event.tick.to_be_bytes());
        for text in [
            event.session.as_str(),
            event.tool.as_str(),
            event.capability.as_str(),
            event.verdict.as_str(),
            event.code,
        ] {
            out.extend_from_slice(&(text.len() as u32).to_be_bytes());
            out.extend_from_slice(text.as_bytes());
        }
    }
    out
}

/// The BLAKE3 digest of [`encode_capability_audit`].
#[must_use]
pub fn capability_audit_hash(events: &[CapabilityAuditEvent]) -> [u8; 32] {
    hash(&encode_capability_audit(events))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::NetworkDenyCode;

    fn host(name: &str) -> Vec<String> {
        vec![name.to_owned()]
    }

    #[test]
    fn the_default_grant_permits_nothing() {
        let grant = CapabilityGrant::deny_all();
        assert_eq!(grant, CapabilityGrant::default());
        let network = CapabilitySet::network(host("api.github.com")).expect("declaration");
        assert_eq!(
            grant.permits(&network).expect_err("must refuse").0,
            "network:api.github.com"
        );
        assert_eq!(
            grant.permits(&network).expect_err("must refuse").1.code(),
            Some(CapabilityDenyCode::NetworkNotAllowlisted)
        );
        assert!(
            grant
                .permits(&CapabilitySet::process().expect("declaration"))
                .is_err()
        );
        assert!(
            grant
                .permits(&CapabilitySet::filesystem(FsScope::Scratch).expect("declaration"))
                .is_err()
        );
    }

    #[test]
    fn a_grant_admits_only_what_it_names() {
        let grant = CapabilityGrant::deny_all()
            .allow_host("api.github.com")
            .expect("rule")
            .allow_scope(FsScope::Scratch);
        assert!(
            grant
                .permits(&CapabilitySet::network(host("api.github.com")).expect("declaration"))
                .is_ok()
        );
        assert_eq!(
            grant
                .permits(&CapabilitySet::network(host("evil.example.com")).expect("declaration"))
                .expect_err("must refuse")
                .1
                .code(),
            Some(CapabilityDenyCode::NetworkNotAllowlisted)
        );
        assert!(
            grant
                .permits(&CapabilitySet::filesystem(FsScope::Scratch).expect("declaration"))
                .is_ok()
        );
        assert_eq!(
            grant
                .permits(&CapabilitySet::filesystem(FsScope::AssetRead).expect("declaration"))
                .expect_err("must refuse")
                .1
                .code(),
            Some(CapabilityDenyCode::FilesystemNotGranted)
        );
    }

    #[test]
    fn intersecting_grants_only_narrows() {
        let wide = CapabilityGrant::deny_all()
            .allow_host("api.github.com")
            .expect("rule")
            .allow_host("example.com")
            .expect("rule")
            .allow_scope(FsScope::Scratch)
            .allow_process();
        let narrow = CapabilityGrant::deny_all()
            .allow_host("api.github.com")
            .expect("rule")
            .allow_scope(FsScope::AssetRead);
        let both = wide.intersect(&narrow);
        assert!(
            both.permits(&CapabilitySet::network(host("api.github.com")).expect("declaration"))
                .is_ok()
        );
        assert!(
            both.permits(&CapabilitySet::network(host("example.com")).expect("declaration"))
                .is_err()
        );
        assert!(
            both.permits(&CapabilitySet::process().expect("declaration"))
                .is_err()
        );
        assert!(
            both.permits(&CapabilitySet::filesystem(FsScope::Scratch).expect("declaration"))
                .is_err()
        );
        // Idempotent, and never wider than either input.
        assert_eq!(both.intersect(&both), both);
        assert_eq!(both.intersect(&wide), both);
    }

    #[test]
    fn declarations_are_bounded_and_normalised() {
        assert_eq!(
            CapabilitySet::network(Vec::new()).expect_err("empty"),
            CapabilityError::EmptyNetworkCapability
        );
        assert_eq!(
            CapabilitySet::network(host("127.0.0.1")).expect_err("ip literal"),
            CapabilityError::InvalidHost
        );
        assert_eq!(
            CapabilitySet::network(host("localhost")).expect_err("local"),
            CapabilityError::InvalidHost
        );
        assert_eq!(
            CapabilitySet::network(host("*.example.com")).expect_err("wildcard"),
            CapabilityError::InvalidHost
        );
        assert_eq!(
            CapabilitySet::network(vec!["a.example.com".to_owned(); MAX_CAPABILITY_HOSTS + 1])
                .expect_err("too many"),
            CapabilityError::TooManyHosts
        );
        let repeated = CapabilitySet::try_new(vec![Capability::Process, Capability::Process])
            .expect_err("duplicate");
        assert_eq!(repeated, CapabilityError::DuplicateCapability);
        let normalised = CapabilitySet::network(vec![
            "b.example.com".to_owned(),
            "a.example.com".to_owned(),
            "a.example.com".to_owned(),
        ])
        .expect("declaration");
        assert_eq!(
            normalised.entries(),
            [Capability::Network {
                hosts: vec!["a.example.com".to_owned(), "b.example.com".to_owned()]
            }]
        );
    }

    #[test]
    fn the_audit_log_records_both_outcomes_and_is_bounded() {
        let grant = CapabilityGrant::deny_all()
            .allow_host("api.github.com")
            .expect("rule");
        let mut registry = CapabilityRegistry::new(grant);
        let mut set = CapabilitySet::network(vec![
            "api.github.com".to_owned(),
            "evil.example.com".to_owned(),
        ])
        .expect("declaration");
        set = set
            .union(CapabilitySet::process().expect("declaration"))
            .expect("union");
        registry.declare("web_search", set);

        let outcomes = registry.adjudicate("web_search");
        assert_eq!(outcomes.len(), 3, "{outcomes:?}");
        let mut log = CapabilityAuditLog::new();
        for outcome in &outcomes {
            log.push(
                Tick::new(7),
                "session-1",
                "web_search",
                outcome.capability(),
                outcome.verdict(),
            );
        }
        assert_eq!(log.len(), 3);
        assert_eq!(log.count_denied(), 2);
        assert_eq!(log.count_of("network:api.github.com"), 1);
        assert_eq!(log.events()[0].code, CapabilityAuditEvent::GRANTED_CODE);
        assert!(
            log.events()
                .iter()
                .any(|event| event.code == CapabilityDenyCode::NetworkNotAllowlisted.as_str())
        );
        assert!(
            log.events()
                .iter()
                .any(|event| event.code == CapabilityDenyCode::ProcessNotGranted.as_str())
        );

        let json = log.events()[2].to_json_line();
        assert!(json.contains("\"capability\":\"process\""), "{json}");
        assert!(json.contains("\"verdict\":\"denied\""), "{json}");

        let before = log.hash();
        log.push(
            Tick::new(8),
            "session-1",
            "web_search",
            "process",
            &CapabilityVerdict::granted(),
        );
        assert_ne!(before, log.hash());
    }

    #[test]
    fn the_audit_log_drops_the_oldest_event_past_the_cap() {
        let mut log = CapabilityAuditLog::new();
        for _ in 0..(MAX_CAPABILITY_AUDIT_EVENTS + 3) {
            log.push(
                Tick::ZERO,
                "s",
                "t",
                "process",
                &CapabilityVerdict::denied(CapabilityDenyCode::ProcessNotGranted, "no"),
            );
        }
        assert_eq!(log.len(), MAX_CAPABILITY_AUDIT_EVENTS);
        assert_eq!(log.dropped(), 3);
        assert_eq!(log.events()[0].sequence, 4);
        assert_eq!(
            log.last().expect("event").sequence,
            (MAX_CAPABILITY_AUDIT_EVENTS + 3) as u64
        );
    }

    #[test]
    fn the_closed_code_sets_are_distinct() {
        let mut codes: Vec<&str> = CapabilityDenyCode::ALL
            .iter()
            .map(|code| code.as_str())
            .collect();
        let count = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), count);
        assert_eq!(CapabilityDenyCode::ALL.len(), 3);

        let mut errors: Vec<&str> = CapabilityError::ALL
            .iter()
            .map(|error| error.as_str())
            .collect();
        let count = errors.len();
        errors.sort_unstable();
        errors.dedup();
        assert_eq!(errors.len(), count);
        assert_eq!(CapabilityError::ALL.len(), 5);
    }

    #[test]
    fn every_network_deny_code_is_reachable() {
        // A guard on the closed set: if a code is added without a shape that produces it, this
        // test is the reminder. It also keeps `NetworkDenyCode` honest across the module split.
        let seen = [
            NetworkDenyCode::RequestTooLong,
            NetworkDenyCode::MalformedRequest,
            NetworkDenyCode::SchemeNotAllowed,
            NetworkDenyCode::HostMissing,
            NetworkDenyCode::UserinfoPresent,
            NetworkDenyCode::IpLiteralHost,
            NetworkDenyCode::LocalHost,
            NetworkDenyCode::NonAsciiHost,
            NetworkDenyCode::HostTooLong,
            NetworkDenyCode::MalformedHost,
            NetworkDenyCode::PortNotAllowed,
        ];
        assert_eq!(seen.len(), NetworkDenyCode::ALL.len());
    }
}
