//! 网络能力策略：默认拒绝、主机白名单，且不允许 URL 通配符（CAP-094）。
//!
//! 本 crate 从不打开套接字（它是 `io_free` 的）；这里存在的只是宿主在把请求交给 HTTP
//! 客户端之前必须经过的*决策点*。本模块的意义不在抓取任何东西，而在于"这个请求能否离开
//! 进程？"恰好只有一个答案，由纯数据计算得出，并且除非运维为某个主机写了规则，答案就是
//! **拒绝**。
//!
//! # 决策的形态
//!
//! [`NetworkTarget`] 由 [`NetworkTarget::parse`] 从文本解析（纯函数、有界），或用
//! [`NetworkTarget::new`] 直接构造。[`NetworkPolicy::authorize`] 随后给出
//! [`NetworkVerdict`]：`Allowed`，或带封闭 [`NetworkDenyCode`] 的 `Denied`。这里没有
//! "默认放行"的开关，也无法拼出"任意主机"：空策略拒绝每一个请求，而规则只能指名一个
//! 主机（精确名，或由前导点引入的后缀）。
//!
//! # 规则永远不含 URL
//!
//! 一条规则是 `host`、`host:port`、`host:any`、`.suffix`、`.suffix:port` 或 `.suffix:any`。
//! 它不得包含 scheme（`://`）、路径（`/`、`?`、`#`）、userinfo（`@`）或通配符（`*`）；
//! 这些各自对应一个具体的 [`NetworkRuleError`]。`*.example.com` 会被拒绝：后缀写法是
//! `.example.com`，它看起来是有意为之，不会被误认成通配。请求的路径会随 [`NetworkTarget`]
//! 携带以便审计，但在匹配时**绝不会**被参考，因此"放行一个主机"不会悄悄变成"放行一个主机的
//! 所有路径"，反之亦然。仅路径不同的两个请求会得到相同裁决，这一点有测试覆盖。
//!
//! # 端口
//!
//! 请求的有效端口是它的显式端口，或 scheme 的默认端口（`http` 为 80，`https` 为 443）。不带
//! 端口的规则只放行请求的**默认**端口；它绝不放行显式的非默认端口。带 `:443` 的规则只放行
//! 443。`:any` 是唯一能退出端口锁定的方式，且必须显式写出。端口 0 以及大于 65535 的端口
//! 一律拒绝。
//!
//! # 每种恶意主机形态都有对应答案
//!
//! 下列每一种都是独立的代码，而非落到兜底分支：
//!
//! | 输入 | 代码 |
//! | --- | --- |
//! | `file:///etc/passwd`, `ftp://…`, `ws://…` | [`NetworkDenyCode::SchemeNotAllowed`] |
//! | `https://user@host/` | [`NetworkDenyCode::UserinfoPresent`] |
//! | `https://127.0.0.1/`, `https://[::1]/`, `0x7f.0.0.1`, `0177.0.0.1` | [`NetworkDenyCode::IpLiteralHost`] |
//! | `https://localhost/`, `https://intranet/`（单标签） | [`NetworkDenyCode::LocalHost`] |
//! | `https://exämple.com/` | [`NetworkDenyCode::NonAsciiHost`] |
//! | 超过 253 字节的主机名，或单个标签超过 63 | [`NetworkDenyCode::HostTooLong`] |
//! | 空主机名、`..`、首尾点或连字符、`_` | [`NetworkDenyCode::MalformedHost`] |
//! | 请求超过 [`MAX_REQUEST_BYTES`] | [`NetworkDenyCode::RequestTooLong`] |
//! | 端口为 0、超过 65535，或不是数字 | [`NetworkDenyCode::PortNotAllowed`] |
//! | 格式良好但没有任何规则指名的主机 | [`NetworkDenyCode::NotAllowlisted`] |
//!
//! # 已知盲区
//!
//! 该检查器是词法的，不是解析器：一个公有域名即使其 DNS 记录指向私有地址（重绑定攻击），也
//! 按名字来裁决，正如任何白名单都会如此。带尾点的绝对域名被拒绝而非归一化。非 ASCII 名字被
//! 拒绝而非转成 punycode。

use core::fmt;

/// 接受的主机名最大长度，以字节计（253 是文本形式下的 DNS 上限）。
pub const MAX_HOST_BYTES: usize = 253;

/// 主机名单个标签的最大长度，以字节计。
pub const MAX_LABEL_BYTES: usize = 63;

/// [`NetworkTarget::parse`] 会查看的请求文本最大长度，以字节计。
pub const MAX_REQUEST_BYTES: usize = 2048;

/// 单条白名单规则文本的最大长度，以字节计。
pub const MAX_RULE_BYTES: usize = 300;

