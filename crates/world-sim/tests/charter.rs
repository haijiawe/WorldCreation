//! 挂牌在真实 tick 里的行为（CAP-044）。
//!
//! `charter.rs` 里的单测钉的是纯判定（`should_charter`）与载荷编解码；这里钉的是另一件事：
//! 把规则接进 [`MarketSystem`] 之后，一个地点**在推进中**真的会从"没有市场"变成"有牌的市场"，
//! 而且只变一次，并且那张牌不是空标志——挂牌出来的市场在同一条世界里真的记账成交。
//!
//! 这就是 CAP-044 剩下的缺口：在挂牌之前，市场只是"某条流量先到过这个地点"的副作用，
//! 一个没人往里写流量的地点永远不会有市场，也就永远到不了。
//!
//! 除了一处刻意直接用 `apply` 提交 `OpenMarket`（测的是 applier 对重复挂牌的拒绝），
//! 每个用例都走 `advance_once` 的真实 tick 路径，不手搓系统输出。

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventEnvelope, Grams, Money, Stage, SystemId, Tick,
};
use world_sim::charter::{
    CHARTER_MIN_FOOD_CAPACITY, CHARTER_MIN_RESIDENTS, EVENT_KIND_MARKET_OPENED,
    decode_market_opened, should_charter,
};
use world_sim::systems::{ConsumptionSystem, MarketSystem};
use world_sim::{
    ApplyContext, ApplyError, Being, ChangeSet, GoodId, GoodLedger, Location, Market, Mutation,
    Region, SystemRegistry, WorldState, advance_once, apply,
};

/// 满饥饿（`10_000` bp），远高于 [`world_sim::economy::EAT_THRESHOLD`]，保证一定会吃。
const HUNGRY: i32 = 10_000;

fn id(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

/// 世界里的唯一一块地。
fn spot() -> EntityId {
    id(EntityKind::Location, 1)
}

/// 造一块地：口粮承载 `capacity` 克，粮仓是空的。
///
/// 空粮仓是刻意的：这个 fixture 要证明的是"没有市场的地点也能被挂牌"，所以起手不能有任何
/// 流量——流量一落库，旧代码就会顺手把市场建出来，那就测不到挂牌本身了。
fn place(state: &mut WorldState, location: EntityId, capacity: i64) {
    let region = id(EntityKind::Region, 1);
    state.physical.regions.insert(
        region,
        Region {
            id: region,
            name: "R".to_owned(),
            climate_code: 8,
            food_capacity: Grams::new(capacity),
            x: 0,
            y: 0,
        },
    );
    state.physical.locations.insert(
        location,
        Location {
            id: location,
            region,
            name: "L".to_owned(),
            food_stock: Grams::ZERO,
            food_capacity: Grams::new(capacity),
            regen_per_tick: Grams::ZERO,
        },
    );
}

/// 在 `location` 上站 `count` 个活人，饥饿为 `hunger`。
fn inhabit(state: &mut WorldState, location: EntityId, count: u32, hunger: i32) {
    for index in 0..count {
        let being = id(EntityKind::Being, u128::from(index) + 1);
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: format!("b{index}"),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::ZERO,
                alive: true,
            },
        );
    }
}

/// 给 `location` 挂一本**没挂牌**的账：粮 `grams` 克、单价 `price`。
///
/// 这就是 CAP-044 之前市场唯一可能的来历——账本先到，制度从没到过。
fn stock(state: &mut WorldState, location: EntityId, grams: i64, price: i64) {
    let mut market = Market::new(location);
    market.goods.insert(
        GoodId::GRAIN,
        GoodLedger {
            stock: Grams::new(grams),
            produced_last: Grams::ZERO,
            consumed_last: Grams::ZERO,
            price: Money::new(price),
        },
    );
    state.economy.markets.insert(location, market);
}

/// 只装吃饭与市场两条系统：这条用例关心的是"吃 → 抽税 → 发工资"这一串，与别的域无关。
fn registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(ConsumptionSystem::new()),
        Box::new(MarketSystem::new()),
    ])
    .expect("吃饭与市场两条系统的镜片声明互不冲突")
}

/// 编年史里属于 `location` 的"市场开张"事件。
fn market_opened_events(state: &WorldState, location: EntityId) -> Vec<&EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| {
            event.kind().as_str() == EVENT_KIND_MARKET_OPENED && event.subject() == location
        })
        .collect()
}

/// 所有钱包余额之和。
fn purse_total(state: &WorldState) -> i64 {
    state.economy.purses.values().map(|money| money.get()).sum()
}

