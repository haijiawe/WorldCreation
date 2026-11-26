//! The `census` binary's contract, and the callable shape behind it.
//!
//! JOB-0008's population numbers came from a harness that printed them and was never
//! committed, so no gate could re-run them (its own §7 says so). The repair has two halves:
//! `worldctl::census::run` returns the counts as a [`Report`] tests can assert on, and the
//! `census` binary is a thin shell over it with the same stream discipline as the rest of
//! `worldctl`. Both halves are checked here, on a deliberately tiny world (8 beings, 5 ticks)
//! so this file stays in `cargo test --workspace`.
//!
//! The 1,000-tick baseline itself lives in `tests/population` (a separate workspace, run by
//! `just test-population`) because a one-minute measurement does not belong in every
//! `cargo test` run.

use std::process::Command;

use worldctl::census::{Parameters, Report, Spawn};

/// A world small enough to run in milliseconds, but with every field the real one has.
fn tiny() -> Parameters {
    Parameters {
        seed: 1,
        beings: 8,
        ticks: 5,
        ..Parameters::default()
    }
}

/// Runs the tiny census in-process.
fn measure(parameters: &Parameters) -> Report {
    worldctl::census::run(parameters).expect("the tiny census runs")
}

#[test]
fn the_report_is_a_structure_and_the_identity_balances() {
    let report = measure(&tiny());

    assert_eq!(report.seed, 1);
    assert_eq!(report.beings, 8);
    assert_eq!(report.ticks, 5);
    assert_eq!(report.tick, 5, "the run stops at the tick it was asked for");
    assert_eq!(
        report.locations, 14,
        "realistic_earth is two regions of seven climates × two sites"
    );
    assert_eq!(
        report.alive + report.deaths - report.births,
        u32::try_from(report.beings).expect("8 fits"),
        "beings + births - deaths = alive: {}",
        report.identity()
    );
    assert!(report.identity_holds());
    assert_eq!(
        report.state_hash.len(),
        64,
        "the determinism witness is a 32-byte hex digest: {}",
        report.state_hash
    );
    assert!(
        report
            .state_hash
            .chars()
            .all(|digit| digit.is_ascii_hexdigit()),
        "state_hash is lowercase hex: {}",
        report.state_hash
    );
    assert_eq!(
        report.alive_by_location.values().sum::<u32>(),
        report.alive,
        "every living being is in exactly one location"
    );
    assert_eq!(
        report.deaths_by_location.values().sum::<u32>(),
        report.deaths,
        "every dead being is counted once, at the location it died in"
    );
    // Markets are opened lazily by the market system, not at world generation: a location
    // that no being has reached yet has no grain ledger on tick 5. The invariant is that
    // every ledger belongs to a real location, never that every location has one.
    assert!(
        !report.grain_by_location.is_empty() && report.grain_by_location.len() <= report.locations,
        "grain_by_location has {} entries for {} locations",
        report.grain_by_location.len(),
        report.locations
    );
    assert_eq!(
        report.burned,
        report.shipped - report.delivered,
        "burned is defined as shipped - delivered"
    );
}

#[test]
fn the_same_parameters_are_bit_identical() {
    let first = measure(&tiny());
    let second = measure(&tiny());
    assert_eq!(
        first.state_hash, second.state_hash,
        "two runs of the same world produced different state hashes"
    );
    assert_eq!(
        first, second,
        "two runs of the same world produced different reports"
    );
}

#[test]
fn the_switches_actually_change_the_world() {
    let trade_off = measure(&Parameters {
        trade: false,
        ..tiny()
    });
    let trade_on = measure(&tiny());
    assert_eq!(trade_off.shipped, 0, "with trade off nothing is shipped");
    assert_eq!(trade_off.levy, 0, "with trade off no levy is taken");
    assert_ne!(
        trade_off.state_hash, trade_on.state_hash,
        "the trade switch changed nothing at all"
    );

    let cold = measure(&Parameters {
        spawn: Spawn::Cold,
        ..tiny()
    });
    assert_ne!(
        cold.state_hash, trade_on.state_hash,
        "the spawn switch changed nothing at all"
    );
    assert_eq!(
        cold.alive + cold.deaths - cold.births,
        u32::try_from(cold.beings).expect("8 fits"),
        "the cold spawn still balances: {}",
        cold.identity()
    );
}

#[test]
fn the_binary_writes_one_json_object_to_stdout_and_nothing_else() {
    let output = Command::new(env!("CARGO_BIN_EXE_census"))
        .args([
            "--seed", "1", "--beings", "8", "--ticks", "5", "--trade", "off", "--pretty",
        ])
        .output()
        .expect("could not spawn census");
    assert_eq!(
        output.status.code(),
        Some(0),
        "census must exit 0 on success"
    );
    assert!(
        output.stderr.is_empty(),
        "a successful run must not write to stderr, got {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let parsed: serde_json::Value =
        serde_json::from_str(&stdout).expect("stdout is one JSON object, not a line protocol");
    for key in [
        "seed",
        "archetype",
        "beings",
        "ticks",
        "trade",
        "movement",
        "forage",
        "spawn",
        "locations",
        "alive",
        "births",
        "deaths",
        "identity",
        "alive_by_location",
        "deaths_by_location",
        "grain_by_location",
        "transport",
        "tick",
        "state_hash",
    ] {
        assert!(
            parsed.get(key).is_some(),
            "stdout JSON is missing {key}: {stdout}"
        );
    }
    assert_eq!(parsed["beings"], 8);
    assert_eq!(parsed["ticks"], 5);
    assert_eq!(parsed["trade"], false);
}

#[test]
fn unusable_invocations_exit_two_and_keep_stdout_clean() {
    for arguments in [
        vec!["--beings", "0"],
        vec!["--ticks", "nonsense"],
        vec!["--spawn", "arctic"],
        vec!["--trade", "maybe"],
        vec!["--nonsense"],
        vec!["--seed"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_census"))
            .args(&arguments)
            .output()
            .expect("could not spawn census");
        assert_eq!(
            output.status.code(),
            Some(2),
            "{arguments:?} must be a usage error (exit 2)"
        );
        assert!(
            output.stdout.is_empty(),
            "{arguments:?} must not write a result to stdout, got {:?}",
            String::from_utf8_lossy(&output.stdout)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.starts_with("census: "),
            "{arguments:?} must explain itself on stderr, got {stderr:?}"
        );
    }
}

#[test]
fn help_names_the_exit_codes_and_the_defaults() {
    let output = Command::new(env!("CARGO_BIN_EXE_census"))
        .arg("--help")
        .output()
        .expect("could not spawn census");
    assert_eq!(output.status.code(), Some(0), "--help is not an error");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for fragment in [
        "--trade on|off",
        "--beings 1000",
        "1 the world contradicted itself",
        "2 unusable invocation",
    ] {
        assert!(
            stdout.contains(fragment),
            "--help is missing {fragment:?}: {stdout}"
        );
    }
}
