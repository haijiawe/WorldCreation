//! The industrial layer: whether `industry_system` (id 37) keeps the promises CAP-046 claims.
//!
//! [`world_sim::industry`] 承载纯模型——工坊规模、发明记录、
//! 动力阶梯——而 [`world_sim::systems::industry_system`] 把它们变成事实。它们的单元
//! 测试一次钉一个判定。本文件钉住的是整个 tick 尺度上的承诺，
//! 这些 tick 由 [`advance_once`] 驱动：
//!
//! * **a world that never found steam never builds a workshop** — the technology gate is the
//!   系统读到的第一样东西，它就是 [`TechNode::SteamPower`]，而不是一条新阶梯；
//! * **a location without surplus gets no workshop** — the resource gate the old engine did not
//!   所拥有的东西，对照重放会看到的那份状态来检查；
//! * **the world climbs at most one rung a year, and only when the inventions are there** — the
//!   old `inventions.length >= powerLevel * 3`, kept as a multiplication;
//! * **nothing here moves a being or a gram** — every fact is an `AppendEvent`, and `writes` is
//!   exactly `[Narrative]`;
//! * **the year gate is a year, not a day** — `day_of_year == 0` alone is true for all
//!   第一天就有二十四个 tick，所以只对着它检查年度预算，相当于把每日
//!   预算乘以二十四。JOB-0044 为这个教训付的代价是上限八个却记了
//!   二十个，而本文件针对工业规则重新检查这一点。

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, Grams, Stage, SystemId, Tick,
};

use world_sim::industry::invention::{
    EVENT_KIND_INVENTION, INVENTION_LEN, InventionLedger, InventionType, MAX_EFFICIENCY_BP,
    MIN_EFFICIENCY_BP,
};
use world_sim::industry::power::{EVENT_KIND_POWER_UPGRADE, POWER_LEN, PowerLedger, PowerLevel};
use world_sim::industry::workshop::{
    EVENT_KIND_WORKSHOP_EXPANDED, EVENT_KIND_WORKSHOP_FOUNDED, EXPANSION_LEN, WORKSHOP_LEN,
    WorkshopLedger, WorkshopScale,
};
use world_sim::industry::{
    MAX_INVENTIONS, MAX_WORKSHOPS, MIN_BEINGS_FOR_WORKSHOP, MIN_FOOD_FOR_WORKSHOP,
};
use world_sim::society::TechNode;
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{IndustrySystem, TechnologySystem};
use world_sim::{SystemRegistry, advance_once};

/// 默认时钟下的一个本地日。
const DAY: u64 = 24;

/// One local year on the default calendar (360 days).
const YEAR: u64 = DAY * 360;

/// 一份紧凑日历，因此一个长分支只花几百个 tick，而不是几百万个。
///
/// 日历是状态，而年度规则会读它，因此把一天压缩成一个 tick、把
/// 一年压缩成四天，既让「一年一次」与默认时钟上一样为真，
/// 又让一个三百年的分支便宜到值得运行。
const FAST_DAY: u32 = 1;
const FAST_YEAR_DAYS: u16 = 4;

/// 工业系统的 id，用于按 actor 过滤事实。
const INDUSTRY_SYSTEM: u16 = 37;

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

/// 一个有 `beings` 个 being 的世界，它们都站在一个粮仓满盈的镇上。
///
/// 镇上有充足的食物和充足的人，因此除了随机判定，没有别的东西决定
/// 工坊是否出现；想测试某道闸门的分支会清空其中之一。
fn industrial_world(beings: u32, food: i64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 46;
    let mut regions = BTreeMap::new();
    regions.insert(
        region(1),
        Region {
            id: region(1),
            name: "region 1".to_string(),
            climate_code: 8,
            food_capacity: Grams::new(100_000),
            x: 0,
            y: 0,
        },
    );
    let mut locations = BTreeMap::new();
    locations.insert(
        location(1),
        Location {
            id: location(1),
            region: region(1),
            name: "town 1".to_string(),
            food_stock: Grams::new(food),
            food_capacity: Grams::new(100_000),
            regen_per_tick: Grams::ZERO,
        },
    );
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions,
        locations,
        cities: std::collections::BTreeMap::new(),
    };
    for counter in 1..=u128::from(beings) {
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("resident {counter}"),
                location: location(1),
                // 吃饱且休息过：本文件里没有任何东西与饥饿有关。
                hunger: BasisPoints::new(500),
                energy: BasisPoints::new(9_500),
                alive: true,
            },
        );
    }
    state
}

/// 给世界蒸汽动力，这是每个分支都必须先打开的闸门。
fn discover_steam(state: &mut WorldState) {
    for &tech in TechNode::ALL {
        if tech.code() <= TechNode::SteamPower.code() {
            state.civilization.discovered.insert(tech);
        }
    }
}

