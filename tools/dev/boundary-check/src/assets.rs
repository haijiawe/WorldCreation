//! Content data package checks for `assets/content`.
//!
//! docs/02-directory-rules.md §8.1 makes `assets/content/manifest.json` the only
//! load entry point for content data (directory scanning is forbidden) and
//! requires a `dataset_version` plus a manifest whose hashes match the files on
//! disk; docs/03-implementation-plan.md §7.3 repeats the `dataset_version` rule.
//! Line 205 of docs/02 states the acceptance criterion this module implements:
//! *"the asset verification script is an extension of `just check-boundaries`;
//! a missing `dataset_version` or a manifest hash that disagrees with the file
//! must fail"*.
//!
//! Nothing here decides an exit code. Findings are ordinary [`Violation`]s
//! (exit 1). Conditions that make a decision impossible — the assets root is
//! not a directory, a listed file cannot be read — are [`ToolError`]s (exit 2),
//! so the checker never reports success for a package it did not verify.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::checks::{CheckReport, Violation};
use crate::error::ToolError;

/// Manifest-level findings: missing/unparsable manifest, missing
/// `dataset_version`, broken `files[]` records, unlisted or missing files.
pub const RULE_MANIFEST: &str = "assets-manifest";
/// A recorded digest (per-file `bytes`/`sha256`, `content_hash`, `total_bytes`)
/// that disagrees with the data it describes.
pub const RULE_HASH: &str = "assets-hash";
/// A data file that is not valid JSON.
pub const RULE_JSON: &str = "assets-json";
/// A data file whose top-level `dataset_version` is absent or differs from the
/// manifest.
pub const RULE_DATASET_VERSION: &str = "assets-dataset-version";
/// A floating point number under `templates/` or `rules/`.
pub const RULE_FLOAT: &str = "assets-float";

/// Default assets root, relative to the workspace root.
pub const DEFAULT_ASSETS_ROOT: &str = "assets/content";

const MAX_DEPTH: usize = 16;
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Directories whose data must hold integers only: docs/05-domain-runtime-contracts
/// requires floats to be quantized before they reach authoritative state, and
/// assets/content/README.md §6 makes `templates/**` and `rules/**` integer-only.
const INTEGER_ONLY_PREFIXES: [&str; 2] = ["templates/", "rules/"];

/// Facts about the package that was actually inspected.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AssetStats {
    /// `dataset_version` from the manifest; `0` when the manifest could not be
    /// read far enough to learn it.
    pub dataset_version: u64,
    pub listed_files: usize,
    pub json_files: usize,
    /// Sum of the byte lengths read from disk (not the manifest's claim).
    pub bytes: u64,
}

/// Check the content package rooted at `<workspace-root>/assets/content`, or at
/// `assets_root` when given (relative paths resolve against the workspace root,
/// like `--rules`).
pub fn check(
    root: &Path,
    assets_root: Option<&Path>,
    report: &mut CheckReport,
) -> Result<AssetStats, ToolError> {
    let dir = resolve_root(root, assets_root);
    let label = label_for(root, &dir);
    if !dir.is_dir() {
        return Err(ToolError::new(format!(
            "assets root {label} is not a directory; create the content package or pass --assets-root <dir>"
        )));
    }

    let before = report.violations.len();
    let stats = inspect(&dir, &label, report)?;
    let found = report.violations.len() - before;
    report.notes.push(format!(
        "assets check: {label} dataset_version={} listed_files={} json_files={} bytes_verified={} violations={found}",
        if stats.dataset_version == 0 {
            "unverified".to_string()
        } else {
            stats.dataset_version.to_string()
        },
        stats.listed_files,
        stats.json_files,
        stats.bytes
    ));
    report.notes.push(format!(
        "assets check verifies the manifest shape, per-file bytes/sha256, files[] completeness against {label}, \
         equality of every data file's dataset_version with the manifest, and the templates/ + rules/ no-float rule; \
         it does NOT run JSON Schema validation against schema/dataset.schema.json"
    ));
    Ok(stats)
}

fn resolve_root(root: &Path, assets_root: Option<&Path>) -> PathBuf {
    match assets_root {
        Some(path) if path.is_absolute() => path.to_path_buf(),
        Some(path) => root.join(path),
        None => root.join(DEFAULT_ASSETS_ROOT),
    }
}

