//! The JOB-0017 population gate.
//!
//! Four claims, in the order the risks matter:
//!
//! 1. **Determinism is exact.** Two runs of the same parameters produce the same report and
//!    the same `state_hash`. If this ever fails, no other number below means anything, so it
//!    is asserted with `==` and no tolerance.
//! 2. **The counts are still the counts.** Every arm lands inside the bands committed in
//!    `baseline.json`, each band carrying its own stated reason. The two market-only arms
//!    (trade off, trade on) inherit the file-level bands; the two arms that open the walking
//!    channel carry their own, because a band wide enough for the full world would be blind on
//!    the market-only ablation.
//! 3. **The structure the numbers were cited for still holds.** Deaths stay on the cold
//!    frontier, and the trade arm still saves lives there. JOB-0014's decision ("the trade
//!    slice is worth building because it moves 706 → 759") is exactly this claim.
//! 4. **The baseline documents itself.** Every tolerance has a reason, every arm is present and
//!    the parameters in the baseline are the ablation it says they are.
//! 5. **The world does not pack itself into one settlement.** JOB-0023 removed the feedback loop
//!    that put 99.96% of the population on one site; the ceiling that keeps it removed is
//!    universal (every arm), because a pile-up is a shape of the world, not of one ablation.
//!
//! The whole file measures each arm twice and caches the results, so `cargo test` runs the
//! census eight times (~11 s per run on the reference machine for the market-only arms, more
//! for the ones that walk) rather than eighteen.
//!
//! Run it through `just test-population`, which sets a private target directory and reports
//! the elapsed time; or directly:
//!
//! ```text
//! cargo test --manifest-path tests/population/Cargo.toml -- --nocapture
//! ```

use std::collections::BTreeMap;
use std::sync::OnceLock;

use population_baseline::{describe, settlement_share, violations, Baseline, ARMS};
use worldctl::census::Report;

/// Every arm measured twice, for the whole test binary.
struct Runs {
    /// The committed baseline these runs are judged against.
    baseline: Baseline,
    /// `arm name → [first run, second run]`.
    arms: BTreeMap<&'static str, [Report; 2]>,
}

/// Measures every arm twice, once per process.
fn runs() -> &'static Runs {
    static RUNS: OnceLock<Runs> = OnceLock::new();
    RUNS.get_or_init(|| {
        let baseline = Baseline::load();
        let mut arms = BTreeMap::new();
        for arm in ARMS {
            let first = baseline.measure(arm);
            let second = baseline.measure(arm);
            arms.insert(arm, [first, second]);
        }
        Runs { baseline, arms }
    })
}

