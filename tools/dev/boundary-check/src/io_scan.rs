//! The `deterministic-io` red line: a module that *claims* to be pure domain
//! logic must not reach the host.
//!
//! The claim is opt-in per module entry: only a module whose
//! `docs/dependency-rules.json` entry says `"io_free": true` is scanned, so a
//! crate that legitimately owns a socket, a file handle or a database
//! connection is silent without having to declare an exception for every call.
//! What `true` buys is a machine-checked statement: "if this module ever gains
//! an IO call, the build fails".
//!
//! This is a *text* scan, not a compiler pass. It reads source bytes, blanks out
//! comments and string/character literals, drops `include!`-family lines and
//! then looks for the needles in [`IO_RED_LINES`]. The known blind spots (an
//! aliased module such as `use std::fs as f; f::read(..)`, a macro that expands
//! to an IO call, a path assembled at runtime) are documented in the README and
//! in [`LIMITATIONS`]: it can prove the presence of a call, never the absence of
//! every possible one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::checks::{ALLOWLIST_RULE, CheckReport, Violation, allowance_covers};
use crate::error::ToolError;
use crate::rules::{ModuleRule, RulesFile};
use crate::scan::{self, FileCache, RedLine, normalize_rel};

/// Rule id for a hit: a module that declares `io_free: true` contains an IO
/// call, a socket, a subprocess, an environment read or a database driver.
pub const IO_RULE: &str = "deterministic-io";

/// Needles that are IO in every context this checker cares about.
///
/// Deliberately absent: `std::io::`. Writing bytes into a `Vec<u8>` (the whole
/// `io::Write` / `io::Read` serialization surface) is pure computation, and
/// flagging it would bury the real findings under hundreds of false positives.
/// `include_str!` / `include_bytes!` / `include!` are compile-time inlines of
/// data, not host reads; they are dropped before the needle scan.
pub const IO_RED_LINES: &[RedLine] = &[
    RedLine {
        needle: "std::fs::",
        rule: IO_RULE,
        why: "file-system access makes a pure-domain module depend on the host's disk",
    },
    RedLine {
        needle: "std::net::",
        rule: IO_RULE,
        why: "socket access makes a pure-domain module depend on the network",
    },
    RedLine {
        needle: "std::process::",
        rule: IO_RULE,
        why: "process control (spawning, exit, pid) makes a pure-domain module depend on the host",
    },
    RedLine {
        needle: "std::env::var",
        rule: IO_RULE,
        why: "reading the environment makes a pure-domain module depend on process configuration",
    },
    RedLine {
        needle: "reqwest::",
        rule: IO_RULE,
        why: "an HTTP client belongs to the model-runtime client, not to domain logic",
    },
    RedLine {
        needle: "tokio::net",
        rule: IO_RULE,
        why: "an async socket is still a socket",
    },
    RedLine {
        needle: "tokio::fs",
        rule: IO_RULE,
        why: "async file IO is still file IO",
    },
    RedLine {
        needle: "tokio::process",
        rule: IO_RULE,
        why: "async process control is still process control",
    },
    RedLine {
        needle: "rusqlite::",
        rule: IO_RULE,
        why: "a database driver is storage, not domain logic",
    },
    RedLine {
        needle: "TcpStream",
        rule: IO_RULE,
        why: "a TCP stream is IO",
    },
    RedLine {
        needle: "TcpListener",
        rule: IO_RULE,
        why: "a TCP listener is IO",
    },
    RedLine {
        needle: "UdpSocket",
        rule: IO_RULE,
        why: "a UDP socket is IO",
    },
];

/// Every text-scan blind spot, printed by `--explain` under this rule so a green
/// run is not mistaken for a proof.
pub const LIMITATIONS: &str = "text approximation: an aliased path (`use std::fs as f; f::read(..)`), \
     a needle re-exported under another name, a macro that expands to an IO call, or a path built \
     at runtime is not detected; comments, string/character literals and include!/include_str!/\
     include_bytes! lines are excluded, so a denylist of IO names held in a string does not fire";

/// One IO allowance plus the sites it actually matched while scanning.
struct IoAllowance<'a> {
    path: String,
    reason: Option<&'a str>,
    max_sites: Option<usize>,
    /// How many scanned `.rs` files this entry covers (file exact match or prefix).
    scanned_matches: usize,
    /// Files that actually contain an IO site, kept for the stale check.
    files: BTreeSet<String>,
    /// `(file, line)` for every excused site, printed in the allowance table.
    sites: Vec<(String, usize)>,
}

