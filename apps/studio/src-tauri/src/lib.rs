//! # studio-host
//!
//! Composition root of the WorldCreation Studio desktop app.
//!
//! Scope (see `docs/01-architecture.md` and `docs/02-directory-rules.md`): the
//! host composes the Tauri builder, declares the capability/permission surface,
//! resolves ambient inputs (data dir, app version, correlation id) and adapts
//! errors. It must not contain domain rules: every business call goes through
//! `app_api`, and errors keep their stable wire shape (`ApiError`/`ErrorCode`)
//! unchanged across the IPC boundary.
//!
//! Forty commands are registered: [`get_app_info`], [`list_worlds`],
//! [`projection_query`], [`world_layer_view`], [`world_state_view`],
//! [`entity_history`],
//! [`narrative_query`],
//! [`universe_map`], [`ai_status`], [`set_ai_enabled`], [`export_world`],
//! [`import_world`], [`export_fate_chart`],
//! the seven CAP-079 card commands [`create_character_card`],
//! [`get_character_card`], [`list_character_cards`], [`export_character_card`],
//! [`import_character_card`], [`export_world_card`] and [`import_world_card`],
//! the two CAP-114
//! diagnostics commands [`export_diagnostics`] and [`diagnostics_report`], the
//! three JOB-0055 model-download commands, the three JOB-0039 approval
//! commands [`approval_submit`], [`approval_list`] and [`approval_decide`], the
//! JOB-0063 growth-journal command [`growth_export`], the two CAP-096 media
//! commands [`media_status`] and [`media_generate`], and the one command that
//! *writes* a world instead of reading it: [`advance_world`], which runs ticks on
//! the open session and reports the new tick.
//!
//! 另有 JOB-0105「自定义内核二期」的八条命令：[`list_content_packs`]、
//! [`read_content_pack`]、[`create_content_pack`]、[`delete_content_pack`]、
//! [`import_content_pack`]、[`export_content_pack`]、[`verify_content_pack`] 与
//! [`create_world`]（用点名的内容包造一个世界，并把它切成当前会话）。内容包格式、
//! 只认 STORED 的归档读出、content_hash 校验与 dataset_version 兼容判断都在
//! `app_api::content` 里；本 crate 只负责解析数据目录与写日志。
//! The world commands are read-only projections of real on-disk worlds, and the code
//! that reads them — the save-index catalog and the
//! single open world session — lives in `app_api` (`app_api::catalog`,
//! `app_api::workspace`), because `app_api` is this product's composition root.
//! This crate keeps only command plumbing: no world type or save record ever
//! crosses the IPC boundary — only the §5.3 DTOs do.
//!
//! Startup contract used by the smoke test: once the window has been shown the
//! process prints a single line containing the literal `studio: ready` plus the
//! startup correlation id, both to stdout (flushed immediately) and to the log
//! file. If the window never becomes available the process exits non-zero with a
//! clear `studio: fatal:` message instead of hanging silently.

#[cfg(test)]
mod test_support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app_api::content::{
    ContentPackArchiveReport, ContentPackDetail, ContentPackFileContent, ContentPackList,
    ContentPackSummary, ContentPackVerification, CreateContentPackRequest, CreatedWorldReport,
};
use app_api::diagnostics::{DiagnosticsExportReport, DiagnosticsReport};
use app_api::export::{
    CharacterCardDraft, CharacterCardList, CharacterCardReport, CharacterCardView, WorldCardReport,
};
use app_api::growth::{GrowthExportReport, GrowthExportRequest};
use app_api::history::{EntityHistoryDto, HistoryRequest};
use app_api::media::{MediaAssetDto, MediaGenerateRequest, MediaStatusDto, OpenAiMediaPort};
use app_api::projection::{ProjectionPage, ProjectionRequest, WorldSummary};
use app_api::universe::{UniverseMapPage, UniverseMapRequest};
use app_api::{
    AdvanceReport, AiStatusDto, ApiError, AppInfoDto, AppInfoRequest, ApprovalBatch,
    ApprovalDecideRequest, ApprovalDecisionDto, ApprovalSubmitRequest, ExportReport,
    FateExportReport, ImportReport, LayerViewRequest, NarrativeBatch, NarrativeRequest,
    SaveIndexCatalog, StateView, StateViewRequest, Workspace, WorldLayerViewDto, WorldStateViewDto,
};
use tauri::Manager;

/// Label of the single window declared in `tauri.conf.json`.
pub const MAIN_WINDOW_LABEL: &str = "main";

/// Log file name inside the OS app log dir. Explicit so CI can find it.
pub const LOG_FILE_NAME: &str = "studio.log";

/// File name a downloaded model gets when the caller gives no path.
///
/// Deliberately a fixed name: a per-download name would let ten downloads leave ten 500 MB files
/// with nothing to say which one the sidecar should use.
pub const DEFAULT_MODEL_FILE_NAME: &str = "model.gguf";

/// Environment variable that names the data directory explicitly.
///
/// Same idea as `WORLDCREATION_DIAGNOSTICS`: an operator escape hatch read from
/// the process environment and nowhere else. A relative value is interpreted
/// next to the executable, which is what a launcher script means by "the folder
/// I am sitting in".
pub const DATA_DIR_ENV: &str = "WORLDCREATION_DATA_DIR";

/// Marker file whose presence next to the executable switches to portable mode.
///
/// A marker, and not "whichever directory happens to be writable": silently
/// falling back to a per-user location when the install directory is read-only
/// is how a portable package ends up keeping two copies of the same world, each
/// missing what the other one did.
pub const PORTABLE_MARKER: &str = "portable.marker";

/// Data directory used in portable mode, next to the executable.
pub const PORTABLE_DATA_DIR: &str = "data";

/// Where the resolved data directory came from.
///
/// Logged on every resolution so a support log answers "which copy of my worlds
/// is this process using" without guesswork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataDirSource {
    /// `WORLDCREATION_DATA_DIR` was set to a non-blank value.
    Environment,
    /// A `portable.marker` sits next to the executable.
    Portable,
    /// Tauri's per-user app data directory.
    Default,
}

impl DataDirSource {
    /// Stable token for logs; changing it breaks greps in packaging scripts.
    pub fn as_str(self) -> &'static str {
        match self {
            DataDirSource::Environment => "environment",
            DataDirSource::Portable => "portable",
            DataDirSource::Default => "default",
        }
    }
}

/// Exit paths the smoke harness can distinguish.
///
/// Keep in sync with `README.md` and with `docs`/smoke expectations.
pub const EXIT_WINDOW_FAILURE: i32 = 10;

/// Exit code: the window never became usable within the startup budget.
pub const EXIT_WINDOW_TIMEOUT: i32 = 11;

/// Set once the main window has been obtained and shown.
static WINDOW_READY: AtomicBool = AtomicBool::new(false);

/// Per-process monotonic part of the correlation id.
static CORRELATION_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A host-level failure that is not an `ApiError` (there is no DTO/wire meaning
/// for "the desktop runtime is broken"). `ApiError` stays reserved for what the
/// application API defines.
#[derive(Debug)]
pub struct HostError(String);

impl HostError {
    fn new(message: impl Into<String>) -> Self {
        HostError(message.into())
    }
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HostError {}

/// Build and run the desktop app. Returns when the event loop exits.
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    install_panic_hook();
    spawn_startup_watchdog();

    // `WORLDCREATION_DIAGNOSTICS=0` (or `off`/`false`/`no`) turns counting off before the
    // first command runs. It is read once, here, so a user can reproduce a support request
    // by starting the app with that variable set — and so a package exported from that
    // process honestly says `"enabled": false` instead of claiming counters it never moved.
    if let Some(value) = app_api::diagnostics::switch::apply_environment_override() {
        log::info!(
            "diagnostics enabled={} correlation_id=startup source={}",
            value,
            app_api::diagnostics::ENV_VARIABLE
        );
    }

    let builder = tauri::Builder::default()
        .plugin(log_plugin())
        // One workspace per app: it owns the single open world session.
        .manage(Mutex::new(Workspace::new()))
        // One transfer per process (JOB-0055). A shared slot, not a per-call value: the
        // worker thread outlives the command that started it, so the progress it pushes has
        // to land somewhere the next poll can read.
        .manage(std::sync::Arc::new(app_api::model::DownloadSlot::new()))
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            list_worlds,
            projection_query,
            world_layer_view,
            narrative_query,
            universe_map,
            ai_status,
            set_ai_enabled,
            export_world,
            import_world,
            export_fate_chart,
            create_character_card,
            get_character_card,
            list_character_cards,
            export_character_card,
            import_character_card,
            export_world_card,
            import_world_card,
            export_diagnostics,
            diagnostics_report,
            model_download,
            model_download_status,
            model_download_cancel,
            approval_submit,
            approval_list,
            approval_decide,
            growth_export,
            media_status,
            media_generate,
            advance_world,
            world_state_view,
            entity_history,
            list_content_packs,
            read_content_pack,
            create_content_pack,
            delete_content_pack,
            import_content_pack,
            export_content_pack,
            verify_content_pack,
            create_world,
            read_content_pack_file,
            write_content_pack_file
        ])
        .setup(|app| startup_probe(app));

    let context = tauri::generate_context!();

    if let Err(err) = builder.run(context) {
        // On Windows the overwhelmingly likely cause of a runtime failure here
        // is a missing or broken WebView2 runtime: say so instead of leaving a
        // bare `Runtime(...)` string in the terminal.
        let hint = if cfg!(windows) {
            " (Windows: the window could not be created; check that the WebView2 runtime is installed and that the process is running in an interactive desktop session)"
        } else {
            ""
        };
        return Err(Box::new(HostError::new(format!("{err}{hint}"))));
    }

    Ok(())
}

/// Turn a startup panic into an explicit, greppable failure.
///
/// Observed on Windows: when the WebView2 runtime cannot be found, Tauri panics
/// from inside `Builder::run` ("Failed to setup app: runtime error: Could not
/// find the webview runtime"). Without this hook the process dies with the
/// generic panic exit code 101, prints nothing on stdout, and — in a release
/// build, which is a windowed-subsystem binary — shows the user *nothing at all*.
/// A smoke harness waiting for `studio: ready` would wait forever. The hook keeps
/// the default message (so `RUST_BACKTRACE=1` still works), adds an actionable
/// `studio: fatal:` line on stderr and in the log file, and exits with a stable
/// non-zero code instead of hanging or vanishing.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload_as_str().unwrap_or("non-string panic payload");
        let location = info
            .location()
            .map(|location| location.to_string())
            .unwrap_or_else(|| "<unknown location>".to_string());
        let message = format!(
            "studio: fatal: panicked while creating the main window ({payload} at {location}); \
             exiting with code {EXIT_WINDOW_FAILURE} instead of dying silently. Windows hint: \
             this usually means the WebView2 runtime is missing/broken, or the process is not \
             running in an interactive desktop session"
        );
        let _ = writeln!(std::io::stderr(), "{message}");
        let _ = std::io::stderr().flush();
        log::error!("{message}");
        log::logger().flush();
        // Keep the standard panic report (and backtrace support) for diagnostics.
        previous(info);
        std::process::exit(EXIT_WINDOW_FAILURE);
    }));
}

// ---------------------------------------------------------------------------
// Logging
// ---------------------------------------------------------------------------

fn log_level_from_env() -> log::LevelFilter {
    match std::env::var("WORLDCREATION_LOG_LEVEL")
        .unwrap_or_else(|_| "info".to_string())
        .to_ascii_lowercase()
        .as_str()
    {
        "trace" => log::LevelFilter::Trace,
        "debug" => log::LevelFilter::Debug,
        "info" => log::LevelFilter::Info,
        "warn" | "warning" => log::LevelFilter::Warn,
        "error" => log::LevelFilter::Error,
        "off" => log::LevelFilter::Off,
        other => {
            eprintln!(
                "studio: warning: unknown WORLDCREATION_LOG_LEVEL {other:?}; falling back to info"
            );
            log::LevelFilter::Info
        }
    }
}

fn log_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_log::Builder::new()
        .level(log_level_from_env())
        // stdout is what the smoke harness watches; LogDir is what support needs.
        .targets([
            tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
            tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                file_name: Some(LOG_FILE_NAME.to_string()),
            }),
        ])
        .build()
}

// ---------------------------------------------------------------------------
// Startup probe: show the window, then announce readiness.
// ---------------------------------------------------------------------------

fn startup_probe(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let correlation_id = next_correlation_id();

    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        let message = format!(
            "studio: fatal: main window (label {MAIN_WINDOW_LABEL:?}) was not created by Tauri; \
             refusing to run as a headless process (correlation_id={correlation_id})"
        );
        eprintln!("{message}");
        log::error!("{message}");
        log::logger().flush();
        return Err(Box::new(HostError::new(message)));
    };

    // A config typo (`visible: false`) must not turn the smoke test into a hang.
    window.show()?;
    let _ = window.set_focus();
    WINDOW_READY.store(true, Ordering::SeqCst);

    let data_dir = match resolve_data_dir(app.handle(), &correlation_id) {
        Ok(dir) => dir,
        Err(err) => {
            // Diagnostics must not prevent the window from coming up; the
            // command will surface the same failure with a stable code when the
            // UI actually calls it.
            log::warn!("startup: {err}");
            "<unresolved>".to_string()
        }
    };

    announce_ready(app.handle(), &correlation_id, &data_dir);

    Ok(())
}

/// Emit the deterministic readiness line to stdout and to the log file.
///
/// stdout is written synchronously and flushed before the log record, so a smoke
/// harness never depends on the logging backend's buffering.
fn announce_ready(app: &tauri::AppHandle, correlation_id: &str, data_dir: &str) {
    let version = app.package_info().version.to_string();
    let log_file = log_file_path(app);
    let line = format!(
        "studio: ready correlation_id={correlation_id} app_version={version} data_dir={data_dir} log_file={log_file}",
    );

    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();

    log::info!("{line}");
    // tauri-plugin-log buffers per target; flush so the file reader in the smoke
    // test sees the line immediately.
    log::logger().flush();
}

fn log_file_path(app: &tauri::AppHandle) -> String {
    match app.path().app_log_dir() {
        Ok(dir) => dir.join(LOG_FILE_NAME).to_string_lossy().into_owned(),
        Err(err) => {
            log::warn!("cannot resolve app log dir: {err}");
            format!("<unresolved {LOG_FILE_NAME}>")
        }
    }
}

// ---------------------------------------------------------------------------
// Ambient input resolution (host responsibility, never domain logic).
// ---------------------------------------------------------------------------

/// A fresh correlation id per host-boundary call.
///
/// Wall-clock + atomic counter is enough here: this is the host layer, whose job
/// is to give every request a unique, greppable handle. Domain code must not use
/// wall clock for anything observable, which is why this is generated here and
/// passed *into* `app_api` as a plain string.
fn next_correlation_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = CORRELATION_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("studio-{millis:x}-{seq:x}")
}

/// Decide the data directory without touching Tauri.
///
/// The marker is passed in rather than probed so the precedence is a pure
/// function: the order of the overrides is the part worth testing, and a test
/// that had to create files next to the running executable would be testing the
/// filesystem instead.
///
/// `None` means "no override applies", which is not an error: the caller then
/// asks Tauri for the per-user directory.
fn data_dir_choice(
    exe_dir: Option<&Path>,
    env_override: Option<&str>,
    portable_marker: bool,
) -> (Option<PathBuf>, DataDirSource) {
    if let Some(raw) = env_override
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let given = Path::new(raw);
        let chosen = if given.is_absolute() {
            given.to_path_buf()
        } else if let Some(base) = exe_dir {
            base.join(given)
        } else {
            given.to_path_buf()
        };
        return (Some(chosen), DataDirSource::Environment);
    }

    if let (true, Some(base)) = (portable_marker, exe_dir) {
        return (Some(base.join(PORTABLE_DATA_DIR)), DataDirSource::Portable);
    }

    (None, DataDirSource::Default)
}

/// Directory holding the running executable, when the OS tells us.
fn exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}

// Resolve the data directory: environment override, then portable marker, then
// Tauri's per-user app data directory. Create it before the API layer sees it.
//
// One chokepoint on purpose. Every command that touches worlds goes through
// here, so portable mode is a property of the process, not of each command.
fn resolve_data_dir(app: &tauri::AppHandle, correlation_id: &str) -> Result<String, ApiError> {
    let base = exe_dir();
    let env_override = std::env::var(DATA_DIR_ENV).ok();
    let portable_marker = base
        .as_deref()
        .is_some_and(|dir| dir.join(PORTABLE_MARKER).is_file());

    let (chosen, source) =
        data_dir_choice(base.as_deref(), env_override.as_deref(), portable_marker);

    let dir = match chosen {
        Some(dir) => dir,
        None => app.path().app_data_dir().map_err(|err| {
            ApiError::internal(
                format!("cannot resolve app data dir: {err}"),
                correlation_id,
            )
        })?,
    };

    std::fs::create_dir_all(&dir).map_err(|err| {
        ApiError::internal(
            format!("cannot create app data dir {}: {err}", dir.display()),
            correlation_id,
        )
    })?;

    let text = dir.to_string_lossy().into_owned();
    if text.trim().is_empty() {
        return Err(ApiError::internal(
            "resolved app data dir is empty",
            correlation_id,
        ));
    }

    log::info!("studio: data_dir source={} path={text}", source.as_str());
    Ok(text)
}

// ---------------------------------------------------------------------------
// The model download (JOB-0055, CAP-111's missing caller)
// ---------------------------------------------------------------------------

/// The request `model_download` takes: the frozen snake_case keys the panel sends.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ModelDownloadRequest {
    /// The `http(s)` url of the file.
    url: String,
    /// Expected length as a decimal string: 4 GB models do not survive a float round trip.
    expected_size_bytes: String,
    /// Expected lowercase hex sha256.
    expected_sha256: String,
    /// Where the verified file must end up. Omitted means "the default model path".
    #[serde(default)]
    target_path: Option<String>,
}

