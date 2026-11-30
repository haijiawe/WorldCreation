//! 探索：两个探索系统是否守住能力所声明的那份承诺。
//!
//! [`crate::exploration`] 把记录模型、封闭集合和评级作为纯数据持有；
//! [`crate::systems`] 持有把规则变成事实的两个系统。它们的单元测试一次钉住一个
//! 决定。本文件钉住的是整个 tick 尺度上的承诺，这个 tick 由
//! [`advance_once`] 驱动，且注册表只持有被测系统：
//!
//! * **a dungeon is found where people live, never where nobody lives** — a discovery always hangs
//!   在一个至少住着两个活 being 的区域上；
//! * **a perished delver is dead, and the death is a fact** — the alive count and the death facts
//!   与每一次 `perished` 下探一致，而同一次下探的生还者仍活着；
//! * **a posting names no target** — the old engine's target came from life-sim state this world
//!   并不携带，而这个偏差被钉住，而不是留给读者自己去发现；
//! * **nothing hangs off an entity the kernel would refuse** — every fact written by the two
//!   systems has a subject the world can address (this is the JOB-0042 §5.2 lesson);
//! * **a route joins two different places, a colony answers to a region that has people**.
//!
//! 这些系统在本地日的第一 tick 行动，而每条规则都按日引用，所以各分支
//! 一天一天地推进世界，而不是一 tick 一 tick 地推。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick};
use world_domain::{EventActor, EventEnvelope, SystemId};

use world_sim::exploration::dungeon::{Delve, DelveOutcome, Dungeon, DungeonTier};
use world_sim::exploration::frontier::{Colony, Contact, Expedition, Route};
use world_sim::exploration::quest::{Quest, QuestClose, QuestKind};
use world_sim::exploration::{self, dungeon, frontier, quest};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{ExplorationSystem, FrontierSystem};
use world_sim::{SystemRegistry, advance_once};

/// 默认时钟下的一个本地日。
const DAY: u64 = 24;

/// 探索系统的 id，用于按行为者过滤事实。
const EXPLORATION_SYSTEM: u16 = 33;

/// 边疆系统的 id，用于按行为者过滤事实。
const FRONTIER_SYSTEM: u16 = 34;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region(counter: u128) -> EntityId {
    entity(EntityKind::Region, counter)
}

fn location(counter: u128) -> EntityId {
    entity(EntityKind::Location, counter)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// 一个有两个区域、三个地点的世界：两个在第一个区域，一个在第二个。
///
/// being 都住在第一个区域的第一个城镇里，所以第二个区域无人
/// 居住，而第三个城镇属于一个没人住的区域。
fn exploring_world(beings: u32) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 71;
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: BTreeMap::from([
            (
                region(1),
                Region {
                    id: region(1),
                    name: "home".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(4_000),
                    x: 0,
                    y: 0,
                },
            ),
            (
                region(2),
                Region {
                    id: region(2),
                    name: "far shore".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(4_000),
                    x: 0,
                    y: 0,
                },
            ),
        ]),
        locations: BTreeMap::from([
            (
                location(1),
                Location {
                    id: location(1),
                    region: region(1),
                    name: "home town".to_owned(),
                    food_stock: Grams::new(4_000),
                    food_capacity: Grams::new(4_000),
                    regen_per_tick: Grams::ZERO,
                },
            ),
            (
                location(2),
                Location {
                    id: location(2),
                    region: region(1),
                    name: "home village".to_owned(),
                    food_stock: Grams::new(2_000),
                    food_capacity: Grams::new(2_000),
                    regen_per_tick: Grams::ZERO,
                },
            ),
            (
                location(3),
                Location {
                    id: location(3),
                    region: region(2),
                    name: "far port".to_owned(),
                    food_stock: Grams::new(2_000),
                    food_capacity: Grams::new(2_000),
                    regen_per_tick: Grams::ZERO,
                },
            ),
        ]),
        cities: std::collections::BTreeMap::new(),
    };
    for counter in 1..=u128::from(beings) {
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("explorer {counter}"),
                location: location(1),
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state
}

