//! Taking the measurement.
//!
//! # What is timed, and how
//!
//! The recorder may not decompose a tick from the inside: `TickOutcome::stage_timings` carries
//! *operation counts* per stage, not durations (`docs/10-performance-budgets-and-transport.md`
//! §4 forbids durations on the tick path), and `System::run` is only reachable through
//! `world_sim::advance_once`. So every duration here is measured from outside, around whole
//! `advance_once` calls, and the report says exactly which driver produced it:
//!
//! * **combined** — 一个 `default_registry()`，包含全部 53 个出货系统，跑满整个
//!   tick count. This is the headline tick series, and its per-tick wall times are what the
//!   p50/p99/max and the `P99 合计 ≤ 40 ms` gate compare against. It is **not** C1: C1 asks for
//!   10,000 light plus 100 high-detail beings, and `Being` has no LOD/detail field to express
//!   that, so C1 is reported as `not_modeled` rather than approximated.
//! * **per-system** — one separate run per shipped system, each with a registry holding exactly
//!   that one system, over `--coverage-ticks` ticks from the same initial state. This is a
//!   *separate measurement*, not a decomposition: it cannot be summed back into the combined
//!   number, because a tick clones the whole `WorldState` once, runs the systems that are due,
//!   and applies their changes, and each single-system run pays that clone on its own.
//! * **per-stage** — one run per stage that has a system, holding that stage's systems
//!   together, so the budget table's per-stage target can be compared to something measured
//!   with the same driver.
//! * **kernel baseline** — an empty registry, i.e. the fixed cost of a tick with no systems
//!   (state clone plus tick/revision bookkeeping). It is the floor under every row above and
//!   exists so a reader can see how much of a per-system number is kernel overhead.
//!
//! Every series is measured with zero warmup rounds and reported with its sample count, and
//! percentiles use the nearest-rank definition (see [`percentile_nearest_rank`]), as `docs/10`
//! §5 requires for a percentile claim.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use world_domain::{SchemaVersion, Stage, SystemMetaDescriptor};
use world_sim::systems::{ALL_META, default_registry_where};
use world_sim::{SystemRegistry, advance_once, default_registry, try_state_hash};
use world_store::Codec;

use crate::cli::Options;
use crate::error::HarnessError;
use crate::world::{self, BuiltWorld, WorldFacts};

/// Stage budgets from `docs/10-performance-budgets-and-transport.md` §4 (D-BUDGET-1), in ms.
///
/// These are the frozen *targets* the report compares against; the recorder never fails a run
/// for exceeding one.
pub const STAGE_BUDGETS_MS: [(&str, f64); 8] = [
    ("ValidateInputs", 2.0),
    ("DerivePhysical", 5.0),
    ("Sense", 10.0),
    ("DecideLocal", 20.0),
    ("ApplyAcceptedProposals", 5.0),
    ("ResolveDomains", 30.0),
    ("CommitFacts", 5.0),
    ("BuildProjections", 15.0),
];

/// The `P99 合计 ≤ 40 ms` gate from `docs/10` §4, in ms.
pub const TICK_P99_BUDGET_MS: f64 = 40.0;

/// Wall-clock statistics over one series of ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimingStats {
    /// How many samples went into the statistics.
    pub samples: usize,
    /// Sum of all samples.
    pub total_ns: u128,
    /// Arithmetic mean.
    pub mean_ns: f64,
    /// Nearest-rank 50th percentile.
    pub p50_ns: u64,
    /// Nearest-rank 99th percentile.
    pub p99_ns: u64,
    /// Largest sample.
    pub max_ns: u64,
}

impl TimingStats {
    /// Builds the statistics from raw nanosecond samples (empty input yields zeros).
    #[must_use]
    pub fn from_samples(samples: &[u64]) -> Self {
        if samples.is_empty() {
            return Self {
                samples: 0,
                total_ns: 0,
                mean_ns: 0.0,
                p50_ns: 0,
                p99_ns: 0,
                max_ns: 0,
            };
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let total_ns: u128 = sorted.iter().map(|sample| u128::from(*sample)).sum();
        #[allow(clippy::cast_precision_loss)]
        let mean_ns = total_ns as f64 / sorted.len() as f64;
        Self {
            samples: sorted.len(),
            total_ns,
            mean_ns,
            p50_ns: percentile_nearest_rank(&sorted, 50),
            p99_ns: percentile_nearest_rank(&sorted, 99),
            max_ns: sorted[sorted.len() - 1],
        }
    }

    /// Total wall time in milliseconds.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn total_ms(&self) -> f64 {
        self.total_ns as f64 / 1_000_000.0
    }

    /// Mean in milliseconds.
    #[must_use]
    pub fn mean_ms(&self) -> f64 {
        self.mean_ns / 1_000_000.0
    }

