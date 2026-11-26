//! Command line entry point for `world-golden`.
//!
//! One binary, four commands, three exit codes. There is no "auto-regenerate
//! on drift" mode: regenerating is a decision a human makes after reading the
//! diff, so it has to be typed out.

use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::ExitCode;

use world_golden::{
    EXPECTED_VECTOR_COUNT, GOLDEN_RELATIVE_PATH, WORLD_COUNT, count_vectors, golden_path, render,
    render_with_count,
};

/// The usage message, also shown by `--help`.
const USAGE: &str = "\
world-golden - the committed golden of world-gen's postcard bytes

usage:
  world-golden                 same as `--check`
  world-golden --check         exit 0 when the committed golden matches the generator
  world-golden --write         regenerate golden/world-golden.txt from the generator
  world-golden --print         write the rendered golden to stdout
  world-golden --help          show this message

exit codes:
  0  the golden and the generator agree
  1  they disagree (the first differing line is printed)
  2  usage error, or the golden could not be read or written";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("world-golden: {message}");
            ExitCode::from(2)
        }
    }
}

/// Parse the command line and execute it.
fn run() -> Result<ExitCode, String> {
    let mut args = env::args().skip(1);
    let command = args.next();
    if let Some(extra) = args.next() {
        return Err(format!(
            "expected exactly one command, found an extra argument `{extra}`\n\n{USAGE}"
        ));
    }
    match command.as_deref() {
        // No arguments is the check: a bare `world-golden` in CI must not be able
        // to rewrite the file by accident.
        None | Some("--check") => check(&golden_path()),
        Some("--write") => write(&golden_path()),
        Some("--print") => {
            print!("{}", render());
            Ok(ExitCode::SUCCESS)
        }
        Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    }
}

/// Write the rendered golden to `path`, creating `golden/` if needed.
fn write(path: &Path) -> Result<ExitCode, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    let (text, emitted) = render_with_count();
    fs::write(path, text.as_bytes())
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    println!(
        "wrote {} ({} bytes, {emitted} vectors)",
        path.display(),
        text.len()
    );
    Ok(ExitCode::SUCCESS)
}

/// Compare the committed golden with freshly rendered text.
///
/// Exit code 1 means drift. Every problem found is printed, but the *first*
/// differing line comes first: that is the line a human has to look at, and a
/// cascade of later differences is noise until it is understood.
fn check(path: &Path) -> Result<ExitCode, String> {
    let golden = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(format!(
                "{} is missing; run `world-golden --write` to create it",
                path.display()
            ));
        }
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    let (actual, emitted) = render_with_count();

    let mut problems: Vec<String> = Vec::new();
    let golden_vectors = count_vectors(&golden);
    if golden_vectors != EXPECTED_VECTOR_COUNT {
        problems.push(format!(
            "{} has {golden_vectors} vector lines, expected {EXPECTED_VECTOR_COUNT}",
            path.display()
        ));
    }
    if emitted != EXPECTED_VECTOR_COUNT {
        problems.push(format!(
            "the generator rendered {emitted} vector lines, expected {EXPECTED_VECTOR_COUNT}"
        ));
    }
    if golden.as_bytes() != actual.as_bytes() {
        problems.push(first_divergence(&golden, &actual));
    }
    if problems.is_empty() {
        println!(
            "ok: {} matches the generator ({golden_vectors} vectors, {WORLD_COUNT} archetype/seed worlds)",
            path.display()
        );
        return Ok(ExitCode::SUCCESS);
    }
    for problem in &problems {
        eprintln!("{problem}");
    }
    eprintln!(
        "regenerate {GOLDEN_RELATIVE_PATH} only after confirming the change is intentional: run \
         `world-golden --write`, then review the diff and put it in the commit message"
    );
    Ok(ExitCode::from(1))
}

/// Describe the first place where `golden` and `actual` differ.
///
/// Reports the line number and both sides, because "somewhere in 234 lines" is
/// not actionable. A byte-level difference with identical text lines (a missing
/// trailing newline, a CRLF file, a BOM) is called out separately: it has no
/// differing line to show.
fn first_divergence(golden: &str, actual: &str) -> String {
    for (index, (golden_line, actual_line)) in golden.lines().zip(actual.lines()).enumerate() {
        if golden_line != actual_line {
            return format!(
                "golden and generator disagree at line {}:\n  golden: {golden_line}\n  actual: {actual_line}",
                index + 1
            );
        }
    }
    let golden_lines = golden.lines().count();
    let actual_lines = actual.lines().count();
    if golden_lines == actual_lines {
        return format!(
            "golden and generator have the same {golden_lines} lines but different bytes \
             (trailing newline, CRLF, or a BOM)"
        );
    }
    format!(
        "golden and generator disagree in length: {golden_lines} lines vs {actual_lines} lines \
         (the first {golden_lines} lines are identical)"
    )
}
