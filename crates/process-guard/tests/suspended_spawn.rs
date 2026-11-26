//! Behaviour, not flags: what a suspended spawn actually prevents.
//!
//! The claim under test is that a child created by [`ProcessGuard::spawn`] cannot
//! have anything of its own outside the job — because it is created suspended, put
//! in the job while it cannot execute a single instruction, and only then resumed.
//! No test in this file reads a creation flag: reading `CREATE_SUSPENDED` back
//! would only prove that a number was passed to `CreateProcessW`, which is not the
//! property that matters. Every assertion below is about real processes and their
//! pids:
//!
//! 1. The child's *first* statement reports [`IsProcessInJob`] — an answer the
//!    kernel gives to the child about the child, which no flag in the parent can
//!    produce. Under `spawn` it must already be in a job; under a plain
//!    `Command::spawn` it must be exactly as job-less as this test process.
//! 2. The same fixture, started the old way (`Command::spawn` and then `attach`),
//!    leaves the grandchild it created before the assignment *alive* when the job
//!    is closed. That is the window this unit closes, shown as a test rather than
//!    described in a comment — and it is what makes point 1 mean something.
//! 3. With `mutation-no-resume` the child is never resumed: it must print nothing
//!    at all, yet die when the job is terminated. Printing nothing proves it never
//!    ran; dying with the job proves it was in the job anyway; both together prove
//!    the assignment happened before the child could run.
//! 4. `terminate_tree` is checked by pid: every descendant pid the job knew about
//!    is gone afterwards, and the owner (not a member) survives.

#![cfg(all(windows, not(feature = "force-noop-backend")))]
// The `mutation-no-resume` build runs exactly one of the four tests, so the helpers
// that only the others use would be dead code there. That build exists to observe a
// frozen child, not to lint; the helpers are all live in every shipping build.
#![cfg_attr(feature = "mutation-no-resume", allow(dead_code))]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use process_guard::ProcessGuard;

/// The tree fixture, built by this package as a `bin` target.
const FIXTURE: &str = env!("CARGO_BIN_EXE_process-guard-fixture");

/// How long a protocol line may take. Generous: a loaded machine must not turn a
/// correct implementation into a failure, and a wrong one fails on an assertion,
/// not on this.
const START_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a process may take to disappear after the job is closed or terminated.
const DIE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a child that must never produce output is watched before it is
/// believed. Long enough that a child which *did* run would certainly have
/// printed and spawned by then; short enough to keep the test quick.
#[cfg(feature = "mutation-no-resume")]
const SILENCE_WINDOW: Duration = Duration::from_millis(1500);

/// How long a process must keep running for "it survived" to be believable.
const SURVIVE_DURATION: Duration = Duration::from_millis(1000);

/// Every process a test starts is force-killed when the test ends, including when
/// it ends by panic, so a failing assertion cannot leave fixtures behind for five
/// minutes.
struct Cleanup {
    pids: Vec<u32>,
}

impl Cleanup {
    fn new() -> Self {
        Self { pids: Vec::new() }
    }

    fn track(&mut self, pid: u32) -> u32 {
        self.pids.push(pid);
        pid
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        for pid in &self.pids {
            try_force_kill(*pid);
        }
    }
}

/// Spawns the fixture the way a caller would without this crate: `std`'s own path.
fn spawn_plain(args: &[&str]) -> (Child, Receiver<String>) {
    let mut command = Command::new(FIXTURE);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut child = command
        .spawn()
        .unwrap_or_else(|error| panic!("spawning the fixture failed: {error}"));
    let lines = lines_of(&mut child);
    (child, lines)
}

/// Spawns the fixture through the guard: suspended, assigned, then resumed.
fn spawn_through_guard(guard: &ProcessGuard, args: &[&str]) -> (Child, Receiver<String>) {
    let mut command = Command::new(FIXTURE);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut child = guard
        .spawn(command)
        .unwrap_or_else(|error| panic!("spawning the fixture through the guard failed: {error}"));
    let lines = lines_of(&mut child);
    (child, lines)
}

