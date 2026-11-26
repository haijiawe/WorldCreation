//! File walking and line scanning used by the content-level checks.
//!
//! Everything here is deliberately dumb and explicit: no globbing library, no
//! SQL parser, no Rust parser. The checker must be able to explain every
//! finding, and it must fail closed when a file cannot be read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::error::ToolError;

/// Extensions treated as source text.
pub const CODE_EXTENSIONS: &[&str] = &["rs", "ts", "tsx", "js", "jsx", "py", "sql"];

const SKIP_DIRS: &[&str] = &[
    "target",
    "node_modules",
    ".git",
    "dist",
    "coverage",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    ".turbo",
    ".cache",
    ".scratch",
    "playwright-report",
    "test-results",
];

const MAX_DEPTH: usize = 24;
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// A deterministic-code red line the JSON schema cannot express.
///
/// Each entry is a plain substring the checker looks for in world source. The
/// `why` is printed in the violation message so a reader understands the rule
/// without opening documentation.
pub struct RedLine {
    pub needle: &'static str,
    pub rule: &'static str,
    pub why: &'static str,
}

/// Rule id for reading a host clock: wall clock, monotonic clock or a
/// third-party clock crate. Fatal everywhere in world code.
pub const CLOCK_RULE: &str = "nondeterministic-clock";
/// Rule id for sleeping / waiting on host time. Fatal in world src and on the
/// tick path; a declared, justified allowance may excuse a named path.
pub const SLEEP_RULE: &str = "deterministic-sleep";
/// Rule id for detached or blocking async work.
pub const ASYNC_RULE: &str = "deterministic-async";
/// Rule id for thread-local or otherwise global entropy.
pub const RNG_RULE: &str = "deterministic-rng";
pub const RED_LINES: &[RedLine] = &[
    RedLine {
        needle: "tokio::spawn",
        rule: ASYNC_RULE,
        why: "a world tick must not spawn detached async work; ordering would stop being deterministic",
    },
    RedLine {
        needle: "Runtime::new",
        rule: ASYNC_RULE,
        why: "no async runtime may be created inside world code",
    },
    RedLine {
        needle: "block_on",
        rule: ASYNC_RULE,
        why: "blocking on a future inside a tick makes progress depend on wall clock and scheduling",
    },
    RedLine {
        needle: "Instant::now()",
        rule: CLOCK_RULE,
        why: "world time is integer logical time; reading a monotonic clock breaks replay",
    },
    RedLine {
        needle: "SystemTime::now()",
        rule: CLOCK_RULE,
        why: "world time is integer logical time; reading the wall clock breaks replay",
    },
    RedLine {
        needle: "rand::thread_rng",
        rule: RNG_RULE,
        why: "simulation randomness must come from the seeded, ordered RNG, never thread-local entropy",
    },
    RedLine {
        needle: "thread_rng()",
        rule: RNG_RULE,
        why: "simulation randomness must come from the seeded, ordered RNG, never thread-local entropy",
    },
    RedLine {
        needle: "Uuid::new_v4",
        rule: RNG_RULE,
        why: "random UUIDs make the same input log produce different snapshots",
    },
    // Fully-qualified spellings of the two clocks above. `Instant::now()` and
    // `SystemTime::now()` only catch the short form; a crate that writes
    // `std::time::Instant::now()` used to pass with zero violations.
    RedLine {
        needle: "std::time::Instant::now",
        rule: CLOCK_RULE,
        why: "world time is integer logical time; reading a monotonic clock breaks replay",
    },
    RedLine {
        needle: "std::time::SystemTime::now",
        rule: CLOCK_RULE,
        why: "world time is integer logical time; reading the wall clock breaks replay",
    },
    // Third-party clock crates: a world crate could pull one in and read the
    // host clock without touching `std`.
    RedLine {
        needle: "chrono::Utc::now",
        rule: CLOCK_RULE,
        why: "chrono reads the host wall clock; world time must be logical time carried in the tick",
    },
    RedLine {
        needle: "Utc::now",
        rule: CLOCK_RULE,
        why: "Utc::now() reads the host wall clock; world time must be logical time carried in the tick",
    },
    RedLine {
        needle: "Local::now",
        rule: CLOCK_RULE,
        why: "Local::now() reads the host clock and the host timezone; world time is logical time",
    },
    RedLine {
        needle: "quanta::Instant",
        rule: CLOCK_RULE,
        why: "quanta reads a high-resolution monotonic clock, which still breaks replay",
    },
    RedLine {
        needle: "quanta::Clock",
        rule: CLOCK_RULE,
        why: "quanta reads a high-resolution monotonic clock, which still breaks replay",
    },
    RedLine {
        needle: "quanta::now",
        rule: CLOCK_RULE,
        why: "quanta::now() reads the host monotonic clock; world time is logical time",
    },
    RedLine {
        needle: "coarsetime",
        rule: CLOCK_RULE,
        why: "coarsetime reads a coarse wall clock; world time is integer logical time",
    },
    // Sleeping is reading the wall clock in the most expensive way: it also
    // makes tick progress depend on how fast the host is.
    RedLine {
        needle: "tokio::time::sleep",
        rule: SLEEP_RULE,
        why: "sleeping waits on the wall clock; a tick must advance logical time, not wait for it",
    },
    RedLine {
        needle: "std::thread::sleep",
        rule: SLEEP_RULE,
        why: "std::thread::sleep waits on the wall clock and blocks the tick",
    },
    RedLine {
        needle: "thread::sleep",
        rule: SLEEP_RULE,
        why: "thread::sleep waits on the wall clock and blocks the tick",
    },
];

