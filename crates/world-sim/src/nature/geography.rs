//! 地理与领地：一个地区坐落在哪里、承载什么地形、谁声称拥有它，以及
//! 它的地点可以消耗其承载力的多少。
//!
//! [`crate::state::Region`] 中的地区没有坐标，因此自然层从地区 id 本身推导出一个
//! 稳定的站点：实体计数器被铺在宽度为 [`SITE_GRID_WIDTH`] 的网格上。
//! 这已足够回答本层要问的两个问题——
//! *这两个地区是否相邻*（迁徙与领地扩张以相邻为门禁）以及*这个地区是否沿海*
//! （一项灾害门禁）——同时让答案保持为状态的纯函数，
//! 因此它能经受快照往返与回放。

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, Grams};

use crate::nature::{EVENT_KIND_TERRITORY_CLAIM, PayloadReader, payload_entity, recent_events_of};
use crate::state::WorldState;

/// 推导出的站点网格一行能放多少个地区站点。
pub const SITE_GRID_WIDTH: u32 = 8;

/// 高度（在 `0..=99` 区间内）低于此值的站点算作临水。
pub const COASTAL_ALTITUDE: u8 = 20;

/// 平原的高度上界（不含）；高于它的站点是森林。
pub const PLAINS_ALTITUDE: u8 = 45;

/// 森林的高度上界（不含）；高于它的站点是山地。
pub const FOREST_ALTITUDE: u8 = 65;

/// 山地的高度上界（不含）；高于它是沼泽。
pub const MOUNTAINS_ALTITUDE: u8 = 80;

/// 沼泽的高度上界（不含）；高于它是火山地。
pub const SWAMP_ALTITUDE: u8 = 90;

/// 一个地区可能承载的最粗地形带。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terrain {
    /// 临水：高度低，或者紧邻一个低高度邻居。
    Coastal,
    /// 开阔地，默认的农田与洪泛地形。
    Plains,
    /// 林地。
    Forest,
    /// 高地；只有这里会喷发火山。
    Mountains,
    /// 湿地：洪水，难以立足。
    Swamp,
    /// 火山地。
    Volcanic,
}

impl Terrain {
    /// 每一种地形带，按编码顺序。
    pub const ALL: [Self; 6] = [
        Self::Coastal,
        Self::Plains,
        Self::Forest,
        Self::Mountains,
        Self::Swamp,
        Self::Volcanic,
    ];

    /// 该带的稳定编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Coastal => 0,
            Self::Plains => 1,
            Self::Forest => 2,
            Self::Mountains => 3,
            Self::Swamp => 4,
            Self::Volcanic => 5,
        }
    }

    /// 该带的稳定拼写。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Coastal => "coastal",
            Self::Plains => "plains",
            Self::Forest => "forest",
            Self::Mountains => "mountains",
            Self::Swamp => "swamp",
            Self::Volcanic => "volcanic",
        }
    }

    /// 按编码查一个地形带。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Coastal),
            1 => Some(Self::Plains),
            2 => Some(Self::Forest),
            3 => Some(Self::Mountains),
            4 => Some(Self::Swamp),
            5 => Some(Self::Volcanic),
            _ => None,
        }
    }

    /// 对洪水可达的地形返回 `true`。
    #[must_use]
    pub const fn floods(self) -> bool {
        matches!(
            self,
            Self::Plains | Self::Swamp | Self::Forest | Self::Coastal
        )
    }

    /// 对火山可以喷发穿过的地形返回 `true`。
    #[must_use]
    pub const fn erupts(self) -> bool {
        matches!(self, Self::Mountains | Self::Volcanic)
    }
}

/// 一个地区实体计数器的低 32 位。
///
/// 地区 id 是 `(Region, counter)` 对；计数器是状态中
/// 唯一的逐地区变量，因此站点布局只读它，别的都不读。
#[must_use]
pub fn site_counter(region: EntityId) -> u32 {
    (region.counter() & u128::from(u32::MAX)) as u32
}

/// 一个地区在推导网格上的站点。
#[must_use]
pub fn site(region: EntityId) -> (u32, u32) {
    let counter = site_counter(region);
    (counter % SITE_GRID_WIDTH, counter / SITE_GRID_WIDTH)
}

/// 当两个地区共享一条网格边时返回 `true`。
///
/// 相邻性是推导网格上的曼哈顿距离一：对角线站点*不是*
/// 邻居。这是迁徙与领地扩张的门禁，因此答案必须是
/// 一个硬性几何事实，而不是相似度阈值。
#[must_use]
pub fn are_adjacent(a: EntityId, b: EntityId) -> bool {
    let (ax, ay) = site(a);
    let (bx, by) = site(b);
    ax.abs_diff(bx) + ay.abs_diff(by) == 1
}

