//! CAP-095's permission half: what a tool declares, what the host grants, and the rule that a
//! declaration outside the grant is refused rather than narrowed silently.
//!
//! The isolation property this file pins is *per-plugin independence*: two declarations are
//! adjudicated against the same grant but never against each other, so registering a greedy tool
//! cannot change what a modest tool is allowed to do. There is no runtime sandbox here — see the
//! job verification notes for what that leaves unproven.

use agent_runtime::{
    Capability, CapabilityDenyCode, CapabilityError, CapabilityGrant, CapabilityRegistry,
    CapabilitySet, CapabilityVerdict, FsScope, MAX_CAPABILITIES_PER_TOOL, MAX_CAPABILITY_HOSTS,
    NetworkPolicy, NetworkRuleError,
};

/// Reads the hosts of a set that holds exactly one network capability.
fn network_hosts(set: &CapabilitySet) -> Vec<String> {
    assert_eq!(set.len(), 1, "expected exactly one capability: {set:?}");
    match &set.entries()[0] {
        Capability::Network { hosts } => hosts.clone(),
        other => panic!("expected a network capability, found {other:?}"),
    }
}

/// A grant is deny-by-default in every dimension: no host, no scope, no process.
#[test]
fn a_bare_grant_grants_nothing() {
    let grant = CapabilityGrant::deny_all();
    assert!(grant.network().is_empty());
    assert!(grant.filesystem_scopes().is_empty());
    assert!(!grant.allows_process());

    for capability in [
        Capability::Network {
            hosts: vec!["example.com".to_owned()],
        },
        Capability::Filesystem {
            scope: FsScope::Scratch,
        },
        Capability::Filesystem {
            scope: FsScope::AssetRead,
        },
        Capability::Process,
    ] {
        let set = CapabilitySet::try_new(vec![capability]).expect("valid capability");
        let refusal = grant
            .permits(&set)
            .expect_err("a deny-all grant permits nothing");
        assert!(!refusal.1.is_granted(), "{refusal:?}");
    }
}

/// Each dimension is granted independently: allowing a scope does not allow the network, and
/// allowing process does not allow a filesystem scope.
#[test]
fn the_dimensions_are_granted_separately() {
    let grant = CapabilityGrant::deny_all().allow_scope(FsScope::Scratch);

    let scratch = CapabilitySet::filesystem(FsScope::Scratch).expect("valid");
    grant.permits(&scratch).expect("scratch was granted");

    let asset = CapabilitySet::filesystem(FsScope::AssetRead).expect("valid");
    assert!(grant.permits(&asset).is_err(), "asset_read was not granted");

    let network = CapabilitySet::network(vec!["example.com".to_owned()]).expect("valid");
    assert!(grant.permits(&network).is_err(), "network was not granted");

    let process = CapabilitySet::process().expect("valid");
    assert!(grant.permits(&process).is_err(), "process was not granted");
}

/// A network capability must name a real host, using the same host rules the CAP-094 policy uses.
/// A tool therefore cannot declare "all of the internet" (`*`), an IP literal, or a local name.
#[test]
fn a_declared_network_capability_must_name_a_plain_host() {
    let refused: &[(&str, CapabilityError)] = &[
        ("*.example.com", CapabilityError::InvalidHost),
        ("*", CapabilityError::InvalidHost),
        ("127.0.0.1", CapabilityError::InvalidHost),
        ("[::1]", CapabilityError::InvalidHost),
        ("localhost", CapabilityError::InvalidHost),
        ("exämple.com", CapabilityError::InvalidHost),
        ("example.com/path", CapabilityError::InvalidHost),
        ("user@example.com", CapabilityError::InvalidHost),
        ("https://example.com", CapabilityError::InvalidHost),
        ("", CapabilityError::InvalidHost),
    ];
    for (host, expected) in refused {
        let observed = CapabilitySet::network(vec![(*host).to_owned()])
            .expect_err("hostile host must be refused");
        assert_eq!(observed, *expected, "for {host:?}");
    }

    // And the plain forms are accepted.
    for host in ["example.com", "api.github.com", "a-b.example.co.uk"] {
        CapabilitySet::network(vec![host.to_owned()]).expect(host);
    }
}

