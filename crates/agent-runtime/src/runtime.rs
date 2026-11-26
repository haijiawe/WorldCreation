//! The runtime: sessions, the gate chain every tool call passes, and the audit trace.
//!
//! # One door
//!
//! `agent-runtime` is the only way an external agent reaches this world (contract §1). Every
//! capability the agent has therefore reduces to [`AgentRuntime::call_tool`], which is why that
//! one function carries all six non-negotiable rules from contract §4 and why it is written as
//! an explicit, ordered gate chain rather than as a set of hooks.
//!
//! # The gate chain, in order
//!
//! 1. **Session gate** — the session must exist and still be open. A closed session accepts
//!    nothing: not messages, not approvals, not calls.
//! 2. **Unknown tool** — the name must be in the [`ToolRegistry`]. That registry was validated
//!    at startup, so this also guarantees a usable schema exists for the name.
//! 3. **Size gate** — the raw argument text must be at most
//!    [`MAX_INPUT_TEXT_BYTES`].
//! 4. **Parse gate** — the text must be JSON at all; otherwise nothing can be validated.
//! 5. **Untrusted-input gate** — no string over 8 KiB, no nesting deeper than 16 (rule 4).
//! 6. **Schema gate** — the arguments must satisfy the tool's declared schema.
//! 7. **Budget gate** — asked with a pure `would_exceed`, so a refused call consumes nothing
//!    (rule 3).
//! 8. **ACL gate** — default deny: a tool not explicitly allowed is `AclDenied` (rule 1).
//! 9. **World-write gate** — a writing tool additionally needs the ACL's world-write
//!    capability; without it the code is `WorldWriteForbidden`.
//! 10. **Capability gate** — the capabilities the tool declared (network hosts, filesystem
//!     scopes, process) must each be inside the host's [`CapabilityGrant`]; a declaration outside
//!     it is refused. Every request is appended to the capability audit log, granted or refused,
//!     which is why "the tool was allowed" and "the tool was refused" are both on the record.
//!     A refusal is reported as `AclDenied` with the closed capability code in the reason
//!     (`capability=<label> code=<code>`), because [`DenyCode`] is frozen at seven values; the
//!     machine-readable code is the `code` field of the audit event, not that reason text.
//! 11. **Approval gate** — a tool that needs approval needs one that (a) was granted through
//!     this runtime, for this session, (b) names this tool, (c) is in effect at this tick, and
//!     (d) still has quota. Expiry is `NotApproved` plus a separate `ApprovalExpired` event
//!     (rule 2).
//! 12. **Commit** — only now are budget and approval quota spent, the `ToolCalled` event
//!     written, and the tool invoked.
//!
//! Two properties of that order are deliberate:
//!
//! * gates 1–9 only read state, and 7–11 are pure predicates. The one side effect among them is
//!   the capability audit append, which records the decision instead of changing it. Nothing a
//!   caller depends on is mutated before the commit: no budget is spent and no approval quota is
//!   consumed, so a refusal leaves the session exactly as it was.
//! * the budget is checked before the ACL and the approval. A session that has spent its budget
//!   is refused for that reason whatever else it is allowed to do, which keeps the refusal
//!   explainable: the operator sees "budget" and opens a new session instead of chasing a
//!   permission problem that is not there.
//!
//! # Every refusal is traced
//!
//! Rule 6: each denial appends exactly one `ToolDenied` event, and an expired approval appends
//! `ApprovalExpired` immediately before it. [`AgentRuntime::trace_hash`] therefore changes on
//! every refusal; the tests assert that rather than trusting it.
//!
//! # Read-only policy (rule 5)
//!
//! The ACL and budget are queryable — [`AgentRuntime::acl`], [`AgentRuntime::budget_limits`] and
//! [`AgentRuntime::budget`] hand out shared references only. `Acl` has no `&mut` mutator at all,
//! and the only budget mutation is a `pub(crate)` reservation the gate chain performs after it
//! has already approved the call. Nothing reachable from [`AgentTool`](crate::AgentTool) — which
//! sees only a [`ToolContext`] — can touch either. That is what rule 5 needs
//! from this slice: when a later slice adds a self-improvement loop, there is no write handle to
//! widen, so "self-improvement cannot change permissions" stays a structural property instead of
//! a review promise.

