//! Command line surface. The exit-code contract lives here:
//!
//! * `0` — every check ran and found nothing,
//! * `1` — checks ran and found violations,
//! * `2` — the checker could not decide (bad rules file, missing workspace,
//!   unreadable source). Never `0` when a check did not run.

use std::path::{Path, PathBuf};

use crate::assets;
use crate::checks::{self, CheckReport, Coverage, CoverageLevel, EXTRA_RULES, Options, Outcome};
use crate::error::ToolError;
use crate::graph::{Graph, load_metadata};
use crate::rules::validate_rules;
use crate::selftest;

pub const USAGE: &str = "\
boundary-check — enforce docs/dependency-rules.json against the live cargo workspace

usage:
  boundary-check --rules <path> [--workspace-root <dir>] [--skip-db-scan] [--skip-determinism-scan] [--check-assets [--assets-root <dir>]]
  boundary-check --self-test
  boundary-check --explain [--rules <path>]

exit codes:
  0  all checks ran and found no violations
  1  violations found (one 'VIOLATION <path>:<line>: <rule>: <message>' line each)
  2  tool error: the checker could not decide, so it refuses to report success

checks beyond the JSON schema (deliberate, not heuristics):
  deterministic-async        tokio::spawn / Runtime::new / block_on in crates/world-*/{src,tests,benches,examples,<crate root>}
  nondeterministic-clock     Instant::now / SystemTime::now / std::time::Instant::now /
                             std::time::SystemTime::now / chrono Utc::now / Utc::now / Local::now /
                             quanta::Instant / quanta::Clock / quanta::now / coarsetime
                             in crates/world-*/{src,tests,benches,examples,<crate root>}
  deterministic-sleep        tokio::time::sleep / std::thread::sleep / thread::sleep
                             in crates/world-*/{src,tests,benches,examples,<crate root>}
  deterministic-rng          rand::thread_rng / thread_rng() / Uuid::new_v4 in crates/world-*/{src,tests,benches,examples,<crate root>}
  deterministic-allowlist    every deterministic_scan.wall_clock_allow entry needs a non-empty
                             reason, at least one real clock/sleep site under the path it names,
                             and must stay within its declared max_sites; deterministic_scan.io_allow
                             entries follow the same contract (reason, a covered file, at least one
                             real IO site, max_sites)
  deterministic-io           no std::fs:: / std::net:: / std::process:: / std::env::var / reqwest:: /
                             tokio::net / tokio::fs / tokio::process / rusqlite:: / TcpStream /
                             TcpListener / UdpSocket in a module whose rules entry declares
                             \"io_free\": true (std::io:: is deliberately NOT a needle: serialising
                             into Vec<u8> is pure; include!/include_str!/include_bytes! are
                             compile-time inlines; comments and string/char literals are skipped)
  module-ownership           every cargo workspace member must be covered by a module entry

  The scanned path kinds and the host-time exceptions are declared in the rules file's
  top-level \"deterministic_scan\" key (paths / wall_clock_allow / wall_clock_allow_rationale).
  Each paths entry names a directory under the crate, or \".\" for the crate root's own files
  (build.rs and any other top-level code file, scanned non-recursively).
  Defaults are {src,tests,benches,examples,<crate root>} and no exception. Each allowance names a repo-relative file
  or directory, a mandatory reason, and a mandatory max_sites bound; the checker prints every
  entry with its reason, its bound and the exact file:line sites it excuses. A stale entry that
  excuses nothing, an entry without a reason, and an entry over its max_sites are all violations
  (a missing max_sites, like any other malformed field, is a tool error: exit 2).
  Allowances excuse host-time rules only: RNG and async red lines always fire.

  The io-free red line is opt-in per module: a module entry in docs/dependency-rules.json that
  declares \"io_free\": true is scanned as .rs source under its own paths, and any IO call there is
  a violation. A module entry that says nothing is NOT scanned. Exceptions are declared in
  deterministic_scan.io_allow with the same contract as wall_clock_allow (repo-relative path,
  mandatory reason, mandatory max_sites, stale entry is a violation, a missing max_sites is a tool
  error: exit 2). The scan is a text approximation; its blind spots are printed by --explain.

