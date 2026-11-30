//! 错误面板背后的最近错误环形队列（CAP-115，§4.4）。
//!
//! # 单一错误来源
//!
//! §4.4 规定错误面板不得另造第二个错误来源：它读取的是
//! 计数器，加上最近 N 条*真正被呈现过的*错误，别的一概不读。
//! 因此 [`record_error`] 只从宿主唯一的 `log_failure` 接缝（每一次
//! 命令失败）以及模型调用失败时的 [`crate::ai`] 被调用，这样环形队列就不会
//! 与用户看到的、日志行写的东西对不上。
//!
//! # 存什么，不存什么
//!
//! 环形队列存的是*调用方当时看到的*那个错误：错误码、correlation id、产生它的
//! 来源，以及一条有长度上限的消息。它不存时钟读数（一条诊断
//! 记录不得变成时间来源），也不在插入时做任何脱敏：
//! 脱敏只在导出时对每一个出站字节做一次（见 [`super::redact`]）。
//! 插入原文，可以让脱敏只有一处权威而不是两处。

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// 面板保留多少条错误。§4.4 说的是「最近 N 条」；`20` 就是这个冻结的 N。
pub const MAX_RECENT_ERRORS: usize = 20;

/// 超过这个长度的消息会被截断：环形队列是支持辅助，不是日志 sink。
pub const MAX_ERROR_MESSAGE_CHARS: usize = 512;

/// 消息不得不被截断时追加的后缀。
const TRUNCATION_SUFFIX: &str = "...";

/// 错误面板看到的一条错误。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecentErrorDto {
    /// 稳定的 `SCREAMING_SNAKE_CASE` 错误码（`PROJECTION_PAYLOAD_TOO_LARGE` 等）。
    pub code: String,
    /// 调用方在其信封里拿到的 correlation id。
    pub correlation_id: String,
    /// 上报它的命令或层（`projection_query`、`ai.drain` 等）。
    pub source: String,
    /// 消息内容，长度限制在 [`MAX_ERROR_MESSAGE_CHARS`] 个字符以内。
    pub message: String,
}

static RECENT: Mutex<VecDeque<RecentErrorDto>> = Mutex::new(VecDeque::new());

/// 为面板记录一条错误，满了就淘汰最旧的一条。
pub fn record_error(error: &ApiError, source: &str) {
    record_error_fields(
        error.code.as_str(),
        &error.message,
        &error.correlation_id,
        source,
    );
}

/// 按各组成部分记录一条错误。
///
/// [`record_error`] 是常规入口；这个函数留给 AI 层用，它的
/// 失败首先是 `ModelError`，只有抵达接缝时才变成 `ApiError`。
pub fn record_error_fields(code: &str, message: &str, correlation_id: &str, source: &str) {
    let entry = RecentErrorDto {
        code: code.to_owned(),
        correlation_id: correlation_id.to_owned(),
        source: source.to_owned(),
        message: truncate_message(message),
    };

    let mut ring = lock();
    if ring.len() == MAX_RECENT_ERRORS {
        let _ = ring.pop_front();
    }
    ring.push_back(entry);
}

/// 按到达顺序排列的环形队列，最旧的在前。
#[must_use]
pub fn recent_errors() -> Vec<RecentErrorDto> {
    lock().iter().cloned().collect()
}

/// 清空环形队列。
///
/// 用户开始新的诊断会话时宿主会清空它；测试清空它，
/// 是为了让增量断言不被同一个二进制里更早的测试污染。
pub fn reset_recent_errors() {
    lock().clear();
}

fn truncate_message(message: &str) -> String {
    if message.chars().count() <= MAX_ERROR_MESSAGE_CHARS {
        return message.to_owned();
    }
    let mut cut: String = message.chars().take(MAX_ERROR_MESSAGE_CHARS).collect();
    cut.push_str(TRUNCATION_SUFFIX);
    cut
}

/// 中毒的锁不能让一次诊断写入变成 panic：环形队列是
/// 尽力而为的遥测，所以数据是被恢复出来的，而不是 unwrap 出来的。
fn lock() -> std::sync::MutexGuard<'static, VecDeque<RecentErrorDto>> {
    RECENT.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 环形队列是进程级的，而 Rust 在并行线程上跑同一个二进制的测试：
    /// 这里的每个测试都持有这把锁，这样一对重置/观察不会与
    /// 下一个测试的写入交错。
    static RING_LOCK: Mutex<()> = Mutex::new(());

    fn ring() -> std::sync::MutexGuard<'static, ()> {
        RING_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    #[test]
    fn a_recorded_error_keeps_its_code_and_correlation_id() {
        let _guard = ring();
        reset_recent_errors();
        let error = ApiError::internal("boom", "studio-abc-1");
        record_error(&error, "projection_query");

        let entries = recent_errors();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].code, "INTERNAL");
        assert_eq!(entries[0].correlation_id, "studio-abc-1");
        assert_eq!(entries[0].source, "projection_query");
        assert_eq!(entries[0].message, "boom");
    }

    #[test]
    fn the_ring_keeps_arrival_order_and_evicts_the_oldest() {
        let _guard = ring();
        reset_recent_errors();
        for index in 0..(MAX_RECENT_ERRORS + 3) {
            record_error_fields(
                "INTERNAL",
                &format!("error-{index}"),
                &format!("cid-{index}"),
                "test",
            );
        }

        let entries = recent_errors();
        assert_eq!(entries.len(), MAX_RECENT_ERRORS);
        assert_eq!(
            entries.first().map(|entry| entry.message.as_str()),
            Some("error-3"),
            "the three oldest entries must be gone"
        );
        let newest = format!("error-{}", MAX_RECENT_ERRORS + 2);
        assert_eq!(
            entries.last().map(|entry| entry.message.as_str()),
            Some(newest.as_str())
        );
    }

    #[test]
    fn a_long_message_is_cut_at_the_documented_bound() {
        let _guard = ring();
        reset_recent_errors();
        let long = "x".repeat(MAX_ERROR_MESSAGE_CHARS + 40);
        record_error_fields("INTERNAL", &long, "cid", "test");

        let entries = recent_errors();
        let message = &entries[0].message;
        assert!(
            message.chars().count() <= MAX_ERROR_MESSAGE_CHARS + TRUNCATION_SUFFIX.len(),
            "message must stay bounded, got {} chars",
            message.chars().count()
        );
        assert!(message.ends_with(TRUNCATION_SUFFIX));
    }

    #[test]
    fn a_message_at_the_bound_is_not_marked_as_truncated() {
        let _guard = ring();
        reset_recent_errors();
        let exact = "y".repeat(MAX_ERROR_MESSAGE_CHARS);
        record_error_fields("INTERNAL", &exact, "cid", "test");

        assert_eq!(recent_errors()[0].message, exact);
    }
}
