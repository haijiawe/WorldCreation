//! 宿主自身测试用的夹具。
//!
//! 宿主是命令管道：在没有活的 webview 时它能被测试的内容，
//! argument merging, correlation-id stamping, log/exit contracts, and reporting the
//! 就是 `app_api` 返回的错误。那些只需要一个 app-data 目录，别的都不要——一个
//! 带种子的世界属于 `app_api` 的测试，那里才有 catalog 与投影
//! workspace 所在的地方。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 一个会自我删除的临时 app 数据目录。
///
/// 以测试命名，使失败后残留的目录可追溯，并
/// 加上 pid 与计数器后缀，使并行的测试二进制永不碰撞。
#[derive(Debug)]
pub struct TempDataDir {
    path: PathBuf,
}

impl TempDataDir {
    /// 为 `label` 创建一个空的数据目录。
    pub fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = format!(
            "studio-host-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create the temporary data dir");
        Self { path }
    }

    /// 宿主将会拿到的数据目录。
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        // 尽力而为：泄漏的临时目录不得让刚刚通过的测试失败。
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
