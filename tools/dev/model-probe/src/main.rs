//! Process entry point: hand the arguments to the library and return its exit code.
//!
//! Everything else lives in the library so the tests can drive the whole tool
//! in-process; this file is only the seam between the OS and [`model_probe::run`].

use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let environment = model_probe::Environment::from_process();
    ExitCode::from(model_probe::run(&argv, &environment))
}
