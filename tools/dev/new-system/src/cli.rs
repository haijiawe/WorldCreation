//! Command line surface and input validation.
//!
//! `new-system --crate <crate-dir> --name <system-name> [--stage <Stage>] [--dry-run]`
//!
//! Everything a human could get wrong is validated here *before* any path is touched:
//! flag spelling, missing values, the snake_case system name, and the stage token.

use std::path::PathBuf;

use crate::error::ToolError;
use crate::stage::Stage;

pub const USAGE: &str = "\
new-system — scaffold a deterministic simulation System skeleton

usage:
  new-system --crate <crate-dir> --name <system-name> [--stage <Stage>] [--dry-run]
             [--help]

arguments:
  --crate <dir>    an existing crate directory whose parent is named `crates/`;
                   anything else is refused (exit 2), nothing is created outside it
  --name <snake>   snake_case system name; becomes `<crate>/src/systems/<name>.rs`
                   and `pub mod <name>;` in `<crate>/src/systems/mod.rs`
  --stage <Stage>  fixed stage vocabulary (docs/05 §4.2), default: DerivePhysical
                     ValidateInputs, DerivePhysical, Sense, DecideLocal,
                     ApplyAcceptedProposals, ResolveDomains, CommitFacts,
                     BuildProjections, SnapshotBoundary
  --dry-run        print the files and diffs, write nothing
  -h, --help       print this help

what is written (all inside the resolved crate):
  src/systems/<name>.rs   SystemMetaDescriptor skeleton + placeholder unit test
  src/systems/mod.rs      created if absent; `pub mod <name>;` inserted once, in order
  src/lib.rs              `pub mod systems;` inserted once, before `#[cfg(test)]`

guarantees:
  * duplicate system name → exit 2, never an overwrite
  * the same module declaration is never inserted twice (re-running is a no-op)
  * no file outside the canonicalised crate directory is ever written
  * symlinked crate/src/systems directories are refused

exit codes:
  0  scaffold written (or dry-run printed)
  2  refused input: bad flag, bad name, duplicate, bad stage, path outside `crates/`
  1  unexpected I/O failure while carrying out a valid request
";

/// Validated invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// Raw `--crate` value as given; resolved and canonicalised in [`crate::paths`].
    pub crate_dir: PathBuf,
    /// Validated snake_case system name.
    pub name: String,
    pub stage: Stage,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    Run(Args),
    Help,
}

/// Parse an argument list that does **not** include the executable name.
pub fn parse(argv: &[String]) -> Result<Invocation, ToolError> {
    let mut crate_dir: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut stage: Option<Stage> = None;
    let mut dry_run = false;
    let mut index = 0;

    while index < argv.len() {
        let raw = argv[index].as_str();
        let (flag, inline_value) = match raw.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_string())),
            None => (raw, None),
        };

        match flag {
            "--crate" => {
                if crate_dir.is_some() {
                    return Err(ToolError::usage("--crate was given more than once"));
                }
                let value = value_for(argv, &mut index, flag, inline_value)?;
                if value.trim().is_empty() {
                    return Err(ToolError::usage("--crate requires a non-empty directory"));
                }
                crate_dir = Some(PathBuf::from(value));
            }
            "--name" => {
                if name.is_some() {
                    return Err(ToolError::usage("--name was given more than once"));
                }
                let value = value_for(argv, &mut index, flag, inline_value)?;
                name = Some(validate_system_name(&value)?.to_string());
            }
            "--stage" => {
                if stage.is_some() {
                    return Err(ToolError::usage("--stage was given more than once"));
                }
                let value = value_for(argv, &mut index, flag, inline_value)?;
                stage = Some(Stage::parse(&value)?);
            }
            "--dry-run" => {
                if inline_value.is_some() {
                    return Err(ToolError::usage("--dry-run takes no value"));
                }
                dry_run = true;
            }
            "-h" | "--help" => {
                if inline_value.is_some() {
                    return Err(ToolError::usage("--help takes no value"));
                }
                return Ok(Invocation::Help);
            }
            other if other.starts_with('-') => {
                return Err(ToolError::usage(format!(
                    "unknown argument {other:?}; run with --help"
                )));
            }
            other => {
                return Err(ToolError::usage(format!(
                    "unexpected positional argument {other:?}; every input is a named flag, \
                     run with --help"
                )));
            }
        }
        index += 1;
    }

    let crate_dir = crate_dir
        .ok_or_else(|| ToolError::usage("--crate <crate-dir> is required; run with --help"))?;
    let name =
        name.ok_or_else(|| ToolError::usage("--name <system-name> is required; run with --help"))?;

    Ok(Invocation::Run(Args {
        crate_dir,
        name,
        stage: stage.unwrap_or(Stage::DEFAULT),
        dry_run,
    }))
}

fn value_for(
    argv: &[String],
    index: &mut usize,
    flag: &str,
    inline: Option<String>,
) -> Result<String, ToolError> {
    if let Some(value) = inline {
        if value.is_empty() {
            return Err(ToolError::usage(format!("{flag} requires a value")));
        }
        return Ok(value);
    }
    let value = argv
        .get(*index + 1)
        .ok_or_else(|| ToolError::usage(format!("{flag} requires a value")))?;
    if value.starts_with('-') {
        return Err(ToolError::usage(format!(
            "{flag} requires a value, got the flag {value:?}"
        )));
    }
    *index += 1;
    Ok(value.clone())
}

/// Names that would clash with this tool's own layout or with Rust itself.
const RESERVED_STEMS: [&str; 4] = ["lib", "main", "mod", "systems"];

