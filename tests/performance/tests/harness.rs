//! Integration tests for the `perf-baseline` recorder.
//!
//! They run the real binary (through `CARGO_BIN_EXE_perf-baseline`) with small numbers so the
//! whole file stays well under a minute, and they assert the parts of the contract that make the
//! report usable as evidence: the documented key set and order, reproducibility of the state
//! hashes, the validity of the inflated world, and exit code `2` for bad input.

use std::process::{Command, Output};

use serde_json::Value;

/// Runs the built binary with `arguments`.
fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_perf-baseline"))
        .args(arguments)
        .output()
        .expect("the harness binary must be runnable")
}

/// Runs the binary and returns stdout, asserting success.
fn run_ok(arguments: &[&str]) -> String {
    let output = run(arguments);
    assert!(
        output.status.success(),
        "expected success for {arguments:?}; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("stdout must be UTF-8")
}

/// Parses the JSONL report into `(key, value)` pairs, in stream order.
fn parse_report(stdout: &str) -> Vec<(String, Value)> {
    let mut lines = Vec::new();
    for line in stdout.lines().filter(|line| !line.trim().is_empty()) {
        let value: Value = serde_json::from_str(line)
            .unwrap_or_else(|error| panic!("line is not JSON: {error}\nline: {line}"));
        let object = value
            .as_object()
            .unwrap_or_else(|| panic!("each line must be an object: {line}"));
        assert_eq!(
            object.len(),
            1,
            "each line must have exactly one top-level key: {line}"
        );
        let (key, inner) = object.iter().next().expect("one entry");
        lines.push((key.clone(), inner.clone()));
    }
    lines
}

/// The documented key of the report, in order (mirrors `perf_baseline::JSON_LINE_ORDER`).
const LINE_ORDER: [&str; 12] = [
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

fn section<'a>(report: &'a [(String, Value)], key: &str) -> &'a Value {
    &report
        .iter()
        .find(|(name, _)| name == key)
        .unwrap_or_else(|| panic!("the report has no `{key}` line"))
        .1
}