    /// Median in milliseconds.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn p50_ms(&self) -> f64 {
        self.p50_ns as f64 / 1_000_000.0
    }

    /// 99th percentile in milliseconds.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn p99_ms(&self) -> f64 {
        self.p99_ns as f64 / 1_000_000.0
    }

    /// Maximum in milliseconds.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn max_ms(&self) -> f64 {
        self.max_ns as f64 / 1_000_000.0
    }

    /// Mean in microseconds.
    #[must_use]
    pub fn mean_us(&self) -> f64 {
        self.mean_ns / 1_000.0
    }

    /// 99th percentile in microseconds.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn p99_us(&self) -> f64 {
        self.p99_ns as f64 / 1_000.0
    }

    /// Maximum in microseconds.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn max_us(&self) -> f64 {
        self.max_ns as f64 / 1_000.0
    }

    /// Ticks per second implied by the total wall time.
    #[must_use]
    pub fn throughput_per_second(&self) -> f64 {
        if self.total_ns == 0 {
            0.0
        } else {
            #[allow(clippy::cast_precision_loss)]
            let seconds = self.total_ns as f64 / 1_000_000_000.0;
            #[allow(clippy::cast_precision_loss)]
            let samples = self.samples as f64;
            samples / seconds
        }
    }
}

/// Statistics over integer counts (events or mutations per tick).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CountStats {
    /// How many ticks were observed.
    pub samples: usize,
    /// Sum over all observations.
    pub total: u64,
    /// Arithmetic mean.
    pub mean: f64,
    /// Nearest-rank 99th percentile.
    pub p99: u64,
    /// Largest observation.
    pub max: u64,
}

impl CountStats {
    /// Builds the statistics from per-tick counts (empty input yields zeros).
    #[must_use]
    pub fn from_samples(samples: &[u64]) -> Self {
        if samples.is_empty() {
            return Self {
                samples: 0,
                total: 0,
                mean: 0.0,
                p99: 0,
                max: 0,
            };
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let total: u64 = sorted.iter().sum();
        #[allow(clippy::cast_precision_loss)]
        let mean = total as f64 / sorted.len() as f64;
        Self {
            samples: sorted.len(),
            total,
            mean,
            p99: percentile_nearest_rank(&sorted, 99),
            max: sorted[sorted.len() - 1],
        }
    }
}

/// Nearest-rank percentile over an ascending slice.
///
/// `rank = ceil(percentile / 100 * n)`, `index = rank - 1`: the smallest sample that is greater
/// than or equal to `percentile` percent of the data. `docs/10` §5 requires the algorithm and
/// the sample size to be stated with the number, so both travel in the report.
///
/// # Panics
///
/// Panics on an empty slice or a percentile outside `1..=100`; both are programmer errors in
/// this crate, and every caller passes a non-empty sorted slice.
#[must_use]
pub fn percentile_nearest_rank(sorted: &[u64], percentile: u8) -> u64 {
    assert!(!sorted.is_empty(), "percentile needs at least one sample");
    assert!(
        (1..=100).contains(&percentile),
        "percentile must be 1..=100"
    );
    let count = sorted.len();
    let rank = (usize::from(percentile) * count).div_ceil(100);
    let index = rank.saturating_sub(1).min(count - 1);
    sorted[index]
}

/// 出货系统的 Rust 类型名，按 `SystemId` 升序排列，以 id 为键（R78 起 53 个）。
///
/// This table is **cosmetic only**: which systems get measured comes from
/// [`world_sim::systems::ALL_META`], never from here. It exists because the `System` trait
/// deliberately exposes no name (a system is identified by its id), and a report that prints
/// nothing but numbers is unreadable. `the_name_table_covers_exactly_the_shipped_systems`
/// fails if it drifts from `ALL_META` in either direction, so it cannot silently go stale.
const SYSTEM_NAMES: [(u16, &str); 53] = [
    (1, "CalendarSystem"),
    (2, "NeedsSystem"),
    (3, "MovementSystem"),
    (4, "ResourceSystem"),
    (5, "ContactSystem"),
    (6, "NarrativeSystem"),
    (7, "AgricultureSystem"),
    (8, "ProductionSystem"),
    (9, "ConsumptionSystem"),
    (10, "MarketSystem"),
    (11, "PopulationSystem"),
    (12, "FactionSystem"),
    (13, "TechnologySystem"),
    (14, "CivilizationStageSystem"),
    (15, "CognitionSystem"),
    (16, "ChronicleSystem"),
    (17, "TradeSystem"),
    (18, "NatureWorldSystem"),
    (19, "NatureLifeSystem"),
    (20, "LawSystem"),
    (21, "InformationSystem"),
    (22, "LifeCycleSystem"),
    (23, "UnderworldSystem"),
    (24, "CultureSystem"),
    (25, "ReligionSystem"),
    (26, "CustomsSystem"),
    (27, "SportsSystem"),
    (28, "BureaucracySystem"),
    (29, "DiplomacySystem"),
    (30, "DynastySystem"),
    (31, "WarSystem"),
    (32, "MilitarySystem"),
    (33, "ExplorationSystem"),
    (34, "FrontierSystem"),
    (35, "StageSystem"),
    (36, "FateSystem"),
    (37, "IndustrySystem"),
    (38, "LandSystem"),
    (39, "ConstructionSystem"),
    (43, "ExtractionSystem"),
    (44, "OccupationSystem"),
    (45, "MaintenanceSystem"),
    (46, "AgingSystem"),
    (47, "FarmingSystem"),
    (48, "HusbandrySystem"),
    (49, "LogisticsSystem"),
    (50, "ReliefSystem"),
    (51, "HydrologySystem"),
    (52, "SeirSystem"),
    (53, "FamilySystem"),
    (54, "PolitySystem"),
    (55, "OpinionSystem"),
    (56, "SoilSystem"),
];

/// The printable name of a shipped system, or `None` when the id is not in the table.
fn system_name(id: u16) -> Option<&'static str> {
    SYSTEM_NAMES
        .iter()
        .find(|(key, _)| *key == id)
        .map(|(_, name)| *name)
}

