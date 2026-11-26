//! `--self-test`: build throwaway cargo workspaces in the temp directory and
//! prove both directions of the checker — a real violation must exit 1, a clean
//! tree must exit 0, and a broken rules file must exit 2.
//!
//! Every case runs twice where possible: in-process through the library, and as
//! a real child process, so the exit-code contract is exercised end to end.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::cli::{self, Cli};
use crate::error::ToolError;

/// Removes its directory when dropped, including on early return.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug, Clone, Copy)]
enum Expect {
    Clean {
        note: Option<&'static str>,
    },
    Violations {
        rule: &'static str,
        mention: &'static str,
    },
    ToolError {
        mention: &'static str,
    },
}

impl Expect {
    fn exit_code(self) -> i32 {
        match self {
            Self::Clean { .. } => 0,
            Self::Violations { .. } => 1,
            Self::ToolError { .. } => 2,
        }
    }
}

pub fn run() -> Result<(), ToolError> {
    let base = std::env::temp_dir().join(format!("boundary-check-selftest-{}", std::process::id()));
    if base.exists() {
        std::fs::remove_dir_all(&base).map_err(|error| {
            ToolError::new(format!(
                "could not clear old self-test directory {}: {error}",
                base.display()
            ))
        })?;
    }
    std::fs::create_dir_all(&base).map_err(|error| {
        ToolError::new(format!(
            "could not create self-test directory {}: {error}",
            base.display()
        ))
    })?;
    let guard = TempDir::new(base.clone());
    let binary = binary_path();
    println!(
        "self-test: fixtures under {} ({} verification)",
        guard.path.display(),
        if binary.is_some() {
            "in-process + real binary"
        } else {
            "in-process only; the tests/cli.rs integration test covers the binary path"
        }
    );

    let mut failed: Vec<String> = Vec::new();
    let mut case_count = 0usize;
    for (name, dir, expect) in cases(&guard.path)? {
        case_count += 1;
        match check_case(&name, &dir, expect, binary.as_deref()) {
            Ok(evidence) => println!("self-test: PASS {name}: {evidence}"),
            Err(error) => {
                println!("self-test: FAIL {name}: {error}");
                failed.push(name);
            }
        }
    }

    if !failed.is_empty() {
        return Err(ToolError::new(format!(
            "{} of {case_count} self-test case(s) failed: {}",
            failed.len(),
            failed.join(", ")
        )));
    }
    println!("self-test: all {case_count} cases passed");
    Ok(())
}

fn binary_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_string_lossy().into_owned();
    if stem == "boundary-check" {
        Some(exe)
    } else {
        None
    }
}

// ---------------------------------------------------------------- fixtures --

fn write(dir: &Path, rel: &str, content: &str) -> Result<(), ToolError> {
    let path = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            ToolError::new(format!("could not create {}: {error}", parent.display()))
        })?;
    }
    std::fs::write(&path, content.as_bytes())
        .map_err(|error| ToolError::new(format!("could not write {}: {error}", path.display())))
}

fn fixture_workspace(dir: &Path, members: &[&str]) -> Result<(), ToolError> {
    let members = members
        .iter()
        .map(|member| format!("\"{member}\""))
        .collect::<Vec<_>>()
        .join(", ");
    write(
        dir,
        "Cargo.toml",
        &format!("[workspace]\nresolver = \"3\"\nmembers = [{members}]\n"),
    )
}

fn fixture_crate(
    dir: &Path,
    name: &str,
    dependencies: &str,
    source: &str,
) -> Result<(), ToolError> {
    let (package, dependencies) = match dependencies.trim() {
        "" => ("", String::new()),
        deps => ("", format!("\n[dependencies]\n{deps}\n")),
    };
    let _ = package;
    write(
        dir,
        &format!("crates/{name}/Cargo.toml"),
        &format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{dependencies}"
        ),
    )?;
    write(dir, &format!("crates/{name}/src/lib.rs"), source)
}

