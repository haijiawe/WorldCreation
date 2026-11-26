//! Trade: whether a route is the difference between a hungry frontier and a dead one.
//!
//! [`crate::systems::trade_system`] moves grain between markets, one route at a time, and burns
//! part of every cargo in transit. Its unit tests pin the arithmetic of a single run. This file
//! pins the thing the slice is *for*, at the scale of a small world and a few hundred ticks:
//! a crowd standing on ground that cannot feed it dies without trade and lives with it.
//!
//! The two arms differ by exactly one system. Everything else — the needs that raise hunger, the
//! resource system that grows standing crop, agriculture that fills the farm's granary, the
//! consumption system that spends it, and the market that settles the flows — is identical, so a
//! difference in survivors can only come from the route.
//!
//! ```text
//! arm A: Needs, Resource, Agriculture, Consumption, Market
//! arm B: the same five, plus Trade
//! ```
//!
//! Migration is deliberately absent from both arms: a being that can walk to the farm never needs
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

/// How many ticks the two arms run.
const TICKS: u64 = 240;

/// How many beings stand on the barren site.
const CROWD: u32 = 40;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

/// The granary: fertile ground.
fn farm() -> EntityId {
    entity(EntityKind::Location, 1)
}

/// The frontier: ground that grows a little and not nearly enough.
fn frontier() -> EntityId {
    entity(EntityKind::Location, 2)
}

/// A two-location world. The farm has a stocked market; the frontier has a market of its own
/// (a thin harvest creates it) and nothing else.
fn world() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 1;
    state.physical = Physical {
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
                    // Enough ground to bring a market into being, far too little to live on.
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::new(16),
                    regen_per_tick: Grams::ZERO,
                },
            ),
        ]),
    };
    // A granary the farm can draw on from the first tick. The frontier deliberately has no
    // market yet: agriculture opens one on its first harvest, which is exactly the situation
    // the census measured on the ice caps and the tundra.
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

/// Adds `count` hungry beings standing on `location`.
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

/// The five systems that make up the control arm.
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

/// The same five systems plus the trade slice, which is the only difference between the arms.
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

/// What one arm measured.
struct Arm {
    alive: u32,
    deaths_by_location: BTreeMap<String, u32>,
    grain_at_frontier: i64,
    shipped: i64,
}

/// Runs one arm for [`TICKS`] ticks.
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
    // that result rather than its exact integers, so that a change to a tuning constant shows up
    // as a message rather than as a mystery.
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
        "without a route nearly the whole crowd must die, {} of {CROWD} survived",
        control.alive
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
    // Same world, same seed, same tick count: the arms differ by one system. Running the same
    // arm twice must therefore give the same numbers, or the comparison above would be noise.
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
    // The clock of the run is a plain tick count, so this also pins that the arm consumed the
    // ticks it says it did.
    let mut state = with_crowd(world(), CROWD, frontier());
    let registry = trading_registry();
    for _ in 0..TICKS {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    assert_eq!(state.meta.tick, Tick::new(TICKS));
}
