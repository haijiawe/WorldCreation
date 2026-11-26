//! Network capability policy: default deny, a host allowlist, and no URL wildcards (CAP-094).
//!
//! This crate never opens a socket (it is `io_free`); what lives here is the *decision point* a
//! host would have to pass before it may hand a request to an HTTP client. The point of the
//! module is not to fetch anything: it is that "may this request leave the process?" has exactly
//! one answer, computed from pure data, and that the answer is **deny** unless an operator wrote
//! a rule for that host.
//!
//! # Shape of a decision
//!
//! A [`NetworkTarget`] is parsed from text by [`NetworkTarget::parse`] (pure, bounded) or built
//! directly with [`NetworkTarget::new`]. [`NetworkPolicy::authorize`] then answers
//! [`NetworkVerdict`]: `Allowed`, or `Denied` with a closed [`NetworkDenyCode`]. There is no
//! "allow by default" switch and no way to spell "any host": the empty policy denies every
//! request, and a rule can only name a host (exact, or a suffix introduced by a leading dot).
//!
//! # Rules never contain a URL
//!
//! A rule is `host`, `host:port`, `host:any`, `.suffix`, `.suffix:port` or `.suffix:any`. It may
//! not contain a scheme (`://`), a path (`/`, `?`, `#`), userinfo (`@`) or a wildcard (`*`); each
//! of those is a specific [`NetworkRuleError`]. `*.example.com` is refused: the suffix form is
//! `.example.com`, which is deliberate-looking and cannot be mistaken for a glob. The request's
//! path is carried on [`NetworkTarget`] for the audit record but is **never** consulted when
//! matching, so "allow one host" cannot silently become "allow one host, every path" or vice
//! versa. Two requests differing only in path get the same verdict, which is tested.
//!
//! # Ports
//!
//! The effective port of a request is its explicit port, or the scheme's default (80 for `http`,
//! 443 for `https`). A rule without a port admits only the request's **default** port; it never
//! admits an explicit non-default port. A rule with `:443` admits only 443. `:any` is the only
//! way to opt out of port pinning, and it must be written out. Port 0 and ports above 65535 are
//! refused.
//!
//! # Every hostile host shape has an answer
//!
//! Each of these is a distinct code, not a fall-through:
//!
//! | input | code |
//! | --- | --- |
//! | `file:///etc/passwd`, `ftp://…`, `ws://…` | [`NetworkDenyCode::SchemeNotAllowed`] |
//! | `https://user@host/` | [`NetworkDenyCode::UserinfoPresent`] |
//! | `https://127.0.0.1/`, `https://[::1]/`, `0x7f.0.0.1`, `0177.0.0.1` | [`NetworkDenyCode::IpLiteralHost`] |
//! | `https://localhost/`, `https://intranet/` (single label) | [`NetworkDenyCode::LocalHost`] |
//! | `https://exämple.com/` | [`NetworkDenyCode::NonAsciiHost`] |
//! | a host over 253 bytes, or one label over 63 | [`NetworkDenyCode::HostTooLong`] |
//! | empty host, `..`, a leading/trailing dot or hyphen, `_` | [`NetworkDenyCode::MalformedHost`] |
//! | a request over [`MAX_REQUEST_BYTES`] | [`NetworkDenyCode::RequestTooLong`] |
//! | a port that is 0, over 65535, or not a number | [`NetworkDenyCode::PortNotAllowed`] |
//! | a well-formed host no rule names | [`NetworkDenyCode::NotAllowlisted`] |
//!
//! # Known blind spots
//!
//! The checker is lexical, not a resolver: a public name whose DNS record points at a private
//! address (rebinding) is decided by the name, as any allowlist would. Trailing-dot absolute
//! names are refused rather than normalised. Non-ASCII names are refused rather than punycoded.

use core::fmt;

/// Longest host name accepted, in bytes (253 is the DNS limit for the textual form).
pub const MAX_HOST_BYTES: usize = 253;

/// Longest one label of a host name may be, in bytes.
pub const MAX_LABEL_BYTES: usize = 63;

/// Longest request text [`NetworkTarget::parse`] will look at, in bytes.
pub const MAX_REQUEST_BYTES: usize = 2048;

/// Longest one allowlist rule text may be, in bytes.
pub const MAX_RULE_BYTES: usize = 300;

