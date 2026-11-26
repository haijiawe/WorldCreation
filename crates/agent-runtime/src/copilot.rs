//! Copilot proposals: what the assistant suggests, where it read it, and the capability gate that
//! refuses a suggestion which would act beyond what it may, for CAP-078 (`Copilot`, agent side).
//!
//! # What this module is
//!
//! A [`CopilotProposal`] is a suggestion, not an act: a validated id, a [`ProposalKind`], a summary
//! of what the assistant proposes, the [`Source`]s it read to get there, and — for the kinds that
//! would perform something — the tool it would need. [`CopilotGate::admit`] is the only way a
//! proposal becomes a [`CopilotPermit`], and it refuses unless the tool is declared *and* every
//! capability that tool needs is inside the grant, recording every verdict in a
//! [`CapabilityAuditLog`].
//!
//! The old implementation (`features/copilot`) was a panel plus a set of tool runners: the panel
//! rendered a suggestion and the runners executed it. The panel and the execution stay with the
//! caller. What moves here is the rule the panel and the runners must not own, because it is the
//! rule that decides whether the assistant may act.
//!
//! # The one rule: this module decides, its caller acts
//!
//! `agent-runtime` is `io_free` (see `docs/dependency-rules.json`), so nothing here calls a model,
//! reads a file or opens a socket. That is the boundary, not a gap:
//!
//! * **The proposal is the caller's.** This module never asks a model for a suggestion, never
//!   retries one and never rewrites one; it validates the one it was handed.
//! * **The permit is a decision, not an act.** A [`CopilotPermit`] says "the gate admitted this
//!   proposal for this session at this tick". Performing the tool call is the caller's job, and it
//!   still goes through [`crate::runtime::AgentRuntime`]'s ACL, approval and budget gates.
//! * **The sources are data.** A [`Source`] is the crate's existing citation type
//!   ([`crate::content::Source`]), reused rather than reinvented, so a proposal is held to the same
//!   citation discipline as a content answer.
//!
//! # No second permission model
//!
//! This gate is deliberately the same shape as [`crate::scene::SceneGate`] and
//! [`crate::content::ContentRuntime`]: a [`CapabilityRegistry`] plus a [`CapabilityAuditLog`], and
//! [`CapabilityRegistry::adjudicate`] doing the deciding. There is no "copilot capability" list, no
//! special case for the assistant and no bypass flag. A tool the registry does not know is refused
//! ([`CopilotErrorCode::UndeclaredTool`]) rather than adjudicated against an empty set, so an
//! undeclared tool cannot look granted; and when a tool is adjudicated every outcome is audited
//! before the refusal is returned, so "refused and not audited" is not a reachable state.
//!
//! # A proposal cannot claim to have happened
//!
//! [`CopilotProposal::mark_applied`] exists so a replay can hand the gate a proposal that says it
//! already acted. [`CopilotGate::admit`] refuses that *first*, before it looks at a session, a tool
//! or a grant: a proposal that says it is done is a lie the gate will not launder into a permit,
//! whatever the grant allows.
//!
//! # Determinism
//!
//! Nothing here reads a clock or iterates a hash map: the tick is a parameter, the audit log is
//! append-ordered, and the sources keep the order the caller gave them.
//!
//! # Deliberate gaps (recorded, not hidden)
//!
//! * **No model.** Generating a proposal belongs to the caller; this module only validates and
//!   adjudicates one.
//! * **No execution.** A permit is not a call. The tool call, its result and its errors belong to
//!   the caller that performs it.
//! * **No rendering.** How a proposal looks is the UI's decision.
//! * **No approval.** Human approval is [`crate::approval::Approval`], enforced by
//!   [`crate::runtime::AgentRuntime`] when the admitted call becomes a real request. Duplicating it
//!   here would create a second, weaker copy of the same rule.

use std::fmt;

use world_domain::Tick;

use crate::capability::{CapabilityAuditLog, CapabilityGrant, CapabilityRegistry, CapabilitySet};
use crate::content::Source;
use crate::importer::{ImportFinding, scan};
use crate::plugin::ManifestErrorCode;

/// Most sources one proposal may cite (the ceiling the content skills already use).
pub const MAX_PROPOSAL_SOURCES: usize = crate::content::MAX_SOURCES;

/// Longest proposal identifier, in bytes.
pub const MAX_PROPOSAL_ID_BYTES: usize = 64;

/// Longest proposal summary, in bytes.
pub const MAX_PROPOSAL_SUMMARY_BYTES: usize = 2_048;

/// Longest tool name, in bytes.
pub const MAX_PROPOSAL_TOOL_BYTES: usize = 64;

