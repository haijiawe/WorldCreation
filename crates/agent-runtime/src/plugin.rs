//! Plugin manifests: bounded, pure parsing of an untrusted document, plus the registry that holds
//! a manifest only when the host grant already permits what it declares (CAP-095).
//!
//! A plugin is described by a JSON document — a *manifest* — that names the plugin and lists the
//! capabilities it wants. This module parses that document and nothing else: it opens no file,
//! reads no directory, and starts no process. [`PluginManifest::parse`] takes bytes and returns a
//! value or a [`ManifestError`]; that purity is what makes the parser testable against hostile
//! input without a filesystem, and it is enforced by the crate's `io_free` boundary rule rather
//! than by good intentions.
//!
//! # The document
//!
//! ```json
//! {
//!   "schema_version": 1,
//!   "id": "web_search",
//!   "name": "Web Search",
//!   "version": "0.1.0",
//!   "permissions": [
//!     { "capability": "network", "hosts": ["api.github.com"] },
//!     { "capability": "filesystem", "scope": "scratch" },
//!     { "capability": "process" }
//!   ]
//! }
//! ```
//!
//! `schema_version`, `id`, `name` and `version` are required; `permissions` is optional and
//! defaults to empty. Every other key is refused — a typo such as `permission` must not silently
//! produce a plugin with no permissions, and an unknown key must not be ignored on the theory that
//! it is harmless.
//!
//! # Bounds, and what each one stops
//!
//! | bound | stops |
//! | --- | --- |
//! | [`MAX_MANIFEST_BYTES`] | a document large enough to exhaust memory before a verdict |
//! | [`crate::untrusted::MAX_NESTING_DEPTH`] | a deeply nested document that would recurse |
//! | [`MAX_PERMISSION_HOSTS`] | a host list long enough to make adjudication expensive |
//! | [`MAX_MANIFEST_PERMISSIONS`] | a permission list longer than a tool may declare |
//! | [`MAX_PLUGIN_ID_BYTES`] etc. | a name, id or version long enough to obscure a log line |
//!
//! Nesting is checked twice on purpose: `serde_json` refuses beyond its own recursion limit, and
//! [`crate::untrusted::check_value`] refuses beyond the crate's shallower one. Cyclic *structures*
//! cannot be expressed in a JSON byte string, so "depth" is the shape of that attack reachable
//! here; the analogous duplicate is a repeated plugin id, which the registry refuses.
//!
//! # Declared is not granted
//!
//! Parsing says what a plugin *wants*. [`PluginRegistry::register`] then checks the declaration
//! against the grant the host installed and refuses the whole plugin if any request is outside it
//! — there is no partial registration, because a plugin that got half its permissions and then
//! failed would leave a state nobody decided on. Registration never widens the grant: the grant
//! is shared and immutable through the registry (there is no accessor that returns a `&mut`), so
//! one plugin's manifest cannot change what another plugin may do, and a refused plugin leaves
//! the registry exactly as it was.

use core::fmt;
use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::capability::{
    Capability, CapabilityError, CapabilityGrant, CapabilitySet, FsScope,
    MAX_CAPABILITIES_PER_TOOL, MAX_CAPABILITY_HOSTS,
};
use crate::tool::is_snake_case;
use crate::untrusted::{self, UntrustedKind};

/// The only manifest schema version this crate understands.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Longest manifest document accepted, in bytes.
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;

/// Longest plugin id accepted, in bytes.
pub const MAX_PLUGIN_ID_BYTES: usize = 64;

/// Longest plugin display name accepted, in bytes.
pub const MAX_PLUGIN_NAME_BYTES: usize = 128;

/// Longest plugin version string accepted, in bytes.
pub const MAX_PLUGIN_VERSION_BYTES: usize = 32;

/// How many entries the `permissions` array may hold.
///
/// Deliberately the same number as [`MAX_CAPABILITIES_PER_TOOL`]: a manifest lists one entry per
/// capability, so a longer list would be refused by the capability set anyway and reporting it
/// here names the document's own field instead of a downstream limit.
pub const MAX_MANIFEST_PERMISSIONS: usize = MAX_CAPABILITIES_PER_TOOL;

/// How many hosts one `network` permission may list.
pub const MAX_PERMISSION_HOSTS: usize = MAX_CAPABILITY_HOSTS;

