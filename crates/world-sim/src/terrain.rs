//! 地形派生（R76；设计格 `S6-E1` / `S7-E1`）。
//!
//! # 这一段做什么
//!
//! 世界仍然只有 5×5 的抽象气候格：`Region.x` 是纬度带，`Region.y` 是离海距离
//!（`0` 海岸、`1` 内陆、`2` 高地）。本模块给每个气候码一套**现实参照城市的局部地形剖面**，
//! 再用 `Region.y` 选出低地/内陆/高地三档高程与坡度。
//!
//! 它是**纯函数**：同一个气候码与同一个 `y` 在任何世界、任何 tick 都得到同一个高程。
//! 高程、坡度、剖面都不进快照，`SchemaVersion` 不变。
//!
//! # 参照数据
//!
//! 15 个气候码各对应 `geo.rs` 的一个参照城市；对每个城市中心 ±0.25° 取 5×5 网格，
//! 用 OpenTopoData v1 的 `srtm90m` 采样，纬度 60° 以北的 3 个城市用 `aster30m`。
//! 每城 25 点，共 375 点；`lowland` / `inland` / `highland` 分别是这 25 点高程的
//! p10 / p50 / p90，坡度是三分位组内 3×3 中心差分坡度的中位数。
//!
//! 采样快照与逐字段复算脚本在 `jobs/r76-terrain/`。这是**城市中心附近的局部样本**，
//! 不是气候带全域统计，也不是世界坐标；不能把它当成这个世界的实测高程。
//!
//! # 为什么不是 D3
//!
//! 没有 heightmap、没有经纬度、没有道路网络、没有真实路程时间。地形只把「跨区路程」
//! 从纯曼哈顿推进到「曼哈顿 + 250 米一档的额外跳数」，最多 2 跳。`S6-E1` / `S7-E1`
//! 仍是 D2；细则见 `jobs/r76-terrain/contract.md` 与 `crates/world-sim/CALIBRATION.md` §3.8。

use crate::state::Region;

/// 剖面来源的一句话出处；不随世界快照序列化。
pub const TERRAIN_REFERENCE_NOTE: &str = "15 个气候代表城市中心 ±0.25° 的 SRTM90m/ASTER30m 局部样本（每城 25 点，p10/p50/p90），不是气候带全域统计，也不是世界坐标";

/// 高程每差多少米，运输多算一跳。
pub const TERRAIN_STEP_M: u32 = 250;

/// 地形最多额外加几跳。
pub const TERRAIN_MAX_EXTRA_HOPS: u32 = 2;

/// 一个气候档的地形剖面。
///
/// `city` 与 `dataset` 只用于报表追溯，不参与裁决；高程与坡度是整数，避免浮点漂移。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerrainProfile {
    /// 现实参照城市名。
    pub city: &'static str,
    /// 采样数据集：`srtm90m` 或 `aster30m`。
    pub dataset: &'static str,
    /// `y = 0`（海岸/低地）的高程，米。
    pub lowland_elevation_m: i32,
    /// `y = 1`（内陆）的高程，米。
    pub inland_elevation_m: i32,
    /// `y = 2`（高地）的高程，米。
    pub highland_elevation_m: i32,
    /// p90 − p10 的局部起伏，米。
    pub relief_m: i32,
    /// 低地三分位组的坡度中位数，基点（10,000 = 1.0）。
    pub lowland_slope_bp: u32,
    /// 内陆三分位组的坡度中位数，基点。
    pub inland_slope_bp: u32,
    /// 高地三分位组的坡度中位数，基点。
    pub highland_slope_bp: u32,
}

