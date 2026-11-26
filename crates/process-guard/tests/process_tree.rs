//! The experiment that is the whole point of this crate: a real three-level
//! process tree, a real `taskkill /F` on its owner, and the operating system's
//! own answer about who is still running.
//!
//! Nothing here is mocked. `taskkill` is the same force-kill a user or an
//! installer would reach for; `tasklist` is the same tool `Task Manager` uses;
//! the pids come from the processes themselves. The tests fail if the
//! observation disagrees with the claim, and they print both pids and both
//! observations so a reader can check the transcript instead of trusting a green
//! dot.
//!
//! # Why the negative control is not optional
//!
//! "The grandchild was gone afterwards" is the easiest false positive in this
//! class of work: a fixture that crashes, a shell that execs, a child that
//! noticed its stdin closed — all of them look exactly like a working guard.
//! `without_a_job_the_tree_outlives_its_owner` builds the *same* tree with the
//! *same* code and no job object at all, and asserts the descendants are still
//! running afterwards. Only the pair of tests means anything; that is also why
//! `--no-job` exists in the fixture rather than a hand-made tree.
//!
//! # The mutation builds
//!
//! * `--features mutation-no-kill-on-close` creates the job object but leaves the
//!   flag off. The guarded test is replaced by one that asserts the tree
//!   *survives*: if the tree died anyway, the flag was never what killed it.
//! * `closing_the_job_handle_early_kills_the_tree_but_not_its_owner` closes the
//!   handle while the owner is alive: the tree must die, the owner must not.
//!
//! Both mutations are cargo features or explicit fixture flags, so they are
//! re-runnable years from now instead of being a paragraph about a patch that was
//! once applied by hand.

#![cfg(windows)]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// The fixture binary cargo built next to this test binary.
const FIXTURE: &str = env!("CARGO_BIN_EXE_process-guard-fixture");

/// Ceiling for "the tree announced all three of its pids". Generous: the value
/// only bounds a hang, it is not a timing assertion.
const START_TIMEOUT: Duration = Duration::from_secs(60);

/// Ceiling for "the kernel finished killing what the job held". A handle close
/// kills synchronously, so this only bounds a hang.
const DIE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a surviving process must still be there for the negative control and
/// the mutations to count as "it survived". Three orders of magnitude longer than
/// the observed kill latency of the guarded case, and short enough to keep the
/// suite usable.
const SURVIVE_DURATION: Duration = Duration::from_secs(3);

/// One running fixture process plus the protocol lines it has printed so far.
struct Experiment {
    root: Child,
    events: Receiver<String>,
    lines: Vec<String>,
    /// Every pid this experiment knows about, for cleanup if a test panics.
    pids: Vec<u32>,
}

impl Experiment {
    fn launch(arguments: &[&str]) -> Self {
        let mut root = Command::new(FIXTURE)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("could not start the fixture {FIXTURE}: {error}"));

        let stdout = root.stdout.take().expect("the fixture's stdout was piped");
        let (sender, events) = mpsc::channel();
        // A reader thread, because the pipe stays open as long as any process in
        // the tree holds it: reading to EOF in the test thread would block until
        // the last process died, which is the thing being measured.
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });

        Self {
            root,
            events,
            lines: Vec::new(),
            pids: Vec::new(),
        }
    }

    fn next_line(&mut self) -> String {
        match self.events.recv_timeout(START_TIMEOUT) {
            Ok(line) => {
                assert!(
                    !line.starts_with("FIXTURE-ERROR"),
                    "the fixture failed: {line}"
                );
                self.lines.push(line.clone());
                line
            }
            Err(error) => panic!(
                "the fixture printed nothing for {START_TIMEOUT:?} ({error}); \\
                 lines so far: {:?}",
                self.lines
            ),
        }
    }

    /// Blocks until the fixture prints a line equal to `needle`.
    ///
    /// Only the guarded test drives the protocol to a specific line, so this is
    /// dead code in the builds that compile that test out (the mutation switch
    /// and the no-op backend).
    #[allow(dead_code)]
    fn wait_for(&mut self, needle: &str) -> String {
        loop {
            let line = self.next_line();
            if line == needle {
                return line;
            }
        }
    }
}

impl Drop for Experiment {
    /// Best effort, and never panics: a test that failed must not leave a
    /// five-minute fixture running on the machine.
    fn drop(&mut self) {
        for pid in self.pids.clone() {
            try_force_kill(pid);
        }
        let _ = self.root.kill();
        let _ = self.root.wait();
    }
}

