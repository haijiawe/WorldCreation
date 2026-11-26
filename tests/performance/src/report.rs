//! Rendering the measurement: JSONL on stdout (the machine form) and a human table.
//!
//! ## The JSON line order
//!
//! stdout carries one object per line, each with a single top-level key, in exactly the order
//! listed by [`JSON_LINE_ORDER`]. A consumer that reads the report as JSONL can rely on that
//! order, so it never has to buffer the whole stream to find a section. The `budget` line is
//! absent in a debug build — debug timings are meaningless, so the harness refuses to compare
//! them against a target rather than printing a misleading verdict.
//!
//! Every float is rounded to a fixed number of decimals before it is written, so the same
//! measurement renders to the same text and a diff between two reports is readable.

use std::fmt::Write as _;

use serde_json::{Map, Value, json};
use world_domain::Stage;

use crate::cli::Format;
use crate::measure::{
    CountStats, Measurement, PopulationFacts, RunReport, STAGE_BUDGETS_MS, SnapshotFacts, StageRow,
    SystemRow, TICK_P99_BUDGET_MS, TimingStats,
};
use crate::world::WorldFacts;

/// The top-level keys of the JSONL report, in the order they are printed.
///
/// `budget` is skipped in a debug build (see [`crate::report::budget_line`]).
pub const JSON_LINE_ORDER: [&str; 12] = [
    "world",
    "state_hash",
    "tick",
    "coverage",
    "systems",
    "events",
    "snapshot",
    "memory",
    "budget",
    "population",
    "reproducibility",
    "build",
];

/// How many decimals millisecond values are rounded to.
const MS_DECIMALS: u32 = 3;
/// How many decimals microsecond values are rounded to.
const US_DECIMALS: u32 = 2;

/// Renders the measurement in the requested format.
///
/// # Errors
///
/// [`std::fmt::Error`] if writing to the buffer fails (it is a `String`, so this cannot happen
/// in practice, but the signature keeps the renderer honest about not panicking).
pub fn render(measurement: &Measurement, format: Format) -> Result<String, std::fmt::Error> {
    match format {
        Format::Json => render_json(measurement),
        Format::Human => render_human(measurement),
    }
}

/// Renders the JSONL report, one object per line, in [`JSON_LINE_ORDER`].
///
/// # Errors
///
/// [`std::fmt::Error`] from the underlying `write!` calls.
pub fn render_json(measurement: &Measurement) -> Result<String, std::fmt::Error> {
    let run = &measurement.run;
    let mut lines: Vec<(&str, Value)> = vec![
        ("world", world_line(&run.world)),
        ("state_hash", state_hash_line(run)),
        ("tick", tick_line(run)),
        ("coverage", coverage_line(run)),
        ("systems", systems_line(run)),
        ("events", events_line(run)),
        ("snapshot", snapshot_line(&run.snapshot)),
        ("memory", memory_line(measurement)),
    ];
    if let Some(budget) = budget_line(run) {
        lines.push(("budget", budget));
    }
    lines.push(("population", population_line(&run.population)));
    lines.push(("reproducibility", reproducibility_line(measurement)));
    lines.push(("build", build_line()));

    let mut text = String::new();
    for (key, value) in lines {
        let mut object = Map::new();
        object.insert(key.to_owned(), value);
        let encoded = Value::Object(object);
        writeln!(
            text,
            "{}",
            serde_json::to_string(&encoded).map_err(|_| std::fmt::Error)?
        )?;
    }
    Ok(text)
}

/// Rounds a float for stable, readable output. Non-finite values become `0.0` so the report
/// never contains JSON that is not JSON (`NaN` is not a JSON number).
fn round(value: f64, digits: u32) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    let factor = 10_f64.powi(i32::try_from(digits).unwrap_or(0));
    (value * factor).round() / factor
}

fn ms(value: f64) -> Value {
    json!(round(value, MS_DECIMALS))
}

fn us(value: f64) -> Value {
    json!(round(value, US_DECIMALS))
}

