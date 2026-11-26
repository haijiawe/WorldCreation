//! Idempotent module-declaration insertion.
//!
//! Two different edits are needed:
//!
//! * `src/systems/mod.rs` gets `pub mod <name>;`, inserted in name order so the file stays
//!   reviewable and two parallel scaffolds cannot produce a random order,
//! * `src/lib.rs` gets `pub mod systems;` once, placed before `#[cfg(test)]`.
//!
//! Both operations are total and idempotent: inserting a declaration that is already present
//! changes nothing and reports `inserted = false`. A duplicate line is never produced, even
//! if the existing file uses `mod x;` without `pub`, a `pub(crate)` visibility, a trailing
//! comment, or the inline `pub mod x { ... }` form.

/// How a new declaration is positioned in an existing file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Insert into the module-declaration block, ordered by module name.
    Sorted,
    /// Insert before `#[cfg(test)]`, or after the last module declaration when there is no
    /// test block, so item order stays conventional.
    BeforeCfgTest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    pub content: String,
    pub inserted: bool,
}

/// Header for a freshly created `src/systems/mod.rs`.
pub const SYSTEMS_MODULE_HEADER: &str = "\
//! Simulation systems owned by this crate.
//!
//! Every module here is a `System` skeleton scaffolded by the `new-system` dev tool. Keep the
//! stage and reads/writes declarations in sync with `docs/05-domain-runtime-contracts.md` §4:
//! stage order is fixed and cannot be changed at runtime.";

/// `src/systems/mod.rs` for a crate that has no `systems` module yet.
pub fn new_systems_module(header: &str, module: &str) -> String {
    format!("{header}\n\npub mod {module};\n")
}

/// Insert `pub mod <module>;` into `source` according to `placement`.
pub fn insert_module_decl(source: &str, module: &str, placement: Placement) -> Merged {
    let eol = detect_eol(source);
    let text = source.replace("\r\n", "\n");

    if declares_module(&text, module) {
        return Merged {
            content: source.to_string(),
            inserted: false,
        };
    }

    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let declaration = format!("pub mod {module};");

    match placement {
        Placement::BeforeCfgTest => match cfg_test_index(&lines) {
            Some(cfg_index) => {
                let insert_at = blank_run_start(&lines, cfg_index);
                let mut insert = Vec::new();
                if insert_at == 0 {
                    insert.push(declaration);
                    insert.push(String::new());
                } else {
                    insert.push(declaration);
                }
                lines.splice(insert_at..insert_at, insert);
            }
            None => insert_after_module_block(&mut lines, declaration),
        },
        Placement::Sorted => {
            let declarations = module_declarations(&lines);
            match declarations.iter().find(|(_, name)| name.as_str() > module) {
                Some((index, _)) => {
                    lines.splice(*index..*index, std::iter::once(declaration));
                }
                None => match declarations.last() {
                    Some((index, _)) => {
                        lines.splice(index + 1..index + 1, std::iter::once(declaration));
                    }
                    None => append_declaration(&mut lines, declaration),
                },
            }
        }
    }

    let mut merged = lines.join("\n");
    if !merged.ends_with('\n') {
        merged.push('\n');
    }
    Merged {
        content: if eol == "\n" {
            merged
        } else {
            merged.replace('\n', eol)
        },
        inserted: true,
    }
}

/// Is `module` already declared in `source`?
pub fn declares_module(source: &str, module: &str) -> bool {
    source.lines().any(|line| {
        mod_decl_name(line).as_deref() == Some(module)
            || inline_mod_name(line).as_deref() == Some(module)
    })
}

fn detect_eol(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn cfg_test_index(lines: &[String]) -> Option<usize> {
    lines
        .iter()
        .position(|line| line.trim_start().starts_with("#[cfg(test)]"))
}

/// First index of the run of blank lines that immediately precedes `index` (or `index` itself
/// when the previous line is not blank), so a declaration lands with the items, not after a
/// separating blank line.
fn blank_run_start(lines: &[String], index: usize) -> usize {
    let mut start = index;
    while start > 0 && lines[start - 1].trim().is_empty() {
        start -= 1;
    }
    start
}

fn module_declarations(lines: &[String]) -> Vec<(usize, String)> {
    lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| mod_decl_name(line).map(|name| (index, name)))
        .collect()
}