/// How many rules one [`NetworkPolicy`] may hold.
pub const MAX_ALLOWLIST_RULES: usize = 64;

/// The scheme of a request. Only the two schemes a tool could plausibly need are modelled; every
/// other scheme is refused by [`NetworkTarget::parse`] with [`NetworkDenyCode::SchemeNotAllowed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetworkScheme {
    /// Cleartext HTTP, default port 80.
    Http,
    /// TLS HTTP, default port 443.
    Https,
}

impl NetworkScheme {
    /// The stable lowercase name used in audit text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }

    /// The port a request without an explicit port uses.
    #[must_use]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::Http => 80,
            Self::Https => 443,
        }
    }

    /// Parse a scheme name. Exactly `http` or `https`, ASCII case-insensitively.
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

/// A network request the agent wants to make, reduced to the parts a policy decides on.
///
/// The path is kept for the audit record only. It is never matched against a rule: a policy rule
/// names a host (and optionally a port), and "which path" is a decision for a later layer that
/// does not exist in this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkTarget<'a> {
    /// Cleartext or TLS.
    pub scheme: NetworkScheme,
    /// The host text as it will be audited. Case-insensitive; `parse` leaves it as written.
    pub host: &'a str,
    /// The explicit port, or `None` when the scheme's default applies.
    pub port: Option<u16>,
    /// The path (and query/fragment) text, carried for the audit record only.
    pub path: &'a str,
}

impl<'a> NetworkTarget<'a> {
    /// Build a target from parts. Prefer [`Self::parse`] for text from an untrusted source: this
    /// constructor performs no validation, and [`NetworkPolicy::authorize`] validates the parts
    /// it is given anyway, so an invalid target is denied rather than admitted.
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

    /// Parse `scheme://authority/path` into a target, or return the reason it is not a request
    /// this policy layer will even consider.
    ///
    /// Pure and bounded: no allocation beyond the returned borrows, no resolution, and the text
    /// is rejected by length before any scanning.
    ///
    /// # Errors
    ///
    /// A [`NetworkDenyCode`] naming the first hostile feature found. The codes and the shapes
    /// they cover are listed in the module documentation.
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
                    // `::1` and other bare IPv6 spellings.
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

    /// The port the request will actually use.
    #[must_use]
    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or_else(|| self.scheme.default_port())
    }

    /// `scheme://host[:port]`, the audit form. The path is deliberately not included: it is data,
    /// and the decision never depended on it.
    #[must_use]
    pub fn authority(&self) -> String {
        match self.port {
            Some(port) => format!("{}://{}:{port}", self.scheme.as_str(), self.host),
            None => format!("{}://{}", self.scheme.as_str(), self.host),
        }
    }
}

/// Why a request was refused. A closed, stable set: the spelling of each code is part of the
/// audit contract and is tested, so an upper layer can branch on it instead of reading prose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetworkDenyCode {
    /// The request text itself exceeded [`MAX_REQUEST_BYTES`].
    RequestTooLong,
    /// No `scheme://` prefix at all, or a port that cannot be read.
    MalformedRequest,
    /// Not `http` or `https` — `file`, `ftp`, `ws`, `data`, anything else.
    SchemeNotAllowed,
    /// No authority between `://` and the first `/`.
    HostMissing,
    /// `user@host`: userinfo is refused outright, never stripped.
    UserinfoPresent,
    /// A dotted-decimal, hex or octal IPv4 literal, or a bracketed/bare IPv6 literal.
    IpLiteralHost,
    /// A single-label name such as `localhost` or a bare machine name.
    LocalHost,
    /// The host has a non-ASCII byte; punycoded names are the host's job, not a silent rewrite.
    NonAsciiHost,
    /// The host (or one label) is longer than the DNS limits.
    HostTooLong,
    /// Empty label, `..`, a leading/trailing dot, an illegal byte, or a leading/trailing hyphen.
    MalformedHost,
    /// Port 0, a port above 65535, or a non-numeric port.
    PortNotAllowed,
    /// A perfectly well-formed host that no rule in the policy names.
    NotAllowlisted,
}

impl NetworkDenyCode {
    /// Every variant, in declaration order.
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

