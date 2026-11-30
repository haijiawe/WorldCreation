//! `exploration`（id 33）：地下城被发现与深入地城，任务被发布与关闭。
//!
//! # 本系统是什么，不是什么
//!
//! 它是 [`crate::exploration::dungeon`] 与 [`crate::exploration::quest`] 之外的一层壳。
//! 那些模块拥有记录模型、闭集与概率曲线；本系统
//! 决定 *哪一条* 记录在某一天被写入。
//!
//! **默认不做自动远征。** R15 起，`ExplorationSystem::new()` 不发现地下城、不替任何人
//! 决定深入；只有显式启用 `with_automatic_expeditions(true)` 的注册表（测试或未来的
//! 地下城玩法）才走旧路径。默认世界因此不会出现“系统挑中标识符最小的活人去送死”。
//!
//! 它不给 being 一条勇气分数，也不给聚落一个地下城计数。一次深入是关于
//! 某座地下城与某个 being 的事实，而探索者的死亡是普通死亡：
//! 同一个 [`crate::change::Mutation::SetBeingAlive`] 和同一条 `being.died` 事实，正是 needs 系统与
//! war 系统所写入的。
//!
//! # 为什么边疆住在它自己的系统里（id 34）
//!
//! 绘制路线、建立殖民地与接触一个物种，是关于世界 *形状* 的陈述，
//! 而地下城与任务则是关于其 *人民* 的陈述。它们折叠不同的
//! 账本、拥有不同的上限，因此它们是拥有两个描述符的两个系统，
//! 而不是一个什么都声明一点的系统。
//!
//! # 一天内的事务顺序
//!
//! 1. **发现**——有人群的区域可能显现一座地下城，一天至多一座。
//! 2. **深入**（仅显式启用时）——未被尝试的地下城可由其区域中序号最小的活 being 深入，
//!    一天至多一次；致命掷骰会真正杀死深入者。
//! 3. **发布**——一个 being 可以发布任务，一天至多一个。
//! 4. **关闭**——开放的任务可以被其发布者关闭，一天至多一个。
//!
//! 发现先于深入，因此今天发现的地下城今天就能被尝试；发布先于
//! 关闭，因此任务可以在同一天既被发布又被应答，旧引擎的
//! `alliance` 发布正是如此。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 `HashMap`。区域、地下城、beings 与任务按
//! 标识符升序访问，唯一的随机性是系统自身的 [`world_rng`] 流，
//! 按区域或按 being 键入。每个循环都有上限，整套规则由本地日的
//! 第一个 tick 设闸：按天引述的概率若每个 tick 掷一次，会在第一天内变成
//! 必然事件。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::death::{DeathCause, append_death_cause};
use crate::error::SystemError;
use crate::exploration::{self, DungeonLedger, dungeon};
use crate::exploration::{QuestLedger, quest};
use crate::system::{System, SystemContext};
use crate::systems::needs_system::DEATH_PAYLOAD_LEN;

/// exploration 系统的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(33);

/// 世界多久探索一次：每个 tick，因此日闸能把规则限制到一天一次。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 一天最多可显现多少座地下城。
pub const MAX_DISCOVERIES_PER_DAY: usize = 1;

/// 一天最多可深入多少座地下城。
pub const MAX_DELVES_PER_DAY: usize = 1;

/// 一天最多可发布多少个任务。
pub const MAX_POSTINGS_PER_DAY: usize = 1;

/// 一天最多可关闭多少个任务。
pub const MAX_CLOSURES_PER_DAY: usize = 1;

/// 声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 完整的基点刻度，供与 `*_BP` 概率比较的掷骰使用。
const BP_SCALE: u32 = 10_000;

/// 地下城发现所用的标识符类别。
const ARTIFACT_DUNGEON: u8 = 1;

/// 任务所用的标识符类别。
const ARTIFACT_QUEST: u8 = 2;

/// exploration 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct ExplorationSystem {
    /// 是否自动发现与深入地下城。默认 `false`：模拟不替人做致命决定。
    automatic_expeditions: bool,
}

impl ExplorationSystem {
    /// 一个新的 exploration 系统（默认不自动远征）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            automatic_expeditions: false,
        }
    }

    /// 显式启用旧的地下城自动发现与深入路径。
    ///
    /// 只给测试或明确要地下城玩法的注册表用；默认注册表不启用。
    #[must_use]
    pub const fn with_automatic_expeditions(automatic_expeditions: bool) -> Self {
        Self {
            automatic_expeditions,
        }
    }
}

