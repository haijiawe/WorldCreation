//! `frontier`（id 34）：绘制海路、建立殖民地、接触物种，并
//! 派出远征队。
//!
//! # 本系统是什么，以及不是什么
//!
//! 这是 [`crate::exploration::frontier`] 的外壳。那个模块拥有记录模型、
//! 封闭集合与上限；本系统决定某一天写下*哪条*记录。
//!
//! 它不给 being 一个野心分数，也不给世界一张星系图。路线是关于
//! 两个地点的事实，殖民地是关于一个区域的事实，接触是关于整个世界的事实，
//! 远征则是关于一个区域和一个 being 的事实。旧引擎存在记录上的其他内容 ——
//! 行星名、物种名、以自由文本表示的殖民地资源清单 —— 都是散文，
//! 而散文属于叙事旁路（D-NARR-1），不属于因果日志。
//!
//! # 一天之内的办事顺序
//!
//! 1. **绘图** —— 两个地点可能获得一条路线，每天至多一条。同盟存续期间
//!    绘制的是条约路线；否则按自身概率绘制一次航行。
//! 2. **接触** —— 该世界可能遇见一个物种，每天至多一次。
//! 3. **殖民地** —— 一个区域可能建立一块殖民地，每天至多一块。
//! 4. **远征** —— 一个 being 可能前往另一个区域，每天至多一次。
//!
//! 绘图排在最先，因为路线让 frontier 的其余部分可达；
//! 远征排在最后，因为它是唯一点名某个人的记录，也是唯一
//! 其行动者在当天结束时可能已经不在的记录。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 `HashMap`。地点、区域与 being 按标识符
//! 升序访问，唯一的随机性来自本系统自己的 [`world_rng`] 流。每个循环
//! 都有上限，整套规则以本地日的第一 tick 为门槛。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::exploration::{self, FrontierLedger, frontier};
use crate::system::{System, SystemContext};

/// frontier 系统的注册 id。
pub const SYSTEM_ID: SystemId = SystemId::new(34);

/// 查看 frontier 的频率：每个 tick，以便日门禁把规则限制为每天一次。
/// day.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 一天最多绘制多少条路线。
pub const MAX_ROUTES_PER_DAY: usize = 1;

/// 一天最多遇见多少物种。
pub const MAX_CONTACTS_PER_DAY: usize = 1;

/// 一天最多建立多少块殖民地。
pub const MAX_COLONIES_PER_DAY: usize = 1;

/// 一天最多派出多少支远征队。
pub const MAX_EXPEDITIONS_PER_DAY: usize = 1;

/// 已生效的条约变成路线的概率，以基点表示。
///
/// 保留旧引擎的 `TREATY_ROUTE_PROBABILITY = 0.4`：无法航行的同盟
/// 只是一句承诺。
pub const TREATY_ROUTE_PROBABILITY_BP: i32 = 4_000;

/// 已声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 一个完整的基点刻度，用于与 `*_BP` 概率比较的掷骰。
const BP_SCALE: u32 = 10_000;

/// 已绘制路线的标识符类别。
const ARTIFACT_ROUTE: u8 = 3;

/// 殖民地的标识符类别。
const ARTIFACT_COLONY: u8 = 4;

/// 物种接触的标识符类别。
const ARTIFACT_CONTACT: u8 = 5;

/// 远征的标识符类别。
const ARTIFACT_EXPEDITION: u8 = 6;

/// 一块殖民地初始的定居者人数，加在掷骰的分布之上。
pub const COLONY_SETTLERS_BASE: u32 = 20;

/// frontier 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct FrontierSystem;

impl FrontierSystem {
    /// 一个新的 frontier 系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for FrontierSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        if u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0) == 0 {
            // 没有日历，就没有「每天一次」可引用。
            return Ok(());
        }
        // 没有区域的世界没有 frontier 可及：它是惰性的，而非损坏（JOB-0042 §5.2）。
        let Some(world) = crate::politics::world_subject(cx.state) else {
            return Ok(());
        };
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let day = crate::culture::day_of(cx.state, now);
        let mut frontier = FrontierLedger::fold(cx.state);
        let treaties = crate::politics::diplomacy::ledger(cx.state, now);

        write_routes(cx, &mut frontier, &treaties, day, world, &kinds, out)?;
        write_contacts(cx, &frontier, day, world, &kinds, out)?;
        write_colonies(cx, &mut frontier, day, &kinds, out)?;
        write_expeditions(cx, &mut frontier, day, &kinds, out)?;
        Ok(())
    }
}

