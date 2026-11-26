//! What the crate promises on a platform that has no kill-on-close mechanism.
//!
//! Two separate claims are checked here:
//!
//! 1. **It builds and its API is the same everywhere.** A caller does not have to
//!    `cfg` its own code, only its expectations.
//! 2. **It does not pretend.** On the honest no-op backend `attach` succeeds and
//!    then kills nothing: the child is still running afterwards, and
//!    `kill_on_close_is_armed` says `false`. A no-op that quietly killed the
//!    child would be worse than no crate at all, because it would look like
//!    protection in a test and be absent in a crash.
//!
//! Claim 2 is testable on this Windows machine thanks to the
//! `force-noop-backend` feature, which compiles the no-op backend here on
//! purpose. On a genuinely non-Windows host the same test runs without the
//! feature; it is compiled from the same source either way, which is the point of
//! writing it with `cfg` instead of by hand for one platform.

// Only the no-op test spawns anything, and on the real Windows backend that
// test is not compiled at all; the workspace lints `-D warnings`.
#[cfg(any(not(windows), feature = "force-noop-backend"))]
use std::process::{Child, Command, Stdio};

use process_guard::{PLATFORM_GUARDS_ON_CLOSE, ProcessGuard};

/// A child that will still be running when the assertions get to it.
///
/// Gated on the same condition as the test that uses it: on the real Windows
/// backend this helper would be dead code, and the workspace lints `-D warnings`.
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

/// A child that will still be running when the assertions get to it.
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

/// Whether the operating system still lists this pid.
#[cfg(all(windows, feature = "force-noop-backend"))]
fn is_alive(pid: u32) -> bool {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist ships with Windows");
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

/// Whether the operating system still lists this pid.
///
/// `kill -0` asks the kernel whether the process exists without signalling it.
#[cfg(not(windows))]
fn is_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The public constant must describe the backend that was actually compiled,
/// not the platform the crate is being read on.
#[test]
fn the_platform_constant_describes_this_build() {
    assert_eq!(
        PLATFORM_GUARDS_ON_CLOSE,
        cfg!(windows) && !cfg!(feature = "force-noop-backend"),
        "callers branch on this constant; it must be the truth about this build"
    );
}

/// Creating a guard, asking what it promises, and terminating a tree it holds
/// must all be safe operations that never panic and never lie about the answer.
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
    // Terminating a job that holds nothing is legal and must not fail; on the
    // no-op backend it must also succeed, because "nothing to do" is not an error.
    guard
        .terminate_tree()
        .expect("terminating an empty guard is not an error");
}

// This build is the no-op one by construction, which is a property of the build
// rather than of a run, so the compiler checks it instead of a runtime assertion
// that could only ever compare a constant with itself.
#[cfg(any(not(windows), feature = "force-noop-backend"))]
const _: () = assert!(
    !PLATFORM_GUARDS_ON_CLOSE,
    "the no-op backend must never be compiled into a build that guards on close"
);

/// The honest no-op: the child is accepted, and nothing whatsoever happens to it.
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

    // The claim: after an "armed" attach and a "successful" terminate, the child
    // is untouched. A no-op that had killed it would be indistinguishable from
    // real protection in a test, and absent in a crash.
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        is_alive(pid),
        "the no-op backend must not kill the child: it never promised to, and \
         pretending would hide the missing guarantee"
    );

    let _ = child.kill();
    let _ = child.wait();
}
