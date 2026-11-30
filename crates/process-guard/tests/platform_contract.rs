//! 本 crate 在一个不具备 kill-on-close 机制的平台上承诺什么。
//!
//! 这里检查两条彼此独立的声明：
//!
//! 1. **它能构建，且 API 在各处都相同。** 调用方不必为自己的代码写 `cfg`，
//!    只需为自己的期望写。
//! 2. **它不假装。** 在诚实的 no-op 后端上，`attach` 成功但随后什么都不杀：
//!    子进程之后仍在运行，而
//!    `kill_on_close_is_armed` 回答 `false`。一个悄悄杀掉子进程的 no-op
//!    比没有这个 crate 更糟，因为它在测试里看起来像
//!    保护，却在崩溃时形同虚设。
//!
//! 得益于 `force-noop-backend` 特性（它刻意在这台 Windows 机器上编译 no-op 后端），
//! 声明 2 是可测的。在真正的非 Windows 主机上，同样的测试
//! 会在不带该特性的情况下运行；两种情形下它都由同一份源码编译而成，
//! 这正是用 `cfg` 写它、而不是为某个平台手写一份的意义。

//! 只有 no-op 测试会 spawn 东西，而在真实的 Windows 后端上那个
//! 测试根本不会被编译；工作区使用 `-D warnings` 进行 lint。
#[cfg(any(not(windows), feature = "force-noop-backend"))]
use std::process::{Child, Command, Stdio};

use process_guard::{PLATFORM_GUARDS_ON_CLOSE, ProcessGuard};

/// 一个在断言跑到它那里时仍在运行的子进程。
///
/// 与使用它的测试受相同条件约束：在真实的 Windows
/// 后端上这个辅助函数会成为死代码，而工作区使用 `-D warnings` 进行 lint。
#[cfg(all(windows, feature = "force-noop-backend"))]
fn long_running_child() -> Child {
    Command::new("cmd")
        .args(["/C", "ping -n 20 127.0.0.1 >nul"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("cmd ships with Windows")
}

/// 一个在断言跑到它那里时仍在运行的子进程。
#[cfg(not(windows))]
fn long_running_child() -> Child {
    Command::new("sleep")
        .arg("20")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("sleep is part of the base system")
}

/// 操作系统是否仍然列出该 pid。
#[cfg(all(windows, feature = "force-noop-backend"))]
fn is_alive(pid: u32) -> bool {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist ships with Windows");
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

/// 操作系统是否仍然列出该 pid。
///
/// `kill -0` 向内核询问进程是否存在，而不向它发信号。
#[cfg(not(windows))]
fn is_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// 公开常量必须描述实际被编译进来的后端，
/// 而不是读到本 crate 时所处的平台。
#[test]
fn the_platform_constant_describes_this_build() {
    assert_eq!(
        PLATFORM_GUARDS_ON_CLOSE,
        cfg!(windows) && !cfg!(feature = "force-noop-backend"),
        "callers branch on this constant; it must be the truth about this build"
    );
}

/// 创建守卫、询问它承诺什么、以及终止它持有的树，
/// 都必须是安全操作，绝不 panic，也绝不在答案上撒谎。
#[test]
fn a_guard_answers_whether_it_promises_anything() {
    let guard = ProcessGuard::new().expect("creating a guard never fails on a supported platform");
    let armed = guard
        .kill_on_close_is_armed()
        .expect("reading the guard's state never fails");
    let expected = cfg!(windows)
        && !cfg!(feature = "force-noop-backend")
        && !cfg!(feature = "mutation-no-kill-on-close");
    assert_eq!(
        armed, expected,
        "kill_on_close_is_armed must be the operating system's answer, so it is false exactly \
         when this build cannot protect anything"
    );
    // 终止一个什么都没持有的 job 是合法的，且不得失败；在
    // no-op 后端上它同样必须成功，因为「无事可做」不是错误。
    guard
        .terminate_tree()
        .expect("terminating an empty guard is not an error");
}

// 本次构建按构造就是 no-op 那一个，这是构建的性质
// 而不是某次运行的性质，因此由编译器来检查它，而不是由一条
// 只能拿常量与自身比较的运行时断言来检查。
#[cfg(any(not(windows), feature = "force-noop-backend"))]
const _: () = assert!(
    !PLATFORM_GUARDS_ON_CLOSE,
    "the no-op backend must never be compiled into a build that guards on close"
);

/// 诚实的 no-op：子进程被接受，而它身上什么也没有发生。
#[cfg(any(not(windows), feature = "force-noop-backend"))]
#[test]
fn the_noop_backend_accepts_the_child_and_protects_nothing() {
    let guard = ProcessGuard::new().expect("the no-op backend never fails to create");
    let mut child = long_running_child();
    let pid = child.id();
    assert!(is_alive(pid), "the child must be running before the test");

    guard
        .attach(&child)
        .expect("the no-op backend accepts the child so callers need no cfg");
    assert!(
        !guard
            .kill_on_close_is_armed()
            .expect("the no-op backend answers rather than failing"),
        "the no-op backend must never claim kill-on-close is armed"
    );
    guard
        .terminate_tree()
        .expect("the no-op backend reports success because it has nothing to terminate");

    // 主张：在一次「已武装」的 attach 与一次「成功」的终止之后，子进程
    // 毫发无损。一个杀掉了它的 no-op 在测试里会与
    // 真正的保护无法区分，却在崩溃时缺席。
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        is_alive(pid),
        "the no-op backend must not kill the child: it never promised to, and \
         pretending would hide the missing guarantee"
    );

    let _ = child.kill();
    let _ = child.wait();
}