/// Starts one transfer. Returns the first snapshot; the transfer itself runs on its own thread.
///
/// A second call while one is running is refused here, with the panel's own vocabulary, rather than
/// in the panel: two concurrent 500 MB transfers onto one disk is not a UI state to design around.
#[tauri::command]
fn model_download(
    app: tauri::AppHandle,
    slot: tauri::State<'_, std::sync::Arc<app_api::model::DownloadSlot>>,
    request: ModelDownloadRequest,
) -> Result<app_api::model::DownloadStatus, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("model_download", &app, &correlation_id)?;

    let target = match request.target_path.as_deref().map(str::trim) {
        Some(text) if !text.is_empty() => PathBuf::from(text),
        // No path given: put the model in the app data directory under a stable name. The sidecar
        // does not discover this file on its own (`SidecarConfig::discover` still only honours
        // `WORLDCREATION_MODEL_GGUF`), so this default is a landing place a user can then point the
        // sidecar at — not a promise that the app will find it.
        _ => Path::new(&data_dir).join(DEFAULT_MODEL_FILE_NAME),
    };

    let expected_size = parse_u64_or_refuse(
        &request.expected_size_bytes,
        "expected_size_bytes",
        &correlation_id,
    )?;
    let expected = app_api::model::expected_file(expected_size, request.expected_sha256.as_str());

    let started = app_api::model::start(
        std::sync::Arc::clone(&slot),
        request.url,
        target,
        expected,
        &correlation_id,
    );
    match started {
        Some(status) => {
            log::info!(
                "model_download ok correlation_id={correlation_id} target={}",
                status.target_path.as_deref().unwrap_or("<none>")
            );
            Ok(status)
        }
        None => {
            // The panel already renders `wire_code`, so the refusal reuses the backend's own code
            // vocabulary instead of inventing a second one for "busy".
            let message = "a transfer is already running in this process";
            log::warn!(
                "model_download refused correlation_id={correlation_id} reason=already-running"
            );
            Err(ApiError::internal(message, &correlation_id))
        }
    }
}

/// Reads the current snapshot. Never waits for the transfer.
#[tauri::command]
fn model_download_status(
    slot: tauri::State<'_, std::sync::Arc<app_api::model::DownloadSlot>>,
) -> Result<app_api::model::DownloadStatus, ApiError> {
    let correlation_id = next_correlation_id();
    Ok(slot.snapshot(&correlation_id))
}

/// Asks the running transfer to stop, keeping `<target>.part` so a resume has something to resume
/// from.
#[tauri::command]
fn model_download_cancel(
    slot: tauri::State<'_, std::sync::Arc<app_api::model::DownloadSlot>>,
) -> Result<app_api::model::DownloadStatus, ApiError> {
    let correlation_id = next_correlation_id();
    Ok(slot.cancel(&correlation_id))
}

/// Parses a decimal byte count, refusing anything that is not one.
///
/// The panel sends strings because a 4 GB model exceeds JavaScript's exact integer range; parsing
/// here rather than accepting a `u64` keeps that choice on the wire while the kernel still gets an
/// integer. A value that does not parse is a caller bug, not a world problem, so it is
/// `INVALID_ARGUMENT`.
fn parse_u64_or_refuse(
    text: &str,
    field: &'static str,
    correlation_id: &str,
) -> Result<u64, ApiError> {
    text.trim().parse::<u64>().map_err(|_| {
        ApiError::invalid_argument(
            format!("{field} is not a decimal byte count: {text:?}"),
            correlation_id,
        )
    })
}

// ---------------------------------------------------------------------------
// The one command.
// ---------------------------------------------------------------------------

/// Versioned `get_app_info` command.
///
/// `request` is optional only so an older shell that invokes without arguments
/// still works; an *unknown* `view_mode` is always delegated to `app_api`, which
/// rejects it with `INVALID_ARGUMENT`. This adapter must never re-map or swallow
/// that error — it is part of the contract.
#[tauri::command]
fn get_app_info(
    app: tauri::AppHandle,
    request: Option<AppInfoRequest>,
) -> Result<AppInfoDto, ApiError> {
    let correlation_id = next_correlation_id();
    let request = request.unwrap_or_default();

    let data_dir = resolve_data_dir(&app, &correlation_id)?;
    let app_version = app.package_info().version.to_string();

    call_app_api(&request, &correlation_id, &app_version, &data_dir)
}

/// The host-side adapter around `app_api::get_app_info`.
///
/// Split out from the command so the pass-through behaviour is unit-testable
/// without a running Tauri app: the command only resolves ambient inputs.
fn call_app_api(
    request: &AppInfoRequest,
    correlation_id: &str,
    app_version: &str,
    data_dir: &str,
) -> Result<AppInfoDto, ApiError> {
    let result = app_api::get_app_info(request, correlation_id, app_version, data_dir);

    match &result {
        Ok(info) => log::info!(
            "get_app_info ok correlation_id={} view_mode={} data_dir={}",
            info.correlation_id,
            info.view_mode.as_str(),
            info.data_dir
        ),
        Err(err) => log::error!(
            "get_app_info failed code={} correlation_id={} message={}",
            err.code.as_str(),
            err.correlation_id,
            err.message
        ),
    }

    // Errors pass through untouched: same ApiError, same ErrorCode wire value.
    result
}

// ---------------------------------------------------------------------------
// World commands: the catalog and the projection (§5.3).
//
// Both follow `get_app_info`'s shape: the command resolves ambient inputs
// (correlation id, data dir) and the adapter does the work and emits exactly one
// `studio:` log line with the correlation id and the outcome.
// ---------------------------------------------------------------------------

/// Lists the worlds stored in this profile's data directory.
///
/// A world that cannot be read is an error, never a gap in the list (§5.3 rule
/// 11: a world missing from the list is a bug the user cannot report).
#[tauri::command]
fn list_worlds(app: tauri::AppHandle) -> Result<Vec<WorldSummary>, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("list_worlds", &app, &correlation_id)?;

    call_list_worlds(Path::new(&data_dir), &correlation_id)
}

/// Projects one page of one world through the frozen §5.3 contract.
///
/// # Why the request is accepted in two shapes
///
/// §5.3 rule 1 fixes the request as the bare object
/// `{ world_id, view, cursor, limit }`, and that is exactly what the webview sends
/// (`apps/studio/src/projection/client.ts`: `invoke('projection_query', request)`).
/// Tauri, however, deserializes each declared parameter from its own key in the
/// invoke arguments, so a `request: ProjectionRequest` parameter alone would demand
/// the nested envelope `{ request: {...} }` — the style `get_app_info` uses.
///
/// Declaring both the nested `request` and the flat §5.3 fields makes the command
/// indifferent to which shape a caller picked, so the frozen contract's literal
/// request works and so does the host's older envelope convention. A caller that
/// passes neither lands on an empty request, which the API rejects with
/// `INVALID_ARGUMENT` (missing `world_id`), never with a silent default.
///
/// `rename_all = "snake_case"` is load-bearing: Tauri renames declared parameters to
/// camelCase on the JS side by default (`world_id` would be called `worldId`), but
/// §5.3 names the request fields in snake_case and that is what the webview sends.
#[tauri::command(rename_all = "snake_case")]
fn projection_query(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    request: Option<ProjectionRequest>,
    world_id: Option<String>,
    view: Option<String>,
    cursor: Option<String>,
    limit: Option<u32>,
) -> Result<ProjectionPage, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("projection_query", &app, &correlation_id)?;
    let request = merge_projection_request(request, world_id, view, cursor, limit);

    let mut workspace = match workspace.lock() {
        Ok(guard) => guard,
        Err(_poisoned) => {
            // A panic while the workspace was locked means the open session's state
            // is unknown; reporting it beats pretending the world is fine.
            let error = ApiError::internal(
                "the world workspace is unavailable: a previous call panicked while holding it",
                &correlation_id,
            );
            log_failure("projection_query", &error);
            return Err(error);
        }
    };

    call_projection_query(
        &mut workspace,
        Path::new(&data_dir),
        &request,
        &correlation_id,
    )
}

/// Collapses the two accepted invoke shapes into the one §5.3 request.
///
/// The nested shape wins when both are present: it is the explicit one, and a caller
/// that sends it also sent the flat fields only because the command declares them.
fn merge_projection_request(
    request: Option<ProjectionRequest>,
    world_id: Option<String>,
    view: Option<String>,
    cursor: Option<String>,
    limit: Option<u32>,
) -> ProjectionRequest {
    request.unwrap_or_else(|| ProjectionRequest {
        world_id: world_id.unwrap_or_default(),
        view: view.unwrap_or_default(),
        cursor,
        limit,
    })
}

/// Resolves the data dir for a command, logging that command's one failure line
/// if the host cannot name a directory at all.
fn data_dir_for_command(
    command: &str,
    app: &tauri::AppHandle,
    correlation_id: &str,
) -> Result<String, ApiError> {
    resolve_data_dir(app, correlation_id).inspect_err(|error| log_failure(command, error))
}

/// The host-side adapter around the save index and `app_api::list_worlds`.
///
/// `app_api::list_worlds` validates every record and sorts the result; it does not
/// know the host's correlation id, so the host stamps its own onto whatever error
/// comes back (the fields of `ApiError` are public for exactly this reason, and
/// `app_api`'s doc comment on `list_worlds` says the host may).
fn call_list_worlds(data_dir: &Path, correlation_id: &str) -> Result<Vec<WorldSummary>, ApiError> {
    let result = SaveIndexCatalog::open(data_dir, correlation_id)
        .and_then(|catalog| app_api::list_worlds(&catalog))
        .map_err(|error| stamp_correlation_id(error, correlation_id));

    match &result {
        Ok(worlds) => log::info!(
            "list_worlds ok correlation_id={} data_dir={} worlds={}",
            correlation_id,
            data_dir.display(),
            worlds.len()
        ),
        Err(error) => log_failure("list_worlds", error),
    }

    result
}

/// The host-side adapter around the open session and the §5.3 projection.
fn call_projection_query(
    workspace: &mut Workspace,
    data_dir: &Path,
    request: &ProjectionRequest,
    correlation_id: &str,
) -> Result<ProjectionPage, ApiError> {
    let result = workspace.projection_query(data_dir, request, correlation_id);

    match &result {
        Ok(answer) => log::info!(
            "projection_query ok correlation_id={} world_id={} view={} revision={} rows={} \
             reset={} session={}",
            correlation_id,
            answer.page.world_id,
            answer.page.view,
            answer.page.revision,
            answer.page.rows.len(),
            answer.page.reset,
            answer.session.as_str()
        ),
        Err(error) => log_failure("projection_query", error),
    }

    // Only the §5.3 envelope leaves the host: the session and its save record stay here.
    result.map(|answer| answer.page)
}

// ---------------------------------------------------------------------------
// Layer read models (JOB-0059 / JOB-0061): the five fact layers on the IPC surface.
// ---------------------------------------------------------------------------

/// Reads one of the five layer read models — politics, military, exploration, stage or
/// industry — from the world session the projection uses.
///
/// # Why one command and not five
///
/// The five layers are five folds over the same event log, answered from the same open
/// session (`app_api::views`). Five commands would be five copies of this plumbing and five
/// places for the error shapes to drift; the layer name is data, so it travels as an
/// argument. The answer is one envelope whose [`WorldLayerViewDto::layer`] says which fold it
/// carries, exactly as `ProjectionPage::view` does for the §5.3 pages.
///
/// # Why the arguments are flat and optional
///
/// For the same reason as [`projection_query`]: Tauri deserializes each declared parameter
/// from its own key in the invoke arguments, so `{ world_id, layer }` from the webview only
/// works when both are declared flat instead of nested under a `request` envelope. A missing
/// `layer` is not defaulted — it cannot be guessed — and reaches `app_api` as an empty name,
/// which is rejected with `INVALID_ARGUMENT` and `details.reason = "unknown-layer"`.
///
/// `rename_all = "snake_case"` is load-bearing for the same reason as in
/// [`projection_query`]: the webview sends `world_id`, and without the attribute Tauri 2 would
/// expect `worldId`.
#[tauri::command(rename_all = "snake_case")]
fn world_layer_view(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: Option<String>,
    layer: Option<String>,
) -> Result<WorldLayerViewDto, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("world_layer_view", &app, &correlation_id)?;
    let request = layer_view_request(world_id, layer);

    let mut workspace = lock_workspace("world_layer_view", &workspace, &correlation_id)?;

    call_layer_view(
        &mut workspace,
        Path::new(&data_dir),
        &request,
        &correlation_id,
    )
}
/// 读取当前世界里四块状态读模型中的一块.
///
/// 与 [`world_layer_view`] 并列:同一个会话、同一条 world_id 约定、同一套错误码,读的却是
/// 内存里的权威状态而不是事件日志,所以没有 coverage,也不会因为日志被裁剪而缺东西.
///
/// 两个参数保持可空、交给 [`state_view_request`] 整形,理由与 `world_layer_view` 相同:
/// webview 发的是 `world_id` 和 `layer`,而 Tauri 2 少了 `rename_all` 就会去找 `worldId`.
#[tauri::command(rename_all = "snake_case")]
fn world_state_view(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: Option<String>,
    layer: Option<String>,
) -> Result<WorldStateViewDto, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("world_state_view", &app, &correlation_id)?;
    let request = state_view_request(world_id, layer);

    let mut workspace = lock_workspace("world_state_view", &workspace, &correlation_id)?;

    call_state_view(
        &mut workspace,
        Path::new(&data_dir),
        &request,
        &correlation_id,
    )
}

/// The layer request, built from the command's two optional parameters.
///
/// Unlike `projection_query` there is no second invoke shape to merge: this command has no
/// frozen contract defining a nested envelope, so the flat fields are the whole surface. The
/// omissions are not defaulted — an absent `world_id` or `layer` becomes an empty string that
/// `app_api` rejects by name.
fn layer_view_request(world_id: Option<String>, layer: Option<String>) -> LayerViewRequest {
    LayerViewRequest {
        world_id: world_id.unwrap_or_default(),
        layer: layer.unwrap_or_default(),
    }
}

/// The host-side adapter around the open session and one layer's read model.
fn call_layer_view(
    workspace: &mut Workspace,
    data_dir: &Path,
    request: &LayerViewRequest,
    correlation_id: &str,
) -> Result<WorldLayerViewDto, ApiError> {
    let result = workspace.layer_view(data_dir, request, correlation_id);

    match &result {
        Ok(answer) => log::info!(
            "world_layer_view ok correlation_id={} world_id={} layer={} tick={} verdict={} \
             session={}",
            correlation_id,
            answer.view.world_id,
            answer.view.layer,
            answer.view.tick,
            answer.view.coverage.verdict(),
            answer.session.as_str()
        ),
        Err(error) => log_failure("world_layer_view", error),
    }

    // Only the envelope leaves the host: the session and its save record stay here.
    result.map(|answer| answer.view)
}
/// 读一个实体这一生的履历（JOB-0109）。
///
/// 与 [`world_state_view`] 并列：同一个会话、同一条 world_id 约定、同一套错误码，读的却是
/// 「它经历过什么」而不是「它现在是什么样」。
///
/// 三个参数保持可空、交给 [`history_request`] 整形，理由与 [`world_state_view`] 相同：
/// webview 发的是 `world_id` / `entity_id` / `limit`，而 Tauri 2 少了 `rename_all` 就会去找
/// `worldId`。`limit` 的长度越界不在宿主兜底，交给 `app_api` 报 `limit-out-of-range`：宿主替调用方
/// 悄悄夹一次，界面上就永远看不到「你要的那一段其实被截了」。
#[tauri::command(rename_all = "snake_case")]
fn entity_history(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: Option<String>,
    entity_id: Option<String>,
    limit: Option<u32>,
) -> Result<EntityHistoryDto, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("entity_history", &app, &correlation_id)?;
    let request = history_request(world_id, entity_id, limit);

    let mut workspace = lock_workspace("entity_history", &workspace, &correlation_id)?;

    call_entity_history(
        &mut workspace,
        Path::new(&data_dir),
        &request,
        &correlation_id,
    )
}

/// `entity_history` 的请求，从命令的三个可空参数整形得到。
///
/// 和 [`state_view_request`] 同一条约定：缺省值不在这里兜底，`None` 变成空串交给 `app_api`
/// 用既有错误路径拒掉——实体 id 缺失会报 `invalid-entity-id`，世界缺失会报 missing world_id。
/// 唯一原样传下去的是 `limit`：`None` 表示「用默认 100」，而 `Some(0)` 是调用方真的要 0 行，
/// 由 `app_api` 判定它越界，这里不替它改成默认值。
fn history_request(
    world_id: Option<String>,
    entity_id: Option<String>,
    limit: Option<u32>,
) -> HistoryRequest {
    HistoryRequest {
        world_id: world_id.unwrap_or_default(),
        entity_id: entity_id.unwrap_or_default(),
        limit,
    }
}

/// 调用一个实体的履历读口，记一行结果日志，只把封套交出去。
///
/// 日志挑的是回答这三件事的字段：读的是哪一种器物、拿到几行、以及这一份履历是不是完整
/// （`coverage`）。support 日志里最要紧的正是最后一项——「只有三行」既可能是这器物真的只做过
/// 三件事，也可能是归档那一段没扫完。
fn call_entity_history(
    workspace: &mut Workspace,
    data_dir: &Path,
    request: &HistoryRequest,
    correlation_id: &str,
) -> Result<EntityHistoryDto, ApiError> {
    let result = workspace.entity_history(data_dir, request, correlation_id);

    match &result {
        Ok(answer) => log::info!(
            "entity_history ok correlation_id={} world_id={} entity_id={} kind={} rows={} \
             coverage={} truncated={} session={}",
            correlation_id,
            answer.history.world_id,
            answer.history.entity_id,
            answer.history.entity_kind,
            answer.history.returned,
            answer.history.coverage,
            answer.history.truncated,
            answer.session.as_str()
        ),
        Err(error) => log_failure("entity_history", error),
    }

    // 只有封套出宿主：会话和它的存档记录都留在这里。
    result.map(|answer| answer.history)
}

/// `world_state_view` 的请求,从命令的两个可空参数整形得到.
///
/// 和 [`layer_view_request`] 同一条约定:缺省值不在这里兜底,`None` 变成空串交给 `app_api`
/// 用既有错误路径拒掉——层名会报成 `unknown-layer`,世界会报成 missing world_id.如果这里
/// 替调用方挑一个默认层,命令就会对一个没人要求的层成功,而前端拿到自己没问过的数据.
fn state_view_request(world_id: Option<String>, layer: Option<String>) -> StateViewRequest {
    StateViewRequest {
        world_id: world_id.unwrap_or_default(),
        layer: layer.unwrap_or_default(),
    }
}

/// 调用一块当前状态的读模型,记一行结果日志,只把封套交出去.
///
/// 与 [`call_layer_view`] 的差别只在日志内容:这一族没有 coverage 结论可打,所以换成
/// 「这一块有多大」——行数与一个代表总量的整数,对 support 日志比恒定判定词有用.
fn call_state_view(
    workspace: &mut Workspace,
    data_dir: &Path,
    request: &StateViewRequest,
    correlation_id: &str,
) -> Result<WorldStateViewDto, ApiError> {
    let result = workspace.state_view(data_dir, request, correlation_id);

    match &result {
        Ok(answer) => {
            let (rows, total) = state_view_sizes(&answer.view.view);
            log::info!(
                "world_state_view ok correlation_id={} world_id={} layer={} tick={} rows={} \
                 total={} session={}",
                correlation_id,
                answer.view.world_id,
                answer.view.layer,
                answer.view.tick,
                rows,
                total,
                answer.session.as_str()
            );
        }
        Err(error) => log_failure("world_state_view", error),
    }

    // 只有封套出宿主:会话和它的存档记录都留在这里.
    result.map(|answer| answer.view)
}

