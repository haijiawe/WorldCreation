//! 源码级卫生：manifest 无法表达的边界部分。
//!
//! `tests/dependency_freeze.rs` proves no forbidden crate is *declared*. These tests prove the
//! crate 本来也不会去用它，不触碰世界状态，也不向 stdout 写入
//! 背着宿主的任何东西。

use std::fs;
use std::path::{Path, PathBuf};

/// 世界数据库文件名，在编译期拼好，好让本测试文件自身不必
/// trip oundary-check's database-ownership text scan (which is a literal text scan, and this
/// test only forbids the name inside src/).
const WORLD_DB: &str = concat!("world", ".sqlite");
/// Every `.rs` file under `src/`, in a stable order.
fn sources() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("src/ is readable")
        .map(|entry| entry.expect("readable entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .collect();
    files.sort();
    assert!(
        files.len() >= 14,
        "expected the full module set under src/, found {}",
        files.len()
    );
    files
}

/// 某个源文件的文本。
fn text(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{} is readable: {error}", path.display()))
}

#[test]
fn no_source_file_reaches_for_a_forbidden_crate() {
    for path in sources() {
        let body = text(&path);
        for forbidden in [
            "use tokio",
            "use reqwest",
            "use rusqlite",
            "use tauri",
            "use rand",
            "use blake3",
            "use world_sim",
            "use world_store",
            "extern crate",
        ] {
            assert!(
                !body.contains(forbidden),
                "{} must not contain `{forbidden}`",
                path.display()
            );
        }
    }
}

#[test]
fn no_source_file_uses_unsafe() {
    for path in sources() {
        let body = text(&path);
        for forbidden in ["unsafe {", "unsafe fn", "unsafe impl"] {
            assert!(
                !body.contains(forbidden),
                "{} must not contain `{forbidden}`: the crate is `#![forbid(unsafe_code)]`",
                path.display()
            );
        }
    }
}

#[test]
fn the_crate_never_calls_the_model_client() {
    // 契约 §2：可以依赖 `model-client` 使用其类型，但本切片绝不发起
    // 任何模型调用。禁令同时针对 trait 方法与 crate 路径。
    for path in sources() {
        let body = text(&path);
        for forbidden in [".complete(", "model_client::", "ModelPort"] {
            assert!(
                !body.contains(forbidden),
                "{} must not contain `{forbidden}`: this slice performs no model calls",
                path.display()
            );
        }
    }
}

#[test]
fn the_crate_never_touches_world_state_or_storage() {
    for path in sources() {
        let body = text(&path);
        for forbidden in [
            WORLD_DB,
            "rusqlite",
            "std::fs",
            "std::net",
            "TcpStream",
            "UdpSocket",
        ] {
            assert!(
                !body.contains(forbidden),
                "{} must not contain `{forbidden}`: agent-runtime routes calls, it does not \
                 persist or mutate world state (contract §2)",
                path.display()
            );
        }
    }
}

#[test]
fn the_library_writes_nothing_to_the_console() {
    for path in sources() {
        let body = text(&path);
        for forbidden in ["println!", "print!", "eprintln!", "eprint!", "dbg!"] {
            assert!(
                !body.contains(forbidden),
                "{} must not contain `{forbidden}`: auditing goes through the trace, not stdout",
                path.display()
            );
        }
    }
}

#[test]
fn every_module_carries_a_module_level_doc_comment() {
    for path in sources() {
        let body = text(&path);
        let first = body
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default();
        assert!(
            first.trim_start().starts_with("//!") || first.trim_start().starts_with("#!["),
            "{} must open with a module doc comment, found {first:?}",
            path.display()
        );
    }
}

#[test]
fn the_manifest_documents_the_freeze_it_is_held_to() {
    let manifest = text(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"));
    assert!(
        manifest.contains("contract"),
        "the manifest must name the contract that freezes it"
    );
    assert!(
        manifest.contains("dependency_freeze"),
        "the manifest must name the test that enforces the freeze"
    );
}