fn timing_value(stats: &TimingStats) -> Value {
    json!({
        "samples": stats.samples,
        "total_ms": ms(stats.total_ms()),
        "mean_ms": ms(stats.mean_ms()),
        "p50_ms": ms(stats.p50_ms()),
        "p99_ms": ms(stats.p99_ms()),
        "max_ms": ms(stats.max_ms()),
        "throughput_per_second": round(stats.throughput_per_second(), MS_DECIMALS),
    })
}

fn counts_value(counts: &CountStats) -> Value {
    json!({
        "samples": counts.samples,
        "total": counts.total,
        "mean": round(counts.mean, MS_DECIMALS),
        "p99": counts.p99,
        "max": counts.max,
    })
}

/// The `world` line: what was generated, and how big it ended up.
fn world_line(world: &WorldFacts) -> Value {
    json!({
        "archetype": world.archetype.as_str(),
        "seed": world.seed,
        "beings": world.beings,
        "locations": world.locations,
        "regions": world.regions,
        "species": world.species,
        "dataset_version": world.dataset_version,
        "generator_version": world.generator_version,
        "content_hash": world.content_hash,
        "world_id": world.world_id,
        "generated_beings": world.generated_beings,
        "minted_beings": world.minted_beings,
        "trimmed_beings": world.trimmed_beings,
    })
}

/// The `state_hash` line: the reproducibility anchors.
fn state_hash_line(run: &RunReport) -> Value {
    json!({
        "tick_0": run.tick0_hash,
        "final": run.final_hash,
        "final_tick": run.final_tick,
        "algorithm": "blake3(postcard(WorldState))",
    })
}

/// The `tick` line: the C1 headline number plus the kernel's fixed cost.
fn tick_line(run: &RunReport) -> Value {
    json!({
        "combined": timing_value(&run.combined),
        "kernel_baseline": timing_value(&run.kernel_baseline),
        "first_100_mean_ms": ms(run.first_100_mean_ms),
        "last_100_mean_ms": ms(run.last_100_mean_ms),
        "percentile_algorithm": "nearest-rank",
        "warmup_rounds": 0,
    })
}

/// The `coverage` line: how much of the shipping set this run measured, and what it does not
/// model at all.
///
/// Five questions a reader of the tick number would otherwise have to answer from the source:
/// did every shipped system get measured, which stages exist but were not measured, how long
/// each run was, which of C1/C2/C3 are actually modelled, and whether the 1 GB snapshot target
/// has been demonstrated. `null` is never used to mean "zero": a count is a count.
fn coverage_line(run: &RunReport) -> Value {
    let coverage = &run.coverage;
    let measured_stages = run
        .stages
        .iter()
        .map(|row| row.stage)
        .collect::<std::collections::BTreeSet<_>>();
    let stages_without_systems = Stage::ALL
        .iter()
        .copied()
        .filter(|stage| !measured_stages.contains(stage))
        .map(Stage::as_str)
        .collect::<Vec<&str>>();
    json!({
        "systems_total": coverage.systems_total,
        "systems_measured": coverage.systems_measured,
        "stages_total": coverage.stages_total,
        "stages_measured": coverage.stages_measured,
        "stages_without_systems": stages_without_systems,
        "combined_ticks": coverage.combined_ticks,
        "coverage_ticks": coverage.coverage_ticks,
        "c1_lod_10000_light_100_detail": coverage.c1_status,
        "c2_100000_planets": coverage.c2_status,
        "c3_72_hours": coverage.c3_status,
        "snapshot_1gb": coverage.snapshot_1gb_status,
        "note": "systems_measured counts per-system rows (one registry each); it is not a decomposition of the combined tick",
    })
}

/// The `systems` line: each shipping system measured on its own registry.
fn systems_line(run: &RunReport) -> Value {
    let rows = run.systems.iter().map(system_value).collect::<Vec<Value>>();
    json!({
        "note": "each row is a separate one-system-at-a-time run, not a decomposition of the combined tick",
        "percentile_algorithm": "nearest-rank",
        "warmup_rounds": 0,
        "kernel_baseline_mean_us": us(run.kernel_baseline.mean_us()),
        "rows": rows,
    })
}

