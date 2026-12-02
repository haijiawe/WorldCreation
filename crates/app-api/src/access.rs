//! 本地访问身份与角色（OPEN-48 的权限分级 v2）。
//!
//! R63 只有进程级角色：环境变量 `WORLD_ACCESS_ROLE=observer` 让整个进程只读。
//! 它不能回答“是谁提交的”，也不能让同一个进程里两个用户有不同的角色。本模块补的是
//! **世界本地**的用户目录：
//!
//! - `<world>/access/users.json` 保存用户名、角色与 token 的 BLAKE3 摘要；
//! - `WORLD_ACCESS_USER` 声明身份，`WORLD_ACCESS_TOKEN` 提供凭据；
//! - 文件不存在时保持 R63 兼容：`WORLD_ACCESS_USER`（缺省 `local`）+
//!   `WORLD_ACCESS_ROLE`（缺省 `operator`），`authenticated=false`。
//!
//! 这不是 OAuth、中心化用户库或网络认证。它只保护本机世界目录：能改
//! `users.json` 的人本来就能改世界文件。审计“谁提交了什么”由
//! `world_store::CommandActorLog` 承担，身份本身不进入世界状态，也不改快照。
//!
//! 文件存在时任何失败都按 `observer` 处理（失败关闭）：缺 token、未知用户、错 token、
//! 坏 JSON 都得到 `PERMISSION_DENIED`，不会回退到环境变量角色。拼错配置不应把一个
//! 只读部署悄悄变成可写。

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use world_store::WorldPaths;

use crate::error::{ApiError, ErrorCode};

/// 访问角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// 只读：可以打开、投影、读层视图，不能提交命令、推进或建世界。
    Observer,
    /// 读写：拥有全部既有写入口。
    Operator,
}

impl Role {
    /// 从环境变量值或用户目录解析；大小写不敏感，前后空白忽略。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "observer" | "read-only" | "readonly" => Some(Self::Observer),
            "operator" | "owner" | "write" => Some(Self::Operator),
            _ => None,
        }
    }

    /// 稳定文本名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Observer => "observer",
            Self::Operator => "operator",
        }
    }

    /// 是否可以改变世界（提交命令、推进、建世界）。
    #[must_use]
    pub const fn can_write(self) -> bool {
        matches!(self, Self::Operator)
    }
}

/// 声明角色所用的环境变量（R63 兼容路径）。
pub const ACCESS_ROLE_ENV: &str = "WORLD_ACCESS_ROLE";

/// 声明用户名的环境变量。
pub const ACCESS_USER_ENV: &str = "WORLD_ACCESS_USER";

/// 声明 token 的环境变量；只在世界有 `access/users.json` 时使用。
pub const ACCESS_TOKEN_ENV: &str = "WORLD_ACCESS_TOKEN";

/// 用户目录的 schema 版本。
pub const ACCESS_SCHEMA_VERSION: u32 = 1;

/// token 最短长度；更短的 token 不允许写进用户目录。
pub const MIN_TOKEN_LEN: usize = 16;

/// 已认证或兼容路径上的身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// 用户名；兼容路径缺省为 `local`。
    pub name: String,
    /// 解析后的角色。
    pub role: Role,
    /// 是否经过 `access/users.json` 的 token 校验。
    pub authenticated: bool,
}

impl Identity {
    /// 构造兼容路径身份（没有用户目录时的行为）。
    #[must_use]
    pub fn legacy(role: Role) -> Self {
        Self::legacy_named(
            std::env::var(ACCESS_USER_ENV).unwrap_or_else(|_| "local".to_owned()),
            role,
        )
    }

    /// 用显式名字构造兼容路径身份；测试与调用方无需改环境变量。
    #[must_use]
    pub fn legacy_named(name: impl Into<String>, role: Role) -> Self {
        Self {
            name: name.into(),
            role,
            authenticated: false,
        }
    }

    /// 是否允许写世界。
    #[must_use]
    pub const fn can_write(&self) -> bool {
        self.role.can_write()
    }
}

/// 用户目录中的一条记录。只保存 token 摘要，不保存 token。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessUser {
    name: String,
    role: String,
    token_blake3: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessDirectory {
    schema_version: u32,
    users: Vec<AccessUser>,
}