/// Workspace-relative label when the package lives inside the workspace
/// (`assets/content`), absolute otherwise (a `--assets-root` in a temp dir).
fn label_for(root: &Path, dir: &Path) -> String {
    let text = match dir.strip_prefix(root) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
        Ok(_) => ".".to_string(),
        Err(_) => dir.display().to_string(),
    };
    text.replace('\\', "/")
}

fn inspect(dir: &Path, label: &str, report: &mut CheckReport) -> Result<AssetStats, ToolError> {
    let manifest_location = format!("{label}/manifest.json");
    let manifest_bytes = match std::fs::read(dir.join("manifest.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            push(
                report,
                &manifest_location,
                0,
                RULE_MANIFEST,
                "content package has no manifest.json; docs/02 §8.1 makes it the only load entry \
                 point (directory scanning is forbidden), so no asset can be verified",
            );
            return Ok(AssetStats::default());
        }
        Err(error) => {
            return Err(ToolError::new(format!(
                "could not read {manifest_location}: {error}"
            )));
        }
    };

    let manifest: Value = match serde_json::from_slice(&manifest_bytes) {
        Ok(value) => value,
        Err(error) => {
            push(
                report,
                &manifest_location,
                error.line(),
                RULE_MANIFEST,
                &format!(
                    "manifest.json is not valid JSON at column {} ({error}); an unreadable manifest \
                     cannot be verified",
                    error.column()
                ),
            );
            return Ok(AssetStats::default());
        }
    };
    if !manifest.is_object() {
        push(
            report,
            &manifest_location,
            0,
            RULE_MANIFEST,
            &format!(
                "manifest.json must be a JSON object with dataset_version and files, found a {}",
                kind_of(&manifest)
            ),
        );
        return Ok(AssetStats::default());
    }

    let Some(dataset_version) = manifest_dataset_version(&manifest, &manifest_location, report)
    else {
        return Ok(AssetStats::default());
    };
    let Some(entries) = manifest_entries(&manifest, &manifest_location, report) else {
        return Ok(AssetStats {
            dataset_version,
            ..AssetStats::default()
        });
    };

    let disk_files = list_files(dir)?;
    let disk_json: BTreeSet<String> = disk_files
        .iter()
        .filter(|rel| rel.ends_with(".json") && rel.as_str() != "manifest.json")
        .cloned()
        .collect();

    let mut stats = AssetStats {
        dataset_version,
        listed_files: entries.len(),
        ..AssetStats::default()
    };
    let mut contents: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    for (path, entry) in &entries {
        let location = format!("{label}/{path}");
        let absolute = dir.join(path);
        match std::fs::metadata(&absolute) {
            Ok(metadata) if metadata.is_dir() => {
                push(
                    report,
                    &location,
                    0,
                    RULE_MANIFEST,
                    "manifest.files[] entry points at a directory, not a data file",
                );
                continue;
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                push(
                    report,
                    &location,
                    0,
                    RULE_MANIFEST,
                    &format!(
                        "manifest.files[] lists {path} but no such file exists; docs/02 §8.1 requires \
                         the manifest hashes to match the files on disk"
                    ),
                );
                continue;
            }
            Err(error) => {
                return Err(ToolError::new(format!(
                    "could not inspect {location}: {error}"
                )));
            }
        }
        let bytes = std::fs::read(&absolute)
            .map_err(|error| ToolError::new(format!("could not read {location}: {error}")))?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(ToolError::new(format!(
                "{location} is {} bytes, above the {MAX_FILE_BYTES}-byte ceiling for content data",
                bytes.len()
            )));
        }

        let actual_sha256 = sha256_hex(&bytes);
        let mut mismatches = Vec::new();
        if bytes.len() as u64 != entry.bytes {
            mismatches.push(format!("bytes {} != {}", entry.bytes, bytes.len()));
        }
        if !actual_sha256.eq_ignore_ascii_case(&entry.sha256) {
            mismatches.push(format!("sha256 {} != {actual_sha256}", entry.sha256));
        }
        if !mismatches.is_empty() {
            push(
                report,
                &location,
                0,
                RULE_HASH,
                &format!(
                    "manifest.files[] does not describe the file on disk ({}); docs/02 §8.1: a \
                     manifest hash that disagrees with the file must fail the check",
                    mismatches.join(", ")
                ),
            );
        }

        stats.bytes += bytes.len() as u64;
        contents.insert(path.clone(), bytes);
    }

    for path in &disk_json {
        if !entries.contains_key(path) {
            push(
                report,
                &format!("{label}/{path}"),
                0,
                RULE_MANIFEST,
                "data file exists on disk but manifest.files[] does not list it; every .json data \
                 file must be listed (manifest.json itself and *.md files are exempt)",
            );
        }
    }

    verify_manifest_digest(&manifest, &entries, &manifest_location, report);

    for (path, bytes) in &contents {
        if !path.ends_with(".json") {
            continue;
        }
        let location = format!("{label}/{path}");
        match serde_json::from_slice::<Value>(bytes) {
            Ok(value) => {
                stats.json_files += 1;
                check_dataset_version(&value, dataset_version, path, &location, report);
                check_no_floats(&value, path, &location, report);
            }
            Err(error) => push(
                report,
                &location,
                error.line(),
                RULE_JSON,
                &format!(
                    "data file is not valid JSON at column {} ({error}); every file listed in the \
                     package must parse",
                    error.column()
                ),
            ),
        }
    }

    Ok(stats)
}

