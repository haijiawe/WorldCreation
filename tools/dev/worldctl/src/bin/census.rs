//! `census` — the population/transport sampler JOB-0014 needs to prove the trade slice does
//! something to the food economy.
//!
//! The measurement lives in [`worldctl::census`]; this binary is only its command-line shell.
//! The split is deliberate: JOB-0008's `691 alive / 18 births / 327 deaths` baseline came from
//! a harness that was never committed, so no gate could re-run it. Here the numbers are a
//! function call ([`worldctl::census::run`]) with a committed baseline
//! (`tests/population/baseline.json`) asserted by `just test-population`, so a design decision
//! argued from these numbers can always be re-derived.
//!
//! ```text
//! cargo run -q -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 1000 --trade on
//! cargo run -q -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 1000 --trade off
//! ```
//!
//! The two runs differ in exactly one thing: whether `TradeSystem` is in the registry. Same
//! seed, same generator, same starting beings, same ticks. Whatever differs between the two
//! JSON lines is the trade slice's doing.
//!
//! # Stream discipline
//!
//! Like the rest of `worldctl`, stdout carries the result only: one compact JSON object (or one
//! pretty-printed object with `--pretty`) and nothing else. Diagnostics go to stderr.
//!
//! # Exit codes
//!
//! `0` success, `1` the world contradicted itself, `2` the invocation could not be carried out
//! (bad arguments, unknown archetype). See [`worldctl::ToolError`] for the crate-wide contract.

use std::process::ExitCode;

use worldctl::census::{Layers, Parameters, Spawn};

fn main() -> ExitCode {
    let invocation = match parse(std::env::args().skip(1)) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            println!("{}", help());
            return ExitCode::SUCCESS;
        }
        Err(error) => return fail(error),
    };

    match worldctl::census::run_measured(&invocation.parameters, invocation.layers) {
        Ok(measured) => match measured.to_json_string(invocation.pretty, invocation.timing) {
            Ok(line) => {
                println!("{line}");
                ExitCode::SUCCESS
            }
            Err(error) => fail(error),
        },
        Err(error) => fail(error),
    }
}

/// One parsed command line: the measurement parameters, which optional system batches to
/// register, and the two switches that change only what is printed.
struct Invocation {
    /// What to measure.
    parameters: Parameters,
    /// Which registry to measure it in. `--nature on` is the only way to leave
    /// [`Layers::CensusOnly`]; omitting the flag leaves it exactly where it has always been.
    layers: Layers,
    /// Whether to pretty-print the JSON object.
    pretty: bool,
    /// Whether to add the `timing` object. It is off by default because its numbers are not
    /// reproducible and the default JSON line is the reproducible artefact.
    timing: bool,
}

/// Writes a tool error to stderr and maps it to its exit code.
fn fail(error: worldctl::ToolError) -> ExitCode {
    eprintln!("census: {error}");
    ExitCode::from(error.exit().code())
}

