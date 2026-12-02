//! The population census: one deterministic 1,000-being × 1,000-tick run over the shipped
//! registry, returned as a structure instead of printed as a line.
//!
//! This module is the *measurement*; the `census` binary is only its command-line shell and
//! `tests/population` (a standalone workspace under `tests/`) is its gate. The split exists
//! because of a forensic debt: JOB-0008's `691 alive / 18 births / 327 deaths` came from a
//! harness that was never committed, so no gate could re-run it, and several later design
//! decisions (JOB-0014's trade slice above all) were argued from numbers nobody could
//! reproduce. Anything this module measures must therefore be callable:
//!
//! ```text
//! let report = worldctl::census::run(&worldctl::census::Parameters::default())?;
//! assert_eq!(report.state_hash.len(), 64);
//! ```
//!
//! # What is measured
//!
//! * `alive`, `births`, `deaths` — the JOB-0008 §3.1 triple, with the identity
//!   `beings + births - deaths == alive` ([`Report::identity_holds`]);
//! * `alive_by_location` / `deaths_by_location` — where the survivors and the deaths were at
//!   the end of the run, which is the whole point: surplus grain and starvation in the same
//!   world (JOB-0014 §3.2);
//! * `grain_by_location` — the GRAIN stock per market, the food channel the trade slice moves;
//! * `shipped` / `delivered` / `burned` / `levy` — the totals summed out of every
//!   `trade.clearing` event (`0` for `trade: false`);
//! * `state_hash` — the determinism witness: the same parameters must produce the same hex,
//!   and that equality is *exact*, not a tolerance.
//!
//! # Determinism
//!
//! Nothing in the run reads a clock, the environment or an unseeded RNG: the world comes from
//! `world_gen` seeded by `seed`, every system walks `BTreeMap`s, and the only ordering inputs
//! are those. Two runs with the same [`Parameters`] therefore produce byte-identical reports,
//! which is what the population baseline gate asserts before it compares any number against
//! the committed baseline.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use world_domain::{EntityId, EntityKind};
use world_gen::Archetype;
use world_sim::state::{Being, GoodId, WorldState};
use world_sim::systems::{
    information_system, law_system, movement_system, nature_life_system, nature_world_system,
    trade_system,
};
use world_sim::{RegistryError, SystemRegistry, advance_once, state_hash};

use crate::error::ToolError;
use crate::world;

/// Basis points of hunger the spawn ladder starts at, one rung per being modulo five.
pub const HUNGER_STEP: i32 = 1_900;

/// First rung of the hunger ladder: two hundred idle ticks from starving.
pub const HUNGER_BASE: i32 = 400;

/// Basis points of energy the spawn ladder starts at.
pub const ENERGY_STEP: i32 = 500;

/// First rung of the energy ladder.
pub const ENERGY_BASE: i32 = 6_000;

/// Good whose flow is reported.
pub const GOOD: GoodId = GoodId::GRAIN;

/// The event kind the trade system totals its run under.
pub const EVENT_KIND_TRADE_CLEARING: &str = "trade.clearing";

/// The event kind a birth is counted from.
pub const EVENT_KIND_BORN: &str = "being.born";

/// The event kind a death is counted from.
pub const EVENT_KIND_DIED: &str = "being.died";

/// Where the census puts its beings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spawn {
    /// Round-robin over every location in the world.
    Even,
    /// Round-robin over the sixth of the locations with the least food capacity — the tundra
    /// and dry frontier where JOB-0008's deaths were concentrated.
    Cold,
}

impl Spawn {
    /// The spelling used on the command line and in the report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Even => "even",
            Self::Cold => "cold",
        }
    }

    /// Parses `even` or `cold`; anything else is a usage error naming the legal set.
    ///
    /// # Errors
    ///
    /// [`ToolError`] with exit code `2` for an unknown spelling.
    pub fn parse(value: &str) -> Result<Self, ToolError> {
        match value {
            "even" => Ok(Self::Even),
            "cold" => Ok(Self::Cold),
            other => Err(ToolError::usage(format!(
                "--spawn must be {} or {}, got {other:?}",
                Self::Even.as_str(),
                Self::Cold.as_str()
            ))),
        }
    }
}

/// One census invocation.
///
/// The default is the baseline shape of JOB-0014 §3.2: `realistic_earth`, seed 1, 1,000
/// beings, 1,000 ticks, trade on, movement on, forage on, evenly spread. The *baseline* runs
/// are the market-only ablation (`movement: false, forage: false`), which is the world in
/// which trade is the only re-distribution channel — see `tests/population/baseline.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameters {
    /// Generator seed.
    pub seed: u64,
    /// How many beings to place before the first tick.
    pub beings: u128,
    /// How many ticks to advance.
    pub ticks: u64,
    /// Whether `TradeSystem` is in the registry.
    pub trade: bool,
    /// Whether `MovementSystem` is in the registry.
    pub movement: bool,
    /// Whether the local standing crop (`Location::food_stock` / `regen_per_tick`) is left
    /// alone. `false` clears it, leaving the market as the only food channel.
    pub forage: bool,
    /// Where the beings start.
    pub spawn: Spawn,
    /// Archetype name; parsed with [`world::parse_archetype`] so an unknown name lists the
    /// legal set.
    pub archetype: String,
}

impl Default for Parameters {
    fn default() -> Self {
        Self {
            seed: 1,
            beings: 1_000,
            ticks: 1_000,
            trade: true,
            movement: true,
            forage: true,
            spawn: Spawn::Even,
            archetype: Archetype::RealisticEarth.as_str().to_owned(),
        }
    }
}

impl Parameters {
    /// The `realistic_earth`, seed 1, 1,000 × 1,000 world with the market-only ablation —
    /// the shape every committed population baseline is measured in.
    #[must_use]
    pub fn market_only(trade: bool) -> Self {
        Self {
            trade,
            movement: false,
            forage: false,
            ..Self::default()
        }
    }

    /// Rejects parameters that cannot describe a run.
    ///
    /// # Errors
    ///
    /// [`ToolError`] with exit code `2` for a zero seed, zero ticks or zero beings: each of
    /// those would produce a report that looks like a measurement but is not one.
    pub fn validate(&self) -> Result<(), ToolError> {
        if self.seed == 0 {
            return Err(ToolError::usage("seed must be positive"));
        }
        if self.ticks == 0 {
            return Err(ToolError::usage("ticks must be positive"));
        }
        if self.beings == 0 {
            return Err(ToolError::usage("beings must be positive"));
        }
        Ok(())
    }
}

