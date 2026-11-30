//! 审批：有时限、有范围限制的授予，让一次会写世界的调用得以通过，
//! 以及运行时对它们保留的账本。
//!
//! # 为什么审批是宿主交进来的值，而不是字符串
//!
//! `docs/08-security-capabilities.md` §5: "tool call 的 schema、目标、权限和预算在本地验证；模型说
//! '已获批准'无效" — model text claiming approval is worthless. So:
//!
//! * 一个 [`Approval`] 是带 tick 和 scope 的结构体，而不是从消息里解析出的令牌；
//! * [`AgentRuntime::grant_approval`](crate::AgentRuntime::grant_approval) 是它变得可用的唯一途径，
//!   并且它会记录 [`TraceKind::ApprovalGranted`](crate::TraceKind::ApprovalGranted)；
//! * 出示一个运行时从未授予的审批得到的是
//!   [`AgentError::UnregisteredApproval`]，而不是一次拒绝——它意味着调用方困惑或敌意，
//!   而不是工具缺少授予。
//!
//! # 过期是半开区间
//!
//! `granted_at_tick <= tick < expires_at_tick` 有效。恰好在 `expires_at_tick` 的调用
//! 已过期（契约规则 2），这就是 [`Approval::is_expired_at`] 用 `>=` 而不是
//! `>` 的原因。`granted_at_tick >= expires_at_tick` 的审批在构造时被拒绝：它
//! 永远无法授权任何东西，让它存在会产生一条读起来像
//! bug 的拒绝原因。
//!
//! # Scope 有意极小
//!
//! 契约冻结了 `Approval` 的字段，但未冻结它的变体。
//! [`ApprovalScope`]. Two are defined here, matching "一次性/范围限制" in
//! `docs/08-security-capabilities.md` §6：[`ApprovalScope::OneShot`]（由第一次
//! 获准调用消耗）与 [`ApprovalScope::Repeating`]（直到过期前的每次获准调用）。没有
//! 任何变体能授予超出 `Approval::tool` 所指工具的权利。

use core::fmt;

use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::error::AgentError;

/// 一个审批覆盖多少次调用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalScope {
    /// 恰好一次获准调用。运行时在调用通过审批门时把审批标记为已消耗，
    /// 所以第二次调用即使尚未过期也会以 `NotApproved` 被拒。
    ///
    /// 由*尝试*消耗，而不是由成功消耗：如果工具随后返回错误，
    /// 审批依然被用掉。审批买到一次调用，不是一次成功。
    OneShot,
    /// 直到审批过期为止，对该工具的每一次获准调用。
    Repeating,
}

impl ApprovalScope {
    /// 用于追踪详情的稳定小写名。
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

/// 宿主授予的、面向一个工具的权限，在时间与范围上受限。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Approval {
    /// 该审批覆盖的工具。对一个工具的审批永不覆盖另一个。
    pub tool: &'static str,
    /// 审批被授予的 tick。在此之前无效。
    pub granted_at_tick: Tick,
    /// 审批失效的 tick（`tick >= this` 即已过期）。
    pub expires_at_tick: Tick,
    /// 它覆盖多少次调用。
    pub scope: ApprovalScope,
}

impl Approval {
    /// 构造一个审批，拒绝已经为空的窗口。
    ///
    /// # Errors
    ///
    /// 当 `granted_at_tick >= expires_at_tick` 时返回 [`AgentError::EmptyApprovalWindow`]。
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

    /// 该审批在 `tick` 是否已过期。
    ///
    /// 半开：过期 tick 本身即已过期，按契约规则 2。
    #[must_use]
    pub fn is_expired_at(&self, tick: Tick) -> bool {
        tick >= self.expires_at_tick
    }

    /// 该审批在 `tick` 是否生效（忽略消耗）。
    #[must_use]
    pub fn covers(&self, tick: Tick) -> bool {
        self.granted_at_tick <= tick && tick < self.expires_at_tick
    }

    /// 该审批的一个稳定、可安全写入日志的身份。
    ///
    /// `Approval` 没有 id 字段（冻结接缝不新增一个），所以身份就是它的
    /// 内容：`tool@granted..expires/scope`。两个结构相同的授予是同一个
    /// 审批，这就是账本能按值查找而不需要 id 的原因。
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

/// 用一个出示的审批对照账本检查的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApprovalVerdict {
    /// 生效，并且（对一次性审批而言）刚刚被消耗。
    Valid,
    /// 已过其过期 tick。
    Expired,
    /// 尚未生效：时钟早于 `granted_at_tick`。
    NotYetValid,
    /// 这个确切的审批从未通过本运行时授予。
    NotGranted,
    /// 一个已被先前调用花掉的一次性审批。
    AlreadyConsumed,
}

/// 为一个会话授予的审批，以及它们的一次性额度是否已花掉。
///
/// 账本是 `pub(crate)`，只能经运行时抵达：它只由
/// `grant_approval` 写入，只由 dispatch 路径读取。[`crate::AgentTool`] 中的任何东西
/// 都无法抵达它。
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
    /// 一个空账本。在授予之前没有任何东西被批准。
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 记录一次授予。重复授予同一审批是幂等的：第二次授予
    /// 不会复活已消耗的额度，那会把一次回放变成新的许可。
    pub(crate) fn grant(&mut self, approval: Approval) {
        if self.entries.iter().any(|entry| entry.approval == approval) {
            return;
        }
        self.entries.push(LedgerEntry {
            approval,
            consumed: false,
        });
    }

    /// 这个确切的审批是否在账本中（无论是否已用）。
    pub(crate) fn is_granted(&self, approval: &Approval) -> bool {
        self.entries.iter().any(|entry| entry.approval == *approval)
    }

    /// 检查一个出示的审批，并在它授权本次调用时花掉其额度。
    ///
    /// 消耗发生在这里而不是工具运行之后，这样工具错误就不能
    /// 让一次性审批第二次仍可用。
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

    /// 本会话中已授予多少个审批。只读，用于诊断。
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