/// An empty network capability is refused: declaring "network" with no hosts would otherwise be
/// a capability that either grants nothing (misleading) or everything (a bypass).
#[test]
fn a_network_capability_with_no_hosts_is_refused() {
    assert_eq!(
        CapabilitySet::network(Vec::new()).expect_err("empty hosts"),
        CapabilityError::EmptyNetworkCapability
    );
}

/// The declaration is bounded: a tool may not declare an unbounded list of capabilities or hosts,
/// so the adjudication of one call has a fixed upper cost.
#[test]
fn declarations_are_bounded_in_capabilities_and_hosts() {
    // One over the capability bound. The count is checked before anything else, so this is the
    // error a caller sees rather than a duplicate-kind complaint about the middle of the list.
    let mut too_many: Vec<Capability> = Vec::new();
    for index in 0..=MAX_CAPABILITIES_PER_TOOL {
        too_many.push(Capability::Network {
            hosts: vec![format!("h{index}.example.com")],
        });
    }
    assert_eq!(
        CapabilitySet::try_new(too_many).expect_err("over the capability bound"),
        CapabilityError::TooManyCapabilities
    );

    // At the bound the list is accepted (repeated kinds are what would be refused, so use one
    // entry per kind with room to spare).
    let at_bound = CapabilitySet::try_new(vec![
        Capability::Network {
            hosts: vec!["a.example.com".to_owned()],
        },
        Capability::Filesystem {
            scope: FsScope::Scratch,
        },
        Capability::Process,
    ])
    .expect("three capabilities is within the bound");
    assert_eq!(at_bound.len(), 3);

    // The host bound, reached within a single network capability.
    let hosts: Vec<String> = (0..=MAX_CAPABILITY_HOSTS)
        .map(|index| format!("h{index}.example.com"))
        .collect();
    assert_eq!(
        CapabilitySet::network(hosts).expect_err("too many hosts"),
        CapabilityError::TooManyHosts
    );

    // Exactly at the bound is accepted.
    let at_bound: Vec<String> = (0..MAX_CAPABILITY_HOSTS)
        .map(|index| format!("h{index}.example.com"))
        .collect();
    let set = CapabilitySet::network(at_bound).expect("at the bound");
    assert_eq!(network_hosts(&set).len(), MAX_CAPABILITY_HOSTS);
}

/// Duplicate hosts inside one capability are coalesced (they are the same claim), while declaring
/// the identical capability twice is refused (the second claim would be redundant and ambiguous).
/// The two filesystem scopes are *different* capabilities, so holding both is legal.
#[test]
fn duplicate_hosts_coalesce_and_identical_capabilities_are_refused() {
    let set = CapabilitySet::network(vec![
        "example.com".to_owned(),
        "EXAMPLE.com".to_owned(),
        "api.github.com".to_owned(),
    ])
    .expect("duplicates coalesce");
    assert_eq!(
        network_hosts(&set),
        vec!["api.github.com".to_owned(), "example.com".to_owned()],
        "case-insensitive duplicates collapse and the order is canonical"
    );

    let repeated = CapabilitySet::try_new(vec![
        Capability::Filesystem {
            scope: FsScope::Scratch,
        },
        Capability::Filesystem {
            scope: FsScope::Scratch,
        },
    ])
    .expect_err("the same scope twice is the same capability");
    assert_eq!(repeated, CapabilityError::DuplicateCapability);

    // Two different scopes are two capabilities, and holding both is a normal request.
    let both_scopes = CapabilitySet::try_new(vec![
        Capability::Filesystem {
            scope: FsScope::Scratch,
        },
        Capability::Filesystem {
            scope: FsScope::AssetRead,
        },
    ])
    .expect("different scopes are different capabilities");
    assert_eq!(both_scopes.len(), 2);

    // `union` merges two declarations by the same rule, so the two scopes survive as two entries
    // and an overlap is refused rather than silently doubled.
    let merged = CapabilitySet::filesystem(FsScope::Scratch)
        .expect("valid")
        .union(CapabilitySet::filesystem(FsScope::AssetRead).expect("valid"))
        .expect("union of two distinct capabilities");
    assert_eq!(merged.len(), 2);
    assert_eq!(
        CapabilitySet::filesystem(FsScope::Scratch)
            .expect("valid")
            .union(CapabilitySet::filesystem(FsScope::Scratch).expect("valid"))
            .expect_err("union with itself is a duplicate"),
        CapabilityError::DuplicateCapability
    );
}