/// One system's measured row.
#[derive(Debug, Clone)]
pub struct SystemRow {
    /// Rust type name of the system.
    pub name: &'static str,
    /// `SystemId` the kernel reports.
    pub id: u16,
    /// Pipeline stage the system runs in.
    pub stage: Stage,
    /// Scheduling cadence in ticks.
    pub cadence_ticks: u32,
    /// Tick wall-time statistics for the one-system-at-a-time run.
    pub stats: TimingStats,
    /// Events appended by this system across the run.
    pub events: u64,
    /// Mutations applied for this system across the run.
    pub mutations: u64,
}

/// One stage's measured row (all systems of that stage that this slice ships).
#[derive(Debug, Clone)]
pub struct StageRow {
    /// Pipeline stage.
    pub stage: Stage,
    /// Systems whose registries were measured together for this stage.
    pub system_names: Vec<&'static str>,
    /// Tick wall-time statistics for the stage-only run.
    pub stats: TimingStats,
    /// Operation counts the kernel reported for this stage (`TickOutcome::stage_timings`).
    pub operation_counts: u64,
    /// Events appended across the run.
    pub events: u64,
    /// Mutations applied across the run.
    pub mutations: u64,
}

/// Snapshot facts for the final state.
#[derive(Debug, Clone)]
pub struct SnapshotFacts {
    /// Bytes of the `postcard` payload.
    pub payload_bytes: u64,
    /// Bytes of the on-disk container the snapshot writer produced.
    pub container_bytes: u64,
    /// Lower-case hex of the payload hash (blake3, computed by the snapshot writer).
    pub payload_hash: String,
    /// Container format version from the snapshot header.
    pub format_version: u16,
    /// Payload schema version from the snapshot header.
    pub schema_version: u32,
    /// Codec name.
    pub codec: &'static str,
    /// Scratch path the container was written to.
    pub path: String,
    /// Whether the container was left on disk (it is deleted after verification).
    pub retained: bool,
}

/// Population facts: what the systems did to the 1,000 beings while the ticks ran.
#[derive(Debug, Clone)]
pub struct PopulationFacts {
    /// Beings at tick 0.
    pub beings: usize,
    /// Alive beings at tick 0.
    pub alive_tick_0: usize,
    /// Alive beings at the final tick.
    pub alive_final: usize,
    /// Beings that died during the run.
    pub deaths: usize,
    /// Tick at which the first being died, when any did.
    pub first_death_tick: Option<u64>,
    /// Locations the beings were placed on.
    pub locations: usize,
    /// The inflation policy, verbatim, so a reader can judge the state's validity.
    pub inflation: String,
}

/// How much of the shipping system set this run actually measured, and which of the three
/// target scenarios (`docs/10` §4, C1/C2/C3) it does **not** model.
///
/// This exists because the headline tick number is easy to misread. A 1,000-being combined run
/// 覆盖全部 48 个系统，但它不是 C1（C1 要求 10,000 轻量加 100 高细节
/// beings), the per-system rows cover one system each rather than a decomposition, and C2/C3
/// are not measurable at all in this harness. Stating that in the machine-readable output is
/// cheaper than having a reader assume otherwise.
#[derive(Debug, Clone)]
pub struct CoverageFacts {
    /// Shipped systems in `world_sim::systems::ALL_META`.
    pub systems_total: usize,
    /// Systems with a per-system row in this report.
    pub systems_measured: usize,
    /// Stages in `Stage::ALL`.
    pub stages_total: usize,
    /// Stages that have at least one shipped system, and therefore a per-stage row.
    pub stages_measured: usize,
    /// Tick count the combined run used.
    pub combined_ticks: u64,
    /// Tick count each per-system and per-stage run used.
    pub coverage_ticks: u64,
    /// `C1` (10,000 light + 100 high-detail beings): no LOD/detail model exists.
    pub c1_status: &'static str,
    /// `C2` (100,000 planets): the generator's ceiling is far below it.
    pub c2_status: &'static str,
    /// `C3` (72 h continuous run): no harness for it.
    pub c3_status: &'static str,
    /// `10-performance` §3's 1 GB snapshot target.
    pub snapshot_1gb_status: &'static str,
}

