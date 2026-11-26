//! JOB-0080 立的门禁，JOB-0108 换成「守恒」的判据。
//!
//! 这条门禁来自一次真实测量：在界面上点「+1000 tick」，576 个 tick 里货币总量从 624,202
//! 涨到 719,242（+95,040，约 165/tick），而居民手里只多了 1,061。钱是凭空的。
//!
//! 病根当时是同一笔交易被记了两次账（消费全额进国库 + 市场再按税率记一次）。JOB-0108 把
//! 记账的方向整个翻了过来：税从卖家的货款里扣、工钱从卖家的营收里发、罚金从犯人的钱包里
//! 掏、商队抽成从出发地居民的钱包里扣。于是钱不再「凭空进国库」，而是只在居民、商队与
//! 国库之间转手。
//!
//! 一旦钱只在人与人之间转，能钉的就不再是「涨得慢」，而是**一分不差**：全世界只有一处
//! 造币点——物化时发给每个居民的开局钱包（`materialise::GENESIS_PURSE`）。所以这条门禁
//! 钉三件事：
//!
//! 1. **总量一分不长**：600 个 tick 之后，国库加所有钱包必须等于开局那一笔；
//! 2. **开局那一笔就是全部**：开局总量必须正好等于「居民数 × 开局钱包」，没有别的来路；
//! 3. **钱真的在动**：国库余额动过、有人花过钱，否则上面前两条是在死世界上空过的。

use world_sim::WorldState;
use world_sim::advance_once;
use worldctl::world;

/// 货币总量：国库 + 所有居民钱包。这是本仓唯一两处存放 `Money` 的地方。
fn money_in_the_world(state: &WorldState) -> i64 {
    let purses: i64 = state.economy.purses.values().map(|purse| purse.get()).sum();
    state.polity.treasury.get() + purses
}

/// 按 `worldctl`/`census` 与 app 的方式造一个世界。
fn materialise(archetype: &str, seed: u64) -> WorldState {
    let parsed = world::parse_archetype(archetype).expect("原型名合法");
    let generated = world::generate(parsed, seed, None).expect("世界能生成");
    world::materialise(&generated).expect("世界能物化")
}

#[test]
fn the_money_supply_grows_by_exactly_nothing() {
    let mut state = materialise("realistic_earth", 3);
    let registry = world_sim::default_registry().expect("注册表能建起来");

    // 开局那一笔只能来自开局钱包：居民数 × 钱包额。国库开局是空的，靠饭钱抽税自己长起来。
    // 这个 1,000 抄的是 `crates/app-api/src/materialise.rs` 的 `GENESIS_PURSE`；本 crate 不依赖
    // app-api（见 Cargo.toml 的说明），所以只在这里写死一次数值，改口径时要两处一起改。
    const GENESIS_PURSE: i64 = 1_000;
    let dwellers = i64::try_from(state.society.beings.len()).expect("人数放得下");
    let opening = money_in_the_world(&state);
    assert_eq!(
        opening,
        dwellers * GENESIS_PURSE,
        "开局货币总量 {opening} 与「{dwellers} 个居民 × {GENESIS_PURSE}」对不上，说明还有别的造币点"
    );
    let opening_treasury = state.polity.treasury.get();

    for _ in 0..600 {
        advance_once(&mut state, &registry).expect("tick 能跑完");
    }

    let growth = money_in_the_world(&state) - opening;
    assert_eq!(
        growth, 0,
        "600 个 tick 里货币总量变了 {growth}（起点 {opening}）：钱又凭空出现或者凭空消失了"
    );

    // 这条测试最容易退化成空转的方式是「钱根本没动过」。国库余额必须动过（税进来了），
    // 也必须有人花过钱（钱包不再是整整齐齐的开局额）。
    assert_ne!(
        state.polity.treasury.get(),
        opening_treasury,
        "国库余额一字未动，说明没有任何货款进出"
    );
    let untouched = state
        .economy
        .purses
        .values()
        .filter(|purse| purse.get() == GENESIS_PURSE)
        .count();
    assert!(
        untouched < state.economy.purses.len(),
        "所有钱包都还是开局那一笔：这一局没有人买过东西"
    );
}