/// Place the declaration directly after the last module declaration, or append it with a blank
/// separator when the file has no module block yet.
fn insert_after_module_block(lines: &mut Vec<String>, declaration: String) {
    match module_declarations(lines).last() {
        Some((index, _)) => {
            lines.splice(index + 1..index + 1, std::iter::once(declaration));
        }
        None => append_declaration(lines, declaration),
    }
}

fn append_declaration(lines: &mut Vec<String>, declaration: String) {
    if lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    if !lines.is_empty() {
        lines.push(String::new());
    }
    lines.push(declaration);
}

/// `mod x;` / `pub mod x;` / `pub(crate) mod x;` (+ trailing comment) → `Some("x")`.
fn mod_decl_name(line: &str) -> Option<String> {
    let code = line.split("//").next().unwrap_or("").trim();
    let code = code.strip_suffix(';')?;
    let tokens: Vec<&str> = code.split_whitespace().collect();
    if tokens.len() < 2 || tokens[tokens.len() - 2] != "mod" {
        return None;
    }
    if tokens.len() > 2 {
        let visibility = tokens[..tokens.len() - 2].join(" ");
        let accepted = matches!(
            visibility.as_str(),
            "pub" | "pub(crate)" | "pub(super)" | "pub(self)" | "pub(in crate)"
        );
        if !accepted {
            return None;
        }
    }
    let name = tokens[tokens.len() - 1];
    if name.is_empty()
        || !name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        return None;
    }
    Some(name.to_string())
}

