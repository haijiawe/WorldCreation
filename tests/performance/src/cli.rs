//! Command-line parsing for `perf-baseline`.
//!
//! Every rejection here is a [`HarnessError::Usage`], i.e. exit code `2` and a message on
//! stderr: the flag is unknown, a value is missing, a number does not parse, a number is out
//! of the supported range, or the archetype is not one `world_gen::Archetype` knows. None of
//! these paths may panic — the parser is pure `Result` plumbing on purpose, because a
//! recorder that dies on `--beings nope` is not usable from a script.
//!
//! ## Supported spellings
//!
//! `--flag value` and `--flag=value` are both accepted; a repeated flag takes its last
//! value. `-h` / `--help` prints [`USAGE`] and exits `0`. Positional arguments are rejected.

use world_gen::Archetype;

use crate::error::HarnessError;

/// Default `--beings`.
pub const DEFAULT_BEINGS: usize = 1_000;
/// Default `--ticks`.
pub const DEFAULT_TICKS: u64 = 1_000;
/// Default `--seed`.
pub const DEFAULT_SEED: u64 = 1;
/// Default `--archetype`.
pub const DEFAULT_ARCHETYPE: &str = "realistic_earth";
/// Default `--runs`.
pub const DEFAULT_RUNS: u32 = 1;
/// Default `--coverage-ticks`: how long each single-system and single-stage run is.
///
/// Deliberately shorter than the combined run. One combined run over 1,000 ticks answers the
/// headline question; 47 per-system runs at 1,000 ticks each is a different cost class, and the
/// per-system row only has to establish that the system was measured. Pass `0` to reuse
/// `--ticks` for every run.
pub const DEFAULT_COVERAGE_TICKS: u64 = 200;

/// Upper bound on `--beings`, so a typo cannot ask for an OOM instead of a measurement.
pub const MAX_BEINGS: usize = 1_000_000;
/// Upper bound on `--ticks`; the kernel's tick counter is `u64`, but a recorded baseline is
/// not meant to run for days.
pub const MAX_TICKS: u64 = 1_000_000;
/// Upper bound on `--runs`.
pub const MAX_RUNS: u32 = 100;

/// How the report is rendered on stdout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// One JSON object per line (the documented order is [`crate::report::JSON_LINE_ORDER`]).
    Json,
    /// A human-readable table.
    Human,
}

impl Format {
    /// Stable name used in the report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Human => "human",
        }
    }
}

/// A validated measurement request.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// How many beings the world must contain, exactly, before tick 0.
    pub beings: usize,
    /// How many ticks to advance in the combined run.
    pub ticks: u64,
    /// How many ticks each per-system and per-stage run covers.
    ///
    /// `0` means "same as `--ticks`". Never zero after `parse`: the parser resolves it.
    pub coverage_ticks: u64,
    /// World seed; `0` is rejected because `world_gen::WorldSeed` rejects it.
    pub seed: u64,
    /// Generator archetype.
    pub archetype: Archetype,
    /// How many times to run the whole measurement in-process (reproducibility check).
    pub runs: u32,
    /// Output format.
    pub format: Format,
    /// Peak RSS in MiB, sampled by `run-baseline.ps1`; echoed back into the report.
    pub rss_peak_mib: Option<f64>,
}

impl Options {
    /// The defaults from the job contract: 1,000 beings × 1,000 ticks, seed 1.
    ///
    /// # Errors
    ///
    /// Only if the built-in default archetype name stops resolving, which would be a build
    /// defect rather than a caller mistake.
    pub fn default_contract() -> Result<Self, HarnessError> {
        Ok(Self {
            beings: DEFAULT_BEINGS,
            ticks: DEFAULT_TICKS,
            coverage_ticks: DEFAULT_COVERAGE_TICKS,
            seed: DEFAULT_SEED,
            archetype: parse_archetype(DEFAULT_ARCHETYPE)?,
            runs: DEFAULT_RUNS,
            format: Format::Json,
            rss_peak_mib: None,
        })
    }
}

/// What the command line asked the process to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Invocation {
    /// Measure with these options.
    Run(Options),
    /// Print [`USAGE`] and exit successfully.
    Help,
}

/// The usage text, printed for `--help` and quoted on stderr for a bad flag.
pub const USAGE: &str = "\
perf-baseline — C1 recorder: N beings x M ticks through the shipping kernel

USAGE:
    perf-baseline [--beings N] [--ticks N] [--seed N] [--archetype NAME]
                  [--runs N] [--json|--human] [--rss-peak-mib F]

DEFAULTS:
    --beings 1000  --ticks 1000  --seed 1  --archetype realistic_earth  --runs 1  --json

OUTPUT:
    One JSON object per line on stdout in this order:
      world, state_hash, tick, systems, events, snapshot, memory, budget,
      population, reproducibility, build
    The `budget` line is omitted in a debug build (debug timings are meaningless).
    Logs and warnings go to stderr. Exit 0 = measured, 1 = measurement failed,
    2 = bad command line. Being over budget is reported, never failed.