/// 向日志追加一条事实，就像某个系统写过它一样，并推进序号计数器。
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        world_domain::EventId::new(format!("planted_{}", sequence.get())).expect("event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        world_domain::KindId::new(kind).expect("kind"),
        EventActor::System(SystemId::new(EXPLORATION_SYSTEM)),
        subject,
        world_domain::Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("next sequence");
}

/// 探索注册表：只有被测的两个系统。
///
/// R15 起默认注册表不再自动远征；本文件测的是显式启用后的旧路径，所以这里用
/// `with_automatic_expeditions(true)` 把被测系统点亮。
fn exploring_registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(ExplorationSystem::with_automatic_expeditions(true)),
        Box::new(FrontierSystem::new()),
    ])
    .expect("the exploration pair is a valid registry")
}

/// 把世界向前推进 `days` 个本地日，一天一天地推。
fn run_days(state: &mut WorldState, registry: &SystemRegistry, days: u64) {
    for _ in 0..days {
        let until = state.meta.tick.get().saturating_add(DAY);
        while state.meta.tick.get() < until {
            advance_once(state, registry).expect("the tick runs");
        }
    }
}

/// Every fact in the log whose actor is `system`, as `(kind, subject, payload)`.
fn facts_by(state: &WorldState, system: u16) -> Vec<(String, EntityId, Vec<u8>)> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| match event.actor() {
            EventActor::System(id) => id.get() == system,
            _ => false,
        })
        .map(|event| {
            (
                event.kind().as_str().to_owned(),
                event.subject(),
                event.payload().as_bytes().to_vec(),
            )
        })
        .collect()
}

/// 解码 `system` 写入的每一条 `kind` 事实。
fn decode_all<T>(
    state: &WorldState,
    system: u16,
    kind: &str,
    decode: fn(&EventEnvelope) -> Option<T>,
) -> Vec<T> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .filter(|event| match event.actor() {
            EventActor::System(id) => id.get() == system,
            _ => false,
        })
        .filter_map(decode)
        .collect()
}

/// 日志里每条事实的主体，用于内核可寻址性分支。
fn subjects(state: &WorldState) -> Vec<EntityId> {
    state
        .narrative
        .events
        .iter()
        .map(EventEnvelope::subject)
        .collect()
}

/// 地牢被发现于有人居住的地方，从不被发现于无人居住的地方。
///
/// 世界有两个区域，而只有第一个区域住着 being，所以任何挂在
/// 第二个区域上的发现都是 bug：系统应该在掷骰之前先查人群。
#[test]
fn dungeons_are_found_only_where_people_live() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let found = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DISCOVERED,
        Dungeon::from_event,
    );
    assert!(
        !found.is_empty(),
        "four hundred days found no dungeon at all"
    );
    for entry in &found {
        assert_eq!(
            entry.region,
            region(1),
            "a dungeon was found in a region nobody lives in: {entry:?}"
        );
    }
    // 每一次发现都挂在它被发现的那个区域上，因为地牢不是一个实体，
    // 不能作为事件主体。
    let subjects_of_discoveries: BTreeSet<EntityId> = facts_by(&state, EXPLORATION_SYSTEM)
        .into_iter()
        .filter(|(kind, _, _)| kind == dungeon::EVENT_KIND_DISCOVERED)
        .map(|(_, subject, _)| subject)
        .collect();
    assert_eq!(subjects_of_discoveries, BTreeSet::from([region(1)]));
}

/// 每个本地日最多发现一个地牢。
#[test]
fn a_day_discovers_at_most_one_dungeon() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let days: Vec<u32> = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DISCOVERED,
        Dungeon::from_event,
    )
    .into_iter()
    .map(|entry| entry.day)
    .collect();
    let mut seen = BTreeSet::new();
    for day in &days {
        assert!(seen.insert(*day), "two dungeons were found on day {day}");
    }
}

