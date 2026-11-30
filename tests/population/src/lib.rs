//! The asserted side of the population measurement: a committed baseline, the tolerances it
//! is judged against, and the checks that turn "JOB-0014 measured 706 → 759" into something a
//! gate can re-derive.
//!
//! # Why this exists
//!
//! JOB-0008 recorded `691 alive / 18 births / 327 deaths` and JOB-0014 recorded `706 → 759`
//! under trade, and both were argued from a harness that never entered the repository
//! (JOB-0008 §7 admits its numbers cannot be reproduced by a gate). Several later design
//! decisions cite those figures. This crate is the repair: [`worldctl::census::run`] produces
//! the numbers as a structure, `baseline.json` pins the ones the repository believes, and the
//! tests in `tests/baseline.rs` assert that a fresh run still lands inside the committed
//! tolerance bands.
//!
//! # What is asserted, and how hard
//!
//! * **Determinism — exact.** Two runs of the same parameters must produce the same
//!   `state_hash` and the same counts. No tolerance: either the simulation is deterministic or
//!   the measurement is worthless as evidence. (This is the only exact assertion.)
//! * **Counts — tolerance.** `alive`, `births`, `deaths` and the per-location death
//!   distribution are compared against the baseline with bands whose size and justification
//!   live in `baseline.json` next to the numbers. The bands must be wide enough that a
//!   re-tuned constant (hunger rung, energy rung, a levy rate) does not fail the gate, and
//!   narrow enough that "trade stopped mattering" or "the famine tripled" does.
//! * **Structure — qualitative.** Deaths must stay concentrated on the cold frontier, and the
//!   trade arm must keep cutting frontier deaths roughly in half. This is the design claim the
//!   numbers were cited for, and it survives any reasonable re-tuning.
//!
//! `state_hash` against the *committed* baseline is deliberately **not** a hard gate: any
//! legitimate constant change moves the full-state digest, and failing on that is exactly the
//! "red on an unrelated change" that requirement 3 forbids. It is printed instead, so a
//! reviewer can see whether the run is bit-identical to the recorded one (as it is today) or
//! merely inside the bands.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use worldctl::census::{Layers, Parameters, Report, Spawn};

/// One arm of the ablation: the same world with `TradeSystem` in or out of the registry.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Arm {
    /// Whether `TradeSystem` was in the registry for this arm.
    pub trade: bool,
    /// Whether `MovementSystem` was in the registry for this arm.
    #[serde(default)]
    pub movement: bool,
    /// Whether the standing crop was left in place for this arm.
    #[serde(default)]
    pub forage: bool,
    /// Whether the natural layer was registered for this arm.
    ///
    /// `false` is the historical measurement: `Layers::CensusOnly`, the registry every population
    /// number before JOB-0069 was taken in. `true` measures `Layers::WithNature`, which is the
    /// registry `app-api` has always opened a session with.
    #[serde(default)]
    pub nature: bool,
    /// Bands specific to this arm; `None` means "judge it against the file-level bands".
    #[serde(default)]
    pub bands: Option<Bands>,
    /// Living beings at the end of the run.
    pub alive: u32,
    /// `being.born` events.
    pub births: u32,
    /// `being.died` events.
    pub deaths: u32,
    /// Weights per location at the end of the run.
    pub locations: usize,
    /// The tick the run stopped at.
    pub tick: u64,
    /// The full-state digest this arm produced when the baseline was recorded.
    pub state_hash: String,
    /// Deaths per location name.
    pub deaths_by_location: BTreeMap<String, u32>,
    /// GRAIN stock per market location name.
    pub grain_by_location: BTreeMap<String, i64>,
    /// Transport totals summed out of every `trade.clearing` event.
    pub transport: Transport,
}

/// The trade slice's transport counters.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Transport {
    /// Grains offered for carriage.
    pub shipped: i64,
    /// Grains that arrived.
    pub delivered: i64,
    /// `shipped - delivered`: what the road ate.
    pub burned: i64,
    /// Guild levy collected.
    pub levy: i64,
}

