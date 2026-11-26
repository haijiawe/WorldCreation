//! 命盘计算的错误类型。

use world_domain::CalendarError;

/// 计算失败的原因。
///
/// 契约 §5 冻结的四个变体；字段名与顺序不得改动。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FateError {
    /// 东经毫度越出 `[-180_000, 180_000]`。**不做夹取**，直接报错。
    #[error("east longitude {value} milli-degrees is outside [-180000, 180000]")]
    InvalidLongitude {
        /// 越界的输入值（毫度）。
        value: i32,
    },
    /// 北纬毫度越出 `[-90_000, 90_000]`。**不做夹取**，直接报错。
    #[error("north latitude {value} milli-degrees is outside [-90000, 90000]")]
    InvalidLatitude {
        /// 越界的输入值（毫度）。
        value: i32,
    },
    /// `WorldClock` / `LocalDateTime` 自身不合法或越界（世界域已有错误原样上抛）。
    #[error(transparent)]
    Calendar(#[from] CalendarError),
    /// 本切片未实现该特性（如非 24 小时制世界的节气排盘）。
    #[error("fate feature not implemented in this slice: {feature}")]
    NotImplemented {
        /// 未实现特性的稳定标识（英文短语，便于测试断言）。
        feature: &'static str,
    },
}