ARCHETYPES:
    realistic_earth, high_fantasy, low_fantasy, science_fiction, dying_earth,
    ocean_world, desert_world, ice_world, jungle_world, binary_star, custom

NOTES:
    Real numbers require --release; this recorder refuses to compare against the
    budget when cfg!(debug_assertions) is true.
";

/// Parses the arguments after the executable name.
///
/// # Errors
///
/// [`HarnessError::Usage`] for anything the caller got wrong.
pub fn parse<I>(arguments: I) -> Result<Invocation, HarnessError>
where
    I: IntoIterator<Item = String>,
{
    let mut parser = Parser {
        arguments: arguments.into_iter(),
    };
    let mut options = Options::default_contract()?;

    while let Some(argument) = parser.next() {
        if argument == "-h" || argument == "--help" {
            return Ok(Invocation::Help);
        }
        let (flag, inline) = split_flag(&argument);
        match flag {
            "--beings" => {
                let text = parser.value(flag, inline)?;
                options.beings = parse_usize(flag, &text)?;
                if options.beings == 0 {
                    return Err(usage(format!("{flag} must be at least 1")));
                }
                if options.beings > MAX_BEINGS {
                    return Err(usage(format!(
                        "{flag} {options_beings} exceeds the supported maximum {MAX_BEINGS}",
                        options_beings = options.beings
                    )));
                }
            }
            "--ticks" => {
                let text = parser.value(flag, inline)?;
                options.ticks = parse_u64(flag, &text)?;
                if options.ticks == 0 {
                    return Err(usage(format!("{flag} must be at least 1")));
                }
                if options.ticks > MAX_TICKS {
                    return Err(usage(format!(
                        "{flag} {ticks} exceeds the supported maximum {MAX_TICKS}",
                        ticks = options.ticks
                    )));
                }
            }
            "--coverage-ticks" => {
                let text = parser.value(flag, inline)?;
                let value = parse_u64(flag, &text)?;
                if value > MAX_TICKS {
                    return Err(usage(format!(
                        "{flag} {value} exceeds the supported maximum {MAX_TICKS}"
                    )));
                }
                options.coverage_ticks = value;
            }
            "--seed" => {
                let text = parser.value(flag, inline)?;
                options.seed = parse_u64(flag, &text)?;
                if options.seed == 0 {
                    return Err(usage(format!(
                        "{flag} 0 is rejected by the world generator (WorldSeed::new); use 1..=u64::MAX"
                    )));
                }
            }
            "--archetype" => {
                let text = parser.value(flag, inline)?;
                options.archetype = parse_archetype(&text)?;
            }
            "--runs" => {
                let text = parser.value(flag, inline)?;
                options.runs = parse_u32(flag, &text)?;
                if options.runs == 0 {
                    return Err(usage(format!("{flag} must be at least 1")));
                }
                if options.runs > MAX_RUNS {
                    return Err(usage(format!(
                        "{flag} {runs} exceeds the supported maximum {MAX_RUNS}",
                        runs = options.runs
                    )));
                }
            }
            "--json" => {
                reject_inline(flag, inline)?;
                options.format = Format::Json;
            }
            "--human" => {
                reject_inline(flag, inline)?;
                options.format = Format::Human;
            }
            "--rss-peak-mib" => {
                let text = parser.value(flag, inline)?;
                let value = parse_f64(flag, &text)?;
                if !value.is_finite() || value < 0.0 {
                    return Err(usage(format!(
                        "{flag} {text:?} is not a usable peak working set in MiB"
                    )));
                }
                options.rss_peak_mib = Some(value);
            }
            other => {
                return Err(usage(format!(
                    "unknown argument {other:?}; run with --help for the accepted flags"
                )));
            }
        }
    }

    // `--coverage-ticks 0` means "follow `--ticks`"; resolve it once here so no consumer has to
    // know about the sentinel.
    if options.coverage_ticks == 0 {
        options.coverage_ticks = options.ticks;
    }

    Ok(Invocation::Run(options))
}

