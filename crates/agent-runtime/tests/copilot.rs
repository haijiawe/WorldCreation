//! Integration tests for copilot proposals: CAP-078 (`Copilot`), pure-logic side.
//!
//! The old implementation was a panel plus a set of tool runners. What this crate owns is the rule
//! that decides whether the assistant may act, so what is pinned here is exactly that rule:
//!
//! * a proposal is a *suggestion*: it cites at least one [`Source`] and at most
//!   [`MAX_PROPOSAL_SOURCES`], and a kind that performs nothing cannot smuggle a tool in;
//! * a proposal that claims it already acted is refused **first**, before any session, tool or grant
//!   is consulted — a replay must never be laundered into a permit;
//! * a tool the registry does not declare is refused rather than adjudicated against an empty set,
//!   and that refusal fabricates no audit event;
//! * a declared tool is adjudicated by [`CapabilityRegistry::adjudicate`] and every outcome is
//!   audited, so "refused but not audited" is unreachable;
//! * permission refusals reuse [`ManifestErrorCode::PermissionNotGranted`], the same event a plugin
//!   manifest and a scene produce.

use std::collections::BTreeSet;

use agent_runtime::{
    CapabilityGrant, CapabilitySet, Confidence, CopilotErrorCode, CopilotGate, CopilotProposal,
    MAX_PROPOSAL_ID_BYTES, MAX_PROPOSAL_SESSION_BYTES, MAX_PROPOSAL_SOURCES,
    MAX_PROPOSAL_SUMMARY_BYTES, ManifestErrorCode, ProposalId, ProposalKind, Source,
};
use world_domain::Tick;

/// A tick from a plain number.
fn tick(value: u64) -> Tick {
    Tick::new(value)
}

/// A validated proposal id.
fn pid(raw: &str) -> ProposalId {
    ProposalId::new(raw).expect("a valid proposal id")
}

/// A cited source.
fn source(origin: &str) -> Source {
    Source::new(origin, Confidence::FULL).expect("a valid source origin")
}

/// A proposal of `kind` citing one source.
fn proposal(kind: ProposalKind) -> CopilotProposal {
    CopilotProposal::new(
        pid("p-1"),
        kind,
        "the baker raises bread prices tomorrow",
        vec![source("kb/market.md")],
        match kind.requires_tool() {
            true => Some("world.edit".to_owned()),
            false => None,
        },
    )
    .expect("a well-formed proposal")
}

/// A gate that declares `world.edit` needing a child process, and grants nothing.
fn process_gate() -> CopilotGate {
    let mut gate = CopilotGate::new(CapabilityGrant::deny_all());
    gate.declare(
        "world.edit",
        CapabilitySet::process().expect("a one-capability declaration"),
    );
    gate
}

#[test]
fn a_proposal_requires_sources_and_bounds_them() {
    let uncited = CopilotProposal::new(
        pid("p-1"),
        ProposalKind::Answer,
        "the baker is happy",
        Vec::new(),
        None,
    )
    .expect_err("an uncited proposal is refused");
    assert_eq!(uncited.code(), CopilotErrorCode::UncitedProposal);

    let too_many = CopilotProposal::new(
        pid("p-1"),
        ProposalKind::Answer,
        "the baker is happy",
        (0..MAX_PROPOSAL_SOURCES + 1)
            .map(|index| source(&format!("kb/{index}.md")))
            .collect(),
        None,
    )
    .expect_err("an over-cited proposal is refused");
    assert_eq!(too_many.code(), CopilotErrorCode::TooManySources);

    let at_limit = CopilotProposal::new(
        pid("p-1"),
        ProposalKind::Answer,
        "the baker is happy",
        (0..MAX_PROPOSAL_SOURCES)
            .map(|index| source(&format!("kb/{index}.md")))
            .collect(),
        None,
    )
    .expect("a proposal exactly at the citation limit is accepted");
    assert_eq!(at_limit.sources().len(), MAX_PROPOSAL_SOURCES);
    assert_eq!(at_limit.id().as_str(), "p-1");
    assert_eq!(at_limit.kind(), ProposalKind::Answer);
    assert!(!at_limit.is_applied());
}

