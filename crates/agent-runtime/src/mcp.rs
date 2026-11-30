//! MCP 服务器作为能力声明（CAP-103，策略侧）。
//!
//! 本模块是 MCP 客户端的**策略**部分。它决定一个服务器*是否*可以注册、其某个工具*是否*可以被调用；它从不启动进程、从不接触管道，也从不等待任何东西。IO 部分位于 [`mcp_client`]，本 crate 仅依赖它提供的抽象类型 `ServerSpec` / `McpDispatch`。正是这种拆分让 `agent-runtime` 得以保持 `io_free: true`：边界规则是对本 crate 自身源码做文本扫描，而这里没有任何东西提及进程、套接字或文件。
//!
//! # 注册是一项声明，而声明可以被拒绝
//!
//! 注册服务器时，会从它的 spec 推导出服务器*必然*需要的能力：
//!
//! - 始终包含 [`Capability::Process`] —— 客户端会派生一个子进程，所以服务器按定义就是一项进程请求；
//! - 当 spec 允许任何主机时，包含 [`Capability::Network`]，其中列出 `spec.allowed_hosts()`；
//! - 当 spec 允许任何目录时，包含 [`Capability::Filesystem`] 与 [`FsScope::Scratch`]。
//!
//! 这些请求会经由 [`CapabilityRegistry::adjudicate`] 对照注册表拥有的 [`CapabilityGrant`] 来衡量，方式与插件清单完全一致。想要超出授权范围的东西的服务器会被拒绝，并返回**现有的** [`ManifestErrorCode::PermissionNotGranted`] 代码，且不会留下任何痕迹：服务器映射只在判定完成之后才写入，因此不存在能让调用泄漏进去的半成品注册。
//!
//! # 每道门禁都会留下审计
//!
//! 注册以及每一次 `tools/call` 门禁都会向一个有界的 [`CapabilityAuditLog`] 追加 [`CapabilityAuditEvent`]，因此拒绝在事后可见，而不只是一个返回的错误。审计的 `tool` 字段在注册时为 `mcp:<server id>`、在调用时为 `mcp:<server id>/<tool>`，正是这一点让一份日志能同时覆盖插件与 MCP 服务器，而无需引入第二套词汇。
//!
//! # 门禁无法被绕过
//!
//! [`McpServerRegistry::authorize_tools_call`] 返回一个 [`McpCallPermit`]，而把调用交给已建立服务的连接的唯一途径就是 [`McpCallPermit::dispatch`]。因此想发起 dispatch 的调用方必须持有一个许可，而许可只能来自一次被允许且经过审计的门禁。[`McpServerRegistry::call_tool`] 则是把这一切合成一步。
//!
//! # 本模块不做什么
//!
//! 它不监管正在运行的服务器（存活、重启、健康探测），不拥有子进程，也不重新校验实况服务器的行为。那些都是客户端的职责；本模块只决定谁可以启动服务器、谁可以与它对话。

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

/// 一个注册表最多可容纳多少个 MCP 服务器。
pub const MAX_MCP_SERVERS: usize = 16;

/// 可接受的最长服务器 id。
pub const MAX_MCP_SERVER_ID_BYTES: usize = 64;

/// 可接受的最长工具名。
///
/// 从客户端再导出而非重复声明，这样客户端的帧格式与策略就不会对什么才算合法工具名产生分歧。
pub const MAX_MCP_TOOL_NAME_BYTES: usize = MAX_TOOL_NAME_BYTES;

/// MCP 审计记录的 `tool` 前缀。
const AUDIT_PREFIX: &str = "mcp:";

/// `id` 是否为可接受的服务器 id：长度为 1..=[`MAX_MCP_SERVER_ID_BYTES`] 字节的 ASCII 小写字母、数字、`_` 和 `-`，且不以数字或 `-` 开头。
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

