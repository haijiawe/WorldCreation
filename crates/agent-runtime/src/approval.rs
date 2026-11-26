//! Approvals: time-bounded, scope-limited grants that a world-writing call is allowed through,
//! and the ledger the runtime keeps of them.
//!
//! # Why an approval is a value the host hands in, not a string
//!
//! `docs/08-security-capabilities.md` §5: "tool call 的 schema、目标、权限和预算在本地验证；模型说
//! '已获批准'无效" — model text claiming approval is worthless. So:
//!
//! * an [`Approval`] is a struct with ticks and a scope, not a token parsed out of a message;
//! * [`AgentRuntime::grant_approval`](crate::AgentRuntime::grant_approval) is the only way one
//!   becomes usable, and it records [`TraceKind::ApprovalGranted`](crate::TraceKind::ApprovalGranted);
//! * presenting an approval the runtime never granted is
//!   [`AgentError::UnregisteredApproval`], not a
//!   denial — it means the caller is confused or hostile, not that the tool lacked a grant.
//!
//! # Expiry is half-open
//!
//! `granted_at_tick <= tick < expires_at_tick` is valid. A call at exactly `expires_at_tick`
//! is expired (contract rule 2), which is why [`Approval::is_expired_at`] uses `>=` and not
//! `>`. An approval with `granted_at_tick >= expires_at_tick` is refused at construction: it
//! could never authorise anything, and letting it exist would produce a denial whose reason
//! reads like a bug.
//!
//! # Scope is deliberately tiny
//!
//! The contract freezes the `Approval` fields but not the variants of
//! [`ApprovalScope`]. Two are defined here, matching "一次性/范围限制" in
//! `docs/08-security-capabilities.md` §6: [`ApprovalScope::OneShot`] (consumed by the first
//! permitted call) and [`ApprovalScope::Repeating`] (every permitted call until expiry). No
//! variant grants rights beyond the tool named in `Approval::tool`.

use core::fmt;

use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::error::AgentError;

/// How many calls one approval covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalScope {
    /// Exactly one permitted call. The runtime marks the approval consumed when a call passes
    /// the approval gate, so a second call is denied with `NotApproved` even before expiry.
    ///
    /// Consumed by the *attempt*, not by success: if the tool then returns an error, the
    /// approval is still spent. An approval buys one invocation, not one success.
    OneShot,
    /// Every permitted call to this tool until the approval expires.
    Repeating,
}

impl ApprovalScope {
    /// The stable lowercase name used in trace details.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OneShot => "one_shot",
            Self::Repeating => "repeating",
        }
    }
}

impl fmt::Display for ApprovalScope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A host-granted permission for one tool, bounded in time and scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Approval {
    /// The tool this approval covers. Approval for one tool never covers another.
    pub tool: &'static str,
    /// The tick the approval was granted at. Not valid before it.
    pub granted_at_tick: Tick,
    /// The tick the approval stops being valid at (`tick >= this` is expired).
    pub expires_at_tick: Tick,
    /// How many calls it covers.
    pub scope: ApprovalScope,
}

impl Approval {
    /// Build an approval, refusing windows that are already empty.
    ///
    /// # Errors
    ///
    /// [`AgentError::EmptyApprovalWindow`] when `granted_at_tick >= expires_at_tick`.
    pub fn new(
        tool: &'static str,
        granted_at_tick: Tick,
        expires_at_tick: Tick,
        scope: ApprovalScope,
    ) -> Result<Self, AgentError> {
        if granted_at_tick >= expires_at_tick {
            return Err(AgentError::EmptyApprovalWindow {
                granted: granted_at_tick,
                expires: expires_at_tick,
            });
        }
        Ok(Self {
            tool,
            granted_at_tick,
            expires_at_tick,
            scope,
        })
    }

    /// Whether the approval has expired at `tick`.
    ///
    /// Half-open: the expiry tick itself is expired, per contract rule 2.
    #[must_use]
    pub fn is_expired_at(&self, tick: Tick) -> bool {
        tick >= self.expires_at_tick
    }