/// 殒命的探索者死了，而这个死亡是一条事实，而一次下探的生还者仍然活着。
///
/// 世界被播种了三十个深渊地牢，每一个都对着 35% 的
/// 致死概率掷骰，而每一个都被尝试一次：三十天里会有足够多的下探殒命，使
/// 这个分支能把一次殒命与一次生还作对比。
#[test]
fn a_perished_delver_is_dead_and_the_death_is_a_fact() {
    let mut state = exploring_world(8);
    for index in 0..30u64 {
        let deep = Dungeon {
            dungeon_id: index + 1,
            region: region(1),
            tier: DungeonTier::Abyssal,
            day: 0,
        };
        plant(
            &mut state,
            dungeon::EVENT_KIND_DISCOVERED,
            region(1),
            deep.to_payload(),
        );
    }
    let registry = exploring_registry();
    run_days(&mut state, &registry, 40);

    let dives = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DELVED,
        Delve::from_event,
    );
    assert!(!dives.is_empty(), "thirty dungeons produced no dive at all");
    assert!(
        dives
            .iter()
            .any(|dive| dive.outcome == DelveOutcome::Perished),
        "no dive perished in forty days against a thirty-five per cent chance"
    );
    let perished: Vec<EntityId> = dives
        .iter()
        .filter(|dive| dive.outcome == DelveOutcome::Perished)
        .map(|dive| dive.delver)
        .collect();
    let causes = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        world_sim::death::EVENT_KIND_DEATH_CAUSE,
        |event| {
            Some((
                event.subject(),
                world_sim::death::DeathCause::from_code(event.payload().as_bytes()[0]),
            ))
        },
    );
    assert_eq!(
        causes.len(),
        perished.len(),
        "every perished delver must have exactly one death cause"
    );
    for delver in &perished {
        let entries: Vec<_> = causes
            .iter()
            .filter(|(subject, _)| subject == delver)
            .collect();
        assert_eq!(entries.len(), 1, "delver {delver:?} has {entries:?}");
        assert_eq!(
            entries[0].1,
            world_sim::death::DeathCause::Exploration,
            "perished delver must carry the exploration cause"
        );
    }
    // 每个探索者只被裁决一次：一个地牢最多被下探一次，所以同一个 being 不会
    // 在同一个地牢上出现两次。
    let mut tried: BTreeSet<(u64, EntityId)> = BTreeSet::new();
    for dive in &dives {
        assert!(
            tried.insert((dive.dungeon_id, dive.delver)),
            "the same delver entered the same dungeon twice: {dive:?}"
        );
    }
    // 一个 being 可能在一个地牢里生还、在之后的地牢里殒命，所以记录必须与之相符的
    // with is the *last* dive of each delver, not every dive they took.
    let mut last: BTreeMap<EntityId, &Delve> = BTreeMap::new();
    for dive in &dives {
        last.insert(dive.delver, dive);
    }
    for (delver, dive) in last {
        let entry = state
            .society
            .beings
            .get(&delver)
            .expect("a delver is a being");
        assert_eq!(
            entry.alive,
            dive.outcome.survives(),
            "a delver's life does not match the outcome of their last dive: {dive:?}"
        );
    }
}

