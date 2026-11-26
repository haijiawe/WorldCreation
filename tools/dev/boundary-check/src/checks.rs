//! The checks themselves.
//!
//! Each check answers a question about the *live* cargo workspace plus the
//! source text of modules, and every finding is a [`Violation`] carrying the
//! rule id it came from. Nothing here knows about exit codes; see `cli`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::error::ToolError;
use crate::graph::Graph;
use crate::rules::RulesFile;
use crate::scan::{
    self, FileCache, RED_LINES, RedLine, database_file_token, is_comment_line, is_sql_context,
    normalize_rel, sql_tables, table_matches,
};

/// Rules this checker adds on top of `docs/dependency-rules.json`, because the
/// JSON schema cannot express them. Reported as such: a reader must never
/// mistake them for an undocumented heuristic.
pub const EXTRA_RULES: &[(&str, &str)] = &[
    (
        "deterministic-async",
        "no tokio::spawn / Runtime::new / block_on inside crates/world-*/{src,tests,benches,examples,<crate root>}",
    ),
    (
        "nondeterministic-clock",
        "no host-clock read (Instant::now / SystemTime::now / std::time::Instant::now / std::time::SystemTime::now / chrono Utc::now / Utc::now / Local::now / quanta::Instant / quanta::Clock / quanta::now / coarsetime) in crates/world-*/{src,tests,benches,examples,<crate root>}, except at a site named by a justified deterministic_scan.wall_clock_allow entry",
    ),
    (
        "deterministic-sleep",
        "no tokio::time::sleep / std::thread::sleep / thread::sleep in crates/world-*/{src,tests,benches,examples,<crate root>}, except at a site named by a justified deterministic_scan.wall_clock_allow entry (a sleep cannot change a computed value, but it makes progress depend on the host)",
    ),
    (
        "deterministic-rng",
        "no rand::thread_rng / thread_rng() / Uuid::new_v4 in crates/world-*/{src,tests,benches,examples,<crate root>}",
    ),
    (
        "deterministic-allowlist",
        "every deterministic_scan.wall_clock_allow entry must carry a non-empty reason, cover at least one scanned file, excuse at least one real clock read or sleep, and stay within its declared max_sites; the same contract applies to every deterministic_scan.io_allow entry (reason, covered file, at least one real IO site, max_sites); a stale, unjustified or over-budget entry is a violation",
    ),
    (
        "deterministic-io",
        "no std::fs:: / std::net:: / std::process:: / std::env::var / reqwest:: / tokio::net / tokio::fs / tokio::process / rusqlite:: / TcpStream / TcpListener / UdpSocket in any module whose docs/dependency-rules.json entry declares \"io_free\": true; the claim is opt-in per module, comments, string/char literals and include!/include_str!/include_bytes! lines are excluded, and a site may be excused only by a justified deterministic_scan.io_allow entry (std::io:: is deliberately not a needle: serialising into Vec<u8> is pure)",
    ),
    (
        "module-ownership",
        "every cargo workspace member must be covered by a module entry in docs/dependency-rules.json",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverageLevel {
    /// Fully machine-enforced by this checker.
    Enforced,
    /// Partially enforced; the gap is named.
    Partial,
    /// Enforced somewhere else; this checker only cross-checks.
    Delegated,
}

impl CoverageLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enforced => "enforced",
            Self::Partial => "partial",
            Self::Delegated => "delegated",
        }
    }
}

pub struct Coverage {
    pub rule: &'static str,
    pub level: CoverageLevel,
    pub detail: &'static str,
}

/// How each rule id in `docs/dependency-rules.json` is actually handled.
/// `--explain` prints this table; the report quotes it.
pub const COVERAGE: &[Coverage] = &[
    Coverage {
        rule: "cycles",
        level: CoverageLevel::Enforced,
        detail: "DFS over the cargo member graph using normal+build edges; a cycle is reported with its path",
    },
    Coverage {
        rule: "cross_crate_relative_imports",
        level: CoverageLevel::Partial,
        detail: "text scan for #[path = \"..\"] that resolves outside the crate directory; include!/include_str!/include_bytes! are compile-time inlines, not module imports, and are not flagged",
    },
    Coverage {
        rule: "generated_contracts_manual_edit",
        level: CoverageLevel::Delegated,
        detail: "manual-edit detection is `just check-generated` (git diff on generated output); here a generated module may not depend on any runtime module",
    },
    Coverage {
        rule: "ui_world_state_writes",
        level: CoverageLevel::Partial,
        detail: "text scan of apps/**/ and studio-ui module files for SQLite/database access tokens",
    },
    Coverage {
        rule: "sync_llm_in_tick",
        level: CoverageLevel::Partial,
        detail: "no async runtime or block_on in crates/world-*/{src,tests,benches,examples,<crate root>} (deterministic-async); waiting on a model is only provable by the call graph",
    },
    Coverage {
        rule: "wall_clock_in_domain_or_sim",
        level: CoverageLevel::Enforced,
        detail: "nondeterministic-clock (Instant::now / SystemTime::now / std::time::Instant::now / std::time::SystemTime::now / chrono Utc::now / Utc::now / Local::now / quanta::Instant / quanta::Clock / quanta::now / coarsetime) and deterministic-sleep (tokio::time::sleep / std::thread::sleep / thread::sleep) in crates/world-*/{src,tests,benches,examples,<crate root>}; every declared allowance is printed with its path, reason, exact line numbers and max_sites, and a stale, unjustified or over-budget entry is itself a violation",
    },
    Coverage {
        rule: "global_ordered_rng",
        level: CoverageLevel::Enforced,
        detail: "rand::thread_rng / thread_rng() / Uuid::new_v4 in crates/world-*/{src,tests,benches,examples,<crate root>}",
    },
    Coverage {
        rule: "training_writes_live_world_db",
        level: CoverageLevel::Partial,
        detail: "database_ownership scan: a module outside the owner may not name an owner's database file or table",
    },
    Coverage {
        rule: "agent_runtime_writes_world_tables",
        level: CoverageLevel::Enforced,
        detail: "database_ownership: owner tables + each module's forbidden_tables, checked against SQL-context references",
    },
    Coverage {
        rule: "business_modules_create_model_http_clients",
        level: CoverageLevel::Enforced,
        detail: "forbidden_technologies at manifest level (exact name or `<tech>-` prefix) plus import-level scan for non-cargo modules",
    },
];

/// Exit-code contract of the binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Clean,
    Violations,
    ToolError,
}

#[derive(Debug, Clone)]
pub struct Violation {
    /// Workspace-relative file path, or a crate/package name for
    /// manifest-level findings.
    pub location: String,
    /// 1-based source line; `0` means "the manifest as a whole".
    pub line: usize,
    pub rule: &'static str,
    pub message: String,
}