/// 一个 [`NetworkPolicy`] 可容纳的规则数量上限。
pub const MAX_ALLOWLIST_RULES: usize = 64;

/// 请求的 scheme。这里只建模工具可能合理需要的两种 scheme；其余任何 scheme 都会被
/// [`NetworkTarget::parse`] 以 [`NetworkDenyCode::SchemeNotAllowed`] 拒绝。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetworkScheme {
    /// 明文 HTTP，默认端口 80。
    Http,
    /// TLS 加密的 HTTP，默认端口 443。
    Https,
}

impl NetworkScheme {
    /// 用于审计文本的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }

    /// 未显式指定端口的请求所使用的端口。
    #[must_use]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::Http => 80,
            Self::Https => 443,
        }
    }

    /// 解析 scheme 名称。只能是 `http` 或 `https`，按 ASCII 大小写不敏感。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text.eq_ignore_ascii_case("http") {
            Some(Self::Http)
        } else if text.eq_ignore_ascii_case("https") {
            Some(Self::Https)
        } else {
            None
        }
    }
}

impl fmt::Display for NetworkScheme {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Agent 想要发起的网络请求，精简为策略据以裁决的若干部分。
///
/// 路径仅为审计记录而保留。它从不与规则匹配：策略规则指名一个主机（可附带端口），而"哪条
/// 路径"属于本 crate 中并不存在的后续层才做的决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkTarget<'a> {
    /// 明文或 TLS。
    pub scheme: NetworkScheme,
    /// 将用于审计的主机文本。大小写不敏感；`parse` 保留其书写原样。
    pub host: &'a str,
    /// 显式端口；当适用 scheme 默认端口时为 `None`。
    pub port: Option<u16>,
    /// 路径（及 query/fragment）文本，仅为审计记录而携带。
    pub path: &'a str,
}

impl<'a> NetworkTarget<'a> {
    /// 由各部分构造一个 target。对来自不可信来源的文本，应优先使用 [`Self::parse`]：本构造
    /// 函数不做任何校验，而 [`NetworkPolicy::authorize`] 无论如何都会校验传入的各部分，因此
    /// 非法的 target 会被拒绝而非放行。
    #[must_use]
    pub const fn new(
        scheme: NetworkScheme,
        host: &'a str,
        port: Option<u16>,
        path: &'a str,
    ) -> Self {
        Self {
            scheme,
            host,
            port,
            path,
        }
    }

    /// 把 `scheme://authority/path` 解析为一个 target，或返回它并非本策略层会考虑的请求的
    /// 原因。
    ///
    /// 纯函数且有界：除返回的借用外不做分配，不做解析，文本在扫描之前先按长度剔除。
    ///
    /// # Errors
    ///
    /// 返回一个 [`NetworkDenyCode`]，指明最先发现的恶意特征。这些代码及其覆盖的形态列在模块
    /// 文档中。
    pub fn parse(text: &'a str) -> Result<Self, NetworkDenyCode> {
        if text.len() > MAX_REQUEST_BYTES {
            return Err(NetworkDenyCode::RequestTooLong);
        }
        let Some((scheme_text, rest)) = text.split_once("://") else {
            return Err(NetworkDenyCode::MalformedRequest);
        };
        let Some(scheme) = NetworkScheme::parse(scheme_text) else {
            return Err(NetworkDenyCode::SchemeNotAllowed);
        };
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        let path = &rest[authority_end..];
        if authority.is_empty() {
            return Err(NetworkDenyCode::HostMissing);
        }
        if authority.contains('@') {
            return Err(NetworkDenyCode::UserinfoPresent);
        }
        if authority.contains('[') || authority.contains(']') {
            return Err(NetworkDenyCode::IpLiteralHost);
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port_text)) => {
                if host.contains(':') {
                    // `::1` 及其它裸写的 IPv6 形式。
                    return Err(NetworkDenyCode::IpLiteralHost);
                }
                (host, Some(parse_port(port_text)?))
            }
            None => (authority, None),
        };
        validate_host(host)?;
        Ok(Self {
            scheme,
            host,
            port,
            path,
        })
    }

    /// 请求实际会使用的端口。
    #[must_use]
    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or_else(|| self.scheme.default_port())
    }

    /// `scheme://host[:port]`，审计形式。路径被刻意排除在外：它是数据，裁决从不依赖它。
    #[must_use]
    pub fn authority(&self) -> String {
        match self.port {
            Some(port) => format!("{}://{}:{port}", self.scheme.as_str(), self.host),
            None => format!("{}://{}", self.scheme.as_str(), self.host),
        }
    }
}

