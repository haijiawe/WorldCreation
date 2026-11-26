//! Hand-written argument parsing, in the same style as `worldctl`: no `clap`, no
//! derive magic, and every rejection names the flag the operator typed.
//!
//! The contract's surface is tiny — one subcommand, six options, one switch — so
//! a parser that fits on a screen and reports exactly what is wrong beats a
//! dependency. `--help`/`-h`/`help` win from any position, which is what someone
//! typing `model-probe run --base-url ... --help` expects.

use std::path::PathBuf;

use crate::error::ToolError;
use crate::provider::Provider;

/// The usage text, also printed by `model-probe --help`.
pub const USAGE_TEXT: &str = "\
model-probe — measure per-proposal model latency and judge the P5 budget (docs/10 §5)

Usage:
  model-probe run --base-url <url> --model <id> [options]
  model-probe --help

Options for `run`:
  --base-url <url>     Endpoint of the model server (required).
                       llama: http://127.0.0.1:18080 — anthropic: https://api.anthropic.com
  --model <id>         Model id sent on the wire (required).
  --provider <name>    `llama` (default; OpenAI-compatible /v1/chat/completions) or
                       `anthropic` (Messages API; needs the API key below).
  --requests <n>       Proposals to measure (default 30; allowed 1..=100000).
  --concurrency <n>    Requests in flight at once (default 1; clamped to --requests).
  --timeout-ms <n>     Per-request deadline (default 20000).
  --out <dir>          Also write <dir>/probe-report.json and <dir>/probe-report.txt.
  --json               Print one JSON object instead of the human report.

Environment:
  WORLDCREATION_MODEL_API_KEY
                       Key for the hosted provider. It is never written to stdout,
                       stderr or an artifact; only `api_key_present` is reported.

Exit codes:
  0  a measurement was taken and no request failed
  1  a measurement was taken but at least one request failed (the report is still printed)
  2  usage or environment error: nothing was measured

P5 is judged per tier: `p5_cpu_ok` (self-hosted) and `p5_cloud_ok` (hosted) are
separate answers against the same 2000 ms budget, because one machine's P95 is not
the other's. The verdict sentence always names the tier this run did not measure.
";

/// `--requests` default, from contract §4.9.
pub(crate) const DEFAULT_REQUESTS: u32 = 30;

/// `--concurrency` default, from contract §4.9.
pub(crate) const DEFAULT_CONCURRENCY: u32 = 1;

/// Upper bound on `--requests`: a typo should not start a day-long run.
pub(crate) const MAX_REQUESTS: u32 = 100_000;

/// Default per-request deadline, matching `model-client`'s own request default.
pub(crate) const DEFAULT_TIMEOUT_MS: u64 = 20_000;

/// The options that take a value, in help order. `--json` is a switch, not here.
const VALUE_OPTIONS: [&str; 7] = [
    "--base-url",
    "--model",
    "--provider",
    "--requests",
    "--concurrency",
    "--timeout-ms",
    "--out",
];

/// What the command line asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// Print [`USAGE_TEXT`] and exit 0.
    Help,
    /// Measure one endpoint.
    Run(Box<RunOptions>),
}

/// Everything `run` needs, already validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunOptions {
    /// The endpoint, exactly as typed (credentials included; the report strips them).
    pub(crate) base_url: String,
    /// The model id sent on the wire.
    pub(crate) model: String,
    /// Which channel to measure.
    pub(crate) provider: Provider,
    /// How many proposals to send.
    pub(crate) requests: u32,
    /// How many may be in flight at once.
    pub(crate) concurrency: u32,
    /// Per-request deadline.
    pub(crate) timeout_ms: u64,
    /// Where to also write the two report files, if anywhere.
    pub(crate) out: Option<PathBuf>,
    /// Whether stdout should be one JSON object instead of the human report.
    pub(crate) json: bool,
}

