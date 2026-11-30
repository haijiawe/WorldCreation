//! CAP-095 的权限那一半：工具声明什么、宿主授予什么，以及这样一条规则——
//! 声明超出授权范围时会被拒绝，而不是被静默收窄。
//!
//! The isolation property this file pins is *per-plugin independence*: two declarations are
//! 都针对同一份 grant 裁决，但彼此之间从不互相裁决，因此注册一个贪婪的工具
//! 无法改变一个克制的工具被允许做什么。这里没有运行时沙箱——
//! 关于由此留下什么未被证明，见 job 的验证记录。

use agent_runtime::{
    Capability, CapabilityDenyCode, CapabilityError, CapabilityGrant, CapabilityRegistry,
    CapabilitySet, CapabilityVerdict, FsScope, MAX_CAPABILITIES_PER_TOOL, MAX_CAPABILITY_HOSTS,
    NetworkPolicy, NetworkRuleError,
};

/// 读取一个只含一个 network 能力的集合中的 hosts。
fn network_hosts(set: &CapabilitySet) -> Vec<String> {
    assert_eq!(set.len(), 1, "expected exactly one capability: {set:?}");
    match &set.entries()[0] {
        Capability::Network { hosts } => hosts.clone(),
        other => panic!("expected a network capability, found {other:?}"),
    }
}

/// grant 在每个维度上都默认拒绝：无 host、无 scope、无 process。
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

/// 每个维度独立授予：允许一个 scope 并不等于允许网络，
/// 允许 process 也不等于允许文件系统 scope。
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

/// network 能力必须指明真实 host，沿用 CAP-094 策略所用的同一套 host 规则。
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

    // 并且朴素形式也被接受。
    for host in ["example.com", "api.github.com", "a-b.example.co.uk"] {
        CapabilitySet::network(vec![host.to_owned()]).expect(host);
    }
}

/// 空的 network 能力会被拒绝：否则声明「network」却不带任何 host 就会
/// a capability that either grants nothing (misleading) or everything (a bypass).
#[test]
fn a_network_capability_with_no_hosts_is_refused() {
    assert_eq!(
        CapabilitySet::network(Vec::new()).expect_err("empty hosts"),
        CapabilityError::EmptyNetworkCapability
    );
}

/// 声明是有界的：工具不得声明无界的 capabilities 或 hosts 列表，
/// 因此单次调用的裁决具有固定的成本上限。
#[test]
fn declarations_are_bounded_in_capabilities_and_hosts() {
    // 超出 capability 上界一个。计数先于其他一切被检查，所以这是
    // 调用方看到的错误，而不是针对列表中段的重复 kind 报错。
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

    // host 上界，在单个 network 能力内部被触及。
    let hosts: Vec<String> = (0..=MAX_CAPABILITY_HOSTS)
        .map(|index| format!("h{index}.example.com"))
        .collect();
    assert_eq!(
        CapabilitySet::network(hosts).expect_err("too many hosts"),
        CapabilityError::TooManyHosts
    );

    // 恰好等于上界时被接受。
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

    // 两个不同的 scope 就是两个能力，同时持有两者是正常的请求。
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

    // `union` 按同一规则合并两份声明，因此两个 scope 作为两条记录保留，
    // 重叠会被拒绝，而不是被静默叠加。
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

/// 核心隔离规则：声明针对整体 grant 检查，只要有一个
/// 未授权的元素，整份声明就被拒绝——它绝不会被静默收窄到恰好
/// 被允许的那一部分。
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

    // 单看被允许的那一半没问题，说明拒绝针对的是声明，而不是
    // grant：同一份 grant 接受更窄的主张。
    let allowed_only =
        CapabilitySet::network(vec!["api.github.com".to_owned()]).expect("valid declaration");
    grant
        .permits(&allowed_only)
        .expect("api.github.com was granted");
}

/// grant 中的后缀规则覆盖工具声明的子域，但不覆盖顶点域。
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

/// 两个声明不同能力的工具互不影响：裁决只读取
/// grant 与工具自己的声明，别的都不读。这就是特性矩阵所要求的
/// 按插件隔离，落在决策层。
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
    // 第三个工具请求 grant 拒绝的东西，与其他工具并列声明。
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

    // 被拒绝的工具没有污染其他工具：它们之后仍然干净地通过裁决。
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

    // 什么都没声明的工具什么也不请求，因此从不会被这道门拒绝。
    assert!(registry.adjudicate("tool_that_never_declared").is_empty());
    assert!(registry.declared("tool_that_never_declared").is_none());
}

/// 为工具重新声明会替换其声明而不是累加：两份声明
/// 无法相加来超出 grant。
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

/// 收窄 grant 会收窄已存在的声明：裁决按调用重新计算，因此
/// 不存在「曾被允许过一次」的缓存。这是 registry 层面的只减性质。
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

/// `intersect` 是合并两份 grant 的唯一方式，且它只能移除权限：
/// 交集接受的东西，两个输入都曾接受。一份 grant 中的 host 与另一份中的 scope 不会
/// 合并成同时授予二者的 grant。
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

    // 有共享元素时，交集恰好保留它。
    let overlapping = right.clone().allow_host("a.example.com").expect("valid");
    let shared = left.intersect(&overlapping);
    assert!(shared.network().names_host("a.example.com"));
    assert!(!shared.network().names_host("b.example.com"));
    assert!(!shared.allows_process());

    // 与「全部拒绝」求交得到「全部拒绝」。
    let denied = left.intersect(&CapabilityGrant::deny_all());
    assert!(denied.network().is_empty());
    assert!(denied.filesystem_scopes().is_empty());
    assert!(!denied.allows_process());
}

/// 通过 `with_network_policy` 收窄网络策略的 grant，仍会拒绝
/// 更窄策略所丢弃的 host——builder 不能被用来夹带权限。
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

/// 每个拒绝码都是不同的稳定拼写，运维人员无需解析文字就能区分网络拒绝与
/// 文件系统拒绝。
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

    // 声明错误是另一个封闭集合，有它自己的拼写。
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

/// 能力的审计名是落入审计记录的稳定字符串：它不得随
/// 恰好持有这些 host 的是哪个字典而变化。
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

    // 每个请求各自占一行审计记录。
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

/// 裁决带有 code 与 reason，而 reason 从不决定任何事：想分支的
/// 调用方必须使用 code。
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

/// grant 根本无法解析的规则会报告为规则错误，而不是静默拒绝，因此
/// 配置错误的 host 列表在配置阶段就能被发现。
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