fn module_entry(
    id: &str,
    paths: &[&str],
    allowed: &[&str],
    forbidden_technologies: &[&str],
) -> String {
    let paths = paths
        .iter()
        .map(|path| format!("\"{path}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let allowed = allowed
        .iter()
        .map(|id| format!("\"{id}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let forbidden = forbidden_technologies
        .iter()
        .map(|tech| format!("\"{tech}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{{ \"id\": \"{id}\", \"paths\": [{paths}], \"allowed_dependencies\": [{allowed}], \
         \"forbidden_technologies\": [{forbidden}] }}"
    )
}

/// The same module entry with `"io_free": true` added: the module claims to be
/// IO-free, which is what puts it inside the `deterministic-io` red line's scope.
/// A module that does not say `io_free` is never scanned, so this flag is the
/// whole opt-in.
fn io_free_module(entry: String) -> String {
    let body = entry
        .trim_end()
        .strip_suffix('}')
        .expect("module_entry ends with a closing brace")
        .trim_end();
    format!("{body}, \"io_free\": true }}")
}

const RULES_DOCUMENT_HEAD: &str = r#"{
  "schema_version": "1.1",
  "status": "blueprint",
  "project": "boundary-check-selftest",
  "rules": {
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
  },
  "database_ownership": {
    "world-beta": {
      "owns": ["<world_dir>/world.sqlite"],
      "tables": ["worlds", "saves", "projection_*"]
    }
  },
"#;

fn rules_document(modules: &[String], extra: &str) -> String {
    format!(
        "{RULES_DOCUMENT_HEAD}  \"modules\": [\n    {}\n  ]{extra}\n}}\n",
        modules.join(",\n    ")
    )
}

/// Standard clean module pair: alpha may depend on beta, beta on nothing.
fn base_modules(alpha_allowed: &[&str], alpha_forbidden_technologies: &[&str]) -> Vec<String> {
    vec![
        module_entry(
            "world-alpha",
            &["crates/world-alpha/**"],
            alpha_allowed,
            alpha_forbidden_technologies,
        ),
        module_entry("world-beta", &["crates/world-beta/**"], &[], &[]),
    ]
}

const LIB_SOURCE: &str = "pub fn touch() -> u32 {\n    1\n}\n";

const BENCH_LEAK_SOURCE: &str =
    "fn main() {\n    let start = std::time::Instant::now();\n    let _ = start;\n}\n";

const BENCH_TWO_CLOCKS_SOURCE: &str = "fn main() {\n    let a = std::time::Instant::now();\n    let b = std::time::Instant::now();\n    let _ = (a, b);\n}\n";

/// A build script that reads the wall clock: crate-root code is world code too.
const BUILD_SCRIPT_CLOCK_SOURCE: &str = "fn main() {\n    let started = std::time::Instant::now();\n    println!(\"cargo:rerun-if-changed=build.rs\");\n    let _ = started;\n}\n";

/// An example binary that reads the wall clock.
const EXAMPLE_CLOCK_SOURCE: &str = "fn main() {\n    let started = std::time::Instant::now();\n    println!(\"{:?}\", started);\n}\n";

/// One `deterministic_scan.io_allow` object. The shape is the same as a
/// `wall_clock_allow` object — the list it lives in decides which red line it
/// excuses — so the contract below is identical on purpose.
fn io_allowance(path: &str, reason: Option<&str>, max_sites: Option<usize>) -> String {
    allowance(path, reason, max_sites)
}

/// A two-crate fixture: `world-alpha` (depending on `world-beta`) with the given
/// source, plus a rules file whose `deterministic_scan` block is `scan` (pass
/// `""` for a rules file without the block).
fn deterministic_fixture(
    base: &Path,
    name: &str,
    alpha_src: &str,
    scan: &str,
) -> Result<PathBuf, ToolError> {
    let dir = base.join(name);
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        alpha_src,
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    write(
        &dir,
        "rules.json",
        &rules_document(&base_modules(&["world-beta"], &[]), scan),
    )?;
    Ok(dir)
}

/// The same two-crate fixture, except `world-alpha` declares `"io_free": true`.
/// That declaration is what makes the `deterministic-io` red line scan the crate
/// at all, so every IO case below starts here.
fn io_free_fixture(
    base: &Path,
    name: &str,
    alpha_src: &str,
    scan: &str,
) -> Result<PathBuf, ToolError> {
    let dir = base.join(name);
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        alpha_src,
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    let modules = vec![
        io_free_module(module_entry(
            "world-alpha",
            &["crates/world-alpha/**"],
            &["world-beta"],
            &[],
        )),
        module_entry("world-beta", &["crates/world-beta/**"], &[], &[]),
    ];
    write(&dir, "rules.json", &rules_document(&modules, scan))?;
    Ok(dir)
}

/// The `deterministic_scan` block appended to a fixture rules document.
///
/// It declares the full default scope, including `"."` (crate-root files such
/// as `build.rs`) and `examples`.
fn scan_block(entries: &[String]) -> String {
    scan_block_with_io(entries, None)
}

/// The `deterministic_scan` block, optionally carrying an `io_allow` list (the
/// exceptions to the `deterministic-io` red line). `None` leaves the key out
/// entirely, which is what an ordinary rules file looks like.
fn scan_block_with_io(entries: &[String], io: Option<&[String]>) -> String {
    // A rationale for a list that is not there is refused by the checker (it is
    // how a renamed key is caught), so an empty list carries an empty rationale.
    let rationale = if entries.is_empty() {
        String::new()
    } else {
        "declared exceptions are printed and audited".to_string()
    };
    let io_field = match io {
        None => String::new(),
        Some(io) => format!(",\n    \"io_allow\": [{}]", io.join(", ")),
    };
    format!(
        ",\n  \"deterministic_scan\": {{\n    \"paths\": [\"src\", \"tests\", \"benches\", \
         \"examples\", \".\"],\n    \"wall_clock_allow\": [{}],\n    \
         \"wall_clock_allow_rationale\": {rationale:?}{io_field}\n  }}",
        entries.join(", ")
    )
}

/// One `wall_clock_allow` object. `reason: None` leaves the mandatory reason out
/// so the checker itself has to refuse the exception; `max_sites: None` leaves
/// the mandatory bound out so validation has to refuse the whole rules file.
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

/// Every case: (name, fixture directory, expectation).
fn cases(base: &Path) -> Result<Vec<(String, PathBuf, Expect)>, ToolError> {
    let mut out = Vec::new();

    // 1. clean workspace: one legal edge, everything declared.
    let dir = base.join("clean-workspace");
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        LIB_SOURCE,
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    write(
        &dir,
        "rules.json",
        &rules_document(&base_modules(&["world-beta"], &[]), ""),
    )?;
    out.push((
        "clean-workspace".to_string(),
        dir,
        Expect::Clean { note: None },
    ));

    // 2. a real dependency the rules did not declare.
    let dir = base.join("undeclared-dependency");
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        LIB_SOURCE,
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    write(
        &dir,
        "rules.json",
        &rules_document(&base_modules(&[], &[]), ""),
    )?;
    out.push((
        "undeclared-dependency".to_string(),
        dir,
        Expect::Violations {
            rule: "undeclared-dependency",
            mention: "crates/world-alpha/Cargo.toml",
        },
    ));

    // 3. a forbidden technology pulled in from the manifest.
    let dir = base.join("forbidden-technology");
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }\ntauri = \"2\"",
        LIB_SOURCE,
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    write(
        &dir,
        "rules.json",
        &rules_document(&base_modules(&["world-beta"], &["tauri"]), ""),
    )?;
    out.push((
        "forbidden-technology".to_string(),
        dir,
        Expect::Violations {
            rule: "forbidden-technology",
            mention: "tauri",
        },
    ));

    // 4. a host-clock read inside world code (extra rule, not in the JSON).
    let dir = base.join("nondeterministic-clock");
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        "pub fn stamp() -> std::time::Instant {\n    std::time::Instant::now()\n}\n",
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    write(
        &dir,
        "rules.json",
        &rules_document(&base_modules(&["world-beta"], &[]), ""),
    )?;
    out.push((
        "nondeterministic-clock".to_string(),
        dir,
        Expect::Violations {
            rule: "nondeterministic-clock",
            mention: "Instant::now()",
        },
    ));

    // 5. a module naming a database file it does not own.
    let dir = base.join("database-ownership");
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        "pub const WORLD_DB: &str = \"world.sqlite\";\n",
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    write(
        &dir,
        "rules.json",
        &rules_document(&base_modules(&["world-beta"], &[]), ""),
    )?;
    out.push((
        "database-ownership".to_string(),
        dir,
        Expect::Violations {
            rule: "database-ownership",
            mention: "world.sqlite",
        },
    ));

    // 6. malformed rules file: a typo must be a tool error, not a pass.
    let dir = base.join("malformed-rules");
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        LIB_SOURCE,
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    write(
        &dir,
        "rules.json",
        &rules_document(
            &base_modules(&["world-beta"], &[]),
            ",\n  \"teleport\": true",
        ),
    )?;
    out.push((
        "malformed-rules".to_string(),
        dir,
        Expect::ToolError {
            mention: "unknown field",
        },
    ));

    // 7. rules file declaring a rule the checker cannot enforce.
    let dir = base.join("unknown-rule-id");
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        LIB_SOURCE,
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    let mut document = rules_document(&base_modules(&["world-beta"], &[]), "");
    document = document.replace(
        "\"cycles\": \"forbidden\",",
        "\"cycles\": \"forbidden\",\n    \"teleportation\": \"forbidden\",",
    );
    write(&dir, "rules.json", &document)?;
    out.push((
        "unknown-rule-id".to_string(),
        dir,
        Expect::ToolError {
            mention: "teleportation",
        },
    ));

    // 8. a workspace member no module claims.
    let dir = base.join("unowned-member");
    fixture_workspace(
        &dir,
        &[
            "crates/world-alpha",
            "crates/world-beta",
            "crates/world-gamma",
        ],
    )?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        LIB_SOURCE,
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    fixture_crate(&dir, "world-gamma", "", LIB_SOURCE)?;
    write(
        &dir,
        "rules.json",
        &rules_document(&base_modules(&["world-beta"], &[]), ""),
    )?;
    out.push((
        "unowned-member".to_string(),
        dir,
        Expect::Violations {
            rule: "module-ownership",
            mention: "crates/world-gamma",
        },
    ));

    // 9. a nested cargo workspace outside the graph: must not crash, must be
    //    reported as outside the graph, and must not fail the run by itself.
    let dir = base.join("outside-graph");
    fixture_workspace(&dir, &["crates/world-alpha", "crates/world-beta"])?;
    fixture_crate(
        &dir,
        "world-alpha",
        "world-beta = { path = \"../world-beta\" }",
        LIB_SOURCE,
    )?;
    fixture_crate(&dir, "world-beta", "", LIB_SOURCE)?;
    write(
        &dir,
        "apps/studio/src-tauri/Cargo.toml",
        "[package]\nname = \"studio\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    )?;
    write(&dir, "apps/studio/src-tauri/src/main.rs", "fn main() {}\n")?;
    let mut modules = base_modules(&["world-beta"], &[]);
    modules.push(module_entry(
        "studio-host",
        &["apps/studio/src-tauri/**"],
        &[],
        &[],
    ));
    write(&dir, "rules.json", &rules_document(&modules, ""))?;
    out.push((
        "outside-graph".to_string(),
        dir,
        Expect::Clean {
            note: Some("outside the checked graph"),
        },
    ));

    // 10. chrono's clock: reachable without ever naming std::time.
    let dir = deterministic_fixture(
        base,
        "chrono-utc-now",
        "pub fn stamp() -> String {\n    chrono::Utc::now().to_rfc3339()\n}\n",
        "",
    )?;
    out.push((
        "chrono-utc-now".to_string(),
        dir,
        Expect::Violations {
            rule: "nondeterministic-clock",
            mention: "chrono::Utc::now",
        },
    ));

    // 11. sleeping in world src.
    let dir = deterministic_fixture(
        base,
        "sleep-in-src",
        "pub fn pause() {\n    std::thread::sleep(std::time::Duration::from_millis(1));\n}\n",
        "",
    )?;
    out.push((
        "sleep-in-src".to_string(),
        dir,
        Expect::Violations {
            rule: "deterministic-sleep",
            mention: "thread::sleep",
        },
    ));

    // 12. a benchmark reading the clock with no declared exception.
    let dir = deterministic_fixture(base, "bench-leak-unallowed", LIB_SOURCE, "")?;
    write(
        &dir,
        "crates/world-alpha/benches/leak.rs",
        BENCH_LEAK_SOURCE,
    )?;
    out.push((
        "bench-leak-unallowed".to_string(),
        dir,
        Expect::Violations {
            rule: "nondeterministic-clock",
            mention: "crates/world-alpha/benches/leak.rs",
        },
    ));

    // 13. the same benchmark, covered by a declared directory allowance whose
    //     reason and exact line numbers are printed.
    let dir = deterministic_fixture(
        base,
        "bench-leak-allowed",
        LIB_SOURCE,
        &scan_block(&[allowance(
            "crates/world-alpha/benches",
            Some("a benchmark measures wall clock by definition"),
            Some(1),
        )]),
    )?;
    write(
        &dir,
        "crates/world-alpha/benches/leak.rs",
        BENCH_LEAK_SOURCE,
    )?;
    out.push((
        "bench-leak-allowed".to_string(),
        dir,
        Expect::Clean {
            note: Some(
                "deterministic-scan allowance crates/world-alpha/benches: 1 time site(s) in 1 \
                 file(s) at [crates/world-alpha/benches/leak.rs:2",
            ),
        },
    ));

    // 14. an allowance naming a file that reads no clock: stale, so a violation.
    let dir = deterministic_fixture(
        base,
        "stale-allowlist",
        LIB_SOURCE,
        &scan_block(&[allowance(
            "crates/world-alpha/src/lib.rs",
            Some("this file used to read the clock"),
            Some(1),
        )]),
    )?;
    out.push((
        "stale-allowlist".to_string(),
        dir,
        Expect::Violations {
            rule: "deterministic-allowlist",
            mention: "stale allowlist entry",
        },
    ));

    // 15. an allowance with no reason is refused, even when its path matches.
    let dir = deterministic_fixture(
        base,
        "allowlist-without-reason",
        LIB_SOURCE,
        &scan_block(&[allowance(
            "crates/world-alpha/benches/leak.rs",
            None,
            Some(1),
        )]),
    )?;
    write(
        &dir,
        "crates/world-alpha/benches/leak.rs",
        BENCH_LEAK_SOURCE,
    )?;
    out.push((
        "allowlist-without-reason".to_string(),
        dir,
        Expect::Violations {
            rule: "deterministic-allowlist",
            mention: "carries no reason",
        },
    ));

    // 16. an allowance that excuses fewer sites than the file now has.
    let dir = deterministic_fixture(
        base,
        "allowance-over-budget",
        LIB_SOURCE,
        &scan_block(&[allowance(
            "crates/world-alpha/benches/leak.rs",
            Some("this benchmark measures wall clock by definition"),
            Some(1),
        )]),
    )?;
    write(
        &dir,
        "crates/world-alpha/benches/leak.rs",
        BENCH_TWO_CLOCKS_SOURCE,
    )?;
    out.push((
        "allowance-over-budget".to_string(),
        dir,
        Expect::Violations {
            rule: "deterministic-allowlist",
            mention: "max_sites 1",
        },
    ));

    // 17. an allowance for a src file is legal when justified: pacing a retry
    //     cannot change a computed value.
    let dir = deterministic_fixture(
        base,
        "sleep-allowed-in-src",
        "pub fn pause() {\n    std::thread::sleep(std::time::Duration::from_millis(1));\n}\n",
        &scan_block(&[allowance(
            "crates/world-alpha/src/lib.rs",
            Some("retry backoff between filesystem replace attempts"),
            Some(1),
        )]),
    )?;
    out.push((
        "sleep-allowed-in-src".to_string(),
        dir,
        Expect::Clean {
            note: Some(
                "deterministic-scan allowance crates/world-alpha/src/lib.rs: 1 time site(s)",
            ),
        },
    ));

    // 18. include_str! inlines data at compile time; it is not a crate escape.
    let dir = deterministic_fixture(
        base,
        "include-str-is-not-an-import",
        "pub const MANIFEST: &str = include_str!(\"../../../assets/content/manifest.json\");\n",
        "",
    )?;
    out.push((
        "include-str-is-not-an-import".to_string(),
        dir,
        Expect::Clean { note: None },
    ));

    // 19. #[path] is a real module escape and is still reported.
    let dir = deterministic_fixture(
        base,
        "path-attribute-escape",
        "#[path = \"../../world-beta/src/lib.rs\"]\nmod other;\n",
        "",
    )?;
    out.push((
        "path-attribute-escape".to_string(),
        dir,
        Expect::Violations {
            rule: "relative-import",
            mention: "outside crate",
        },
    ));

    // 20. an unknown key inside deterministic_scan is a tool error, never a
    //     silently ignored typo.
    let dir = deterministic_fixture(
        base,
        "unknown-key-in-scan",
        LIB_SOURCE,
        ",\n  \"deterministic_scan\": {\n    \"paths\": [\"src\"],\n    \"wall_clock_allow\": [],\n    \"clock_allow\": []\n  }",
    )?;
    out.push((
        "unknown-key-in-scan".to_string(),
        dir,
        Expect::ToolError {
            mention: "unknown field",
        },
    ));

    // 21. `build.rs` is crate-root code: with "." in the scan paths it is world
    //     code and a clock read there is a violation.
    let dir = deterministic_fixture(base, "build-script-clock", LIB_SOURCE, &scan_block(&[]))?;
    write(
        &dir,
        "crates/world-alpha/build.rs",
        BUILD_SCRIPT_CLOCK_SOURCE,
    )?;
    out.push((
        "build-script-clock".to_string(),
        dir,
        Expect::Violations {
            rule: "nondeterministic-clock",
            mention: "crates/world-alpha/build.rs",
        },
    ));

    // 22. examples/ is compiled against the world crate, so it is scanned too.
    let dir = deterministic_fixture(base, "example-clock", LIB_SOURCE, &scan_block(&[]))?;
    write(
        &dir,
        "crates/world-alpha/examples/demo.rs",
        EXAMPLE_CLOCK_SOURCE,
    )?;
    out.push((
        "example-clock".to_string(),
        dir,
        Expect::Violations {
            rule: "nondeterministic-clock",
            mention: "crates/world-alpha/examples/demo.rs",
        },
    ));

    // 23. a build script that legitimately measures wall clock is excused only
    //     by a declared, justified, bounded allowance — and that allowance is
    //     printed with its exact site.
    let dir = deterministic_fixture(
        base,
        "build-script-clock-allowed",
        LIB_SOURCE,
        &scan_block(&[allowance(
            "crates/world-alpha/build.rs",
            Some("the build script times code generation and nothing replayed depends on it"),
            Some(1),
        )]),
    )?;
    write(
        &dir,
        "crates/world-alpha/build.rs",
        BUILD_SCRIPT_CLOCK_SOURCE,
    )?;
    out.push((
        "build-script-clock-allowed".to_string(),
        dir,
        Expect::Clean {
            note: Some(
                "deterministic-scan allowance crates/world-alpha/build.rs: 1 time site(s) in 1 \
                 file(s) at [crates/world-alpha/build.rs:2",
            ),
        },
    ));

    // 24. an allowance without max_sites is a tool error: an unbounded exception
    //     would adopt the next clock that appears in the file.
    let dir = deterministic_fixture(
        base,
        "allowance-without-bound",
        LIB_SOURCE,
        &scan_block(&[allowance(
            "crates/world-alpha/build.rs",
            Some("the build script times code generation"),
            None,
        )]),
    )?;
    write(
        &dir,
        "crates/world-alpha/build.rs",
        BUILD_SCRIPT_CLOCK_SOURCE,
    )?;
    out.push((
        "allowance-without-bound".to_string(),
        dir,
        Expect::ToolError {
            mention: "max_sites",
        },
    ));

    // 25. the scan scope is the rules file's, not a hardcoded list: without "."
    //     in paths, a crate-root clock is outside the declared scope.
    let dir = deterministic_fixture(
        base,
        "crate-root-not-declared",
        LIB_SOURCE,
        ",\n  \"deterministic_scan\": {\n    \"paths\": [\"src\", \"tests\", \"benches\"],\n    \
         \"wall_clock_allow\": [],\n    \"wall_clock_allow_rationale\": \"\"\n  }",
    )?;
    write(
        &dir,
        "crates/world-alpha/build.rs",
        BUILD_SCRIPT_CLOCK_SOURCE,
    )?;
    out.push((
        "crate-root-not-declared".to_string(),
        dir,
        Expect::Clean { note: None },
    ));

    // 26. a crate that claims to be IO-free is scanned as source, and a
    //     filesystem read there is a violation carrying the exact line. Note
    //     `std::io::Result` on the same function is NOT a violation: std::io is
    //     serialization, not host access.
    let dir = io_free_fixture(
        base,
        "io-free-module-reads-a-file",
        "pub fn load() -> std::io::Result<Vec<u8>> {\n    std::fs::read(\"nope\")\n}\n",
        &scan_block(&[]),
    )?;
    out.push((
        "io-free-module-reads-a-file".to_string(),
        dir,
        Expect::Violations {
            rule: "deterministic-io",
            mention: "crates/world-alpha/src/lib.rs:2",
        },
    ));

    // 27. include_str! is compile-time inlining, and a denylist held in a string
    //     literal (as agent-runtime keeps one) is data, not an IO call: neither
    //     may fire the red line.
    let dir = io_free_fixture(
        base,
        "include-str-is-not-io",
        "pub const TABLE: &str = include_str!(\"../assets/io-names.txt\");\n\
         pub const DENYLIST: &[&str] = &[\"std::fs::read\", \"TcpStream\", \"reqwest::Client\"];\n\
         // std::fs::read(\"nope\") in a comment is not a call either.\n",
        &scan_block(&[]),
    )?;
    out.push((
        "include-str-is-not-io".to_string(),
        dir,
        Expect::Clean {
            note: Some("0 io hit(s)"),
        },
    ));

    // 28. the red line is opt-in per module: the identical source in a module
    //     that says nothing about io_free is not scanned at all.
    let dir = deterministic_fixture(
        base,
        "io-free-is-opt-in",
        "pub fn load() -> std::io::Result<Vec<u8>> {\n    std::fs::read(\"nope\")\n}\n",
        &scan_block(&[]),
    )?;
    out.push((
        "io-free-is-opt-in".to_string(),
        dir,
        Expect::Clean {
            note: Some("no module entry in the rules file declares io_free: true"),
        },
    ));

    // 29. a declared, justified, bounded io_allow excuses the site — and the
    //     exemption is printed with its path, its site and its reason.
    let dir = io_free_fixture(
        base,
        "io-allowance-excuses-a-hit",
        "pub fn fixtures_dir() -> std::path::PathBuf {\n    std::path::PathBuf::from(\
         std::env::var(\"CARGO_MANIFEST_DIR\").unwrap_or_default())\n}\n",
        &scan_block_with_io(
            &[],
            Some(&[io_allowance(
                "crates/world-alpha/src/lib.rs",
                Some("the integration tests locate the fixture directory from the manifest dir"),
                Some(1),
            )]),
        ),
    )?;
    out.push((
        "io-allowance-excuses-a-hit".to_string(),
        dir,
        Expect::Clean {
            note: Some(
                "io-free allowance crates/world-alpha/src/lib.rs: 1 io site(s) in 1 file(s) at \
                 [crates/world-alpha/src/lib.rs:2",
            ),
        },
    ));

    // 30. an io_allow without max_sites is a tool error, exactly like an
    //     unbounded wall_clock_allow: an exception with no ceiling would adopt
    //     the next IO call someone adds to the file.
    let dir = io_free_fixture(
        base,
        "io-allowance-without-bound",
        "pub fn load() -> std::io::Result<Vec<u8>> {\n    std::fs::read(\"nope\")\n}\n",
        &scan_block_with_io(
            &[],
            Some(&[io_allowance(
                "crates/world-alpha/src/lib.rs",
                Some("the fixture loader"),
                None,
            )]),
        ),
    )?;
    out.push((
        "io-allowance-without-bound".to_string(),
        dir,
        Expect::ToolError {
            mention: "max_sites",
        },
    ));

    // 31. an io_allow that no longer matches anything is a violation: an
    //     exception nobody needs silently widens the next time IO appears.
    let dir = io_free_fixture(
        base,
        "stale-io-allowance",
        LIB_SOURCE,
        &scan_block_with_io(
            &[],
            Some(&[io_allowance(
                "crates/world-alpha/src/lib.rs",
                Some("a file that used to read a fixture"),
                Some(1),
            )]),
        ),
    )?;
    out.push((
        "stale-io-allowance".to_string(),
        dir,
        Expect::Violations {
            rule: "deterministic-allowlist",
            mention: "stale allowlist entry: io allowance",
        },
    ));

    Ok(out)
}

// ------------------------------------------------------------------ runner --

fn check_case(
    name: &str,
    dir: &Path,
    expect: Expect,
    binary: Option<&Path>,
) -> Result<String, ToolError> {
    let cli = Cli {
        rules: Some(PathBuf::from("rules.json")),
        workspace_root: Some(dir.to_path_buf()),
        ..Cli::default()
    };
    let (observed, text) = match cli::execute(&cli) {
        Ok(report) => {
            let rendered = report
                .violations
                .iter()
                .map(|violation| violation.render())
                .collect::<Vec<_>>()
                .join("\n");
            let combined = format!("{rendered}\n{}", report.notes.join("\n"));
            let code = if report.violations.is_empty() { 0 } else { 1 };
            (code, combined)
        }
        Err(error) => (2, error.message().to_string()),
    };
    verify(name, "in-process", expect, observed, &text)?;
    let mut evidence = format!("in-process exit {observed}");
    if let Some(violation) = text.lines().find(|line| line.starts_with("VIOLATION ")) {
        evidence.push_str(&format!(" [{violation}]"));
    }

    if let Some(binary) = binary {
        let output = Command::new(binary)
            .arg("--rules")
            .arg("rules.json")
            .arg("--workspace-root")
            .arg(dir)
            .output()
            .map_err(|error| {
                ToolError::new(format!("could not spawn {}: {error}", binary.display()))
            })?;
        let code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        verify(name, "binary", expect, code, &format!("{stdout}\n{stderr}"))?;
        evidence.push_str(&format!(", binary exit {code}"));
    }

    Ok(evidence)
}

fn verify(
    name: &str,
    channel: &str,
    expect: Expect,
    observed: i32,
    text: &str,
) -> Result<(), ToolError> {
    let expected = expect.exit_code();
    if observed != expected {
        return Err(ToolError::new(format!(
            "{channel} exit {observed}, expected {expected}; output:\n{text}"
        )));
    }
    match expect {
        Expect::Clean { note } => {
            if let Some(note) = note
                && !text.contains(note)
            {
                return Err(ToolError::new(format!(
                    "{channel} output does not mention {note:?}; output:\n{text}"
                )));
            }
        }
        Expect::Violations { rule, mention } => {
            if !text.contains(&format!(": {rule}: ")) {
                return Err(ToolError::new(format!(
                    "{channel} output does not report rule {rule}; output:\n{text}"
                )));
            }
            if !text.contains(mention) {
                return Err(ToolError::new(format!(
                    "{channel} output does not mention {mention:?}; output:\n{text}"
                )));
            }
        }
        Expect::ToolError { mention } => {
            if !text.contains(mention) {
                return Err(ToolError::new(format!(
                    "{channel} error does not mention {mention:?}; output:\n{text}"
                )));
            }
        }
    }
    let _ = name;
    Ok(())
}
