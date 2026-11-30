//! 进程级访问角色（OPEN-48 的权限分级 v1）。
//!
//! 这不是用户数据库，也不是登录系统：它只回答“这个进程被允许做什么”，身份由启动它的人
//! 通过环境变量声明。默认是 `operator`，与没有权限模型之前的行为一致；显式设为
//! `observer` 时，命令、推进与建世界都被拒绝。
//!
//! 角色没有持久化到世界：同一条世界可以被一个 operator 进程写、被另一个 observer 进程
//! 读。多用户身份目录、每用户密钥、审计“谁提交了什么”仍是 OPEN-48 的剩余项。

use crate::error::{ApiError, ErrorCode};

/// 访问角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// 只读：可以打开、投影、读层视图，不能提交命令、推进或建世界。
    Observer,
    /// 读写：本机默认角色，拥有全部既有入口。
    Operator,
}

impl Role {
    /// 从环境变量值解析；大小写不敏感，前后空白忽略。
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

/// 声明角色所用的环境变量。
pub const ACCESS_ROLE_ENV: &str = "WORLD_ACCESS_ROLE";

/// 当前进程的角色。
///
/// 未设置时回退到 [`Role::Operator`]：既有 CLI、Studio 与测试不需要额外配置。
/// 显式设置但无法识别时按 [`Role::Observer`] 处理（失败关闭），避免拼写错误把
/// 一个本想只读的部署变成可写；此时写入口会以 `PERMISSION_DENIED` 报出。
#[must_use]
pub fn current_role() -> Role {
    match std::env::var(ACCESS_ROLE_ENV) {
        Ok(text) => Role::parse(&text).unwrap_or(Role::Observer),
        Err(_) => Role::Operator,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