/// The first run of `arm`.
fn measured(arm: &'static str) -> &'static Report {
    &runs().arms[arm][0]
}

#[test]
fn two_runs_of_the_same_seed_are_bit_identical() {
    let runs = runs();
    for arm in ARMS {
        let [first, second] = &runs.arms[arm];
        // The evidence line: printed unconditionally so `--nocapture` shows both digests and
        // a reviewer can see they are the same string, not merely "close".
        println!("{}", describe(&format!("{arm}/run1"), first));
        println!("{}", describe(&format!("{arm}/run2"), second));

        assert_eq!(
            first.state_hash, second.state_hash,
            "{arm}: the same seed produced two different state hashes — the simulation is not \
             deterministic, so no count measured from it can be trusted"
        );
        // 归档目录是每次运行新建的临时目录（`worldctl-census-<pid>-<nonce>`），它的路径不属于
        // 世界，两跑必然不同。比之前先抹掉它——**只抹这一个字段**，其余逐字段比较照旧。
        let mut first_without_path = first.clone();
        let mut second_without_path = second.clone();
        first_without_path.archive_path = None;
        second_without_path.archive_path = None;
        assert_eq!(
            first_without_path, second_without_path,
            "{arm}: the same seed produced two different reports (hash matched, counts did not)"
        );
    }
}

#[test]
fn every_arm_stays_inside_the_committed_baseline_bands() {
    let runs = runs();
    let tolerance = &runs.baseline.tolerance;
    let mut failures = Vec::new();

    for arm in ARMS {
        let report = measured(arm);
        let baseline = runs.baseline.arm(arm);
        println!("{}", describe(arm, report));
        println!(
            "{arm}/baseline: alive={} births={} deaths={} state_hash={}",
            baseline.alive, baseline.births, baseline.deaths, baseline.state_hash
        );
        println!(
            "{arm}/provenance: measured hash is {} the recorded hash",
            if report.state_hash == baseline.state_hash {
                "BIT-IDENTICAL to"
            } else {
                "different from"
            }
        );
        failures.extend(
            violations(report, baseline, tolerance)
                .into_iter()
                .map(|line| format!("{arm}: {line}")),
        );
    }

    assert!(
        failures.is_empty(),
        "population baseline drift ({} problem(s)):\n{}\n\
         \n\
         The bands and their reasons live in tests/population/baseline.json. If the change \
         that moved these numbers is intended, update the baseline in the same commit and say \
         which design decision moved it; if it is not intended, the cause is in world-sim.",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn the_trade_slice_still_saves_lives_on_the_cold_frontier() {
    let runs = runs();
    let tolerance = &runs.baseline.tolerance;
    let off = measured("trade_off");
    let on = measured("trade_on");

    let alive_gain = i64::from(on.alive) - i64::from(off.alive);
    println!(
        "trade effect: alive {} → {} ({alive_gain:+}), deaths {} → {}, frontier deaths {} → {}",
        off.alive,
        on.alive,
        off.deaths,
        on.deaths,
        frontier_deaths(off, tolerance),
        frontier_deaths(on, tolerance)
    );
    assert!(
        alive_gain >= tolerance.trade_alive_delta_min,
        "trade no longer saves the population it was built for: alive {} → {} ({alive_gain:+}), \
         baseline expects at least {:+} — {}",
        off.alive,
        on.alive,
        tolerance.trade_alive_delta_min,
        tolerance.trade_alive_reason
    );

    let off_frontier = f64::from(frontier_deaths(off, tolerance));
    let on_frontier = f64::from(frontier_deaths(on, tolerance));
    let reduction = (1.0 - on_frontier / off_frontier) * 100.0;
    println!(
        "frontier reduction: {off_frontier} → {on_frontier} deaths ({reduction:.1}%), \
         expected at least {:.1}%",
        tolerance.frontier_deaths_reduction_percent
    );
    assert!(
        reduction >= tolerance.frontier_deaths_reduction_percent,
        "trade cuts fewer frontier deaths than the baseline claims: {off_frontier} → \
         {on_frontier} ({reduction:.1}%), expected at least {:.1}% — {}",
        tolerance.frontier_deaths_reduction_percent,
        tolerance.frontier_reduction_reason
    );

    let off_tundra = tundra_deaths(off);
    let on_tundra = tundra_deaths(on);
    let tundra_reduction = (1.0 - f64::from(on_tundra) / f64::from(off_tundra)) * 100.0;
    println!(
        "tundra reduction: {off_tundra} → {on_tundra} deaths ({tundra_reduction:.1}%), \
         expected at least {:.1}%",
        tolerance.tundra_deaths_reduction_percent
    );
    assert!(
        tundra_reduction >= tolerance.tundra_deaths_reduction_percent,
        "the tundra is where JOB-0014 measured the trade slice: {off_tundra} → {on_tundra} \
         deaths ({tundra_reduction:.1}%), expected at least {:.1}% — {}",
        tolerance.tundra_deaths_reduction_percent,
        tolerance.tundra_reason
    );
}

#[test]
fn the_baseline_documents_the_ablation_it_claims() {
    let runs = runs();
    let baseline = &runs.baseline;

    for arm in ARMS {
        assert!(
            baseline.arms.contains_key(arm),
            "baseline.json is missing the {arm} arm; all four arms are required, because the \
             trade decision is a comparison between two of them and JOB-0023 is quoted for a third"
        );
    }
    for arm in ARMS {
        let parameters = baseline.parameters(arm);
        let recorded = baseline.arm(arm);
        assert_eq!(parameters.trade, recorded.trade, "{arm}: trade switch");
        assert_eq!(
            parameters.movement, recorded.movement,
            "{arm}: movement switch — the arm must run the switch it is labelled with"
        );
        assert_eq!(
            parameters.forage, recorded.forage,
            "{arm}: forage switch — the arm must run the switch it is labelled with"
        );
        assert_eq!(
            (parameters.seed, parameters.beings, parameters.ticks),
            (1, 1_000, 1_000),
            "{arm}: the committed baseline is measured at seed 1, 1,000 beings, 1,000 ticks"
        );
        assert_eq!(parameters.archetype, "realistic_earth", "{arm}: archetype");
    }

    // The JOB-0014 ablation: both arms are market-only, otherwise trade is not the only food
    // channel and the 706 → 759 comparison means nothing.
    for arm in ["trade_off", "trade_on"] {
        let recorded = baseline.arm(arm);
        assert!(
            !recorded.movement && !recorded.forage,
            "{arm}: the market-only ablation must close movement and forage, otherwise trade is \
             not the only food channel and the comparison means nothing"
        );
    }
    // The arm JOB-0023 rewrote: walking open, standing crop still closed.
    let walking = baseline.arm("movement_on");
    assert!(
        walking.trade && walking.movement && !walking.forage,
        "movement_on must open exactly the walking channel (trade on, movement on, forage off)"
    );
    // The arm the repository quotes as "859 alive / 6 births / 147 deaths".
    let live = baseline.arm("world_live");
    assert!(
        live.trade && live.movement && live.forage,
        "world_live must open every food channel (trade, movement and forage on)"
    );

    let off = baseline.arm("trade_off");
    let on = baseline.arm("trade_on");
    assert!(
        !off.trade && on.trade,
        "trade_off/trade_on are labelled correctly"
    );
    assert_eq!(
        off.transport.shipped, 0,
        "with trade off nothing is shipped"
    );
    assert!(on.transport.shipped > 0, "with trade on grain is shipped");

    // A tolerance with no stated reason is an unexplained number: refuse it.
    for (field, reason) in [
        ("alive_percent", &baseline.tolerance.alive_reason),
        ("births_absolute", &baseline.tolerance.births_reason),
        ("deaths_percent", &baseline.tolerance.deaths_reason),
        (
            "location_deaths_absolute",
            &baseline.tolerance.location_deaths_reason,
        ),
        ("transport_percent", &baseline.tolerance.transport_reason),
        ("grain_absolute", &baseline.tolerance.grain_reason),
        (
            "frontier_share_percent",
            &baseline.tolerance.frontier_reason,
        ),
        (
            "outside_frontier_absolute",
            &baseline.tolerance.outside_frontier_reason,
        ),
        (
            "trade_alive_delta_min",
            &baseline.tolerance.trade_alive_reason,
        ),
        (
            "frontier_deaths_reduction_percent",
            &baseline.tolerance.frontier_reduction_reason,
        ),
        (
            "tundra_deaths_reduction_percent",
            &baseline.tolerance.tundra_reason,
        ),
    ] {
        assert!(
            reason.len() >= 40,
            "tolerance {field} has no usable reason ({reason:?}); every band must say what it \
             absorbs and what it still catches"
        );
    }
    assert_eq!(
        baseline.tolerance.frontier_locations.len(),
        6,
        "the cold frontier is six locations (two ice-cap, two tundra, two continental-dry sites)"
    );
    assert!(
        baseline.tolerance.settlement_reason.len() >= 40,
        "the settlement ceiling has no usable reason ({:?}); it must say what the pile-up looked \
         like before JOB-0023 and what the fix bought",
        baseline.tolerance.settlement_reason
    );

    // A per-arm band with no stated reason is the same defect as a file-level one.
    for arm in ARMS {
        let Some(bands) = baseline.arm(arm).bands.as_ref() else {
            continue;
        };
        for (field, reason) in [
            ("alive_percent", &bands.alive_reason),
            ("births_absolute", &bands.births_reason),
            ("deaths_percent", &bands.deaths_reason),
            ("location_deaths_absolute", &bands.location_deaths_reason),
            ("transport_percent", &bands.transport_reason),
            ("grain_absolute", &bands.grain_reason),
        ] {
            assert!(
                reason.len() >= 40,
                "{arm}: band {field} has no usable reason ({reason:?}); every band must say what \
                 it absorbs and what it still catches"
            );
        }
    }
}

#[test]
fn the_market_only_arms_still_produce_their_recorded_hashes() {
    // The hard guardrail from the contract: widening the harness must not change what the two
    // pre-existing arms measure. The band check below is a tolerance; this one is exact, because
    // a tool that changes its own measurement is indistinguishable from a world that changed.
    for arm in ["trade_off", "trade_on"] {
        let report = measured(arm);
        let recorded = runs().baseline.arm(arm);
        assert_eq!(
            report.state_hash, recorded.state_hash,
            "{arm}: the recorded hash is {} but this harness measured {}; the arm's switches or \
             the census registry changed, so every number quoted from the JOB-0014 ablation is \
             now measuring a different world",
            recorded.state_hash, report.state_hash
        );
        assert_eq!(
            (report.alive, report.births, report.deaths),
            (recorded.alive, recorded.births, recorded.deaths),
            "{arm}: the recorded counts are {} / {} / {} but this harness measured {} / {} / {}",
            recorded.alive,
            recorded.births,
            recorded.deaths,
            report.alive,
            report.births,
            report.deaths
        );
    }
}

#[test]
fn a_pile_up_is_reported_by_the_gate_and_not_only_by_this_file() {
    // The settlement ceiling only protects anything if `violations` — the function the band test
    // runs — actually consults it. This asserts the wiring, by asking for a report to be judged
    // against a ceiling that today's world would break: `world_live` puts 11.53% of its survivors
    // in one site, so a 5% ceiling must produce a settlement line naming the site.
    let baseline = &runs().baseline;
    let report = measured("world_live");
    let mut strict = baseline.tolerance.clone();
    strict.settlement_share_percent = 5.0;
    let lines = violations(report, baseline.arm("world_live"), &strict);
    let settlement: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with("settlement:"))
        .collect();
    // Several sites can tie for the top, and which one the gate names is its business; what this
    // test insists on is that the line names a site that really holds that many survivors.
    let fullest = report
        .alive_by_location
        .values()
        .copied()
        .max()
        .expect("the arm has survivors");
    let topped: Vec<&String> = report
        .alive_by_location
        .iter()
        .filter(|(_, count)| **count == fullest)
        .map(|(name, _)| name)
        .collect();
    let share = 100.0 * f64::from(fullest) / f64::from(report.alive.max(1));
    assert!(
        share > strict.settlement_share_percent,
        "this test needs a world that breaks the ceiling it imposes: the fullest site holds \
         {share:.2}% against a {:.2}% ceiling",
        strict.settlement_share_percent
    );
    assert_eq!(
        settlement.len(),
        1,
        "a ceiling the world breaks must report exactly one settlement problem, got \
         {settlement:?} out of {lines:?}"
    );
    assert!(
        topped
            .iter()
            .any(|name| settlement[0].contains(name.as_str())),
        "the settlement line must name a site holding {fullest} survivors ({topped:?}), \
         got {settlement:?}"
    );
}

#[test]
fn no_band_is_wider_than_the_claim_it_guards() {
    // A tolerance can always be widened until it passes — that is the failure mode this file
    // exists to make impossible to commit quietly. These ceilings are deliberately looser than
    // every committed width (the widest alive band is 3.0%, the widest deaths band 16.0%) and
    // still far tighter than the regressions they must catch: JOB-0023's pile-up moved alive by
    // +147%, and losing the breeding gate moved deaths by -100%.
    let baseline = &runs().baseline;
    let mut checked = 0_usize;
    for arm in ARMS {
        let bands = baseline
            .arm(arm)
            .bands
            .clone()
            .unwrap_or_else(|| baseline.tolerance.bands());
        for (field, value, ceiling) in [
            ("alive_percent", bands.alive_percent, 5.0),
            ("births_absolute", f64::from(bands.births_absolute), 8.0),
            ("deaths_percent", bands.deaths_percent, 20.0),
            (
                "location_deaths_absolute",
                f64::from(bands.location_deaths_absolute),
                32.0,
            ),
            ("transport_percent", bands.transport_percent, 10.0),
            ("grain_percent", bands.grain_percent, 20.0),
            ("grain_absolute", bands.grain_absolute as f64, 64.0),
        ] {
            assert!(
                value <= ceiling,
                "{arm}: band {field} is {value}, wider than the {ceiling} a gate may ever use — \
                 a band this wide cannot catch the regression it claims to guard, so it is a \
                 green light, not a tolerance"
            );
            checked += 1;
        }
    }
    assert_eq!(
        checked,
        ARMS.len() * 7,
        "every arm is checked on every band"
    );
    assert!(
        baseline.tolerance.settlement_share_percent <= 20.0,
        "the settlement ceiling is {}%, wider than the 20% this gate may ever use",
        baseline.tolerance.settlement_share_percent
    );
}

#[test]
fn the_world_does_not_pack_itself_into_one_settlement() {
    for arm in ARMS {
        let report = measured(arm);
        let share = settlement_share(report).unwrap_or(0.0);
        let largest = report
            .alive_by_location
            .iter()
            .max_by_key(|(_, count)| **count)
            .map(|(name, count)| format!("{name} ({count})"))
            .unwrap_or_else(|| "nowhere".to_owned());
        println!(
            "{arm}/settlement: largest site {largest} = {share:.2}% of {} survivors",
            report.alive
        );
        assert!(
            share <= runs().baseline.tolerance.settlement_share_percent,
            "{arm}: the largest settlement holds {share:.2}% of the survivors, above the {:.1}% \
             ceiling — this is the shape JOB-0023 removed (99.96% on one site), not a number to \
             re-baseline: {}",
            runs().baseline.tolerance.settlement_share_percent,
            runs().baseline.tolerance.settlement_reason
        );
    }
}

/// Deaths on the committed cold frontier, for one report.
fn frontier_deaths(report: &Report, tolerance: &population_baseline::Tolerance) -> u32 {
    tolerance
        .frontier_locations
        .iter()
        .map(|name| report.deaths_by_location.get(name).copied().unwrap_or(0))
        .sum()
}

/// Deaths in the two tundra sites, the slice JOB-0014 measured most clearly.
fn tundra_deaths(report: &Report) -> u32 {
    report
        .deaths_by_location
        .iter()
        .filter(|(name, _)| name.starts_with("tundra"))
        .map(|(_, deaths)| *deaths)
        .sum()
}
