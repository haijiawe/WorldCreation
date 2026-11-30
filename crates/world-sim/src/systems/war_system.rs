//! `war`（id 31）：宣战、战斗、伤亡与和平（CAP-068）。
//!
//! # 这个 system 是什么，不是什么
//!
//! 这是 [`crate::military::war`] 的外壳。模块拥有记录模型、
//! 强度等级、伤亡算术和 fold；这个 system 决定哪条记录
//! 在某个 tick 被写入。
//!
//! 它不给派系一个 `power` 字段，也不给地点一个所有者。派系的
//! 地位是 [`crate::politics::power_score`]，地点在
//! [`crate::state::Physical`] 中没有所有者，而一场战斗的死者是有名有姓的 being。
//!
//! # 判定该能力所依据的性质
//!
//! **战争有代价，且代价可查** — every war leaves a declaration, every battle leaves a record with
//! 双方掷出的实力和伤亡数，每个伤亡都是在
//! [`crate::state::Society::beings`] 中确实死去的 being，且战斗不可能发生在
//! 未交战的派系之间。因此读者仅凭
//! 日志就能回答"谁与谁交战、何时、多激烈、谁赢、谁死"。
//!
//! # 一个 tick 内的办事顺序
//!
//! 1. **和平。** 一方再也派不出军队时，一场进行中的战争结束
//!    （[`crate::military::WAR_MIN_MEMBERS`]），或一场疲倦的长期战争达成
//!    ([`crate::military::WAR_FATIGUE_MIN_DAYS`],
//!    [`crate::military::WAR_FATIGUE_PEACE_PROBABILITY_BP`]）。和平先决，使一对派系
//!    不能在同一 tick 既被宣战又被议和。
//! 2. **宣战。** 两个敌对派系合计拥有足够地位时宣战 —— 每 tick 至多
//!    一场新战争，且只在跨日时，因为宣战是人做的事，
//!    而不是一小时发生六十次的事。
//! 3. **战斗。** 每场进行中的战争在当天的第一个 tick 掷一次战斗
//!    （[`crate::military::BATTLE_TRIGGER_PROBABILITY_BP`]），按该对合计地位分级。
//!    败方 id 最小的 being 被杀，各有一条自己的 `being.died` 事实。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 `HashMap`。派系和对其按 id 升序访问，
//! 每个循环都有上限，每次掷骰都来自 system 自己的 [`world_rng`] 流，
//! 以该对中较小的 id 作键。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::death::{DeathCause, append_death_cause};
use crate::error::SystemError;
use crate::military::war::{self, Battle, Peace, War, WarCause, WarIntensity};
use crate::military::{
    MAX_CASUALTIES_PER_BATTLE, army_strength, casualties_for, combined_power, pair_key,
    with_battle_roll,
};
use crate::politics::diplomacy::{self, Relation};
use crate::system::{System, SystemContext};
use crate::systems::chronicle_system::EVENT_KIND_BEING_DIED;
use crate::systems::needs_system::DEATH_PAYLOAD_LEN;

/// war system 的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(31);

/// 审视战争的频率：每 tick，好让日闸门把宣战和战斗限制为
/// 每个当地日一次。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 一个 tick 最多可写的宣战数。
pub const MAX_DECLARATIONS_PER_TICK: usize = 1;

/// 一个 tick 在所有进行中的战争里最多可打的战斗数。
pub const MAX_BATTLES_PER_TICK: usize = 2;

/// 声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持一致。
///
/// 它读 society（谁活着、一家有多强）、物理世界（战争事实所挂的
/// 区域）、政体（战争不触及的国库）以及叙事（它所 fold 的日志）。
/// 它写**两个 lens**：[`StateLens::Society`]，因为战斗杀死有名有姓的 being；
/// 以及 [`StateLens::Narrative`]，因为每场战斗和每个死亡都是事实。同时声明两者
/// 是那次写入的诚实描述符，也正是让 war system 与其他
/// society 写入者串行的原因。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Polity,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 一整条基点刻度，用于与 `*_BP` 概率比较的掷骰。
const BP: u32 = 10_000;

/// war 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct WarSystem;

impl WarSystem {
    /// 一个新的 war system。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for WarSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let day = crate::culture::day_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // 这里的每条规则都按日计，所以没有历法的世界就没有战争。
            return Ok(());
        }
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let ledger = war::WarLedger::fold(cx.state);
        let factions = crate::politics::factions(cx.state);
        let Some(subject) = subject(cx.state) else {
            return Ok(());
        };

        // 1. 和平：小到派不出军队的一方，或一场疲倦的长期战争，结束其战争。
        write_peaces(cx, &ledger, &factions, day, &kinds, subject, out)?;

        // 2. 宣战：每 tick 至多一场新战争。
        write_declarations(cx, &ledger, &factions, day, subject, &kinds, out)?;

        // 3. 战斗：每场进行中的战争至多一场战斗，总计至多 MAX_BATTLES_PER_TICK。
        write_battles(cx, &ledger, day, subject, &kinds, out)?;

        Ok(())
    }
}

