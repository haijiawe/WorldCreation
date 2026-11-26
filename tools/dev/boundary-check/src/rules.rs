//! Parsing and validation of `docs/dependency-rules.json`.
//!
//! The rules file is the machine-readable spec; this module refuses to guess.
//! Unknown fields, missing fields, unknown rule ids and dangling module
//! references are *tool errors* (exit 2), never violations: a rules file the
//! checker does not fully understand must not produce a green run.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::error::ToolError;

/// Schema versions this binary understands. If the file moves to a new
/// version, this list and the structs below must move with it.
pub const SUPPORTED_SCHEMA_VERSIONS: &[&str] = &["1.1"];

/// Rule ids declared by `docs/dependency-rules.json`.
///
/// Every one of these must be present in the file *and* known here. A rule id
/// the checker does not know is a tool error: silently ignoring an unknown rule
/// is exactly the failure mode this tool exists to prevent.
pub const KNOWN_RULES: &[&str] = &[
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

const KNOWN_STATUSES: &[&str] = &["blueprint", "locked", "active"];

/// `database_scope` value -> the `database_ownership` key that owns that scope.
const KNOWN_DATABASE_SCOPES: &[(&str, &str)] = &[("world_only", "world-store")];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleStatus {
    Forbidden,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesFile {
    pub schema_version: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    pub rules: std::collections::BTreeMap<String, RuleStatus>,
    pub database_ownership: std::collections::BTreeMap<String, DatabaseOwner>,
    pub modules: Vec<ModuleRule>,
    /// Where the deterministic-code red-line scan looks, and which paths may
    /// read the wall clock or sleep. `None` is *not* a way to turn the scan
    /// off: it falls back to the documented default path kinds and has no
    /// allowance at all. Only the needle list itself stays compiled in,
    /// because a JSON file cannot describe "this token, under this rule".
    #[serde(default)]
    pub deterministic_scan: Option<DeterministicScan>,
}

/// The `deterministic_scan` block of `docs/dependency-rules.json`.
///
/// Every field is a declaration, never a switch that widens a rule silently:
/// the checker prints each declared allowance with its path, its reason, the
/// number of matched sites and the exact line numbers, a stale entry is a
/// violation, and an entry without a reason is a violation too.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeterministicScan {
    /// Path entries walked inside every `crates/world-*` crate. Each entry names
    /// a directory under the crate (walked recursively); the single special
    /// value `"."` names the crate root's own files (`build.rs` and any other
    /// top-level code file), scanned non-recursively so `src`/`tests`/`benches`
    /// are never counted twice.
    #[serde(default = "default_deterministic_scan_paths")]
    pub paths: Vec<String>,
    /// Workspace-relative files or directories that may read the wall clock or
    /// sleep. Each entry names its reason and may declare an upper bound on the
    /// number of time sites it excuses.
    #[serde(default)]
    pub wall_clock_allow: Vec<WallClockAllowance>,
    /// Why this class of exception exists at all. Printed with the allowance
    /// table as background; the per-entry justification lives in `reason`.
    #[serde(default)]
    pub wall_clock_allow_rationale: Option<String>,
    /// Workspace-relative files or directories that may perform host IO inside
    /// a module declared `io_free: true`. Same contract as `wall_clock_allow`:
    /// every entry names its reason and a mandatory site bound, a stale entry
    /// is a violation, and an entry without a bound is a tool error.
    #[serde(default)]
    pub io_allow: Vec<IoAllowance>,
}

/// One declared IO exception: a path, its justification, and a mandatory bound.
///
/// Deliberately a separate type from [`WallClockAllowance`] even though the
/// shape is identical: the two lists excuse different red lines, and keeping
/// them distinct means a future field (a transport, a syscall class) cannot be
/// added to one class of exception by accident.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IoAllowance {
    /// Workspace-relative path. A directory entry covers every scanned file
    /// beneath it; a file entry covers exactly that file.
    pub path: String,
    /// Why this path may perform host IO. Mandatory in effect: a missing or
    /// blank reason is reported as a violation by the checker, never silently
    /// accepted.
    #[serde(default)]
    pub reason: Option<String>,
    /// Mandatory upper bound on the number of IO sites this allowance may
    /// excuse. Required by [`RulesFile::validate`] (a missing bound is a tool
    /// error): an unbounded exception would adopt every future `std::fs::` call
    /// in that file or directory without anyone reviewing it.
    #[serde(default)]
    pub max_sites: Option<usize>,
}