impl CoverageFacts {
    /// Reads the totals from the shipping kernel and pairs them with this run's tick counts.
    #[must_use]
    pub fn new(systems_measured: usize, stages_measured: usize, run: (u64, u64)) -> Self {
        Self {
            systems_total: ALL_META.len(),
            systems_measured,
            stages_total: Stage::COUNT,
            stages_measured,
            combined_ticks: run.0,
            coverage_ticks: run.1,
            c1_status: C1_STATUS,
            c2_status: C2_STATUS,
            c3_status: C3_STATUS,
            snapshot_1gb_status: SNAPSHOT_1GB_STATUS,
        }
    }
}

/// Why C1 has no number: `Being` carries no LOD/detail field, so "10,000 light + 100
/// high-detail" cannot be expressed as a world this kernel could build.
pub const C1_STATUS: &str = "not_modeled";
/// Why C2 has no number: the generator is capped well below 100,000 planets.
pub const C2_STATUS: &str = "blocked";
/// Why C3 has no number: no 72-hour harness exists.
pub const C3_STATUS: &str = "not_modeled";
/// Whether the 1 GB snapshot target in `docs/10` §3 has been demonstrated.
pub const SNAPSHOT_1GB_STATUS: &str = "not_measured";

/// Everything one full run measured, before the reproducibility verdict is attached.
#[derive(Debug, Clone)]
pub struct RunReport {
    /// The world that was measured.
    pub world: WorldFacts,
    /// State hash at tick 0, lower-case hex.
    pub tick0_hash: String,
    /// State hash at the final tick, lower-case hex.
    pub final_hash: String,
    /// The tick counter after the run (equal to `--ticks`).
    pub final_tick: u64,
    /// Per-tick wall time over the combined run.
    pub combined: TimingStats,
    /// Per-tick event counts over the combined run.
    pub events_per_tick: CountStats,
    /// Total events appended over the combined run.
    pub events_total: u64,
    /// Total mutations applied over the combined run.
    pub mutations_total: u64,
    /// Operation counts per stage reported by the kernel over the combined run.
    pub stage_operations: BTreeMap<Stage, u64>,
    /// Empty-registry baseline: the fixed cost of one tick.
    pub kernel_baseline: TimingStats,
    /// Per-system rows.
    pub systems: Vec<SystemRow>,
    /// Per-stage rows.
    pub stages: Vec<StageRow>,
    /// How much of the shipping set this run covered, and what it does not model.
    pub coverage: CoverageFacts,
    /// Snapshot facts for the final state.
    pub snapshot: SnapshotFacts,
    /// Population facts.
    pub population: PopulationFacts,
    /// Mean tick time of the first 100 ticks (0 when the run is shorter).
    pub first_100_mean_ms: f64,
    /// Mean tick time of the last 100 ticks (0 when the run is shorter).
    pub last_100_mean_ms: f64,
}

/// The reproducibility verdict of a `--runs N` measurement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reproducibility {
    /// How many in-process runs were compared.
    pub runs: u32,
    /// Whether every run agreed on hashes and counts.
    pub reproducible: bool,
    /// Human-readable differences; empty when reproducible.
    pub mismatches: Vec<String>,
}

/// The finished report, as rendered by [`crate::report`].
#[derive(Debug, Clone)]
pub struct Measurement {
    /// The first run's measurement.
    pub run: RunReport,
    /// The `--runs N` verdict.
    pub reproducibility: Reproducibility,
    /// Peak RSS in MiB supplied by the wrapper, echoed back verbatim.
    pub rss_peak_mib: Option<f64>,
}

