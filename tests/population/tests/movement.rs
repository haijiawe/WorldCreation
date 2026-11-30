//! JOB-0091：世界不再原地打转。
//!
//! 这条门禁来自一次手工查看：地图上明明有上千个居民，可他们像是钉在原地。探针一量才发现
//! 不是不动，而是在**打转**——600 个 tick 里 15,115 次移动，其中 11,030 次是「A → B → A」。
//!
//! 病根是 cognition_system 的 Socialize 规则：只要本地有两个人就想去凑热闹，而
//! movement_system 给它找的是**全世界**人数最多、还有空位的那个点。于是所有想社交的人
//! 同时搬向同一个地点，那点满员被排除，目标跳到下一个，队伍再搬；等原来的点腾出座位，
//! 它又变成「最热闹」的那个，人群搬回去。整条街像一个转盘。
//!
//! 现在 Socialize 只看**本 region**，并且目标人数至少是本地人数的 SOCIALIZE_CROWD_RATIO
//! 倍才值得动身。修完之后同一世界同一 seed、按同一个口径（逐人地点变化，A → B → A 认第三段）：
//! 总移动 15,115 → 6,135，「A → B → A」11,030 → 2,043。
//!
//! 修后剩下的 2,043 次抖动**不是**社交造成的：把 movement_system 摘掉重测，总移动仍有
//! 约 5,785 次，几乎全是 nature_life_system 的迁徙在往返（CAP-035 的账，见
//! jobs/JOB-0091-socialise-without-the-carousel/verification.md）。
//!
//! 这里钉三件事：
//!
//! 1. **抖动不许回来**：A → B → A 的次数必须低于一个远小于 11,030 的天花板；
//! 2. **总移动不许回涨**：这是 1 的上位指标，抓「换了个方式绕圈」；
//! 3. **世界真的在动**：总移动、跨区移动、nature.population.migration 事件都必须非零，
//!    否则上面的天花板是在一个冻住的世界里空过的。
//!
//! 第三条还有一个副产物：它把「居民移动只有迁徙会留痕」这件事钉在明面上。逐人的微移动
//! （觅食、社交）**不发事件**，只有跨区迁徙会写 nature.population.migration。

use std::collections::BTreeMap;

use world_sim::WorldState;
use world_sim::advance_once;
use world_sim::nature::EVENT_KIND_MIGRATION;
use worldctl::world;

/// 600 个 tick 允许的「A → B → A」次数上限。
///
/// 实测（seed 3、realistic_earth、36 个起始居民）：修前 11,030，修后 2,043。取 3,500 是
/// 「留一倍余地、回退一定抓得住」：它比修后高约 1.7 倍，比修前低 3.1 倍。
const PING_PONG_CEILING_PER_600_TICKS: u32 = 3_500;

/// 600 个 tick 允许的总移动次数上限。
///
/// 实测：修前 15,115，修后 6,135。取 10,000 同上——比修后高约 1.6 倍，比修前低 1.5 倍；
/// 它是抖动那条的上位指标，用来抓「换了个方式绕圈」。
const MOVES_CEILING_PER_600_TICKS: u32 = 10_000;

/// 一次运行里数出来的移动账。
#[derive(Debug, Default)]
struct Walk {
    /// 任何人任何一次换地点都算一次。
    total: u32,
    /// 换到了另一个 region 的那些。
    crossing: u32,
    /// 又回到两步之前那个地点的那些（A → B → A 的第三段）。
    ping_pong: u32,
    /// nature.population.migration 事件的条数。
    migrations: u32,
}

/// 按 worldctl/census 与 app 的方式造一个世界。
fn materialise(archetype: &str, seed: u64) -> WorldState {
    let parsed = world::parse_archetype(archetype).expect("原型名合法");
    let generated = world::generate(parsed, seed, None).expect("世界能生成");
    world::materialise(&generated).expect("世界能物化")
}