/// Longest session identifier a permit records, in bytes.
pub const MAX_PROPOSAL_SESSION_BYTES: usize = 64;

/// The closed set of copilot failures.
///
/// Every variant has a stable spelling ([`Self::as_str`]) so a UI, an audit filter and a test
/// assertion can name the same failure, and nothing here is a free-text message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CopilotErrorCode {
    /// A proposal id is empty, too long, or outside `[a-z0-9][a-z0-9_-]*`.
    InvalidId,
    /// The proposal summary is empty or whitespace.
    EmptySummary,
    /// A text field is longer than its limit.
    FieldTooLong,
    /// A text field carries a control character or a bidi override.
    ControlCharacter,
    /// A text field carries active markup or a suspicious URI shape.
    ForbiddenMarkup,
    /// The proposal cites no source.
    UncitedProposal,
    /// The proposal cites more than [`MAX_PROPOSAL_SOURCES`] sources.
    TooManySources,
    /// The proposal's kind needs a tool and it names none.
    MissingTool,
    /// The proposal's kind performs nothing and it still names a tool.
    UnexpectedTool,
    /// The permit's session identifier is empty, too long, or carries a hard import finding.
    InvalidSession,
    /// The proposal claims it already acted.
    AlreadyApplied,
    /// The named tool is not declared to the registry.
    UndeclaredTool,
    /// A capability the named tool needs is outside the grant.
    PermissionNotGranted,
}

impl CopilotErrorCode {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 13] = [
        Self::InvalidId,
        Self::EmptySummary,
        Self::FieldTooLong,
        Self::ControlCharacter,
        Self::ForbiddenMarkup,
        Self::UncitedProposal,
        Self::TooManySources,
        Self::MissingTool,
        Self::UnexpectedTool,
        Self::InvalidSession,
        Self::AlreadyApplied,
        Self::UndeclaredTool,
        Self::PermissionNotGranted,
    ];

    /// The stable lowercase name stored in reports and shown in the UI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidId => "copilot_invalid_id",
            Self::EmptySummary => "copilot_empty_summary",
            Self::FieldTooLong => "copilot_field_too_long",
            Self::ControlCharacter => "copilot_control_character",
            Self::ForbiddenMarkup => "copilot_forbidden_markup",
            Self::UncitedProposal => "copilot_uncited_proposal",
            Self::TooManySources => "copilot_too_many_sources",
            Self::MissingTool => "copilot_missing_tool",
            Self::UnexpectedTool => "copilot_unexpected_tool",
            Self::InvalidSession => "copilot_invalid_session",
            Self::AlreadyApplied => "copilot_already_applied",
            Self::UndeclaredTool => "copilot_undeclared_tool",
            Self::PermissionNotGranted => "copilot_permission_not_granted",
        }
    }
}

impl fmt::Display for CopilotErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One copilot failure: a closed code and a bounded detail.
///
/// The detail names the field, the tool or the deny code — never the proposal summary, because a
/// suggestion must not become an error string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopilotError {
    code: CopilotErrorCode,
    detail: String,
}

impl CopilotError {
    /// Longest detail kept, in bytes.
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// Build an error, truncating the detail on a character boundary.
    #[must_use]
    pub fn new(code: CopilotErrorCode, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        let detail = if detail.len() <= Self::MAX_DETAIL_BYTES {
            detail
        } else {
            let mut end = Self::MAX_DETAIL_BYTES.saturating_sub('…'.len_utf8());
            while !detail.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            let mut shortened = detail;
            shortened.truncate(end);
            shortened.push('…');
            shortened
        };
        Self { code, detail }
    }

    /// A permission refusal, which always maps to [`ManifestErrorCode::PermissionNotGranted`].
    #[must_use]
    pub fn permission(detail: impl Into<String>) -> Self {
        Self::new(CopilotErrorCode::PermissionNotGranted, detail)
    }

    /// The code.
    #[must_use]
    pub const fn code(&self) -> CopilotErrorCode {
        self.code
    }

    /// The detail.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// The manifest code this failure reuses, when it is a permission refusal.
    ///
    /// Same reason as [`crate::scene::SceneError::manifest_code`]: a capability that is refused is
    /// one event whether it arrived through a plugin manifest, a content skill, a scene or the
    /// copilot, so every gate must speak the same language.
    #[must_use]
    pub const fn manifest_code(&self) -> Option<ManifestErrorCode> {
        match self.code {
            CopilotErrorCode::PermissionNotGranted => Some(ManifestErrorCode::PermissionNotGranted),
            _ => None,
        }
    }
}

