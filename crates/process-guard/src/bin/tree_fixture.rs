//! A small process *tree* used to prove what a guard does when its owner dies.
//!
//! This is a test fixture, not a product binary. `tests/process_tree.rs` starts
//! it as the "owner", reads the pids it announces on stdout, force-kills an
//! ancestor with `taskkill /F`, and then asks the operating system which
//! processes are still alive. Everything here exists so that the experiment can
//! be read off real processes with real pids rather than off a mock.
//!
//! # The tree it builds
//!
//! `owner (this process) → level2 → level3`
//!
//! Three levels on purpose: a guard that only kills its direct child would still
//! pass a two-level experiment, and the sidecar is free to spawn workers of its
//! own. Job membership is inherited, so `level3` is in the job only because
//! `level2` was in it *before* `level3` was created — which is why the owner
//! sends `GO` only after it has assigned `level2` to the job.
//!
//! # Wire protocol
//!
//! One event per line on stdout, each flushed immediately (the tests read them
//! through a pipe and must not wait for a buffer to fill):
//!
//! ```text
//! ROOT pid=<pid>            owner: this process
//! ARMED=<true|false|not-requested>
//!                           owner: the kernel's answer to "is kill-on-close on"
//! CHILD pid=<pid>           owner: the process it just spawned (= level2)
//! ATTACHED=<true|false>     owner: whether the assignment to the job happened
//! GO                        owner: level2 may now create level3
//! IN-JOB=<true|false>       a process started with --immediate: whether it was
//!                           already in a job at its first instruction
//! pid=<pid> depth=<n>       every process in the tree, including level3
//! SPAWNED pid=<pid> depth=<n>
//!                           level2: the process it just created
//! EARLY-CLOSE               owner: about to close the job handle on purpose
//! JOB-CLOSED                owner: the handle is closed, the owner is still alive
//! TERMINATED                owner: terminate_tree() returned, the tree must be gone
//! FIXTURE-ERROR <text>      something failed; the process exits 90
//! ```
//!
//! # The four ways to start it
//!
//! * no flag: the default owner described above (`Command::spawn`, then
//!   `attach`).
//! * `--via-guard`: the same owner, but level2 is created through
//!   [`ProcessGuard::spawn`] — suspended, assigned, resumed — instead of being
//!   spawned and then attached.
//! * `--terminate-after-go`: the owner calls `terminate_tree()` once its tree is
//!   at full depth, reports `TERMINATED` and stays alive, so a test can check
//!   which pids the job call took down and which it did not.
//! * `--immediate`: not an owner at all. It announces itself and creates a child
//!   as fast as it can, with no handshake, which is the behaviour a suspension has
//!   to keep inside the job.
//!
//! Every process then sleeps for [`LIFETIME`], which only the tests end: a
//! process that exited on its own would make the negative control lie.

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use process_guard::ProcessGuard;

/// How long each process waits to be killed. Longer than any test run, short
/// enough that a leaked fixture cannot outlive the developer's patience: the
/// tests clean up after themselves, this is the backstop.
const LIFETIME: Duration = Duration::from_secs(300);

/// Grace period between `EARLY-CLOSE` and closing the handle, so the test can
/// observe the tree alive *before* the job goes away.
const BEFORE_EARLY_CLOSE: Duration = Duration::from_millis(500);

/// Grace period between `GO` and `terminate_tree()`, so the tree exists at full
/// depth — and its pids are on their way to the test — before it is killed.
const BEFORE_TERMINATE: Duration = Duration::from_millis(1500);

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.iter().any(|argument| argument == "--immediate") {
        immediate();
        return;
    }
    match depth_argument(&arguments) {
        Some(depth) => descendant(depth),
        None => owner(&arguments),
    }
}

/// Reads `--descendant <n>`, if present.
fn depth_argument(arguments: &[String]) -> Option<u32> {
    arguments
        .windows(2)
        .find(|pair| pair[0] == "--descendant")
        .and_then(|pair| pair[1].parse().ok())
}