#[test]
fn the_tool_must_match_the_kind() {
    for kind in [
        ProposalKind::WorldEdit,
        ProposalKind::Asset,
        ProposalKind::ToolCall,
    ] {
        let missing = CopilotProposal::new(
            pid("p-1"),
            kind,
            "do the thing",
            vec![source("kb/market.md")],
            None,
        )
        .expect_err("a performing kind needs a tool");
        assert_eq!(missing.code(), CopilotErrorCode::MissingTool, "{kind}");
    }

    let unexpected = CopilotProposal::new(
        pid("p-1"),
        ProposalKind::Answer,
        "just text",
        vec![source("kb/market.md")],
        Some("world.edit".to_owned()),
    )
    .expect_err("an answer cannot carry a tool");
    assert_eq!(unexpected.code(), CopilotErrorCode::UnexpectedTool);

    assert_eq!(
        ProposalKind::ALL.len(),
        4,
        "the kind set is closed and every member is covered above"
    );
    for kind in ProposalKind::ALL {
        assert_eq!(kind.requires_tool(), kind != ProposalKind::Answer);
    }
}

#[test]
fn summaries_and_ids_are_validated() {
    let blank = CopilotProposal::new(
        pid("p-1"),
        ProposalKind::Answer,
        "   ",
        vec![source("kb/market.md")],
        None,
    )
    .expect_err("a blank summary is refused");
    assert_eq!(blank.code(), CopilotErrorCode::EmptySummary);

    let long = CopilotProposal::new(
        pid("p-1"),
        ProposalKind::Answer,
        "s".repeat(MAX_PROPOSAL_SUMMARY_BYTES + 1),
        vec![source("kb/market.md")],
        None,
    )
    .expect_err("an oversized summary is refused");
    assert_eq!(long.code(), CopilotErrorCode::FieldTooLong);

    for (summary, expected) in [
        ("a\u{7}b".to_owned(), CopilotErrorCode::ControlCharacter),
        (
            "<script>alert(1)</script>".to_owned(),
            CopilotErrorCode::ForbiddenMarkup,
        ),
    ] {
        let error = CopilotProposal::new(
            pid("p-1"),
            ProposalKind::Answer,
            summary,
            vec![source("kb/market.md")],
            None,
        )
        .expect_err("a dangerous summary is refused");
        assert_eq!(error.code(), expected);
    }

    let mut invalid: Vec<String> = vec![String::new(), "P-1".to_owned(), "_leading".to_owned()];
    invalid.push("p".repeat(MAX_PROPOSAL_ID_BYTES + 1));
    for raw in &invalid {
        let error = pid_or_error(raw);
        assert_eq!(error.code(), CopilotErrorCode::InvalidId, "raw={raw}");
    }
    assert_eq!(pid("p-1").to_string(), "p-1");
}

/// The id error for a raw string, for the table above.
fn pid_or_error(raw: &str) -> agent_runtime::CopilotError {
    ProposalId::new(raw).expect_err("an invalid id is refused")
}

#[test]
fn an_answer_is_admitted_without_an_audit_event() {
    let mut gate = CopilotGate::new(CapabilityGrant::deny_all());
    let proposal = proposal(ProposalKind::Answer);
    let permit = gate
        .admit(&proposal, "session-a", tick(7))
        .expect("an answer needs no capability");
    assert_eq!(permit.proposal().as_str(), "p-1");
    assert!(permit.tool().is_none());
    assert_eq!(permit.session(), "session-a");
    assert_eq!(permit.tick(), tick(7));
    assert!(permit.to_string().contains("(answer)"));
    assert!(
        gate.audit().is_empty(),
        "nothing was adjudicated, so nothing is audited"
    );
}

#[test]
fn an_applied_proposal_is_refused_before_anything_else() {
    // Undeclared tool, blank session, and the gate still reports the applied lie: that is the order.
    let mut gate = process_gate();
    let applied = proposal(ProposalKind::WorldEdit).mark_applied();
    let refused = gate
        .admit(&applied, "", tick(1))
        .expect_err("an applied proposal is refused");
    assert_eq!(refused.code(), CopilotErrorCode::AlreadyApplied);
    assert!(refused.detail().contains("already acted"));
    assert!(gate.audit().is_empty());

    // And with a valid session and a declared, granted tool it is still refused.
    let mut gate = CopilotGate::new(CapabilityGrant::deny_all().allow_process());
    gate.declare(
        "world.edit",
        CapabilitySet::process().expect("a one-capability declaration"),
    );
    let applied = proposal(ProposalKind::WorldEdit).mark_applied();
    let refused = gate
        .admit(&applied, "session-a", tick(1))
        .expect_err("an applied proposal is refused even when permitted");
    assert_eq!(refused.code(), CopilotErrorCode::AlreadyApplied);
    assert!(
        gate.audit().is_empty(),
        "no adjudication happened, so no audit event was written"
    );
}