/// The world every arm is measured in, and the switches that define the ablation.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct World {
    /// Generator archetype.
    pub archetype: String,
    /// Generator seed.
    pub seed: u64,
    /// Beings placed before the first tick.
    pub beings: u128,
    /// Ticks advanced.
    pub ticks: u64,
    /// Where the beings start (`even` or `cold`).
    pub spawn: String,
}

/// The numeric bands one arm is judged against, each with the reason it has that width.
///
/// A single file-level set cannot describe four arms: the full-population arm has three times
/// the births and half the deaths of the market-only arm, so a band wide enough for
/// `world_live` would be blind on `trade_off`. Arms that carry their own [`Bands`] are judged by
/// them; arms without one fall back to [`Tolerance::bands`], which is the JOB-0017 set preserved
/// verbatim so the two original arms keep the widths they were argued at.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Bands {
    /// Allowed relative drift of `alive`, in percent.
    pub alive_percent: f64,
    /// Why that width.
    pub alive_reason: String,
    /// Allowed absolute drift of `births`.
    pub births_absolute: u32,
    /// Why that width.
    pub births_reason: String,
    /// Allowed relative drift of `deaths`, in percent.
    pub deaths_percent: f64,
    /// Why that width.
    pub deaths_reason: String,
    /// Allowed absolute drift of one location's death count.
    pub location_deaths_absolute: u32,
    /// Why that width.
    pub location_deaths_reason: String,
    /// Allowed relative drift of the transport counters, in percent.
    pub transport_percent: f64,
    /// Why that width.
    pub transport_reason: String,
    /// Allowed absolute drift of one market's GRAIN stock, in grams.
    pub grain_absolute: i64,
    /// Allowed relative drift of one market's GRAIN stock, in percent. The check allows
    /// `max(percent of the recorded stock, absolute)`; the two bounds exist because a percentage
    /// of a two-gram stock is noise.
    pub grain_percent: f64,
    /// Why that width.
    pub grain_reason: String,
}

/// The bands every measurement is judged against, each with the reason it has that width.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Tolerance {
    /// Allowed relative drift of `alive`, in percent.
    pub alive_percent: f64,
    /// Why that width: what it must absorb, and what it must still catch.
    pub alive_reason: String,
    /// Allowed absolute drift of `births`.
    pub births_absolute: u32,
    /// Why that width.
    pub births_reason: String,
    /// Allowed relative drift of `deaths`, in percent.
    pub deaths_percent: f64,
    /// Why that width.
    pub deaths_reason: String,
    /// Allowed absolute drift of one location's death count.
    pub location_deaths_absolute: u32,
    /// Why that width.
    pub location_deaths_reason: String,
    /// Allowed relative drift of the transport counters, in percent.
    pub transport_percent: f64,
    /// Why that width.
    pub transport_reason: String,
    /// Allowed absolute drift of one market's GRAIN stock, in grams (see the reason: a
    /// percentage band is meaningless on a two-gram stock).
    pub grain_absolute: i64,
    /// Allowed relative drift of one market's GRAIN stock, in percent.
    pub grain_percent: f64,
    /// Why the grain band is absolute-or-relative rather than purely relative.
    pub grain_reason: String,
    /// The largest share of the population any single location may hold, in percent.
    pub settlement_share_percent: f64,
    /// Why that ceiling: what the pile-up looked like before JOB-0023, and what the fix bought.
    pub settlement_reason: String,
    /// The six cold-frontier locations where the famine concentrates.
    pub frontier_locations: Vec<String>,
    /// The share of all deaths the frontier must still hold, in percent.
    pub frontier_share_percent: f64,
    /// Why the frontier claim is the one that must not drift.
    pub frontier_reason: String,
    /// The most deaths one location outside the cold frontier may record before it counts as a
    /// new famine geography (see the reason: a marginal location losing one or two beings is not
    /// a famine, a savanna losing dozens is).
    pub outside_frontier_absolute: u32,
    /// Why that allowance exists at all, and what it still catches.
    pub outside_frontier_reason: String,
    /// The smallest `trade_on - trade_off` gain in living beings the ablation must still show.
    pub trade_alive_delta_min: i64,
    /// Why that floor.
    pub trade_alive_reason: String,
    /// The smallest reduction of cold-frontier deaths the trade arm must still show, in percent.
    pub frontier_deaths_reduction_percent: f64,
    /// Why that floor.
    pub frontier_reduction_reason: String,
    /// The smallest reduction of tundra deaths the trade arm must still show, in percent.
    pub tundra_deaths_reduction_percent: f64,
    /// Why that floor.
    pub tundra_reason: String,
}

