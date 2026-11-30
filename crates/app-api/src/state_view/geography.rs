//! 地理层：region/location 名册、食物容量与库存，以及地图网格尺寸。
//!
//! 数据全部来自 [`WorldState::physical`]：region 与 location 本来就是两张 `BTreeMap`，
//! 所以「按 id 升序」不需要再排序，直接按 map 的迭代序输出即可。唯一要额外算的是
//! **一对多**的聚合：每个 region 有几个 location、住了多少活人，以及地图的列数与行数。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EntityId;
use world_sim::nature::EVENT_KIND_MIGRATION;
use world_sim::nature::race;
use world_sim::state::WorldState;
use world_sim::systems::movement_system::{EVENT_KIND_MOVES, read_movement_payload};
use world_sim::systems::population_system::capacity_for;

use crate::views::display_name;

/// 一个城市在地图/名册上的样子（R28）。
///
/// 城市是 `Physical.cities` 的真实实体，不是把 `Location` 临时分组；`locations`
/// 是状态里记录的地点集合，投影只回显其计数与活着的人。`reference_*` 是可选现实
/// 参照城市：它回答「这个气候带的城市像哪座真实城市」，不是世界内经纬度。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CityRow {
    /// 城市的 base32 id。
    pub id: String,
    /// 所属 region 的 base32 id。
    pub region: String,
    /// 所属 region 的名字；状态里查不到该 region 时是空串。
    pub region_name: String,
    /// 城市名，来自状态本身；不是现实地名。
    pub name: String,
    /// 城市成立的 tick，十进制字符串。
    pub founded_tick: String,
    /// 城市覆盖的 location 数量。
    pub location_count: u32,
    /// 城市覆盖的 location 上活着的 being 总数。
    pub alive_beings: u32,
    /// 现实参照城市名；没有参照时为 `null`。
    pub reference_name: Option<String>,
    /// 现实参照城市的 ISO 3166-1 alpha-2 国家/地区码；没有参照时为 `null`。
    pub reference_country_code: Option<String>,
    /// 现实参照城市中心纬度，单位百万分之一度；没有参照时为 `null`。
    pub reference_latitude_micro_deg: Option<i32>,
    /// 现实参照城市中心经度，单位百万分之一度；没有参照时为 `null`。
    pub reference_longitude_micro_deg: Option<i32>,
}

/// 一个 region 在地图上的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RegionRow {
    /// region 的 base32 id。
    pub id: String,
    /// region 名，来自状态本身（不派生、不翻译）。
    pub name: String,
    /// 气候代码，`u8`，含义由生成器决定；读模型只回显，不解释。
    pub climate_code: u8,
    /// 这片 region 一 tick 能提供的食物总量，单位克。
    pub food_capacity_g: i64,
    /// 地图列坐标。
    pub x: u16,
    /// 地图行坐标。
    pub y: u16,
    /// 落在这一 region 里的 location 数量。
    pub location_count: u32,
    /// 落在这一 region 里的 location 上活着的 being 总数。
    pub alive_beings: u32,
}

/// 一个 location 在地图上的样子，连同它的席位与市场状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LocationRow {
    /// location 的 base32 id。
    pub id: String,
    /// 所属 region 的 base32 id。
    pub region: String,
    /// 所属 region 的名字；状态里查不到该 region 时是空串。
    pub region_name: String,
    /// location 名；状态里没有这个名字时是空串。
    pub name: String,
    /// 当前食物库存，单位克。
    pub food_stock_g: i64,
    /// 食物容量，单位克。
    pub food_capacity_g: i64,
    /// 每 tick 再生量，单位克。
    pub regen_per_tick_g: i64,
    /// 住在这个 location 上活着的 being 数量。
    pub alive_beings: u32,
    /// 按 [`capacity_for`] 由食物容量算出的常住席位。
    pub seats: u32,
    /// 这个 location 上有没有市场（有账本即算有，与是否挂牌无关）。
    pub has_market: bool,
    /// 市场挂牌的 tick，十进制字符串；账本先于挂牌时为 `null`。
    pub chartered_at: Option<String>,
    /// 所属城市的 base32 id；没有城市时是 `null`（不是空串）。
    pub city: Option<String>,
    /// 所属城市的名字；没有城市时是 `null`。
    pub city_name: Option<String>,
}

/// 两个 region 之间最近的人口流动。
///
/// 这一个读数是「世界在动」的唯一画面证据：地图上的箭头画的就是它。只统计窗口
/// （FLOW_WINDOW_TICKS）内的移动，且只统计**跨区**的移动——同一个区里换条街
/// 在区域级地图上没有意义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RegionFlowRow {
    /// 出发 region 的 base32 id。
    pub from_region: String,
    /// 到达 region 的 base32 id。
    pub to_region: String,
    /// 窗口内从这个区走到那个区的人数（同一人走两次算两次）。
    pub count: u32,
}

