//! `underworld`（id 23）：奴役、起义、帮派、秘密结社及其成员。
//!
//! # 这个系统是什么，不是什么
//!
//! 这是 [`crate::underworld`] 的外壳。模块拥有两个状态机——
//! 自由与身份——以及记录编解码器；本系统决定一次 tick 上发生*哪一个*合法转移
//! 并写出事实。
//!
//! 它在任何地方都不存储自由标记或身份标记。[`crate::state::Being`] 没有
//! 这样的字段，添加一个会改变快照布局——那是由
//! [`world_domain::SchemaVersion`] 归属者拥有的 schema 变更。一切都从有界窗口上的
//! 叙事日志推导：一个 being 的自由是关于它的*最后一条*奴役事实，而它在
//! 一个结社中的身份是关于这一对的最后一条身份事实。
//!
//! # 为什么每次写入都要经过转移表
//!
//! CAP-055's acceptance is "身份/自由状态转换合法", so the tables are the point of the port, not
//! 一个辅助函数。本系统写出的每条自由事实之前都先调用
//! [`crate::underworld::transition`]，每条身份事实之前都先调用
//! [`crate::underworld::identity_transition`]；表拒绝的转移*不会被写出*。这
//! 正是让下面三条断言成为事实而不是愿景的原因：
//!
//! * 一个 being 不能被奴役两次，因为 `Bonded + Bond` 不是一条边；
//! * 一个 being 不能在同一天被释奴并重新束缚，因为 `Manumitted + Rebind`
//!   需要保护窗口已经过去；
//! * 叛逃者永不回来，因为 `Defected` 根本没有出边。
//!
//! # 一次 tick 的事务顺序
//!
//! 1. **首领死亡** —— 首领在本 tick 死亡的帮派失去影响力。
//! 2. **释奴** —— 期限已满的服务结束。
//! 3. **起义** —— 有同伴的被束缚 being 每季可奋起一次。
//! 4. **束缚** —— 饥饿的 being 可接受奴役。
//! 5. **创立** —— 先一个帮派，再一个秘密结社。
//! 6. **成员** —— 先晋升见习者，再招募新人。
//! 7. **地盘争夺** —— 同一地点的两个帮派交换影响力。
//! 8. **暴露** —— 一个结社失去隐秘与影响力，其成员可能叛逃。
//!
//! 释放先于束缚，所以在某个 tick 被释放的 being 不会被同一 tick 的
//! 束缚轮次立刻重新认领；暴露放在最后，因为叛逃会读取它写出的东西。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 `HashMap`。being、帮派与结社按
//! [`std::collections::BTreeMap`] 顺序遍历，候选列表在截断之前先排序，
//! 唯一的随机性来自系统自己的 [`world_rng`] 流，按 being 或按
//! 地点为键。每个循环都有上限，所以拥挤的世界与空世界的代价相同。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use crate::underworld::{
    self, FreedomMove, Gang, GangCause, GangHit, IdentityFact, IdentityMove, IdentityState,
    Society, SocietyExposed,
};

/// underworld 系统的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(23);

/// underworld 多久被复查一次：每个 tick，所以首领的死亡落在它发生的那一 tick。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society, StateLens::Narrative],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 一个完整的基点尺度，用于与 `*_BP` 概率比较的掷骰。
const BP_SCALE: u32 = 10_000;

/// 某个 being 在结社所在地点被招募的概率，以基点计。
pub const RECRUIT_BP: i64 = 2_000;

/// 一个见习者为可被晋升前要服役多少本世界日。
pub const PROMOTE_DAYS: u32 = 90;

/// 被暴露的成员叛逃的概率，以基点计。
pub const DEFECT_BP: i64 = 3_000;

/// 单个 tick 最多可写出多少条身份事实。
pub const MAX_IDENTITY_PER_TICK: usize = 2;

/// 单个 tick 最多可考虑多少次招募尝试。
pub const MAX_RECRUITS_PER_TICK: usize = 2;

/// underworld 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct UnderworldSystem;

impl UnderworldSystem {
    /// 一个新的 underworld 系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for UnderworldSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let bonded_kind = resolve(underworld::bonded_kind())?;
        let freed_kind = resolve(underworld::freed_kind())?;
        let revolt_kind = resolve(underworld::revolt_kind())?;
        let gang_kind = resolve(underworld::gang_kind())?;
        let gang_hit_kind = resolve(underworld::gang_hit_kind())?;
        let society_kind = resolve(underworld::society_kind())?;
        let exposed_kind = resolve(underworld::exposed_kind())?;
        let identity_kind = resolve(underworld::identity_kind())?;