#[test]
fn a_small_run_parses_and_carries_every_documented_key() {
    let stdout = run_ok(&["--beings", "50", "--ticks", "50"]);
    let report = parse_report(&stdout);

    let keys: Vec<&str> = report.iter().map(|(key, _)| key.as_str()).collect();
    // `budget` is only printed by a release build: the harness refuses to compare debug timings
    // against a target, so the line is absent under `cargo test` (debug) and present under
    // `cargo test --release`, which is what the contract requires for real numbers.
    let expected: Vec<&str> = if cfg!(debug_assertions) {
        LINE_ORDER
            .iter()
            .copied()
            .filter(|key| *key != "budget")
            .collect()
    } else {
        LINE_ORDER.to_vec()
    };
    assert_eq!(keys, expected, "documented JSONL order");

    // world
    let world = section(&report, "world");
    assert_eq!(world["archetype"], Value::from("realistic_earth"));
    assert_eq!(world["seed"], Value::from(1));
    assert_eq!(world["beings"], Value::from(50));
    assert!(world["locations"].as_u64().expect("locations") > 0);
    assert!(world["dataset_version"].as_u64().is_some());
    assert!(world["generator_version"].as_u64().is_some());
    assert!(
        world["content_hash"].as_str().expect("content_hash").len() == 64,
        "the content hash is a 32-byte blake3 hex"
    );

    // state_hash
    let hashes = section(&report, "state_hash");
    for key in ["tick_0", "final"] {
        let value = hashes[key].as_str().unwrap_or_else(|| panic!("{key}"));
        assert_eq!(value.len(), 64, "{key} must be lower-case blake3 hex");
        assert!(
            value
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_uppercase()),
            "{key} must be lower-case hex"
        );
    }
    assert_eq!(hashes["final_tick"], Value::from(50));

    // tick
    let tick = section(&report, "tick");
    let combined = &tick["combined"];
    for key in ["total_ms", "mean_ms", "p50_ms", "p99_ms", "max_ms"] {
        assert!(
            combined[key].as_f64().is_some(),
            "tick.combined.{key} must be a number"
        );
    }
    assert_eq!(combined["samples"], Value::from(50));
    assert!(tick["throughput_per_second"].is_null());
    assert!(combined["throughput_per_second"].as_f64().expect("rate") > 0.0);

    // systems
    let systems = section(&report, "systems");
    let rows = systems["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 52, "每个出货系统一行");
    for row in rows {
        assert!(
            row["name"].as_str().is_some_and(|name| name != "unknown"),
            "every shipped system must have a printable name: {row}"
        );
        assert!(row["stage"].as_str().is_some());
        assert!(row["cadence_ticks"].as_u64().is_some());
        assert!(row["mean_us"].as_f64().is_some());
        assert!(row["p99_us"].as_f64().is_some());
        assert!(row["events"].as_u64().is_some());
        assert!(row["mutations"].as_u64().is_some());
    }
    // Spot-check two rows whose id and cadence are load bearing elsewhere: the resource system
    // runs every 6 ticks, and `CognitionSystem` is the one whose id lives in `cognition`.
    let resource = rows
        .iter()
        .find(|row| row["name"] == "ResourceSystem")
        .expect("ResourceSystem row");
    assert_eq!(resource["id"], Value::from(4));
    assert_eq!(resource["cadence_ticks"], Value::from(6));
    let cognition = rows
        .iter()
        .find(|row| row["name"] == "CognitionSystem")
        .expect("CognitionSystem row");
    assert_eq!(cognition["id"], Value::from(15));

    // coverage
    let coverage = section(&report, "coverage");
    assert_eq!(coverage["systems_total"], Value::from(52));
    assert_eq!(coverage["systems_measured"], Value::from(52));
    assert_eq!(coverage["stages_total"], Value::from(9));
    assert_eq!(coverage["stages_measured"], Value::from(5));
    assert_eq!(
        coverage["c1_lod_10000_light_100_detail"],
        Value::from("not_modeled")
    );
    assert_eq!(coverage["c2_100000_planets"], Value::from("blocked"));
    assert_eq!(coverage["c3_72_hours"], Value::from("not_modeled"));

    // events
    let events = section(&report, "events");
    assert!(events["total"].as_u64().is_some());
    assert!(events["per_tick"]["mean"].as_f64().is_some());
    assert!(events["per_tick"]["p99"].as_u64().is_some());
    assert!(events["mutations_total"].as_u64().is_some());

    // snapshot
    let snapshot = section(&report, "snapshot");
    let payload = snapshot["payload_bytes"].as_u64().expect("payload_bytes");
    let container = snapshot["container_bytes"]
        .as_u64()
        .expect("container_bytes");
    assert!(payload > 0);
    assert_eq!(
        container,
        payload + 55,
        "the v1 container is a 55-byte header plus the payload"
    );
    assert_eq!(
        snapshot["payload_hash"].as_str().expect("payload hash"),
        hashes["final"].as_str().expect("final hash"),
        "the snapshot payload hash is the state hash"
    );

    // memory — the harness never invents a number
    assert_eq!(section(&report, "memory")["rss_peak_mib"], Value::Null);

    // budget — only a release build compares against the target
    if cfg!(debug_assertions) {
        assert!(
            !report.iter().any(|(key, _)| key == "budget"),
            "a debug build must refuse to print a budget verdict"
        );
    } else {
        let budget = section(&report, "budget");
        assert_eq!(budget["release_build"], Value::Bool(true));
        let stages = budget["stages"].as_array().expect("budget stages");
        assert_eq!(stages.len(), 8, "the eight budgeted stages from docs/10 §4");
        let measured: Vec<&Value> = stages
            .iter()
            .filter(|stage| stage["measured"] == Value::Bool(true))
            .collect();
        // Derived, not a literal: perf-baseline 批次 made the per-stage rows come from `ALL_META`, so
        // how many budgeted stages actually have systems is whatever the kernel says today.
        // Hardcoding it is exactly how this assertion went stale once already.
        let stages_with_systems = {
            let mut seen = std::collections::BTreeSet::new();
            for meta in &world_sim::systems::ALL_META {
                seen.insert(meta.stage);
            }
            seen.len()
        };
        assert_eq!(
            measured.len(),
            stages_with_systems,
            "every stage that ships systems must have a measured budget row"
        );
        for stage in measured {
            assert!(stage["within_budget"].is_boolean());
            assert!(stage["measured_p99_ms"].as_f64().is_some());
            assert!(stage["budget_ms"].as_f64().is_some());
        }
        for stage in stages
            .iter()
            .filter(|stage| stage["measured"] == Value::Bool(false))
        {
            assert_eq!(stage["measured_p99_ms"], Value::Null);
            assert_eq!(stage["within_budget"], Value::Null);
        }
        assert!(budget["tick"]["within_budget"].is_boolean());
    }

    // population + reproducibility + build
    let population = section(&report, "population");
    assert_eq!(population["beings"], Value::from(50));
    assert_eq!(population["alive_tick_0"], Value::from(50));
    assert!(population["inflation"].as_str().is_some());

    let reproducibility = section(&report, "reproducibility");
    assert_eq!(reproducibility["runs"], Value::from(1));
    assert_eq!(reproducibility["reproducible"], Value::Bool(true));

    let build = section(&report, "build");
    assert_eq!(
        build["debug_assertions"],
        Value::Bool(cfg!(debug_assertions))
    );
    assert_eq!(build["real_numbers"], Value::Bool(!cfg!(debug_assertions)));
}