/// Everything one census run measures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The seed the world was generated from.
    pub seed: u64,
    /// The archetype name the world was generated from.
    pub archetype: String,
    /// Beings placed before the first tick.
    pub beings: u128,
    /// Ticks advanced.
    pub ticks: u64,
    /// Whether `TradeSystem` ran.
    pub trade: bool,
    /// Whether `MovementSystem` ran.
    pub movement: bool,
    /// Whether the standing crop was left in place.
    pub forage: bool,
    /// Where the beings started.
    pub spawn: Spawn,
    /// Which optional system batches the run registered — the *registry gate* from `docs/05`.
    pub layers: Layers,
    /// How many systems the registry ran. It is in the report so that `layers` is checkable
    /// against a count rather than believed: the census core list is fifteen systems, plus one
    /// each for movement and trade, plus two for the natural layer.
    pub systems: usize,
    /// Whether the *state gate* was open — `world_sim::nature::layer_active` on the world this
    /// run measured.
    ///
    /// This says the world is one the natural layer can act in (a primary planet and a non-empty
    /// region list), **not** that it ran: for [`Layers::CensusOnly`] the gate is open and the
    /// layer is simply absent from the registry. Read it together with [`Report::layers`] —
    /// [`Report::nature_layers_running`] is the conjunction — so that "nature did nothing" can
    /// never be confused with "nature was never registered".
    pub nature_state_gate: bool,
    /// Number of locations in the generated world.
    pub locations: usize,
    /// Living beings at the end of the run.
    pub alive: u32,
    /// `being.born` events seen.
    pub births: u32,
    /// `being.died` events seen.
    pub deaths: u32,
    /// Alive beings per location name at the end of the run.
    pub alive_by_location: BTreeMap<String, u32>,
    /// Beings dead per location name at the end of the run.
    pub deaths_by_location: BTreeMap<String, u32>,
    /// GRAIN stock per market location name at the end of the run.
    pub grain_by_location: BTreeMap<String, i64>,
    /// Grains summed out of every `trade.clearing` event.
    pub shipped: i64,
    /// Delivered grains summed out of every `trade.clearing` event.
    pub delivered: i64,
    /// `shipped - delivered`: what transport burned.
    pub burned: i64,
    /// Guild levy summed out of every `trade.clearing` event.
    pub levy: i64,
    /// The tick the run stopped at.
    pub tick: u64,
    /// `world_sim::state_hash` as lowercase hex — the determinism witness.
    pub state_hash: String,
    /// Events left in the narrative log when the run stopped.
    ///
    /// This arm drives [`world_sim::advance_once`] directly rather than through
    /// [`world_sim::session::WorldSession`], so it never got the retention budget the session
    /// applies per `advance`: before JOB-0058 the log grew linearly here and the census paid for
    /// it. The number is in the report so the bound is visible rather than assumed.
    pub events_kept: usize,
    /// The largest the log ever got during the run, before a prune brought it back down.
    ///
    /// Together with [`Report::events_kept`] this says what the budget costs: the peak is one
    /// prune interval's worth of derived events above the cap.
    pub events_peak: usize,
    /// Durable events moved out of the live log into the narrative archive during the run.
    ///
    /// This is the number that keeps [`Report::events_kept`] honest. Before OPEN-25 the run kept
    /// every durable fact forever, so `events_kept` grew with the tick count no matter what the
    /// derived budget was; the archive moves the oldest durable prefix out of the live log and
    /// into a file, which is why `events_kept` can now be a bound rather than a measurement of
    /// elapsed time. The records are not lost: they are written to
    /// [`Report::archive_path`] through `world_store::archive`, with a chain digest the state
    /// records, which is what lets replay verify them.
    pub events_archived: u64,
    /// Where this run wrote its archive records, or `None` if it never archived anything.
    ///
    /// The census has no world directory of its own, so it uses a temporary directory that it
    /// deletes before returning: the path is therefore *provenance*, not a recoverable file. It
    /// is reported anyway because "the records went somewhere" is a claim that should be visible
    /// in the measurement rather than implied by a counter.
    pub archive_path: Option<String>,
    /// Every event kind appended during the run, and how many of each, counted as the events were
    /// appended (so a later prune cannot hide one).
    ///
    /// The census already kept a log-wide total, but not a breakdown, and the natural layer's
    /// entire output is events: without this histogram "nature on" and "nature off" could only be
    /// compared by the population counters — which is exactly the quantity a nature run is
    /// expected to move. [`Report::nature_events`] sums this to the layer's own event count.
    pub events_by_kind: BTreeMap<String, u64>,
}

impl Report {
    /// `beings + births - deaths == alive`, the conservation identity JOB-0008 §3.1 reported
    /// per sample. A run that breaks it has lost or invented a being.
    #[must_use]
    pub fn identity_holds(&self) -> bool {
        let beings = i128::try_from(self.beings).unwrap_or(i128::MAX);
        beings + i128::from(self.births) - i128::from(self.deaths) == i128::from(self.alive)
    }

    /// The identity as the harness has always printed it.
    #[must_use]
    pub fn identity(&self) -> String {
        format!(
            "{} + {} - {} = {}",
            self.beings, self.births, self.deaths, self.alive
        )
    }

    /// Whether the natural layer actually ran: the state gate was open **and** the registry
    /// carried it.
    #[must_use]
    pub fn nature_layers_running(&self) -> bool {
        self.nature_state_gate && self.layers.includes_nature()
    }

    /// Events the natural layer appended, summed over every `"nature."` kind.
    #[must_use]
    pub fn nature_events(&self) -> u64 {
        self.events_by_kind
            .iter()
            .filter(|(kind, _)| kind.starts_with("nature."))
            .map(|(_, count)| *count)
            .sum()
    }

    /// Events appended in total during the run, over every kind.
    #[must_use]
    pub fn events_total(&self) -> u64 {
        self.events_by_kind.values().sum()
    }