/// Parses the arguments after the program name.
pub(crate) fn parse(argv: &[String]) -> Result<Command, ToolError> {
    // Help wins from any position, before any validation: asking how to use the
    // tool must never fail because the rest of the line was incomplete.
    if argv
        .iter()
        .any(|token| matches!(token.as_str(), "--help" | "-h" | "help"))
    {
        return Ok(Command::Help);
    }

    let Some(subcommand) = argv.first() else {
        return Err(ToolError::usage(format!(
            "no subcommand given; the only one is `run`\n\n{USAGE_TEXT}"
        )));
    };
    if subcommand != "run" {
        return Err(ToolError::usage(format!(
            "unknown subcommand `{subcommand}`; the only one is `run`\n\n{USAGE_TEXT}"
        )));
    }

    let mut values: Vec<(&str, String)> = Vec::new();
    let mut json = false;
    let mut tokens = argv[1..].iter();
    while let Some(token) = tokens.next() {
        if token == "--json" {
            if json {
                return Err(ToolError::usage("`--json` was given more than once"));
            }
            json = true;
            continue;
        }
        if !token.starts_with("--") {
            return Err(ToolError::usage(format!(
                "unexpected argument `{token}`; options start with `--`"
            )));
        }
        let (name, inline_value) = match token.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (token.as_str(), None),
        };
        if name == "--json" {
            return Err(ToolError::usage(
                "`--json` is a switch and takes no value; write it on its own",
            ));
        }
        if !VALUE_OPTIONS.contains(&name) {
            return Err(ToolError::usage(format!(
                "unknown option `{name}`\n\n{USAGE_TEXT}"
            )));
        }
        if values.iter().any(|(seen, _)| *seen == name) {
            return Err(ToolError::usage(format!(
                "`{name}` was given more than once"
            )));
        }
        let value = match inline_value {
            Some(value) => value,
            None => match tokens.next() {
                Some(value) if !value.starts_with("--") => value.clone(),
                _ => {
                    return Err(ToolError::usage(format!(
                        "`{name}` needs a value; write `{name} <value>` or `{name}=<value>`"
                    )));
                }
            },
        };
        if value.trim().is_empty() {
            return Err(ToolError::usage(format!(
                "`{name}` needs a non-empty value"
            )));
        }
        values.push((name, value));
    }

    let mut base_url = None;
    let mut model = None;
    let mut provider = Provider::Llama;
    let mut requests = DEFAULT_REQUESTS;
    let mut concurrency = DEFAULT_CONCURRENCY;
    let mut timeout_ms = DEFAULT_TIMEOUT_MS;
    let mut out = None;
    for (name, value) in values {
        match name {
            "--base-url" => base_url = Some(value),
            "--model" => model = Some(value),
            "--provider" => {
                provider = Provider::parse(&value).ok_or_else(|| {
                    ToolError::usage(format!(
                        "unknown --provider `{value}`; expected `llama` or `anthropic`"
                    ))
                })?;
            }
            "--requests" => requests = parse_number(name, &value)?,
            "--concurrency" => concurrency = parse_number(name, &value)?,
            "--timeout-ms" => timeout_ms = parse_number(name, &value)?,
            "--out" => out = Some(PathBuf::from(value)),
            other => {
                // Unreachable: the loop above only records names from VALUE_OPTIONS.
                return Err(ToolError::usage(format!("unknown option `{other}`")));
            }
        }
    }

    let base_url = base_url.ok_or_else(|| ToolError::usage("`--base-url` is required"))?;
    let model = model.ok_or_else(|| ToolError::usage("`--model` is required"))?;
    if !(1..=MAX_REQUESTS).contains(&requests) {
        return Err(ToolError::usage(format!(
            "`--requests` must be between 1 and {MAX_REQUESTS}, got {requests}"
        )));
    }
    if concurrency == 0 {
        return Err(ToolError::usage(
            "`--concurrency` must be at least 1, got 0",
        ));
    }
    if timeout_ms == 0 {
        return Err(ToolError::usage("`--timeout-ms` must be at least 1, got 0"));
    }

    Ok(Command::Run(Box::new(RunOptions {
        base_url,
        model,
        provider,
        requests,
        // More workers than requests cannot help, and the runner batches by this.
        concurrency: concurrency.min(requests),
        timeout_ms,
        out,
        json,
    })))
}