/// 请求被拒的原因。一个封闭、稳定的集合：每个代码的拼写都属于审计契约的一部分并有测试覆盖，
/// 因此上层可以据此分支，而不必去读散文式的说明。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetworkDenyCode {
    /// 请求文本本身超过了 [`MAX_REQUEST_BYTES`]。
    RequestTooLong,
    /// 完全没有 `scheme://` 前缀，或端口无法读取。
    MalformedRequest,
    /// 不是 `http` 或 `https` —— `file`、`ftp`、`ws`、`data` 或其它任何东西。
    SchemeNotAllowed,
    /// 在 `://` 与第一个 `/` 之间没有 authority。
    HostMissing,
    /// `user@host`：userinfo 被直接拒绝，绝不剥离。
    UserinfoPresent,
    /// 点分十进制、十六进制或八进制的 IPv4 字面量，或带方括号/裸写的 IPv6 字面量。
    IpLiteralHost,
    /// 单标签名称，例如 `localhost` 或裸机器名。
    LocalHost,
    /// 主机含非 ASCII 字节；转为 punycode 是宿主的职责，而非悄悄改写。
    NonAsciiHost,
    /// 主机（或某个标签）超过了 DNS 长度上限。
    HostTooLong,
    /// 空标签、`..`、首尾点、非法字节，或首尾连字符。
    MalformedHost,
    /// 端口为 0、超过 65535，或非数字端口。
    PortNotAllowed,
    /// 一个完全格式良好的主机，但策略中没有任何规则指名它。
    NotAllowlisted,
}

impl NetworkDenyCode {
    /// 所有变体，按声明顺序排列。
    pub const ALL: [Self; 11] = [
        Self::RequestTooLong,
        Self::MalformedRequest,
        Self::SchemeNotAllowed,
        Self::HostMissing,
        Self::UserinfoPresent,
        Self::IpLiteralHost,
        Self::LocalHost,
        Self::NonAsciiHost,
        Self::HostTooLong,
        Self::MalformedHost,
        Self::PortNotAllowed,
    ];

    /// 用于审计文本以及跨层匹配的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RequestTooLong => "request_too_long",
            Self::MalformedRequest => "malformed_request",
            Self::SchemeNotAllowed => "scheme_not_allowed",
            Self::HostMissing => "host_missing",
            Self::UserinfoPresent => "userinfo_present",
            Self::IpLiteralHost => "ip_literal_host",
            Self::LocalHost => "local_host",
            Self::NonAsciiHost => "non_ascii_host",
            Self::HostTooLong => "host_too_long",
            Self::MalformedHost => "malformed_host",
            Self::PortNotAllowed => "port_not_allowed",
            Self::NotAllowlisted => "not_allowlisted",
        }
    }
}

impl fmt::Display for NetworkDenyCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 对"这个请求能否离开进程？"的回答。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkVerdict {
    /// 请求可以继续。此处什么都没有抓取：抓取由宿主完成。
    Allowed,
    /// 请求不得继续。
    Denied {
        /// 策略中是哪条规则拒绝了它。
        code: NetworkDenyCode,
        /// 可安全放入 trace 详情的简短说明。
        reason: String,
    },
}

impl NetworkVerdict {
    /// 一个放行的裁决。
    #[must_use]
    pub const fn allow() -> Self {
        Self::Allowed
    }

    /// 一个拒绝的裁决。
    #[must_use]
    pub fn deny(code: NetworkDenyCode, reason: impl Into<String>) -> Self {
        Self::Denied {
            code,
            reason: reason.into(),
        }
    }

    /// 请求是否被放行。
    #[must_use]
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed)
    }

    /// 被拒绝时的拒绝代码。
    #[must_use]
    pub fn code(&self) -> Option<NetworkDenyCode> {
        match self {
            Self::Allowed => None,
            Self::Denied { code, .. } => Some(*code),
        }
    }

    /// 被拒绝时的拒绝原因。
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Allowed => None,
            Self::Denied { reason, .. } => Some(reason),
        }
    }
}

impl fmt::Display for NetworkVerdict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Allowed => formatter.write_str("allowed"),
            Self::Denied { code, reason } => write!(formatter, "denied {code}: {reason}"),
        }
    }
}

/// 规则如何指名其主机。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostPattern {
    /// 一个精确名称，按 ASCII 大小写不敏感比较：`api.github.com`。
    Exact(String),
    /// 带点的后缀，*包含*前导点：`.github.com` 放行 `api.github.com` 与 `a.api.github.com`，但
    /// 不含 `github.com` 本身。裸的顶级域本身需要它自己的精确规则。
    Suffix(String),
}