/// 一层 body 的「行数」与「一个能代表总量的整数」,只用于日志.
///
/// 两列取该层最有代表性的维度:地理看地点(总量是食物容量),经济看钱包(总量是货币
/// 供给),生态看物种(总量是生物量),文明看已解锁科技(总量是人口).
/// 物质层看地点(总量是地块数,JOB-0107).
fn state_view_sizes(view: &StateView) -> (usize, i64) {
    match view {
        StateView::Geography(geography) => {
            (geography.locations.len(), geography.total_food_capacity_g)
        }
        StateView::Economy(economy) => (economy.purses.len(), economy.money_supply),
        StateView::Ecology(ecology) => (ecology.species.len(), ecology.total_biomass_g),
        StateView::Civilization(civilization) => (
            civilization.discovered.len(),
            i64::from(civilization.population),
        ),
        StateView::Material(material) => (
            material.locations.len(),
            i64::from(material.total_parcel_count),
        ),
    }
}
// ---------------------------------------------------------------------------
// Growth journal (JOB-0063): stored prose, arranged for a trainer.
// ---------------------------------------------------------------------------

/// Exports one world's prose side channel as a growth journal and a name index.
///
/// The archive is what `services/training` reads: one JSON record per line, each carrying the
/// stored prose as the assistant turn. JOB-0009 made the prose; nothing could turn it into
/// training data until this command existed, which is why the CAP-080 row stayed partial.
///
/// The command writes two files under `<data_dir>/worlds/<world_id>/growth/` and changes no
/// world: no tick, no save, no model call. `world_id` may be omitted, meaning the world on
/// screen, like every other read command.
#[tauri::command(rename_all = "snake_case")]
fn growth_export(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: Option<String>,
) -> Result<GrowthExportReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("growth_export", &app, &correlation_id)?;
    let request = GrowthExportRequest { world_id };

    let mut workspace = lock_workspace("growth_export", &workspace, &correlation_id)?;

    call_growth_export(
        &mut workspace,
        Path::new(&data_dir),
        &request,
        &correlation_id,
    )
}

/// The host-side adapter around one growth export.
fn call_growth_export(
    workspace: &mut Workspace,
    data_dir: &Path,
    request: &GrowthExportRequest,
    correlation_id: &str,
) -> Result<GrowthExportReport, ApiError> {
    let result = workspace.growth_export(data_dir, request, correlation_id);

    match &result {
        Ok(answer) => log::info!(
            "growth_export ok correlation_id={} world_id={} records={} rows={} skipped={} \
             reason={} session={} journal={}",
            correlation_id,
            answer.report.world_id,
            answer.report.records_written,
            answer.report.narrative_rows,
            answer.report.skipped.subject_is_not_a_being + answer.report.skipped.other_kind,
            answer.report.reason.as_deref().unwrap_or("none"),
            answer.session.as_str(),
            answer.report.journal_path
        ),
        Err(error) => log_failure("growth_export", error),
    }

    // Only the report leaves the host: the session and its save record stay here.
    result.map(|answer| answer.report)
}

// ---------------------------------------------------------------------------
// Media（CAP-096）：图像与语音，同一个请求只生成一次。
// ---------------------------------------------------------------------------

/// 读媒体端点能不能真的生成。
///
/// 这是一次**配置检查**（`MediaHealth`），不是网络探测：面板挂载时读一次，用来决定
/// 生成按钮显示「生成」还是「未配置」。为回答「端点配好了吗」去花一次图像调用的钱
/// 不划算，所以这里永远不碰网络。
#[tauri::command(rename_all = "snake_case")]
fn media_status() -> Result<MediaStatusDto, ApiError> {
    let correlation_id = next_correlation_id();
    let port = OpenAiMediaPort::from_env();
    let status = app_api::media::media_status(&port, &correlation_id)?;

    log::info!(
        "media_status ok correlation_id={} ready={} provider={} reason={}",
        correlation_id,
        status.ready,
        status.provider.as_deref().unwrap_or("none"),
        status.reason.as_deref().unwrap_or("none")
    );

    Ok(status)
}

/// 生成一张图或一段语音，并把产物落到世界目录下。
///
/// 请求的字段平铺成参数，前端可以直接传一个字典。同一个请求第二次调用**不会**再次
/// 请求端点：`app_api::media::generate_media` 先按请求摘要命中磁盘。
///
/// 命令不碰世界状态——没有 tick、没有存档、也不借用 session，所以它不需要 workspace，
/// 也不会让世界时间走动。超时用种类的默认值（图像 3 分钟、语音 1 分钟），不由界面调。
#[tauri::command(rename_all = "snake_case")]
fn media_generate(
    app: tauri::AppHandle,
    world_id: String,
    kind: String,
    prompt: String,
    size: Option<String>,
    voice: Option<String>,
    speed_milli: Option<u16>,
) -> Result<MediaAssetDto, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("media_generate", &app, &correlation_id)?;
    let wire = MediaGenerateRequest {
        world_id,
        kind,
        prompt,
        size,
        voice,
        speed_milli,
        timeout_ms: None,
    };

    call_media_generate(Path::new(&data_dir), &wire, &correlation_id)
}

/// 宿主侧的适配：解析、取端口、调 `app_api`，并把一次成功或一次失败记进日志。
fn call_media_generate(
    data_dir: &Path,
    wire: &MediaGenerateRequest,
    correlation_id: &str,
) -> Result<MediaAssetDto, ApiError> {
    let result = generate_media_dto(data_dir, wire, correlation_id);

    match &result {
        Ok(dto) => log::info!(
            "media_generate ok correlation_id={} kind={} bytes={} request_digest={} url={}",
            correlation_id,
            dto.kind,
            dto.bytes,
            dto.request_digest,
            dto.url
        ),
        Err(error) => log_failure("media_generate", error),
    }

    // 只有 DTO 过界：磁盘路径、字节和端口都留在这一侧。
    result
}

/// 一次生成的纯管道（不打日志，便于命令与将来的测试共用）。
fn generate_media_dto(
    data_dir: &Path,
    wire: &MediaGenerateRequest,
    correlation_id: &str,
) -> Result<MediaAssetDto, ApiError> {
    // 请求 id 与 correlation id 同源：一次界面点击在日志里只有一条线。
    let (world_id, request) = wire.parse(correlation_id, correlation_id)?;
    let port = OpenAiMediaPort::from_env();
    let stored =
        app_api::media::generate_media(data_dir, world_id, &request, &port, correlation_id)?;

    Ok(MediaAssetDto::from_stored(request.kind, &stored))
}

// ---------------------------------------------------------------------------
// Advance (JOB-0064): the one command that moves a world's clock.
// ---------------------------------------------------------------------------

/// Advances the open world by `ticks` ticks and reports where it now stands.
///
/// Every other world command reads. This one runs ticks on the session the workspace holds and
/// then saves once, which is why it is the only command whose session is borrowed mutably inside
/// `app_api`.
///
/// The wait is bounded twice over: `app_api::advance` stops its tick loop at its own deadline
/// (20 s) well inside `REPLY_TIMEOUT` (30 s), so a slow world answers with the ticks it actually
/// ran rather than leaving the UI waiting on a command that times out and then finds out the world
/// moved anyway.
///
/// `world_id` may be omitted, meaning the world on screen, like every other command.
#[tauri::command(rename_all = "snake_case")]
fn advance_world(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: Option<String>,
    ticks: u32,
) -> Result<AdvanceReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("advance_world", &app, &correlation_id)?;
    let mut workspace = lock_workspace("advance_world", &workspace, &correlation_id)?;

    call_advance_world(
        &mut workspace,
        Path::new(&data_dir),
        world_id.as_deref(),
        ticks,
        &correlation_id,
    )
}

/// The host-side adapter around one advance.
fn call_advance_world(
    workspace: &mut Workspace,
    data_dir: &Path,
    world_id: Option<&str>,
    ticks: u32,
    correlation_id: &str,
) -> Result<AdvanceReport, ApiError> {
    let result = workspace.advance_world(data_dir, world_id, ticks, correlation_id);

    match &result {
        Ok(answer) => log::info!(
            "advance_world ok correlation_id={} world_id={} from_tick={} to_tick={} events={} \
             elapsed_ms={} state_hash={} session={}",
            correlation_id,
            answer.report.world_id,
            answer.report.from_tick,
            answer.report.to_tick,
            answer.report.events,
            answer.report.elapsed_ms,
            answer.report.state_hash,
            answer.session.as_str()
        ),
        Err(error) => log_failure("advance_world", error),
    }

    // Only the report leaves the host: the session and its save record stay here.
    result.map(|answer| answer.report)
}

// ---------------------------------------------------------------------------
// Narrative (§9.6 / JOB-0025): the read side of the prose side channel.
// ---------------------------------------------------------------------------

/// The §9.6 narrative batch, as the webview calls it.
///
/// This is the read half of the side channel `app_api::workspace`'s narrative
/// writer fills: JOB-0009 made prose land in `narrative.sqlite`, and until this
/// command existed nothing could read it back. The command is deliberately a thin
/// shell — §3.1 of the JOB-0025 contract fixes it as exactly
/// `{ world_id, tick, limit }` with no other shape — so it resolves the data dir,
/// takes the workspace lock and hands the request to `app_api`.
///
/// Every field is optional, and the omissions mean something (contract §3.1):
/// no `world_id` reads the world currently on screen, no `tick` reads the whole
/// world, and an absent/zero/oversized `limit` is clamped to 200/1000 by
/// `app_api::narrative_limit` rather than rejected. The command never writes: no
/// tick advance, no snapshot, no model call (§3.1).
///
/// `rename_all = "snake_case"` is load-bearing for the same reason as in
/// `projection_query`: §3.1 names the parameters `world_id`/`tick`/`limit`, and
/// without it Tauri 2 would expect `worldId` from the webview.
#[tauri::command(rename_all = "snake_case")]
fn narrative_query(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: Option<String>,
    tick: Option<u64>,
    limit: Option<u32>,
) -> Result<NarrativeBatch, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("narrative_query", &app, &correlation_id)?;
    let request = narrative_request(world_id, tick, limit);

    let mut workspace = lock_workspace("narrative_query", &workspace, &correlation_id)?;

    call_narrative_query(
        &mut workspace,
        Path::new(&data_dir),
        &request,
        &correlation_id,
    )
}

/// The §3.1 request, built from the command's three optional parameters.
///
/// There is no second invoke shape to merge here (unlike `projection_query`):
/// §3.1 freezes the command as exactly `{ world_id, tick, limit }`, so all this
/// does is carry the three values across unchanged — `None` means "the world on
/// screen" / "the whole world" / "the default limit", and that meaning is
/// `app_api`'s to interpret, not the host's.
fn narrative_request(
    world_id: Option<String>,
    tick: Option<u64>,
    limit: Option<u32>,
) -> NarrativeRequest {
    NarrativeRequest {
        world_id,
        tick,
        limit,
    }
}

/// The host-side adapter around `app_api::Workspace::narrative_query`.
///
/// One log line on success (`rows`/`total`/`truncated`, so a truncated read is
/// visible in the log rather than only on screen), one failure line on error —
/// the same shape as [`call_projection_query`]. The batch is passed through
/// untouched: the host adds no fields and does not re-derive `intact`, which is
/// the store's own verdict (§3.2).
fn call_narrative_query(
    workspace: &mut Workspace,
    data_dir: &Path,
    request: &NarrativeRequest,
    correlation_id: &str,
) -> Result<NarrativeBatch, ApiError> {
    let result = workspace.narrative_query(data_dir, request, correlation_id);

    match &result {
        Ok(batch) => log::info!(
            "narrative_query ok correlation_id={} world_id={} tick={:?} rows={} total={} \
             truncated={}",
            correlation_id,
            batch.world_id,
            batch.tick,
            batch.rows.len(),
            batch.total,
            batch.truncated
        ),
        Err(error) => log_failure("narrative_query", error),
    }

    result
}

// ---------------------------------------------------------------------------
// Approval queue (JOB-0039; docs/09 OPEN-22): queue, list, decide.
//
// Three commands, because the queue has exactly three moves a UI can make. None of
// them grants anything: `approval_submit` queues a request, `approval_list` reads
// the queue, and `approval_decide` moves one request to approved or denied. The
// grant itself (`ApprovalService::granted_approval`) is only ever read by the code
// that is about to run the tool, never handed to the webview — that is the whole
// point of the narrow interface `app_api::approval` exposes (a wire type here has
// no field that could carry a runtime handle).
// ---------------------------------------------------------------------------

/// Queues one approval request for an operator to decide.
///
/// Named `approval_<verb>` rather than `<verb>_approval` because the queue is the
/// feature: `approval_submit` / `approval_list` / `approval_decide` sort together in
/// the log and match the three moves `jobs/JOB-0039-agent-runtime-wiring` froze.
///
/// The request is the frozen `app_api` wire type, passed through unchanged: the host
/// validates nothing, because every rejection (unknown tool, unknown scope, empty
/// window, full queue) is the queue's own verdict with its own stable
/// `details.reason`.
#[tauri::command(rename_all = "snake_case")]
fn approval_submit(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    request: ApprovalSubmitRequest,
) -> Result<ApprovalDecisionDto, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("approval_submit", &app, &correlation_id)?;
    let mut workspace = lock_workspace("approval_submit", &workspace, &correlation_id)?;

    call_approval_submit(
        &mut workspace,
        Path::new(&data_dir),
        &request,
        &correlation_id,
    )
}

/// The queue page the approvals panel renders.
///
/// Named `approval_list` for the same grouping reason as [`approval_submit`]. It
/// reads the queue — and therefore opens `agent.sqlite` if this is the first
/// approval command of the session — but it never writes a row and never decides
/// anything, so a panel that merely polls cannot change a decision.
///
/// `limit` is optional and clamped by `app_api::approval_limit` (200 by default, at
/// most 1000), exactly like `narrative_query`'s: an absent or absurd value is a
/// paging request, not a caller error.
#[tauri::command(rename_all = "snake_case")]
fn approval_list(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    limit: Option<u32>,
) -> Result<ApprovalBatch, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("approval_list", &app, &correlation_id)?;
    let mut workspace = lock_workspace("approval_list", &workspace, &correlation_id)?;

    call_approval_list(&mut workspace, Path::new(&data_dir), limit, &correlation_id)
}

/// Approves or denies one queued request.
///
/// Named `approval_decide` because it answers a request rather than creating a
/// capability: the state machine's word is "decide", and a name like `approval_grant`
/// would promise exactly the thing this design refuses to promise. Approval moves
/// the request to `approved`; whether that becomes a grant is decided later, by the
/// service, at the tick the tool is about to run.
///
/// The decision is the frozen `app_api` wire type: `{ id, decision, at, reason }`,
/// where `decision` is `"approve"`/`"deny"` and `reason` is required for a denial
/// and refused for an approval. Those rules live in the queue, not here.
#[tauri::command(rename_all = "snake_case")]
fn approval_decide(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    request: ApprovalDecideRequest,
) -> Result<ApprovalDecisionDto, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("approval_decide", &app, &correlation_id)?;
    let mut workspace = lock_workspace("approval_decide", &workspace, &correlation_id)?;

    call_approval_decide(
        &mut workspace,
        Path::new(&data_dir),
        &request,
        &correlation_id,
    )
}

/// The host-side adapter around `app_api::Workspace::approval_submit`.
///
/// One line on success naming the new id, its state and what still waits, so a
/// support log shows the queue growing without the note (which is operator prose and
/// may contain anything).
fn call_approval_submit(
    workspace: &mut Workspace,
    data_dir: &Path,
    request: &ApprovalSubmitRequest,
    correlation_id: &str,
) -> Result<ApprovalDecisionDto, ApiError> {
    let result = workspace.approval_submit(data_dir, request, correlation_id);

    match &result {
        Ok(answer) => log::info!(
            "approval_submit ok correlation_id={} id={} state={} pending={} total={}",
            correlation_id,
            answer.id,
            answer.state,
            answer.pending,
            answer.total
        ),
        Err(error) => log_failure("approval_submit", error),
    }

    result
}

/// The host-side adapter around `app_api::Workspace::approval_list`.
fn call_approval_list(
    workspace: &mut Workspace,
    data_dir: &Path,
    limit: Option<u32>,
    correlation_id: &str,
) -> Result<ApprovalBatch, ApiError> {
    let result = workspace.approval_list(data_dir, limit, correlation_id);

    match &result {
        Ok(batch) => log::info!(
            "approval_list ok correlation_id={} rows={} total={} pending={} truncated={}",
            correlation_id,
            batch.rows.len(),
            batch.total,
            batch.pending,
            batch.truncated
        ),
        Err(error) => log_failure("approval_list", error),
    }

    result
}

/// The host-side adapter around `app_api::Workspace::approval_decide`.
fn call_approval_decide(
    workspace: &mut Workspace,
    data_dir: &Path,
    request: &ApprovalDecideRequest,
    correlation_id: &str,
) -> Result<ApprovalDecisionDto, ApiError> {
    let result = workspace.approval_decide(data_dir, request, correlation_id);

    match &result {
        Ok(answer) => log::info!(
            "approval_decide ok correlation_id={} id={} state={} denial={:?} pending={}",
            correlation_id,
            answer.id,
            answer.state,
            answer.denial,
            answer.pending
        ),
        Err(error) => log_failure("approval_decide", error),
    }

    result
}

// ---------------------------------------------------------------------------
// Star map (§4.3): a read-only view over a freshly generated universe.
// ---------------------------------------------------------------------------

/// The §4.3 star map, as the webview calls it.
///
/// Unlike `projection_query` this reads no save file and opens no session: §4.3 makes
/// the map a pure function of the seed, regenerated per call, so there is no data dir
/// to resolve and nothing to lock. Keeping the command that thin is deliberate — the
/// host's job here is only to accept both invoke shapes, stamp a correlation id and
/// hand the request to `app_api`.
///
/// `rename_all = "snake_case"` is load-bearing for the same reason as in
/// `projection_query`: without it Tauri 2 would expect `universeSeed` on the JS side
/// while §4.3 names the field `universe_seed`.
#[tauri::command(rename_all = "snake_case")]
fn universe_map(
    request: Option<UniverseMapRequest>,
    universe_seed: Option<String>,
    cursor: Option<String>,
    limit: Option<u32>,
) -> Result<UniverseMapPage, ApiError> {
    let correlation_id = next_correlation_id();
    let request = merge_universe_map_request(request, universe_seed, cursor, limit);

    call_universe_map(&request, &correlation_id)
}

