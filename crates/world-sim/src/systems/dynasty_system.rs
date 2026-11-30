//! `dynasty`（id 30）：四阶段循环、天命、挥霍的荣华以及
//! 权力的转移（CAP-067）。
//!
//! # 本系统是什么，又不是什么
//!
//! 这是 [`crate::politics::dynasty`] 的外壳。模块拥有记录模型、
//! 阶段规则与天命曲线；本系统决定某个 tick 该写入哪条记录。
//!
//! 它不会给阵营一个阶段字段或一个天命计数器。[`crate::state::Society::factions`]
//! 带有标识符、名称、创立 tick 与实力，而世界的国库是
//! 状态中唯一的钱，因此阶段与天命都是对事实的 fold：
//! [`dynasty::DynastyLedger::phase_of`] 与 [`dynasty::DynastyLedger::mandate_of`]。
//!
//! # 该能力被评判的属性
//!
//! **周期不可逆** — a turn may only move forward along the four phases
//! （[`dynasty::DynastyTurn::from_event`] 拒绝倒退或重复的轮次），且覆灭的家族
//! 永不再统治（[`dynasty::DynastyLedger::current`] 跳过每一个已灭绝的阵营）。天命
//! 是一种既逐月增长、又被崩溃或挥霍消耗的 fold，因此
//! 同一份日志总产生同一个家族与同样的实力地位。
//!
//! # 一个 tick 内的办事顺序
//!
//! 1. 失去最后一名成员的家族先因此倾覆——世界不该
//!    把余下一年用来治理一个已不存在的阵营。
//! 2. 每月天命增长，一个月至多一条记录。
//! 3. 每年的挥霍：一年的荣华会消耗一部分天命。
//! 4. 阶段判定：鼎盛、衰落，或把王座交给最强
//!    存活家族的倾覆。每个 tick 至多 [`dynasty::MAX_TURNS_PER_TICK`] 次轮转。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 `HashMap`。阵营按标识符升序遍历，每个
//! 循环都有上界，唯一的随机性来自系统自己的 [`world_rng`] 流，
//! 以统治阵营为键。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::politics::dynasty::{
    self, CivilWar, Dynastic, DynastyCause, DynastyLedger, DynastyPhase, DynastyTurn, Fall,
    Mandate, MandateCause, Succession,
};
use crate::system::{System, SystemContext};

/// dynasty 系统的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(30);

/// 多久审视一次循环：每个 tick，以便日门控能把每月与每年
/// 的步骤分开。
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

/// dynasty 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct DynastySystem;

impl DynastySystem {
    /// 一个新的 dynasty 系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for DynastySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let day = crate::culture::day_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 || dynasty::DAYS_PER_MONTH == 0 {
            // 这里的每条规则都按月或按年表述，因此没有历法的世界
            // 就没有王朝循环。
            return Ok(());
        }
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        // 没有区域就没有记录王朝的场所，也无王朝可记录。
        let Some(world) = subject(cx.state) else {
            return Ok(());
        };

        let ledger = dynasty::ledger(cx.state, now);
        let factions = crate::politics::factions(cx.state);
        let treasury = cx.state.polity.treasury.get();
        let year_start_day = day.saturating_sub(crate::culture::day_of_year(cx.state, now));

        // 1. 其阵营已不存在的统治家族已经倾覆。
        if let Some(ruling) = ledger.current()
            && !factions.contains(&ruling)
        {
            push(
                out,
                &kinds.fall,
                world,
                Fall {
                    faction: ruling,
                    cause: DynastyCause::FactionDissolved,
                    day,
                }
                .to_payload(),
            );
            return Ok(());
        }

        // 2. 每月天命增长，仅在确实增长时记录。
        if day.is_multiple_of(dynasty::DAYS_PER_MONTH)
            && let Some(ruling) = ledger.current()
        {
            let mandate = ledger.mandate_of(ruling, day);
            let grew = ledger
                .last_mandate_of(ruling)
                .is_none_or(|last| mandate > last.points);
            if grew && mandate > dynasty::MANDATE_MIN {
                push(
                    out,
                    &kinds.mandate,
                    world,
                    Mandate {
                        faction: ruling,
                        points: mandate,
                        cause: MandateCause::Growth,
                        day,
                    }
                    .to_payload(),
                );
            }
        }

        // 3. 每年的挥霍：一次掷骰，一年只掷一次。
        if day == year_start_day
            && let Some(ruling) = ledger.current()
        {
            let power = crate::politics::power_score(cx.state, ruling);
            if power >= dynasty::FLOURISHING_POWER {
                let mut stream = cx.rng.stream(ruling, Purpose::Faction);
                let roll = draw(&mut stream)?;
                if i64::from(roll) <= dynasty::LAVISHNESS_PROBABILITY_BP {
                    let mandate = ledger
                        .mandate_of(ruling, day)
                        .saturating_sub(dynasty::LAVISHNESS_COST);
                    push(
                        out,
                        &kinds.mandate,
                        world,
                        Mandate {
                            faction: ruling,
                            points: mandate,
                            cause: MandateCause::Lavishness,
                            day,
                        }
                        .to_payload(),
                    );
                }
            }
        }

        // 4. 阶段判定。
        write_phase(
            cx,
            &ledger,
            PhaseFacts {
                factions: &factions,
                day,
                treasury,
                subject: world,
                kinds: &kinds,
            },
            out,
        )?;

        Ok(())
    }
}