/// 本系统所需的事实 kind，一次性解析。
struct Kinds {
    route: KindId,
    colony: KindId,
    contact: KindId,
    expedition: KindId,
}

/// 解析所有 kind，把命名失败转成系统错误。
fn kinds() -> Result<Kinds, SystemError> {
    Ok(Kinds {
        route: resolve(frontier::route_kind())?,
        colony: resolve(frontier::colony_kind())?,
        contact: resolve(frontier::contact_kind())?,
        expedition: resolve(frontier::expedition_kind())?,
    })
}

/// 解析一个事实 kind，把命名失败转成系统错误。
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

/// 从 `stream` 抽取一次基点掷骰，以规则所取的 `i32` 形式。
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// `region` 的最低存活标识符。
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

/// 任意位置最低的存活标识符。
fn lowest_living_anywhere(state: &crate::state::WorldState) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .map(|entry| entry.id)
        .min()
}

/// 在两个地点之间绘制一条路线，每天至多一次。
fn write_routes(
    cx: &SystemContext<'_>,
    frontier: &mut FrontierLedger,
    treaties: &crate::politics::diplomacy::DiplomacyLedger,
    day: u32,
    world: EntityId,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_ROUTES_PER_DAY == 0 || frontier.route_count() >= exploration::MAX_ROUTES {
        return Ok(());
    }
    let locations: Vec<EntityId> = cx.state.physical.locations.keys().copied().collect();
    if locations.len()
        < usize::try_from(exploration::MIN_LOCATIONS_FOR_ROUTES).unwrap_or(usize::MAX)
    {
        return Ok(());
    }
    let mut written = 0usize;
    // 按标识符升序遍历配对，因此同一个世界总是先尝试同一对，
    // 且每天不会有配对被尝试两次。
    for index in 0..locations.len().saturating_sub(1) {
        if written >= MAX_ROUTES_PER_DAY {
            break;
        }
        let first = locations[index];
        let second = locations[index + 1];
        if frontier.route_between(first, second).is_some() {
            continue;
        }
        // 条约路线只在两地家族之间的同盟存续期间存在，
        // 因此掷骰针对的是同盟。
        let allied = match (
            crate::society::faction_of(cx.state, first),
            crate::society::faction_of(cx.state, second),
        ) {
            (Some(a), Some(b)) => treaties.allied(a, b),
            _ => false,
        };
        let mut stream = cx.rng.stream(first, Purpose::Event);
        let roll = draw(&mut stream)?;
        let chance = if allied {
            TREATY_ROUTE_PROBABILITY_BP
        } else {
            exploration::ROUTE_DISCOVER_PROBABILITY_BP
        };
        if i64::from(roll) > i64::from(chance) {
            continue;
        }
        let safety_roll = draw(&mut stream)?;
        let safety = exploration::safety_of(
            1u8.saturating_add(
                u8::try_from(safety_roll.rem_euclid(i32::from(exploration::MAX_ROUTE_SAFETY) + 1))
                    .unwrap_or(0),
            )
            .min(exploration::MAX_ROUTE_SAFETY),
        );
        let route = frontier::Route {
            route_id: exploration::artifact_id(ARTIFACT_ROUTE, day, first),
            from: first,
            to: second,
            safety,
            kind: if allied {
                frontier::RouteKind::Treaty
            } else {
                frontier::RouteKind::Voyage
            },
            day,
        };
        // 路线挂在世界的驻地所在区域上：它连接两个地方，所以两者都
        // 不是主体，但两者都被提及。
        push(out, &kinds.route, world, route.to_payload());
        frontier.chart(route);
        written = written.saturating_add(1);
    }
    Ok(())
}

/// 让该世界遇见一个物种，每天至多一次。
fn write_contacts(
    cx: &SystemContext<'_>,
    frontier: &FrontierLedger,
    day: u32,
    world: EntityId,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_CONTACTS_PER_DAY == 0 || frontier.contact_count() >= exploration::MAX_ALIEN_RACES {
        return Ok(());
    }
    let mut stream = cx.rng.stream(world, Purpose::Event);
    let roll = draw(&mut stream)?;
    if roll > exploration::FIRST_CONTACT_PROBABILITY_BP {
        return Ok(());
    }
    let tech_roll = draw(&mut stream)?;
    let stance_roll = draw(&mut stream)?;
    let tech_level = exploration::tech_of(
        1u8.saturating_add(
            u8::try_from(tech_roll.rem_euclid(i32::from(exploration::MAX_TECH_LEVEL) + 1))
                .unwrap_or(0),
        )
        .min(exploration::MAX_TECH_LEVEL),
    );
    let stance = frontier::Stance::from_code(u8::try_from(stance_roll.rem_euclid(5)).unwrap_or(0))
        .unwrap_or(frontier::Stance::Unknown);
    let contact = frontier::Contact {
        race_id: exploration::artifact_id(ARTIFACT_CONTACT, day, world),
        tech_level,
        stance,
        day,
    };
    push(out, &kinds.contact, world, contact.to_payload());
    Ok(())
}