/// `dataset_version` is required by docs/02 §8.1 and must be an integer >= 1.
/// The field is never `schema_version` (docs/02 says so explicitly).
fn manifest_dataset_version(
    manifest: &Value,
    location: &str,
    report: &mut CheckReport,
) -> Option<u64> {
    let Some(value) = manifest.get("dataset_version") else {
        push(
            report,
            location,
            0,
            RULE_MANIFEST,
            "manifest.json is missing the required top-level dataset_version (an integer >= 1); \
             docs/02 §8.1 names the field dataset_version, never schema_version",
        );
        return None;
    };
    match dataset_version_of(value) {
        Some(version) => Some(version),
        None => {
            push(
                report,
                location,
                0,
                RULE_MANIFEST,
                &format!("manifest dataset_version must be an integer >= 1, found {value}"),
            );
            None
        }
    }
}

/// A manifest `files[]` entry that passed shape checks.
#[derive(Debug, Clone)]
struct Entry {
    sha256: String,
    bytes: u64,
}

fn manifest_entries(
    manifest: &Value,
    location: &str,
    report: &mut CheckReport,
) -> Option<BTreeMap<String, Entry>> {
    let Some(files) = manifest.get("files") else {
        push(
            report,
            location,
            0,
            RULE_MANIFEST,
            "manifest.json is missing the required files array; the manifest is the only listing \
             of the package, so an empty listing cannot be verified",
        );
        return None;
    };
    let Value::Array(items) = files else {
        push(
            report,
            location,
            0,
            RULE_MANIFEST,
            &format!(
                "manifest files must be a JSON array, found a {}",
                kind_of(files)
            ),
        );
        return None;
    };
    if items.is_empty() {
        push(
            report,
            location,
            0,
            RULE_MANIFEST,
            "manifest files is empty; a package with no data file cannot be verified",
        );
        return None;
    }

    let mut entries = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        let Some(object) = item.as_object() else {
            push(
                report,
                location,
                0,
                RULE_MANIFEST,
                &format!(
                    "files[{index}] must be an object with path, sha256 and bytes, found a {}",
                    kind_of(item)
                ),
            );
            continue;
        };
        let path = match object.get("path") {
            Some(Value::String(path)) if valid_entry_path(path) => path.clone(),
            Some(Value::String(path)) => {
                push(
                    report,
                    location,
                    0,
                    RULE_MANIFEST,
                    &format!(
                        "files[{index}].path {path:?} must be a package-relative path with forward \
                         slashes, without a leading slash or `..` segment"
                    ),
                );
                continue;
            }
            _ => {
                push(
                    report,
                    location,
                    0,
                    RULE_MANIFEST,
                    &format!("files[{index}].path must be a non-empty string"),
                );
                continue;
            }
        };
        let sha256 = match object.get("sha256") {
            Some(Value::String(digest)) if is_sha256_hex(digest) => digest.to_ascii_lowercase(),
            Some(Value::String(digest)) => {
                push(
                    report,
                    location,
                    0,
                    RULE_MANIFEST,
                    &format!(
                        "files[{index}].sha256 {digest:?} must be 64 hexadecimal characters (sha256)"
                    ),
                );
                continue;
            }
            _ => {
                push(
                    report,
                    location,
                    0,
                    RULE_MANIFEST,
                    &format!("files[{index}].sha256 must be a hexadecimal string"),
                );
                continue;
            }
        };
        let Some(bytes) = object.get("bytes").and_then(Value::as_u64) else {
            push(
                report,
                location,
                0,
                RULE_MANIFEST,
                &format!("files[{index}].bytes must be a non-negative integer"),
            );
            continue;
        };
        if entries
            .insert(path.clone(), Entry { sha256, bytes })
            .is_some()
        {
            push(
                report,
                location,
                0,
                RULE_MANIFEST,
                &format!(
                    "files[{index}] duplicates the path {path:?}; each file may be listed once"
                ),
            );
        }
    }

    Some(entries)
}