/// `tool` 是否为可接受的工具名：非空，且长度至多 [`MAX_MCP_TOOL_NAME_BYTES`] 字节。
#[must_use]
fn is_valid_tool_name(tool: &str) -> bool {
    !tool.is_empty() && tool.len() <= MAX_MCP_TOOL_NAME_BYTES
}

/// 服务器必然需要的能力，由其自身的 spec 推导而来。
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

/// 一个已注册的 MCP 服务器：它的 id、启动 spec，以及它声明的能力。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpRegistration {
    id: String,
    spec: ServerSpec,
    capabilities: CapabilitySet,
}

impl McpRegistration {
    /// 注册表用它来标识该服务器的 id。
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// 客户端将使用的启动 spec。
    #[must_use]
    pub fn spec(&self) -> &ServerSpec {
        &self.spec
    }

    /// 该服务器在注册时声明的能力。
    #[must_use]
    pub fn capabilities(&self) -> &CapabilitySet {
        &self.capabilities
    }
}

/// 通过了门禁之后，某个服务器的一次 `tools/call`。
///
/// 持有一个许可，就是门禁已运行并被记录的证明。获取许可的唯一途径是 [`McpServerRegistry::authorize_tools_call`]，而许可唯一能做的事就是 [`Self::dispatch`] —— 因此一次调用不通过能力检查就无法到达实况服务器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpCallPermit {
    server: String,
    tool: String,
}

impl McpCallPermit {
    /// 该调用获得授权的服务器。
    #[must_use]
    pub fn server(&self) -> &str {
        &self.server
    }

    /// 该调用获得授权的工具。
    #[must_use]
    pub fn tool(&self) -> &str {
        &self.tool
    }

    /// 通过活动连接发送该调用。
    ///
    /// # 错误
    ///
    /// 返回连接返回的任何错误：一个 wire 代码、一次超时，或一个已死的进程。
    pub fn dispatch(
        self,
        dispatch: &mut dyn McpDispatch,
        arguments: Value,
    ) -> Result<ToolCallResult, McpError> {
        let call = McpToolCall::new(self.tool, arguments);
        dispatch.dispatch_tool_call(&call)
    }
}

/// 一次 `tools/call` 未能产生结果的原因。
#[derive(Debug)]
pub enum McpCallError {
    /// 能力门禁拒绝了该调用；未发送任何内容。
    Refused(ManifestError),
    /// 门禁放行了该调用，但连接失败。
    Dispatch(McpError),
}

impl McpCallError {
    /// 该调用是否在到达服务器之前就被拒绝。
    #[must_use]
    pub const fn is_refused(&self) -> bool {
        matches!(self, Self::Refused(_))
    }

    /// 拒绝信息（如果存在）。
    #[must_use]
    pub const fn refusal(&self) -> Option<&ManifestError> {
        match self {
            Self::Refused(error) => Some(error),
            Self::Dispatch(_) => None,
        }
    }

    /// 客户端故障（当门禁放行了该调用时）。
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

/// 本运行时可以启动并与之通信的 MCP 服务器。
///
/// 注册表不拥有任何进程，也不拥有任何连接。它持有声明、对照一份授权做出判定，并写入审计日志；IO 则归客户端所有。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerRegistry {
    capabilities: CapabilityRegistry,
    servers: BTreeMap<String, McpRegistration>,
    audit: CapabilityAuditLog,
}

