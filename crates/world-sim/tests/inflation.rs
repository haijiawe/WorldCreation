//! Inflation over a real world: does the index read the numbers the kernel actually writes?
//!
//! [`world_sim::inflation`]'s unit tests pin the arithmetic. They cannot pin the wiring: a function
//! that parses the wrong byte offset, or reads a treasury that nothing ever adds to, passes every
//! unit test in that file. This test drives the shipped systems for a few days and then asserts the
//! readings agree with the facts on the same state.
//!
//! Two things are checked that no unit test could see:
//!
//! * **the levy parse matches what `trade_system` writes.** The unit test builds its own payload;
//!   this one uses the events the running system produced and cross-checks the total against the
//!   trade facts in the same log.
//! * **钱的总量在跑动中不变，而指数跟着货走。** JOB-0108 之后世界没有造币通道，四天里总量
//!   必须一分不差；粮每天收割进市场，所以同样的钱背后压着更多货，指数只能往下走。

use std::collections::BTreeMap;

use world_domain::{BasisPoints, EntityId, EntityKind, EventEnvelope, Grams, Money, Tick};

use world_sim::inflation::{
    EVENT_KIND_CLEARING, Inflation, goods_in_markets, index_bp, levied_from_events, supply_of,
};
use world_sim::state::{Being, GoodId, GoodLedger, Location, Market, Physical, Region, WorldState};
use world_sim::systems::{
    AgricultureSystem, ConsumptionSystem, MarketSystem, NeedsSystem, ProductionSystem,
    ResourceSystem, TradeSystem,
};
use world_sim::{SystemRegistry, advance_once};

const DAY: u64 = 24;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn farm() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn town() -> EntityId {
    entity(EntityKind::Location, 2)
}

/// A world with a producing farm and a consuming town, both with markets.
///
/// The town has no yield of its own, so its market can only be stocked by trade — which is what
/// makes the levy (and therefore the money supply) move.
fn world() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 55;
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(4_000),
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
                    food_stock: Grams::new(500),
                    food_capacity: Grams::new(4_000),
                    regen_per_tick: Grams::new(4),
                },
            ),
            (
                town(),
                Location {
                    id: town(),
                    region: region(),
                    name: "town".to_owned(),
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::new(16),
                    regen_per_tick: Grams::ZERO,
                },
            ),
        ]),
    };
    // A stocked granary and a bare town, so trade has somewhere to go.
    for (location, grain) in [(farm(), 4_000_i64), (town(), 0)] {
        let mut market = Market::new(location);
        market.goods.insert(
            GoodId::GRAIN,
            GoodLedger {
                stock: Grams::new(grain),
                ..GoodLedger::default()
            },
        );
        market.goods.insert(GoodId::MEAL, GoodLedger::default());
        state.economy.markets.insert(location, market);
    }
    // 十二个镇民要吃饭、四个农人要付过路抽成（JOB-0108 之后税与抽成都只从钱包里出，
    // 世界里一分钱都没有时，账本上就一分钱也收不到——那不是缺陷，是这条测试的 fixture 太穷）。
    let mut resident = 1u128;
    for (location, count) in [(town(), 12u128), (farm(), 4)] {
        for _ in 0..count {
            let id = entity(EntityKind::Being, resident);
            resident += 1;
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("resident {}", id.counter()),
                    location,
                    hunger: BasisPoints::new(6_000),
                    energy: BasisPoints::new(9_000),
                    alive: true,
                },
            );
            state.economy.purses.insert(id, Money::new(1_000));
        }
    }
    state
}

fn registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(NeedsSystem::new()),
        Box::new(ResourceSystem::new()),
        Box::new(AgricultureSystem::new()),
        Box::new(ProductionSystem::new()),
        Box::new(ConsumptionSystem::new()),
        Box::new(MarketSystem::new()),
        Box::new(TradeSystem::new()),
    ])
    .expect("the trading set is a valid registry")
}

fn run(state: &mut WorldState, ticks: u64) {
    let registry = registry();
    for _ in 0..ticks {
        advance_once(state, &registry).expect("the tick runs");
    }
}

fn clearings(state: &WorldState) -> Vec<&EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == EVENT_KIND_CLEARING)
        .collect()
}