impl Violation {
    pub fn render(&self) -> String {
        format!(
            "VIOLATION {}:{}: {}: {}",
            self.location, self.line, self.rule, self.message
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct CheckReport {
    pub violations: Vec<Violation>,
    pub notes: Vec<String>,
    pub modules_checked: usize,
    pub modules_present: usize,
    pub packages: usize,
    pub dependency_edges: usize,
    pub npm_edges: usize,
    pub files_scanned: usize,
}

impl CheckReport {
    /// Sort violations and drop exact duplicates so one tree always renders the
    /// same lines in the same order, whoever appended them (rules checks and
    /// the content-asset extension run in one report).
    pub fn normalize(&mut self) {
        self.violations.sort_by(|left, right| {
            left.rule
                .cmp(right.rule)
                .then_with(|| left.location.cmp(&right.location))
                .then_with(|| left.line.cmp(&right.line))
                .then_with(|| left.message.cmp(&right.message))
        });
        self.violations.dedup_by(|left, right| {
            left.rule == right.rule
                && left.location == right.location
                && left.line == right.line
                && left.message == right.message
        });
    }

    pub fn outcome(&self) -> Outcome {
        if self.violations.is_empty() {
            Outcome::Clean
        } else {
            Outcome::Violations
        }
    }

    pub fn summary(&self) -> String {
        let state = match self.outcome() {
            Outcome::Clean => "OK",
            _ => "FAILED",
        };
        format!(
            "boundary-check: {state} modules={} modules_present={} packages={} dependency_edges={} \
             npm_edges={} files_scanned={} violations={}",
            self.modules_checked,
            self.modules_present,
            self.packages,
            self.dependency_edges,
            self.npm_edges,
            self.files_scanned,
            self.violations.len()
        )
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub skip_db_scan: bool,
    pub skip_determinism_scan: bool,
}

/// Run every check. `Err` is reserved for tool errors (cannot decide), never
/// for violations.
pub fn run(
    root: &Path,
    rules: &RulesFile,
    graph: &Graph,
    options: &Options,
) -> Result<CheckReport, ToolError> {
    let mut report = CheckReport {
        modules_checked: rules.modules.len(),
        packages: graph.packages.len(),
        ..Default::default()
    };
    let mut cache = FileCache::new(root);

    let excluded = own_package_dir(root, graph);
    if let Some(dir) = &excluded {
        report.notes.push(format!(
            "boundary-check's own package {dir}/ is excluded from content scans (its rule tables and fixtures contain the literal patterns it searches for); dependency-edge checks still apply to it"
        ));
    }

    let module_files = collect_module_files(root, rules, excluded.as_deref(), &mut report)?;

    report.modules_present = count_present_modules(root, rules);
    note_absent_modules(root, rules, &mut report);

    check_module_ownership(rules, graph, &mut report);
    check_outside_graph_manifests(root, rules, graph, &mut report);
    check_dependency_edges(rules, graph, &mut report);
    check_cycles(graph, &mut report);
    check_relative_imports(
        graph,
        excluded.as_deref(),
        &module_files,
        &mut cache,
        &mut report,
    )?;
    check_non_cargo_technologies(&module_files, rules, &mut cache, &mut report)?;
    check_npm_dependencies(&module_files, rules, &mut cache, &mut report)?;

    if options.skip_determinism_scan {
        report
            .notes
            .push("deterministic-code scan SKIPPED by --skip-determinism-scan; the wall-clock, sleep, RNG, async and io-free red lines were NOT verified".to_string());
    } else {
        check_deterministic_code(root, rules, excluded.as_deref(), &mut cache, &mut report)?;
        crate::io_scan::check_io_free(root, rules, excluded.as_deref(), &mut cache, &mut report)?;
    }

    if options.skip_db_scan {
        report.notes.push(
            "database_ownership scan SKIPPED by --skip-db-scan; database ownership was NOT verified"
                .to_string(),
        );
    } else {
        check_database_ownership(rules, &module_files, &mut cache, &mut report)?;
    }

    check_ui_world_state_writes(&module_files, rules, &mut cache, &mut report)?;

    report.files_scanned = cache.scanned();
    report.normalize();
    Ok(report)
}

/// Workspace-relative directory of this checker's own package, when it is a
/// member of the workspace being checked.
fn own_package_dir(root: &Path, graph: &Graph) -> Option<String> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let rel = graph.rel_of(manifest_dir)?;
    let rel = normalize_rel(&rel);
    if graph.packages.iter().any(|package| package.dir_rel == rel) {
        Some(rel)
    } else {
        let _ = root;
        None
    }
}

/// Workspace-relative code files under every module's static path roots.
fn collect_module_files(
    root: &Path,
    rules: &RulesFile,
    excluded: Option<&str>,
    report: &mut CheckReport,
) -> Result<BTreeSet<String>, ToolError> {
    let mut files = BTreeSet::new();
    let mut roots: BTreeSet<String> = BTreeSet::new();
    for module in &rules.modules {
        for pattern in &module.paths {
            let cut = pattern.find('*').unwrap_or(pattern.len());
            let root_rel = normalize_rel(pattern[..cut].trim_end_matches('/'));
            if root_rel.is_empty() || !roots.insert(root_rel.clone()) {
                continue;
            }
            for file in scan::collect_files(root, &root_rel)? {
                if let Some(excluded) = excluded
                    && (file == excluded || file.starts_with(&format!("{excluded}/")))
                {
                    continue;
                }
                files.insert(file);
            }
        }
    }
    report.notes.push(format!(
        "content scan scope: {} files under {} module path roots (skipping target/, node_modules/, generated output dirs)",
        files.len(),
        roots.len()
    ));
    Ok(files)
}

fn count_present_modules(root: &Path, rules: &RulesFile) -> usize {
    rules
        .modules
        .iter()
        .filter(|module| {
            module.paths.iter().any(|pattern| {
                let cut = pattern.find('*').unwrap_or(pattern.len());
                let rel = normalize_rel(pattern[..cut].trim_end_matches('/'));
                root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
                    .is_dir()
            })
        })
        .count()
}

fn note_absent_modules(root: &Path, rules: &RulesFile, report: &mut CheckReport) {
    let absent: Vec<&str> = rules
        .modules
        .iter()
        .filter(|module| {
            !module.paths.iter().any(|pattern| {
                let cut = pattern.find('*').unwrap_or(pattern.len());
                let rel = normalize_rel(pattern[..cut].trim_end_matches('/'));
                root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
                    .exists()
            })
        })
        .map(|module| module.id.as_str())
        .collect();
    if !absent.is_empty() {
        report.notes.push(format!(
            "modules declared in rules but absent on disk (nothing to check yet, reported instead of silently passing): {}",
            absent.join(", ")
        ));
    }
}

fn check_module_ownership(rules: &RulesFile, graph: &Graph, report: &mut CheckReport) {
    for package in &graph.packages {
        if rules.module_for_path(&package.dir_rel).is_none() {
            report.violations.push(Violation {
                location: package.dir_rel.clone(),
                line: 0,
                rule: "module-ownership",
                message: format!(
                    "workspace member package '{}' ({}/Cargo.toml) is not covered by any module in docs/dependency-rules.json; \
                     add a module entry or remove the member",
                    package.name, package.dir_rel
                ),
            });
        }
    }
}

/// Report a Cargo workspace nested under a module path that is not part of the
/// graph we just checked (e.g. the Tauri host app). It is outside the graph, so
/// its dependencies are not enforced; saying nothing would be a silent pass.
fn check_outside_graph_manifests(
    root: &Path,
    rules: &RulesFile,
    graph: &Graph,
    report: &mut CheckReport,
) {
    let members: BTreeSet<&str> = graph
        .packages
        .iter()
        .map(|package| package.dir_rel.as_str())
        .collect();
    for module in &rules.modules {
        for pattern in &module.paths {
            let cut = pattern.find('*').unwrap_or(pattern.len());
            let root_rel = normalize_rel(pattern[..cut].trim_end_matches('/'));
            if root_rel.is_empty() {
                continue;
            }
            let manifests = find_manifests(root, &root_rel, 3);
            for manifest in manifests {
                let dir = manifest.trim_end_matches("/Cargo.toml").to_string();
                if members.contains(dir.as_str()) {
                    continue;
                }
                report.notes.push(format!(
                    "outside the checked graph: {manifest} belongs to module '{}' but is not a member of this cargo workspace; \
                     its dependencies are not enforced by this run",
                    module.id
                ));
            }
        }
    }
}

fn find_manifests(root: &Path, rel_base: &str, depth: usize) -> Vec<String> {
    let mut out = Vec::new();
    let base_dir = root.join(rel_base.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !base_dir.is_dir() {
        return out;
    }
    let mut current = vec![rel_base.to_string()];
    for _ in 0..=depth {
        let mut next = Vec::new();
        for rel in current {
            let manifest = format!("{rel}/Cargo.toml");
            if root
                .join(manifest.replace('/', std::path::MAIN_SEPARATOR_STR))
                .is_file()
            {
                out.push(manifest);
            }
            if let Ok(entries) =
                std::fs::read_dir(root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)))
            {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.') || scan::is_code_file(&name) {
                        continue;
                    }
                    if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                        next.push(format!("{rel}/{name}"));
                    }
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    out
}

fn check_dependency_edges(rules: &RulesFile, graph: &Graph, report: &mut CheckReport) {
    let mut undeclared_note_modules: BTreeSet<&str> = BTreeSet::new();

    for package in &graph.packages {
        let Some(module) = rules.module_for_path(&package.dir_rel) else {
            continue;
        };

        for dependency in &package.dependencies {
            for technology in &module.forbidden_technologies {
                if dependency_matches_technology(dependency, technology) {
                    let kind = dependency.kind.as_str();
                    report.violations.push(Violation {
                        location: package.manifest_rel.clone(),
                        line: 0,
                        rule: "forbidden-technology",
                        message: format!(
                            "module '{}' must not use technology '{technology}', but {} declares a {kind} dependency on '{}' (package '{}')",
                            module.id,
                            package.name,
                            dependency.name,
                            dependency.package_name
                        ),
                    });
                }
            }

            if !dependency.workspace_local {
                continue;
            }
            let Some(target_index) = dependency
                .path
                .as_deref()
                .and_then(|path| graph.index_of_dir(path))
            else {
                report.notes.push(format!(
                    "path dependency '{}' of {} resolves outside the workspace member list; not enforced",
                    dependency.name, package.name
                ));
                continue;
            };
            let target = &graph.packages[target_index];
            report.dependency_edges += 1;
            if target.dir_rel == package.dir_rel {
                continue;
            }
            let Some(target_module) = rules.module_for_path(&target.dir_rel) else {
                continue;
            };
            let rule: &'static str = if module.generated {
                "generated-module-dependency"
            } else if module
                .forbidden_dependencies
                .iter()
                .any(|forbidden| forbidden == &target_module.id)
            {
                "forbidden-dependency"
            } else {
                "undeclared-dependency"
            };
            if rule == "generated-module-dependency" {
                report.violations.push(Violation {
                    location: package.manifest_rel.clone(),
                    line: 0,
                    rule,
                    message: format!(
                        "module '{}' is generated (source: {}), so it may not depend on runtime module '{}' via package '{}' (dependency kind: {})",
                        module.id,
                        module.generation_source.as_deref().unwrap_or("<undeclared>"),
                        target_module.id,
                        target.name,
                        dependency.kind.as_str()
                    ),
                });
                continue;
            }
            if rule == "forbidden-dependency" {
                report.violations.push(Violation {
                    location: package.manifest_rel.clone(),
                    line: 0,
                    rule,
                    message: format!(
                        "module '{}' must not depend on module '{}', but package '{}' depends on package '{}' (dependency kind: {})",
                        module.id,
                        target_module.id,
                        package.name,
                        target.name,
                        dependency.kind.as_str()
                    ),
                });
                continue;
            }
            match &module.allowed_dependencies {
                Some(allowed) => {
                    if !allowed.iter().any(|entry| entry == &target_module.id) {
                        report.violations.push(Violation {
                            location: package.manifest_rel.clone(),
                            line: 0,
                            rule: "undeclared-dependency",
                            message: format!(
                                "module '{}' declares allowed_dependencies [{}], but package '{}' depends on module '{}' (package '{}', dependency kind: {})",
                                module.id,
                                allowed.join(", "),
                                package.name,
                                target_module.id,
                                target.name,
                                dependency.kind.as_str()
                            ),
                        });
                    }
                }
                None => {
                    undeclared_note_modules.insert(module.id.as_str());
                }
            }
        }
    }

    for module in undeclared_note_modules {
        report.notes.push(format!(
            "module '{module}' declares no allowed_dependencies, so only its forbidden_dependencies were enforced (no undeclared-edge check)"
        ));
    }
}

fn dependency_matches_technology(dependency: &crate::graph::Dependency, technology: &str) -> bool {
    let prefix = format!("{technology}-");
    [dependency.name.as_str(), dependency.package_name.as_str()]
        .iter()
        .any(|name| *name == technology || name.starts_with(&prefix))
}

fn check_cycles(graph: &Graph, report: &mut CheckReport) {
    let adjacency = member_adjacency(graph);
    let mut state = vec![0u8; graph.packages.len()];
    let mut stack: Vec<usize> = Vec::new();
    let mut reported: BTreeSet<String> = BTreeSet::new();
    for start in 0..graph.packages.len() {
        if state[start] == 0 {
            dfs_cycles(
                start,
                &adjacency,
                &mut state,
                &mut stack,
                graph,
                report,
                &mut reported,
            );
        }
    }
}

fn member_adjacency(graph: &Graph) -> Vec<Vec<usize>> {
    let mut adjacency = vec![Vec::new(); graph.packages.len()];
    for (index, package) in graph.packages.iter().enumerate() {
        for dependency in &package.dependencies {
            if dependency.kind == crate::graph::DependencyKind::Dev {
                continue;
            }
            if dependency.workspace_local
                && let Some(target) = dependency
                    .path
                    .as_deref()
                    .and_then(|path| graph.index_of_dir(path))
                && target != index
            {
                adjacency[index].push(target);
            }
        }
    }
    adjacency
}

fn dfs_cycles(
    node: usize,
    adjacency: &[Vec<usize>],
    state: &mut [u8],
    stack: &mut Vec<usize>,
    graph: &Graph,
    report: &mut CheckReport,
    reported: &mut BTreeSet<String>,
) {
    state[node] = 1;
    stack.push(node);
    for &next in &adjacency[node] {
        if state[next] == 0 {
            dfs_cycles(next, adjacency, state, stack, graph, report, reported);
        } else if state[next] == 1
            && let Some(position) = stack.iter().position(|&item| item == next)
        {
            let mut cycle: Vec<usize> = stack[position..].to_vec();
            cycle.push(next);
            let key = canonical_cycle(&cycle, graph);
            if reported.insert(key) {
                let path: Vec<&str> = cycle
                    .iter()
                    .map(|&index| graph.packages[index].dir_rel.as_str())
                    .collect();
                report.violations.push(Violation {
                    location: graph.packages[node].manifest_rel.clone(),
                    line: 0,
                    rule: "dependency-cycle",
                    message: format!(
                        "dependency cycle between workspace members: {}",
                        path.join(" -> ")
                    ),
                });
            }
        }
    }
    stack.pop();
    state[node] = 2;
}

fn canonical_cycle(cycle: &[usize], graph: &Graph) -> String {
    let mut names: Vec<&str> = cycle
        .iter()
        .map(|&index| graph.packages[index].dir_rel.as_str())
        .collect();
    names.pop();
    if names.is_empty() {
        return String::new();
    }
    let start = names
        .iter()
        .enumerate()
        .min_by_key(|(_, name)| *name)
        .map(|(index, _)| index)
        .unwrap_or(0);
    names.rotate_left(start);
    names.join("->")
}

fn package_of_file<'a>(graph: &'a Graph, rel: &str) -> Option<&'a crate::graph::Package> {
    graph
        .packages
        .iter()
        .filter(|package| {
            rel == package.dir_rel || rel.starts_with(&format!("{}/", package.dir_rel))
        })
        .max_by_key(|package| package.dir_rel.len())
}