/// 地理层的完整视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GeographyView {
    /// 全部 region，按 id 升序。
    pub regions: Vec<RegionRow>,
    /// 全部 location，按 id 升序。
    pub locations: Vec<LocationRow>,
    /// 全部城市，按 id 升序。
    pub cities: Vec<CityRow>,
    /// 地图列数，等于 `max(region.x) + 1`；没有 region 时为 `0`。
    pub grid_columns: u16,
    /// 地图行数，等于 `max(region.y) + 1`；没有 region 时为 `0`。
    pub grid_rows: u16,
    /// 全部 region 的食物容量之和，单位克。
    pub total_food_capacity_g: i64,
    /// 全部 location 的食物库存之和，单位克。
    pub total_food_stock_g: i64,
    /// 最近 FLOW_WINDOW_TICKS tick 内跨 region 的人口流动，按人数降序，最多
    /// MAX_FLOWS 条。
    pub flows: Vec<RegionFlowRow>,
}

/// 一条流动要在多少 tick 之内才算「正在发生」。
///
/// 窗口比一「天」（十二 tick）长一点，是因为迁徙本身是每 pass 才动一次，太短的
/// 窗口会让一个安静的世界看起来完全静止。
pub const FLOW_WINDOW_TICKS: u64 = 30;

/// 地图上最多画多少条流动线。
///
/// 世界可能有几十个 region，线一多就糊成一团；宁可只画最热的十二条，也不画一张
/// 看不出方向的蛛网。
pub const MAX_FLOWS: usize = 12;

/// 构造地理层视图。
pub(super) fn build(state: &WorldState) -> GeographyView {
    let alive_by_location = alive_beings_by_location(state);
    let (location_counts, alive_by_region) = per_region_totals(state, &alive_by_location);
    let city_by_location = city_by_location(state);

    let mut regions = Vec::with_capacity(state.physical.regions.len());
    let mut grid_columns: u16 = 0;
    let mut grid_rows: u16 = 0;
    let mut total_food_capacity_g: i64 = 0;
    for region in state.physical.regions.values() {
        // `x`/`y` 是 `u16`：加到 `u16::MAX` 就饱和，宁可画一条 65535 列的网格，也不回绕成 0。
        grid_columns = grid_columns.max(region.x.saturating_add(1));
        grid_rows = grid_rows.max(region.y.saturating_add(1));
        total_food_capacity_g = total_food_capacity_g.saturating_add(region.food_capacity.get());
        regions.push(RegionRow {
            id: region.id.to_base32(),
            name: region.name.clone(),
            climate_code: region.climate_code,
            food_capacity_g: region.food_capacity.get(),
            x: region.x,
            y: region.y,
            location_count: location_counts.get(&region.id).copied().unwrap_or(0),
            alive_beings: alive_by_region.get(&region.id).copied().unwrap_or(0),
        });
    }

    let mut locations = Vec::with_capacity(state.physical.locations.len());
    let mut total_food_stock_g: i64 = 0;
    for location in state.physical.locations.values() {
        total_food_stock_g = total_food_stock_g.saturating_add(location.food_stock.get());
        let market = state.economy.markets.get(&location.id);
        let city = city_by_location.get(&location.id);
        locations.push(LocationRow {
            id: location.id.to_base32(),
            region: location.region.to_base32(),
            region_name: display_name(state, location.region).unwrap_or_default(),
            name: display_name(state, location.id).unwrap_or_default(),
            food_stock_g: location.food_stock.get(),
            food_capacity_g: location.food_capacity.get(),
            regen_per_tick_g: location.regen_per_tick.get(),
            alive_beings: alive_by_location.get(&location.id).copied().unwrap_or(0),
            seats: capacity_for(location.food_capacity),
            has_market: market.is_some(),
            chartered_at: market
                .and_then(|market| market.chartered_at)
                .map(|tick| tick.get().to_string()),
            city: city.map(|(id, _)| id.to_base32()),
            city_name: city.map(|(_, name)| name.clone()),
        });
    }

    let mut cities = Vec::with_capacity(state.physical.cities.len());
    for city in state.physical.cities.values() {
        let mut alive_beings = 0u32;
        for location in &city.locations {
            alive_beings =
                alive_beings.saturating_add(alive_by_location.get(location).copied().unwrap_or(0));
        }
        cities.push(CityRow {
            id: city.id.to_base32(),
            region: city.region.to_base32(),
            region_name: display_name(state, city.region).unwrap_or_default(),
            name: city.name.clone(),
            founded_tick: city.founded_tick.get().to_string(),
            location_count: u32::try_from(city.locations.len()).unwrap_or(u32::MAX),
            alive_beings,
            reference_name: city
                .reference
                .as_ref()
                .map(|reference| reference.name.clone()),
            reference_country_code: city
                .reference
                .as_ref()
                .map(|reference| reference.country_code.clone()),
            reference_latitude_micro_deg: city
                .reference
                .as_ref()
                .map(|reference| reference.latitude_micro_deg),
            reference_longitude_micro_deg: city
                .reference
                .as_ref()
                .map(|reference| reference.longitude_micro_deg),
        });
    }

    GeographyView {
        regions,
        locations,
        cities,
        grid_columns,
        grid_rows,
        total_food_capacity_g,
        total_food_stock_g,
        flows: recent_flows(state),
    }
}

