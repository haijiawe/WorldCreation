//! JOB-0007 batch 1: the nature and economy slice, end to end through the kernel.
//!
//! The unit tests inside `economy.rs` and `systems/*_system.rs` pin the arithmetic. This file
//! pins the *wiring*: that the four systems run in causal order inside one tick, that their
//! writes survive the applier, that the tax reaches `Polity::treasury`, and that the
//! load-bearing properties the job contract asks for (price responds to stock, the season
//! changes the harvest, eating lowers the stock) are observable through the public API rather
//! than only inside a unit test.
//!
//! Every test builds its own world instead of reusing `common`, because the economy needs a
//! world whose regions and locations it understands down to the gram.

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, Cadence, EntityId, EntityKind, Grams, Money, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor, Tick,
};
use world_sim::change::{ChangeSet, Mutation};
use world_sim::projection::state_hash;
use world_sim::state::{
    Being, GoodId, GoodLedger, Location, Market, Physical, Region, SpeciesRecord,
};
use world_sim::system::{System, SystemContext};
use world_sim::{
    SystemRegistry, WorldState, advance_once, agriculture_system, consumption_system,
    market_system, production_system,
};

// ---------------------------------------------------------------------------------------
// World builders
// ---------------------------------------------------------------------------------------

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region_id() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn location_id() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// A world of one region and one location with `capacity` grams of standing food capacity.
///
/// `climate_code` 8 is oceanic, whose yield multiplier is neutral (`10_000` bp), so a test can
/// reason about the harvest without also reasoning about the climate table. One producer
/// species with reference biomass makes the ecology multiplier neutral too, which leaves the
/// season as the only variable in the harvest.
fn world(capacity: i64, climate_code: u8, beings: u32) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 7;

    let region = region_id();
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([(
            region,
            Region {
                id: region,
                name: "north".to_owned(),
                climate_code,
                food_capacity: Grams::new(capacity),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            location_id(),
            Location {
                id: location_id(),
                region,
                name: "north site 1".to_owned(),
                food_stock: Grams::new(capacity),
                food_capacity: Grams::new(capacity),
                regen_per_tick: Grams::new(1),
            },
        )]),
    };

    let species = entity(EntityKind::CreatureSpecies, 1);
    state.ecology.species_count = 1;
    state.ecology.species.push(SpeciesRecord {
        id: species,
        name: "grass".to_owned(),
        trophic_code: 0,
    });
    state
        .ecology
        .biomass
        .insert(species, world_sim::economy::ECOLOGY_REFERENCE_PER_SPECIES);

    for counter in 1..=u128::from(beings) {
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: location_id(),
                hunger: BasisPoints::new(3_000),
                energy: BasisPoints::new(6_000),
                alive: true,
            },
        );
    }
    // Without this the next being would be issued an id that is already taken.
    state
}

fn with_ledger(mut state: WorldState, good: GoodId, stock: i64, price: i64) -> WorldState {
    let mut market = Market::new(location_id());
    market.goods.insert(
        good,
        GoodLedger {
            stock: Grams::new(stock),
            produced_last: Grams::ZERO,
            consumed_last: Grams::ZERO,
            price: Money::new(price),
        },
    );
    state.economy.markets.insert(location_id(), market);
    state
}

/// 给这个世界的每个居民发 `amount` 文，让交易真的有钱可付。
///
/// JOB-0080 之后工资只能从国库**搬**，而国库的钱来自居民付的货款：一个全员空钱包的世界
/// 收不上任何钱，也就发不出工资。这里给的是 fixture 的起始资金，不是被测行为。
fn fund_purses(state: &mut WorldState, amount: i64) {
    for being in state.society.beings.values() {
        state.economy.purses.insert(being.id, Money::new(amount));
    }
}

/// 居民钱包里的钱合计。
fn purse_total(state: &WorldState) -> i64 {
    state.economy.purses.values().map(|money| money.get()).sum()
}

fn ledger(state: &WorldState, good: GoodId) -> Option<GoodLedger> {
    state
        .economy
        .markets
        .get(&location_id())
        .and_then(|market| market.goods.get(&good).copied())
}

fn registry(systems: Vec<Box<dyn System>>) -> SystemRegistry {
    SystemRegistry::new(systems).expect("the test registry is valid")
}

/// Runs exactly one tick and returns the state.
fn tick(state: &mut WorldState, registry: &SystemRegistry) {
    advance_once(state, registry).expect("the tick succeeds");
}

// ---------------------------------------------------------------------------------------
// A scripted system, for the wiring tests the four shipped systems cannot express
// ---------------------------------------------------------------------------------------