/// `pub mod x {` / `mod x {` → `Some("x")`.
fn inline_mod_name(line: &str) -> Option<String> {
    let code = line.split("//").next().unwrap_or("").trim();
    if !code.ends_with('{') {
        return None;
    }
    let tokens: Vec<&str> = code.split_whitespace().collect();
    let position = tokens.iter().position(|token| *token == "mod")?;
    // `pub mod x {` puts the brace in its own token; `pub mod x{` attaches it to the name.
    let token = tokens.get(position + 1)?;
    let name = token.strip_suffix('{').unwrap_or(token);
    if name.is_empty()
        || !name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        return None;
    }
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_new_systems_module_with_one_declaration() {
        let content = new_systems_module(SYSTEMS_MODULE_HEADER, "sample_system");
        assert!(content.contains("pub mod sample_system;"), "{content}");
        assert!(content.starts_with("//! Simulation systems"), "{content}");
        assert_eq!(content.matches("pub mod sample_system;").count(), 1);
    }

    #[test]
    fn inserts_into_an_empty_file() {
        let merged = insert_module_decl("", "sample_system", Placement::Sorted);
        assert!(merged.inserted);
        assert_eq!(merged.content, "pub mod sample_system;\n");
    }

    #[test]
    fn keeps_declarations_sorted() {
        let source = "pub mod alpha;\npub mod zulu;\n";
        let merged = insert_module_decl(source, "sample_system", Placement::Sorted);
        assert!(merged.inserted);
        assert_eq!(
            merged.content,
            "pub mod alpha;\npub mod sample_system;\npub mod zulu;\n"
        );

        let merged = insert_module_decl(source, "aaa", Placement::Sorted);
        assert_eq!(
            merged.content,
            "pub mod aaa;\npub mod alpha;\npub mod zulu;\n"
        );

        let merged = insert_module_decl(source, "zzz", Placement::Sorted);
        assert_eq!(
            merged.content,
            "pub mod alpha;\npub mod zulu;\npub mod zzz;\n"
        );
    }

    #[test]
    fn duplicate_insertion_is_a_no_op() {
        let source = "pub mod alpha;\npub mod sample_system;\n";
        let merged = insert_module_decl(source, "sample_system", Placement::Sorted);
        assert!(!merged.inserted);
        assert_eq!(merged.content, source);
        assert_eq!(merged.content.matches("sample_system").count(), 1);
    }

    #[test]
    fn applying_twice_never_duplicates_the_line() {
        let mut content = new_systems_module(SYSTEMS_MODULE_HEADER, "first_system");
        for _ in 0..3 {
            content = insert_module_decl(&content, "second_system", Placement::Sorted).content;
        }
        assert_eq!(content.matches("pub mod second_system;").count(), 1);
        assert_eq!(
            content,
            format!(
                "{}\n\npub mod first_system;\npub mod second_system;\n",
                SYSTEMS_MODULE_HEADER
            )
        );
    }

    #[test]
    fn non_pub_and_visibility_qualified_declarations_count_as_existing() {
        for source in [
            "mod sample_system;\n",
            "pub(crate) mod sample_system;\n",
            "pub(super) mod sample_system;\n",
            "pub mod sample_system; // hand-written\n",
        ] {
            assert!(
                declares_module(source, "sample_system"),
                "should detect: {source:?}"
            );
            assert!(
                !insert_module_decl(source, "sample_system", Placement::Sorted).inserted,
                "should be a no-op: {source:?}"
            );
        }
    }

    #[test]
    fn inline_module_counts_as_existing() {
        let source = "pub mod sample_system {\n    // inline\n}\n";
        assert!(declares_module(source, "sample_system"));
        assert!(!insert_module_decl(source, "sample_system", Placement::Sorted).inserted);
    }

    #[test]
    fn a_name_that_only_shares_a_prefix_is_not_a_duplicate() {
        let source = "pub mod sample_system_extra;\n";
        assert!(!declares_module(source, "sample_system"));
        assert!(insert_module_decl(source, "sample_system", Placement::Sorted).inserted);
    }

    #[test]
    fn inserts_before_cfg_test_without_leaving_a_gap() {
        let source = "pub mod alpha;\n\n#[cfg(test)]\nmod tests {\n}\n";
        let merged = insert_module_decl(source, "systems", Placement::BeforeCfgTest);
        assert!(merged.inserted);
        assert_eq!(
            merged.content,
            "pub mod alpha;\npub mod systems;\n\n#[cfg(test)]\nmod tests {\n}\n"
        );
    }

    #[test]
    fn inserts_before_an_immediately_following_cfg_test() {
        let source = "#[cfg(test)]\nmod tests {}\n";
        let merged = insert_module_decl(source, "systems", Placement::BeforeCfgTest);
        assert_eq!(
            merged.content,
            "pub mod systems;\n\n#[cfg(test)]\nmod tests {}\n"
        );
    }

    #[test]
    fn inserts_after_the_module_block_when_there_is_no_cfg_test() {
        let source = "//! crate docs.\n\npub mod alpha;\n";
        let merged = insert_module_decl(source, "systems", Placement::BeforeCfgTest);
        assert_eq!(
            merged.content,
            "//! crate docs.\n\npub mod alpha;\npub mod systems;\n"
        );
    }

    #[test]
    fn appends_without_a_trailing_newline_safely() {
        let merged = insert_module_decl("pub mod alpha;", "systems", Placement::BeforeCfgTest);
        assert_eq!(merged.content, "pub mod alpha;\npub mod systems;\n");
    }

    #[test]
    fn preserves_crlf_line_endings() {
        let source = "pub mod alpha;\r\n\r\n#[cfg(test)]\r\nmod tests {}\r\n";
        let merged = insert_module_decl(source, "systems", Placement::BeforeCfgTest);
        assert!(merged.inserted);
        assert!(
            !merged.content.replace("\r\n", "").contains('\n'),
            "no lone \\n may be introduced: {:?}",
            merged.content
        );
        assert!(
            merged.content.contains("pub mod systems;\r\n"),
            "{merged:?}"
        );
    }

    #[test]
    fn does_not_swallow_a_trailing_comment_into_the_name() {
        assert_eq!(
            mod_decl_name("pub mod alpha; // keep me").as_deref(),
            Some("alpha")
        );
    }
}