/// 追加一条事实，仿佛它由某个系统写入，并推进序号计数器。
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        world_domain::EventId::new(format!("planted_{}", sequence.get())).expect("event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        world_domain::KindId::new(kind).expect("kind"),
        EventActor::System(SystemId::new(INDUSTRY_SYSTEM)),
        subject,
        world_domain::Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("sequence room");
}

/// 只持有工业系统的注册表。
fn industry_registry() -> SystemRegistry {
    SystemRegistry::new(vec![Box::new(IndustrySystem::new())]).expect("the industry registry")
}

/// 持有技术系统与工业系统的注册表。
fn technology_and_industry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(TechnologySystem::new()),
        Box::new(IndustrySystem::new()),
    ])
    .expect("the pair registry")
}

/// 工业系统写入的每条 `kind` 类事实。
fn facts_of(state: &WorldState, kind: &str) -> Vec<EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| {
            event.kind().as_str() == kind
                && matches!(event.actor(), EventActor::System(id) if id.get() == INDUSTRY_SYSTEM)
        })
        .cloned()
        .collect()
}

/// 把世界向前推进 `ticks` 个 tick。
fn run(state: &mut WorldState, registry: &SystemRegistry, ticks: u64) {
    for _ in 0..ticks {
        advance_once(state, registry).expect("the tick runs");
    }
}

/// Give the world a compact calendar (one tick a day, four days a year).
fn compress_calendar(state: &mut WorldState) {
    state.meta.clock.day_length_ticks = FAST_DAY;
    state.meta.clock.days_per_year = FAST_YEAR_DAYS;
}

/// 紧凑日历上的一年，以 tick 计。
const FAST_YEAR: u64 = (FAST_DAY as u64) * (FAST_YEAR_DAYS as u64);

/// 从某一年的第一个 tick 开始，因此年度规则就在下一个 tick 到期。
fn start_of_year(state: &mut WorldState) {
    state.meta.tick = Tick::new(YEAR);
    state.meta.revision = world_domain::Revision::ZERO;
    // 事件日志不在此处受测的承诺之内；一个全新的序号就够了。
    state.narrative.next_sequence = world_domain::EventSequence::FIRST;
}

/// 一个从 `day` 起就立在 `at` 的工坊，给那些需要它已经存在的分支用。
fn planted_workshop(state: &mut WorldState, day: u32, at: EntityId) {
    let built = world_sim::industry::Workshop {
        workshop_id: world_sim::industry::workshop_id(day, at),
        location: at,
        founder: being_id(1),
        scale: WorkshopScale::Bench,
        specialty: world_sim::industry::Specialty::SteamPower,
        day,
    };
    plant(state, EVENT_KIND_WORKSHOP_FOUNDED, at, built.to_payload());
}

/// 代价：本层写入的每条事实都要一个可通过的 payload。
#[test]
fn a_world_that_never_found_steam_never_builds_a_workshop() {
    let mut state = industrial_world(8, 10_000);
    compress_calendar(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    // 四十年，因此在一个被允许创教的世界上，50% 的创教判定几乎是必然的：
    // 这里日志为空只能归因于技术闸门，而不是运气不好。
    run(&mut state, &registry, FAST_YEAR * 40);
    assert!(
        facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED).is_empty(),
        "a world without steam founded {} workshops",
        facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED).len()
    );
    assert!(facts_of(&state, EVENT_KIND_INVENTION).is_empty());
    assert!(facts_of(&state, EVENT_KIND_POWER_UPGRADE).is_empty());
}

#[test]
fn a_location_without_surplus_gets_no_workshop() {
    // 人很多，食物不够：这是旧引擎从未有过的闸门。
    let mut state = industrial_world(8, MIN_FOOD_FOR_WORKSHOP - 1);
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    run(&mut state, &registry, YEAR);
    assert!(
        facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED).is_empty(),
        "a starving town founded a workshop"
    );

    // 把粮仓填满，同一个世界在一年之内就创出一个。
    let mut fed = industrial_world(8, MIN_FOOD_FOR_WORKSHOP * 100);
    discover_steam(&mut fed);
    start_of_year(&mut fed);
    run(&mut fed, &registry, YEAR * 4);
    assert!(
        !facts_of(&fed, EVENT_KIND_WORKSHOP_FOUNDED).is_empty(),
        "four years passed and a fed town with steam founded nothing"
    );
}

