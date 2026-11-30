//! `polity`（id 54）：合法性、税收遵从与财政危机（R51）。
//!
//! # 一个世界日做什么
//!
//! 1. 数一遍活人与其中「饥饿」（`hunger >= 8_000`）的人；
//! 2. 取各市场税率的算术平均（没有市场就按中性 500bp）；
//! 3. 用 [`crate::politics::legitimacy::next_legitimacy_bp`] 算下一天的合法性，
//!    再派生税收遵从与动荡度，**三者一次写齐**（[`Mutation::SetPolityStanding`]）；
//! 4. 合法性跌破 2,000 且最近一个世界年里没有危机事实时，写一条
//!    `polity.legitimacy_crisis`（16 字节：合法性 u32、饥饿人数 u32、国库 i64）。
//!
//! # 它为什么在 `CommitFacts`
//!
//! 它只读当天已经落库的饥饿、税收与国库，然后写一条「今天政权是什么状态」的事实；
//! 放在 `CommitFacts` 让它看到的是**当天最终**的饥饿分布，而不是某个更早阶段的中间值。
//!
//! # 确定性
//!
//! 没有随机数、没有浮点、没有 `HashMap` 遍历：饥饿人数是一次按 `BTreeMap` 顺序的计数，
//! 税率平均是整数除法，合法性公式全整数。同一份状态永远得到同一个结果。
//!
//! # 它还**不**做什么
//!
//! 不写派系、不做选举、不换政府形式、不改迁徙与生产率；`unrest_bp` 目前只是观测量。
//! 唯一被世界读到的是 `tax_compliance_bp`——它乘进市场抽税。

use world_domain::{
    Cadence, EntityId, EventActor, EventEnvelope, KindId, Money, Payload, SchemaVersion, Stage,
    StateLens, SystemId, SystemMetaDescriptor, Tick,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::politics::legitimacy::{self, LegitimacyInput};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// 政治系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(54);

/// 一天等于二十四 tick，与地块、年龄系统同一个时钟。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 注册表登记的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 危机事实的种类标签。
pub const EVENT_KIND_LEGITIMACY_CRISIS: &str = "polity.legitimacy_crisis";

/// 危机载荷的字节数：合法性 u32（4）+ 饥饿人数 u32（4）+ 国库 i64（8）。
pub const CRISIS_PAYLOAD_LEN: usize = 16;

/// 政治系统的静态描述。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::CommitFacts,
    &[
        StateLens::Polity,
        StateLens::Society,
        StateLens::Economy,
        StateLens::Narrative,
    ],
    &[StateLens::Polity, StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 每日更新合法性、税收遵从与动荡度，必要时记一次危机。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolitySystem;

impl PolitySystem {
    /// 创建一个系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for PolitySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let state = cx.state;
        let treasury = state.polity.treasury.get();
        // 昨天国库净变化 = 今天的余额 − 上一个日界记下的余额；只用来判「还能撑几天」。
        let net_income_last_day = treasury
            .saturating_sub(state.polity.treasury_at_last_day.get())
            .max(0);
        let (population, starving) = count_hungry(state);
        let input = LegitimacyInput {
            current_bp: state.polity.legitimacy_bp,
            starving,
            population,
            average_tax_bp: average_tax_bp(state),
            treasury,
            net_income_last_day,
        };
        let next = legitimacy::next_legitimacy_bp(&input);
        // R52：舆论信任再推一把。中性信任（5,000）修正为 0，没写过舆论的世界与 R51 逐位相同。
        let next = legitimacy::apply_trust(next, average_trust(state));
        let compliance = legitimacy::compliance_for(next);
        let unrest = legitimacy::unrest_for(next);

        if next != state.polity.legitimacy_bp
            || compliance != state.polity.tax_compliance_bp
            || unrest != state.polity.unrest_bp
        {
            out.push(Mutation::SetPolityStanding {
                legitimacy_bp: next,
                tax_compliance_bp: compliance,
                unrest_bp: unrest,
            });
        }

        // 每个日界推进一次基准，供明天算净值。
        if state.polity.treasury_at_last_day.get() != treasury {
            out.push(Mutation::SetTreasuryAtLastDay {
                amount: Money::new(treasury),
            });
        }

        if legitimacy::is_crisis(next)
            && !a_crisis_is_recent(state, cx)
            && let Some(subject) = crisis_subject(state)
        {
            let kind = KindId::new(EVENT_KIND_LEGITIMACY_CRISIS).map_err(|source| {
                SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                }
            })?;
            let mut payload = Vec::with_capacity(CRISIS_PAYLOAD_LEN);
            payload.extend_from_slice(&next.to_le_bytes());
            payload.extend_from_slice(&starving.to_le_bytes());
            payload.extend_from_slice(&state.polity.treasury.get().to_le_bytes());
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
                    .with_payload(Payload::new(payload)),
            });
        }

        Ok(())
    }
}

