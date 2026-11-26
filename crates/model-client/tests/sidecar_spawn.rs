//! Real `llama-server` child processes: spawn, argv fidelity, health timeout, stop.
//!
//! Everything here starts an actual operating-system process. The one test that
//! needs the real `llama-server` binary is `#[ignore]`d rather than skipped: a
//! normal run does not count it, and running it explicitly without the
//! environment variables exits with a failure (contract §4.8 forbids reporting a
//! skipped check as a result).
//!
//! The other stand-ins exist because `llama.cpp`'s argument parser is not the
//! thing under test — the *child process plumbing* is:
//!
//! * a recorder compiled on the fly with `rustc` proves that a model path with a
//!   space arrives as exactly one argument (no shell, no re-splitting);
//! * `pwsh` is the briefed stand-in for "a server that never answers `/health`";
//!   it refuses llama.cpp's flags and dies, which exercises the early-exit arm;
//! * a renamed `cmd.exe` that ignores those flags, writes a marker to stderr and
//!   then sleeps exercises the genuine polling timeout, where the child stays
//!   alive and silent on the network, so the timeout diagnostic can be checked
//!   for the child's own words.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use model_client::sidecar::{
    ENV_MODEL_PATH, ENV_SERVER_PATH, SidecarConfig, SidecarError, SidecarHandle,
};

/// Written by the `cmd.exe` stand-in to its stderr, so a timeout can be checked
/// for quoting the child's own last words instead of a generic sentence.
const STDERR_MARKER: &str = "SIDECAR-STDERR-MARKER";