/// The closed set of reasons a manifest is refused.
///
/// The spelling is part of the contract: an upper layer branches on the code, never on the
/// detail text. Codes are append-only — a code never changes meaning and is never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ManifestErrorCode {
    /// The document exceeded [`MAX_MANIFEST_BYTES`].
    TooLarge,
    /// The document is not UTF-8.
    NotUtf8,
    /// The document is not JSON, or a field has the wrong JSON type.
    Malformed,
    /// The document nests deeper than [`crate::untrusted::MAX_NESTING_DEPTH`].
    TooDeep,
    /// A string in the document is longer than [`crate::untrusted::MAX_STRING_BYTES`].
    StringTooLong,
    /// A key this schema does not define appeared.
    UnknownField,
    /// A required key is absent.
    MissingField,
    /// `id` is not a short snake_case name.
    InvalidId,
    /// `name` is empty, too long, or contains a control character.
    InvalidName,
    /// `version` is not `MAJOR.MINOR.PATCH` with numeric parts.
    InvalidVersion,
    /// `schema_version` is a number, but not the one this crate reads.
    UnsupportedSchemaVersion,
    /// More than [`MAX_MANIFEST_PERMISSIONS`] permission entries.
    TooManyPermissions,
    /// A `capability` value that is not `network`, `filesystem` or `process`.
    UnknownPermission,
    /// A `filesystem` permission whose `scope` is not a known scope.
    InvalidScope,
    /// A `network` permission listing more than [`MAX_PERMISSION_HOSTS`] hosts.
    TooManyHosts,
    /// A host the network layer refuses (IP literal, local name, wildcard, non-ASCII, malformed).
    InvalidHost,
    /// The same capability (or the same filesystem scope) appeared twice.
    DuplicatePermission,
    /// A declared permission the host grant does not permit.
    PermissionNotGranted,
    /// A plugin with this id is already registered.
    DuplicatePluginId,
}

impl ManifestErrorCode {
    /// Every code, in declaration order.
    pub const ALL: [Self; 19] = [
        Self::TooLarge,
        Self::NotUtf8,
        Self::Malformed,
        Self::TooDeep,
        Self::StringTooLong,
        Self::UnknownField,
        Self::MissingField,
        Self::InvalidId,
        Self::InvalidName,
        Self::InvalidVersion,
        Self::UnsupportedSchemaVersion,
        Self::TooManyPermissions,
        Self::UnknownPermission,
        Self::InvalidScope,
        Self::TooManyHosts,
        Self::InvalidHost,
        Self::DuplicatePermission,
        Self::PermissionNotGranted,
        Self::DuplicatePluginId,
    ];

    /// The stable lowercase name used in audit text and by callers.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooLarge => "manifest_too_large",
            Self::NotUtf8 => "manifest_not_utf8",
            Self::Malformed => "manifest_malformed",
            Self::TooDeep => "manifest_too_deep",
            Self::StringTooLong => "manifest_string_too_long",
            Self::UnknownField => "manifest_unknown_field",
            Self::MissingField => "manifest_missing_field",
            Self::InvalidId => "manifest_invalid_id",
            Self::InvalidName => "manifest_invalid_name",
            Self::InvalidVersion => "manifest_invalid_version",
            Self::UnsupportedSchemaVersion => "manifest_unsupported_schema_version",
            Self::TooManyPermissions => "manifest_too_many_permissions",
            Self::UnknownPermission => "manifest_unknown_permission",
            Self::InvalidScope => "manifest_invalid_scope",
            Self::TooManyHosts => "manifest_too_many_hosts",
            Self::InvalidHost => "manifest_invalid_host",
            Self::DuplicatePermission => "manifest_duplicate_permission",
            Self::PermissionNotGranted => "manifest_permission_not_granted",
            Self::DuplicatePluginId => "manifest_duplicate_plugin_id",
        }
    }
}

impl fmt::Display for ManifestErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A manifest refusal: a closed [`ManifestErrorCode`] plus, optionally, bounded context.
///
/// The shape follows the crate's existing `ToolError`: the code is stable and matchable, the
/// detail is for humans and is truncated to keep a bad document from writing an unbounded line
/// into a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError {
    code: ManifestErrorCode,
    detail: Option<String>,
}

impl ManifestError {
    /// A refusal with no context.
    #[must_use]
    pub const fn new(code: ManifestErrorCode) -> Self {
        Self { code, detail: None }
    }

