//! `diagnostics.enabled` 开关（CAP-114）。
//!
//! 诊断恰好在不改变行为的时候有用，在用户无法关闭的时候无用。
//! 本模块拥有唯一一个进程级标志，决定是否发生*计数*，
//! 以及生产代码允许调用的两个接缝：
//! [`record`] 用于 §4.4 计数器，[`record_op`] 用于生命周期操作。
//!
//! 这个开关刻意**不**给 [`super::errors::record_error`] 设门：最近的
//! 错误环是失败的证据，关掉诊断的用户仍然
//! 必须能看到应用为什么拒绝他上一次操作。关掉诊断只停止
//! 只停止*计数器的增长*，不停止故障的记录。
//!
//! 默认是**开**。默认关闭出货与本就没有
//! 诊断无法区分：每个计数器都会读 `0`，面板也就没东西
//! 可显示。

use std::sync::atomic::{AtomicBool, Ordering};

use super::metrics::{Metric, global as global_metrics};
use super::ops::{DiagnosticsOp, global as global_operations};

/// 启动时覆盖该开关的环境变量。
///
/// 由宿主进程读取一次；面板无法改动它，因为 UI 能翻转的
/// 开关，bug 也能翻转。
pub const ENV_VARIABLE: &str = "WORLDCREATION_DIAGNOSTICS";

/// 当前诊断计数是否开启。
static ENABLED: AtomicBool = AtomicBool::new(true);

/// 诊断计数当前是否已启用。
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// 设置开关并返回其**先前**值。
///
/// 返回旧值才让该标志可测：测试能翻转它、断言
/// 禁用后的行为，然后恢复进程原先的值，而不是假设
/// default.
pub fn set_enabled(value: bool) -> bool {
    ENABLED.swap(value, Ordering::Relaxed)
}

/// 把 [`ENV_VARIABLE`] 的文本解析成一个开关值。
///
/// `None` 表示"没有意见"：无法识别的值绝不能静默禁用
/// 诊断，所以调用方保留当前状态。
pub fn parse_override(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "0" | "false" | "off" | "no" => Some(false),
        "1" | "true" | "on" | "yes" => Some(true),
        _ => None,
    }
}

/// 若 [`ENV_VARIABLE`] 已设置且可解析就应用它，返回它设置的值。
///
/// 从宿主启动路径调用一次。测试从不修改进程环境（它不
/// 是线程安全的），所以这个函数足够薄，只有 `parse_override` 被
/// 测试锁定。
pub fn apply_environment_override() -> Option<bool> {
    let raw = std::env::var(ENV_VARIABLE).ok()?;
    let value = parse_override(&raw)?;
    set_enabled(value);
    Some(value)
}

/// 计一次 §4.4 指标，除非诊断已禁用。
///
/// 这是生产代码唯一调用的计数接缝。开关关闭时该调用
/// 是空操作：不递增、不 panic、不分配。
pub fn record(metric: Metric) {
    if enabled() {
        global_metrics().record(metric);
    }
}

/// 计某一 §4.4 指标的 `by` 次出现，除非诊断已禁用。
pub fn record_by(metric: Metric, by: u64) {
    if enabled() {
        global_metrics().record_by(metric, by);
    }
}

/// 计一次生命周期操作，除非诊断已禁用。
pub fn record_op(op: DiagnosticsOp) {
    if enabled() {
        global_operations().record(op);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // "默认开启"这一性质由 `tests/diagnostics_production.rs` 的
    // 集成测试断言，它们在各自进程中运行，因而无法
    // 观察到其他测试的临时翻转。

    #[test]
    fn recognised_overrides_are_parsed() {
        for value in ["0", "false", "off", "no", "FALSE", " off "] {
            assert_eq!(parse_override(value), Some(false), "{value:?}");
        }
        for value in ["1", "true", "on", "yes", "TRUE", " on "] {
            assert_eq!(parse_override(value), Some(true), "{value:?}");
        }
    }

    #[test]
    fn unrecognised_overrides_are_not_an_opinion() {
        for value in ["", "maybe", "2", "enabled", "onn", "yes-please"] {
            assert_eq!(parse_override(value), None, "{value:?}");
        }
    }

    #[test]
    fn setting_the_switch_returns_the_previous_value() {
        // 由 crate 级开关锁在 `tests/diagnostics_export.rs` 中串行化；单元
        // 测试不能假设自己是唯一在跑的那个，所以用守卫恢复。
        struct Restore(bool);
        impl Drop for Restore {
            fn drop(&mut self) {
                set_enabled(self.0);
            }
        }

        let _restore = Restore(enabled());
        let before = set_enabled(false);
        assert!(before);
        assert!(!enabled());
        let previous = set_enabled(true);
        assert!(!previous);
        assert!(enabled());
    }
}