    /// Whether the approval is in effect at `tick` (ignoring consumption).
    #[must_use]
    pub fn covers(&self, tick: Tick) -> bool {
        self.granted_at_tick <= tick && tick < self.expires_at_tick
    }

    /// A stable, log-safe identity for this approval.
    ///
    /// `Approval` has no id field (the frozen seam does not add one), so the identity is its
    /// content: `tool@granted..expires/scope`. Two structurally identical grants are the same
    /// approval, which is why the ledger can look one up by value without an id.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        format!(
            "{}@{}..{}/{}",
            self.tool,
            self.granted_at_tick.get(),
            self.expires_at_tick.get(),
            self.scope.as_str()
        )
    }
}

/// The outcome of checking one presented approval against the ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApprovalVerdict {
    /// In effect, and (for a one-shot) just consumed.
    Valid,
    /// Past its expiry tick.
    Expired,
    /// Not yet in effect: the clock is before `granted_at_tick`.
    NotYetValid,
    /// This exact approval was never granted through this runtime.
    NotGranted,
    /// A one-shot approval that a previous call already spent.
    AlreadyConsumed,
}

/// The approvals granted for one session, and whether their one-shot quota is spent.
///
/// The ledger is `pub(crate)` and reachable only through the runtime: it is written by
/// `grant_approval` alone and read by the dispatch path alone. Nothing in [`crate::AgentTool`]
/// can reach it.
#[derive(Debug, Clone, Default)]
pub(crate) struct ApprovalLedger {
    entries: Vec<LedgerEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LedgerEntry {
    approval: Approval,
    consumed: bool,
}

impl ApprovalLedger {
    /// An empty ledger. Nothing is approved until something is granted.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Record a grant. Granting the same approval twice is idempotent: the second grant does
    /// not resurrect a consumed quota, which would turn a replay into a new permission.
    pub(crate) fn grant(&mut self, approval: Approval) {
        if self.entries.iter().any(|entry| entry.approval == approval) {
            return;
        }
        self.entries.push(LedgerEntry {
            approval,
            consumed: false,
        });
    }

    /// Whether this exact approval is in the ledger (used or not).
    pub(crate) fn is_granted(&self, approval: &Approval) -> bool {
        self.entries.iter().any(|entry| entry.approval == *approval)
    }

    /// Check a presented approval and, when it authorises this call, spend its quota.
    ///
    /// Consumption happens here rather than after the tool runs, so that a tool error cannot
    /// leave a one-shot approval usable a second time.
    pub(crate) fn verify(&mut self, approval: &Approval, tick: Tick) -> ApprovalVerdict {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.approval == *approval)
        else {
            return ApprovalVerdict::NotGranted;
        };
        if approval.is_expired_at(tick) {
            return ApprovalVerdict::Expired;
        }
        if tick < approval.granted_at_tick {
            return ApprovalVerdict::NotYetValid;
        }
        if entry.consumed {
            return ApprovalVerdict::AlreadyConsumed;
        }
        if approval.scope == ApprovalScope::OneShot {
            entry.consumed = true;
        }
        ApprovalVerdict::Valid
    }