/// The core isolation rule: a declaration is checked against the grant as a whole, and one
/// ungranted element refuses the whole declaration — it is never silently narrowed to the part
/// that happens to be allowed.
#[test]
fn a_partly_granted_declaration_is_refused_whole_not_narrowed() {
    let grant = CapabilityGrant::deny_all()
        .allow_host("api.github.com")
        .expect("valid rule");

    let partly =
        CapabilitySet::network(vec!["api.github.com".to_owned(), "evil.example".to_owned()])
            .expect("valid declaration");
    let (label, verdict) = grant
        .permits(&partly)
        .expect_err("evil.example is not granted");
    assert!(
        label.contains("evil.example"),
        "the refusal names the offender: {label}"
    );
    assert_eq!(
        verdict.code(),
        Some(CapabilityDenyCode::NetworkNotAllowlisted)
    );

    // The allowed half alone is fine, which shows the refusal was about the declaration, not the
    // grant: the same grant admits a narrower claim.
    let allowed_only =
        CapabilitySet::network(vec!["api.github.com".to_owned()]).expect("valid declaration");
    grant
        .permits(&allowed_only)
        .expect("api.github.com was granted");
}

/// A suffix rule in the grant covers subdomains a tool declares, but not the apex.
#[test]
fn the_grant_uses_the_same_host_matching_as_the_policy() {
    let grant = CapabilityGrant::deny_all()
        .allow_host(".example.com")
        .expect("valid suffix rule");

    let subdomain =
        CapabilitySet::network(vec!["a.example.com".to_owned()]).expect("valid declaration");
    grant.permits(&subdomain).expect("a subdomain is covered");

    let apex = CapabilitySet::network(vec!["example.com".to_owned()]).expect("valid declaration");
    assert!(grant.permits(&apex).is_err(), "the apex is not a subdomain");

    let elsewhere =
        CapabilitySet::network(vec!["example.com.evil.test".to_owned()]).expect("valid");
    assert!(
        grant.permits(&elsewhere).is_err(),
        "a lookalike is not covered"
    );
}

/// Two tools declaring different capabilities do not affect each other: adjudication reads the
/// grant and the tool's own declaration, nothing else. This is the per-plugin isolation the
/// feature matrix asks for, at the decision layer.
#[test]
fn two_tools_are_adjudicated_independently() {
    let grant = CapabilityGrant::deny_all()
        .allow_host("api.github.com")
        .expect("valid rule")
        .allow_scope(FsScope::Scratch);

    let mut registry = CapabilityRegistry::new(grant);
    registry.declare(
        "fetch_issue",
        CapabilitySet::network(vec!["api.github.com".to_owned()]).expect("valid"),
    );
    registry.declare(
        "write_note",
        CapabilitySet::filesystem(FsScope::Scratch).expect("valid"),
    );
    // A third tool asking for something the grant refuses, declared alongside the others.
    registry.declare("run_shell", CapabilitySet::process().expect("valid"));
    assert_eq!(registry.len(), 3);

    let fetch = registry.adjudicate("fetch_issue");
    assert_eq!(fetch.len(), 1);
    assert!(fetch[0].verdict().is_granted());

    let write = registry.adjudicate("write_note");
    assert_eq!(write.len(), 1);
    assert!(write[0].verdict().is_granted());

    let shell = registry.adjudicate("run_shell");
    assert_eq!(shell.len(), 1);
    assert!(!shell[0].verdict().is_granted());
    assert_eq!(
        shell[0].verdict().code(),
        Some(CapabilityDenyCode::ProcessNotGranted)
    );

    // The refused tool did not poison the others: they still adjudicate clean afterwards.
    assert!(
        registry
            .adjudicate("fetch_issue")
            .iter()
            .all(|outcome| outcome.verdict().is_granted())
    );
    assert!(
        registry
            .adjudicate("write_note")
            .iter()
            .all(|outcome| outcome.verdict().is_granted())
    );

    // A tool that declared nothing asks for nothing, so it is never refused by this gate.
    assert!(registry.adjudicate("tool_that_never_declared").is_empty());
    assert!(registry.declared("tool_that_never_declared").is_none());
}