/// 按对序结束那些无法或不愿继续的战争。
fn write_peaces(
    cx: &SystemContext<'_>,
    ledger: &war::WarLedger,
    factions: &[EntityId],
    day: u32,
    kinds: &WarKinds,
    subject: EntityId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    for war in ledger.wars() {
        let low_members = crate::society::faction_members(cx.state, war.pair.0);
        let high_members = crate::society::faction_members(cx.state, war.pair.1);
        let dissolved = !factions.contains(&war.pair.0) || !factions.contains(&war.pair.1);
        let exhausted = low_members < war::WAR_MIN_MEMBERS || high_members < war::WAR_MIN_MEMBERS;

        if dissolved || exhausted {
            push(
                out,
                &kinds.peace,
                subject,
                Peace {
                    pair: war.pair,
                    day,
                    days: u16::try_from(day.saturating_sub(war.day)).unwrap_or(u16::MAX),
                }
                .to_payload(),
            );
            continue;
        }

        // 持续足够久的战争可以议和，每天一次。
        let lasted = day.saturating_sub(war.day);
        if lasted < war::WAR_FATIGUE_MIN_DAYS {
            continue;
        }
        let mut stream = cx.rng.stream(war.pair.0, Purpose::Conflict);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > i64::from(war::WAR_FATIGUE_PEACE_PROBABILITY_BP) {
            continue;
        }
        push(
            out,
            &kinds.peace,
            subject,
            Peace {
                pair: war.pair,
                day,
                days: u16::try_from(lasted).unwrap_or(u16::MAX),
            }
            .to_payload(),
        );
    }
    Ok(())
}

/// 按 id 序在第一个敌对对之间宣战，每 tick 至多一场。
fn write_declarations(
    cx: &SystemContext<'_>,
    ledger: &war::WarLedger,
    factions: &[EntityId],
    day: u32,
    subject: EntityId,
    kinds: &WarKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_DECLARATIONS_PER_TICK == 0 || factions.len() < diplomacy::MIN_FACTIONS_FOR_DIPLOMACY {
        return Ok(());
    }

    let relations = diplomacy::ledger(cx.state, cx.tick);
    let mut written = 0usize;
    for (index, low) in factions.iter().enumerate() {
        if written >= MAX_DECLARATIONS_PER_TICK {
            break;
        }
        for high in factions.iter().skip(index + 1) {
            if written >= MAX_DECLARATIONS_PER_TICK {
                break;
            }
            if ledger.is_at_war(*low, *high) {
                continue;
            }
            let relation = relations.relation_between_on_calendar(
                *low,
                *high,
                day,
                cx.state.rules.days_per_year.max(1),
            );
            if !relation.hostile() {
                continue;
            }
            // 战争需要双方都有地位：两个各一名成员的家族打不起来。
            if crate::politics::power_score(cx.state, *low) == 0
                || crate::politics::power_score(cx.state, *high) == 0
            {
                continue;
            }
            let cause = cause_for(relation);
            push(
                out,
                &kinds.war,
                subject,
                War {
                    pair: pair_key(*low, *high),
                    day,
                    cause,
                }
                .to_payload(),
            );
            written += 1;
        }
    }
    Ok(())
}

/// 敌对对开战的原因，由其敌对程度派生。
///
/// 只是敌对的对照在边境上打；处于刻度底端的对
/// 为宿怨而战。这里不读任何世界没有的字段。
fn cause_for(relation: Relation) -> WarCause {
    if relation.points() <= diplomacy::HOSTILE_THRESHOLD {
        WarCause::Grievance
    } else {
        WarCause::Border
    }
}

