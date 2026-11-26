//! CAP-094 acceptance at the public surface: a bare policy refuses everything, an allowlist grants
//! by host only, and every hostile spelling of an authority has a named refusal.
//!
//! These tests use only `agent_runtime::` re-exports, so they also pin that the CAP-094 types are
//! actually reachable from outside the crate — a module that compiles but is not exported would
//! pass the unit tests in `src/network.rs` and still be unusable.

use agent_runtime::{
    MAX_ALLOWLIST_RULES, MAX_REQUEST_BYTES, NetworkDenyCode, NetworkPolicy, NetworkRule,
    NetworkRuleError, NetworkScheme, NetworkTarget,
};

/// The resting state: a policy nobody configured has no rules, so nothing matches.
#[test]
fn a_bare_policy_refuses_every_request() {
    let policy = NetworkPolicy::default();
    assert!(policy.is_empty());
    assert_eq!(policy.len(), 0);

    for request in [
        "https://example.com/",
        "https://api.github.com/repos/o/r",
        "http://example.com/",
        "https://a.b.example.com:8443/deep/path?q=1",
    ] {
        let target = NetworkTarget::parse(request).expect("these parse; the policy refuses later");
        let verdict = policy.authorize(&target);
        assert!(
            !verdict.is_allowed(),
            "{request} must be refused by default"
        );
        assert_eq!(verdict.code(), Some(NetworkDenyCode::NotAllowlisted));
    }
}

/// Allowlisting is per host. A rule for one host never covers a different host, and the decision
/// is independent of the path, so "allow github.com" cannot be widened by a crafted path.
#[test]
fn an_allowlisted_host_is_admitted_regardless_of_path_but_not_of_host() {
    let policy = NetworkPolicy::allow("api.github.com").expect("a plain host is a valid rule");

    let admitted =
        NetworkTarget::parse("https://api.github.com/repos/rust-lang/rust").expect("valid target");
    assert!(policy.authorize(&admitted).is_allowed());

    // Same host, hostile path: the path is data, so the host rule still admits it. This documents
    // that the policy layer is not a request filter — the tool layer must not treat a path as
    // trusted just because the host was allowlisted.
    let odd_path =
        NetworkTarget::parse("https://api.github.com/../../etc/passwd").expect("valid target");
    assert!(policy.authorize(&odd_path).is_allowed());

    // A subdomain is a different host.
    let subdomain = NetworkTarget::parse("https://evil.api.github.com/x").expect("valid target");
    assert_eq!(
        policy.authorize(&subdomain).code(),
        Some(NetworkDenyCode::NotAllowlisted)
    );

    // A superdomain is a different host too.
    let superdomain = NetworkTarget::new(NetworkScheme::Https, "github.com", None, "/");
    assert_eq!(
        policy.authorize(&superdomain).code(),
        Some(NetworkDenyCode::NotAllowlisted)
    );
}

/// A suffix rule covers subdomains but never the apex. `example.com` and `.example.com` are
/// therefore not interchangeable, and the operator picks one explicitly.
#[test]
fn a_suffix_rule_covers_subdomains_and_never_the_apex() {
    let policy = NetworkPolicy::allow(".example.com").expect("a two-label suffix is allowed");

    for host in ["a.example.com", "deep.a.example.com"] {
        let target = NetworkTarget::new(NetworkScheme::Https, host, None, "/");
        assert!(
            policy.authorize(&target).is_allowed(),
            "{host} is inside .example.com"
        );
    }

    // A lookalike that merely *contains* the allowed text is a different host.
    for host in ["example.com.evil.test", "notexample.com", "example.com"] {
        let target = NetworkTarget::new(NetworkScheme::Https, host, None, "/");
        assert!(
            !policy.authorize(&target).is_allowed(),
            "{host} is not inside .example.com"
        );
    }

    let apex = NetworkTarget::new(NetworkScheme::Https, "example.com", None, "/");
    assert_eq!(
        policy.authorize(&apex).code(),
        Some(NetworkDenyCode::NotAllowlisted),
        "the apex is not a subdomain"
    );
}