/// 15 档气候码的地形剖面，下标即 `climate_code`。
///
/// 顺序与 `geo::reference_city_for_climate` 完全一致：从热带雨林（0）到冰盖（13），
/// 最后是高原（14）。表值由 `jobs/r76-terrain/reference.json` 的 375 个采样点算出。
pub const TERRAIN_BY_CLIMATE: [TerrainProfile; 15] = [
    // 0 tropical_rainforest / 马瑙斯 / srtm90m
    TerrainProfile {
        city: "马瑙斯",
        dataset: "srtm90m",
        lowland_elevation_m: 8,
        inland_elevation_m: 32,
        highland_elevation_m: 88,
        relief_m: 80,
        lowland_slope_bp: 17,
        inland_slope_bp: 18,
        highland_slope_bp: 26,
    },
    // 1 tropical_monsoon / 孟买 / srtm90m
    TerrainProfile {
        city: "孟买",
        dataset: "srtm90m",
        lowland_elevation_m: 0,
        inland_elevation_m: 0,
        highland_elevation_m: 37,
        relief_m: 37,
        lowland_slope_bp: 2,
        inland_slope_bp: 3,
        highland_slope_bp: 7,
    },
    // 2 tropical_savanna / 达累斯萨拉姆 / srtm90m
    TerrainProfile {
        city: "达累斯萨拉姆",
        dataset: "srtm90m",
        lowland_elevation_m: 0,
        inland_elevation_m: 27,
        highland_elevation_m: 125,
        relief_m: 125,
        lowland_slope_bp: 10,
        inland_slope_bp: 25,
        highland_slope_bp: 52,
    },
    // 3 desert_hot / 利雅得 / srtm90m
    TerrainProfile {
        city: "利雅得",
        dataset: "srtm90m",
        lowland_elevation_m: 551,
        inland_elevation_m: 653,
        highland_elevation_m: 772,
        relief_m: 221,
        lowland_slope_bp: 35,
        inland_slope_bp: 78,
        highland_slope_bp: 49,
    },
    // 4 desert_cold / 乌鲁木齐 / srtm90m
    TerrainProfile {
        city: "乌鲁木齐",
        dataset: "srtm90m",
        lowland_elevation_m: 521,
        inland_elevation_m: 907,
        highland_elevation_m: 1_453,
        relief_m: 932,
        lowland_slope_bp: 137,
        inland_slope_bp: 202,
        highland_slope_bp: 257,
    },
    // 5 steppe / 乌兰巴托 / srtm90m
    TerrainProfile {
        city: "乌兰巴托",
        dataset: "srtm90m",
        lowland_elevation_m: 1_286,
        inland_elevation_m: 1_496,
        highland_elevation_m: 1_740,
        relief_m: 454,
        lowland_slope_bp: 60,
        inland_slope_bp: 136,
        highland_slope_bp: 205,
    },
    // 6 mediterranean / 巴塞罗那 / srtm90m
    TerrainProfile {
        city: "巴塞罗那",
        dataset: "srtm90m",
        lowland_elevation_m: 0,
        inland_elevation_m: 35,
        highland_elevation_m: 312,
        relief_m: 312,
        lowland_slope_bp: 13,
        inland_slope_bp: 113,
        highland_slope_bp: 96,
    },
    // 7 humid_subtropical / 宿州 / srtm90m
    TerrainProfile {
        city: "宿州",
        dataset: "srtm90m",
        lowland_elevation_m: 22,
        inland_elevation_m: 27,
        highland_elevation_m: 31,
        relief_m: 9,
        lowland_slope_bp: 2,
        inland_slope_bp: 1,
        highland_slope_bp: 4,
    },
    // 8 oceanic / 伦敦 / srtm90m
    TerrainProfile {
        city: "伦敦",
        dataset: "srtm90m",
        lowland_elevation_m: 11,
        inland_elevation_m: 65,
        highland_elevation_m: 110,
        relief_m: 99,
        lowland_slope_bp: 30,
        inland_slope_bp: 36,
        highland_slope_bp: 28,
    },
    // 9 continental_humid / 芝加哥 / srtm90m
    TerrainProfile {
        city: "芝加哥",
        dataset: "srtm90m",
        lowland_elevation_m: 175,
        inland_elevation_m: 185,
        highland_elevation_m: 203,
        relief_m: 28,
        lowland_slope_bp: 17,
        inland_slope_bp: 11,
        highland_slope_bp: 11,
    },
    // 10 continental_dry / 丹佛 / srtm90m
    TerrainProfile {
        city: "丹佛",
        dataset: "srtm90m",
        lowland_elevation_m: 1_569,
        inland_elevation_m: 1_683,
        highland_elevation_m: 1_935,
        relief_m: 366,
        lowland_slope_bp: 34,
        inland_slope_bp: 73,
        highland_slope_bp: 197,
    },
    // 11 subarctic / 雅库茨克 / aster30m（SRTM 无 60°N 以北覆盖）
    TerrainProfile {
        city: "雅库茨克",
        dataset: "aster30m",
        lowland_elevation_m: 81,
        inland_elevation_m: 120,
        highland_elevation_m: 206,
        relief_m: 125,
        lowland_slope_bp: 10,
        inland_slope_bp: 88,
        highland_slope_bp: 44,
    },
    // 12 tundra / 诺里尔斯克 / aster30m
    TerrainProfile {
        city: "诺里尔斯克",
        dataset: "aster30m",
        lowland_elevation_m: 18,
        inland_elevation_m: 161,
        highland_elevation_m: 389,
        relief_m: 371,
        lowland_slope_bp: 61,
        inland_slope_bp: 191,
        highland_slope_bp: 168,
    },
    // 13 ice_cap / 伊卢利萨特 / aster30m
    TerrainProfile {
        city: "伊卢利萨特",
        dataset: "aster30m",
        lowland_elevation_m: 0,
        inland_elevation_m: 0,
        highland_elevation_m: 236,
        relief_m: 236,
        lowland_slope_bp: 6,
        inland_slope_bp: 32,
        highland_slope_bp: 313,
    },
    // 14 highland / 拉萨 / srtm90m
    TerrainProfile {
        city: "拉萨",
        dataset: "srtm90m",
        lowland_elevation_m: 3_650,
        inland_elevation_m: 4_163,
        highland_elevation_m: 5_238,
        relief_m: 1_588,
        lowland_slope_bp: 379,
        inland_slope_bp: 103,
        highland_slope_bp: 261,
    },
];