/// Re-declaring for a tool replaces its declaration rather than accumulating: two declarations
/// cannot be added together to exceed the grant.
#[test]
fn redeclaring_replaces_instead_of_accumulating() {
    let grant = CapabilityGrant::deny_all()
        .allow_host("a.example.com")
        .expect("valid")
        .allow_host("b.example.com")
        .expect("valid");
    let mut registry = CapabilityRegistry::new(grant);

    registry.declare(
        "fetch",
        CapabilitySet::network(vec!["a.example.com".to_owned()]).expect("valid"),
    );
    registry.declare(
        "fetch",
        CapabilitySet::network(vec!["b.example.com".to_owned()]).expect("valid"),
    );
    assert_eq!(registry.len(), 1);
    let declared = registry.declared("fetch").expect("declared");
    assert_eq!(declared.len(), 1);
    assert!(!format!("{declared:?}").contains("a.example.com"));
}

/// Narrowing the grant narrows an existing declaration: adjudication is recomputed per call, so
/// there is no "was allowed once" cache. This is the shrink-only property at the registry level.
#[test]
fn narrowing_the_grant_retroactively_narrows_a_declaration() {
    let wide = CapabilityGrant::deny_all()
        .allow_host("a.example.com")
        .expect("valid");
    let mut registry = CapabilityRegistry::new(wide);
    registry.declare(
        "fetch",
        CapabilitySet::network(vec!["a.example.com".to_owned()]).expect("valid"),
    );
    assert!(registry.adjudicate("fetch")[0].verdict().is_granted());

    registry.set_grant(CapabilityGrant::deny_all());
    let after = registry.adjudicate("fetch");
    assert!(!after[0].verdict().is_granted());
    assert_eq!(
        after[0].verdict().code(),
        Some(CapabilityDenyCode::NetworkNotAllowlisted)
    );
}

/// `intersect` is the only way to combine two grants, and it can only remove permission: anything
/// the intersection admits, both inputs admitted. A host in one grant and a scope in the other do
/// not combine into a grant of both.
#[test]
fn intersecting_grants_only_ever_removes_permission() {
    let left = CapabilityGrant::deny_all()
        .allow_host("a.example.com")
        .expect("valid")
        .allow_scope(FsScope::Scratch);
    let right = CapabilityGrant::deny_all()
        .allow_host("b.example.com")
        .expect("valid")
        .allow_process();

    let both = left.intersect(&right);
    assert!(both.network().is_empty(), "no host is in both grants");
    assert!(
        both.filesystem_scopes().is_empty(),
        "left-only scope dropped"
    );
    assert!(!both.allows_process(), "right-only process dropped");

    // With a shared element, the intersection keeps exactly it.
    let overlapping = right.clone().allow_host("a.example.com").expect("valid");
    let shared = left.intersect(&overlapping);
    assert!(shared.network().names_host("a.example.com"));
    assert!(!shared.network().names_host("b.example.com"));
    assert!(!shared.allows_process());

    // Intersecting with deny-all yields deny-all.
    let denied = left.intersect(&CapabilityGrant::deny_all());
    assert!(denied.network().is_empty());
    assert!(denied.filesystem_scopes().is_empty());
    assert!(!denied.allows_process());
}

/// A grant whose network policy is narrowed through `with_network_policy` still refuses hosts the
/// narrower policy dropped — the builder cannot be used to smuggle permission in.
#[test]
fn replacing_the_network_policy_cannot_widen_the_grant() {
    let grant = CapabilityGrant::deny_all()
        .allow_host("a.example.com")
        .expect("valid")
        .allow_scope(FsScope::AssetRead);

    let narrowed = grant.clone().with_network_policy(NetworkPolicy::default());
    assert!(narrowed.network().is_empty());
    assert_eq!(narrowed.filesystem_scopes(), grant.filesystem_scopes());

    let set = CapabilitySet::network(vec!["a.example.com".to_owned()]).expect("valid");
    assert!(narrowed.permits(&set).is_err());
    grant.permits(&set).expect("the original still admits it");
}