    /// How many approvals have been granted in this session. Read-only, for diagnostics.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_shot() -> Approval {
        Approval::new(
            "spawn_entity",
            Tick::new(1),
            Tick::new(10),
            ApprovalScope::OneShot,
        )
        .expect("valid window")
    }

    #[test]
    fn expiry_boundary_is_inclusive_so_the_expiry_tick_is_expired() {
        let approval = one_shot();
        assert!(!approval.is_expired_at(Tick::new(9)));
        assert!(
            approval.is_expired_at(Tick::new(10)),
            "tick == expires is expired"
        );
        assert!(approval.is_expired_at(Tick::new(11)));
    }

    #[test]
    fn the_window_is_half_open_and_excludes_the_grant_tick_minus_one() {
        let approval = one_shot();
        assert!(approval.covers(Tick::new(1)), "grant tick is included");
        assert!(approval.covers(Tick::new(9)));
        assert!(!approval.covers(Tick::new(0)), "before the grant");
        assert!(!approval.covers(Tick::new(10)), "expiry tick is excluded");
    }

    #[test]
    fn an_empty_window_is_refused_at_construction() {
        for (granted, expires) in [(5u64, 5u64), (6, 5)] {
            let error = Approval::new(
                "spawn_entity",
                Tick::new(granted),
                Tick::new(expires),
                ApprovalScope::OneShot,
            )
            .expect_err("must refuse");
            assert!(
                matches!(error, AgentError::EmptyApprovalWindow { .. }),
                "unexpected error: {error}"
            );
        }
    }

    #[test]
    fn fingerprints_are_unique_across_tool_window_and_scope() {
        let approval = one_shot();
        assert_eq!(approval.fingerprint(), "spawn_entity@1..10/one_shot");
        let other_scope = Approval {
            scope: ApprovalScope::Repeating,
            ..approval
        };
        assert_ne!(approval.fingerprint(), other_scope.fingerprint());
        let other_window = Approval {
            expires_at_tick: Tick::new(11),
            ..approval
        };
        assert_ne!(approval.fingerprint(), other_window.fingerprint());
    }

    #[test]
    fn ledger_rejects_approvals_it_never_granted() {
        let mut ledger = ApprovalLedger::new();
        assert_eq!(
            ledger.verify(&one_shot(), Tick::new(5)),
            ApprovalVerdict::NotGranted
        );
        assert!(!ledger.is_granted(&one_shot()));
    }

    #[test]
    fn one_shot_approval_is_spent_by_the_first_call() {
        let mut ledger = ApprovalLedger::new();
        ledger.grant(one_shot());
        assert_eq!(
            ledger.verify(&one_shot(), Tick::new(5)),
            ApprovalVerdict::Valid
        );
        assert_eq!(
            ledger.verify(&one_shot(), Tick::new(5)),
            ApprovalVerdict::AlreadyConsumed,
            "a one-shot approval must not authorise twice"
        );
        assert_eq!(ledger.len(), 1, "re-granting must not add a second entry");
    }

    #[test]
    fn repeating_approval_stays_valid_until_expiry() {
        let mut ledger = ApprovalLedger::new();
        let approval = Approval {
            scope: ApprovalScope::Repeating,
            ..one_shot()
        };
        ledger.grant(approval);
        for tick in [1u64, 5, 9] {
            assert_eq!(
                ledger.verify(&approval, Tick::new(tick)),
                ApprovalVerdict::Valid,
                "tick {tick}"
            );
        }
        assert_eq!(
            ledger.verify(&approval, Tick::new(10)),
            ApprovalVerdict::Expired
        );
    }

    #[test]
    fn an_approval_is_not_valid_before_its_grant_tick() {
        let mut ledger = ApprovalLedger::new();
        ledger.grant(one_shot());
        assert_eq!(
            ledger.verify(&one_shot(), Tick::ZERO),
            ApprovalVerdict::NotYetValid
        );
        assert_eq!(
            ledger.verify(&one_shot(), Tick::new(1)),
            ApprovalVerdict::Valid,
            "the grant tick itself is valid"
        );
    }

    #[test]
    fn granting_twice_does_not_resurrect_a_spent_quota() {
        let mut ledger = ApprovalLedger::new();
        ledger.grant(one_shot());
        assert_eq!(
            ledger.verify(&one_shot(), Tick::new(2)),
            ApprovalVerdict::Valid
        );
        ledger.grant(one_shot());
        assert_eq!(
            ledger.verify(&one_shot(), Tick::new(3)),
            ApprovalVerdict::AlreadyConsumed,
            "a replayed grant must not re-arm a one-shot approval"
        );
    }
}
