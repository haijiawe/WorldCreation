//! 工具能力声明、授权以及能力审计日志（CAP-094 / CAP-095）。
//!
//! 这里有两个要点。第一，工具在能够使用某项能力之前，必须先**声明**它需要什么：
//! [`CapabilitySet`] 就是这份声明，以数据写成，在构造时校验。第二，运行时持有一份
//! 独立的 [`CapabilityGrant`]，声明只有被授权（最终由操作者）实际允许的部分才算满足。
//! 工具的*行为*从不被考虑，只考虑声明本身。
//!
//! # 只会收窄
//!
//! 授权就是上限。[`CapabilityGrant::permits`] 回答的是「这个上限是否包含该声明」，
//! 本模块中没有任何东西能让声明*抬高*上限：[`CapabilityGrant::intersect`] 只保留两份
//! 授权本已允许的部分，所以收窄两次与收窄到更紧的那一份效果相同。注册在同一个
//! [`crate::plugin::PluginRegistry`] 中的两个插件，各自的声明都对照同一份共享授权校验；
//! 一个插件的声明无法拓宽另一个插件的声明，两者也都无法拓宽这份授权。
//!
//! # 每个请求都有记录
//!
//! [`CapabilityRegistry::adjudicate`] 会把一份声明转换成每个具体请求对应一个
//! [`CapabilityOutcome`]（每个 host 一个、每个文件系统作用域一个、process 一个）。运行时把
//! **全部**结果——无论授予还是拒绝——都推入 [`CapabilityAuditLog`]，于是「工具被允许」和
//! 「工具被拒绝」都会留档。日志是有界的：超过 [`MAX_CAPABILITY_AUDIT_EVENTS`] 后最旧的事件
//! 会被丢弃，因此工具无法通过反复请求耗尽内存，而 [`CapabilityAuditLog::hash`] 对留存的内容
//! 做摘要。
//!
//! 这里刻意*不*使用 [`crate::trace::TraceLog`]：一条 trace 事件有固定的 512 字节
//! detail 和七种 kind，而能力审计需要一些字段（哪个 host、哪个插件、哪个 code），
//! trace detail 只能以散文形式承载。两者在运行时汇合：同一次拒绝，运行时*既*写一条
//! `ToolDenied` trace 事件，*也*写这些结构化事件。两种摘要都使用本 crate 自己的 BLAKE3，
//! 因此谁也没有另造一套哈希。

use core::fmt;
use std::collections::BTreeSet;

use serde::Serialize;
use world_domain::Tick;

use crate::hash::hash;
use crate::network::{NetworkPolicy, NetworkRuleError, validate_host};

/// 一个工具最多可以声明多少种能力。
pub const MAX_CAPABILITIES_PER_TOOL: usize = 8;

/// 一个网络能力最多可以列出多少个 host。
pub const MAX_CAPABILITY_HOSTS: usize = 8;

/// 日志在丢弃最旧事件之前保留多少条审计事件。
pub const MAX_CAPABILITY_AUDIT_EVENTS: usize = 1024;

/// [`encode_capability_audit`] 的域分隔符，确保审计摘要不会与本 crate 产生的
/// 任何其他摘要发生碰撞。
pub const CAPABILITY_AUDIT_TAG: &[u8] = b"wc.agent-runtime.capability-audit.v1";

/// 某个能力所触及的文件系统部分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FsScope {
    /// agent 自己的暂存目录。写入都限制在其中。
    Scratch,
    /// 对随附资源的只读访问。
    AssetRead,
}

impl FsScope {
    /// 所有作用域，按声明顺序排列。
    pub const ALL: [Self; 2] = [Self::Scratch, Self::AssetRead];

    /// 在审计文本和清单中使用的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scratch => "scratch",
            Self::AssetRead => "asset_read",
        }
    }

    /// 解析作用域名称。只接受 `scratch` 或 `asset_read`；不接受别名。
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