/// 阶段判定所读取的一切，除了账本或状态本身之外的东西。
struct PhaseFacts<'a> {
    factions: &'a [EntityId],
    day: u32,
    treasury: i64,
    subject: EntityId,
    kinds: &'a DynastyKinds,
}

/// 掌权、兴盛、衰落或倾覆——每个 tick 至多 [`dynasty::MAX_TURNS_PER_TICK`] 次轮转。
fn write_phase(
    cx: &SystemContext<'_>,
    ledger: &DynastyLedger,
    facts: PhaseFacts<'_>,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let PhaseFacts {
        factions,
        day,
        treasury,
        subject,
        kinds,
    } = facts;
    // 尚无人统治：能负担起宫廷的最强家族登上王座。
    let Some(ruling) = ledger.current() else {
        let Some(strongest) = crate::politics::strongest_faction(cx.state) else {
            return Ok(());
        };
        let power = crate::politics::power_score(cx.state, strongest);
        if !dynasty::can_found(power, treasury) {
            return Ok(());
        }
        let ascension = Dynastic {
            faction: strongest,
            era: dynasty::era_for(day, strongest),
            day,
            power,
        };
        push(out, &kinds.ascension, subject, ascension.to_payload());
        // 创立储备金。没有它，一个家族读到的是 `MANDATE_MIN`——灭绝阈值——
        // 直到它的首次月度增长落地，于是每个王朝都会在第二天死去。
        let bank = Mandate {
            faction: strongest,
            points: dynasty::MANDATE_FOUNDING,
            cause: MandateCause::Growth,
            day,
        };
        push(out, &kinds.mandate, subject, bank.to_payload());
        return Ok(());
    };

    let power = crate::politics::power_score(cx.state, ruling);
    let mandate = ledger.mandate_of(ruling, day);
    let Some(phase) = ledger.phase_of(ruling) else {
        return Ok(());
    };
    let founded_power = ledger
        .signal(ruling, power, day)
        .map_or(power, |signal| signal.founded_power);

    // 覆灭的家族是终局；以下任何步骤都不会让它重开。
    if !phase.is_living() {
        return Ok(());
    }

    // 在一切之前：天命、实力地位或钱袋是否已经耗尽？
    if let Some(cause) = dynasty::should_fall(power, treasury, mandate) {
        // 充裕的天命可以花掉以熬过一次崩溃，而那笔支出自成一桩事实。
        if cause != DynastyCause::MandateExhausted && dynasty::can_pay_relief(mandate) {
            let points = mandate.saturating_sub(dynasty::MANDATE_RELIEF_COST);
            push(
                out,
                &kinds.mandate,
                subject,
                Mandate {
                    faction: ruling,
                    points,
                    cause: MandateCause::Relief,
                    day,
                }
                .to_payload(),
            );
            return Ok(());
        }
        push(
            out,
            &kinds.fall,
            subject,
            Fall {
                faction: ruling,
                cause,
                day,
            }
            .to_payload(),
        );
        write_succession(cx, factions, ruling, day, subject, kinds, out);
        return Ok(());
    }

    // 处于鼎盛期的家族。
    if phase == DynastyPhase::Founding && dynasty::can_flourish(power, mandate) {
        let turn = DynastyTurn {
            faction: ruling,
            from: DynastyPhase::Founding,
            to: DynastyPhase::Flourishing,
            day,
            power,
        };
        push(out, &kinds.turn, subject, turn.to_payload());
        return Ok(());
    }

    // 滑入衰落。
    if phase != DynastyPhase::Declining
        && dynasty::should_decline(founded_power, power, treasury).is_some()
    {
        let turn = DynastyTurn {
            faction: ruling,
            from: phase,
            to: DynastyPhase::Declining,
            day,
            power,
        };
        push(out, &kinds.turn, subject, turn.to_payload());
    }

    Ok(())
}

