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
                  [--beings <n>] [--region <name>[,<name>...]]
  worldctl tick   --world-dir <dir> --ticks <n>
  worldctl info   --world-dir <dir>
  worldctl save   --world-dir <dir>
  worldctl replay --world-dir <dir> --to <tick>
  worldctl query  --world-dir <dir> --view <view> [--limit <n>] [--cursor <c>]
  worldctl explain --world-dir <dir> (--tick <n> | --event <event-id>) [--depth <n>]
  worldctl command --world-dir <dir> --kind <kind> [--command-id <id>]
                   [--location <id>] [--tax-bp <n>] [--being <id>]
                   [--amount <n>] [--intent <text>]
                   [--field <name>] [--value <n>]
                   [--region <id>] [--censorship-bp <n>]
                   [--parcel <id>] [--improved-bp <n>] [--practice <name>] [--ticks <n>]
  worldctl astro  --world-dir <dir> --city <name|id> [--minute <n>]
  worldctl astro  --lat <deg> --lon <deg> --date <YYYY-MM-DD>
                  [--tz-minutes <n>] [--minute <n>]
  worldctl almanac --world-dir <dir> [--tick <n>]
  worldctl content --action <inspect|migrate|rules> --pack-dir <dir> [--out <dir>]
  worldctl access --world-dir <dir> --action <init|add|list>
                  [--name <user>] [--role <observer|operator>] [--token <token>]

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
  `replay` never writes: it re-simulates on a scratch copy and leaves the index untouched.
  `command` submits one player command and advances --ticks (default 1) in the same
  process before saving: the command queue is in memory only, so a command that is not
  advanced in this process would be lost.
  `access` manages <world>/access/users.json. `add` stores only the BLAKE3 digest of
  --token; the token itself is never echoed. Set WORLD_ACCESS_USER and
  WORLD_ACCESS_TOKEN to authenticate; without that file the process role
  (WORLD_ACCESS_ROLE) is used for compatibility.";

/// One parsed invocation.
#[derive(Debug, Clone, PartialEq)]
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
        /// Optional start-population size (R20). `None` = R19's 28-person default.
        beings: Option<u32>,
        /// Optional Region names (R20). Empty = every region.
        regions: Vec<String>,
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
    /// 提交一条玩家命令并在同一进程里推进它落地（R31）。
    Command {
        /// The existing world directory.
        world_dir: PathBuf,
        /// set_market_tax / treasury_grant / order_being.
        kind: String,
        /// Optional idempotency key; defaults to a deterministic value.
        command_id: Option<String>,
        /// Market or location id for set_market_tax.
        location: Option<String>,
        /// New tax rate in basis points for set_market_tax.
        tax_bp: Option<u16>,
        /// Target being for treasury_grant / order_being.
        being: Option<String>,
        /// Amount for treasury_grant.
        amount: Option<i64>,
        /// Intent name for order_being.
        intent: Option<String>,
        /// Civil-law field name for set_civil_law (R47).
        field: Option<String>,
        /// New value for set_civil_law; inheritance_rule uses 0/1/2 (R47).
        value: Option<i64>,
        /// `set_censorship` 的目标区域 id（R52）。
        region: Option<String>,
        /// `set_censorship` 的新审查级别，万分比（R52）。
        censorship_bp: Option<u16>,
        /// `improve_parcel` 的目标地块 id（R79）。
        parcel: Option<String>,
        /// `improve_parcel` 的新改良度，万分比（R79）。
        improved_bp: Option<u16>,
        /// `set_parcel_practice` 的措施名：generic / contour（R81）。
        practice: Option<String>,
        /// How many ticks to advance in this process (default 1).
        ticks: u32,
    },
    /// 打印太阳时间投影（R34/R35）：日出、日落、太阳正午、昼长。
    Astro {
        /// 可选：世界目录（与 `--city` 一起用时按世界当前 tick 投影）。
        world_dir: Option<PathBuf>,
        /// 可选：城市名或 id 计数（需要 `--world-dir`）。
        city: Option<String>,
        /// 纬度，度（直接坐标模式）。
        latitude_deg: Option<f64>,
        /// 经度，度（直接坐标模式）。
        longitude_deg: Option<f64>,
        /// 公历日期，`YYYY-MM-DD`（直接坐标模式）。
        date: Option<String>,
        /// UTC 偏移分钟（直接坐标模式，默认 0）。
        tz_minutes: Option<i32>,
        /// 可选：同时打印该当地分钟的太阳高度。
        minute: Option<i32>,
    },
    /// 打印节气与月相投影（R36）：当地公历时刻、当前节气、下次交节、月相。
    Almanac {
        /// 世界目录。
        world_dir: PathBuf,
        /// 可选：要投影的 tick（默认世界当前 tick）。
        tick: Option<u64>,
    },
    /// 内容包的格式、能力与规则集编译（R50）。
    ///
    /// 三个动作：`inspect` 报告格式版本、能力、编译来源与摘要；`rules` 做严格编译，
    /// 两层对同一字段写了不同值就失败；`migrate` 把旧格式包迁移到 `--out`。
    Content {
        /// inspect / migrate / rules。
        action: String,
        /// 内容包目录（含 manifest.json 的那一层）。
        pack_dir: PathBuf,
        /// `migrate` 的输出目录；不覆盖源目录。
        out_dir: Option<PathBuf>,
    },
    /// 管理世界本地的访问目录（R67）：初始化、添加用户、列出用户。
    Access {
        /// 已有的世界目录。
        world_dir: PathBuf,
        /// init / add / list。
        action: String,
        /// 用户名（`add` 必填）。
        name: Option<String>,
        /// observer / operator（`add` 必填）。
        role: Option<String>,
        /// 明文 token；只用于计算摘要，不落盘、不回显。
        token: Option<String>,
    },
    /// Print [`USAGE_TEXT`] and succeed.
    Help,
}