    /// The stable lowercase name used in audit text and for cross-layer matching.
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

/// The answer to "may this request leave the process?".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkVerdict {
    /// The request may proceed. Nothing was fetched here: the host does the fetching.
    Allowed,
    /// The request may not proceed.
    Denied {
        /// Which rule of the policy refused it.
        code: NetworkDenyCode,
        /// A short explanation safe to put in a trace detail.
        reason: String,
    },
}

impl NetworkVerdict {
    /// An allowing verdict.
    #[must_use]
    pub const fn allow() -> Self {
        Self::Allowed
    }

    /// A refusing verdict.
    #[must_use]
    pub fn deny(code: NetworkDenyCode, reason: impl Into<String>) -> Self {
        Self::Denied {
            code,
            reason: reason.into(),
        }
    }

    /// Whether the request was allowed.
    #[must_use]
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed)
    }

    /// The refusal code, when refused.
    #[must_use]
    pub fn code(&self) -> Option<NetworkDenyCode> {
        match self {
            Self::Allowed => None,
            Self::Denied { code, .. } => Some(*code),
        }
    }

    /// The refusal reason, when refused.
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

/// How a rule names its host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostPattern {
    /// One exact name, compared ASCII case-insensitively: `api.github.com`.
    Exact(String),
    /// A dotted suffix *including* the leading dot: `.github.com` admits `api.github.com` and
    /// `a.api.github.com`, but not `github.com` itself. The bare apex needs its own exact rule.
    Suffix(String),
}

impl HostPattern {
    /// The rule text for this pattern (`api.github.com`, `.github.com`).
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Exact(name) | Self::Suffix(name) => name,
        }
    }

    /// Whether this pattern admits `host`.
    ///
    /// Byte-wise, so a non-ASCII `host` (which validation refuses long before matching) cannot
    /// make this panic on a `str` boundary.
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

/// How a rule pins the port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortRule {
    /// Only the scheme's default port: a bare `host` rule.
    DefaultOnly,
    /// Only this numeric port.
    Exact(u16),
    /// Any port: the explicit `host:any` spelling.
    Any,
}

impl PortRule {
    /// The rule text suffix, for audit.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DefaultOnly => "default",
            Self::Exact(_) => "exact",
            Self::Any => "any",
        }
    }
}

/// One allowlist rule: a host pattern plus a port rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkRule {
    pattern: HostPattern,
    port: PortRule,
    /// The rule text as written, kept for audit and for `Policy` equality.
    text: String,
}

impl NetworkRule {
    /// Parse a rule.
    ///
    /// # Errors
    ///
    /// A [`NetworkRuleError`] for a scheme, path, wildcard, userinfo, IP literal, single-label
    /// name, an over-broad suffix, an invalid port, or over-long text. A rule can never be
    /// broadened by accident: the only host forms are one exact name and one dotted suffix.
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
        // The port comes off first, because `:*` is the one legal use of `*`: "any port". A
        // wildcard left in the host part is still refused below.
        let (host_text, port) = split_rule_port(text)?;
        if host_text.contains('*') {
            return Err(NetworkRuleError::RuleHasWildcard);
        }
        let pattern = if let Some(suffix) = host_text.strip_prefix('.') {
            // Breadth first: `.com` is refused as too broad rather than reported as a local name,
            // because "one label" and "a whole TLD" are different mistakes for the operator.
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

    /// The rule text as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The host pattern.
    #[must_use]
    pub fn pattern(&self) -> &HostPattern {
        &self.pattern
    }

    /// The port rule.
    #[must_use]
    pub const fn port(&self) -> PortRule {
        self.port
    }

    /// Whether this rule admits `target` (host and effective port).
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

/// Why a rule text was refused. Closed and stable like [`NetworkDenyCode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetworkRuleError {
    /// The rule text exceeded [`MAX_RULE_BYTES`].
    RuleTooLong,
    /// A scheme (`https://`) appeared: rules name hosts, not URLs.
    RuleHasScheme,
    /// A path, query or fragment separator appeared.
    RuleHasPath,
    /// Userinfo (`@`) appeared.
    RuleHasUserinfo,
    /// A wildcard (`*`) appeared; the suffix form is written with a leading dot.
    RuleHasWildcard,
    /// The host part is not a valid exact host name (see [`NetworkDenyCode`] for the shapes).
    RuleHostInvalid,
    /// An IP literal was given as a rule: literals are never allowlistable.
    RuleIpLiteral,
    /// A single-label name was given as a rule.
    RuleLocalHost,
    /// A suffix with fewer than two labels (`.com` would allow a whole TLD).
    RuleSuffixTooBroad,
    /// Port 0, a port above 65535, or a non-numeric port where a number was expected.
    RulePortInvalid,
    /// The same rule text was added twice.
    RuleDuplicate,
    /// The policy already holds [`MAX_ALLOWLIST_RULES`] rules.
    RuleTooMany,
}

impl NetworkRuleError {
    /// The stable lowercase name used in audit text.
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

/// A network policy: **deny everything** unless rules say otherwise.
///
/// The default is the empty rule set, and the empty rule set denies every request. There is no
/// constructor that starts from "allow"; a policy is built by adding rules one at a time, each of
/// which has to parse.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkPolicy {
    rules: Vec<NetworkRule>,
}

impl NetworkPolicy {
    /// A policy that denies every request: the resting state.
    #[must_use]
    pub const fn deny() -> Self {
        Self { rules: Vec::new() }
    }