    /// The JSON object one run prints (the `census` binary's stdout contract).
    #[must_use]
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "seed": self.seed,
            "archetype": self.archetype,
            "beings": self.beings,
            "ticks": self.ticks,
            "trade": self.trade,
            "movement": self.movement,
            "forage": self.forage,
            "spawn": self.spawn.as_str(),
            "layers": self.layers.as_str(),
            "systems": self.systems,
            "nature_state_gate": self.nature_state_gate,
            "nature_registered": self.layers.includes_nature(),
            "nature_layers_running": self.nature_layers_running(),
            "locations": self.locations,
            "alive": self.alive,
            "births": self.births,
            "deaths": self.deaths,
            "identity": self.identity(),
            "alive_by_location": self.alive_by_location,
            "deaths_by_location": self.deaths_by_location,
            "grain_by_location": self.grain_by_location,
            "transport": {
                "shipped": self.shipped,
                "delivered": self.delivered,
                "burned": self.burned,
                "levy": self.levy,
            },
            "tick": self.tick,
            "state_hash": self.state_hash,
            "events_kept": self.events_kept,
            "events_peak": self.events_peak,
            "events_archived": self.events_archived,
            "archive_path": self.archive_path,
            "events_total": self.events_total(),
            "nature_events": self.nature_events(),
            "events_by_kind": self.events_by_kind,
        })
    }

    /// The JSON object as one line, or pretty-printed.
    ///
    /// # Errors
    ///
    /// [`ToolError`] with exit code `1` if the report cannot be serialised, which cannot
    /// happen for this shape and is reported rather than unwrapped.
    pub fn to_json_string(&self, pretty: bool) -> Result<String, ToolError> {
        let value = self.json();
        let serialised = if pretty {
            serde_json::to_string_pretty(&value)
        } else {
            serde_json::to_string(&value)
        };
        serialised.map_err(|error| {
            ToolError::contradiction(format!("cannot serialise the report: {error}"))
        })
    }
}

/// Where one run's wall-clock time went, in nanoseconds.
///
/// Deliberately not part of [`Report`]: a duration is not reproducible, and [`Report`] is compared
/// for equality (two runs of the same parameters must agree bit for bit). This structure is what
/// `census --timing` prints and nothing else reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    /// Generating, materialising and populating the world, plus building the registry.
    pub setup_ns: u64,
    /// The tick loop: every `advance_once`, the per-tick event scan, and every prune.
    pub ticks_ns: u64,
    /// Summarising the final state into the report.
    pub summarise_ns: u64,
    /// The whole call, from validation to the finished report.
    pub total_ns: u64,
    /// The fastest single tick.
    pub tick_min_ns: u64,
    /// The median single tick.
    pub tick_p50_ns: u64,
    /// The 95th-percentile single tick — the one a mean hides.
    pub tick_p95_ns: u64,
    /// The slowest single tick. A prune day lands here, which is the point of printing it.
    pub tick_max_ns: u64,
}

/// One run: the reproducible [`Report`], plus the wall-clock [`Timing`] beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measured {
    /// What the run measured. Equal for equal [`Parameters`] and [`Layers`].
    pub report: Report,
    /// What it cost. Never equal twice, which is why it is not in the report.
    pub timing: Timing,
}

impl Measured {
    /// Ticks per wall-clock second over the tick loop alone: `ticks / ticks_ns`.
    #[must_use]
    pub fn ticks_per_second(&self) -> f64 {
        let seconds = millis(self.timing.ticks_ns) / 1_000.0;
        if seconds <= 0.0 {
            return 0.0;
        }
        let ticks = self.report.ticks as f64;
        (ticks / seconds * 10.0).round() / 10.0
    }

    /// Mean wall-clock milliseconds per tick over the loop: `ticks_ms / ticks`.
    #[must_use]
    pub fn mean_ms_per_tick(&self) -> f64 {
        if self.report.ticks == 0 {
            return 0.0;
        }
        let ticks = self.report.ticks as f64;
        ((millis(self.timing.ticks_ns) / ticks) * 1_000.0).round() / 1_000.0
    }

    /// The report's JSON, with a `timing` object added when `with_timing` is set.
    #[must_use]
    pub fn json(&self, with_timing: bool) -> serde_json::Value {
        let mut value = self.report.json();
        if with_timing && let Some(object) = value.as_object_mut() {
            object.insert("timing".to_owned(), self.timing_json());
        }
        value
    }

    /// The JSON object as one line, or pretty-printed.
    ///
    /// # Errors
    ///
    /// [`ToolError`] with exit code `1` if the report cannot be serialised, which cannot happen
    /// for this shape and is reported rather than unwrapped.
    pub fn to_json_string(&self, pretty: bool, with_timing: bool) -> Result<String, ToolError> {
        let value = self.json(with_timing);
        let serialised = if pretty {
            serde_json::to_string_pretty(&value)
        } else {
            serde_json::to_string(&value)
        };
        serialised.map_err(|error| {
            ToolError::contradiction(format!("cannot serialise the report: {error}"))
        })
    }

    /// The `timing` object: milliseconds per stage, the derived rate, and the tick distribution.
    #[must_use]
    pub fn timing_json(&self) -> serde_json::Value {
        serde_json::json!({
            "setup_ms": millis(self.timing.setup_ns),
            "ticks_ms": millis(self.timing.ticks_ns),
            "summarise_ms": millis(self.timing.summarise_ns),
            "total_ms": millis(self.timing.total_ns),
            "ticks_per_second": self.ticks_per_second(),
            "mean_ms_per_tick": self.mean_ms_per_tick(),
            "tick_ms": {
                "min": millis(self.timing.tick_min_ns),
                "p50": millis(self.timing.tick_p50_ns),
                "p95": millis(self.timing.tick_p95_ns),
                "max": millis(self.timing.tick_max_ns),
            },
        })
    }
}

/// Which optional system batches a run registers on top of the mandatory batch.
///
/// This is a *subtraction* from the batch `world-sim` ships, not a list of its own: see
/// [`registry_with_layers`]. The only ids named here are the ones a run can turn off.
///
/// Every population number committed before G4 was measured with [`Layers::CensusOnly`]: a
/// registry of fifteen core systems plus the two switches, with the natural layer (18, 19) and
/// the law/information layer (20, 21) **not** registered. G4 found that the natural layer was
/// therefore asleep in every number the project quoted as if it were the game, so
/// [`Layers::WithNature`] is now the default:
///
/// * [`Layers::CensusOnly`] is that historical registry, and is still what `census --nature off`
///   measures — it exists to answer "how much of the change is the natural layer?";
/// * [`Layers::WithNature`] adds the natural layer alone: `NatureWorldSystem` (18) and
///   `NatureLifeSystem` (19). This is the default and what `census --nature on` registers;
/// * [`Layers::WithNatureAndLaw`] adds the natural layer and the law/information pair
///   (`LawSystem` 20, `InformationSystem` 21) — the four systems this tool can switch on. It is
///   `census --nature all`.
///
/// None of the three is the production registry: the sixteen systems in
/// [`ABSENT_SYSTEM_IDS`] (ids 22–37) are absent from every variant, because the population
/// baselines were pinned before they landed and a measurement tool that started running them
/// would move every number for a reason unrelated to the switch under test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layers {
    /// The fifteen core systems plus the movement/trade switches, and neither optional layer.
    /// Every population baseline committed before G4 was measured in this registry.
    CensusOnly,
    /// [`Layers::CensusOnly`] **plus** the natural layer alone: `NatureWorldSystem` (18) and
    /// `NatureLifeSystem` (19). The default, and what `census --nature on` registers.
    #[default]
    WithNature,
    /// [`Layers::CensusOnly`] **plus** the natural layer and the law/information pair:
    /// `NatureWorldSystem` (18), `NatureLifeSystem` (19), `LawSystem` (20) and
    /// `InformationSystem` (21). `census --nature all`.
    WithNatureAndLaw,
}