    /// A refusal with bounded context.
    #[must_use]
    pub fn with_detail(code: ManifestErrorCode, detail: impl Into<String>) -> Self {
        let detail: String = detail.into();
        let detail = if detail.len() > MAX_ERROR_DETAIL_BYTES {
            // Cut on a character boundary so the message stays valid text.
            let mut end = MAX_ERROR_DETAIL_BYTES;
            while end > 0 && !detail.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}…", &detail[..end])
        } else {
            detail
        };
        Self {
            code,
            detail: Some(detail),
        }
    }

    /// The closed code.
    #[must_use]
    pub const fn code(&self) -> ManifestErrorCode {
        self.code
    }

    /// The bounded human context, when there is any.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }
}

/// Longest context appended to a [`ManifestError`], in bytes.
pub const MAX_ERROR_DETAIL_BYTES: usize = 160;

impl fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(formatter, "{}: {detail}", self.code),
            None => write!(formatter, "{}", self.code),
        }
    }
}

impl std::error::Error for ManifestError {}

/// A parsed plugin manifest: the plugin's identity and what it declares it needs.
///
/// There is no way to build one that skipped validation: the fields are private and the only
/// constructors are [`Self::parse`] and [`Self::parse_str`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginManifest {
    id: String,
    name: String,
    version: String,
    capabilities: CapabilitySet,
}

impl PluginManifest {
    /// Parse a manifest from bytes, purely.
    ///
    /// # Errors
    ///
    /// A [`ManifestError`]. The order of checks is fixed: size, UTF-8, JSON, depth and string
    /// bounds, schema, then the permission list. Each failure names the field responsible.
    pub fn parse(bytes: &[u8]) -> Result<Self, ManifestError> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::TooLarge,
                format!("{} bytes, limit {MAX_MANIFEST_BYTES}", bytes.len()),
            ));
        }
        let text = core::str::from_utf8(bytes).map_err(|error| {
            ManifestError::with_detail(
                ManifestErrorCode::NotUtf8,
                format!("invalid UTF-8 at byte {}", error.valid_up_to()),
            )
        })?;
        Self::parse_str(text)
    }

    /// Parse a manifest from text, purely.
    ///
    /// # Errors
    ///
    /// As [`Self::parse`].
    pub fn parse_str(text: &str) -> Result<Self, ManifestError> {
        if text.len() > MAX_MANIFEST_BYTES {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::TooLarge,
                format!("{} bytes, limit {MAX_MANIFEST_BYTES}", text.len()),
            ));
        }
        let document: Value = serde_json::from_str(text).map_err(|error| {
            ManifestError::with_detail(ManifestErrorCode::Malformed, error.to_string())
        })?;
        untrusted::check_value(&document).map_err(map_untrusted)?;
        let Value::Object(object) = &document else {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::Malformed,
                "the manifest must be a JSON object",
            ));
        };

        check_known_keys(object)?;
        let schema_version = required_u64(object, "schema_version")?;
        if schema_version != u64::from(MANIFEST_SCHEMA_VERSION) {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::UnsupportedSchemaVersion,
                format!("{schema_version}, this runtime reads {MANIFEST_SCHEMA_VERSION}"),
            ));
        }
        let id = required_str(object, "id")?;
        if id.is_empty() || id.len() > MAX_PLUGIN_ID_BYTES || !is_snake_case(id) {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::InvalidId,
                format!(
                    "{} bytes, limit {MAX_PLUGIN_ID_BYTES}, snake_case required",
                    id.len()
                ),
            ));
        }
        let name = required_str(object, "name")?;
        if name.is_empty()
            || name.len() > MAX_PLUGIN_NAME_BYTES
            || name.chars().any(char::is_control)
        {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::InvalidName,
                format!("{} bytes, limit {MAX_PLUGIN_NAME_BYTES}", name.len()),
            ));
        }
        let version = required_str(object, "version")?;
        parse_version(version)?;
        let capabilities = match object.get("permissions") {
            None => CapabilitySet::none(),
            Some(value) => parse_permissions(value)?,
        };

        Ok(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            version: version.to_owned(),
            capabilities,
        })
    }

    /// The schema version of the document this was parsed from. Always
    /// [`MANIFEST_SCHEMA_VERSION`], since any other value is refused.
    #[must_use]
    pub const fn schema_version(&self) -> u32 {
        MANIFEST_SCHEMA_VERSION
    }

    /// The plugin id: short, snake_case, unique in a registry.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The `MAJOR.MINOR.PATCH` version string, as written.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// What the plugin declares it needs. Not permission: see [`PluginRegistry::register`].
    #[must_use]
    pub fn capabilities(&self) -> &CapabilitySet {
        &self.capabilities
    }

    /// Emit the canonical document for this manifest.
    ///
    /// Parsing the result yields an equal manifest, which is tested; the emitter exists so a
    /// round-trip is a property of the type rather than a thing a caller has to hope for.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        let mut object = Map::new();
        object.insert(
            "schema_version".to_owned(),
            Value::from(u64::from(MANIFEST_SCHEMA_VERSION)),
        );
        object.insert("id".to_owned(), Value::String(self.id.clone()));
        object.insert("name".to_owned(), Value::String(self.name.clone()));
        object.insert("version".to_owned(), Value::String(self.version.clone()));
        let mut permissions = Vec::new();
        for capability in self.capabilities.entries() {
            match capability {
                Capability::Network { hosts } => {
                    let mut entry = Map::new();
                    entry.insert("capability".to_owned(), Value::String("network".to_owned()));
                    entry.insert(
                        "hosts".to_owned(),
                        Value::Array(hosts.iter().cloned().map(Value::String).collect()),
                    );
                    permissions.push(Value::Object(entry));
                }
                Capability::Filesystem { scope } => {
                    let mut entry = Map::new();
                    entry.insert(
                        "capability".to_owned(),
                        Value::String("filesystem".to_owned()),
                    );
                    entry.insert("scope".to_owned(), Value::String(scope.as_str().to_owned()));
                    permissions.push(Value::Object(entry));
                }
                Capability::Process => {
                    let mut entry = Map::new();
                    entry.insert("capability".to_owned(), Value::String("process".to_owned()));
                    permissions.push(Value::Object(entry));
                }
            }
        }
        object.insert("permissions".to_owned(), Value::Array(permissions));
        Value::Object(object).to_string()
    }
}