/// 按气候码取地形剖面；未知码返回 `None`，不猜中位数。
#[must_use]
pub fn profile_for_climate(climate_code: u8) -> Option<TerrainProfile> {
    TERRAIN_BY_CLIMATE.get(usize::from(climate_code)).copied()
}

/// 离海距离档位的稳定名：`0` 海岸、`1` 内陆、`2` 高地，其它按高地。
#[must_use]
pub const fn band_name(band: u16) -> &'static str {
    match band {
        0 => "coast",
        1 => "inland",
        _ => "highland",
    }
}

/// 取某个离海档位的高程，米。
///
/// `y > 2` 不另造第四档，按高地处理；当前生成器只产 `0..=2`。
#[must_use]
pub const fn elevation_m(profile: &TerrainProfile, band: u16) -> i32 {
    match band {
        0 => profile.lowland_elevation_m,
        1 => profile.inland_elevation_m,
        _ => profile.highland_elevation_m,
    }
}

/// 取某个离海档位的坡度，基点（10,000 = 1.0）。
#[must_use]
pub const fn slope_bp(profile: &TerrainProfile, band: u16) -> u32 {
    match band {
        0 => profile.lowland_slope_bp,
        1 => profile.inland_slope_bp,
        _ => profile.highland_slope_bp,
    }
}

/// 一个区域的派生高程，米；未知气候码为 0。
#[must_use]
pub fn region_elevation_m(region: &Region) -> i32 {
    profile_for_climate(region.climate_code).map_or(0, |profile| elevation_m(&profile, region.y))
}

/// 一个区域的派生坡度，基点；未知气候码为 0。
#[must_use]
pub fn region_slope_bp(region: &Region) -> u32 {
    profile_for_climate(region.climate_code).map_or(0, |profile| slope_bp(&profile, region.y))
}