/// Collapses the two accepted invoke shapes into the one §4.3 request.
///
/// Same rule as `merge_projection_request`: the nested envelope is the explicit form
/// and wins; the flat fields exist because the command declares them.
fn merge_universe_map_request(
    request: Option<UniverseMapRequest>,
    universe_seed: Option<String>,
    cursor: Option<String>,
    limit: Option<u32>,
) -> UniverseMapRequest {
    request.unwrap_or_else(|| UniverseMapRequest {
        // No default seed: an omitted seed reaches `app_api` as `""` and comes back
        // `INVALID_ARGUMENT`, which is what the contract asks for. Inventing a seed
        // here would hide the caller's bug behind a map of some other universe.
        universe_seed: universe_seed.unwrap_or_default(),
        cursor,
        limit,
    })
}

/// The host-side adapter around `app_api::universe_map`.
///
/// There is nothing to stamp: the correlation id is passed *into* the API, so every
/// error already carries the host's per-call id.
fn call_universe_map(
    request: &UniverseMapRequest,
    correlation_id: &str,
) -> Result<UniverseMapPage, ApiError> {
    let result = app_api::universe_map_with_correlation_id(request, correlation_id);

    match &result {
        Ok(page) => log::info!(
            "universe_map ok correlation_id={} universe_seed={} systems={} planets={} \
             next_cursor={:?} truncated_planets={}",
            correlation_id,
            page.universe_seed,
            page.systems.len(),
            page.totals.planets,
            page.next_cursor,
            page.truncated_planets
        ),
        Err(error) => log_failure("universe_map", error),
    }

    result
}

/// Replaces the correlation id on an error that was produced by a seam with no
/// access to the host's per-call id.
fn stamp_correlation_id(mut error: ApiError, correlation_id: &str) -> ApiError {
    if error.correlation_id != correlation_id {
        error.correlation_id = correlation_id.to_string();
    }
    error
}

/// The single `studio:` failure line shape shared by every command.
fn log_failure(command: &str, error: &ApiError) {
    log::error!(
        "{command} failed code={} correlation_id={} message={}",
        error.code.as_str(),
        error.correlation_id,
        error.message
    );
}

// ---------------------------------------------------------------------------
// AI sidecar controls (§4.6/§4.7): status, and the on/off switch.
// ---------------------------------------------------------------------------

/// The frozen §4.7.1 AI status record (`app_api::AiStatusDto`).
///
/// A pure read of the in-process queue snapshot: it never calls the model, never
/// waits for the AI thread and cannot fail, which is why it takes the workspace
/// by `&self` and returns the DTO without a `Result` on the `app_api` side. The
/// host still returns `Result` so a poisoned workspace lock is reported as an
/// `INTERNAL` `ApiError` in exactly the same envelope as every other command —
/// a status read that panicked must not surface to the webview as a raw string.
///
/// The correlation id is generated and logged even though nothing can fail from
/// the API's point of view: §4.7 wants every command exchange greppable in the
/// `studio` log stream, so the line the user pastes into a bug report carries the
/// same `correlation_id` the UI could have shown.
#[tauri::command(rename_all = "snake_case")]
fn ai_status(workspace: tauri::State<'_, Mutex<Workspace>>) -> Result<AiStatusDto, ApiError> {
    let correlation_id = next_correlation_id();
    let workspace = lock_workspace("ai_status", &workspace, &correlation_id)?;

    call_ai_status(&workspace, &correlation_id)
}

/// Enables or disables AI proposal planning on the single open workspace (§4.6).
///
/// `enabled` is the only argument, so there is no `rename_all` hazard today, but
/// the attribute is kept for the same reason as in `projection_query`: a future
/// multi-word argument must arrive snake_case without a second breaking change.
/// Turning AI on without a loaded model is not an error (§4.7.1 `no_model`): the
/// returned status is the truth, and the UI renders the explicit unavailable
/// banner instead of being lied to by a success toast.
#[tauri::command(rename_all = "snake_case")]
fn set_ai_enabled(
    workspace: tauri::State<'_, Mutex<Workspace>>,
    enabled: bool,
) -> Result<AiStatusDto, ApiError> {
    let correlation_id = next_correlation_id();
    let mut workspace = lock_workspace("set_ai_enabled", &workspace, &correlation_id)?;

    call_set_ai_enabled(&mut workspace, enabled, &correlation_id)
}

// ---------------------------------------------------------------------------
// Release interchange (§4.1/§4.2): world export and import.
//
// Both commands are thin: they resolve the ambient data directory and the app
// version, then hand everything to `app_api`, which owns the artifact format and
// every path-safety rule. Re-implementing any of that here would be a second,
// silently diverging definition of the on-disk contract.
// ---------------------------------------------------------------------------

/// Exports one world as a `.wcexport/` artifact directory (§4.1).
///
/// `destination` is the artifact directory itself, not a parent directory: the
/// caller decides the final name and the API refuses to overwrite an existing one.
/// Export is a copy of the latest committed save, so the world stays open and
/// untouched.
#[tauri::command(rename_all = "snake_case")]
fn export_world(
    app: tauri::AppHandle,
    world_id: String,
    destination: String,
) -> Result<ExportReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("export_world", &app, &correlation_id)?;
    let app_version = app.package_info().version.to_string();

    call_export_world(
        Path::new(&data_dir),
        Path::new(&destination),
        &world_id,
        &app_version,
        &correlation_id,
    )
}

/// The host-side adapter around `app_api::export_world`.
///
/// The correlation id is passed *into* the API, so a refusal already carries the
/// host's per-call id; the adapter only adds the `studio:` log line.
fn call_export_world(
    data_dir: &Path,
    destination: &Path,
    world_id: &str,
    app_version: &str,
    correlation_id: &str,
) -> Result<ExportReport, ApiError> {
    let result =
        app_api::export_world(data_dir, destination, world_id, app_version, correlation_id);

    match &result {
        Ok(report) => log::info!(
            "export_world ok correlation_id={} world_id={} files={} bytes={} content_hash={}",
            correlation_id,
            report.world_id,
            report.file_count,
            report.bytes_written,
            report.content_hash
        ),
        Err(error) => log_failure("export_world", error),
    }

    result
}

/// Imports a `.wcexport/` artifact directory as a new world (§4.2).
///
/// The API refuses every package the contract calls malicious, and refuses to
/// overwrite an existing world, so this command has no branch of its own.
#[tauri::command(rename_all = "snake_case")]
fn import_world(app: tauri::AppHandle, source: String) -> Result<ImportReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("import_world", &app, &correlation_id)?;

    call_import_world(Path::new(&data_dir), Path::new(&source), &correlation_id)
}

/// The host-side adapter around `app_api::import_world`.
///
/// `json_mismatch` is logged because it is the one import outcome a UI can
/// silently swallow: the world is restored from the snapshot either way, but a
/// disagreeing `world.json` means the artifact was edited after export.
fn call_import_world(
    data_dir: &Path,
    source: &Path,
    correlation_id: &str,
) -> Result<ImportReport, ApiError> {
    let result = app_api::import_world(data_dir, source, correlation_id);

    match &result {
        Ok(report) => log::info!(
            "import_world ok correlation_id={} world_id={} tick={} revision={} json_mismatch={} \
             files={} bytes={}",
            correlation_id,
            report.world_id,
            report.tick,
            report.revision,
            report.json_mismatch,
            report.file_count,
            report.bytes_imported
        ),
        Err(error) => log_failure("import_world", error),
    }

    result
}

// ---------------------------------------------------------------------------
// CAP-097: fate-chart export.
//
// The chart is a *derived view*, not world state: this command recomputes it
// from the latest committed save and writes it beside the world
// (`<data_dir>/worlds/<world_id>/exports/fate-<being_id>/`), never into the
// save itself. As with the two commands above it stays thin: `app_api` owns the
// derivation, the artifact format and every path-safety rule, and duplicating
// any of that here would create a second, silently diverging definition.
// ---------------------------------------------------------------------------

/// Exports one being's fate chart into the world's exports directory (CAP-097).
///
/// The host never chooses the directory: the API derives it from the parsed
/// world and being ids, so a caller cannot aim the write anywhere else.
/// Re-exporting an unchanged chart is an idempotent no-op (`created = false`),
/// which is what lets a caller invoke this after every commit.
#[tauri::command(rename_all = "snake_case")]
fn export_fate_chart(
    app: tauri::AppHandle,
    world_id: String,
    being_id: String,
) -> Result<FateExportReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("export_fate_chart", &app, &correlation_id)?;

    call_export_fate_chart(Path::new(&data_dir), &world_id, &being_id, &correlation_id)
}

/// The host-side adapter around `app_api::export_fate_chart`.
///
/// Both digests are logged because they are the only evidence a support paste
/// can carry that two exports of the same being were byte-identical; `created`
/// distinguishes a fresh write from an idempotent no-op.
fn call_export_fate_chart(
    data_dir: &Path,
    world_id: &str,
    being_id: &str,
    correlation_id: &str,
) -> Result<FateExportReport, ApiError> {
    let result = app_api::export_fate_chart(data_dir, world_id, being_id, correlation_id);

    match &result {
        Ok(report) => log::info!(
            "export_fate_chart ok correlation_id={} world_id={} being_id={} created={} \
             files={} bytes={} content_hash={} chart_hash={}",
            correlation_id,
            report.world_id,
            report.being_id,
            report.created,
            report.file_count,
            report.bytes_written,
            report.content_hash,
            report.chart_hash
        ),
        Err(error) => log_failure("export_fate_chart", error),
    }

    result
}

// ---------------------------------------------------------------------------
// CAP-079: character and world cards.
//
// A card is a *portable derived artifact*: the character card documents a draft,
// the world card documents a world's identity (id, seed, generator version). Both
// land in `<data_dir>/worlds/<world_id>/cards/`, never in the save itself, so
// exporting a card cannot perturb the world it describes. These six commands are
// the whole card surface of the desktop host and each one stays thin for the same
// reason as the commands above: `app_api` owns the artifact format, the digests,
// the reason codes and every path-safety rule, so a second copy of any of that
// here would silently diverge.
//
// All six take the workspace lock even though they read the committed save
// through the save index: the lock is what serializes a card build against a save
// commit on the single open workspace, and it is cheap because nothing slow runs
// while it is held.
// ---------------------------------------------------------------------------

/// Creates (or finds again) one character card in `world_id` (CAP-079).
///
/// The card id is derived from the draft, so re-creating an unchanged draft is an
/// idempotent `created = false` rather than a second artifact. A draft naming a
/// being the world does not hold is refused with the API's `being-not-found`
/// reason instead of being stored unbound, because unbinding is what an explicit
/// `being_id: null` is for.
#[tauri::command(rename_all = "snake_case")]
fn create_character_card(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: String,
    draft: CharacterCardDraft,
) -> Result<CharacterCardReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("create_character_card", &app, &correlation_id)?;
    let _workspace = lock_workspace("create_character_card", &workspace, &correlation_id)?;

    call_create_character_card(Path::new(&data_dir), &world_id, &draft, &correlation_id)
}

/// The host-side adapter around `app_api::export::create_character_card`.
fn call_create_character_card(
    data_dir: &Path,
    world_id: &str,
    draft: &CharacterCardDraft,
    correlation_id: &str,
) -> Result<CharacterCardReport, ApiError> {
    let result = app_api::export::create_character_card(data_dir, world_id, draft, correlation_id);

    match &result {
        Ok(report) => log::info!(
            "create_character_card ok correlation_id={} world_id={} card_id={} created={} \
             being_bound={} warnings={:?}",
            correlation_id,
            report.world_id,
            report.card_id,
            report.created,
            report.being_bound,
            report.warnings
        ),
        Err(error) => log_failure("create_character_card", error),
    }

    result
}

/// Reads one stored character card, verified, for `world_id` (CAP-079).
///
/// The returned view pairs the stored document with the same report `create`
/// produced, so a UI can show a card without re-deriving any fact from the JSON.
#[tauri::command(rename_all = "snake_case")]
fn get_character_card(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: String,
    card_id: String,
) -> Result<CharacterCardView, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("get_character_card", &app, &correlation_id)?;
    let _workspace = lock_workspace("get_character_card", &workspace, &correlation_id)?;

    call_get_character_card(Path::new(&data_dir), &world_id, &card_id, &correlation_id)
}

/// The host-side adapter around `app_api::export::get_character_card`.
fn call_get_character_card(
    data_dir: &Path,
    world_id: &str,
    card_id: &str,
    correlation_id: &str,
) -> Result<CharacterCardView, ApiError> {
    let result = app_api::export::get_character_card(data_dir, world_id, card_id, correlation_id);

    match &result {
        Ok(view) => log::info!(
            "get_character_card ok correlation_id={} world_id={} card_id={} name={} being_bound={}",
            correlation_id,
            view.report.world_id,
            view.report.card_id,
            view.card.name,
            view.report.being_bound
        ),
        Err(error) => log_failure("get_character_card", error),
    }

    result
}

/// Lists every character card stored in `world_id` (CAP-079).
///
/// This is the read path the card panel is built on: a card that will not verify is
/// returned as a row with `readable: false` and a `problem` word rather than failing
/// the whole call, so one corrupt artifact cannot hide the readable cards beside it.
/// A world with no `cards/` directory is an empty list — listing never creates it.
#[tauri::command(rename_all = "snake_case")]
fn list_character_cards(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: String,
) -> Result<CharacterCardList, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("list_character_cards", &app, &correlation_id)?;
    let _workspace = lock_workspace("list_character_cards", &workspace, &correlation_id)?;

    call_list_character_cards(Path::new(&data_dir), &world_id, &correlation_id)
}

/// The host-side adapter around `app_api::export::list_character_cards`.
fn call_list_character_cards(
    data_dir: &Path,
    world_id: &str,
    correlation_id: &str,
) -> Result<CharacterCardList, ApiError> {
    let result = app_api::export::list_character_cards(data_dir, world_id, correlation_id);

    match &result {
        Ok(list) => log::info!(
            "list_character_cards ok correlation_id={} world_id={} total={} unreadable={}",
            correlation_id,
            list.world_id,
            list.total,
            list.unreadable
        ),
        Err(error) => log_failure("list_character_cards", error),
    }

    result
}

/// Copies one stored character card into a chosen `destination` directory (CAP-079).
///
/// `destination` is the artifact directory itself, not a parent: the caller picks
/// the final name, and the API refuses to overwrite a different directory that
/// already exists. The copy is read back before the report is returned.
#[tauri::command(rename_all = "snake_case")]
fn export_character_card(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: String,
    card_id: String,
    destination: String,
) -> Result<CharacterCardReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("export_character_card", &app, &correlation_id)?;
    let _workspace = lock_workspace("export_character_card", &workspace, &correlation_id)?;

    call_export_character_card(
        Path::new(&data_dir),
        &world_id,
        &card_id,
        Path::new(&destination),
        &correlation_id,
    )
}

/// The host-side adapter around `app_api::export::export_character_card`.
fn call_export_character_card(
    data_dir: &Path,
    world_id: &str,
    card_id: &str,
    destination: &Path,
    correlation_id: &str,
) -> Result<CharacterCardReport, ApiError> {
    let result = app_api::export::export_character_card(
        data_dir,
        world_id,
        card_id,
        Some(destination),
        correlation_id,
    );

    match &result {
        Ok(report) => log::info!(
            "export_character_card ok correlation_id={} world_id={} card_id={} created={} \
             directory={} content_hash={}",
            correlation_id,
            report.world_id,
            report.card_id,
            report.created,
            report.directory,
            report.content_hash
        ),
        Err(error) => log_failure("export_character_card", error),
    }

    result
}

/// Copies a character-card artifact directory into `world_id` (CAP-079).
///
/// The target world is an argument because a card is portable data: importing is
/// "put this card into *this* world", and which world a card came from is what the
/// returned `warnings` report (`card-from-another-world`) rather than a refusal.
#[tauri::command(rename_all = "snake_case")]
fn import_character_card(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: String,
    source: String,
) -> Result<CharacterCardReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("import_character_card", &app, &correlation_id)?;
    let _workspace = lock_workspace("import_character_card", &workspace, &correlation_id)?;

    call_import_character_card(
        Path::new(&data_dir),
        &world_id,
        Path::new(&source),
        &correlation_id,
    )
}

/// The host-side adapter around `app_api::export::import_character_card`.
fn call_import_character_card(
    data_dir: &Path,
    world_id: &str,
    source: &Path,
    correlation_id: &str,
) -> Result<CharacterCardReport, ApiError> {
    let result = app_api::export::import_character_card(data_dir, world_id, source, correlation_id);

    match &result {
        Ok(report) => log::info!(
            "import_character_card ok correlation_id={} world_id={} card_id={} created={} \
             warnings={:?}",
            correlation_id,
            report.world_id,
            report.card_id,
            report.created,
            report.warnings
        ),
        Err(error) => log_failure("import_character_card", error),
    }

    result
}

/// Writes the world card of `world_id` into that world's card directory (CAP-079).
///
/// The host does not choose the directory: the API derives it from the parsed
/// world id, so a caller cannot aim the write anywhere else. Writing it twice — or
/// re-exporting after the world advanced — produces the same bytes, which is what
/// makes a world card comparable on import.
#[tauri::command(rename_all = "snake_case")]
fn export_world_card(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: String,
    summary: Option<String>,
) -> Result<WorldCardReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("export_world_card", &app, &correlation_id)?;
    let _workspace = lock_workspace("export_world_card", &workspace, &correlation_id)?;

    call_export_world_card(
        Path::new(&data_dir),
        &world_id,
        summary.as_deref(),
        &correlation_id,
    )
}

/// The host-side adapter around `app_api::export::export_world_card`.
fn call_export_world_card(
    data_dir: &Path,
    world_id: &str,
    summary: Option<&str>,
    correlation_id: &str,
) -> Result<WorldCardReport, ApiError> {
    let result = app_api::export::export_world_card(data_dir, world_id, summary, correlation_id);

    match &result {
        Ok(report) => log::info!(
            "export_world_card ok correlation_id={} world_id={} card_id={} seed={} \
             generator_version={} created={} directory={}",
            correlation_id,
            report.world_id,
            report.card_id,
            report.seed,
            report.generator_version,
            report.created,
            report.directory
        ),
        Err(error) => log_failure("export_world_card", error),
    }

    result
}