impl Layers {
    /// The spelling used in evidence lines.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CensusOnly => "census-only",
            Self::WithNature => "with-nature",
            Self::WithNatureAndLaw => "with-nature-and-law",
        }
    }

    /// Whether the natural layer — `NatureWorldSystem` (18) and `NatureLifeSystem` (19) — is
    /// registered.
    ///
    /// This is the *registry gate* from `docs/05-domain-runtime-contracts.md`: the other gate is
    /// the state gate, `world_sim::nature::layer_active`, which a run reports as
    /// [`Report::nature_state_gate`]. Both must be open before the layer can write anything.
    #[must_use]
    pub const fn includes_nature(self) -> bool {
        !matches!(self, Self::CensusOnly)
    }

    /// Whether the law/information layer — `LawSystem` (20) and `InformationSystem` (21) — is
    /// registered.
    #[must_use]
    pub const fn includes_law(self) -> bool {
        matches!(self, Self::WithNatureAndLaw)
    }
}

/// Runs the census and returns what it measured.
///
/// The registry is the batch `world-sim` ships minus what the switches turn off (see
/// [`registry_with_layers`]), so it carries the natural layer — the production default — and a
/// run that omits every switch measures the world the game runs. With
/// `movement: false` a being cannot walk to a fertile valley, with `forage: false` it cannot
/// pick up standing crop, and with `trade: false` the market has no cross-location
/// re-distribution at all. Those three switches exist so the trade slice can be measured
/// against a world where it is the only thing keeping the deal alive.
///
/// # Errors
///
/// * [`ToolError`] exit `2` for unusable parameters, an unknown archetype or a generation
///   failure (all caller input);
/// * [`ToolError`] exit `1` if the generated world has no locations to put beings on or the
///   registry rejects a system — both mean the world disagreed with itself.
pub fn run(parameters: &Parameters) -> Result<Report, ToolError> {
    run_with_layers(parameters, Layers::default())
}

/// [`run`] with an explicit choice of optional system batches.
///
/// This is the switch `census --nature off` uses to answer "how much of the change is the
/// natural layer?" by measurement instead of by argument: the same parameters through
/// [`Layers::CensusOnly`] must reproduce the pre-G4 committed `state_hash` bit for bit, and
/// [`Layers::CensusOnly`] less [`Layers::WithNature`] is then the natural layer's contribution.
/// The population gate uses [`Layers::WithNatureAndLaw`] the same way for the law/information
/// pair.
///
/// # Errors
///
/// The same three cases as [`run`]; the layers cannot add a new failure mode, because the extra
/// systems come from the `world-sim` registry that already ships them.
pub fn run_with_layers(parameters: &Parameters, layers: Layers) -> Result<Report, ToolError> {
    run_measured(parameters, layers).map(|measured| measured.report)
}

/// 本进程启动过多少次 census 归档：暂存目录名的去重序号。
static SCRATCH_SERIAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A temporary directory for one run's archive records, removed when the run ends.
///
/// The census measures a world that has no directory of its own: it generates a world, drives it
/// and throws it away. The archive still has to be a real file — the whole point of OPEN-25 is
/// that records leave the log only after they are on disk — so the run gets a scratch directory
/// and [`Drop`] deletes it, which also covers the paths that return `Err` early.
#[derive(Debug)]
struct ArchiveScratch {
    /// The directory that is removed on drop.
    dir: std::path::PathBuf,
}

impl ArchiveScratch {
    /// Creates a fresh directory under `std::env::temp_dir()`, unique per process and run.
    ///
    /// # Errors
    ///
    /// [ToolError] exit 1 if the directory cannot be created, because a run that cannot hold
    /// its archive must not start measuring.
    fn new(seed: u64, ticks: u64) -> Result<Self, ToolError> {
        // 名字里带 pid、一个进程内原子计数器与参数：同进程的两个线程并发跑同参数的census
        // （人口门禁就是这样跑各臂的）必须拿到两个目录。**不能只靠时钟**——Windows 上
        // `SystemTime::now()` 的粒度远粗于 1 ns，两个线程会读到同一个值，于是两个 run 共用一个
        // 归档文件，第二个 run 的 plan 就往已有 records 里追加，得到 OutOfOrder 或摘要不符。
        // 那是本 job 在并发下真踩到的假红，所以去重必须由计数器与文件系统一起保证。
        //
        // `create_dir`（不是 `create_dir_all`）让「目录已存在」变成一次可重试的失败，而不是
        // 静默复用别人（或上一轮崩溃留下）的文件。
        let mut attempt: u32 = 0;
        loop {
            let serial = SCRATCH_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let unique = format!(
                "worldctl-census-{}-{}-{}-{seed}-{ticks}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|elapsed| elapsed.as_nanos())
                    .unwrap_or(0),
                serial
            );
            let dir = std::env::temp_dir().join(unique);
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Self { dir }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && attempt < 16 => {
                    attempt += 1;
                }
                Err(error) => {
                    return Err(ToolError::contradiction(format!(
                        "cannot create the census archive directory {}: {error}",
                        dir.display()
                    )));
                }
            }
        }
    }

    /// The archive file inside the scratch directory.
    fn path(&self) -> std::path::PathBuf {
        self.dir.join(world_store::archive::ARCHIVE_FILE)
    }
}