use core::fmt;
use std::collections::BTreeMap;

use serde_json::Value;
use world_domain::Tick;

use crate::acl::Acl;
use crate::approval::{Approval, ApprovalLedger, ApprovalVerdict};
use crate::budget::Budget;
use crate::capability::{
    CapabilityAuditEvent, CapabilityAuditLog, CapabilityGrant, CapabilityRegistry, CapabilitySet,
};
use crate::decision::{Decision, DenyCode};
use crate::error::{AgentError, ToolError};
use crate::message::{AgentRole, MAX_MESSAGE_BYTES, ToolCall};
use crate::session::{AgentSession, AgentSessionId};
use crate::tool::{ToolContext, ToolOutput, ToolRegistry};
use crate::trace::{TraceEvent, TraceKind, TraceLog};
use crate::untrusted::{MAX_INPUT_TEXT_BYTES, check_value};

/// How much of an untrusted tool name may appear in a trace detail.
const MAX_REPORTED_TOOL_NAME: usize = 48;

/// What the caller asks for: one tool call, with its arguments as the agent produced them.
///
/// The arguments stay raw JSON *text* rather than `serde_json::Value` so the runtime can bound
/// the size of what it was handed before a parser touches it. Text becomes a `Value` only inside
/// [`AgentRuntime::call_tool`], never in the session record: authoritative state is text, and
/// `serde_json` is only the tool-input codec (contract §6).
#[derive(Debug, Clone, Copy)]
pub struct ToolRequest<'a> {
    /// The tool name the agent asked for. Untrusted: it may be anything at all.
    pub tool: &'a str,
    /// The arguments, as raw JSON text from the agent.
    pub input_json: &'a str,
    /// The approval the caller believes authorises this call.
    ///
    /// This is a *claim*, not a credential: the runtime honours it only if its ledger shows the
    /// identical approval was granted through this runtime for this session. A model that writes
    /// "already approved" into its own transcript cannot mint one.
    pub approval: Option<&'a Approval>,
}

impl<'a> ToolRequest<'a> {
    /// A call claiming no approval.
    #[must_use]
    pub const fn new(tool: &'a str, input_json: &'a str) -> Self {
        Self {
            tool,
            input_json,
            approval: None,
        }
    }

    /// The same call, claiming `approval`.
    #[must_use]
    pub const fn with_approval(mut self, approval: &'a Approval) -> Self {
        self.approval = Some(approval);
        self
    }
}

/// The result of one dispatched tool call.
///
/// A denial is a normal outcome, not a Rust error: the runtime is *expected* to refuse, and a
/// caller matching on `Result` would end up conflating "the agent asked for something it may not
/// have" with "this runtime is broken". [`ToolOutcome::decision`] renders the same distinction as
/// the frozen [`Decision`] type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOutcome {
    /// The call passed every gate, ran, and produced output. That output is also appended to the
    /// transcript as a `Tool` message.
    Allowed {
        /// What the tool returned.
        output: ToolOutput,
    },
    /// The call was permitted and dispatched, but the tool itself failed. Budget and any
    /// one-shot approval were spent: the call happened, it just did not succeed.
    Failed {
        /// The tool's error.
        error: ToolError,
    },
    /// The call was refused before reaching the tool. Nothing was consumed.
    Denied {
        /// Which rule refused it.
        code: DenyCode,
        /// A short explanation meant for an operator reading the trace.
        reason: String,
    },
}

impl ToolOutcome {
    /// Whether the call was permitted to reach the tool.
    #[must_use]
    pub const fn was_permitted(&self) -> bool {
        !matches!(self, Self::Denied { .. })
    }