impl McpServerRegistry {
    /// 基于 `grant` 的注册表，未注册任何服务器，审计日志为空。
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            capabilities: CapabilityRegistry::new(grant),
            servers: BTreeMap::new(),
            audit: CapabilityAuditLog::new(),
        }
    }

    /// 注册与调用所对照衡量的那份授权。
    #[must_use]
    pub fn grant(&self) -> &CapabilityGrant {
        self.capabilities.grant()
    }

    /// 替换授权，通常是为了收窄它。
    ///
    /// 已有注册会被保留，且在此处**不会**重新检查：下一次 [`Self::authorize_tools_call`] 会对照新授权重新裁定，并拒绝那些不再被允许的请求，同时记录这次拒绝。因此收窄在门禁处立即生效，而这正是关键的性质。
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.capabilities.set_grant(grant);
    }

    /// 记录每一次注册与每一次门禁的审计日志。
    #[must_use]
    pub fn audit(&self) -> &CapabilityAuditLog {
        &self.audit
    }

    /// 将 `spec` 注册为 `id`。
    ///
    /// 声明由 `spec` 推导而来，并对照授权进行衡量。除非整份声明都被允许，否则不会写入任何内容，因此一次拒绝绝不会留下半成品注册。
    ///
    /// # 错误
    ///
    /// 当授权不允许服务器所必然需要的东西时，返回 [`ManifestErrorCode::PermissionNotGranted`]（明细中带有被拒的标签与拒绝代码）；其他拒绝则复用现有的清单错误码：id 非法（[`ManifestErrorCode::InvalidId`]）、spec 未通过自身的校验（[`ManifestErrorCode::Malformed`]，明细中带有 spec 代码）、id 重复（[`ManifestErrorCode::DuplicatePluginId`]）以及注册表已满（[`ManifestErrorCode::TooLarge`]）。
    ///
    /// 代码词汇表是封闭且只追加的，因此 MCP 的拒绝会复用插件清单已经发布的代码，而不是另造一套。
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

        // 在一个探针注册表中进行裁定，这样拒绝就不会在权威注册表中留下声明：
        // 两者的授权完全相同，因此裁定结果也完全相同。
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

    /// `id` 的注册信息（如果存在）。
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&McpRegistration> {
        self.servers.get(id)
    }

    /// `id` 是否已注册。
    #[must_use]
    pub fn is_registered(&self, id: &str) -> bool {
        self.servers.contains_key(id)
    }

    /// 已注册的服务器数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.servers.len()
    }

    /// 是否没有注册任何服务器。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    /// 所有已注册的 id，按排序顺序。
    #[must_use]
    pub fn ids(&self) -> Vec<&str> {
        self.servers.keys().map(String::as_str).collect()
    }

    /// `id` 在注册时声明的能力。
    #[must_use]
    pub fn capabilities_of(&self, id: &str) -> Option<&CapabilitySet> {
        self.servers.get(id).map(McpRegistration::capabilities)
    }

    /// 位于一次 `tools/call` 之前的门禁。
    ///
    /// 对照*当前*的授权重新裁定服务器的声明，为每个请求追加一条审计事件，然后才交回一个许可。因此即使服务器是在更宽的授权下注册的，收窄后的授权也会拒绝下一次调用。
    ///
    /// # 错误
    ///
    /// 当任何请求被拒绝时返回 [`ManifestErrorCode::PermissionNotGranted`]（明细中带有被拒的标签与拒绝代码）；当服务器未注册时返回 [`ManifestErrorCode::MissingField`]；当工具名为空或过长时返回 [`ManifestErrorCode::InvalidName`]。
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
            // 通过 `register` 无法到达这里，因为它至少会声明 `process`。拒绝
            // 而不是 panic，能让一个损坏的注册表表现为一次被拒的调用，而不是崩溃。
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

    /// 对一次 `tools/call` 施加门禁并发送它。
    ///
    /// # 错误
    ///
    /// 门禁拒绝时返回 [`McpCallError::Refused`]（未发送任何内容）；
    /// 门禁放行但连接失败时返回 [`McpCallError::Dispatch`]。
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

    /// 一个自身合法的 spec：绝对可执行路径、绝对工作目录、一个允许的目录。
    fn fake_spec() -> ServerSpec {
        ServerSpec::new(fake_executable(), fixture_root())
    }

    /// 一份只允许某个进程及其自身 scratch 目录、别的什么都不允许的授权。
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
        // 目录已被授予，因此缺失的正是 *进程* 权限：
        // 拒绝总是点名授权所拒绝的第一个能力，而该集合是有序的。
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