/// 工具声明的一项能力。
///
/// 各个变体是工具可以触及的*类别*，刻意保持粗粒度：不存在「任意网络」，
/// 也没有路径——文件系统能力命名的是宿主定义的作用域，而不是工具自选的目录。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// 仅对指定 host 的出站网络访问。不含 scheme 和端口：二者由授权中的
    /// [`NetworkPolicy`] 逐请求决定。
    Network {
        /// 主机名，按 [`crate::network`] 的规则校验。已排序并去重。
        hosts: Vec<String>,
    },
    /// 文件系统访问，限定在一个 [`FsScope`] 内。
    Filesystem {
        /// 所触及的作用域。
        scope: FsScope,
    },
    /// 启动子进程。
    Process,
}

impl Capability {
    /// 粗粒度的类别名（`network`、`filesystem`、`process`），用作清单的
    /// `capability` 字段以及每个审计标签的前缀。
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Network { .. } => "network",
            Self::Filesystem { .. } => "filesystem",
            Self::Process => "process",
        }
    }

    /// 把该能力作为一个整体看待时的审计标签。对网络能力会列出各 host；
    /// 注册表会将其展开为每个 host 一个标签，因为 host 才是决策的单位。
    #[must_use]
    pub fn audit_name(&self) -> String {
        match self {
            Self::Network { hosts } => format!("network:{}", hosts.join(",")),
            Self::Filesystem { scope } => format!("filesystem:{}", scope.as_str()),
            Self::Process => "process".to_owned(),
        }
    }

    /// 该能力所蕴含的具体请求：每个 host 一个、每个作用域一个，或 process 一个。
    /// 受 [`MAX_CAPABILITY_HOSTS`] 约束。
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

/// 一项具体的权限：既是向授权询问的单位，也是审计记录的单位。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapabilityRequest {
    /// 一个具名 host。
    Host(String),
    /// 一个文件系统作用域。
    Scope(FsScope),
    /// 子进程。
    Process,
}

impl CapabilityRequest {
    /// 审计标签：`network:api.github.com`、`filesystem:scratch`、`process`。
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Host(host) => format!("network:{host}"),
            Self::Scope(scope) => format!("filesystem:{}", scope.as_str()),
            Self::Process => "process".to_owned(),
        }
    }

    /// 粗粒度的类别名，与 [`Capability::kind`] 一致。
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

/// [`CapabilitySet`] 被拒绝的原因。封闭且稳定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapabilityError {
    /// 条目数超过 [`MAX_CAPABILITIES_PER_TOOL`]。
    TooManyCapabilities,
    /// 一个没有任何 host 的网络能力：它不会授予任何东西，而一份什么都不授予的声明
    /// 是错误，而非无操作。
    EmptyNetworkCapability,
    /// 单个网络能力中的 host 数超过 [`MAX_CAPABILITY_HOSTS`]。
    TooManyHosts,
    /// 被 [`crate::network`] 拒绝的 host：IP 字面量、本地名称、通配符、
    /// 非 ASCII 名称、过长名称或格式错误的名称。
    InvalidHost,
    /// 出现两次相同的能力类别（或相同的文件系统作用域）。
    DuplicateCapability,
}

impl CapabilityError {
    /// 所有变体，按声明顺序排列。
    pub const ALL: [Self; 5] = [
        Self::TooManyCapabilities,
        Self::EmptyNetworkCapability,
        Self::TooManyHosts,
        Self::InvalidHost,
        Self::DuplicateCapability,
    ];

    /// 在审计文本中使用的稳定小写名称。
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

/// 工具声明的能力集合，在构造时完成校验与规范化。
///
/// 唯一的构造函数是 [`Self::try_new`]（以及调用它的三个辅助函数），因此拿到手的
/// `CapabilitySet` 内部始终自洽：host 合法、有序且去重，每种类别至多出现一次。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilitySet {
    entries: Vec<Capability>,
}