/// A system that emits a fixed change set. Used to prove applier-level properties that the
/// shipped systems only exercise indirectly.
struct Scripted {
    meta: &'static SystemMetaDescriptor,
    emit: fn(&WorldState) -> Vec<Mutation>,
}

impl System for Scripted {
    fn meta(&self) -> &SystemMetaDescriptor {
        self.meta
    }

    fn run(
        &self,
        cx: &SystemContext<'_>,
        out: &mut ChangeSet,
    ) -> Result<(), world_sim::SystemError> {
        for mutation in (self.emit)(cx.state) {
            out.push(mutation);
        }
        Ok(())
    }
}

fn scripted(id: u16, emit: fn(&WorldState) -> Vec<Mutation>) -> Box<dyn System> {
    let meta = Box::leak(Box::new(SystemMetaDescriptor::new(
        SystemId::new(id),
        Stage::ResolveDomains,
        &[StateLens::Economy, StateLens::Polity],
        &[StateLens::Economy, StateLens::Polity],
        Cadence::EVERY_TICK,
        SchemaVersion::CURRENT,
        false,
    )));
    Box::new(Scripted { meta, emit })
}

// ---------------------------------------------------------------------------------------
// Applier wiring
// ---------------------------------------------------------------------------------------

#[test]
fn two_goods_of_one_market_are_written_in_one_change_set() {
    // The duplicate-write guard keys on `(ordinal, aggregate, subject, field)`. Two goods share
    // ordinal, aggregate and subject, so this test fails the moment the field is dropped from
    // the key: `SetGoodStock{meal}` would be rejected as a duplicate of `SetGoodStock{grain}`.
    let state = with_ledger(world(600, 8, 0), GoodId::GRAIN, 10, 20);
    let mut target = state.clone();
    let emit = |_: &WorldState| {
        vec![
            Mutation::SetGoodStock {
                location: location_id(),
                good: GoodId::GRAIN,
                stock: Grams::new(4),
                produced_last: Grams::new(0),
                consumed_last: Grams::new(6),
            },
            Mutation::SetGoodStock {
                location: location_id(),
                good: GoodId::MEAL,
                stock: Grams::new(9),
                produced_last: Grams::new(9),
                consumed_last: Grams::new(0),
            },
        ]
    };
    let registry = registry(vec![scripted(41, emit)]);
    tick(&mut target, &registry);

    assert_eq!(
        ledger(&target, GoodId::GRAIN).expect("grain").stock,
        Grams::new(4)
    );
    assert_eq!(
        ledger(&target, GoodId::MEAL).expect("meal").stock,
        Grams::new(9)
    );
    assert_eq!(
        ledger(&target, GoodId::GRAIN).expect("grain").consumed_last,
        Grams::new(6)
    );
}

#[test]
fn two_systems_adding_to_the_treasury_both_land() {
    // `AddPolityTreasury` is accumulating, not assigning: two systems in one tick must not
    // overwrite each other. This is the reason the variant carries a delta rather than an
    // absolute value.
    let state = world(600, 8, 0);
    assert_eq!(state.polity.treasury, Money::ZERO);
    let registry = registry(vec![
        scripted(41, |_| {
            vec![Mutation::AddPolityTreasury {
                delta: Money::new(30),
            }]
        }),
        scripted(42, |_| {
            vec![Mutation::AddPolityTreasury {
                delta: Money::new(12),
            }]
        }),
    ]);
    let mut target = state.clone();
    tick(&mut target, &registry);
    assert_eq!(
        target.polity.treasury,
        Money::new(42),
        "both contributions must land, in either order"
    );
}

#[test]
fn a_rejected_economy_mutation_rolls_the_whole_tick_back() {
    // A system that writes a good stock and then an impossible price: the applier validates
    // the whole set first, so the tick lands nothing at all, not even the valid part.
    let state = world(600, 8, 0);
    let before = state_hash(&state);
    let registry = registry(vec![scripted(41, |_| {
        vec![
            Mutation::SetGoodStock {
                location: location_id(),
                good: GoodId::GRAIN,
                stock: Grams::new(50),
                produced_last: Grams::new(50),
                consumed_last: Grams::ZERO,
            },
            Mutation::SetGoodPrice {
                location: location_id(),
                good: GoodId::GRAIN,
                price: Money::new(-1),
            },
        ]
    })]);
    let mut target = state.clone();
    let error = advance_once(&mut target, &registry).expect_err("a negative price is refused");
    assert!(
        matches!(error, world_sim::SimError::Apply(_)),
        "expected an apply error, got {error:?}"
    );
    assert_eq!(
        state_hash(&target),
        before,
        "a refused tick must leave the world byte-identical, including the market the valid \
         mutation would have created"
    );
    assert_eq!(
        target.meta.tick, state.meta.tick,
        "the clock must not advance"
    );
}