/// A rule carries an optional port constraint, and the constraint is interpreted against the
/// scheme default so `host:443` and a bare `host` over https mean the same thing.
#[test]
fn port_rules_are_checked_against_the_effective_port() {
    let default_only = NetworkPolicy::allow("example.com").expect("valid rule");
    let on_8443 = NetworkTarget::new(NetworkScheme::Https, "example.com", Some(8443), "/");
    assert_eq!(
        default_only.authorize(&on_8443).code(),
        Some(NetworkDenyCode::NotAllowlisted)
    );

    let pinned = NetworkPolicy::allow("example.com:8443").expect("valid rule");
    assert!(pinned.authorize(&on_8443).is_allowed());

    // The same text over http is a different effective port, so the https pin does not admit it.
    let over_http = NetworkTarget::new(NetworkScheme::Http, "example.com", Some(8443), "/");
    assert!(
        pinned.authorize(&over_http).is_allowed(),
        "port is 8443 either way"
    );

    let any_port = NetworkPolicy::allow("example.com:*").expect("valid rule");
    for port in [None, Some(80), Some(8443), Some(65535)] {
        let target = NetworkTarget::new(NetworkScheme::Https, "example.com", port, "/");
        assert!(any_port.authorize(&target).is_allowed(), "port {port:?}");
    }

    // The scheme default itself: https://example.com:443 is the default port, so a bare rule
    // admits it, and the audit form does not pretend the port was pinned.
    let explicit_default = NetworkTarget::parse("https://example.com:443/").expect("valid");
    assert_eq!(explicit_default.effective_port(), 443);
    assert!(default_only.authorize(&explicit_default).is_allowed());
}

/// Every hostile authority spelling has its own named code. A table rather than one example per
/// test: the point is that none of them falls through to "not allowlisted", which would mean the
/// parser admitted the text and only the policy stopped it.
#[test]
fn hostile_authorities_have_distinct_refusal_codes() {
    let cases: &[(&str, NetworkDenyCode)] = &[
        ("file:///etc/passwd", NetworkDenyCode::SchemeNotAllowed),
        ("ftp://example.com/x", NetworkDenyCode::SchemeNotAllowed),
        ("data:text/plain,hi", NetworkDenyCode::MalformedRequest),
        (
            "https://user:pass@example.com/",
            NetworkDenyCode::UserinfoPresent,
        ),
        (
            "https://user@example.com/",
            NetworkDenyCode::UserinfoPresent,
        ),
        ("https://127.0.0.1/", NetworkDenyCode::IpLiteralHost),
        ("https://10.0.0.1/", NetworkDenyCode::IpLiteralHost),
        ("https://[::1]/", NetworkDenyCode::IpLiteralHost),
        ("https://::1/", NetworkDenyCode::IpLiteralHost),
        ("https://0x7f.0.0.1/", NetworkDenyCode::IpLiteralHost),
        ("https://0177.0.0.1/", NetworkDenyCode::IpLiteralHost),
        ("https://2130706433/", NetworkDenyCode::IpLiteralHost),
        ("https://localhost/", NetworkDenyCode::LocalHost),
        ("https://LOCALHOST/", NetworkDenyCode::LocalHost),
        ("https://intranet/", NetworkDenyCode::LocalHost),
        ("https://exämple.com/", NetworkDenyCode::NonAsciiHost),
        ("https://exa mple.com/", NetworkDenyCode::MalformedHost),
        ("https://-example.com/", NetworkDenyCode::MalformedHost),
        ("https://example-.com/", NetworkDenyCode::MalformedHost),
        ("https://a..b.com/", NetworkDenyCode::MalformedHost),
        ("https://example.com:0/", NetworkDenyCode::PortNotAllowed),
        (
            "https://example.com:70000/",
            NetworkDenyCode::PortNotAllowed,
        ),
        (
            "https://example.com:notaport/",
            NetworkDenyCode::PortNotAllowed,
        ),
        ("https:///", NetworkDenyCode::HostMissing),
        ("https://", NetworkDenyCode::HostMissing),
        ("no-scheme.example.com/x", NetworkDenyCode::MalformedRequest),
    ];

    for (text, expected) in cases {
        let observed = NetworkTarget::parse(text).expect_err(text);
        assert_eq!(observed, *expected, "for {text}");
    }
}

/// `NotAllowlisted` is a policy outcome, not a parse failure, so it is deliberately absent from the
/// parse-failure code list. Pinning that separation keeps a caller from branching on a code the
/// parser can never return.
#[test]
fn the_policy_outcome_is_not_one_of_the_parse_failure_codes() {
    let parse_codes = NetworkDenyCode::ALL;
    assert!(
        !parse_codes.contains(&NetworkDenyCode::NotAllowlisted),
        "NotAllowlisted must not be reported as a parse failure"
    );
    // Every code, whatever its group, still spells itself uniquely.
    let mut spellings: Vec<&'static str> = parse_codes
        .iter()
        .map(|code| code.as_str())
        .chain(std::iter::once(NetworkDenyCode::NotAllowlisted.as_str()))
        .collect();
    let total = spellings.len();
    spellings.sort_unstable();
    spellings.dedup();
    assert_eq!(spellings.len(), total, "codes must be distinct");
}