impl CapabilitySet {
    /// 一份空声明：除每个工具本就拥有的能力外，该工具不需要任何额外能力。
    #[must_use]
    pub const fn none() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// 校验并规范化一组能力。
    ///
    /// # 错误
    ///
    /// - 超过 [`MAX_CAPABILITIES_PER_TOOL`] 时返回 [`CapabilityError::TooManyCapabilities`]；
    /// - 网络能力没有任何 host 时返回 [`CapabilityError::EmptyNetworkCapability`]；
    /// - 单个能力中的 host 数超过 [`MAX_CAPABILITY_HOSTS`] 时返回 [`CapabilityError::TooManyHosts`]；
    /// - 任一被 `network` 拒绝的 host（IP 字面量、本地名称、通配符、非 ASCII、过长、
    ///   格式错误）返回 [`CapabilityError::InvalidHost`]；
    /// - 同一能力被声明两次时返回 [`CapabilityError::DuplicateCapability`]：每个集合只能有一个
    ///   网络条目、一个 process 条目，以及每个文件系统*作用域*一个条目（两个作用域是
    ///   不同的能力，因此一个工具可以同时持有两者）。
    ///
    /// 单个网络能力内部重复的 *host* 不算错误：它们会被转为小写、排序并去重，
    /// 因为「需要 api.github.com 两次」和「需要它一次」是同一个请求，二者都不是提权。
    /// 转小写是规范化，不是授权：host 名不区分大小写，所以 `EXAMPLE.com` 与 `example.com`
    /// 是同一个 host。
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

    /// 一份需要对 `hosts` 进行网络访问的声明。
    ///
    /// # 错误
    ///
    /// 同 [`Self::try_new`]。
    pub fn network(hosts: Vec<String>) -> Result<Self, CapabilityError> {
        Self::try_new(vec![Capability::Network { hosts }])
    }

    /// 一份需要一个文件系统作用域的声明。
    ///
    /// # 错误
    ///
    /// 同 [`Self::try_new`]。
    pub fn filesystem(scope: FsScope) -> Result<Self, CapabilityError> {
        Self::try_new(vec![Capability::Filesystem { scope }])
    }

    /// 一份需要子进程的声明。
    ///
    /// # 错误
    ///
    /// 同 [`Self::try_new`]。
    pub fn process() -> Result<Self, CapabilityError> {
        Self::try_new(vec![Capability::Process])
    }

    /// 本声明加上 `other`。
    ///
    /// # 错误
    ///
    /// 若两者声明了同一类别则返回 [`CapabilityError::DuplicateCapability`]；两个网络能力的
    /// 合并*不会*被静默归并，因为调用方本应只声明一个。
    pub fn union(mut self, other: Self) -> Result<Self, CapabilityError> {
        self.entries.extend(other.entries);
        Self::try_new(self.entries)
    }

    /// 这些能力，已排序。
    #[must_use]
    pub fn entries(&self) -> &[Capability] {
        &self.entries
    }

    /// 声明了多少项能力。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 是否没有声明任何能力。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 本声明所蕴含的所有具体请求，按确定性顺序排列。
    #[must_use]
    pub fn requests(&self) -> Vec<CapabilityRequest> {
        let mut requests: Vec<CapabilityRequest> =
            self.entries.iter().flat_map(Capability::requests).collect();
        requests.sort_unstable();
        requests
    }

    /// 本声明是否涵盖 `other` 所要求的每一个请求。用于隔离检查：
    /// 两个声明了不同集合的插件涵盖不同的请求，彼此都不涵盖对方。
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        let mine = self.requests();
        other
            .requests()
            .iter()
            .all(|request| mine.contains(request))
    }

    /// 本声明是否被 `grant` 完全满足。
    #[must_use]
    pub fn is_covered_by(&self, grant: &CapabilityGrant) -> bool {
        grant.permits(self).is_ok()
    }
}