impl fmt::Display for CopilotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for CopilotError {}

/// Validate one text field: non-blank, bounded, and free of the crate's hard import findings.
fn check_text(
    place: &str,
    text: &str,
    limit: usize,
    blank_code: CopilotErrorCode,
) -> Result<(), CopilotError> {
    if text.trim().is_empty() {
        return Err(CopilotError::new(blank_code, format!("{place} is empty")));
    }
    if text.len() > limit {
        return Err(CopilotError::new(
            CopilotErrorCode::FieldTooLong,
            format!("{place} is {} bytes, limit {limit}", text.len()),
        ));
    }
    for (finding, count) in scan(text).findings() {
        if !finding.is_hard() {
            continue;
        }
        let code = match finding {
            ImportFinding::ControlCharacter | ImportFinding::BidiControl => {
                CopilotErrorCode::ControlCharacter
            }
            _ => CopilotErrorCode::ForbiddenMarkup,
        };
        return Err(CopilotError::new(
            code,
            format!("{place} carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// Validate the session a permit records.
///
/// Every way a session can be unfit collapses to [`CopilotErrorCode::InvalidSession`] — blank, too
/// long, or carrying a hard import finding — because the caller can only ever act on the one
/// outcome: the session is not usable. Unlike a proposal field, the session has no second reader
/// that could profit from a finer code.
fn check_session(session: &str) -> Result<(), CopilotError> {
    if session.trim().is_empty() {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidSession,
            "session is empty",
        ));
    }
    if session.len() > MAX_PROPOSAL_SESSION_BYTES {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidSession,
            format!(
                "session is {} bytes, limit {MAX_PROPOSAL_SESSION_BYTES}",
                session.len()
            ),
        ));
    }
    for (finding, count) in scan(session).findings() {
        if !finding.is_hard() {
            continue;
        }
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidSession,
            format!("session carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// Validate one identifier's alphabet and length.
fn check_identifier(kind: &str, raw: String) -> Result<String, CopilotError> {
    if raw.is_empty() {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidId,
            format!("{kind} is empty"),
        ));
    }
    if raw.len() > MAX_PROPOSAL_ID_BYTES {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidId,
            format!(
                "{kind} is {} bytes, limit {MAX_PROPOSAL_ID_BYTES}",
                raw.len()
            ),
        ));
    }
    let mut bytes = raw.bytes();
    let first_ok = bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    let rest_ok = bytes.all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
    });
    if !first_ok || !rest_ok {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidId,
            format!("{kind} carries a byte outside [a-z0-9][a-z0-9_-]*"),
        ));
    }
    Ok(raw)
}

/// A validated proposal identifier.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProposalId(String);

impl ProposalId {
    /// Validate and wrap a proposal id.
    ///
    /// # Errors
    ///
    /// [`CopilotErrorCode::InvalidId`] when the text is empty, too long, or carries a byte outside
    /// `[a-z0-9][a-z0-9_-]*`.
    pub fn new(raw: impl Into<String>) -> Result<Self, CopilotError> {
        check_identifier("proposal id", raw.into()).map(Self)
    }

    /// The id as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProposalId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// What a proposal asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProposalKind {
    /// An answer: text for the user, needing no capability at all.
    Answer,
    /// A change to the world, which needs a tool.
    WorldEdit,
    /// A generated asset, which needs a tool.
    Asset,
    /// A call to a named tool, which needs that tool.
    ToolCall,
}

impl ProposalKind {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 4] = [Self::Answer, Self::WorldEdit, Self::Asset, Self::ToolCall];

    /// The stable lowercase name stored in reports and shown in the UI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Answer => "answer",
            Self::WorldEdit => "world_edit",
            Self::Asset => "asset",
            Self::ToolCall => "tool_call",
        }
    }

    /// Whether the kind performs something and therefore needs a tool.
    #[must_use]
    pub const fn requires_tool(self) -> bool {
        !matches!(self, Self::Answer)
    }
}

impl fmt::Display for ProposalKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One suggestion the assistant made, already validated.
///
/// Fields are private because the invariants are the point: a value that exists has a bounded
/// summary, at least one and at most [`MAX_PROPOSAL_SOURCES`] sources, and a tool exactly when its
/// kind needs one. There is no unchecked constructor, so the gate never has to re-check a shape.
#[derive(Debug, Clone)]
pub struct CopilotProposal {
    id: ProposalId,
    kind: ProposalKind,
    summary: String,
    sources: Vec<Source>,
    tool: Option<String>,
    applied: bool,
}