/// 危机事件挂到哪个实体。
///
/// 主行星是自然主体；尚未生成的世界依次回退到 region、location 与 being，
/// 而完全为空的世界不写这条事实（政权本身仍会被写进 [`Mutation::SetPolityStanding`]）。
fn crisis_subject(state: &WorldState) -> Option<EntityId> {
    state
        .physical
        .primary_planet
        .or_else(|| state.physical.regions.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
        .or_else(|| state.society.beings.keys().next().copied())
}

/// 数活人与其中饥饿的人。
fn count_hungry(state: &WorldState) -> (u32, u32) {
    let mut population = 0u32;
    let mut starving = 0u32;
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        population = population.saturating_add(1);
        if i64::from(being.hunger.get()) >= i64::from(legitimacy::STARVING_HUNGER_BP) {
            starving = starving.saturating_add(1);
        }
    }
    (population, starving)
}

/// 各市场税率的算术平均；没有市场时按中性值。
fn average_tax_bp(state: &WorldState) -> i32 {
    let mut sum: i64 = 0;
    let mut count: i64 = 0;
    for market in state.economy.markets.values() {
        sum += i64::from(market.tax_bp.get());
        count += 1;
    }
    if count == 0 {
        return legitimacy::NEUTRAL_TAX_BP;
    }
    i32::try_from(sum / count).unwrap_or(legitimacy::NEUTRAL_TAX_BP)
}

/// 各区域信任的算术平均；没有区域时按中性信任。
fn average_trust(state: &WorldState) -> u32 {
    let mut sum: u64 = 0;
    let mut count: u64 = 0;
    for region in state.physical.regions.keys() {
        sum += u64::from(state.public_opinion.opinion_of(*region).trust_bp);
        count += 1;
    }
    if count == 0 {
        return crate::opinion::NEUTRAL_TRUST_BP;
    }
    u32::try_from(sum / count).unwrap_or(crate::opinion::NEUTRAL_TRUST_BP)
}

/// 最近一个世界年里是否已经记过一次危机。
///
/// 读折叠历史而不是只读 `Narrative.events`：分块保存会把旧危机折进
/// `narrative-archive.bin`，只看活日志会让同一年窗内的危机“消失”，
/// 于是下一次日界重复写一条。R44 之后 `history` 是归档的内存镜像，
/// 且不进入快照/状态哈希，所以这条读取不改存量格式。
fn a_crisis_is_recent(state: &WorldState, cx: &SystemContext<'_>) -> bool {
    let window =
        u64::from(state.rules.ticks_per_day).saturating_mul(u64::from(state.rules.days_per_year));
    let cutoff = Tick::new(cx.tick.get().saturating_sub(window));
    state.narrative.folded_events_since(cutoff).any(is_crisis)
}

/// 一条事实是不是政权危机。
fn is_crisis(event: &EventEnvelope) -> bool {
    event.kind().as_str() == EVENT_KIND_LEGITIMACY_CRISIS
}

