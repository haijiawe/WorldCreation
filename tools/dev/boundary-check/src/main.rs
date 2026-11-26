//! Thin binary wrapper: all logic lives in the `boundary_check` library so it
//! can be tested directly (and so `--self-test` can spawn this same binary).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(boundary_check::cli::run(&args));
}