impl Drop for ArchiveScratch {
    fn drop(&mut self) {
        // Nothing to report to a caller that is already returning: a leftover temp directory is
        // not worth failing a measurement over, and the OS reclaims it eventually.
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// [`run_with_layers`], plus where the wall clock went.
///
/// The report is the same one [`run_with_layers`] returns — this is the same code path, with
/// clock readings around its three stages — so this function is the measurement the `census`
/// binary's `--timing` switch prints and the only reason the timing exists at all.
///
/// Timing is returned *beside* the report rather than inside it on purpose: a duration cannot be
/// reproduced, and [`Report`] has to stay comparable for equality, which is how
/// `tests/census.rs` checks that two runs of the same parameters agree.
///
/// What this cannot tell you is where inside a tick the time went. Attribution per system would
/// need instrumentation inside `world-sim`'s tick, which is outside this tool's reach; what is
/// measured here is the cost of the whole loop with the layers on versus off, which is the
/// honest form of the question "what does the natural layer cost".
///
/// # Errors
///
/// The same three cases as [`run`].
pub fn run_measured(parameters: &Parameters, layers: Layers) -> Result<Measured, ToolError> {
    let started = Instant::now();
    parameters.validate()?;
    let archetype = world::parse_archetype(&parameters.archetype)?;
    let generated = world::generate(archetype, parameters.seed, None)?;
    let mut state = world::materialise(&generated)?;

    populate(&mut state, parameters.beings, parameters.spawn)?;
    let nature_state_gate = world_sim::nature::layer_active(&state);
    if !parameters.forage {
        // The second, local food channel: standing crop that `resource_system` regenerates
        // and every being standing there harvests directly. Closing it leaves the market as
        // the only way to eat, which is the world CAP-044 is about — and the only world in
        // which a market-level trade route can be the difference between life and death.
        for location in state.physical.locations.values_mut() {
            location.food_stock = world_domain::Grams::ZERO;
            location.regen_per_tick = world_domain::Grams::ZERO;
        }
    }
    let registry = registry_with_layers(parameters.trade, parameters.movement, layers)?;
    let systems = registry.len();
    let setup_ns = nanos(started.elapsed());

    let mut births = 0_u32;
    let mut deaths = 0_u32;
    let mut shipped = 0_i64;
    let mut delivered = 0_i64;
    let mut levy = 0_i64;
    let mut events_peak = state.narrative.events.len();
    let mut events_archived = 0_u64;
    let mut events_by_kind: BTreeMap<String, u64> = BTreeMap::new();

    // The retention budget this arm was missing (JOB-0058). `WorldSession::advance` prunes once
    // per call, so a session's log is bounded by construction; this loop calls `advance_once`
    // directly and therefore never pruned at all. Pruning here is what makes the two paths agree.
    //
    // It runs once per **game day** rather than per tick: `plan` walks the whole log, so pruning
    // every tick would make the census quadratic in ticks while buying at most a day's worth of
    // bound. One day is also the interval the retention policy's own doc reasons about.
    let prune_every = u64::from(
        state
            .meta
            .clock
            .day_length_ticks
            .max(world_sim::DEFAULT_DAY_LENGTH_TICKS),
    );

    // The archive needs a file and the census has no world directory, so the records go to a
    // temporary directory that `Drop` removes on every exit path — including the `?` returns
    // below. A measurement run must not leave gigabytes of abandoned archives in the temp
    // directory.
    let scratch = if parameters.ticks >= prune_every {
        Some(ArchiveScratch::new(parameters.seed, parameters.ticks)?)
    } else {
        None
    };

    let mut tick_samples: Vec<u64> = Vec::new();
    let ticks_started = Instant::now();
    for _ in 0..parameters.ticks {
        let tick_started = Instant::now();
        let seen = state.narrative.events.len();
        advance_once(&mut state, &registry).map_err(|error| {
            ToolError::contradiction(format!("the world refused to advance: {error}"))
        })?;
        for event in &state.narrative.events[seen..] {
            let kind = event.kind().as_str();
            *events_by_kind.entry(kind.to_owned()).or_insert(0) += 1;
            match kind {
                EVENT_KIND_BORN => births += 1,
                EVENT_KIND_DIED => deaths += 1,
                EVENT_KIND_TRADE_CLEARING => {
                    let payload = event.payload().as_bytes();
                    if payload.len() >= 32 {
                        shipped += word64(&payload[0..8]);
                        delivered += word64(&payload[8..16]);
                        levy += word64(&payload[24..32]);
                    }
                }
                _ => {}
            }
        }
        events_peak = events_peak.max(state.narrative.events.len());
        if state.meta.tick.get().is_multiple_of(prune_every) {
            world_sim::retention::prune(&mut state, world_sim::retention::DERIVED_KEEP);
            // Pruning bounds the derived kinds; the archive bounds everything else. Without this
            // the durable log is unbounded and `events_kept` is just the tick count in disguise
            // (OPEN-25). The plan/commit pair exists precisely for the order used here: the
            // records reach the file *first*, and only then does the state stop claiming them.
            if let Some(plan) = world_sim::retention::plan_archive(
                &state,
                world_sim::retention::DURABLE_KEEP,
                world_sim::retention::DERIVED_KEEP,
            ) {
                let scratch = scratch.as_ref().ok_or_else(|| {
                    ToolError::contradiction(
                        "the run wants to archive but never created its archive directory",
                    )
                })?;
                let path = scratch.path();
                let records = plan.records();
                let mut file =
                    world_store::archive::ArchiveFile::open_or_create(&path, state.meta.world_id)
                        .map_err(|error| {
                        ToolError::contradiction(format!(
                            "cannot open the census archive {}: {error}",
                            path.display()
                        ))
                    })?;
                let written = file.append(&records).map_err(|error| {
                    ToolError::contradiction(format!(
                        "cannot append to the census archive {}: {error}",
                        path.display()
                    ))
                })?;
                if written != plan.digest {
                    return Err(ToolError::contradiction(format!(
                        "the census archive produced digest {} but the plan computed {}",
                        world::digest_hex(&written),
                        world::digest_hex(&plan.digest)
                    )));
                }
                events_archived += u64::try_from(plan.archived.len()).unwrap_or(u64::MAX);
                world_sim::retention::commit_archive(&mut state, &plan);
            }
        }
        tick_samples.push(nanos(tick_started.elapsed()));
    }
    let ticks_ns = nanos(ticks_started.elapsed());
    let summarise_started = Instant::now();

    let mut alive_by_location: BTreeMap<String, u32> = BTreeMap::new();
    let mut deaths_by_location: BTreeMap<String, u32> = BTreeMap::new();
    let mut alive = 0_u32;
    for being in state.society.beings.values() {
        let name = location_name(&state, being.location);
        if being.alive {
            alive += 1;
            *alive_by_location.entry(name).or_insert(0) += 1;
            continue;
        }
        *deaths_by_location.entry(name).or_insert(0) += 1;
    }

    let mut grain_by_location: BTreeMap<String, i64> = BTreeMap::new();
    for (location, market) in &state.economy.markets {
        let stock = market
            .goods
            .get(&GOOD)
            .map_or(0, |ledger| ledger.stock.get());
        grain_by_location.insert(location_name(&state, *location), stock);
    }

    let report = Report {
        seed: parameters.seed,
        archetype: parameters.archetype.clone(),
        beings: parameters.beings,
        ticks: parameters.ticks,
        trade: parameters.trade,
        movement: parameters.movement,
        forage: parameters.forage,
        spawn: parameters.spawn,
        layers,
        systems,
        nature_state_gate,
        locations: state.physical.locations.len(),
        alive,
        births,
        deaths,
        alive_by_location,
        deaths_by_location,
        grain_by_location,
        shipped,
        delivered,
        burned: shipped - delivered,
        levy,
        tick: state.meta.tick.get(),
        state_hash: world::digest_hex(&state_hash(&state)),
        events_kept: state.narrative.events.len(),
        events_peak,
        events_archived,
        archive_path: scratch
            .as_ref()
            .filter(|_| events_archived > 0)
            .map(|scratch| scratch.path().display().to_string()),
        events_by_kind,
    };
    let summarise_ns = nanos(summarise_started.elapsed());

    let mut sorted = tick_samples;
    sorted.sort_unstable();
    // Nearest-rank percentiles over the per-tick samples, in integer arithmetic so the numbers
    // cannot drift with a float rounding mode.
    let percentile = |numerator: usize, denominator: usize| -> u64 {
        let Some(last) = sorted.len().checked_sub(1) else {
            return 0;
        };
        let index = ((last * numerator) + (denominator / 2)) / denominator;
        sorted.get(index.min(last)).copied().unwrap_or(0)
    };
    let timing = Timing {
        setup_ns,
        ticks_ns,
        summarise_ns,
        total_ns: nanos(started.elapsed()),
        tick_min_ns: sorted.first().copied().unwrap_or(0),
        tick_p50_ns: percentile(50, 100),
        tick_p95_ns: percentile(95, 100),
        tick_max_ns: sorted.last().copied().unwrap_or(0),
    };

    Ok(Measured { report, timing })
}

/// Replaces the generated handful of beings with `count` beings spread round-robin over a set
/// of locations, on a fixed ladder of hunger and energy.
///
/// The ladder is the only "population profile" this harness has: every fifth being starts one
/// rung hungrier, so the first deaths do not all land on the same tick and the result is not
/// an artefact of a single synchronised cohort. Beings are inserted directly rather than born
/// so the run starts from exactly `count` records, as JOB-0008's harness did.
///
/// [`Spawn::Cold`] restricts the round-robin to the sixth of the locations with the least
/// `food_capacity` — the tundra and dry sites — which is where JOB-0008 reported its deaths
/// concentrated (327 of them, in six locations). It does not change the world; it changes
/// where the people start, so the same trade slice can be measured with and without a cold
/// frontier under pressure.
///
/// # Errors
///
/// [`ToolError`] exit `1` if the generated world has no locations, or if an entity id cannot
/// be minted for `count` beings.
pub fn populate(state: &mut WorldState, count: u128, spawn: Spawn) -> Result<(), ToolError> {
    let all: Vec<EntityId> = state.physical.locations.keys().copied().collect();
    if all.is_empty() {
        return Err(ToolError::contradiction(
            "the generated world has no locations to put beings on",
        ));
    }
    let locations = match spawn {
        Spawn::Even => all,
        Spawn::Cold => {
            let mut ranked = all;
            ranked.sort_by_key(|location| {
                let capacity = state
                    .physical
                    .locations
                    .get(location)
                    .map_or(0, |record| record.food_capacity.get());
                (capacity, *location)
            });
            let take = (ranked.len() / 6).max(1);
            ranked.truncate(take);
            ranked
        }
    };
    state.society.beings.clear();
    for counter in 1..=count {
        let location = locations[usize::try_from((counter - 1) % locations.len() as u128)
            .map_err(|_| ToolError::contradiction("too many locations"))?];
        let slot = i32::try_from(counter % 5)
            .map_err(|_| ToolError::contradiction("the being counter overflowed an i32"))?;
        let energy_slot = i32::try_from(counter % 4)
            .map_err(|_| ToolError::contradiction("the being counter overflowed an i32"))?;
        let id = EntityId::from_parts(EntityKind::Being, counter).map_err(|error| {
            ToolError::contradiction(format!("cannot mint a being id for {counter}: {error}"))
        })?;
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("B{counter}"),
                location,
                hunger: world_domain::BasisPoints::new(HUNGER_BASE + HUNGER_STEP * slot),
                energy: world_domain::BasisPoints::new(ENERGY_BASE + ENERGY_STEP * energy_slot),
                alive: true,
            },
        );
    }
    Ok(())
}