/// Parses one positive decimal option value.
fn parse_number<T>(name: &str, raw: &str) -> Result<T, ToolError>
where
    T: std::str::FromStr,
{
    raw.trim()
        .parse::<T>()
        .map_err(|_| ToolError::usage(format!("`{name}` needs a whole number, got `{raw}`")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(raw: &[&str]) -> Result<Command, ToolError> {
        let argv: Vec<String> = raw.iter().map(|token| (*token).to_string()).collect();
        parse(&argv)
    }

    fn options(raw: &[&str]) -> RunOptions {
        match parse_args(raw) {
            Ok(Command::Run(options)) => *options,
            other => panic!("expected a run command, got {other:?}"),
        }
    }

    fn usage_error(raw: &[&str]) -> ToolError {
        match parse_args(raw) {
            Err(error) => error,
            Ok(other) => panic!("expected a usage error, got {other:?}"),
        }
    }

    const MINIMAL: [&str; 5] = [
        "run",
        "--base-url",
        "http://127.0.0.1:18080",
        "--model",
        "m",
    ];

    #[test]
    fn the_documented_defaults_are_applied() {
        let options = options(&MINIMAL);
        assert_eq!(options.base_url, "http://127.0.0.1:18080");
        assert_eq!(options.model, "m");
        assert_eq!(options.provider, Provider::Llama);
        assert_eq!(options.requests, DEFAULT_REQUESTS);
        assert_eq!(options.concurrency, DEFAULT_CONCURRENCY);
        assert_eq!(options.timeout_ms, DEFAULT_TIMEOUT_MS);
        assert_eq!(options.out, None);
        assert!(!options.json);
    }

    #[test]
    fn every_option_parses_both_ways() {
        let spaced = options(&[
            "run",
            "--base-url",
            "http://127.0.0.1:18080",
            "--model",
            "llama-3.2-1b-instruct-q8_0",
            "--provider",
            "anthropic",
            "--requests",
            "100",
            "--concurrency",
            "4",
            "--timeout-ms",
            "5000",
            "--out",
            "out-dir",
            "--json",
        ]);
        let inline = options(&[
            "run",
            "--base-url=http://127.0.0.1:18080",
            "--model=llama-3.2-1b-instruct-q8_0",
            "--provider=anthropic",
            "--requests=100",
            "--concurrency=4",
            "--timeout-ms=5000",
            "--out=out-dir",
            "--json",
        ]);
        assert_eq!(spaced, inline, "--flag value and --flag=value must agree");
        assert_eq!(spaced.provider, Provider::Anthropic);
        assert_eq!(spaced.requests, 100);
        assert_eq!(spaced.concurrency, 4);
        assert_eq!(spaced.timeout_ms, 5_000);
        assert_eq!(spaced.out, Some(PathBuf::from("out-dir")));
        assert!(spaced.json);
    }

    #[test]
    fn help_wins_from_any_position() {
        assert_eq!(parse_args(&["--help"]).ok(), Some(Command::Help));
        assert_eq!(parse_args(&["help"]).ok(), Some(Command::Help));
        assert_eq!(parse_args(&["run", "-h"]).ok(), Some(Command::Help));
        assert_eq!(
            parse_args(&["run", "--base-url", "http://x", "--help"]).ok(),
            Some(Command::Help),
            "an incomplete run line plus --help is still help"
        );
    }

    #[test]
    fn no_subcommand_is_a_usage_error() {
        let error = usage_error(&[]);
        assert!(error.message().contains("no subcommand"), "{error}");
        assert!(error.message().contains("model-probe run"), "{error}");
    }

    #[test]
    fn an_unknown_subcommand_is_a_usage_error() {
        let error = usage_error(&["probe"]);
        assert!(
            error.message().contains("unknown subcommand `probe`"),
            "{error}"
        );
    }

    #[test]
    fn zero_requests_is_a_usage_error() {
        let error = usage_error(&[
            "run",
            "--base-url",
            "http://127.0.0.1:18080",
            "--model",
            "m",
            "--requests",
            "0",
        ]);
        assert!(
            error.message().contains("`--requests` must be between 1"),
            "{error}"
        );
    }

    #[test]
    fn a_required_flag_that_is_missing_is_a_usage_error() {
        let error = usage_error(&["run", "--model", "m"]);
        assert!(
            error.message().contains("`--base-url` is required"),
            "{error}"
        );
        let error = usage_error(&["run", "--base-url", "http://x"]);
        assert!(error.message().contains("`--model` is required"), "{error}");
    }

    #[test]
    fn a_flag_without_a_value_is_a_usage_error() {
        let error = usage_error(&["run", "--base-url"]);
        assert!(
            error.message().contains("`--base-url` needs a value"),
            "{error}"
        );
        let error = usage_error(&["run", "--base-url", "--model", "m"]);
        assert!(
            error.message().contains("`--base-url` needs a value"),
            "the next flag must not be eaten as a value: {error}"
        );
    }

    #[test]
    fn a_duplicate_flag_is_a_usage_error() {
        let error = usage_error(&[
            "run",
            "--base-url",
            "http://x",
            "--base-url",
            "http://y",
            "--model",
            "m",
        ]);
        assert!(error.message().contains("more than once"), "{error}");
    }

    #[test]
    fn an_unknown_option_is_a_usage_error() {
        let error = usage_error(&["run", "--base-url", "http://x", "--model", "m", "--turbo"]);
        assert!(
            error.message().contains("unknown option `--turbo`"),
            "{error}"
        );
    }

    #[test]
    fn a_positional_argument_is_a_usage_error() {
        let error = usage_error(&["run", "http://x"]);
        assert!(error.message().contains("unexpected argument"), "{error}");
    }

    #[test]
    fn json_is_a_switch_and_takes_no_value() {
        assert!(
            usage_error(&["run", "--json=1"])
                .message()
                .contains("switch")
        );
    }

    #[test]
    fn a_bad_provider_is_a_usage_error() {
        let error = usage_error(&[
            "run",
            "--base-url",
            "http://x",
            "--model",
            "m",
            "--provider",
            "openai",
        ]);
        assert!(error.message().contains("unknown --provider"), "{error}");
    }

    #[test]
    fn a_non_numeric_or_zero_limit_is_a_usage_error() {
        assert!(
            usage_error(&[
                "run",
                "--base-url",
                "http://x",
                "--model",
                "m",
                "--requests",
                "many"
            ])
            .message()
            .contains("whole number")
        );
        assert!(
            usage_error(&[
                "run",
                "--base-url",
                "http://x",
                "--model",
                "m",
                "--timeout-ms",
                "0"
            ])
            .message()
            .contains("at least 1")
        );
        assert!(
            usage_error(&[
                "run",
                "--base-url",
                "http://x",
                "--model",
                "m",
                "--concurrency",
                "0"
            ])
            .message()
            .contains("at least 1")
        );
    }

    #[test]
    fn concurrency_is_clamped_to_the_request_count() {
        let options = options(&[
            "run",
            "--base-url",
            "http://x",
            "--model",
            "m",
            "--requests",
            "2",
            "--concurrency",
            "8",
        ]);
        assert_eq!(
            options.concurrency, 2,
            "two requests cannot use eight workers"
        );
    }
}
