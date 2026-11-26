//! Wire DTOs. Everything here is generated into TypeScript, so field names and
//! optionality are part of the contract with the UI.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Which execution mode the caller asked for.
///
/// Kept as a Rust enum (not a bool) because the UI and the headless runner need
/// different capability sets, and adding a third mode must not break the wire type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    /// Full desktop studio: all local capabilities enabled.
    Studio,
    /// Headless / CI: no window, no model sidecar.
    Headless,
}

impl ViewMode {
    /// Parsed from the raw command argument, so unknown values must be a hard,
    /// stable error rather than a silent default.
    pub fn parse(value: &str) -> Option<ViewMode> {
        match value {
            "studio" => Some(ViewMode::Studio),
            "headless" => Some(ViewMode::Headless),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            ViewMode::Studio => "studio",
            ViewMode::Headless => "headless",
        }
    }
}

/// What the UI needs on first paint: versions for the "ready" probe, the resolved
/// data directory for support, and the correlation id of this call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AppInfoDto {
    pub app_version: String,
    pub contract_version: String,
    pub schema_version: u32,
    pub data_dir: String,
    pub correlation_id: String,
    pub view_mode: ViewMode,
}

/// Request envelope for `get_app_info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AppInfoRequest {
    /// Raw mode string; validated in the API layer so the failure is a stable
    /// `INVALID_ARGUMENT` instead of a serde parse error.
    pub view_mode: String,
}

impl Default for AppInfoRequest {
    fn default() -> Self {
        AppInfoRequest {
            view_mode: ViewMode::Studio.as_str().to_string(),
        }
    }
}