/// Every deny code is a distinct stable spelling, so an operator can tell a network refusal from a
/// filesystem one without parsing prose.
#[test]
fn capability_deny_codes_are_distinct_and_stable() {
    let codes = CapabilityDenyCode::ALL;
    let mut spellings: Vec<&'static str> = codes.iter().map(|code| code.as_str()).collect();
    let total = spellings.len();
    spellings.sort_unstable();
    spellings.dedup();
    assert_eq!(spellings.len(), total);

    assert_eq!(
        CapabilityDenyCode::NetworkNotAllowlisted.as_str(),
        "network_not_allowlisted"
    );
    assert_eq!(
        CapabilityDenyCode::FilesystemNotGranted.as_str(),
        "filesystem_not_granted"
    );
    assert_eq!(
        CapabilityDenyCode::ProcessNotGranted.as_str(),
        "process_not_granted"
    );

    // The declaration errors are a separate closed set with its own spellings.
    let mut declaration: Vec<&'static str> = CapabilityError::ALL
        .iter()
        .map(|code| code.as_str())
        .collect();
    let declaration_total = declaration.len();
    declaration.sort_unstable();
    declaration.dedup();
    assert_eq!(declaration.len(), declaration_total);
    assert_eq!(
        declaration_total,
        CapabilityError::ALL.len(),
        "ALL must not repeat an entry"
    );
    for spelling in declaration {
        assert!(
            !spelling.is_empty()
                && spelling
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
            "{spelling} must be a lowercase snake_case code"
        );
    }
}

/// A capability's audit name is the stable string that lands in the audit record: it must not vary
/// with which dictionary happened to hold the hosts.
#[test]
fn audit_names_are_stable_and_do_not_leak_paths() {
    let set = CapabilitySet::try_new(vec![
        Capability::Network {
            hosts: vec!["b.example.com".to_owned(), "a.example.com".to_owned()],
        },
        Capability::Filesystem {
            scope: FsScope::Scratch,
        },
        Capability::Process,
    ])
    .expect("valid");

    let names: Vec<String> = set
        .entries()
        .iter()
        .map(|capability| capability.audit_name())
        .collect();
    assert_eq!(
        names,
        vec![
            "network:a.example.com,b.example.com".to_owned(),
            "filesystem:scratch".to_owned(),
            "process".to_owned(),
        ]
    );

    // Each request is one audit line of its own.
    let labels: Vec<String> = set
        .requests()
        .iter()
        .map(|request| request.label())
        .collect();
    assert_eq!(
        labels,
        vec![
            "network:a.example.com".to_owned(),
            "network:b.example.com".to_owned(),
            "filesystem:scratch".to_owned(),
            "process".to_owned(),
        ]
    );
}

/// A verdict carries the code and a reason, and the reason never decides anything: a caller that
/// wants to branch must use the code.
#[test]
fn verdicts_carry_a_closed_code_and_a_human_reason() {
    let grant = CapabilityGrant::deny_all();
    let set = CapabilitySet::process().expect("valid");
    let (label, verdict) = grant.permits(&set).expect_err("process not granted");
    assert_eq!(label, "process");
    assert_eq!(verdict.code(), Some(CapabilityDenyCode::ProcessNotGranted));
    assert!(verdict.reason().is_some_and(|reason| !reason.is_empty()));
    assert_eq!(verdict, verdict.clone());

    let granted = CapabilityVerdict::granted();
    assert!(granted.is_granted());
    assert!(granted.code().is_none());
}

/// A rule the grant cannot even parse is reported as a rule error, not as a silent denial, so a
/// misconfigured host list is visible at setup time.
#[test]
fn an_invalid_grant_rule_is_a_configured_error_not_a_silent_deny() {
    assert_eq!(
        CapabilityGrant::deny_all()
            .allow_host("*.example.com")
            .expect_err("a wildcard is not a rule"),
        NetworkRuleError::RuleHasWildcard
    );
    assert_eq!(
        CapabilityGrant::deny_all()
            .allow_host("127.0.0.1")
            .expect_err("an IP literal is not a rule"),
        NetworkRuleError::RuleIpLiteral
    );
}