#[test]
fn a_market_is_created_by_the_first_write_that_needs_it() {
    // Nothing seeds `Economy::markets`: the first system that writes a ledger creates the
    // market, and the applier is what does it.
    let state = world(600, 8, 0);
    assert!(
        state.economy.markets.is_empty(),
        "the world starts with no markets"
    );
    let mut target = state.clone();
    let harvest = registry(vec![Box::new(agriculture_system::AgricultureSystem::new())]);
    tick(&mut target, &harvest);
    let market = target
        .economy
        .markets
        .get(&location_id())
        .expect("agriculture created the market");
    assert_eq!(market.location, location_id());
    assert_eq!(market.tax_bp, world_sim::DEFAULT_TAX_BP);
    assert!(market.goods.contains_key(&GoodId::GRAIN));
}

// ---------------------------------------------------------------------------------------
// The four load-bearing mutations
// ---------------------------------------------------------------------------------------

#[test]
fn price_responds_to_stock() {
    // MUTATION 1 (price ignores stock, i.e. price == base) must turn this red.
    let market = registry(vec![Box::new(market_system::MarketSystem::new())]);

    let base = world_sim::economy::spec(GoodId::GRAIN).expect("grain").base;
    let mut scarce = with_ledger(world(600, 8, 0), GoodId::GRAIN, 60, base.get());
    tick(&mut scarce, &market);
    let scarce_price = ledger(&scarce, GoodId::GRAIN).expect("grain").price;

    let mut stocked = with_ledger(world(600, 8, 0), GoodId::GRAIN, 600, base.get());
    tick(&mut stocked, &market);
    let stocked_price = ledger(&stocked, GoodId::GRAIN).expect("grain").price;

    assert_eq!(stocked_price, base, "at target stock the price is the base");
    assert!(
        scarce_price > stocked_price,
        "a tenth of the target stock must quote above base: {scarce_price:?} vs \
         {stocked_price:?}"
    );
    assert_eq!(
        scarce_price,
        Money::new(base.get() + 1),
        "and the move is capped at ten percent per tick"
    );
}

#[test]
fn a_quote_never_jumps_more_than_ten_percent() {
    // The rate limit is a separate promise from the band: from a base quote, an empty market
    // may not teleport to the ceiling.
    let market = registry(vec![Box::new(market_system::MarketSystem::new())]);
    let base = world_sim::economy::spec(GoodId::GRAIN).expect("grain").base;
    let mut empty = with_ledger(world(600, 8, 0), GoodId::GRAIN, 0, base.get());
    tick(&mut empty, &market);
    assert_eq!(
        ledger(&empty, GoodId::GRAIN).expect("grain").price,
        Money::new(base.get() + 1)
    );
}

#[test]
fn the_season_changes_the_harvest() {
    // MUTATION 2 (agriculture ignores the season) must turn this red.
    let harvest = registry(vec![Box::new(agriculture_system::AgricultureSystem::new())]);
    let vanilla = world(600, 8, 0);

    let mut spring = vanilla.clone();
    spring.meta.tick = Tick::new(0); // day 0 of a 360-day year: spring
    tick(&mut spring, &harvest);

    let mut winter = vanilla;
    winter.meta.tick = Tick::new(270 * 24); // day 270: winter
    tick(&mut winter, &harvest);

    let spring_stock = ledger(&spring, GoodId::GRAIN).expect("grain").stock.get();
    let winter_stock = ledger(&winter, GoodId::GRAIN).expect("grain").stock.get();
    assert_eq!(
        spring_stock, 135,
        "150 g of quarter-capacity at 9 000 bp of spring"
    );
    assert_eq!(winter_stock, 37, "and 2 500 bp of winter");
    assert!(
        winter_stock < spring_stock,
        "winter {winter_stock} must store less than spring {spring_stock}"
    );
}

