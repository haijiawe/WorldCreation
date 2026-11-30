//! CAP-094 在公开界面上的验收：空策略拒绝一切，allowlist 则
//! 只按主机授予，而每一种恶意的 authority 写法都有具名拒绝。
//!
//! 这些测试只用 `agent_runtime::` 的再导出，因此也钉住 CAP-094 的类型
//! 确实能从 crate 外部访问到——一个能编译但未导出的模块会
//! pass the unit tests in `src/network.rs` and still be unusable.

use agent_runtime::{
    MAX_ALLOWLIST_RULES, MAX_REQUEST_BYTES, NetworkDenyCode, NetworkPolicy, NetworkRule,
    NetworkRuleError, NetworkScheme, NetworkTarget,
};

/// 静止状态：无人配置的策略没有任何规则，因此什么都不匹配。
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

/// allowlist 是按主机来的。针对一个主机的规则绝不覆盖另一个主机，而判定
/// 与路径无关，所以“允许 github.com”不会被构造的路径放宽。
#[test]
fn an_allowlisted_host_is_admitted_regardless_of_path_but_not_of_host() {
    let policy = NetworkPolicy::allow("api.github.com").expect("a plain host is a valid rule");

    let admitted =
        NetworkTarget::parse("https://api.github.com/repos/rust-lang/rust").expect("valid target");
    assert!(policy.authorize(&admitted).is_allowed());

    // 同一主机、恶意路径：路径只是数据，所以主机规则仍然放行。这里记录的是
    // 策略层不是请求过滤器——工具层不得因为
    // 主机进了 allowlist 就认为路径可信。
    let odd_path =
        NetworkTarget::parse("https://api.github.com/../../etc/passwd").expect("valid target");
    assert!(policy.authorize(&odd_path).is_allowed());

    // 子域是另一个主机。
    let subdomain = NetworkTarget::parse("https://evil.api.github.com/x").expect("valid target");
    assert_eq!(
        policy.authorize(&subdomain).code(),
        Some(NetworkDenyCode::NotAllowlisted)
    );

    // 父域同样是另一个主机。
    let superdomain = NetworkTarget::new(NetworkScheme::Https, "github.com", None, "/");
    assert_eq!(
        policy.authorize(&superdomain).code(),
        Some(NetworkDenyCode::NotAllowlisted)
    );
}

/// 后缀规则覆盖子域，但绝不覆盖顶点域。`example.com` 与 `.example.com`
/// 因此不可互换，运维者要显式选一个。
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

/// 规则带一个可选的端口约束，该约束是相对于
/// scheme 默认值解释的，所以 `host:443` 与 https 下的裸 `host` 含义相同。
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

    // 同样的文本在 http 下是另一个有效端口，所以 https 的钉定不放行它。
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
    // 放行它，而审计形态不会假装端口被钉定过。
    let explicit_default = NetworkTarget::parse("https://example.com:443/").expect("valid");
    assert_eq!(explicit_default.effective_port(), 443);
    assert!(default_only.authorize(&explicit_default).is_allowed());
}

/// 每一种恶意 authority 写法都有自己的具名代码。这里用一张表，而不是每个
/// 测试一个例子：要点在于它们没有一个落到“not allowlisted”，那将意味着
/// 解析器接受了文本，只是策略把它拦下了。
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

/// `NotAllowlisted` 是策略结果，不是解析失败，因此它被有意排除在
/// 解析失败代码表之外。钉住这一区分，可让调用方不会去分支一个
/// 解析器永远不会返回的代码。
#[test]
fn the_policy_outcome_is_not_one_of_the_parse_failure_codes() {
    let parse_codes = NetworkDenyCode::ALL;
    assert!(
        !parse_codes.contains(&NetworkDenyCode::NotAllowlisted),
        "NotAllowlisted must not be reported as a parse failure"
    );
    // 每个代码无论属于哪一组，拼写都唯一。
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

/// 只有主机形态的文本能成为规则。任何会让规则越出主机的东西——一个
/// scheme, a path, userinfo, a wildcard, a bare TLD, an IP literal, a local name — is refused at
/// 解析时点，因此策略不会意外地由 URL 构造出来。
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

    // 还有可接受的形态，好让这些拒绝不只是“全都失败”。
    for text in [
        "example.com",
        "api.github.com",
        "example.com:8443",
        "example.com:*",
        "example.com:any",
        ".example.com",
        ".a.example.com",
        // `.co.uk` 是公共后缀，允许它就等于授予整个注册表范围的
        // hosts. The rule still parses: this crate carries no public-suffix list (that would be
        // data, and reading data is the host's job), so "at least two labels" is the documented
        // 底线，而比这更宽的公共后缀是运维者的显式选择。
        ".co.uk",
    ] {
        NetworkRule::parse(text).expect(text);
    }
}

/// 规则集有双重边界：一条规则可以多长，以及一个策略可以持有多少
/// 条规则。没有第二重边界，攻击者提供的“配置”就能把每个请求变成一次
/// 无界规模的线性扫描。
#[test]
fn the_allowlist_is_bounded_in_rule_length_and_rule_count() {
    // 超过 MAX_RULE_BYTES 的规则在任何主机处理之前就被拒绝。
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

/// 重复项被拒绝，因此规则数不会被同一条规则花掉两次，运维者
/// 也不会以为两条相同条目意味着两种不同权限。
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

    // 不同端口就是不同规则，会被接受。
    let pinned = NetworkPolicy::allow("example.com")
        .expect("valid")
        .with_rule("example.com:8443")
        .expect("a pinned port is a distinct rule");
    assert_eq!(pinned.len(), 2);
}

/// 请求文本在被扫描之前就受边界约束，且边界按字节计，所以一个巨大的不可信
/// 字符串只花一次比较，而不是走一遍。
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

/// 过长的主机或标签是具名拒绝，而不是静默截断：截断会
/// 让审计记录点名一个策略从未检查过的主机。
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
/// 无法把 payload 或秘密带出请求。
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

    // 路径仍然原样提供给需要它的工具。
    assert_eq!(target.path, "/repos/o/r?token=secret#frag");
}

/// 点名主机的策略，按名询问主机，不给 URL，也不给端口。
/// 能力授权用的就是这个，所以答案不得依赖 scheme 或端口。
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

/// 两个策略相交得到它们的公共规则：结果不放行任一输入拒绝的东西。
/// 收缩授权只会移除权限，这正是宿主在收窄插件的
/// 网络访问时所依赖的性质。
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

    // 之前被拒绝的东西不会变成被放行。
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

    // 与拒绝策略相交，得到的就是拒绝策略。
    assert!(NetworkPolicy::default().intersect(&left).is_empty());
    assert!(left.intersect(&NetworkPolicy::default()).is_empty());
}
