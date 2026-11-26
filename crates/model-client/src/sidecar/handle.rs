//! The live half of the sidecar: spawn, health wait, and shutdown.
//!
//! Split from the parent module by responsibility, not by size: the parent
//! decides *what* to run (configuration, discovery, argument vector) and this
//! module owns the *process* that runs it. Both halves stay private to
//! `model_client::sidecar`; [`SidecarHandle`] is re-exported from there.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use process_guard::{GuardError, ProcessGuard};

use super::{
    HEALTH_PATH, HEALTH_POLL_INTERVAL, STDERR_LOG_FILE, STDOUT_LOG_FILE, SidecarConfig,
    SidecarError,
};

/// How much of the stderr log is quoted back in a [`SidecarError::NotReady`].
const STDERR_TAIL_BYTES: u64 = 4096;

/// Upper bound on a status line, so a broken peer cannot make us buffer forever.
const MAX_STATUS_LINE_BYTES: usize = 256;

/// Connect timeout for a single health probe.
const PROBE_CONNECT_TIMEOUT: Duration = Duration::from_millis(250);

/// Read/write timeout for a single health probe.
///
/// Generous on purpose: a probe is only "slow" when the peer accepted the
/// connection and then said nothing, and cutting such a peer off after 500 ms
/// told us nothing a 2 s wait would not. The startup deadline still caps it
/// through `remaining`, so a hung peer can never outlive the caller's timeout.
const PROBE_IO_TIMEOUT: Duration = Duration::from_millis(2000);

/// Floor for a probe timeout, so a nearly expired deadline still yields a probe
/// instead of a zero-timeout syscall (which is rejected on some platforms).
const MIN_PROBE_TIMEOUT: Duration = Duration::from_millis(1);

/// The only host names a sidecar may bind to.
///
/// `sidecars/llama/manifest.json` and the module documentation both promise the
/// model is reachable from this machine only; this list is what makes that true
/// rather than aspirational.
const LOOPBACK_HOSTS: [&str; 3] = ["127.0.0.1", "::1", "localhost"];