        let day = underworld::day_of(cx.state, now);
        let year = underworld::year_of(cx.state, now);
        let season = underworld::season_of(cx.state, now);
        let ledger = underworld::ledger(cx.state, now);

        let mut deaths: Vec<EntityId> = crate::life::deaths_this_tick(cx.events)
            .iter()
            .map(|event| event.subject())
            .collect();
        deaths.sort_unstable();
        deaths.dedup();

        write_leader_deaths(&deaths, &ledger, &gang_hit_kind, out);
        write_manumissions(cx.state, &ledger, day, &freed_kind, out);
        write_revolts(cx.state, &ledger, day, season, &revolt_kind, out);
        write_bonds(cx.state, &ledger, day, &bonded_kind, out);

        // 创立、招募、地盘争夺与暴露都按本世界年计，所以它们
        // 每个本世界日掷一次，在当天的第一个 tick。上面的分支每个 tick 都跑，
        // 因为每一个都由状态转移而非概率门控：已经被束缚的 being
        // 不能再被束缚，而首领的死亡恰好在一个 tick 的变更窗口中可见。
        // 的变更窗口恰好只有一个 tick。
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let mut identity_budget = MAX_IDENTITY_PER_TICK;
        write_foundings(
            cx,
            &ledger,
            day,
            year,
            &gang_kind,
            &society_kind,
            &identity_kind,
            &mut identity_budget,
            out,
        )?;
        write_membership(cx, &ledger, day, &identity_kind, &mut identity_budget, out)?;
        write_turf_wars(cx, &ledger, &gang_hit_kind, out)?;
        write_exposures(
            cx,
            &ledger,
            day,
            &exposed_kind,
            &identity_kind,
            &mut identity_budget,
            out,
        )?;

        Ok(())
    }
}

/// 解析一个事实种类，把命名失败转成系统错误。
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

/// 从 `stream` 抽取一次基点掷骰。
fn draw(stream: &mut world_rng::RngStream) -> Result<u32, SystemError> {
    stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })
}

/// 一次基点掷骰是否落在 `probability_bp` 之下。
const fn hits(roll: u32, probability_bp: i64) -> bool {
    (roll as i64) < probability_bp
}

/// 首领在本 tick 死亡的帮派失去影响力。
fn write_leader_deaths(
    deaths: &[EntityId],
    ledger: &underworld::UnderworldLedger,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut written = 0usize;
    for deceased in deaths {
        if written >= underworld::MAX_GANG_HITS_PER_TICK {
            break;
        }
        let Some(gang) = ledger.gang_of_leader(*deceased) else {
            continue;
        };
        let hit = GangHit {
            gang_id: gang.gang_id,
            influence: underworld::clamp_score(
                i64::from(gang.influence) - underworld::LEADER_DEATH_LOSS,
            ),
            cause: GangCause::LeaderDeath,
        };
        push(out, kind, gang.leader, hit.to_payload());
        written += 1;
    }
}

/// 结束某个期限已满的 being 的服务。
fn write_manumissions(
    state: &WorldState,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    for (being, reason) in underworld::manumission_candidates(state, ledger, day) {
        // 由表来决定，而不是候选列表：不是一条边的释奴是
        // 策略里的 bug，照写它会破坏 CAP-055 唯一真实的承诺。
        if underworld::transition(ledger.freedom_state(being), FreedomMove::Manumit, 0).is_none() {
            continue;
        }
        push(
            out,
            kind,
            being,
            underworld::Servitude::release_payload(being, day, reason),
        );
    }
}

/// 让一个有同伴的被束缚 being 奋起。
fn write_revolts(
    state: &WorldState,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    season: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    for being in underworld::revolt_candidates(state, ledger, season) {
        if underworld::transition(ledger.freedom_state(being), FreedomMove::Revolt, 0).is_none() {
            continue;
        }
        push(
            out,
            kind,
            being,
            underworld::Servitude::revolt_payload(being, day),
        );
    }
}