fn valid_entry_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path
            .split('/')
            .any(|segment| segment == ".." || segment.is_empty())
        && !path.contains(':')
}

fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Check the manifest's own aggregate digest against its own listing. This is
/// what catches a manifest edited by hand: `content_hash` is the digest over
/// `<path>\t<sha256>\t<bytes>\n` lines sorted by path, and `total_bytes` is the
/// sum of `files[].bytes`.
fn verify_manifest_digest(
    manifest: &Value,
    entries: &BTreeMap<String, Entry>,
    location: &str,
    report: &mut CheckReport,
) {
    let declared_total = manifest.get("total_bytes").and_then(Value::as_u64);
    let listed_total: u64 = entries.values().map(|entry| entry.bytes).sum();
    if let Some(declared) = declared_total
        && declared != listed_total
    {
        push(
            report,
            location,
            0,
            RULE_HASH,
            &format!(
                "manifest total_bytes {declared} does not equal the sum of files[].bytes \
                 ({listed_total})"
            ),
        );
    }

    match manifest.get("content_hash") {
        None => report.notes.push(
            "assets check: manifest.json has no content_hash, so the package-level digest was NOT \
             verified (docs/02 §8.1 requires content_hash)"
                .to_string(),
        ),
        Some(Value::String(declared)) => {
            let computed = content_hash(entries);
            if !computed.eq_ignore_ascii_case(declared) {
                push(
                    report,
                    location,
                    0,
                    RULE_HASH,
                    &format!(
                        "manifest content_hash {declared} does not match the digest of its own \
                         files[] listing ({computed}); the manifest was edited without \
                         re-recording its digest"
                    ),
                );
            }
        }
        Some(other) => push(
            report,
            location,
            0,
            RULE_HASH,
            &format!(
                "manifest content_hash must be a hexadecimal string, found a {}",
                kind_of(other)
            ),
        ),
    }
}

fn content_hash(entries: &BTreeMap<String, Entry>) -> String {
    let mut listing = String::new();
    for (path, entry) in entries {
        let _ = writeln!(
            listing,
            "{path}\t{}\t{}",
            entry.sha256.to_ascii_lowercase(),
            entry.bytes
        );
    }
    sha256_hex(listing.as_bytes())
}

fn check_dataset_version(
    value: &Value,
    expected: u64,
    path: &str,
    location: &str,
    report: &mut CheckReport,
) {
    let Some(object) = value.as_object() else {
        push(
            report,
            location,
            0,
            RULE_DATASET_VERSION,
            &format!(
                "{path} must be a JSON object carrying dataset_version {expected} at the top level, \
                 found a {}",
                kind_of(value)
            ),
        );
        return;
    };

    let mut declared = false;
    for key in ["dataset_version", "x-dataset-version"] {
        let Some(raw) = object.get(key) else {
            continue;
        };
        declared = true;
        match dataset_version_of(raw) {
            Some(version) if version == expected => {}
            Some(version) => push(
                report,
                location,
                0,
                RULE_DATASET_VERSION,
                &format!(
                    "{path} declares {key} {version}, but manifest dataset_version is {expected}; \
                     every data file must carry the manifest version"
                ),
            ),
            None => push(
                report,
                location,
                0,
                RULE_DATASET_VERSION,
                &format!(
                    "{path} {key} must be an integer >= 1, found {raw} (dataset_version is the \
                     required field; x-dataset-version is accepted only as its alias)"
                ),
            ),
        }
    }
    if !declared {
        push(
            report,
            location,
            0,
            RULE_DATASET_VERSION,
            &format!(
                "{path} has no top-level dataset_version (nor the x-dataset-version alias); \
                 docs/02 §8.1 requires every asset to declare the manifest dataset_version {expected}"
            ),
        );
    }
}