/// 用户目录的读写错误。
#[derive(Debug, thiserror::Error)]
pub enum AccessError {
    /// 文件系统读写失败。
    #[error("访问目录 IO 失败：{0}")]
    Io(#[from] std::io::Error),
    /// JSON 结构或版本不合法。
    #[error("访问目录格式错误：{0}")]
    Format(String),
    /// 用户名、角色或 token 不合法。
    #[error("访问目录参数不合法：{0}")]
    Invalid(String),
    /// 用户名已存在。
    #[error("用户 {0} 已存在")]
    Duplicate(String),
}

/// 用户目录的只读摘要；不包含摘要值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccessUserView {
    /// 用户名。
    pub name: String,
    /// 角色文本。
    pub role: String,
}

/// 当前进程在没有世界目录时的身份；供直接调用库入口的旧代码使用。
#[must_use]
pub fn current_identity() -> Identity {
    Identity::legacy(current_role())
}

/// 当前进程的 R63 兼容角色。
///
/// 未设置时回退到 [`Role::Operator`]；显式设置但无法识别时按 [`Role::Observer`]
/// 处理（失败关闭），避免拼写错误把只读部署变成可写。
#[must_use]
pub fn current_role() -> Role {
    match std::env::var(ACCESS_ROLE_ENV) {
        Ok(text) => Role::parse(&text).unwrap_or(Role::Observer),
        Err(_) => Role::Operator,
    }
}

/// 用户目录路径。
#[must_use]
pub fn users_path(world_root: &Path) -> PathBuf {
    WorldPaths::new(world_root).access_users()
}