/// 让一个饥饿的 being 接受奴役。
fn write_bonds(
    state: &WorldState,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    for (being, holder) in underworld::bonding_candidates(state, ledger, day) {
        let current = ledger.freedom_state(being);
        let days = ledger.days_since_manumission(being, day).unwrap_or(0);
        // `Rebind` 需要保护窗口；`Bond` 总是可以。表知道是哪一种。
        let movement = if current == underworld::FreedomState::Manumitted {
            FreedomMove::Rebind
        } else {
            FreedomMove::Bond
        };
        if underworld::transition(current, movement, days).is_none() {
            continue;
        }
        push(
            out,
            kind,
            being,
            underworld::Servitude::bond_payload(being, holder, day),
        );
    }
}

/// 在世界允许的地方创立一个帮派和一个秘密结社。
#[allow(clippy::too_many_arguments)]
fn write_foundings(
    cx: &SystemContext<'_>,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    year: u32,
    gang_kind: &KindId,
    society_kind: &KindId,
    identity_kind: &KindId,
    identity_budget: &mut usize,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut founded = 0usize;
    for founder in underworld::gang_founders(cx.state, ledger) {
        if founded >= underworld::MAX_FOUNDINGS_PER_TICK {
            break;
        }
        let Some(record) = cx.state.society.beings.get(&founder) else {
            continue;
        };
        let mut stream = cx.rng.stream(founder, Purpose::Faction);
        let chance = draw(&mut stream)?;
        if !hits(chance, underworld::GANG_FOUND_BP) {
            continue;
        }
        let gang = Gang {
            gang_id: underworld::gang_id_for(year, founder),
            leader: founder,
            location: record.location,
            influence: underworld::GANG_BASE_INFLUENCE,
            day,
        };
        push(out, gang_kind, founder, gang.to_payload());
        founded += 1;
    }

    let mut society_founded = 0usize;
    for founder in underworld::society_founders(cx.state, ledger) {
        if society_founded >= underworld::MAX_FOUNDINGS_PER_TICK {
            break;
        }
        if !cx.state.society.beings.contains_key(&founder) {
            continue;
        }
        let mut stream = cx.rng.stream(founder, Purpose::Religion);
        let chance = draw(&mut stream)?;
        if !hits(chance, underworld::SOCIETY_FOUND_BP) {
            continue;
        }
        let doctrine = stream
            .next_u32_below(u32::from(underworld::DOCTRINE_CODE_MAX) + 1)
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?;
        let society = Society {
            society_id: underworld::society_id_for(year, founder),
            leader: founder,
            doctrine: u8::try_from(doctrine).unwrap_or(0),
            influence: underworld::SOCIETY_BASE_INFLUENCE,
            secrecy: underworld::SOCIETY_BASE_SECRECY,
            day,
        };
        push(out, society_kind, founder, society.to_payload());
        society_founded += 1;
        // 创立者从第一条事实起就是这个结社的首领。
        if *identity_budget > 0
            && underworld::identity_transition(IdentityState::Outsider, IdentityMove::Lead)
                .is_some()
        {
            let fact = IdentityFact {
                being: founder,
                society_id: society.society_id,
                state: IdentityState::Leader,
                day,
            };
            push(out, identity_kind, founder, fact.to_payload());
            *identity_budget -= 1;
        }
    }
    Ok(())
}

/// 晋升服役时间已够长的见习者，然后招募新人。
fn write_membership(
    cx: &SystemContext<'_>,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    kind: &KindId,
    identity_budget: &mut usize,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    for (being, facts) in &ledger.identity {
        if *identity_budget == 0 {
            break;
        }
        let Some(last) = facts.last() else {
            continue;
        };
        if last.state != IdentityState::Initiate {
            continue;
        }
        if day.saturating_sub(last.day) < PROMOTE_DAYS {
            continue;
        }
        if underworld::identity_transition(last.state, IdentityMove::Promote).is_none() {
            continue;
        }
        let fact = IdentityFact {
            being: *being,
            society_id: last.society_id,
            state: IdentityState::Member,
            day,
        };
        push(out, kind, *being, fact.to_payload());
        *identity_budget -= 1;
    }

    let mut recruits = 0usize;
    for society in ledger.societies.values() {
        if recruits >= MAX_RECRUITS_PER_TICK || *identity_budget == 0 {
            break;
        }
        let Some(leader) = cx.state.society.beings.get(&society.leader) else {
            continue;
        };
        if !leader.alive {
            continue;
        }
        let location = leader.location;
        let mut takers: Vec<EntityId> = cx
            .state
            .society
            .beings
            .values()
            .filter(|being| being.alive && being.location == location && being.id != society.leader)
            .map(|being| being.id)
            .collect();
        takers.sort_unstable();
        takers.truncate(MAX_RECRUITS_PER_TICK);
        for taker in takers {
            if recruits >= MAX_RECRUITS_PER_TICK || *identity_budget == 0 {
                break;
            }
            let state = ledger.identity_state(taker, society.society_id);
            if underworld::identity_transition(state, IdentityMove::Recruit).is_none() {
                continue;
            }
            let mut stream = cx.rng.stream(taker, Purpose::Narrative);
            let chance = draw(&mut stream)?;
            if !hits(chance, RECRUIT_BP) {
                continue;
            }
            let fact = IdentityFact {
                being: taker,
                society_id: society.society_id,
                state: IdentityState::Initiate,
                day,
            };
            push(out, kind, taker, fact.to_payload());
            *identity_budget -= 1;
            recruits += 1;
        }
    }
    Ok(())
}