/// A unique directory under the system temp dir, removed when the test ends.
struct Scratch {
    path: PathBuf,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl Scratch {
    fn new(label: &str) -> Self {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "wc-model-client-sidecar-{}-{label}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("create the scratch directory");
        Self { path }
    }

    fn child(&self, relative: &str) -> PathBuf {
        self.path.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A child that was just killed can keep its working directory locked for
        // a moment, and the sleeper tests use the scratch directory as exactly
        // that directory. Retry briefly so a test run does not litter the temp
        // directory with directories it cannot delete; never panic from a drop.
        for _ in 0..5 {
            if std::fs::remove_dir_all(&self.path).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Finds an executable on `PATH`, so tests can name a program rather than hardcode a drive.
fn find_on_path(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|directory| directory.join(exe))
        .find(|candidate| candidate.is_file())
}

/// Waits until `path` can be read and contains `needle`.
///
/// Used to make "the child wrote something to stderr" deterministic: the wait
/// has a generous ceiling and only proves liveness, so no assertion downstream
/// depends on how quickly a process starts on a loaded machine.
fn wait_until_log_contains(path: &Path, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && text.contains(needle)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the stand-in wrote no {needle} into {} within 60 s",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A port nothing is listening on right now.
///
/// Binding port 0 and asking the operating system which port it handed out is
/// the only honest way to pick a free port; there is an unavoidable race between
/// closing the listener and the server binding it, so the caller retries nothing
/// and the test would simply fail loudly if that race were ever lost.
fn unused_loopback_port() -> u16 {
    let listener =
        std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind an ephemeral loopback port");
    let port = listener
        .local_addr()
        .expect("the ephemeral port has an address")
        .port();
    drop(listener);
    port
}

/// A small program that writes its own argument vector to the file named by its
/// last argument, atomically, then stays alive so spawn and stop are observable.
///
/// It is compiled at test time with `rustc` instead of being added to the crate:
/// the workspace builds `-D warnings` with clippy, and a helper binary whose only
/// job is to echo argv does not belong in a model client's public surface.
const RECORDER_SOURCE: &str = r#"
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .last()
        .cloned()
        .expect("the last argument must name the file to write");
    let temporary = format!("{out}.partial");
    let mut file = std::fs::File::create(&temporary).expect("create the recorder output");
    for arg in &args {
        writeln!(file, "{arg}").expect("write one argument per line");
    }
    file.flush().expect("flush the recorder output");
    drop(file);
    std::fs::rename(&temporary, &out).expect("publish the recorder output");
    std::thread::sleep(std::time::Duration::from_secs(30));
}
"#;

/// Compiles [`RECORDER_SOURCE`] inside `directory` and returns the executable path.
fn build_recorder(directory: &Path) -> PathBuf {
    std::fs::create_dir_all(directory).expect("create the recorder directory");
    let source = directory.join("arg_recorder.rs");
    std::fs::write(&source, RECORDER_SOURCE).expect("write the recorder source");
    let exe = directory.join(format!("arg-recorder{}", std::env::consts::EXE_SUFFIX));
    let output = Command::new("rustc")
        .args(["--edition", "2021", "-A", "warnings", "-o"])
        .arg(&exe)
        .arg(&source)
        .output()
        .expect("rustc is required to build the argv recorder for this test");
    assert!(
        output.status.success(),
        "rustc could not build the argv recorder:\n--- stdout ---\n{}\n--- stderr ---\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    exe
}

/// Waits until the recorder published its argument file, then returns one argument per line.
///
/// The recorder publishes with a rename, so a present file is always complete;
/// there is no partially-written state to parse.
fn wait_for_arguments(path: &Path, timeout: Duration) -> Vec<String> {
    let started = Instant::now();
    loop {
        if let Ok(contents) = std::fs::read_to_string(path) {
            let arguments: Vec<String> = contents.lines().map(str::to_owned).collect();
            assert!(
                !arguments.is_empty(),
                "the recorder wrote no arguments to {}",
                path.display()
            );
            return arguments;
        }
        assert!(
            started.elapsed() < timeout,
            "the recorder never wrote its arguments to {}; the child may have died at startup",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether the operating system still has a process with this id.
///
/// Windows-only, and only used to prove that `Drop` really reaped the child: the
/// standard library has no portable way to ask, and spawning `tasklist` is
/// cheaper than adding a dependency for one assertion.
#[cfg(windows)]
fn process_is_alive(pid: u32) -> bool {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist is available on Windows");
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

#[test]
fn spawn_passes_a_model_path_with_a_space_as_one_argument() {
    let scratch = Scratch::new("spaced model");
    // Both the executable's directory and the model's directory contain spaces,
    // which is the combination that breaks naive quoting.
    let recorder = build_recorder(&scratch.child("recorder directory"));
    let model = scratch
        .child("model files")
        .join("llama-3.2-1b-instruct-q8_0.gguf");
    std::fs::create_dir_all(model.parent().expect("the model has a directory"))
        .expect("create the model directory");
    std::fs::write(&model, b"not really a model").expect("write the stand-in model");

    let arguments_out = scratch.child("recorded arguments.txt");
    let mut config = SidecarConfig::new(&recorder, &model);
    // The recorder writes to the file named by its last argument. Carrying that
    // path in extra_args keeps the assertion exact: the recorded vector must
    // equal to_args() element for element, including the spaced model path.
    config.extra_args = vec![arguments_out.display().to_string()];
    // A verified-free port, never the default 18080: another unit may have a real
    // llama-server listening there, and spawn refuses a port it cannot own, so the
    // test would fail for a reason that has nothing to do with argument quoting.
    config.port = unused_loopback_port();
    let expected = config.to_args();

    let mut handle = SidecarHandle::spawn(&config, &scratch.child("logs"))
        .expect("the recorder and the stand-in model both exist");
    assert!(handle.pid() > 0, "a spawned process has a real pid");
    assert_eq!(
        handle.base_url(),
        format!("http://127.0.0.1:{}", config.port)
    );
    assert!(
        handle.stdout_log().is_file(),
        "spawn must create the stdout log"
    );

    let recorded = wait_for_arguments(&arguments_out, Duration::from_secs(10));
    assert_eq!(
        recorded, expected,
        "the child must receive exactly to_args(), element for element"
    );
    assert_eq!(
        recorded[1],
        model.display().to_string(),
        "the model path must arrive as one argument, spaces and all"
    );
    assert!(
        !recorded.iter().any(|argument| argument.contains('"')),
        "arguments are passed verbatim; any quote would be a bug: {recorded:?}"
    );

    assert!(
        handle.is_running(),
        "the recorder sleeps, so the child must still be alive"
    );
    handle.stop().expect("stopping a live child succeeds");
    assert!(!handle.is_running(), "stop must leave no live child behind");
    assert_eq!(
        handle.stop(),
        Err(SidecarError::AlreadyStopped),
        "stop is idempotent: the second call reports AlreadyStopped instead of panicking"
    );
}

#[test]
fn spawn_reports_every_missing_path_before_starting_anything() {
    let scratch = Scratch::new("missing paths");
    let config = SidecarConfig::new(
        scratch.child("nowhere").join("llama-server.exe"),
        scratch.child("nowhere").join("model.gguf"),
    );

    let error = SidecarHandle::spawn(&config, &scratch.child("logs"))
        .expect_err("neither file exists, so spawn must refuse");
    match error {
        SidecarError::NotFound { searched } => {
            assert_eq!(
                searched.len(),
                2,
                "both missing paths must be reported: {searched:?}"
            );
            assert!(
                searched[0].contains("llama-server.exe"),
                "reported: {searched:?}"
            );
            assert!(searched[1].contains("model.gguf"), "reported: {searched:?}");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert!(
        !scratch.child("logs").exists(),
        "a failed spawn must not leave a log directory behind"
    );
}

#[test]
fn wait_until_ready_reports_a_stand_in_that_rejects_the_llama_flags() {
    let Some(pwsh) = find_on_path("pwsh.exe").or_else(|| find_on_path("pwsh")) else {
        panic!("pwsh is required for this test: it is the briefed stand-in process");
    };
    let scratch = Scratch::new("pwsh stand-in");
    let model = scratch.child("stand-in.gguf");
    std::fs::write(&model, b"unused").expect("write the stand-in model");

    let mut config = SidecarConfig::new(&pwsh, &model);
    config.extra_args = vec![
        "-NoProfile".to_owned(),
        "-Command".to_owned(),
        "Start-Sleep -Seconds 30".to_owned(),
    ];
    config.startup_timeout_ms = 1500;
    // Not the default 18080: another workspace unit may run a real server on the
    // contract's default port, and an ambient `/health` answering 200 would turn
    // this "child dies before answering" test green for the wrong reason.
    config.port = unused_loopback_port();

    let mut handle = SidecarHandle::spawn(&config, &scratch.child("logs")).expect("pwsh exists");
    let started = Instant::now();
    let error = handle
        .wait_until_ready()
        .expect_err("nothing answers /health, so readiness must fail");
    let waited = started.elapsed();
    assert!(
        waited < Duration::from_secs(3),
        "the wait must give up inside 3 s, but it took {waited:?}"
    );

    match &error {
        SidecarError::NotReady { waited_ms, detail } => {
            assert!(
                *waited_ms < 3000,
                "reported {waited_ms} ms, which is not under the 3 s bound"
            );
            assert!(
                detail.contains("/health"),
                "the detail must name the endpoint that was polled: {detail}"
            );
            // Whether pwsh has *already* died when the timeout fires depends on
            // how fast the machine starts a process, so the early-exit wording is
            // deliberately not asserted here: `wait_until_ready_reports_an_
            // immediate_exit_with_its_stderr` covers that branch with a stand-in
            // that cannot win a race against the timeout. What is asserted here is
            // that the diagnostic was built, not that the child lost the race.
            assert!(
                !detail.contains("could not be opened"),
                "the server's own stderr must be quoted in the detail: {detail}"
            );
        }
        other => panic!("expected NotReady, got {other:?}"),
    }
    assert!(
        !error.to_string().is_empty(),
        "the error must render an actionable message"
    );

    handle
        .stop()
        .expect("stopping an already-dead child is not an error");
    assert!(!handle.is_running(), "no child may survive the stop");
}

#[cfg(windows)]
#[test]
fn wait_until_ready_times_out_against_a_live_silent_child() {
    let Some(system_cmd) = std::env::var_os("COMSPEC")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .or_else(|| find_on_path("cmd.exe"))
    else {
        panic!(
            "cmd.exe is required for this test: it is the only stand-in that both ignores unknown flags and stays alive"
        );
    };
    let scratch = Scratch::new("silent child");
    // A copy, not the system binary: the child's working directory becomes this
    // directory, and a test should not run a process out of System32.
    let sleeper = scratch.child("silent directory").join("cmd.exe");
    std::fs::create_dir_all(sleeper.parent().expect("the copy has a directory"))
        .expect("create the stand-in directory");
    std::fs::copy(&system_cmd, &sleeper).expect("copy cmd.exe into the scratch directory");
    let model = scratch.child("stand-in.gguf");
    std::fs::write(&model, b"unused").expect("write the stand-in model");

    let mut config = SidecarConfig::new(&sleeper, &model);
    // cmd ignores the unknown llama.cpp switches, then writes one marker line to
    // stderr and spins in a builtin loop that outlives the timeout, without ever
    // opening a listening socket: a live child that is silent on the network but
    // loud on stderr, so the timeout diagnostic can be checked for the child's
    // own words.
    //
    // A builtin loop rather than `ping -n 30`: `ping` would be a *grandchild*, and
    // killing cmd would leave it running for 30 s, holding the stand-in directory
    // as its working directory (and littering the temp dir). Nothing here outlives
    // the one process the handle owns.
    config.extra_args = vec![
        "/c".to_owned(),
        format!("echo {STDERR_MARKER} 1>&2 & for /l %i in (1,1,10000000) do @rem"),
    ];
    // A short timeout, on purpose: the assertions below are about *reaching* the
    // timeout branch, and a small number keeps the test's runtime away from any
    // machine-speed assumption. The upper bound is a hang guard, not a latency
    // budget, because a loaded machine may stretch any wall clock.
    config.startup_timeout_ms = 400;
    // A verified-free port, never the default 18080: another unit may have a real
    // llama-server listening there, and its `/health` 200 would end the wait in
    // milliseconds and make this test assert against a server we never started.
    config.port = unused_loopback_port();

    let logs = scratch.child("logs");
    let mut handle = SidecarHandle::spawn(&config, &logs).expect("the copy exists");
    assert!(
        handle.is_running(),
        "the sleeper must be alive before the wait starts"
    );
    // Wait until the stand-in has actually written its marker, so the assertion
    // further down cannot fail just because a loaded machine started cmd.exe
    // slowly: this is a liveness wait with a generous ceiling, not a latency
    // budget, and it makes the rest of the test deterministic.
    wait_until_log_contains(handle.stderr_log(), STDERR_MARKER);

    let started = Instant::now();
    let error = handle
        .wait_until_ready()
        .expect_err("a live process that never listens cannot become ready");
    let observed = started.elapsed();

    // The reported wait is asserted, not the outer clock: `wait_until_ready`
    // measures its own deadline, and only that number claims the startup timeout
    // was honoured. The outer clock covers the stderr tail read that builds the
    // diagnostic, which is bounded in bytes rather than in time.
    let SidecarError::NotReady { waited_ms, detail } = &error else {
        panic!("expected NotReady, got {error:?}");
    };
    assert!(
        *waited_ms >= 300,
        "the 400 ms startup timeout must actually be waited out, but only {waited_ms} ms elapsed"
    );
    // The upper bound is the point of this assertion: a probe whose own connect
    // and read timeouts are not capped by the time left before the deadline can
    // overshoot the configured timeout by its full probe budget (measured 570 ms
    // for a 400 ms timeout before the cap was added).
    assert!(
        *waited_ms <= 450,
        "a 400 ms startup timeout must not be overshot by the probe budget, but the \
         reported wait was {waited_ms} ms"
    );
    assert!(
        detail.contains("startup timeout 400 ms"),
        "the detail must quote the timeout that was configured, not just the wait: {detail}"
    );
    assert!(
        detail.contains("no 200 from") && detail.contains("/health"),
        "the detail must explain the timeout and the endpoint: {detail}"
    );
    assert!(
        detail.contains(STDERR_MARKER),
        "the server's own stderr tail must be quoted in the detail, marker {STDERR_MARKER} missing: {detail}"
    );
    assert!(
        observed < Duration::from_secs(60),
        "the wait must terminate rather than hang: {observed:?}"
    );
    assert!(
        handle.is_running(),
        "the child is silent, not dead, so the handle still runs it"
    );

    handle.stop().expect("the silent child can be terminated");
    assert!(!handle.is_running(), "stop must leave no live child behind");
}

#[cfg(windows)]
#[test]
fn wait_until_ready_reports_an_immediate_exit_with_its_stderr() {
    let Some(system_cmd) = std::env::var_os("COMSPEC")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .or_else(|| find_on_path("cmd.exe"))
    else {
        panic!("cmd.exe is required for this test: it is the stand-in that exits on cue");
    };
    let scratch = Scratch::new("immediate exit");
    let exiter = scratch.child("exiting directory").join("cmd.exe");
    std::fs::create_dir_all(exiter.parent().expect("the copy has a directory"))
        .expect("create the stand-in directory");
    std::fs::copy(&system_cmd, &exiter).expect("copy cmd.exe into the scratch directory");
    let model = scratch.child("stand-in.gguf");
    std::fs::write(&model, b"unused").expect("write the stand-in model");

    let mut config = SidecarConfig::new(&exiter, &model);
    // The stand-in writes one line to stderr and leaves with a known status, so
    // the handle has to notice the death and quote the child's own words. No
    // race against the deadline: a child that exits immediately cannot outrun a
    // 60 s startup timeout on any machine speed.
    config.extra_args = vec![
        "/c".to_owned(),
        format!("echo {STDERR_MARKER} 1>&2 & exit /b 3"),
    ];
    config.startup_timeout_ms = 60_000;
    // A verified-free port, never the default 18080: an ambient real server on
    // that port could answer `/health` before the death is noticed.
    config.port = unused_loopback_port();

    let mut handle =
        SidecarHandle::spawn(&config, &scratch.child("logs")).expect("the copy exists");
    let error = handle
        .wait_until_ready()
        .expect_err("a child that already exited cannot become ready");

    let SidecarError::NotReady { waited_ms, detail } = &error else {
        panic!("expected NotReady, got {error:?}");
    };
    assert!(
        *waited_ms < 60_000,
        "the exit must be reported as an exit, not waited out to the deadline: {waited_ms} ms"
    );
    assert!(
        detail.contains("exited"),
        "the detail must say the child exited instead of blaming the endpoint: {detail}"
    );
    assert!(
        detail.contains("exit code: 3"),
        "the detail must carry the child's own exit status: {detail}"
    );
    assert!(
        detail.contains("/health"),
        "the detail must name the endpoint that was polled: {detail}"
    );
    assert!(
        detail.contains(STDERR_MARKER),
        "the detail must quote the dead child's stderr, marker {STDERR_MARKER} missing: {detail}"
    );

    handle
        .stop()
        .expect("stopping an already-dead child is not an error");
    assert!(!handle.is_running(), "no child may survive the stop");
}

#[cfg(windows)]
#[test]
fn drop_stops_the_child_without_a_panic() {
    let scratch = Scratch::new("drop");
    let recorder = build_recorder(&scratch.child("recorder directory"));
    let model = scratch.child("drop model.gguf");
    std::fs::write(&model, b"not really a model").expect("write the stand-in model");
    let mut config = SidecarConfig::new(&recorder, &model);
    config.extra_args = vec![scratch.child("drop arguments.txt").display().to_string()];
    // A verified-free port, never the default 18080: another unit may have a real
    // llama-server listening there, and spawn refuses a port it cannot own, so the
    // test would fail before it ever reached the Drop assertion it exists to make.
    config.port = unused_loopback_port();

    let handle =
        SidecarHandle::spawn(&config, &scratch.child("logs")).expect("the recorder exists");
    let pid = handle.pid();
    assert!(
        process_is_alive(pid),
        "the recorder must be running before the handle is dropped"
    );

    drop(handle);

    let started = Instant::now();
    while process_is_alive(pid) {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "Drop must stop the child; pid {pid} was still alive after 5 s"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[ignore = "requires WORLDCREATION_LLAMA_SERVER and WORLDCREATION_MODEL_GGUF"]
#[test]
fn real_sidecar_answers_health_and_stops_when_the_environment_provides_one() {
    // A missing environment is not a pass: contract §4.8 forbids reporting a
    // skipped check as a result. The test is `#[ignore]`d, so a normal run does
    // not count it at all; run it explicitly with `--ignored` and the variables
    // set. If somebody runs it explicitly without the variables, that is a
    // configuration error and the process exits 3 rather than pretending.
    let (Some(server), Some(model)) = (
        std::env::var_os(ENV_SERVER_PATH).map(PathBuf::from),
        std::env::var_os(ENV_MODEL_PATH).map(PathBuf::from),
    ) else {
        eprintln!(
            "ERROR: this test was run explicitly but {ENV_SERVER_PATH} and {ENV_MODEL_PATH} are \
             not both set; it cannot prove anything, so it fails instead of passing silently"
        );
        std::process::exit(3);
    };
    assert!(
        server.is_file(),
        "{ENV_SERVER_PATH} points at {} which does not exist",
        server.display()
    );
    assert!(
        model.is_file(),
        "{ENV_MODEL_PATH} points at {} which does not exist",
        model.display()
    );

    let scratch = Scratch::new("real");
    let port = unused_loopback_port();
    let mut config = SidecarConfig::new(&server, &model);
    config.port = port;
    // CPU-only, the configuration this machine was measured in: no CUDA device
    // is assumed, and a wrong layer count would be a llama.cpp problem, not this
    // module's.
    config.gpu_layers = Some(0);
    config.startup_timeout_ms = 60_000;

    let mut handle = SidecarHandle::spawn(&config, &scratch.child("logs"))
        .expect("the real server and model exist");
    assert!(handle.pid() > 0);
    let started = Instant::now();
    handle
        .wait_until_ready()
        .unwrap_or_else(|error| panic!("the real llama-server must answer /health: {error}"));
    let ready_after = started.elapsed();
    println!(
        "real llama-server: pid={} url={} ready in {ready_after:?}",
        handle.pid(),
        handle.base_url()
    );
    assert_eq!(handle.base_url(), format!("http://127.0.0.1:{port}"));
    assert!(handle.is_running(), "a ready server is a running server");

    handle.stop().expect("the real server must stop cleanly");
    assert!(
        !handle.is_running(),
        "stop must leave no live llama-server behind"
    );

    // A stopped listener must really be gone, not merely unreferenced.
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_err(),
        "port {port} must be released after stop"
    );
}

#[test]
fn spawn_refuses_a_port_that_somebody_else_already_serves() {
    let scratch = Scratch::new("occupied port");
    let recorder = build_recorder(&scratch.child("recorder directory"));
    let model = scratch.child("stand-in.gguf");
    std::fs::write(&model, b"unused").expect("write the stand-in model");

    // Stand in for "somebody else's llama-server": a socket that answers every
    // request with 200. Before the port check existed, the sidecar adopted that
    // answer as its own child's, so a live-but-silent stand-in was reported ready
    // in under a millisecond.
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind the squatter port");
    let port = listener
        .local_addr()
        .expect("a bound listener has an address")
        .port();
    listener
        .set_nonblocking(true)
        .expect("the squatter listener must be pollable");
    let stop = Arc::new(AtomicBool::new(false));
    let squatter_stop = Arc::clone(&stop);
    let squatter = std::thread::spawn(move || {
        while !squatter_stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _peer)) => {
                    // Drain the request before answering: closing a socket with
                    // unread input makes Windows answer with RST, and the client
                    // would then see a reset instead of the 200 under test.
                    let mut request = [0_u8; 512];
                    let _ = stream.read(&mut request);
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    );
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    });

    // The squatter really does answer 200. Without this the test would prove
    // nothing about a stranger's 200 being refused.
    let mut probe = TcpStream::connect(("127.0.0.1", port)).expect("connect to the squatter");
    probe
        .write_all(b"GET /health HTTP/1.1\r\nHost: squatter\r\nConnection: close\r\n\r\n")
        .expect("send the probe request");
    let mut reply = String::new();
    probe
        .read_to_string(&mut reply)
        .expect("read the squatter's answer");
    assert!(
        reply.starts_with("HTTP/1.1 200"),
        "the squatter must answer 200, but answered {reply:?}"
    );

    let mut config = SidecarConfig::new(&recorder, &model);
    config.port = port;
    let error = SidecarHandle::spawn(&config, &scratch.child("logs"))
        .expect_err("a port somebody else serves must be refused, not adopted");

    stop.store(true, Ordering::Relaxed);
    squatter.join().expect("the squatter thread terminates");

    let SidecarError::Spawn { detail } = &error else {
        panic!("expected Spawn for an occupied port, got {error:?}");
    };
    assert!(
        detail.contains(&port.to_string()),
        "the detail must name the occupied port {port}: {detail}"
    );
    assert!(
        detail.contains("not available"),
        "the detail must say the port is unavailable: {detail}"
    );
}

#[test]
fn spawn_refuses_a_non_loopback_host() {
    let scratch = Scratch::new("non-loopback host");
    let recorder = build_recorder(&scratch.child("recorder directory"));
    let model = scratch.child("stand-in.gguf");
    std::fs::write(&model, b"unused").expect("write the stand-in model");

    let mut config = SidecarConfig::new(&recorder, &model);
    // `--host 0.0.0.0` would publish the model to the whole network, which
    // `sidecars/llama/manifest.json` promises never happens.
    config.host = "0.0.0.0".to_owned();
    config.port = unused_loopback_port();

    let error = SidecarHandle::spawn(&config, &scratch.child("logs"))
        .expect_err("publishing the model to the network must be refused");
    let SidecarError::Spawn { detail } = &error else {
        panic!("expected Spawn for a non-loopback host, got {error:?}");
    };
    assert!(
        detail.contains("non-loopback"),
        "the detail must say the host is not loopback: {detail}"
    );
    assert!(
        detail.contains("0.0.0.0"),
        "the detail must name the rejected host: {detail}"
    );
    assert!(
        !scratch.child("logs").exists(),
        "a refused spawn must not create the log directory"
    );
}

#[cfg(windows)]
#[test]
fn a_child_that_dies_while_the_probe_is_in_flight_is_not_ready() {
    let Some(system_cmd) = std::env::var_os("COMSPEC")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .or_else(|| find_on_path("cmd.exe"))
    else {
        panic!("cmd.exe is required for this test: it is the stand-in that stays alive");
    };
    let scratch = Scratch::new("in-flight death");
    let sleeper = scratch.child("sleeper directory").join("cmd.exe");
    std::fs::create_dir_all(sleeper.parent().expect("the copy has a directory"))
        .expect("create the stand-in directory");
    std::fs::copy(&system_cmd, &sleeper).expect("copy cmd.exe into the scratch directory");
    let model = scratch.child("stand-in.gguf");
    std::fs::write(&model, b"unused").expect("write the stand-in model");

    let mut config = SidecarConfig::new(&sleeper, &model);
    // A long builtin spin, so the child is certainly alive when the probe starts.
    config.extra_args = vec![
        "/c".to_owned(),
        "for /l %i in (1,1,10000000) do @rem".to_owned(),
    ];
    config.startup_timeout_ms = 20_000;
    config.port = unused_loopback_port();

    let mut handle =
        SidecarHandle::spawn(&config, &scratch.child("logs")).expect("the copy exists");
    let pid = handle.pid();
    assert!(
        handle.is_running(),
        "the sleeper must be alive when the probe starts"
    );

    // A "server" that takes its time before saying 200: the probe is still
    // waiting for an answer when the child dies, which is exactly the window in
    // which a 200 must not be trusted. The accept is reported on a channel so the
    // kill is ordered after the probe has connected - otherwise the death can
    // land between two probes and take the other, equally correct, diagnostic
    // branch.
    //
    // The request is drained before the 200 is written, and that is not
    // decoration. Windows closes a socket that still has unread bytes in its
    // receive buffer *abortively*: it sends RST instead of FIN, and a reset
    // discards whatever the peer has already received but not yet read. A fake
    // server that answered and then dropped the socket without reading the GET
    // therefore raced the probe: the probe reads the status line a byte at a
    // time, and when the reset arrived before the last byte had been read, the
    // kernel threw away the `HTTP/1.1 200 OK` it had already handed over. The
    // probe then correctly reported "no HTTP status line" and the test failed
    // against the not-ready message it asserts on, roughly one run in eight.
    // Reading the request first makes this a well-behaved HTTP server and the
    // close a graceful FIN, so the response arrives whole every time.
    let listener = TcpListener::bind(("127.0.0.1", config.port)).expect("bind the slow server");
    let (accepted_tx, accepted_rx) = mpsc::channel::<()>();
    let slow = std::thread::spawn(move || {
        let (mut stream, _peer) = listener.accept().expect("the probe connects");
        let _ = accepted_tx.send(());
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("the accepted stream takes a read timeout");
        let mut request = Vec::new();
        let mut chunk = [0_u8; 512];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") && request.len() < 8192 {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => request.extend_from_slice(&chunk[..read]),
            }
        }
        std::thread::sleep(Duration::from_millis(1500));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
            .expect("the probe is still reading, so the 200 reaches the kernel");
    });

    // Kill the child while the probe is in flight: the probe has connected and is
    // blocked reading, and the 200 it is waiting for arrives 1500 ms later, well
    // inside the 2000 ms read timeout.
    let killer = std::thread::spawn(move || {
        let _ = accepted_rx.recv_timeout(Duration::from_secs(20));
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output();
    });

    let error = handle
        .wait_until_ready()
        .expect_err("a 200 answered while the child was dying is not readiness");
    let SidecarError::NotReady { waited_ms, detail } = &error else {
        panic!("expected NotReady, got {error:?}");
    };
    assert!(
        detail.contains("in flight"),
        "the detail must say the child died during the probe: {detail}"
    );
    assert!(
        detail.contains("exited"),
        "the detail must report the child's death: {detail}"
    );
    assert!(
        *waited_ms < 20_000,
        "the death must be detected instead of waited out: {waited_ms} ms"
    );

    killer.join().expect("the killer thread terminates");
    slow.join().expect("the slow server terminates");
    handle
        .stop()
        .expect("stopping an already-dead child is not an error");
    assert!(!handle.is_running(), "no child may survive the stop");
}

/// A stand-in server that reports which console it is attached to.
///
/// `CREATE_NO_WINDOW` has no getter — `creation_flags` assigns the flag word and
/// nothing reads it back — so the flag can only be checked by what the kernel
/// did with it. What the kernel did is visible through the console: a child
/// created with `CREATE_NO_WINDOW` gets a console of its own, while a child
/// created without it inherits the console of whoever created it. `cmd.exe` is
/// the only program that can report which console it is on without calling into
/// the Win32 API, so this stand-in asks `chcp` and republishes the answer.
///
/// It publishes to the file named by its last argument with the same
/// write-then-rename as [`RECORDER_SOURCE`]: a file that exists is complete.
const CONSOLE_PROBE_SOURCE: &str = r#"
use std::io::Write;
use std::process::{Command, Stdio};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .last()
        .cloned()
        .expect("the last argument must name the file to write");
    // `chcp` answers for the console this program is attached to, and children
    // inherit the console of their parent, so the answer describes the whole
    // tree. Its own stdout is a pipe, so the answer travels back through us.
    let answer = match Command::new("cmd.exe")
        .args(["/c", "chcp"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
    {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            let code_page = text
                .split(|character: char| !character.is_ascii_digit())
                .rfind(|run| !run.is_empty())
                .unwrap_or("none")
                .to_owned();
            format!("CONSOLE-CODE-PAGE:{code_page}")
        }
        Err(err) => format!("CONSOLE-CODE-PAGE-ERROR:{err}"),
    };
    let temporary = format!("{out}.partial");
    let mut file = std::fs::File::create(&temporary).expect("create the probe output");
    writeln!(file, "{answer}").expect("write the probe answer");
    file.flush().expect("flush the probe answer");
    drop(file);
    std::fs::rename(&temporary, &out).expect("publish the probe answer");
}
"#;

/// Compiles [`CONSOLE_PROBE_SOURCE`] inside `directory` and returns its path.
#[cfg(windows)]
fn build_console_probe(directory: &Path) -> PathBuf {
    std::fs::create_dir_all(directory).expect("create the console probe directory");
    let source = directory.join("console_probe.rs");
    std::fs::write(&source, CONSOLE_PROBE_SOURCE).expect("write the console probe source");
    let exe = directory.join(format!("console-probe{}", std::env::consts::EXE_SUFFIX));
    let output = Command::new("rustc")
        .args(["--edition", "2021", "-A", "warnings", "-o"])
        .arg(&exe)
        .arg(&source)
        .output()
        .expect("rustc is required to build the console probe for this test");
    assert!(
        output.status.success(),
        "rustc could not build the console probe:\n--- stdout ---\n{}\n--- stderr ---\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    exe
}

/// The code page of the console a plainly spawned child of this process sees.
///
/// A child with no `CREATE_NO_WINDOW` inherits this process's console, so this is
/// the value this process's own console currently reports. `None` when `chcp`
/// cannot be run or its answer cannot be parsed.
#[cfg(windows)]
fn inherited_console_code_page() -> Option<u16> {
    let output = Command::new("cmd.exe").args(["/c", "chcp"]).output().ok()?;
    parse_console_code_page(&String::from_utf8_lossy(&output.stdout)).ok()
}

/// Sets this process's console code page, returning whether that worked.
#[cfg(windows)]
fn set_console_code_page(code_page: u16) -> bool {
    Command::new("cmd.exe")
        .args(["/c", &format!("chcp {code_page}")])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Puts this process's console code page back when the test ends, panic or not.
///
/// The console is shared with the terminal that started the test run, so a test
/// that changes it and fails halfway through must not leave it changed.
#[cfg(windows)]
struct ConsoleCodePage(u16);

#[cfg(windows)]
impl Drop for ConsoleCodePage {
    fn drop(&mut self) {
        set_console_code_page(self.0);
    }
}

/// Reads the code page out of `chcp` output or the probe's published answer.
///
/// Both carry the number as the last run of ASCII digits — `chcp` prints
/// "Active code page: 936" (localised, hence no prefix match), and the probe
/// prints `CONSOLE-CODE-PAGE:936` — so one parser reads both, and neither can
/// accidentally match the other's text.
#[cfg(windows)]
fn parse_console_code_page(text: &str) -> Result<u16, String> {
    let digits = text
        .split(|character: char| !character.is_ascii_digit())
        .rfind(|run| !run.is_empty())
        .ok_or_else(|| format!("no code page number in {text:?}"))?;
    digits
        .parse()
        .map_err(|_| format!("{digits:?} is not a code page number in {text:?}"))
}

/// Spawns the console probe through the production path and returns the code
/// page of the console the resulting tree runs on.
#[cfg(windows)]
fn sidecar_console_code_page(scratch: &Scratch, probe: &Path, label: &str) -> u16 {
    let model = scratch.child(&format!("model-{label}.gguf"));
    std::fs::write(&model, b"not really a model").expect("write the stand-in model");
    let answer_out = scratch.child(&format!("console answer {label}.txt"));

    let mut config = SidecarConfig::new(probe, &model);
    config.port = unused_loopback_port();
    // The probe writes to the file named by its last argument, exactly like the
    // recorder, so the answer arrives atomically instead of as a log tail.
    config.extra_args = vec![answer_out.display().to_string()];

    let mut handle = SidecarHandle::spawn(&config, &scratch.child(&format!("logs-{label}")))
        .expect("the console probe and the stand-in model both exist");
    assert!(
        handle.is_guarded(),
        "the child must be in a kill-on-close job object, otherwise this test proves nothing \
         about the spawn path production uses: {:?}",
        handle.guard_degradation()
    );
    let published = wait_for_arguments(&answer_out, Duration::from_secs(60));
    let code_page =
        parse_console_code_page(&published.join("\n")).unwrap_or_else(|err| panic!("{err}"));
    handle.stop().expect("the probe exits on its own");
    code_page
}

/// Proves `CREATE_NO_WINDOW` still reaches the process creator.
///
/// There is no way to read the flag back, so this checks what the kernel did with
/// it: a child created with `CREATE_NO_WINDOW` runs on a console of its own, and
/// a console nobody touched reports the system default, while *this* process's
/// console can be set to anything. Setting ours and finding that the sidecar's
/// console did not follow is therefore a positive observation that the sidecar is
/// not attached to our console — the exact property the console window is the
/// visible face of. If the flag were lost, the sidecar would sit on our console
/// and report the value this test just set.
///
/// The control matters as much as the subject: a plainly spawned child must
/// report the changed value, otherwise "the sidecar differs" could just mean the
/// code page change never happened.
#[cfg(windows)]
#[test]
fn a_spawned_sidecar_runs_on_its_own_console_not_on_ours() {
    let ours = inherited_console_code_page().expect("chcp reports this console's code page");
    let scratch = Scratch::new("console");
    let probe = build_console_probe(&scratch.child("console probe"));

    // What a console this test never touched reports, measured through the same
    // spawn path the assertion below uses.
    let fresh = sidecar_console_code_page(&scratch, &probe, "first");

    let Some(probe_code_page) = [437_u16, 65001, 936, 866, 1252, 20127]
        .into_iter()
        .find(|candidate| *candidate != ours && *candidate != fresh)
    else {
        panic!("no code page differs from both {ours} and {fresh}");
    };
    if !set_console_code_page(probe_code_page) {
        println!("skipping: this process's console code page cannot be set");
        return;
    }
    // From here on every exit path, including a panic, puts the console back.
    let _restore = ConsoleCodePage(ours);

    let control = inherited_console_code_page();
    let subject = sidecar_console_code_page(&scratch, &probe, "under test");

    if control != Some(probe_code_page) {
        // A plain child did not see the value this process just set, so this
        // process has no console of its own (its console died with the `chcp`
        // child) — the difference this test looks for cannot exist here.
        println!(
            "skipping: this process has no console to inherit (a plainly spawned child reported \
             {control:?} instead of {probe_code_page})"
        );
        return;
    }

    assert_ne!(
        subject, probe_code_page,
        "the sidecar reported the code page this test had just set on its own console, so it is \
         attached to our console: CREATE_NO_WINDOW did not reach the process creator (a fresh \
         console reports {fresh})"
    );
}

/// Second belt only — the behavioural test above is the proof.
///
/// `creation_flags` overwrites the whole flag word and has no getter, so the flag
/// must be handed to `spawn_with_flags` and must not be set on the command that
/// call is given: a flag set beforehand is silently erased.
#[test]
fn the_sidecar_hands_the_window_flag_to_the_job_object_spawn() {
    let source = include_str!("../src/sidecar/handle.rs");
    assert!(
        source.contains("spawn_with_flags(command, CREATE_NO_WINDOW)"),
        "the guard must receive CREATE_NO_WINDOW as an argument, not through the command"
    );
}
