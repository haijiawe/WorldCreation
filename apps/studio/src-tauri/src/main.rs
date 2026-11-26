//! Process entry point.
//!
//! All work lives in the library crate so the host stays testable and so a future
//! mobile entry point can reuse it. This file only translates a failed startup
//! into a clear message and a non-zero exit code: a desktop app that cannot show
//! its window must be an explicit failure, never a silent process that hangs.
#![cfg_attr(
    all(windows, not(debug_assertions), not(feature = "console")),
    windows_subsystem = "windows"
)]

fn main() {
    if let Err(err) = studio_host_lib::run() {
        // stderr (visible in debug/console builds) + non-zero exit.
        eprintln!("studio: fatal: {err}");
        std::process::exit(studio_host_lib::EXIT_WINDOW_FAILURE);
    }
}
