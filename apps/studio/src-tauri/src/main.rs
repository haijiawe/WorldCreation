//! 进程入口点。
//!
//! 所有工作都放在 library crate 里，好让宿主保持可测，也为了让未来的
//! 移动端入口能复用它。本文件只把启动失败
//! 翻译成清晰的报错和非零退出码：一个无法显示
//! 窗口的桌面应用必须是显式失败，绝不是一个静默卡住的进程。
#![cfg_attr(
    all(windows, not(debug_assertions), not(feature = "console")),
    windows_subsystem = "windows"
)]

fn main() {
    if let Err(err) = studio_host_lib::run() {
        // stderr (visible in debug/console builds) + non-zero exit.
        eprintln!("studio: fatal: {err}");
        std::process::exit(studio_host_lib::EXIT_WINDOW_FAILURE);
    }
}