    /// The frozen [`Decision`] view of this outcome.
    #[must_use]
    pub fn decision(&self) -> Decision {
        match self {
            Self::Denied { code, reason } => Decision::deny(*code, reason.clone()),
            Self::Allowed { .. } | Self::Failed { .. } => Decision::Allow,
        }
    }
}

impl fmt::Display for ToolOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Allowed { output } => write!(formatter, "allowed: {} bytes", output.text.len()),
            Self::Failed { error } => write!(formatter, "failed: {error}"),
            Self::Denied { code, reason } => write!(formatter, "denied {code}: {reason}"),
        }
    }
}

/// Per-session state: the transcript, its budget, and its approvals.
struct SessionState {
    session: AgentSession,
    budget: Budget,
    approvals: ApprovalLedger,
}

/// The agent boundary for one world.
///
/// Built once with a fixed policy (`acl`, budget limits, tool registry). It owns the sessions and
/// the trace; the host passes the tick for every operation instead of the runtime reading a
/// clock, so replaying a recorded sequence of ticks is deterministic.
pub struct AgentRuntime {
    acl: Acl,
    budget_limits: Budget,
    tools: ToolRegistry,
    sessions: BTreeMap<AgentSessionId, SessionState>,
    trace: TraceLog,
    capabilities: CapabilityRegistry,
    capability_audit: CapabilityAuditLog,
}

impl AgentRuntime {
    /// Build a runtime.
    ///
    /// `budget` supplies the per-session limits; its `used_*` counters are ignored, because every
    /// session starts with an unspent budget. A runtime built from the `Default`s — deny-all ACL,
    /// empty registry — refuses everything, which is the intended resting state.
    ///
    /// The capability grant starts as [`CapabilityGrant::deny_all`], so a tool that declares any
    /// capability is refused until the host installs a grant with
    /// [`Self::with_capability_grant`]. That is the default-deny default: forgetting to grant is
    /// a refusal, not a permission.
    #[must_use]
    pub fn new(acl: Acl, budget: Budget, tools: ToolRegistry) -> Self {
        Self {
            acl,
            budget_limits: Budget::new(budget.max_calls_per_session, budget.max_writes_per_session),
            tools,
            sessions: BTreeMap::new(),
            trace: TraceLog::new(),
            capabilities: CapabilityRegistry::new(CapabilityGrant::deny_all()),
            capability_audit: CapabilityAuditLog::new(),
        }
    }

    /// Install the host's capability grant.
    ///
    /// A builder step rather than a setter: the grant is part of the policy the runtime was built
    /// with, and after this call nothing reachable from a tool can move it (rule 5). Declarations
    /// already recorded are re-adjudicated at the next call, so narrowing the grant here narrows
    /// what those tools may do — there is no cached "was allowed once".
    #[must_use]
    pub fn with_capability_grant(mut self, grant: CapabilityGrant) -> Self {
        self.capabilities = CapabilityRegistry::new(grant);
        self
    }

    /// Record what a registered tool declares it needs.
    ///
    /// # Errors
    ///
    /// [`AgentError::InvalidToolSpec`] if `tool` is not registered. Declaring capabilities for a
    /// tool that does not exist would put an entry in the audit log that no call can ever
    /// produce, so it is refused at declaration time instead.
    pub fn declare_capabilities(
        &mut self,
        tool: &'static str,
        capabilities: CapabilitySet,
    ) -> Result<(), AgentError> {
        if self.tools.spec(tool).is_none() {
            return Err(AgentError::InvalidToolSpec {
                tool,
                reason: "tool is not registered".to_owned(),
            });
        }
        self.capabilities.declare(tool, capabilities);
        Ok(())
    }

    /// The capability declarations and the grant they are measured against. Read-only: rule 5.
    #[must_use]
    pub fn capabilities(&self) -> &CapabilityRegistry {
        &self.capabilities
    }

    /// Every capability request audited so far, oldest first.
    #[must_use]
    pub fn capability_audit(&self) -> &[CapabilityAuditEvent] {
        self.capability_audit.events()
    }

