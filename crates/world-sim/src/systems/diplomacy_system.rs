//! `diplomacy`（id 29）：阵营之间的使节、联姻与条约（CAP-066）。
//!
//! # 本系统是什么，又不是什么
//!
//! 这是 [`crate::politics::diplomacy`] 的外壳。模块拥有记录模型与
//! 关系曲线；本系统决定某个 tick 该尝试哪项使命。
//!
//! 它不会给阵营一个关系字段。[`crate::state::Society::factions`] 带有
//! 标识符、名称、创立 tick 与实力，因此两个阵营之间的关系是对使节与
//! 协定事实的 fold——这也正是回放能精确复现它的原因。
//!
//! # 该能力被评判的属性
//!
//! **关系可推导** — [`diplomacy::DiplomacyLedger::relation_between`] recomputes a pair's standing
//! （落地的使命使之升温，沉默则把它漂回中立），而
//! [`diplomacy::DiplomacyLedger::allied`] / [`diplomacy::DiplomacyLedger::at_peace`] 无需
//! 任何第二个存储即可回答关于条约的问题。
//!
//! # 一个 tick 内的办事顺序
//!
//! 1. 只有一季的首个 tick 会做事：使节一季走一趟，与
//!    旧引擎完全一样。
//! 2. 先派出使节，再写入其结果——结果是它自己的事实，因此
//!    哪怕被拒的使命也会在关系中留下痕迹。
//! 3. 只有当阵营对的关系足够暖时，才写入联姻与条约。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 `HashMap`。阵营对按 `(from, to)` 升序遍历，每个
//! 循环都有上界，每次掷骰都来自系统自己的 [`world_rng`] 流，以该对
//! 中较小的成员为键。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::politics::diplomacy::{
    self, DiplomacyAction, DiplomacyLedger, Envoy, EnvoyOutcome, EnvoyResult, Marriage, Treaty,
};
use crate::system::{System, SystemContext};

/// diplomacy 系统的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(29);

/// 多久审视一次外交：每个 tick，以便季节门控决定使命
/// 真正何时尝试。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Polity,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 一个完整的 basis point 标尺，用于与 `*_BP` 概率比较的掷骰。
const BP_SCALE: u32 = 10_000;

/// diplomacy 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct DiplomacySystem;

impl DiplomacySystem {
    /// 一个新的 diplomacy 系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for DiplomacySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let day = crate::culture::day_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 || days_per_year < 4 {
            // 没有历法就没有季节，而这里的每条规则都按季表述。
            return Ok(());
        }
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }
        if !diplomacy::is_season_start(day, days_per_year) {
            return Ok(());
        }

        let year_start_day = day.saturating_sub(crate::culture::day_of_year(cx.state, now));
        let ledger = diplomacy::ledger(cx.state, now);
        let factions = crate::politics::factions(cx.state);
        if factions.len() < diplomacy::MIN_FACTIONS_FOR_DIPLOMACY {
            return Ok(());
        }

        // 决定发生在季节边界上，但“每个阵营对每年一次使命”的标度是
        // 按本地年的第一天来度量的。此处若传入季节自身的日期，
        // 窗口会随季节滑动，同一个阵营对一年内会被联系四次。
        let window = YearWindow {
            day,
            start: year_start_day,
            days: days_per_year,
        };
        write_missions(cx, &ledger, &factions, window, &kinds, out)?;
        write_agreements(cx, &ledger, &factions, day, &kinds, out)?;

        Ok(())
    }
}

/// 本系统写入的事实类型，只解析一次。
fn kinds() -> Result<DiplomacyKinds, SystemError> {
    Ok(DiplomacyKinds {
        sent: resolve(diplomacy::envoy_sent_kind())?,
        result: resolve(diplomacy::envoy_result_kind())?,
        marriage: resolve(diplomacy::marriage_kind())?,
        treaty: resolve(diplomacy::treaty_kind())?,
    })
}

/// 解析出的事实类型。
struct DiplomacyKinds {
    /// 使节出发。
    sent: KindId,
    /// 使节带着答复返回。
    result: KindId,
    /// 两个阵营缔结婚姻。
    marriage: KindId,
    /// 两个阵营签署协定。
    treaty: KindId,
}

/// 世界级政治事实所依附的主体：最低的区域，以便内核能
/// 解析它。尚无区域的世界无法承载这类事实。
/// 外交事实所依附的主体：最低的区域，以便内核接受它们。
///
/// `None` 意味着世界没有区域。没有区域的世界没有阵营可供
/// 互派使节，因此它是惰性的，而非损坏的。
fn world_subject(cx: &SystemContext<'_>) -> Option<EntityId> {
    crate::politics::world_subject(cx.state)
}

/// 解析一个事实类型，把命名失败转换为系统错误。
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// 推送一条关于 `subject`、携带 `payload` 的事实。
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// 从 `stream` 取一次 basis point 掷骰，返回规则所采用的 `i32`。
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// 年度标度所度量的跨度：该 tick 所在的日、本地年的第一天，与
/// 该年的长度。
#[derive(Clone, Copy, Debug)]
struct YearWindow {
    /// 系统正在决策的本地日。
    day: u32,
    /// 当前年份开始的本地日。
    start: u32,
    /// 一年有多少本地日。
    days: u32,
}