/// Imports a world-card artifact directory into `world_id` (CAP-079).
///
/// Both ids come from the caller and neither is guessed: the target world is an
/// argument because "import" means "put this card into *this* world", and the source
/// is a card *directory* (`manifest.json` + `world-card.json`) rather than a file,
/// which is the shape `export_world_card` writes.
///
/// This command registers a function `app-api` has had all along; without it the
/// world-card round trip was reachable only from tests. The three-way verification
/// (manifest ↔ document ↔ the world in the save index) stays in `app_api`: the host
/// does not decide whether a card describes this world. A card from another world is
/// refused with `INVALID_ARGUMENT` and `details.reason = "card-world-mismatch"`, the
/// same frozen reason word the library already uses.
#[tauri::command(rename_all = "snake_case")]
fn import_world_card(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: String,
    source: String,
) -> Result<WorldCardReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("import_world_card", &app, &correlation_id)?;
    let _workspace = lock_workspace("import_world_card", &workspace, &correlation_id)?;

    call_import_world_card(
        Path::new(&data_dir),
        &world_id,
        Path::new(&source),
        &correlation_id,
    )
}

/// The host-side adapter around `app_api::export::import_world_card`.
fn call_import_world_card(
    data_dir: &Path,
    world_id: &str,
    source: &Path,
    correlation_id: &str,
) -> Result<WorldCardReport, ApiError> {
    let result = app_api::export::import_world_card(data_dir, world_id, source, correlation_id);

    match &result {
        Ok(report) => log::info!(
            "import_world_card ok correlation_id={} world_id={} card_id={} seed={} \
             generator_version={} created={} directory={}",
            correlation_id,
            report.world_id,
            report.card_id,
            report.seed,
            report.generator_version,
            report.created,
            report.directory
        ),
        Err(error) => log_failure("import_world_card", error),
    }

    result
}

// ---------------------------------------------------------------------------
// Diagnostics (CAP-114/CAP-115): the `.wcdiag` package and the panel's read.
//
// Both commands are thin for the same reason the export commands are: `app_api`
// owns the package format, the redaction rules, the reason-code set and the
// `diagnostics.enabled` switch. The host only resolves the ambient data
// directory, picks a destination name, and logs.
// ---------------------------------------------------------------------------

/// Exports one `.wcdiag/` diagnostics package into the data directory.
///
/// The destination is derived, never supplied: `<data_dir>/diagnostics-<correlation id>.wcdiag`.
/// A caller-chosen path would let a webview aim a write anywhere the process can write,
/// and the package is a support artifact, not a user-facing export.
///
/// The command refuses with `INVALID_ARGUMENT` and `details.reason =
/// "diagnostics-disabled"` when the switch is off; the panel reads that reason instead of
/// inventing a failure of its own.
#[tauri::command(rename_all = "snake_case")]
fn export_diagnostics(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
) -> Result<DiagnosticsExportReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("export_diagnostics", &app, &correlation_id)?;
    // Serialised with every other command that touches the data directory: the package is
    // written through the same staging-then-rename path a world export uses.
    let _workspace = lock_workspace("export_diagnostics", &workspace, &correlation_id)?;

    call_export_diagnostics(Path::new(&data_dir), &correlation_id)
}

/// The host-side adapter around `app_api::diagnostics::export_diagnostics`.
fn call_export_diagnostics(
    data_dir: &Path,
    correlation_id: &str,
) -> Result<DiagnosticsExportReport, ApiError> {
    let destination = data_dir.join(format!(
        "diagnostics-{correlation_id}{}",
        app_api::diagnostics::PACKAGE_SUFFIX
    ));
    let result = app_api::diagnostics::export_diagnostics(&destination, correlation_id);

    match &result {
        Ok(report) => log::info!(
            "export_diagnostics ok correlation_id={} directory={} files={} bytes={} \
             enabled={} redactions={} content_hash={}",
            correlation_id,
            report.directory,
            report.file_count,
            report.bytes_written,
            report.enabled,
            report.redactions,
            report.content_hash
        ),
        Err(error) => log_failure("export_diagnostics", error),
    }

    result
}

/// Reads the diagnostics report the panel renders, without writing a package.
///
/// This is a pure in-process snapshot: counters, the recent-error ring, one process
/// sample, the switch state. It cannot fail the way a file operation can, but it still
/// returns a `Result` so every command in this crate answers in the same envelope.
#[tauri::command(rename_all = "snake_case")]
fn diagnostics_report() -> Result<DiagnosticsReport, ApiError> {
    let correlation_id = next_correlation_id();
    Ok(call_diagnostics_report(&correlation_id))
}

/// The host-side adapter around `app_api::diagnostics::build_report`.
fn call_diagnostics_report(correlation_id: &str) -> DiagnosticsReport {
    let report = app_api::diagnostics::build_report();

    log::info!(
        "diagnostics_report ok correlation_id={} enabled={} metrics={} operations={} \
         errors={} platform={}",
        correlation_id,
        report.enabled,
        report.metrics.len(),
        report.operations.len(),
        report.errors.len(),
        report.platform
    );

    report
}

///
/// Shared by the AI commands so neither of them can drift into unwrapping the
/// lock; the message is the same one `projection_query` reports inline.
fn lock_workspace<'a>(
    command: &str,
    workspace: &'a Mutex<Workspace>,
    correlation_id: &str,
) -> Result<std::sync::MutexGuard<'a, Workspace>, ApiError> {
    workspace.lock().map_err(|_poisoned| {
        let error = ApiError::internal(
            "the world workspace is unavailable: a previous call panicked while holding it",
            correlation_id,
        );
        log_failure(command, &error);
        error
    })
}

/// The host-side adapter around `Workspace::ai_status`.
///
/// The DTO is returned untouched: §4.7.1 freezes the field names and the u64
/// counters as decimal strings, and re-shaping it here would put a second,
/// silently diverging copy of the wire shape in the host.
fn call_ai_status(workspace: &Workspace, correlation_id: &str) -> Result<AiStatusDto, ApiError> {
    let status = workspace.ai_status();

    log::info!(
        "ai_status ok correlation_id={} enabled={} mode={} queued={} in_flight={} \
         accepted={} rejected={} expired={} dropped={} model_id={:?}",
        correlation_id,
        status.enabled,
        status.mode,
        status.queued,
        status.in_flight,
        status.proposals_accepted,
        status.proposals_rejected,
        status.proposals_expired,
        status.requests_dropped,
        status.model_id
    );

    Ok(status)
}

/// The host-side adapter around `Workspace::set_ai_enabled`.
///
/// `app_api` produces its `ApiError`s without a correlation id (it has no access
/// to the host's per-call id), so every error is stamped here before it travels
/// through `log_failure` — otherwise the log line and the webview envelope would
/// disagree about which call failed.
fn call_set_ai_enabled(
    workspace: &mut Workspace,
    enabled: bool,
    correlation_id: &str,
) -> Result<AiStatusDto, ApiError> {
    let result = workspace
        .set_ai_enabled(enabled)
        .map_err(|error| stamp_correlation_id(error, correlation_id));

    match &result {
        Ok(status) => log::info!(
            "set_ai_enabled ok correlation_id={} requested={} enabled={} mode={} queued={}",
            correlation_id,
            enabled,
            status.enabled,
            status.mode,
            status.queued
        ),
        Err(error) => log_failure("set_ai_enabled", error),
    }

    result
}

// ---------------------------------------------------------------------------
// 自定义内核（JOB-0105）：内容包的列举、读取、创建、删除、导入、导出、校验，以及用指定
// 内容包建一个新世界。
//
// 与导出/导入那两条命令同一性质：宿主只解析环境（数据目录、关联 id）并把调用转给
// app_api。路径安全、摘要算法、dataset_version 兼容判断都在 app_api/content 里，
// 在这里重写任何一条都会变成第二份会漂移的定义。
// ---------------------------------------------------------------------------

/// 列出数据目录下的全部内容包。
///
/// 坏包（目录结构不对、manifest 读不出来）不会让整次列举失败，而是单独列在 rejected
/// 里：一个包坏了不该让用户看不见其他包。读取本身不修改任何文件。
#[tauri::command(rename_all = "snake_case")]
fn list_content_packs(app: tauri::AppHandle) -> Result<ContentPackList, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("list_content_packs", &app, &correlation_id)?;

    call_list_content_packs(Path::new(&data_dir), &correlation_id)
}

/// 读一个内容包的清单与逐文件校验结果。
#[tauri::command(rename_all = "snake_case")]
fn read_content_pack(
    app: tauri::AppHandle,
    pack_id: String,
) -> Result<ContentPackDetail, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("read_content_pack", &app, &correlation_id)?;

    call_read_content_pack(Path::new(&data_dir), &pack_id, &correlation_id)
}

/// 新建一个内容包目录。
///
/// source 只接受 builtin（克隆内置包）与 blank（最小可用包，只含内核必需的文档）；别的
/// 取值由 app_api 以 INVALID_ARGUMENT 拒绝，宿主不自己判。
#[tauri::command(rename_all = "snake_case")]
fn create_content_pack(
    app: tauri::AppHandle,
    pack_id: String,
    source: String,
) -> Result<ContentPackDetail, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("create_content_pack", &app, &correlation_id)?;

    call_create_content_pack(Path::new(&data_dir), &pack_id, &source, &correlation_id)
}

/// 删除一个内容包目录，返回删掉之前的摘要。
#[tauri::command(rename_all = "snake_case")]
fn delete_content_pack(
    app: tauri::AppHandle,
    pack_id: String,
) -> Result<ContentPackSummary, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("delete_content_pack", &app, &correlation_id)?;

    call_delete_content_pack(Path::new(&data_dir), &pack_id, &correlation_id)
}

/// 从一个 .zip 归档导入内容包。
///
/// pack_id 可以不传，此时用归档文件名（去掉扩展名）当包名。归档只接受 STORED 条目、
/// 逐条过路径校验、摘要必须与 manifest 一致、dataset_version 必须与本进程的内核兼容。
#[tauri::command(rename_all = "snake_case")]
fn import_content_pack(
    app: tauri::AppHandle,
    source: String,
    pack_id: Option<String>,
) -> Result<ContentPackDetail, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("import_content_pack", &app, &correlation_id)?;

    call_import_content_pack(
        Path::new(&data_dir),
        Path::new(&source),
        pack_id.as_deref(),
        &correlation_id,
    )
}

/// 把一个内容包导出成 .zip 归档；目的地已存在时拒绝，不覆盖。
#[tauri::command(rename_all = "snake_case")]
fn export_content_pack(
    app: tauri::AppHandle,
    pack_id: String,
    destination: String,
) -> Result<ContentPackArchiveReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("export_content_pack", &app, &correlation_id)?;

    call_export_content_pack(
        Path::new(&data_dir),
        &pack_id,
        Path::new(&destination),
        &correlation_id,
    )
}

/// 只校验一个内容包的 content_hash（清单自洽 + 磁盘字节两层），不改文件。
#[tauri::command(rename_all = "snake_case")]
fn verify_content_pack(
    app: tauri::AppHandle,
    pack_id: String,
) -> Result<ContentPackVerification, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("verify_content_pack", &app, &correlation_id)?;

    call_verify_content_pack(Path::new(&data_dir), &pack_id, &correlation_id)
}

/// 用指定内容包建一个新世界，并把它切成当前会话。
///
/// 这是第二个会写世界的命令（第一个是 advance_world）。它必须经过工作区：建完的世界要
/// 直接成为当前会话，否则紧接着的一次分页会再开一遍，等于白建。
#[tauri::command(rename_all = "snake_case")]
fn create_world(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    archetype: String,
    seed: String,
    name: Option<String>,
    content_pack: Option<String>,
    ruleset: Option<String>,
) -> Result<CreatedWorldReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("create_world", &app, &correlation_id)?;
    let mut workspace = lock_workspace("create_world", &workspace, &correlation_id)?;

    call_create_world(
        &mut workspace,
        Path::new(&data_dir),
        &archetype,
        &seed,
        name.as_deref(),
        content_pack.as_deref(),
        ruleset.as_deref(),
        &correlation_id,
    )
}

/// 读一个内容包文档的原始文本。
///
/// path 必须是包内相对路径。读入口刻意不要求整个包当前能加载：作者常常正是因为包读
/// 不出来才来改文档。路径越界、文件不存在、不是 UTF-8 文本都由 app_api 报原因码。
#[tauri::command(rename_all = "snake_case")]
fn read_content_pack_file(
    app: tauri::AppHandle,
    pack_id: String,
    path: String,
) -> Result<ContentPackFileContent, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("read_content_pack_file", &app, &correlation_id)?;

    call_read_content_pack_file(Path::new(&data_dir), &pack_id, &path, &correlation_id)
}

/// 改写一个内容包文档，返回重算摘要之后的包详情。
///
/// 校验顺序（JSON、结构三关、摘要自检）和换目录落盘全在 app_api/content/documents.rs；
/// 宿主不自己判、也不在这里碰文件，否则就成了第二份会漂移的定义。
///
/// `expected_sha256` 是界面打开这份文档时看到的摘要，可有可无：给了就由 app_api 比对，
/// 盘上已经不是那一份时整次保存取消（reason=pack-file-changed-since-open），宿主原样转达；
/// 不给则维持「后写覆盖」。
#[tauri::command(rename_all = "snake_case")]
fn write_content_pack_file(
    app: tauri::AppHandle,
    pack_id: String,
    path: String,
    content: String,
    expected_sha256: Option<String>,
) -> Result<ContentPackDetail, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("write_content_pack_file", &app, &correlation_id)?;

    call_write_content_pack_file(
        Path::new(&data_dir),
        &pack_id,
        &path,
        &content,
        expected_sha256.as_deref(),
        &correlation_id,
    )
}

/// 宿主编排层：list_content_packs。
fn call_list_content_packs(
    data_dir: &Path,
    correlation_id: &str,
) -> Result<ContentPackList, ApiError> {
    let result = app_api::content::list_packs(data_dir, correlation_id);

    match &result {
        Ok(list) => log::info!(
            "list_content_packs ok correlation_id={} packs={} rejected={}",
            correlation_id,
            list.packs.len(),
            list.rejected.len()
        ),
        Err(error) => log_failure("list_content_packs", error),
    }

    result
}