fn check_relative_imports(
    graph: &Graph,
    excluded: Option<&str>,
    files: &BTreeSet<String>,
    cache: &mut FileCache,
    report: &mut CheckReport,
) -> Result<(), ToolError> {
    for file in files {
        if scan::extension_of(file).as_deref() != Some("rs") {
            continue;
        }
        if let Some(excluded) = excluded
            && (file == excluded || file.starts_with(&format!("{excluded}/")))
        {
            continue;
        }
        let Some(package) = package_of_file(graph, file) else {
            continue;
        };
        let file_dir = file.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
        let lines = cache.read(file)?;
        for (index, line) in lines.iter().enumerate() {
            if is_comment_line(line) {
                continue;
            }
            for target in escaped_source_paths(line) {
                let resolved = normalize_rel(&format!("{file_dir}/{target}"));
                let inside = resolved == package.dir_rel
                    || resolved.starts_with(&format!("{}/", package.dir_rel));
                if !inside {
                    report.violations.push(Violation {
                        location: file.clone(),
                        line: index + 1,
                        rule: "relative-import",
                        message: format!(
                            "'{target}' resolves to '{resolved}', outside crate '{}'; use the public API instead of a relative path escape",
                            package.name
                        ),
                    });
                }
            }
        }
    }
    Ok(())
}