/// 两个区域之间因地形多出的跳数，0..=`TERRAIN_MAX_EXTRA_HOPS`。
///
/// 只看高程差：每 250 米多一跳，最多 2 跳。它不看方向——上坡与下坡都收同样的阻力，
/// 因为这里没有坡向、道路或载具动力学；同区域与平坦区域为 0。
#[must_use]
pub fn extra_hops(origin: &Region, destination: &Region) -> u32 {
    let Some(origin_profile) = profile_for_climate(origin.climate_code) else {
        return 0;
    };
    let Some(destination_profile) = profile_for_climate(destination.climate_code) else {
        return 0;
    };
    let difference = elevation_m(&origin_profile, origin.y)
        .abs_diff(elevation_m(&destination_profile, destination.y));
    (difference / TERRAIN_STEP_M).min(TERRAIN_MAX_EXTRA_HOPS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Region;
    use world_domain::{EntityId, EntityKind};

    fn region(climate_code: u8, band: u16) -> Region {
        Region {
            id: EntityId::from_parts(EntityKind::Region, 1).expect("region id"),
            name: "R".to_owned(),
            climate_code,
            food_capacity: world_domain::Grams::new(1_000),
            x: 0,
            y: band,
        }
    }

    #[test]
    fn every_climate_code_has_a_well_formed_profile() {
        for (code, profile) in TERRAIN_BY_CLIMATE.iter().enumerate() {
            assert!(!profile.city.is_empty(), "气候码 {code} 缺参照城市");
            assert!(
                matches!(profile.dataset, "srtm90m" | "aster30m"),
                "气候码 {code} 的数据集未知：{}",
                profile.dataset
            );
            assert!(
                profile.lowland_elevation_m <= profile.inland_elevation_m
                    && profile.inland_elevation_m <= profile.highland_elevation_m,
                "气候码 {code} 的高程不单调"
            );
            assert_eq!(
                profile.relief_m,
                profile.highland_elevation_m - profile.lowland_elevation_m,
                "气候码 {code} 的起伏与 p10/p90 不一致"
            );
            assert!(profile.lowland_slope_bp > 0, "气候码 {code} 低地坡度为 0");
        }
    }

    #[test]
    fn unknown_climate_is_not_guessed() {
        assert!(profile_for_climate(15).is_none());
        assert_eq!(region_elevation_m(&region(15, 0)), 0);
        assert_eq!(region_slope_bp(&region(15, 0)), 0);
    }

    #[test]
    fn elevation_and_slope_follow_the_inland_band() {
        let profile = profile_for_climate(14).expect("高原");
        assert_eq!(elevation_m(&profile, 0), 3_650);
        assert_eq!(elevation_m(&profile, 1), 4_163);
        assert_eq!(elevation_m(&profile, 2), 5_238);
        assert_eq!(elevation_m(&profile, 9), 5_238, "y>2 按高地");
        assert_eq!(slope_bp(&profile, 9), 261);
        assert_eq!(band_name(0), "coast");
        assert_eq!(band_name(1), "inland");
        assert_eq!(band_name(9), "highland");
    }

    #[test]
    fn extra_hops_counts_250_metre_steps_and_caps_at_two() {
        // 巴塞罗那：0 → 312 米，差 312 / 250 = 1。
        assert_eq!(extra_hops(&region(6, 0), &region(6, 2)), 1);
        // 丹佛：1,569 → 1,935 米，差 366 / 250 = 1；低地到内陆 114 米 = 0。
        assert_eq!(extra_hops(&region(10, 0), &region(10, 1)), 0);
        assert_eq!(extra_hops(&region(10, 0), &region(10, 2)), 1);
        // 马瑙斯 8 米 → 拉萨高地 5,238 米，差 5,230 / 250 = 20，封顶 2。
        assert_eq!(extra_hops(&region(0, 0), &region(14, 2)), 2);
        // 平坦的宿州：22 → 31 米，0。
        assert_eq!(extra_hops(&region(7, 0), &region(7, 2)), 0);
    }
}