/// The process that owns the guard: spawns level2, puts it in the job, then
/// waits to be force-killed (or to be asked to close the job early).
fn owner(arguments: &[String]) {
    // `--no-job` is the negative control: the identical tree, built by identical
    // code, with no job object anywhere. If the descendants die without it too,
    // the experiment has proved nothing and the control is what says so.
    let wants_job = !arguments.iter().any(|argument| argument == "--no-job");
    let closes_early = arguments
        .iter()
        .any(|argument| argument == "--close-job-early");
    let via_guard = arguments.iter().any(|argument| argument == "--via-guard");
    let terminates_after_go = arguments
        .iter()
        .any(|argument| argument == "--terminate-after-go");

    if via_guard && !wants_job {
        fail("--via-guard needs the job object, so it cannot be combined with --no-job");
    }

    emit(&format!("ROOT pid={}", std::process::id()));

    let guard = if wants_job {
        let guard = ProcessGuard::new()
            .unwrap_or_else(|error| fail(&format!("creating the guard failed: {error}")));
        let armed = guard
            .kill_on_close_is_armed()
            .unwrap_or_else(|error| fail(&format!("querying the guard failed: {error}")));
        emit(&format!("ARMED={armed}"));
        Some(guard)
    } else {
        emit("ARMED=not-requested");
        None
    };

    // The command for level2, built the same way on both paths so that the only
    // difference between them is *how* the process is created.
    let mut command = Command::new(current_exe());
    command
        .args(["--descendant", "2"])
        // Piped in *and* out: the owner must be able to tell level2 when the job
        // assignment is done, and level2's own output must reach the test through
        // the owner's stdout so one pipe carries the whole protocol.
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());

    // Left running on purpose: this child *is* the tree under test, and the test
    // kills it. Waiting for it here would mean waiting for the experiment to end.
    #[allow(clippy::zombie_processes)]
    let mut child = match guard.as_ref() {
        // The path the crate recommends: level2 is created suspended, assigned
        // while it cannot run, then resumed, so nothing it starts can be outside
        // the job.
        Some(guard) if via_guard => guard.spawn(command).unwrap_or_else(|error| {
            fail(&format!(
                "spawning level2 through the guard failed: {error}"
            ))
        }),
        _ => command
            .spawn()
            .unwrap_or_else(|error| fail(&format!("spawning level2 failed: {error}"))),
    };
    emit(&format!("CHILD pid={}", child.id()));

    let attached = if via_guard {
        // `ProcessGuard::spawn` has already done the assignment, and did it before
        // the child could execute anything, so there is nothing left to attach.
        true
    } else {
        match guard.as_ref() {
            Some(guard) => match guard.attach(&child) {
                Ok(()) => true,
                Err(error) => fail(&format!("assigning level2 to the job failed: {error}")),
            },
            None => false,
        }
    };
    emit(&format!("ATTACHED={attached}"));

    // Only now may level2 spawn level3: job membership is inherited at creation
    // time, so a level3 created before the assignment would be born outside the
    // job and survive a kill that ought to have taken it.
    if let Some(mut go_ahead) = child.stdin.take() {
        let _ = writeln!(go_ahead, "go");
    }
    emit("GO");

    if terminates_after_go {
        let guard = guard
            .as_ref()
            .unwrap_or_else(|| fail("--terminate-after-go needs a job object"));
        // Give the tree time to reach full depth first, so the test has already
        // recorded every pid it is about to check afterwards.
        std::thread::sleep(BEFORE_TERMINATE);
        guard
            .terminate_tree()
            .unwrap_or_else(|error| fail(&format!("terminating the tree failed: {error}")));
        emit("TERMINATED");
    }

    if closes_early {
        // Mutation 2: close the job handle while the owner stays alive. The
        // owner is not in the job (only its child is), so the owner must survive
        // while the tree it put in the job dies.
        std::thread::sleep(BEFORE_EARLY_CLOSE);
        emit("EARLY-CLOSE");
        // On the real backend this closes the job handle and kills the tree; on
        // the no-op backend `Guard` has no destructor at all, which is the whole
        // meaning of that backend, so the call is kept and the lint silenced.
        #[allow(clippy::drop_non_drop)]
        drop(guard);
        emit("JOB-CLOSED");
    }

    std::thread::sleep(LIFETIME);
}