impl Tolerance {
    /// The file-level bands, used by every arm that does not carry its own.
    #[must_use]
    pub fn bands(&self) -> Bands {
        Bands {
            alive_percent: self.alive_percent,
            alive_reason: self.alive_reason.clone(),
            births_absolute: self.births_absolute,
            births_reason: self.births_reason.clone(),
            deaths_percent: self.deaths_percent,
            deaths_reason: self.deaths_reason.clone(),
            location_deaths_absolute: self.location_deaths_absolute,
            location_deaths_reason: self.location_deaths_reason.clone(),
            transport_percent: self.transport_percent,
            transport_reason: self.transport_reason.clone(),
            grain_absolute: self.grain_absolute,
            grain_percent: self.grain_percent,
            grain_reason: self.grain_reason.clone(),
        }
    }
}

/// The committed baseline file.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Baseline {
    /// The job that owns these numbers.
    pub job: String,
    /// What the file is for.
    pub reason: String,
    /// How the numbers were produced.
    pub measured_from: String,
    /// The world and the ablation switches.
    pub world: World,
    /// The bands.
    pub tolerance: Tolerance,
    /// The arms, keyed by their report name.
    pub arms: BTreeMap<String, Arm>,
}

/// The arm names `baseline.json` must carry, in the order they are reported.
///
/// `trade_off`/`trade_on` are the JOB-0014 market-only ablation. `movement_on` opens the walking
/// channel (the path JOB-0023 rewrote) and `world_live` opens everything, which is the
/// configuration the repository quotes as "859 alive / 6 births / 147 deaths".
///
/// `forage_only` (JOB-0054) is the fifth combination, and it is last on purpose: the four above
/// cross trade × movement × everything, so "eat what grows here without walking to it" was the one
/// channel no arm isolated. It is also the arm that shows why the isolation matters — see
/// `jobs/JOB-0054-cross-seed-scan/verification.md`.
pub const ARMS: [&str; 6] = [
    "trade_off",
    "trade_on",
    "movement_on",
    "world_live",
    "forage_only",
    "nature_live",
];