impl CopilotProposal {
    /// Validate and build one proposal.
    ///
    /// The checks run in a frozen order and stop at the first failure:
    ///
    /// 1. the summary — [`CopilotErrorCode::EmptySummary`],
    ///    [`CopilotErrorCode::FieldTooLong`], [`CopilotErrorCode::ControlCharacter`] or
    ///    [`CopilotErrorCode::ForbiddenMarkup`];
    /// 2. the sources — [`CopilotErrorCode::UncitedProposal`] when there are none,
    ///    [`CopilotErrorCode::TooManySources`] above [`MAX_PROPOSAL_SOURCES`];
    /// 3. the tool — [`CopilotErrorCode::MissingTool`] when the kind needs one and it is absent,
    ///    [`CopilotErrorCode::UnexpectedTool`] when the kind needs none and it is present, then
    ///    [`CopilotErrorCode::FieldTooLong`] / [`CopilotErrorCode::ControlCharacter`] /
    ///    [`CopilotErrorCode::ForbiddenMarkup`] on the name.
    ///
    /// # Errors
    ///
    /// Any of the codes above.
    pub fn new(
        id: ProposalId,
        kind: ProposalKind,
        summary: impl Into<String>,
        sources: Vec<Source>,
        tool: Option<String>,
    ) -> Result<Self, CopilotError> {
        let summary = summary.into();
        check_text(
            "proposal summary",
            &summary,
            MAX_PROPOSAL_SUMMARY_BYTES,
            CopilotErrorCode::EmptySummary,
        )?;
        if sources.is_empty() {
            return Err(CopilotError::new(
                CopilotErrorCode::UncitedProposal,
                "a proposal must cite at least one source",
            ));
        }
        if sources.len() > MAX_PROPOSAL_SOURCES {
            return Err(CopilotError::new(
                CopilotErrorCode::TooManySources,
                format!("{} sources, limit {MAX_PROPOSAL_SOURCES}", sources.len()),
            ));
        }
        let tool = match (kind.requires_tool(), tool) {
            (true, None) => {
                return Err(CopilotError::new(
                    CopilotErrorCode::MissingTool,
                    format!("kind {} needs a tool", kind.as_str()),
                ));
            }
            (false, Some(name)) => {
                return Err(CopilotError::new(
                    CopilotErrorCode::UnexpectedTool,
                    format!("kind {} performs nothing, tool={name}", kind.as_str()),
                ));
            }
            (_, tool) => tool,
        };
        if let Some(name) = &tool {
            check_text(
                "tool name",
                name,
                MAX_PROPOSAL_TOOL_BYTES,
                CopilotErrorCode::MissingTool,
            )?;
        }
        Ok(Self {
            id,
            kind,
            summary,
            sources,
            tool,
            applied: false,
        })
    }

    /// The proposal's id.
    #[must_use]
    pub const fn id(&self) -> &ProposalId {
        &self.id
    }

    /// What the proposal asks for.
    #[must_use]
    pub const fn kind(&self) -> ProposalKind {
        self.kind
    }

    /// The summary of what is proposed.
    #[must_use]
    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// What the proposal read to get there, in the caller's order.
    #[must_use]
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// The tool the proposal would use, if its kind needs one.
    #[must_use]
    pub fn tool(&self) -> Option<&str> {
        self.tool.as_deref()
    }

    /// Whether the proposal claims it already acted.
    #[must_use]
    pub const fn is_applied(&self) -> bool {
        self.applied
    }

    /// Mark the proposal as already applied.
    ///
    /// For replaying a journal and for evidence: [`CopilotGate::admit`] must refuse such a
    /// proposal, and this is the only way to make one.
    #[must_use]
    pub fn mark_applied(mut self) -> Self {
        self.applied = true;
        self
    }
}

/// The gate's admission of one proposal.
///
/// A permit is a decision, not an act: it says which proposal may run, with which tool, for which
/// session, at which tick. The caller performs the call — and that call still goes through the
/// runtime's ACL, approval and budget gates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopilotPermit {
    proposal: ProposalId,
    tool: Option<String>,
    tick: Tick,
    session: String,
}

impl CopilotPermit {
    /// The admitted proposal.
    #[must_use]
    pub const fn proposal(&self) -> &ProposalId {
        &self.proposal
    }

    /// The tool the caller may call, if the proposal named one.
    #[must_use]
    pub fn tool(&self) -> Option<&str> {
        self.tool.as_deref()
    }

    /// The tick the gate adjudicated at.
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// The session the permit is issued to.
    #[must_use]
    pub fn session(&self) -> &str {
        &self.session
    }
}

