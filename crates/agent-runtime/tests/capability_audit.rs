//! 运行时的能力闸门：工具声明的能力要对照
//! 宿主的授予来裁决，每次请求都留下审计记录，而一次拒绝既否决调用，
//! 又追加常规 trace 条目——两条记录由同一段代码写出，因此拒绝
//! 不可能在一处静默、在另一处可见。

mod common;

use agent_runtime::{
    Acl, AgentRuntime, AgentTool, Budget, CapabilityAuditEvent, CapabilityAuditVerdict,
    CapabilityError, CapabilityGrant, CapabilitySet, DenyCode, FsScope, ToolContext, ToolError,
    ToolOutcome, ToolOutput, ToolRegistry, ToolRequest, ToolSpec, TraceKind,
};
use common::{ECHO_INPUT, ECHO_SCHEMA, session, tick};

/// [`FETCH_SPEC`] 的 schema。
const FETCH_SCHEMA: &str = r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "fetch_url",
  "description": "Fetch one URL.",
  "type": "object",
  "properties": { "url": { "type": "string", "minLength": 1, "maxLength": 2048 } },
  "required": ["url"],
  "additionalProperties": false
}"#;

/// 本文件中能力有意义的那个工具。它自身并不理解 scope：
/// 闸门的要点在于能力裁决发生在任何工具代码运行之前。
static FETCH_SPEC: ToolSpec = ToolSpec {
    name: "fetch_url",
    description: "Fetch one URL from an allowlisted host.",
    requires_approval: false,
    writes_world: false,
    schema_json: FETCH_SCHEMA,
};

/// 另一个声明能力的工具，以便观察工具之间的隔离。
static GIT_SPEC: ToolSpec = ToolSpec {
    name: "git_clone",
    description: "Clone a repository from an allowlisted host.",
    requires_approval: false,
    writes_world: false,
    schema_json: FETCH_SCHEMA,
};

/// 一个从不运行的工具；被测的只有它前面的闸门。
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

/// 一个注册表，持有两个声明能力的工具外加 `echo`，以及对三者都很宽松的 ACL。
/// 给出宽松的 ACL。ACL 故意不是被测对象：能力拒绝不应需要
/// ACL 去拒绝任何东西。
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

/// 第二个 echo spec，因为 `common::ECHO_SPEC` 没有作为值得在此取别名的静态名导出：
/// 测试只需要一个不声明任何能力的工具。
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

/// 一个拥有宽裕预算、装有夹具工具并带给定能力授予的运行时。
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

/// 不声明能力的工具完全不受闸门影响：在没有东西声明能力的
/// 时候闸门是惰性的，这正是让既有调用路径保持不变的原因。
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

/// 授予覆盖所声明的能力：调用继续，且该请求仍被审计为
/// 已授予。只记录拒绝的审计日志会让一项已授予的能力
/// 事后无法自证。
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

/// 默认授予即拒绝：声明了宿主层从未允许的宿主的工具被
/// 拒绝，拒绝携带封闭错误码，审计与 trace 都记录它。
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

    // 常规 trace 也记录这次拒绝，session 与 tool 相同：两条记录
    // 由同一次调用写出，因此任何一条都无法被单独跳过。
    let denied: Vec<_> = runtime
        .trace()
        .iter()
        .filter(|event| event.kind == TraceKind::ToolDenied)
        .collect();
    assert_eq!(denied.len(), 1, "exactly one refusal trace entry");
    assert!(denied[0].detail.contains("session=cap-3 tool=fetch_url"));
    assert!(denied[0].detail.contains("code=acl_denied"));
}

/// 一道变异防线：若删掉审计追加，或根本不查询审计日志，该
/// 测试会在记录数上失败，尽管工具闸门本身仍在拒绝。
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

    // 两个请求，各两项能力，只有文件系统那项未获授予。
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

/// 部分授予的声明会拒绝整次调用，且理由点名第一个
/// 未授予的能力，而不是含混的“不允许”。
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

    // 两项能力都经过裁决、都被记录，包括本来会被
    // 授予的那项：日志描述被索要了什么，而不只是什么失败了。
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

/// 声明不是权限：同一份声明在覆盖它的授予下被接纳，
/// 在不覆盖它的授予下被拒绝。没有缓存，也没有“曾被允许过一次”——闸门
/// 每次调用都重新裁决，这就是更窄的授予意味着更窄的工具的原因。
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

    // 同一份声明，更窄的宿主授予。
    let mut narrow = runtime(grant_allowing("gitlab.example.com"));
    narrow
        .declare_capabilities(FETCH_SPEC.name, declared_network(&["api.github.com"]))
        .expect("fetch_url is registered");
    narrow.open_session(id.clone(), tick(0)).expect("opens");
    let outcome = narrow.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(15));
    let (code, reason) = refusal_reason(&outcome);
    assert_eq!(code, DenyCode::AclDenied);
    assert!(reason.contains("code=network_not_allowlisted"), "{reason}");

    // 带全部拒绝授予的运行时同样拒绝这份声明。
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

/// 一个工具的声明不会泄漏进另一个工具，即使第二个工具索要
/// 同一宿主：声明以工具名为键。
#[test]
fn one_tools_declaration_does_not_cover_another() {
    let mut runtime = runtime(grant_allowing("api.github.com"));
    runtime
        .declare_capabilities(FETCH_SPEC.name, declared_network(&["api.github.com"]))
        .expect("fetch_url is registered");

    let id = session("cap-7");
    runtime.open_session(id.clone(), tick(0)).expect("opens");

    // git_clone 什么都没声明，因此被接纳——什么都不声明是最便宜的选择，
    // 并且不得向任一方向传染。
    let outcome = runtime.call_tool(&id, ToolRequest::new("git_clone", FETCH_INPUT), tick(16));
    assert!(outcome.was_permitted(), "{outcome:?}");
    assert!(runtime.capability_audit().is_empty());

    // fetch_url 仍按其自己的声明被裁决。
    let outcome = runtime.call_tool(&id, ToolRequest::new("fetch_url", FETCH_INPUT), tick(17));
    assert!(outcome.was_permitted(), "{outcome:?}");
    assert_eq!(runtime.capability_audit().len(), 1);
}

/// 为未注册的工具声明能力是错误，而不是被静默
/// 保存的声明：为不存在的工具写声明会是一份潜伏的权限。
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

/// 审计日志是摘要输入：哈希随每条追加记录变化，且对相同
/// 记录稳定，因此运维可以发布 `capability_audit_hash` 并让它有意义。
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

    // 记录不携带路径成分：只有 host 与 port 进入能力标签，
    // 因此 URL 的查询串无法泄漏进审计日志。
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

/// 不同的能力标签彼此不同：文件系统 scope 与网络 host 在
/// 审计日志中永不碰撞，因此读者可以分别计数。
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

/// 授予只会被交集收窄：与更宽的授予求交不会新增规则。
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

    // 而一个缺少窄授予所需一切的宽授予，什么也得不到。
    let nothing = CapabilityGrant::deny_all().intersect(&narrow);
    assert!(nothing.network().is_empty());
    assert!(nothing.filesystem_scopes().is_empty());
    assert!(!nothing.allows_process());
}

/// 空网络策略默认拒绝，而这个默认正是新鲜授予所用的。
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

/// 悬空的能力错误仍会从公开构造函数中冒出，因此调用者无法在
/// 毫无察觉的情况下构造空或超大的声明。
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