#[test]
fn a_qualifying_location_is_chartered_within_a_tick() {
    // 起手：够格的空地，没有任何市场。这是 CAP-044 之前永远到不了的起点。
    let mut state = WorldState::default();
    state.meta.tick = Tick::new(7);
    place(&mut state, spot(), 500);
    inhabit(&mut state, spot(), CHARTER_MIN_RESIDENTS, HUNGRY);
    assert!(
        !state.economy.markets.contains_key(&spot()),
        "the fixture must start without a market"
    );

    advance_once(&mut state, &registry()).expect("the tick runs");

    // 挂牌发生在被模拟的那一 tick（7），tick 结束后世界停在 8。
    let market = state
        .economy
        .markets
        .get(&spot())
        .expect("the charter must have created the market");
    assert_eq!(
        market.chartered_at,
        Some(Tick::new(7)),
        "the charter must be stamped with the tick it happened on"
    );
    assert_eq!(state.meta.tick, Tick::new(8));
    assert!(
        market.goods.is_empty(),
        "the charter opens a market, it does not stock it: {:?}",
        market.goods.keys().collect::<Vec<_>>()
    );

    // 编年史里正好一条开张记录，且载荷能反解出当时的现场。
    let events = market_opened_events(&state, spot());
    assert_eq!(events.len(), 1, "exactly one market-opened event");
    assert_eq!(events[0].tick(), Tick::new(7));
    assert_eq!(
        decode_market_opened(events[0].payload()),
        Some((Tick::new(7), CHARTER_MIN_RESIDENTS, Grams::new(500))),
        "the payload must say when, how many residents and how much capacity"
    );
}

#[test]
fn a_location_below_either_threshold_is_not_chartered() {
    // ①人够、地不够：承载比门槛少一克。
    let mut small = WorldState::default();
    place(&mut small, spot(), CHARTER_MIN_FOOD_CAPACITY.get() - 1);
    inhabit(&mut small, spot(), CHARTER_MIN_RESIDENTS, HUNGRY);
    assert!(!should_charter(&small, spot()), "the rule must say no");
    advance_once(&mut small, &registry()).expect("the tick runs");
    assert!(
        !small.economy.markets.contains_key(&spot()),
        "a place that cannot feed the threshold must not get a market"
    );
    assert!(market_opened_events(&small, spot()).is_empty());

    // ②地够、人不够：比人口门槛少一人。
    let mut empty = WorldState::default();
    place(&mut empty, spot(), 500);
    inhabit(&mut empty, spot(), CHARTER_MIN_RESIDENTS - 1, HUNGRY);
    assert!(!should_charter(&empty, spot()), "the rule must say no");
    advance_once(&mut empty, &registry()).expect("the tick runs");
    assert!(
        !empty.economy.markets.contains_key(&spot()),
        "one resident short of the threshold must not get a market"
    );
    assert!(market_opened_events(&empty, spot()).is_empty());
}

#[test]
fn a_location_is_chartered_at_most_once() {
    // 够格的地 + 一本粮仓账：挂牌与成交都会发生，正好用来盯"只挂一次"。
    let mut state = WorldState::default();
    state.meta.tick = Tick::new(3);
    place(&mut state, spot(), 500);
    inhabit(&mut state, spot(), 10, HUNGRY);
    stock(&mut state, spot(), 600, 20);

    for _ in 0..10 {
        advance_once(&mut state, &registry()).expect("every tick runs");
    }

    assert_eq!(
        market_opened_events(&state, spot()).len(),
        1,
        "ten ticks must still leave exactly one market-opened event"
    );
    assert_eq!(
        state
            .economy
            .markets
            .get(&spot())
            .expect("market")
            .chartered_at,
        Some(Tick::new(3)),
        "the charter tick must not move on later ticks"
    );
    // 第二轮再跑，仍然不许多出一条：幂等键是 `chartered_at`，不是"这一 tick 有没有查过"。
    for _ in 0..3 {
        advance_once(&mut state, &registry()).expect("every tick runs");
    }
    assert_eq!(market_opened_events(&state, spot()).len(), 1);
}

/// 给 `count` 个居民的钱包里各放 `amount` 文。
///
/// 这是 fixture 而不是被测行为：吃饭要付钱，付钱要有钱。JOB-0080 之后工资只能从国库
/// **搬**，所以「国库空着还能发出工资」的世界不该再被造出来——那样测到的是印钞。
fn fund(state: &mut WorldState, count: u32, amount: i64) {
    for index in 0..count {
        let being = id(EntityKind::Being, u128::from(index) + 1);
        state.economy.purses.insert(being, Money::new(amount));
    }
}