/// 把王座交给最强的存活家族，并记录决定它的那场战争。
fn write_succession(
    cx: &SystemContext<'_>,
    factions: &[EntityId],
    ruling: EntityId,
    day: u32,
    subject: EntityId,
    kinds: &DynastyKinds,
    out: &mut ChangeSet,
) {
    let best = factions
        .iter()
        .copied()
        .filter(|faction| *faction != ruling)
        .max_by_key(|faction| (crate::politics::power_score(cx.state, *faction), *faction));
    let Some(heir) = best else {
        return;
    };
    push(
        out,
        &kinds.succession,
        subject,
        Succession {
            from: ruling,
            to: heir,
            day,
        }
        .to_payload(),
    );
    push(
        out,
        &kinds.civil_war,
        subject,
        CivilWar {
            winner: heir,
            loser: ruling,
            day,
        }
        .to_payload(),
    );
}

/// 世界级政治事实所依附的主体：最低的区域，以便内核接受它们。
///
/// `None` 意味着世界没有可依附事实的区域。这不是错误：没有
/// 区域的世界就没有宫廷、没有王朝、也没有任何政治，正如没有
/// 历法的世界没有年度规则。这里返回错误曾让一个裸的 `WorldState::default()` 根本
/// 无法 tick，故障注入夹具正是这样发现它的——写入者在
/// 本该被杀死的窗口尚未打开之前就已经死去。
fn subject(state: &crate::state::WorldState) -> Option<EntityId> {
    dynasty::world_subject(state)
}

/// 本系统写入的事实类型，只解析一次。
fn kinds() -> Result<DynastyKinds, SystemError> {
    Ok(DynastyKinds {
        ascension: resolve(dynasty::ascension_kind())?,
        turn: resolve(dynasty::turn_kind())?,
        mandate: resolve(dynasty::mandate_kind())?,
        fall: resolve(dynasty::fall_kind())?,
        succession: resolve(dynasty::succession_kind())?,
        civil_war: resolve(dynasty::civil_war_kind())?,
    })
}

/// 解析出的事实类型。
struct DynastyKinds {
    /// 一个家族掌权。
    ascension: KindId,
    /// 一个家族改变了阶段。
    turn: KindId,
    /// 天命发生变动。
    mandate: KindId,
    /// 一个家族倾覆。
    fall: KindId,
    /// 王座易手。
    succession: KindId,
    /// 决定此事的那场战争。
    civil_war: KindId,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(SYSTEM_ID.get(), 30);
        assert_eq!(META.id.get(), 30);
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
    fn the_three_systems_share_one_stage_and_one_write() {
        // 三个政治系统由调度器相互串行化，因此它们
        // 必须在同一 stage 上达成一致，并写入同一个 lens。
        assert_eq!(META.stage, Stage::ResolveDomains);
        let previous = crate::systems::diplomacy_system::META;
        assert_eq!(previous.stage, META.stage);
        assert_eq!(previous.writes, META.writes);
        assert!(!previous.parallel_safe);
    }
}
