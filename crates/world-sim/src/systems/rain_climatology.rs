//! Alptal 日雨气候表（R11c2/R11c3）：月度湿干转移、湿润日强度直方图与连旱尾风险。
//!
//! **本文件由 `jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs` 生成，不要手改。**
//! 输入是 `crates/world-sim/tests/data/alptal_daily_stats.json`，该 JSON 由
//! `jobs/r11b-rain-calibration/derive_daily_stats.py --write` 从 EnviDat
//! `10.16904/envidat.380` 的 `alptal_met.xlsx` 派生（1978–2025，48 个完整年，17,521 天）。
//!
//! 这里只有整数常量，不读文件、不依赖状态；月份索引 0 = 一月，11 = 十二月。
//! `RAIN_HISTOGRAM_MM[i]` 是“湿润日四舍五入到 i+1 mm”的天数，抽样按计数累计，
//! 因此 160 mm 桶的概率与真实数据一致，不会被“均匀分位”放大。
//! `DRY_RUN_HAZARD_PER_MILLE[i]` 是干段已经持续 `tail_start + i` 天时“当天转湿”的
//! 实测风险；前 14 天仍用月度 dry_to_wet，只有长旱尾才交给这张表。

pub(crate) const MONTH_INITIAL_WET_PER_MILLE: [u32; 12] =
    [522, 498, 538, 549, 635, 681, 639, 639, 582, 496, 483, 514];

pub(crate) const MONTH_WET_TO_WET_PER_MILLE: [u32; 12] =
    [731, 717, 739, 732, 770, 798, 765, 771, 727, 684, 712, 736];

pub(crate) const MONTH_DRY_TO_WET_PER_MILLE: [u32; 12] =
    [296, 283, 297, 338, 396, 439, 412, 413, 374, 295, 271, 284];

pub(crate) const RAIN_HISTOGRAM_MM: [u32; 160] = [
    2586, 701, 496, 482, 327, 389, 302, 300, 284, 300, 224, 267, 196, 240, 203, 220, 127, 167, 147,
    159, 120, 145, 101, 95, 96, 88, 71, 81, 48, 82, 55, 71, 44, 50, 38, 54, 30, 35, 30, 36, 37, 35,
    23, 24, 15, 21, 16, 23, 11, 15, 13, 11, 8, 12, 18, 8, 6, 5, 5, 11, 2, 7, 1, 4, 8, 7, 4, 6, 1,
    3, 4, 3, 1, 3, 2, 1, 1, 1, 1, 1, 3, 0, 2, 5, 2, 0, 1, 0, 1, 0, 0, 0, 2, 0, 0, 1, 0, 3, 0, 1, 1,
    0, 1, 0, 1, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
];

pub(crate) const DRY_RUN_HAZARD_PER_MILLE: [u32; 22] = [
    308, 222, 143, 167, 100, 333, 0, 333, 250, 333, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000,
];

pub(crate) const RAIN_HISTOGRAM_TOTAL: u32 = 9898;
pub(crate) const DRY_RUN_TAIL_START: u32 = 15;
pub(crate) const DRY_RUN_TAIL_END: u32 = 36;
