//! JOB-0092：迁徙不许原地来回搬人。
//!
//! 上一条（JOB-0091）修完社交之后，剩下的抖动几乎全是迁徙：**同一个 region 对之间，人刚被
//! 送过去、下一趟又被送回来**。600 个 tick 里 279 次迁徙，其中 247 次的 60 个 tick 内出现了
//! 反向——89%。流向几乎对称：`A → B` 23 次、`B → A` 23 次。
//!
//! 病根是 `nature_life_system` 挑目的地时只问「哪个邻区人均食物最多」，不问「比我们这儿好
//! 多少」。两个区域在压力阈值上下振荡，就成了一个泵：A 一过线就送一队人去 B，B 的人均食物
//! 被压低也过线，再把同一队送回来。
//!
//! 修法是两条判据，都在 `nature/race.rs`：
//!
//! 1. **值得走**（`worth_migrating`）：目的地人均食物至少是原地的人均食物的两倍；
//! 2. **不许立刻回头**（`moved_into_recently`）：邻区刚把人塞给我们，四天内不许把人送回去。
//!
//! 修后同一世界同一 seed：迁徙 279 → 79，反向 247 → 12（89% → 15%）。
//!
//! 代价照实记：600 个 tick 结束时活人 618 → 577。不让区域互相倒人之后，边缘区域只能真的饿着，
//! 这是物理上更诚实的读数，但它确实是代价，写进 verification 的偏差一节。
//!
//! 这里钉三件事：反向次数必须远低于修前的 247；迁徙本身必须还在发生（否则「世界冻住」也能过）；
//! 以及跨区移动必须仍然存在。

use std::collections::BTreeMap;

use world_sim::WorldState;
use world_sim::advance_once;
use world_sim::nature::EVENT_KIND_MIGRATION;
use world_sim::nature::race::read_migration_payload;
use worldctl::world;

/// 600 个 tick 里允许的「送出去又送回来」次数上限。
///
/// 实测（seed 3、realistic_earth）：修前 247，修后 12。取 60 是「留四倍余地、回退一定抓得住」：
/// 它比修后高五倍，比修前低四倍。
const BOUNCE_CEILING_PER_600_TICKS: usize = 60;

/// 反向的观察窗口，单位 tick。
const BOUNCE_WINDOW_TICKS: u64 = 60;

/// 一次迁徙事件。
#[derive(Debug)]
struct Hop {
    /// 从哪个 region 走。
    from: u128,
    /// 到哪个 region 去。
    to: u128,
    /// 发生在哪个 tick。
    tick: u64,
}

/// 按 worldctl 的方式造一个世界。
fn materialise(archetype: &str, seed: u64) -> WorldState {
    let parsed = world::parse_archetype(archetype).expect("原型名合法");
    let generated = world::generate(parsed, seed, None).expect("世界能生成");
    world::materialise(&generated).expect("世界能物化")
}

/// 走 600 个 tick，把迁徙事件按发生顺序记下来。
fn migrations(state: &mut WorldState, ticks: u64) -> Vec<Hop> {
    let registry = world_sim::default_registry().expect("注册表能建起来");
    let mut hops = Vec::new();
    for tick in 0..ticks {
        let before = state.narrative.events.len();
        advance_once(state, &registry).expect("tick 能跑完");
        for event in &state.narrative.events[before..] {
            if event.kind().as_str() != EVENT_KIND_MIGRATION {
                continue;
            }
            let Some(record) = read_migration_payload(event.payload()) else {
                continue;
            };
            hops.push(Hop {
                from: record.from.raw(),
                to: record.to.raw(),
                tick,
            });
        }
    }
    hops
}

/// 有多少次迁徙在观察窗口内被人原路送了回去。
fn bounce_back(hops: &[Hop]) -> usize {
    let mut bounce = 0usize;
    for (index, hop) in hops.iter().enumerate() {
        for later in hops.iter().skip(index + 1) {
            if later.tick > hop.tick.saturating_add(BOUNCE_WINDOW_TICKS) {
                break;
            }
            if later.from == hop.to && later.to == hop.from {
                bounce += 1;
                break;
            }
        }
    }
    bounce
}

