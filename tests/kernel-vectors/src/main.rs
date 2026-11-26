//! CLI for the cross-crate determinism harness.
//!
//! Exit codes:
//!
//! - `0`: the golden matches (`--check`) or was written (`--write`);
//! - `1`: the golden drifted from the kernel's output (`--check`), or the vector
//!   count is not exactly [`EXPECTED_VECTOR_COUNT`];
//! - `2`: bad usage, or the golden file is missing while checking.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kernel_vectors::{
    EXPECTED_VECTOR_COUNT, GOLDEN_RELATIVE_PATH, count_vectors, render_with_count,
};

const USAGE: &str = "\
kernel-vectors - cross-crate determinism harness

USAGE:
    kernel-vectors --check    verify the committed golden against the kernel
    kernel-vectors --write    rewrite the committed golden
    kernel-vectors --print    print the current output without touching the file

The golden file lives at tests/kernel-vectors/golden/kernel-vectors.txt and is
committed: a diff there is a real change to the deterministic kernel, not noise.

Every vector line is `\"{key} = {value}\"`; the vector count must equal the pinned
EXPECTED_VECTOR_COUNT, and a line in any other shape fails the check.
";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("kernel-vectors: {message}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<ExitCode, String> {
    let mut args = std::env::args().skip(1);
    let Some(command) = args.next() else {
        print!("{USAGE}");
        return Ok(ExitCode::from(2));
    };
    if args.next().is_some() {
        return Err("expected exactly one command".to_owned());
    }

    match command.as_str() {
        "--help" | "-h" | "help" => {
            print!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        "--print" => {
            print!("{}", kernel_vectors::render());
            Ok(ExitCode::SUCCESS)
        }
        "--write" => {
            let path = golden_path();
            let (text, emitted) = render_with_count();
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
            }
            std::fs::write(&path, &text)
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            println!(
                "kernel-vectors: wrote {} ({} bytes, {} vectors)",
                path.display(),
                text.len(),
                emitted
            );
            Ok(ExitCode::SUCCESS)
        }
        "--check" => check(&golden_path()),
        other => Err(format!("unknown command {other:?}")),
    }
}

fn check(path: &Path) -> Result<ExitCode, String> {
    let expected = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!(
                "{} is missing; run `kernel-vectors --write` to create it",
                path.display()
            ));
        }
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    let (actual, emitted) = render_with_count();

    // The parser and the renderer must agree on what a vector is; if they do not,
    // the renderer is emitting a line shape that the counter silently skips.
    let parsed = count_vectors(&actual);
    if parsed != emitted {
        eprintln!(
            "kernel-vectors: the renderer emitted {emitted} vectors but only {parsed} match \
             `key{separator}value`; a line is not in the golden shape",
            separator = kernel_vectors::KEY_VALUE_SEPARATOR
        );
        return Ok(ExitCode::from(1));
    }
    if parsed != EXPECTED_VECTOR_COUNT {
        eprintln!(
            "kernel-vectors: rendered {parsed} vectors, expected exactly \
             {EXPECTED_VECTOR_COUNT}; update the constant only for an intended change"
        );
        return Ok(ExitCode::from(1));
    }

    if expected == actual {
        println!(
            "kernel-vectors: OK {} ({} bytes, {} vectors)",
            path.display(),
            actual.len(),
            parsed
        );
        return Ok(ExitCode::SUCCESS);
    }

    // Report the first divergence concretely: a full diff of a 40 line file is noise,
    // and the first difference is what identifies the broken component.
    let mut expected_lines = expected.lines();
    let mut actual_lines = actual.lines();
    loop {
        match (expected_lines.next(), actual_lines.next()) {
            (Some(want), Some(got)) if want == got => {}
            (want, got) => {
                eprintln!("kernel-vectors: golden drifted from the kernel");
                eprintln!("  golden: {}", want.unwrap_or("<end of file>"));
                eprintln!("  actual: {}", got.unwrap_or("<end of file>"));
                eprintln!(
                    "  A difference here means a real change to RNG, math, id layout or the \
                     snapshot container. Regenerate with `kernel-vectors --write` only after \
                     deciding the change is intended, and record it in the job verification."
                );
                return Ok(ExitCode::from(1));
            }
        }
    }
}

fn golden_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN_RELATIVE_PATH)
}