/// 地点 → (城市 id, 城市名)。状态里的 `locations` 是权威成员表，不允许一个地点
/// 出现在两个城市里；如果损坏状态真的这样写了，后遍历到的城市覆盖前一个，投影
/// 仍只给一个确定答案。
fn city_by_location(state: &WorldState) -> BTreeMap<EntityId, (EntityId, String)> {
    let mut out = BTreeMap::new();
    for city in state.physical.cities.values() {
        for location in &city.locations {
            out.insert(*location, (city.id, city.name.clone()));
        }
    }
    out
}

/// 最近 FLOW_WINDOW_TICKS tick 内跨 region 的人口流动，按人数降序。
///
/// 两个来源会写位置：逐人的觅食与社交由 movement_system 落到一个地点，跨区迁徙由
/// 自然层落到一个 region。前者发 society.beings_moved（一次 tick 一条事件，里面是
/// 「谁从哪个 location 走到哪个 location」，JOB-0093 起逐个记名），后者发
/// nature.population.migration（两端本来就是 region）。这里两种都读，地点那一端用
/// physical.locations 折回 region，同区移动直接丢掉。逐人记名让同一份事件也能回答
/// 「某人这一路走了哪些地方」，但这里只关心地区级的流量，所以按 region 对累加。
///
/// 活日志是有限的（旧的会被搬进归档），所以这里只能看到「还留在活日志里」的那一段；
/// 读不到流动时地图就是没有箭头，不会报错，也不会假装世界静止。
fn recent_flows(state: &WorldState) -> Vec<RegionFlowRow> {
    let now = state.meta.tick.get();
    let floor = now.saturating_sub(FLOW_WINDOW_TICKS);
    let mut counts: BTreeMap<(EntityId, EntityId), u32> = BTreeMap::new();
    for event in &state.narrative.events {
        if event.tick().get() < floor {
            continue;
        }
        if event.kind().as_str() == EVENT_KIND_MOVES {
            let Some(steps) = read_movement_payload(event.payload()) else {
                continue;
            };
            for step in steps {
                let Some(from) = region_of_location(state, step.from) else {
                    continue;
                };
                let Some(to) = region_of_location(state, step.to) else {
                    continue;
                };
                if from == to {
                    continue;
                }
                let count = counts.entry((from, to)).or_insert(0);
                *count = count.saturating_add(1);
            }
        } else if event.kind().as_str() == EVENT_KIND_MIGRATION {
            let Some(record) = race::read_migration_payload(event.payload()) else {
                continue;
            };
            if record.from == record.to {
                continue;
            }
            let count = counts.entry((record.from, record.to)).or_insert(0);
            *count = count.saturating_add(record.count);
        }
    }
    let mut rows: Vec<((EntityId, EntityId), u32)> =
        counts.into_iter().filter(|(_, count)| *count > 0).collect();
    // 人数多的在前；打平时按 id 升序，这样同一个世界每次生成的顺序都一样。
    rows.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    rows.truncate(MAX_FLOWS);
    rows.into_iter()
        .map(|((from, to), count)| RegionFlowRow {
            from_region: from.to_base32(),
            to_region: to.to_base32(),
            count,
        })
        .collect()
}

/// 一个 location 落在哪个 region；地点不存在时是 None。
fn region_of_location(state: &WorldState, location: EntityId) -> Option<EntityId> {
    state
        .physical
        .locations
        .get(&location)
        .map(|place| place.region)
}

/// 每个 location 上活着的 being 数，一次遍历算完。
///
/// 逐个 location 调 `population_at` 会是 location×being 的两重循环；这里只扫一遍 being，
/// 顺便把「住在不存在的 location 上」的记录一起统计——位置不存在时它不属于任何 region，
/// 但 `LocationRow` 只输出存在的 location，所以这些多出来的键不会被读到。
fn alive_beings_by_location(state: &WorldState) -> BTreeMap<EntityId, u32> {
    let mut counts: BTreeMap<EntityId, u32> = BTreeMap::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        let count = counts.entry(being.location).or_insert(0);
        *count = count.saturating_add(1);
    }
    counts
}

/// 每个 region 的 location 数与活人数。
fn per_region_totals(
    state: &WorldState,
    alive_by_location: &BTreeMap<EntityId, u32>,
) -> (BTreeMap<EntityId, u32>, BTreeMap<EntityId, u32>) {
    let mut locations: BTreeMap<EntityId, u32> = BTreeMap::new();
    let mut beings: BTreeMap<EntityId, u32> = BTreeMap::new();
    for location in state.physical.locations.values() {
        let count = locations.entry(location.region).or_insert(0);
        *count = count.saturating_add(1);
        let alive = alive_by_location.get(&location.id).copied().unwrap_or(0);
        let sum = beings.entry(location.region).or_insert(0);
        *sum = sum.saturating_add(alive);
    }
    (locations, beings)
}