#[test]
fn a_market_settles_its_window_without_touching_purses_or_the_treasury() {
    // JOB-0108 把税与工资从市场搬到了消费系统（谁付钱谁抽税、谁劳动谁拿货款的去处），
    // 所以市场这一侧只剩两件事：重新报价，以及把结算窗口清零。这条测试同时盯住旧缺陷：
    // 以前市场会按成交量自己再记一笔国库（JOB-0080 的第二次入账），现在一条货币写入都不该有。
    let base = world_sim::economy::spec(GoodId::GRAIN).expect("grain").base;
    let mut state = with_ledger(world(600, 8, 8), GoodId::GRAIN, 600, base.get());
    state.polity.treasury = Money::new(1_000);
    let market = state
        .economy
        .markets
        .get_mut(&location_id())
        .expect("market");
    market
        .goods
        .get_mut(&GoodId::GRAIN)
        .expect("grain")
        .consumed_last = Grams::new(100);

    let mut target = state.clone();
    let market_only = registry(vec![Box::new(market_system::MarketSystem::new())]);
    tick(&mut target, &market_only);

    // 这一 tick 里只跑了市场系统，所以国库与钱包的任何变化都只可能来自它。
    assert_eq!(target.polity.treasury, Money::new(1_000), "国库一位不动");
    assert_eq!(purse_total(&target), 0, "没有钱包被写");
    assert_eq!(
        ledger(&target, GoodId::GRAIN).expect("grain").consumed_last,
        Grams::ZERO,
        "and the settlement window is closed"
    );
}

#[test]
fn eating_lowers_the_stock_it_ate() {
    // MUTATION 4 (consumption relieves hunger without decrementing the ledger) must turn this
    // red: the being still gets fed, but the grain never leaves the market, so food never
    // becomes scarce and the population never feels the land.
    let state = with_ledger(world(600, 8, 1), GoodId::MEAL, 100, 50);
    let mut target = state.clone();
    let registry = registry(vec![Box::new(consumption_system::ConsumptionSystem::new())]);
    tick(&mut target, &registry);

    // R9：单次进食上限收到一公斤，所以这一 tick 只吃一个单位口粮（1,000 基点），
    // 饥饿 3,000 降到 2,000。旧口径下三个单位一口吃完、饥饿归零。
    let meal = ledger(&target, GoodId::MEAL).expect("meal");
    assert_eq!(meal.stock, Grams::new(99), "一公斤离开货架");
    assert_eq!(meal.consumed_last, Grams::new(1), "流量记下这一公斤");
    assert_eq!(
        target.society.beings[&being_id(1)].hunger,
        BasisPoints::new(2_000),
        "一餐只抵消一公斤，饥饿还剩两千"
    );
}

// ---------------------------------------------------------------------------------------
// The whole chain, in one tick
// ---------------------------------------------------------------------------------------

#[test]
fn the_food_chain_runs_in_one_tick_in_causal_order() {
    // The four systems share `ResolveDomains`, so execution order is `SystemId` order:
    // 7 agriculture → 8 production → 9 consumption → 10 market. This test is the contract on
    // that ordering. With two hungry beings on one location of a 600 g capacity:
    //
    //   agriculture 150 g * 9000/10000 (spring) = 135 g of grain into the market
    //   production  2 workers / labour 2 = 1 batch: -10 g grain, +7 g meal
    //   consumption 两人各吃一公斤口粮 + 一公斤谷物（R9 的上限按货分别生效）
    //   market      quotes both goods and taxes the 10 g of grain and 6 g of meal traded
    let registry = registry(vec![
        Box::new(agriculture_system::AgricultureSystem::new()),
        Box::new(production_system::ProductionSystem::new()),
        Box::new(consumption_system::ConsumptionSystem::new()),
        Box::new(market_system::MarketSystem::new()),
    ]);
    let mut state = world(600, 8, 2);
    // 有钱才付得出货款，国库才有钱发工资（JOB-0080：工资只搬不发）。
    fund_purses(&mut state, 1_000);
    tick(&mut state, &registry);

    let grain = ledger(&state, GoodId::GRAIN).expect("grain");
    let meal = ledger(&state, GoodId::MEAL).expect("meal");
    // R9：两个人各吃一公斤口粮（上限）之后仍然饿着，于是再各吃一公斤谷物：
    // 谷物 135 长出来、10 被磨掉、2 被吃 = 123；口粮 7 磨出来、2 被吃 = 5。
    assert_eq!(
        grain.stock,
        Grams::new(123),
        "135 grown, 10 milled, 2 eaten"
    );
    assert_eq!(meal.stock, Grams::new(5), "7 milled, 2 eaten");
    assert_eq!(grain.produced_last, Grams::ZERO, "settled");
    assert_eq!(grain.consumed_last, Grams::ZERO, "settled");
    assert_eq!(meal.produced_last, Grams::ZERO, "settled");
    assert_eq!(meal.consumed_last, Grams::ZERO, "settled");
    // 这一 tick 里市场在**末尾**才报价，而吃饭发生在报价之前，所以第一顿饭读到的是
    // `price == 0`（还没定过价），一文不付也照吃。于是「跑一 tick 国库就有钱」在这个
    // 世界里不成立——这是既有的「首次定价前免费」缺口（OPEN-27），不是本 job 引入的。
    // 这里能钉住的是本 job 真正保证的那条：这一 tick 没有创造任何货币。
    assert_eq!(
        state.polity.treasury.get() + purse_total(&state),
        2_000,
        "two opening purses of 1000: a tick may move money, it may not create any"
    );
    for being in state.society.beings.values() {
        // R9：每个人这一 tick 吃到一公斤口粮 + 一公斤谷物（上限按货分别生效），
        // 3,000 的缺口被抵消 1,600，还剩 1,400。
        assert_eq!(
            being.hunger,
            BasisPoints::new(1_400),
            "两个人都吃到了两公斤"
        );
    }
    for good in [GoodId::GRAIN, GoodId::MEAL] {
        let price = ledger(&state, good).expect("good").price;
        let spec = world_sim::economy::spec(good).expect("known good");
        assert!(
            price >= spec.min && price <= spec.max,
            "{good:?} quoted {price:?} outside [{:?}, {:?}]",
            spec.min,
            spec.max
        );
    }
}