/// Runs the whole measurement, `--runs` times, and compares the runs.
///
/// # Errors
///
/// Any [`HarnessError`] from building the world or driving the kernel, and
/// [`HarnessError::NotReproducible`] when two runs of the same flags disagree.
pub fn measure(options: &Options) -> Result<Measurement, HarnessError> {
    let mut runs = Vec::with_capacity(usize::try_from(options.runs).unwrap_or(1));
    for index in 0..options.runs {
        runs.push(run_once(options, index)?);
    }
    let mut iterator = runs.into_iter();
    let Some(first) = iterator.next() else {
        return Err(HarnessError::SelfCheck(
            "no run was performed; --runs must be at least 1".to_owned(),
        ));
    };
    let mut mismatches = Vec::new();
    for (index, other) in iterator.enumerate() {
        compare(
            &first,
            other,
            u32::try_from(index).unwrap_or(u32::MAX).saturating_add(2),
            &mut mismatches,
        );
    }
    let reproducibility = Reproducibility {
        runs: options.runs,
        reproducible: mismatches.is_empty(),
        mismatches: mismatches.clone(),
    };
    let measurement = Measurement {
        run: first,
        reproducibility,
        rss_peak_mib: options.rss_peak_mib,
    };
    if !measurement.reproducibility.reproducible {
        return Err(HarnessError::NotReproducible(format!(
            "--runs {} disagreed: {}",
            options.runs,
            mismatches.join("; ")
        )));
    }
    Ok(measurement)
}

/// Runs one full measurement: build, combined ticks, per-system ticks, per-stage ticks, snapshot.
///
/// # Errors
///
/// Any [`HarnessError`] from the world bridge, the kernel or the snapshot writer.
pub fn run_once(options: &Options, run_index: u32) -> Result<RunReport, HarnessError> {
    let built = world::build(options.beings, options.seed, options.archetype)?;
    let BuiltWorld { state, facts } = &built;
    let tick0_hash = hash_hex(state)?;

    let combined_registry = default_registry()
        .map_err(|error| HarnessError::Registry(format!("default registry: {error}")))?;
    let combined = run_series(state, &combined_registry, options.ticks, true)?;
    let final_hash = hash_hex(&combined.final_state)?;

    let systems = measure_systems(state, options.coverage_ticks)?;
    let stages = measure_stages(state, options.coverage_ticks, &combined.stage_operations)?;
    let kernel_baseline = measure_kernel_baseline(state, options.coverage_ticks)?;
    let snapshot = write_snapshot(&combined.final_state, run_index)?;

    // Self-check: the snapshot writer's payload hash and the projection's state hash are two
    // blake3 hashes of the same postcard bytes, so they must be equal. If they ever differ the
    // recorder is measuring something other than the state it reports.
    if snapshot.payload_hash != final_hash {
        return Err(HarnessError::SelfCheck(format!(
            "snapshot payload hash {} differs from state hash {final_hash}",
            snapshot.payload_hash
        )));
    }

    let alive_tick_0 = world::alive_beings(state);
    let alive_final = world::alive_beings(&combined.final_state);
    let population = PopulationFacts {
        beings: facts.beings,
        alive_tick_0,
        alive_final,
        deaths: alive_tick_0.saturating_sub(alive_final),
        first_death_tick: combined.first_death_tick,
        locations: facts.locations,
        inflation: world::inflation_note(facts),
    };

    let tick_samples = combined.samples_ns.as_slice();
    let first_100 = &tick_samples[..tick_samples.len().min(100)];
    let last_100 = &tick_samples[tick_samples.len().saturating_sub(100)..];
    let first_100_mean_ms = mean_ms(first_100);
    let last_100_mean_ms = mean_ms(last_100);

    let coverage = CoverageFacts::new(
        systems.len(),
        stages.len(),
        (options.ticks, options.coverage_ticks),
    );

    Ok(RunReport {
        world: facts.clone(),
        tick0_hash,
        final_hash,
        final_tick: combined.final_state.meta.tick.get(),
        combined: TimingStats::from_samples(tick_samples),
        events_per_tick: CountStats::from_samples(&combined.per_tick_events),
        events_total: combined.events,
        mutations_total: combined.mutations,
        stage_operations: combined.stage_operations,
        kernel_baseline,
        systems,
        stages,
        coverage,
        snapshot,
        population,
        first_100_mean_ms,
        last_100_mean_ms,
    })
}

fn mean_ms(samples: &[u64]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let total: u128 = samples.iter().map(|sample| u128::from(*sample)).sum();
    #[allow(clippy::cast_precision_loss)]
    {
        total as f64 / samples.len() as f64 / 1_000_000.0
    }
}

/// The raw output of driving one registry over `ticks` ticks.
struct Series {
    samples_ns: Vec<u64>,
    per_tick_events: Vec<u64>,
    events: u64,
    mutations: u64,
    stage_operations: BTreeMap<Stage, u64>,
    first_death_tick: Option<u64>,
    final_state: world_sim::WorldState,
}