/// Scan every module whose rules entry declares `io_free: true` and report both
/// the IO sites the module never declared and the allowance entries that no
/// longer excuse anything.
pub fn check_io_free(
    root: &Path,
    rules: &RulesFile,
    excluded: Option<&str>,
    cache: &mut FileCache,
    report: &mut CheckReport,
) -> Result<(), ToolError> {
    let modules = rules.io_free_modules();
    if modules.is_empty() {
        report.notes.push(
            "io-free scan: no module entry in the rules file declares io_free: true, so the \
             deterministic-io red line had no claim to check (the check is opt-in per module: a \
             module that says nothing is not advertised as IO-free)"
                .to_string(),
        );
        return Ok(());
    }

    // file -> module id, so a file claimed by two overlapping patterns is still
    // scanned (and reported) once, against the first module that claimed it.
    let mut owner: BTreeMap<String, String> = BTreeMap::new();
    let mut per_module: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for module in &modules {
        let files = module_files(root, module, excluded, &mut owner)?;
        per_module.insert(module.id.clone(), files);
    }

    let mut allowances: Vec<IoAllowance<'_>> = rules
        .io_allow()
        .iter()
        .map(|declared| IoAllowance {
            path: normalize_rel(&declared.path),
            reason: declared.reason.as_deref(),
            max_sites: declared.max_sites,
            scanned_matches: 0,
            files: BTreeSet::new(),
            sites: Vec::new(),
        })
        .collect();

    // (file, line, matched needles) for every line that holds an IO call.
    let mut hits: Vec<(String, usize, Vec<&'static str>)> = Vec::new();
    for file in owner.keys() {
        let lines = cache.read(file)?;
        let source = lines.join("\n");
        let code = strip_comments_and_literals(&source);
        for (index, line) in code.split('\n').enumerate() {
            if line.trim().is_empty() || is_compile_time_include(line) {
                continue;
            }
            let needles: Vec<&'static str> = IO_RED_LINES
                .iter()
                .filter(|red_line| line.contains(red_line.needle))
                .map(|red_line| red_line.needle)
                .collect();
            if !needles.is_empty() {
                hits.push((file.clone(), index + 1, needles));
            }
        }
    }

    let mut excused = 0usize;
    for (file, line, needles) in &hits {
        let covering: Vec<usize> = allowances
            .iter()
            .enumerate()
            .filter(|(_, allowance)| allowance_covers(&allowance.path, file))
            .map(|(index, _)| index)
            .collect();
        if !covering.is_empty() {
            for index in covering {
                let entry = &mut allowances[index];
                entry.files.insert(file.clone());
                entry.sites.push((file.clone(), *line));
            }
            excused += 1;
            continue;
        }
        let module = owner.get(file).map(String::as_str).unwrap_or("<unknown>");
        let rendered: Vec<String> = needles.iter().map(|needle| format!("'{needle}'")).collect();
        report.violations.push(Violation {
            location: file.clone(),
            line: *line,
            rule: IO_RULE,
            message: format!(
                "module '{module}' declares io_free: true, but this line uses {}; {} (see the \
                 module's entry in docs/dependency-rules.json: either remove the IO call or drop \
                 the io_free claim, and declare a justified deterministic_scan.io_allow only for \
                 an exception someone reviewed)",
                rendered.join(", "),
                why(needles[0])
            ),
        });
    }

    for allowance in &mut allowances {
        allowance.scanned_matches = owner
            .keys()
            .filter(|file| allowance_covers(&allowance.path, file))
            .count();
    }

    // One printed line per claimed module: what was scanned, what was found.
    // "0 files" is printed loudly: a claim over an empty path is not verified.
    for module in &modules {
        let files = per_module.get(&module.id).cloned().unwrap_or_default();
        let module_hits = hits
            .iter()
            .filter(|(file, _, _)| owner.get(file) == Some(&module.id))
            .count();
        report.notes.push(format!(
            "io-free scan {}: {} .rs file(s) under [{}], {} io hit(s){}",
            module.id,
            files.len(),
            module.paths.join(", "),
            module_hits,
            if files.is_empty() {
                " — NOT verified: the declared paths hold no Rust source"
            } else {
                ""
            }
        ));
    }

    // One printed line per declared allowance: path, reason, excused sites, bound.
    for allowance in &allowances {
        let sites = allowance
            .sites
            .iter()
            .map(|(file, line)| format!("{file}:{line} [{IO_RULE}]"))
            .collect::<Vec<_>>();
        let bound = match allowance.max_sites {
            Some(bound) => format!("max_sites {bound}"),
            None => "no declared bound".to_string(),
        };
        report.notes.push(format!(
            "io-free allowance {}: {} io site(s) in {} file(s) at [{}] ({bound}); reason: {}",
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
                    "io allowance {:?} carries no reason; an exception without its justification \
                     is a silent rule change, so it is refused",
                    allowance.path
                ),
            }),
        }

        // Defence in depth: `RulesFile::validate` already refuses a missing bound
        // (exit 2), so this only fires for a rules object built some other way.
        if allowance.max_sites.is_none() {
            report.violations.push(Violation {
                location: allowance.path.clone(),
                line: 0,
                rule: ALLOWLIST_RULE,
                message: format!(
                    "io allowance {:?} declares no max_sites; every exception must bound the \
                     number of IO sites it excuses, otherwise it silently adopts the next IO call \
                     that appears there",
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
                    "stale allowlist entry: io allowance {:?} matches no scanned .rs file under an \
                     io_free module; fix the path or delete the exception (a typo must not \
                     silently excuse nothing)",
                    allowance.path
                ),
            });
        } else if allowance.sites.is_empty() {
            report.violations.push(Violation {
                location: allowance.path.clone(),
                line: 0,
                rule: ALLOWLIST_RULE,
                message: format!(
                    "stale allowlist entry: io allowance {:?} covers {} scanned file(s) but none \
                     contains an IO call; an exception that is never used hides the next IO site \
                     that appears there and must be removed",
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
                    "io allowance {:?} excuses {} io site(s) but declares max_sites {}; the extra \
                     site(s) were never reviewed, so raise the bound deliberately or remove the IO \
                     call",
                    allowance.path,
                    allowance.sites.len(),
                    bound
                ),
            });
        }
    }

    report.notes.push(format!(
        "io-free red line: {} module(s) declare io_free: true, {} .rs file(s) scanned, {} io \
         site(s) found, {} excused by deterministic_scan.io_allow; {LIMITATIONS}",
        modules.len(),
        owner.len(),
        hits.len(),
        excused
    ));
    Ok(())
}