impl Baseline {
    /// Reads and parses `baseline.json` next to this crate's manifest.
    ///
    /// # Panics
    ///
    /// If the file is missing or malformed: a gate with no baseline is a broken gate, and a
    /// panic naming the path is the fastest way for the next person to see why.
    #[must_use]
    pub fn load() -> Self {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("baseline.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()))
    }

    /// The parameters that reproduce `arm`.
    ///
    /// # Panics
    ///
    /// If `arm` is not in the baseline; `ARMS` names the two that must be there.
    #[must_use]
    pub fn parameters(&self, arm: &str) -> Parameters {
        let recorded = self.arm(arm);
        let spawn = Spawn::parse(&self.world.spawn)
            .unwrap_or_else(|error| panic!("baseline.json spawn: {error}"));
        Parameters {
            seed: self.world.seed,
            beings: self.world.beings,
            ticks: self.world.ticks,
            trade: recorded.trade,
            movement: recorded.movement,
            forage: recorded.forage,
            spawn,
            archetype: self.world.archetype.clone(),
        }
    }

    /// The recorded arm named `name`.
    ///
    /// # Panics
    ///
    /// If the baseline does not carry that arm.
    #[must_use]
    pub fn arm(&self, name: &str) -> &Arm {
        self.arms.get(name).unwrap_or_else(|| {
            panic!(
                "baseline.json has no arm {name:?}; it carries {:?}",
                self.arms.keys().collect::<Vec<_>>()
            )
        })
    }

    /// Runs `arm` and returns what the current implementation measures.
    ///
    /// # Panics
    ///
    /// If the census refuses the parameters or the world cannot advance; both mean the
    /// measurement could not be taken at all, which is a gate failure, not a drift report.
    #[must_use]
    pub fn measure(&self, arm: &str) -> Report {
        // The registry is part of the arm, not a census default: `nature_live` measures the
        // shipped registry while the five ablations keep the one their bands were argued at.
        let layers = if self.arm(arm).nature {
            Layers::WithNature
        } else {
            Layers::CensusOnly
        };
        worldctl::census::run_with_layers(&self.parameters(arm), layers)
            .unwrap_or_else(|error| panic!("the census could not measure {arm}: {error}"))
    }
}

/// Every way `report` disagrees with `arm` outside `tolerance`, one line each.
///
/// Empty means "inside the committed bands". The lines carry measured value, baseline value,
/// absolute and relative delta and the allowed band, so a red build explains itself without
/// anyone re-running the census by hand.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn violations(report: &Report, arm: &Arm, tolerance: &Tolerance) -> Vec<String> {
    let mut failures = Vec::new();
    let fallback = tolerance.bands();
    let bands = arm.bands.as_ref().unwrap_or(&fallback);

    if report.trade != arm.trade {
        failures.push(format!(
            "trade: measured {}, baseline {} — the arm is a different ablation",
            report.trade, arm.trade
        ));
    }
    if report.locations != arm.locations {
        failures.push(format!(
            "locations: measured {}, baseline {} — the generated world changed shape",
            report.locations, arm.locations
        ));
    }
    if report.tick != arm.tick {
        failures.push(format!(
            "tick: measured {}, baseline {}",
            report.tick, arm.tick
        ));
    }
    if !report.identity_holds() {
        failures.push(format!(
            "identity: {} does not balance — a being was lost or invented",
            report.identity()
        ));
    }

    relative(
        &mut failures,
        "alive",
        i64::from(report.alive),
        i64::from(arm.alive),
        bands.alive_percent,
        &bands.alive_reason,
    );
    absolute(
        &mut failures,
        "births",
        i64::from(report.births),
        i64::from(arm.births),
        i64::from(bands.births_absolute),
        &bands.births_reason,
    );
    relative_u32(
        &mut failures,
        "deaths",
        report.deaths,
        arm.deaths,
        bands.deaths_percent,
        &bands.deaths_reason,
    );

    for (name, expected) in &arm.deaths_by_location {
        let measured = report.deaths_by_location.get(name).copied().unwrap_or(0);
        absolute(
            &mut failures,
            &format!("deaths_by_location[{name}]"),
            i64::from(measured),
            i64::from(*expected),
            i64::from(bands.location_deaths_absolute),
            &bands.location_deaths_reason,
        );
    }
    for name in report.deaths_by_location.keys() {
        if !arm.deaths_by_location.contains_key(name) {
            failures.push(format!(
                "deaths_by_location[{name}]: a location that had no baseline deaths now has {}",
                report.deaths_by_location[name]
            ));
        }
    }

    for (location, expected) in &arm.grain_by_location {
        let measured = report.grain_by_location.get(location).copied().unwrap_or(0);
        let delta = measured - expected;
        let allowed = ((*expected as f64).abs() * bands.grain_percent / 100.0)
            .max(bands.grain_absolute as f64);
        if (delta as f64).abs() > allowed {
            failures.push(format!(
                "grain_by_location[{location}]: measured {measured}, baseline {expected}, \
                 delta {delta:+}, allowed ±{allowed:.0} — {}",
                bands.grain_reason
            ));
        }
    }