/// One declared exception: a path, its justification, and a mandatory bound.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallClockAllowance {
    /// Workspace-relative path. A directory entry covers every scanned file
    /// beneath it; a file entry covers exactly that file.
    pub path: String,
    /// Why this path is allowed to touch host time. Mandatory in effect: a
    /// missing or blank reason is reported as a violation by the checker, never
    /// silently accepted.
    #[serde(default)]
    pub reason: Option<String>,
    /// Mandatory upper bound on the number of time sites (lines that read a
    /// clock or sleep) this allowance may excuse. A file that grows another
    /// clock call fails instead of silently inheriting the exception. Required
    /// by [`RulesFile::validate`] (a missing bound is a tool error), because an
    /// unbounded exception would adopt every future clock in that file or
    /// directory without anyone reviewing it.
    #[serde(default)]
    pub max_sites: Option<usize>,
}

/// Path kinds the deterministic-code scan walks when the rules file does not
/// declare its own `deterministic_scan.paths`.
///
/// `"."` is the crate root's own files: `build.rs` and any other top-level code
/// file run inside the world build, so they are world code too. `examples/` is
/// scanned for the same reason `benches/` is — it is compiled against the world
/// crate and can reach its internals.
pub const DEFAULT_DETERMINISTIC_SCAN_PATHS: &[&str] = &["src", "tests", "benches", "examples", "."];