/// The keys the schema defines. Anything else is [`ManifestErrorCode::UnknownField`].
const KNOWN_MANIFEST_KEYS: [&str; 5] = ["schema_version", "id", "name", "version", "permissions"];

/// Refuse any key the schema does not define.
fn check_known_keys(object: &Map<String, Value>) -> Result<(), ManifestError> {
    for key in object.keys() {
        if !KNOWN_MANIFEST_KEYS.contains(&key.as_str()) {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::UnknownField,
                untrusted::sanitise_key(key),
            ));
        }
    }
    Ok(())
}

/// Read a required unsigned integer field.
fn required_u64(object: &Map<String, Value>, field: &str) -> Result<u64, ManifestError> {
    match object.get(field) {
        None => Err(ManifestError::with_detail(
            ManifestErrorCode::MissingField,
            field.to_owned(),
        )),
        Some(value) => value.as_u64().ok_or_else(|| {
            ManifestError::with_detail(
                ManifestErrorCode::Malformed,
                format!("{field} must be an unsigned integer"),
            )
        }),
    }
}

/// Read a required string field.
fn required_str<'a>(object: &'a Map<String, Value>, field: &str) -> Result<&'a str, ManifestError> {
    match object.get(field) {
        None => Err(ManifestError::with_detail(
            ManifestErrorCode::MissingField,
            field.to_owned(),
        )),
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(ManifestError::with_detail(
            ManifestErrorCode::Malformed,
            format!("{field} must be a string"),
        )),
    }
}

/// Check `MAJOR.MINOR.PATCH` with numeric parts only.
///
/// Pre-release and build metadata are refused rather than parsed: `1.0.0-beta` and `1.0.0+build`
/// would each need a rule for what they mean for compatibility, and a plugin runtime that guesses
/// is worse than one that says no.
fn parse_version(version: &str) -> Result<(), ManifestError> {
    if version.is_empty() || version.len() > MAX_PLUGIN_VERSION_BYTES {
        return Err(ManifestError::with_detail(
            ManifestErrorCode::InvalidVersion,
            format!("{} bytes, limit {MAX_PLUGIN_VERSION_BYTES}", version.len()),
        ));
    }
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 {
        return Err(ManifestError::with_detail(
            ManifestErrorCode::InvalidVersion,
            "expected MAJOR.MINOR.PATCH",
        ));
    }
    for part in parts {
        if part.is_empty()
            || !part.bytes().all(|byte| byte.is_ascii_digit())
            || part.parse::<u32>().is_err()
        {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::InvalidVersion,
                "every part must be a number that fits in u32",
            ));
        }
    }
    Ok(())
}