#[test]
fn a_world_with_no_producers_still_yields_something() {
    // The ecology floor, seen from outside: absence of recorded biomass is absence of evidence,
    // not of plants, so the harvest falls to half — it does not become zero.
    let mut state = world(600, 8, 0);
    state.ecology.species.clear();
    state.ecology.biomass.clear();
    let mut target = state;
    tick(
        &mut target,
        &registry(vec![Box::new(agriculture_system::AgricultureSystem::new())]),
    );
    let stock = ledger(&target, GoodId::GRAIN).expect("grain").stock.get();
    assert_eq!(stock, 67, "half of the neutral 135 g");
}

// ---------------------------------------------------------------------------------------
// Determinism and layout
// ---------------------------------------------------------------------------------------

#[test]
fn the_economy_tick_is_deterministic() {
    let registry = registry(vec![
        Box::new(agriculture_system::AgricultureSystem::new()),
        Box::new(production_system::ProductionSystem::new()),
        Box::new(consumption_system::ConsumptionSystem::new()),
        Box::new(market_system::MarketSystem::new()),
    ]);
    let mut first = world(600, 8, 3);
    fund_purses(&mut first, 1_000);
    let mut second = first.clone();
    for _ in 0..24 {
        tick(&mut first, &registry);
        tick(&mut second, &registry);
    }
    assert_eq!(
        state_hash(&first),
        state_hash(&second),
        "two runs of the same world must be byte-identical"
    );
    assert_eq!(first.meta.tick, Tick::new(24));
    assert_eq!(
        first.polity.treasury.get() + purse_total(&first),
        3_000,
        "three opening purses of 1000, and twenty-four ticks that created nothing"
    );
}

#[test]
fn the_default_registry_runs_a_populated_world_without_failing() {
    // The shipped registry is what the product runs: ten systems, four of them economic, on a
    // world that has beings, food, a market and a treasury. Fifty ticks is long enough for
    // every cadence (1, 6, 12) to fire several times.
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    let mut state = world(600, 8, 6);
    fund_purses(&mut state, 1_000);
    for _ in 0..50 {
        advance_once(&mut state, &registry).expect("a populated world must not fail a tick");
    }
    assert_eq!(state.meta.tick, Tick::new(50));
    assert_eq!(state.meta.revision, world_domain::Revision::new(50));
    // 这里不钉「货币守恒」：本仓的抽税是**新钱进国库**而不是从纳税人扣（`docs/09` OPEN-26
    // 记着这条设计取舍，`trade_system` 的商队抽成、`law_system` 的罚金、`bureaucracy_system`
    // 的追缴都走这条路）。能钉的是另一半：任何一条路径都不许把国库记成负数——JOB-0080 之前
    // 贪污会在空国库上偷出 −42 文，也就是凭空销毁货币。
    assert!(
        state.polity.treasury >= Money::ZERO,
        "the treasury may never go negative ({} after fifty ticks)",
        state.polity.treasury.get()
    );
    let grain = state
        .economy
        .markets
        .get(&location_id())
        .and_then(|market| market.goods.get(&GoodId::GRAIN))
        .expect("grain exists after fifty ticks");
    assert!(
        grain.produced_last == Grams::ZERO,
        "the window is always settled"
    );
}