    /// The digest over the capability audit log.
    #[must_use]
    pub fn capability_audit_hash(&self) -> [u8; 32] {
        self.capability_audit.hash()
    }

    /// The ACL in force. Read-only: rule 5.
    #[must_use]
    pub fn acl(&self) -> &Acl {
        &self.acl
    }

    /// The budget every session starts with. Read-only: rule 5.
    #[must_use]
    pub fn budget_limits(&self) -> &Budget {
        &self.budget_limits
    }

    /// One session's budget counters, for an operator asking why a session is stuck.
    #[must_use]
    pub fn budget(&self, session: &AgentSessionId) -> Option<&Budget> {
        self.sessions.get(session).map(|state| &state.budget)
    }

    /// The registered tools, including their validated schemas.
    #[must_use]
    pub fn tools(&self) -> &ToolRegistry {
        &self.tools
    }

    /// The audit trace, in order.
    #[must_use]
    pub fn trace(&self) -> &[TraceEvent] {
        self.trace.events()
    }

    /// The digest over the audit trace.
    #[must_use]
    pub fn trace_hash(&self) -> [u8; 32] {
        self.trace.hash()
    }

    /// One session's record, transcript included.
    #[must_use]
    pub fn session(&self, id: &AgentSessionId) -> Option<&AgentSession> {
        self.sessions.get(id).map(|state| &state.session)
    }

    /// How many sessions this runtime has ever opened.
    #[must_use]
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    /// Whether a session exists and is still open.
    #[must_use]
    pub fn is_open(&self, id: &AgentSessionId) -> bool {
        self.sessions
            .get(id)
            .is_some_and(|state| !state.session.is_closed())
    }

    /// Open a session with an unspent budget and an empty approval ledger.
    ///
    /// # Errors
    ///
    /// [`AgentError::SessionAlreadyOpen`] if the id is already in use. Reusing an id after a
    /// close is refused too: the trace of the first session would otherwise be indistinguishable
    /// from the second's.
    pub fn open_session(
        &mut self,
        id: AgentSessionId,
        tick: Tick,
    ) -> Result<&AgentSession, AgentError> {
        if self.sessions.contains_key(&id) {
            return Err(AgentError::SessionAlreadyOpen(id));
        }
        self.trace.push(
            tick,
            TraceKind::SessionOpened,
            format!("session={id} tick={}", tick.get()),
        );
        let state = SessionState {
            session: AgentSession::open(id.clone(), tick),
            budget: self.budget_limits,
            approvals: ApprovalLedger::new(),
        };
        self.sessions.insert(id.clone(), state);
        Ok(&self.sessions[&id].session)
    }

    /// Append a message to a session's transcript.
    ///
    /// The host-facing entry point for `User` and `Assistant` messages; a tool's result is
    /// appended by [`Self::call_tool`]. Both go through the same length check and the same
    /// `MessageAppended` trace event, so the transcript and the trace cannot drift apart.
    ///
    /// # Errors
    ///
    /// [`AgentError::UnknownSession`], [`AgentError::SessionClosed`], or
    /// [`AgentError::MessageTooLong`].
    pub fn append_message(
        &mut self,
        id: &AgentSessionId,
        role: AgentRole,
        text: impl Into<String>,
        tool_call: Option<ToolCall>,
        tick: Tick,
    ) -> Result<u64, AgentError> {
        let text = text.into();
        let role_name = role.as_str();
        let sequence = {
            let state = self
                .sessions
                .get_mut(id)
                .ok_or_else(|| AgentError::UnknownSession(id.clone()))?;
            state.session.append(role, text, tool_call)?
        };
        self.trace.push(
            tick,
            TraceKind::MessageAppended,
            format!("session={id} sequence={sequence} role={role_name}"),
        );
        Ok(sequence)
    }