impl HostPattern {
    /// 该模式的规则文本（`api.github.com`、`.github.com`）。
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Exact(name) | Self::Suffix(name) => name,
        }
    }

    /// 该模式是否放行 `host`。
    ///
    /// 按字节比较，因此非 ASCII 的 `host`（校验会早在匹配之前就拒绝它）不会让本函数在 `str`
    /// 边界上 panic。
    #[must_use]
    pub fn matches(&self, host: &str) -> bool {
        match self {
            Self::Exact(name) => host.eq_ignore_ascii_case(name),
            Self::Suffix(suffix) => {
                let host = host.as_bytes();
                let suffix = suffix.as_bytes();
                host.len() > suffix.len()
                    && host[host.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
            }
        }
    }
}

/// 规则如何锁定端口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortRule {
    /// 只认 scheme 的默认端口：裸的 `host` 规则。
    DefaultOnly,
    /// 只认这个数字端口。
    Exact(u16),
    /// 任意端口：显式的 `host:any` 写法。
    Any,
}

impl PortRule {
    /// 用于审计的规则文本后缀。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DefaultOnly => "default",
            Self::Exact(_) => "exact",
            Self::Any => "any",
        }
    }
}

/// 一条白名单规则：一个主机模式加上一条端口规则。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkRule {
    pattern: HostPattern,
    port: PortRule,
    /// 规则的书写原样文本，保留用于审计以及 `Policy` 相等性比较。
    text: String,
}

impl NetworkRule {
    /// 解析一条规则。
    ///
    /// # Errors
    ///
    /// 遇到 scheme、路径、通配符、userinfo、IP 字面量、单标签名称、过宽的后缀、非法端口或
    /// 过长的文本时返回 [`NetworkRuleError`]。规则永远不会被意外放宽：主机形式只有一种精确
    /// 名称和一种点分后缀。
    pub fn parse(text: &str) -> Result<Self, NetworkRuleError> {
        if text.len() > MAX_RULE_BYTES {
            return Err(NetworkRuleError::RuleTooLong);
        }
        if text.contains("://") {
            return Err(NetworkRuleError::RuleHasScheme);
        }
        for forbidden in ['/', '?', '#'] {
            if text.contains(forbidden) {
                return Err(NetworkRuleError::RuleHasPath);
            }
        }
        if text.contains('@') {
            return Err(NetworkRuleError::RuleHasUserinfo);
        }
        // 先剥离端口，因为 `:*` 是 `*` 唯一合法的用法："任意端口"。主机部分中残留的通配符
        // 仍会在下面被拒绝。
        let (host_text, port) = split_rule_port(text)?;
        if host_text.contains('*') {
            return Err(NetworkRuleError::RuleHasWildcard);
        }
        let pattern = if let Some(suffix) = host_text.strip_prefix('.') {
            // 先判宽度：`.com` 会被当作过宽而拒绝，而不是报成局部名称，因为"单个标签"和"整个
            // TLD"对运维而言是两种不同的错误。
            if suffix.split('.').count() < 2 {
                return Err(NetworkRuleError::RuleSuffixTooBroad);
            }
            validate_host(suffix).map_err(map_rule_host_error)?;
            HostPattern::Suffix(format!(".{suffix}"))
        } else {
            validate_host(host_text).map_err(map_rule_host_error)?;
            HostPattern::Exact(host_text.to_owned())
        };
        Ok(Self {
            pattern,
            port,
            text: text.to_owned(),
        })
    }

    /// 规则的书写原样文本。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// 主机模式。
    #[must_use]
    pub fn pattern(&self) -> &HostPattern {
        &self.pattern
    }

    /// 端口规则。
    #[must_use]
    pub const fn port(&self) -> PortRule {
        self.port
    }

    /// 该规则是否放行 `target`（主机与有效端口）。
    #[must_use]
    pub fn matches(&self, target: &NetworkTarget<'_>) -> bool {
        if !self.pattern.matches(target.host) {
            return false;
        }
        match self.port {
            PortRule::DefaultOnly => target.effective_port() == target.scheme.default_port(),
            PortRule::Exact(port) => port == target.effective_port(),
            PortRule::Any => true,
        }
    }
}

impl fmt::Display for NetworkRule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