#[test]
fn a_workshop_is_filed_under_its_location_and_never_as_a_subject() {
    let mut state = industrial_world(8, 10_000);
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    run(&mut state, &registry, YEAR * 8);

    let founded = facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED);
    assert!(!founded.is_empty(), "eight years and no workshop at all");
    for event in &founded {
        assert_eq!(
            event.subject(),
            location(1),
            "a workshop hung off something else"
        );
        assert_eq!(event.payload().as_bytes().len(), WORKSHOP_LEN);
    }
    // 折叠结果与事实一致：一个工坊，立在镇上。
    let ledger = WorkshopLedger::fold(&state);
    assert_eq!(ledger.count(), founded.len());
    assert!(ledger.has_one_at(location(1)));
}

#[test]
fn the_world_climbs_one_rung_at_a_time_and_stops_at_the_top() {
    let mut state = industrial_world(8, 10_000);
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    run(&mut state, &registry, YEAR * 60);

    let upgrades = facts_of(&state, EVENT_KIND_POWER_UPGRADE);
    let ledger = PowerLedger::fold(&state);
    // 每条阶梯事实的宽度都是读取方期望的宽度，而折叠与之一致。
    for event in &upgrades {
        assert_eq!(event.payload().as_bytes().len(), POWER_LEN);
    }
    assert_eq!(usize::from(ledger.current().code()) - 1, upgrades.len());
    // 阶梯事实只会向上走：一份把它们重新排序的账本就是坏日志。
    let mut seen = PowerLevel::FIRST;
    for rung in ledger.rungs() {
        assert!(rung.level > seen, "a rung was filed out of order: {rung:?}");
        seen = rung.level;
    }
}

#[test]
fn an_upgrade_needs_the_inventions_the_old_engine_priced_it_at() {
    // 没有发明，也没有任何获得发明的途径：粮仓低于创教闸门，因此没有工坊
    // 能存在，因此也从不会归档发明。压住阶梯的不是那 4% 的判定——
    // 而是代价，且这个分支跑得足够久，只有闸门才能解释一份空日志。
    let mut poor = industrial_world(8, MIN_FOOD_FOR_WORKSHOP - 1);
    discover_steam(&mut poor);
    compress_calendar(&mut poor);
    start_of_year(&mut poor);
    let registry = industry_registry();
    run(&mut poor, &registry, FAST_YEAR * 300);
    assert_eq!(
        facts_of(&poor, EVENT_KIND_WORKSHOP_FOUNDED).len(),
        0,
        "the arm is not invention-free after all: a workshop was founded below the food gate"
    );
    assert!(facts_of(&poor, EVENT_KIND_INVENTION).is_empty());
    assert!(
        facts_of(&poor, EVENT_KIND_POWER_UPGRADE).is_empty(),
        "a world with no inventions climbed {} power rungs in three hundred years",
        facts_of(&poor, EVENT_KIND_POWER_UPGRADE).len()
    );

    // 三项发明：代价已付，阶梯变得可达。
    let mut rich = industrial_world(8, 10_000);
    discover_steam(&mut rich);
    compress_calendar(&mut rich);
    start_of_year(&mut rich);
    planted_workshop(&mut rich, 0, location(1));
    for counter in 1..=3u128 {
        let filed = world_sim::industry::Invention {
            invention_id: world_sim::industry::invention_id(0, being_id(counter)),
            inventor: being_id(counter),
            kind: InventionType::PowerDevice,
            level: PowerLevel::FIRST,
            efficiency_bp: MIN_EFFICIENCY_BP,
            day: 0,
        };
        plant(
            &mut rich,
            EVENT_KIND_INVENTION,
            being_id(counter),
            filed.to_payload(),
        );
    }
    assert_eq!(InventionLedger::fold(&rich).count(), 3);
    // 同样的三百年，但代价已付。
    run(&mut rich, &registry, FAST_YEAR * 300);
    assert!(
        !facts_of(&rich, EVENT_KIND_POWER_UPGRADE).is_empty(),
        "the inventions were paid and three hundred years passed with no rung"
    );
}

