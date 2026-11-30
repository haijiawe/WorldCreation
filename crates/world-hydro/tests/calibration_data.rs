//! 从真实数据集回读 Alptal 校准，证明常数不是手抄的。
//!
//! 数据：`tests/data/alptal_annual.csv`（1978–2025，48 个完整水文年）
//! 与 `tests/data/studibach_event_a.json`（事件 A）。
//! 原始来源、派生方法与边界见 `tests/data/README.md` 与 `../CALIBRATION.md`。
//!
//! 本测试只补“数据到常数”的可追溯性，不改任何生产数值。

use std::fs;
use std::path::PathBuf;

use world_hydro::calibration::ALPTAL_RUNOFF_PPM;

const DATA_DIR: &str = "tests/data";

#[derive(Debug, Clone, Copy)]
struct AnnualRecord {
    year: i32,
    rain_mm: f64,
    runoff_mm: f64,
    days: u32,
    runoff_coeff: f64,
    area_km2: f64,
}

fn data_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(DATA_DIR)
        .join(name)
}

fn load_annual() -> Vec<AnnualRecord> {
    let text = fs::read_to_string(data_path("alptal_annual.csv")).expect("读得到 Alptal 年度数据");
    let mut lines = text.lines();
    let header = lines.next().expect("CSV 有表头");
    assert_eq!(
        header,
        "year,rain_mm,runoff_mm,days,runoff_coeff,area_km2,source"
    );
    lines
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let fields: Vec<&str> = line.split(',').collect();
            assert_eq!(fields.len(), 7, "数据行列数应为 7：{line}");
            AnnualRecord {
                year: fields[0].parse().expect("year"),
                rain_mm: fields[1].parse().expect("rain_mm"),
                runoff_mm: fields[2].parse().expect("runoff_mm"),
                days: fields[3].parse().expect("days"),
                runoff_coeff: fields[4].parse().expect("runoff_coeff"),
                area_km2: fields[5].parse().expect("area_km2"),
            }
        })
        .collect()
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n.is_multiple_of(2) {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    } else {
        sorted[n / 2]
    }
}

/// Python `statistics.quantiles(..., n=10)` 的 exclusive 插值，用来对照设计包的结果。
fn quantile_exclusive(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    let index = ((n as f64 + 1.0) * p - 1.0).clamp(0.0, (n - 1) as f64);
    let low = index.floor() as usize;
    let high = index.ceil() as usize;
    let fraction = index - low as f64;
    sorted[low] * (1.0 - fraction) + sorted[high] * fraction
}

#[test]
fn annual_dataset_is_complete_and_from_the_reference_catchment() {
    let records = load_annual();
    assert_eq!(records.len(), 48, "应有 48 个完整水文年");
    assert_eq!(records.first().expect("非空").year, 1978);
    assert_eq!(records.last().expect("非空").year, 2025);

    for record in &records {
        assert!(
            record.days >= 300,
            "{} 年只有 {} 天，不应进入校准",
            record.year,
            record.days
        );
        assert!(
            (0.0..1.2).contains(&record.runoff_coeff),
            "{} 年的产流系数越界：{}",
            record.year,
            record.runoff_coeff
        );
        assert!(
            (record.area_km2 - 0.73).abs() < 1e-9,
            "{} 年的流域面积不是 0.73 km²：{}",
            record.year,
            record.area_km2
        );
        let computed = record.runoff_mm / record.rain_mm;
        assert!(
            (computed - record.runoff_coeff).abs() < 1e-3,
            "{} 年的系数与 runoff/rain 不一致：{} vs {}",
            record.year,
            record.runoff_coeff,
            computed
        );
    }

    let mean_rain = records.iter().map(|record| record.rain_mm).sum::<f64>() / records.len() as f64;
    assert!(
        (2_000.0..2_800.0).contains(&mean_rain),
        "Alptal 年降水应落在 2,000–2,800 mm，实测 {mean_rain}"
    );
}

#[test]
fn the_calibrated_constant_is_the_median_of_the_real_years() {
    let records = load_annual();
    let mut coefficients: Vec<f64> = records.iter().map(|record| record.runoff_coeff).collect();
    coefficients.sort_by(|left, right| left.partial_cmp(right).expect("系数都是有限数"));

    let median = median(&coefficients);
    let expected = ALPTAL_RUNOFF_PPM as f64 / 1_000_000.0;
    assert!(
        (median - expected).abs() < 0.001,
        "数据中位数 {median} 与常数 {expected} 不一致"
    );

    let mean = coefficients.iter().sum::<f64>() / coefficients.len() as f64;
    assert!(
        (mean - 0.7316).abs() < 0.001,
        "数据均值应约 0.7316，实测 {mean}"
    );

    let p10 = quantile_exclusive(&coefficients, 0.10);
    let p90 = quantile_exclusive(&coefficients, 0.90);
    assert!((p10 - 0.6432).abs() < 0.001, "P10 应约 0.6432，实测 {p10}");
    assert!((p90 - 0.8148).abs() < 0.001, "P90 应约 0.8148，实测 {p90}");
}

#[test]
fn event_a_is_within_the_annual_band() {
    let text =
        fs::read_to_string(data_path("studibach_event_a.json")).expect("读得到 Studibach 事件 A");
    let event: serde_json::Value = serde_json::from_str(&text).expect("事件 A 是合法 JSON");

    assert_eq!(event["event"].as_str(), Some("A"));
    let rain = event["rain_mm"].as_f64().expect("rain_mm");
    let runoff = event["direct_runoff_mm"]
        .as_f64()
        .expect("direct_runoff_mm");
    let coefficient = event["runoff_coeff"].as_f64().expect("runoff_coeff");
    assert!(
        (rain - 7.8).abs() < 0.05,
        "事件 A 降雨应约 7.8 mm，实测 {rain}"
    );
    assert!(
        (runoff - 5.89).abs() < 0.01,
        "事件 A 直接径流应约 5.89 mm，实测 {runoff}"
    );
    assert!(
        (coefficient - 0.7551).abs() < 0.001,
        "事件 A 系数应约 0.7551，实测 {coefficient}"
    );

    let records = load_annual();
    let mut coefficients: Vec<f64> = records.iter().map(|record| record.runoff_coeff).collect();
    coefficients.sort_by(|left, right| left.partial_cmp(right).expect("系数都是有限数"));
    let median = median(&coefficients);
    let p10 = quantile_exclusive(&coefficients, 0.10);
    let p90 = quantile_exclusive(&coefficients, 0.90);
    assert!(
        (coefficient - median).abs() < 0.05,
        "事件 A 与年中位数差超过 0.05：{coefficient} vs {median}"
    );
    assert!(
        coefficient > p10 && coefficient < p90,
        "事件 A 应落在年尺度 P10–P90 之内：{coefficient} 不在 {p10}…{p90}"
    );
}