/// The subcommand names, in the order the usage text lists them.
const SUBCOMMANDS: [&str; 12] = [
    "new", "tick", "info", "save", "replay", "query", "explain", "command", "astro", "almanac",
    "content", "access",
];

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
            let beings = match args.take(&["beings"])? {
                Some(text) => Some(parse_u32(&text, "--beings")?),
                None => None,
            };
            let regions = match args.take(&["region"])? {
                Some(text) => parse_regions(&text)?,
                None => Vec::new(),
            };
            args.finish(
                "new",
                "--world-dir/--dir, --seed, --archetype, --name, --beings, --region",
            )?;
            Ok(Command::New {
                world_dir,
                seed,
                archetype,
                name,
                beings,
                regions,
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
        "command" => {
            let world_dir = args.world_dir("command")?;
            let kind = args.require("kind", "command")?;
            let command_id = args.take(&["command-id"])?;
            let location = args.take(&["location"])?;
            let tax_bp = match args.take(&["tax-bp"])? {
                Some(text) => {
                    let value = parse_u32(&text, "--tax-bp")?;
                    Some(u16::try_from(value).map_err(|_| {
                        ToolError::usage("--tax-bp must fit in 16 bits (0..=10000)")
                    })?)
                }
                None => None,
            };
            let being = args.take(&["being"])?;
            let amount = match args.take(&["amount"])? {
                Some(text) => Some(text.parse::<i64>().map_err(|error| {
                    ToolError::usage(format!("--amount must be an i64: {error}"))
                })?),
                None => None,
            };
            let intent = args.take(&["intent"])?;
            let field = args.take(&["field"])?;
            let value = match args.take(&["value"])? {
                Some(text) => Some(text.parse::<i64>().map_err(|error| {
                    ToolError::usage(format!("--value must be an i64: {error}"))
                })?),
                None => None,
            };
            let ticks = match args.take(&["ticks"])? {
                Some(text) => parse_u32(&text, "--ticks")?,
                None => 1,
            };
            let region = args.take(&["region"])?;
            let censorship_bp = match args.take(&["censorship-bp", "level"])? {
                Some(text) => {
                    let value = parse_u32(&text, "--censorship-bp")?;
                    Some(u16::try_from(value).map_err(|_| {
                        ToolError::usage("--censorship-bp must fit in 16 bits (0..=10000)")
                    })?)
                }
                None => None,
            };
            let parcel = args.take(&["parcel"])?;
            let improved_bp = match args.take(&["improved-bp"])? {
                Some(text) => {
                    let value = parse_u32(&text, "--improved-bp")?;
                    Some(u16::try_from(value).map_err(|_| {
                        ToolError::usage("--improved-bp must fit in 16 bits (0..=10000)")
                    })?)
                }
                None => None,
            };
            let practice = args.take(&["practice"])?;
            args.finish(
                "command",
                "--world-dir/--dir, --kind, --command-id, --location, --tax-bp, --being, --amount, --intent, --field, --value, --region, --censorship-bp, --parcel, --improved-bp, --practice, --ticks",
            )?;
            Ok(Command::Command {
                world_dir,
                kind,
                command_id,
                location,
                tax_bp,
                being,
                amount,
                intent,
                field,
                value,
                region,
                censorship_bp,
                parcel,
                improved_bp,
                practice,
                ticks,
            })
        }
        "astro" => {
            let world_dir = args.take(&["world-dir", "dir"])?.map(PathBuf::from);
            let city = args.take(&["city"])?;
            let latitude_deg = match args.take(&["lat"])? {
                Some(text) => Some(parse_f64(&text, "--lat")?),
                None => None,
            };
            let longitude_deg = match args.take(&["lon"])? {
                Some(text) => Some(parse_f64(&text, "--lon")?),
                None => None,
            };
            let date = args.take(&["date"])?;
            let tz_minutes = match args.take(&["tz-minutes"])? {
                Some(text) => Some(parse_i32(&text, "--tz-minutes")?),
                None => None,
            };
            let minute = match args.take(&["minute"])? {
                Some(text) => Some(parse_i32(&text, "--minute")?),
                None => None,
            };
            args.finish(
                "astro",
                "--world-dir/--dir, --city, --lat, --lon, --date, --tz-minutes, --minute",
            )?;

            if city.is_some() && world_dir.is_none() {
                return Err(ToolError::usage(
                    "astro --city needs --world-dir: the city id only exists inside a world",
                ));
            }
            let direct = latitude_deg.is_some() || longitude_deg.is_some() || date.is_some();
            if city.is_some() && direct {
                return Err(ToolError::usage(
                    "astro takes either --world-dir with --city, or --lat/--lon/--date, not both",
                ));
            }
            if city.is_none()
                && (latitude_deg.is_none() || longitude_deg.is_none() || date.is_none())
            {
                return Err(ToolError::usage(
                    "astro needs --lat, --lon and --date (or --world-dir with --city)",
                ));
            }
            Ok(Command::Astro {
                world_dir,
                city,
                latitude_deg,
                longitude_deg,
                date,
                tz_minutes,
                minute,
            })
        }
        "almanac" => {
            let world_dir = args
                .take(&["world-dir", "dir"])?
                .ok_or_else(|| ToolError::usage("almanac needs --world-dir"))?;
            let tick = match args.take(&["tick"])? {
                Some(text) => Some(parse_u64(&text, "--tick")?),
                None => None,
            };
            args.finish("almanac", "--world-dir/--dir, --tick")?;
            Ok(Command::Almanac {
                world_dir: PathBuf::from(world_dir),
                tick,
            })
        }
        "content" => {
            let action = args.require("action", "content")?;
            if !matches!(action.as_str(), "inspect" | "migrate" | "rules") {
                return Err(ToolError::usage(format!(
                    "content --action must be inspect, migrate or rules; got {action:?}"
                )));
            }
            let pack_dir = args.require("pack-dir", "content")?;
            let out_dir = args.take(&["out"])?.map(PathBuf::from);
            if action == "migrate" && out_dir.is_none() {
                return Err(ToolError::usage(
                    "content --action migrate needs --out <dir>",
                ));
            }
            if action != "migrate" && out_dir.is_some() {
                return Err(ToolError::usage(
                    "content --action inspect/rules does not take --out",
                ));
            }
            args.finish("content", "--action, --pack-dir, --out")?;
            Ok(Command::Content {
                action,
                pack_dir: PathBuf::from(pack_dir),
                out_dir,
            })
        }
        "access" => {
            let world_dir = args.world_dir("access")?;
            let action = args.require("action", "access")?;
            if !matches!(action.as_str(), "init" | "add" | "list") {
                return Err(ToolError::usage(format!(
                    "access --action must be init, add or list; got {action:?}"
                )));
            }
            let name = args.take(&["name"])?;
            let role = args.take(&["role"])?;
            let token = args.take(&["token"])?;
            match action.as_str() {
                "add" => {
                    if name.is_none() || role.is_none() || token.is_none() {
                        return Err(ToolError::usage(
                            "access --action add needs --name, --role and --token",
                        ));
                    }
                }
                "init" | "list" => {
                    if name.is_some() || role.is_some() || token.is_some() {
                        return Err(ToolError::usage(format!(
                            "access --action {action} does not take --name/--role/--token"
                        )));
                    }
                }
                _ => unreachable!("action was validated above"),
            }
            args.finish(
                "access",
                "--world-dir/--dir, --action, --name, --role, --token",
            )?;
            Ok(Command::Access {
                world_dir,
                action,
                name,
                role,
                token,
            })
        }
        other => Err(ToolError::usage(format!(
            "unknown subcommand {other:?}; expected one of {}",
            SUBCOMMANDS.join(", ")
        ))),
    }
}