/// A complete tree: the owner, the two levels below it, and what the guard said
/// about itself before the tree was built.
struct Tree {
    experiment: Experiment,
    /// The fixture process itself: the one that owns the guard and is killed.
    owner: u32,
    /// The process the owner spawned and put in the job ("grandchild" of the task
    /// brief).
    level2: u32,
    /// The process level2 spawned afterwards, which is in the job only by
    /// inheritance — the third level the brief asks about.
    level3: u32,
    /// The raw `ARMED=` token: `true`, `false`, or `not-requested`.
    armed: String,
    attached: bool,
}

impl Tree {
    /// Starts the fixture and waits until every level has announced its pid, so
    /// the experiment begins from a fully built tree instead of from a race.
    fn start(arguments: &[&str]) -> Self {
        let mut experiment = Experiment::launch(arguments);

        let mut owner = None;
        let mut level2 = None;
        let mut level3 = None;
        let mut armed = None;
        let mut attached = None;

        while owner.is_none()
            || level2.is_none()
            || level3.is_none()
            || armed.is_none()
            || attached.is_none()
        {
            let line = experiment.next_line();
            if let Some(rest) = line.strip_prefix("ROOT pid=") {
                owner = Some(parse_pid(rest, &line));
            } else if let Some(rest) = line.strip_prefix("CHILD pid=") {
                level2 = Some(parse_pid(rest, &line));
            } else if let Some(rest) = line.strip_prefix("ARMED=") {
                armed = Some(rest.to_owned());
            } else if let Some(rest) = line.strip_prefix("ATTACHED=") {
                attached = Some(rest == "true");
            } else if let Some((pid, depth)) = parse_announcement(&line) {
                if depth == 2 {
                    // The owner's `CHILD pid=` and level2's own announcement must
                    // agree: otherwise the pid the test kills is not the process
                    // it thinks it is.
                    assert_eq!(
                        level2,
                        Some(pid),
                        "the owner reported a different pid for level2 than level2 announced: {line:?}"
                    );
                } else if depth == 1 {
                    level3 = Some(pid);
                }
            }
        }

        let mut tree = Self {
            owner: owner.expect("the owner announced itself"),
            level2: level2.expect("level2 was spawned"),
            level3: level3.expect("level3 was spawned"),
            armed: armed.expect("the owner reported whether the guard is armed"),
            attached: attached.expect("the owner reported whether it attached level2"),
            experiment,
        };
        tree.experiment
            .pids
            .extend([tree.owner, tree.level2, tree.level3]);
        tree
    }

    /// One line with every pid, for the transcript in `verification.md`.
    fn describe(&self) -> String {
        format!(
            "owner={} level2={} level3={} armed={} attached={}",
            self.owner, self.level2, self.level3, self.armed, self.attached
        )
    }
}

/// Parses the `<digits>` part of a protocol line.
fn parse_pid(text: &str, line: &str) -> u32 {
    text.trim()
        .parse()
        .unwrap_or_else(|error| panic!("expected a pid in {line:?}: {error}"))
}

/// Parses `pid=<n> depth=<d>`.
fn parse_announcement(line: &str) -> Option<(u32, u32)> {
    let rest = line.strip_prefix("pid=")?;
    let mut parts = rest.split_whitespace();
    let pid = parts.next()?.parse().ok()?;
    let depth = parts.next()?.strip_prefix("depth=")?.parse().ok()?;
    Some((pid, depth))
}