/// 宿主交给运行时的东西：每一份声明都以它为上限来衡量。
///
/// 默认全部拒绝（[`Self::deny_all`]）：没有网络规则、没有文件系统作用域、没有
/// process。不存在从「允许一切」出发的构造函数——每一项许可都必须被逐一点名，
/// 一次一条规则、一个作用域或一个开关。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityGrant {
    network: NetworkPolicy,
    filesystem: BTreeSet<FsScope>,
    process: bool,
}

impl CapabilityGrant {
    /// 一份不许可任何东西的授权。
    #[must_use]
    pub const fn deny_all() -> Self {
        Self {
            network: NetworkPolicy::deny(),
            filesystem: BTreeSet::new(),
            process: false,
        }
    }

    /// 恰好许可 `policy` 中的网络规则。
    #[must_use]
    pub fn with_network_policy(mut self, policy: NetworkPolicy) -> Self {
        self.network = policy;
        self
    }

    /// 添加一条网络白名单规则。
    ///
    /// # 错误
    ///
    /// 同 [`NetworkPolicy::with_rule`]：规则无法解析、重复，或规则过多。
    pub fn allow_host(mut self, rule: &str) -> Result<Self, NetworkRuleError> {
        self.network = self.network.with_rule(rule)?;
        Ok(self)
    }

    /// 许可一个文件系统作用域。
    #[must_use]
    pub fn allow_scope(mut self, scope: FsScope) -> Self {
        self.filesystem.insert(scope);
        self
    }

    /// 许可子进程。
    #[must_use]
    pub const fn allow_process(mut self) -> Self {
        self.process = true;
        self
    }

    /// 授权中的网络部分。
    #[must_use]
    pub fn network(&self) -> &NetworkPolicy {
        &self.network
    }

    /// 授权所许可的文件系统作用域。
    #[must_use]
    pub fn filesystem_scopes(&self) -> &BTreeSet<FsScope> {
        &self.filesystem
    }

    /// 该授权是否许可子进程。
    #[must_use]
    pub const fn allows_process(&self) -> bool {
        self.process
    }

    /// 裁决一个具体请求。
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

    /// 校验整份声明：当每个请求都被授予时返回 `Ok(())`，否则返回第一处拒绝及其标签。
    ///
    /// # 错误
    ///
    /// 按声明的确定性顺序，返回授权拒绝的第一个 `(label, verdict)`。
    pub fn permits(&self, capabilities: &CapabilitySet) -> Result<(), (String, CapabilityVerdict)> {
        for request in capabilities.requests() {
            let verdict = self.evaluate(&request);
            if !verdict.is_granted() {
                return Err((request.label(), verdict));
            }
        }
        Ok(())
    }

    /// 本授权收窄为 `other` 也许可的部分。
    ///
    /// 结果只有在**两个**输入都许可时才许可某请求，因此 `a.intersect(&b)` 绝不会比 `a` 或 `b`
    /// 更宽。收窄在所许可的范围上是幂等且可交换的；规则列表保持 `self` 的顺序。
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

/// 某个能力请求被拒绝的原因。封闭且稳定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapabilityDenyCode {
    /// 该 host 不在授权的网络白名单上。
    NetworkNotAllowlisted,
    /// 该文件系统作用域不在授权中。
    FilesystemNotGranted,
    /// 进程执行不在授权中。
    ProcessNotGranted,
}

impl CapabilityDenyCode {
    /// 所有变体，按声明顺序排列。
    pub const ALL: [Self; 3] = [
        Self::NetworkNotAllowlisted,
        Self::FilesystemNotGranted,
        Self::ProcessNotGranted,
    ];

    /// 在审计文本中使用的稳定小写名称。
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

/// 对一个能力请求的答复。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityVerdict {
    /// 授权包含该请求。
    Granted,
    /// 授权不包含该请求。
    Denied {
        /// 缺少的是授权的哪一部分。
        code: CapabilityDenyCode,
        /// 一段可安全放入 trace detail 的简短说明。
        reason: String,
    },
}