/// 派出使节，至多 [`diplomacy::MAX_ENVOYS_PER_TICK`] 个，并记录每个答复。
fn write_missions(
    cx: &SystemContext<'_>,
    ledger: &DiplomacyLedger,
    factions: &[EntityId],
    window: YearWindow,
    kinds: &DiplomacyKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if diplomacy::MAX_ENVOYS_PER_TICK == 0 {
        return Ok(());
    }
    let Some(subject) = world_subject(cx) else {
        return Ok(());
    };
    let mut written = 0usize;
    for (index, from) in factions.iter().enumerate() {
        if written >= diplomacy::MAX_ENVOYS_PER_TICK {
            return Ok(());
        }
        for to in factions.iter().skip(index + 1) {
            if written >= diplomacy::MAX_ENVOYS_PER_TICK {
                return Ok(());
            }
            let (low, high) = ordered(*from, *to);
            if ledger.envoy_this_year(low, high, window.start, window.days) {
                continue;
            }
            let mut stream = cx.rng.stream(low, Purpose::Faction);
            let action_roll = draw(&mut stream)?;
            let action = pick_action(action_roll);
            let outcome_roll = draw(&mut stream)?;
            let result = pick_result(outcome_roll);
            let envoy = Envoy {
                from: low,
                to: high,
                action,
                day: window.day,
            };
            push(out, &kinds.sent, subject, envoy.to_payload());
            let outcome = EnvoyOutcome {
                pair: (low, high),
                result,
                day: window.day,
            };
            push(out, &kinds.result, subject, outcome.to_payload());
            written += 1;
        }
    }
    Ok(())
}

/// 在关系已足够暖的地方签署联姻与条约。
fn write_agreements(
    cx: &SystemContext<'_>,
    ledger: &DiplomacyLedger,
    factions: &[EntityId],
    day: u32,
    kinds: &DiplomacyKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if diplomacy::MAX_AGREEMENTS_PER_TICK == 0 {
        return Ok(());
    }
    let Some(subject) = world_subject(cx) else {
        return Ok(());
    };
    let mut written = 0usize;
    let mut used: Vec<EntityId> = Vec::new();
    let days_per_year = cx.state.rules.days_per_year.max(1);
    for (index, first) in factions.iter().enumerate() {
        if written >= diplomacy::MAX_AGREEMENTS_PER_TICK {
            return Ok(());
        }
        for second in factions.iter().skip(index + 1) {
            if written >= diplomacy::MAX_AGREEMENTS_PER_TICK {
                return Ok(());
            }
            let (low, high) = ordered(*first, *second);
            if used.contains(&low) || used.contains(&high) {
                continue;
            }
            let relation = ledger.relation_between_on_calendar(low, high, day, days_per_year);
            if relation.alliance_ready() {
                let treaty = Treaty {
                    pair: (low, high),
                    action: DiplomacyAction::Alliance,
                    day,
                };
                push(out, &kinds.treaty, subject, treaty.to_payload());
                written += 1;
                used.push(low);
                used.push(high);
                continue;
            }
            if !relation.friendly() {
                continue;
            }
            // 关系暖热的阵营对在能办到时让双方最低 id 的存活成员成婚，否则
            // 签署和平。婚姻是更强的纽带，因此先尝试它。
            let wedded = match (
                diplomacy::lowest_living_member(cx.state, low),
                diplomacy::lowest_living_member(cx.state, high),
            ) {
                (Some(first_being), Some(second_being)) if first_being != second_being => {
                    let marriage = Marriage {
                        pair: (low, high),
                        first: first_being,
                        second: second_being,
                        day,
                    };
                    push(out, &kinds.marriage, subject, marriage.to_payload());
                    true
                }
                _ => false,
            };
            if !wedded {
                let treaty = Treaty {
                    pair: (low, high),
                    action: DiplomacyAction::Peace,
                    day,
                };
                push(out, &kinds.treaty, subject, treaty.to_payload());
            }
            written += 1;
            used.push(low);
            used.push(high);
        }
    }
    Ok(())
}

/// 把阵营对按标识符升序排列，这是每条记录都坚持的顺序。
fn ordered(first: EntityId, second: EntityId) -> (EntityId, EntityId) {
    if first <= second {
        (first, second)
    } else {
        (second, first)
    }
}

/// 把掷骰映射到六种外交姿态之一，均匀铺开标尺。
fn pick_action(roll: i32) -> DiplomacyAction {
    let all = DiplomacyAction::ALL;
    let width = i64::from(BP_SCALE) / all.len() as i64;
    let index = i64::from(roll).rem_euclid(i64::from(BP_SCALE)) / width.max(1);
    let index = usize::try_from(index).unwrap_or(0);
    all[index.min(all.len() - 1)]
}

/// 把掷骰映射为使节结果：多数使命落地，少数被拒，有些石沉大海。
fn pick_result(roll: i32) -> EnvoyResult {
    let value = i64::from(roll).rem_euclid(i64::from(BP_SCALE));
    if value < 6_000 {
        EnvoyResult::Accepted
    } else if value < 9_000 {
        EnvoyResult::Refused
    } else {
        EnvoyResult::Lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(SYSTEM_ID.get(), 29);
        assert_eq!(META.id.get(), 29);
    }

    #[test]
    fn the_system_writes_only_the_narrative_lens() {
        // 通过局部变量读取，使断言守护的是常量而不是把它重述一遍。
        let writes = META.writes;
        let parallel_safe = META.parallel_safe;
        let cadence = META.cadence;
        assert_eq!(writes, &[StateLens::Narrative]);
        assert!(!parallel_safe);
        assert_eq!(cadence, Cadence::EVERY_TICK);
    }

    #[test]
    fn every_action_is_reachable_from_a_roll() {
        let mut seen: Vec<DiplomacyAction> = Vec::new();
        for step in 0..60 {
            let roll = step * (BP_SCALE as i32 / 60);
            let action = pick_action(roll);
            if !seen.contains(&action) {
                seen.push(action);
            }
        }
        assert_eq!(seen.len(), DiplomacyAction::ALL.len());
    }
}