fn run_series(
    initial: &world_sim::WorldState,
    registry: &SystemRegistry,
    ticks: u64,
    track_population: bool,
) -> Result<Series, HarnessError> {
    let capacity = usize::try_from(ticks).unwrap_or(0);
    let mut state = initial.clone();
    let mut samples_ns = Vec::with_capacity(capacity);
    let mut per_tick_events = Vec::with_capacity(capacity);
    let mut stage_operations: BTreeMap<Stage, u64> = BTreeMap::new();
    let mut events = 0_u64;
    let mut mutations = 0_u64;
    let mut alive = world::alive_beings(&state);
    let mut first_death_tick = None;

    for _ in 0..ticks {
        let started = Instant::now();
        let outcome = advance_once(&mut state, registry)
            .map_err(|error| HarnessError::Simulation(error.to_string()))?;
        let elapsed = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        samples_ns.push(elapsed);

        let tick_events = u64::try_from(outcome.events).unwrap_or(u64::MAX);
        let tick_mutations = u64::try_from(outcome.mutations).unwrap_or(u64::MAX);
        events = events.saturating_add(tick_events);
        mutations = mutations.saturating_add(tick_mutations);
        per_tick_events.push(tick_events);
        for (stage, count) in &outcome.stage_timings {
            let entry = stage_operations.entry(*stage).or_insert(0);
            *entry = entry.saturating_add(*count);
        }

        if track_population {
            // Outside the timed region on purpose: the count is bookkeeping for the report,
            // not part of the tick.
            let now_alive = world::alive_beings(&state);
            if now_alive < alive && first_death_tick.is_none() {
                first_death_tick = Some(outcome.tick.get());
            }
            alive = now_alive;
        }
    }

    // The event log is the authoritative count; the driver's per-tick sum must agree with it.
    let logged = u64::try_from(state.narrative.events.len()).unwrap_or(u64::MAX);
    if logged != events {
        return Err(HarnessError::SelfCheck(format!(
            "driver reported {events} appended events but the event log holds {logged}"
        )));
    }

    Ok(Series {
        samples_ns,
        per_tick_events,
        events,
        mutations,
        stage_operations,
        first_death_tick,
        final_state: state,
    })
}

fn measure_kernel_baseline(
    initial: &world_sim::WorldState,
    ticks: u64,
) -> Result<TimingStats, HarnessError> {
    let registry = SystemRegistry::new(Vec::new())
        .map_err(|error| HarnessError::Registry(error.to_string()))?;
    let series = run_series(initial, &registry, ticks, false)?;
    Ok(TimingStats::from_samples(&series.samples_ns))
}

/// One shipped system at a time, each in its own single-system registry.
///
/// The list comes from [`ALL_META`] and the instances from
/// [`default_registry_where`], so a system added to the batch shows up here without anyone
/// editing this file. The ticks come from `coverage_ticks`, which may be shorter than the
/// 与 combined 跑法的：48 次满量单系统运行，和一次合并运行不是同一个代价等级
/// combined run, and the row exists to say "this system is measured", not to reproduce the
/// headline number.
fn measure_systems(
    initial: &world_sim::WorldState,
    coverage_ticks: u64,
) -> Result<Vec<SystemRow>, HarnessError> {
    let mut rows = Vec::with_capacity(ALL_META.len());
    for meta in &ALL_META {
        let id = meta.id.get();
        let registry = default_registry_where(|candidate| candidate.id == meta.id)
            .map_err(|error| HarnessError::Registry(format!("system {id}: {error}")))?;
        let series = run_series(initial, &registry, coverage_ticks, false)?;
        rows.push(SystemRow {
            name: system_name(id).unwrap_or("unknown"),
            id,
            stage: meta.stage,
            cadence_ticks: meta.cadence.ticks(),
            stats: TimingStats::from_samples(&series.samples_ns),
            events: series.events,
            mutations: series.mutations,
        });
    }
    Ok(rows)
}

/// One run per stage that has at least one shipped system, holding that stage's systems
/// together.
///
/// Stages with no systems are **not** measured and **not** invented: `docs/10` §4 has a budget
/// for all nine stages, and a stage nobody runs in would produce a meaningless sub-microsecond
/// row. The report says so explicitly (see `coverage.stages_without_systems`).
fn measure_stages(
    initial: &world_sim::WorldState,
    coverage_ticks: u64,
    combined_operations: &BTreeMap<Stage, u64>,
) -> Result<Vec<StageRow>, HarnessError> {
    let mut by_stage: BTreeMap<Stage, Vec<&SystemMetaDescriptor>> = BTreeMap::new();
    for meta in &ALL_META {
        by_stage.entry(meta.stage).or_default().push(meta);
    }

    let mut rows = Vec::with_capacity(by_stage.len());
    for (stage, metas) in by_stage {
        let registry = default_registry_where(|candidate| candidate.stage == stage)
            .map_err(|error| HarnessError::Registry(format!("stage {stage}: {error}")))?;
        let series = run_series(initial, &registry, coverage_ticks, false)?;
        rows.push(StageRow {
            stage,
            system_names: metas
                .iter()
                .filter_map(|meta| system_name(meta.id.get()))
                .collect(),
            stats: TimingStats::from_samples(&series.samples_ns),
            operation_counts: combined_operations.get(&stage).copied().unwrap_or(0),
            events: series.events,
            mutations: series.mutations,
        });
    }
    Ok(rows)
}