fn system_value(row: &SystemRow) -> Value {
    json!({
        "name": row.name,
        "id": row.id,
        "stage": row.stage.as_str(),
        "cadence_ticks": row.cadence_ticks,
        "samples": row.stats.samples,
        "mean_us": us(row.stats.mean_us()),
        "p99_us": us(row.stats.p99_us()),
        "max_us": us(row.stats.max_us()),
        "events": row.events,
        "mutations": row.mutations,
    })
}

/// The `events` line: the append count, which the kernel also reports per tick.
fn events_line(run: &RunReport) -> Value {
    json!({
        "total": run.events_total,
        "per_tick": counts_value(&run.events_per_tick),
        "mutations_total": run.mutations_total,
        "stage_operations": run
            .stage_operations
            .iter()
            .map(|(stage, count)| (stage.as_str().to_owned(), Value::from(*count)))
            .collect::<Map<String, Value>>(),
    })
}

/// The `snapshot` line: the payload and the on-disk container the shipping writer produced.
fn snapshot_line(snapshot: &SnapshotFacts) -> Value {
    json!({
        "payload_bytes": snapshot.payload_bytes,
        "container_bytes": snapshot.container_bytes,
        "payload_hash": snapshot.payload_hash,
        "format_version": snapshot.format_version,
        "schema_version": snapshot.schema_version,
        "codec": snapshot.codec,
        "scratch_path": snapshot.path,
        "retained_on_disk": snapshot.retained,
        "written_by": "world_store::write_snapshot",
    })
}

/// The `memory` line. The harness cannot read its own peak working set portably, so the value
/// comes from `run-baseline.ps1`; when it is absent the report says `null`, never `0`.
fn memory_line(measurement: &Measurement) -> Value {
    match measurement.rss_peak_mib {
        Some(mib) => json!({
            "rss_peak_mib": round(mib, MS_DECIMALS),
            "source": "run-baseline.ps1 (Get-Process working set, 200 ms sampling)",
        }),
        None => json!({
            "rss_peak_mib": Value::Null,
            "source": "not supplied; run tests/performance/run-baseline.ps1 to measure peak RSS",
        }),
    }
}

/// The `budget` line, or `None` in a debug build.
///
/// The comparison is against the frozen table in `docs/10-performance-budgets-and-transport.md`
/// §4. A stage this slice does not ship is reported with `measured: false` and a null p99
/// rather than being silently dropped or invented.
fn budget_line(run: &RunReport) -> Option<Value> {
    if cfg!(debug_assertions) {
        return None;
    }
    let rows = STAGE_BUDGETS_MS
        .iter()
        .map(|(name, budget_ms)| {
            let measured = run.stages.iter().find(|row| row.stage.as_str() == *name);
            stage_budget_value(name, *budget_ms, measured)
        })
        .collect::<Vec<Value>>();

    let tick_p99 = run.combined.p99_ms();
    Some(json!({
        "source": "docs/10-performance-budgets-and-transport.md §4 (D-BUDGET-1)",
        "release_build": true,
        "tick": {
            "budget_p99_ms": TICK_P99_BUDGET_MS,
            "measured_p99_ms": ms(tick_p99),
            "within_budget": tick_p99 <= TICK_P99_BUDGET_MS,
        },
        "stages": rows,
        "all_stages_within_budget": run
            .stages
            .iter()
            .all(|row| row.stats.p99_ms() <= budget_for(row.stage).unwrap_or(f64::INFINITY)),
        "note": "recorded, never enforced: being over budget exits 0",
    }))
}

fn budget_for(stage: Stage) -> Option<f64> {
    STAGE_BUDGETS_MS
        .iter()
        .find(|(name, _)| *name == stage.as_str())
        .map(|(_, budget)| *budget)
}

