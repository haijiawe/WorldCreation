//! Thin binary wrapper: argument collection and exit code, nothing else.
//!
//! All behaviour lives in the library so `cargo test -p new-system` can exercise planning,
//! rendering and the guardrails without spawning a process.

fn main() -> std::process::ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = new_system::run(&argv);
    std::process::ExitCode::from(u8::try_from(code).unwrap_or(1))
}