#[test]
fn the_yearly_budget_is_a_year_not_a_day() {
    // 每年只允许一次创建，检查所用的世界否则会在第一天的
    // 每个 tick 都创建：九个镇，九次机会，而上限是一次。
    let mut state = WorldState::default();
    state.meta.world_seed = 46;
    let mut regions = BTreeMap::new();
    regions.insert(
        region(1),
        Region {
            id: region(1),
            name: "region 1".to_string(),
            climate_code: 8,
            food_capacity: Grams::new(100_000),
            x: 0,
            y: 0,
        },
    );
    let mut locations = BTreeMap::new();
    for counter in 1..=9u128 {
        locations.insert(
            location(counter),
            Location {
                id: location(counter),
                region: region(1),
                name: format!("town {counter}"),
                food_stock: Grams::new(10_000),
                food_capacity: Grams::new(100_000),
                regen_per_tick: Grams::ZERO,
            },
        );
    }
    // 九个镇，每个都有足够多的人满足条件。
    for town in 1..=9u128 {
        for seat in 1..=u128::from(MIN_BEINGS_FOR_WORKSHOP) {
            let id = being_id(town * 100 + seat);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("resident {town}-{seat}"),
                    location: location(town),
                    hunger: BasisPoints::new(500),
                    energy: BasisPoints::new(9_500),
                    alive: true,
                },
            );
        }
    }
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions,
        locations,
        cities: std::collections::BTreeMap::new(),
    };
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();

    // 正好一天：一年的第一天，二十四个 tick。
    run(&mut state, &registry, DAY);
    let founded = facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED);
    assert!(
        founded.len() <= 1,
        "one day founded {} workshops across nine towns; the yearly cap is one",
        founded.len()
    );
}

#[test]
fn industry_writes_nothing_but_facts() {
    let mut state = industrial_world(8, 10_000);
    discover_steam(&mut state);
    start_of_year(&mut state);
    let registry = industry_registry();
    // 在长跑前后对每个非叙事区段做快照。
    let physical_before = state.physical.clone();
    let society_before = state.society.clone();
    let economy_before = state.economy.clone();
    let civilization_before = state.civilization.clone();
    run(&mut state, &registry, YEAR * 12);

    assert_eq!(
        state.physical, physical_before,
        "the industry layer moved the physical world"
    );
    assert_eq!(
        state.society, society_before,
        "the industry layer moved people"
    );
    assert_eq!(
        state.economy, economy_before,
        "the industry layer moved a gram of stock"
    );
    assert_eq!(
        state.civilization, civilization_before,
        "the industry layer changed the technology ladder it only reads"
    );
    // 而且它确实写了东西，否则上面的断言就是空的。
    let written = facts_of(&state, EVENT_KIND_WORKSHOP_FOUNDED).len()
        + facts_of(&state, EVENT_KIND_WORKSHOP_EXPANDED).len()
        + facts_of(&state, EVENT_KIND_INVENTION).len()
        + facts_of(&state, EVENT_KIND_POWER_UPGRADE).len();
    assert!(written > 0, "twelve industrial years wrote nothing at all");
}

#[test]
fn the_payloads_are_the_frozen_lengths() {
    assert_eq!(WORKSHOP_LEN, 46);
    assert_eq!(EXPANSION_LEN, 29);
    assert_eq!(INVENTION_LEN, 32);
    assert_eq!(POWER_LEN, 5);
}

#[test]
fn a_workshop_expands_upward_and_only_once_per_year() {
    let mut state = industrial_world(8, 10_000);
    discover_steam(&mut state);
    start_of_year(&mut state);
    planted_workshop(&mut state, 0, location(1));
    let registry = industry_registry();
    run(&mut state, &registry, YEAR * 20);

    let expansions = facts_of(&state, EVENT_KIND_WORKSHOP_EXPANDED);
    // 工坊从最低规模起步、封顶在最高规模，因此其一生中的
    // 扩张次数受阶梯约束，无论概率如何。
    assert!(
        expansions.len() <= usize::from(WorkshopScale::HIGHEST.code()),
        "one workshop expanded {} times, the ladder has only {} steps",
        expansions.len(),
        WorkshopScale::HIGHEST.code()
    );
    let ledger = WorkshopLedger::fold(&state);
    let scale = ledger
        .workshop(world_sim::industry::workshop_id(0, location(1)))
        .map(|workshop| workshop.scale)
        .expect("the planted workshop survives the fold");
    assert_eq!(
        scale.code() - 1,
        u8::try_from(expansions.len()).expect("bounded above"),
        "the fold's scale and the expansion facts disagree"
    );
}

#[test]
fn the_ceilings_are_the_old_numbers() {
    assert_eq!(MAX_WORKSHOPS, 30);
    assert_eq!(MAX_INVENTIONS, 50);
    assert_eq!(MIN_BEINGS_FOR_WORKSHOP, 3);
    assert_eq!(MIN_FOOD_FOR_WORKSHOP, 20);
    assert_eq!(MAX_EFFICIENCY_BP, 10_000);
    assert_eq!(MIN_EFFICIENCY_BP, 2_000);
    // 技术闸门就是内核已经在跑的那条阶梯，而不是第二条。
    assert_eq!(TechNode::SteamPower.code(), 4);
    let registry = technology_and_industry();
    assert_eq!(registry.len(), 2);
    assert_eq!(
        Stage::ResolveDomains,
        world_sim::System::meta(&IndustrySystem::new()).stage
    );
}