/// Parse the `permissions` array into a validated [`CapabilitySet`].
fn parse_permissions(value: &Value) -> Result<CapabilitySet, ManifestError> {
    let Value::Array(entries) = value else {
        return Err(ManifestError::with_detail(
            ManifestErrorCode::Malformed,
            "permissions must be an array",
        ));
    };
    if entries.len() > MAX_MANIFEST_PERMISSIONS {
        return Err(ManifestError::with_detail(
            ManifestErrorCode::TooManyPermissions,
            format!(
                "{} entries, limit {MAX_MANIFEST_PERMISSIONS}",
                entries.len()
            ),
        ));
    }
    let mut capabilities = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let Value::Object(entry) = entry else {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::Malformed,
                format!("permissions[{index}] must be an object"),
            ));
        };
        for key in entry.keys() {
            if !matches!(key.as_str(), "capability" | "hosts" | "scope") {
                return Err(ManifestError::with_detail(
                    ManifestErrorCode::UnknownField,
                    format!("permissions[{index}].{}", untrusted::sanitise_key(key)),
                ));
            }
        }
        let kind = match entry.get("capability") {
            None => {
                return Err(ManifestError::with_detail(
                    ManifestErrorCode::MissingField,
                    format!("permissions[{index}].capability"),
                ));
            }
            Some(Value::String(kind)) => kind.as_str(),
            Some(_) => {
                return Err(ManifestError::with_detail(
                    ManifestErrorCode::Malformed,
                    format!("permissions[{index}].capability must be a string"),
                ));
            }
        };
        let capability = match kind {
            "network" => {
                let hosts = parse_hosts(entry, index)?;
                Capability::Network { hosts }
            }
            "filesystem" => {
                if entry.contains_key("hosts") {
                    return Err(ManifestError::with_detail(
                        ManifestErrorCode::UnknownField,
                        format!("permissions[{index}].hosts is not valid for filesystem"),
                    ));
                }
                let scope = match entry.get("scope") {
                    None => {
                        return Err(ManifestError::with_detail(
                            ManifestErrorCode::MissingField,
                            format!("permissions[{index}].scope"),
                        ));
                    }
                    Some(Value::String(scope)) => scope.as_str(),
                    Some(_) => {
                        return Err(ManifestError::with_detail(
                            ManifestErrorCode::Malformed,
                            format!("permissions[{index}].scope must be a string"),
                        ));
                    }
                };
                let scope = FsScope::parse(scope).ok_or_else(|| {
                    ManifestError::with_detail(
                        ManifestErrorCode::InvalidScope,
                        format!("permissions[{index}].scope"),
                    )
                })?;
                Capability::Filesystem { scope }
            }
            "process" => {
                for key in entry.keys() {
                    if key != "capability" {
                        return Err(ManifestError::with_detail(
                            ManifestErrorCode::UnknownField,
                            format!("permissions[{index}].{}", untrusted::sanitise_key(key)),
                        ));
                    }
                }
                Capability::Process
            }
            other => {
                return Err(ManifestError::with_detail(
                    ManifestErrorCode::UnknownPermission,
                    untrusted::sanitise_key(other),
                ));
            }
        };
        capabilities.push(capability);
    }
    CapabilitySet::try_new(capabilities).map_err(map_capability_error)
}

/// Read and validate the `hosts` array of a `network` permission.
fn parse_hosts(entry: &Map<String, Value>, index: usize) -> Result<Vec<String>, ManifestError> {
    let Some(value) = entry.get("hosts") else {
        return Err(ManifestError::with_detail(
            ManifestErrorCode::MissingField,
            format!("permissions[{index}].hosts"),
        ));
    };
    let Value::Array(hosts) = value else {
        return Err(ManifestError::with_detail(
            ManifestErrorCode::Malformed,
            format!("permissions[{index}].hosts must be an array"),
        ));
    };
    if hosts.len() > MAX_PERMISSION_HOSTS {
        return Err(ManifestError::with_detail(
            ManifestErrorCode::TooManyHosts,
            format!(
                "permissions[{index}] has {} hosts, limit {MAX_PERMISSION_HOSTS}",
                hosts.len()
            ),
        ));
    }
    let mut parsed = Vec::with_capacity(hosts.len());
    for host in hosts {
        let Value::String(host) = host else {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::Malformed,
                format!("permissions[{index}].hosts entries must be strings"),
            ));
        };
        parsed.push(host.clone());
    }
    Ok(parsed)
}

/// Map an untrusted-input refusal onto the manifest vocabulary.
fn map_untrusted(refusal: untrusted::UntrustedInput) -> ManifestError {
    let code = match refusal.kind {
        UntrustedKind::TooDeep => ManifestErrorCode::TooDeep,
        UntrustedKind::StringTooLong => ManifestErrorCode::StringTooLong,
        UntrustedKind::TextTooLong => ManifestErrorCode::TooLarge,
    };
    ManifestError::with_detail(code, refusal.summary())
}