/// 每场进行中的战争至多打一场战斗，并杀死败方 id 最小的 being。
fn write_battles(
    cx: &SystemContext<'_>,
    ledger: &war::WarLedger,
    day: u32,
    subject: EntityId,
    kinds: &WarKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_BATTLES_PER_TICK == 0 || war::BATTLE_TRIGGER_PROBABILITY_BP <= 0 {
        return Ok(());
    }

    let mut fought = 0usize;
    let mut killed: Vec<EntityId> = Vec::new();
    for war in ledger.wars() {
        if fought >= MAX_BATTLES_PER_TICK {
            break;
        }
        let mut stream = cx.rng.stream(war.pair.0, Purpose::Conflict);
        let trigger = draw(&mut stream)?;
        if i64::from(trigger) > i64::from(war::BATTLE_TRIGGER_PROBABILITY_BP) {
            continue;
        }

        let combination = combined_power(cx.state, war.pair.0, war.pair.1);
        let intensity = WarIntensity::of(combination);
        let first = with_battle_roll(army_strength(cx.state, war.pair.0), draw(&mut stream)?);
        let second = with_battle_roll(army_strength(cx.state, war.pair.1), draw(&mut stream)?);
        // 平局归守方，即 id 较高者：旧引擎的规则，也是让
        // 结果成为掷骰的函数而非迭代顺序的函数的规则。
        let low_won = attacker_holds(first, second);
        let loser = if low_won { war.pair.1 } else { war.pair.0 };
        let loser_members = crate::society::faction_members(cx.state, loser);
        let share = 1_000 + draw(&mut stream)?.max(0).min(BP as i32) / 10;
        let casualties = casualties_for(loser_members, intensity.casualty_scale_bp(), share);

        push(
            out,
            &kinds.battle,
            subject,
            Battle {
                pair: war.pair,
                day,
                intensity,
                low_won,
                siege: false,
                attacker: first,
                defender: second,
                casualties,
            }
            .to_payload(),
        );
        fought += 1;

        let doomed = loser_identifiers(cx.state, loser, casualties, &killed);
        killed.extend(doomed);
    }

    // 每个伤亡都是确实死去的 being，各有自己的死亡事实：tick 摘要中的
    // 存活数与死亡数永远不会矛盾。
    for being in killed {
        let hunger = cx
            .state
            .society
            .beings
            .get(&being)
            .map_or(0, |entry| entry.hunger.get());
        out.push(Mutation::SetBeingAlive {
            id: being,
            value: false,
        });
        let mut payload = Vec::with_capacity(DEATH_PAYLOAD_LEN);
        payload.extend_from_slice(&cx.tick.get().to_le_bytes());
        payload.extend_from_slice(&hunger.to_le_bytes());
        push(out, &kinds.death, being, payload);
        append_death_cause(out, SYSTEM_ID, being, DeathCause::War)?;
    }

    Ok(())
}

/// 给定双方掷出的实力，攻击方是否取得战场。
///
/// 均势守得住而非被夺取：守方保有它。规则是具名函数
/// 而不是裸比较，以便被测试锁定 —— 这里 `>` 与 `>=` 的差别
/// 就是"守方守住"与"攻击方总能赢均势战斗"的差别，而运行中的世界
/// 没有任何场景能按需求强推一场均势。
#[must_use]
pub fn attacker_holds(first: u32, second: u32) -> bool {
    first > second
}

/// 一个派系 id 最小的活着的 being，至多 `want` 个，跳过已选中的。
fn loser_identifiers(
    state: &crate::state::WorldState,
    faction: EntityId,
    want: u8,
    already: &[EntityId],
) -> Vec<EntityId> {
    let limit = usize::from(want).min(MAX_CASUALTIES_PER_BATTLE);
    if limit == 0 {
        return Vec::new();
    }
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .filter(|entry| crate::society::faction_of(state, entry.id) == Some(faction))
        .filter(|entry| !already.contains(&entry.id))
        .map(|entry| entry.id)
        .take(limit)
        .collect()
}

/// 战争事实所挂的世界区域。
/// 世界级战争事实挂靠的主语：最小的区域，好让内核接受它们。
///
/// `None` 表示世界没有区域。没有区域的世界没有可供互斗的
/// 家族，所以对 war system 这是个无活动的世界，而不是坏掉的 ——
/// 与历法 system 在没有日历时用的是同一条规则。
fn subject(state: &crate::state::WorldState) -> Option<EntityId> {
    crate::politics::world_subject(state)
}

/// 这个 system 所写的事实 kind，只解析一次。
fn kinds() -> Result<WarKinds, SystemError> {
    Ok(WarKinds {
        war: resolve(war::war_kind())?,
        battle: resolve(war::battle_kind())?,
        peace: resolve(war::peace_kind())?,
        death: resolve(KindId::new(EVENT_KIND_BEING_DIED))?,
    })
}

/// 解析好的事实 kind。
struct WarKinds {
    /// 两个派系开战了。
    war: KindId,
    /// 两个派系交战了。
    battle: KindId,
    /// 一场战争结束了。
    peace: KindId,
    /// 一个 being 被战斗杀死。
    death: KindId,
}

/// 把领域错误转成 system 的非法变更错误。
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// 推入一条关于 `subject`、携带 `payload` 的事实。
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// 从 `stream` 掷出一个基点值，作为规则接受的 `i32`。
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_even_field_is_held_by_the_defender() {
        assert!(
            !attacker_holds(700, 700),
            "an even field is held, not taken"
        );
        assert!(attacker_holds(701, 700), "one point more takes the field");
        assert!(!attacker_holds(699, 700), "one point less does not");
    }

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(META.id.get(), 31);
    }

    #[test]
    fn the_system_writes_only_the_narrative_lens() {
        let writes = META.writes;
        let parallel_safe = META.parallel_safe;
        let cadence = META.cadence;
        assert_eq!(writes, &[StateLens::Society, StateLens::Narrative]);
        assert!(
            !parallel_safe,
            "the war system edits beings and the log together"
        );
        assert_eq!(cadence, Cadence::EVERY_TICK);
    }
}
