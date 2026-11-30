//! 应用 API：Tauri 层与无头 runner
//! 允许调用的唯一表面。
//!
//! 设计规则：这些函数是同步的，并且对
//! 进程而言是纯的。它们把每个环境输入（`data_dir`、`correlation_id`）当作一个
//! 参数，因此可以在没有 Tauri、没有文件系统、没有 runtime 的情况下做单元测试。

use crate::dto::{AppInfoDto, AppInfoRequest, ViewMode};
use crate::error::{ApiError, ErrorCode};

/// 生成的 TypeScript 绑定的契约版本。
pub const CONTRACT_VERSION: &str = "0.1.0";

/// 磁盘上状态 schema 的版本。只有迁移才会提升它。
pub const SCHEMA_VERSION: u32 = 1;

/// 为一条已校验的请求解析 app info。
///
/// 这是第一块纵向切片：它证明了整条链路
/// Rust DTO -> 生成的 TS -> 类型化 invoke -> 类型化错误，包括
/// 负面路径（未知的 `view_mode` 必须是 `INVALID_ARGUMENT`）。
pub fn get_app_info(
    request: &AppInfoRequest,
    correlation_id: &str,
    app_version: &str,
    data_dir: &str,
) -> Result<AppInfoDto, ApiError> {
    let view_mode = ViewMode::parse(&request.view_mode).ok_or_else(|| {
        ApiError::invalid_argument(
            format!(
                "unknown view_mode {:?}; expected one of [\"studio\", \"headless\"]",
                request.view_mode
            ),
            correlation_id,
        )
    })?;

    if data_dir.trim().is_empty() {
        return Err(ApiError::new(
            ErrorCode::Internal,
            "resolved data_dir is empty",
            correlation_id,
        ));
    }

    Ok(AppInfoDto {
        app_version: app_version.to_string(),
        contract_version: CONTRACT_VERSION.to_string(),
        schema_version: SCHEMA_VERSION,
        data_dir: data_dir.to_string(),
        correlation_id: correlation_id.to_string(),
        view_mode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_info_for_studio() {
        let request = AppInfoRequest {
            view_mode: "studio".to_string(),
        };
        let info = get_app_info(&request, "corr-1", "0.1.0", "C:\\data").expect("ok");
        assert_eq!(info.view_mode, ViewMode::Studio);
        assert_eq!(info.schema_version, SCHEMA_VERSION);
        assert_eq!(info.contract_version, CONTRACT_VERSION);
        assert_eq!(info.correlation_id, "corr-1");
        assert_eq!(info.data_dir, "C:\\data");
    }

    #[test]
    fn rejects_unknown_view_mode_with_stable_code() {
        let request = AppInfoRequest {
            view_mode: "wizard".to_string(),
        };
        let err = get_app_info(&request, "corr-2", "0.1.0", "C:\\data").expect_err("must fail");
        assert_eq!(err.code, ErrorCode::InvalidArgument);
        assert_eq!(err.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(err.correlation_id, "corr-2");
        // 消息必须点名出问题的那个值，否则支持人员无法调试它。
        assert!(err.message.contains("wizard"));
    }

    #[test]
    fn rejects_empty_data_dir() {
        let request = AppInfoRequest::default();
        let err = get_app_info(&request, "corr-3", "0.1.0", "  ").expect_err("must fail");
        assert_eq!(err.code, ErrorCode::Internal);
    }
}