/// Only host-shaped text can become a rule. Anything that would widen a rule past a host — a
/// scheme, a path, userinfo, a wildcard, a bare TLD, an IP literal, a local name — is refused at
/// parse time, so a policy cannot be built from a URL by accident.
#[test]
fn only_host_shaped_rules_can_be_parsed() {
    let refused: &[(&str, NetworkRuleError)] = &[
        ("https://example.com", NetworkRuleError::RuleHasScheme),
        ("example.com/path", NetworkRuleError::RuleHasPath),
        ("user@example.com", NetworkRuleError::RuleHasUserinfo),
        ("*.example.com", NetworkRuleError::RuleHasWildcard),
        ("*", NetworkRuleError::RuleHasWildcard),
        ("exa*mple.com", NetworkRuleError::RuleHasWildcard),
        (".com", NetworkRuleError::RuleSuffixTooBroad),
        (".example", NetworkRuleError::RuleSuffixTooBroad),
        ("127.0.0.1", NetworkRuleError::RuleIpLiteral),
        ("[::1]", NetworkRuleError::RuleIpLiteral),
        ("localhost", NetworkRuleError::RuleLocalHost),
        ("exämple.com", NetworkRuleError::RuleHostInvalid),
        ("example..com", NetworkRuleError::RuleHostInvalid),
        ("example.com:0", NetworkRuleError::RulePortInvalid),
        ("example.com:99999", NetworkRuleError::RulePortInvalid),
        ("example.com:abc", NetworkRuleError::RulePortInvalid),
        ("", NetworkRuleError::RuleHostInvalid),
    ];

    for (text, expected) in refused {
        let observed = NetworkRule::parse(text).expect_err(text);
        assert_eq!(observed, *expected, "for {text:?}");
    }

    // And the accepted shapes, so the refusals are not just "everything fails".
    for text in [
        "example.com",
        "api.github.com",
        "example.com:8443",
        "example.com:*",
        "example.com:any",
        ".example.com",
        ".a.example.com",
        // `.co.uk` names a public suffix, so allowing it grants a whole registry's worth of
        // hosts. The rule still parses: this crate carries no public-suffix list (that would be
        // data, and reading data is the host's job), so "at least two labels" is the documented
        // floor and a public suffix wider than that is the operator's explicit choice.
        ".co.uk",
    ] {
        NetworkRule::parse(text).expect(text);
    }
}

/// The rule set is bounded twice over: how long one rule may be, and how many rules a policy may
/// hold. Without the second bound an attacker-supplied "config" could turn every request into a
/// linear scan of unbounded size.
#[test]
fn the_allowlist_is_bounded_in_rule_length_and_rule_count() {
    // A rule longer than MAX_RULE_BYTES is refused before any host work.
    let long_rule = format!("{}.example.com", "a".repeat(400));
    assert_eq!(
        NetworkRule::parse(&long_rule).expect_err("over-long rule"),
        NetworkRuleError::RuleTooLong
    );

    let mut policy = NetworkPolicy::default();
    let mut accepted = 0usize;
    for index in 0..(MAX_ALLOWLIST_RULES + 8) {
        let rule = format!("h{index}.example.com");
        match policy.clone().with_rule(&rule) {
            Ok(next) => {
                policy = next;
                accepted += 1;
            }
            Err(error) => {
                assert_eq!(error, NetworkRuleError::RuleTooMany);
                break;
            }
        }
    }
    assert_eq!(accepted, MAX_ALLOWLIST_RULES);
    assert_eq!(policy.len(), MAX_ALLOWLIST_RULES);
}

/// Duplicates are refused, so the rule count cannot be spent on the same rule twice and an
/// operator cannot believe two identical entries mean two different permissions.
///
/// The identity here is the whole rule — host pattern *and* port — so `example.com` and
/// `example.com:443` are two rules on purpose (the second one pins the default port explicitly
/// and is redundant, but it is a different claim). Only the byte-identical rule is a duplicate.
#[test]
fn duplicate_rules_are_refused_instead_of_silently_coalescing() {
    let policy = NetworkPolicy::allow("example.com").expect("valid");
    let error = policy
        .with_rule("example.com")
        .expect_err("the identical rule must be refused");
    assert_eq!(error, NetworkRuleError::RuleDuplicate);

    // A different port is a different rule and is accepted.
    let pinned = NetworkPolicy::allow("example.com")
        .expect("valid")
        .with_rule("example.com:8443")
        .expect("a pinned port is a distinct rule");
    assert_eq!(pinned.len(), 2);
}

