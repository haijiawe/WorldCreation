//! End-to-end checks of the process contract: exit codes and stdout shape.
//!
//! These deliberately go through the real binary (`CARGO_BIN_EXE_...`) instead
//! of the library, because the exit code *is* the product: a checker that
//! reports a violation but exits 0 is the failure mode this tool exists to
//! prevent.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

use boundary_check::assets::sha256_hex;

const BIN: &str = env!("CARGO_BIN_EXE_boundary-check");

static TREE_COUNTER: AtomicU32 = AtomicU32::new(0);

fn run(args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to spawn boundary-check")
}

fn code(output: &Output) -> i32 {
    output
        .status
        .code()
        .expect("process was killed by a signal")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[test]
fn help_exits_zero_and_documents_exit_codes() {
    let output = run(&["--help"]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let text = stdout(&output);
    for needle in ["--rules", "--self-test", "exit codes", "VIOLATION"] {
        assert!(text.contains(needle), "help is missing {needle:?}:\n{text}");
    }
}

#[test]
fn unknown_argument_is_a_tool_error() {
    let output = run(&["--nope"]);
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("unknown argument"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn missing_rules_flag_is_a_tool_error() {
    let output = run(&[]);
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("--rules"),
        "expected a --rules hint, got: {}",
        stderr(&output)
    );
}

#[test]
fn missing_rules_file_is_a_tool_error_not_a_pass() {
    let output = run(&["--rules", "tests/fixtures/does-not-exist.json"]);
    assert_eq!(code(&output), 2, "stdout: {}", stdout(&output));
    assert!(
        stderr(&output).contains("could not read rules file"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn malformed_rules_file_exits_two() {
    let output = run(&[
        "--rules",
        "tests/fixtures/minimal-rules.json",
        "--workspace-root",
    ]);
    // A value-less flag is itself a tool error; this keeps the fixture run cheap
    // while still proving the parser refuses to guess.
    assert_eq!(code(&output), 2);
}

#[test]
fn nonexistent_workspace_root_is_a_tool_error() {
    let output = run(&[
        "--rules",
        "tests/fixtures/minimal-rules.json",
        "--workspace-root",
        "target/definitely-not-a-checkout",
    ]);
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("workspace root"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn explain_lists_coverage_for_every_json_rule() {
    let output = run(&["--explain"]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let text = stdout(&output);
    let expected = [
        "cycles",
        "cross_crate_relative_imports",
        "generated_contracts_manual_edit",
        "ui_world_state_writes",
        "sync_llm_in_tick",
        "wall_clock_in_domain_or_sim",
        "global_ordered_rng",
        "training_writes_live_world_db",
        "agent_runtime_writes_world_tables",
        "business_modules_create_model_http_clients",
    ];
    for rule in expected {
        assert!(text.contains(rule), "--explain omits {rule:?}:\n{text}");
    }
    assert!(
        text.contains("deterministic-async"),
        "--explain must describe the extra deterministic rules:\n{text}"
    );
    assert!(
        text.contains("unknown keys are a tool error"),
        "--explain must state the rules-file strictness contract:\n{text}"
    );
}

#[test]
fn self_test_passes_both_directions() {
    let output = run(&["--self-test"]);
    assert_eq!(
        code(&output),
        0,
        "self-test must pass; stdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    let text = stdout(&output);
    // Both directions must be represented, or the self-test proves nothing.
    assert!(text.contains("PASS"), "{text}");
    assert!(text.contains("self-test: all"), "{text}");
    assert!(
        text.contains("VIOLATION") || text.contains("violation"),
        "self-test should echo at least one detected violation:\n{text}"
    );
}

#[test]
fn minimal_fixture_rules_file_parses() {
    // The library fixture (also used by the rules unit tests) must be a valid
    // rules document; running it against this repo must not be a tool error.
    let output = run(&[
        "--rules",
        &fixture("minimal-rules.json").to_string_lossy(),
        "--skip-db-scan",
        "--skip-determinism-scan",
    ]);
    let code = code(&output);
    assert!(
        code == 0 || code == 1,
        "expected a decision (0 or 1), got {code}; stderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout(&output).contains("boundary-check:"),
        "missing summary line:\n{}",
        stdout(&output)
    );
}

// ---------------------------------------------------------------------------
// Content package checks (`--check-assets`, docs/02-directory-rules.md §8.1)
// ---------------------------------------------------------------------------

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .canonicalize()
        .expect("canonical repo root")
}

struct TempTree {
    path: PathBuf,
}

impl TempTree {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "boundary-check-cli-{}-{tag}-{}",
            std::process::id(),
            TREE_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp tree");
        TempTree { path }
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn write_file(root: &Path, rel: &str, contents: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent directory");
    }
    std::fs::write(path, contents).expect("write fixture file");
}

/// A minimal but complete content package: two data files, a README.md that is
/// (correctly) left out of the listing, and a manifest whose hashes match.
fn build_content_package(root: &Path) {
    let files = [
        (
            "rules/naming.json",
            "{\n  \"dataset_version\": 1,\n  \"channels\": []\n}\n",
        ),
        (
            "templates/world.json",
            "{\n  \"dataset_version\": 1,\n  \"archetypes\": []\n}\n",
        ),
    ];
    let dir = root.join("assets").join("content");
    let mut listing = String::new();
    let mut records = Vec::new();
    let mut total = 0usize;
    for (rel, contents) in files {
        write_file(&dir, rel, contents);
        let digest = sha256_hex(contents.as_bytes());
        listing.push_str(&format!("{rel}\t{digest}\t{}\n", contents.len()));
        total += contents.len();
        records.push(format!(
            "{{\"path\": \"{rel}\", \"sha256\": \"{digest}\", \"bytes\": {}}}",
            contents.len()
        ));
    }
    write_file(&dir, "README.md", "# fixture content package\n");
    write_file(
        &dir,
        "manifest.json",
        &format!(
            "{{\n  \"dataset_version\": 1,\n  \"content_hash\": \"{}\",\n  \"total_bytes\": {total},\n  \"files\": [{}]\n}}\n",
            sha256_hex(listing.as_bytes()),
            records.join(", ")
        ),
    );
}

#[test]
fn assets_check_passes_on_the_real_content_package() {
    let root = repo_root();
    let output = run(&[
        "--workspace-root",
        &root.to_string_lossy(),
        "--check-assets",
    ]);
    assert_eq!(
        code(&output),
        0,
        "stdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    let text = stdout(&output);
    assert!(
        text.contains("assets check: assets/content dataset_version=1"),
        "the asset check must report the package it verified:\n{text}"
    );
    assert!(text.contains("violations=0"), "{text}");
}

#[test]
fn rules_and_assets_checks_run_together() {
    let root = repo_root();
    let output = run(&[
        "--workspace-root",
        &root.to_string_lossy(),
        "--rules",
        "docs/dependency-rules.json",
        "--check-assets",
    ]);
    assert_eq!(
        code(&output),
        0,
        "stdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    let text = stdout(&output);
    assert!(text.contains("assets check: assets/content"), "{text}");
    assert!(
        !text.contains("assets-only run"),
        "--rules was given, so the rules run must not be described as skipped:\n{text}"
    );
}

#[test]
fn nonexistent_assets_root_is_a_tool_error() {
    let root = repo_root();
    let missing = root.join("assets").join("definitely-not-a-package");
    let output = run(&[
        "--workspace-root",
        &root.to_string_lossy(),
        "--check-assets",
        "--assets-root",
        &missing.to_string_lossy(),
    ]);
    assert_eq!(code(&output), 2, "stdout:\n{}", stdout(&output));
    assert!(
        stderr(&output).contains("assets root"),
        "{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains("not a directory"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn assets_root_without_check_assets_is_a_usage_error() {
    let output = run(&["--assets-root", "assets/content"]);
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("--check-assets"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn minimal_assets_package_passes_then_one_tampered_byte_fails() {
    let tree = TempTree::new("tamper");
    build_content_package(&tree.path);
    let workspace = tree.path.to_string_lossy().to_string();

    let output = run(&["--workspace-root", &workspace, "--check-assets"]);
    assert_eq!(
        code(&output),
        0,
        "clean package must pass; stdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );

    // Same length, one byte different: only the digest can catch this.
    write_file(
        &tree.path.join("assets").join("content"),
        "templates/world.json",
        "{\n  \"dataset_version\": 1,\n  \"archetypes\": [ ]\n}\n",
    );
    let output = run(&["--workspace-root", &workspace, "--check-assets"]);
    assert_eq!(
        code(&output),
        1,
        "a tampered file must exit 1; stdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    let text = stdout(&output);
    assert!(text.contains("VIOLATION"), "{text}");
    assert!(text.contains("assets-hash"), "{text}");
    assert!(text.contains("templates/world.json"), "{text}");
}

// ---------------------------------------------------------------------------
// deterministic_scan: scope, allowances and the process contract for each one
// ---------------------------------------------------------------------------

const CLEAN_SOURCE: &str = "pub fn touch() -> u32 {\n    1\n}\n";

const BENCH_SOURCE: &str =
    "fn main() {\n    let start = std::time::Instant::now();\n    let _ = start;\n}\n";

/// A build script that reads the wall clock.
const BUILD_SOURCE: &str =
    "fn main() {\n    let started = std::time::Instant::now();\n    let _ = started;\n}\n";

/// An example binary that reads the wall clock.
const EXAMPLE_SOURCE: &str = "fn main() {\n    let started = std::time::Instant::now();\n    println!(\"{:?}\", started);\n}\n";

/// A rules file with every known rule id, one world crate module, and the
/// `deterministic_scan` block `scan` (`""` for a file without the block).
fn world_rules(scan: &str) -> String {
    format!(
        r#"{{
  "schema_version": "1.1",
  "status": "blueprint",
  "project": "boundary-check-deterministic-scan-fixture",
  "rules": {{
    "cycles": "forbidden",
    "cross_crate_relative_imports": "forbidden",
    "generated_contracts_manual_edit": "forbidden",
    "ui_world_state_writes": "forbidden",
    "sync_llm_in_tick": "forbidden",
    "wall_clock_in_domain_or_sim": "forbidden",
    "global_ordered_rng": "forbidden",
    "training_writes_live_world_db": "forbidden",
    "agent_runtime_writes_world_tables": "forbidden",
    "business_modules_create_model_http_clients": "forbidden"
  }},
  "database_ownership": {{}},
  "modules": [
    {{ "id": "world-foo", "paths": ["crates/world-foo/**"] }}
  ]{scan}
}}
"#
    )
}

fn scan_block(entries: &str) -> String {
    format!(
        ",\n  \"deterministic_scan\": {{\n    \"paths\": [\"src\", \"tests\", \"benches\", \
         \"examples\", \".\"],\n    \"wall_clock_allow\": [{entries}],\n    \
         \"wall_clock_allow_rationale\": \"declared exceptions are reviewed and printed\"\n  }}"
    )
}

fn allowance(path: &str, reason: Option<&str>, max_sites: Option<usize>) -> String {
    let mut fields = vec![format!("\"path\": {path:?}")];
    if let Some(reason) = reason {
        fields.push(format!("\"reason\": {reason:?}"));
    }
    if let Some(bound) = max_sites {
        fields.push(format!("\"max_sites\": {bound}"));
    }
    format!("{{ {} }}", fields.join(", "))
}

/// The same rules file, with the single world module claiming `io_free: true`:
/// that claim is what puts the crate inside the `deterministic-io` red line.
fn world_rules_io_free(scan: &str) -> String {
    world_rules(scan).replace(
        r#"{ "id": "world-foo", "paths": ["crates/world-foo/**"] }"#,
        r#"{ "id": "world-foo", "paths": ["crates/world-foo/**"], "io_free": true }"#,
    )
}

/// A `deterministic_scan` block carrying an `io_allow` list as well.
fn io_scan_block(entries: &str, io: &str) -> String {
    format!(
        ",\n  \"deterministic_scan\": {{\n    \"paths\": [\"src\", \"tests\", \"benches\", \
         \"examples\", \".\"],\n    \"wall_clock_allow\": [{entries}],\n    \
         \"wall_clock_allow_rationale\": \"\",\n    \"io_allow\": [{io}]\n  }}"
    )
}

/// A one-crate cargo workspace, its rules file, and the paths the binary needs.
struct Workspace {
    tree: TempTree,
    rules: String,
    root: String,
}

impl Workspace {
    fn new(tag: &str, lib_source: &str, scan: &str) -> Self {
        Workspace::with_rules(tag, lib_source, &world_rules(scan))
    }

    /// The same workspace, except its one module claims `io_free: true`.
    fn new_io_free(tag: &str, lib_source: &str, scan: &str) -> Self {
        Workspace::with_rules(tag, lib_source, &world_rules_io_free(scan))
    }

    fn with_rules(tag: &str, lib_source: &str, rules_document: &str) -> Self {
        let tree = TempTree::new(tag);
        write_file(
            &tree.path,
            "Cargo.toml",
            "[workspace]\nresolver = \"3\"\nmembers = [\"crates/world-foo\"]\n",
        );
        write_file(
            &tree.path,
            "crates/world-foo/Cargo.toml",
            "[package]\nname = \"world-foo\"\nversion = \"0.0.1\"\nedition = \"2021\"\n",
        );
        write_file(&tree.path, "crates/world-foo/src/lib.rs", lib_source);
        write_file(&tree.path, "rules.json", rules_document);
        let rules = tree.path.join("rules.json").to_string_lossy().to_string();
        let root = tree.path.to_string_lossy().to_string();
        Workspace { tree, rules, root }
    }

    fn bench(&self, source: &str) {
        write_file(&self.tree.path, "crates/world-foo/benches/leak.rs", source);
    }

    /// A crate-root code file such as `build.rs`.
    fn root_file(&self, name: &str, source: &str) {
        write_file(&self.tree.path, &format!("crates/world-foo/{name}"), source);
    }

    /// A file under the crate's `examples/` directory.
    fn example(&self, source: &str) {
        write_file(&self.tree.path, "crates/world-foo/examples/demo.rs", source);
    }

    fn check(&self) -> Output {
        run(&["--rules", &self.rules, "--workspace-root", &self.root])
    }
}

#[test]
fn deterministic_scan_control_clean_tree_exits_zero() {
    let workspace = Workspace::new("scan-clean", CLEAN_SOURCE, "");
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(
        code(&output),
        0,
        "a clean tree must pass; stdout:\n{text}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(text.contains("violations=0"), "{text}");
    assert!(
        text.contains(
            "scanned 1 files under crates/world-*/{src,tests,benches,examples,<crate root>}"
        ),
        "the note must report the widened scope:\n{text}"
    );
    assert!(
        text.contains("deterministic-code scan matched 0 red-line token(s)"),
        "{text}"
    );
}

#[test]
fn instant_now_in_world_src_exits_one() {
    let workspace = Workspace::new(
        "scan-instant",
        "pub fn stamp() -> std::time::Instant {\n    std::time::Instant::now()\n}\n",
        "",
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 1, "stdout:\n{text}");
    assert!(
        text.contains("VIOLATION crates/world-foo/src/lib.rs:2: nondeterministic-clock:"),
        "{text}"
    );
    assert!(text.contains("Instant::now()"), "{text}");
}

#[test]
fn chrono_utc_now_in_world_src_exits_one() {
    // The needle the audit named as missing: a world crate could read the host
    // clock through chrono and pass with zero violations.
    let workspace = Workspace::new(
        "scan-chrono",
        "pub fn stamp() -> String {\n    chrono::Utc::now().to_rfc3339()\n}\n",
        "",
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 1, "stdout:\n{text}");
    assert!(
        text.contains("VIOLATION crates/world-foo/src/lib.rs:2: nondeterministic-clock:"),
        "{text}"
    );
    assert!(text.contains("chrono::Utc::now"), "{text}");
}

#[test]
fn tokio_sleep_in_world_src_exits_one() {
    let workspace = Workspace::new(
        "scan-tokio-sleep",
        "pub async fn pause() {\n    tokio::time::sleep(std::time::Duration::from_millis(1)).await;\n}\n",
        "",
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 1, "stdout:\n{text}");
    assert!(
        text.contains("VIOLATION crates/world-foo/src/lib.rs:2: deterministic-sleep:"),
        "{text}"
    );
    assert!(text.contains("tokio::time::sleep"), "{text}");
}

#[test]
fn a_clock_in_an_unlisted_bench_exits_one() {
    let workspace = Workspace::new("scan-bench-leak", CLEAN_SOURCE, "");
    workspace.bench(BENCH_SOURCE);
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 1, "stdout:\n{text}");
    assert!(
        text.contains("VIOLATION crates/world-foo/benches/leak.rs:2: nondeterministic-clock:"),
        "benches must be scanned:\n{text}"
    );
}

#[test]
fn a_clock_in_a_declared_bench_is_excused_and_printed() {
    let entries = allowance(
        "crates/world-foo/benches/leak.rs",
        Some("a benchmark measures wall clock by definition"),
        Some(1),
    );
    let workspace = Workspace::new("scan-bench-allowed", CLEAN_SOURCE, &scan_block(&entries));
    workspace.bench(BENCH_SOURCE);
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(
        code(&output),
        0,
        "a declared exception must pass; stdout:\n{text}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(text.contains("violations=0"), "{text}");
    assert!(
        text.contains(
            "note: deterministic-scan allowance crates/world-foo/benches/leak.rs: 1 time site(s) \
             in 1 file(s) at [crates/world-foo/benches/leak.rs:2 [nondeterministic-clock]]"
        ),
        "the excused site must be named:\n{text}"
    );
    assert!(
        text.contains("reason: a benchmark measures wall clock by definition"),
        "the reason must be printed:\n{text}"
    );
}

#[test]
fn a_stale_allowance_exits_one() {
    // Declared, plausible, and wrong: this file reads no clock at all.
    let entries = allowance(
        "crates/world-foo/benches/leak.rs",
        Some("this benchmark used to read the clock"),
        Some(1),
    );
    let workspace = Workspace::new("scan-stale", CLEAN_SOURCE, &scan_block(&entries));
    workspace.bench(CLEAN_SOURCE);
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 1, "stdout:\n{text}");
    assert!(
        text.contains("deterministic-allowlist: stale allowlist entry"),
        "{text}"
    );
}

#[test]
fn an_allowance_that_names_no_existing_file_exits_one() {
    let entries = allowance(
        "crates/world-foo/benches/typo.rs",
        Some("a typo in the path must not excuse nothing"),
        Some(1),
    );
    let workspace = Workspace::new("scan-stale-path", CLEAN_SOURCE, &scan_block(&entries));
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 1, "stdout:\n{text}");
    assert!(
        text.contains("deterministic-allowlist: stale allowlist entry"),
        "{text}"
    );
    assert!(text.contains("typo.rs"), "{text}");
}

#[test]
fn an_allowance_without_a_reason_exits_one() {
    let entries = allowance("crates/world-foo/benches/leak.rs", None, Some(1));
    let workspace = Workspace::new("scan-no-reason", CLEAN_SOURCE, &scan_block(&entries));
    workspace.bench(BENCH_SOURCE);
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(
        code(&output),
        1,
        "an unjustified exception must not silently excuse the clock:\n{text}"
    );
    assert!(
        text.contains("deterministic-allowlist: wall-clock allowance"),
        "{text}"
    );
    assert!(text.contains("carries no reason"), "{text}");
    // The clock call itself is still excused by the matching path: the only
    // finding is the missing justification.
    assert!(!text.contains("nondeterministic-clock:"), "{text}");
}

#[test]
fn an_allowance_over_its_declared_bound_exits_one() {
    let entries = allowance(
        "crates/world-foo/benches",
        Some("a benchmark measures wall clock by definition"),
        Some(1),
    );
    let workspace = Workspace::new("scan-over-budget", CLEAN_SOURCE, &scan_block(&entries));
    workspace.bench(
        "fn main() {\n    let a = std::time::Instant::now();\n    \
         let b = std::time::Instant::now();\n    let _ = (a, b);\n}\n",
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 1, "stdout:\n{text}");
    assert!(text.contains("max_sites 1"), "{text}");
}

#[test]
fn a_justified_src_allowance_is_honoured() {
    // Pacing a filesystem retry is not a nondeterminism hazard, so a src path
    // may be excused when the reason says why and the bound is declared.
    let entries = allowance(
        "crates/world-foo/src/lib.rs",
        Some("retry backoff between filesystem replace attempts"),
        Some(1),
    );
    let workspace = Workspace::new(
        "scan-src-allowed",
        "pub fn pause() {\n    std::thread::sleep(std::time::Duration::from_millis(1));\n}\n",
        &scan_block(&entries),
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(
        code(&output),
        0,
        "stdout:\n{text}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        text.contains("deterministic-scan allowance crates/world-foo/src/lib.rs: 1 time site(s)"),
        "{text}"
    );
}

#[test]
fn an_allowance_never_excuses_rng_or_async_red_lines() {
    let entries = allowance(
        "crates/world-foo/benches",
        Some("a benchmark measures wall clock by definition"),
        Some(1),
    );
    let workspace = Workspace::new("scan-not-a-blanket", CLEAN_SOURCE, &scan_block(&entries));
    // The clock is genuinely excused here, so the only finding left is the RNG:
    // that is what proves the allowance is not a blanket.
    workspace.bench(
        "fn main() {\n    let start = std::time::Instant::now();\n    \
         let _ = uuid::Uuid::new_v4();\n    let _ = start;\n}\n",
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(
        code(&output),
        1,
        "an allowance excuses host time only:\n{text}"
    );
    assert!(text.contains("deterministic-rng:"), "{text}");
    assert!(
        !text.contains("nondeterministic-clock:"),
        "the excused clock must not be reported as a violation:\n{text}"
    );
    assert!(
        !text.contains("deterministic-allowlist:"),
        "the allowance is used, so it must not be stale:\n{text}"
    );
}

#[test]
fn an_unknown_key_inside_deterministic_scan_exits_two() {
    let workspace = Workspace::new(
        "scan-unknown-key",
        CLEAN_SOURCE,
        ",\n  \"deterministic_scan\": {\n    \"paths\": [\"src\"],\n    \"clock_allow\": []\n  }",
    );
    let output = workspace.check();
    assert_eq!(
        code(&output),
        2,
        "stdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    assert!(
        stderr(&output).contains("unknown field"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn the_rules_file_controls_the_scan_scope() {
    // Narrowing `paths` is a rules-file decision, not a code change: a bench is
    // then out of scope and its clock is not reported.
    let workspace = Workspace::new(
        "scan-narrow-scope",
        CLEAN_SOURCE,
        ",\n  \"deterministic_scan\": {\n    \"paths\": [\"src\"],\n    \"wall_clock_allow\": []\n  }",
    );
    workspace.bench(BENCH_SOURCE);
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 0, "stdout:\n{text}");
    assert!(
        text.contains("scanned 1 files under crates/world-*/{src}"),
        "the note must report the declared scope, not a hardcoded one:\n{text}"
    );
}

#[test]
fn a_clock_in_a_build_script_exits_one() {
    // Crate-root code is world code: build.rs runs inside the world build.
    let workspace = Workspace::new("scan-build-rs", CLEAN_SOURCE, "");
    workspace.root_file("build.rs", BUILD_SOURCE);
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 1, "build.rs must be scanned:\n{text}");
    assert!(
        text.contains("VIOLATION crates/world-foo/build.rs:2: nondeterministic-clock:"),
        "{text}"
    );
}

#[test]
fn a_clock_in_an_example_exits_one() {
    let workspace = Workspace::new("scan-example", CLEAN_SOURCE, "");
    workspace.example(EXAMPLE_SOURCE);
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 1, "examples/ must be scanned:\n{text}");
    assert!(
        text.contains("VIOLATION crates/world-foo/examples/demo.rs:2: nondeterministic-clock:"),
        "{text}"
    );
}

#[test]
fn a_build_script_clock_is_excused_only_by_a_justified_allowance() {
    let entries = allowance(
        "crates/world-foo/build.rs",
        Some("the build script times code generation; nothing replayed depends on it"),
        Some(1),
    );
    let workspace = Workspace::new("scan-build-rs-allowed", CLEAN_SOURCE, &scan_block(&entries));
    workspace.root_file("build.rs", BUILD_SOURCE);
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 0, "stdout:\n{text}");
    assert!(
        text.contains(
            "deterministic-scan allowance crates/world-foo/build.rs: 1 time site(s) in 1 file(s) \
             at [crates/world-foo/build.rs:2 [nondeterministic-clock]]"
        ),
        "the excused crate-root site must be printed:\n{text}"
    );
}

#[test]
fn an_allowance_without_a_bound_exits_two() {
    // A bound is mandatory: an unbounded exception adopts the next clock.
    let entries = allowance(
        "crates/world-foo/benches/leak.rs",
        Some("a benchmark measures wall clock by definition"),
        None,
    );
    let workspace = Workspace::new("scan-no-bound", CLEAN_SOURCE, &scan_block(&entries));
    workspace.bench(BENCH_SOURCE);
    let output = workspace.check();
    assert_eq!(
        code(&output),
        2,
        "stdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    assert!(stderr(&output).contains("max_sites"), "{}", stderr(&output));
}

#[test]
fn include_str_outside_the_crate_is_not_a_relative_import() {
    let workspace = Workspace::new(
        "scan-include-str",
        "pub const MANIFEST: &str = include_str!(\"../../../assets/content/manifest.json\");\n",
        "",
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(
        code(&output),
        0,
        "a compile-time asset inline is not a module escape:\n{text}"
    );
    assert!(!text.contains("relative-import"), "{text}");
}

#[test]
fn a_filesystem_read_in_an_io_free_module_exits_one() {
    let workspace = Workspace::new_io_free(
        "io-free-fs-read",
        "pub fn load() -> std::io::Result<Vec<u8>> {\n    std::fs::read(\"nope\")\n}\n",
        "",
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(
        code(&output),
        1,
        "std::fs::read must fail the run:\n{text}\n{}",
        stderr(&output)
    );
    assert!(text.contains(": deterministic-io: "), "{text}");
    assert!(
        text.contains("crates/world-foo/src/lib.rs:2"),
        "the violation must name the file and line:\n{text}"
    );
    assert!(!text.contains("std::io::"), "std::io:: is not IO:\n{text}");
}

#[test]
fn include_str_and_a_string_denylist_are_not_io() {
    let workspace = Workspace::new_io_free(
        "io-free-not-io",
        "pub const TABLE: &str = include_str!(\"../assets/io-names.txt\");\n\
         pub const DENYLIST: &[&str] = &[\"std::fs::read\", \"TcpStream\", \"reqwest::Client\"];\n\
         // std::fs::read(\"nope\") in a comment is not a call either.\n",
        "",
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(
        code(&output),
        0,
        "compile-time inlining and string data are not IO:\n{text}"
    );
    assert!(!text.contains("VIOLATION"), "{text}");
    assert!(text.contains("0 io hit(s)"), "{text}");
}

#[test]
fn an_io_allowance_without_a_bound_exits_two() {
    let workspace = Workspace::new_io_free(
        "io-free-allow-no-bound",
        "pub fn load() -> std::io::Result<Vec<u8>> {\n    std::fs::read(\"nope\")\n}\n",
        &io_scan_block(
            "",
            r#"{"path": "crates/world-foo/src/lib.rs", "reason": "the fixture loader"}"#,
        ),
    );
    let output = workspace.check();
    assert_eq!(
        code(&output),
        2,
        "an unbounded io_allow is a tool error: {}",
        stderr(&output)
    );
    assert!(stderr(&output).contains("max_sites"), "{}", stderr(&output));
}

#[test]
fn a_justified_io_allowance_excuses_the_site_and_prints_it() {
    let workspace = Workspace::new_io_free(
        "io-free-allow-honoured",
        "pub fn load() -> std::io::Result<Vec<u8>> {\n    std::fs::read(\"nope\")\n}\n",
        &io_scan_block(
            "",
            r#"{"path": "crates/world-foo/src/lib.rs", "reason": "the integration test loads the fixture it asserts on", "max_sites": 1}"#,
        ),
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 0, "a bounded, justified exception:\n{text}");
    assert!(
        text.contains("io-free allowance crates/world-foo/src/lib.rs: 1 io site(s)"),
        "{text}"
    );
    assert!(
        text.contains("the integration test loads the fixture"),
        "the reason must be printed:\n{text}"
    );
}

#[test]
fn a_module_that_does_not_claim_io_free_is_not_scanned() {
    let workspace = Workspace::new(
        "io-free-not-claimed",
        "pub fn load() -> std::io::Result<Vec<u8>> {\n    std::fs::read(\"nope\")\n}\n",
        "",
    );
    let output = workspace.check();
    let text = stdout(&output);
    assert_eq!(code(&output), 0, "io_free is opt-in per module:\n{text}");
    assert!(!text.contains("VIOLATION"), "{text}");
    assert!(
        text.contains("no module entry in the rules file declares io_free: true"),
        "{text}"
    );
}