impl System for ExplorationSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        if !self.automatic_expeditions {
            return Ok(());
        }
        let now = cx.tick;
        let kinds = kinds()?;

        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // 没有日历就没有可引述的“一天一次”，因此这里没有任何东西为真。
            return Ok(());
        }
        // 没有区域的世界无处放地下城，也无处发布任务。对本系统而言那
        // 是一个惰性的世界，而不是坏掉的世界：与政治、军事系统遵循的
        // 规则相同（JOB-0042 §5.2）。
        let Some(world) = crate::politics::world_subject(cx.state) else {
            return Ok(());
        };
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let day = crate::culture::day_of(cx.state, now);
        let mut dungeons = DungeonLedger::fold(cx.state);
        let mut missions = QuestLedger::fold(cx.state);

        write_discoveries(cx, &dungeons, day, world, &kinds, out)?;
        // 账本按天折叠一次：上面发现的地下城已在其中，
        // 因为折叠发生在事实写入之前，而事实指明的标识符
        // 与折叠本会给出的相同。
        write_delves(cx, &mut dungeons, day, &kinds, out)?;
        write_postings(cx, &missions, day, &kinds, out)?;
        write_closures(cx, &mut missions, day, &kinds, out);
        Ok(())
    }
}

/// 本系统需要的事实类型，一次性解析。
struct Kinds {
    discovered: KindId,
    delved: KindId,
    posted: KindId,
    closed: KindId,
    death: KindId,
}

/// 解析每个 kind，把命名失败转成系统错误。
fn kinds() -> Result<Kinds, SystemError> {
    Ok(Kinds {
        discovered: resolve(dungeon::discovered_kind())?,
        delved: resolve(dungeon::delved_kind())?,
        death: resolve(KindId::new(
            crate::systems::chronicle_system::EVENT_KIND_BEING_DIED,
        ))?,
        posted: resolve(quest::posted_kind())?,
        closed: resolve(quest::closed_kind())?,
    })
}

/// 解析一个事实类型，把命名失败转成系统错误。
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// 压入一条以 `subject` 为主题、携带 `payload` 的事实。
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// 从 `stream` 掷一次基点骰，返回规则所需的 `i32`。
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// 每个至少容纳 [`exploration::MIN_BEINGS_TO_EXPLORE`] 个活 beings 的区域，按
/// 标识符升序排列。
fn inhabited_regions(state: &crate::state::WorldState) -> Vec<(EntityId, u32)> {
    let mut regions: Vec<(EntityId, u32)> = state
        .physical
        .regions
        .keys()
        .copied()
        .map(|region| {
            let crowd = state
                .society
                .beings
                .values()
                .filter(|entry| entry.alive)
                .filter(|entry| crate::politics::region_of_being(state, entry.id) == Some(region))
                .count();
            (region, u32::try_from(crowd).unwrap_or(u32::MAX))
        })
        .filter(|(_, crowd)| *crowd >= exploration::MIN_BEINGS_TO_EXPLORE)
        .collect();
    regions.sort_by_key(|(region, _)| *region);
    regions
}

/// `region` 内序号最小的活标识符。
fn lowest_living(state: &crate::state::WorldState, region: EntityId) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .filter(|entry| crate::politics::region_of_being(state, entry.id) == Some(region))
        .map(|entry| entry.id)
        .min()
}

/// 任何地方序号最小的活标识符，即发布任务的人。
fn lowest_living_anywhere(state: &crate::state::WorldState) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .map(|entry| entry.id)
        .min()
}

