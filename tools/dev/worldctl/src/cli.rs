//! Argument parsing: one subcommand, long flags only, no dependencies.
//!
//! The frozen contract (§5.4) spells the directory flag `--dir`; the task brief that
//! commissioned this crate spells it `--world-dir`. Both are accepted as aliases so that
//! neither spelling silently breaks a caller, and a *duplicate* (both spellings at once)
//! is refused rather than silently resolved.

use std::path::PathBuf;

use crate::error::ToolError;

/// The complete usage text. Printed to **stderr**: stdout is for results only.
pub const USAGE_TEXT: &str = "\
worldctl — headless driver for a WorldCreation world (contract §5.4)

USAGE:
  worldctl new    --world-dir <dir> --seed <u64> --archetype <name> [--name <text>]
  worldctl tick   --world-dir <dir> --ticks <n>
  worldctl info   --world-dir <dir>
  worldctl save   --world-dir <dir>
  worldctl replay --world-dir <dir> --to <tick>
  worldctl query  --world-dir <dir> --view <view> [--limit <n>] [--cursor <c>]
  worldctl explain --world-dir <dir> (--tick <n> | --event <event-id>) [--depth <n>]

  --dir <dir> is accepted as an alias of --world-dir.

VIEWS:
  world_overview, being_list, event_feed

OUTPUT:
  stdout: one compact JSON object per line, results only
  stderr: every diagnostic

EXIT CODES:
  0  the command ran and its result is expected
  1  the command ran but the result contradicts expectation (replay divergence,
     a save payload that no longer matches its recorded digest, a corrupt snapshot)
  2  unusable arguments, an unknown archetype/view, or an I/O failure

NOTES:
  `tick` persists a new save generation after advancing, because each invocation is a
  separate process: without a save, the next command could not see the ticks.
  `replay` verifies recorded history only: --to may not exceed the tick of the newest
  save. On a divergence it prints `expected_state_hash` (what the recorded history
  claims) and `actual_state_hash` (what re-simulation produced), then exits 1.
  `replay` never writes: it re-simulates on a scratch copy and leaves the index untouched.";

/// One parsed invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Generate a world and persist its first save.
    New {
        /// The world directory to create.
        world_dir: PathBuf,
        /// The generation seed (`>= 1`).
        seed: u64,
        /// The archetype name, validated against `Archetype::ALL`.
        archetype: String,
        /// Optional world name override.
        name: Option<String>,
    },
    /// Advance the world and persist the result.
    Tick {
        /// The existing world directory.
        world_dir: PathBuf,
        /// How many ticks to advance.
        ticks: u32,
    },
    /// Report world identity, clock, counts and the latest save.
    Info {
        /// The existing world directory.
        world_dir: PathBuf,
    },
    /// Commit the current state as a new save generation.
    Save {
        /// The existing world directory.
        world_dir: PathBuf,
    },
    /// Re-simulate from a retained save up to a target tick and verify the history.
    Replay {
        /// The existing world directory.
        world_dir: PathBuf,
        /// The tick to replay to.
        to: u64,
    },
    /// Run one projection view over the live state.
    Query {
        /// The existing world directory.
        world_dir: PathBuf,
        /// The projection view name.
        view: String,
        /// Page size limit.
        limit: Option<u32>,
        /// Opaque page cursor from a previous page.
        cursor: Option<String>,
    },
    /// 打印一条因果链，每一环标明有证据还是缺（R5a）。
    Explain {
        /// The existing world directory.
        world_dir: PathBuf,
        /// 目标 tick（与该 tick 内最后一条事实）。
        tick: Option<u64>,
        /// 目标事件 id。
        event: Option<String>,
        /// 往回追几环，默认 6。
        depth: Option<u32>,
    },
    /// Print [`USAGE_TEXT`] and succeed.
    Help,
}

/// The subcommand names, in the order the usage text lists them.
const SUBCOMMANDS: [&str; 7] = ["new", "tick", "info", "save", "replay", "query", "explain"];