#[test]
fn regions_stop_shuttling_the_same_band_back_and_forth() {
    let mut state = materialise("realistic_earth", 3);
    let hops = migrations(&mut state, 600);
    let bounce = bounce_back(&hops);

    // 流向图也要看：修前最热的一对是 23 / 23，完全对称。
    let mut flows: BTreeMap<(u128, u128), usize> = BTreeMap::new();
    for hop in &hops {
        *flows.entry((hop.from, hop.to)).or_insert(0) += 1;
    }
    let mut top: Vec<_> = flows.into_iter().collect();
    top.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    println!(
        "migrations={} bounce={} top={:?}",
        hops.len(),
        bounce,
        top.iter().take(3).collect::<Vec<_>>()
    );

    assert!(
        bounce < BOUNCE_CEILING_PER_600_TICKS,
        "600 个 tick 里 {} 次迁徙有 {} 次在 {} tick 内被原路送回（上限 {}）：区域又开始互相倒人了",
        hops.len(),
        bounce,
        BOUNCE_WINDOW_TICKS,
        BOUNCE_CEILING_PER_600_TICKS
    );
    assert!(
        !hops.is_empty(),
        "整个 600 tick 一次迁徙都没有：世界冻住了，上面的天花板是在空跑"
    );
}

/// 换世界也要守得住：回流不是只在 realistic_earth seed 3 上才被压下去。
///
/// 8 个世界各跑 600 tick 的读数（JOB-0093 实测）：
/// realistic_earth 1 = 58/16、3 = 79/12、7 = 51/15；
/// ocean_world 5 = 43/11；desert_world 11 = 11/0；ice_world 2 = 0/0；
/// jungle_world 9 = 35/2；high_fantasy 4 = 38/11。修前该比值是 89%。
const MULTI_WORLD_BOUNCE_PERCENT_CEILING: usize = 45;
const MULTI_WORLD_MIN_MIGRATIONS_TO_JUDGE: usize = 10;
const MULTI_WORLD_MIN_JUDGED_WORLDS: usize = 4;
const MULTI_WORLD_TOTAL_MIGRATIONS_FLOOR: usize = 150;

#[test]
fn many_worlds_stop_shuttling_too() {
    let worlds: [(&str, u64); 8] = [
        ("realistic_earth", 1),
        ("realistic_earth", 3),
        ("realistic_earth", 7),
        ("ocean_world", 5),
        ("desert_world", 11),
        ("ice_world", 2),
        ("jungle_world", 9),
        ("high_fantasy", 4),
    ];
    let mut judged = 0usize;
    let mut totals = 0usize;
    for (archetype, seed) in worlds {
        let mut state = materialise(archetype, seed);
        let hops = migrations(&mut state, 600);
        let bounce = bounce_back(&hops);
        totals += hops.len();
        let alive = state
            .society
            .beings
            .values()
            .filter(|being| being.alive)
            .count();
        println!(
            "world {archetype} seed {seed}: migrations={} bounce={} alive={alive}",
            hops.len(),
            bounce
        );
        assert!(
            bounce < hops.len() || hops.is_empty(),
            "世界 {archetype} seed {seed}：回流 {} 次不小于迁徙 {} 次，区域在互相倒人",
            bounce,
            hops.len()
        );
        if hops.len() >= MULTI_WORLD_MIN_MIGRATIONS_TO_JUDGE {
            judged += 1;
            let percent = bounce.saturating_mul(100) / hops.len();
            assert!(
                percent <= MULTI_WORLD_BOUNCE_PERCENT_CEILING,
                "世界 {archetype} seed {seed}：{} 次迁徙里 {} 次原路送回（{}%，上限 {}%）：换了世界，旧的传送带还在",
                hops.len(),
                bounce,
                percent,
                MULTI_WORLD_BOUNCE_PERCENT_CEILING
            );
        }
    }
    assert!(
        totals >= MULTI_WORLD_TOTAL_MIGRATIONS_FLOOR,
        "8 个世界加起来只有 {} 次迁徙（下限 {}）：世界群整体冻住了，上面的比例是在空跑",
        totals,
        MULTI_WORLD_TOTAL_MIGRATIONS_FLOOR
    );
    assert!(
        judged >= MULTI_WORLD_MIN_JUDGED_WORLDS,
        "只有 {} 个世界的迁徙够 {} 次、够格判比例（要 {} 个）：门槛太低，测不到东西",
        judged,
        MULTI_WORLD_MIN_MIGRATIONS_TO_JUDGE,
        MULTI_WORLD_MIN_JUDGED_WORLDS
    );
}