/// Serialises the final state, writes it through the shipping snapshot writer, reads it back,
/// and deletes the file.
fn write_snapshot(
    state: &world_sim::WorldState,
    run_index: u32,
) -> Result<SnapshotFacts, HarnessError> {
    let payload = Codec::Postcard
        .serialize(state)
        .map_err(|error| HarnessError::Codec(error.to_string()))?;
    let directory = scratch_directory()?;
    let path = directory.join(format!(
        "perf-baseline-b{}t{}-run{run_index}-{}.wcsnap",
        state.society.beings.len(),
        state.meta.tick.get(),
        std::process::id()
    ));
    let commit = world_store::write_snapshot(
        &path,
        &payload,
        SchemaVersion::CURRENT.get(),
        Codec::Postcard,
    )
    .map_err(|error| HarnessError::Snapshot(error.to_string()))?;
    let read_back = world_store::read_snapshot(&path)
        .map_err(|error| HarnessError::Snapshot(error.to_string()))?;
    if read_back.payload() != payload.as_slice() {
        return Err(HarnessError::SelfCheck(
            "the snapshot writer's container did not read back byte for byte".to_owned(),
        ));
    }
    let payload_hash = read_back.payload_hash_hex();
    let retained = std::fs::remove_file(&path).is_err();
    let path_text = path
        .to_str()
        .map_or_else(|| path.display().to_string(), str::to_owned);

    Ok(SnapshotFacts {
        payload_bytes: u64::try_from(payload.len()).unwrap_or(u64::MAX),
        container_bytes: commit.file_len,
        payload_hash,
        format_version: commit.format_version,
        schema_version: commit.schema_version,
        codec: Codec::Postcard.name(),
        path: path_text,
        retained,
    })
}

/// The scratch directory, resolved from the crate manifest so the harness writes to the same
/// place no matter which directory it was started from.
fn scratch_directory() -> Result<PathBuf, HarnessError> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(".tmp")
        .join("perf");
    std::fs::create_dir_all(&directory).map_err(|error| {
        HarnessError::Io(format!(
            "could not create the scratch directory {}: {error}",
            directory.display()
        ))
    })?;
    Ok(std::path::absolute(&directory).unwrap_or(directory))
}

/// Lower-case hex of a state hash.
fn hash_hex(state: &world_sim::WorldState) -> Result<String, HarnessError> {
    let digest = try_state_hash(state)
        .map_err(|error| HarnessError::Codec(format!("state hash failed: {error}")))?;
    Ok(hex(&digest))
}