/// 规则文本被拒的原因。像 [`NetworkDenyCode`] 一样封闭且稳定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetworkRuleError {
    /// 规则文本超过了 [`MAX_RULE_BYTES`]。
    RuleTooLong,
    /// 出现了 scheme（`https://`）：规则指名主机，而非 URL。
    RuleHasScheme,
    /// 出现了路径、query 或 fragment 分隔符。
    RuleHasPath,
    /// 出现了 userinfo（`@`）。
    RuleHasUserinfo,
    /// 出现了通配符（`*`）；后缀形式用前导点书写。
    RuleHasWildcard,
    /// 主机部分不是合法的精确主机名（各形态见 [`NetworkDenyCode`]）。
    RuleHostInvalid,
    /// 作为规则给出了 IP 字面量：字面量永远不可加入白名单。
    RuleIpLiteral,
    /// 作为规则给出了单标签名称。
    RuleLocalHost,
    /// 标签数少于两个的后缀（`.com` 会放行整个 TLD）。
    RuleSuffixTooBroad,
    /// 端口为 0、超过 65535，或在期望数字处给了非数字端口。
    RulePortInvalid,
    /// 同一条规则文本被添加了两次。
    RuleDuplicate,
    /// 策略已容纳 [`MAX_ALLOWLIST_RULES`] 条规则。
    RuleTooMany,
}

impl NetworkRuleError {
    /// 用于审计文本的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RuleTooLong => "rule_too_long",
            Self::RuleHasScheme => "rule_has_scheme",
            Self::RuleHasPath => "rule_has_path",
            Self::RuleHasUserinfo => "rule_has_userinfo",
            Self::RuleHasWildcard => "rule_has_wildcard",
            Self::RuleHostInvalid => "rule_host_invalid",
            Self::RuleIpLiteral => "rule_ip_literal",
            Self::RuleLocalHost => "rule_local_host",
            Self::RuleSuffixTooBroad => "rule_suffix_too_broad",
            Self::RulePortInvalid => "rule_port_invalid",
            Self::RuleDuplicate => "rule_duplicate",
            Self::RuleTooMany => "rule_too_many",
        }
    }
}

impl fmt::Display for NetworkRuleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::error::Error for NetworkRuleError {}

/// 网络策略：除非规则另有说明，否则**一律拒绝**。
///
/// 默认是空规则集，而空规则集会拒绝每一个请求。不存在从"放行"起步的构造函数；策略通过一次
/// 添加一条规则来构建，每一条都必须能通过解析。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkPolicy {
    rules: Vec<NetworkRule>,
}

impl NetworkPolicy {
    /// 一个拒绝所有请求的策略：静息状态。
    #[must_use]
    pub const fn deny() -> Self {
        Self { rules: Vec::new() }
    }

    /// 一个恰好只容纳 `rule` 的策略。
    ///
    /// # Errors
    ///
    /// [`NetworkRule::parse`] 会拒绝的任何情况。
    pub fn allow(rule: &str) -> Result<Self, NetworkRuleError> {
        Self::deny().with_rule(rule)
    }

    /// 本策略再加上 `rule`。
    ///
    /// # Errors
    ///
    /// 若完全相同的规则已存在，返回 [`NetworkRuleError::RuleDuplicate`]；超过
    /// [`MAX_ALLOWLIST_RULES`] 时返回 [`NetworkRuleError::RuleTooMany`]；或
    /// [`NetworkRule::parse`] 拒绝的任何情况。
    pub fn with_rule(mut self, rule: &str) -> Result<Self, NetworkRuleError> {
        let parsed = NetworkRule::parse(rule)?;
        if self.rules.iter().any(|existing| existing == &parsed) {
            return Err(NetworkRuleError::RuleDuplicate);
        }
        if self.rules.len() >= MAX_ALLOWLIST_RULES {
            return Err(NetworkRuleError::RuleTooMany);
        }
        self.rules.push(parsed);
        Ok(self)
    }

    /// 规则列表，按插入顺序排列。
    #[must_use]
    pub fn rules(&self) -> &[NetworkRule] {
        &self.rules
    }

    /// 策略容纳了多少条规则。为零表示拒绝一切。
    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// 策略是否不含任何规则，因而拒绝一切。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// 策略中是否有任何规则指名 `host`，忽略 scheme 与端口。
    ///
    /// 这回答的是"这个主机究竟在不在白名单上"，正是*已声明*能力所问的问题：工具声明它可以
    /// 对话的主机，而不声明端口。某个具体请求是否放行，仍由 [`Self::authorize`] 决定，它会
    /// 参考端口与 scheme。非法主机名不匹配任何规则。
    #[must_use]
    pub fn names_host(&self, host: &str) -> bool {
        validate_host(host).is_ok() && self.rules.iter().any(|rule| rule.pattern.matches(host))
    }