    for (name, measured, expected) in [
        ("shipped", report.shipped, arm.transport.shipped),
        ("delivered", report.delivered, arm.transport.delivered),
        ("burned", report.burned, arm.transport.burned),
        ("levy", report.levy, arm.transport.levy),
    ] {
        relative(
            &mut failures,
            name,
            measured,
            expected,
            bands.transport_percent,
            &bands.transport_reason,
        );
    }

    failures.extend(frontier_violations(report, tolerance, arm));
    failures.extend(settlement_violations(report, tolerance));
    failures
}

/// The share of the population living in its largest settlement, in percent.
///
/// Returns `None` for an empty population, which the caller reports rather than comparing: a
/// share of nobody is not zero, it is unmeasured.
#[must_use]
pub fn settlement_share(report: &Report) -> Option<f64> {
    let largest = report.alive_by_location.values().copied().max()?;
    let total: u64 = report
        .alive_by_location
        .values()
        .map(|count| u64::from(*count))
        .sum();
    if total == 0 {
        return None;
    }
    // Ten thousandths of a percent, then back: keeps the comparison exact enough that a report
    // does not flicker across the band on floating-point summation order.
    let share = f64::from(largest) / total as f64 * 10_000.0;
    Some(share.round() / 100.0)
}

/// The anti-pile-up claim: no single location may hold most of the population.
///
/// JOB-0023 found the world packing 99.96% of its beings into one site and fixed the feedback
/// loop that did it; the fix left the largest settlement at 11.5% of the survivors. This check
/// is what keeps that fixed: it is deliberately universal (every arm, no arm-specific number),
/// because a pile-up is a shape of the world, not a property of one ablation.
#[must_use]
pub fn settlement_violations(report: &Report, tolerance: &Tolerance) -> Vec<String> {
    let mut failures = Vec::new();
    let Some(share) = settlement_share(report) else {
        failures.push("settlement: the run recorded no survivors to place".to_owned());
        return failures;
    };
    if share > tolerance.settlement_share_percent {
        // Name the site: "the largest site holds 99" is a number the reader has to re-derive,
        // and the name is the thing an investigation starts from. Ties break on the name so the
        // message is deterministic rather than map-order dependent.
        let (where_, largest) = report
            .alive_by_location
            .iter()
            .max_by(|left, right| left.1.cmp(right.1).then_with(|| right.0.cmp(left.0)))
            .map_or(("nowhere", 0), |(name, count)| (name.as_str(), *count));
        failures.push(format!(
            "settlement: {where_} holds {largest} of {} survivors ({share:.2}%), \
             baseline allows at most {:.1}% — {}",
            report.alive, tolerance.settlement_share_percent, tolerance.settlement_reason
        ));
    }
    failures
}

