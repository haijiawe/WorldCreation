//! 按会话计量的预算。
//!
//! 契约的第三条规则：先检查预算，超限的调用会被拒绝且
//! 不消耗任何配额。这就是该类型有两个阶段而非一个方法的原因：
//!
//! 1. [`Budget::would_exceed`] 是纯函数 —— 它回答「这次调用会否超限？」而
//!    不做任何改变。分派路径会在任何其他门禁运行工具之前调用它，因此
//!    被拒绝的调用不会让计数器前进。
//! 2. `reserve`（crate 内部）只在所有门禁都通过后才抵达，就在
//!    工具被调用之前。
//!
//! # 构造上只读（规则 5）
//!
//! `max_*` 是公开的，因为 UI 必须能显示上限，但 `used_*` 只能由
//! crate 内部的 `reserve` 推进，而运行时只以 `&`
//! 暴露预算。工具根本不会收到预算。因此未来任何自我改进路径
//! 都无法抬高自己的上限：那样做需要构造一个新的
//! [`AgentRuntime`](crate::AgentRuntime)，其 trace 为空且会话都是新的。
//!
//! # 什么算一次调用
//!
//! 每次获准的调用都算一次调用；对 `writes_world` 工具的调用算作
//! 一次调用*并*一次写入。被任何门禁拒绝的调用什么都不算 —— 拒绝是免费的，
//! 否则攻击者可以靠请求被禁止的事来耗尽受害者的预算。

use serde::{Deserialize, Serialize};

/// 单个会话的调用与写入额度，以及已用掉多少。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    /// 会话中允许的最大工具调用次数。
    pub max_calls_per_session: u32,
    /// 会话中允许的最大世界写入型工具调用次数。
    pub max_writes_per_session: u32,
    /// 已获准并已分派的调用。
    pub used_calls: u32,
    /// 已获准并已分派的世界写入调用。
    pub used_writes: u32,
}

impl Budget {
    /// 新会话的初始预算，未消耗任何配额。
    #[must_use]
    pub const fn new(max_calls_per_session: u32, max_writes_per_session: u32) -> Self {
        Self {
            max_calls_per_session,
            max_writes_per_session,
            used_calls: 0,
            used_writes: 0,
        }
    }

    /// 剩余调用次数，在零处饱和。
    #[must_use]
    pub const fn calls_remaining(&self) -> u32 {
        self.max_calls_per_session.saturating_sub(self.used_calls)
    }

    /// 剩余世界写入调用次数，在零处饱和。
    #[must_use]
    pub const fn writes_remaining(&self) -> u32 {
        self.max_writes_per_session.saturating_sub(self.used_writes)
    }

    /// 再加一次调用是否会超限。纯函数：不消耗任何配额。
    ///
    /// `writes_world` 调用必须同时满足两个上限，因此还有调用额度但没有
    /// 写入额度的会话仍会拒绝写入。
    #[must_use]
    pub const fn would_exceed(&self, writes_world: bool) -> bool {
        if self.used_calls >= self.max_calls_per_session {
            return true;
        }
        if writes_world && self.used_writes >= self.max_writes_per_session {
            return true;
        }
        false
    }

    /// 消耗一次调用（写入型工具还会消耗一次写入）。
    ///
    /// crate 内部，且只在所有门禁通过后才可达。它不会失败：调用方
    /// 已观察到 `!would_exceed` 且是唯一写入者，所以计数器不可能已经变化。
    pub(crate) fn reserve(&mut self, writes_world: bool) {
        debug_assert!(
            !self.would_exceed(writes_world),
            "reserve called past the limit"
        );
        self.used_calls += 1;
        if writes_world {
            self.used_writes += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_budget_allows_until_the_ceiling() {
        let mut budget = Budget::new(2, 1);
        assert!(!budget.would_exceed(false));
        budget.reserve(false);
        assert!(!budget.would_exceed(false), "one of two calls used");
        budget.reserve(false);
        assert!(budget.would_exceed(false), "two of two calls used");
        assert_eq!(budget.calls_remaining(), 0);
        assert_eq!(budget.used_calls, 2);
        assert_eq!(budget.used_writes, 0, "reads are not writes");
    }

    #[test]
    fn would_exceed_is_pure_and_spends_nothing() {
        let mut budget = Budget::new(1, 1);
        budget.reserve(false);
        let before = budget;
        for _ in 0..5 {
            assert!(budget.would_exceed(false));
            assert!(budget.would_exceed(true));
        }
        assert_eq!(
            budget, before,
            "checking a limit must not change the budget"
        );
    }

    #[test]
    fn a_write_needs_both_ceilings() {
        let mut budget = Budget::new(10, 1);
        assert!(!budget.would_exceed(true));
        budget.reserve(true);
        assert_eq!(budget.used_calls, 1);
        assert_eq!(budget.used_writes, 1);
        assert!(
            budget.would_exceed(true),
            "the write ceiling is reached even though calls remain"
        );
        assert!(
            !budget.would_exceed(false),
            "reads are still allowed after the write ceiling"
        );
    }

    #[test]
    fn zero_limits_deny_the_first_call() {
        let budget = Budget::new(0, 0);
        assert!(budget.would_exceed(false));
        assert!(budget.would_exceed(true));
        assert_eq!(budget.calls_remaining(), 0);
        assert_eq!(budget.writes_remaining(), 0);
    }

    #[test]
    fn remaining_counters_saturate_instead_of_underflowing() {
        let budget = Budget {
            max_calls_per_session: 1,
            max_writes_per_session: 1,
            used_calls: 9,
            used_writes: 9,
        };
        assert_eq!(budget.calls_remaining(), 0);
        assert_eq!(budget.writes_remaining(), 0);
        assert!(budget.would_exceed(false));
    }
}
