//! 插件清单（manifest）：对不可信文档做有界、纯粹的解析，外加一个注册表，
//! 只有在宿主授权本就许可清单所声明内容时才接纳该清单（CAP-095）。
//!
//! 插件由一个 JSON 文档描述——即 *manifest*（清单）——它标明插件名称并列出所需的
//! 能力。本模块只解析该文档，别的一概不做：不打开文件、不读取目录、不启动进程。
//! [`PluginManifest::parse`] 接收字节，返回一个值或一个 [`ManifestError`]；正是这份纯粹性
//! 让解析器无需文件系统即可针对恶意输入进行测试，而这一点由 crate 的 `io_free` 边界规则
//! 强制保证，而非仅凭善意。
//!
//! # 文档结构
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
//! `schema_version`、`id`、`name` 和 `version` 为必填；`permissions` 可选，默认为空。其它任何
//! 键都会被拒绝——像 `permission` 这样的拼写错误绝不能悄悄产出一个没有任何权限的插件，
//! 未知键也不能以"它无害"为由被忽略。
//!
//! # 各项上限及其拦截的对象
//!
//! | 上限 | 拦截对象 |
//! | --- | --- |
//! | [`MAX_MANIFEST_BYTES`] | 大到足以在裁决前耗尽内存的文档 |
//! | [`crate::untrusted::MAX_NESTING_DEPTH`] | 会触发递归的深层嵌套文档 |
//! | [`MAX_PERMISSION_HOSTS`] | 长到让裁决变得昂贵的 host 列表 |
//! | [`MAX_MANIFEST_PERMISSIONS`] | 超过一个工具可声明数量的权限列表 |
//! | [`MAX_PLUGIN_ID_BYTES`] etc. | 长到足以模糊日志行的名称、id 或版本号 |
//!
//! 嵌套深度刻意检查两次：`serde_json` 在其自身的递归上限之外会拒绝，
//! [`crate::untrusted::check_value`] 则在 crate 更浅的上限之外拒绝。循环 *结构* 无法用
//! JSON 字节串表达，因此"深度"是此处可触发的该攻击形态；与之对应的重复项是重复的
//! 插件 id，注册表会拒绝它。
//!
//! # 声明不等于授权
//!
//! 解析只表达插件 *想要* 什么。[`PluginRegistry::register`] 随后将声明与宿主机安装的
//! 授权进行核对，只要有任何请求超出授权就拒绝整个插件——不存在部分注册，因为一个拿到
//! 一半权限随后失败的插件会留下无人决定过的状态。注册永不扩大授权：授权在注册表内
//! 共享且不可变（没有任何返回 `&mut` 的访问器），因此一个插件的清单无法改变另一个插件
//! 可做的事，被拒绝的插件也不会让注册表发生任何改变。

use core::fmt;
use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::capability::{
    Capability, CapabilityError, CapabilityGrant, CapabilitySet, FsScope,
    MAX_CAPABILITIES_PER_TOOL, MAX_CAPABILITY_HOSTS,
};
use crate::tool::is_snake_case;
use crate::untrusted::{self, UntrustedKind};

/// 本 crate 唯一理解的清单 schema 版本。
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// 可接受的最长清单文档，单位为字节。
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;

/// 可接受的最长插件 id，单位为字节。
pub const MAX_PLUGIN_ID_BYTES: usize = 64;

/// 可接受的最长插件显示名称，单位为字节。
pub const MAX_PLUGIN_NAME_BYTES: usize = 128;

/// 可接受的最长插件版本字符串，单位为字节。
pub const MAX_PLUGIN_VERSION_BYTES: usize = 32;

/// `permissions` 数组最多可容纳的条目数。
///
/// 刻意与 [`MAX_CAPABILITIES_PER_TOOL`] 取同一数值：清单为每个能力列一条，更长的列表
/// 反正也会被能力集拒绝，而在此处报告则指向文档自身的字段，而非某个下游上限。
pub const MAX_MANIFEST_PERMISSIONS: usize = MAX_CAPABILITIES_PER_TOOL;

/// 一条 `network` 权限最多可列出的 host 数量。
pub const MAX_PERMISSION_HOSTS: usize = MAX_CAPABILITY_HOSTS;