/// Lower-case hex of a byte slice.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// Compares two runs and records every difference that would make the measurement irreproducible.
fn compare(first: &RunReport, other: RunReport, index: u32, mismatches: &mut Vec<String>) {
    let mut check = |what: &str, expected: String, found: String| {
        if expected != found {
            mismatches.push(format!("run {index} {what}: {found} != {expected}"));
        }
    };
    check(
        "tick-0 state hash",
        first.tick0_hash.clone(),
        other.tick0_hash,
    );
    check(
        "final state hash",
        first.final_hash.clone(),
        other.final_hash,
    );
    check(
        "event total",
        first.events_total.to_string(),
        other.events_total.to_string(),
    );
    check(
        "mutation total",
        first.mutations_total.to_string(),
        other.mutations_total.to_string(),
    );
    check(
        "snapshot payload bytes",
        first.snapshot.payload_bytes.to_string(),
        other.snapshot.payload_bytes.to_string(),
    );
    check(
        "snapshot payload hash",
        first.snapshot.payload_hash.clone(),
        other.snapshot.payload_hash,
    );
    check(
        "content hash",
        first.world.content_hash.clone(),
        other.world.content_hash,
    );
    check(
        "world id",
        first.world.world_id.clone(),
        other.world.world_id,
    );
    check(
        "deaths",
        first.population.deaths.to_string(),
        other.population.deaths.to_string(),
    );
    if first.systems.len() != other.systems.len() {
        mismatches.push(format!(
            "run {index} system row count: {} != {}",
            other.systems.len(),
            first.systems.len()
        ));
        return;
    }
    for (expected, found) in first.systems.iter().zip(other.systems.iter()) {
        check(
            &format!("{} events", expected.name),
            expected.events.to_string(),
            found.events.to_string(),
        );
        check(
            &format!("{} mutations", expected.name),
            expected.mutations.to_string(),
            found.mutations.to_string(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_percentiles_are_the_documented_definition() {
        let samples = [10_u64, 20, 30, 40];
        assert_eq!(percentile_nearest_rank(&samples, 50), 20);
        assert_eq!(percentile_nearest_rank(&samples, 99), 40);
        assert_eq!(percentile_nearest_rank(&[7], 99), 7);
        let hundred: Vec<u64> = (1..=100).collect();
        assert_eq!(percentile_nearest_rank(&hundred, 99), 99);
        assert_eq!(percentile_nearest_rank(&hundred, 100), 100);
        assert_eq!(percentile_nearest_rank(&hundred, 1), 1);
    }

    #[test]
    fn timing_stats_report_total_mean_and_max() {
        let stats = TimingStats::from_samples(&[1_000_000, 3_000_000]);
        assert_eq!(stats.samples, 2);
        assert_eq!(stats.total_ns, 4_000_000);
        assert!((stats.mean_ms() - 2.0).abs() < 1e-9);
        assert!((stats.p99_ms() - 3.0).abs() < 1e-9);
        assert!((stats.max_ms() - 3.0).abs() < 1e-9);
        assert!((stats.throughput_per_second() - 500.0).abs() < 1e-6);
    }

    #[test]
    fn empty_series_are_zero_not_a_panic() {
        let stats = TimingStats::from_samples(&[]);
        assert_eq!(stats.samples, 0);
        assert_eq!(stats.total_ns, 0);
        let counts = CountStats::from_samples(&[]);
        assert_eq!(counts.total, 0);
    }

    #[test]
    fn hex_is_lower_case_and_two_digits_per_byte() {
        assert_eq!(hex(&[0x00, 0x0f, 0xff]), "000fff");
    }

    #[test]
    fn budgets_match_the_frozen_table() {
        let table: BTreeMap<&str, f64> = STAGE_BUDGETS_MS.iter().copied().collect();
        assert_eq!(table.get("Sense"), Some(&10.0));
        assert_eq!(table.get("DecideLocal"), Some(&20.0));
        assert_eq!(table.get("ResolveDomains"), Some(&30.0));
        assert_eq!(TICK_P99_BUDGET_MS, 40.0);
    }

    #[test]
    fn the_name_table_covers_exactly_the_shipped_systems() {
        assert_eq!(
            SYSTEM_NAMES.len(),
            ALL_META.len(),
            "the printable-name table and ALL_META disagree on how many systems ship"
        );
        // `ALL_META` 按 `(stage, id)` 排，本表按 id 排，所以按集合比较：真正要一致的是
        // 两张表命名的是同一批 id，而不是顺序相同。
        let mut table_ids: Vec<u16> = SYSTEM_NAMES.iter().map(|(id, _)| *id).collect();
        table_ids.sort_unstable();
        let mut meta_ids: Vec<u16> = ALL_META.iter().map(|meta| meta.id.get()).collect();
        meta_ids.sort_unstable();
        assert_eq!(
            table_ids, meta_ids,
            "the printable-name table and ALL_META do not name the same systems"
        );
        assert_eq!(
            table_ids
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            table_ids.len(),
            "a system id appears twice in SYSTEM_NAMES"
        );
        for meta in &ALL_META {
            assert!(
                system_name(meta.id.get()).is_some(),
                "system {} has no printable name",
                meta.id.get()
            );
        }
    }

    #[test]
    fn the_system_and_stage_counts_are_what_the_report_claims() {
        // 覆盖率一节把这些数字写进了报告正文；在这里钉住，意味着新加一个系统会让测试失败，
        // 而不是悄悄把报告自己的标签写错。
        assert_eq!(ALL_META.len(), 53, "出货系统数变了");

        let mut stages: BTreeMap<Stage, usize> = BTreeMap::new();
        for meta in &ALL_META {
            *stages.entry(meta.stage).or_insert(0) += 1;
        }
        assert_eq!(Stage::COUNT, 9, "stage vocabulary changed");
        assert_eq!(stages.len(), 5, "the set of stages with systems changed");
        assert_eq!(stages.get(&Stage::Sense), Some(&1));
        assert_eq!(stages.get(&Stage::DecideLocal), Some(&4));
        assert_eq!(stages.get(&Stage::DerivePhysical), Some(&2));
        assert_eq!(stages.get(&Stage::CommitFacts), Some(&6));
        assert_eq!(stages.get(&Stage::ResolveDomains), Some(&40));
        let without = Stage::COUNT - stages.len();
        assert_eq!(without, 4, "stages without systems changed");
    }

    #[test]
    fn the_entity_kind_used_for_beings_is_the_documented_one() {
        assert_eq!(world_domain::EntityKind::Being.code(), 4);
    }
}