    /// 把本策略收窄为 `other` 也持有的规则。
    ///
    /// 用于一份授权被另一份收窄的情形：只有**两边**都存在的规则才能留下，因此结果绝不会放行
    /// 任一输入所拒绝的请求。规则按文本比较，故 `api.github.com:80` 与 `api.github.com` 保持
    /// 区别（它们放行的端口不同）。
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        Self {
            rules: self
                .rules
                .iter()
                .filter(|rule| other.rules.contains(rule))
                .cloned()
                .collect(),
        }
    }

    /// 裁决一个请求。
    ///
    /// 先校验 target 的各部分（这样手工构造的 [`NetworkTarget`] 无法把 `user@host` 或 IP 字面量
    /// 夹带过解析），然后查找一条同时匹配主机与端口的规则。没有规则即
    /// [`NetworkDenyCode::NotAllowlisted`]。
    #[must_use]
    pub fn authorize(&self, target: &NetworkTarget<'_>) -> NetworkVerdict {
        if let Err(code) = validate_target(target) {
            return NetworkVerdict::deny(code, describe_target_refusal(code, target));
        }
        if self.rules.iter().any(|rule| rule.matches(target)) {
            return NetworkVerdict::allow();
        }
        NetworkVerdict::deny(
            NetworkDenyCode::NotAllowlisted,
            format!(
                "{} is not on the network allowlist ({} rule(s))",
                target.authority(),
                self.rules.len()
            ),
        )
    }
}

/// 校验手工构造的 target 的各部分，顺序与 [`NetworkTarget::parse`] 一致。
fn validate_target(target: &NetworkTarget<'_>) -> Result<(), NetworkDenyCode> {
    if target.host.contains('@') {
        return Err(NetworkDenyCode::UserinfoPresent);
    }
    if let Some(port) = target.port
        && port == 0
    {
        return Err(NetworkDenyCode::PortNotAllowed);
    }
    validate_host(target.host)
}

/// 给 target 拒绝的一行说明。
fn describe_target_refusal(code: NetworkDenyCode, target: &NetworkTarget<'_>) -> String {
    match code {
        NetworkDenyCode::UserinfoPresent => "userinfo in the authority is refused".to_owned(),
        NetworkDenyCode::PortNotAllowed => {
            format!("port {:?} is outside 1..=65535", target.port)
        }
        NetworkDenyCode::NonAsciiHost => "host contains non-ASCII bytes".to_owned(),
        NetworkDenyCode::HostTooLong => {
            format!("host is over {MAX_HOST_BYTES} bytes")
        }
        NetworkDenyCode::LocalHost => "single-label host names are treated as local".to_owned(),
        NetworkDenyCode::IpLiteralHost => "IP literals are never allowlisted".to_owned(),
        NetworkDenyCode::HostMissing => "host is empty".to_owned(),
        other => format!("request refused: {}", other.as_str()),
    }
}

/// 校验一个主机名：ASCII、点分、1..=253 字节、每个标签 1..=63 字节、无首尾点或连字符，
/// 且不是 IP 字面量或单标签的局部名称。
///
/// 与 [`crate::capability`]（已声明的网络能力必须指名真实主机）和 [`crate::plugin`]
/// （manifest 不得声明通配符或 IP 字面量）共用。
pub(crate) fn validate_host(host: &str) -> Result<(), NetworkDenyCode> {
    if host.is_empty() {
        return Err(NetworkDenyCode::HostMissing);
    }
    if host.len() > MAX_HOST_BYTES {
        return Err(NetworkDenyCode::HostTooLong);
    }
    if !host.is_ascii() {
        return Err(NetworkDenyCode::NonAsciiHost);
    }
    if host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return Err(NetworkDenyCode::MalformedHost);
    }
    let mut all_numeric = true;
    let mut labels = 0usize;
    for label in host.split('.') {
        labels += 1;
        if label.len() > MAX_LABEL_BYTES {
            return Err(NetworkDenyCode::HostTooLong);
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(NetworkDenyCode::MalformedHost);
        }
        if !label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(NetworkDenyCode::MalformedHost);
        }
        if !numeric_label(label) {
            all_numeric = false;
        }
    }
    // 在标签计数之前判断，这样 IPv4 字面量的单标签形式（`2130706433`、`127`）会被报成字面量
    // 而非局部名称。两者都会被拒绝；落入审计记录的代码应当指明真正的原因。
    if all_numeric {
        return Err(NetworkDenyCode::IpLiteralHost);
    }
    if labels <= 1 {
        return Err(NetworkDenyCode::LocalHost);
    }
    Ok(())
}

/// 判断一个标签是否为十进制、八进制（`0177`）或十六进制（`0x7f`）形式的整数。
fn numeric_label(label: &str) -> bool {
    if label.is_empty() {
        return false;
    }
    let (radix, digits) = if let Some(hex) = label
        .strip_prefix("0x")
        .or_else(|| label.strip_prefix("0X"))
    {
        (16u32, hex)
    } else if label.len() > 1 && label.starts_with('0') {
        (8u32, &label[1..])
    } else {
        (10u32, label)
    };
    !digits.is_empty()
        && digits.bytes().all(|byte| match radix {
            16 => byte.is_ascii_hexdigit(),
            8 => (b'0'..=b'7').contains(&byte),
            _ => byte.is_ascii_digit(),
        })
}

