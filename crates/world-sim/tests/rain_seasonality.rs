//! 默认日雨的季节分布与极端尾（R11c2）。
//!
//! 数据：`tests/data/alptal_daily_stats.json`，由
//! `jobs/r11b-rain-calibration/derive_daily_stats.py --write` 从 EnviDat
//! `10.16904/envidat.380` 的 `alptal_met.xlsx` 派生（1978–2025，48 个完整年，17,521 天）。
//!
//! R11c2 的目标不是逐日回放，而是让模型同时满足三件事：
//! 1. 每个月湿润日比例贴近 Alptal（0.48–0.68）；
//! 2. 湿润日雨量有真实的极端尾（P99 59.9 mm、最大 160.4 mm）；
//! 3. 年雨、平均连旱 / 湿段仍在 R11c1 的带内。
//!
//! 36 天最大连旱仍不在本测试范围，留给后续半 Markov 批次。

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use world_domain::{EntityId, EntityKind, Tick};
use world_sim::state::WorldState;
use world_sim::systems::hydrology_system::{MAX_DAILY_RAIN_UM, rain_on};

const DAYS: u64 = 240_000;
const DAY_LENGTH: u64 = 24;
const MONTH_LENGTHS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

fn stats() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/alptal_daily_stats.json");
    let text = fs::read_to_string(&path).expect("读得到 Alptal 日雨统计");
    serde_json::from_str(&text).expect("日雨统计是合法 JSON")
}

fn state_with_year(days_per_year: u16) -> WorldState {
    let mut state = WorldState::default();
    state.physical.primary_planet =
        Some(EntityId::from_parts(EntityKind::Planet, 1).expect("行星 id"));
    // 默认世界时钟是 360 天；逐月测试把世界钉到 Alptal 的 365 天年，
    // 另有一条测试专门覆盖 360 天默认年。
    state.meta.clock.days_per_year = days_per_year;
    state
}

fn state() -> WorldState {
    state_with_year(365)
}

fn day_start(day: u64) -> Tick {
    Tick::new(day * DAY_LENGTH)
}

fn rain_days_with(state: &WorldState) -> Vec<i64> {
    (1..=DAYS)
        .map(|day| {
            rain_on(state, day_start(day))
                .expect("有行星的世界必须能重算日雨")
                .get()
        })
        .collect()
}

fn rain_days() -> Vec<i64> {
    rain_days_with(&state())
}

fn month_index_for_year(day: u64, year_days: u64) -> usize {
    let doy = (day % year_days) as usize;
    let scaled = doy * 365 / year_days as usize;
    let mut end = 0usize;
    for (index, length) in MONTH_LENGTHS.iter().enumerate() {
        end += *length as usize;
        if scaled < end {
            return index;
        }
    }
    11
}

fn month_index(day: u64) -> usize {
    month_index_for_year(day, 365)
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let mut sum = 0.0;
    let mut count = 0usize;
    for value in values {
        sum += value;
        count += 1;
    }
    if count == 0 { 0.0 } else { sum / count as f64 }
}

