//! 线上 DTO。这里的全部内容都会生成进 TypeScript，所以字段名与
//! 可选性是与 UI 契约的一部分。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 调用方要求的是哪种执行模式。
///
/// 保留为 Rust 枚举（而不是 bool），因为 UI 与无头 runner 需要
/// 不同的能力集合，而加第三种模式又不得破坏线上类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    /// 完整的桌面 studio：所有本地能力都启用。
    Studio,
    /// 无头 / CI：没有窗口，没有 model sidecar。
    Headless,
}

impl ViewMode {
    /// 从原始命令参数解析，所以未知取值必须是硬性的、
    /// 稳定的错误，而不是悄悄取默认值。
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

/// UI 首帧绘制所需要的东西："ready" 探测用的版本号、解析出的
/// 供支持使用的 data 目录，以及这次调用的 correlation id。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AppInfoDto {
    pub app_version: String,
    pub contract_version: String,
    pub schema_version: u32,
    pub data_dir: String,
    pub correlation_id: String,
    pub view_mode: ViewMode,
}

/// `get_app_info` 的请求信封。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AppInfoRequest {
    /// 原始模式字符串；在 API 层校验，这样失败就是一个稳定的
    /// `INVALID_ARGUMENT`，而不是 serde 解析错误。
    pub view_mode: String,
}

impl Default for AppInfoRequest {
    fn default() -> Self {
        AppInfoRequest {
            view_mode: ViewMode::Studio.as_str().to_string(),
        }
    }
}