fn default_deterministic_scan_paths() -> Vec<String> {
    DEFAULT_DETERMINISTIC_SCAN_PATHS
        .iter()
        .map(|path| (*path).to_string())
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseOwner {
    pub owns: Vec<String>,
    #[serde(default)]
    pub tables: Vec<String>,
    #[serde(default)]
    pub forbidden_tables: Vec<String>,
    #[serde(default)]
    pub forbidden: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleRule {
    pub id: String,
    pub paths: Vec<String>,
    /// `None` means the file did not constrain this module's edges at all;
    /// `Some([])` means "may depend on no other module".
    #[serde(default)]
    pub allowed_dependencies: Option<Vec<String>>,
    #[serde(default)]
    pub forbidden_dependencies: Vec<String>,
    #[serde(default)]
    pub forbidden_technologies: Vec<String>,
    /// `true` means this module is claimed to be pure domain logic: no file
    /// system, no sockets, no subprocesses, no environment reads, no database
    /// drivers. Defaults to `false` — a module is *not* scanned for IO unless it
    /// says so, so the claim is opt-in and cannot become true by accident, but a
    /// module that says `true` and then calls `std::fs::read` fails the check.
    #[serde(default)]
    pub io_free: bool,
    #[serde(default)]
    pub external_contracts: Vec<String>,
    #[serde(default)]
    pub database_scope: Option<String>,
    #[serde(default)]
    pub forbidden_tables: Vec<String>,
    #[serde(default)]
    pub generated: bool,
    #[serde(default)]
    pub generation_source: Option<String>,
    /// Documentation-only companions to the lists above. They are *explicitly*
    /// accepted (the blueprint uses them to explain why a boundary is drawn
    /// where it is) and they never change what the checker enforces. Any other
    /// unknown key is rejected by `deny_unknown_fields`, so a typo such as
    /// `forbidden_dependencie` can never be silently ignored.
    #[serde(default)]
    pub allowed_dependencies_rationale: Option<String>,
    #[serde(default)]
    pub forbidden_dependencies_rationale: Option<String>,
    #[serde(default)]
    pub forbidden_technologies_rationale: Option<String>,
}

impl RulesFile {
    pub fn module(&self, id: &str) -> Option<&ModuleRule> {
        self.modules.iter().find(|module| module.id == id)
    }

    /// Modules whose `paths` patterns match `rel` (workspace-relative,
    /// forward slashes), most specific first.
    pub fn modules_matching(&self, rel: &str) -> Vec<&ModuleRule> {
        let mut hits: Vec<&ModuleRule> = self
            .modules
            .iter()
            .filter(|module| {
                module
                    .paths
                    .iter()
                    .any(|pattern| path_matches(pattern, rel))
            })
            .collect();
        hits.sort_by_key(|module| {
            std::cmp::Reverse(
                module
                    .paths
                    .iter()
                    .filter(|pattern| path_matches(pattern, rel))
                    .map(|pattern| pattern_specificity(pattern))
                    .max()
                    .unwrap_or(0),
            )
        });
        hits
    }

    pub fn module_for_path(&self, rel: &str) -> Option<&ModuleRule> {
        self.modules_matching(rel).into_iter().next()
    }

    /// Static (wildcard-free) prefix of a `paths` pattern, e.g.
    /// `crates/world-domain/**` -> `crates/world-domain`.
    pub fn module_roots(&self) -> Vec<(String, &ModuleRule)> {
        let mut roots = Vec::new();
        for module in &self.modules {
            for pattern in &module.paths {
                let cut = pattern.find('*').unwrap_or(pattern.len());
                let root = pattern[..cut].trim_end_matches('/');
                if !root.is_empty() {
                    roots.push((root.to_string(), module));
                }
            }
        }
        roots
    }

    /// Subdirectories of each `crates/world-*` crate the deterministic scan
    /// walks. Falls back to [`DEFAULT_DETERMINISTIC_SCAN_PATHS`] when the rules
    /// file does not declare `deterministic_scan`.
    pub fn deterministic_scan_paths(&self) -> Vec<String> {
        self.deterministic_scan
            .as_ref()
            .map(|scan| scan.paths.clone())
            .unwrap_or_else(default_deterministic_scan_paths)
    }

    /// Declared wall-clock exceptions, each with its own path, reason and
    /// optional site bound. Empty unless the rules file declares
    /// `deterministic_scan.wall_clock_allow`.
    pub fn wall_clock_allow(&self) -> &[WallClockAllowance] {
        match &self.deterministic_scan {
            Some(scan) => &scan.wall_clock_allow,
            None => &[],
        }
    }

    /// The block-level rationale, printed as background for the allowance
    /// table when the rules file declares one.
    pub fn wall_clock_allow_rationale(&self) -> Option<&str> {
        self.deterministic_scan
            .as_ref()
            .and_then(|scan| scan.wall_clock_allow_rationale.as_deref())
    }

    /// Declared IO exceptions for `io_free` modules. Empty unless the rules file
    /// declares `deterministic_scan.io_allow`.
    pub fn io_allow(&self) -> &[IoAllowance] {
        match &self.deterministic_scan {
            Some(scan) => &scan.io_allow,
            None => &[],
        }
    }

    /// Modules that claim to be IO-free, in declaration order. Only these are
    /// scanned by the `deterministic-io` red line.
    pub fn io_free_modules(&self) -> Vec<&ModuleRule> {
        self.modules
            .iter()
            .filter(|module| module.io_free)
            .collect()
    }
}

/// Length of the literal prefix of a glob pattern; used to pick the most
/// specific module when several patterns match.
pub fn pattern_specificity(pattern: &str) -> usize {
    pattern.find('*').unwrap_or(pattern.len())
}

/// Minimal glob matcher for the patterns the rules file uses:
/// `*` matches one path segment, `**` matches zero or more segments.
pub fn path_matches(pattern: &str, rel: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').filter(|part| !part.is_empty()).collect();
    let rel: Vec<&str> = rel.split('/').filter(|part| !part.is_empty()).collect();
    match_segments(&pattern, &rel)
}

fn match_segments(pattern: &[&str], rel: &[&str]) -> bool {
    match pattern.split_first() {
        None => rel.is_empty(),
        Some((&"**", rest)) => {
            if match_segments(rest, rel) {
                return true;
            }
            match rel.split_first() {
                Some((_, rel_rest)) => match_segments(pattern, rel_rest),
                None => false,
            }
        }
        Some((&segment, rest)) => match rel.split_first() {
            Some((&candidate, rel_rest)) => {
                segment_matches(segment, candidate) && match_segments(rest, rel_rest)
            }
            None => false,
        },
    }
}

/// Match one path segment against one pattern segment. `*` inside a segment
/// matches any run of characters, so `world-*` covers `world-sim`.
fn segment_matches(pattern: &str, candidate: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == candidate;
    }
    let mut rest = candidate;
    for (index, part) in parts.iter().enumerate() {
        let last = index + 1 == parts.len();
        if part.is_empty() {
            if last {
                return true;
            }
            continue;
        }
        if index == 0 {
            if !rest.starts_with(part) {
                return false;
            }
            rest = &rest[part.len()..];
            if last {
                return rest.is_empty();
            }
            continue;
        }
        if last {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(position) => rest = &rest[position + part.len()..],
            None => return false,
        }
    }
    rest.is_empty()
}

/// Parse *and* validate a rules file. Any failure here is a tool error.
pub fn validate_rules(raw: &str) -> Result<RulesFile, ToolError> {
    let rules: RulesFile = serde_json::from_str(raw)
        .map_err(|error| ToolError::new(format!("rules file is not valid JSON/schema: {error}")))?;
    rules.validate()?;
    Ok(rules)
}

impl RulesFile {
    pub fn validate(&self) -> Result<(), ToolError> {
        if !SUPPORTED_SCHEMA_VERSIONS.contains(&self.schema_version.as_str()) {
            return Err(ToolError::new(format!(
                "rules schema_version {:?} is not supported by this checker (supported: {}); \
                 update tools/dev/boundary-check and docs/dependency-rules.json together",
                self.schema_version,
                SUPPORTED_SCHEMA_VERSIONS.join(", ")
            )));
        }

        if let Some(status) = &self.status
            && !KNOWN_STATUSES.contains(&status.as_str())
        {
            return Err(ToolError::new(format!(
                "rules status {status:?} is not one of {}",
                KNOWN_STATUSES.join(", ")
            )));
        }

        for id in self.rules.keys() {
            if !KNOWN_RULES.contains(&id.as_str()) {
                return Err(ToolError::new(format!(
                    "rules declares id {id:?}, which this checker does not know how to enforce; \
                     add enforcement in tools/dev/boundary-check before declaring the rule"
                )));
            }
        }
        let declared: BTreeSet<&str> = self.rules.keys().map(String::as_str).collect();
        for required in KNOWN_RULES {
            if !declared.contains(required) {
                return Err(ToolError::new(format!(
                    "rules file does not declare rule {required:?}; the checker requires every rule it \
                     enforces to be listed explicitly so a check can never be silently dropped"
                )));
            }
        }

        if self.modules.is_empty() {
            return Err(ToolError::new("rules file declares no modules"));
        }

        let mut ids: BTreeSet<&str> = BTreeSet::new();
        for module in &self.modules {
            validate_module_id(&module.id)?;
            if !ids.insert(module.id.as_str()) {
                return Err(ToolError::new(format!(
                    "module id {:?} is declared twice",
                    module.id
                )));
            }
            if module.paths.is_empty() {
                return Err(ToolError::new(format!(
                    "module {:?} declares no paths",
                    module.id
                )));
            }
            for pattern in &module.paths {
                validate_pattern(&module.id, pattern)?;
            }
        }

        for module in &self.modules {
            for list in [
                &module.allowed_dependencies,
                &Some(module.forbidden_dependencies.clone()),
            ]
            .into_iter()
            .flatten()
            {
                for target in list {
                    if !ids.contains(target.as_str()) {
                        return Err(ToolError::new(format!(
                            "module {:?} references unknown module {target:?} in its dependency lists",
                            module.id
                        )));
                    }
                }
            }
            if let Some(scope) = &module.database_scope {
                let Some((_, owner)) = KNOWN_DATABASE_SCOPES
                    .iter()
                    .find(|(known, _)| known == scope)
                else {
                    return Err(ToolError::new(format!(
                        "module {:?} has unknown database_scope {scope:?} (known: {})",
                        module.id,
                        KNOWN_DATABASE_SCOPES
                            .iter()
                            .map(|(known, _)| *known)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )));
                };
                if !self.database_ownership.contains_key(*owner) {
                    return Err(ToolError::new(format!(
                        "module {:?} uses database_scope {scope:?} but database_ownership has no {owner:?} entry",
                        module.id
                    )));
                }
            }
            if module.generated && module.generation_source.is_none() {
                return Err(ToolError::new(format!(
                    "module {:?} is marked generated but has no generation_source",
                    module.id
                )));
            }
            // A rationale that explains a list which is not there is almost
            // always a renamed key, and a renamed key is a rule that stopped
            // being enforced. Refuse instead of ignoring it.
            let rationale_pairs: [(&str, Option<&String>, bool); 3] = [
                (
                    "allowed_dependencies_rationale",
                    module.allowed_dependencies_rationale.as_ref(),
                    module.allowed_dependencies.is_some(),
                ),
                (
                    "forbidden_dependencies_rationale",
                    module.forbidden_dependencies_rationale.as_ref(),
                    !module.forbidden_dependencies.is_empty(),
                ),
                (
                    "forbidden_technologies_rationale",
                    module.forbidden_technologies_rationale.as_ref(),
                    !module.forbidden_technologies.is_empty(),
                ),
            ];
            for (key, value, has_list) in rationale_pairs {
                if value.is_some() && !has_list {
                    return Err(ToolError::new(format!(
                        "module {:?} has {key} but no matching list — did the list key get renamed?",
                        module.id
                    )));
                }
            }
        }

        for owner in self.database_ownership.keys() {
            if !ids.contains(owner.as_str()) {
                return Err(ToolError::new(format!(
                    "database_ownership entry {owner:?} is not a declared module id"
                )));
            }
        }

        let mut seen_patterns: BTreeSet<&str> = BTreeSet::new();
        for module in &self.modules {
            for pattern in &module.paths {
                if !seen_patterns.insert(pattern.as_str()) {
                    return Err(ToolError::new(format!(
                        "path pattern {pattern:?} is declared by more than one module"
                    )));
                }
            }
        }

        self.validate_deterministic_scan()?;

        Ok(())
    }

    /// Validate the `deterministic_scan` block.
    ///
    /// Malformed declarations are *tool errors* (exit 2): the checker must not
    /// guess which directories to scan or which exceptions were meant. The two
    /// allowance checks that depend on the tree (is the file there? does it
    /// really read the clock?) are violations instead, because they are findings
    /// about the workspace, not about the rules text.
    fn validate_deterministic_scan(&self) -> Result<(), ToolError> {
        let Some(scan) = &self.deterministic_scan else {
            return Ok(());
        };

        if scan.paths.is_empty() {
            return Err(ToolError::new(
                "deterministic_scan.paths is empty; declare the paths scanned inside every \
                 crates/world-* crate (for example [\"src\", \"tests\", \"benches\", \"examples\", \
                 \".\"], where \".\" means the crate root's own files)",
            ));
        }
        let mut seen_paths: BTreeSet<&str> = BTreeSet::new();
        for path in &scan.paths {
            validate_scan_path("deterministic_scan.paths", path)?;
            if !seen_paths.insert(path.as_str()) {
                return Err(ToolError::new(format!(
                    "deterministic_scan.paths declares {path:?} twice"
                )));
            }
        }

        let mut seen_allow: BTreeSet<&str> = BTreeSet::new();
        for entry in &scan.wall_clock_allow {
            // Allowances deliberately keep rejecting ".", ".." and nested
            // escapes: an allowance must name the exact file or directory it
            // covers. "." would be a blanket exception over the whole crate.
            validate_relative_path("deterministic_scan.wall_clock_allow", &entry.path)?;
            if !seen_allow.insert(entry.path.as_str()) {
                return Err(ToolError::new(format!(
                    "deterministic_scan.wall_clock_allow declares {:?} twice",
                    entry.path
                )));
            }
            match entry.max_sites {
                Some(0) => {
                    return Err(ToolError::new(format!(
                        "deterministic_scan.wall_clock_allow entry {:?} declares max_sites 0; an \
                         exception that may excuse nothing should be deleted instead",
                        entry.path
                    )));
                }
                Some(_) => {}
                None => {
                    return Err(ToolError::new(format!(
                        "deterministic_scan.wall_clock_allow entry {:?} declares no max_sites; \
                         every exception must state how many clock/sleep sites it excuses, \
                         otherwise it silently adopts the next clock that appears there",
                        entry.path
                    )));
                }
            }
        }

        // A justification without any exception means the key was renamed.
        // (A missing per-entry reason is a *violation* reported against the
        // workspace, not a tool error: the checker names the path and refuses
        // to let it excuse anything silently.)
        if scan.wall_clock_allow.is_empty()
            && let Some(rationale) = scan.wall_clock_allow_rationale.as_deref()
            && !rationale.trim().is_empty()
        {
            return Err(ToolError::new(
                "deterministic_scan has wall_clock_allow_rationale but wall_clock_allow is empty \
                 - did the list key get renamed?",
            ));
        }

        let mut seen_io: BTreeSet<&str> = BTreeSet::new();
        for entry in &scan.io_allow {
            validate_relative_path("deterministic_scan.io_allow", &entry.path)?;
            if !seen_io.insert(entry.path.as_str()) {
                return Err(ToolError::new(format!(
                    "deterministic_scan.io_allow declares {:?} twice",
                    entry.path
                )));
            }
            match entry.max_sites {
                Some(0) => {
                    return Err(ToolError::new(format!(
                        "deterministic_scan.io_allow entry {:?} declares max_sites 0; an exception \
                         that may excuse nothing should be deleted instead",
                        entry.path
                    )));
                }
                Some(_) => {}
                None => {
                    return Err(ToolError::new(format!(
                        "deterministic_scan.io_allow entry {:?} declares no max_sites; every \
                         exception must state how many IO sites it excuses, otherwise it silently \
                         adopts the next IO call that appears there",
                        entry.path
                    )));
                }
            }
        }

        // An IO allowance only means something if some module claims to be
        // io_free in the first place. Otherwise the list is dead text that reads
        // like an enforced exception; refuse instead of printing an empty banner.
        if !scan.io_allow.is_empty() && self.io_free_modules().is_empty() {
            return Err(ToolError::new(
                "deterministic_scan.io_allow declares exceptions but no module sets io_free: true; \
                 an IO allowance over nothing is a rule that stopped being enforced",
            ));
        }

        Ok(())
    }
}

/// A `deterministic_scan.paths` entry: a directory under the crate, or the
/// single special value `"."` for the crate root's own files.
///
/// `"."` is allowed only here. Every other `deterministic_scan` field uses
/// [`validate_relative_path`], which rejects `"."` and `".."` — an allowance
/// that said `"."` would be an exception over the whole crate.
fn validate_scan_path(field: &str, path: &str) -> Result<(), ToolError> {
    if path == "." {
        return Ok(());
    }
    validate_relative_path(field, path)
}

/// A workspace-relative, forward-slash, `..`-free path. Used for the
/// `deterministic_scan` fields, which are read as literal paths (not globs).
fn validate_relative_path(field: &str, path: &str) -> Result<(), ToolError> {
    if path.is_empty() || path.trim() != path {
        return Err(ToolError::new(format!(
            "{field} contains an empty or padded path {path:?}"
        )));
    }
    if path.contains('\\') {
        return Err(ToolError::new(format!(
            "{field} entry {path:?} uses a backslash; paths must use forward slashes"
        )));
    }
    if path.starts_with('/')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(ToolError::new(format!(
            "{field} entry {path:?} must be workspace-relative without '..' or '.'"
        )));
    }
    Ok(())
}