/// Whether the operating system still lists this pid.
///
/// `tasklist` rather than a handle probe: handles prove what this process can
/// open, pids prove what the system still schedules, and the question is the
/// second one.
fn is_alive(pid: u32) -> bool {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist ships with Windows");
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

/// Force-kills exactly one process, deliberately without `/T`.
///
/// `/T` would kill the descendants, which is precisely the thing being measured:
/// the tree must die because of the job object, not because `taskkill` was asked
/// to walk it. Returns the tool's own words for the transcript.
fn force_kill(pid: u32) -> String {
    let output = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output()
        .expect("taskkill ships with Windows");
    assert!(
        output.status.success(),
        "taskkill /F /PID {pid} failed: exit {:?}, stdout={:?}, stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    format!(
        "taskkill /F /PID {pid} -> exit {:?}; stdout={:?} stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    )
}

/// Force-kills if the process is still there; used only for cleanup.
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

/// Fails unless `pid` is gone within [`DIE_TIMEOUT`], and returns the transcript
/// line for it.
fn expect_gone(label: &str, pid: u32) -> String {
    match wait_until_gone(pid, DIE_TIMEOUT) {
        Some(elapsed) => format!("{label} pid={pid} was gone {elapsed:?} after the kill"),
        None => panic!(
            "{label} pid={pid} was still running {DIE_TIMEOUT:?} after its owner was force-killed; \
             the guard did not take the tree down"
        ),
    }
}

/// Fails unless `pid` is still running after [`SURVIVE_DURATION`].
fn expect_alive(label: &str, pid: u32) -> String {
    std::thread::sleep(SURVIVE_DURATION);
    assert!(
        is_alive(pid),
        "{label} pid={pid} was gone {SURVIVE_DURATION:?} after the kill, so the experiment proves \
         nothing about the guard"
    );
    format!("{label} pid={pid} was still running {SURVIVE_DURATION:?} after the kill")
}

/// The control: the same tree, built the same way, with no job object at all.
///
/// If this test ever starts passing as "the descendants died", the guarded test
/// next to it has lost its meaning and the whole crate needs re-examining.
#[test]
fn without_a_job_the_tree_outlives_its_owner() {
    let tree = Tree::start(&["--no-job"]);
    println!("control tree: {}", tree.describe());
    assert_eq!(tree.armed, "not-requested", "no guard was requested");
    assert!(!tree.attached, "nothing may be attached without a guard");
    assert!(
        is_alive(tree.level2) && is_alive(tree.level3),
        "the tree must be complete before the kill: {}",
        tree.describe()
    );

    println!("{}", force_kill(tree.owner));
    println!("{}", expect_gone("owner", tree.owner));

    let level2 = expect_alive("level2", tree.level2);
    let level3 = expect_alive("level3", tree.level3);
    println!("control result: {level2}; {level3}");
}

/// The claim: force-killing the owner takes the whole guarded tree down.
#[cfg(all(
    not(feature = "mutation-no-kill-on-close"),
    not(feature = "force-noop-backend")
))]
#[test]
fn killing_the_owner_takes_the_whole_guarded_tree_down() {
    let tree = Tree::start(&[]);
    println!("guarded tree: {}", tree.describe());
    assert_eq!(
        tree.armed, "true",
        "the kernel must report kill-on-close as armed before the kill means anything"
    );
    assert!(tree.attached, "level2 must be in the job");
    assert!(
        is_alive(tree.level2) && is_alive(tree.level3),
        "the tree must be complete before the kill: {}",
        tree.describe()
    );

    println!("{}", force_kill(tree.owner));
    println!("{}", expect_gone("owner", tree.owner));
    let level2 = expect_gone("level2", tree.level2);
    let level3 = expect_gone("level3", tree.level3);
    println!("guarded result: {level2}; {level3}");
}

/// Mutation 1, or the honest no-op backend: with the flag absent (or with no job
/// object at all) the same tree must survive, which is what makes the guarded
/// test above evidence rather than coincidence.
#[cfg(any(feature = "mutation-no-kill-on-close", feature = "force-noop-backend"))]
#[test]
fn with_the_flag_absent_the_tree_survives_its_owner() {
    let tree = Tree::start(&[]);
    println!("unprotected tree: {}", tree.describe());
    assert_ne!(
        tree.armed, "true",
        "this build must not report kill-on-close as armed"
    );
    assert!(
        is_alive(tree.level2) && is_alive(tree.level3),
        "the tree must be complete before the kill: {}",
        tree.describe()
    );

    println!("{}", force_kill(tree.owner));
    println!("{}", expect_gone("owner", tree.owner));

    let level2 = expect_alive("level2", tree.level2);
    let level3 = expect_alive("level3", tree.level3);
    println!("unprotected result: {level2}; {level3}");
}

/// Mutation 2: closing the job handle while the owner is still alive must kill
/// the tree at once and leave the owner alone.
///
/// This is the mechanism behind the crash case, observed without a crash: the
/// owner is not a job member, so the job going away must not touch it, and the
/// members must die without any help from the owner's own code.
#[cfg(all(
    not(feature = "mutation-no-kill-on-close"),
    not(feature = "force-noop-backend")
))]
#[test]
fn closing_the_job_handle_early_kills_the_tree_but_not_its_owner() {
    let mut tree = Tree::start(&["--close-job-early"]);
    println!("early-close tree: {}", tree.describe());
    assert_eq!(
        tree.armed, "true",
        "the flag must be armed for this mutation"
    );
    assert!(tree.attached, "level2 must be in the job");

    tree.experiment.wait_for("JOB-CLOSED");
    println!("the owner closed the job handle and is still running");

    assert!(
        is_alive(tree.owner),
        "the owner is not in the job, so closing the job must not kill it"
    );
    let level2 = expect_gone("level2", tree.level2);
    let level3 = expect_gone("level3", tree.level3);
    println!("early-close result: {level2}; {level3}");
}