/// 清单被拒绝原因的封闭集合。
///
/// 拼写是契约的一部分：上层依据 code 分支，绝不依赖 detail 文本。code 只增不改——
/// 一个 code 的含义永不改变，也永不复用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ManifestErrorCode {
    /// 文档超过了 [`MAX_MANIFEST_BYTES`]。
    TooLarge,
    /// 文档不是 UTF-8。
    NotUtf8,
    /// 文档不是 JSON，或某个字段的 JSON 类型不对。
    Malformed,
    /// 文档嵌套深度超过 [`crate::untrusted::MAX_NESTING_DEPTH`]。
    TooDeep,
    /// 文档中某个字符串长度超过 [`crate::untrusted::MAX_STRING_BYTES`]。
    StringTooLong,
    /// 出现了本 schema 未定义的键。
    UnknownField,
    /// 缺少一个必填键。
    MissingField,
    /// `id` 不是简短的 snake_case 名称。
    InvalidId,
    /// `name` 为空、过长，或包含控制字符。
    InvalidName,
    /// `version` 不是各段均为数字的 `MAJOR.MINOR.PATCH`。
    InvalidVersion,
    /// `schema_version` 是数字，但不是本 crate 所读取的那个。
    UnsupportedSchemaVersion,
    /// 权限条目多于 [`MAX_MANIFEST_PERMISSIONS`] 个。
    TooManyPermissions,
    /// `capability` 值不是 `network`、`filesystem` 或 `process`。
    UnknownPermission,
    /// `filesystem` 权限的 `scope` 不是已知的范围。
    InvalidScope,
    /// `network` 权限列出的 host 数量超过 [`MAX_PERMISSION_HOSTS`] 个。
    TooManyHosts,
    /// 网络层拒绝的 host（IP 字面量、本机名、通配符、非 ASCII、格式错误）。
    InvalidHost,
    /// 同一能力（或同一 filesystem 范围）出现了两次。
    DuplicatePermission,
    /// 声明了一项宿主授权并不许可的权限。
    PermissionNotGranted,
    /// 该 id 的插件已注册。
    DuplicatePluginId,
}

impl ManifestErrorCode {
    /// 全部 code，按声明顺序。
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

    /// 用于审计文本及供调用方使用的稳定小写名称。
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

/// 一次清单拒绝：一个封闭的 [`ManifestErrorCode`]，外加（可选的）有界上下文。
///
/// 形态沿用 crate 既有的 `ToolError`：code 稳定且可匹配，detail 供人阅读，并会被截断，
/// 以免一份坏文档往日志里写入无界的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError {
    code: ManifestErrorCode,
    detail: Option<String>,
}

impl ManifestError {
    /// 不带上下文的拒绝。
    #[must_use]
    pub const fn new(code: ManifestErrorCode) -> Self {
        Self { code, detail: None }
    }

    /// 带上下文的拒绝。
    #[must_use]
    pub fn with_detail(code: ManifestErrorCode, detail: impl Into<String>) -> Self {
        let detail: String = detail.into();
        let detail = if detail.len() > MAX_ERROR_DETAIL_BYTES {
            // 在字符边界处截断，以保证消息仍是合法文本。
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

    /// 封闭的 code。
    #[must_use]
    pub const fn code(&self) -> ManifestErrorCode {
        self.code
    }

    /// 有界的人类可读上下文（若存在）。
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }
}

/// 追加到 [`ManifestError`] 的最长上下文，单位为字节。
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

/// 一份解析完成的插件清单：插件的身份及其声明所需的内容。
///
/// 无法构造一个跳过校验的实例：字段是私有的，唯一的构造入口是 [`Self::parse`] 和
/// [`Self::parse_str`]。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginManifest {
    id: String,
    name: String,
    version: String,
    capabilities: CapabilitySet,
}

impl PluginManifest {
    /// 从字节纯粹地解析一份清单。
    ///
    /// # Errors
    ///
    /// 返回一个 [`ManifestError`]。检查顺序固定：大小、UTF-8、JSON、深度与字符串上限、
    /// schema，然后是权限列表。每一处失败都会指明相应字段。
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

    /// 从文本纯粹地解析一份清单。
    ///
    /// # Errors
    ///
    /// 同 [`Self::parse`]。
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

    /// 解析来源文档的 schema 版本。恒为 [`MANIFEST_SCHEMA_VERSION`]，
    /// 因为任何其它值都会被拒绝。
    #[must_use]
    pub const fn schema_version(&self) -> u32 {
        MANIFEST_SCHEMA_VERSION
    }

    /// 插件 id：简短、snake_case，在注册表内唯一。
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// 显示名称。
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 按原样书写的 `MAJOR.MINOR.PATCH` 版本字符串。
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// 插件声明其所需的内容。这不是授权：见 [`PluginRegistry::register`]。
    #[must_use]
    pub fn capabilities(&self) -> &CapabilitySet {
        &self.capabilities
    }

