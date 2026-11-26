//! Spawning and supervising the `llama-server` child process.
//!
//! Frozen by `jobs/JOB-0005-model-sidecar/contract.md` §4.4. This module knows
//! how to *find* a server binary and a model, how to *start* one, how to wait
//! until it answers `/health`, and how to stop it again. It deliberately does
//! not know when to start it: that decision belongs to `app-api`'s `AiRuntime`,
//! which calls [`SidecarHandle::spawn`] and [`SidecarHandle::stop`].
//!
//! # Arguments are passed verbatim, never through a shell
//!
//! [`SidecarConfig::to_args`] returns *unquoted* argument-vector elements and
//! [`SidecarHandle::spawn`] hands that vector straight to
//! [`std::process::Command::args`]. There is no shell in between, so a model
//! path containing spaces (e.g. `C:\models\my models\tiny.gguf`) arrives
//! at the child as exactly one argument. Quoting is only a concern for a human
//! who copies the printed line into a shell by hand; it is never a concern for
//! this code.
//!
//! # Discovery never guesses an absolute path
//!
//! [`SidecarConfig::discover`] only looks where it is told to look (explicit
//! arguments, two environment variables, or the caller's `data_dir`). A
//! machine-specific absolute path (for example a developer's private checkout)
//! must never appear here: a missing model is a degraded AI, not a compile-time
//! assumption.

use std::path::{Path, PathBuf};
use std::time::Duration;

mod handle;

pub use handle::SidecarHandle;

/// Environment variable that names the `llama-server` executable explicitly.
pub const ENV_SERVER_PATH: &str = "WORLDCREATION_LLAMA_SERVER";

/// Environment variable that names the `.gguf` model explicitly.
pub const ENV_MODEL_PATH: &str = "WORLDCREATION_MODEL_GGUF";

/// The host the server binds to unless [`SidecarConfig::host`] says otherwise.
///
/// Loopback only: the model must never be reachable from the network.
pub const DEFAULT_HOST: &str = "127.0.0.1";

/// The port the server binds to unless [`SidecarConfig::port`] says otherwise.
pub const DEFAULT_PORT: u16 = 18080;

/// The context window requested unless [`SidecarConfig::context_tokens`] says otherwise.
pub const DEFAULT_CONTEXT_TOKENS: u32 = 4096;

/// How long [`SidecarHandle::wait_until_ready`] waits by default.
pub const DEFAULT_STARTUP_TIMEOUT_MS: u64 = 60_000;

/// The health endpoint polled by [`SidecarHandle::wait_until_ready`].
pub const HEALTH_PATH: &str = "/health";

/// The pause between two health probes.
///
/// The contract pins a 50 ms step: fast enough that a warm server reports ready
/// almost immediately, slow enough that a 60 s startup costs a thousand tiny
/// requests rather than a busy loop.
pub const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// The file name the server writes its standard output to inside `log_dir`.
pub const STDOUT_LOG_FILE: &str = "llama-server.stdout.log";

/// The file name the server writes its standard error to inside `log_dir`.
pub const STDERR_LOG_FILE: &str = "llama-server.stderr.log";
/// The server executable's file name on this platform.
///
/// Kept as a function rather than a constant so the Windows/Unix difference is
/// documented in one place and both arms are checked by the compiler.
#[must_use]
pub fn server_binary_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// Everything needed to launch one `llama-server` process.
///
/// The fields are public because `app-api` builds this from user settings and
/// from [`SidecarConfig::discover`]; there is nothing to hide in between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarConfig {
    /// Absolute or data-dir-relative path to the `llama-server` executable.
    pub server_path: PathBuf,
    /// Path to the `.gguf` weights the server loads.
    pub model_path: PathBuf,
    /// Interface to bind. Loopback only; see [`DEFAULT_HOST`].
    ///
    /// [`SidecarHandle::spawn`] refuses anything other than `127.0.0.1`, `::1`,
    /// or `localhost` with [`SidecarError::Spawn`]: this field reaches the child
    /// as `--host`, and a non-loopback value would publish the model to the
    /// network, which `sidecars/llama/manifest.json` promises never happens.
    pub host: String,
    /// TCP port to bind. See [`DEFAULT_PORT`].
    pub port: u16,
    /// Context window in tokens (`-c`).
    pub context_tokens: u32,
    /// Layers to offload to the GPU (`-ngl`); `None` passes no flag at all.
    pub gpu_layers: Option<u32>,
    /// Worker threads (`-t`); `None` lets llama.cpp decide.
    pub threads: Option<u32>,
    /// Additional arguments appended verbatim, last.
    pub extra_args: Vec<String>,
    /// How long [`SidecarHandle::wait_until_ready`] tolerates a silent server.
    pub startup_timeout_ms: u64,
}

impl SidecarConfig {
    /// Builds a config from the only two mandatory paths, with every default applied.
    ///
    /// `server_path` and `model_path` are not checked here; [`SidecarHandle::spawn`]
    /// checks them when it actually needs them on disk.
    #[must_use]
    pub fn new(server_path: impl Into<PathBuf>, model_path: impl Into<PathBuf>) -> Self {
        Self {
            server_path: server_path.into(),
            model_path: model_path.into(),
            host: DEFAULT_HOST.to_owned(),
            port: DEFAULT_PORT,
            context_tokens: DEFAULT_CONTEXT_TOKENS,
            gpu_layers: None,
            threads: None,
            extra_args: Vec::new(),
            startup_timeout_ms: DEFAULT_STARTUP_TIMEOUT_MS,
        }
    }