const RESERVED_KEYWORDS: [&str; 51] = [
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "union", "unsafe", "unsized", "use", "virtual", "where", "while",
];

/// Validate a system name as snake_case module identifier.
///
/// The rules are deliberately narrower than "any Rust identifier": the name is a file stem, a
/// module name and a registry id at once, so it must be stable and collision-free.
pub fn validate_system_name(raw: &str) -> Result<&str, ToolError> {
    if raw.is_empty() {
        return Err(ToolError::usage("--name must not be empty"));
    }
    if raw.len() > 64 {
        return Err(ToolError::usage(format!(
            "--name {raw:?} is {} bytes; the limit is 64",
            raw.len()
        )));
    }
    if raw.trim() != raw {
        return Err(ToolError::usage(format!(
            "--name {raw:?} has leading or trailing whitespace"
        )));
    }
    if !raw
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
    {
        return Err(ToolError::usage(format!(
            "--name {raw:?} must start with a lowercase ASCII letter"
        )));
    }
    for character in raw.chars() {
        if !(character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_') {
            return Err(ToolError::usage(format!(
                "--name {raw:?} must be snake_case: lowercase ASCII letters, digits and \
                 underscores only (rejected {character:?})"
            )));
        }
    }
    if raw.ends_with('_') {
        return Err(ToolError::usage(format!(
            "--name {raw:?} must not end with an underscore"
        )));
    }
    if RESERVED_STEMS.contains(&raw) {
        return Err(ToolError::usage(format!(
            "--name {raw:?} is reserved by the crate layout; pick a different system name"
        )));
    }
    if RESERVED_KEYWORDS.contains(&raw) {
        return Err(ToolError::usage(format!(
            "--name {raw:?} is a Rust keyword and cannot be a module name"
        )));
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn parses_the_documented_invocation() {
        let parsed = parse(&args(&[
            "--crate",
            "crates/world-domain",
            "--name",
            "sample_system",
            "--stage",
            "Sense",
        ]))
        .unwrap();
        let Invocation::Run(parsed) = parsed else {
            panic!("expected a run invocation");
        };
        assert_eq!(parsed.crate_dir, PathBuf::from("crates/world-domain"));
        assert_eq!(parsed.name, "sample_system");
        assert_eq!(parsed.stage, Stage::Sense);
        assert!(!parsed.dry_run);
    }

    #[test]
    fn stage_defaults_to_derive_physical() {
        let Invocation::Run(parsed) =
            parse(&args(&["--crate", "crates/x", "--name", "a_b"])).unwrap()
        else {
            panic!("expected a run invocation");
        };
        assert_eq!(parsed.stage, Stage::DEFAULT);
    }

    #[test]
    fn accepts_inline_flag_values() {
        let Invocation::Run(parsed) = parse(&args(&["--crate=crates/x", "--name=a_b"])).unwrap()
        else {
            panic!("expected a run invocation");
        };
        assert_eq!(parsed.crate_dir, PathBuf::from("crates/x"));
        assert_eq!(parsed.name, "a_b");
    }

    #[test]
    fn rejects_missing_required_flags() {
        let error = parse(&args(&["--crate", "crates/x"])).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("--name"), "{error}");

        let error = parse(&args(&["--name", "a_b"])).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("--crate"), "{error}");
    }

    #[test]
    fn rejects_unknown_flags_and_positionals() {
        assert_eq!(
            parse(&args(&["--crate", "crates/x", "--name", "a_b", "--force"]))
                .unwrap_err()
                .exit_code(),
            2
        );
        assert_eq!(parse(&args(&["crates/x"])).unwrap_err().exit_code(), 2);
    }

    #[test]
    fn rejects_flag_without_value() {
        let error = parse(&args(&["--crate", "crates/x", "--name"])).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("--name"), "{error}");
        // A following flag must not be swallowed as a value.
        let error = parse(&args(&["--crate", "--name", "a_b"])).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("--crate"), "{error}");
    }

    #[test]
    fn rejects_duplicate_flags() {
        let error = parse(&args(&[
            "--crate", "crates/x", "--crate", "crates/y", "--name", "a_b",
        ]))
        .unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("more than once"), "{error}");
    }

    #[test]
    fn help_is_not_an_error() {
        assert_eq!(parse(&args(&["--help"])).unwrap(), Invocation::Help);
        assert_eq!(parse(&args(&["-h"])).unwrap(), Invocation::Help);
    }

    #[test]
    fn accepts_valid_snake_case_names() {
        for name in ["a", "sample_system", "sense2", "a_b_c", "x1_y2"] {
            assert_eq!(validate_system_name(name).unwrap(), name);
        }
    }

    #[test]
    fn rejects_bad_names_with_exit_2() {
        for bad in [
            "",
            "Bad-Name",
            "BadName",
            "9lives",
            "_leading",
            "trailing_",
            "has space",
            "kebab-case",
            "with.dot",
            "sampleSystem",
        ] {
            let error = validate_system_name(bad)
                .err()
                .unwrap_or_else(|| panic!("{bad:?} must be rejected"));
            assert_eq!(error.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn rejects_rust_keywords_and_layout_stems() {
        for reserved in ["mod", "self", "crate", "super", "systems", "lib", "main"] {
            assert_eq!(
                validate_system_name(reserved).unwrap_err().exit_code(),
                2,
                "{reserved}"
            );
        }
    }

    #[test]
    fn rejects_over_long_names() {
        let long = "a".repeat(65);
        assert_eq!(validate_system_name(&long).unwrap_err().exit_code(), 2);
        assert!(validate_system_name(&"a".repeat(64)).is_ok());
    }
}
