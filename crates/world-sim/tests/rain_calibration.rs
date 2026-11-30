//! 默认日雨的气候表必须能从 Alptal 日序列复算（R11b/R11c2）。
//!
//! 数据：`tests/data/alptal_daily_stats.json`，由
//! `jobs/r11b-rain-calibration/derive_daily_stats.py --write` 从 EnviDat
//! `10.16904/envidat.380` 的 `alptal_met.xlsx` 派生（1978–2025，48 个完整年，17,521 天）。
//!
//! R11c2 的模型不再用「1..=21 mm 均匀」：湿润日雨量按真实 1 mm 直方图抽样，上限是
//! 160 mm 桶；月度湿干转移由 `rain_climatology.rs` 从同一 JSON 生成。这里只钉数据与
//! 上限的一致性；分布尾部的行为测试在 `rain_seasonality.rs`，湿干持续性在
//! `rain_persistence.rs`。
//!
//! 它**不**声称日序列已经回放；36 天长旱尾在 R11c3 用 `dry_run_hazard_per_mille`
//! 建模，行为测试仍在 `rain_persistence.rs`。

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use world_sim::systems::hydrology_system::MAX_DAILY_RAIN_UM;

fn stats() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/alptal_daily_stats.json");
    let text = fs::read_to_string(&path).expect("读得到 Alptal 日雨统计");
    serde_json::from_str(&text).expect("日雨统计是合法 JSON")
}

fn number(value: &Value, key: &str) -> f64 {
    value[key].as_f64().expect("字段是数字")
}

#[test]
fn daily_stats_are_the_48_complete_alptal_years() {
    let stats = stats();
    assert_eq!(stats["n_years"].as_u64(), Some(48));
    assert_eq!(stats["years"][0].as_i64(), Some(1978));
    assert_eq!(stats["years"][1].as_i64(), Some(2025));
    assert_eq!(stats["n_days"].as_u64(), Some(17_521));

    let annual = number(&stats, "annual_rain_mm_mean");
    assert!(
        (2_200.0..2_400.0).contains(&annual),
        "48 年均降水应约 2,298 mm，实测 {annual}"
    );
    let wet_fraction = number(&stats, "wet_fraction");
    assert!(
        (0.50..0.62).contains(&wet_fraction),
        "湿润日比例应约 0.565，实测 {wet_fraction}"
    );
}

#[test]
fn the_histogram_covers_every_wet_day_and_the_original_tail() {
    let stats = stats();
    let histogram = &stats["rain_histogram_mm"];
    let counts = histogram["counts"].as_array().expect("直方图 counts");
    let total: u64 = counts.iter().map(|count| count.as_u64().unwrap_or(0)).sum();
    assert_eq!(
        total,
        stats["wet_days"].as_u64().expect("wet_days"),
        "直方图必须覆盖每一个湿润日"
    );
    assert_eq!(counts.len(), 160, "直方图应有 160 个 1 mm 桶");
    assert_eq!(histogram["max_mm"].as_u64(), Some(160), "最高桶应是 160 mm");
    assert_eq!(MAX_DAILY_RAIN_UM, 160_000, "模型上限必须与直方图最高桶一致");

    let observed_max = number(&stats, "wet_day_rain_mm_max");
    assert!(
        (159.0..=161.0).contains(&observed_max),
        "Alptal 湿润日最大应约 160.4 mm，实测 {observed_max}"
    );
    let histogram_mean = number(histogram, "mean_mm");
    assert!(
        (11.0..=11.5).contains(&histogram_mean),
        "1 mm 桶化后的湿润日均应接近 11.14 mm，实测 {histogram_mean}"
    );
}

#[test]
fn dry_tail_hazard_covers_only_the_15_to_36_day_run() {
    let stats = stats();
    let hazard = &stats["dry_run_hazard_per_mille"];
    assert_eq!(
        hazard["tail_start"].as_u64(),
        Some(15),
        "尾部风险从第 15 天开始"
    );
    assert_eq!(hazard["max_run"].as_u64(), Some(36), "真实最长连旱是 36 天");
    let per_mille = hazard["per_mille"].as_array().expect("风险表");
    assert_eq!(per_mille.len(), 22, "15–36 天共 22 个桶");
    assert!(
        per_mille.iter().all(|value| value.as_u64() <= Some(1_000)),
        "风险是千分比，不能超过 1,000‰"
    );
    assert_eq!(
        per_mille.last().and_then(|value| value.as_u64()),
        Some(1_000),
        "36 天桶必须是强制转湿，否则最大连旱会越界"
    );
}

#[test]
fn the_histogram_keeps_p99_and_max_as_data_not_a_hand_filled_cap() {
    let stats = stats();
    let histogram = &stats["rain_histogram_mm"];
    let counts = histogram["counts"].as_array().expect("直方图 counts");
    let total: u64 = counts.iter().map(|count| count.as_u64().unwrap_or(0)).sum();
    let mut cumulative = 0_u64;
    let mut p99_bucket = 0_usize;
    for (index, count) in counts.iter().enumerate() {
        cumulative += count.as_u64().unwrap_or(0);
        if cumulative >= total.saturating_mul(99) / 100 {
            p99_bucket = index + 1;
            break;
        }
    }
    let observed_p99 = number(&stats, "wet_day_rain_mm_p99");
    assert!(
        ((p99_bucket as f64) - observed_p99).abs() < 2.0,
        "直方图 P99 桶 {p99_bucket} mm 与实测 {observed_p99:.2} mm 相差超过 2 mm"
    );
    let max_bucket = counts
        .iter()
        .rposition(|count| count.as_u64().unwrap_or(0) > 0)
        .map(|index| index + 1)
        .unwrap_or(0);
    assert_eq!(max_bucket, 160, "直方图最高非空桶必须是 160 mm");
}
