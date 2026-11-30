//! `S6-E3` 的分布级回放（R39）。
//!
//! 引擎的 `day_index` 不对应真实日历，17,521 天原样驱动不成立（`docs/18-d3-feasibility.md`
//! §3.1）。能做的是**分布级**比对：同一个 `rain_on(state, tick)` 纯函数入口、8 个世界种子
//! 各 6 个世界年，共 17,520 天（与 Alptal 1978–2025 的 17,521 天同量级），把 7 组统计量与
//! 实测逐项对照。
//!
//! 实测来源：`tests/data/alptal_daily_stats.json`（EnviDat `10.16904/envidat.380`，
//! `alptal_met.xlsx` 派生），以及本批从 `tests/hydro-replay/data/alptal_daily.csv` 现算的
//! 年雨标准差。口径与 `crates/world-sim/CALIBRATION.md` §1.6 一致：**湿润日 = rain > 0 mm**。
//!
//! 本测试不改模型、不改快照，只证明「默认日雨发生器在多组根种子下仍落在实测分布带内」。

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use world_domain::{EntityId, EntityKind, Tick};
use world_sim::state::WorldState;
use world_sim::systems::hydrology_system::rain_on;

const DAY_LENGTH: u64 = 24;
const DAYS_PER_YEAR: u64 = 365;
const YEARS: u64 = 6;
const DAYS_PER_SEED: u64 = DAYS_PER_YEAR * YEARS;
const SEEDS: [u64; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
const MONTH_LENGTHS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// 实测年雨量标准差（本批由 `tests/hydro-replay/data/alptal_daily.csv` 现算，48 个完整年）。
const ALPTAL_ANNUAL_STD_MM: f64 = 248.3;
/// 实测平均湿段长度（`CALIBRATION.md` §1.6）。
const ALPTAL_WET_RUN_MEAN: f64 = 3.9;

fn stats() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/alptal_daily_stats.json");
    let text = fs::read_to_string(&path).expect("读得到 Alptal 日雨统计");
    serde_json::from_str(&text).expect("日雨统计是合法 JSON")
}

fn state_with_seed(seed: u64) -> WorldState {
    let mut state = WorldState::default();
    state.physical.primary_planet =
        Some(EntityId::from_parts(EntityKind::Planet, 1).expect("行星 id"));
    state.meta.world_seed = seed;
    state.meta.clock.days_per_year = DAYS_PER_YEAR as u16;
    state
}

fn day_start(day: u64) -> Tick {
    Tick::new(day * DAY_LENGTH)
}

/// 采样一个种子的 `DAYS_PER_SEED` 天，单位毫米。
fn sample(seed: u64) -> Vec<f64> {
    let state = state_with_seed(seed);
    (1..=DAYS_PER_SEED)
        .map(|day| {
            rain_on(&state, day_start(day))
                .expect("有行星的世界必须能重算日雨")
                .get() as f64
                / 1_000.0
        })
        .collect()
}

/// 线性插值分位，与 numpy/pandas 默认口径一致。
fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let k = (sorted.len() - 1) as f64 * p;
    let lo = k.floor() as usize;
    let hi = (lo + 1).min(sorted.len() - 1);
    sorted[lo] + (sorted[hi] - sorted[lo]) * (k - lo as f64)
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