fn stage_budget_value(name: &str, budget_ms: f64, measured: Option<&StageRow>) -> Value {
    match measured {
        Some(row) => json!({
            "stage": name,
            "budget_ms": budget_ms,
            "measured_p99_ms": ms(row.stats.p99_ms()),
            "measured_mean_ms": ms(row.stats.mean_ms()),
            "within_budget": row.stats.p99_ms() <= budget_ms,
            "measured": true,
            "systems": row.system_names,
            "operation_counts": row.operation_counts,
        }),
        None => json!({
            "stage": name,
            "budget_ms": budget_ms,
            "measured_p99_ms": Value::Null,
            "measured_mean_ms": Value::Null,
            "within_budget": Value::Null,
            "measured": false,
            "systems": Vec::<&str>::new(),
            "operation_counts": 0,
            "reason": "no system of this batch runs in this stage",
        }),
    }
}

/// The `population` line: what the shipping systems did to the population, and how it was built.
fn population_line(population: &PopulationFacts) -> Value {
    json!({
        "beings": population.beings,
        "alive_tick_0": population.alive_tick_0,
        "alive_final": population.alive_final,
        "deaths": population.deaths,
        "first_death_tick": population.first_death_tick,
        "locations": population.locations,
        "inflation": population.inflation,
    })
}

/// The `reproducibility` line.
fn reproducibility_line(measurement: &Measurement) -> Value {
    let verdict = &measurement.reproducibility;
    json!({
        "runs": verdict.runs,
        "reproducible": verdict.reproducible,
        "mismatches": verdict.mismatches,
        "compared": [
            "tick_0 state hash",
            "final state hash",
            "event total",
            "mutation total",
            "per-system event and mutation counts",
            "snapshot payload bytes and hash",
            "content hash",
            "world id",
            "deaths",
        ],
    })
}

/// `build` 行：这批数字是哪个 profile 跑出来的。
///
/// **P7 要修的缺陷**：这里原先只分 debug/release 两档，于是
/// `cargo run --profile release-perf` 跑出来的 JSONL 也写 `"profile":"release"`——
/// W2 的 A/B 两组数字混在同一个标签下，事后无法分辨哪份是 fat-LTO 版。
///
/// **为什么不用构建脚本**：试过 `build.rs` 把 Cargo 给的 `PROFILE` 编进二进制，
/// 实测不行——Cargo 给构建脚本的 `PROFILE` 只有 `debug` 与 `release` 两个值，
/// 自定义 profile 落回它继承的 `release`（实测 `--profile release-perf` 下
/// `{"profile":"release"}`）。`cargo test` 下它是 `debug`，也不是 `test`。
/// 所以"从 Cargo 自动得知真实 profile 名"这条路是堵死的。
///
/// **现在的做法**：调用方显式声明（`PERF_PROFILE` 环境变量），报告如实记录。
/// 没声明时退回 debug/release 两档，与旧行为一致——所以既有调用方一个字都不用改，
/// 而 `run-ab.ps1` 这类**知道自己在跑哪个 profile 的**调用方可以给出准确标签。
///
/// 代价说清楚：这是一份"调用方自报"的标签，不是从构建系统读到的客观事实。它防的是
/// 混淆（A/B 两组写同一个标签），不防撒谎。要客观事实就得读 `target/<profile>/`
/// 路径，那需要运行期知道自己的可执行文件路径，比这个缺陷值得的复杂度高。
fn build_line() -> Value {
    let declared = std::env::var("PERF_PROFILE").ok();
    json!({
        "debug_assertions": cfg!(debug_assertions),
        "profile": profile_label(declared.as_deref()),
        "real_numbers": !cfg!(debug_assertions),
    })
}

/// 把"调用方声明的 profile 名"折成报告里的标签。
///
/// 抽成独立函数是为了可测：环境变量是进程级的，测试里改它有 `unsafe` 与并发两种
/// 麻烦，而这条逻辑本身只是"声明了就照写、没声明就退回两档"，不需要真的碰环境。
fn profile_label(declared: Option<&str>) -> String {
    match declared {
        Some(name) if !name.trim().is_empty() => name.to_string(),
        _ => {
            if cfg!(debug_assertions) {
                "debug".to_string()
            } else {
                "release".to_string()
            }
        }
    }
}