impl CapabilityVerdict {
    /// 一个授予的裁决。
    #[must_use]
    pub const fn granted() -> Self {
        Self::Granted
    }

    /// 一个拒绝的裁决。
    #[must_use]
    pub fn denied(code: CapabilityDenyCode, reason: impl Into<String>) -> Self {
        Self::Denied {
            code,
            reason: reason.into(),
        }
    }

    /// 该请求是否被授予。
    #[must_use]
    pub const fn is_granted(&self) -> bool {
        matches!(self, Self::Granted)
    }

    /// 被拒绝时的拒绝代码。
    #[must_use]
    pub fn code(&self) -> Option<CapabilityDenyCode> {
        match self {
            Self::Granted => None,
            Self::Denied { code, .. } => Some(*code),
        }
    }

    /// 被拒绝时的拒绝原因。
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

/// 一个请求及其裁决：审计日志记录的单位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityOutcome {
    label: String,
    verdict: CapabilityVerdict,
}

impl CapabilityOutcome {
    /// 该请求的审计标签。
    #[must_use]
    pub fn capability(&self) -> &str {
        &self.label
    }

    /// 该请求的裁决。
    #[must_use]
    pub fn verdict(&self) -> &CapabilityVerdict {
        &self.verdict
    }
}

/// 工具的声明集合，对照同一份授权保存。
///
/// 注册与声明相互分离，这样运行时可以拒绝*注册*一个其声明无法被授权满足的工具，
/// 而不是等到调用时才暴露问题。调用时仍会重新裁决：工具的每次运行都会校验声明，
/// 而不只是在声明时校验。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityRegistry {
    grant: CapabilityGrant,
    declared: std::collections::BTreeMap<String, CapabilitySet>,
}

impl CapabilityRegistry {
    /// 基于 `grant` 的注册表。此时尚未声明任何东西。
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            grant,
            declared: std::collections::BTreeMap::new(),
        }
    }

    /// 衡量每份声明所对照的授权。
    #[must_use]
    pub fn grant(&self) -> &CapabilityGrant {
        &self.grant
    }

    /// 替换授权。现有声明**不会**在此处重新校验；注册表会在下一次裁决时将它们
    /// 报告为被拒绝，这正是「上限」的意义所在。
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.grant = grant;
    }

    /// 记录 `tool` 声明了 `capabilities`。
    ///
    /// 即使某份声明无法被当前授权满足，也仍会被记录：工具想要比它拥有的更多并不算错误，
    /// 而拒绝记录反而会让该请求从审计中消失。授权不允许的部分会在每次裁决时被拒绝，
    /// 并记录下来。
    pub fn declare(&mut self, tool: &str, capabilities: CapabilitySet) {
        self.declared.insert(tool.to_owned(), capabilities);
    }

    /// 为 `tool` 记录的声明。
    #[must_use]
    pub fn declared(&self, tool: &str) -> Option<&CapabilitySet> {
        self.declared.get(tool)
    }

    /// 有多少个工具声明了能力。
    #[must_use]
    pub fn len(&self) -> usize {
        self.declared.len()
    }

    /// 是否没有任何工具声明过内容。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.declared.is_empty()
    }

    /// `tool` 所蕴含的每个请求及其裁决。当 `tool` 什么都没声明时为空，
    /// 这也是唯一不产生任何审计的情形。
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

/// 某个被审计的请求是否被授予。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityAuditVerdict {
    /// 该请求被授予。
    Granted,
    /// 该请求被拒绝。
    Denied,
}