#[test]
fn a_chartered_location_trades_and_moves_money() {
    // 起手没有任何市场：市场是挂牌造出来的，不是流量顺手带出来的。
    let mut state = WorldState::default();
    place(&mut state, spot(), 500);
    inhabit(&mut state, spot(), 4, HUNGRY);
    // 每人 1,000 文：够付这一 tick 的饭钱（5 克 × 20 文 = 100 文），也让「钱从哪来」可查。
    fund(&mut state, 4, 1_000);
    advance_once(&mut state, &registry()).expect("the chartering tick runs");
    assert_eq!(
        state
            .economy
            .markets
            .get(&spot())
            .and_then(|market| market.chartered_at),
        Some(Tick::ZERO),
        "the market must exist and be chartered"
    );

    // 粮到了：走真实 command 路径（`SetGoodStock` + `SetGoodPrice`），不是直接改结构体。
    let mut arrival = ChangeSet::new();
    arrival.push(Mutation::SetGoodStock {
        location: spot(),
        good: GoodId::GRAIN,
        stock: Grams::new(600),
        produced_last: Grams::ZERO,
        consumed_last: Grams::ZERO,
    });
    arrival.push(Mutation::SetGoodPrice {
        location: spot(),
        good: GoodId::GRAIN,
        price: Money::new(20),
    });
    let arrived_at = state.meta.tick;
    apply(
        &mut state,
        &arrival,
        &ApplyContext::new(arrived_at, SystemId::new(10), Stage::ResolveDomains),
    )
    .expect("grain can arrive at a chartered market");

    // 这一 tick 里四个人各吃一公斤（`MAX_EAT_GRAMS`，R9 从五公斤收到一公斤），
    // 4 公斤 × 20 文 = 80 文的饭钱。JOB-0108 之后这笔钱按真实付款额拆开：税率 5 %
    // （`DEFAULT_TAX_BP`）抽 4 文进国库，剩下的 76 文当场分给本地四个劳动者
    // （没分过工，人人有份），每人 19 文。
    //
    // 要紧的是没有任何一分钱是新印的：80 文来自四个钱包，4 文进国库、76 文回到钱包，
    // 最后那条守恒断言就是判据——旧实现下货款整笔入国库，这里会多出 76 文。
    advance_once(&mut state, &registry()).expect("the trading tick runs");

    for index in 0..4_u128 {
        let being = state
            .society
            .beings
            .get(&id(EntityKind::Being, index + 1))
            .expect("resident");
        assert_eq!(
            being.hunger.get(),
            9_400,
            "一公斤谷物 = 600 基点，饥饿从 10,000 降到 9,400"
        );
        assert_eq!(
            state
                .economy
                .purses
                .get(&being.id)
                .copied()
                .unwrap_or(Money::ZERO),
            Money::new(999),
            "20 文饭钱离开钱包、19 文工资回到钱包"
        );
    }
    assert_eq!(
        state.polity.treasury,
        Money::new(4),
        "只有 5 % 的税进国库，其余是工资而不是财政收入"
    );
    assert_eq!(
        purse_total(&state) + state.polity.treasury.get(),
        4_000,
        "money is conserved: four opening purses of 1000, and nothing created along the way"
    );
}

#[test]
fn the_applier_refuses_a_second_charter_of_the_same_place() {
    let mut state = WorldState::default();
    place(&mut state, spot(), 500);
    inhabit(&mut state, spot(), CHARTER_MIN_RESIDENTS, HUNGRY);
    let context = ApplyContext::new(state.meta.tick, SystemId::new(10), Stage::ResolveDomains);

    let mut first = ChangeSet::new();
    first.push(Mutation::OpenMarket { location: spot() });
    apply(&mut state, &first, &context).expect("the first charter lands");
    assert_eq!(
        state
            .economy
            .markets
            .get(&spot())
            .expect("market")
            .chartered_at,
        Some(Tick::ZERO)
    );

    // 第二次挂牌不是幂等忽略，而是拒绝：重复挂牌会往编年史写第二条"开张"，那件事没发生。
    let mut second = ChangeSet::new();
    second.push(Mutation::OpenMarket { location: spot() });
    let error = apply(&mut state, &second, &context).expect_err("the second charter is refused");
    match error {
        ApplyError::DuplicateWrite {
            aggregate, field, ..
        } => {
            assert_eq!(aggregate, "market");
            assert_eq!(field, "charter");
        }
        other => panic!("expected a duplicate-write rejection, got {other:?}"),
    }
}

#[test]
fn a_charter_for_an_unknown_location_is_refused() {
    let mut state = WorldState::default();
    place(&mut state, spot(), 500);
    let mut changes = ChangeSet::new();
    changes.push(Mutation::OpenMarket {
        location: id(EntityKind::Location, 9),
    });
    let now = state.meta.tick;
    let error = apply(
        &mut state,
        &changes,
        &ApplyContext::new(now, SystemId::new(10), Stage::ResolveDomains),
    )
    .expect_err("a charter needs a location to put it on");
    assert!(
        matches!(
            error,
            ApplyError::UnknownEntity {
                aggregate: "location",
                ..
            }
        ),
        "expected an unknown-location rejection, got {error:?}"
    );
}