/// The system ids this tool deliberately never registers, whatever the switches say.
///
/// These are the twelve society systems (22–33) and the four stage systems (34–37) that landed
/// after the population baselines were pinned. A measurement tool that began running them would
/// move every number for a reason that has nothing to do with the switch under test, so they are
/// excluded *by name* rather than by omission: the registry is built by subtracting this list
/// from the batch `world-sim` ships, so a system added to that batch reaches the census by
/// default, and the unit test `the_census_registry_is_the_shipped_batch_minus_this_list` fails
/// until it is classified here or accepted and re-baselined.
///
/// One entry per system, in id order, with the system it names:
/// `22` life cycle, `23` underworld, `24` culture, `25` religion, `26` customs, `27` sports,
/// `28` bureaucracy, `29` diplomacy, `30` dynasty, `31` war, `32` military, `33` exploration,
/// `34` frontier, `35` ambiance (the stage system), `36` anchor (fate), `37` industry,
/// `52` SEIR（R7a：传染病事实层）。它被挡在基线之外，好让六臂读数仍然只反映它原本测的那些系统。
pub const ABSENT_SYSTEM_IDS: [u16; 17] = [
    22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 52,
];

/// The registry under test: the batch `world-sim` ships, minus [`ABSENT_SYSTEM_IDS`], minus
/// `MovementSystem` and `TradeSystem` when the flags do not ask for them. It is deliberately
/// **not** `default_registry()` — sixteen systems are missing — but it is derived from it rather
/// than re-listed, so the two cannot drift apart silently.
///
/// `movement` and `forage` exist so the census can hold the *other* escape hatches for a
/// famine constant: a being that can walk to a fertile valley, or that can pick up a free gram
/// of standing crop, never needs a trade route. With both closed, the market is the only food
/// channel and the trade slice is the only way grain crosses a region boundary.
///
/// # Errors
///
/// [`ToolError`] exit `1` if [`SystemRegistry::new`] rejects the set (a duplicate id or a
/// stage conflict), which would be a registry bug, not a bad argument.
pub fn registry(trade: bool, movement: bool) -> Result<SystemRegistry, ToolError> {
    registry_with_layers(trade, movement, Layers::CensusOnly)
}