/// The world generator's own archetype list is the only legal source of names.
///
/// # Errors
///
/// [`HarnessError::Usage`] naming every legal archetype.
pub fn parse_archetype(text: &str) -> Result<Archetype, HarnessError> {
    if let Some(archetype) = Archetype::ALL
        .iter()
        .copied()
        .find(|candidate| candidate.as_str() == text)
    {
        return Ok(archetype);
    }
    let legal = Archetype::ALL
        .iter()
        .map(|candidate| candidate.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Err(usage(format!(
        "unknown archetype {text:?}; legal archetypes: {legal}"
    )))
}

/// Splits `--flag=value` into `("--flag", Some("value"))` and leaves `--flag` alone.
fn split_flag(argument: &str) -> (&str, Option<String>) {
    match argument.split_once('=') {
        Some((flag, value)) => (flag, Some(value.to_owned())),
        None => (argument, None),
    }
}

fn reject_inline(flag: &str, inline: Option<String>) -> Result<(), HarnessError> {
    match inline {
        Some(value) => Err(usage(format!("{flag} takes no value, got {value:?}"))),
        None => Ok(()),
    }
}

fn usage(message: String) -> HarnessError {
    HarnessError::Usage(message)
}

fn parse_usize(flag: &str, text: &str) -> Result<usize, HarnessError> {
    text.parse::<usize>().map_err(|error| {
        usage(format!(
            "invalid value for {flag}: {text:?} (expected a non-negative integer: {error})"
        ))
    })
}

fn parse_u64(flag: &str, text: &str) -> Result<u64, HarnessError> {
    text.parse::<u64>().map_err(|error| {
        usage(format!(
            "invalid value for {flag}: {text:?} (expected a non-negative integer: {error})"
        ))
    })
}

fn parse_u32(flag: &str, text: &str) -> Result<u32, HarnessError> {
    text.parse::<u32>().map_err(|error| {
        usage(format!(
            "invalid value for {flag}: {text:?} (expected a non-negative integer: {error})"
        ))
    })
}

fn parse_f64(flag: &str, text: &str) -> Result<f64, HarnessError> {
    text.parse::<f64>().map_err(|error| {
        usage(format!(
            "invalid value for {flag}: {text:?} (expected a number: {error})"
        ))
    })
}

/// A tiny cursor over the argument list so a flag can pull its own value.
struct Parser<I: Iterator<Item = String>> {
    arguments: I,
}

impl<I: Iterator<Item = String>> Parser<I> {
    fn next(&mut self) -> Option<String> {
        self.arguments.next()
    }

    fn value(&mut self, flag: &str, inline: Option<String>) -> Result<String, HarnessError> {
        if let Some(value) = inline {
            return Ok(value);
        }
        match self.arguments.next() {
            Some(value) => Ok(value),
            None => Err(usage(format!("{flag} requires a value"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(arguments: &[&str]) -> Options {
        let owned = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        match parse(owned) {
            Ok(Invocation::Run(options)) => options,
            other => panic!("expected a run invocation, got {other:?}"),
        }
    }

    fn parse_err(arguments: &[&str]) -> HarnessError {
        let owned = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        match parse(owned) {
            Err(error) => error,
            Ok(other) => panic!("expected a usage error, got {other:?}"),
        }
    }

    #[test]
    fn defaults_match_the_contract() {
        let options = parse_ok(&[]);
        assert_eq!(options.beings, 1_000);
        assert_eq!(options.ticks, 1_000);
        assert_eq!(options.seed, 1);
        assert_eq!(options.archetype, Archetype::RealisticEarth);
        assert_eq!(options.runs, 1);
        assert_eq!(options.format, Format::Json);
        assert_eq!(options.rss_peak_mib, None);
    }

    #[test]
    fn both_spellings_are_accepted() {
        let options = parse_ok(&["--beings=64", "--ticks", "8", "--seed=3"]);
        assert_eq!(options.beings, 64);
        assert_eq!(options.ticks, 8);
        assert_eq!(options.seed, 3);
    }

    #[test]
    fn bad_numbers_are_usage_errors() {
        assert_eq!(parse_err(&["--beings", "many"]).exit_code(), 2);
        assert_eq!(parse_err(&["--beings", "0"]).exit_code(), 2);
        assert_eq!(parse_err(&["--ticks", "0"]).exit_code(), 2);
        assert_eq!(parse_err(&["--ticks", "-1"]).exit_code(), 2);
        assert_eq!(parse_err(&["--seed", "0"]).exit_code(), 2);
        assert_eq!(parse_err(&["--runs", "0"]).exit_code(), 2);
        assert_eq!(parse_err(&["--rss-peak-mib", "NaN"]).exit_code(), 2);
        assert_eq!(parse_err(&["--rss-peak-mib", "-2"]).exit_code(), 2);
        assert_eq!(parse_err(&["--beings"]).exit_code(), 2);
    }

    #[test]
    fn unknown_archetype_lists_the_legal_ones() {
        let error = parse_err(&["--archetype", "middle_earth"]);
        assert_eq!(error.exit_code(), 2);
        let message = error.to_string();
        assert!(message.contains("realistic_earth"), "{message}");
        assert!(message.contains("binary_star"), "{message}");
    }

    #[test]
    fn unknown_flags_and_positionals_are_rejected() {
        assert_eq!(parse_err(&["--wat"]).exit_code(), 2);
        assert_eq!(parse_err(&["stray"]).exit_code(), 2);
        assert_eq!(parse_err(&["--json=1"]).exit_code(), 2);
    }

    #[test]
    fn help_is_not_an_error() {
        let owned = vec!["--help".to_owned()];
        assert_eq!(parse(owned).expect("help parses"), Invocation::Help);
    }

    #[test]
    fn every_legal_archetype_name_resolves() {
        for archetype in Archetype::ALL {
            assert_eq!(
                parse_archetype(archetype.as_str()).expect("legal"),
                archetype
            );
        }
    }
}