/// 给 movement fixture 制造一点稀缺压力（R10 之后必须），让跨区迁徙真的发生。
///
/// 与 migration.rs 的同名 helper 不同：这里**不加人**，只把一半区域的食物压到 1/1000，
/// 制造区域间人均食物差。本测试只需「跨区移动与迁徙事件非零」（各一两次即可），不需要
/// 大量迁徙；加人反而会把总移动顶破 MOVES_CEILING。防绕圈的两条天花板一字未动。
fn pressurize_for_movement(state: &mut WorldState) {
    let reg_ids: Vec<world_domain::EntityId> = state.physical.regions.keys().copied().collect();
    let poor: std::collections::BTreeSet<world_domain::EntityId> = reg_ids
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 2 == 0)
        .map(|(_, r)| *r)
        .collect();
    for loc in state.physical.locations.values_mut() {
        if poor.contains(&loc.region) {
            loc.food_capacity = world_domain::Grams::new(loc.food_capacity.get() / 1000);
            loc.food_stock = world_domain::Grams::new(loc.food_stock.get() / 1000);
        }
    }
    for (rid, reg) in state.physical.regions.iter_mut() {
        if poor.contains(rid) {
            reg.food_capacity = world_domain::Grams::new(reg.food_capacity.get() / 1000);
        }
    }
}

/// 走 600 个 tick，逐人记账。
fn walk_the_world(state: &mut WorldState, ticks: u64) -> Walk {
    let registry = world_sim::default_registry().expect("注册表能建起来");
    // 每个活人上一次所在的地点，用来认「A → B → A」。
    let mut was: BTreeMap<_, _> = BTreeMap::new();
    let mut walk = Walk::default();

    for _ in 0..ticks {
        let events_before = state.narrative.events.len();
        let here: BTreeMap<_, _> = state
            .society
            .beings
            .values()
            .filter(|being| being.alive)
            .map(|being| (being.id, being.location))
            .collect();

        advance_once(state, &registry).expect("tick 能跑完");

        walk.migrations += state.narrative.events[events_before..]
            .iter()
            .filter(|event| event.kind().as_str() == EVENT_KIND_MIGRATION)
            .count() as u32;

        for being in state.society.beings.values().filter(|being| being.alive) {
            let Some(previous) = here.get(&being.id) else {
                // 这一 tick 新出生的人没有「上一次」。
                continue;
            };
            if *previous == being.location {
                continue;
            }
            walk.total += 1;
            let region_of = |location| {
                state
                    .physical
                    .locations
                    .get(&location)
                    .map(|place| place.region)
                    .expect("居民站在一个不存在的 place 上")
            };
            if region_of(*previous) != region_of(being.location) {
                walk.crossing += 1;
            }
            if was.get(&being.id) == Some(&being.location) {
                walk.ping_pong += 1;
            }
            was.insert(being.id, *previous);
        }
    }
    walk
}

#[test]
fn the_world_stops_walking_in_circles() {
    let mut state = materialise("realistic_earth", 3);
    pressurize_for_movement(&mut state);
    let walk = walk_the_world(&mut state, 600);
    println!("{walk:?}");

    assert!(
        walk.ping_pong < PING_PONG_CEILING_PER_600_TICKS,
        "600 个 tick 里 A → B → A 发生了 {} 次（上限 {}）：人群又开始追「最热闹的那个点」了",
        walk.ping_pong,
        PING_PONG_CEILING_PER_600_TICKS
    );
    assert!(
        walk.total < MOVES_CEILING_PER_600_TICKS,
        "600 个 tick 里移动了 {} 次（上限 {}）：总移动量回到了修前的水位",
        walk.total,
        MOVES_CEILING_PER_600_TICKS
    );

    // 天花板必须长在一个会动的世界上：否则把 movement/迁徙全关掉也能过。
    assert!(
        walk.total > 0,
        "整个 600 tick 没人换过地点：世界冻住了，上面两条是在空跑"
    );
    assert!(
        walk.crossing > 0,
        "没有任何跨 region 移动：迁徙通道断了，居民又只剩原地打转"
    );
    assert!(
        walk.migrations > 0,
        "没有一条 {EVENT_KIND_MIGRATION} 事件：跨区移动一个都没被记录，地图上会看不见"
    );
}
