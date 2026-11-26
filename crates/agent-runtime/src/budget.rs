//! Per-session budgets.
//!
//! The contract's third rule: check the budget first, and a call over the limit is denied
//! without spending anything. That is why the type has two phases instead of one method:
//!
//! 1. [`Budget::would_exceed`] is pure — it answers "would this call be over the limit?" and
//!    changes nothing. The dispatch path calls it before any other gate runs a tool, so a
//!    denied call cannot leave the counters advanced.
//! 2. `reserve` (crate-internal) is only reached after every gate has passed, immediately
//!    before the tool is invoked.
//!
//! # Read-only by construction (rule 5)
//!
//! `max_*` are public because a UI must be able to show the limit, but `used_*` can only be
//! advanced by the crate-internal `reserve`, and the runtime exposes the budget through `&`
//! only. A tool does not receive the budget at all. A future self-improvement path therefore
//! has no way to raise its own ceiling: doing so requires constructing a new
//! [`AgentRuntime`](crate::AgentRuntime), whose trace starts empty and whose sessions are new.
//!
//! # What counts as a call
//!
//! Every permitted invocation counts as one call; a call to a `writes_world` tool counts as
//! one call *and* one write. A call denied by any gate counts as nothing — denials are free,
//! otherwise an attacker could exhaust a victim's budget by asking for forbidden things.

use serde::{Deserialize, Serialize};

/// The call and write allowance of one session, and how much of it is spent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    /// Maximum permitted tool calls in the session.
    pub max_calls_per_session: u32,
    /// Maximum permitted world-writing tool calls in the session.
    pub max_writes_per_session: u32,
    /// Calls already permitted and dispatched.
    pub used_calls: u32,
    /// World-writing calls already permitted and dispatched.
    pub used_writes: u32,
}

impl Budget {
    /// A fresh budget for a new session, nothing spent.
    #[must_use]
    pub const fn new(max_calls_per_session: u32, max_writes_per_session: u32) -> Self {
        Self {
            max_calls_per_session,
            max_writes_per_session,
            used_calls: 0,
            used_writes: 0,
        }
    }

    /// Calls left, saturating at zero.
    #[must_use]
    pub const fn calls_remaining(&self) -> u32 {
        self.max_calls_per_session.saturating_sub(self.used_calls)
    }

    /// World-writing calls left, saturating at zero.
    #[must_use]
    pub const fn writes_remaining(&self) -> u32 {
        self.max_writes_per_session.saturating_sub(self.used_writes)
    }

    /// Whether one more call would be over the limit. Pure: nothing is spent.
    ///
    /// A `writes_world` call has to fit both ceilings, so a session with calls left but no
    /// writes left still refuses a write.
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

    /// Spend one call (and one write, for a writing tool).
    ///
    /// Crate-internal and only reachable after every gate passed. It cannot fail: the caller
    /// observed `!would_exceed` and is the only writer, so the counters cannot have moved.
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