/// Parses a `f64` with a flag name in the diagnostic.
fn parse_f64(text: &str, flag: &str) -> Result<f64, ToolError> {
    text.parse::<f64>()
        .map_err(|error| ToolError::usage(format!("{flag} must be a number: {error}")))
}

/// Parses an `i32` with a flag name in the diagnostic.
fn parse_i32(text: &str, flag: &str) -> Result<i32, ToolError> {
    text.parse::<i32>()
        .map_err(|error| ToolError::usage(format!("{flag} must be an i32: {error}")))
}

/// Parses a `u32` with a flag name in the diagnostic.
fn parse_u32(text: &str, flag: &str) -> Result<u32, ToolError> {
    text.parse::<u32>()
        .map_err(|error| ToolError::usage(format!("{flag} must be a u32: {error}")))
}

/// Parses a `u64` with a flag name in the diagnostic.
fn parse_u64(text: &str, flag: &str) -> Result<u64, ToolError> {
    text.parse::<u64>()
        .map_err(|error| ToolError::usage(format!("{flag} must be a u64: {error}")))
}

/// Parses `--region tundra 1,tropical_rainforest 1` into exact Region names.
///
/// Commas are the separator because a Region name itself contains a space (`tundra 1`).
/// Blank entries are refused rather than silently dropped: `--region ,` would otherwise
/// mean "all regions", the opposite of what the user typed.
fn parse_regions(text: &str) -> Result<Vec<String>, ToolError> {
    let mut regions = Vec::new();
    for part in text.split(',') {
        let name = part.trim();
        if name.is_empty() {
            return Err(ToolError::usage(
                "--region must be one or more comma-separated Region names; blank names are not allowed",
            ));
        }
        if !regions.iter().any(|existing| existing == name) {
            regions.push(name.to_owned());
        }
    }
    Ok(regions)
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
                beings: None,
                regions: Vec::new(),
            }
        );
    }

    #[test]
    fn new_accepts_start_population_and_regions() {
        let command = parse(&argv(&[
            "new",
            "--world-dir",
            "w",
            "--seed",
            "1",
            "--archetype",
            "realistic_earth",
            "--beings",
            "3",
            "--region",
            "tundra 1,tundra 1,tropical_rainforest 1",
        ]))
        .expect("parses");
        assert_eq!(
            command,
            Command::New {
                world_dir: PathBuf::from("w"),
                seed: 1,
                archetype: "realistic_earth".to_owned(),
                name: None,
                beings: Some(3),
                regions: vec!["tundra 1".to_owned(), "tropical_rainforest 1".to_owned()],
            }
        );
    }

    #[test]
    fn a_blank_region_is_a_usage_error() {
        let error = parse(&argv(&[
            "new",
            "--world-dir",
            "w",
            "--seed",
            "1",
            "--archetype",
            "realistic_earth",
            "--region",
            "tundra 1,",
        ]))
        .expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(error.message().contains("--region"), "{}", error.message());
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
    fn command_parses_every_field_with_a_default_tick() {
        let command = parse(&argv(&[
            "command",
            "--world-dir",
            "w",
            "--kind",
            "set_market_tax",
            "--location",
            "loc",
            "--tax-bp",
            "800",
        ]))
        .expect("parses");
        assert_eq!(
            command,
            Command::Command {
                world_dir: PathBuf::from("w"),
                kind: "set_market_tax".to_owned(),
                command_id: None,
                location: Some("loc".to_owned()),
                tax_bp: Some(800),
                being: None,
                amount: None,
                intent: None,
                field: None,
                value: None,
                region: None,
                censorship_bp: None,
                parcel: None,
                improved_bp: None,
                practice: None,
                ticks: 1,
            }
        );
    }

    #[test]
    fn command_parses_the_censorship_pair() {
        let command = parse(&argv(&[
            "command",
            "--world-dir",
            "w",
            "--kind",
            "set_censorship",
            "--region",
            "r",
            "--censorship-bp",
            "6000",
        ]))
        .expect("parses");
        assert_eq!(
            command,
            Command::Command {
                world_dir: PathBuf::from("w"),
                kind: "set_censorship".to_owned(),
                command_id: None,
                location: None,
                tax_bp: None,
                being: None,
                amount: None,
                intent: None,
                field: None,
                value: None,
                region: Some("r".to_owned()),
                censorship_bp: Some(6_000),
                parcel: None,
                improved_bp: None,
                practice: None,
                ticks: 1,
            }
        );
    }

    #[test]
    fn command_parses_the_improve_parcel_pair() {
        let command = parse(&argv(&[
            "command",
            "--world-dir",
            "w",
            "--kind",
            "improve_parcel",
            "--parcel",
            "p1",
            "--improved-bp",
            "10000",
        ]))
        .expect("parses");
        assert_eq!(
            command,
            Command::Command {
                world_dir: PathBuf::from("w"),
                kind: "improve_parcel".to_owned(),
                command_id: None,
                location: None,
                tax_bp: None,
                being: None,
                amount: None,
                intent: None,
                field: None,
                value: None,
                region: None,
                censorship_bp: None,
                parcel: Some("p1".to_owned()),
                improved_bp: Some(10_000),
                practice: None,
                ticks: 1,
            }
        );
    }

    #[test]
    fn command_parses_the_parcel_practice_pair() {
        let command = parse(&argv(&[
            "command",
            "--world-dir",
            "w",
            "--kind",
            "set_parcel_practice",
            "--parcel",
            "p1",
            "--practice",
            "contour",
        ]))
        .expect("parses");
        assert_eq!(
            command,
            Command::Command {
                world_dir: PathBuf::from("w"),
                kind: "set_parcel_practice".to_owned(),
                command_id: None,
                location: None,
                tax_bp: None,
                being: None,
                amount: None,
                intent: None,
                field: None,
                value: None,
                region: None,
                censorship_bp: None,
                parcel: Some("p1".to_owned()),
                improved_bp: None,
                practice: Some("contour".to_owned()),
                ticks: 1,
            }
        );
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

    #[test]
    fn almanac_requires_a_world_dir() {
        let error = parse(&argv(&["almanac"])).expect_err("needs --world-dir");
        assert_eq!(error.exit(), crate::error::Exit::Usage);
        assert!(format!("{error}").contains("--world-dir"));
    }

    #[test]
    fn almanac_accepts_an_optional_tick() {
        let command =
            parse(&argv(&["almanac", "--world-dir", "w", "--tick", "8760"])).expect("parses");
        assert_eq!(
            command,
            Command::Almanac {
                world_dir: PathBuf::from("w"),
                tick: Some(8760),
            }
        );
        let default = parse(&argv(&["almanac", "--dir", "w"])).expect("parses");
        assert_eq!(
            default,
            Command::Almanac {
                world_dir: PathBuf::from("w"),
                tick: None,
            }
        );
    }

    #[test]
    fn access_parses_management_actions() {
        let add = parse(&argv(&[
            "access",
            "--world-dir",
            "w",
            "--action",
            "add",
            "--name",
            "alice",
            "--role",
            "operator",
            "--token",
            "alice-token-0123456",
        ]))
        .expect("parses");
        assert_eq!(
            add,
            Command::Access {
                world_dir: PathBuf::from("w"),
                action: "add".to_owned(),
                name: Some("alice".to_owned()),
                role: Some("operator".to_owned()),
                token: Some("alice-token-0123456".to_owned()),
            }
        );

        let list = parse(&argv(&["access", "--dir", "w", "--action", "list"])).expect("parses");
        assert_eq!(
            list,
            Command::Access {
                world_dir: PathBuf::from("w"),
                action: "list".to_owned(),
                name: None,
                role: None,
                token: None,
            }
        );

        let error = parse(&argv(&[
            "access", "--dir", "w", "--action", "add", "--name", "alice",
        ]))
        .expect_err("missing role/token");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(error.message().contains("--role"), "{}", error.message());
    }
}