    /// 输出本清单的规范文档。
    ///
    /// 解析其输出会得到相等的清单，这一点有测试覆盖；提供该输出函数，是为了让往返
    /// （round-trip）成为类型本身的属性，而非调用方只能寄希望的事。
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

/// schema 定义的键。其它任何键都视为 [`ManifestErrorCode::UnknownField`]。
const KNOWN_MANIFEST_KEYS: [&str; 5] = ["schema_version", "id", "name", "version", "permissions"];

/// 拒绝 schema 未定义的任何键。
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

/// 读取一个必填的无符号整数字段。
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

/// 读取一个必填的字符串字段。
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

/// 校验仅含数字部分的 `MAJOR.MINOR.PATCH`。
///
/// 预发布和构建元数据一律拒绝而非解析：`1.0.0-beta` 与 `1.0.0+build` 各自都需要
/// 一条规则来说明它们对兼容性意味着什么，而一个靠猜的插件运行时比一个直接说不的更糟。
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

/// 将 `permissions` 数组解析为经过校验的 [`CapabilitySet`]。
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

/// 读取并校验 `network` 权限的 `hosts` 数组。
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

/// 将不可信输入拒绝映射为清单的术语体系。
fn map_untrusted(refusal: untrusted::UntrustedInput) -> ManifestError {
    let code = match refusal.kind {
        UntrustedKind::TooDeep => ManifestErrorCode::TooDeep,
        UntrustedKind::StringTooLong => ManifestErrorCode::StringTooLong,
        UntrustedKind::TextTooLong => ManifestErrorCode::TooLarge,
    };
    ManifestError::with_detail(code, refusal.summary())
}

/// 将能力集拒绝映射为清单的术语体系。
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

/// 持有宿主授权本就许可其清单的插件。
///
/// 注册表持有一份共享的 [`CapabilityGrant`]，并为每个插件保存授权被核对时所依据的声明。
/// 它没有任何接收或返回 `&mut CapabilityGrant` 的方法，因此插件无法为自己或他人抬高上限；
/// 上限唯一的变动途径是在构造时调用 [`Self::new`]。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginRegistry {
    grant: CapabilityGrant,
    plugins: BTreeMap<String, PluginManifest>,
}

impl PluginRegistry {
    /// 基于 `grant`、不含任何插件的注册表。
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            grant,
            plugins: BTreeMap::new(),
        }
    }

    /// 所有清单据此衡量的授权。
    #[must_use]
    pub fn grant(&self) -> &CapabilityGrant {
        &self.grant
    }

    /// 注册一份已解析的清单。
    ///
    /// # Errors
    ///
    /// - 若 id 已注册，返回 [`ManifestErrorCode::DuplicatePluginId`]；
    /// - 若有任何声明的请求超出授权，返回 [`ManifestErrorCode::PermissionNotGranted`]。
    ///   整个插件会被拒绝：什么都不注册，因此失败的注册不会改变注册表，也不会半途应用
    ///   一套权限。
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

    /// 一步完成解析与注册，纯粹进行。
    ///
    /// # Errors
    ///
    /// 由 [`PluginManifest::parse`] 或 [`Self::register`] 拒绝的任何原因。
    pub fn register_bytes(&mut self, bytes: &[u8]) -> Result<(), ManifestError> {
        let manifest = PluginManifest::parse(bytes)?;
        self.register(manifest)
    }

    /// `id` 对应的已注册清单。
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&PluginManifest> {
        self.plugins.get(id)
    }

    /// `id` 是否已注册。
    #[must_use]
    pub fn is_registered(&self, id: &str) -> bool {
        self.plugins.contains_key(id)
    }

    /// `id` 当前生效的权限：恰好是其清单所声明的内容，注册已证明它不超过授权。
    ///
    /// 对于未注册的 id 返回 `None`——不会回退到另一个插件的权限，也不会回退到授权，
    /// 因为两者都会给插件一些无人声明过的东西。
    #[must_use]
    pub fn effective_permissions(&self, id: &str) -> Option<&CapabilitySet> {
        self.plugins.get(id).map(PluginManifest::capabilities)
    }

    /// 已注册插件的数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    /// 是否没有任何插件注册。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// 已注册的 id，已排序。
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

        // 第二个插件请求授权未持有的东西会被拒绝，第一个插件的权限不受影响。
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

        // 第二个插件按其实际可拥有的范围限定后，也一并注册。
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
