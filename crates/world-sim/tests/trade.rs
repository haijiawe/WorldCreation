//! 贸易：一条路线是否就是饥饿边疆与死亡边疆之间的差别。
//!
//! [`crate::systems::trade_system`] 一次一条路线地在市场之间搬运谷物，并烧掉
//! 每批货物在途中的一部分。它的单元测试钉住单次运行的算术。本文件
//! pins the thing the slice is *for*, at the scale of a small world and a few hundred ticks:
//! 一群站在无法养活自己的土地上的人，没有贸易就会死，有贸易就活。
//!
//! 两个分支恰好相差一个系统。其余一切——抬高饥饿的需求、
//! 长出立作物的资源系统、填满农场粮仓的农业、
//! 花掉它的消费系统，以及结算这些流的市场——都相同，所以
//! 生还者的差异只可能来自路线。
//!
//! ```text
//! arm A: Needs, Resource, Agriculture, Consumption, Market
//! arm B: the same five, plus Trade
//! ```
//!
//! 两个分支都故意没有迁移：一个能走到农场的 being 从不需要
//! a trade route, and `tests/cognition.rs` already pins that escape hatch. The point here is the
//! location that has *no* way out.

use std::collections::BTreeMap;

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick};
use world_sim::SystemRegistry;
use world_sim::advance_once;
use world_sim::state::{Being, GoodId, GoodLedger, Location, Market, Physical, Region, WorldState};
use world_sim::systems::{
    AgricultureSystem, ConsumptionSystem, MarketSystem, NeedsSystem, ResourceSystem, TradeSystem,
    trade_system::EVENT_KIND_TRADE_CLEARING,
};

/// 两个分支运行多少个 tick。
// R9 第二阶段：饥饿从 50 基点/tick 收到 5，所以要把同样的 12,000 基点饿死过程跑完，
// 时长跟着放大十倍。测的仍然是同一件事——荒地上的人会饿死、有商路的人不会。
const TICKS: u64 = 4_800;

/// 多少个 being 站在贫瘠站点上。
const CROWD: u32 = 40;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

/// 粮仓：肥沃的土地。
fn farm() -> EntityId {
    entity(EntityKind::Location, 1)
}

/// 边疆：只长一点点、远远不够的土地。
fn frontier() -> EntityId {
    entity(EntityKind::Location, 2)
}

/// 一个两地点世界。农场有一个有存货的市场；边疆有它自己的市场
/// (a thin harvest creates it) and nothing else.
fn world() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 1;
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(2_600),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([
            (
                farm(),
                Location {
                    id: farm(),
                    region: region(),
                    name: "farm".to_owned(),
                    food_stock: Grams::new(200),
                    food_capacity: Grams::new(2_600),
                    regen_per_tick: Grams::new(2),
                },
            ),
            (
                frontier(),
                Location {
                    id: frontier(),
                    region: region(),
                    name: "frontier".to_owned(),
                    // 真正的不毛之地：没有存量、没有容量、没有再生。R9 第二阶段把饥饿
                    // 收到 5 基点/tick 之后，旧值 16 公斤容量（每 12 tick 收 4 公斤）本身
                    // 就够养活五个人的涓流，于是「荒地上活不下来」这条前提不再成立。
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::ZERO,
                    regen_per_tick: Grams::ZERO,
                },
            ),
        ]),
        cities: std::collections::BTreeMap::new(),
    };
    // 农场从第一个 tick 起就能支取的粮仓。边疆故意没有
    // 市场：农业在第一次收获时开一个，而这正是
    // 普查在冰盖和苔原上测到的那种情形。
    let mut market = Market::new(farm());
    market.goods.insert(
        GoodId::GRAIN,
        GoodLedger {
            stock: Grams::new(4_000),
            ..Default::default()
        },
    );
    state.economy.markets.insert(farm(), market);
    state
}

/// 在 `location` 上添加 `count` 个饥饿的 being。
fn with_crowd(mut state: WorldState, count: u32, location: EntityId) -> WorldState {
    for counter in 1..=u128::from(count) {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location,
                hunger: BasisPoints::new(6_000),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state
}

/// 组成对照组的那五个系统。
fn control_registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(NeedsSystem::new()),
        Box::new(ResourceSystem::new()),
        Box::new(AgricultureSystem::new()),
        Box::new(ConsumptionSystem::new()),
        Box::new(MarketSystem::new()),
    ])
    .expect("the control set is a valid registry")
}

/// 同样的五个系统加上贸易切片，这是两个分支之间唯一的差别。
fn trading_registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(NeedsSystem::new()),
        Box::new(ResourceSystem::new()),
        Box::new(AgricultureSystem::new()),
        Box::new(ConsumptionSystem::new()),
        Box::new(MarketSystem::new()),
        Box::new(TradeSystem::new()),
    ])
    .expect("the trading set is a valid registry")
}