/// [`registry`] with an explicit choice of optional system batches.
///
/// The set is `world_sim::systems::default_registry_where(|meta| ...)`: the shipped batch,
/// filtered by a predicate built here, so this tool never names a system type. What survives is
/// every shipped id outside [`ABSENT_SYSTEM_IDS`] — `MovementSystem` (3) and `TradeSystem` (17)
/// only when the flags ask, `NatureWorldSystem` (18) and `NatureLifeSystem` (19) when
/// [`Layers::includes_nature`], `LawSystem` (20) and `InformationSystem` (21) when
/// [`Layers::includes_law`].
///
/// [`Layers::CensusOnly`] is the registry every population number committed before G4 was
/// measured in; [`Layers::WithNature`] is the default and adds the natural layer alone;
/// [`Layers::WithNatureAndLaw`] adds the law/information pair as well.
///
/// # Errors
///
/// [`ToolError`] exit `1` if [`SystemRegistry::new`] rejects the set, which would be a registry
/// bug rather than a bad argument (the wider set is a superset of a set that already passes).
pub fn registry_with_layers(
    trade: bool,
    movement: bool,
    layers: Layers,
) -> Result<SystemRegistry, ToolError> {
    let mut off: BTreeSet<u16> = ABSENT_SYSTEM_IDS.into_iter().collect();
    if !movement {
        off.insert(movement_system::SYSTEM_ID.get());
    }
    if !trade {
        off.insert(trade_system::SYSTEM_ID.get());
    }
    if !layers.includes_nature() {
        off.insert(nature_world_system::SYSTEM_ID.get());
        off.insert(nature_life_system::SYSTEM_ID.get());
    }
    if !layers.includes_law() {
        off.insert(law_system::SYSTEM_ID.get());
        off.insert(information_system::SYSTEM_ID.get());
    }
    world_sim::systems::default_registry_where(|meta| !off.contains(&meta.id.get()))
        .map_err(registry_error)
}

/// A registry rejection as an exit-`1` tool error.
fn registry_error(error: RegistryError) -> ToolError {
    ToolError::contradiction(format!("the census registry is invalid: {error}"))
}

/// The display name of `location`, or its id if the record is gone.
fn location_name(state: &WorldState, location: EntityId) -> String {
    state
        .physical
        .locations
        .get(&location)
        .map(|record| record.name.clone())
        .unwrap_or_else(|| location.to_base32())
}

/// Eight little-endian bytes as an `i64`.
fn word64(bytes: &[u8]) -> i64 {
    let mut buffer = [0_u8; 8];
    buffer.copy_from_slice(bytes);
    i64::from_le_bytes(buffer)
}

/// A duration in whole nanoseconds, saturating at `u64::MAX` (about 584 years).
fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