    /// Finds a usable server + model, or reports `None` when the installation is absent.
    ///
    /// The tiers are tried in order and the first *complete* pair wins:
    ///
    /// 1. the explicit `explicit_server` + `explicit_model` arguments;
    /// 2. the [`ENV_SERVER_PATH`] + [`ENV_MODEL_PATH`] environment variables;
    /// 3. `<data_dir>/models/llama-server/<server binary>` together with the one
    ///    and only `*.gguf` directly inside `<data_dir>/models/`.
    ///
    /// A tier only wins when it supplies *both* halves and both files exist;
    /// otherwise the next tier is tried. That way a stale environment variable
    /// cannot hide a perfectly good data directory.
    ///
    /// `None` is not an error. A machine without the model simply runs with the
    /// AI features degraded, and no absolute path is ever baked into this crate.
    #[must_use]
    pub fn discover(
        explicit_server: Option<PathBuf>,
        explicit_model: Option<PathBuf>,
        data_dir: &Path,
    ) -> Option<Self> {
        Self::discover_explicit(explicit_server, explicit_model)
            .or_else(Self::discover_env)
            .or_else(|| Self::discover_data_dir(data_dir))
    }

    /// Tier 1 of [`Self::discover`]: both explicit paths, and both present on disk.
    fn discover_explicit(
        explicit_server: Option<PathBuf>,
        explicit_model: Option<PathBuf>,
    ) -> Option<Self> {
        let server = explicit_server?;
        let model = explicit_model?;
        if server.is_file() && model.is_file() {
            Some(Self::new(server, model))
        } else {
            None
        }
    }

    /// Tier 2 of [`Self::discover`]: both environment variables, both present on disk.
    fn discover_env() -> Option<Self> {
        let server = std::env::var_os(ENV_SERVER_PATH).map(PathBuf::from);
        let model = std::env::var_os(ENV_MODEL_PATH).map(PathBuf::from);
        Self::discover_explicit(server, model)
    }

    /// Tier 3 of [`Self::discover`]: the documented layout under `data_dir`.
    fn discover_data_dir(data_dir: &Path) -> Option<Self> {
        let models = data_dir.join("models");
        let server = models.join("llama-server").join(server_binary_name());
        if !server.is_file() {
            return None;
        }
        let model = single_gguf(&models)?;
        Some(Self::new(server, model))
    }

    /// The URL the server answers on, e.g. `http://127.0.0.1:18080`.
    #[must_use]
    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    /// The complete argument vector, in this exact order:
    ///
    /// ```text
    /// --model <model_path> --host <host> --port <port> -c <context_tokens>
    /// --no-webui [-ngl <n>] [-t <n>] <extra_args...>
    /// ```
    ///
    /// Elements are returned unquoted: they are passed to
    /// [`std::process::Command::args`], which quotes exactly once, for the
    /// child. A space in `model_path` therefore needs no escaping here. Only a
    /// human pasting the elements into a shell has to quote them.
    ///
    /// `--no-webui` is always present: the bundled browser UI is never used and
    /// its static assets are pure startup cost.
    #[must_use]
    pub fn to_args(&self) -> Vec<String> {
        let mut args = vec![
            "--model".to_owned(),
            self.model_path.to_string_lossy().into_owned(),
            "--host".to_owned(),
            self.host.clone(),
            "--port".to_owned(),
            self.port.to_string(),
            "-c".to_owned(),
            self.context_tokens.to_string(),
            "--no-webui".to_owned(),
        ];
        if let Some(layers) = self.gpu_layers {
            args.push("-ngl".to_owned());
            args.push(layers.to_string());
        }
        if let Some(threads) = self.threads {
            args.push("-t".to_owned());
            args.push(threads.to_string());
        }
        args.extend(self.extra_args.iter().cloned());
        args
    }
}

/// What went wrong while finding, starting, or stopping the sidecar.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SidecarError {
    /// No binary or model could be found.
    #[error("no llama-server could be found; looked at {searched:?}")]
    NotFound {
        /// Every location that was tried, so the message is actionable.
        searched: Vec<String>,
    },

    /// The process could not be created, its log files could not be opened, or
    /// it could not be terminated or reaped again.
    ///
    /// The four variants above are frozen by the contract, which has no separate
    /// "stop failed" variant; a shutdown that could not complete therefore
    /// reports here, with a `detail` that names the failed operation. Keeping the
    /// enum at four variants means every caller's `match` stays exhaustive.
    #[error("could not start llama-server: {detail}")]
    Spawn {
        /// The underlying error plus what was being attempted.
        detail: String,
    },

    /// The server never answered `/health` inside the startup timeout.
    #[error("llama-server was not ready after {waited_ms} ms: {detail}")]
    NotReady {
        /// How long [`SidecarHandle::wait_until_ready`] actually waited.
        waited_ms: u64,
        /// Last probe result and the tail of the server's stderr.
        detail: String,
    },

    /// [`SidecarHandle::stop`] was called on a handle that was already stopped.
    #[error("llama-server was already stopped")]
    AlreadyStopped,
}
/// Finds the one `.gguf` directly inside `models`, or `None` when there is not exactly one.
///
/// Zero files means "no model installed"; two or more means the choice is
/// ambiguous and guessing would silently run the wrong model, so the caller is
/// told to be explicit instead.
fn single_gguf(models: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(models).ok()?;
    let mut found: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"))
        })
        .collect();
    found.sort();
    if found.len() == 1 { found.pop() } else { None }
}