/// A descendant: announces itself, and — if it is level2 — creates level3 once
/// the owner says the job assignment is finished.
fn descendant(depth: u32) {
    emit(&format!("pid={} depth={depth}", std::process::id()));

    if depth > 1 {
        let mut go_ahead = String::new();
        let read = std::io::stdin()
            .lock()
            .read_line(&mut go_ahead)
            .unwrap_or_else(|error| fail(&format!("reading the go-ahead failed: {error}")));
        if read == 0 {
            fail("the owner closed the go-ahead pipe before level3 could be created");
        }
        // Same reasoning: level3 exists to be killed by the job, not to be waited on.
        #[allow(clippy::zombie_processes)]
        let child = Command::new(current_exe())
            .args(["--descendant", &(depth - 1).to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|error| fail(&format!("spawning level3 failed: {error}")));
        emit(&format!("SPAWNED pid={} depth={}", child.id(), depth - 1));
    }

    std::thread::sleep(LIFETIME);
}

/// A process that immediately does the thing a suspension has to prevent.
///
/// `IN-JOB` is the first line it ever prints, before it creates anything, so a
/// reader learns whether this process was *already* in a job when its first
/// instruction executed. That is exactly the property `CREATE_SUSPENDED` +
/// assign + resume is supposed to have — and exactly what `Command::spawn` followed
/// by `attach` cannot have, because in that path the first instruction has long
/// since run. The child is then created with no handshake and no delay, which is
/// the race in question.
fn immediate() {
    emit(&format!("IN-JOB={}", process_is_in_a_job()));
    emit(&format!("pid={} depth=2", std::process::id()));
    // Same reasoning as everywhere else in this file: the grandchild exists to be
    // killed by the job, not to be waited on.
    #[allow(clippy::zombie_processes)]
    let child = Command::new(current_exe())
        .args(["--descendant", "1"])
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap_or_else(|error| fail(&format!("spawning the grandchild failed: {error}")));
    emit(&format!("SPAWNED pid={} depth=1", child.id()));
    std::thread::sleep(LIFETIME);
}

/// Whether this process belongs to *any* job object.
///
/// A null job handle asks the kernel "is this process in any job at all", which is
/// a question a process can answer about itself without knowing the job's name —
/// and our job is deliberately unnamed, so this is the only way to ask.
fn process_is_in_a_job() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::JobObjects::IsProcessInJob;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let mut in_job: i32 = 0;
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle for this process that
        // must not be closed (so nothing here closes it); `in_job` is a writable
        // `BOOL`, which is an `i32`, and it outlives the call; a null job handle
        // means "any job", as the API documents. Both handles are pseudo-handles
        // the call only reads, and it retains neither.
        let ok = unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut in_job) };
        ok != 0 && in_job != 0
    }

    #[cfg(not(windows))]
    {
        // No job objects exist here, so the honest answer is "no", and the crate's
        // no-op backend says the same.
        false
    }
}

/// The executable that is running right now.
fn current_exe() -> std::path::PathBuf {
    std::env::current_exe()
        .unwrap_or_else(|error| fail(&format!("locating this executable failed: {error}")))
}

/// Prints one protocol line and flushes it, so a reader behind a pipe sees it now.
fn emit(line: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

/// Reports the failure on the protocol channel and exits, so a test that is
/// waiting for a pid fails with an explanation instead of timing out.
fn fail(message: &str) -> ! {
    emit(&format!("FIXTURE-ERROR {message}"));
    std::process::exit(90);
}