impl CapabilityAuditVerdict {
    /// 记录中保存的稳定小写名称。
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

/// 一次被审计的能力请求：谁发起、为了什么、结果如何。
///
/// 可用 `serde` 序列化，也可用 [`encode_capability_audit`] 编码以进行哈希。
/// `tick` 是原始 tick 数字，因此该记录不依赖某个世界类型具备特定的 serde 形态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapabilityAuditEvent {
    /// 在单个日志内单调递增，从 1 开始。
    pub sequence: u64,
    /// 发起请求时的世界 tick。
    pub tick: u64,
    /// 发起请求的 session id 文本。
    pub session: String,
    /// 工具名称。
    pub tool: String,
    /// 请求标签：`network:host`、`filesystem:scope` 或 `process`。
    pub capability: String,
    /// 授予或拒绝。
    pub verdict: CapabilityAuditVerdict,
    /// 一个封闭的 code：授予时为 `granted`，拒绝时为对应的 [`CapabilityDenyCode`] 名称。
    pub code: &'static str,
}

impl CapabilityAuditEvent {
    /// 授予请求时使用的 code。
    pub const GRANTED_CODE: &str = "granted";

    /// 该记录是否是一次拒绝。
    #[must_use]
    pub const fn is_denied(&self) -> bool {
        matches!(self.verdict, CapabilityAuditVerdict::Denied)
    }

    /// 稳定的单行 JSON 形式，供宿主稍后写日志文件使用。
    ///
    /// # Panic 情形
    ///
    /// 实际上绝不会 panic：每个字段都是 `String`、`u64` 或 `&'static str`，
    /// `serde_json` 总能编码它们。这里的 `expect` 之所以存在，是因为这种形态的序列化不会失败，
    /// 而返回 `Result` 只会把一个不可能发生的错误推给每个调用方。
    #[must_use]
    pub fn to_json_line(&self) -> String {
        serde_json::to_string(self).expect("audit event is always serialisable")
    }
}

/// 一个有界的能力请求日志。
///
/// 一旦持有 [`MAX_CAPABILITY_AUDIT_EVENTS`] 条事件，最旧的事件就会被丢弃，因此日志不会
/// 无限增长。丢弃对调用方是静默的，但会体现为非零的 [`Self::dropped`] 计数，
/// 从而能区分「日志本来就短」和「日志丢过条目」。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityAuditLog {
    events: Vec<CapabilityAuditEvent>,
    next_sequence: u64,
    dropped: u64,
}

impl CapabilityAuditLog {
    /// 一份空日志。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            events: Vec::new(),
            next_sequence: 1,
            dropped: 0,
        }
    }

    /// 追加一个请求。返回其序列号。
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

    /// 留存的事件，最旧的在前。
    #[must_use]
    pub fn events(&self) -> &[CapabilityAuditEvent] {
        &self.events
    }

    /// 留存了多少条事件。
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// 日志是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// 因日志已满而丢弃了多少条事件。
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// 最近的一条事件。
    #[must_use]
    pub fn last(&self) -> Option<&CapabilityAuditEvent> {
        self.events.last()
    }

    /// 留存的事件中有多少条是拒绝。
    #[must_use]
    pub fn count_denied(&self) -> usize {
        self.events.iter().filter(|event| event.is_denied()).count()
    }

    /// 留存的事件中有多少条标明了 `capability`。
    #[must_use]
    pub fn count_of(&self, capability: &str) -> usize {
        self.events
            .iter()
            .filter(|event| event.capability == capability)
            .count()
    }

    /// 留存事件的摘要。任一字段变化时随之改变。
    #[must_use]
    pub fn hash(&self) -> [u8; 32] {
        capability_audit_hash(&self.events)
    }
}

/// 以规范方式编码审计事件以供哈希使用。
///
/// 编码为：先写入 tag，再把事件数量写成 8 字节大端整数，随后对每条事件依次写入 sequence、
/// tick，以及每个字符串（各带 4 字节大端长度前缀）。长度前缀使编码成为单射，
/// 因此两份不同的日志不可能共享同一段字节串。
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

/// [`encode_capability_audit`] 的 BLAKE3 摘要。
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
        // 幂等，且绝不比任一输入更宽。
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
        // 对封闭集合的一道守卫：若新增了某个 code 却没有能产生它的形态，
        // 这个测试就是提醒。它也让 `NetworkDenyCode` 在模块拆分后保持一致。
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