/// 读取请求 authority 的端口。
fn parse_port(text: &str) -> Result<u16, NetworkDenyCode> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(NetworkDenyCode::PortNotAllowed);
    }
    let port: u32 = text.parse().map_err(|_| NetworkDenyCode::PortNotAllowed)?;
    if port == 0 || port > u32::from(u16::MAX) {
        return Err(NetworkDenyCode::PortNotAllowed);
    }
    Ok(port as u16)
}

/// 把规则中的 `host[:port]` 拆成主机文本与端口规则。
fn split_rule_port(text: &str) -> Result<(&str, PortRule), NetworkRuleError> {
    match text.rsplit_once(':') {
        Some((host, port_text)) => {
            if host.contains(':') {
                return Err(NetworkRuleError::RuleIpLiteral);
            }
            let port = if port_text == "*" || port_text.eq_ignore_ascii_case("any") {
                PortRule::Any
            } else {
                if port_text.is_empty()
                    || port_text.len() > 5
                    || !port_text.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err(NetworkRuleError::RulePortInvalid);
                }
                let port: u32 = port_text
                    .parse()
                    .map_err(|_| NetworkRuleError::RulePortInvalid)?;
                if port == 0 || port > u32::from(u16::MAX) {
                    return Err(NetworkRuleError::RulePortInvalid);
                }
                PortRule::Exact(port as u16)
            };
            if host.is_empty() {
                return Err(NetworkRuleError::RuleHostInvalid);
            }
            Ok((host, port))
        }
        None => Ok((text, PortRule::DefaultOnly)),
    }
}

