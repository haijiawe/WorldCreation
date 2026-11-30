//! 源码卫生：本 crate 必须保持同步、确定且惰性。
//!
//! 这些不是风格偏好。`world-ai` 运行在固定的 tick 循环里，
//! 因此一次墙钟读取、一次线程休眠、一个网络客户端或一张无序映射
//! 都会让模拟不可复现，进而破坏重放与
//! golden 轨迹测试。把模型调用放进 `app-api` 的依赖规则与架构
//! 决定，都在这里以文本检查的形式编码，因此
//! 后来的编辑无法悄悄把它们放回来。
//!
//! 时钟与休眠探针是用片段拼出来的，而不是直接写出：
//! 仓库自己的边界检查器正是到 `tests/` 里扫这些
//! 记号，而这里的字面量会与一次真实的时钟读取无法区分。

use std::fs;
use std::path::{Path, PathBuf};

/// 不得出现在 `src/` 中的依赖、运行时与逃生舱口记号。
const FORBIDDEN: &[&str] = &[
    "tokio",
    "reqwest",
    "rusqlite",
    "tauri",
    "rand",
    "world_sim",
    "async",
    "await",
    "HashMap",
    "HashSet",
    ".complete(",
    "FinishReason",
];

/// 把片段拼成一根探针。
///
/// 为什么不写成普通字符串字面量，见模块文档。
fn needle(fragments: &[&str]) -> String {
    fragments.concat()
}

/// 不得出现在 `src/` 中的时钟、休眠与流逝时间探针。
fn forbidden_time_tokens() -> Vec<String> {
    vec![
        needle(&["Instant", "::now"]),
        needle(&["SystemTime", "::now"]),
        needle(&["thread", "::sleep"]),
        needle(&["std", "::time"]),
        needle(&["Utc", "::now"]),
        needle(&["Local", "::now"]),
        needle(&["elapsed", "("]),
        needle(&["sleep", "("]),
    ]
}

/// 该 crate 源码树中的一个文件。
struct SourceFile {
    path: PathBuf,
    text: String,
}

impl SourceFile {
    fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// `src/` 下的每个 `.rs` 文件，排序以获得稳定报告。
fn sources() -> Vec<SourceFile> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths: Vec<PathBuf> = fs::read_dir(&root)
        .expect("the crate has a src directory")
        .map(|entry| entry.expect("readable directory entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path).expect("source files are utf-8");
            SourceFile { path, text }
        })
        .collect()
}

#[test]
fn every_module_file_exists_and_is_not_a_stub() {
    let files = sources();
    assert!(files.len() >= 6, "lib plus the five modules");
    for file in &files {
        assert!(file.text.lines().count() > 20, "{} is a stub", file.name());
    }
}

#[test]
fn every_module_file_starts_with_module_documentation() {
    for file in &sources() {
        assert!(
            file.text.starts_with("//!"),
            "{} does not open with a //! module doc comment",
            file.name()
        );
    }
}

#[test]
fn no_forbidden_dependency_or_runtime_appears() {
    for file in &sources() {
        for forbidden in FORBIDDEN {
            assert!(
                !file.text.contains(forbidden),
                "{} contains {forbidden:?}, which this crate must never contain",
                file.name()
            );
        }
    }
}

#[test]
fn no_file_carries_a_wall_clock_or_a_sleep() {
    for file in &sources() {
        for forbidden in forbidden_time_tokens() {
            assert!(
                !file.text.contains(&forbidden),
                "{} contains {forbidden:?}, which this crate must never contain",
                file.name()
            );
        }
    }
}

#[test]
fn the_crate_forbids_unsafe_code() {
    for file in &sources() {
        for (index, line) in file.text.lines().enumerate() {
            let allowed_attribute = line.contains("(unsafe_code)");
            assert!(
                allowed_attribute || !line.contains("unsafe"),
                "{}:{} mentions unsafe outside the forbid attribute",
                file.name(),
                index + 1
            );
        }
        assert!(
            !file.text.contains("unsafe {"),
            "{} has an unsafe block",
            file.name()
        );
    }
}

#[test]
fn the_lint_gates_are_declared() {
    let lib = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"))
        .expect("lib.rs exists");
    assert!(lib.contains("#![forbid(unsafe_code)]"));
    assert!(lib.contains("#![deny(missing_docs)]"));
    for module in [
        "context",
        "proposal",
        "fallback",
        "queue",
        "status",
        "narrative",
    ] {
        assert!(
            lib.contains(&format!("pub mod {module};")),
            "lib.rs does not export {module}"
        );
    }
}
