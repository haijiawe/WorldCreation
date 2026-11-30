//! 默认日雨的湿干持续性（R11c1；R11c2 改月度转移 + 经验强度，R11c3 加长旱尾）。
//!
//! 数据：`tests/data/alptal_daily_stats.json`，由
//! `jobs/r11b-rain-calibration/derive_daily_stats.py --write` 从 EnviDat
//! `10.16904/envidat.380` 的 `alptal_met.xlsx` 派生（1978–2025，48 个完整年，17,521 天）。
//!
//! R11b 的独立抓阄能对齐「年均总量 + 湿润日频率」，但平均连旱只有约 1.5 天，
//! 真实是 3 天；平均湿段约 1.75 天，真实是 3.9 天。R11c1 用二态 Markov 链补这一层，
//! R11c2 再把强度换成经验分布、把转移换成月度表；R11c3 在干段第 15 天以后改用
//! Alptal 实测转湿风险，使 36 天长旱尾能出现。极端强度与季节的专项测试在
//! `rain_seasonality.rs`。

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use world_domain::{EntityId, EntityKind, Tick};
use world_sim::state::WorldState;
use world_sim::systems::hydrology_system::{MAX_DAILY_RAIN_UM, WEATHER_BLOCK_DAYS, rain_on};

const DAYS: u64 = 240_000;
const DAY_LENGTH: u64 = 24;

fn stats() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/alptal_daily_stats.json");
    let text = fs::read_to_string(&path).expect("读得到 Alptal 日雨统计");
    serde_json::from_str(&text).expect("日雨统计是合法 JSON")
}

fn state() -> WorldState {
    let mut state = WorldState::default();
    state.physical.primary_planet =
        Some(EntityId::from_parts(EntityKind::Planet, 1).expect("行星 id"));
    state
}

fn day_start(day: u64) -> Tick {
    Tick::new(day * DAY_LENGTH)
}

fn rain_days() -> Vec<i64> {
    let state = state();
    (1..=DAYS)
        .map(|day| {
            rain_on(&state, day_start(day))
                .expect("有行星的世界必须能重算日雨")
                .get()
        })
        .collect()
}

fn run_lengths(days: &[i64], wet: bool) -> Vec<u32> {
    let mut runs = Vec::new();
    let mut current = 0;
    for day in days {
        if (*day > 0) == wet {
            current += 1;
        } else if current > 0 {
            runs.push(current);
            current = 0;
        }
    }
    if current > 0 {
        runs.push(current);
    }
    runs
}

#[test]
fn the_block_length_covers_the_longest_dry_spell() {
    const {
        assert!(
            WEATHER_BLOCK_DAYS >= 64,
            "分块长度至少覆盖真实最大连旱 36 天"
        );
    }
}

#[test]
fn the_chain_reproduces_the_wet_dry_run_lengths() {
    let stats = stats();
    let days = rain_days();
    let wet_fraction = days.iter().filter(|day| **day > 0).count() as f64 / DAYS as f64;
    assert!(
        (wet_fraction - stats["wet_fraction"].as_f64().expect("湿日比例")).abs() < 0.01,
        "湿日比例 {wet_fraction:.4} 偏离实测超过 1 个百分点"
    );

    let dry_runs = run_lengths(&days, false);
    let wet_runs = run_lengths(&days, true);
    let mean =
        |runs: &[u32]| runs.iter().map(|run| f64::from(*run)).sum::<f64>() / runs.len() as f64;
    let mean_dry = mean(&dry_runs);
    let mean_wet = mean(&wet_runs);
    let mean_wet_mm = days
        .iter()
        .filter(|day| **day > 0)
        .map(|day| *day as f64)
        .sum::<f64>()
        / days.iter().filter(|day| **day > 0).count() as f64
        / 1_000.0;
    let observed_wet_mean = stats["wet_day_rain_mm_mean"].as_f64().expect("湿润日均");
    assert!(
        (mean_wet_mm - observed_wet_mean).abs() < 0.3,
        "湿润日均 {mean_wet_mm:.3} mm 与实测 {observed_wet_mean:.3} mm 相差超过 0.3 mm"
    );
    assert!(
        (mean_dry - 3.0).abs() < 0.3,
        "平均连旱 {mean_dry:.2} 天，实测 3.0 天"
    );
    assert!(
        (mean_wet - 3.9).abs() < 0.3,
        "平均湿段 {mean_wet:.2} 天，实测 3.9 天"
    );
    let max_dry = dry_runs.iter().copied().max().unwrap_or(0);
    assert!(
        (30..=36).contains(&max_dry),
        "240,000 天里最大连旱 {max_dry} 天，未落在 30–36 天的长旱尾"
    );

    let annual_mean =
        days.iter().map(|day| *day as f64).sum::<f64>() / (DAYS as f64 / 365.0) / 1_000.0;
    let observed = stats["annual_rain_mm_mean"].as_f64().expect("年均雨量");
    println!(
        "湿日 {wet_fraction:.4}、平均连旱 {mean_dry:.2} 天、平均湿段 {mean_wet:.2} 天、\
         最大连旱 {} 天、年雨 {annual_mean:.1} mm、湿润日均 {mean_wet_mm:.2} mm",
        dry_runs.iter().copied().max().unwrap_or(0)
    );
    assert!(
        (annual_mean / observed - 1.0).abs() < 0.02,
        "模型年均 {annual_mean:.1} mm 与实测 {observed:.1} mm 相差超过 2%"
    );

    // 上限仍要保持在实测最接近的整数桶：160 mm，而不是 R11b 的 21 mm 均匀上限。
    assert_eq!(MAX_DAILY_RAIN_UM, 160_000);
}

#[test]
fn the_same_day_is_bit_identical_and_block_edges_do_not_panic() {
    let state = state();
    let first = rain_on(&state, day_start(1)).expect("有行星");
    let second = rain_on(&state, day_start(1)).expect("有行星");
    assert_eq!(first, second, "同一天气必须逐位相同");

    for day in [
        1,
        WEATHER_BLOCK_DAYS - 1,
        WEATHER_BLOCK_DAYS,
        WEATHER_BLOCK_DAYS + 1,
        WEATHER_BLOCK_DAYS * 2,
    ] {
        let rain = rain_on(&state, day_start(day)).expect("块边界不能 panic");
        assert!(
            rain.get() >= 0 && rain.get() <= MAX_DAILY_RAIN_UM,
            "第 {day} 天雨量越界：{rain:?}"
        );
    }
}