/// Renders the human-readable report.
///
/// # Errors
///
/// [`std::fmt::Error`] from the underlying `writeln!` calls.
pub fn render_human(measurement: &Measurement) -> Result<String, std::fmt::Error> {
    let run = &measurement.run;
    let mut text = String::new();

    writeln!(
        text,
        "perf-baseline — C1 baseline ({})",
        if cfg!(debug_assertions) {
            "debug build: timings are not real numbers"
        } else {
            "release build"
        }
    )?;
    writeln!(
        text,
        "world: archetype={} seed={} beings={} locations={} regions={} species={}",
        run.world.archetype.as_str(),
        run.world.seed,
        run.world.beings,
        run.world.locations,
        run.world.regions,
        run.world.species
    )?;
    writeln!(
        text,
        "versions: generator={} dataset={} content_hash={}",
        run.world.generator_version, run.world.dataset_version, run.world.content_hash
    )?;
    writeln!(text, "state_hash tick 0: {}", run.tick0_hash)?;
    writeln!(text, "state_hash final : {}", run.final_hash)?;
    writeln!(text)?;

    writeln!(
        text,
        "tick ({} samples, nearest-rank percentiles, no warmup)",
        run.combined.samples
    )?;
    writeln!(
        text,
        "  total {:>10.3} ms   mean {:>8.3}   p50 {:>8.3}   p99 {:>8.3}   max {:>8.3}   {:.1} tick/s",
        run.combined.total_ms(),
        run.combined.mean_ms(),
        run.combined.p50_ms(),
        run.combined.p99_ms(),
        run.combined.max_ms(),
        run.combined.throughput_per_second()
    )?;
    writeln!(
        text,
        "  kernel baseline (empty registry): mean {:.3} ms, p99 {:.3} ms",
        run.kernel_baseline.mean_ms(),
        run.kernel_baseline.p99_ms()
    )?;
    writeln!(
        text,
        "  first 100 ticks mean {:.3} ms, last 100 ticks mean {:.3} ms",
        run.first_100_mean_ms, run.last_100_mean_ms
    )?;
    writeln!(text)?;

    writeln!(
        text,
        "systems — one system per registry, same {} ticks from the same initial state",
        run.combined.samples
    )?;
    writeln!(
        text,
        "  {:<18} {:>3} {:<16} {:>7} {:>12} {:>12} {:>12}",
        "system", "id", "stage", "cadence", "mean us", "p99 us", "events"
    )?;
    for row in &run.systems {
        writeln!(
            text,
            "  {:<18} {:>3} {:<16} {:>7} {:>12.2} {:>12.2} {:>12}",
            row.name,
            row.id,
            row.stage.as_str(),
            row.cadence_ticks,
            row.stats.mean_us(),
            row.stats.p99_us(),
            row.events
        )?;
    }
    writeln!(text)?;

    writeln!(
        text,
        "events: {} appended, per tick mean {:.2} p99 {} max {}; mutations {}",
        run.events_total,
        run.events_per_tick.mean,
        run.events_per_tick.p99,
        run.events_per_tick.max,
        run.mutations_total
    )?;
    writeln!(
        text,
        "snapshot: payload {} bytes, container {} bytes, hash {} (format v{}, schema v{}, {})",
        run.snapshot.payload_bytes,
        run.snapshot.container_bytes,
        run.snapshot.payload_hash,
        run.snapshot.format_version,
        run.snapshot.schema_version,
        run.snapshot.codec
    )?;
    match measurement.rss_peak_mib {
        Some(mib) => writeln!(
            text,
            "memory: peak RSS {mib:.3} MiB (sampled by the wrapper)"
        )?,
        None => writeln!(
            text,
            "memory: peak RSS not measured (run tests/performance/run-baseline.ps1)"
        )?,
    }
    writeln!(
        text,
        "population: {} alive at tick 0, {} alive at tick {}, {} deaths",
        run.population.alive_tick_0,
        run.population.alive_final,
        run.final_tick,
        run.population.deaths
    )?;
    writeln!(text)?;

    if let Some(budget) = budget_line(run) {
        writeln!(text, "budget (docs/10 §4) — reported, never enforced")?;
        writeln!(
            text,
            "  tick p99: {:.3} ms measured vs {:.1} ms budget",
            run.combined.p99_ms(),
            TICK_P99_BUDGET_MS
        )?;
        writeln!(
            text,
            "  {:<24} {:>10} {:>12} {:>10}",
            "stage", "budget ms", "measured p99", "verdict"
        )?;
        for (name, budget_ms) in STAGE_BUDGETS_MS {
            match run.stages.iter().find(|row| row.stage.as_str() == name) {
                Some(row) => writeln!(
                    text,
                    "  {:<24} {:>10.1} {:>12.3} {:>10}",
                    name,
                    budget_ms,
                    row.stats.p99_ms(),
                    if row.stats.p99_ms() <= budget_ms {
                        "within"
                    } else {
                        "OVER"
                    }
                )?,
                None => writeln!(
                    text,
                    "  {:<24} {:>10.1} {:>12} {:>10}",
                    name, budget_ms, "not run", "-"
                )?,
            }
        }
        let _ = budget;
    } else {
        writeln!(
            text,
            "budget: omitted — this is a debug build, so the timings are meaningless"
        )?;
    }
    writeln!(text)?;

    writeln!(
        text,
        "reproducible: {} ({} run(s){})",
        measurement.reproducibility.reproducible,
        measurement.reproducibility.runs,
        if measurement.reproducibility.mismatches.is_empty() {
            String::new()
        } else {
            format!(
                ", mismatches: {}",
                measurement.reproducibility.mismatches.join("; ")
            )
        }
    )?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_order_is_the_documented_one() {
        assert_eq!(JSON_LINE_ORDER[0], "world");
        assert_eq!(JSON_LINE_ORDER[1], "state_hash");
        assert_eq!(JSON_LINE_ORDER.last(), Some(&"build"));
        assert_eq!(JSON_LINE_ORDER.len(), 12);
    }

    #[test]
    fn rounding_keeps_json_finite() {
        assert_eq!(round(f64::NAN, 3), 0.0);
        assert_eq!(round(f64::INFINITY, 3), 0.0);
        assert_eq!(round(1.234_56, 3), 1.235);
    }

    #[test]
    fn budget_for_finds_the_frozen_values() {
        assert_eq!(budget_for(Stage::Sense), Some(10.0));
        assert_eq!(budget_for(Stage::CommitFacts), Some(5.0));
        assert_eq!(budget_for(Stage::BuildProjections), Some(15.0));
    }

    #[test]
    fn an_unshipped_stage_is_reported_as_not_measured() {
        let value = stage_budget_value("BuildProjections", 15.0, None);
        assert_eq!(value["measured"], Value::Bool(false));
        assert_eq!(value["measured_p99_ms"], Value::Null);
        assert_eq!(value["within_budget"], Value::Null);
    }

    /// P7 的判别器：`PERF_PROFILE` 被显式声明时，`build.profile` 必须如实记录它，
    /// 而不是仍然报 debug/release 两档。
    ///
    /// 这条测试有判别力：旧实现完全不读这个环境变量，所以无论怎么设它都返回
    /// `"debug"` 或 `"release"`，断言必红。
    ///
    /// 它不证明"实跑 `--profile release-perf` 会自动写对"——那做不到（见
    /// `build_line` 的文档：Cargo 给的 `PROFILE` 只有两值）。它证明的是**契约**：
    /// 调用方声明了什么，报告就写什么。
    ///
    /// 不碰环境变量：被测的是折标签这条纯函数，不是 `std::env::var`。
    #[test]
    fn the_profile_label_honours_the_declared_name() {
        assert_eq!(profile_label(Some("release-perf")), "release-perf");
        assert_eq!(profile_label(Some("release")), "release");

        // 没声明、或者声明成空白，都退回两档——与旧行为一致。
        let expected = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        assert_eq!(profile_label(None), expected);
        assert_eq!(profile_label(Some("")), expected);
        assert_eq!(profile_label(Some("   ")), expected);
    }
}