/// `#[path = "..."]` targets that escape the crate directory.
///
/// Only `#[path]` is a module-system construct: it re-points where the compiler
/// looks for a *module*, so a `..` target genuinely makes one crate read
/// another crate's source. `include!`, `include_str!` and `include_bytes!` are
/// compile-time inlines of data, not cross-crate imports — an asset inlined from
/// `assets/` is not a dependency edge and must not be reported as one.
fn escaped_source_paths(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let marker = "#[path";
    let quote = '"';
    let mut rest = line;
    while let Some(position) = rest.find(marker) {
        rest = &rest[position + marker.len()..];
        let Some(start) = rest.find(quote) else { break };
        let after = &rest[start + 1..];
        let Some(end) = after.find(quote) else { break };
        let target = &after[..end];
        if target.starts_with("..") {
            out.push(target.to_string());
        }
        rest = &after[end + 1..];
    }
    out
}

fn check_non_cargo_technologies(
    files: &BTreeSet<String>,
    rules: &RulesFile,
    cache: &mut FileCache,
    report: &mut CheckReport,
) -> Result<(), ToolError> {
    // Manifest-level checking covers cargo packages; for modules that have no
    // cargo package (npm-only UI, Python tooling) imports are all we can read.
    for file in files {
        let Some(module) = rules.module_for_path(file) else {
            continue;
        };
        if module.forbidden_technologies.is_empty() {
            continue;
        }
        let extension = scan::extension_of(file).unwrap_or_default();
        let js_like = matches!(extension.as_str(), "ts" | "tsx" | "js" | "jsx");
        if !js_like {
            continue;
        }
        let lines = cache.read(file)?;
        for (index, line) in lines.iter().enumerate() {
            if is_comment_line(line) {
                continue;
            }
            for technology in &module.forbidden_technologies {
                if js_imports_module(line, technology) {
                    report.violations.push(Violation {
                        location: file.clone(),
                        line: index + 1,
                        rule: "forbidden-technology",
                        message: format!(
                            "module '{}' must not use technology '{technology}', but this line imports it",
                            module.id
                        ),
                    });
                }
            }
        }
    }
    Ok(())
}

fn js_imports_module(line: &str, name: &str) -> bool {
    [
        format!("from '{name}'"),
        format!("from \"{name}\""),
        format!("require('{name}')"),
        format!("require(\"{name}\")"),
        format!("import '{name}'"),
        format!("import \"{name}\""),
    ]
    .iter()
    .any(|needle| line.contains(needle.as_str()))
}

fn check_npm_dependencies(
    files: &BTreeSet<String>,
    rules: &RulesFile,
    cache: &mut FileCache,
    report: &mut CheckReport,
) -> Result<(), ToolError> {
    for file in files {
        let name = file.rsplit('/').next().unwrap_or(file);
        if name != "package.json" {
            continue;
        }
        let Some(module) = rules.module_for_path(file) else {
            continue;
        };
        let lines = cache.read(file)?.to_vec();
        let text = lines.join("\n");
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            report.notes.push(format!(
                "{file} is not valid JSON; npm dependency edges from it were not checked"
            ));
            continue;
        };
        let mut dependency_names: Vec<String> = Vec::new();
        for section in ["dependencies", "devDependencies", "peerDependencies"] {
            if let Some(object) = value.get(section).and_then(|value| value.as_object()) {
                dependency_names.extend(object.keys().cloned());
            }
        }
        for dependency in dependency_names {
            let target_id = dependency
                .strip_prefix("@worldcreation/")
                .unwrap_or(dependency.as_str());
            if rules.module(target_id).is_none() {
                continue;
            }
            report.npm_edges += 1;
            let forbidden = module
                .forbidden_dependencies
                .iter()
                .any(|entry| entry == target_id);
            let undeclared = module
                .allowed_dependencies
                .as_ref()
                .is_some_and(|allowed| !allowed.iter().any(|entry| entry == target_id));
            if forbidden || undeclared {
                report.violations.push(Violation {
                    location: file.clone(),
                    line: 0,
                    rule: if module.generated {
                        "generated-module-dependency"
                    } else if forbidden {
                        "forbidden-dependency"
                    } else {
                        "undeclared-dependency"
                    },
                    message: format!(
                        "module '{}' may not depend on module '{target_id}', but {file} lists the npm package '{dependency}'",
                        module.id
                    ),
                });
            }
        }
    }
    Ok(())
}