    /// Grant an approval for a session.
    ///
    /// The approval itself is built by the host — a UI click, a policy file — and handed here;
    /// there is no path from the agent's text to this method. Granting is idempotent and never
    /// re-arms a spent one-shot quota, so a replayed grant cannot hand out a second permission.
    ///
    /// # Errors
    ///
    /// [`AgentError::UnknownSession`] or [`AgentError::SessionClosed`].
    pub fn grant_approval(
        &mut self,
        id: &AgentSessionId,
        approval: Approval,
        tick: Tick,
    ) -> Result<(), AgentError> {
        {
            let state = self
                .sessions
                .get_mut(id)
                .ok_or_else(|| AgentError::UnknownSession(id.clone()))?;
            if state.session.is_closed() {
                return Err(AgentError::SessionClosed(id.clone()));
            }
            state.approvals.grant(approval);
        }
        self.trace.push(
            tick,
            TraceKind::ApprovalGranted,
            format!("session={id} approval={}", approval.fingerprint()),
        );
        Ok(())
    }

    /// Close a session. Everything about it is revoked: later messages, approvals and calls are
    /// refused, and its one-shot approvals can never be spent.
    ///
    /// # Errors
    ///
    /// [`AgentError::UnknownSession`], or [`AgentError::SessionClosed`] if it already was.
    pub fn close_session(&mut self, id: &AgentSessionId, tick: Tick) -> Result<(), AgentError> {
        {
            let state = self
                .sessions
                .get_mut(id)
                .ok_or_else(|| AgentError::UnknownSession(id.clone()))?;
            state.session.close(tick)?;
        }
        self.trace.push(
            tick,
            TraceKind::SessionClosed,
            format!("session={id} tick={}", tick.get()),
        );
        Ok(())
    }

    /// Read-only query: is this exact approval on record for a session?
    ///
    /// This answers "was this permission ever handed to the runtime", not "may this call
    /// proceed" — expiry, world-write capability and one-shot consumption are still enforced by
    /// [`Self::call_tool`]. Like [`Self::acl`] and [`Self::budget`] it takes `&self` and there is
    /// no companion setter, so an agent-facing caller can inspect permissions but never widen
    /// them (contract rule 5).
    #[must_use]
    pub fn is_approval_registered(&self, id: &AgentSessionId, approval: &Approval) -> bool {
        self.sessions
            .get(id)
            .is_some_and(|state| state.approvals.is_granted(approval))
    }

