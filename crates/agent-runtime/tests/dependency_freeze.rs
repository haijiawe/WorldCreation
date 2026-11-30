//! 依赖冻结，以机械方式检查而不是信任。
//!
//! 契约 `JOB-0011` §3 固定了本 crate 的依赖列表：`world-domain`、`model-client`、
//! `serde`, `serde_json` and `thiserror`, and contract `JOB-0022` §3 adds `mcp-client` (the MCP
//! server spec and the dispatch abstraction only — the process and the pipes stay in that crate).
//! `tokio`, `reqwest`, `rusqlite`, `tauri` and `rand` stay forbidden. A comment cannot enforce
//! 这一点，因此这些测试读取 manifest 与边界规则文件，任一处漂移即失败。

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

/// crate 根目录，以路径表示。
fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// crate 的 manifest，以文本表示。
fn manifest() -> String {
    fs::read_to_string(manifest_dir().join("Cargo.toml")).expect("Cargo.toml is readable")
}

/// 在 `[dependencies]` 下声明的依赖名，按声明顺序排列。
fn declared_dependencies() -> Vec<String> {
    let mut names = Vec::new();
    let mut in_dependencies = false;
    for line in manifest().lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_dependencies = line == "[dependencies]";
            continue;
        }
        if !in_dependencies || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((name, _)) = line.split_once('=') {
            names.push(name.trim().to_owned());
        }
    }
    names
}

/// 边界规则中为本 crate 记录的 `allowed_dependencies` 集合。
fn rules_allowed_dependencies() -> BTreeSet<String> {
    let path = manifest_dir().join("../../docs/dependency-rules.json");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} must be readable: {error}", path.display()));
    // 用最小扫描代替 JSON 依赖：规则文件由工具生成，
    // 本测试只需要「id」为本 crate 的那个模块条目。
    let marker = "\"id\": \"agent-runtime\"";
    let start = text
        .find(marker)
        .unwrap_or_else(|| panic!("dependency-rules.json must declare an agent-runtime module"));
    let rest = &text[start..];
    let end = rest.find('}').expect("the module block terminates");
    let block = &rest[..end];
    let key = "\"allowed_dependencies\"";
    let key_start = block
        .find(key)
        .unwrap_or_else(|| panic!("agent-runtime must declare allowed_dependencies: {block}"));
    let after = &block[key_start + key.len()..];
    let array_start = after.find('[').expect("allowed_dependencies is an array");
    let array_end = after.find(']').expect("allowed_dependencies is an array");
    after[array_start + 1..array_end]
        .split(',')
        .map(|entry| entry.trim().trim_matches('"').to_owned())
        .filter(|entry| !entry.is_empty())
        .collect()
}

#[test]
fn the_manifest_declares_exactly_the_frozen_dependencies() {
    let declared = declared_dependencies();
    assert_eq!(
        declared,
        vec![
            "world-domain",
            "model-client",
            "mcp-client",
            "serde",
            "serde_json",
            "thiserror"
        ],
        "the dependency list is frozen by contract §3 and extended only by JOB-0022"
    );
}

#[test]
fn the_manifest_declares_no_dev_or_build_dependencies() {
    let text = manifest();
    for section in ["[dev-dependencies]", "[build-dependencies]", "[target."] {
        assert!(
            !text.contains(section),
            "`{section}` must not appear: every dependency of this crate is a frozen direct one"
        );
    }
}

#[test]
fn no_forbidden_crate_is_declared() {
    let text = manifest().to_lowercase();
    for forbidden in ["tokio", "reqwest", "rusqlite", "tauri", "rand", "blake3"] {
        assert!(
            !text.contains(&format!("{forbidden} =")),
            "`{forbidden}` is forbidden by contract §3"
        );
    }
}

#[test]
fn this_crate_does_not_reach_into_simulation_or_storage() {
    let text = manifest();
    for forbidden in ["world-sim", "world-store", "world-gen", "app-api"] {
        assert!(
            !text.contains(&format!("{forbidden} =")),
            "`{forbidden}` is outside this crate's boundary: agent-runtime may not read or write \
             world state, it may only route a tool call that someone else executes"
        );
    }
}

#[test]
fn the_boundary_rules_agree_with_the_manifest() {
    let allowed = rules_allowed_dependencies();
    assert_eq!(
        allowed,
        ["mcp-client", "model-client", "world-domain"]
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<BTreeSet<_>>(),
        "docs/dependency-rules.json must keep allowing exactly the path dependencies this crate has"
    );
    for name in declared_dependencies() {
        if name.starts_with("world-") || name == "model-client" || name == "mcp-client" {
            assert!(
                allowed.contains(&name),
                "workspace crate `{name}` was added to the manifest without a matching \
                 allowed_dependencies entry in docs/dependency-rules.json"
            );
        }
    }
}