/// 一个地区的四个相邻站点，按行优先顺序。
#[must_use]
pub fn neighbour_sites(region: EntityId) -> [(u32, u32); 4] {
    let (x, y) = site(region);
    [
        (x.wrapping_sub(1), y),
        (x + 1, y),
        (x, y.wrapping_sub(1)),
        (x, y + 1),
    ]
}

/// `state` 中与 `region` 相邻的地区，按 id 顺序。
#[must_use]
pub fn neighbours(state: &WorldState, region: EntityId) -> Vec<EntityId> {
    let sites = neighbour_sites(region);
    state
        .physical
        .regions
        .keys()
        .copied()
        .filter(|other| *other != region && sites.contains(&site(*other)))
        .collect()
}

/// SplitMix64 的收尾混合函数。
///
/// 一个固定的、广为人知的整数混合器：相同输入在每个平台上
/// 总是得到相同输出，这正是推导出的物理属性所需要的。它是一个*哈希*，
/// 不是随机源——世界种子是输入的一部分，因此两个世界不同，但一个世界
/// 永远不会改变主意。
#[must_use]
pub const fn splitmix64(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 一个地区推导出的高度，在 `0..=99` 区间内。
///
/// 由世界种子与地区计数器推导，因此地形跨回放稳定，
/// 且在世界之间不同。高度是 [`terrain`] 的输入，而不是状态。
#[must_use]
pub fn altitude(state: &WorldState, region: EntityId) -> u8 {
    let seed = state.meta.world_seed ^ u64::from(site_counter(region));
    (splitmix64(seed) % 100) as u8
}

/// 光凭高度落入的地形带。
#[must_use]
pub const fn terrain_of_altitude(altitude: u8) -> Terrain {
    if altitude < COASTAL_ALTITUDE {
        Terrain::Coastal
    } else if altitude < PLAINS_ALTITUDE {
        Terrain::Plains
    } else if altitude < FOREST_ALTITUDE {
        Terrain::Forest
    } else if altitude < MOUNTAINS_ALTITUDE {
        Terrain::Mountains
    } else if altitude < SWAMP_ALTITUDE {
        Terrain::Swamp
    } else {
        Terrain::Volcanic
    }
}

/// 一个地区的地形。
///
/// 仅凭高度永远不会让一个高处站点成为沿海，但一个*紧邻*海的高处站点是：
/// 邻居扫描正是把站点网格变成海岸线的东西。这也是相邻性确实
/// 承担实际作用、而非装饰的最便宜证明——去掉邻居条款，
/// 一段山地海岸就不再沿海。
#[must_use]
pub fn terrain(state: &WorldState, region: EntityId) -> Terrain {
    let own = terrain_of_altitude(altitude(state, region));
    if own == Terrain::Coastal {
        return Terrain::Coastal;
    }
    let touches_water = neighbours(state, region)
        .into_iter()
        .any(|other| altitude(state, other) < COASTAL_ALTITUDE);
    if touches_water { Terrain::Coastal } else { own }
}

/// 一个地点所属的地区。
#[must_use]
pub fn region_of_location(state: &WorldState, location: EntityId) -> Option<EntityId> {
    state
        .physical
        .locations
        .get(&location)
        .map(|record| record.region)
}

/// 每种地形的一个地区在完全健康时可承载的食物产能。
///
/// 按 [`Terrain::ALL`] 排序。平原是粮仓，山地几乎养不活任何东西，
/// 而火山地几乎什么都养不出：这个排序正是让地形成为*原因*而非
/// 标签的东西，因为生态所依据而生长（或萎缩）的地区产能正是由它推导的。
pub const TERRAIN_CAPACITY_GRAMS: [Grams; 6] = [
    Grams::new(800),
    Grams::new(1_000),
    Grams::new(700),
    Grams::new(300),
    Grams::new(400),
    Grams::new(200),
];

/// `terrain` 的一个地区在任何退化之前所能支撑的食物产能。
#[must_use]
pub const fn terrain_capacity(terrain: Terrain) -> Grams {
    TERRAIN_CAPACITY_GRAMS[terrain.code() as usize]
}

/// 一个地区由地形与当前健康推导出的产能。
///
/// `output_bp` is the environment's output modifier (10 000 = untouched, 0 = dead ground), so a
/// 退化地区确实承载更少，而生态所依据的那个数字也随之移动。
#[must_use]
pub fn derived_capacity(terrain: Terrain, output_bp: i32) -> Grams {
    let base = terrain_capacity(terrain).get();
    let scaled = i64::from(output_bp.clamp(0, crate::nature::FULL_SCALE_BP));
    Grams::new(
        base.saturating_mul(scaled)
            .saturating_div(i64::from(crate::nature::FULL_SCALE_BP)),
    )
}

/// 一个地区内每个地点食物产能的总和。
#[must_use]
pub fn total_location_capacity(state: &WorldState, region: EntityId) -> Grams {
    let total = state
        .physical
        .locations
        .values()
        .filter(|location| location.region == region)
        .fold(0i64, |sum, location| {
            sum.saturating_add(location.food_capacity.get())
        });
    Grams::new(total)
}

/// 其地点声称的承载能力超过该地区所拥有的每一个地区。
///
/// 这是 CAP-030 资源边界不变量，以检查而非注释的形式
/// 表达：一个地区的土地最多能养 `food_capacity` 克，因此其中的地点
/// 不得承诺更多。自然层修复违反（见
/// `nature_world_system::rebalance_regions`）而不是忽略它们。
#[must_use]
pub fn resource_boundary_violations(state: &WorldState) -> Vec<(EntityId, Grams, Grams)> {
    let mut violations = Vec::new();
    for (region_id, region) in &state.physical.regions {
        let promised = total_location_capacity(state, *region_id);
        if promised.get() > region.food_capacity.get() {
            violations.push((*region_id, promised, region.food_capacity));
        }
    }
    violations
}

/// 每个阵营当前声称的领地，地区到声称者。
///
/// 从按时间顺序最新的 `nature.territory.claim` 事件折叠而来，因此对同一地区
/// 较晚的声称取代较早的。其声称早于扫描窗口的地区
/// 被报告为无主——见 [`crate::nature::EVENT_SCAN_WINDOW`]。
#[must_use]
pub fn territorial_claims(state: &WorldState) -> BTreeMap<EntityId, EntityId> {
    let mut newest_first: Vec<(EntityId, EntityId)> =
        recent_events_of(state, EVENT_KIND_TERRITORY_CLAIM)
            .filter_map(|event| {
                let mut reader = PayloadReader::new(event.payload());
                let faction = payload_entity(&mut reader)?;
                Some((event.subject(), faction))
            })
            .collect();
    newest_first.reverse();
    let mut claims = BTreeMap::new();
    for (region, faction) in newest_first {
        claims.insert(region, faction);
    }
    claims
}

/// 当 `faction` 可以声称 `region` 时返回 `true`。
///
/// 该门禁有三个条款，每一条都是独立的拒绝：
///
/// 1. 声称者必须作为一个阵营存在；
/// 2. 该地区不能已经属于别人；
/// 3. 扩张必须是连续的——一个阵营的首次声称可以落在任何地方，之后的每次
///    声称都必须接触该阵营已经占有的土地。
#[must_use]
pub fn can_claim(state: &WorldState, faction: EntityId, region: EntityId) -> bool {
    if faction.kind() != EntityKind::Faction || !state.society.factions.contains_key(&faction) {
        return false;
    }
    if !state.physical.regions.contains_key(&region) {
        return false;
    }
    let claims = territorial_claims(state);
    if let Some(holder) = claims.get(&region) {
        return *holder == faction;
    }
    let mut holds_anything = false;
    let mut touches_own_land = false;
    for (held, holder) in &claims {
        if *holder != faction {
            continue;
        }
        holds_anything = true;
        if are_adjacent(*held, region) {
            touches_own_land = true;
            break;
        }
    }
    !holds_anything || touches_own_land
}

/// 按 `numerator / denominator` 缩放一个质量，向零取整。
///
/// 仅整数，溢出时饱和：这是自然层中每次转移、
/// 生长与灾害损失计算所用的唯一乘数，因此可以通过检查损失与对应
/// 收益是否来自同一次调用来断言一条守恒恒等式。
#[must_use]
pub fn scale_grams(value: Grams, numerator: i64, denominator: i64) -> Grams {
    if denominator <= 0 {
        return Grams::ZERO;
    }
    let scaled = i128::from(value.get()) * i128::from(numerator) / i128::from(denominator);
    let bounded = i64::try_from(scaled).unwrap_or(if scaled.is_negative() {
        i64::MIN
    } else {
        i64::MAX
    });
    Grams::new(bounded)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EventActor, KindId, Payload, SystemId, Tick};

    use super::*;
    use crate::change::EventDraft;
    use crate::society::Faction;
    use crate::state::{Location, Region, WorldState, default_clock};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn region(counter: u128) -> EntityId {
        id(EntityKind::Region, counter)
    }

    fn location(counter: u128, region_id: EntityId, capacity: i64) -> Location {
        Location {
            id: id(EntityKind::Location, counter),
            region: region_id,
            name: format!("location {counter}"),
            food_stock: Grams::ZERO,
            food_capacity: Grams::new(capacity),
            regen_per_tick: Grams::new(1),
        }
    }

    fn state(seed: u64) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = seed;
        state.meta.clock = default_clock();
        state.meta.tick = Tick::new(0);
        state.physical.primary_planet = Some(id(EntityKind::Planet, 1));
        for counter in 1..=4u128 {
            let region_id = region(counter);
            state.physical.regions.insert(
                region_id,
                Region {
                    id: region_id,
                    name: format!("region {counter}"),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            );
        }
        state
    }

    #[test]
    fn the_site_grid_puts_consecutive_regions_on_one_row() {
        assert_eq!(site(region(1)), (1, 0));
        assert_eq!(site(region(2)), (2, 0));
        assert_eq!(site(region(9)), (1, 1));
    }

    #[test]
    fn adjacency_is_manhattan_one_and_never_self() {
        assert!(are_adjacent(region(1), region(2)));
        assert!(are_adjacent(region(1), region(9)));
        // 对角线站点不是邻居。
        assert!(!are_adjacent(region(1), region(10)));
        // 同一行上相隔两个位置的站点。
        assert!(!are_adjacent(region(1), region(3)));
        // 一个地区从不是自己的邻居。
        assert!(!are_adjacent(region(1), region(1)));
    }

    #[test]
    fn neighbours_reads_the_state_and_excludes_the_region_itself() {
        let state = state(7);
        assert_eq!(neighbours(&state, region(1)), vec![region(2)]);
        assert_eq!(neighbours(&state, region(2)), vec![region(1), region(3)]);
        // 一个该行上没有地区的站点在本状态中不与任何东西相邻。
        assert!(neighbours(&state, region(40)).is_empty());
    }

    #[test]
    fn altitude_is_stable_per_world_and_differs_between_worlds() {
        let left = state(11);
        let right = state(12);
        assert_eq!(altitude(&left, region(1)), altitude(&left, region(1)));
        assert!(altitude(&left, region(1)) <= 99);
        let left_band: Vec<u8> = (1..=4).map(|c| altitude(&left, region(c))).collect();
        let right_band: Vec<u8> = (1..=4).map(|c| altitude(&right, region(c))).collect();
        assert_ne!(left_band, right_band, "the seed is part of the altitude");
    }

    #[test]
    fn the_altitude_bands_cover_the_whole_range() {
        assert_eq!(terrain_of_altitude(0), Terrain::Coastal);
        assert_eq!(terrain_of_altitude(19), Terrain::Coastal);
        assert_eq!(terrain_of_altitude(20), Terrain::Plains);
        assert_eq!(terrain_of_altitude(44), Terrain::Plains);
        assert_eq!(terrain_of_altitude(45), Terrain::Forest);
        assert_eq!(terrain_of_altitude(64), Terrain::Forest);
        assert_eq!(terrain_of_altitude(65), Terrain::Mountains);
        assert_eq!(terrain_of_altitude(79), Terrain::Mountains);
        assert_eq!(terrain_of_altitude(80), Terrain::Swamp);
        assert_eq!(terrain_of_altitude(89), Terrain::Swamp);
        assert_eq!(terrain_of_altitude(90), Terrain::Volcanic);
        assert_eq!(terrain_of_altitude(99), Terrain::Volcanic);
        for terrain in Terrain::ALL {
            assert_eq!(Terrain::from_code(terrain.code()), Some(terrain));
        }
        assert_eq!(Terrain::from_code(6), None);
    }

    #[test]
    fn a_high_site_next_to_the_sea_is_coastal() {
        // 找一个使地区 1 为高地、地区 2 低于海平面的种子。
        let mut found = None;
        for seed in 0..10_000u64 {
            let state = state(seed);
            let high = altitude(&state, region(1)) >= COASTAL_ALTITUDE;
            let low = altitude(&state, region(2)) < COASTAL_ALTITUDE;
            if high && low {
                found = Some((state, seed));
                break;
            }
        }
        let (state, seed) = found.expect("a seed with a mountain coast exists");
        assert_eq!(
            terrain(&state, region(1)),
            Terrain::Coastal,
            "seed {seed}: altitude {} alone is {:?}, but its neighbour is water",
            altitude(&state, region(1)),
            terrain_of_altitude(altitude(&state, region(1)))
        );
    }

    #[test]
    fn the_resource_boundary_lists_only_regions_whose_locations_overpromise() {
        let mut state = state(3);
        state
            .physical
            .locations
            .insert(id(EntityKind::Location, 1), location(1, region(1), 400));
        state
            .physical
            .locations
            .insert(id(EntityKind::Location, 2), location(2, region(1), 600));
        // 400 + 600 恰好等于 1000 克的地区产能：相等并不构成违反。
        state
            .physical
            .locations
            .insert(id(EntityKind::Location, 3), location(3, region(2), 1_000));
        assert_eq!(resource_boundary_violations(&state), Vec::new());

        state
            .physical
            .locations
            .insert(id(EntityKind::Location, 4), location(4, region(1), 1));
        assert_eq!(
            resource_boundary_violations(&state),
            vec![(region(1), Grams::new(1_001), Grams::new(1_000))]
        );
    }

    #[test]
    fn scaling_rounds_toward_zero_and_saturates() {
        assert_eq!(scale_grams(Grams::new(500), 1, 2), Grams::new(250));
        assert_eq!(scale_grams(Grams::new(501), 1, 2), Grams::new(250));
        assert_eq!(scale_grams(Grams::new(500), 2, 1), Grams::new(1_000));
        assert_eq!(scale_grams(Grams::new(500), 1, 0), Grams::ZERO);
        assert_eq!(scale_grams(Grams::new(-500), 1, 2), Grams::new(-250));
        assert_eq!(
            scale_grams(Grams::new(i64::MAX), 10, 1),
            Grams::new(i64::MAX),
            "overflow saturates instead of wrapping"
        );
    }

    #[test]
    fn a_faction_expands_only_onto_its_own_border() {
        let mut state = state(5);
        let faction = id(EntityKind::Faction, 1);
        state.society.factions.insert(
            faction,
            Faction {
                id: faction,
                name: "weavers".to_owned(),
                founded_tick: Tick::new(0),
                strength: BasisPoints::new(1_000),
            },
        );
        // 首次声称可以落在任何地方。
        assert!(can_claim(&state, faction, region(1)));
        // 不存在的阵营不能声称。
        assert!(!can_claim(&state, id(EntityKind::Faction, 2), region(1)));
        // 一个 being id 不是阵营。
        assert!(!can_claim(&state, id(EntityKind::Being, 1), region(1)));
        // 一个无主、不相邻的地区在任何声称存在之前仍然可达。
        assert!(can_claim(&state, faction, region(4)));
    }

    #[test]
    fn a_claim_records_the_faction_and_blocks_a_second_claim_until_it_is_adjacent() {
        let mut state = state(5);
        let faction = id(EntityKind::Faction, 1);
        let other = id(EntityKind::Faction, 2);
        for claimant in [faction, other] {
            state.society.factions.insert(
                claimant,
                Faction {
                    id: claimant,
                    name: format!("faction {}", claimant.counter()),
                    founded_tick: Tick::new(0),
                    strength: BasisPoints::new(1_000),
                },
            );
        }

        // 地区 1 由 `faction` 声称；地区 2 相邻，地区 4 不相邻。
        push_claim(&mut state, region(1), faction, 0);
        let claims = territorial_claims(&state);
        assert_eq!(claims.get(&region(1)), Some(&faction));
        assert!(can_claim(&state, faction, region(2)));
        assert!(!can_claim(&state, faction, region(4)));
        assert!(!can_claim(&state, other, region(1)), "it is taken");
        assert!(can_claim(&state, other, region(3)), "first claim anywhere");
    }

    #[test]
    fn a_later_claim_of_the_same_region_replaces_the_earlier_one() {
        let mut state = state(5);
        let first = id(EntityKind::Faction, 1);
        let second = id(EntityKind::Faction, 2);
        push_claim(&mut state, region(1), first, 0);
        push_claim(&mut state, region(1), second, 1);
        assert_eq!(territorial_claims(&state).get(&region(1)), Some(&second));
    }

    fn push_claim(state: &mut WorldState, subject: EntityId, faction: EntityId, tick: u64) {
        let mut payload = Vec::new();
        payload.extend_from_slice(&faction.raw().to_le_bytes());
        let draft = EventDraft::new(
            KindId::new(EVENT_KIND_TERRITORY_CLAIM).expect("test kind"),
            EventActor::System(SystemId::new(18)),
            subject,
        )
        .with_payload(Payload::new(payload));
        crate::event::append(state, Tick::new(tick), &draft).expect("claim event");
    }
}