    /// Dispatch one tool call through every gate.
    ///
    /// Returns a [`ToolOutcome`]: denials are values, and each one has appended exactly one
    /// `ToolDenied` trace event. See the module docs for the chain and its order.
    pub fn call_tool(
        &mut self,
        id: &AgentSessionId,
        request: ToolRequest<'_>,
        tick: Tick,
    ) -> ToolOutcome {
        let tool_name = shorten(request.tool, MAX_REPORTED_TOOL_NAME);

        // 1. session gate
        match self.sessions.get(id) {
            None => {
                return self.deny(
                    tick,
                    id,
                    &tool_name,
                    DenyCode::AclDenied,
                    "session is not open",
                );
            }
            Some(state) if state.session.is_closed() => {
                return self.deny(
                    tick,
                    id,
                    &tool_name,
                    DenyCode::AclDenied,
                    "session is closed",
                );
            }
            Some(_) => {}
        }

        // 2. unknown tool
        let Some(spec) = self.tools.spec(request.tool) else {
            return self.deny(
                tick,
                id,
                &tool_name,
                DenyCode::UnknownTool,
                "tool is not registered",
            );
        };

        // 3. size gate
        if request.input_json.len() > MAX_INPUT_TEXT_BYTES {
            let reason = format!(
                "input is {} bytes, over the {MAX_INPUT_TEXT_BYTES}-byte limit",
                request.input_json.len()
            );
            return self.deny(tick, id, &tool_name, DenyCode::UntrustedInput, reason);
        }

        // 4. parse gate
        let input: Value = match serde_json::from_str(request.input_json) {
            Ok(value) => value,
            Err(error) => {
                let reason = format!(
                    "input is not valid JSON: {}",
                    shorten(&error.to_string(), 96)
                );
                return self.deny(tick, id, &tool_name, DenyCode::SchemaInvalid, reason);
            }
        };

        // 5. untrusted-input gate
        let untrusted_refusal = check_value(&input).err().map(|error| error.summary());
        if let Some(reason) = untrusted_refusal {
            return self.deny(tick, id, &tool_name, DenyCode::UntrustedInput, reason);
        }

        // 6. schema gate
        let schema_refusal = self
            .tools
            .schema(request.tool)
            .and_then(|schema| schema.validate(&input).err())
            .map(|violation| violation.summary());
        if let Some(reason) = schema_refusal {
            return self.deny(tick, id, &tool_name, DenyCode::SchemaInvalid, reason);
        }

        // 7. budget gate — pure, so a refusal consumes nothing (rule 3)
        let budget_refusal = self.sessions.get(id).and_then(|state| {
            state.budget.would_exceed(spec.writes_world).then(|| {
                format!(
                    "session budget exhausted: used {} of {} calls, {} of {} writes",
                    state.budget.used_calls,
                    state.budget.max_calls_per_session,
                    state.budget.used_writes,
                    state.budget.max_writes_per_session
                )
            })
        });
        if let Some(reason) = budget_refusal {
            return self.deny(tick, id, &tool_name, DenyCode::BudgetExceeded, reason);
        }

        // 8. ACL gate — default deny (rule 1)
        if !self.acl.allows_tool(spec.name) {
            return self.deny(
                tick,
                id,
                &tool_name,
                DenyCode::AclDenied,
                "tool is not in the ACL allow-list",
            );
        }

        // 9. world-write capability gate
        if spec.writes_world && !self.acl.allows_world_writes() {
            return self.deny(
                tick,
                id,
                &tool_name,
                DenyCode::WorldWriteForbidden,
                "ACL does not grant world writes",
            );
        }

        // 10. capability gate (CAP-094/CAP-095) — every request is audited, granted or refused.
        // The audit is written for all outcomes *before* the refusal is returned, so a refusal
        // cannot be recorded without the requests that produced it being on the record too.
        let mut capability_refusal: Option<String> = None;
        for outcome in &self.capabilities.adjudicate(spec.name) {
            self.capability_audit.push(
                tick,
                id.as_str(),
                spec.name,
                outcome.capability(),
                outcome.verdict(),
            );
            if capability_refusal.is_none() && !outcome.verdict().is_granted() {
                let code = outcome
                    .verdict()
                    .code()
                    .map(|code| code.as_str())
                    .unwrap_or("unknown");
                capability_refusal =
                    Some(format!("capability={} code={code}", outcome.capability()));
            }
        }
        if let Some(reason) = capability_refusal {
            return self.deny(tick, id, &tool_name, DenyCode::AclDenied, reason);
        }

        // 11. approval gate (rule 2)
        let mut granted: Option<Approval> = None;
        if spec.needs_approval() {
            let Some(claimed) = request.approval else {
                return self.deny(
                    tick,
                    id,
                    &tool_name,
                    DenyCode::NotApproved,
                    "tool needs an approval and none was presented",
                );
            };
            if claimed.tool != spec.name {
                return self.deny(
                    tick,
                    id,
                    &tool_name,
                    DenyCode::NotApproved,
                    "presented approval names a different tool",
                );
            }
            let verdict = self
                .sessions
                .get_mut(id)
                .map(|state| state.approvals.verify(claimed, tick));
            match verdict {
                Some(ApprovalVerdict::Valid) => granted = Some(*claimed),
                Some(ApprovalVerdict::Expired) => {
                    self.trace.push(
                        tick,
                        TraceKind::ApprovalExpired,
                        format!(
                            "session={id} tool={} expires={} tick={}",
                            spec.name,
                            claimed.expires_at_tick.get(),
                            tick.get()
                        ),
                    );
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::NotApproved,
                        "approval expired",
                    );
                }
                Some(ApprovalVerdict::NotYetValid) => {
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::NotApproved,
                        "approval is not in effect yet",
                    );
                }
                Some(ApprovalVerdict::NotGranted) => {
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::NotApproved,
                        "approval was not granted through this runtime",
                    );
                }
                Some(ApprovalVerdict::AlreadyConsumed) => {
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::NotApproved,
                        "one-shot approval was already spent",
                    );
                }
                None => {
                    return self.deny(
                        tick,
                        id,
                        &tool_name,
                        DenyCode::AclDenied,
                        "session is not open",
                    );
                }
            }
        }

        // 12. commit: spend budget, record the attempt, invoke the tool.
        if let Some(state) = self.sessions.get_mut(id) {
            state.budget.reserve(spec.writes_world);
        }
        // The declared capabilities are named in the call record only when there are any, so the
        // detail of a tool that declares nothing is byte-identical to what it was before this
        // gate existed.
        let declared = self.capabilities.declared(spec.name);
        match declared {
            Some(set) if !set.is_empty() => self.trace.push(
                tick,
                TraceKind::ToolCalled,
                format!(
                    "session={id} tool={} caps={}",
                    spec.name,
                    set.entries()
                        .iter()
                        .map(|capability| capability.audit_name())
                        .collect::<Vec<_>>()
                        .join("|")
                ),
            ),
            _ => self.trace.push(
                tick,
                TraceKind::ToolCalled,
                format!("session={id} tool={}", spec.name),
            ),
        };
        let context = ToolContext::new(id, tick, granted.as_ref());
        let result = match self.tools.get(request.tool) {
            Some(tool) => tool.call(&input, &context),
            // Unreachable: the same map was consulted at gate 2. Reported as a tool failure
            // rather than a panic, because an unreachable panic here would abort the host.
            None => Err(ToolError::new(
                "unknown_tool",
                "tool disappeared from the registry",
            )),
        };
        match result {
            Ok(output) => {
                let appended = self.append_message(
                    id,
                    AgentRole::Tool,
                    output.text.clone(),
                    Some(ToolCall {
                        tool: spec.name.to_owned(),
                        input_json: request.input_json.to_owned(),
                    }),
                    tick,
                );
                match appended {
                    Ok(_) => ToolOutcome::Allowed { output },
                    Err(error) => ToolOutcome::Failed {
                        error: ToolError::new("transcript_failure", error.to_string()),
                    },
                }
            }
            Err(error) => ToolOutcome::Failed { error },
        }
    }

    /// Record one refusal and return it.
    ///
    /// Every denial path goes through here, which is what makes rule 6 mechanical: there is no
    /// way to return [`ToolOutcome::Denied`] without appending a `ToolDenied` event.
    fn deny(
        &mut self,
        tick: Tick,
        id: &AgentSessionId,
        tool: &str,
        code: DenyCode,
        reason: impl Into<String>,
    ) -> ToolOutcome {
        let reason = reason.into();
        self.trace.push(
            tick,
            TraceKind::ToolDenied,
            format!(
                "session={id} tool={tool} code={} reason={}",
                code.as_str(),
                reason
            ),
        );
        ToolOutcome::Denied { code, reason }
    }
}

impl fmt::Debug for AgentRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentRuntime")
            .field("allow_list", &self.acl.allowed_tools().collect::<Vec<_>>())
            .field("allow_world_writes", &self.acl.allows_world_writes())
            .field(
                "tools",
                &self.tools.specs().map(|spec| spec.name).collect::<Vec<_>>(),
            )
            .field("sessions", &self.sessions.len())
            .field("trace_events", &self.trace.len())
            .field("capability_tools", &self.capabilities.len())
            .field("capability_audit_events", &self.capability_audit.len())
            .finish()
    }
}

/// Cut untrusted text down to something a log line can hold, on a character boundary.
fn shorten(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut cut = max;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}...", &text[..cut])
}

// `MAX_MESSAGE_BYTES` is re-exported for tests that build an over-long message.
const _: usize = MAX_MESSAGE_BYTES;