/// Parses `argv` (without the program name) into a [`Command`].
///
/// # Errors
///
/// [`ToolError`] with [`crate::Exit::Usage`] for an unknown subcommand, an unknown flag,
/// a repeated flag, a missing value, a missing required flag or an unparseable number.
pub fn parse(argv: &[String]) -> Result<Command, ToolError> {
    let Some(subcommand) = argv.first() else {
        return Err(ToolError::usage(format!(
            "no subcommand given; expected one of {}\n\n{USAGE_TEXT}",
            SUBCOMMANDS.join(", ")
        )));
    };
    let rest = &argv[1..];
    if matches!(subcommand.as_str(), "help" | "--help" | "-h") {
        return Ok(Command::Help);
    }
    if rest.iter().any(|token| token == "--help" || token == "-h") {
        return Ok(Command::Help);
    }

    let mut args = Args::from_tokens(rest)?;
    match subcommand.as_str() {
        "new" => {
            let world_dir = args.world_dir("new")?;
            let seed = args
                .require("seed", "new")?
                .parse::<u64>()
                .map_err(|error| ToolError::usage(format!("--seed must be a u64: {error}")))?;
            let archetype = args.require("archetype", "new")?;
            let name = args.take(&["name"])?;
            args.finish("new", "--world-dir/--dir, --seed, --archetype, --name")?;
            Ok(Command::New {
                world_dir,
                seed,
                archetype,
                name,
            })
        }
        "tick" => {
            let world_dir = args.world_dir("tick")?;
            let ticks = parse_u32(&args.require("ticks", "tick")?, "--ticks")?;
            args.finish("tick", "--world-dir/--dir, --ticks")?;
            Ok(Command::Tick { world_dir, ticks })
        }
        "info" => {
            let world_dir = args.world_dir("info")?;
            args.finish("info", "--world-dir/--dir")?;
            Ok(Command::Info { world_dir })
        }
        "save" => {
            let world_dir = args.world_dir("save")?;
            args.finish("save", "--world-dir/--dir")?;
            Ok(Command::Save { world_dir })
        }
        "replay" => {
            let world_dir = args.world_dir("replay")?;
            let to = args
                .require("to", "replay")?
                .parse::<u64>()
                .map_err(|error| ToolError::usage(format!("--to must be a u64 tick: {error}")))?;
            args.finish("replay", "--world-dir/--dir, --to")?;
            Ok(Command::Replay { world_dir, to })
        }
        "query" => {
            let world_dir = args.world_dir("query")?;
            let view = args.require("view", "query")?;
            let limit = match args.take(&["limit"])? {
                Some(text) => Some(parse_u32(&text, "--limit")?),
                None => None,
            };
            let cursor = args.take(&["cursor"])?;
            args.finish("query", "--world-dir/--dir, --view, --limit, --cursor")?;
            Ok(Command::Query {
                world_dir,
                view,
                limit,
                cursor,
            })
        }
        "explain" => {
            let world_dir = args.world_dir("explain")?;
            let tick =
                match args.take(&["tick"])? {
                    Some(text) => Some(text.parse::<u64>().map_err(|error| {
                        ToolError::usage(format!("--tick must be a u64: {error}"))
                    })?),
                    None => None,
                };
            let event = args.take(&["event"])?;
            let depth = match args.take(&["depth"])? {
                Some(text) => Some(parse_u32(&text, "--depth")?),
                None => None,
            };
            match (&tick, &event) {
                (Some(_), Some(_)) => {
                    return Err(ToolError::usage(
                        "explain takes --tick or --event, not both: the target has to be one fact",
                    ));
                }
                (None, None) => {
                    return Err(ToolError::usage(
                        "explain needs --tick <n> or --event <event-id>: without a target there is nothing to explain",
                    ));
                }
                _ => {}
            }
            args.finish("explain", "--world-dir/--dir, --tick, --event, --depth")?;
            Ok(Command::Explain {
                world_dir,
                tick,
                event,
                depth,
            })
        }
        other => Err(ToolError::usage(format!(
            "unknown subcommand {other:?}; expected one of {}",
            SUBCOMMANDS.join(", ")
        ))),
    }
}

/// Parses a `u32` with a flag name in the diagnostic.
fn parse_u32(text: &str, flag: &str) -> Result<u32, ToolError> {
    text.parse::<u32>()
        .map_err(|error| ToolError::usage(format!("{flag} must be a u32: {error}")))
}

/// The unconsumed `--flag value` pairs of one subcommand.
///
/// Parsing is deliberately "collect then consume": each subcommand asks for the flags it
/// knows and then calls [`Args::finish`], so an unknown or inapplicable flag is refused
/// with the accepted set instead of being ignored.
struct Args {
    remaining: Vec<(String, String)>,
}

impl Args {
    /// Splits `tokens` into `(flag, value)` pairs, accepting `--flag value` and
    /// `--flag=value`.
    fn from_tokens(tokens: &[String]) -> Result<Self, ToolError> {
        let mut remaining = Vec::with_capacity(tokens.len() / 2);
        let mut index = 0;
        while index < tokens.len() {
            let token = &tokens[index];
            let Some(body) = token.strip_prefix("--") else {
                return Err(ToolError::usage(format!(
                    "unexpected argument {token:?}: flags are long form, for example --world-dir <dir>"
                )));
            };
            if body.is_empty() {
                return Err(ToolError::usage("`--` is not a flag name"));
            }
            let (flag, inline) = match body.split_once('=') {
                Some((flag, value)) => (flag.to_owned(), Some(value.to_owned())),
                None => (body.to_owned(), None),
            };
            let value = match inline {
                Some(value) => value,
                None => {
                    index += 1;
                    match tokens.get(index) {
                        Some(value) if !value.starts_with('-') => value.clone(),
                        _ => {
                            return Err(ToolError::usage(format!("--{flag} needs a value")));
                        }
                    }
                }
            };
            remaining.push((flag, value));
            index += 1;
        }
        Ok(Self { remaining })
    }

