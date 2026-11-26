//! The `perf-baseline` binary: parse, measure, render, and map failures to exit codes.
//!
//! Exit codes are the contract's two classes: `2` when the command line is not usable, `1`
//! when a measurement could not be taken. Being over a performance budget is *not* a failure —
//! this recorder only reports (`jobs/JOB-0004-simulation-slice/contract.md` §6).

use std::process::ExitCode;

use perf_baseline::{HarnessError, Invocation, USAGE, cli, measure, report};

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("perf-baseline: {error}");
            if error.is_usage() {
                eprintln!();
                eprint!("{USAGE}");
            }
            ExitCode::from(error.exit_code())
        }
    }
}

fn run() -> Result<ExitCode, HarnessError> {
    let arguments = std::env::args().skip(1).collect::<Vec<String>>();
    match cli::parse(arguments)? {
        Invocation::Help => {
            print!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        Invocation::Run(options) => {
            if cfg!(debug_assertions) {
                eprintln!(
                    "perf-baseline: WARNING: this is a debug build (cfg!(debug_assertions)); \
                     debug timings are meaningless, so the `budget` line is omitted. \
                     Re-run with --release for real numbers."
                );
            }
            let measurement = measure::measure(&options)?;
            if !measurement.reproducibility.reproducible {
                return Err(HarnessError::NotReproducible(format!(
                    "--runs {} disagreed: {}",
                    measurement.reproducibility.runs,
                    measurement.reproducibility.mismatches.join("; ")
                )));
            }
            let text = report::render(&measurement, options.format).map_err(|error| {
                HarnessError::SelfCheck(format!("could not render the report: {error}"))
            })?;
            print!("{text}");
            Ok(ExitCode::SUCCESS)
        }
    }
}