/// 计算 token 的 BLAKE3 十六进制摘要。
#[must_use]
pub fn token_digest(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

/// 解析世界身份。
///
/// 文件不存在：兼容路径，名字取 `WORLD_ACCESS_USER`（缺省 `local`），角色取
/// `WORLD_ACCESS_ROLE`（缺省 operator）。
///
/// 文件存在：必须同时提供 `WORLD_ACCESS_USER` 与 `WORLD_ACCESS_TOKEN`，用户名必须
/// 存在，token 摘要必须匹配；任何失败都返回 `PERMISSION_DENIED`，不回退。
///
/// # Errors
///
/// 用户目录损坏、缺凭据、未知用户或 token 不匹配时返回 `PermissionDenied`。
pub fn resolve_identity(world_root: &Path, correlation_id: &str) -> Result<Identity, ApiError> {
    resolve_identity_with(
        world_root,
        std::env::var(ACCESS_USER_ENV).ok().as_deref(),
        std::env::var(ACCESS_TOKEN_ENV).ok().as_deref(),
        current_role(),
        correlation_id,
    )
}

/// 可测试的身份解析入口：凭据与兼容角色由调用方显式传入。
///
/// # Errors
///
/// 与 [`resolve_identity`] 相同。
pub fn resolve_identity_with(
    world_root: &Path,
    user: Option<&str>,
    token: Option<&str>,
    fallback_role: Role,
    correlation_id: &str,
) -> Result<Identity, ApiError> {
    let path = users_path(world_root);
    let directory = match read_directory(&path) {
        Ok(Some(directory)) => directory,
        Ok(None) => {
            return Ok(Identity::legacy_named(
                user.unwrap_or("local").to_owned(),
                fallback_role,
            ));
        }
        Err(error) => {
            return Err(auth_failed(
                format!("the world's access directory is not readable: {error}"),
                correlation_id,
            ));
        }
    };
    let Some(user) = user.filter(|name| !name.trim().is_empty()) else {
        return Err(auth_failed(
            format!("{ACCESS_USER_ENV} is required while access/users.json exists"),
            correlation_id,
        ));
    };
    let Some(token) = token.filter(|token| !token.is_empty()) else {
        return Err(auth_failed(
            format!("{ACCESS_TOKEN_ENV} is required while access/users.json exists"),
            correlation_id,
        ));
    };
    let Some(record) = directory.users.iter().find(|record| record.name == user) else {
        return Err(auth_failed(
            "the supplied credentials do not identify a known user",
            correlation_id,
        ));
    };
    if !constant_time_eq(
        token_digest(token).as_bytes(),
        record.token_blake3.as_bytes(),
    ) {
        return Err(auth_failed(
            "the supplied credentials do not match this user",
            correlation_id,
        ));
    }
    let role = Role::parse(&record.role).ok_or_else(|| {
        auth_failed(
            format!("user {user} has an unrecognised role; refusing to guess"),
            correlation_id,
        )
    })?;
    Ok(Identity {
        name: user.to_owned(),
        role,
        authenticated: true,
    })
}

/// 拒绝一次越权写入。
#[must_use]
pub fn denied(role: Role, action: &str, correlation_id: &str) -> ApiError {
    ApiError::new(
        ErrorCode::PermissionDenied,
        format!(
            "role {} is not allowed to {action}; start the process with {ACCESS_ROLE_ENV}=operator",
            role.as_str()
        ),
        correlation_id,
    )
}

/// 用身份拒绝一次越权写入；消息带用户名与角色，不带凭据。
#[must_use]
pub fn denied_identity(identity: &Identity, action: &str, correlation_id: &str) -> ApiError {
    ApiError::new(
        ErrorCode::PermissionDenied,
        format!(
            "user {} ({}) is not allowed to {action}",
            identity.name,
            identity.role.as_str()
        ),
        correlation_id,
    )
}

fn auth_failed(detail: impl Into<String>, correlation_id: &str) -> ApiError {
    ApiError::new(
        ErrorCode::PermissionDenied,
        format!(
            "authentication failed: {}; provide {ACCESS_USER_ENV} and {ACCESS_TOKEN_ENV} for this world",
            detail.into()
        ),
        correlation_id,
    )
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut different = 0u8;
    for (a, b) in left.iter().zip(right) {
        different |= a ^ b;
    }
    different == 0
}

fn read_directory(path: &Path) -> Result<Option<AccessDirectory>, AccessError> {
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(path)?;
    let directory: AccessDirectory =
        serde_json::from_slice(&bytes).map_err(|error| AccessError::Format(error.to_string()))?;
    if directory.schema_version != ACCESS_SCHEMA_VERSION {
        return Err(AccessError::Format(format!(
            "不支持的 schema_version {}，本版本只读 {ACCESS_SCHEMA_VERSION}",
            directory.schema_version
        )));
    }
    Ok(Some(directory))
}

/// 初始化一个空用户目录；文件已存在时保持原样。
///
/// # Errors
///
/// IO 或父目录创建失败时返回 [`AccessError`]。
pub fn init_users(world_root: &Path) -> Result<PathBuf, AccessError> {
    let path = users_path(world_root);
    if path.exists() {
        return Ok(path);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let directory = AccessDirectory {
        schema_version: ACCESS_SCHEMA_VERSION,
        users: Vec::new(),
    };
    write_directory(&path, &directory)?;
    Ok(path)
}

/// 列出用户与角色；不返回 token 摘要。
///
/// # Errors
///
/// 文件损坏或 IO 失败时返回 [`AccessError`]。
pub fn list_users(world_root: &Path) -> Result<Vec<AccessUserView>, AccessError> {
    let path = users_path(world_root);
    let Some(directory) = read_directory(&path)? else {
        return Ok(Vec::new());
    };
    Ok(directory
        .users
        .into_iter()
        .map(|user| AccessUserView {
            name: user.name,
            role: user.role,
        })
        .collect())
}

/// 添加或替换一个用户，返回写入的 token 摘要。
///
/// 同名用户会被替换（用于轮换 token 或改角色），不会产生两条同名记录；
/// 返回值不含 token 本身，调用方应把 token 交给用户后丢弃。
///
/// # Errors
///
/// 名字/角色/token 不合法或 IO 失败时返回 [`AccessError`]。
pub fn add_user(
    world_root: &Path,
    name: &str,
    role: Role,
    token: &str,
) -> Result<String, AccessError> {
    if name.trim().is_empty() || name.len() > 64 || !name.chars().all(is_user_char) {
        return Err(AccessError::Invalid(
            "用户名必须为 1..=64 个字母、数字、下划线、点或连字符".to_owned(),
        ));
    }
    if token.len() < MIN_TOKEN_LEN {
        return Err(AccessError::Invalid(format!(
            "token 至少需要 {MIN_TOKEN_LEN} 个字符"
        )));
    }
    let path = users_path(world_root);
    let mut directory = read_directory(&path)?.unwrap_or(AccessDirectory {
        schema_version: ACCESS_SCHEMA_VERSION,
        users: Vec::new(),
    });
    let digest = token_digest(token);
    let record = AccessUser {
        name: name.to_owned(),
        role: role.as_str().to_owned(),
        token_blake3: digest.clone(),
    };
    if let Some(existing) = directory.users.iter_mut().find(|user| user.name == name) {
        *existing = record;
    } else {
        directory.users.push(record);
    }
    directory
        .users
        .sort_by(|left, right| left.name.cmp(&right.name));
    write_directory(&path, &directory)?;
    Ok(digest)
}

fn write_directory(path: &Path, directory: &AccessDirectory) -> Result<(), AccessError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(directory)
        .map_err(|error| AccessError::Format(error.to_string()))?;
    fs::write(path, format!("{text}\n"))?;
    Ok(())
}

fn is_user_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

    fn scratch(label: &str) -> PathBuf {
        let seq = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("wc-access-{label}-{}-{seq}", std::process::id()));
        fs::create_dir_all(&root).expect("创建临时目录");
        root
    }

    #[test]
    fn roles_parse_case_insensitively_and_reject_unknown_values() {
        assert_eq!(Role::parse("observer"), Some(Role::Observer));
        assert_eq!(Role::parse(" OPERATOR "), Some(Role::Operator));
        assert_eq!(Role::parse("owner"), Some(Role::Operator));
        assert_eq!(Role::parse("admin"), None);
    }

    #[test]
    fn only_operator_can_write() {
        assert!(!Role::Observer.can_write());
        assert!(Role::Operator.can_write());
    }

    #[test]
    fn a_missing_file_keeps_the_legacy_process_role() {
        let root = scratch("legacy");
        let identity =
            resolve_identity_with(&root, None, None, Role::Observer, "corr").expect("legacy");
        assert_eq!(identity.name, "local");
        assert_eq!(identity.role, Role::Observer);
        assert!(!identity.authenticated);
    }

    #[test]
    fn token_authentication_controls_the_role_and_rejects_bad_credentials() {
        let root = scratch("token");
        add_user(&root, "alice", Role::Operator, "alice-token-0123456").expect("add alice");
        add_user(&root, "bob", Role::Observer, "bob-token-012345678").expect("add bob");

        let alice = resolve_identity_with(
            &root,
            Some("alice"),
            Some("alice-token-0123456"),
            Role::Observer,
            "corr",
        )
        .expect("alice");
        assert_eq!(alice.role, Role::Operator);
        assert!(alice.authenticated);

        let bob = resolve_identity_with(
            &root,
            Some("bob"),
            Some("bob-token-012345678"),
            Role::Operator,
            "corr",
        )
        .expect("bob");
        assert_eq!(bob.role, Role::Observer);
        assert!(bob.authenticated);

        for (user, token) in [
            (Some("alice"), Some("wrong-token-012345")),
            (Some("alice"), None),
            (None, Some("alice-token-0123456")),
            (Some("mallory"), Some("alice-token-0123456")),
        ] {
            let error = resolve_identity_with(&root, user, token, Role::Operator, "corr")
                .expect_err("must fail closed");
            assert_eq!(error.code, ErrorCode::PermissionDenied);
        }
    }

    #[test]
    fn adding_a_user_is_idempotent_and_never_stores_the_token() {
        let root = scratch("add");
        let digest =
            add_user(&root, "alice", Role::Operator, "alice-token-0123456").expect("first");
        let second =
            add_user(&root, "alice", Role::Observer, "alice-token-0123456").expect("replace");
        assert_eq!(digest, second);
        let users = list_users(&root).expect("list");
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].role, "observer");
        let text = fs::read_to_string(users_path(&root)).expect("read");
        assert!(!text.contains("alice-token-0123456"), "明文 token 不能落盘");
        assert!(text.contains(&digest));
    }

    #[test]
    fn invalid_names_and_short_tokens_are_refused() {
        let root = scratch("invalid");
        for (name, token) in [
            ("", "alice-token-0123456"),
            ("has space", "alice-token-0123456"),
            ("alice", "short"),
        ] {
            let error = add_user(&root, name, Role::Operator, token).expect_err("must reject");
            assert!(matches!(error, AccessError::Invalid(_)), "{error}");
        }
    }

    #[test]
    fn a_corrupt_file_fails_closed_instead_of_falling_back() {
        let root = scratch("corrupt");
        let path = users_path(&root);
        fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        fs::write(&path, b"not json").expect("write");
        let error = resolve_identity_with(
            &root,
            Some("alice"),
            Some("alice-token-0123456"),
            Role::Operator,
            "corr",
        )
        .expect_err("must not fall back");
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        assert!(error.message.contains("access directory"));
    }
}