#[test]
fn the_session_is_validated_before_the_tool() {
    let mut gate = process_gate();
    for session in [String::new(), "   ".to_owned()] {
        let refused = gate
            .admit(&proposal(ProposalKind::WorldEdit), &session, tick(1))
            .expect_err("a blank session is refused");
        assert_eq!(refused.code(), CopilotErrorCode::InvalidSession);
    }
    let long = "s".repeat(MAX_PROPOSAL_SESSION_BYTES + 1);
    let refused = gate
        .admit(&proposal(ProposalKind::WorldEdit), &long, tick(1))
        .expect_err("an oversized session is refused");
    assert_eq!(refused.code(), CopilotErrorCode::InvalidSession);
    let refused = gate
        .admit(&proposal(ProposalKind::WorldEdit), "a\u{7}b", tick(1))
        .expect_err("a session carrying a control character is refused");
    assert_eq!(refused.code(), CopilotErrorCode::InvalidSession);
    assert!(gate.audit().is_empty());
}

#[test]
fn an_undeclared_tool_is_refused_without_fabricating_an_audit_event() {
    let mut gate = CopilotGate::new(CapabilityGrant::deny_all());
    let refused = gate
        .admit(&proposal(ProposalKind::WorldEdit), "session-a", tick(1))
        .expect_err("an undeclared tool is refused");
    assert_eq!(refused.code(), CopilotErrorCode::UndeclaredTool);
    assert!(refused.detail().contains("world.edit"));
    assert!(
        gate.audit().is_empty(),
        "an undeclared tool is not adjudicated, so it is not audited as if it were"
    );
    assert!(gate.capabilities().declared("world.edit").is_none());
}

#[test]
fn a_denied_capability_is_audited_and_maps_to_the_manifest_code() {
    let mut gate = process_gate();
    let refused = gate
        .admit(&proposal(ProposalKind::WorldEdit), "session-a", tick(1))
        .expect_err("a process capability is not granted");
    assert_eq!(refused.code(), CopilotErrorCode::PermissionNotGranted);
    assert!(refused.detail().contains("code=process_not_granted"));
    assert_eq!(
        refused.manifest_code(),
        Some(ManifestErrorCode::PermissionNotGranted)
    );

    assert_eq!(gate.audit().len(), 1, "the adjudication is recorded");
    assert_eq!(gate.audit().count_denied(), 1);
    let event = gate.audit().last().expect("one event");
    assert!(event.is_denied());
    assert_eq!(event.session, "session-a");
    assert_eq!(event.tool, "world.edit");
    assert_eq!(event.tick, 1);
}

#[test]
fn a_granted_capability_issues_a_permit_and_audits_every_outcome() {
    let mut gate = CopilotGate::new(CapabilityGrant::deny_all().allow_process());
    gate.declare(
        "world.edit",
        CapabilitySet::process().expect("a one-capability declaration"),
    );
    let permit = gate
        .admit(&proposal(ProposalKind::WorldEdit), "session-a", tick(9))
        .expect("the capability is granted");
    assert_eq!(permit.proposal().as_str(), "p-1");
    assert_eq!(permit.tool(), Some("world.edit"));
    assert_eq!(permit.tick(), tick(9));
    assert!(permit.to_string().contains("world.edit"));
    assert_eq!(gate.audit().len(), 1);
    assert_eq!(gate.audit().count_denied(), 0);

    // A grant that stops allowing the capability refuses the very same proposal and audits it.
    gate.set_grant(CapabilityGrant::deny_all());
    let refused = gate
        .admit(&proposal(ProposalKind::WorldEdit), "session-a", tick(10))
        .expect_err("the narrowed grant refuses");
    assert_eq!(refused.code(), CopilotErrorCode::PermissionNotGranted);
    assert_eq!(gate.audit().len(), 2);
    assert_eq!(gate.audit().count_denied(), 1);
}