/// 在有人群的区域显现一座地下城，一天至多一次。
fn write_discoveries(
    cx: &SystemContext<'_>,
    dungeons: &DungeonLedger,
    day: u32,
    world: EntityId,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_DISCOVERIES_PER_DAY == 0 || dungeons.is_full() {
        return Ok(());
    }
    let mut written = 0usize;
    for (region, _crowd) in inhabited_regions(cx.state) {
        if written >= MAX_DISCOVERIES_PER_DAY {
            break;
        }
        let mut stream = cx.rng.stream(region, Purpose::Event);
        let roll = draw(&mut stream)?;
        if roll > exploration::DUNGEON_DISCOVER_PROBABILITY_BP {
            continue;
        }
        let tier_roll = draw(&mut stream)?;
        let tier = dungeon::DungeonTier::from_code(exploration::tier_of(
            u8::try_from(tier_roll.rem_euclid(i32::from(exploration::MAX_DUNGEON_TIER)))
                .unwrap_or(0)
                .saturating_add(1),
        ))
        .unwrap_or(dungeon::DungeonTier::Shallow);
        let found = dungeon::Dungeon {
            dungeon_id: exploration::artifact_id(ARTIFACT_DUNGEON, day, region),
            region,
            tier,
            day,
        };
        // 地下城挂在它被发现的区域名下：地下城不是实体，因此
        // 不能成为 subject，而区域正是该事实所关于的对象。
        let _ = world;
        push(out, &kinds.discovered, region, found.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// 让一座地下城被深入，并让一次致命深入杀死深入者。
fn write_delves(
    cx: &SystemContext<'_>,
    dungeons: &mut DungeonLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_DELVES_PER_DAY == 0 {
        return Ok(());
    }
    let mut written = 0usize;
    for found in dungeons.untried() {
        if written >= MAX_DELVES_PER_DAY {
            break;
        }
        let Some(delver) = lowest_living(cx.state, found.region) else {
            continue;
        };
        // 已经杀死过该 being 的地下城不会被他同一个人再次深入：
        // 折叠就是对这件事的记忆，而不是记录上的标志位。
        if dungeons.delved_by(delver).contains(&found.dungeon_id) {
            continue;
        }
        let mut stream = cx.rng.stream(delver, Purpose::Population);
        let lethal_roll = draw(&mut stream)?;
        let outcome = if lethal_roll < found.tier.lethal_bp() {
            dungeon::DelveOutcome::Perished
        } else {
            let claim_roll = draw(&mut stream)?;
            if claim_roll < found.tier.cost_bp() {
                dungeon::DelveOutcome::Claimed
            } else {
                dungeon::DelveOutcome::Repelled
            }
        };
        let delve = dungeon::Delve {
            dungeon_id: found.dungeon_id,
            delver,
            outcome,
            day,
        };
        // 深入挂在 地下城所属区域名下，原因同发现一样。
        push(out, &kinds.delved, found.region, delve.to_payload());
        dungeons.delve(delve);
        if !outcome.survives()
            && let Some(entry) = cx.state.society.beings.get(&delver)
        {
            out.push(Mutation::SetBeingAlive {
                id: delver,
                value: false,
            });
            let mut payload = Vec::with_capacity(DEATH_PAYLOAD_LEN);
            payload.extend_from_slice(&cx.tick.get().to_le_bytes());
            payload.extend_from_slice(&entry.hunger.get().to_le_bytes());
            push(out, &kinds.death, delver, payload);
            append_death_cause(out, SYSTEM_ID, delver, DeathCause::Exploration)?;
        }
        written = written.saturating_add(1);
    }
    Ok(())
}

/// 让一个 being 发布任务，一天至多一次。
fn write_postings(
    cx: &SystemContext<'_>,
    missions: &QuestLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_POSTINGS_PER_DAY == 0 || missions.is_full() {
        return Ok(());
    }
    let mut written = 0usize;
    let Some(poster) = lowest_living_anywhere(cx.state) else {
        return Ok(());
    };
    let mut stream = cx.rng.stream(poster, Purpose::Event);
    let roll = draw(&mut stream)?;
    if roll > exploration::QUEST_POST_PROBABILITY_BP {
        return Ok(());
    }
    let kind_roll = draw(&mut stream)?;
    let kind = quest::QuestKind::from_code(u8::try_from(kind_roll.rem_euclid(3)).unwrap_or(0))
        .unwrap_or(quest::QuestKind::Generic);
    let mission = quest::Quest {
        quest_id: exploration::artifact_id(ARTIFACT_QUEST, day, poster),
        poster,
        // 旧引擎从本世界并不携带的生命模拟状态中选择目标，因此这里的
        // 发布不指明任何目标。这是一条记录在案的偏差，而非疏漏。
        target: None,
        reward: kind.reward(),
        kind,
        day,
    };
    if written < MAX_POSTINGS_PER_DAY {
        push(out, &kinds.posted, poster, mission.to_payload());
        written = written.saturating_add(1);
    }
    let _ = written;
    Ok(())
}

/// 让一个开放任务被发布它的 being 关闭。
fn write_closures(
    cx: &SystemContext<'_>,
    missions: &mut QuestLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) {
    if MAX_CLOSURES_PER_DAY == 0 {
        return;
    }
    let mut written = 0usize;
    for open in missions.open() {
        if written >= MAX_CLOSURES_PER_DAY {
            break;
        }
        // 发布者已消失的任务无法被其应答。
        let Some(entry) = cx.state.society.beings.get(&open.poster) else {
            continue;
        };
        if !entry.alive {
            continue;
        }
        let mut roll = 0i32;
        let mut stream = cx.rng.stream(open.poster, Purpose::Population);
        if let Ok(value) = stream.next_u32_below(BP_SCALE) {
            roll = i32::try_from(value).unwrap_or(i32::MAX);
        }
        if roll > open.kind.close_bp() {
            continue;
        }
        let outcome_roll = stream
            .next_u32_below(BP_SCALE)
            .map(|value| i32::try_from(value).unwrap_or(i32::MAX))
            .unwrap_or(0);
        // 多数被关闭的任务成功；三分之一以坏结局收场，而两种坏结局
        // 由一次普通掷骰区分，而不是由隐藏状态。
        let outcome = if outcome_roll < 6_600 {
            quest::QuestOutcome::Completed
        } else if outcome_roll < 8_300 {
            quest::QuestOutcome::Mourned
        } else {
            quest::QuestOutcome::Abandoned
        };
        let close = quest::QuestClose {
            quest_id: open.quest_id,
            closer: open.poster,
            outcome,
            day,
        };
        push(out, &kinds.closed, open.poster, close.to_payload());
        missions.close(close);
        written = written.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 系统标识符正是注册表所期望的那一个。
    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(META.id.get(), 33);
    }

    /// 系统写入社会（深入者可能死亡）与叙事（每一条事实）。
    #[test]
    fn the_system_declares_the_lenses_it_writes() {
        let writes = META.writes;
        assert!(writes.contains(&StateLens::Society));
        assert!(writes.contains(&StateLens::Narrative));
    }

    /// 系统每个 tick 运行，因此日闸能把其规则限制到一天一次。
    #[test]
    fn the_system_runs_every_tick() {
        assert_eq!(META.cadence, Cadence::EVERY_TICK);
    }
}