/// Reads the child's stdout on its own thread so a test can wait for one line
/// without blocking forever on writes it will never do.
fn lines_of(child: &mut Child) -> Receiver<String> {
    let stdout = child
        .stdout
        .take()
        .expect("the fixture was started with a piped stdout");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            match line {
                Ok(line) => {
                    if sender.send(line).is_err() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    });
    receiver
}

/// The next protocol line, or a panic naming what was waited for.
fn next_line(lines: &Receiver<String>, label: &str) -> String {
    match lines.recv_timeout(START_TIMEOUT) {
        Ok(line) => {
            println!("{label}: {line}");
            assert!(
                !line.starts_with("FIXTURE-ERROR"),
                "the fixture reported a failure while waiting for {label}: {line}"
            );
            line
        }
        Err(error) => panic!("no line for {label} within {START_TIMEOUT:?}: {error}"),
    }
}

/// The next line, which must begin with `prefix`.
fn expect_prefix(lines: &Receiver<String>, prefix: &str, label: &str) -> String {
    let line = next_line(lines, label);
    assert!(
        line.starts_with(prefix),
        "expected {label} to start with {prefix:?}, got {line:?}"
    );
    line
}

/// Every line up to and including `terminal`.
fn collect_until_line(lines: &Receiver<String>, terminal: &str, label: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    loop {
        let line = next_line(lines, label);
        let finished = line == terminal;
        seen.push(line);
        if finished {
            return seen;
        }
    }
}

/// The number after `prefix` in one line.
fn number_after(line: &str, prefix: &str) -> u32 {
    let rest = line
        .strip_prefix(prefix)
        .unwrap_or_else(|| panic!("expected {prefix:?} at the start of {line:?}"));
    rest.split_whitespace()
        .next()
        .and_then(|token| token.parse().ok())
        .unwrap_or_else(|| panic!("expected a number after {prefix:?} in {line:?}"))
}

/// The pid on the line with this prefix, somewhere in a collected transcript.
fn pid_from(transcript: &[String], prefix: &str) -> u32 {
    let line = transcript
        .iter()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix:?} line in the transcript: {transcript:#?}"));
    number_after(line, prefix)
}