content asset checks (--check-assets, docs/02-directory-rules.md §8.1):
  verifies <workspace-root>/assets/content (or --assets-root <dir>) against its manifest.json:
  assets-manifest          manifest.json exists and parses, carries an integer dataset_version >= 1
                           and a non-empty files array; every listed file exists; every other .json
                           data file on disk is listed (manifest.json itself and *.md files are exempt)
  assets-hash              per-file bytes/sha256 match the disk, and the manifest content_hash and
                           total_bytes match its own listing (the package hashes with sha256, not blake3)
  assets-json              every listed .json data file parses
  assets-dataset-version   every data file declares the manifest dataset_version (dataset_version, or
                           the x-dataset-version alias, must be equal)
  assets-float             templates/**.json and rules/**.json hold integers only — no JSON float
  --check-assets alone runs the asset checks without --rules; --rules alone does not check assets.
  --assets-root requires --check-assets.
";

#[derive(Debug, Clone, Default)]
pub struct Cli {
    pub rules: Option<PathBuf>,
    pub workspace_root: Option<PathBuf>,
    pub skip_db_scan: bool,
    pub skip_determinism_scan: bool,
    pub check_assets: bool,
    pub assets_root: Option<PathBuf>,
    pub explain: bool,
    pub self_test: bool,
    pub help: bool,
}

pub fn parse(args: &[String]) -> Result<Cli, ToolError> {
    let mut cli = Cli::default();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--rules" => {
                cli.rules = Some(PathBuf::from(next_value(args, &mut index, "--rules")?));
            }
            "--workspace-root" => {
                cli.workspace_root = Some(PathBuf::from(next_value(
                    args,
                    &mut index,
                    "--workspace-root",
                )?));
            }
            "--skip-db-scan" => cli.skip_db_scan = true,
            "--skip-determinism-scan" => cli.skip_determinism_scan = true,
            "--check-assets" => cli.check_assets = true,
            "--assets-root" => {
                cli.assets_root = Some(PathBuf::from(next_value(
                    args,
                    &mut index,
                    "--assets-root",
                )?));
            }
            "--explain" => cli.explain = true,
            "--self-test" => cli.self_test = true,
            "--help" | "-h" => cli.help = true,
            other => {
                return Err(ToolError::new(format!(
                    "unknown argument {other:?}; run with --help"
                )));
            }
        }
        index += 1;
    }
    if cli.assets_root.is_some() && !cli.check_assets {
        return Err(ToolError::new(
            "--assets-root <dir> only selects the content package verified by --check-assets; add \
             --check-assets or drop --assets-root",
        ));
    }
    Ok(cli)
}

fn next_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, ToolError> {
    let value = args
        .get(*index + 1)
        .ok_or_else(|| ToolError::new(format!("{flag} requires a value")))?;
    if value.starts_with("--") {
        return Err(ToolError::new(format!(
            "{flag} requires a value, got the flag {value:?}"
        )));
    }
    *index += 1;
    Ok(value.clone())
}

/// Entry point used by `main`. Owns all printing and the exit code.
pub fn run(args: &[String]) -> i32 {
    let cli = match parse(args) {
        Ok(cli) => cli,
        Err(error) => {
            eprintln!("boundary-check: error: {error}");
            return 2;
        }
    };

    if cli.help {
        print!("{USAGE}");
        return 0;
    }

    if cli.self_test {
        return match selftest::run() {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("boundary-check: self-test error: {error}");
                2
            }
        };
    }

    if cli.explain {
        print_coverage();
        if cli.rules.is_none() && !cli.check_assets {
            return 0;
        }
    }

    match execute(&cli) {
        Ok(report) => {
            for violation in &report.violations {
                println!("{}", violation.render());
            }
            println!("{}", report.summary());
            for note in &report.notes {
                println!("note: {note}");
            }
            match report.outcome() {
                Outcome::Clean => 0,
                _ => 1,
            }
        }
        Err(error) => {
            eprintln!("boundary-check: error: {error}");
            2
        }
    }
}

/// Run the checks for a parsed CLI. Split from [`run`] so tests and
/// `--self-test` can use the library without spawning a process.
pub fn execute(cli: &Cli) -> Result<CheckReport, ToolError> {
    let root = workspace_root(cli)?;
    let mut report = match &cli.rules {
        Some(rules_path) => run_rules_checks(&root, cli, rules_path)?,
        None if cli.check_assets => {
            let mut report = CheckReport::default();
            report.notes.push(
                "assets-only run: --rules was not given, so docs/dependency-rules.json was NOT \
                 enforced (the assets check is an extension of the rules run, not a replacement)"
                    .to_string(),
            );
            report
        }
        None => {
            return Err(ToolError::new(
                "--rules <path> is required (or pass --check-assets to verify the content package \
                 only)",
            ));
        }
    };

    if cli.check_assets {
        assets::check(&root, cli.assets_root.as_deref(), &mut report)?;
    }

    report.normalize();
    Ok(report)
}

fn run_rules_checks(root: &Path, cli: &Cli, rules_path: &Path) -> Result<CheckReport, ToolError> {
    let rules_path = if rules_path.is_absolute() {
        rules_path.to_path_buf()
    } else {
        root.join(rules_path)
    };
    let raw = std::fs::read_to_string(&rules_path).map_err(|error| {
        ToolError::new(format!(
            "could not read rules file {}: {error}",
            rules_path.display()
        ))
    })?;
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let rules = validate_rules(raw)?;

    let metadata = load_metadata(root)?;
    let graph = Graph::build(&metadata)?;

    checks::run(
        root,
        &rules,
        &graph,
        &Options {
            skip_db_scan: cli.skip_db_scan,
            skip_determinism_scan: cli.skip_determinism_scan,
        },
    )
}

fn workspace_root(cli: &Cli) -> Result<PathBuf, ToolError> {
    let root = match &cli.workspace_root {
        Some(path) => absolutize(path)?,
        None => std::env::current_dir().map_err(|error| {
            ToolError::new(format!("could not read the current directory: {error}"))
        })?,
    };
    if !root.is_dir() {
        return Err(ToolError::new(format!(
            "workspace root {} is not a directory",
            root.display()
        )));
    }
    Ok(root)
}

fn absolutize(path: &Path) -> Result<PathBuf, ToolError> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .map_err(|error| {
                ToolError::new(format!("could not read the current directory: {error}"))
            })
    }
}

fn print_coverage() {
    println!("boundary-check: coverage of docs/dependency-rules.json");
    for Coverage {
        rule,
        level,
        detail,
    } in checks::COVERAGE
    {
        println!("  {rule}: {} — {detail}", level.as_str());
    }
    println!("boundary-check: extra rules not expressible in the JSON schema");
    for (rule, detail) in EXTRA_RULES {
        println!("  {rule}: {detail}");
    }
    println!(
        "boundary-check: deterministic-io known blind spots — {}",
        crate::io_scan::LIMITATIONS
    );
    println!(
        "boundary-check: rules-file strictness — unknown keys are a tool error (exit 2), never silently ignored; \
         allowed_dependencies_rationale / forbidden_dependencies_rationale / forbidden_technologies_rationale \
         are accepted as documentation only and change nothing"
    );
    let enforced = checks::COVERAGE
        .iter()
        .filter(|coverage| coverage.level == CoverageLevel::Enforced)
        .count();
    let partial = checks::COVERAGE
        .iter()
        .filter(|coverage| coverage.level == CoverageLevel::Partial)
        .count();
    let delegated = checks::COVERAGE
        .iter()
        .filter(|coverage| coverage.level == CoverageLevel::Delegated)
        .count();
    println!(
        "boundary-check: {} rules enforced, {} partial, {} delegated to other gates",
        enforced, partial, delegated
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn parses_the_justfile_invocation() {
        let cli = parse(&args(&["--rules", "docs/dependency-rules.json"])).unwrap();
        assert_eq!(cli.rules, Some(PathBuf::from("docs/dependency-rules.json")));
        assert!(!cli.self_test);
    }

    #[test]
    fn rejects_unknown_argument() {
        let error = parse(&args(&["--rulez", "x"])).unwrap_err();
        assert!(error.message().contains("--rulez"));
    }

    #[test]
    fn parses_the_asset_flags() {
        let cli = parse(&args(&["--check-assets", "--assets-root", "fixtures/pkg"])).unwrap();
        assert!(cli.check_assets);
        assert_eq!(cli.assets_root, Some(PathBuf::from("fixtures/pkg")));

        let cli = parse(&args(&[
            "--rules",
            "docs/dependency-rules.json",
            "--check-assets",
        ]))
        .unwrap();
        assert!(cli.check_assets);
        assert_eq!(cli.rules, Some(PathBuf::from("docs/dependency-rules.json")));
        assert_eq!(cli.assets_root, None);
    }

    #[test]
    fn assets_root_requires_check_assets() {
        let error = parse(&args(&["--assets-root", "somewhere"])).unwrap_err();
        assert!(error.message().contains("--check-assets"), "{error}");
    }

    #[test]
    fn missing_rules_still_names_check_assets_as_the_alternative() {
        let cli = parse(&args(&[])).unwrap();
        let error = execute(&cli).unwrap_err();
        assert!(error.message().contains("--rules"), "{error}");
        assert!(error.message().contains("--check-assets"), "{error}");
    }

    #[test]
    fn rejects_flag_without_value() {
        let error = parse(&args(&["--rules"])).unwrap_err();
        assert!(error.message().contains("--rules"));
        let error = parse(&args(&["--rules", "--explain"])).unwrap_err();
        assert!(error.message().contains("--explain"));
        let error = parse(&args(&["--assets-root", "--check-assets"])).unwrap_err();
        assert!(error.message().contains("--assets-root"), "{error}");
    }

    #[test]
    fn missing_rules_is_a_tool_error() {
        let cli = parse(&args(&[])).unwrap();
        let error = execute(&cli).unwrap_err();
        assert!(error.message().contains("--rules"), "{error}");
    }

    #[test]
    fn missing_rules_file_is_a_tool_error() {
        let cli = Cli {
            rules: Some(PathBuf::from("does/not/exist.json")),
            ..Cli::default()
        };
        let error = execute(&cli).unwrap_err();
        assert!(
            error.message().contains("could not read rules file"),
            "{error}"
        );
    }

    #[test]
    fn nonexistent_workspace_root_is_a_tool_error() {
        let cli = Cli {
            rules: Some(PathBuf::from("docs/dependency-rules.json")),
            workspace_root: Some(PathBuf::from("definitely-not-a-directory")),
            ..Cli::default()
        };
        let error = execute(&cli).unwrap_err();
        assert!(error.message().contains("not a directory"), "{error}");
    }
}