    /// A policy holding exactly `rule`.
    ///
    /// # Errors
    ///
    /// Whatever [`NetworkRule::parse`] refuses.
    pub fn allow(rule: &str) -> Result<Self, NetworkRuleError> {
        Self::deny().with_rule(rule)
    }

    /// This policy plus `rule`.
    ///
    /// # Errors
    ///
    /// [`NetworkRuleError::RuleDuplicate`] if the identical rule is already present,
    /// [`NetworkRuleError::RuleTooMany`] past [`MAX_ALLOWLIST_RULES`], or whatever
    /// [`NetworkRule::parse`] refuses.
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

    /// The rules, in insertion order.
    #[must_use]
    pub fn rules(&self) -> &[NetworkRule] {
        &self.rules
    }

    /// How many rules the policy holds. Zero means deny everything.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Whether the policy holds no rules and therefore denies everything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Whether any rule in the policy names `host`, ignoring scheme and port.
    ///
    /// This answers "is this host on the allowlist at all", which is the question a *declared*
    /// capability asks: a tool declares the hosts it may talk to, not the ports. Whether a
    /// particular request passes is still decided by [`Self::authorize`], which does consult the
    /// port and the scheme. An invalid host names nothing.
    #[must_use]
    pub fn names_host(&self, host: &str) -> bool {
        validate_host(host).is_ok() && self.rules.iter().any(|rule| rule.pattern.matches(host))
    }

    /// This policy reduced to the rules `other` also holds.
    ///
    /// Used when one grant is narrowed by another: only rules present in **both** survive, so the
    /// result can never admit a request either input refused. A rule is compared by its text, so
    /// `api.github.com:80` and `api.github.com` stay distinct (they admit different ports).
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

    /// Decide one request.
    ///
    /// Validates the target's parts first (so a hand-built [`NetworkTarget`] cannot smuggle a
    /// `user@host` or an IP literal past parsing), then looks for a rule that matches host and
    /// port. No rule means [`NetworkDenyCode::NotAllowlisted`].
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

/// Validate the parts of a hand-built target, in the same order [`NetworkTarget::parse`] uses.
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

/// A one-line explanation for a target refusal.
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

/// Validate one host name: ASCII, dotted, 1..=253 bytes, labels 1..=63 bytes, no leading or
/// trailing dot or hyphen, and not an IP literal or a single-label local name.
///
/// Shared with [`crate::capability`] (a declared network capability must name a real host) and
/// [`crate::plugin`] (a manifest may not declare a wildcard or an IP literal).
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
    // Tested before the label count, so the single-label form of an IPv4 literal (`2130706433`,
    // `127`) is reported as a literal rather than as a local name. Both are refused; the code
    // that lands in the audit record should name the real reason.
    if all_numeric {
        return Err(NetworkDenyCode::IpLiteralHost);
    }
    if labels <= 1 {
        return Err(NetworkDenyCode::LocalHost);
    }
    Ok(())
}

/// Whether a label is an integer in decimal, octal (`0177`) or hex (`0x7f`) form.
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

/// Read the port of a request authority.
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

/// Split `host[:port]` in a rule into the host text and the port rule.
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

/// Map a host-validation code onto the rule-error vocabulary.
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