/// Parses the command line into an [`Invocation`]; `None` means "print usage and exit".
///
/// # Errors
///
/// [`worldctl::ToolError`] with exit code `2` for an unknown flag, a flag missing its value, a
/// value outside the flag's legal set, or a zero seed/tick count.
fn parse(
    mut args: impl Iterator<Item = String>,
) -> Result<Option<Invocation>, worldctl::ToolError> {
    let mut parameters = Parameters::default();
    let mut layers = Layers::default();
    let mut pretty = false;
    let mut timing = false;
    while let Some(raw) = args.next() {
        let flag = raw.as_str();
        match flag {
            "--help" | "-h" => return Ok(None),
            "--pretty" => pretty = true,
            "--timing" => timing = true,
            "--seed" | "--beings" | "--ticks" | "--archetype" => {
                let value = args
                    .next()
                    .ok_or_else(|| worldctl::ToolError::usage(format!("{flag} needs a value")))?;
                match flag {
                    "--seed" => parameters.seed = whole(&value, flag)?,
                    "--beings" => parameters.beings = whole(&value, flag)?,
                    "--ticks" => parameters.ticks = whole(&value, flag)?,
                    "--archetype" => parameters.archetype = value,
                    _ => unreachable!("the outer arm listed the flag"),
                }
            }
            "--spawn" => {
                let value = args
                    .next()
                    .ok_or_else(|| worldctl::ToolError::usage("--spawn needs a value"))?;
                parameters.spawn = Spawn::parse(&value)?;
            }
            "--nature" => {
                let value = args
                    .next()
                    .ok_or_else(|| worldctl::ToolError::usage("--nature needs a value"))?;
                // Not a field of `Parameters`: the natural layer is a *registry* question, not a
                // measurement parameter, and `Parameters` is constructed field by field outside
                // this crate (tests/population), so it cannot grow a field.
                layers = match value.as_str() {
                    // The default and the production registry.
                    "on" | "true" | "1" => Layers::WithNature,
                    // The historical census registry: the "why did it change" comparison.
                    "off" | "false" | "0" => Layers::CensusOnly,
                    // The natural layer and the law/information pair together.
                    "all" => Layers::WithNatureAndLaw,
                    other => {
                        return Err(worldctl::ToolError::usage(format!(
                            "--nature must be on, off or all, got {other:?}"
                        )));
                    }
                };
            }
            "--trade" | "--movement" | "--forage" => {
                let value = args
                    .next()
                    .ok_or_else(|| worldctl::ToolError::usage(format!("{flag} needs a value")))?;
                let enabled = match value.as_str() {
                    "on" | "true" | "1" => true,
                    "off" | "false" | "0" => false,
                    other => {
                        return Err(worldctl::ToolError::usage(format!(
                            "{flag} must be on or off, got {other:?}"
                        )));
                    }
                };
                match flag {
                    "--trade" => parameters.trade = enabled,
                    "--movement" => parameters.movement = enabled,
                    "--forage" => parameters.forage = enabled,
                    _ => unreachable!("the outer arm listed the flag"),
                }
            }
            other => {
                return Err(worldctl::ToolError::usage(format!(
                    "unknown argument {other:?}"
                )));
            }
        }
    }
    parameters.validate()?;
    Ok(Some(Invocation {
        parameters,
        layers,
        pretty,
        timing,
    }))
}

/// Parses one flag value, naming the flag in the diagnostic.
///
/// # Errors
///
/// [`worldctl::ToolError`] with exit code `2` if the value is not a number of the flag's type.
fn whole<T: std::str::FromStr>(value: &str, flag: &str) -> Result<T, worldctl::ToolError> {
    value.parse().map_err(|_| {
        worldctl::ToolError::usage(format!("{flag} must be a positive integer, got {value:?}"))
    })
}

/// Usage text.
fn help() -> &'static str {
    "census — population and trade sampler for JOB-0014 and the JOB-0017 baseline\n\
     \n\
     usage: census [--seed N] [--beings N] [--ticks N] [--trade on|off] [--movement on|off] \
     [--forage on|off] [--nature on|off|all] [--spawn even|cold] [--archetype NAME] [--pretty] \
     [--timing]\n\
     \n\
     defaults: --seed 1 --beings 1000 --ticks 1000 --trade on --movement on --forage on \
     --nature on --spawn even --archetype realistic_earth\n\
     \n\
     --nature on is the default and registers NatureWorldSystem (18) and NatureLifeSystem (19) \
     — the natural layer — so a run with no flags measures the world the game runs. --nature \
     off drops both and reproduces the numbers committed before G4, which is how \"how much of \
     the change is the natural layer?\" is answered on one build. --nature all adds \
     LawSystem (20) and InformationSystem (21) as well. Sixteen further shipped systems \
     (ids 22-37) are absent from every variant; see worldctl::census::ABSENT_SYSTEM_IDS.\n\
     --timing adds a timing object (tick rate, mean and min/p50/p95/max ms per tick, time per \
     stage). Those numbers are wall-clock and therefore not reproducible, so they are off by \
     default and never part of the report the baseline compares.\n\
     stdout: one JSON object. stderr: diagnostics.\n\
     exit: 0 ok, 1 the world contradicted itself, 2 unusable invocation."
}