/// Map a capability-set refusal onto the manifest vocabulary.
fn map_capability_error(error: CapabilityError) -> ManifestError {
    match error {
        CapabilityError::TooManyCapabilities => ManifestError::with_detail(
            ManifestErrorCode::TooManyPermissions,
            "too many capabilities",
        ),
        CapabilityError::EmptyNetworkCapability => ManifestError::with_detail(
            ManifestErrorCode::MissingField,
            "network permission has an empty hosts list",
        ),
        CapabilityError::TooManyHosts => {
            ManifestError::with_detail(ManifestErrorCode::TooManyHosts, "too many hosts")
        }
        CapabilityError::InvalidHost => ManifestError::with_detail(
            ManifestErrorCode::InvalidHost,
            "host is not an allowlistable name",
        ),
        CapabilityError::DuplicateCapability => ManifestError::with_detail(
            ManifestErrorCode::DuplicatePermission,
            "the same capability is declared twice",
        ),
    }
}

/// Plugins whose manifest the host grant already permits.
///
/// The registry holds one shared [`CapabilityGrant`] and, per plugin, the declaration that grant
/// was checked against. It has no method that takes a `&mut CapabilityGrant` or returns one, so a
/// plugin cannot widen the ceiling for itself or for anyone else; the only way the ceiling moves
/// is [`Self::new`] at construction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginRegistry {
    grant: CapabilityGrant,
    plugins: BTreeMap<String, PluginManifest>,
}