#[test]
fn the_levy_the_world_really_wrote_is_what_the_index_reads() {
    let mut state = world();
    run(&mut state, 3 * DAY);

    let facts = clearings(&state);
    assert!(
        !facts.is_empty(),
        "the arm needs at least one trade clearing, or it proves nothing about the parse"
    );

    // Re-read every clearing by hand, straight out of the payload, and compare with the fold. This
    // is the check a unit test cannot make: the bytes came from `trade_system`, not from this file.
    let mut by_hand: i64 = 0;
    for event in &facts {
        let payload = event.payload().as_bytes();
        assert_eq!(payload.len(), 32, "a clearing payload is four 8-byte words");
        let mut word = [0u8; 8];
        word.copy_from_slice(&payload[24..32]);
        by_hand += i64::from_le_bytes(word);
    }
    assert_eq!(
        levied_from_events(&state.narrative.events),
        Money::new(by_hand),
        "the module's fold disagrees with the levy bytes the trade system wrote"
    );
    assert!(by_hand > 0, "goods moved and the guild collected nothing");
}

#[test]
fn a_treasury_that_collected_tax_is_part_of_the_supply() {
    let mut state = world();
    run(&mut state, 3 * DAY);

    let supply = supply_of(&state);
    assert_eq!(
        supply.treasury, state.polity.treasury,
        "the supply must read the treasury the kernel holds, not a copy"
    );
    assert!(
        supply.treasury.get() > 0,
        "the consumer tax lands in the treasury, so a trading world has one by now"
    );
    // 总量是三块之和：国库、所有钱包、收到的抽成。漏掉钱包就会把「税从人手里收上来」读成
    // 「钱变少了」，而这正是 JOB-0108 要修的那件事。
    let total = supply.total().expect("this world's supply cannot overflow");
    assert_eq!(
        total,
        Money::new(supply.treasury.get() + supply.purses.get()),
        "总量是国库加钱包；抽成是历史读数，再加一遍就重复计数"
    );
}

#[test]
fn the_money_stays_fixed_while_the_harvest_grows_so_the_index_falls() {
    // JOB-0108 关掉了最后一条造币通道：饭钱、工资、罚金、抽成全是转账，世界里的钱总数不变。
    // 可是粮每天都会被收割进市场，于是「同样一块钱背后压着更多货」——这是**通缩**，
    // 不是符号错误。旧版本的这条测试断言「指数不许下跌」，那是建立在「市场抽税等于印钱」
    // 之上的；现在钱不涨货涨，指数只能往下走。
    let mut state = world();
    run(&mut state, 1);
    let money_before = supply_of(&state).total().expect("supply");
    let goods_before = goods_in_markets(&state);
    let before = index_bp(money_before, goods_before);
    assert!(before.is_some(), "the world holds stock, so a ratio exists");

    run(&mut state, 4 * DAY);
    let money_after = supply_of(&state).total().expect("supply");
    let goods_after = goods_in_markets(&state);
    let after = index_bp(money_after, goods_after);
    assert!(after.is_some(), "the ratio must still exist after trading");

    assert_eq!(
        money_before, money_after,
        "四天里没有任何造币通道，总量必须一分不差"
    );
    assert!(
        goods_after.get() > goods_before.get(),
        "这条测试的前提是世界在产粮：{goods_before:?} -> {goods_after:?}"
    );
    let rate = Inflation::between(before, after).expect("both readings are known");
    assert!(
        rate.change_bp() < 0,
        "钱不涨而货涨，指数必须下跌；涨了说明有人在印钱：before {before:?} after {after:?}"
    );
}
#[test]
fn a_world_with_no_trade_has_a_treasury_of_zero_and_no_levy() {
    // The control: without `TradeSystem` in the registry, the levy channel is closed, so the money
    // half of the index is only whatever the market's own tax collected.
    let mut state = world();
    let registry = SystemRegistry::new(vec![
        Box::new(NeedsSystem::new()),
        Box::new(AgricultureSystem::new()),
        Box::new(ConsumptionSystem::new()),
        Box::new(MarketSystem::new()),
    ])
    .expect("registry");
    for _ in 0..3 * DAY {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    assert!(
        clearings(&state).is_empty(),
        "no trade system means no clearing fact at all"
    );
    assert_eq!(
        levied_from_events(&state.narrative.events),
        Money::ZERO,
        "there is nothing to parse, so the fold must be zero rather than a guessed number"
    );
}

#[test]
fn the_index_is_unknown_for_a_world_that_holds_nothing() {
    let mut state = WorldState::default();
    state.meta.tick = Tick::ZERO;
    assert_eq!(
        goods_in_markets(&state),
        Grams::ZERO,
        "a world with no markets holds no goods"
    );
    assert_eq!(
        index_bp(Money::new(1_000), goods_in_markets(&state)),
        None,
        "a ratio with no denominator is unknown, not zero"
    );
}