#[test]
fn the_default_exploration_system_does_not_send_anyone_to_a_dungeon() {
    let mut state = exploring_world(8);
    for index in 0..30u64 {
        let deep = Dungeon {
            dungeon_id: index + 1,
            region: region(1),
            tier: DungeonTier::Abyssal,
            day: 0,
        };
        plant(
            &mut state,
            dungeon::EVENT_KIND_DISCOVERED,
            region(1),
            deep.to_payload(),
        );
    }
    let registry = SystemRegistry::new(vec![Box::new(ExplorationSystem::new())])
        .expect("the single system is a valid registry");
    run_days(&mut state, &registry, 40);

    let dives = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DELVED,
        Delve::from_event,
    );
    assert!(dives.is_empty(), "默认系统不得替任何人决定下探: {dives:?}");
    assert!(
        state.society.beings.values().all(|being| being.alive),
        "默认系统不得写探险死亡"
    );
    let deaths = decode_all(&state, EXPLORATION_SYSTEM, "being.died", |event| {
        Some(event.subject())
    });
    assert!(deaths.is_empty(), "默认系统不得写 being.died: {deaths:?}");
}

/// 一次委任并不指名目标，因为旧引擎是从这个世界所缺乏的某种状态里挑的。
#[test]
fn a_posting_names_no_target() {
    let mut state = exploring_world(4);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 600);

    let posted = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        quest::EVENT_KIND_POSTED,
        Quest::from_event,
    );
    assert!(
        !posted.is_empty(),
        "six hundred days posted no mission at all"
    );
    for entry in &posted {
        assert_eq!(
            entry.target, None,
            "a posting named a target the old engine's life-sim state would have to supply: {entry:?}"
        );
        assert_eq!(entry.reward, entry.kind.reward());
    }
    let kinds: BTreeSet<&str> = posted.iter().map(|entry| entry.kind.as_str()).collect();
    assert!(!kinds.is_empty());
    let _ = QuestKind::ALL;
}

/// 一个任务最多被关闭一次。
#[test]
fn a_mission_is_closed_at_most_once() {
    let mut state = exploring_world(4);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 600);

    let closed = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        quest::EVENT_KIND_CLOSED,
        QuestClose::from_event,
    );
    let mut seen = BTreeSet::new();
    for close in &closed {
        assert!(
            seen.insert(close.quest_id),
            "a mission was closed twice: {close:?}"
        );
    }
}

/// 两个系统写的任何东西都不挂在会被内核拒绝的实体上。
///
/// 这是 JOB-0042 §5.2 的教训：一个派系和一个地牢都不是可寻址的主体，而一条
/// 挂在它们之一上的事实会让 tick 在应用器处失败，而不是在测试里失败。
#[test]
fn every_fact_hangs_off_an_addressable_subject() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let written = subjects(&state);
    for subject in written {
        assert!(
            state.has_entity(subject),
            "a fact hangs off {subject:?}, which the world cannot address"
        );
        assert!(
            matches!(
                subject.kind(),
                EntityKind::Region | EntityKind::Location | EntityKind::Being
            ),
            "a fact hangs off a {:?}, which is not a region, a location or a being",
            subject.kind()
        );
    }
}