fn validate_module_id(id: &str) -> Result<(), ToolError> {
    if id.is_empty()
        || !id
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
    {
        return Err(ToolError::new(format!(
            "module id {id:?} is not kebab-case [a-z0-9-]"
        )));
    }
    Ok(())
}

fn validate_pattern(module_id: &str, pattern: &str) -> Result<(), ToolError> {
    if pattern.is_empty() {
        return Err(ToolError::new(format!(
            "module {module_id:?} declares an empty path pattern"
        )));
    }
    if pattern.contains('\\') {
        return Err(ToolError::new(format!(
            "module {module_id:?} path pattern {pattern:?} uses a backslash; paths must use forward slashes"
        )));
    }
    if pattern.starts_with('/') || pattern.split('/').any(|part| part == ".." || part == ".") {
        return Err(ToolError::new(format!(
            "module {module_id:?} path pattern {pattern:?} must be workspace-relative without '..' or '.'"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = include_str!("../tests/fixtures/minimal-rules.json");

    fn minimal() -> RulesFile {
        validate_rules(MINIMAL).expect("minimal fixture rules must validate")
    }

    #[test]
    fn valid_rules_parse() {
        let rules = minimal();
        assert_eq!(rules.schema_version, "1.1");
        assert_eq!(rules.modules.len(), 2);
        assert!(rules.module("world-domain").is_some());
    }

    #[test]
    fn unknown_top_level_field_is_a_tool_error() {
        let raw = MINIMAL.replace("\"project\"", "\"project_typo\"");
        let error = validate_rules(&raw).expect_err("typo must be rejected");
        assert!(error.message().contains("unknown field"), "{error}");
    }

    #[test]
    fn missing_required_field_is_a_tool_error() {
        let raw = MINIMAL.replace("\"modules\":", "\"module_list\":");
        let error = validate_rules(&raw).expect_err("missing modules must be rejected");
        assert!(error.message().contains("modules") || error.message().contains("unknown field"));
    }

    #[test]
    fn unknown_rule_id_is_a_tool_error() {
        let raw = MINIMAL.replace(
            "\"cycles\": \"forbidden\",",
            "\"cycles\": \"forbidden\", \"teleportation\": \"forbidden\",",
        );
        let error = validate_rules(&raw).expect_err("unknown rule id must be rejected");
        assert!(error.message().contains("teleportation"), "{error}");
    }

    #[test]
    fn missing_rule_id_is_a_tool_error() {
        let raw = MINIMAL.replace("\"cross_crate_relative_imports\": \"forbidden\",", "");
        let error = validate_rules(&raw).expect_err("dropped rule id must be rejected");
        assert!(error.message().contains("cross_crate_relative_imports"));
    }

    #[test]
    fn dangling_module_reference_is_a_tool_error() {
        let raw = MINIMAL.replace(
            "\"allowed_dependencies\": [\"world-domain\"]",
            "\"allowed_dependencies\": [\"world-domian\"]",
        );
        let error = validate_rules(&raw).expect_err("typo'd module id must be rejected");
        assert!(error.message().contains("world-domian"), "{error}");
    }

    #[test]
    fn unsupported_schema_version_is_a_tool_error() {
        let raw = MINIMAL.replace("\"schema_version\": \"1.1\"", "\"schema_version\": \"9.9\"");
        let error = validate_rules(&raw).expect_err("unknown schema version must be rejected");
        assert!(error.message().contains("9.9"));
    }

    #[test]
    fn backslash_pattern_is_a_tool_error() {
        let raw = MINIMAL.replace(
            "\"crates/world-domain/**\"",
            "\"crates\\\\world-domain\\\\**\"",
        );
        let error = validate_rules(&raw).expect_err("backslash pattern must be rejected");
        assert!(error.message().contains("backslash"), "{error}");
    }

    #[test]
    fn glob_matches_expected_shapes() {
        assert!(path_matches(
            "crates/world-domain/**",
            "crates/world-domain"
        ));
        assert!(path_matches(
            "crates/world-domain/**",
            "crates/world-domain/src/lib.rs"
        ));
        assert!(path_matches(
            "crates/world-*/src/**",
            "crates/world-sim/src/lib.rs"
        ));
        assert!(!path_matches(
            "crates/world-domain/**",
            "crates/world-sim/src/lib.rs"
        ));
        assert!(path_matches("**", "anything/at/all"));
        assert!(path_matches(
            "tools/dev/**",
            "tools/dev/boundary-check/Cargo.toml"
        ));
        assert!(!path_matches(
            "tools/dev/*",
            "tools/dev/boundary-check/Cargo.toml"
        ));
        assert!(path_matches("tools/dev/*", "tools/dev/boundary-check"));
    }

    #[test]
    fn most_specific_module_wins() {
        let rules = minimal();
        assert_eq!(
            rules
                .module_for_path("crates/world-domain/src/lib.rs")
                .map(|m| m.id.as_str()),
            Some("world-domain")
        );
    }

    #[test]
    fn documentation_rationale_is_accepted_and_changes_nothing() {
        let raw = MINIMAL.replace(
            "\"allowed_dependencies\": [\"world-domain\"]",
            "\"allowed_dependencies\": [\"world-domain\"], \
             \"allowed_dependencies_rationale\": \"stores state, so it reads the domain\"",
        );
        let annotated =
            validate_rules(&raw).expect("a documented rationale must not break parsing");
        let plain = minimal();
        let with = annotated.module("world-store").expect("world-store");
        let without = plain.module("world-store").expect("world-store");
        assert_eq!(with.allowed_dependencies, without.allowed_dependencies);
        assert!(with.allowed_dependencies_rationale.is_some());
    }

    #[test]
    fn an_unknown_field_is_rejected_by_name_not_silently_ignored() {
        let raw = MINIMAL.replace(
            "\"allowed_dependencies\": [\"world-domain\"]",
            "\"allowed_dependencies\": [\"world-domain\"], \"forbidden_dependencie\": []",
        );
        let error = validate_rules(&raw).expect_err("renamed key must be rejected");
        let message = error.message();
        assert!(message.contains("unknown field"), "{message}");
        assert!(message.contains("forbidden_dependencie"), "{message}");
    }

    #[test]
    fn rationale_without_its_list_is_a_tool_error() {
        let raw = MINIMAL.replace(
            "\"allowed_dependencies\": [\"world-domain\"]",
            "\"allowed_dependencies\": [\"world-domain\"], \
             \"forbidden_dependencies_rationale\": \"explains a list that is gone\"",
        );
        let error = validate_rules(&raw).expect_err("orphan rationale must be rejected");
        assert!(
            error.message().contains("forbidden_dependencies_rationale"),
            "{error}"
        );
    }

    /// Append a `deterministic_scan` block to the minimal fixture.
    fn with_scan(block: &str) -> String {
        let trimmed = MINIMAL.trim_end();
        let body = trimmed
            .strip_suffix('}')
            .expect("the fixture ends with a closing brace");
        format!("{body},\n  \"deterministic_scan\": {block}\n}}\n")
    }

    #[test]
    fn deterministic_scan_is_optional_and_defaults_to_the_full_scope() {
        let rules = minimal();
        assert!(rules.deterministic_scan.is_none());
        assert_eq!(
            rules.deterministic_scan_paths(),
            vec![
                "src".to_string(),
                "tests".to_string(),
                "benches".to_string(),
                "examples".to_string(),
                ".".to_string(),
            ],
            "a rules file without the block still scans src, tests, benches, examples and \
             the crate root's own files"
        );
        assert!(rules.wall_clock_allow().is_empty());
        assert!(rules.wall_clock_allow_rationale().is_none());
    }

    #[test]
    fn deterministic_scan_block_parses_paths_allowances_and_reasons() {
        let raw = with_scan(
            "{\n    \"paths\": [\"src\", \"benches\"],\n    \"wall_clock_allow\": [\n      \
             {\"path\": \"crates/world-store/benches/snapshot_bench.rs\", \"reason\": \
             \"a benchmark measures wall clock by definition\", \"max_sites\": 2},\n      \
             {\"path\": \"crates/world-store/src\", \"reason\": \"retry backoff\", \
             \"max_sites\": 1}\n    ],\n    \
             \"wall_clock_allow_rationale\": \"exceptions are reviewed\"\n  }",
        );
        let rules = validate_rules(&raw).expect("a well-formed block must parse");
        assert_eq!(
            rules.deterministic_scan_paths(),
            vec!["src".to_string(), "benches".to_string()]
        );
        let allowances = rules.wall_clock_allow();
        assert_eq!(allowances.len(), 2);
        assert_eq!(
            allowances[0].path,
            "crates/world-store/benches/snapshot_bench.rs"
        );
        assert_eq!(allowances[0].max_sites, Some(2));
        assert_eq!(
            allowances[0].reason.as_deref(),
            Some("a benchmark measures wall clock by definition")
        );
        assert_eq!(allowances[1].path, "crates/world-store/src");
        assert_eq!(
            allowances[1].max_sites,
            Some(1),
            "every allowance declares the number of sites it excuses"
        );
        assert_eq!(
            rules.wall_clock_allow_rationale(),
            Some("exceptions are reviewed")
        );
    }

    #[test]
    fn an_allowance_without_a_reason_parses_but_is_never_forgiven() {
        // A missing reason is the checker's job to refuse as a violation (exit
        // 1), not a parse error: the rules file stays readable and the reviewer
        // gets a located violation instead of a bare tool error. (The bound is
        // declared, because a missing bound *is* a parse error — see
        // `an_allowance_without_a_bound_is_a_tool_error`.)
        let raw = with_scan(
            "{\n    \"wall_clock_allow\": [\n      {\"path\": \
             \"crates/world-store/benches/snapshot_bench.rs\", \"max_sites\": 2}\n    ]\n  }",
        );
        let rules = validate_rules(&raw).expect("missing reason is a violation, not exit 2");
        assert_eq!(rules.wall_clock_allow()[0].reason, None);
    }

    #[test]
    fn an_allowance_without_a_bound_is_a_tool_error() {
        // An unbounded exception silently adopts the next clock that appears in
        // the file, which is exactly the failure mode this scan exists to stop.
        let raw = with_scan(
            "{\n    \"wall_clock_allow\": [\n      {\"path\": \
             \"crates/world-store/benches/snapshot_bench.rs\", \"reason\": \"because\"}\n    ]\n  }",
        );
        let error = validate_rules(&raw).expect_err("a missing max_sites must be refused");
        assert!(error.message().contains("max_sites"), "{error}");
        assert!(
            error.message().contains("snapshot_bench.rs"),
            "the error must name the entry that lacks the bound: {error}"
        );
    }

    #[test]
    fn an_unknown_key_inside_deterministic_scan_is_a_tool_error() {
        let raw = with_scan("{\n    \"wall_clock_allowd\": []\n  }");
        let error = validate_rules(&raw).expect_err("a typo in the block must be refused");
        assert!(error.message().contains("unknown field"), "{error}");
        assert!(error.message().contains("wall_clock_allowd"), "{error}");
    }

    #[test]
    fn an_unknown_key_inside_an_allowance_is_a_tool_error() {
        let raw = with_scan(
            "{\n    \"wall_clock_allow\": [\n      {\"path\": \"crates/world-store/benches\", \
             \"justification\": \"not the field name\"}\n    ]\n  }",
        );
        let error = validate_rules(&raw).expect_err("a typo in an allowance must be refused");
        assert!(error.message().contains("unknown field"), "{error}");
        assert!(error.message().contains("justification"), "{error}");
    }

    #[test]
    fn allowance_paths_must_be_relative_repo_paths() {
        // '.' is deliberately in this list: a "." allowance would excuse the
        // whole crate. It is legal only as a `paths` entry.
        for path in [
            "/crates/world-store/benches",
            "crates\\\\world-store\\\\benches",
            "crates/../etc/passwd",
            "crates/./world-store",
            ".",
            "",
        ] {
            let raw = with_scan(&format!(
                "{{\n    \"wall_clock_allow\": [\n      {{\"path\": {path:?}, \"reason\": \
                 \"because\", \"max_sites\": 1}}\n    ]\n  }}"
            ));
            let error = validate_rules(&raw)
                .expect_err(&format!("allowance path {path:?} must be refused"));
            assert!(
                error.message().contains("wall_clock_allow"),
                "error should name the field for {path:?}: {error}"
            );
        }
    }

    #[test]
    fn scan_paths_must_be_relative_single_segments() {
        let raw = with_scan("{\n    \"paths\": [\"src\", \"../outside\"]\n  }");
        let error = validate_rules(&raw).expect_err("a path escape must be refused");
        assert!(error.message().contains("paths"), "{error}");
    }

    #[test]
    fn the_crate_root_is_a_legal_scan_path_entry() {
        // "." names the crate root's own files (build.rs and friends), scanned
        // non-recursively; it is accepted in `paths` and nowhere else.
        let raw = with_scan("{\n    \"paths\": [\"src\", \".\"]\n  }");
        let rules = validate_rules(&raw).expect("\".\" must be a legal scan path entry");
        assert_eq!(
            rules.deterministic_scan_paths(),
            vec!["src".to_string(), ".".to_string()]
        );
    }

    #[test]
    fn a_duplicate_allowance_path_is_a_tool_error() {
        let raw = with_scan(
            "{\n    \"wall_clock_allow\": [\n      {\"path\": \"crates/world-store/benches\", \
             \"reason\": \"first\", \"max_sites\": 1},\n      {\"path\": \
             \"crates/world-store/benches\", \"reason\": \"second\", \"max_sites\": 1}\n    ]\n  }",
        );
        let error = validate_rules(&raw).expect_err("two exceptions for one path must be refused");
        assert!(error.message().contains("twice"), "{error}");
    }

    #[test]
    fn max_sites_zero_is_refused_because_it_can_only_be_stale() {
        let raw = with_scan(
            "{\n    \"wall_clock_allow\": [\n      {\"path\": \"crates/world-store/benches\", \
             \"reason\": \"because\", \"max_sites\": 0}\n    ]\n  }",
        );
        let error = validate_rules(&raw).expect_err("max_sites 0 excuses nothing");
        assert!(error.message().contains("max_sites"), "{error}");
    }

    #[test]
    fn a_rationale_without_allowances_is_a_tool_error() {
        let raw = with_scan(
            "{\n    \"wall_clock_allow_rationale\": \"explains a list that is gone\"\n  }",
        );
        let error = validate_rules(&raw).expect_err("orphan rationale must be refused");
        assert!(
            error.message().contains("wall_clock_allow_rationale"),
            "{error}"
        );
    }
}