/// Whether `host` names the loopback interface.
fn is_loopback_host(host: &str) -> bool {
    LOOPBACK_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

/// Fails when `host:port` is already taken by somebody else.
///
/// Binds the port and releases it again immediately: the child is about to bind
/// it, and a second listener would only make the child die a confusing death.
/// The window between this check and the child's own bind is unavoidable without
/// passing a pre-bound socket to the child; the post-probe
/// `exit_status` check in [`SidecarHandle::wait_until_ready`] closes it.
fn ensure_port_is_free(config: &SidecarConfig) -> Result<(), SidecarError> {
    match TcpListener::bind((config.host.as_str(), config.port)) {
        Ok(listener) => {
            drop(listener);
            Ok(())
        }
        Err(err) => Err(SidecarError::Spawn {
            detail: format!(
                "{}:{} is not available for llama-server: {err}; another process (possibly a \
                 stale llama-server) is already listening there, and a server this handle did \
                 not start must never be reported as ready",
                config.host, config.port
            ),
        }),
    }
}

/// A live `llama-server` child process plus the URLs and logs that describe it.
///
/// Dropping the handle stops the process (best effort). Call
/// [`SidecarHandle::stop`] explicitly when the outcome matters, so a failure to
/// terminate is reported instead of silently swallowed by [`Drop`].
#[derive(Debug)]
pub struct SidecarHandle {
    child: Option<Child>,
    /// Held for its destructor: the child lives in this job object, and closing
    /// the last handle to the job kills everything still in it. That is what
    /// makes a crash of *this* process take the server (and anything the server
    /// started) down with it, without this process having to run any code.
    ///
    /// `None` means no job object could be obtained and the child runs
    /// unguarded; [`SidecarHandle::guard_degradation`] says why. `None` never
    /// means "not needed": on a platform without job objects the guard is a
    /// no-op that is still `Some`, so this field tells the truth about whether a
    /// guard was asked for at all.
    guard: Option<ProcessGuard>,
    /// Why `guard` is `None`, for the status surface and for diagnostics.
    degradation: Option<String>,
    config: SidecarConfig,
    base_url: String,
    stdout_log: PathBuf,
    stderr_log: PathBuf,
}

impl SidecarHandle {
    /// Starts the server described by `config`, sending its output into `log_dir`.
    ///
    /// `log_dir` is created if missing (including parents). The child's working
    /// directory is the directory holding the server executable, because
    /// `llama-server` loads `ggml-cuda.dll` and the per-architecture
    /// `ggml-cpu-*.dll` files from beside itself; a wrong working directory turns
    /// into an immediate exit and an unexplainable error.
    ///
    /// On Windows the child is created with `CREATE_NO_WINDOW`: this is a
    /// background service, not a console the player can see. The flag is handed
    /// to [`ProcessGuard::spawn_with_flags`] together with the command instead of
    /// being set on the command beforehand, because
    /// `std::os::windows::process::CommandExt::creation_flags` assigns the whole
    /// flag word (`self.flags = flags`) and offers no getter: a flag set early is
    /// silently erased by whatever sets flags next, and this child would show a
    /// console window again.
    ///
    /// The child is put into a job object armed with kill-on-close as part of
    /// spawning it, so a crash of this process takes the server — and anything
    /// the server started — down with it, without this process running any code.
    /// If no job object can be created, or the child cannot be started inside
    /// it, the child is started anyway without one: a server that *may* outlive
    /// this process is the smaller problem, because the previous behaviour here
    /// was no server at all. That fallback is never silent — it is written to
    /// stderr and reported by [`SidecarHandle::guard_degradation`], and
    /// [`SidecarHandle::is_guarded`] stays `false` for the handle's whole life.
    ///
    /// Returns [`SidecarError::NotFound`] when either path is missing on disk, so
    /// a misconfigured data directory is reported before anything is spawned.
    ///
    /// Returns [`SidecarError::Spawn`] before spawning anything when
    /// [`SidecarConfig::host`] is not a loopback name, or when `host:port` cannot
    /// be bound. The second check exists because a server this handle did not
    /// start must never be mistaken for one it did: without it, an unrelated
    /// process already listening on the port can answer `/health` and make a
    /// silent (or dead) child look ready.
    pub fn spawn(config: &SidecarConfig, log_dir: &Path) -> Result<Self, SidecarError> {
        if !is_loopback_host(&config.host) {
            return Err(SidecarError::Spawn {
                detail: format!(
                    "refusing to bind llama-server to the non-loopback host {:?}: only \
                     {LOOPBACK_HOSTS:?} are allowed, because the model must stay reachable \
                     from this machine only",
                    config.host
                ),
            });
        }

        let mut missing = Vec::new();
        if !config.server_path.is_file() {
            missing.push(config.server_path.display().to_string());
        }
        if !config.model_path.is_file() {
            missing.push(config.model_path.display().to_string());
        }
        if !missing.is_empty() {
            return Err(SidecarError::NotFound { searched: missing });
        }

        ensure_port_is_free(config)?;

        std::fs::create_dir_all(log_dir).map_err(|err| SidecarError::Spawn {
            detail: format!(
                "could not create the log directory {}: {err}",
                log_dir.display()
            ),
        })?;
        let stdout_log = log_dir.join(STDOUT_LOG_FILE);
        let stderr_log = log_dir.join(STDERR_LOG_FILE);

        let working_directory = config
            .server_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);

        let (child, guard, degradation) =
            spawn_child(config, &working_directory, &stdout_log, &stderr_log)?;

        if let Some(reason) = &degradation {
            // Reported on purpose, and loudly: an unguarded server is the one
            // state this module must never reach silently. This crate carries no
            // logging dependency, so stderr is the channel that always exists;
            // the same text stays on the handle for a status surface to read.
            eprintln!("model-client sidecar: {reason}");
        }

        Ok(Self {
            child: Some(child),
            guard,
            degradation,
            config: config.clone(),
            base_url: config.base_url(),
            stdout_log,
            stderr_log,
        })
    }

    /// The base URL of the server this handle supervises.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The operating-system process id, or `0` once the process has been stopped.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    /// The config this handle was spawned from, useful for diagnostics and tests.
    #[must_use]
    pub fn config(&self) -> &SidecarConfig {
        &self.config
    }

    /// Where the child's standard output is being written.
    #[must_use]
    pub fn stdout_log(&self) -> &Path {
        &self.stdout_log
    }

    /// Where the child's standard error is being written.
    #[must_use]
    pub fn stderr_log(&self) -> &Path {
        &self.stderr_log
    }

    /// Whether the child sits in a kill-on-close job object.
    ///
    /// `false` means [`SidecarHandle::spawn`] could not get a job object and
    /// started the server without one: it still works, but it is no longer tied
    /// to this process's lifetime. [`SidecarHandle::guard_degradation`] carries
    /// the reason, and the same text was written to stderr when it happened.
    /// This is the status surface for that degradation — nothing about it is
    /// silent.
    #[must_use]
    pub fn is_guarded(&self) -> bool {
        self.guard.is_some()
    }

    /// Why the child is not in a job object, or `None` when it is.
    #[must_use]
    pub fn guard_degradation(&self) -> Option<&str> {
        self.degradation.as_deref()
    }

    /// Blocks until `GET {base_url}/health` answers `200`, or the startup timeout elapses.
    ///
    /// The probe runs every [`HEALTH_POLL_INTERVAL`] (50 ms) and never busy-waits.
    /// **This polling loop is the one place in this crate allowed to read a wall
    /// clock** — [`std::time::Instant`] here measures only how long the child has
    /// had to start up; no simulation state, no game tick, and no model request
    /// timing depends on it.
    ///
    /// Two failure shapes are reported, both as [`SidecarError::NotReady`]:
    ///
    /// * the timeout expired while the process was still alive but silent;
    /// * the process exited before answering (the common case for a bad `-ngl`,
    ///   an incompatible build, or a missing DLL).
    ///
    /// In both cases `detail` quotes the tail of the server's stderr log, so the
    /// diagnosis is in the error itself and needs no extra log hunt.
    pub fn wait_until_ready(&mut self) -> Result<(), SidecarError> {
        let started = Instant::now();
        let timeout = Duration::from_millis(self.config.startup_timeout_ms);
        let mut last_probe = "no probe completed".to_owned();

        loop {
            if let Some(status) = self.exit_status() {
                return Err(self.not_ready(
                    started,
                    format!("llama-server exited ({status})"),
                    last_probe,
                ));
            }

            let remaining = timeout.saturating_sub(started.elapsed());
            match probe_health(&self.config.host, self.config.port, remaining) {
                Ok(()) => {
                    // A 200 only counts if the child that answers it is still
                    // ours: the probe takes time, and the child can die while it
                    // is in flight. A dead server that answered from a half-open
                    // kernel buffer, or a *different* process that grabbed the
                    // port while we were polling, is not a ready server.
                    if let Some(status) = self.exit_status() {
                        return Err(self.not_ready(
                            started,
                            format!(
                                "llama-server exited ({status}) while the readiness probe was in \
                                 flight, so the 200 it answered did not come from a live server"
                            ),
                            last_probe,
                        ));
                    }
                    return Ok(());
                }
                Err(reason) => last_probe = reason,
            }

            let elapsed = started.elapsed();
            if elapsed >= timeout {
                return Err(SidecarError::NotReady {
                    waited_ms: elapsed_ms(started),
                    detail: format!(
                        "no 200 from {}{HEALTH_PATH} within {} ms (startup timeout {} ms); \
                         last probe: {last_probe}; stderr tail:\n{}",
                        self.base_url,
                        elapsed_ms(started),
                        self.config.startup_timeout_ms,
                        read_tail(&self.stderr_log, STDERR_TAIL_BYTES)
                    ),
                });
            }
            std::thread::sleep(HEALTH_POLL_INTERVAL.min(timeout - elapsed));
        }
    }

    /// Builds the "the child is gone" diagnostic, quoting its stderr tail.
    fn not_ready(&self, started: Instant, what: String, last_probe: String) -> SidecarError {
        SidecarError::NotReady {
            waited_ms: elapsed_ms(started),
            detail: format!(
                "{what} before answering GET {HEALTH_PATH}; last probe: {last_probe}; \
                 stderr tail:\n{}",
                read_tail(&self.stderr_log, STDERR_TAIL_BYTES)
            ),
        }
    }

    /// Whether the child process is still alive.
    ///
    /// Uses [`Child::try_wait`], so this reaps the child as soon as it exits and
    /// never blocks. A handle that has already been stopped reports `false`.
    pub fn is_running(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// Terminates the child, anything the child started, and waits for the child to exit.
    ///
    /// The child is killed first, then its job object is emptied: a server that
    /// left a worker (or a wrapper script's own child) behind must not survive
    /// the stop that was supposed to end it. Closing the job object does the
    /// same thing when the handle is dropped, but only then, and a caller that
    /// keeps the handle alive after stopping it would otherwise inherit the
    /// leak.
    ///
    /// Idempotent by design: the second call returns
    /// [`SidecarError::AlreadyStopped`] instead of panicking, so a caller that
    /// stops defensively after an earlier failure is safe.
    pub fn stop(&mut self) -> Result<(), SidecarError> {
        let Some(mut child) = self.child.take() else {
            return Err(SidecarError::AlreadyStopped);
        };
        match child.try_wait() {
            Ok(Some(_)) => self.terminate_tree(),
            Ok(None) => {
                if let Err(err) = child.kill()
                    && matches!(child.try_wait(), Ok(None))
                {
                    // The child is still alive and we may not take ownership away
                    // from ourselves: put it back, so this handle (or its `Drop`)
                    // can try again instead of leaking a running server that
                    // nothing references any more. `Child::drop` neither kills nor
                    // waits, so dropping it here would orphan the process.
                    self.child = Some(child);
                    return Err(SidecarError::Spawn {
                        detail: format!("could not terminate llama-server: {err}"),
                    });
                }
                match child.wait() {
                    Ok(_status) => self.terminate_tree(),
                    Err(err) => {
                        // Same reasoning: a child we could not reap stays owned by
                        // the handle, never silently abandoned.
                        self.child = Some(child);
                        Err(SidecarError::Spawn {
                            detail: format!("could not wait for llama-server to exit: {err}"),
                        })
                    }
                }
            }
            Err(err) => {
                self.child = Some(child);
                Err(SidecarError::Spawn {
                    detail: format!("could not inspect the llama-server process: {err}"),
                })
            }
        }
    }

    /// Empties the job object the child belongs to, so nothing it started outlives it.
    ///
    /// A job object this crate could not terminate is reported as
    /// [`SidecarError::Spawn`] (the enum is frozen at four variants, and a
    /// shutdown that did not fully happen is a spawn-time capability that
    /// failed, not a readiness problem).
    ///
    /// A handle that has no job object at all — see
    /// [`SidecarHandle::guard_degradation`] — returns `Ok`: there is nothing to
    /// empty, the child itself was already killed and reaped by
    /// [`SidecarHandle::stop`], and inventing an error here would make every
    /// stop of a degraded handle look like a shutdown failure.
    fn terminate_tree(&self) -> Result<(), SidecarError> {
        let Some(guard) = self.guard.as_ref() else {
            return Ok(());
        };
        guard.terminate_tree().map_err(|err| SidecarError::Spawn {
            detail: format!("could not terminate the process tree llama-server started: {err}"),
        })
    }

    /// The exit status of the child, if it has already exited.
    ///
    /// A `try_wait` error means we cannot observe the child any more; that is
    /// reported as "no exit status yet" and the next real observation (a failed
    /// health probe or a timeout) carries the diagnosis instead.
    fn exit_status(&mut self) -> Option<ExitStatus> {
        self.child.as_mut()?.try_wait().unwrap_or_default()
    }
}

impl Drop for SidecarHandle {
    /// Stops the child if the owner forgot to. Never panics: a panic here would
    /// happen while another panic is unwinding and abort the process.
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Milliseconds since `started`, saturating rather than panicking.
fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// `CREATE_NO_WINDOW`: run the child without a console window of its own.
///
/// Spelled out instead of pulled from a crate: the `windows` crate would be a
/// new dependency for one constant.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Starts the child, in a kill-on-close job object when one can be had.
///
/// Returns the child, the guard that holds it (`None` when it runs unguarded),
/// and the reason the guard is missing. The guard is returned rather than kept
/// here because it has to live exactly as long as the child does: the job object
/// dies with its last handle, and that close is what kills the child when this
/// process disappears. See [`SidecarHandle`].
///
/// The job object is created before the command, so "there is no guard" is
/// decided once instead of after a spawn that would have to be undone.
fn spawn_child(
    config: &SidecarConfig,
    working_directory: &Path,
    stdout_log: &Path,
    stderr_log: &Path,
) -> Result<(Child, Option<ProcessGuard>, Option<String>), SidecarError> {
    let guard = match ProcessGuard::new() {
        Ok(guard) => guard,
        Err(err) => {
            // No job object at all. Start the server unguarded rather than fail:
            // a model that works but might outlive this process beats an app
            // with no model, and `degradation` is what makes that trade visible.
            let mut command =
                build_command(config, working_directory, stdout_log, stderr_log, true)?;
            let child = spawn_without_guard(&mut command, &config.server_path, None)?;
            return Ok((
                child,
                None,
                Some(unguarded_reason(&config.server_path, &err)),
            ));
        }
    };

    let command = build_command(config, working_directory, stdout_log, stderr_log, false)?;
    match spawn_in_guard(&guard, command) {
        Ok(child) => Ok((child, Some(guard), None)),
        Err(err) => {
            // The job object exists but could not be given this child. The guard
            // kills and reaps the child it failed to take ownership of, so the
            // only thing left to decide is whether to start it unguarded.
            let mut command =
                build_command(config, working_directory, stdout_log, stderr_log, true)?;
            let child = spawn_without_guard(&mut command, &config.server_path, Some(&err))?;
            Ok((
                child,
                None,
                Some(unguarded_reason(&config.server_path, &err)),
            ))
        }
    }
}

/// Starts `command` inside `guard`, passing the window flag into the creator.
///
/// The flag goes *in* rather than onto the command because
/// `creation_flags` assigns the whole flag word: `spawn_with_flags` combines the
/// flags it is given with its own `CREATE_SUSPENDED`, so a flag set on the
/// command beforehand would be erased and the console window would come back.
fn spawn_in_guard(guard: &ProcessGuard, command: Command) -> Result<Child, GuardError> {
    #[cfg(windows)]
    {
        guard.spawn_with_flags(command, CREATE_NO_WINDOW)
    }
    #[cfg(not(windows))]
    {
        guard.spawn(command)
    }
}

/// Starts `command` with no job object around it: the degraded path only.
///
/// `guard_failure` is the job-object error that made this fallback necessary and
/// is quoted in the spawn error, so one report shows both causes.
fn spawn_without_guard(
    command: &mut Command,
    server: &Path,
    guard_failure: Option<&GuardError>,
) -> Result<Child, SidecarError> {
    command.spawn().map_err(|err| {
        let because = guard_failure.map_or_else(String::new, |failure| {
            format!(
                "; starting it inside the kill-on-close job object had already failed: {failure}"
            )
        });
        SidecarError::Spawn {
            detail: format!("could not spawn {}{because}: {err}", server.display()),
        }
    })
}

/// Builds the child's command, opening its log files.
///
/// `hidden` asks for `CREATE_NO_WINDOW` on the command itself, which is only
/// correct for [`spawn_without_guard`]: it must be the last flag write before
/// `spawn`, and it is, because the caller spawns immediately after this returns.
/// The guarded path passes the same flag to `spawn_with_flags` instead and asks
/// for `hidden = false`.
fn build_command(
    config: &SidecarConfig,
    working_directory: &Path,
    stdout_log: &Path,
    stderr_log: &Path,
    hidden: bool,
) -> Result<Command, SidecarError> {
    let stdout = File::create(stdout_log).map_err(|err| SidecarError::Spawn {
        detail: format!("could not create {}: {err}", stdout_log.display()),
    })?;
    let stderr = File::create(stderr_log).map_err(|err| SidecarError::Spawn {
        detail: format!("could not create {}: {err}", stderr_log.display()),
    })?;

    let mut command = Command::new(&config.server_path);
    command
        .args(config.to_args())
        .current_dir(working_directory)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    set_hidden_window(&mut command, hidden);
    Ok(command)
}

/// Sets `CREATE_NO_WINDOW` on `command` when `hidden` is asked for; a no-op
/// elsewhere.
fn set_hidden_window(command: &mut Command, hidden: bool) {
    #[cfg(windows)]
    {
        if hidden {
            use std::os::windows::process::CommandExt;
            command.creation_flags(CREATE_NO_WINDOW);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (command, hidden);
    }
}

/// What [`SidecarHandle::guard_degradation`] reports when there is no job object.
fn unguarded_reason(server: &Path, err: &GuardError) -> String {
    format!(
        "could not put {} into the kill-on-close job object ({err}), so it was started without \
         one: if this process dies without stopping it, the server and everything it started will \
         keep running, and stopping it is the caller's job",
        server.display()
    )
}

/// Reads the last `max_bytes` of `path` as lossy UTF-8, trimmed at the end.
///
/// Missing or unreadable logs are reported as text rather than as errors: this
/// string only ever ends up inside a [`SidecarError::NotReady`] detail, and a
/// diagnostic that fails to describe itself would be worse than useless.
fn read_tail(path: &Path, max_bytes: u64) -> String {
    let Ok(mut file) = File::open(path) else {
        return "<stderr log could not be opened>".to_owned();
    };
    let length = file.metadata().map_or(0, |metadata| metadata.len());
    let start = length.saturating_sub(max_bytes);
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return "<stderr log could not be read>".to_owned();
    }
    let mut buffer = Vec::new();
    if file.read_to_end(&mut buffer).is_err() {
        return "<stderr log could not be read>".to_owned();
    }
    String::from_utf8_lossy(&buffer).trim_end().to_owned()
}

/// One `GET /health` probe against `host:port`.
///
/// `Ok(())` means the server answered `200`. Every other outcome — refused
/// connection, timeout, an unparsable response, or a non-200 status such as the
/// `503` llama.cpp serves while it is still loading — becomes an `Err` whose
/// text is quoted in the eventual [`SidecarError::NotReady`].
///
/// Implemented on a raw [`TcpStream`] because this crate's `reqwest` is built
/// without the blocking feature, and because a synchronous, allocation-light
/// probe is exactly what a polling loop wants.
fn probe_health(host: &str, port: u16, remaining: Duration) -> Result<(), String> {
    // Every blocking step of a probe is capped by the time left before the
    // startup deadline: a probe that outlives its deadline would report a
    // timeout that is longer than the one the caller configured.
    let connect_timeout = remaining.min(PROBE_CONNECT_TIMEOUT).max(MIN_PROBE_TIMEOUT);
    let io_timeout = remaining.min(PROBE_IO_TIMEOUT).max(MIN_PROBE_TIMEOUT);

    let mut stream = connect(host, port, connect_timeout)?;
    let _ = stream.set_read_timeout(Some(io_timeout));
    let _ = stream.set_write_timeout(Some(io_timeout));
    let request = format!(
        "GET {HEALTH_PATH} HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|err| format!("could not send GET {HEALTH_PATH}: {err}"))?;
    let status = read_status_line(&mut stream)
        .ok_or_else(|| format!("GET {HEALTH_PATH} answered with no HTTP status line"))?;
    if status == 200 {
        Ok(())
    } else {
        Err(format!("GET {HEALTH_PATH} answered {status}"))
    }
}

/// Connects to the first address `host:port` resolves to.
fn connect(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, String> {
    let mut last_error = format!("{host}:{port} resolved to no address");
    for address in (host, port)
        .to_socket_addrs()
        .map_err(|err| format!("could not resolve {host}:{port}: {err}"))?
    {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => return Ok(stream),
            Err(err) => last_error = format!("could not connect to {address}: {err}"),
        }
    }
    Err(last_error)
}

/// Parses the status code out of the first HTTP response line.
fn read_status_line(stream: &mut TcpStream) -> Option<u16> {
    let mut line = String::new();
    let mut byte = [0_u8; 1];
    while line.len() < MAX_STATUS_LINE_BYTES {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                if byte[0] == b'\n' {
                    break;
                }
                if byte[0] != b'\r' {
                    line.push(char::from(byte[0]));
                }
            }
            Err(_) => return None,
        }
    }
    let mut parts = line.split_whitespace();
    let version = parts.next()?;
    if !version.starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse().ok()
}