impl fmt::Display for CopilotPermit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.tool {
            Some(tool) => write!(
                formatter,
                "copilot permit {} for {tool} at tick {}",
                self.proposal,
                self.tick.get()
            ),
            None => write!(
                formatter,
                "copilot permit {} (answer) at tick {}",
                self.proposal,
                self.tick.get()
            ),
        }
    }
}

/// The capability gate every proposal passes through.
///
/// Holds a [`CapabilityRegistry`] and a [`CapabilityAuditLog`] and nothing else: the registry decides
/// by the same rules it applies to scenes and content, and the audit log records every verdict
/// whether the proposal was admitted or refused.
#[derive(Debug, Clone)]
pub struct CopilotGate {
    registry: CapabilityRegistry,
    audit: CapabilityAuditLog,
}

impl CopilotGate {
    /// A gate measuring every declaration against `grant`.
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            registry: CapabilityRegistry::new(grant),
            audit: CapabilityAuditLog::new(),
        }
    }

    /// Record what `tool` needs. Without a declaration the tool is refused.
    pub fn declare(&mut self, tool: &str, capabilities: CapabilitySet) {
        self.registry.declare(tool, capabilities);
    }

    /// Replace the grant. Declarations are kept, so the next adjudication reports what the new
    /// grant refuses.
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.registry.set_grant(grant);
    }

    /// The registry this gate adjudicates with.
    #[must_use]
    pub fn capabilities(&self) -> &CapabilityRegistry {
        &self.registry
    }

    /// The audit log: one event per adjudicated request, denials included.
    #[must_use]
    pub fn audit(&self) -> &CapabilityAuditLog {
        &self.audit
    }

    /// Adjudicate one proposal and, when it passes, issue a [`CopilotPermit`].
    ///
    /// The checks run in a frozen order and stop at the first failure:
    ///
    /// 1. a proposal that claims it already acted — [`CopilotErrorCode::AlreadyApplied`], before any
    ///    session, tool or grant is looked at;
    /// 2. the session — [`CopilotErrorCode::InvalidSession`] when it is blank, too long or carries a
    ///    hard import finding, because the permit and the audit rows both record it;
    /// 3. an [`ProposalKind::Answer`] needs no capability and is admitted here without an audit
    ///    event: there is nothing to adjudicate;
    /// 4. otherwise the proposal needs a tool: [`CopilotErrorCode::MissingTool`] when it names none,
    ///    [`CopilotErrorCode::UndeclaredTool`] when the registry does not know it (an undeclared
    ///    tool is never adjudicated against an empty set), then every capability outcome is audited
    ///    and the first denial becomes [`CopilotErrorCode::PermissionNotGranted`].
    ///
    /// # Errors
    ///
    /// Any of the codes above. A refusal still leaves its verdicts in the audit log; a refusal
    /// before adjudication (1, 2, 4a, 4b) records nothing, because nothing was adjudicated.
    pub fn admit(
        &mut self,
        proposal: &CopilotProposal,
        session: &str,
        tick: Tick,
    ) -> Result<CopilotPermit, CopilotError> {
        if proposal.is_applied() {
            return Err(CopilotError::new(
                CopilotErrorCode::AlreadyApplied,
                format!("proposal {} claims it already acted", proposal.id),
            ));
        }
        check_session(session)?;
        if !proposal.kind.requires_tool() {
            return Ok(CopilotPermit {
                proposal: proposal.id.clone(),
                tool: None,
                tick,
                session: session.to_owned(),
            });
        }
        let Some(name) = proposal.tool() else {
            return Err(CopilotError::new(
                CopilotErrorCode::MissingTool,
                format!("kind {} needs a tool", proposal.kind.as_str()),
            ));
        };
        if self.registry.declared(name).is_none() {
            return Err(CopilotError::new(
                CopilotErrorCode::UndeclaredTool,
                format!("tool={name} is undeclared"),
            ));
        }
        let outcomes = self.registry.adjudicate(name);
        let mut denial: Option<String> = None;
        for outcome in &outcomes {
            self.audit
                .push(tick, session, name, outcome.capability(), outcome.verdict());
            if !outcome.verdict().is_granted() && denial.is_none() {
                let code = outcome
                    .verdict()
                    .code()
                    .map_or("denied", |deny| deny.as_str());
                denial = Some(format!("capability={} code={code}", outcome.capability()));
            }
        }
        match denial {
            Some(detail) => Err(CopilotError::permission(detail)),
            None => Ok(CopilotPermit {
                proposal: proposal.id.clone(),
                tool: Some(name.to_owned()),
                tick,
                session: session.to_owned(),
            }),
        }
    }
}