/// 一条路线连接两个不同的地点，而一个聚居地要回应一个住着人的区域。
#[test]
fn routes_join_two_places_and_colonies_answer_to_a_region() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let routes = decode_all(
        &state,
        FRONTIER_SYSTEM,
        frontier::EVENT_KIND_ROUTE,
        Route::from_event,
    );
    for route in &routes {
        assert_ne!(
            route.from, route.to,
            "a route joins a place to itself: {route:?}"
        );
        assert_eq!(route.from.kind(), EntityKind::Location);
        assert_eq!(route.to.kind(), EntityKind::Location);
        assert!(route.safety >= 1 && route.safety <= exploration::MAX_ROUTE_SAFETY);
        assert!(matches!(
            route.kind,
            frontier::RouteKind::Treaty | frontier::RouteKind::Voyage
        ));
    }
    let mut seen = BTreeSet::new();
    for route in &routes {
        let pair = if route.from <= route.to {
            (route.from, route.to)
        } else {
            (route.to, route.from)
        };
        assert!(
            seen.insert(pair),
            "the same pair was charted twice: {route:?}"
        );
    }

    let colonies = decode_all(
        &state,
        FRONTIER_SYSTEM,
        frontier::EVENT_KIND_COLONY,
        Colony::from_event,
    );
    for colony in &colonies {
        assert_eq!(colony.mother.kind(), EntityKind::Region);
        assert!(
            state.society.beings.values().any(|entry| entry.alive
                && world_sim::politics::region_of_being(&state, entry.id) == Some(colony.mother)),
            "a colony was founded by a region nobody lives in: {colony:?}"
        );
        assert!(colony.population >= world_sim::systems::frontier_system::COLONY_SETTLERS_BASE);
    }

    let contacts = decode_all(
        &state,
        FRONTIER_SYSTEM,
        frontier::EVENT_KIND_CONTACT,
        Contact::from_event,
    );
    for contact in &contacts {
        assert!(contact.tech_level >= 1 && contact.tech_level <= exploration::MAX_TECH_LEVEL);
    }

    let expeditions = decode_all(
        &state,
        FRONTIER_SYSTEM,
        frontier::EVENT_KIND_EXPEDITION,
        Expedition::from_event,
    );
    for expedition in &expeditions {
        assert_eq!(expedition.leader.kind(), EntityKind::Being);
        assert_eq!(expedition.destination.kind(), EntityKind::Region);
        assert_ne!(
            world_sim::politics::region_of_being(&state, expedition.leader),
            Some(expedition.destination),
            "an expedition was launched at the region it departed from: {expedition:?}"
        );
    }
}

/// 同一天和同一主体总是产生同一个标识符。
#[test]
fn a_facts_identifier_is_a_pure_function_of_the_day_and_the_subject() {
    let mut state = exploring_world(6);
    let registry = exploring_registry();
    run_days(&mut state, &registry, 400);

    let found = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DISCOVERED,
        Dungeon::from_event,
    );
    let mut seen = BTreeSet::new();
    for entry in &found {
        assert!(
            seen.insert(entry.dungeon_id),
            "two dungeons share an identifier: {entry:?}"
        );
        assert_eq!(
            entry.dungeon_id,
            exploration::artifact_id(1, entry.day, entry.region),
            "a dungeon's identifier is not the pure function of day and region"
        );
    }
    let _ = Tick::ZERO;
}
/// 一个地牢绝不会被同一个人下探两次。
///
/// 这道防线活在系统的 `delved_by` 查询里，而不是记录上，所以唯一能
/// observe it is the committed log: the same `(dungeon_id, delver)` pair must never appear twice.
/// 没有这个折叠，每个地牢都会保持未被尝试，而同一个探索者会每天
/// 走回同一个洞里。
#[test]
fn a_delve_pair_is_never_recorded_twice() {
    let mut state = exploring_world(4);
    let registry = exploring_registry();
    // 第一个地牢是有意致命的：它杀死区域里标识符最小的那个，这样
    // 明天就是另一个 being 来应召。如果“未尝试”停止过滤，第二个
    // being 就会走进同一个洞，同一个地牢 id 就会在日志里出现两次。
    for day in 0..12u32 {
        let payload = Dungeon {
            dungeon_id: exploration::artifact_id(1, day, region(1)),
            region: region(1),
            tier: if day == 0 {
                DungeonTier::Abyssal
            } else {
                DungeonTier::Shallow
            },
            day,
        };
        plant(
            &mut state,
            dungeon::EVENT_KIND_DISCOVERED,
            region(1),
            payload.to_payload(),
        );
    }
    run_days(&mut state, &registry, 200);

    let delved = decode_all(
        &state,
        EXPLORATION_SYSTEM,
        dungeon::EVENT_KIND_DELVED,
        Delve::from_event,
    );
    assert!(!delved.is_empty(), "no delve was ever recorded");
    let mut seen = BTreeSet::new();
    for entry in &delved {
        assert!(
            seen.insert(entry.dungeon_id),
            "a dungeon was delved more than once in the whole log: {entry:?}"
        );
    }
}