fn check_no_floats(value: &Value, path: &str, location: &str, report: &mut CheckReport) {
    if !INTEGER_ONLY_PREFIXES
        .iter()
        .any(|prefix| path.starts_with(prefix))
    {
        return;
    }
    let mut floats = Vec::new();
    collect_floats(value, "$", &mut floats);
    for (json_path, text) in floats {
        push(
            report,
            location,
            0,
            RULE_FLOAT,
            &format!(
                "float {text} at {json_path}: templates/ and rules/ data must be integers only \
                 (docs/05: floats must be quantized before they reach authoritative state; \
                 assets/content/README.md §6 bans them here)"
            ),
        );
    }
}

fn collect_floats(value: &Value, at: &str, out: &mut Vec<(String, String)>) {
    match value {
        Value::Number(number) if number.is_f64() => out.push((at.to_string(), number.to_string())),
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                collect_floats(item, &format!("{at}[{index}]"), out);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                collect_floats(item, &format!("{at}.{key}"), out);
            }
        }
        _ => {}
    }
}

fn dataset_version_of(value: &Value) -> Option<u64> {
    let version = value.as_u64()?;
    (version >= 1).then_some(version)
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn push(report: &mut CheckReport, location: &str, line: usize, rule: &'static str, message: &str) {
    report.violations.push(Violation {
        location: location.to_string(),
        line,
        rule,
        message: message.to_string(),
    });
}

/// Every file in the package, package-relative and forward-slashed, sorted.
fn list_files(dir: &Path) -> Result<Vec<String>, ToolError> {
    let mut files = Vec::new();
    walk(dir, "", 0, &mut files)?;
    files.sort();
    Ok(files)
}

fn walk(dir: &Path, rel: &str, depth: usize, files: &mut Vec<String>) -> Result<(), ToolError> {
    if depth > MAX_DEPTH {
        return Err(ToolError::new(format!(
            "content package is nested deeper than {MAX_DEPTH} levels at {}",
            if rel.is_empty() {
                dir.display().to_string()
            } else {
                rel.to_string()
            }
        )));
    }
    let listing = std::fs::read_dir(if rel.is_empty() {
        dir.to_path_buf()
    } else {
        dir.join(rel)
    })
    .map_err(|error| {
        ToolError::new(format!(
            "could not read directory {}: {error}",
            if rel.is_empty() {
                dir.display().to_string()
            } else {
                rel.to_string()
            }
        ))
    })?;

    for entry in listing {
        let entry = entry.map_err(|error| {
            ToolError::new(format!(
                "could not read a directory entry of {}: {error}",
                dir.display()
            ))
        })?;
        let name = entry.file_name().to_string_lossy().to_string();
        let child_rel = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let metadata = entry
            .metadata()
            .map_err(|error| ToolError::new(format!("could not inspect {child_rel}: {error}")))?;
        if metadata.is_dir() {
            walk(dir, &child_rel, depth + 1, files)?;
        } else if metadata.is_file() {
            files.push(child_rel);
        }
    }
    Ok(())
}

/// Hex-encoded sha256 of `bytes`, lower case.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in &digest[..] {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "boundary-check-assets-{}-{tag}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            TempDir { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    const TEMPLATE: &str = "{\n  \"dataset_version\": 1,\n  \"archetypes\": []\n}\n";
    const NAMING_RULES: &str = "{\n  \"dataset_version\": 1,\n  \"channels\": []\n}\n";
    const SCHEMA: &str = "{\n  \"x-dataset-version\": 1,\n  \"title\": \"fixture\"\n}\n";

    fn default_files() -> Vec<(&'static str, &'static str)> {
        vec![
            ("rules/naming.json", NAMING_RULES),
            ("schema/dataset.schema.json", SCHEMA),
            ("templates/world.json", TEMPLATE),
        ]
    }

    fn write(root: &Path, rel: &str, contents: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(path, contents).expect("write fixture file");
    }

    /// The manifest a correct packager would write for `files`.
    fn manifest_value(files: &[(&str, &str)], version: u64) -> Value {
        let mut sorted: Vec<&(&str, &str)> = files.iter().collect();
        sorted.sort_by(|left, right| left.0.cmp(right.0));
        let mut listing = String::new();
        let mut total = 0u64;
        let mut records = Vec::new();
        for (rel, contents) in sorted {
            let digest = sha256_hex(contents.as_bytes());
            listing.push_str(&format!("{rel}\t{digest}\t{}\n", contents.len()));
            total += contents.len() as u64;
            records.push(json!({
                "path": rel,
                "sha256": digest,
                "bytes": contents.len(),
            }));
        }
        json!({
            "dataset_version": version,
            "content_hash": sha256_hex(listing.as_bytes()),
            "total_bytes": total,
            "files": records,
        })
    }

    /// Build `<root>/assets/content` with a README.md and a matching manifest.
    fn build_package(root: &Path, files: &[(&str, &str)]) -> PathBuf {
        build_package_with(root, files, &manifest_value(files, 1))
    }

    fn build_package_with(root: &Path, files: &[(&str, &str)], manifest: &Value) -> PathBuf {
        let dir = root.join("assets").join("content");
        for (rel, contents) in files {
            write(&dir, rel, contents);
        }
        write(&dir, "README.md", "# fixture content package\n");
        if let Some(parent) = dir.join("manifest.json").parent() {
            std::fs::create_dir_all(parent).expect("create package dir");
        }
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_string_pretty(manifest).expect("serialize manifest"),
        )
        .expect("write manifest");
        dir
    }

    fn run_check(root: &Path) -> (CheckReport, Result<AssetStats, ToolError>) {
        let mut report = CheckReport::default();
        let result = check(root, None, &mut report);
        (report, result)
    }

    fn report_lines(report: &CheckReport) -> Vec<String> {
        report
            .violations
            .iter()
            .map(|violation| violation.render())
            .collect()
    }

    fn assert_rule(report: &CheckReport, rule: &str, needle: &str) {
        let matched = report
            .violations
            .iter()
            .any(|violation| violation.rule == rule && violation.message.contains(needle));
        assert!(
            matched,
            "expected a {rule} violation mentioning {needle:?}; got {:#?}",
            report_lines(report)
        );
    }

    fn assert_ran(result: &Result<AssetStats, ToolError>) {
        assert!(
            result.is_ok(),
            "unexpected tool error: {}",
            result
                .as_ref()
                .err()
                .map(|error| error.message())
                .unwrap_or("")
        );
    }

    fn assert_clean(report: &CheckReport) {
        assert_eq!(report_lines(report), Vec::<String>::new());
    }

    #[test]
    fn clean_package_passes() {
        let root = TempDir::new("clean");
        build_package(&root.path, &default_files());
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_clean(&report);
        let stats = result.expect("clean package");
        assert_eq!(stats.dataset_version, 1);
        assert_eq!(stats.listed_files, 3);
        assert_eq!(stats.json_files, 3);
        // manifest.json and README.md exist on disk but are not listed.
        assert_eq!(
            stats.bytes,
            (TEMPLATE.len() + NAMING_RULES.len() + SCHEMA.len()) as u64
        );
    }

    #[test]
    fn one_tampered_byte_fails_the_hash() {
        let root = TempDir::new("tamper");
        let dir = build_package(&root.path, &default_files());
        write(
            &dir,
            "templates/world.json",
            "{\n  \"dataset_version\": 1,\n  \"archetypes\": [ ]\n}\n",
        );
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_HASH, "sha256");
        assert_rule(&report, RULE_HASH, "bytes");
    }

    #[test]
    fn manifest_bytes_disagreeing_fails_the_hash() {
        let root = TempDir::new("bytes");
        let files = default_files();
        let mut manifest = manifest_value(&files, 1);
        let wrong = manifest["files"][0]["bytes"].as_u64().unwrap() + 1;
        manifest["files"][0]["bytes"] = json!(wrong);
        build_package_with(&root.path, &files, &manifest);
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_HASH, "bytes ");
    }

    #[test]
    fn unlisted_data_file_is_a_violation() {
        let root = TempDir::new("unlisted");
        let dir = build_package(&root.path, &default_files());
        write(&dir, "names/extra.json", "{\n  \"dataset_version\": 1\n}\n");
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_MANIFEST, "does not list it");
        assert!(
            report
                .violations
                .iter()
                .any(|violation| violation.location == "assets/content/names/extra.json"),
            "the unlisted file must name the file itself; got {:#?}",
            report_lines(&report)
        );
    }

    #[test]
    fn missing_listed_file_is_a_violation() {
        let root = TempDir::new("missing");
        let dir = build_package(&root.path, &default_files());
        std::fs::remove_file(dir.join("templates/world.json")).expect("remove fixture file");
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_MANIFEST, "no such file exists");
    }

    #[test]
    fn dataset_version_disagreement_is_a_violation() {
        let root = TempDir::new("version");
        let files = vec![
            ("rules/naming.json", NAMING_RULES),
            (
                "templates/world.json",
                "{\n  \"dataset_version\": 2,\n  \"archetypes\": []\n}\n",
            ),
        ];
        build_package(&root.path, &files);
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_DATASET_VERSION, "declares dataset_version 2");
        assert_rule(
            &report,
            RULE_DATASET_VERSION,
            "manifest dataset_version is 1",
        );
    }

    #[test]
    fn float_in_templates_is_a_violation() {
        let root = TempDir::new("float");
        let files = vec![
            ("rules/naming.json", NAMING_RULES),
            (
                "templates/world.json",
                "{\n  \"dataset_version\": 1,\n  \"archetypes\": [{\"weight\": 1.5}]\n}\n",
            ),
        ];
        build_package(&root.path, &files);
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_FLOAT, "$.archetypes[0].weight");
        assert_rule(&report, RULE_FLOAT, "1.5");
    }

    #[test]
    fn float_outside_templates_and_rules_is_allowed() {
        let root = TempDir::new("float-ok");
        let files = vec![
            (
                "names/syllables.json",
                "{\n  \"dataset_version\": 1,\n  \"weight\": 1.5\n}\n",
            ),
            ("templates/world.json", TEMPLATE),
        ];
        build_package(&root.path, &files);
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_eq!(report.violations.len(), 0);
    }

    #[test]
    fn manifest_without_dataset_version_is_a_violation() {
        let root = TempDir::new("no-version");
        let files = default_files();
        let mut manifest = manifest_value(&files, 1);
        manifest.as_object_mut().unwrap().remove("dataset_version");
        build_package_with(&root.path, &files, &manifest);
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_MANIFEST, "dataset_version");
        assert_rule(&report, RULE_MANIFEST, "schema_version");
    }

    #[test]
    fn manifest_dataset_version_must_be_a_positive_integer() {
        let root = TempDir::new("bad-version");
        let files = default_files();
        let mut manifest = manifest_value(&files, 1);
        manifest["dataset_version"] = json!("1");
        build_package_with(&root.path, &files, &manifest);
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_MANIFEST, "integer >= 1");
    }

    #[test]
    fn missing_assets_root_is_a_tool_error() {
        let root = TempDir::new("no-root");
        let mut report = CheckReport::default();
        let error = check(&root.path, None, &mut report).unwrap_err();
        assert!(error.message().contains("not a directory"), "{error}");
        assert!(error.message().contains("assets/content"), "{error}");
    }

    #[test]
    fn explicit_assets_root_is_honoured() {
        let root = TempDir::new("explicit");
        let package = TempDir::new("explicit-pkg");
        build_package(&package.path, &default_files());
        let mut report = CheckReport::default();
        let result = check(
            &root.path,
            Some(&package.path.join("assets/content")),
            &mut report,
        );
        assert_ran(&result);
        assert_clean(&report);
    }

    #[test]
    fn unparsable_data_json_is_a_violation() {
        let root = TempDir::new("bad-json");
        let files = vec![
            ("rules/naming.json", NAMING_RULES),
            ("templates/world.json", "{\n  \"dataset_version\": 1,\n"),
        ];
        build_package(&root.path, &files);
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_JSON, "not valid JSON");
    }

    #[test]
    fn content_hash_disagreement_is_a_violation() {
        let root = TempDir::new("content-hash");
        let files = default_files();
        let mut manifest = manifest_value(&files, 1);
        manifest["content_hash"] = json!("0".repeat(64));
        build_package_with(&root.path, &files, &manifest);
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_HASH, "content_hash");
    }

    #[test]
    fn missing_manifest_is_a_violation() {
        let root = TempDir::new("no-manifest");
        let dir = root.path.join("assets").join("content");
        std::fs::create_dir_all(&dir).expect("create package dir");
        write(&dir, "templates/world.json", TEMPLATE);
        let (report, result) = run_check(&root.path);
        assert_ran(&result);
        assert_rule(&report, RULE_MANIFEST, "no manifest.json");
    }

    #[test]
    fn sha256_hex_matches_the_known_digest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