/// 一个分支测到了什么。
struct Arm {
    alive: u32,
    deaths_by_location: BTreeMap<String, u32>,
    grain_at_frontier: i64,
    shipped: i64,
}

/// 把一个分支运行 [`TICKS`] 个 tick。
fn run(registry: &SystemRegistry) -> Arm {
    let mut state = with_crowd(world(), CROWD, frontier());
    let mut shipped = 0_i64;
    for _ in 0..TICKS {
        let seen = state.narrative.events.len();
        advance_once(&mut state, registry).expect("the tick runs");
        for event in &state.narrative.events[seen..] {
            if event.kind().as_str() != EVENT_KIND_TRADE_CLEARING {
                continue;
            }
            let payload = event.payload().as_bytes();
            let mut word = [0_u8; 8];
            word.copy_from_slice(&payload[0..8]);
            shipped += i64::from_le_bytes(word);
        }
    }

    let mut alive = 0_u32;
    let mut deaths_by_location: BTreeMap<String, u32> = BTreeMap::new();
    for being in state.society.beings.values() {
        if being.alive {
            alive += 1;
            continue;
        }
        let name = state
            .physical
            .locations
            .get(&being.location)
            .map_or_else(|| "gone".to_owned(), |location| location.name.clone());
        *deaths_by_location.entry(name).or_insert(0) += 1;
    }
    let grain_at_frontier = state
        .economy
        .markets
        .get(&frontier())
        .and_then(|market| market.goods.get(&GoodId::GRAIN).map(|ledger| ledger.stock))
        .map_or(0, Grams::get);

    Arm {
        alive,
        deaths_by_location,
        grain_at_frontier,
        shipped,
    }
}

#[test]
fn a_trade_route_keeps_a_crowd_on_barren_ground_alive() {
    let control = run(&control_registry());
    let trading = run(&trading_registry());

    // Measured on this fixture: control `alive=1 deaths={"frontier": 39} shipped=0 grain=0`,
    // trading `alive=40 deaths={} shipped=1772 grain=599`. The assertions below pin the shape of
    // 那个结果而不是它的确切整数，这样调参常数的改变会显现
    // 为一条消息，而不是一个谜团。
    assert_eq!(
        control.shipped, 0,
        "the control arm has no route and must not move a gram"
    );
    assert!(
        trading.shipped > 0,
        "the trading arm must actually ship grain, shipped {}",
        trading.shipped
    );
    assert!(
        control.alive < CROWD,
        "the control arm must starve somebody, {} of {CROWD} survived",
        control.alive
    );
    assert!(
        control.alive * 10 <= CROWD,
        "without a route nearly the whole crowd must die, {} of {CROWD} survived (deaths {:?}, grain at frontier {})",
        control.alive,
        control.deaths_by_location,
        control.grain_at_frontier
    );
    assert!(
        trading.alive > control.alive,
        "a route must save lives: trading {} vs control {}",
        trading.alive,
        control.alive
    );
    assert_eq!(
        trading.alive, CROWD,
        "with a route the whole crowd must live, {} of {CROWD} survived",
        trading.alive
    );
    assert!(
        control
            .deaths_by_location
            .get("frontier")
            .copied()
            .unwrap_or(0)
            > 0,
        "the control arm's deaths must land on the barren frontier: {:?}",
        control.deaths_by_location
    );
}

#[test]
fn trade_is_the_only_difference_between_the_arms() {
    // 同样的世界、同样的种子、同样的 tick 数：两个分支只差一个系统。因此把同一个
    // 分支跑两次必须给出同样的数字，否则上面的比较就是噪声。
    let first = run(&trading_registry());
    let second = run(&trading_registry());
    assert_eq!(first.alive, second.alive, "the trading arm must repeat");
    assert_eq!(first.shipped, second.shipped, "the shipments must repeat");
    assert_eq!(first.grain_at_frontier, second.grain_at_frontier);
    assert_eq!(first.deaths_by_location, second.deaths_by_location);

    let control_first = run(&control_registry());
    let control_second = run(&control_registry());
    assert_eq!(control_first.alive, control_second.alive);
    assert_eq!(
        control_first.deaths_by_location,
        control_second.deaths_by_location
    );
}

#[test]
fn the_frontier_is_stocked_by_the_route() {
    let trading = run(&trading_registry());
    assert!(
        trading.grain_at_frontier > 0,
        "grain must actually arrive at the frontier, got {}",
        trading.grain_at_frontier
    );
    // 这次运行的时钟是纯 tick 计数，所以这也钉住了该分支消耗了
    // 它声称消耗的那些 tick。
    let mut state = with_crowd(world(), CROWD, frontier());
    let registry = trading_registry();
    for _ in 0..TICKS {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    assert_eq!(state.meta.tick, Tick::new(TICKS));
}
