//! `rank`（id 32）：在战场上赢得的六级阶梯（CAP-068）。
//!
//! # 本系统是什么，以及不是什么
//!
//! 这是 [`crate::military::rank`] 的外壳。该模块拥有六级阶梯、功劳
//! 规则与折叠；本系统决定在某个 tick 谁被晋升。
//!
//! 它不给 being 增加 `rank` 或 `warMeritCount` 字段。[`crate::state::Being`] 携带六个
//! 字段，其中没有一个是 rank，因此级别是对 rank 事实的折叠，而功劳是
//! 该 being 存活期间其阵营赢得的战斗数量。
//!
//! # 判定该能力的性质
//!
//! **军功可查，且只升一阶** — a being's rung is exactly what its faction's won battles pay for
//! （[`crate::military::rank::rank_of_merits`]），且晋升记录总是恰好高出
//! 该 being 此前一级。因此读者可以从战斗
//! 日志重算任何 being 的级别，而无需信任某个计数器。
//!
//! # 单个 tick 内的事务顺序
//!
//! 晋升在跨日时考虑，因为功劳以战斗计数，而战斗
//! 每天至多打一次。至多 [`crate::military::MAX_PROMOTIONS_PER_BATTLE`] 个 being
//! 每个 tick 被晋升，按功劳、再按标识符挑选，因此一场大战无法一天之内改写整支
//! 军队。
//!
//! # Determinism
//!
//! 无时钟、无浮点、无 `HashMap`，也完全没有随机性：阶梯是
//! 战斗日志与 being 普查的纯函数。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::military::MAX_PROMOTIONS_PER_BATTLE;
use crate::military::rank::{self, Rank, RankCause, RankLedger};
use crate::military::war::WarLedger;
use crate::system::{System, SystemContext};

/// rank 系统的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(32);

/// 检视阶梯的频率：每个 tick，从而日门禁可将晋升限制为每个
/// 本地日一次。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 已声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
///
/// 它读取 society（谁存活、属于哪个阵营）与 narrative（
/// 它据以计算功劳的战斗日志与它折叠的 rank 日志），且只写入 narrative：
/// rank 是事实，而非字段。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society, StateLens::Narrative],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// rank 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct MilitarySystem;

impl MilitarySystem {
    /// 一个新的 rank 系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for MilitarySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kind = resolve(rank::rank_kind())?;

        let day = crate::culture::day_of(cx.state, now);
        if crate::culture::days_per_year(cx.state) == 0 {
            return Ok(());
        }
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let ranks = RankLedger::fold(cx.state);
        let wars = WarLedger::fold(cx.state);

        // 新晋升的 being 携带其阵营的功劳，因此折叠与写入者对
        // “一级”的含义保持一致。候选者是每个已获级别高于其当前
        // 所持级别的存活 being，按（已获级别降序、标识符升序）访问。
        let mut candidates: Vec<(EntityId, u8, u8)> = Vec::new();
        for being in cx.state.society.beings.values() {
            if !being.alive {
                continue;
            }
            let Some(faction) = crate::society::faction_of(cx.state, being.id) else {
                continue;
            };
            let merits = u32::try_from(wars.victories_of(faction, 0)).unwrap_or(u32::MAX);
            let earned = rank::rank_of_merits(merits);
            let current = ranks.rung_of(being.id);
            if earned <= current {
                continue;
            }
            // 每天一级：阶梯只逐级行走，绝不跳跃。
            // 未定级的 being 从最低级进入；军官每天爬一级。
            let next = if current < rank::LOWEST_RUNG {
                rank::LOWEST_RUNG
            } else {
                rank::next_rank(current).unwrap_or(earned).min(earned)
            };
            if next <= current {
                continue;
            }
            candidates.push((being.id, current, next));
        }
        candidates.sort_by(|left, right| right.2.cmp(&left.2).then_with(|| left.0.cmp(&right.0)));

        for (being, _rung, next) in candidates.into_iter().take(MAX_PROMOTIONS_PER_BATTLE) {
            let subject = being;
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
                    .with_payload(Payload::new(
                        Rank {
                            being,
                            rung: next,
                            day,
                            cause: RankCause::Merit,
                        }
                        .to_payload(),
                    )),
            });
        }

        Ok(())
    }
}

/// 把领域错误转换为该系统的无效变更错误。
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(META.id.get(), 32);
    }

    #[test]
    fn the_system_writes_only_the_narrative_lens() {
        let writes = META.writes;
        let parallel_safe = META.parallel_safe;
        let cadence = META.cadence;
        assert_eq!(writes, &[StateLens::Narrative]);
        assert!(
            !parallel_safe,
            "a rank depends on the battle log the war system writes"
        );
        assert_eq!(cadence, Cadence::EVERY_TICK);
    }

    #[test]
    fn a_promotion_is_always_exactly_one_rung() {
        for rung in 0..=crate::military::RANK_MAX {
            let current = rung.max(1);
            let next = rank::next_rank(current);
            if let Some(next) = next {
                assert_eq!(
                    next,
                    current + 1,
                    "the ladder must be walked one rung at a time"
                );
            }
        }
    }
}