#[test]
fn the_same_flags_twice_give_the_same_state_hash() {
    let arguments = ["--beings", "40", "--ticks", "40", "--seed", "7"];
    let first = parse_report(&run_ok(&arguments));
    let second = parse_report(&run_ok(&arguments));

    for key in ["tick_0", "final"] {
        assert_eq!(
            section(&first, "state_hash")[key],
            section(&second, "state_hash")[key],
            "{key} must be identical across processes"
        );
    }
    assert_eq!(
        section(&first, "events")["total"],
        section(&second, "events")["total"]
    );
    assert_eq!(
        section(&first, "events")["mutations_total"],
        section(&second, "events")["mutations_total"]
    );
    assert_eq!(
        section(&first, "snapshot")["payload_hash"],
        section(&second, "snapshot")["payload_hash"]
    );
}

#[test]
fn runs_mode_asserts_reproducibility_in_process() {
    let report = parse_report(&run_ok(&["--beings", "30", "--ticks", "30", "--runs", "2"]));
    let reproducibility = section(&report, "reproducibility");
    assert_eq!(reproducibility["runs"], Value::from(2));
    assert_eq!(reproducibility["reproducible"], Value::Bool(true));
    assert_eq!(
        reproducibility["mismatches"]
            .as_array()
            .expect("mismatches")
            .len(),
        0
    );
}

#[test]
fn the_reported_rss_is_echoed_back_verbatim() {
    let report = parse_report(&run_ok(&[
        "--beings",
        "20",
        "--ticks",
        "20",
        "--rss-peak-mib",
        "42.5",
    ]));
    assert_eq!(
        section(&report, "memory")["rss_peak_mib"],
        Value::from(42.5),
        "the wrapper's number is echoed, not recomputed"
    );
}