/// The structural claim: deaths concentrate on the cold frontier, and trade cuts them there.
///
/// This is checked per arm — the share of that arm's own deaths — because the "trade halves the
/// frontier death toll" claim is a comparison of the two arms, asserted in the test.
#[must_use]
pub fn frontier_violations(report: &Report, tolerance: &Tolerance, arm: &Arm) -> Vec<String> {
    let mut failures = Vec::new();
    let total: u32 = report.deaths_by_location.values().sum();
    if total == 0 {
        // 一场零死亡的运行是不是「坏测量」，要看**基线本来预期有没有死亡**：
        //
        // * 自然层臂（`arm.nature`）：`nature_world_system` 把每个地点的存量顶在饥饿线之上，
        //   零死亡就是测量本身（JOB-0069 的发现，记在 docs/11 §3.6）。
        // * **基线自己就记 0 死亡的臂**（`arm.deaths == 0`）：R9/R10 把食物按 1:1 重标之后，
        //   这些臂的粮足够养活所有人，零死亡是**预期结果**，不是坏测量。此时「死亡集中在冷区」
        //   这条主张没有死亡可算份额，于是不作主张——与自然层同一条道理。
        // * 其余情况（基线预期有死亡、实测却为 0）：那才是坏测量，照旧报红。
        //
        // 这不是放宽守卫：贸易臂的对照主张（trade_off 对 trade_on）由基线 deaths > 0 保住，
        // 一旦它测出 0 仍然会红。改的只是「别把食物充足导致的合法零死亡误判成坏测量」。
        if !arm.nature && arm.deaths > 0 {
            failures.push("frontier: the run recorded no deaths at all".to_owned());
        }
        return failures;
    }
    let on_the_frontier: u32 = tolerance
        .frontier_locations
        .iter()
        .map(|name| report.deaths_by_location.get(name).copied().unwrap_or(0))
        .sum();
    let share = f64::from(on_the_frontier) / f64::from(total) * 100.0;
    if share < tolerance.frontier_share_percent {
        failures.push(format!(
            "frontier share: {on_the_frontier}/{total} deaths ({share:.1}%) on the cold sites, \
             baseline expects at least {:.1}% — {}",
            tolerance.frontier_share_percent, tolerance.frontier_reason
        ));
    }
    // A new famine geography shows up as non-frontier locations losing people. The allowance is
    // absolute and tiny on purpose: one or two marginal deaths are noise, a savanna losing
    // dozens is the shape this check exists to catch.
    for (name, deaths) in &report.deaths_by_location {
        if !tolerance.frontier_locations.contains(name)
            && !name.starts_with("oceanic")
            && *deaths > tolerance.outside_frontier_absolute
        {
            failures.push(format!(
                "frontier: {name} recorded {deaths} deaths, more than the {} the baseline \
                 allows outside the cold frontier — {}",
                tolerance.outside_frontier_absolute, tolerance.outside_frontier_reason
            ));
        }
    }
    failures
}

/// A whole-number check against a percentage band.
fn relative_u32(
    failures: &mut Vec<String>,
    what: &str,
    measured: u32,
    expected: u32,
    percent: f64,
    reason: &str,
) {
    relative(
        failures,
        what,
        i64::from(measured),
        i64::from(expected),
        percent,
        reason,
    );
}

/// Appends one line if `measured` is outside `expected ± percent%`.
fn relative(
    failures: &mut Vec<String>,
    what: &str,
    measured: i64,
    expected: i64,
    percent: f64,
    reason: &str,
) {
    let allowed = (expected as f64).abs() * percent / 100.0;
    let delta = measured - expected;
    if (delta as f64).abs() <= allowed {
        return;
    }
    let share = if expected == 0 {
        0.0
    } else {
        delta as f64 / expected as f64 * 100.0
    };
    failures.push(format!(
        "{what}: measured {measured}, baseline {expected}, delta {delta:+} ({share:+.1}%), \
         allowed ±{percent:.1}% (±{allowed:.1}) — {reason}"
    ));
}

/// Appends one line if `measured` is outside `expected ± absolute`.
fn absolute(
    failures: &mut Vec<String>,
    what: &str,
    measured: i64,
    expected: i64,
    absolute: i64,
    reason: &str,
) {
    let delta = measured - expected;
    if delta.abs() <= absolute {
        return;
    }
    failures.push(format!(
        "{what}: measured {measured}, baseline {expected}, delta {delta:+}, \
         allowed ±{absolute} — {reason}"
    ));
}

/// A report as the multi-line block the determinism test prints, so a failure can be read
/// without re-running anything.
#[must_use]
pub fn describe(arm: &str, report: &Report) -> String {
    format!(
        "{arm}: alive={} births={} deaths={} identity=\"{}\" tick={} locations={} \
         state_hash={} deaths_by_location={} transport={}/{}/{}/{}",
        report.alive,
        report.births,
        report.deaths,
        report.identity(),
        report.tick,
        report.locations,
        report.state_hash,
        serde_json::to_string(&report.deaths_by_location).unwrap_or_else(|_| "?".to_owned()),
        report.shipped,
        report.delivered,
        report.burned,
        report.levy,
    )
}