/// 提取满足 `want` 的连续段长度；段在 `days` 边界处断开，所以调用方必须按种子分段传入。
fn run_lengths(days: &[f64], want: bool) -> Vec<u32> {
    let mut runs = Vec::new();
    let mut current = 0u32;
    for value in days {
        if (*value > 0.0) == want {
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

fn month_of(day: u64) -> usize {
    let doy = (day - 1) % DAYS_PER_YEAR;
    let mut end = 0u64;
    for (index, length) in MONTH_LENGTHS.iter().enumerate() {
        end += *length;
        if doy < end {
            return index;
        }
    }
    11
}

struct Row {
    name: &'static str,
    model: f64,
    observed: f64,
    tolerance: f64,
    pass: bool,
    unit: &'static str,
}

fn row(name: &'static str, model: f64, observed: f64, tolerance: f64, unit: &'static str) -> Row {
    Row {
        name,
        model,
        observed,
        tolerance,
        pass: (model - observed).abs() <= tolerance,
        unit,
    }
}

#[test]
fn the_distribution_matches_the_alptal_record_across_seeds() {
    let stats = stats();
    let observed_month: Vec<f64> = (1..=12)
        .map(|month| {
            stats["monthly"][month.to_string()]["wet_fraction"]
                .as_f64()
                .expect("月度湿日比例")
        })
        .collect();

    let mut all_days: Vec<f64> = Vec::with_capacity((SEEDS.len() as u64 * DAYS_PER_SEED) as usize);
    let mut dry_runs: Vec<u32> = Vec::new();
    let mut wet_runs: Vec<u32> = Vec::new();
    let mut annual: Vec<f64> = Vec::new();
    let mut month_wet = [0u64; 12];
    let mut month_days = [0u64; 12];

    for seed in SEEDS {
        let days = sample(seed);
        dry_runs.extend(run_lengths(&days, false));
        wet_runs.extend(run_lengths(&days, true));
        for year in 0..YEARS {
            let start = (year * DAYS_PER_YEAR) as usize;
            let end = start + DAYS_PER_YEAR as usize;
            annual.push(days[start..end].iter().sum::<f64>());
        }
        for (index, value) in days.iter().enumerate() {
            let day = index as u64 + 1;
            let month = month_of(day);
            month_days[month] += 1;
            if *value > 0.0 {
                month_wet[month] += 1;
            }
        }
        all_days.extend(days);
    }

    let wet: Vec<f64> = all_days.iter().copied().filter(|v| *v > 0.0).collect();
    let mut wet_sorted = wet.clone();
    wet_sorted.sort_by(|a, b| a.partial_cmp(b).expect("雨量无 NaN"));
    let wet_rate = wet.len() as f64 / all_days.len() as f64;
    let wet_mean = mean(&wet);
    let wet_p50 = percentile(&wet_sorted, 0.50);
    let wet_p90 = percentile(&wet_sorted, 0.90);
    let wet_p99 = percentile(&wet_sorted, 0.99);

    let mut dry_sorted: Vec<f64> = dry_runs.iter().map(|r| f64::from(*r)).collect();
    dry_sorted.sort_by(|a, b| a.partial_cmp(b).expect("段长无 NaN"));
    let dry_mean = mean(&dry_sorted);
    let dry_p90 = percentile(&dry_sorted, 0.90);
    let dry_max = dry_sorted.last().copied().unwrap_or(0.0);
    let wet_run_mean = mean(&wet_runs.iter().map(|r| f64::from(*r)).collect::<Vec<_>>());

    let annual_mean = mean(&annual);
    let annual_std = {
        let m = annual_mean;
        (annual.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / annual.len() as f64).sqrt()
    };
    let annual_min = annual.iter().copied().fold(f64::INFINITY, f64::min);
    let annual_max = annual.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    let observed = &stats;
    let mut rows = vec![
        row(
            "湿润日比例",
            wet_rate * 1000.0,
            observed["wet_fraction"].as_f64().expect("湿日比例") * 1000.0,
            10.0,
            "‰",
        ),
        row(
            "湿润日平均雨量",
            wet_mean,
            observed["wet_day_rain_mm_mean"].as_f64().expect("湿日均"),
            0.3,
            "mm",
        ),
        row(
            "湿润日中位",
            wet_p50,
            observed["wet_day_rain_mm_median"].as_f64().expect("中位"),
            1.5,
            "mm",
        ),
        row(
            "湿润日 P90",
            wet_p90,
            observed["wet_day_rain_mm_p90"].as_f64().expect("P90"),
            4.0,
            "mm",
        ),
        row(
            "湿润日 P99",
            wet_p99,
            observed["wet_day_rain_mm_p99"].as_f64().expect("P99"),
            8.0,
            "mm",
        ),
        row(
            "干段均值",
            dry_mean,
            observed["consecutive_dry_days"]["mean"]
                .as_f64()
                .expect("干段均值"),
            0.4,
            "天",
        ),
        row(
            "干段 P90",
            dry_p90,
            observed["consecutive_dry_days"]["p90"]
                .as_f64()
                .expect("干段 P90"),
            1.5,
            "天",
        ),
        row(
            "干段最大",
            dry_max,
            observed["consecutive_dry_days"]["max"]
                .as_f64()
                .expect("干段最大"),
            4.0,
            "天",
        ),
        row("湿段均值", wet_run_mean, ALPTAL_WET_RUN_MEAN, 0.5, "天"),
        row(
            "年雨量均值",
            annual_mean,
            observed["annual_rain_mm_mean"].as_f64().expect("年均"),
            80.0,
            "mm",
        ),
        row("年雨量标准差", annual_std, ALPTAL_ANNUAL_STD_MM, 80.0, "mm"),
        row(
            "年雨量最小",
            annual_min,
            observed["annual_rain_mm_min"].as_f64().expect("年最小"),
            200.0,
            "mm",
        ),
        row(
            "年雨量最大",
            annual_max,
            observed["annual_rain_mm_max"].as_f64().expect("年最大"),
            300.0,
            "mm",
        ),
    ];
    for month in 0..12 {
        let model = month_wet[month] as f64 / month_days[month] as f64 * 1000.0;
        rows.push(row(
            "月度湿日比例",
            model,
            observed_month[month] * 1000.0,
            40.0,
            "‰",
        ));
    }

    println!("| 指标 | 引擎（8 seed × 6 年） | Alptal 1978–2025 | 容差 | 结论 |");
    println!("|---|---|---|---|---|");
    for (index, item) in rows.iter().enumerate() {
        let label = if item.name == "月度湿日比例" {
            format!("{}（{} 月）", item.name, index - 12)
        } else {
            item.name.to_string()
        };
        println!(
            "| {label} | {:.1} {} | {:.1} {} | ±{:.1} | {} |",
            item.model,
            item.unit,
            item.observed,
            item.unit,
            item.tolerance,
            if item.pass { "通过" } else { "越界" }
        );
    }
    println!(
        "样本：{} 天（{} 个种子 × {} 年），湿日 {} 天，干段 {} 段。",
        all_days.len(),
        SEEDS.len(),
        YEARS,
        wet.len(),
        dry_runs.len()
    );

    let failures: Vec<String> = rows
        .iter()
        .filter(|item| !item.pass)
        .map(|item| {
            format!(
                "{}：引擎 {:.1} {}，实测 {:.1} {}，差 {:.1} 超出 ±{:.1}",
                item.name,
                item.model,
                item.unit,
                item.observed,
                item.unit,
                item.model - item.observed,
                item.tolerance
            )
        })
        .collect();
    assert!(
        failures.is_empty(),
        "分布级回放有 {} 项越界：\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn the_same_seed_is_reproducible_and_other_seeds_differ() {
    let first = sample(3);
    let second = sample(3);
    assert_eq!(first, second, "同一种子的逐日雨量必须逐位相同");

    let other = sample(4);
    let differing = first
        .iter()
        .zip(other.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        differing * 10 >= first.len(),
        "种子 3 与 4 只有 {differing}/{} 天不同，样本没有真正换根种子",
        first.len()
    );
}