/// 宿主编排层：read_content_pack。
fn call_read_content_pack(
    data_dir: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<ContentPackDetail, ApiError> {
    let result = app_api::content::read_pack(data_dir, pack_id, correlation_id);

    match &result {
        Ok(detail) => log::info!(
            "read_content_pack ok correlation_id={} pack_id={} files={} matches={}",
            correlation_id,
            detail.summary.pack_id,
            detail.files.len(),
            detail.verification.matches
        ),
        Err(error) => log_failure("read_content_pack", error),
    }

    result
}

/// 宿主编排层：create_content_pack。
fn call_create_content_pack(
    data_dir: &Path,
    pack_id: &str,
    source: &str,
    correlation_id: &str,
) -> Result<ContentPackDetail, ApiError> {
    let request = CreateContentPackRequest {
        pack_id: pack_id.to_string(),
        source: source.to_string(),
    };
    let result = app_api::content::create_pack(data_dir, &request, correlation_id);

    match &result {
        Ok(detail) => log::info!(
            "create_content_pack ok correlation_id={} pack_id={} source={} files={}",
            correlation_id,
            detail.summary.pack_id,
            source,
            detail.files.len()
        ),
        Err(error) => log_failure("create_content_pack", error),
    }

    result
}

/// 宿主编排层：delete_content_pack。
fn call_delete_content_pack(
    data_dir: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<ContentPackSummary, ApiError> {
    let result = app_api::content::delete_pack(data_dir, pack_id, correlation_id);

    match &result {
        Ok(summary) => log::info!(
            "delete_content_pack ok correlation_id={} pack_id={} files={} bytes={}",
            correlation_id,
            summary.pack_id,
            summary.file_count,
            summary.total_bytes
        ),
        Err(error) => log_failure("delete_content_pack", error),
    }

    result
}

/// 宿主编排层：import_content_pack。
fn call_import_content_pack(
    data_dir: &Path,
    source: &Path,
    pack_id: Option<&str>,
    correlation_id: &str,
) -> Result<ContentPackDetail, ApiError> {
    let result = app_api::content::import_pack(data_dir, source, pack_id, correlation_id);

    match &result {
        Ok(detail) => log::info!(
            "import_content_pack ok correlation_id={} pack_id={} files={} content_hash={}",
            correlation_id,
            detail.summary.pack_id,
            detail.files.len(),
            detail.summary.content_hash
        ),
        Err(error) => log_failure("import_content_pack", error),
    }

    result
}

/// 宿主编排层：export_content_pack。
fn call_export_content_pack(
    data_dir: &Path,
    pack_id: &str,
    destination: &Path,
    correlation_id: &str,
) -> Result<ContentPackArchiveReport, ApiError> {
    let result = app_api::content::export_pack(data_dir, pack_id, destination, correlation_id);

    match &result {
        Ok(report) => log::info!(
            "export_content_pack ok correlation_id={} pack_id={} files={} bytes={}",
            correlation_id,
            report.pack_id,
            report.file_count,
            report.bytes_written
        ),
        Err(error) => log_failure("export_content_pack", error),
    }

    result
}

/// 宿主编排层：verify_content_pack。
fn call_verify_content_pack(
    data_dir: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<ContentPackVerification, ApiError> {
    let result = app_api::content::verify_pack(data_dir, pack_id, correlation_id);

    match &result {
        Ok(verification) => log::info!(
            "verify_content_pack ok correlation_id={} pack_id={} matches={} listed_files={} \
             problems={}",
            correlation_id,
            pack_id,
            verification.matches,
            verification.listed_files,
            verification.problems.len()
        ),
        Err(error) => log_failure("verify_content_pack", error),
    }

    result
}

/// 宿主编排层：create_world。
///
/// 只把报告交出去：建世界顺带装上的会话留在工作区里，和 advance_world 同理。
fn call_create_world(
    workspace: &mut Workspace,
    data_dir: &Path,
    archetype: &str,
    seed: &str,
    name: Option<&str>,
    content_pack: Option<&str>,
    ruleset: Option<&str>,
    correlation_id: &str,
) -> Result<CreatedWorldReport, ApiError> {
    let result = workspace.create_world(
        data_dir,
        archetype,
        seed,
        name,
        content_pack,
        ruleset,
        correlation_id,
    );

    match &result {
        Ok(answer) => log::info!(
            "create_world ok correlation_id={} world_id={} tick={} revision={} \
             content_pack={} content_origin={} session={}",
            correlation_id,
            answer.report.world_id,
            answer.report.tick,
            answer.report.revision,
            answer.report.content_pack,
            answer.report.content_origin,
            answer.session.as_str()
        ),
        Err(error) => log_failure("create_world", error),
    }

    result.map(|answer| answer.report)
}

/// 宿主编排层：read_content_pack_file。
fn call_read_content_pack_file(
    data_dir: &Path,
    pack_id: &str,
    path: &str,
    correlation_id: &str,
) -> Result<ContentPackFileContent, ApiError> {
    let result = app_api::content::read_pack_file(data_dir, pack_id, path, correlation_id);

    match &result {
        Ok(file) => log::info!(
            "read_content_pack_file ok correlation_id={} pack_id={} path={} bytes={} sha256={}",
            correlation_id,
            file.pack_id,
            file.path,
            file.bytes,
            file.sha256
        ),
        Err(error) => log_failure("read_content_pack_file", error),
    }

    result
}

/// 宿主编排层：write_content_pack_file。
fn call_write_content_pack_file(
    data_dir: &Path,
    pack_id: &str,
    path: &str,
    content: &str,
    expected_sha256: Option<&str>,
    correlation_id: &str,
) -> Result<ContentPackDetail, ApiError> {
    let result = app_api::content::write_pack_file(
        data_dir,
        pack_id,
        path,
        content,
        expected_sha256,
        correlation_id,
    );

    match &result {
        Ok(detail) => log::info!(
            "write_content_pack_file ok correlation_id={} pack_id={} path={} files={} \
             content_hash={}",
            correlation_id,
            detail.summary.pack_id,
            path,
            detail.files.len(),
            detail.summary.content_hash
        ),
        Err(error) => log_failure("write_content_pack_file", error),
    }

    result
}

// ---------------------------------------------------------------------------
// Windows startup guard: never hang silently without a window.
// ---------------------------------------------------------------------------

fn startup_timeout() -> Duration {
    let millis = std::env::var("WORLDCREATION_STARTUP_TIMEOUT_MS")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .unwrap_or(20_000)
        .max(1_000);
    Duration::from_millis(millis)
}

/// Fail fast if Tauri ever returns from `run` with a window that never became
/// usable, or blocks before the window exists.
///
/// This is the guard for the failure mode that hurts most on Windows: a broken
/// WebView2 install or a non-interactive session can leave a GUI process running
/// with no window and no output, which looks like a hang to CI and to users.
fn spawn_startup_watchdog() {
    let timeout = startup_timeout();
    let spawned = std::thread::Builder::new()
        .name("studio-startup-watchdog".to_string())
        .spawn(move || {
            std::thread::sleep(timeout);
            if WINDOW_READY.load(Ordering::SeqCst) {
                return;
            }
            let message = format!(
                "studio: fatal: the main window was not shown within {} ms; exiting with code \
                 {EXIT_WINDOW_TIMEOUT} instead of hanging without a window",
                timeout.as_millis()
            );
            let _ = writeln!(std::io::stderr(), "{message}");
            let _ = std::io::stderr().flush();
            log::error!("{message}");
            log::logger().flush();
            std::process::exit(EXIT_WINDOW_TIMEOUT);
        });

    if let Err(err) = spawned {
        // Not fatal: the explicit setup error path still exits non-zero.
        eprintln!("studio: warning: could not start the startup watchdog: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correlation_ids_are_unique_and_greppable() {
        let first = next_correlation_id();
        let second = next_correlation_id();
        assert_ne!(first, second);
        assert!(first.starts_with("studio-"), "unexpected id shape: {first}");
        assert!(second.starts_with("studio-"));
    }

    #[test]
    fn startup_timeout_has_a_floor() {
        // A zero/negative budget would make the guard fire before Tauri can work.
        assert!(startup_timeout() >= Duration::from_millis(1_000));
    }

    #[test]
    fn ready_log_file_name_is_stable() {
        // The smoke test locates the log file by this name.
        assert_eq!(LOG_FILE_NAME, "studio.log");
    }

    fn install_dir() -> PathBuf {
        PathBuf::from(r"C:\Program Files\WorldCreation")
    }

    #[test]
    fn neither_override_leaves_the_choice_to_tauri() {
        let base = install_dir();
        let (chosen, source) = data_dir_choice(Some(base.as_path()), None, false);
        assert_eq!(chosen, None);
        assert_eq!(source, DataDirSource::Default);
    }

    #[test]
    fn a_portable_marker_puts_the_data_beside_the_executable() {
        let base = install_dir();
        let (chosen, source) = data_dir_choice(Some(base.as_path()), None, true);
        assert_eq!(chosen, Some(base.join(PORTABLE_DATA_DIR)));
        assert_eq!(source, DataDirSource::Portable);
    }

    /// An explicit variable outranks the marker: someone who names a directory
    /// means it, even inside a portable folder.
    #[test]
    fn the_environment_wins_over_portable_mode() {
        let base = install_dir();
        let (chosen, source) = data_dir_choice(Some(base.as_path()), Some(r"D:\worlds"), true);
        assert_eq!(chosen, Some(PathBuf::from(r"D:\worlds")));
        assert_eq!(source, DataDirSource::Environment);
    }

    #[test]
    fn a_relative_override_is_read_next_to_the_executable() {
        let base = install_dir();
        let (chosen, source) = data_dir_choice(Some(base.as_path()), Some("worlds"), false);
        assert_eq!(chosen, Some(base.join("worlds")));
        assert_eq!(source, DataDirSource::Environment);
    }

    /// An empty variable is what a launcher script produces when the user typed
    /// nothing. Treating it as a path would scatter the worlds into whatever
    /// directory the process was started from.
    #[test]
    fn a_blank_override_is_not_an_override() {
        let base = install_dir();
        for blank in ["", "   ", "\t"] {
            let (chosen, source) = data_dir_choice(Some(base.as_path()), Some(blank), true);
            assert_eq!(
                chosen,
                Some(base.join(PORTABLE_DATA_DIR)),
                "input {blank:?}"
            );
            assert_eq!(source, DataDirSource::Portable, "input {blank:?}");
        }
    }

    #[test]
    fn a_marker_without_a_known_executable_dir_falls_back() {
        let (chosen, source) = data_dir_choice(None, None, true);
        assert_eq!(chosen, None);
        assert_eq!(source, DataDirSource::Default);
    }

    fn request(view_mode: &str) -> AppInfoRequest {
        AppInfoRequest {
            view_mode: view_mode.to_string(),
        }
    }

    #[test]
    fn adapter_returns_app_info_for_studio() {
        let dto = call_app_api(
            &request("studio"),
            "corr-test-ok",
            "0.1.0",
            r"C:\data\studio",
        )
        .expect("studio view_mode must succeed");

        assert_eq!(dto.correlation_id, "corr-test-ok");
        assert_eq!(dto.app_version, "0.1.0");
        assert_eq!(dto.data_dir, r"C:\data\studio");
        assert_eq!(dto.view_mode.as_str(), "studio");
        assert_eq!(dto.contract_version, app_api::CONTRACT_VERSION);
        assert_eq!(dto.schema_version, app_api::SCHEMA_VERSION);
    }

    /// The hard acceptance criterion: an unknown `view_mode` must keep
    /// `ErrorCode::InvalidArgument` on the wire. This test asserts the exact
    /// serialized shape the front end switches on, so a future refactor cannot
    /// silently swallow or re-map the error.
    #[test]
    fn adapter_passes_invalid_view_mode_through_untouched() {
        let err = call_app_api(
            &request("wizard"),
            "corr-test-bad",
            "0.1.0",
            r"C:\data\studio",
        )
        .expect_err("unknown view_mode must fail");

        assert_eq!(err.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(err.correlation_id, "corr-test-bad");
        assert!(err.message.contains("wizard"), "message: {}", err.message);

        let wire = serde_json::to_value(&err).expect("ApiError must serialize");
        assert_eq!(wire["code"], "INVALID_ARGUMENT");
        assert_eq!(wire["correlation_id"], "corr-test-bad");
        assert!(wire.get("details").is_none(), "details must stay absent");
    }

    #[test]
    fn adapter_maps_empty_data_dir_to_internal() {
        let err = call_app_api(&request("studio"), "corr-test-dir", "0.1.0", "")
            .expect_err("empty data_dir must fail");

        assert_eq!(err.code.as_str(), "INTERNAL");
        assert_eq!(err.correlation_id, "corr-test-dir");
    }

    // -----------------------------------------------------------------------
    // World commands
    // -----------------------------------------------------------------------

    use crate::test_support::TempDataDir;

    /// The hex form a 32-hex world id has for byte `byte` repeated 16 times.
    ///
    /// Written out instead of building a `world_domain::WorldId` so this crate does not
    /// need a `world-*` dependency just for its tests.
    fn world_hex(byte: u8) -> String {
        format!("{byte:02x}").repeat(16)
    }

    fn page_request(world_id: String, view: &str) -> ProjectionRequest {
        ProjectionRequest {
            world_id,
            view: view.to_string(),
            cursor: None,
            limit: None,
        }
    }

    /// A fresh profile has no `worlds/` directory yet: listing must answer "no worlds"
    /// rather than fail. The seeded-catalog cases (sorting, decoded clock) live with the
    /// catalog itself, in `app_api::catalog`'s tests.
    #[test]
    fn list_worlds_adapter_lists_no_worlds_for_a_fresh_profile() {
        let data_dir = TempDataDir::new("host-list");

        let worlds =
            call_list_worlds(data_dir.path(), "corr-list").expect("an empty profile lists");

        assert!(worlds.is_empty(), "expected no worlds, got {worlds:?}");
    }

    /// The user-facing promise: a world that is on disk but unreadable is reported,
    /// not hidden. The error also has to carry the *host's* correlation id, or the
    /// log line and the UI error cannot be joined.
    #[test]
    fn list_worlds_adapter_reports_a_corrupt_world_as_internal() {
        let data_dir = TempDataDir::new("host-corrupt");
        // A record under `worlds/` whose name is not a 32-hex world id. The catalog must
        // refuse the whole list instead of skipping the record it cannot explain.
        let bogus = data_dir.path().join("worlds").join("not-a-world");
        std::fs::create_dir_all(&bogus).expect("create the bogus record");

        let error = call_list_worlds(data_dir.path(), "corr-corrupt-host")
            .expect_err("a corrupt catalog must fail the whole list");

        assert_eq!(error.code.as_str(), "INTERNAL");
        assert_eq!(
            error.correlation_id, "corr-corrupt-host",
            "the host stamps its own correlation id on app_api's error"
        );
        assert!(
            error.message.contains("not-a-world"),
            "message should name the offending record: {}",
            error.message
        );
    }

    // Two acceptance tests used to live here and now live next to the code they exercise,
    // in `app_api::workspace::tests`:
    //
    //   * `projection_query_matches_app_api_on_the_same_state` — the page this crate hands
    //     back is identical (struct and wire) to `app_api::projection_query` on the same
    //     state, for all three views;
    //   * `projection_query_leaves_the_world_untouched` — projecting never advances the
    //     tick, the revision or the state hash.
    //
    // They need a *seeded* world, and only `app-api` carries the fixtures for one; keeping
    // them here would pull `world-sim`/`world-store` back into this crate's manifest as dev
    // dependencies, which is exactly the edge this change removes.

    /// The projection adapter must pass `app_api`'s error codes through unchanged:
    /// the front end switches on those codes.
    #[test]
    fn projection_adapter_passes_error_codes_through_with_the_host_correlation_id() {
        let data_dir = TempDataDir::new("host-errors");
        // An unreferenced world exercises the error path without needing a save index.
        let world_id = world_hex(0x64);

        let mut workspace = Workspace::new();
        let error = call_projection_query(
            &mut workspace,
            data_dir.path(),
            &page_request(world_id, "no_such_view"),
            "corr-error",
        )
        .expect_err("an unknown view must fail");

        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(error.correlation_id, "corr-error");

        let wire = serde_json::to_value(&error).expect("ApiError serializes");
        assert_eq!(wire["code"], "INVALID_ARGUMENT");
        assert_eq!(wire["correlation_id"], "corr-error");
    }

    // -----------------------------------------------------------------------
    // Layer read models (JOB-0059 / JOB-0061)
    // -----------------------------------------------------------------------

    /// An unknown layer is refused on the existing `INVALID_ARGUMENT` code with the
    /// stable `details.reason`: the ten `ErrorCode` variants are frozen, so a new layer
    /// name can never become a new error code.
    #[test]
    fn layer_view_adapter_rejects_an_unknown_layer_with_the_stable_reason() {
        capture_logs();
        let data_dir = TempDataDir::new("host-layer-unknown");
        let world_id = world_hex(0x67);

        let mut workspace = Workspace::new();
        let error = call_layer_view(
            &mut workspace,
            data_dir.path(),
            &layer_view_request(Some(world_id), Some("politix".to_string())),
            "corr-layer-unknown",
        )
        .expect_err("a layer outside the five must be refused");

        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(error.correlation_id, "corr-layer-unknown");

        let wire = serde_json::to_value(&error).expect("ApiError serializes");
        assert_eq!(wire["code"], "INVALID_ARGUMENT");
        assert_eq!(
            wire["details"]["reason"], "unknown-layer",
            "the frozen unknown-layer reason, on the existing INVALID_ARGUMENT code"
        );
        assert!(
            error.message.contains("politix"),
            "the refusal should name the layer it got: {}",
            error.message
        );

        let lines = captured_lines_containing_all(&[
            "world_layer_view failed code=",
            "correlation_id=corr-layer-unknown",
        ]);
        assert_eq!(lines.len(), 1, "one failure line, got {lines:?}");
    }

    /// The two parameters must reach `app_api` unchanged, including their absence: the
    /// host does not pick a layer for the caller.
    #[test]
    fn layer_view_request_carries_both_parameters_without_defaulting_a_layer() {
        let request = layer_view_request(Some("WID_AB".to_string()), Some("stage".to_string()));
        assert_eq!(request.world_id, "WID_AB");
        assert_eq!(request.layer, "stage");

        let empty = layer_view_request(None, None);
        assert_eq!(empty.world_id, "", "a missing world_id is not invented");
        assert_eq!(
            empty.layer, "",
            "a missing layer must not become one of the five"
        );
    }

    // -----------------------------------------------------------------------
    // Narrative read path (§9.6 / JOB-0025)
    // -----------------------------------------------------------------------

    /// A world nobody has is refused with the contract's code, the host's
    /// correlation id and exactly one failure line — never an empty batch that
    /// would read as "this world has no prose".
    #[test]
    fn narrative_query_refuses_a_world_that_does_not_exist() {
        capture_logs();
        let data_dir = TempDataDir::new("host-narrative-refusal");
        let world_id = world_hex(0x66);

        let mut workspace = Workspace::new();
        let error = call_narrative_query(
            &mut workspace,
            data_dir.path(),
            &narrative_request(Some(world_id.clone()), None, None),
            "corr-narr-refused",
        )
        .expect_err("a world with no save index must be refused");

        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(
            error.correlation_id, "corr-narr-refused",
            "the host stamps its own correlation id"
        );
        let wire = serde_json::to_value(&error).expect("ApiError serializes");
        assert_eq!(
            wire["details"]["reason"], "world-not-found",
            "the frozen WORLD_NOT_FOUND reason, on the existing INVALID_ARGUMENT code"
        );
        assert_refusal(&error, "corr-narr-refused", "narrative_query");
    }

    /// The three §3.1 parameters must reach `app_api` unchanged.
    ///
    /// The host is a thin shell: it does not validate `tick` or `limit` itself,
    /// and it does not clamp them either — the clamping rule lives in `app_api`
    /// (`narrative_limit`), together with the "omitted world means the open
    /// world" rule. What the host *must* prove is that it carries all three
    /// fields into the request, which `narrative_request_carries_the_three_optional_parameters`
    /// pins directly, and that the request actually reaches `app_api`, which the
    /// error messages below pin: they are `app_api`'s own wording, produced only
    /// after it received the `NarrativeRequest`.
    ///
    /// The end-to-end success path (`rows` coming back through this adapter) is
    /// covered in `app_api`'s own integration tests: to make a world "exist" the
    /// host test would have to create `<data_dir>/worlds/<hex>/world.sqlite`, and
    /// `boundary-check`'s `database-ownership` rule forbids `studio-host` from
    /// naming that file, even in a test. Refusing to write world state from the
    /// host is the rule working as intended, so the proof lives one layer down.
    #[test]
    fn narrative_query_forwards_the_three_parameters_to_app_api() {
        let data_dir = TempDataDir::new("host-narrative-forwarding");
        let mut workspace = Workspace::new();

        // No world named and none open: `app_api`'s own sentence for the omitted
        // world_id proves the `None` crossed the boundary intact.
        let error = call_narrative_query(
            &mut workspace,
            data_dir.path(),
            &narrative_request(None, Some(4_200), None),
            "corr-narr-none",
        )
        .expect_err("no open world and no world_id must be refused");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert!(
            error.message.contains("no world is open"),
            "app_api's own message for the omitted world: {}",
            error.message
        );

        // A named world that does not exist: the message echoes the exact hex the
        // CLI/webview asked for, which is the world_id that reached app_api.
        let world_id = world_hex(0x67);
        let error = call_narrative_query(
            &mut workspace,
            data_dir.path(),
            &narrative_request(Some(world_id.clone()), Some(4_200), Some(0)),
            "corr-narr-forwarded",
        )
        .expect_err("a world with no save index must be refused");
        assert!(
            error.message.contains(&world_id),
            "app_api echoes the world_id the host forwarded: {}",
            error.message
        );
        assert!(
            error.message.contains("no save index at"),
            "app_api's own refusal sentence: {}",
            error.message
        );

        // The host adds no validation of its own: a limit of 0 and an oversized
        // limit both travel unchanged and are answered by app_api's world check,
        // not by a local "invalid limit" branch (`narrative_limit` clamps later).
        for limit in [Some(0_u32), Some(u32::MAX), None] {
            let error = call_narrative_query(
                &mut workspace,
                data_dir.path(),
                &narrative_request(Some(world_id.clone()), None, limit),
                "corr-narr-limit",
            )
            .expect_err("the world check answers first");
            assert!(
                error.message.contains("no save index at"),
                "limit {limit:?} must not be validated by the host: {}",
                error.message
            );
        }

        // The read never creates the side channel beside a world: no directory was
        // written for it (a read is strictly read-only, §3.1).
        assert!(
            !data_dir
                .path()
                .join("worlds")
                .join(&world_id)
                .join("narrative.sqlite")
                .exists(),
            "a read must not create the side channel"
        );
    }

    /// The §3.1 request builder carries all three fields, including the value that
    /// means "the default limit".
    #[test]
    fn narrative_request_carries_the_three_optional_parameters() {
        let request = narrative_request(Some(world_hex(0x68)), Some(7), Some(1_000));
        assert_eq!(request.world_id, Some(world_hex(0x68)));
        assert_eq!(request.tick, Some(7));
        assert_eq!(request.limit, Some(1_000));

        let empty = narrative_request(None, None, None);
        assert_eq!(empty, NarrativeRequest::default());
    }

    /// The webview sends the bare §5.3 request object, so the flat invoke shape must
    /// produce exactly the same request as the nested one.
    #[test]
    fn projection_command_accepts_the_bare_contract_request() {
        let world_id = world_hex(0x71);

        let merged = merge_projection_request(
            None,
            Some(world_id.clone()),
            Some("being_list".to_string()),
            Some("cursor-1".to_string()),
            Some(25),
        );

        assert_eq!(
            merged,
            ProjectionRequest {
                world_id,
                view: "being_list".to_string(),
                cursor: Some("cursor-1".to_string()),
                limit: Some(25),
            }
        );
    }

    /// The older envelope style (`{ request: {...} }`, what `get_app_info` uses) must
    /// keep working and must win over the flat fields.
    #[test]
    fn projection_command_accepts_the_nested_request_envelope() {
        let nested = page_request(world_hex(0x72), "event_feed");
        let merged = merge_projection_request(
            Some(nested.clone()),
            Some(world_hex(0x73)),
            Some("world_overview".to_string()),
            None,
            Some(500),
        );

        assert_eq!(merged, nested);
    }

    /// A caller that names no world must get the contract's error, not a default world:
    /// an empty request reaches `app_api` and comes back `INVALID_ARGUMENT`.
    #[test]
    fn projection_command_without_a_request_asks_for_a_missing_world() {
        let request = merge_projection_request(None, None, None, None, None);

        assert_eq!(request.world_id, "");
        assert_eq!(request.view, "");
        assert_eq!(request.cursor, None);
        assert_eq!(request.limit, None);
    }

    // -----------------------------------------------------------------------
    // Star map (§4.3)
    // -----------------------------------------------------------------------

    /// The webview sends the bare §4.3 request object, so the flat invoke shape must
    /// produce exactly the same request as the nested one.
    #[test]
    fn universe_command_accepts_the_bare_contract_request() {
        let merged = merge_universe_map_request(
            None,
            Some("42".to_string()),
            Some("s3".to_string()),
            Some(8),
        );

        assert_eq!(
            merged,
            UniverseMapRequest {
                universe_seed: "42".to_string(),
                cursor: Some("s3".to_string()),
                limit: Some(8),
            }
        );
    }

    /// The envelope style (`{ request: {...} }`) must keep working and must win over
    /// the flat fields, or a caller that sends both gets a silently mixed request.
    #[test]
    fn universe_command_accepts_the_nested_request_envelope() {
        let nested = UniverseMapRequest {
            universe_seed: "7".to_string(),
            cursor: Some("s2".to_string()),
            limit: Some(4),
        };

        let merged = merge_universe_map_request(
            Some(nested.clone()),
            Some("99".to_string()),
            Some("s9".to_string()),
            Some(64),
        );

        assert_eq!(merged, nested);
    }

    /// A missing seed must not be invented: it reaches `app_api` as an empty string and
    /// comes back `INVALID_ARGUMENT`, carrying the *host's* correlation id so the log
    /// line and the UI error can be joined.
    #[test]
    fn universe_command_answers_a_missing_seed_with_the_contract_error() {
        let request = merge_universe_map_request(None, None, None, None);

        assert_eq!(request.universe_seed, "");
        assert_eq!(request.cursor, None);
        assert_eq!(request.limit, None);

        let error = call_universe_map(&request, "corr-universe")
            .expect_err("an empty universe seed must be refused");

        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(error.correlation_id, "corr-universe");

        let wire = serde_json::to_value(&error).expect("ApiError serializes");
        assert_eq!(wire["code"], "INVALID_ARGUMENT");
        assert_eq!(wire["correlation_id"], "corr-universe");
    }

    /// The adapter must not reshape a page: what the webview receives is what
    /// `app_api::universe_map` produced, including the wire types §4.3 froze
    /// (`universe_seed` and `world_seed` as decimal strings, `next_cursor` as `null`).
    #[test]
    fn universe_adapter_returns_the_page_app_api_built() {
        let request = UniverseMapRequest {
            universe_seed: "5".to_string(),
            cursor: None,
            limit: Some(2),
        };
        let expected = app_api::universe_map(&request).expect("seed 5 generates");

        let page = call_universe_map(&request, "corr-page").expect("the adapter passes the page");

        assert_eq!(page, expected);
        assert_eq!(page.systems.len(), 2);
        assert_eq!(page.universe_seed, "5");
        assert_eq!(
            page.next_cursor.as_deref(),
            Some("s2"),
            "two of eight systems leaves a cursor to the third"
        );

        let wire = serde_json::to_value(&page).expect("the page serializes");
        assert_eq!(wire["universe_seed"], "5");
        assert!(wire["systems"][0]["world_seed"].as_str().is_some());
        assert_eq!(wire["next_cursor"], "s2");
        assert!(wire.get("truncated_planets").is_some());
    }

    // AI sidecar (§4.6/§4.7): the adapter must pass the frozen DTO through
    // untouched, and the two commands must agree about what "no model yet" means.

    /// A fresh workspace has AI off and no model: the §4.7.1 wire shape must say
    /// exactly that, with the u64 counters as decimal strings rather than numbers.
    #[test]
    fn ai_status_adapter_reports_a_fresh_workspace_as_disabled() {
        let workspace = Workspace::new();

        let status =
            call_ai_status(&workspace, "corr-ai-fresh").expect("a status read cannot fail");

        assert!(!status.enabled);
        assert_eq!(status.mode, "disabled");
        assert_eq!(status.queued, 0);
        assert_eq!(status.in_flight, 0);
        assert_eq!(status.proposals_accepted, "0");
        assert_eq!(status.proposals_rejected, "0");
        assert_eq!(status.proposals_expired, "0");
        assert_eq!(status.requests_dropped, "0");
        assert_eq!(status.last_error, None);
        assert_eq!(status.model_id, None);
        assert_eq!(status.last_latency_ms, None);

        let wire = serde_json::to_value(&status).expect("AiStatusDto serializes");
        assert_eq!(wire["mode"], "disabled");
        assert_eq!(wire["proposals_accepted"], "0", "u64 counters are strings");
        assert_eq!(wire["requests_dropped"], "0");
        assert_eq!(wire["last_latency_ms"], serde_json::Value::Null);
        assert_eq!(wire["model_id"], serde_json::Value::Null);
    }

    /// Enabling AI with no model loaded is a success that reports `no_model` — not an
    /// error, and not a pretend-`ready`. The round trip through the adapter must leave
    /// the DTO byte-identical to what `app_api` returned.
    #[test]
    fn set_ai_enabled_adapter_reports_no_model_without_failing() {
        let mut workspace = Workspace::new();

        let enabled = call_set_ai_enabled(&mut workspace, true, "corr-ai-on")
            .expect("enabling AI without a model is not an error");

        assert!(enabled.enabled);
        assert_eq!(enabled.mode, "no_model");
        assert_eq!(enabled, workspace.ai_status(), "the adapter adds nothing");

        let disabled = call_set_ai_enabled(&mut workspace, false, "corr-ai-off")
            .expect("disabling AI always succeeds");

        assert!(!disabled.enabled);
        assert_eq!(disabled.mode, "disabled");
    }

    /// Losing the lock must produce the same §5.3 envelope as every other command,
    /// carrying the host's correlation id rather than `app_api`'s empty one.
    #[test]
    fn ai_commands_stamp_the_correlation_id_on_a_poisoned_workspace() {
        let workspace = Mutex::new(Workspace::new());

        // Poison the lock the way a panicking command would.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = workspace.lock().expect("first lock is clean");
            panic!("simulated panic while holding the workspace");
        }));

        let error = lock_workspace("ai_status", &workspace, "corr-ai-poisoned")
            .expect_err("a poisoned workspace must fail the command");

        assert_eq!(error.code.as_str(), "INTERNAL");
        assert_eq!(error.correlation_id, "corr-ai-poisoned");

        let wire = serde_json::to_value(&error).expect("ApiError serializes");
        assert_eq!(wire["code"], "INTERNAL");
        assert_eq!(wire["correlation_id"], "corr-ai-poisoned");
    }

    /// Every command with a multi-word argument must be exposed under its snake_case
    /// name, and the handler list is the whole command surface: nothing may be
    /// reachable from the webview by another route.
    ///
    /// `export_world` and `import_world` are in the list because §4.1/§4.2 name them
    /// that way and the release harness greps for those exact names; dropping one
    /// from the handler would leave the feature silently missing at runtime. The five
    /// CAP-079 card commands are in it for the same reason: the card UI calls them by
    /// these exact names, and a rename on either side is a runtime "command not
    /// found", not a compile error. `narrative_query` is in it because §3.1 of the
    /// JOB-0025 contract fixes the name and the webview's narrative panel invokes it
    /// literally.
    ///
    /// The check reads this file's own source because registration and the
    /// `rename_all` attribute are compile-time facts that no runtime assertion can
    /// see. Whitespace is stripped first so `cargo fmt` re-wrapping the handler list
    /// or a multi-line signature cannot make the test lie.
    #[test]
    fn commands_with_multi_word_arguments_are_registered_under_snake_case_names() {
        let source: String = include_str!("lib.rs")
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();

        assert!(
            source.contains("tauri::generate_handler!["),
            "the handler list moved; update this test with it"
        );
        // The whole tail of the handler list, so a command cannot be dropped or added
        // without this test noticing.
        assert!(
            source.contains(
                "projection_query,world_layer_view,narrative_query,universe_map,ai_status,\
                 set_ai_enabled,export_world,import_world,export_fate_chart,\
                 create_character_card,get_character_card,list_character_cards,\
                 export_character_card,import_character_card,export_world_card,\
                 import_world_card,export_diagnostics,diagnostics_report,model_download,\
                 model_download_status,model_download_cancel,approval_submit,\
                 approval_list,approval_decide,growth_export,media_status,media_generate,\
                 advance_world,world_state_view,entity_history,list_content_packs,read_content_pack,\
                 create_content_pack,delete_content_pack,import_content_pack,\
                 export_content_pack,verify_content_pack,create_world,read_content_pack_file,\
                 write_content_pack_file]"
            ),
            "projection_query, world_layer_view, narrative_query, universe_map, ai_status, \
             set_ai_enabled, export_world, import_world, export_fate_chart, the six CAP-079 \
             card commands, the two diagnostics commands, the three JOB-0055 \
             model-download commands, the three JOB-0039 approval commands, the \
             JOB-0063/JOB-0064 growth and advance commands, the eight JOB-0105 \
             content-pack commands and the two JOB-0113 document-editing commands must be \
             registered in this order"
        );

        for command in [
            "projection_query",
            "world_layer_view",
            "narrative_query",
            "ai_status",
            "set_ai_enabled",
            "export_world",
            "import_world",
            "export_fate_chart",
            "create_character_card",
            "get_character_card",
            "list_character_cards",
            "export_character_card",
            "import_character_card",
            "export_world_card",
            "import_world_card",
            "export_diagnostics",
            "diagnostics_report",
            "approval_submit",
            "approval_list",
            "approval_decide",
            "growth_export",
            "media_status",
            "media_generate",
            "advance_world",
            "world_state_view",
            "entity_history",
            "list_content_packs",
            "read_content_pack",
            "create_content_pack",
            "delete_content_pack",
            "import_content_pack",
            "export_content_pack",
            "verify_content_pack",
            "create_world",
            "read_content_pack_file",
            "write_content_pack_file",
        ] {
            let attribute = format!("#[tauri::command(rename_all=\"snake_case\")]fn{command}(");
            assert!(
                source.contains(&attribute),
                "{command} must be declared with rename_all = \"snake_case\""
            );
        }
    }

    /// Lines captured by [`CaptureLogger`] for the assertions below.
    static CAPTURED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// A `log` sink so the `studio` command lines can be asserted instead of assumed.
    struct CaptureLogger;

    impl log::Log for CaptureLogger {
        fn enabled(&self, _metadata: &log::Metadata<'_>) -> bool {
            true
        }

        fn log(&self, record: &log::Record<'_>) {
            let mut lines = CAPTURED.lock().unwrap_or_else(|error| error.into_inner());
            lines.push(record.args().to_string());
        }

        fn flush(&self) {}
    }

    static CAPTURE_LOGGER: CaptureLogger = CaptureLogger;

    /// Installs the capture sink once: `log` allows exactly one global logger, and
    /// the desktop runtime is the only other place one is installed (tests never
    /// call `run()`, so there is no conflict).
    fn capture_logs() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            log::set_logger(&CAPTURE_LOGGER).expect("no other test installs a logger");
            log::set_max_level(log::LevelFilter::Info);
        });
    }

    /// Every captured line that contains all `needles`.
    ///
    /// The sink is process-global while `cargo test` runs test threads in parallel, so a
    /// bare command-name needle also matches a sibling test's line for the same command.
    /// Callers therefore scope on the correlation id they minted themselves, which is
    /// unique per call, and the "exactly one line" claim stays true under any ordering.
    fn captured_lines_containing_all(needles: &[&str]) -> Vec<String> {
        let lines = CAPTURED.lock().unwrap_or_else(|error| error.into_inner());
        lines
            .iter()
            .filter(|line| needles.iter().all(|needle| line.contains(needle)))
            .cloned()
            .collect()
    }

    /// §4.6/§4.7: both commands must emit exactly one log line carrying the host's
    /// per-call correlation id — the same exchange record `list_worlds` and
    /// `projection_query` produce, so a status paste is greppable in `studio.log`.
    #[test]
    fn ai_commands_log_one_line_with_the_host_correlation_id() {
        capture_logs();

        let mut workspace = Workspace::new();
        let read_correlation = next_correlation_id();
        let toggle_correlation = next_correlation_id();

        call_ai_status(&workspace, &read_correlation).expect("a status read cannot fail");
        call_set_ai_enabled(&mut workspace, false, &toggle_correlation)
            .expect("disabling AI always succeeds");

        // Scoped on the ids this test minted: a sibling test's `ai_status ok` line is in
        // the same global sink whenever the two tests run concurrently.
        let read_lines = captured_lines_containing_all(&[
            "ai_status ok",
            &format!("correlation_id={read_correlation}"),
        ]);
        assert_eq!(
            read_lines.len(),
            1,
            "one line per command, got {read_lines:?}"
        );
        assert!(
            read_lines[0].contains(&format!("correlation_id={read_correlation}")),
            "the status line must carry the host correlation id: {}",
            read_lines[0]
        );

        let toggle_lines = captured_lines_containing_all(&[
            "set_ai_enabled ok",
            &format!("correlation_id={toggle_correlation}"),
        ]);
        assert_eq!(
            toggle_lines.len(),
            1,
            "one line per command, got {toggle_lines:?}"
        );
        assert!(
            toggle_lines[0].contains(&format!("correlation_id={toggle_correlation}")),
            "the toggle line must carry the host correlation id: {}",
            toggle_lines[0]
        );
        assert!(
            toggle_lines[0].contains("mode=disabled"),
            "the toggle line must report the resulting mode: {}",
            toggle_lines[0]
        );
    }

    /// The failure path logs through the one shared `log_failure` shape, so an AI
    /// error is greppable exactly like a projection error.
    #[test]
    fn ai_failures_use_the_shared_studio_failure_line() {
        capture_logs();

        let workspace = Mutex::new(Workspace::new());
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = workspace.lock().expect("first lock is clean");
            panic!("simulated panic while holding the workspace");
        }));

        let correlation = next_correlation_id();
        let error = lock_workspace("set_ai_enabled", &workspace, &correlation)
            .expect_err("a poisoned lock must fail the command");

        // Scoped on this call's correlation id, for the same reason as the test above.
        let failure_lines = captured_lines_containing_all(&[
            "set_ai_enabled failed code=",
            &format!("correlation_id={correlation}"),
        ]);
        assert_eq!(
            failure_lines.len(),
            1,
            "one failure line per failed command, got {failure_lines:?}"
        );
        assert!(
            failure_lines[0].contains(&format!("correlation_id={}", error.correlation_id)),
            "the failure line must carry the stamped correlation id: {}",
            failure_lines[0]
        );
        assert!(failure_lines[0].contains("code=INTERNAL"));
    }

    /// §4.1/§4.2: both interchange commands emit one `studio:` line carrying the host
    /// correlation id, and refusals use the same shared failure shape as every other
    /// command. The refusal paths are reachable without a world: a malformed world id
    /// cannot be exported and a missing artifact directory cannot be imported.
    #[test]
    fn export_and_import_report_through_the_shared_studio_lines() {
        capture_logs();

        let data_dir = std::env::temp_dir().join(format!(
            "studio-export-logging-{}-{}",
            std::process::id(),
            next_correlation_id()
        ));
        std::fs::create_dir_all(&data_dir).expect("create a scratch data dir");

        let export_correlation = next_correlation_id();
        let export_error = call_export_world(
            &data_dir,
            &data_dir.join("Nowhere.wcexport"),
            "not-a-world-id",
            "0.1.0-test",
            &export_correlation,
        )
        .expect_err("a malformed world id must be refused");
        assert_eq!(export_error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(export_error.correlation_id, export_correlation);

        let export_lines = captured_lines_containing_all(&[
            "export_world failed code=",
            &format!("correlation_id={export_correlation}"),
        ]);
        assert_eq!(
            export_lines.len(),
            1,
            "one failure line per failed export, got {export_lines:?}"
        );

        let import_correlation = next_correlation_id();
        let import_error = call_import_world(
            &data_dir,
            &data_dir.join("missing.wcexport"),
            &import_correlation,
        )
        .expect_err("a missing artifact directory must be refused");
        assert_eq!(import_error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(import_error.correlation_id, import_correlation);
        assert_eq!(
            import_error
                .details
                .as_ref()
                .and_then(|details| details["reason"].as_str()),
            Some("not-a-directory"),
            "the §4.2 reason must survive the host unchanged"
        );

        let import_lines = captured_lines_containing_all(&[
            "import_world failed code=",
            &format!("correlation_id={import_correlation}"),
        ]);
        assert_eq!(
            import_lines.len(),
            1,
            "one failure line per failed import, got {import_lines:?}"
        );

        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// CAP-097: the ninth command keeps the two host-level guarantees every other
    /// command has — one `studio:` line carrying the host correlation id, and the
    /// API's stable reason code surviving the wire unchanged.
    ///
    /// Both refusals below are reachable without a world on disk, which is exactly
    /// why they are asserted here rather than in `app-api`'s own tests: this is the
    /// only place the *host* adapter is on the call path.
    #[test]
    fn export_fate_chart_refusals_keep_the_api_reason_and_one_studio_line() {
        capture_logs();

        let data_dir = std::env::temp_dir().join(format!(
            "studio-fate-export-logging-{}-{}",
            std::process::id(),
            next_correlation_id()
        ));
        std::fs::create_dir_all(&data_dir).expect("create a scratch data dir");

        // A world id that is not a world id: refused before anything is read.
        let malformed_correlation = next_correlation_id();
        let malformed = call_export_fate_chart(
            &data_dir,
            "not-a-world-id",
            "AEAAAAAAAAAAAAAAAAAAAAAAAH",
            &malformed_correlation,
        )
        .expect_err("a malformed world id must be refused");
        assert_eq!(malformed.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(malformed.correlation_id, malformed_correlation);
        assert_eq!(
            malformed
                .details
                .as_ref()
                .and_then(|details| details["reason"].as_str()),
            Some("world-not-found"),
            "the CAP-097 reason must survive the host unchanged"
        );

        let malformed_lines = captured_lines_containing_all(&[
            "export_fate_chart failed code=",
            &format!("correlation_id={malformed_correlation}"),
        ]);
        assert_eq!(
            malformed_lines.len(),
            1,
            "one failure line per failed fate export, got {malformed_lines:?}"
        );
        assert!(malformed_lines[0].contains("code=INVALID_ARGUMENT"));

        // A well-formed world id with no world behind it: still `world-not-found`,
        // and the failure must not materialise a world directory as a side effect.
        let absent_correlation = next_correlation_id();
        let absent = call_export_fate_chart(
            &data_dir,
            &world_hex(0x44),
            "AEAAAAAAAAAAAAAAAAAAAAAAAH",
            &absent_correlation,
        )
        .expect_err("an absent world must be refused");
        assert_eq!(
            absent
                .details
                .as_ref()
                .and_then(|details| details["reason"].as_str()),
            Some("world-not-found")
        );
        assert!(
            !data_dir.join("worlds").join(world_hex(0x44)).exists(),
            "refusing an absent world must not create its directory"
        );

        // A being id that is a path escape is refused with CAP-093's own word, so
        // the host cannot accidentally re-word the path-safety vocabulary.
        let escape_correlation = next_correlation_id();
        let escape = call_export_fate_chart(
            &data_dir,
            &world_hex(0x44),
            "../../../etc/passwd",
            &escape_correlation,
        )
        .expect_err("an escaping being id must be refused");
        assert_eq!(
            escape
                .details
                .as_ref()
                .and_then(|details| details["reason"].as_str()),
            Some("path-escape")
        );

        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// CAP-079: every card command is a thin adapter, and "thin" is checkable here
    /// because each of the three seams is textual: the command takes the app handle
    /// and the workspace lock, resolves the data dir through the one shared helper,
    /// and delegates to `app_api::export` without re-implementing anything.
    ///
    /// The three argument shapes the spec does not spell out are pinned deliberately.
    /// `import_character_card` takes `world_id` because a card is imported *into* a
    /// world and the API refuses to guess one; `export_world_card` takes an optional
    /// `summary` and no destination because the API always writes the world's own
    /// card directory, and letting the host aim that write would fork the artifact
    /// contract; `import_world_card` takes `world_id` plus a `source` *directory* —
    /// the same two arguments as `import_character_card`, because a world card is an
    /// artifact directory too, verified against the target world before anything is
    /// written. All three are recorded as deviations in the job's `verification.md`.
    #[test]
    fn the_card_commands_stay_thin_adapters_over_the_app_api() {
        let source: String = include_str!("lib.rs")
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();

        for (command, returns) in [
            ("create_character_card", "CharacterCardReport"),
            ("get_character_card", "CharacterCardView"),
            ("list_character_cards", "CharacterCardList"),
            ("export_character_card", "CharacterCardReport"),
            ("import_character_card", "CharacterCardReport"),
            ("export_world_card", "WorldCardReport"),
            ("import_world_card", "WorldCardReport"),
        ] {
            assert!(
                source.contains(&format!("fn{command}(")),
                "{command} must stay a command on this surface"
            );
            assert!(
                source.contains(&format!(
                    "fn{command}(app:tauri::AppHandle,workspace:tauri::State<'_,Mutex<Workspace>>,"
                )),
                "{command} must take the app handle and the workspace lock first"
            );
            assert!(
                source.contains(&format!("data_dir_for_command(\"{command}\"")),
                "{command} must resolve the data dir through the shared helper"
            );
            assert!(
                source.contains(&format!("lock_workspace(\"{command}\"")),
                "{command} must serialize on the workspace lock"
            );
            assert!(
                source.contains(&format!("app_api::export::{command}(")),
                "{command} must delegate to app_api rather than re-implement the artifact"
            );
            assert!(
                source.contains(&format!("Result<{returns},ApiError>")),
                "{command} must return {returns} inside the shared ApiError envelope"
            );
        }

        assert!(
            source
                .contains("world_id:String,source:String,)->Result<CharacterCardReport,ApiError>"),
            "import_character_card(world_id, source) is the registered shape"
        );
        assert!(
            source.contains(
                "world_id:String,summary:Option<String>,)->Result<WorldCardReport,ApiError>"
            ),
            "export_world_card(world_id, summary) is the registered shape"
        );
        assert!(
            source.contains("world_id:String,source:String,)->Result<WorldCardReport,ApiError>"),
            "import_world_card(world_id, source) is the registered shape"
        );
        assert!(
            source.contains("world_id:String,)->Result<CharacterCardList,ApiError>"),
            "list_character_cards(world_id) is the registered shape"
        );
    }

    /// CAP-079: a card command against a world that is not on disk must come back as a
    /// refused `ApiError` — never a panic and never an `unwrap` — and it must keep the
    /// two host-level guarantees the other commands have: the API's stable reason code
    /// survives unchanged, and exactly one `studio:` failure line carries the host's
    /// correlation id.
    ///
    /// No world can be seeded from this crate (the host has no `world-sim`
    /// dependency, by design), so `world-not-found` is the refusal every path here
    /// reaches; the digest and version refusals belong to `app-api`'s own tests.
    #[test]
    fn card_command_refusals_keep_the_api_reason_and_one_studio_line() {
        capture_logs();

        let data_dir = TempDataDir::new("host-cards");

        // A draft that would be accepted by a world that existed: nothing about the
        // refusal may come from the draft itself.
        let draft = CharacterCardDraft {
            name: "Host Adapter".to_string(),
            epithet: Some("the Untested".to_string()),
            description: "A draft the host passes through unchanged.".to_string(),
            tags: vec!["host".to_string()],
            being_id: None,
            created_by: app_api::export::CREATED_BY_MANUAL.to_string(),
        };

        let absent = world_hex(0x77);
        let absent_path = data_dir.path().join("worlds").join(&absent);

        // create
        let create_correlation = next_correlation_id();
        let create =
            call_create_character_card(data_dir.path(), &absent, &draft, &create_correlation)
                .expect_err("an absent world must refuse card creation");
        assert_refusal(&create, &create_correlation, "create_character_card");

        // get
        let get_correlation = next_correlation_id();
        let get = call_get_character_card(
            data_dir.path(),
            &absent,
            &"A".repeat(app_api::export::cards::CARD_ID_LEN),
            &get_correlation,
        )
        .expect_err("an absent world must refuse a card read");
        assert_refusal(&get, &get_correlation, "get_character_card");

        // export
        let export_correlation = next_correlation_id();
        let export = call_export_character_card(
            data_dir.path(),
            &absent,
            &"A".repeat(app_api::export::cards::CARD_ID_LEN),
            &data_dir.path().join("exported-card"),
            &export_correlation,
        )
        .expect_err("an absent world must refuse a card export");
        assert_refusal(&export, &export_correlation, "export_character_card");

        // import: the source directory is irrelevant once the target world is missing.
        let import_correlation = next_correlation_id();
        let import = call_import_character_card(
            data_dir.path(),
            &absent,
            &data_dir.path().join("missing-card"),
            &import_correlation,
        )
        .expect_err("an absent world must refuse a card import");
        assert_refusal(&import, &import_correlation, "import_character_card");

        // list: an absent world is still a refusal, not an empty card list — the
        // panel's "no cards yet" state must mean a real world with no artifacts.
        let list_correlation = next_correlation_id();
        let list = call_list_character_cards(data_dir.path(), &absent, &list_correlation)
            .expect_err("an absent world must refuse a card list");
        assert_refusal(&list, &list_correlation, "list_character_cards");

        // world card
        let world_card_correlation = next_correlation_id();
        let world_card = call_export_world_card(
            data_dir.path(),
            &absent,
            Some("a summary that cannot be reached"),
            &world_card_correlation,
        )
        .expect_err("an absent world must refuse a world card");
        assert_refusal(&world_card, &world_card_correlation, "export_world_card");

        // world-card import: the source directory is irrelevant once the target world is
        // missing, exactly like the character-card import above.
        let world_card_import_correlation = next_correlation_id();
        let world_card_import = call_import_world_card(
            data_dir.path(),
            &absent,
            &data_dir.path().join("missing-world-card"),
            &world_card_import_correlation,
        )
        .expect_err("an absent world must refuse a world-card import");
        assert_refusal(
            &world_card_import,
            &world_card_import_correlation,
            "import_world_card",
        );

        // A refusal is not allowed to materialise the world it could not find.
        assert!(
            !absent_path.exists(),
            "refusing an absent world must not create its directory"
        );
    }

    /// Asserts one card refusal: the shared envelope, the API's own reason code, and
    /// exactly one `studio:` failure line for `command`.
    fn assert_refusal(error: &ApiError, correlation_id: &str, command: &str) {
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(
            error.correlation_id, correlation_id,
            "the host must echo the correlation id it minted"
        );
        assert_eq!(
            error
                .details
                .as_ref()
                .and_then(|details| details["reason"].as_str()),
            Some("world-not-found"),
            "{command} must keep the API's reason code unchanged"
        );

        let lines = captured_lines_containing_all(&[
            &format!("{command} failed code="),
            &format!("correlation_id={correlation_id}"),
        ]);
        assert_eq!(
            lines.len(),
            1,
            "one failure line per failed {command}, got {lines:?}"
        );
        assert!(lines[0].contains("code=INVALID_ARGUMENT"));
    }

    /// CAP-114: the export command writes its package where the host derived it — inside the
    /// data directory, named from the host's correlation id — and logs one `studio:` line.
    /// No caller-supplied path exists in the signature, which is what keeps a webview from
    /// aiming the write.
    #[test]
    fn export_diagnostics_writes_a_package_into_the_data_directory() {
        capture_logs();
        // Holds the switch steady: the sibling test turns it off process-wide, and this test
        // asserts the package reports `enabled = true`.
        let _serial = diagnostics_switch_guard();
        let data_dir = crate::test_support::TempDataDir::new("diagnostics-export");
        let correlation_id = next_correlation_id();

        let report = call_export_diagnostics(data_dir.path(), &correlation_id)
            .expect("an enabled process exports a diagnostics package");

        let expected = data_dir
            .path()
            .join(format!("diagnostics-{correlation_id}.wcdiag"));
        assert_eq!(report.directory, expected.display().to_string());
        assert_eq!(report.correlation_id, correlation_id);
        assert_eq!(report.file_count, 2, "payload + manifest");
        assert!(report.enabled, "the package carries the switch state");
        assert!(expected.join("diagnostics.json").is_file());
        assert!(expected.join("manifest.json").is_file());

        let lines = captured_lines_containing_all(&[
            "export_diagnostics ok correlation_id=",
            &format!("correlation_id={correlation_id}"),
        ]);
        assert_eq!(lines.len(), 1, "one success line, got {lines:?}");
    }

    /// Serialises the diagnostics tests that care about the switch.
    ///
    /// `enabled()` reads a process-wide `AtomicBool` living in `app-api`, so a test that turns
    /// it off is visible to every other test thread running at the same moment. That is how
    /// this pair became an intermittent failure: one test asserted "an enabled process
    /// exports a package" while the other had the switch off.
    fn diagnostics_switch_guard() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Holds the switch off for as long as the guard lives, and restores whatever it was on
    /// drop. Restoring in `Drop` rather than at the end of the test body means a failed
    /// assertion cannot leave diagnostics disabled for the rest of the run.
    struct SwitchOff {
        _lock: std::sync::MutexGuard<'static, ()>,
        was_on: bool,
    }

    impl SwitchOff {
        fn turn_off() -> Self {
            let lock = diagnostics_switch_guard();
            let was_on = app_api::diagnostics::set_enabled(false);
            Self {
                _lock: lock,
                was_on,
            }
        }
    }

    impl Drop for SwitchOff {
        fn drop(&mut self) {
            app_api::diagnostics::set_enabled(self.was_on);
        }
    }

    /// The disabled switch is not a host-level failure: it is the API's own refusal, with the
    /// API's own reason code, travelling through the shared `studio:` failure line.
    #[test]
    fn export_diagnostics_reports_the_disabled_switch_unchanged() {
        capture_logs();
        let data_dir = crate::test_support::TempDataDir::new("diagnostics-disabled");
        let correlation_id = next_correlation_id();

        let off = SwitchOff::turn_off();
        assert!(off.was_on, "the switch is on before this test turns it off");
        let error = call_export_diagnostics(data_dir.path(), &correlation_id)
            .expect_err("a disabled switch refuses the export");

        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(error.correlation_id, correlation_id);
        assert_eq!(
            error
                .details
                .as_ref()
                .and_then(|details| details["reason"].as_str()),
            Some("diagnostics-disabled"),
            "the reason code must survive the host unchanged"
        );
        assert!(
            !data_dir
                .path()
                .join(format!("diagnostics-{correlation_id}.wcdiag"))
                .exists(),
            "a refused export must not leave a package behind"
        );

        let lines = captured_lines_containing_all(&[
            "export_diagnostics failed code=INVALID_ARGUMENT",
            &format!("correlation_id={correlation_id}"),
        ]);
        assert_eq!(lines.len(), 1, "one failure line, got {lines:?}");
    }

    /// The panel's read is a pure in-process snapshot: both counter blocks, a platform name
    /// and one success line, with no file touched.
    #[test]
    fn diagnostics_report_reads_the_panel_snapshot() {
        capture_logs();
        let correlation_id = next_correlation_id();

        let report = call_diagnostics_report(&correlation_id);

        assert_eq!(report.metrics.len(), 8, "the frozen §4.4 counter set");
        assert_eq!(report.operations.len(), 6, "the lifecycle counter set");
        assert!(!report.platform.is_empty());
        assert_eq!(report.schema_version, 1);

        let lines = captured_lines_containing_all(&[
            "diagnostics_report ok correlation_id=",
            &format!("correlation_id={correlation_id}"),
        ]);
        assert_eq!(lines.len(), 1, "one success line, got {lines:?}");
    }

    /// The two diagnostics commands stay adapters: the host derives the destination from the
    /// data directory and the correlation id, and every rule (format, redaction, refusal)
    /// lives in `app_api`. A path argument here would be a second, drifting write surface.
    #[test]
    fn the_diagnostics_commands_stay_thin_adapters_over_the_app_api() {
        // The assertions below must read the production half only. `include_str!` also
        // carries this test's own source, so a negative needle such as "no world id
        // argument" would otherwise match the literal inside this very function.
        let text = include_str!("lib.rs");
        let production = text
            .split("#[cfg(test)]\nmod tests {")
            .next()
            .unwrap_or(text);
        let source: String = production
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();

        for (command, adapter) in [
            ("export_diagnostics", "fncall_export_diagnostics("),
            ("diagnostics_report", "fncall_diagnostics_report("),
        ] {
            assert!(
                source.contains(&format!(
                    "#[tauri::command(rename_all=\"snake_case\")]fn{command}("
                )),
                "{command} must stay a snake_case Tauri command"
            );
            assert!(
                source.contains(adapter),
                "{command} must keep a thin adapter"
            );
        }

        // The export adapter takes the data directory and the correlation id, nothing else:
        // no `destination: String` argument exists on this command.
        assert!(source.contains(
            "fncall_export_diagnostics(data_dir:&Path,correlation_id:&str,)->Result<DiagnosticsExportReport,ApiError>"
        ));
        assert!(
            !source.contains("fnexport_diagnostics(app:tauri::AppHandle,world_id"),
            "the diagnostics export takes no caller-supplied world id"
        );
        assert!(
            source
                .contains("app_api::diagnostics::export_diagnostics(&destination,correlation_id)"),
            "the package rules must stay in app_api"
        );
        assert!(
            source.contains("app_api::diagnostics::build_report()"),
            "the panel read must stay in app_api"
        );
    }

    /// JOB-0105 的八条内容包命令同样只是适配器：路径安全、摘要校验、dataset_version
    /// 兼容判断都在 app_api::content 里，宿主只解析数据目录与关联 id。建世界那一条还
    /// 必须经过工作区，否则造出来的世界不会是当前会话。JOB-0113 的读写文档两条同理：
    /// 校验顺序与换目录落盘都在 app_api，宿主多写一行校验就会变成第二份定义。
    #[test]
    fn the_content_pack_commands_stay_thin_adapters_over_the_app_api() {
        let text = include_str!("lib.rs");
        let production = text
            .split("#[cfg(test)]\nmod tests {")
            .next()
            .unwrap_or(text);
        let source: String = production
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();

        for command in [
            "list_content_packs",
            "read_content_pack",
            "create_content_pack",
            "delete_content_pack",
            "import_content_pack",
            "export_content_pack",
            "verify_content_pack",
            "create_world",
            "read_content_pack_file",
            "write_content_pack_file",
        ] {
            assert!(
                source.contains(&format!(
                    "#[tauri::command(rename_all=\"snake_case\")]fn{command}("
                )),
                "{command} 必须是 snake_case 的 Tauri 命令"
            );
            assert!(
                source.contains(&format!("fncall_{command}(")),
                "{command} 必须保留一层薄适配函数"
            );
        }

        assert!(source.contains("app_api::content::list_packs(data_dir,correlation_id)"));
        assert!(source.contains("app_api::content::read_pack(data_dir,pack_id,correlation_id)"));
        assert!(source.contains("app_api::content::create_pack(data_dir,&request,correlation_id)"));
        assert!(source.contains("app_api::content::delete_pack(data_dir,pack_id,correlation_id)"));
        assert!(
            source
                .contains("app_api::content::import_pack(data_dir,source,pack_id,correlation_id)")
        );
        assert!(source.contains(
            "app_api::content::export_pack(data_dir,pack_id,destination,correlation_id)"
        ));
        assert!(source.contains("app_api::content::verify_pack(data_dir,pack_id,correlation_id)"));
        assert!(
            source.contains(
                "workspace.create_world(data_dir,archetype,seed,name,content_pack,ruleset,correlation_id,)"
            ),
            "建世界必须经过工作区，否则不会成为当前会话"
        );
        assert!(
            source
                .contains("app_api::content::read_pack_file(data_dir,pack_id,path,correlation_id)")
        );
        assert!(source.contains(
            "app_api::content::write_pack_file(data_dir,pack_id,path,content,expected_sha256,correlation_id,)"
        ));
    }
}