/// The `why` sentence of the needle that fired first on a line.
fn why(needle: &str) -> &'static str {
    IO_RED_LINES
        .iter()
        .find(|red_line| red_line.needle == needle)
        .map(|red_line| red_line.why)
        .unwrap_or("a pure-domain module may not perform IO")
}

/// The `.rs` files under one module's `paths`, skipping the checker's own
/// package (its fixtures contain the very needles this scan looks for).
fn module_files(
    root: &Path,
    module: &ModuleRule,
    excluded: Option<&str>,
    owner: &mut BTreeMap<String, String>,
) -> Result<Vec<String>, ToolError> {
    let mut files = Vec::new();
    for pattern in &module.paths {
        let cut = pattern.find('*').unwrap_or(pattern.len());
        let static_root = normalize_rel(pattern[..cut].trim_end_matches('/'));
        if static_root.is_empty() {
            continue;
        }
        if root.join(&static_root).is_dir() {
            for file in scan::collect_files(root, &static_root)? {
                if scan::extension_of(&file).as_deref() != Some("rs")
                    || is_excluded(&file, excluded)
                {
                    continue;
                }
                if owner.insert(file.clone(), module.id.clone()).is_none() {
                    files.push(file);
                }
            }
        } else if scan::extension_of(&static_root).as_deref() == Some("rs")
            && root.join(&static_root).is_file()
            && !is_excluded(&static_root, excluded)
            && owner
                .insert(static_root.clone(), module.id.clone())
                .is_none()
        {
            // A pattern may name one file rather than a directory.
            files.push(static_root);
        }
    }
    files.sort();
    Ok(files)
}

fn is_excluded(file: &str, excluded: Option<&str>) -> bool {
    match excluded {
        Some(excluded) => file == excluded || file.starts_with(&format!("{excluded}/")),
        None => false,
    }
}