/// Rule id used when a declared allowance is itself wrong: no reason, a path
/// that matches no scanned file, a path with no time site, or a bound exceeded.
pub const ALLOWLIST_RULE: &str = "deterministic-allowlist";

/// Whether a red line is about host time (as opposed to entropy or async work).
///
/// Only these two rules can be excused by a declared allowance. RNG and async
/// red lines have no legitimate world-code variant, so they always fire — a
/// benchmark that spawns a task is still reported.
fn is_time_rule(rule: &str) -> bool {
    rule == scan::CLOCK_RULE || rule == scan::SLEEP_RULE
}

/// A declared allowance plus the sites it actually matched while scanning.
struct Allowance<'a> {
    path: String,
    reason: Option<&'a str>,
    max_sites: Option<usize>,
    /// How many scanned files this entry covers (file exact match or prefix).
    scanned_matches: usize,
    /// Files that actually contain a time site, kept for the stale check.
    files: BTreeSet<String>,
    /// `(file, line, rule)` for every excused site, printed in the allowance table.
    sites: Vec<(String, usize, &'static str)>,
}

/// Does `path` (a file, or a directory prefix) cover `file`?
///
/// Shared with the `deterministic-io` scan (`crate::io_scan`) so both
/// allowance flavours agree on what "this path covers that file" means.
pub(crate) fn allowance_covers(path: &str, file: &str) -> bool {
    file == path
        || file
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn check_deterministic_code(
    root: &Path,
    rules: &RulesFile,
    excluded: Option<&str>,
    cache: &mut FileCache,
    report: &mut CheckReport,
) -> Result<(), ToolError> {
    let paths = rules.deterministic_scan_paths();
    let files = world_source_files(root, &paths)?;
    let scope = scan_scope(&paths);
    report.notes.push(format!(
        "deterministic-code red-line needles are an EXTRA rule set not expressible in \
         docs/dependency-rules.json (rules: {}); the scan scope, the wall-clock allowances and their \
         reasons come from the rules file's deterministic_scan block (defaults when absent); \
         scanned {} files under {scope}",
        EXTRA_RULES
            .iter()
            .map(|(rule, _)| *rule)
            .collect::<Vec<_>>()
            .join(", "),
        files.len()
    ));

    let mut allowances: Vec<Allowance> = rules
        .wall_clock_allow()
        .iter()
        .map(|declared| Allowance {
            path: normalize_rel(&declared.path),
            reason: declared.reason.as_deref(),
            max_sites: declared.max_sites,
            scanned_matches: 0,
            files: BTreeSet::new(),
            sites: Vec::new(),
        })
        .collect();

    let mut matched_tokens = 0usize;
    for file in &files {
        if let Some(excluded) = excluded
            && (file == excluded || file.starts_with(&format!("{excluded}/")))
        {
            continue;
        }
        let lines = cache.read(file)?;
        let covering: Vec<usize> = allowances
            .iter()
            .enumerate()
            .filter(|(_, allowance)| allowance_covers(&allowance.path, file))
            .map(|(index, _)| index)
            .collect();
        for (index, line) in lines.iter().enumerate() {
            if is_comment_line(line) {
                continue;
            }
            let mut by_rule: BTreeMap<&'static str, Vec<&'static RedLine>> = BTreeMap::new();
            for red_line in RED_LINES {
                if line.contains(red_line.needle) {
                    by_rule.entry(red_line.rule).or_default().push(red_line);
                }
            }
            for (rule, red_lines) in by_rule {
                if is_time_rule(rule) && !covering.is_empty() {
                    for &allowance in &covering {
                        let entry = &mut allowances[allowance];
                        entry.files.insert(file.clone());
                        entry.sites.push((file.clone(), index + 1, rule));
                    }
                    continue;
                }
                matched_tokens += red_lines.len();
                let needles: Vec<&str> = red_lines.iter().map(|red| red.needle).collect();
                report.violations.push(Violation {
                    location: file.clone(),
                    line: index + 1,
                    rule,
                    message: format!(
                        "deterministic-code red line: found {} in world code; {}",
                        needles
                            .iter()
                            .map(|needle| format!("'{needle}'"))
                            .collect::<Vec<_>>()
                            .join(", "),
                        red_lines[0].why
                    ),
                });
            }
        }
    }

    for allowance in &mut allowances {
        allowance.scanned_matches = files
            .iter()
            .filter(|file| allowance_covers(&allowance.path, file))
            .filter(|file| match excluded {
                Some(excluded) => {
                    !(file.as_str() == excluded || file.starts_with(&format!("{excluded}/")))
                }
                None => true,
            })
            .count();
    }

    if let Some(rationale) = rules.wall_clock_allow_rationale()
        && !rationale.trim().is_empty()
    {
        report.notes.push(format!(
            "deterministic-scan allowance rationale: {rationale}"
        ));
    }

    // One printed line per declared allowance: path, the sites it actually
    // excused (with exact line numbers and rule id), the declared bound and the
    // reason. An exception the output never mentions would be indistinguishable
    // from no exception at all.
    for allowance in &allowances {
        let sites = allowance
            .sites
            .iter()
            .map(|(file, line, rule)| format!("{file}:{line} [{rule}]"))
            .collect::<Vec<_>>();
        let bound = match allowance.max_sites {
            Some(bound) => format!("max_sites {bound}"),
            None => "no declared bound".to_string(),
        };
        report.notes.push(format!(
            "deterministic-scan allowance {}: {} time site(s) in {} file(s) at [{}] ({bound}); \
             reason: {}",
            allowance.path,
            allowance.sites.len(),
            allowance.files.len(),
            if sites.is_empty() {
                "none".to_string()
            } else {
                sites.join(", ")
            },
            allowance.reason.unwrap_or("<missing reason>"),
        ));

        match allowance.reason {
            Some(reason) if !reason.trim().is_empty() => {}
            _ => report.violations.push(Violation {
                location: allowance.path.clone(),
                line: 0,
                rule: ALLOWLIST_RULE,
                message: format!(
                    "wall-clock allowance {:?} carries no reason; an exception without its \
                     justification is a silent rule change, so it is refused",
                    allowance.path
                ),
            }),
        }

        // Defence in depth: `RulesFile::validate` already refuses a missing
        // bound (exit 2), so this can only fire for a checked-in rules object
        // built some other way. It still must not pass silently.
        if allowance.max_sites.is_none() {
            report.violations.push(Violation {
                location: allowance.path.clone(),
                line: 0,
                rule: ALLOWLIST_RULE,
                message: format!(
                    "wall-clock allowance {:?} declares no max_sites; every exception must bound \
                     the number of clock/sleep sites it excuses, otherwise it silently adopts the \
                     next clock that appears there",
                    allowance.path
                ),
            });
        }

        if allowance.scanned_matches == 0 {
            report.violations.push(Violation {
                location: allowance.path.clone(),
                line: 0,
                rule: ALLOWLIST_RULE,
                message: format!(
                    "stale allowlist entry: {:?} matches no scanned file under {scope}; fix the \
                     path or delete the exception (a typo must not silently excuse nothing)",
                    allowance.path
                ),
            });
        } else if allowance.sites.is_empty() {
            report.violations.push(Violation {
                location: allowance.path.clone(),
                line: 0,
                rule: ALLOWLIST_RULE,
                message: format!(
                    "stale allowlist entry: {:?} covers {} scanned file(s) but none contains a \
                     wall-clock read or a sleep; an exception that is never used hides the next \
                     clock that appears there and must be removed",
                    allowance.path, allowance.scanned_matches
                ),
            });
        } else if let Some(bound) = allowance.max_sites
            && allowance.sites.len() > bound
        {
            report.violations.push(Violation {
                location: allowance.path.clone(),
                line: 0,
                rule: ALLOWLIST_RULE,
                message: format!(
                    "wall-clock allowance {:?} excuses {} time site(s) but declares max_sites {}; \
                     the extra site(s) were never reviewed, so raise the bound deliberately or \
                     remove the clock call",
                    allowance.path,
                    allowance.sites.len(),
                    bound
                ),
            });
        }
    }

    report.notes.push(format!(
        "deterministic-code scan matched {matched_tokens} red-line token(s)"
    ));
    Ok(())
}

/// Render the scan scope for notes and violation messages.
///
/// `"."` is shown as `<crate root>` because that is what it means: the crate's
/// own top-level files, not the whole crate.
fn scan_scope(paths: &[String]) -> String {
    let rendered: Vec<String> = paths
        .iter()
        .map(|path| {
            if path == "." {
                "<crate root>".to_string()
            } else {
                path.clone()
            }
        })
        .collect();
    format!("crates/world-*/{{{}}}", rendered.join(","))
}

fn world_source_files(root: &Path, paths: &[String]) -> Result<Vec<String>, ToolError> {
    let crates_dir = root.join("crates");
    let entries = match std::fs::read_dir(&crates_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(ToolError::new(format!(
                "could not list {}: {error}",
                crates_dir.display()
            )));
        }
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| {
            ToolError::new(format!(
                "could not read entry in {}: {error}",
                crates_dir.display()
            ))
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false)
            || !name.starts_with("world-")
        {
            continue;
        }
        for sub in paths {
            if sub == "." {
                // The crate root's own files: `build.rs` and any other
                // top-level code file. Non-recursive on purpose — `src`,
                // `tests`, `benches` and `examples` are separate entries, and a
                // recursive "." would duplicate them.
                files.extend(crate_root_files(root, &name)?);
            } else {
                files.extend(scan::collect_files(root, &format!("crates/{name}/{sub}"))?);
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

/// The code files sitting directly in `crates/<name>/` (not in a subdirectory).
fn crate_root_files(root: &Path, crate_name: &str) -> Result<Vec<String>, ToolError> {
    let dir = root.join("crates").join(crate_name);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(ToolError::new(format!(
                "could not list {}: {error}",
                dir.display()
            )));
        }
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| {
            ToolError::new(format!(
                "could not read entry in {}: {error}",
                dir.display()
            ))
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry
            .file_type()
            .map(|kind| kind.is_file())
            .unwrap_or(false)
        {
            continue;
        }
        let rel = format!("crates/{crate_name}/{name}");
        if scan::is_code_file(&rel) {
            files.push(rel);
        }
    }
    files.sort();
    Ok(files)
}

fn check_database_ownership(
    rules: &RulesFile,
    files: &BTreeSet<String>,
    cache: &mut FileCache,
    report: &mut CheckReport,
) -> Result<(), ToolError> {
    // Database file tokens and table patterns per owning module.
    let mut file_tokens: Vec<(String, &str)> = Vec::new();
    let mut tables: Vec<(String, &str)> = Vec::new();
    for (owner, entry) in &rules.database_ownership {
        for owned in &entry.owns {
            if let Some(token) = database_file_token(owned) {
                file_tokens.push((token, owner.as_str()));
            }
        }
        for table in &entry.tables {
            tables.push((table.clone(), owner.as_str()));
        }
    }

    let module_of_file = |file: &str| rules.module_for_path(file).map(|module| module.id.clone());
    let mut file_references = 0usize;
    let mut table_references = 0usize;
    let mut forbidden_table_hits = 0usize;

    for file in files {
        let Some(module_id) = module_of_file(file) else {
            continue;
        };
        let lines = cache.read(file)?;
        for (index, line) in lines.iter().enumerate() {
            if is_comment_line(line) {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            for (token, owner) in &file_tokens {
                if lower.contains(&token.to_ascii_lowercase()) {
                    file_references += 1;
                    if module_id != *owner {
                        report.violations.push(Violation {
                            location: file.clone(),
                            line: index + 1,
                            rule: "database-ownership",
                            message: format!(
                                "module '{module_id}' references database file '{token}', which is owned by module '{owner}'",
                            ),
                        });
                    }
                }
            }
            if !is_sql_context(line) {
                continue;
            }
            for table in sql_tables(line) {
                let mut owned_by: Option<&str> = None;
                for (pattern, owner) in &tables {
                    if table_matches(pattern, &table) {
                        owned_by = Some(owner);
                        break;
                    }
                }
                let module_forbidden = rules.module(&module_id).is_some_and(|module| {
                    module
                        .forbidden_tables
                        .iter()
                        .any(|pattern| table_matches(pattern, &table))
                });
                if let Some(owner) = owned_by {
                    table_references += 1;
                    if module_id != owner {
                        report.violations.push(Violation {
                            location: file.clone(),
                            line: index + 1,
                            rule: "database-ownership",
                            message: format!(
                                "module '{module_id}' touches table '{table}', which is owned by module '{owner}' in database_ownership",
                            ),
                        });
                    }
                }
                if module_forbidden {
                    forbidden_table_hits += 1;
                    let owner = owned_by.unwrap_or("<not owned>");
                    report.violations.push(Violation {
                        location: file.clone(),
                        line: index + 1,
                        rule: "database-ownership",
                        message: format!(
                            "module '{module_id}' lists table '{table}' in forbidden_tables (owner: {owner})",
                        ),
                    });
                }
            }
        }
    }

    // The tail of this note must follow the evidence. It used to assert
    // unconditionally that "no database code exists in this tree yet", which was
    // true at JOB-0001 and became a lie as soon as `world-store` grew a SQLite
    // save index (JOB-0004): the note then contradicted its own counters on the
    // same line. State the zero case only when the counters really are zero, and
    // otherwise say plainly that the scan did find database code.
    let tail = if file_references == 0 && table_references == 0 {
        "no database code exists in this tree yet, so zero matches is the honest result, not a pass by omission"
    } else {
        "database code is present, so these matches are real bindings seen by a text scan, not a proof that every \
         query is owned correctly"
    };

    report.notes.push(format!(
        "database_ownership scan: {file_references} database-file reference(s), {table_references} owned-table reference(s), \
         {forbidden_table_hits} forbidden_tables hit(s) across {} owner(s) [{}]; {tail}",
        rules.database_ownership.len(),
        rules
            .database_ownership
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    ));
    Ok(())
}

fn check_ui_world_state_writes(
    files: &BTreeSet<String>,
    rules: &RulesFile,
    cache: &mut FileCache,
    report: &mut CheckReport,
) -> Result<(), ToolError> {
    const WORLD_STATE_TOKENS: &[(&str, &str)] = &[
        ("@tauri-apps/plugin-sql", "SQL plugin access from UI code"),
        ("better-sqlite3", "direct SQLite access from UI code"),
        ("node:sqlite", "direct SQLite access from UI code"),
        ("node:better-sqlite3", "direct SQLite access from UI code"),
        (
            "world.sqlite",
            "direct reference to the world database file",
        ),
    ];
    let mut hits = 0usize;
    let mut scanned = 0usize;
    for file in files {
        let Some(module) = rules.module_for_path(file) else {
            continue;
        };
        let is_ui = module.id == "studio-ui"
            || module
                .paths
                .iter()
                .any(|pattern| pattern.starts_with("apps/"));
        if !is_ui {
            continue;
        }
        let extension = scan::extension_of(file).unwrap_or_default();
        if !matches!(extension.as_str(), "ts" | "tsx" | "js" | "jsx") {
            continue;
        }
        scanned += 1;
        let lines = cache.read(file)?;
        for (index, line) in lines.iter().enumerate() {
            if is_comment_line(line) {
                continue;
            }
            for (token, why) in WORLD_STATE_TOKENS {
                if line.contains(token) {
                    hits += 1;
                    report.violations.push(Violation {
                        location: file.clone(),
                        line: index + 1,
                        rule: "ui-world-state-writes",
                        message: format!(
                            "module '{}' must not write world state directly: {why} ('{token}'); UI may only call app-api commands",
                            module.id
                        ),
                    });
                }
            }
        }
    }
    report.notes.push(format!(
        "ui-world-state-writes scan: {scanned} UI source file(s) checked, {hits} hit(s); UI must reach world state only through app-api commands"
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Graph, Metadata};

    const RULES: &str = r#"{
      "schema_version": "1.1",
      "project": "checks-test",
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
        "world-store": { "owns": ["<world_dir>/world.sqlite"], "tables": ["worlds", "saves"] }
      },
      "modules": [
        { "id": "world-domain", "paths": ["crates/world-domain/**"], "allowed_dependencies": [],
          "forbidden_technologies": ["tauri", "tokio"] },
        { "id": "world-gen", "paths": ["crates/world-gen/**"], "allowed_dependencies": ["world-domain"] },
        { "id": "world-store", "paths": ["crates/world-store/**"], "allowed_dependencies": ["world-domain"] }
      ]
    }"#;

    fn rules() -> RulesFile {
        crate::rules::validate_rules(RULES).expect("test rules must validate")
    }

    fn metadata(packages: &str) -> Metadata {
        serde_json::from_str(packages).expect("test metadata must parse")
    }

    fn package_json(name: &str, dir: &str, dependencies: &str) -> String {
        format!(
            r#"{{"name":"{name}","id":"path+file:///D:/fx/{dir}#0.1.0","manifest_path":"D:/fx/{dir}/Cargo.toml","dependencies":[{dependencies}]}}"#
        )
    }

    fn path_dep(name: &str, dir: &str) -> String {
        format!(r#"{{"name":"{name}","source":null,"path":"D:/fx/{dir}","kind":null}}"#)
    }

    fn registry_dep(name: &str) -> String {
        format!(r#"{{"name":"{name}","source":"registry+https://example.com","kind":null}}"#)
    }

    fn dev_path_dep(name: &str, dir: &str) -> String {
        format!(r#"{{"name":"{name}","source":null,"path":"D:/fx/{dir}","kind":"dev"}}"#)
    }

    fn graph_of(packages: Vec<String>) -> Graph {
        let members: Vec<String> = packages
            .iter()
            .map(|package| {
                let value: serde_json::Value = serde_json::from_str(package).unwrap();
                value["id"].as_str().unwrap().to_string()
            })
            .collect();
        let doc = format!(
            r#"{{"packages":[{}],"workspace_members":[{}],"workspace_root":"D:/fx"}}"#,
            packages.join(","),
            members
                .iter()
                .map(|member| format!("\"{member}\""))
                .collect::<Vec<_>>()
                .join(",")
        );
        Graph::build(&metadata(&doc)).expect("graph must build")
    }

    fn rules_and_options() -> Options {
        Options {
            skip_db_scan: true,
            skip_determinism_scan: true,
        }
    }

    #[test]
    fn forbidden_technology_in_manifest_is_a_violation() {
        let graph = graph_of(vec![package_json(
            "world-domain",
            "crates/world-domain",
            &registry_dep("tokio"),
        )]);
        let report = run(Path::new("D:/fx"), &rules(), &graph, &rules_and_options())
            .expect("checks run on a synthetic graph");
        let hit = report
            .violations
            .iter()
            .find(|violation| violation.rule == "forbidden-technology")
            .expect("tokio in world-domain must be a violation");
        assert!(hit.message.contains("tokio"), "{}", hit.message);
        assert!(hit.message.contains("world-domain"), "{}", hit.message);
        assert_eq!(hit.location, "crates/world-domain/Cargo.toml");
        assert_eq!(report.outcome(), Outcome::Violations);
    }

    #[test]
    fn undeclared_dependency_is_a_violation() {
        let graph = graph_of(vec![
            package_json("world-domain", "crates/world-domain", ""),
            package_json(
                "world-gen",
                "crates/world-gen",
                &path_dep("world-store", "crates/world-store"),
            ),
            package_json("world-store", "crates/world-store", ""),
        ]);
        let report = run(Path::new("D:/fx"), &rules(), &graph, &rules_and_options())
            .expect("checks run on a synthetic graph");
        let hit = report
            .violations
            .iter()
            .find(|violation| violation.rule == "undeclared-dependency")
            .expect("world-gen -> world-store must be undeclared");
        assert!(hit.message.contains("world-gen"), "{}", hit.message);
        assert!(hit.message.contains("world-store"), "{}", hit.message);
    }

    #[test]
    fn clean_member_edge_passes() {
        let graph = graph_of(vec![
            package_json("world-domain", "crates/world-domain", ""),
            package_json(
                "world-store",
                "crates/world-store",
                &path_dep("world-domain", "crates/world-domain"),
            ),
        ]);
        let report = run(Path::new("D:/fx"), &rules(), &graph, &rules_and_options())
            .expect("checks run on a synthetic graph");
        assert_eq!(report.outcome(), Outcome::Clean);
        assert!(report.violations.is_empty(), "{:?}", report.violations);
        assert_eq!(report.dependency_edges, 1);
    }

    #[test]
    fn dependency_cycle_is_a_violation() {
        let graph = graph_of(vec![
            package_json(
                "world-domain",
                "crates/world-domain",
                &path_dep("world-gen", "crates/world-gen"),
            ),
            package_json(
                "world-gen",
                "crates/world-gen",
                &path_dep("world-domain", "crates/world-domain"),
            ),
            package_json("world-store", "crates/world-store", ""),
        ]);
        let report = run(Path::new("D:/fx"), &rules(), &graph, &rules_and_options())
            .expect("checks run on a synthetic graph");
        assert!(
            report
                .violations
                .iter()
                .any(|violation| violation.rule == "dependency-cycle"),
            "{:?}",
            report.violations
        );
    }

    #[test]
    fn a_workspace_local_dev_dependency_still_counts_as_an_edge() {
        // A test-only layering leak is still a leak: world-gen may not reach
        // world-store even through dev-dependencies.
        let graph = graph_of(vec![
            package_json("world-domain", "crates/world-domain", ""),
            package_json(
                "world-gen",
                "crates/world-gen",
                &dev_path_dep("world-store", "crates/world-store"),
            ),
            package_json("world-store", "crates/world-store", ""),
        ]);
        let report = run(Path::new("D:/fx"), &rules(), &graph, &rules_and_options())
            .expect("checks run on a synthetic graph");
        let hit = report
            .violations
            .iter()
            .find(|violation| violation.rule == "undeclared-dependency")
            .expect("a dev-dependency on an undeclared module must be reported");
        assert!(hit.message.contains("dev"), "{}", hit.message);
    }

    #[test]
    fn the_cycle_check_ignores_dev_dependencies() {
        // world-domain dev-depends on world-gen and world-gen depends on
        // world-domain: no runtime cycle, so no dependency-cycle violation
        // (the dev edge itself is still reported as undeclared).
        let graph = graph_of(vec![
            package_json(
                "world-domain",
                "crates/world-domain",
                &dev_path_dep("world-gen", "crates/world-gen"),
            ),
            package_json(
                "world-gen",
                "crates/world-gen",
                &path_dep("world-domain", "crates/world-domain"),
            ),
        ]);
        let report = run(Path::new("D:/fx"), &rules(), &graph, &rules_and_options())
            .expect("checks run on a synthetic graph");
        assert!(
            !report
                .violations
                .iter()
                .any(|violation| violation.rule == "dependency-cycle"),
            "dev-dependencies must not create a runtime cycle: {:?}",
            report.violations
        );
        assert!(
            report
                .violations
                .iter()
                .any(|violation| violation.rule == "undeclared-dependency"),
            "the dev edge itself must still be reported: {:?}",
            report.violations
        );
    }

    #[test]
    fn unowned_workspace_member_is_a_violation() {
        let graph = graph_of(vec![
            package_json("world-domain", "crates/world-domain", ""),
            package_json("stray", "crates/stray", ""),
        ]);
        let report = run(Path::new("D:/fx"), &rules(), &graph, &rules_and_options())
            .expect("checks run on a synthetic graph");
        let hit = report
            .violations
            .iter()
            .find(|violation| violation.rule == "module-ownership")
            .expect("unowned member must be reported");
        assert!(hit.message.contains("crates/stray"), "{}", hit.message);
    }

    #[test]
    fn every_json_rule_has_a_coverage_entry() {
        for rule in crate::rules::KNOWN_RULES {
            assert!(
                COVERAGE.iter().any(|coverage| coverage.rule == *rule),
                "rule {rule} has no coverage entry; an uncovered rule would silently pass"
            );
        }
    }

    #[test]
    fn escaped_source_paths_are_detected() {
        assert_eq!(
            escaped_source_paths(r#"#[path = "../../crates/other/src/lib.rs"] mod other;"#),
            vec!["../../crates/other/src/lib.rs".to_string()]
        );
        assert!(escaped_source_paths(r#"use crate::thing;"#).is_empty());
        assert!(escaped_source_paths(r#"#[path = "sibling.rs"] mod sibling;"#).is_empty());
    }

    #[test]
    fn include_macros_are_not_cross_crate_imports() {
        // Compile-time inlines of data: an asset read through `include_str!`
        // must not be reported as a module escape (it is not a dependency edge).
        assert!(
            escaped_source_paths(r#"include_str!("../../../assets/content/manifest.json")"#)
                .is_empty()
        );
        assert!(
            escaped_source_paths(r#"include_bytes!("../../../assets/content/pack.bin")"#)
                .is_empty()
        );
        assert!(escaped_source_paths(r#"include!("../../shared/generated.rs")"#).is_empty());
        // ... but a `#[path]` escape on the same construct still fires.
        assert_eq!(
            escaped_source_paths(r#"#[path = "../../world-beta/src/lib.rs"] mod other;"#),
            vec!["../../world-beta/src/lib.rs".to_string()]
        );
    }

    #[test]
    fn a_directory_allowance_covers_only_paths_below_it() {
        assert!(allowance_covers(
            "crates/world-store/benches",
            "crates/world-store/benches/snapshot_bench.rs"
        ));
        assert!(allowance_covers(
            "crates/world-store/benches/snapshot_bench.rs",
            "crates/world-store/benches/snapshot_bench.rs"
        ));
        // A sibling whose name merely starts with the same characters is not
        // covered: the separator is what makes it a directory prefix.
        assert!(!allowance_covers(
            "crates/world-store/benches",
            "crates/world-store/benches_extra/leak.rs"
        ));
        assert!(!allowance_covers(
            "crates/world-store/benches/snapshot_bench.rs",
            "crates/world-store/benches/snapshot_bench.rs.bak"
        ));
        assert!(!allowance_covers(
            "crates/world-store/benches",
            "crates/world-store/src/lib.rs"
        ));
    }

    #[test]
    fn only_host_time_rules_can_be_excused() {
        assert!(is_time_rule(scan::CLOCK_RULE));
        assert!(is_time_rule(scan::SLEEP_RULE));
        assert!(!is_time_rule(scan::RNG_RULE));
        assert!(!is_time_rule(scan::ASYNC_RULE));
        assert!(!is_time_rule("relative-import"));
    }

    #[test]
    fn every_red_line_declares_a_known_rule_and_a_reason() {
        let known = [
            scan::CLOCK_RULE,
            scan::SLEEP_RULE,
            scan::ASYNC_RULE,
            scan::RNG_RULE,
        ];
        for red_line in RED_LINES {
            assert!(
                known.contains(&red_line.rule),
                "red line {:?} declares unknown rule {:?}",
                red_line.needle,
                red_line.rule
            );
            assert!(
                !red_line.why.trim().is_empty(),
                "red line {:?} has no explanation",
                red_line.needle
            );
        }
        // The needles the audit named as missing must be present, otherwise the
        // "vacuously satisfied" gap is back.
        for needle in [
            "std::time::Instant::now",
            "std::time::SystemTime::now",
            "chrono::Utc::now",
            "Utc::now",
            "Local::now",
            "tokio::time::sleep",
            "std::thread::sleep",
            "quanta::Instant",
            "coarsetime",
        ] {
            assert!(
                RED_LINES.iter().any(|red_line| red_line.needle == needle),
                "red line {needle:?} is missing from the needle table"
            );
        }
    }

    #[test]
    fn deterministic_scan_scope_default_covers_the_crate_root_and_examples() {
        assert_eq!(
            crate::rules::DEFAULT_DETERMINISTIC_SCAN_PATHS,
            &["src", "tests", "benches", "examples", "."]
        );
        assert!(
            crate::rules::DEFAULT_DETERMINISTIC_SCAN_PATHS.contains(&"."),
            "build.rs and other crate-root files are world code: the default scope must reach them"
        );
    }

    #[test]
    fn the_scan_scope_renders_the_crate_root_readably() {
        assert_eq!(
            scan_scope(&["src".to_string(), ".".to_string()]),
            "crates/world-*/{src,<crate root>}"
        );
        assert_eq!(
            scan_scope(&["examples".to_string()]),
            "crates/world-*/{examples}"
        );
    }
}
