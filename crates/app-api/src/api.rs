//! The application API: the only surface the Tauri layer and the headless runner
//! are allowed to call.
//!
//! Design rule: these functions are synchronous and pure with respect to the
//! process. They take every ambient input (`data_dir`, `correlation_id`) as a
//! parameter so they can be unit-tested with no Tauri, no filesystem, no runtime.

use crate::dto::{AppInfoDto, AppInfoRequest, ViewMode};
use crate::error::{ApiError, ErrorCode};

/// Contract version of the generated TypeScript bindings.
pub const CONTRACT_VERSION: &str = "0.1.0";

/// Version of the on-disk state schema. Bumped only by a migration.
pub const SCHEMA_VERSION: u32 = 1;

/// Resolve the app info for a validated request.
///
/// This is the first vertical slice: it proves the chain
/// Rust DTO -> generated TS -> typed invoke -> typed error, including the
/// negative path (unknown `view_mode` must be `INVALID_ARGUMENT`).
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
        // The message must name the offending value, otherwise support cannot debug it.
        assert!(err.message.contains("wizard"));
    }

    #[test]
    fn rejects_empty_data_dir() {
        let request = AppInfoRequest::default();
        let err = get_app_info(&request, "corr-3", "0.1.0", "  ").expect_err("must fail");
        assert_eq!(err.code, ErrorCode::Internal);
    }
}