/// 从活日志切片里判断「cutoff 之后有没有危机」；只给测试用。
#[cfg(test)]
fn crisis_within(events: &[EventEnvelope], cutoff: u64) -> bool {
    events
        .iter()
        .filter(|event| event.tick().get() >= cutoff)
        .any(is_crisis)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::units::BasisPoints;
    use world_domain::{EntityId, EntityKind, EventId, EventSequence, Money, Tick, WorldId};

    use crate::change::world_aggregate;
    use crate::state::Being;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        let context = SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        };
        PolitySystem::new()
            .run(&context, &mut changes)
            .expect("the polity system runs");
        changes.as_slice().to_vec()
    }

    fn world_with_being(hunger: i32, alive: bool) -> WorldState {
        let mut state = WorldState::default();
        let being = Being {
            id: id(EntityKind::Being, 1),
            name: "甲".to_owned(),
            location: id(EntityKind::Location, 1),
            hunger: BasisPoints::new(hunger),
            energy: BasisPoints::new(5_000),
            alive,
        };
        state.society.beings.insert(being.id, being);
        state
    }

    fn envelope(kind: &str, tick: u64, sequence: u32) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(tick),
            EventSequence::new(sequence),
            KindId::new(kind).expect("kind id"),
            EventActor::System(SYSTEM_ID),
            world_aggregate(),
            Payload::new(Vec::new()),
            None,
        )
    }

    #[test]
    fn a_neutral_world_writes_nothing() {
        let state = world_with_being(0, true);
        assert!(run(&state).is_empty(), "中性世界不该每天写一笔");
    }

    #[test]
    fn a_starving_world_lowers_legitimacy_and_compliance() {
        let state = world_with_being(9_000, true);
        let changes = run(&state);
        let standing = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetPolityStanding {
                    legitimacy_bp,
                    tax_compliance_bp,
                    unrest_bp,
                } => Some((*legitimacy_bp, *tax_compliance_bp, *unrest_bp)),
                _ => None,
            })
            .expect("饥饿必须写一笔政权状态");
        // 1 个活人全饿 → 单日扣分被 1,500 封顶：5,000 - 1,500 = 3,500。
        assert_eq!(standing.0, 3_500);
        assert_eq!(standing.1, legitimacy::compliance_for(3_500));
        assert_eq!(standing.2, legitimacy::unrest_for(3_500));
    }

    #[test]
    fn a_dead_being_is_not_counted_as_hungry() {
        let state = world_with_being(9_000, false);
        assert!(run(&state).is_empty(), "死者既不进人口也不进饥饿");
    }

    #[test]
    fn a_doomed_world_writes_exactly_one_crisis_fact() {
        let mut state = world_with_being(10_000, true);
        state.polity.legitimacy_bp = 2_100;
        state.polity.treasury = Money::new(0);
        let changes = run(&state);
        let crises = changes
            .iter()
            .filter(|mutation| {
                matches!(mutation, Mutation::AppendEvent { draft }
                    if draft.kind.as_str() == EVENT_KIND_LEGITIMACY_CRISIS)
            })
            .count();
        assert_eq!(crises, 1);
    }

    #[test]
    fn a_recent_crisis_suppresses_the_next_one_for_a_year() {
        let window = 24 * 365;
        let fresh = [envelope(EVENT_KIND_LEGITIMACY_CRISIS, 0, 1)];
        assert!(crisis_within(&fresh, 0));
        let stale = [envelope(EVENT_KIND_LEGITIMACY_CRISIS, 0, 1)];
        assert!(!crisis_within(&stale, window + 1));
        let other = [envelope("being.died", 0, 2)];
        assert!(!crisis_within(&other, 0), "别的种类不算危机");
    }

    #[test]
    fn a_crisis_in_the_archive_still_suppresses_the_next_one() {
        let mut state = world_with_being(10_000, true);
        state.polity.legitimacy_bp = 2_100;
        state.polity.treasury = Money::new(0);
        state.meta.tick = Tick::new(24 * 365 + 1);
        // R44 之后，分块保存会把旧危机折进归档镜像；年窗必须仍然看见它。
        state
            .narrative
            .remember_archive(&[envelope(EVENT_KIND_LEGITIMACY_CRISIS, 1, 1)]);

        let changes = run(&state);
        let crises = changes
            .iter()
            .filter(|mutation| {
                matches!(mutation, Mutation::AppendEvent { draft }
                    if draft.kind.as_str() == EVENT_KIND_LEGITIMACY_CRISIS)
            })
            .count();
        assert_eq!(crises, 0, "归档里的危机已经占了这个年窗");
    }

    #[test]
    fn a_world_with_no_market_uses_the_neutral_tax_rate() {
        let state = WorldState::default();
        assert_eq!(average_tax_bp(&state), legitimacy::NEUTRAL_TAX_BP);
    }
}