/// 让一个有人的区域建立一块殖民地，每天至多一块。
fn write_colonies(
    cx: &SystemContext<'_>,
    frontier: &mut FrontierLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_COLONIES_PER_DAY == 0 || frontier.colony_count() >= exploration::MAX_COLONIES {
        return Ok(());
    }
    let mut written = 0usize;
    for region in cx.state.physical.regions.keys().copied() {
        if written >= MAX_COLONIES_PER_DAY {
            break;
        }
        if lowest_living(cx.state, region).is_none() {
            continue;
        }
        let mut stream = cx.rng.stream(region, Purpose::Population);
        let roll = draw(&mut stream)?;
        if roll > exploration::COLONY_FOUND_PROBABILITY_BP {
            continue;
        }
        let resource_roll = draw(&mut stream)?;
        let settlers_roll = draw(&mut stream)?;
        let resource = frontier::ResourceKind::from_code(
            u8::try_from(resource_roll.rem_euclid(8)).unwrap_or(0),
        )
        .unwrap_or(frontier::ResourceKind::Ore);
        let settlers = COLONY_SETTLERS_BASE
            .saturating_add(u32::try_from(settlers_roll.rem_euclid(200)).unwrap_or(0));
        let colony = frontier::Colony {
            colony_id: exploration::artifact_id(ARTIFACT_COLONY, day, region),
            mother: region,
            resource,
            population: settlers,
            day,
        };
        // 殖民地挂在它的母区域上：由该区域建立，也向它负责。
        push(out, &kinds.colony, region, colony.to_payload());
        frontier.settle(colony);
        written = written.saturating_add(1);
    }
    Ok(())
}

/// 让一个 being 前往另一个区域，每天至多一次。
fn write_expeditions(
    cx: &SystemContext<'_>,
    frontier: &mut FrontierLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_EXPEDITIONS_PER_DAY == 0 || frontier.expedition_count() >= exploration::MAX_EXPEDITIONS {
        return Ok(());
    }
    let Some(leader) = lowest_living_anywhere(cx.state) else {
        return Ok(());
    };
    let Some(home) = crate::politics::region_of_being(cx.state, leader) else {
        return Ok(());
    };
    let destinations: Vec<EntityId> = cx
        .state
        .physical
        .regions
        .keys()
        .copied()
        .filter(|region| *region != home)
        .collect();
    let Some(destination) = destinations.first().copied() else {
        return Ok(());
    };
    let mut stream = cx.rng.stream(leader, Purpose::Event);
    let roll = draw(&mut stream)?;
    if roll > exploration::EXPEDITION_PROBABILITY_BP {
        return Ok(());
    }
    if frontier
        .led_by(leader)
        .iter()
        .any(|entry| entry.destination == destination)
    {
        return Ok(());
    }
    let expedition = frontier::Expedition {
        expedition_id: exploration::artifact_id(ARTIFACT_EXPEDITION, day, leader),
        leader,
        destination,
        day,
    };
    push(out, &kinds.expedition, leader, expedition.to_payload());
    frontier.launch(expedition);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 系统标识符就是注册表所期望的那个。
    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(META.id.get(), 34);
    }

    /// frontier 只写事实：它从不移动 being 或定居点。
    #[test]
    fn the_system_writes_only_the_narrative_lens() {
        let writes = META.writes;
        assert_eq!(writes.len(), 1);
        assert!(writes.contains(&StateLens::Narrative));
    }

    /// 保留旧引擎的条约概率，并且它保持在刻度之内。
    #[test]
    fn the_treaty_route_probability_is_the_ported_one() {
        let ported = TREATY_ROUTE_PROBABILITY_BP;
        let scale = i32::try_from(BP_SCALE).unwrap_or(i32::MAX);
        assert_eq!(ported, 4_000);
        assert!(ported <= scale);
    }
}