/// 把主机校验代码映射到规则错误的词汇上。
fn map_rule_host_error(code: NetworkDenyCode) -> NetworkRuleError {
    match code {
        NetworkDenyCode::IpLiteralHost => NetworkRuleError::RuleIpLiteral,
        NetworkDenyCode::LocalHost => NetworkRuleError::RuleLocalHost,
        NetworkDenyCode::HostTooLong => NetworkRuleError::RuleTooLong,
        _ => NetworkRuleError::RuleHostInvalid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(host: &str) -> NetworkTarget<'_> {
        NetworkTarget::new(NetworkScheme::Https, host, None, "/")
    }

    #[test]
    fn the_empty_policy_denies_everything() {
        let policy = NetworkPolicy::deny();
        assert!(policy.is_empty());
        let verdict = policy.authorize(&target("api.github.com"));
        assert_eq!(verdict.code(), Some(NetworkDenyCode::NotAllowlisted));
    }

    #[test]
    fn a_suffix_rule_does_not_admit_the_apex() {
        let policy = NetworkPolicy::allow(".github.com").expect("rule parses");
        assert!(policy.authorize(&target("api.github.com")).is_allowed());
        assert!(policy.authorize(&target("a.api.github.com")).is_allowed());
        assert_eq!(
            policy.authorize(&target("github.com")).code(),
            Some(NetworkDenyCode::NotAllowlisted)
        );
    }

    #[test]
    fn a_path_is_never_part_of_the_decision() {
        let policy = NetworkPolicy::allow("api.github.com").expect("rule parses");
        let one = NetworkTarget::new(NetworkScheme::Https, "api.github.com", None, "/repos");
        let two = NetworkTarget::new(
            NetworkScheme::Https,
            "api.github.com",
            None,
            "/user?token=secret",
        );
        assert_eq!(policy.authorize(&one), policy.authorize(&two));
        assert!(policy.authorize(&one).is_allowed());
    }

    #[test]
    fn wildcards_and_urls_are_not_rules() {
        assert_eq!(
            NetworkRule::parse("*.github.com").expect_err("wildcard"),
            NetworkRuleError::RuleHasWildcard
        );
        assert_eq!(
            NetworkRule::parse("https://api.github.com").expect_err("scheme"),
            NetworkRuleError::RuleHasScheme
        );
        assert_eq!(
            NetworkRule::parse("api.github.com/repos").expect_err("path"),
            NetworkRuleError::RuleHasPath
        );
        assert_eq!(
            NetworkRule::parse("user@api.github.com").expect_err("userinfo"),
            NetworkRuleError::RuleHasUserinfo
        );
        assert_eq!(
            NetworkRule::parse(".com").expect_err("too broad"),
            NetworkRuleError::RuleSuffixTooBroad
        );
        assert_eq!(
            NetworkRule::parse("10.0.0.1").expect_err("ip literal"),
            NetworkRuleError::RuleIpLiteral
        );
        assert_eq!(
            NetworkRule::parse("localhost").expect_err("local name"),
            NetworkRuleError::RuleLocalHost
        );
    }

    #[test]
    fn ports_pin_to_the_scheme_default_or_an_exact_number() {
        let default_only = NetworkPolicy::allow("api.github.com").expect("rule parses");
        assert!(
            default_only
                .authorize(&target("api.github.com"))
                .is_allowed()
        );
        assert!(
            default_only
                .authorize(&NetworkTarget::new(
                    NetworkScheme::Https,
                    "api.github.com",
                    Some(443),
                    "/"
                ))
                .is_allowed()
        );
        assert_eq!(
            default_only
                .authorize(&NetworkTarget::new(
                    NetworkScheme::Https,
                    "api.github.com",
                    Some(8443),
                    "/"
                ))
                .code(),
            Some(NetworkDenyCode::NotAllowlisted)
        );

        let pinned = NetworkPolicy::allow("api.github.com:8443").expect("rule parses");
        assert!(
            pinned
                .authorize(&NetworkTarget::new(
                    NetworkScheme::Https,
                    "api.github.com",
                    Some(8443),
                    "/"
                ))
                .is_allowed()
        );
        assert_eq!(
            pinned.authorize(&target("api.github.com")).code(),
            Some(NetworkDenyCode::NotAllowlisted)
        );

        let any = NetworkPolicy::allow("api.github.com:any").expect("rule parses");
        assert!(
            any.authorize(&NetworkTarget::new(
                NetworkScheme::Http,
                "api.github.com",
                Some(9000),
                "/"
            ))
            .is_allowed()
        );
    }

    #[test]
    fn hostile_authorities_have_distinct_codes() {
        for (text, expected) in [
            ("file:///etc/passwd", NetworkDenyCode::SchemeNotAllowed),
            ("ftp://example.com/x", NetworkDenyCode::SchemeNotAllowed),
            (
                "https://user@pAssw0rd.example.com/",
                NetworkDenyCode::UserinfoPresent,
            ),
            ("https://127.0.0.1/", NetworkDenyCode::IpLiteralHost),
            ("https://[::1]/", NetworkDenyCode::IpLiteralHost),
            ("https://::1/", NetworkDenyCode::IpLiteralHost),
            ("https://0x7f.0.0.1/", NetworkDenyCode::IpLiteralHost),
            ("https://0177.0.0.1/", NetworkDenyCode::IpLiteralHost),
            ("https://localhost/", NetworkDenyCode::LocalHost),
            ("https://exämple.com/", NetworkDenyCode::NonAsciiHost),
            ("https:///", NetworkDenyCode::HostMissing),
            ("https://a..b.com/", NetworkDenyCode::MalformedHost),
            ("https://-a.com/", NetworkDenyCode::MalformedHost),
            ("https://api.github.com:0/", NetworkDenyCode::PortNotAllowed),
            (
                "https://api.github.com:70000/",
                NetworkDenyCode::PortNotAllowed,
            ),
            (
                "https://api.github.com:notaport/",
                NetworkDenyCode::PortNotAllowed,
            ),
            ("api.github.com", NetworkDenyCode::MalformedRequest),
        ] {
            let error = NetworkTarget::parse(text).expect_err(text);
            assert_eq!(error, expected, "{text}");
        }
    }

    #[test]
    fn over_long_hosts_are_refused_before_any_matching() {
        let long_label = format!("https://{}.com/", "a".repeat(MAX_LABEL_BYTES + 1));
        assert_eq!(
            NetworkTarget::parse(&long_label).expect_err("label too long"),
            NetworkDenyCode::HostTooLong
        );
        let long_host = format!("https://{}/", (0..130).map(|_| "ab.").collect::<String>());
        assert_eq!(
            NetworkTarget::parse(&long_host).expect_err("host too long"),
            NetworkDenyCode::HostTooLong
        );
        let over_long_request = format!("https://api.github.com/{}", "a".repeat(MAX_REQUEST_BYTES));
        assert_eq!(
            NetworkTarget::parse(&over_long_request).expect_err("request too long"),
            NetworkDenyCode::RequestTooLong
        );
    }

    #[test]
    fn the_deny_codes_are_a_distinct_closed_set() {
        let mut names: Vec<&str> = NetworkDenyCode::ALL
            .iter()
            .map(|code| code.as_str())
            .collect();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "codes must be distinct: {names:?}");
        assert_eq!(NetworkDenyCode::NotAllowlisted.as_str(), "not_allowlisted");
        assert_eq!(
            NetworkDenyCode::UserinfoPresent.as_str(),
            "userinfo_present"
        );
    }
}