#[test]
fn the_inflated_world_has_exactly_the_requested_beings_with_valid_references() {
    use world_gen::Archetype;

    let built = perf_baseline::world::build(50, 1, Archetype::RealisticEarth).expect("builds");
    let state = &built.state;

    assert_eq!(state.society.beings.len(), 50);
    assert_eq!(built.facts.beings, 50);
    assert!(built.facts.locations > 0);
    assert!(
        built.facts.minted_beings > 0,
        "the generated world has too few beings, so the harness must have minted some"
    );

    let mut seen = std::collections::BTreeSet::new();
    for (key, being) in &state.society.beings {
        assert_eq!(*key, being.id, "the map key and the record id must agree");
        assert!(seen.insert(being.id), "duplicate being id {}", being.id);
        assert_eq!(being.id.kind(), world_domain::EntityKind::Being);
        assert!(being.id.counter() > 0);
        assert!(
            state.physical.locations.contains_key(&being.location),
            "being {} references a location that is not in the world",
            being.id
        );
        assert!((0..=10_000).contains(&being.hunger.get()));
        assert!((0..=10_000).contains(&being.energy.get()));
        assert!(being.alive);
    }
    assert_eq!(seen.len(), 50);

    perf_baseline::world::verify(state, 50).expect("the harness's own validator agrees");

    // Every location must still belong to a real region.
    for location in state.physical.locations.values() {
        assert!(state.physical.regions.contains_key(&location.region));
    }
}

#[test]
fn bad_input_exits_two_with_a_message_on_stderr() {
    let cases: &[&[&str]] = &[
        &["--beings", "0"],
        &["--ticks", "0"],
        &["--beings", "nope"],
        &["--ticks", "-1"],
        &["--seed", "0"],
        &["--runs", "0"],
        &["--archetype", "middle_earth"],
        &["--nonsense"],
        &["positional"],
        &["--beings"],
        &["--rss-peak-mib", "NaN"],
        &["--beings", "1000001"],
        &["--ticks=1000001"],
        &["--runs", "101"],
    ];
    for arguments in cases {
        let output = run(arguments);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{arguments:?} must exit 2, got {:?}\nstdout: {}\nstderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !output.stderr.is_empty(),
            "{arguments:?} must explain itself on stderr"
        );
        assert!(
            output.stdout.is_empty(),
            "{arguments:?} must not print a report when it refused the command line"
        );
    }
}

#[test]
fn help_exits_zero_and_lists_the_flags() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    for flag in [
        "--beings",
        "--ticks",
        "--seed",
        "--archetype",
        "--runs",
        "--json",
        "--human",
        "--rss-peak-mib",
    ] {
        assert!(text.contains(flag), "usage must mention {flag}:\n{text}");
    }
}

#[test]
fn the_human_format_prints_the_same_numbers_as_a_table() {
    let output = run(&["--beings", "20", "--ticks", "20", "--human"]);
    assert!(
        output.status.success(),
        "expected success; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("stdout must be UTF-8");
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Sections that are true in every profile.
    assert!(stdout.contains("perf-baseline"));
    assert!(stdout.contains("tick "), "the tick line must be there");
    assert!(stdout.contains("systems —"));
    assert!(stdout.contains("events:"));
    assert!(stdout.contains("snapshot:"));
    assert!(stdout.contains("population:"));
    assert!(stdout.contains("reproducible: true"));

    // The budget section is a release-only claim: a debug build refuses to present debug
    // timings as budget evidence, says so in the table, and warns on stderr. Both profiles
    // are asserted strictly, so neither behaviour can regress silently.
    if cfg!(debug_assertions) {
        assert!(
            !stdout.contains("budget (docs/10 §4)"),
            "a debug build must not print the budget section:\n{stdout}"
        );
        assert!(
            !stdout.contains("within") && !stdout.contains("OVER"),
            "a debug build must not print budget verdicts:\n{stdout}"
        );
        assert!(
            stdout.contains("budget: omitted"),
            "a debug build must explain the omission in the table:\n{stdout}"
        );
        assert!(
            stderr.contains("WARNING") && stderr.contains("debug build"),
            "a debug build must warn on stderr, got:\n{stderr}"
        );
    } else {
        assert!(
            stdout.contains("budget (docs/10 §4)"),
            "a release build must print the budget section:\n{stdout}"
        );
        assert!(
            stdout.contains("within") || stdout.contains("OVER"),
            "the budget table must carry a verdict:\n{stdout}"
        );
        assert!(
            !stderr.contains("WARNING"),
            "a release build must not warn about debug timings:\n{stderr}"
        );
    }
}