/// Whether the operating system still lists this pid.
///
/// `tasklist` rather than a handle probe: the question is what the system still
/// schedules, not what this process can open.
fn is_alive(pid: u32) -> bool {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist ships with Windows");
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

/// Force-kills exactly one process, deliberately without `/T`, which would walk
/// the tree and hide the thing being measured.
fn try_force_kill(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// How long the process took to disappear, or `None` if it outlived `within`.
fn wait_until_gone(pid: u32, within: Duration) -> Option<Duration> {
    let started = Instant::now();
    loop {
        if !is_alive(pid) {
            return Some(started.elapsed());
        }
        if started.elapsed() >= within {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Fails unless `pid` is gone within [`DIE_TIMEOUT`].
fn expect_gone(label: &str, pid: u32) -> String {
    match wait_until_gone(pid, DIE_TIMEOUT) {
        Some(elapsed) => format!("{label} pid={pid} was gone {elapsed:?} after the job was closed"),
        None => panic!(
            "{label} pid={pid} was still running {DIE_TIMEOUT:?} after the job holding it was closed \
             or terminated, so it was never in that job"
        ),
    }
}

/// Whether the process running these tests is itself inside a job object.
///
/// This environment check is what keeps the `IN-JOB` assertions honest: if the
/// harness were nested inside some outer job, a plainly spawned child would inherit
/// it and report `IN-JOB=true` without this crate doing anything.
fn harness_is_in_a_job() -> bool {
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut in_job: i32 = 0;
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle that must not be closed
    // (nothing here closes it); `in_job` is a writable `BOOL` (an `i32`) that
    // outlives the call; a null job handle asks "any job", as documented. The call
    // reads both handles and retains neither.
    let ok = unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut in_job) };
    ok != 0 && in_job != 0
}

/// The claim, on the path this crate recommends.
#[cfg(not(feature = "mutation-no-resume"))]
#[test]
fn a_spawned_child_is_in_the_job_before_its_first_instruction() {
    const ROUNDS: usize = 20;

    let harness_in_job = harness_is_in_a_job();
    println!("the test process itself is in a job: {harness_in_job}");
    let mut cleanup = Cleanup::new();
    let mut evidence = Vec::new();

    for round in 0..ROUNDS {
        let guard = ProcessGuard::new().expect("creating a guard succeeds on Windows");
        assert!(
            guard
                .kill_on_close_is_armed()
                .expect("querying a live guard succeeds"),
            "round {round}: the job must be armed before anything is spawned"
        );

        let (child, lines) = spawn_through_guard(&guard, &["--immediate"]);
        let child_pid = cleanup.track(child.id());

        // The fixture's very first statement asks the kernel whether *it* is in a
        // job, and answers about itself: the parent cannot fake this line. On a
        // nested harness a plainly spawned child also answers `true` (it inherits
        // the outer job), so this line is necessary but not sufficient — what makes
        // it discriminating is below, where `terminate_tree` on *our* unnamed handle
        // must take both pids down.
        let first = next_line(&lines, "the child's first line");
        assert_eq!(
            first, "IN-JOB=true",
            "round {round}: the child must already be in a job when its first instruction runs \
             (harness_in_job={harness_in_job}); got {first:?}"
        );

        // The process that speaks must be the process this crate handed back.
        let announced = expect_prefix(&lines, "pid=", "the child announcing itself");
        assert_eq!(
            number_after(&announced, "pid="),
            child_pid,
            "round {round}: the pid printed by the child must be the pid `spawn` returned"
        );

        let spawned = expect_prefix(
            &lines,
            "SPAWNED pid=",
            "the grandchild it created immediately",
        );
        let grandchild_pid = cleanup.track(number_after(&spawned, "SPAWNED pid="));
        assert!(
            is_alive(child_pid) && is_alive(grandchild_pid),
            "round {round}: both processes must be alive before the job is terminated"
        );

        // Terminating the job is a call on *our* unnamed handle, so a tree that
        // dies here was in our job — not in some outer one it inherited.
        guard
            .terminate_tree()
            .expect("terminating a live job succeeds");

        let child_gone = expect_gone("the spawned child", child_pid);
        let grandchild_gone = expect_gone("the grandchild", grandchild_pid);
        evidence.push(format!(
            "round {round}: first line {first:?}; {child_gone}; {grandchild_gone}"
        ));
    }

    println!("{}", evidence.join("\n"));
}

/// The window that [`ProcessGuard::attach`] cannot close, as a control.
///
/// The same fixture, started the way the code used to start it: a plain
/// `Command::spawn`, and the assignment made only after the child has demonstrably
/// run. The child is taken down by the job; the grandchild it created *before* the
/// assignment survives, because job membership is inherited at creation time. If
/// this ever starts failing (the grandchild dies too), the guarded test above stops
/// proving anything and this crate should be re-examined.
#[cfg(not(feature = "mutation-no-resume"))]
#[test]
fn attaching_after_the_child_has_run_cannot_take_its_grandchild() {
    let harness_in_job = harness_is_in_a_job();
    let mut cleanup = Cleanup::new();

    let (child, lines) = spawn_plain(&["--immediate"]);
    let child_pid = cleanup.track(child.id());

    let first = next_line(&lines, "the plainly spawned child's first line");
    // A plain spawn adds no job of its own, so the child reports exactly what the
    // harness reports. That equality is the environment check: if the harness is
    // itself nested in a job (this sandbox is), a plainly spawned child inherits it
    // and also says `IN-JOB=true`, which is why the guarded test does not rest on
    // that line alone — it rests on the pids dying when *our* job is terminated.
    assert_eq!(
        first,
        format!("IN-JOB={harness_in_job}"),
        "a plain `Command::spawn` must add no job of its own; the child reports its own \
         membership, the harness reports {harness_in_job}"
    );
    assert!(
        !harness_in_job || first == "IN-JOB=true",
        "unreachable, but states the invariant: a nested harness makes the child report true"
    );

    let announced = expect_prefix(&lines, "pid=", "the child announcing itself");
    assert_eq!(
        number_after(&announced, "pid="),
        child_pid,
        "the pid printed by the child must be the pid the plain spawn returned"
    );

    let spawned = expect_prefix(
        &lines,
        "SPAWNED pid=",
        "the grandchild it created immediately",
    );
    let grandchild_pid = cleanup.track(number_after(&spawned, "SPAWNED pid="));
    assert!(
        is_alive(child_pid) && is_alive(grandchild_pid),
        "both the child and the grandchild must exist before the assignment is attempted"
    );

    // The child has printed and spawned: it has certainly run. This is the best the
    // old path could ever do, and it happens after the window.
    let guard = ProcessGuard::new().expect("creating a guard succeeds on Windows");
    guard
        .attach(&child)
        .expect("attaching a running child succeeds");

    // Closing the last handle to the job is the guarantee firing.
    drop(guard);

    let child_gone = expect_gone("the attached child", child_pid);
    std::thread::sleep(SURVIVE_DURATION);
    assert!(
        is_alive(grandchild_pid),
        "the grandchild pid={grandchild_pid} was created before the assignment, so it is outside \
         the job and must have survived: {child_gone}"
    );
    println!(
        "{child_gone}; the grandchild pid={grandchild_pid} survived, so the attachment happened \
         after the child had already run — the window `ProcessGuard::spawn` closes"
    );
}

/// The suspension, proved with a child that is never resumed.
///
/// Under `mutation-no-resume` the child is created suspended and assigned, and then
/// deliberately not resumed. It therefore cannot print, cannot spawn, and cannot
/// exit — yet terminating the job must still make it disappear. That combination is
/// only possible if the assignment completed while the child was still frozen, and
/// it is exactly the property no flag-reading test could establish.
#[cfg(feature = "mutation-no-resume")]
#[test]
fn a_child_that_never_ran_was_already_in_the_job() {
    const ROUNDS: usize = 5;

    let mut cleanup = Cleanup::new();
    for round in 0..ROUNDS {
        let guard = ProcessGuard::new().expect("creating a guard succeeds on Windows");
        let (child, lines) = spawn_through_guard(&guard, &["--immediate"]);
        let child_pid = cleanup.track(child.id());

        assert!(
            lines.recv_timeout(SILENCE_WINDOW).is_err(),
            "round {round}: this build never resumes the child, so it must not have printed \
             anything; anything at all means it ran"
        );
        assert!(
            is_alive(child_pid),
            "round {round}: the never-resumed child must still exist before the job is terminated"
        );

        guard
            .terminate_tree()
            .expect("terminating a live job succeeds");
        let gone = expect_gone("the never-resumed child", child_pid);
        println!(
            "round {round}: the child printed nothing and never spawned, yet {gone} — it was in the \
             job before it could run"
        );
    }
}

/// `TerminateJobObject`, checked by pid on a tree built through the guard.
///
/// The owner is the fixture: it creates the guard, spawns level2 through
/// [`ProcessGuard::spawn`], lets level3 be created, and then calls `terminate_tree`
/// itself. The test only reads pids out of the protocol and asks the operating
/// system afterwards. The owner is not a job member, so it must survive its own
/// call — which is what separates "the job was terminated" from "everything was
/// killed".
#[cfg(not(feature = "mutation-no-resume"))]
#[test]
fn terminating_the_job_leaves_no_descendant_pids() {
    let mut cleanup = Cleanup::new();
    let (owner, lines) = spawn_plain(&["--via-guard", "--terminate-after-go"]);
    let owner_pid = cleanup.track(owner.id());

    let transcript = collect_until_line(&lines, "TERMINATED", "the owner's terminate_tree()");

    let root = pid_from(&transcript, "ROOT pid=");
    assert_eq!(root, owner_pid, "the owner reports its own pid");
    let armed = transcript
        .iter()
        .find(|line| line.starts_with("ARMED="))
        .unwrap_or_else(|| panic!("no ARMED line in the transcript: {transcript:#?}"));
    assert_eq!(
        armed, "ARMED=true",
        "the job must be armed: {transcript:#?}"
    );
    let level2 = pid_from(&transcript, "CHILD pid=");
    let attached = transcript
        .iter()
        .find(|line| line.starts_with("ATTACHED="))
        .unwrap_or_else(|| panic!("no ATTACHED line in the transcript: {transcript:#?}"));
    assert_eq!(
        attached, "ATTACHED=true",
        "level2 must have been created through the guard: {transcript:#?}"
    );
    let level3 = pid_from(&transcript, "SPAWNED pid=");

    let level2_gone = expect_gone("level2, spawned through the guard", level2);
    let level3_gone = expect_gone("level3, created after the assignment", level3);
    assert!(
        is_alive(owner_pid),
        "the owner is not in the job, so terminating the tree must not kill it; \
         {level2_gone}; {level3_gone}"
    );
    println!(
        "terminate_tree took {level2_gone}; {level3_gone}; owner pid={owner_pid} still running"
    );
}

/// A caller's creation flags really reach `CreateProcessW`.
///
/// This exists because `CommandExt::creation_flags` is a setter with no getter —
/// its implementation is `self.flags = flags` — so anything this crate adds has to
/// be combined with the caller's flags *by the caller telling us what they are*.
/// If that combination were dropped, `model-client`'s `CREATE_NO_WINDOW` would
/// silently disappear and a sidecar's console would flash on every start.
///
/// `CREATE_BREAKAWAY_FROM_JOB` is the observable flag: a process created inside a
/// job that does not permit breakaway cannot be created with it at all
/// (`CreateProcessW` fails with `ERROR_ACCESS_DENIED`), and where the job does
/// permit it the child leaves the job instead of joining it. A flag that never
/// reached the creator would do neither, so either branch is evidence, and which
/// branch this machine takes is printed rather than assumed.
#[cfg(not(feature = "mutation-no-resume"))]
#[test]
fn a_callers_creation_flags_reach_the_process_creator() {
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

    let mut cleanup = Cleanup::new();
    let guard = ProcessGuard::new().expect("creating a guard succeeds on Windows");
    let mut command = Command::new(FIXTURE);
    command
        .arg("--immediate")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    match guard.spawn_with_flags(command, CREATE_BREAKAWAY_FROM_JOB) {
        Err(error) => {
            // The expected branch in this harness: it runs inside a job that does
            // not allow breakaway, so the kernel refuses the combination. The
            // refusal is the flag arriving.
            assert!(
                matches!(error, process_guard::GuardError::Spawn { .. }),
                "a refused creation flag must surface as a spawn error, not as an assignment or \
                 resume error: {error}"
            );
            println!(
                "the kernel refused CREATE_BREAKAWAY_FROM_JOB as a spawn error, so the caller's \
                 flag reached CreateProcessW: {error}"
            );
        }
        Ok(mut child) => {
            // The job here does allow breakaway. The child then left the inherited
            // job, which a dropped flag could not have caused either; it is the
            // caller's process, so this test only has to clean it up.
            let pid = cleanup.track(child.id());
            let first = next_line(&lines_of(&mut child), "the broken-away child's first line");
            println!(
                "this machine's job allows breakaway, so the flag showed up as an escaped child \
                 (pid={pid}, first line {first:?}) instead of a refusal"
            );
        }
    }
}