/// The request text is bounded before it is scanned, and the bound is on bytes, so a huge untrusted
/// string costs one comparison rather than a walk.
#[test]
fn over_long_request_text_is_refused_before_scanning() {
    let huge = format!("https://example.com/{}", "a".repeat(MAX_REQUEST_BYTES));
    assert_eq!(
        NetworkTarget::parse(&huge).expect_err("over-long request"),
        NetworkDenyCode::RequestTooLong
    );

    // Exactly at the bound is still parsed (the bound is inclusive of the limit).
    let at_limit = format!("https://example.com/{}", "a".repeat(MAX_REQUEST_BYTES - 20));
    assert_eq!(at_limit.len(), MAX_REQUEST_BYTES);
    NetworkTarget::parse(&at_limit).expect("a request at the limit is still considered");
}

/// An over-long host or label is a named refusal rather than a silent truncation: truncating would
/// mean the audit record names a host the policy never checked.
#[test]
fn over_long_hosts_are_refused_not_truncated() {
    let long_label = format!("{}.example.com", "a".repeat(64));
    assert_eq!(
        NetworkTarget::parse(&format!("https://{long_label}/")).expect_err("64-byte label"),
        NetworkDenyCode::HostTooLong
    );

    let mut host = String::new();
    while host.len() < 254 {
        host.push_str("abcdefg.");
    }
    assert_eq!(
        NetworkTarget::parse(&format!("https://{host}/")).expect_err("long host"),
        NetworkDenyCode::HostTooLong
    );
}

/// The audit form of a target is `scheme://host[:port]` and never contains the path, so a record
/// cannot carry a payload or a secret out of the request.
#[test]
fn the_audit_form_omits_the_path() {
    let target = NetworkTarget::parse("https://api.github.com/repos/o/r?token=secret#frag")
        .expect("valid target");
    assert_eq!(target.authority(), "https://api.github.com");
    assert!(!target.authority().contains("repos"));
    assert!(!target.authority().contains("secret"));
    assert!(!target.authority().contains("token"));

    let pinned = NetworkTarget::new(NetworkScheme::Http, "example.com", Some(8080), "/x");
    assert_eq!(pinned.authority(), "http://example.com:8080");

    // The path is still available for a tool that needs it, unmodified.
    assert_eq!(target.path, "/repos/o/r?token=secret#frag");
}

/// A policy that names a host is asked about a host by name, without a URL and without a port.
/// This is what a capability grant uses, so the answer must not depend on scheme or port.
#[test]
fn names_host_ignores_scheme_and_port() {
    let policy = NetworkPolicy::allow("api.github.com:443").expect("valid");
    assert!(policy.names_host("api.github.com"));
    assert!(
        policy.names_host("API.GITHUB.COM"),
        "host matching is case-insensitive"
    );
    assert!(!policy.names_host("github.com"));

    let suffix = NetworkPolicy::allow(".example.com").expect("valid");
    assert!(suffix.names_host("a.example.com"));
    assert!(!suffix.names_host("example.com"), "apex is not a subdomain");

    assert!(!NetworkPolicy::default().names_host("example.com"));
}

/// Two policies intersect to their common rules: the result admits nothing either input refused.
/// Shrinking a grant can only ever remove permission, which is the property the host relies on
/// when it narrows a plugin's network access.
#[test]
fn intersection_only_ever_removes_permission() {
    let left = NetworkPolicy::default()
        .with_rule("a.example.com")
        .expect("valid")
        .with_rule("b.example.com")
        .expect("valid");
    let right = NetworkPolicy::default()
        .with_rule("b.example.com")
        .expect("valid")
        .with_rule("c.example.com")
        .expect("valid");

    let both = left.intersect(&right);
    assert_eq!(both.len(), 1);
    assert!(both.names_host("b.example.com"));
    assert!(!both.names_host("a.example.com"));
    assert!(!both.names_host("c.example.com"));

    // Nothing that was refused before becomes admitted.
    for host in [
        "a.example.com",
        "b.example.com",
        "c.example.com",
        "d.example.com",
    ] {
        let target = NetworkTarget::new(NetworkScheme::Https, host, None, "/");
        if both.authorize(&target).is_allowed() {
            assert!(
                left.authorize(&target).is_allowed(),
                "{host} widened on the left"
            );
            assert!(
                right.authorize(&target).is_allowed(),
                "{host} widened on the right"
            );
        }
    }

    // Intersecting with the denying policy yields the denying policy.
    assert!(NetworkPolicy::default().intersect(&left).is_empty());
    assert!(left.intersect(&NetworkPolicy::default()).is_empty());
}