/// 同一地点的两个帮派交换影响力。
fn write_turf_wars(
    cx: &SystemContext<'_>,
    ledger: &underworld::UnderworldLedger,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for (first_id, second_id) in underworld::turf_war_candidates(ledger) {
        if written + 2 > underworld::MAX_GANG_HITS_PER_TICK {
            break;
        }
        let (Some(first), Some(second)) = (
            ledger.gangs.get(&first_id).copied(),
            ledger.gangs.get(&second_id).copied(),
        ) else {
            continue;
        };
        let mut stream = cx.rng.stream(first.location, Purpose::Conflict);
        let chance = draw(&mut stream)?;
        if !hits(chance, underworld::TURF_WAR_BP) {
            continue;
        }
        for gang in [first, second] {
            let hit = GangHit {
                gang_id: gang.gang_id,
                influence: underworld::clamp_score(
                    i64::from(gang.influence) - underworld::TURF_INFLUENCE_LOSS,
                ),
                cause: GangCause::TurfWar,
            };
            push(out, kind, gang.leader, hit.to_payload());
        }
        written += 2;
    }
    Ok(())
}

/// 暴露到期的结社，并让它们的成员离开。
#[allow(clippy::too_many_arguments)]
fn write_exposures(
    cx: &SystemContext<'_>,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    kind: &KindId,
    identity_kind: &KindId,
    identity_budget: &mut usize,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    for society_id in underworld::exposure_candidates(ledger) {
        let Some(society) = ledger.societies.get(&society_id).copied() else {
            continue;
        };
        let mut stream = cx.rng.stream(society.leader, Purpose::Conflict);
        let chance = draw(&mut stream)?;
        if !hits(chance, underworld::EXPOSED_BP) {
            continue;
        }
        let exposed = SocietyExposed {
            society_id,
            secrecy: underworld::clamp_score(
                i64::from(society.secrecy) - underworld::EXPOSED_SECRECY_LOSS,
            ),
            influence: underworld::clamp_score(
                i64::from(society.influence) - underworld::EXPOSED_INFLUENCE_LOSS,
            ),
            day,
        };
        push(out, kind, society.leader, exposed.to_payload());

        // 暴露才是让成员离开的原因：没人会从一个无人知晓的秘密中叛逃。
        let mut members: Vec<EntityId> = ledger
            .identity
            .iter()
            .filter(|(_, facts)| {
                facts
                    .iter()
                    .rev()
                    .find(|fact| fact.society_id == society_id)
                    .is_some_and(|fact| {
                        fact.state == IdentityState::Initiate || fact.state == IdentityState::Member
                    })
            })
            .map(|(being, _)| *being)
            .collect();
        members.sort_unstable();
        for member in members {
            if *identity_budget == 0 {
                break;
            }
            let state = ledger.identity_state(member, society_id);
            if underworld::identity_transition(state, IdentityMove::Defect).is_none() {
                continue;
            }
            let mut stream = cx.rng.stream(member, Purpose::Faction);
            let chance = draw(&mut stream)?;
            if !hits(chance, DEFECT_BP) {
                continue;
            }
            let fact = IdentityFact {
                being: member,
                society_id,
                state: IdentityState::Defected,
                day,
            };
            push(out, identity_kind, member, fact.to_payload());
            *identity_budget -= 1;
        }
    }
    Ok(())
}