    /// Consumes the first of `names` and returns its value.
    ///
    /// `names` are aliases of one logical flag (`["dir", "world-dir"]`); providing more
    /// than one of them is an error, because silently preferring one spelling would hide
    /// a caller bug.
    fn take(&mut self, names: &[&str]) -> Result<Option<String>, ToolError> {
        let mut found: Option<(usize, String)> = None;
        for (index, (flag, value)) in self.remaining.iter().enumerate() {
            if names.contains(&flag.as_str()) {
                if found.is_some() {
                    return Err(ToolError::usage(format!(
                        "--{} was given more than once (aliases: {})",
                        names[0],
                        names.join(", ")
                    )));
                }
                found = Some((index, value.clone()));
            }
        }
        match found {
            Some((index, value)) => {
                self.remaining.remove(index);
                Ok(Some(value))
            }
            None => Ok(None),
        }
    }

    /// Consumes `name` or fails with a message naming the command that needed it.
    fn require(&mut self, name: &str, command: &str) -> Result<String, ToolError> {
        match self.take(&[name])? {
            Some(value) if !value.is_empty() => Ok(value),
            Some(_) => Err(ToolError::usage(format!(
                "{command} needs --{name} to be non-empty"
            ))),
            None => Err(ToolError::usage(format!("{command} needs --{name}"))),
        }
    }

    /// Consumes `--world-dir` or its `--dir` alias.
    fn world_dir(&mut self, command: &str) -> Result<PathBuf, ToolError> {
        let value = match self.take(&["world-dir", "dir"])? {
            Some(value) => value,
            None => {
                return Err(ToolError::usage(format!(
                    "{command} needs --world-dir <dir> (alias: --dir)"
                )));
            }
        };
        if value.is_empty() {
            return Err(ToolError::usage(format!(
                "{command} needs --world-dir to be non-empty"
            )));
        }
        Ok(PathBuf::from(value))
    }

    /// Refuses anything the subcommand did not consume.
    fn finish(self, command: &str, accepted: &str) -> Result<(), ToolError> {
        match self.remaining.first() {
            None => Ok(()),
            Some((flag, _)) => Err(ToolError::usage(format!(
                "unknown flag --{flag} for `{command}`; accepted: {accepted}"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| (*token).to_owned()).collect()
    }

    #[test]
    fn new_accepts_both_directory_spellings() {
        let contract = parse(&argv(&[
            "new",
            "--dir",
            "w",
            "--seed",
            "1",
            "--archetype",
            "realistic_earth",
        ]))
        .expect("parses");
        let brief = parse(&argv(&[
            "new",
            "--world-dir",
            "w",
            "--seed",
            "1",
            "--archetype",
            "realistic_earth",
        ]))
        .expect("parses");
        assert_eq!(contract, brief);
        assert_eq!(
            contract,
            Command::New {
                world_dir: PathBuf::from("w"),
                seed: 1,
                archetype: "realistic_earth".to_owned(),
                name: None,
            }
        );
    }

    #[test]
    fn the_equals_form_is_accepted() {
        let command = parse(&argv(&["info", "--world-dir=w"])).expect("parses");
        assert_eq!(
            command,
            Command::Info {
                world_dir: PathBuf::from("w")
            }
        );
    }

    #[test]
    fn a_missing_required_flag_is_a_usage_error_naming_it() {
        let error = parse(&argv(&["new", "--world-dir", "w", "--seed", "1"])).expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(
            error.message().contains("--archetype"),
            "{}",
            error.message()
        );
    }

    #[test]
    fn an_unknown_flag_is_refused_with_the_accepted_set() {
        let error =
            parse(&argv(&["info", "--world-dir", "w", "--verbose=on"])).expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(error.message().contains("--verbose"), "{}", error.message());
        assert!(
            error.message().contains("--world-dir/--dir"),
            "{}",
            error.message()
        );
    }

    #[test]
    fn a_repeated_flag_is_refused_instead_of_silently_resolved() {
        let error = parse(&argv(&["info", "--dir", "a", "--world-dir", "b"])).expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(
            error.message().contains("more than once"),
            "{}",
            error.message()
        );
    }

    #[test]
    fn a_dangling_flag_is_refused() {
        let error = parse(&argv(&["info", "--world-dir"])).expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
    }

    #[test]
    fn a_bad_number_is_a_usage_error() {
        let error =
            parse(&argv(&["tick", "--world-dir", "w", "--ticks", "many"])).expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(error.message().contains("--ticks"), "{}", error.message());
    }

    #[test]
    fn an_unknown_subcommand_names_the_known_ones() {
        let error = parse(&argv(&["frobnicate"])).expect_err("refused");
        assert!(
            error.message().contains("new, tick, info"),
            "{}",
            error.message()
        );
    }

    #[test]
    fn no_arguments_prints_the_usage_text() {
        let error = parse(&[]).expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(error.message().contains("USAGE:"), "{}", error.message());
    }

    #[test]
    fn query_parses_limit_and_cursor() {
        let command = parse(&argv(&[
            "query",
            "--world-dir",
            "w",
            "--view",
            "being_list",
            "--limit",
            "5",
            "--cursor",
            "p1.x",
        ]))
        .expect("parses");
        assert_eq!(
            command,
            Command::Query {
                world_dir: PathBuf::from("w"),
                view: "being_list".to_owned(),
                limit: Some(5),
                cursor: Some("p1.x".to_owned()),
            }
        );
    }
}