/// Whether a line names a compile-time inline of data.
///
/// `include_str!` / `include_bytes!` / `include!` embed bytes at build time;
/// they are not host reads at run time (the content package check verifies the
/// hashes of what gets inlined). The argument is also a string literal, which
/// [`strip_comments_and_literals`] already blanks, so this is a second guard
/// rather than the only one.
fn is_compile_time_include(line: &str) -> bool {
    line.contains("include!") || line.contains("include_str!") || line.contains("include_bytes!")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Code,
    LineComment,
    BlockComment(usize),
    Str,
    Char,
    RawStr(usize),
}

/// Blank out comments and string/character literals, preserving line structure.
///
/// Text approximation, on purpose: the checker never *parses* Rust. It removes
/// the regions in which a needle cannot be a call — comments (`//`, `///`,
/// `//!`, nested `/* */`), normal/raw/byte strings and char literals — and keeps
/// every code byte. That is what makes the scan honest in both directions: a
/// doc comment that mentions `std::fs::rename` is documentation, and a denylist
/// holding `"TcpStream"` as a string is not a socket.
fn strip_comments_and_literals(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = vec![b' '; bytes.len()];
    let mut state = State::Code;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'\n' {
            out[index] = b'\n';
            index += 1;
            if state == State::LineComment {
                state = State::Code;
            }
            continue;
        }
        match state {
            State::Code => {
                if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
                    state = State::LineComment;
                    index += 2;
                    continue;
                }
                if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
                    state = State::BlockComment(1);
                    index += 2;
                    continue;
                }
                if let Some((next, hashes)) = raw_string_start(bytes, index) {
                    state = State::RawStr(hashes);
                    index = next;
                    continue;
                }
                if byte == b'"' {
                    state = State::Str;
                    index += 1;
                    continue;
                }
                if byte == b'\'' {
                    if char_literal_len(&bytes[index..]).is_some() {
                        state = State::Char;
                        index += 1;
                        continue;
                    }
                    // A lifetime (`'a`) or a label: the quote is code, not a
                    // literal, and must not swallow the rest of the line.
                    out[index] = byte;
                    index += 1;
                    continue;
                }
                out[index] = byte;
                index += 1;
            }
            State::LineComment => index += 1,
            State::BlockComment(depth) => {
                if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
                    state = State::BlockComment(depth + 1);
                    index += 2;
                } else if byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
                    state = if depth > 1 {
                        State::BlockComment(depth - 1)
                    } else {
                        State::Code
                    };
                    index += 2;
                } else {
                    index += 1;
                }
            }
            State::Str => {
                if byte == b'\\' {
                    // A line continuation inside a string keeps its newline.
                    if bytes.get(index + 1) == Some(&b'\n') {
                        out[index + 1] = b'\n';
                    }
                    index += 2;
                } else if byte == b'"' {
                    state = State::Code;
                    index += 1;
                } else {
                    index += 1;
                }
            }
            State::Char => {
                if byte == b'\\' {
                    index += 2;
                } else if byte == b'\'' {
                    state = State::Code;
                    index += 1;
                } else {
                    index += 1;
                }
            }
            State::RawStr(hashes) => {
                if byte == b'"' && closing_hashes(bytes, index + 1, hashes) {
                    state = State::Code;
                    index += 1 + hashes;
                } else {
                    index += 1;
                }
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// If a raw string starts at `index` (`r".."`, `r#".."#`, `br#".."#`,
/// `cr#".."#`), return the index just past the opening quote and the number of
/// `#` delimiters.
fn raw_string_start(bytes: &[u8], index: usize) -> Option<(usize, usize)> {
    let first = *bytes.get(index)?;
    let r_position = match first {
        b'r' => index,
        b'b' | b'c' => {
            if bytes.get(index + 1) != Some(&b'r') {
                return None;
            }
            index + 1
        }
        _ => return None,
    };
    let mut cursor = r_position + 1;
    let mut hashes = 0usize;
    while bytes.get(cursor) == Some(&b'#') {
        hashes += 1;
        cursor += 1;
    }
    if bytes.get(cursor) == Some(&b'"') {
        Some((cursor + 1, hashes))
    } else {
        None
    }
}

/// Total byte length of a char literal starting at `bytes[0]` (the opening
/// quote), or `None` when the quote opens a lifetime instead.
fn char_literal_len(bytes: &[u8]) -> Option<usize> {
    let next = *bytes.get(1)?;
    if next == b'\\' {
        // `'\n'`, `'\''`, `'\x41'`, `'\u{1F600}'`.
        let mut cursor = 2usize;
        while let Some(byte) = bytes.get(cursor) {
            if *byte == b'\'' {
                return Some(cursor + 1);
            }
            if *byte == b'\n' || cursor > 12 {
                return None;
            }
            cursor += 1;
        }
        return None;
    }
    let width = utf8_char_width(next);
    let close = 1 + width;
    if bytes.get(close) == Some(&b'\'') {
        Some(close + 1)
    } else {
        None
    }
}

fn utf8_char_width(first: u8) -> usize {
    match first {
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

fn closing_hashes(bytes: &[u8], start: usize, hashes: usize) -> bool {
    (0..hashes).all(|offset| bytes.get(start + offset) == Some(&b'#'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(source: &str) -> String {
        strip_comments_and_literals(source)
    }

    #[test]
    fn a_code_call_is_kept() {
        let text = code(r#"let _ = std::fs::read("nope");"#);
        assert!(text.contains("std::fs::read"));
    }

    #[test]
    fn line_comments_are_dropped() {
        let text = code("// std::fs::rename is MoveFileExW\nlet x = 1;");
        assert!(!text.contains("std::fs::rename"));
        assert!(text.contains("let x = 1;"));
    }

    #[test]
    fn doc_comments_are_dropped() {
        let text = code("//! uses std::process::id\n/// std::fs::remove_file\nfn f() {}");
        assert!(!text.contains("std::process::id"));
        assert!(!text.contains("std::fs::remove_file"));
        assert!(text.contains("fn f() {}"));
    }

    #[test]
    fn nested_block_comments_are_dropped_and_newlines_are_kept() {
        let text = code("/* outer std::fs::read /* inner TcpStream */ still */ let y = 2;");
        assert!(!text.contains("std::fs::read"));
        assert!(!text.contains("TcpStream"));
        assert!(text.contains("let y = 2;"));
        let multi = code("/* a\nstd::fs::read\n*/\nlet z = 3;");
        assert!(!multi.contains("std::fs::read"));
        assert_eq!(multi.matches('\n').count(), 3, "{multi:?}");
    }

    #[test]
    fn string_literals_are_dropped_but_code_around_them_stays() {
        let text = code(r#"let names = ["TcpStream", "UdpSocket"]; std::fs::read(p);"#);
        assert!(!text.contains("TcpStream"));
        assert!(!text.contains("UdpSocket"));
        assert!(text.contains("std::fs::read"));
    }

    #[test]
    fn escaped_quotes_do_not_end_a_string_early() {
        let text = code(r#"let s = "a \" TcpStream"; let t = std::fs::read(p);"#);
        assert!(!text.contains("TcpStream"));
        assert!(text.contains("std::fs::read"));
    }

    #[test]
    fn raw_strings_are_dropped_including_hash_delimited_ones() {
        assert!(!code(r##"let s = r#"std::fs::read"#; let q = 1;"##).contains("std::fs::read"));
        assert!(!code(r###"let s = br##"TcpStream"##; let q = 1;"###).contains("TcpStream"));
    }

    #[test]
    fn lifetimes_are_not_char_literals() {
        let text = code("fn f<'a>(x: &'a str) -> &'a str { x } let _ = std::fs::read(p);");
        assert!(text.contains("std::fs::read"));
        assert!(text.contains("'a"));
    }

    #[test]
    fn char_literals_are_dropped() {
        let text = code("let c = 'T'; let d = '\\''; let _ = std::fs::read(p);");
        assert!(text.contains("std::fs::read"));
        assert!(!text.contains("'T'"));
    }

    #[test]
    fn include_inlines_are_recognised() {
        assert!(is_compile_time_include(
            r#"const A: &str = include_str!("../../../assets/content/manifest.json");"#
        ));
        assert!(is_compile_time_include(
            r#"include!(concat!(env!("OUT_DIR"), "/x.rs"));"#
        ));
        assert!(is_compile_time_include(
            r#"const B: &[u8] = include_bytes!("../../assets/pack.bin");"#
        ));
        assert!(!is_compile_time_include("let _ = std::fs::read(p);"));
    }

    #[test]
    fn a_string_holding_a_needle_that_is_also_included_is_dropped_twice() {
        // The two guards must agree: the literal scan already blanks the
        // argument, and the include guard removes the whole line.
        let text = code(r#"include_str!("../../../assets/content/TcpStream.json")"#);
        assert!(!text.contains("TcpStream"));
        assert!(is_compile_time_include(&text));
    }
}