impl PluginRegistry {
    /// A registry over `grant`, with no plugins.
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            grant,
            plugins: BTreeMap::new(),
        }
    }

    /// The grant every manifest is measured against.
    #[must_use]
    pub fn grant(&self) -> &CapabilityGrant {
        &self.grant
    }

    /// Register a parsed manifest.
    ///
    /// # Errors
    ///
    /// - [`ManifestErrorCode::DuplicatePluginId`] if the id is already registered;
    /// - [`ManifestErrorCode::PermissionNotGranted`] if any declared request is outside the
    ///   grant. The whole plugin is refused: nothing is registered, so a failed registration
    ///   leaves the registry exactly as it was and cannot half-apply a permission set.
    pub fn register(&mut self, manifest: PluginManifest) -> Result<(), ManifestError> {
        if self.plugins.contains_key(manifest.id()) {
            return Err(ManifestError::with_detail(
                ManifestErrorCode::DuplicatePluginId,
                manifest.id().to_owned(),
            ));
        }
        if let Err((label, verdict)) = self.grant.permits(manifest.capabilities()) {
            let code = verdict
                .code()
                .map(|code| code.as_str())
                .unwrap_or("unknown");
            return Err(ManifestError::with_detail(
                ManifestErrorCode::PermissionNotGranted,
                format!("{label} code={code}"),
            ));
        }
        self.plugins.insert(manifest.id().to_owned(), manifest);
        Ok(())
    }

    /// Parse and register in one step, purely.
    ///
    /// # Errors
    ///
    /// Whatever [`PluginManifest::parse`] or [`Self::register`] refuses.
    pub fn register_bytes(&mut self, bytes: &[u8]) -> Result<(), ManifestError> {
        let manifest = PluginManifest::parse(bytes)?;
        self.register(manifest)
    }

    /// The registered manifest for `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&PluginManifest> {
        self.plugins.get(id)
    }

    /// Whether `id` is registered.
    #[must_use]
    pub fn is_registered(&self, id: &str) -> bool {
        self.plugins.contains_key(id)
    }

    /// The permissions in force for `id`: exactly what its manifest declared, which registration
    /// proved is no wider than the grant.
    ///
    /// `None` for an unregistered id — there is no fallback to another plugin's permissions and no
    /// fallback to the grant, because both would hand a plugin something nobody declared.
    #[must_use]
    pub fn effective_permissions(&self, id: &str) -> Option<&CapabilitySet> {
        self.plugins.get(id).map(PluginManifest::capabilities)
    }

    /// How many plugins are registered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    /// Whether no plugin is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// The registered ids, sorted.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.plugins.keys().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{
        "schema_version": 1,
        "id": "web_search",
        "name": "Web Search",
        "version": "0.1.0",
        "permissions": [
            {"capability": "network", "hosts": ["api.github.com"]},
            {"capability": "filesystem", "scope": "scratch"},
            {"capability": "process"}
        ]
    }"#;

    fn parse(text: &str) -> Result<PluginManifest, ManifestError> {
        PluginManifest::parse_str(text)
    }

    #[test]
    fn a_good_manifest_round_trips() {
        let manifest = parse(GOOD).expect("manifest parses");
        assert_eq!(manifest.id(), "web_search");
        assert_eq!(manifest.name(), "Web Search");
        assert_eq!(manifest.version(), "0.1.0");
        assert_eq!(manifest.schema_version(), 1);
        assert_eq!(manifest.capabilities().len(), 3);

        let emitted = manifest.to_json_string();
        let reparsed = PluginManifest::parse(emitted.as_bytes()).expect("reparses");
        assert_eq!(manifest, reparsed);
    }

    #[test]
    fn hostile_documents_are_refused_with_closed_codes() {
        for (text, expected) in [
            ("not json at all", ManifestErrorCode::Malformed),
            ("[]", ManifestErrorCode::Malformed),
            (
                r#"{"schema_version":1,"id":"a","name":"A","version":"1.0.0","extra":1}"#,
                ManifestErrorCode::UnknownField,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"A"}"#,
                ManifestErrorCode::MissingField,
            ),
            (
                r#"{"schema_version":2,"id":"a","name":"A","version":"1.0.0"}"#,
                ManifestErrorCode::UnsupportedSchemaVersion,
            ),
            (
                r#"{"schema_version":1,"id":"Has Space","name":"A","version":"1.0.0"}"#,
                ManifestErrorCode::InvalidId,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"","version":"1.0.0"}"#,
                ManifestErrorCode::InvalidName,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"A","version":"1.0"}"#,
                ManifestErrorCode::InvalidVersion,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"A","version":"1.0.0-beta"}"#,
                ManifestErrorCode::InvalidVersion,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"A","version":"1.0.0","permissions":[{"capability":"shell"}]}"#,
                ManifestErrorCode::UnknownPermission,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"A","version":"1.0.0","permissions":[{"capability":"filesystem","scope":"/"}]}"#,
                ManifestErrorCode::InvalidScope,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"A","version":"1.0.0","permissions":[{"capability":"network","hosts":["127.0.0.1"]}]}"#,
                ManifestErrorCode::InvalidHost,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"A","version":"1.0.0","permissions":[{"capability":"network","hosts":["*.example.com"]}]}"#,
                ManifestErrorCode::InvalidHost,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"A","version":"1.0.0","permissions":[{"capability":"process"},{"capability":"process"}]}"#,
                ManifestErrorCode::DuplicatePermission,
            ),
            (
                r#"{"schema_version":1,"id":"a","name":"A","version":"1.0.0","permissions":[{"capability":"process","extra":true}]}"#,
                ManifestErrorCode::UnknownField,
            ),
        ] {
            let error = parse(text).expect_err(text);
            assert_eq!(error.code(), expected, "{text} -> {error}");
        }
    }

    #[test]
    fn over_long_and_over_deep_documents_are_refused() {
        let oversized = format!(
            r#"{{"schema_version":1,"id":"a","name":"{}","version":"1.0.0"}}"#,
            "a".repeat(MAX_MANIFEST_BYTES)
        );
        assert_eq!(
            parse(&oversized).expect_err("too large").code(),
            ManifestErrorCode::TooLarge
        );

        let deep = format!(
            r#"{{"schema_version":1,"id":"a","name":{},"version":"1.0.0"}}"#,
            "[".repeat(untrusted::MAX_NESTING_DEPTH + 4)
                + &"]".repeat(untrusted::MAX_NESTING_DEPTH + 4)
        );
        assert_eq!(
            parse(&deep).expect_err("too deep").code(),
            ManifestErrorCode::TooDeep
        );

        let absurd = format!(
            r#"{{"schema_version":1,"id":"a","name":{},"version":"1.0.0"}}"#,
            "[".repeat(300) + &"]".repeat(300)
        );
        assert_eq!(
            parse(&absurd).expect_err("parser recursion limit").code(),
            ManifestErrorCode::Malformed
        );

        let long_string = format!(
            r#"{{"schema_version":1,"id":"a","name":"{}","version":"1.0.0"}}"#,
            "n".repeat(untrusted::MAX_STRING_BYTES + 1)
        );
        assert_eq!(
            parse(&long_string).expect_err("string too long").code(),
            ManifestErrorCode::StringTooLong
        );

        let not_utf8 = [0x7b, 0xff, 0x7d];
        assert_eq!(
            PluginManifest::parse(&not_utf8)
                .expect_err("not utf8")
                .code(),
            ManifestErrorCode::NotUtf8
        );
    }

    #[test]
    fn a_manifest_cannot_declare_more_than_the_host_grants() {
        let grant = CapabilityGrant::deny_all()
            .allow_host("api.github.com")
            .expect("rule");
        let mut registry = PluginRegistry::new(grant);
        registry
            .register(parse(GOOD).expect("manifest"))
            .expect_err(
                "filesystem + process are not granted, so the whole manifest must be refused",
            );
        assert!(registry.is_empty(), "a refused manifest must not register");
        assert!(registry.effective_permissions("web_search").is_none());

        let narrow_only = r#"{
            "schema_version": 1,
            "id": "web_search",
            "name": "Web Search",
            "version": "0.1.0",
            "permissions": [{"capability": "network", "hosts": ["api.github.com"]}]
        }"#;
        registry
            .register(parse(narrow_only).expect("manifest"))
            .expect("network only is granted");
        assert_eq!(registry.len(), 1);
        assert_eq!(
            registry
                .effective_permissions("web_search")
                .expect("registered")
                .len(),
            1
        );
    }

    #[test]
    fn two_plugins_do_not_change_each_other() {
        let grant = CapabilityGrant::deny_all()
            .allow_host("api.github.com")
            .expect("rule")
            .allow_scope(FsScope::Scratch);
        let mut registry = PluginRegistry::new(grant);

        let first = r#"{
            "schema_version": 1,
            "id": "first",
            "name": "First",
            "version": "1.0.0",
            "permissions": [{"capability": "network", "hosts": ["api.github.com"]}]
        }"#;
        registry
            .register(parse(first).expect("manifest"))
            .expect("granted");
        let before = registry
            .effective_permissions("first")
            .expect("registered")
            .clone();

        // A second plugin asking for something the grant does not hold is refused, and the first
        // plugin's permissions are untouched.
        let second = r#"{
            "schema_version": 1,
            "id": "second",
            "name": "Second",
            "version": "1.0.0",
            "permissions": [{"capability": "process"}]
        }"#;
        assert_eq!(
            registry
                .register(parse(second).expect("manifest"))
                .expect_err("process is not granted")
                .code(),
            ManifestErrorCode::PermissionNotGranted
        );
        assert_eq!(registry.len(), 1);
        assert_eq!(
            registry.effective_permissions("first").expect("registered"),
            &before
        );
        assert!(!registry.is_registered("second"));
        assert!(registry.effective_permissions("second").is_none());

        // The second plugin, scoped to what it may actually have, registers alongside.
        let second_ok = r#"{
            "schema_version": 1,
            "id": "second",
            "name": "Second",
            "version": "1.0.0",
            "permissions": [{"capability": "filesystem", "scope": "scratch"}]
        }"#;
        registry
            .register(parse(second_ok).expect("manifest"))
            .expect("granted");
        assert_eq!(registry.len(), 2);
        assert_eq!(registry.ids().collect::<Vec<_>>(), ["first", "second"]);
        assert_eq!(
            registry.effective_permissions("first").expect("registered"),
            &before,
            "registering another plugin must not widen or narrow this one"
        );
    }

    #[test]
    fn a_duplicate_id_is_refused() {
        let grant = CapabilityGrant::deny_all()
            .allow_host("api.github.com")
            .expect("rule");
        let mut registry = PluginRegistry::new(grant);
        let manifest = r#"{
            "schema_version": 1,
            "id": "dup",
            "name": "Dup",
            "version": "1.0.0",
            "permissions": [{"capability": "network", "hosts": ["api.github.com"]}]
        }"#;
        registry
            .register(parse(manifest).expect("manifest"))
            .expect("first registers");
        assert_eq!(
            registry
                .register(parse(manifest).expect("manifest"))
                .expect_err("duplicate")
                .code(),
            ManifestErrorCode::DuplicatePluginId
        );
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn the_error_codes_are_a_distinct_closed_set() {
        let mut names: Vec<&str> = ManifestErrorCode::ALL
            .iter()
            .map(|code| code.as_str())
            .collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "codes must be distinct");
        assert!(
            ManifestErrorCode::ALL
                .iter()
                .all(|code| code.as_str().starts_with("manifest_"))
        );
        assert_eq!(
            ManifestError::new(ManifestErrorCode::TooDeep).to_string(),
            "manifest_too_deep"
        );
    }
}