#[test]
fn a_multi_capability_tool_reports_the_first_denial_and_audits_all_of_them() {
    let mut gate = CopilotGate::new(CapabilityGrant::deny_all());
    let capabilities = CapabilitySet::process()
        .expect("a declaration")
        .union(CapabilitySet::network(vec!["api.example".to_owned()]).expect("a declaration"))
        .expect("two capabilities fit");
    gate.declare("world.edit", capabilities);

    let refused = gate
        .admit(&proposal(ProposalKind::WorldEdit), "session-a", tick(1))
        .expect_err("neither capability is granted");
    assert_eq!(refused.code(), CopilotErrorCode::PermissionNotGranted);
    assert_eq!(gate.audit().len(), 2, "both outcomes are audited");
    assert_eq!(gate.audit().count_denied(), 2);
}

#[test]
fn every_error_code_is_reachable() {
    let mut seen: BTreeSet<CopilotErrorCode> = BTreeSet::new();
    let mut record = |label: &'static str, error: agent_runtime::CopilotError| {
        seen.insert(error.code());
        let _ = label;
    };

    record("invalid id", pid_or_error("P-1"));
    record(
        "empty summary",
        CopilotProposal::new(
            pid("p-1"),
            ProposalKind::Answer,
            " ",
            vec![source("kb/market.md")],
            None,
        )
        .expect_err("empty summary"),
    );
    record(
        "field too long",
        CopilotProposal::new(
            pid("p-1"),
            ProposalKind::Answer,
            "s".repeat(MAX_PROPOSAL_SUMMARY_BYTES + 1),
            vec![source("kb/market.md")],
            None,
        )
        .expect_err("oversized summary"),
    );
    record(
        "control character",
        CopilotProposal::new(
            pid("p-1"),
            ProposalKind::Answer,
            "a\u{7}b",
            vec![source("kb/market.md")],
            None,
        )
        .expect_err("control character"),
    );
    record(
        "forbidden markup",
        CopilotProposal::new(
            pid("p-1"),
            ProposalKind::Answer,
            "<script>alert(1)</script>",
            vec![source("kb/market.md")],
            None,
        )
        .expect_err("forbidden markup"),
    );
    record(
        "uncited proposal",
        CopilotProposal::new(pid("p-1"), ProposalKind::Answer, "text", Vec::new(), None)
            .expect_err("uncited"),
    );
    record(
        "too many sources",
        CopilotProposal::new(
            pid("p-1"),
            ProposalKind::Answer,
            "text",
            (0..MAX_PROPOSAL_SOURCES + 1)
                .map(|index| source(&format!("kb/{index}.md")))
                .collect(),
            None,
        )
        .expect_err("over-cited"),
    );
    record(
        "missing tool",
        CopilotProposal::new(
            pid("p-1"),
            ProposalKind::ToolCall,
            "call it",
            vec![source("kb/market.md")],
            None,
        )
        .expect_err("missing tool"),
    );
    record(
        "unexpected tool",
        CopilotProposal::new(
            pid("p-1"),
            ProposalKind::Answer,
            "text",
            vec![source("kb/market.md")],
            Some("world.edit".to_owned()),
        )
        .expect_err("unexpected tool"),
    );

    record(
        "invalid session",
        process_gate()
            .admit(&proposal(ProposalKind::WorldEdit), "", tick(1))
            .expect_err("blank session"),
    );
    record(
        "already applied",
        process_gate()
            .admit(
                &proposal(ProposalKind::WorldEdit).mark_applied(),
                "session-a",
                tick(1),
            )
            .expect_err("applied"),
    );
    let undeclared = CopilotProposal::new(
        pid("p-1"),
        ProposalKind::ToolCall,
        "search the web",
        vec![source("kb/market.md")],
        Some("web.search".to_owned()),
    )
    .expect("a well-formed proposal");
    record(
        "undeclared tool",
        process_gate()
            .admit(&undeclared, "session-a", tick(1))
            .expect_err("undeclared tool"),
    );
    record(
        "permission not granted",
        process_gate()
            .admit(&proposal(ProposalKind::WorldEdit), "session-a", tick(1))
            .expect_err("denied capability"),
    );

    let all: BTreeSet<CopilotErrorCode> = CopilotErrorCode::ALL.iter().copied().collect();
    assert_eq!(seen, all, "every declared code is reachable");
    assert_eq!(all.len(), 13);
}
