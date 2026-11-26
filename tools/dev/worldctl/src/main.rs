//! `worldctl` — the binary. Everything testable lives in the library.
//!
//! This file exists only because a `[[bin]]` needs a `main`: it collects the arguments,
//! calls [`worldctl::run`], and turns the returned code into a process exit status. Keeping
//! it this thin is what lets `cargo test -p worldctl` exercise every subcommand in-process
//! ([`worldctl::run`]) while `tests/cli.rs` still checks the real process contract
//! (stdout/stderr split, exit codes, `--help`).

use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    // `run` returns a `u8` in `0..=2`, so the conversion cannot fail; `unwrap_or` keeps the
    // "never panic" rule even if that invariant is ever broken.
    ExitCode::from(worldctl::run(&argv))
}