fn percentile(sorted: &[i64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[rank] as f64 / 1_000.0
}

#[test]
fn each_month_tracks_the_alptal_wet_fraction() {
    let stats = stats();
    let days = rain_days();
    let mut failures = Vec::new();
    for month in 0..12 {
        let month_days: Vec<i64> = days
            .iter()
            .enumerate()
            .filter(|(index, _)| month_index(*index as u64 + 1) == month)
            .map(|(_, rain)| *rain)
            .collect();
        let wet =
            month_days.iter().filter(|rain| **rain > 0).count() as f64 / month_days.len() as f64;
        let observed = stats["monthly"][(month + 1).to_string()]["wet_fraction"]
            .as_f64()
            .expect("月度湿日比例");
        println!("month {} model {wet:.4} observed {observed:.4}", month + 1);
        if (wet - observed).abs() >= 0.03 {
            failures.push(format!(
                "{} 月湿日比例 {wet:.4} 与实测 {observed:.4} 相差超过 3pp",
                month + 1
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_360_day_default_keeps_the_alptal_seasons() {
    let stats = stats();
    let state = state_with_year(360);
    let days = rain_days_with(&state);
    let mut failures = Vec::new();
    for month in 0..12 {
        let month_days: Vec<i64> = days
            .iter()
            .enumerate()
            .filter(|(index, _)| month_index_for_year(*index as u64 + 1, 360) == month)
            .map(|(_, rain)| *rain)
            .collect();
        let wet =
            month_days.iter().filter(|rain| **rain > 0).count() as f64 / month_days.len() as f64;
        let observed = stats["monthly"][(month + 1).to_string()]["wet_fraction"]
            .as_f64()
            .expect("月度湿日比例");
        println!(
            "360-day month {} model {wet:.4} observed {observed:.4}",
            month + 1
        );
        // 360 天年把公历月按比例压缩，边界与源数据不完全重合；4pp 仍能抓住
        // 「季节被压平成年均值」这种错误，又不是逐日回放。
        if (wet - observed).abs() >= 0.04 {
            failures.push(format!(
                "360 天年 {} 月湿日 {wet:.4} 与实测 {observed:.4} 相差超过 4pp",
                month + 1
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_zero_year_length_falls_back_to_365_without_panicking() {
    let zero = state_with_year(0);
    let year = state_with_year(365);
    for day in [1_u64, 400, 700] {
        let fallback = rain_on(&zero, day_start(day)).expect("零年长必须按 365 天兜底");
        let explicit = rain_on(&year, day_start(day)).expect("365 天年必须可算");
        assert_eq!(
            fallback.get(),
            explicit.get(),
            "第 {day} 天：days_per_year=0 的兜底结果必须与显式 365 天一致"
        );
        assert!(fallback.get() <= MAX_DAILY_RAIN_UM);
    }
}

#[test]
fn the_empirical_intensity_has_the_observed_tail() {
    let stats = stats();
    let days = rain_days();
    let mut wet: Vec<i64> = days.iter().copied().filter(|rain| *rain > 0).collect();
    wet.sort_unstable();

    let wet_mean = mean(wet.iter().map(|rain| *rain as f64 / 1_000.0));
    let observed_mean = stats["wet_day_rain_mm_mean"].as_f64().expect("湿润日均");
    assert!(
        (wet_mean - observed_mean).abs() < 0.3,
        "湿润日均 {wet_mean:.2} mm 与实测 {observed_mean:.2} mm 相差超过 0.3 mm"
    );

    let p99 = percentile(&wet, 0.99);
    let observed_p99 = stats["wet_day_rain_mm_p99"].as_f64().expect("P99");
    assert!(
        (p99 - observed_p99).abs() < 0.10 * observed_p99,
        "P99 {p99:.2} mm 与实测 {observed_p99:.2} mm 相差超过 10%"
    );
    assert!(
        wet.last().copied().unwrap_or(0) >= 150_000,
        "240,000 天最大日雨 {} mm 不足 150 mm，极端尾没有进来",
        wet.last().copied().unwrap_or(0) / 1_000
    );

    let annual_mean =
        days.iter().map(|rain| *rain as f64).sum::<f64>() / (DAYS as f64 / 365.0) / 1_000.0;
    let observed_annual = stats["annual_rain_mm_mean"].as_f64().expect("年均");
    println!(
        "湿润日 {} 天、日均 {wet_mean:.2} mm、P99 {p99:.2} mm、最大 {} mm、年雨 {annual_mean:.1} mm",
        wet.len(),
        wet.last().copied().unwrap_or(0) / 1_000
    );
    assert!(
        (annual_mean / observed_annual - 1.0).abs() < 0.03,
        "模型年均 {annual_mean:.1} mm 与实测 {observed_annual:.1} mm 相差超过 3%"
    );
}

#[test]
fn monthly_rain_totals_stay_close_to_the_record() {
    let stats = stats();
    let days = rain_days();
    for month in 0..12 {
        let month_days: Vec<i64> = days
            .iter()
            .enumerate()
            .filter(|(index, _)| month_index(*index as u64 + 1) == month)
            .map(|(_, rain)| *rain)
            .collect();
        let mean_mm = month_days
            .iter()
            .map(|rain| *rain as f64 / 1_000.0)
            .sum::<f64>()
            / month_days.len() as f64;
        let observed = stats["monthly"][(month + 1).to_string()]["rain_mm_mean"]
            .as_f64()
            .expect("月度雨量");
        assert!(
            (mean_mm / observed - 1.0).abs() < 0.20,
            "{} 月日均雨 {mean_mm:.2} mm 与实测 {observed:.2} mm 相差超过 20%",
            month + 1
        );
    }
}

#[test]
fn the_same_day_is_bit_identical_and_block_edges_do_not_panic() {
    let state = state();
    let first = rain_on(&state, day_start(1)).expect("有行星");
    let second = rain_on(&state, day_start(1)).expect("有行星");
    assert_eq!(first, second, "同一天气必须逐位相同");

    for day in [1, 255, 256, 257, 511, 512, 365, 366] {
        let rain = rain_on(&state, day_start(day)).expect("块边界不能 panic");
        assert!(
            rain.get() >= 0 && rain.get() <= 160_000,
            "第 {day} 天雨量越界：{rain:?}"
        );
    }
}
