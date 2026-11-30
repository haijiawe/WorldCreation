//! 集成测试共用的辅助函数。
//!
//! 这里的一切都与本 crate 随附的 *fixture* 服务器（一个真实子进程，
//! 由 `src/bin/fake_mcp_server.rs` 构建）有关，也与「靠等待而不靠猜」有关：这些测试里的
//! 每次等待都有上界并会重新检查条件，因此慢机器只会让测试更慢，
//! 而不会让它更不稳定。

#![allow(dead_code)]

use mcp_client::{McpClient, ServerSpec};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 这些测试中任何一次等待在被判失败之前允许花费的最长时间。
pub const PATIENCE: Duration = Duration::from_secs(20);

/// 有界等待重新查看的间隔。
pub const TICK: Duration = Duration::from_millis(10);

/// 本次测试运行中 cargo 构建出的 fixture 服务器可执行文件。
///
/// 用 `[[bin]]` 目标而不是 example，因为 cargo 会在此处给出它的名字，也因为
/// `--all-targets` 会构建它：这样没有哪个测试需要知道包的私有目标目录。
pub fn fixture_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-mcp-server"))
}

/// fixture 所在的目录：用作服务器的工作目录。
pub fn fixture_dir() -> PathBuf {
    fixture_exe()
        .parent()
        .expect("a built binary has a parent directory")
        .to_path_buf()
}

/// 一个以 `mode` 启动 fixture 的 spec。
pub fn spec(mode: &str) -> ServerSpec {
    ServerSpec::new(fixture_exe(), fixture_dir())
        .with_arguments(["--mode".to_owned(), mode.to_owned()])
}

/// 一个用于预期能挺过握手的那种模式的 spec。
pub fn start(mode: &str) -> McpClient {
    McpClient::start(spec(mode)).expect("the fixture handshakes")
}

/// 等到 `condition` 成立，或在 [`PATIENCE`] 耗尽后让测试失败。
pub fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        std::thread::sleep(TICK);
    }
    panic!("waited {PATIENCE:?} for {what} and it never happened");
}

/// 一个进程 id 是否仍在运行，向操作系统询问而不是凭猜测。
///
/// Windows 通过 `tasklist` 作答，其输出按整词与该 id 匹配，
/// 使检查不依赖控制台语言。其它平台使用 `kill -0`。
pub fn process_is_running(pid: u32) -> bool {
    if cfg!(windows) {
        let filter = format!("PID eq {pid}");
        let Ok(output) = std::process::Command::new("tasklist")
            .args(["/FI", &filter, "/NH"])
            .output()
        else {
            // 这个检查做不成。说「已经没了」会让僵尸进程看起来像通过，因此
            // 如实告诉调用方：未知按「仍在运行」计，断言因此失败。
            return true;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        text.split(|character: char| !character.is_ascii_alphanumeric())
            .any(|token| token == pid.to_string())
    } else {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .map(|status| status.success())
            .unwrap_or(true)
    }
}