/// Cache of file contents, keyed by workspace-relative forward-slash path.
///
/// One file is read at most once even when several checks want it, and the
/// `files_scanned` count in the summary is the number of cached files.
#[derive(Debug)]
pub struct FileCache {
    root: PathBuf,
    files: BTreeMap<String, Vec<String>>,
}

impl FileCache {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            files: BTreeMap::new(),
        }
    }

    pub fn scanned(&self) -> usize {
        self.files.len()
    }

    /// Read (once) a workspace-relative file and return its lines.
    ///
    /// Unreadable or absurdly large source files are tool errors: the checker
    /// must not report success on a tree it could not inspect.
    pub fn read(&mut self, rel: &str) -> Result<&[String], ToolError> {
        let key = normalize_rel(rel);
        if !self.files.contains_key(&key) {
            let path = self
                .root
                .join(key.replace('/', std::path::MAIN_SEPARATOR_STR));
            let metadata = std::fs::metadata(&path).map_err(|error| {
                ToolError::new(format!("could not stat {}: {error}", path.display()))
            })?;
            if metadata.len() > MAX_FILE_BYTES {
                return Err(ToolError::new(format!(
                    "{} is {} bytes, larger than the {} byte scan limit; refusing to skip it silently",
                    key,
                    metadata.len(),
                    MAX_FILE_BYTES
                )));
            }
            let bytes = std::fs::read(&path).map_err(|error| {
                ToolError::new(format!("could not read {}: {error}", path.display()))
            })?;
            let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
            let lines = text.lines().map(str::to_string).collect();
            self.files.insert(key.clone(), lines);
        }
        Ok(&self.files[&key])
    }
}

/// Normalise a relative path to forward slashes without `.` segments.
pub fn normalize_rel(rel: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Extensions for a workspace-relative path, lowercased.
pub fn extension_of(rel: &str) -> Option<String> {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

pub fn is_code_file(rel: &str) -> bool {
    extension_of(rel).is_some_and(|ext| CODE_EXTENSIONS.iter().any(|known| *known == ext))
}

/// Recursively list code files under `rel_start`, workspace-relative and
/// sorted. Missing directories are an empty list (modules may be declared
/// before they exist), but any other IO error is a tool error.
pub fn collect_files(root: &Path, rel_start: &str) -> Result<Vec<String>, ToolError> {
    let start = normalize_rel(rel_start);
    let mut out = Vec::new();
    walk(root, &start, 0, &mut out)?;
    out.sort();
    out.dedup();
    Ok(out)
}

fn walk(root: &Path, rel_dir: &str, depth: usize, out: &mut Vec<String>) -> Result<(), ToolError> {
    if depth > MAX_DEPTH {
        return Err(ToolError::new(format!(
            "directory tree deeper than {MAX_DEPTH} levels below {rel_dir}; refusing to skip it silently"
        )));
    }
    let dir = if rel_dir.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel_dir.replace('/', std::path::MAIN_SEPARATOR_STR))
    };
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(ToolError::new(format!(
                "could not list {}: {error}",
                dir.display()
            )));
        }
    };

    for entry in entries {
        let entry = entry.map_err(|error| {
            ToolError::new(format!(
                "could not read entry in {}: {error}",
                dir.display()
            ))
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let child_rel = if rel_dir.is_empty() {
            name.clone()
        } else {
            format!("{rel_dir}/{name}")
        };
        let file_type = entry
            .file_type()
            .map_err(|error| ToolError::new(format!("could not stat {child_rel}: {error}")))?;
        if file_type.is_dir() {
            if SKIP_DIRS.iter().any(|skip| *skip == name) {
                continue;
            }
            walk(root, &child_rel, depth + 1, out)?;
        } else if file_type.is_file() && is_code_file(&child_rel) {
            out.push(child_rel);
        }
    }
    Ok(())
}

/// True for lines whose first non-space content is a line comment or a
/// continuation line of a block comment.
pub fn is_comment_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with("*/") {
        return true;
    }
    trimmed == "*" || trimmed.starts_with("* ")
}