/// Nanoseconds as milliseconds, rounded to three decimals so a JSON line stays readable.
fn millis(nanos: u64) -> f64 {
    let value = nanos as f64 / 1_000_000.0;
    (value * 1_000.0).round() / 1_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_market_only_arm_differs_from_the_default_in_two_switches() {
        let on = Parameters::market_only(true);
        let off = Parameters::market_only(false);
        assert!(on.movement == off.movement && on.forage == off.forage);
        assert_ne!(on.trade, off.trade);
        assert!(!on.movement);
        assert!(!on.forage);
        assert_eq!(on.spawn, Spawn::Even);
        assert_eq!(on.archetype, Archetype::RealisticEarth.as_str());
        assert_eq!((on.seed, on.beings, on.ticks), (1, 1_000, 1_000));
    }

    #[test]
    fn impossible_parameters_are_refused_as_usage_errors() {
        for (parameters, fragment) in [
            (
                Parameters {
                    seed: 0,
                    ..Parameters::default()
                },
                "seed",
            ),
            (
                Parameters {
                    ticks: 0,
                    ..Parameters::default()
                },
                "ticks",
            ),
            (
                Parameters {
                    beings: 0,
                    ..Parameters::default()
                },
                "beings",
            ),
        ] {
            let error = parameters.validate().expect_err("refused");
            assert_eq!(error.exit(), crate::Exit::Usage);
            assert!(error.message().contains(fragment), "{}", error.message());
        }
        Parameters::default()
            .validate()
            .expect("the default is runnable");
    }

    #[test]
    fn spawn_names_round_trip_and_list_the_legal_set() {
        for spawn in [Spawn::Even, Spawn::Cold] {
            assert_eq!(Spawn::parse(spawn.as_str()).expect("parses"), spawn);
        }
        let error = Spawn::parse("arctic").expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(error.message().contains("even"), "{}", error.message());
        assert!(error.message().contains("cold"), "{}", error.message());
    }

    #[test]
    fn the_identity_notices_a_lost_being() {
        let mut report = sample_report();
        assert!(report.identity_holds());
        assert_eq!(report.identity(), "100 + 5 - 7 = 98");
        report.alive = 97;
        assert!(!report.identity_holds());
    }

    /// A report with no simulation behind it, for the arithmetic tests.
    fn sample_report() -> Report {
        Report {
            seed: 1,
            archetype: Archetype::RealisticEarth.as_str().to_owned(),
            beings: 100,
            ticks: 10,
            trade: false,
            movement: false,
            forage: false,
            spawn: Spawn::Even,
            layers: Layers::CensusOnly,
            systems: 17,
            nature_state_gate: true,
            locations: 14,
            alive: 98,
            births: 5,
            deaths: 7,
            alive_by_location: BTreeMap::new(),
            deaths_by_location: BTreeMap::new(),
            grain_by_location: BTreeMap::new(),
            shipped: 0,
            delivered: 0,
            burned: 0,
            levy: 0,
            tick: 10,
            state_hash: "0".repeat(64),
            events_kept: 0,
            events_peak: 0,
            events_archived: 0,
            archive_path: None,
            events_by_kind: BTreeMap::from([
                ("being.born".to_owned(), 5),
                ("being.died".to_owned(), 7),
                ("trade.clearing".to_owned(), 2),
            ]),
        }
    }

    #[test]
    fn the_json_line_carries_every_field_the_baseline_pins() {
        let report = sample_report();
        let line = report.to_json_string(false).expect("serialises");
        assert!(!line.contains('\n'));
        for key in [
            "\"alive\":98",
            "\"births\":5",
            "\"deaths\":7",
            "\"identity\":\"100 + 5 - 7 = 98\"",
            "\"state_hash\"",
            "\"deaths_by_location\"",
            "\"transport\"",
            "\"spawn\":\"even\"",
            "\"events_kept\"",
            "\"events_peak\"",
            "\"events_archived\":0",
            "\"archive_path\":null",
            "\"layers\":\"census-only\"",
            "\"nature_registered\":false",
            "\"nature_events\":0",
            "\"events_by_kind\"",
        ] {
            assert!(line.contains(key), "{key} missing from {line}");
        }
    }

    #[test]
    fn the_layers_add_exactly_what_they_name() {
        let core = registry_with_layers(true, true, Layers::CensusOnly).expect("valid");
        let nature = registry_with_layers(true, true, Layers::WithNature).expect("valid");
        let wide = registry_with_layers(true, true, Layers::WithNatureAndLaw).expect("valid");
        // Every shipped id outside ABSENT_SYSTEM_IDS, minus the four optional layer systems
        // (18/19 nature, 20/21 law), with movement and trade both switched on.
        assert_eq!(core.len(), 32);
        // The natural layer is the two systems `--nature on` adds, and nothing else.
        assert_eq!(nature.len(), core.len() + 2);
        // The law/information layer is the other two.
        assert_eq!(wide.len(), nature.len() + 2);
        assert!(Layers::default() == Layers::WithNature);
        assert!(Layers::default().includes_nature());
        assert!(!Layers::CensusOnly.includes_nature() && !Layers::CensusOnly.includes_law());
        assert!(Layers::WithNature.includes_nature() && !Layers::WithNature.includes_law());
        assert!(
            Layers::WithNatureAndLaw.includes_nature() && Layers::WithNatureAndLaw.includes_law()
        );
        assert_eq!(Layers::WithNature.as_str(), "with-nature");
    }

    /// The tripwire G4 asks for: the census registry must be the shipped batch minus a list this
    /// tool names, and nothing else. A system added to `world-sim` changes the shipped count and
    /// fails here until someone decides whether the census runs it.
    #[test]
    fn the_census_registry_is_the_shipped_batch_minus_this_list() {
        let shipped: BTreeSet<u16> = world_sim::systems::ALL_META
            .iter()
            .map(|meta| meta.id.get())
            .collect();
        let absent: BTreeSet<u16> = ABSENT_SYSTEM_IDS.into_iter().collect();
        assert!(
            absent.is_subset(&shipped),
            "ABSENT_SYSTEM_IDS names an id world-sim does not ship: {absent:?} vs {shipped:?}"
        );
        assert_eq!(
            shipped.len(),
            ABSENT_SYSTEM_IDS.len() + 36,
            "world-sim shipped a system this tool has not classified as `absent` (ids \
             {ABSENT_SYSTEM_IDS:?}) or as kept: the mandatory batch, movement(3), trade(17), \
             nature(18,19), law(20,21) and every post-baseline system (38, 39, 43, 44, 45, 46, 47, 48, 49, 50, 51, 53, 54, 55, 56). \
             Decide which it is, then update this count."
        );
        // With every switch on, the census must register exactly what is left.
        let widest = registry_with_layers(true, true, Layers::WithNatureAndLaw).expect("valid");
        let kept: BTreeSet<u16> = widest
            .systems()
            .map(|system| system.meta().id.get())
            .collect();
        let expected: BTreeSet<u16> = shipped.difference(&absent).copied().collect();
        assert_eq!(
            kept, expected,
            "the census registry and the shipped batch disagree outside ABSENT_SYSTEM_IDS"
        );
    }

    #[test]
    fn the_event_histogram_keeps_nature_events_separate() {
        let report = sample_report();
        assert_eq!(report.events_total(), 14);
        assert_eq!(report.nature_events(), 0);
        assert!(!report.nature_layers_running());

        let mut wider = sample_report();
        wider.layers = Layers::WithNature;
        wider
            .events_by_kind
            .insert("nature.predation".to_owned(), 3);
        wider
            .events_by_kind
            .insert("nature.weather.extreme".to_owned(), 1);
        assert_eq!(wider.nature_events(), 4);
        assert_eq!(wider.events_total(), 18);
        assert!(wider.nature_layers_running());

        // The two gates are independent: a closed state gate silences the layer even when the
        // registry carries it.
        let mut closed = wider.clone();
        closed.nature_state_gate = false;
        assert!(!closed.nature_layers_running());
    }

    #[test]
    fn the_timing_object_carries_the_rate_and_the_tick_distribution() {
        let measured = Measured {
            report: sample_report(),
            timing: Timing {
                setup_ns: 1_000_000_000,
                ticks_ns: 2_000_000_000,
                summarise_ns: 500_000,
                total_ns: 3_000_500_000,
                tick_min_ns: 100_000_000,
                tick_p50_ns: 200_000_000,
                tick_p95_ns: 400_000_000,
                tick_max_ns: 500_000_000,
            },
        };
        // Ten ticks in two seconds is five ticks a second, 200 ms each.
        assert!((measured.ticks_per_second() - 5.0).abs() < 1e-9);
        assert!((measured.mean_ms_per_tick() - 200.0).abs() < 1e-9);

        assert!(measured.json(false).get("timing").is_none());
        let timed = measured.json(true);
        let timing = timed.get("timing").expect("timing object");
        assert!((timing["ticks_per_second"].as_f64().expect("number") - 5.0).abs() < 1e-9);
        assert!((timing["tick_ms"]["max"].as_f64().expect("number") - 500.0).abs() < 1e-9);
        assert!(
            measured
                .to_json_string(false, true)
                .expect("serialises")
                .contains("\"timing\"")
        );
    }
}