/// Words of a line, lowercased, keeping `_` and `*` inside identifiers so that
/// `projection_*` and table names survive.
pub fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in line.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '*' {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

const SQL_KEYWORDS: &[&str] = &[
    "select", "insert", "update", "delete", "create", "drop", "alter", "with", "replace",
];

/// Does the line look like SQL at all? Table-name checks only look at lines
/// that do, so prose and Rust identifiers cannot produce false positives.
pub fn is_sql_context(line: &str) -> bool {
    let words = words(line);
    words
        .iter()
        .any(|word| SQL_KEYWORDS.iter().any(|keyword| keyword == word))
}

/// Table names referenced in SQL context on this line.
///
/// Covers `create/drop/alter table X`, `insert into X`, `delete from X`,
/// `from X`, `join X`, `into X`, `update X`. Deliberately shallow: it is a
/// text heuristic over one line, documented as such in the report.
pub fn sql_tables(line: &str) -> Vec<String> {
    if !is_sql_context(line) {
        return Vec::new();
    }
    let words = words(line);
    let mut tables = Vec::new();
    let mut index = 0;
    while index < words.len() {
        let word = words[index].as_str();
        let next = |offset: usize| words.get(index + offset).map(String::as_str);
        match word {
            "table" => {
                let mut offset = 1;
                while matches!(next(offset), Some("if") | Some("not") | Some("exists")) {
                    offset += 1;
                }
                if let Some(name) = next(offset)
                    && is_table_name(name)
                {
                    tables.push(name.to_string());
                }
            }
            "insert" | "delete" | "into" | "from" | "join" | "update" => {
                let mut offset = 1;
                while matches!(next(offset), Some("or") | Some("replace") | Some("ignore")) {
                    offset += 1;
                }
                if let Some(name) = next(offset)
                    && is_table_name(name)
                {
                    tables.push(name.to_string());
                }
            }
            _ => {}
        }
        index += 1;
    }
    tables.sort();
    tables.dedup();
    tables
}

fn is_table_name(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '*')
        && !SQL_KEYWORDS.contains(&word)
        && !matches!(word, "table" | "into" | "from" | "join" | "set" | "where")
        && word
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic())
}

/// True when `name` matches a ownership pattern such as `projection_*`.
pub fn table_matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => pattern == name,
    }
}

/// Last path segment of a database path, e.g. `<world_dir>/world.sqlite` ->
/// `world.sqlite`. Wildcard paths (`snapshots/*`) yield `None`.
pub fn database_file_token(owned_path: &str) -> Option<String> {
    if owned_path.contains('*') {
        return None;
    }
    let name = owned_path.rsplit('/').next().unwrap_or(owned_path).trim();
    if name.is_empty() || !name.contains('.') {
        return None;
    }
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_removes_dot_segments() {
        assert_eq!(normalize_rel("./a/b/../c"), "a/c");
        assert_eq!(normalize_rel("a//b"), "a/b");
    }

    #[test]
    fn extensions_and_code_files() {
        assert_eq!(extension_of("a/b/c.rs").as_deref(), Some("rs"));
        assert!(is_code_file("crates/x/src/lib.rs"));
        assert!(!is_code_file("docs/01-architecture.md"));
    }

    #[test]
    fn comment_lines_are_recognised() {
        assert!(is_comment_line("  // note"));
        assert!(is_comment_line("\t* doc"));
        assert!(!is_comment_line("let x = 1; // trailing"));
    }

    #[test]
    fn sql_tables_extracts_owned_names() {
        assert_eq!(
            sql_tables("CREATE TABLE IF NOT EXISTS worlds (id TEXT);"),
            vec!["worlds".to_string()]
        );
        assert_eq!(
            sql_tables("INSERT INTO saves (id) VALUES (?1)"),
            vec!["saves".to_string()]
        );
        assert_eq!(
            sql_tables("select * from projection_worlds where id = ?1"),
            vec!["projection_worlds".to_string()]
        );
        assert!(sql_tables("let value = compute();").is_empty());
    }

    #[test]
    fn sql_table_names_are_matched_by_prefix_glob() {
        assert!(table_matches("projection_*", "projection_worlds"));
        assert!(!table_matches("projection_*", "worlds"));
        assert!(table_matches("worlds", "worlds"));
    }

    #[test]
    fn database_file_tokens_skip_wildcards_and_directories() {
        assert_eq!(
            database_file_token("<world_dir>/world.sqlite").as_deref(),
            Some("world.sqlite")
        );
        assert_eq!(database_file_token("<world_dir>/snapshots/*"), None);
        assert_eq!(database_file_token("<training_root>/runs/*"), None);
    }
}
