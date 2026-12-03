//! # studio-host
//!
//! WorldCreation Studio 桌面应用的组合根（composition root）。
//!
//! Scope (see `docs/01-architecture.md` and `docs/02-directory-rules.md`): the
//! host composes the Tauri builder, declares the capability/permission surface,
//! resolves ambient inputs (data dir, app version, correlation id) and adapts
//! 错误适配。它不得包含领域规则：每一次业务调用都经由
//! `app_api`, and errors keep their stable wire shape (`ApiError`/`ErrorCode`)
//! 在 IPC 边界上保持不变。
//!
//! 注册了四十四条命令：[`get_app_info`]、[`list_worlds`]、
//! [`projection_query`], [`world_layer_view`], [`world_state_view`],
//! [`entity_history`],
//! [`narrative_query`],
//! [`universe_map`], [`ai_status`], [`set_ai_enabled`], [`export_world`],
//! [`import_world`], [`export_fate_chart`],
//! 七条 CAP-079 卡片命令 [`create_character_card`]、
//! [`get_character_card`], [`list_character_cards`], [`export_character_card`],
//! [`import_character_card`], [`export_world_card`] and [`import_world_card`],
//! 两条 CAP-114
//! 诊断命令 [`export_diagnostics`] 与 [`diagnostics_report`]，还有
//! 三条 JOB-0055 模型下载命令、三条 JOB-0039 审批
//! 命令 [`approval_submit`]、[`approval_list`] 与 [`approval_decide`]，以及
//! JOB-0063 成长日志命令 [`growth_export`]、两条 CAP-096 媒体
//! 命令 [`media_status`] 与 [`media_generate`]，以及唯一一条会
//! *writes* a world instead of reading it: [`advance_world`], which runs ticks on
//! 在已打开的会话上跑 tick、并报告新 tick 的命令。
//!
//! 另有 JOB-0105「自定义内核二期」的八条命令：[`list_content_packs`]、
//! [`read_content_pack`]、[`create_content_pack`]、[`delete_content_pack`]、
//! [`import_content_pack`]、[`export_content_pack`]、[`verify_content_pack`] 与
//! [`create_world`]（用点名的内容包造一个世界，并把它切成当前会话）。内容包格式、
//! 只认 STORED 的归档读出、content_hash 校验与 dataset_version 兼容判断都在
//! `app_api::content` 里；本 crate 只负责解析数据目录与写日志。
//! 世界类命令是真实磁盘上各个世界的只读投影，而读取它们的代码
//! ——即存档索引目录与那
//! single open world session — lives in `app_api` (`app_api::catalog`,
//! `app_api::workspace`), because `app_api` is this product's composition root.
//! 本 crate 只保留命令管道：任何世界类型或存档记录都绝不
//! 跨越 IPC 边界——只有 §5.3 的 DTO 会跨过去。
//!
//! 冒烟测试使用的启动契约：窗口一旦显示出来，
//! 进程就打印单独一行，包含字面量 `studio: ready` 加上
//! startup correlation id, both to stdout (flushed immediately) and to the log
//! 日志文件。如果窗口始终不可用，进程会以非零码退出，并给出
//! 清晰的 `studio: fatal:` 消息，而不是静默挂起。

#[cfg(test)]
mod test_support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app_api::command::{PlayerCommandRequest, PlayerCommandResult};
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
use app_api::sky::SkyViewDto;
use app_api::universe::{UniverseMapPage, UniverseMapRequest};
use app_api::{
    AdvanceReport, AiStatusDto, ApiError, AppInfoDto, AppInfoRequest, ApprovalBatch,
    ApprovalDecideRequest, ApprovalDecisionDto, ApprovalSubmitRequest, ExportReport,
    FateExportReport, ImportReport, LayerViewRequest, NarrativeBatch, NarrativeRequest,
    SaveIndexCatalog, StateView, StateViewRequest, Workspace, WorldLayerViewDto, WorldStateViewDto,
};
use tauri::Manager;
use tauri_plugin_updater::UpdaterExt;

/// `tauri.conf.json` 中声明的唯一窗口的标签。
pub const MAIN_WINDOW_LABEL: &str = "main";

/// 操作系统应用日志目录内的日志文件名。显式指定，好让 CI 找得到它。
pub const LOG_FILE_NAME: &str = "studio.log";

/// 调用方没给路径时，下载的模型获得的文件名。
///
/// 刻意用固定名字：若按每次下载起名，十次下载就会留下十个 500 MB 的文件，
/// 而没有任何信息说明 sidecar 该用哪一个。
pub const DEFAULT_MODEL_FILE_NAME: &str = "model.gguf";

/// 显式指定数据目录的环境变量。
///
/// 思路同 `WORLDCREATION_DIAGNOSTICS`：一个只从
/// 进程环境读取、别处一概不读的运维应急开关。相对值按
/// 可执行文件所在目录解释，这正是启动脚本说「我所在的
/// 那个文件夹」时的意思。
pub const DATA_DIR_ENV: &str = "WORLDCREATION_DATA_DIR";

/// 标记文件：只要它出现在可执行文件旁，就切换到便携模式。
///
/// 用一个标记，而不是「哪个目录碰巧可写」：静默
/// 回退到每用户位置，当安装目录只读时
/// 正是便携包最后会存下两份同一个世界的方式，各自
/// 缺了对方做过的事。
pub const PORTABLE_MARKER: &str = "portable.marker";

/// 便携模式下使用的数据目录，位于可执行文件旁。
pub const PORTABLE_DATA_DIR: &str = "data";

/// 解析出的数据目录来自哪里。
///
/// 每次解析都记日志，好让 support 日志能回答「我的世界的哪一份副本
/// 是这个进程在用」，无需靠猜。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataDirSource {
    /// `WORLDCREATION_DATA_DIR` 被设成了非空白值。
    Environment,
    /// 可执行文件旁存在 `portable.marker`。
    Portable,
    /// Tauri 的每用户应用数据目录。
    Default,
}

impl DataDirSource {
    /// 日志用的稳定标记；改动它会让打包脚本里的 grep 失效。
    pub fn as_str(self) -> &'static str {
        match self {
            DataDirSource::Environment => "environment",
            DataDirSource::Portable => "portable",
            DataDirSource::Default => "default",
        }
    }
}

/// 冒烟检测脚本能够区分的退出路径。
///
/// Keep in sync with `README.md` and with `docs`/smoke expectations.
pub const EXIT_WINDOW_FAILURE: i32 = 10;

/// 退出码：窗口在启动预算内始终没有变成可用。
pub const EXIT_WINDOW_TIMEOUT: i32 = 11;

/// 主窗口取得并显示之后置位。
static WINDOW_READY: AtomicBool = AtomicBool::new(false);

/// correlation id 中每进程单调递增的那一部分。
static CORRELATION_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A host-level failure that is not an `ApiError` (there is no DTO/wire meaning
/// for "the desktop runtime is broken"). `ApiError` stays reserved for what the
/// 应用 API 所定义的东西。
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

/// 仅调试构建：读取测试脚本指定的 CDP 端口。
#[cfg(all(windows, debug_assertions))]
fn debug_cdp_port() -> Option<String> {
    let port = std::env::var("WORLDCREATION_CDP_PORT").ok()?;
    if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
        log::warn!("ignoring WORLDCREATION_CDP_PORT={port:?}: expected a decimal port");
        return None;
    }
    Some(port)
}

/// 从 `tauri.conf.json` 的窗口配置创建主窗口。
///
/// 窗口在配置里设为 `create: false`，由这里显式创建，原因是 WebView2 的
/// `AdditionalBrowserArguments` 只能通过构建器以代码传入；环境变量方式在
/// 提权进程（GitHub Actions runner 就是）会被 WebView2 直接忽略。调试构建
/// 带 `WORLDCREATION_CDP_PORT` 时同时换一个独立的 WebView2 数据目录：
/// 浏览器参数不同的 WebView 不能复用同一个用户数据目录。
fn create_main_window(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let window_config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN_WINDOW_LABEL)
        .cloned()
        .ok_or_else(|| {
            HostError::new(format!(
                "tauri.conf.json has no main window with label {MAIN_WINDOW_LABEL:?}"
            ))
        })?;
    let builder = tauri::WebviewWindowBuilder::from_config(app.handle(), &window_config)?;

    #[cfg(all(windows, debug_assertions))]
    let builder = if let Some(port) = debug_cdp_port() {
        let data_dir = std::env::var_os("WORLDCREATION_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("webview2-cdp");
        log::info!(
            "webview2 devtools enabled port={port} data_dir={}",
            data_dir.display()
        );
        builder.data_directory(data_dir).additional_browser_args(&format!(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
             --autoplay-policy=no-user-gesture-required \
             --remote-debugging-port={port}"
        ))
    } else {
        builder
    };

    builder.build()?;
    Ok(())
}

/// 构建并运行桌面应用。事件循环退出时返回。
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    install_panic_hook();
    spawn_startup_watchdog();

    // `WORLDCREATION_DIAGNOSTICS=0` (or `off`/`false`/`no`) turns counting off before the
    // 在第一条命令运行之前。它只在这里读一次，所以用户可以复现一次 support 请求
    // 只要带着该变量启动应用——也因此，从这个
    // 进程导出的包会如实说 `"enabled": false`，而不是声称动过它从未动过的计数器。
    if let Some(value) = app_api::diagnostics::switch::apply_environment_override() {
        log::info!(
            "diagnostics enabled={} correlation_id=startup source={}",
            value,
            app_api::diagnostics::ENV_VARIABLE
        );
    }

    let builder = tauri::Builder::default()
        .plugin(log_plugin())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        // 每个应用一个 workspace：它拥有唯一那个已打开的世界会话。
        .manage(Mutex::new(Workspace::new()))
        // One transfer per process (JOB-0055). A shared slot, not a per-call value: the
        // 工作线程的生命比启动它的命令更长，所以它推送的进度必须
        // 落在下一次轮询能读到的地方。
        .manage(std::sync::Arc::new(app_api::model::DownloadSlot::new()))
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            update_check,
            update_install,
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
            player_command,
            world_state_view,
            sky_view,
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
        .setup(|app| {
            create_main_window(app)?;
            startup_probe(app)
        });

    let context = tauri::generate_context!();

    if let Err(err) = builder.run(context) {
        // 在 Windows 上，这里运行时失败的极大概率原因是
        // WebView2 运行时缺失或损坏：把这一点说出来，而不是留下一个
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

/// 把启动阶段的 panic 变成显式、可 grep 的失败。
///
/// Windows 上实测：找不到 WebView2 运行时时，Tauri 会在
/// from inside `Builder::run` ("Failed to setup app: runtime error: Could not
/// find the webview runtime"). Without this hook the process dies with the
/// 通用的 panic 退出码 101，stdout 什么都不打，而且——在 release
/// build, which is a windowed-subsystem binary — shows the user *nothing at all*.
/// 等 `studio: ready` 的冒烟脚本会一直等下去。这个钩子保留
/// the default message (so `RUST_BACKTRACE=1` still works), adds an actionable
/// 在 stderr 和日志文件里的一行 `studio: fatal:`，并以稳定的
/// 非零码退出，而不是挂起或消失。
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
        // stdout 是冒烟脚本盯着的地方；LogDir 是 support 需要的。
        .targets([
            tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
            tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                file_name: Some(LOG_FILE_NAME.to_string()),
            }),
        ])
        .build()
}

// ---------------------------------------------------------------------------
// 启动探测：先显示窗口，再宣告就绪。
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
            // 诊断不得妨碍窗口起来；
            // 命令会用稳定的错误码把同一个失败暴露出来，等
            // UI 真正调用它的时候。
            log::warn!("startup: {err}");
            "<unresolved>".to_string()
        }
    };

    announce_ready(app.handle(), &correlation_id, &data_dir);

    Ok(())
}

/// 把确定性的就绪行同时写到 stdout 与日志文件。
///
/// stdout 是同步写入、并在日志记录之前刷盘的，所以冒烟
/// 脚本永远不依赖日志后端的缓冲。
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
    // tauri-plugin-log 按目标缓冲；先刷盘，好让冒烟
    // 测试里的文件读取方立刻看到这一行。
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

/// 每次宿主边界调用都生成新的 correlation id。
///
/// 这里墙钟加原子计数器就够了：这是宿主层，它的职责
/// 是给每个请求一个唯一、可 grep 的句柄。领域代码不得把
/// 墙钟用于任何可观测的东西，这就是为什么它在这里生成，
/// passed *into* `app_api` as a plain string.
fn next_correlation_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = CORRELATION_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("studio-{millis:x}-{seq:x}")
}

/// 在不碰 Tauri 的前提下决定数据目录。
///
/// 标记是传进来的而不是探测出来的，这样优先级就是一个纯
/// 函数：值得测的是各覆盖项的先后顺序，而一个
/// 不得不在运行中的可执行文件旁建文件的测试，测的其实是
/// 文件系统。
///
/// `None` 表示「没有任何覆盖生效」，这不是错误：此时调用方
/// 会向 Tauri 要每用户目录。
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

/// 运行中可执行文件所在的目录，前提是操作系统告诉我们。
fn exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}

// 解析数据目录：先看环境变量覆盖，再看便携标记，最后是
// Tauri 的每用户应用数据目录。在 API 层看到它之前先创建。
//
// 刻意只留一个汇聚点。每条涉及世界的命令都走
// 这里，所以便携模式是进程的属性，而不是每条命令各自的属性。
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

/// `model_download` 接收的请求：面板发来的、已冻结的 snake_case 键。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ModelDownloadRequest {
    /// The `http(s)` url of the file.
    url: String,
    /// 期望长度写成十进制字符串：4 GB 的模型经不起一次浮点往返。
    expected_size_bytes: String,
    /// 期望的小写十六进制 sha256。
    expected_sha256: String,
    /// 校验通过的文件最终必须落在哪里。省略表示「默认模型路径」。
    #[serde(default)]
    target_path: Option<String>,
}

/// 开始一次传输。返回第一个快照；传输本身跑在自己的线程上。
///
/// 已有传输在跑时的第二次调用在这里就被拒，用的是面板自己的语汇，而不是
/// 在面板里拒：两个并发的 500 MB 传输写同一块盘，不是 UI 该去设计的状态。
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
        // 没给路径：把模型以稳定的名字放进应用数据目录。sidecar
        // does not discover this file on its own (`SidecarConfig::discover` still only honours
        // `WORLDCREATION_MODEL_GGUF`), so this default is a landing place a user can then point the
        // 可指向的落点——但不是应用一定会找到它的承诺。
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
            // 面板已经渲染 `wire_code`，所以这次拒绝复用后端自己的错误码
            // 语汇，而不是为「忙」另造一套。
            let message = "a transfer is already running in this process";
            log::warn!(
                "model_download refused correlation_id={correlation_id} reason=already-running"
            );
            Err(ApiError::internal(message, &correlation_id))
        }
    }
}

/// 读取当前快照。永不等待传输。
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

/// 解析十进制字节数，凡不是这种形式的都拒掉。
///
/// 面板发的是字符串，因为 4 GB 的模型超出 JavaScript 的精确整数范围；
/// 在这里解析而不是直接收 `u64`，把那个选择留在线上，而内核照样拿到一个
/// 整数。解析不了的值是调用方的 bug，不是世界的问题，所以它是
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
// 唯一的那条命令。
// ---------------------------------------------------------------------------

/// 带版本信息的 `get_app_info` 命令。
///
/// `request` 之所以可选，只是为了让不带参数调用的旧版外壳
/// still works; an *unknown* `view_mode` is always delegated to `app_api`, which
/// 用 `INVALID_ARGUMENT` 拒掉它。这个适配器绝不能重映射或吞掉
/// 那个错误——它是契约的一部分。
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

/// 包在 `app_api::get_app_info` 外面的宿主侧适配器。
///
/// 从命令里拆出来，好让这种透传行为可以单元测试，
/// 无需运行中的 Tauri 应用：命令只负责解析环境输入。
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

    // 错误原样透传：同一个 ApiError，同一个 ErrorCode 线上值。
    result
}

// ---------------------------------------------------------------------------
// 更新命令（自动更新链路）。
//
// 更新源由宿主环境变量决定，不编译进二进制：同一个二进制可以在测试时指向
// 本地夹具源，在发布时指向真实 HTTPS 更新源。空值是显式的「未配置」状态，
// 绝不静默回退到某个开发机的 localhost。签名公钥编译进 `tauri.conf.json`；
// 私钥永远不进入仓库。
// ---------------------------------------------------------------------------

const UPDATE_ENDPOINT_ENV: &str = "WORLDCREATION_UPDATE_ENDPOINT";

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCheckDto {
    state: String,
    current_version: String,
    version: Option<String>,
    notes: Option<String>,
    published_at: Option<String>,
    endpoint: Option<String>,
}

fn update_endpoint() -> Option<String> {
    std::env::var(UPDATE_ENDPOINT_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn update_endpoint_url(endpoint: &str) -> Result<tauri::Url, String> {
    endpoint
        .parse::<tauri::Url>()
        .map_err(|error| format!("update endpoint is not a valid URL: {error}"))
}

fn build_updater(
    app: &tauri::AppHandle,
    endpoint: &str,
) -> Result<tauri_plugin_updater::Updater, String> {
    let url = update_endpoint_url(endpoint)?;
    app.updater_builder()
        .endpoints(vec![url])
        .map_err(|error| format!("update endpoint rejected: {error}"))?
        .build()
        .map_err(|error| format!("updater could not be built: {error}"))
}

fn current_update_dto(
    state: &str,
    current_version: String,
    endpoint: Option<String>,
) -> UpdateCheckDto {
    UpdateCheckDto {
        state: state.to_string(),
        current_version,
        version: None,
        notes: None,
        published_at: None,
        endpoint,
    }
}

/// 检查更新源；没有配置源时返回显式的 `unconfigured`，而不是报一个像崩溃的错。
#[tauri::command]
async fn update_check(app: tauri::AppHandle) -> Result<UpdateCheckDto, ApiError> {
    let correlation_id = next_correlation_id();
    let current_version = app.package_info().version.to_string();
    let endpoint = update_endpoint();
    let Some(endpoint) = endpoint else {
        log::info!(
            "update_check unconfigured correlation_id={} env={}",
            correlation_id,
            UPDATE_ENDPOINT_ENV
        );
        return Ok(current_update_dto("unconfigured", current_version, None));
    };

    let updater = build_updater(&app, &endpoint)
        .map_err(|message| ApiError::internal(message, &correlation_id))?;
    let update = updater
        .check()
        .await
        .map_err(|error| ApiError::internal(format!("update check failed: {error}"), &correlation_id))?;

    match update {
        Some(update) => {
            log::info!(
                "update_check available correlation_id={} current={} version={}",
                correlation_id,
                update.current_version,
                update.version
            );
            Ok(UpdateCheckDto {
                state: "available".to_string(),
                current_version,
                version: Some(update.version.clone()),
                notes: update.body.clone(),
                published_at: update.date.map(|date| date.to_string()),
                endpoint: Some(endpoint),
            })
        }
        None => {
            log::info!(
                "update_check current correlation_id={} version={}",
                correlation_id,
                current_version
            );
            Ok(current_update_dto(
                "current",
                current_version,
                Some(endpoint),
            ))
        }
    }
}

/// 下载并安装更新。
///
/// Windows 上插件会用 `msiexec /i` 启动 MSI 并退出当前进程；因此成功路径通常
/// 不会回到前端。返回 `installing` 只是给“安装器已经启动、进程即将退出”一个
/// 可测试的落点。
#[tauri::command]
async fn update_install(app: tauri::AppHandle) -> Result<UpdateCheckDto, ApiError> {
    let correlation_id = next_correlation_id();
    let current_version = app.package_info().version.to_string();
    let Some(endpoint) = update_endpoint() else {
        return Err(ApiError::invalid_argument(
            format!("update endpoint is not configured; set {UPDATE_ENDPOINT_ENV}"),
            &correlation_id,
        ));
    };

    let updater = build_updater(&app, &endpoint)
        .map_err(|message| ApiError::internal(message, &correlation_id))?;
    let update = updater
        .check()
        .await
        .map_err(|error| ApiError::internal(format!("update check failed: {error}"), &correlation_id))?;
    let Some(update) = update else {
        return Ok(current_update_dto(
            "current",
            current_version,
            Some(endpoint),
        ));
    };

    log::info!(
        "update_install downloading correlation_id={} version={}",
        correlation_id,
        update.version
    );
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|error| {
            ApiError::internal(format!("update install failed: {error}"), &correlation_id)
        })?;

    Ok(UpdateCheckDto {
        state: "installing".to_string(),
        current_version,
        version: Some(update.version),
        notes: update.body,
        published_at: update.date.map(|date| date.to_string()),
        endpoint: Some(endpoint),
    })
}

// ---------------------------------------------------------------------------
// World commands: the catalog and the projection (§5.3).
//
// 两者都沿用 `get_app_info` 的形态：命令解析环境输入
// (correlation id, data dir) and the adapter does the work and emits exactly one
// 带 correlation id 与结果的那一行 `studio:` 日志。
// ---------------------------------------------------------------------------

/// 列出本配置的数据目录里存放的各个世界。
///
/// A world that cannot be read is an error, never a gap in the list (§5.3 rule
/// 11: a world missing from the list is a bug the user cannot report).
#[tauri::command]
fn list_worlds(app: tauri::AppHandle) -> Result<Vec<WorldSummary>, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("list_worlds", &app, &correlation_id)?;

    call_list_worlds(Path::new(&data_dir), &correlation_id)
}

/// 按已冻结的 §5.3 契约投影某个世界的某一页。
///
/// # 为什么请求接受两种形态
///
/// §5.3 规则 1 把请求固定成裸对象
/// `{ world_id, view, cursor, limit }`, and that is exactly what the webview sends
/// (`apps/studio/src/projection/client.ts`: `invoke('projection_query', request)`).
/// 然而 Tauri 会按每个声明参数各自的键，从
/// invoke 参数里反序列化，所以只声明 `request: ProjectionRequest` 一个参数，就会要求
/// the nested envelope `{ request: {...} }` — the style `get_app_info` uses.
///
/// 同时声明嵌套的 `request` 与平铺的 §5.3 字段，能让命令
/// 不关心调用方选了哪种形态，于是冻结契约里的字面
/// 请求能工作，宿主较早的封套约定也能工作。若调用方
/// 两者都不传，就会落到空请求上，API 会拒掉它，报的错码是
/// `INVALID_ARGUMENT` (missing `world_id`), never with a silent default.
///
/// `rename_all = "snake_case"` is load-bearing: Tauri renames declared parameters to
/// camelCase on the JS side by default (`world_id` would be called `worldId`), but
/// §5.3 用 snake_case 命名请求字段，而 webview 发的正是这个。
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
            // 锁住 workspace 时发生 panic，意味着那个已打开会话的状态
            // 未知；把它报出来，胜过假装世界一切正常。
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

/// 把两种被接受的 invoke 形态收敛成一个 §5.3 请求。
///
/// 两者都在时以嵌套形态为准：它才是显式的那一个，而一个
/// 发了它的调用方，也顺带发了平铺字段，纯粹因为命令声明了它们。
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

/// 为某条命令解析数据目录，并在
/// 宿主连目录都报不出来时，记下该命令那唯一一行失败日志。
fn data_dir_for_command(
    command: &str,
    app: &tauri::AppHandle,
    correlation_id: &str,
) -> Result<String, ApiError> {
    resolve_data_dir(app, correlation_id).inspect_err(|error| log_failure(command, error))
}

/// 包住存档索引与 `app_api::list_worlds` 的宿主侧适配器。
///
/// `app_api::list_worlds` 校验每条记录并对结果排序；它不
/// 知道宿主的 correlation id，所以宿主会把自己的那个盖到任何返回的错误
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

/// 包住已打开会话与 §5.3 投影的宿主侧适配器。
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

    // 只有 §5.3 封套离开宿主：会话及其存档记录都留在这里。
    result.map(|answer| answer.page)
}

// ---------------------------------------------------------------------------
// Layer read models (JOB-0059 / JOB-0061): the five fact layers on the IPC surface.
// ---------------------------------------------------------------------------

/// Reads one of the five layer read models — politics, military, exploration, stage or
/// 产业——从投影所用的那个世界会话里取。
///
/// # 为什么是一条命令而不是五条
///
/// 五层是同一份事件日志上的五次折叠，从同一个已打开的
/// session (`app_api::views`). Five commands would be five copies of this plumbing and five
/// 让错误形态漂移的所在；层名是数据，所以它作为一个
/// 参数传递。回答是一个封套，其 [`WorldLayerViewDto::layer`] 指明
/// 它携带的是哪一次折叠，完全像 `ProjectionPage::view` 对 §5.3 各页那样。
///
/// # 为什么参数是平铺且可选的
///
/// 理由与 [`projection_query`] 相同：Tauri 会把每个声明参数
/// from its own key in the invoke arguments, so `{ world_id, layer }` from the webview only
/// 只有当两者都平铺声明、而不是嵌套在 `request` 封套下时才成立。缺失的
/// `layer` 不会被填默认值——它猜不出来——而是以空名字到达 `app_api`，
/// which is rejected with `INVALID_ARGUMENT` and `details.reason = "unknown-layer"`.
///
/// `rename_all = "snake_case"` is load-bearing for the same reason as in
/// [`projection_query`]：webview 发送的是 `world_id`，少了这个属性，Tauri 2 就会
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

/// 读一屏天空（R37）：公历时刻、节气、月相与各城日照。
///
/// 与 [`world_state_view`] 并列：同一个会话、同一条 `world_id` 约定、同一套错误码，
/// 读的却是同一份状态的现实投影，而不是那五层之一。参数保持可空、缺失的 `world_id`
/// 变成空串交给 `app_api` 按名字拒掉，理由与 [`world_state_view`] 相同。
#[tauri::command(rename_all = "snake_case")]
fn sky_view(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: Option<String>,
) -> Result<SkyViewDto, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("sky_view", &app, &correlation_id)?;
    let world_id = world_id.unwrap_or_default();

    let mut workspace = lock_workspace("sky_view", &workspace, &correlation_id)?;
    let result = workspace.sky_view(Path::new(&data_dir), &world_id, &correlation_id);

    match &result {
        Ok(answer) => log::info!(
            "sky_view ok correlation_id={} world_id={} tick={} civil_time={} term={} moon={} \
             cities={} session={}",
            correlation_id,
            answer.view.world_id,
            answer.view.tick,
            answer.view.civil_time,
            answer.view.solar_term.name,
            // 没有月亮的世界（R38）日志里写 `-`，不编一个月相。
            answer
                .view
                .moon
                .as_ref()
                .map_or("-", |moon| moon.name.as_str()),
            answer.view.cities.len(),
            answer.session.as_str()
        ),
        Err(error) => log_failure("sky_view", error),
    }

    // 只有封套离开宿主：会话及其存档记录都留在这里。
    result.map(|answer| answer.view)
}

/// 层请求，由命令的两个可选参数整形而成。///
/// 与 `projection_query` 不同，这里没有第二种 invoke 形态要合并：这条命令没有
/// 定义嵌套封套的冻结契约，所以平铺字段就是全部表面。这些
/// 省略不会被填默认值——缺失的 `world_id` 或 `layer` 变成空串，
/// 由 `app_api` 按名字拒掉。
fn layer_view_request(world_id: Option<String>, layer: Option<String>) -> LayerViewRequest {
    LayerViewRequest {
        world_id: world_id.unwrap_or_default(),
        layer: layer.unwrap_or_default(),
    }
}

/// 包住已打开会话与某一层读模型的宿主侧适配器。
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

    // 只有封套离开宿主：会话及其存档记录都留在这里。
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

/// 把某个世界的散文侧信道导出成成长日志与名字索引。
///
/// The archive is what `services/training` reads: one JSON record per line, each carrying the
/// 把存下的散文当作 assistant 轮。JOB-0009 产出了散文，但没有东西能把它变成
/// 训练数据，直到这条命令出现，这也是 CAP-080 那一行一直停在部分完成的原因。
///
/// The command writes two files under `<data_dir>/worlds/<world_id>/growth/` and changes no
/// world: no tick, no save, no model call. `world_id` may be omitted, meaning the world on
/// 屏幕上的世界，与其它每一条读命令一样。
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

/// 包住一次成长导出的宿主侧适配器。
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

    // 只有报告离开宿主：会话及其存档记录都留在这里。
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

/// 把已打开的世界推进 `ticks` 个 tick，并报告它现在的状态。
///
/// 其它每条世界命令都只读。这一条在 workspace 持有的会话上跑 tick，
/// 然后存一次档；这也是唯一一条会话会被可变借用的命令，借用发生在
/// `app_api`.
///
/// 等待被双重限定：`app_api::advance` 在自己的截止时间就停掉 tick 循环
/// (20 s) well inside `REPLY_TIMEOUT` (30 s), so a slow world answers with the ticks it actually
/// 把实际跑过的 tick 交出去，而不是让 UI 干等一条超时之后才发现世界
/// 其实已经推进的命令。
///
/// `world_id` 可以省略，表示屏幕上正在显示的世界，与其他每个命令一致。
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

/// 向当前世界提交一条玩家命令（R31）。
///
/// 命令只排队：它把输入交给世界线程里那个会话，世界要等下一次 `advance_world`
/// 才改变。被拒绝的命令带稳定拒绝码，不写状态；本命令也从不保存。
#[tauri::command(rename_all = "snake_case")]
fn player_command(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: Option<String>,
    request: PlayerCommandRequest,
) -> Result<PlayerCommandResult, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("player_command", &app, &correlation_id)?;
    let mut workspace = lock_workspace("player_command", &workspace, &correlation_id)?;
    let result = workspace.submit_player_command(
        Path::new(&data_dir),
        world_id.as_deref(),
        request,
        &correlation_id,
    );
    match &result {
        Ok(answer) => log::info!(
            "player_command ok correlation_id={} command_id={} kind={} code={} accepted={} tick={} session={}",
            correlation_id,
            answer.result.command_id,
            answer.result.kind,
            answer.result.code,
            answer.result.accepted,
            answer.result.tick,
            answer.session.as_str()
        ),
        Err(error) => log_failure("player_command", error),
    }
    result.map(|answer| answer.result)
}

/// 包住一次 advance 的宿主侧适配器。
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

    // 只有报告离开宿主：会话及其存档记录留在这里。
    result.map(|answer| answer.report)
}

// ---------------------------------------------------------------------------
// Narrative (§9.6 / JOB-0025): the read side of the prose side channel.
// ---------------------------------------------------------------------------

/// §9.6 的 narrative 批次，即 webview 调用它的形式。
///
/// 这是旁路通道的读取半边，`app_api::workspace` 的 narrative
/// 写入方填充它：JOB-0009 让散文落进 `narrative.sqlite`，而直到这个
/// 命令出现，才有东西能把它读回来。该命令刻意是一个薄
/// 壳——JOB-0025 契约 §3.1 把它固定为恰好
/// `{ world_id, tick, limit }` with no other shape — so it resolves the data dir,
/// 获取 workspace 锁，并把请求交给 `app_api`。
///
/// Every field is optional, and the omissions mean something (contract §3.1):
/// 无 `world_id` 读取当前屏幕上显示的世界，无 `tick` 读取整个
/// world, and an absent/zero/oversized `limit` is clamped to 200/1000 by
/// 由 `app_api::narrative_limit` 夹取，而不是被拒绝。该命令从不写入：无
/// tick advance, no snapshot, no model call (§3.1).
///
/// `rename_all = "snake_case"` is load-bearing for the same reason as in
/// `projection_query`: §3.1 names the parameters `world_id`/`tick`/`limit`, and
/// 没有它，Tauri 2 会期望从 webview 收到 `worldId`。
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

/// §3.1 请求，由该命令的三个可选参数构造。
///
/// There is no second invoke shape to merge here (unlike `projection_query`):
/// §3.1 freezes the command as exactly `{ world_id, tick, limit }`, so all this
/// 所做的只是把三个值原样带过去——`None` 意为「屏幕上的世界
/// screen" / "the whole world" / "the default limit", and that meaning is
/// 由 `app_api` 解释，不是宿主的。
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

/// `app_api::Workspace::narrative_query` 的宿主侧适配器。
///
/// One log line on success (`rows`/`total`/`truncated`, so a truncated read is
/// visible in the log rather than only on screen), one failure line on error —
/// 与 [`call_projection_query`] 相同的形状。批次原样
/// 传递：宿主不加字段，也不重新推导 `intact`，那是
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
// 三个命令，因为队列恰好只有 UI 能做的三步动作。它们都
// 不授予任何东西：`approval_submit` 把请求入队，`approval_list` 读取
// 队列，`approval_decide` 把一个请求推进到 approved 或 denied。
// grant itself (`ApprovalService::granted_approval`) is only ever read by the code
// 即将运行该工具的那段代码，从不交给 webview——这正是
// point of the narrow interface `app_api::approval` exposes (a wire type here has
// no field that could carry a runtime handle).
// ---------------------------------------------------------------------------

/// 为操作员裁决而把一条 approval 请求入队。
///
/// Named `approval_<verb>` rather than `<verb>_approval` because the queue is the
/// feature: `approval_submit` / `approval_list` / `approval_decide` sort together in
/// the log and match the three moves `jobs/JOB-0039-agent-runtime-wiring` froze.
///
/// 该请求就是冻结的 `app_api` wire 类型，原样传递：宿主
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

/// approvals 面板渲染的队列页。
///
/// 命名为 `approval_list`，出于与 [`approval_submit`] 相同的分组理由。它
/// 读取队列——因此如果这是本会话的第一个 approval 命令，就会打开 `agent.sqlite`——
/// 但它从不写入一行，也从不裁决
/// 任何事情，所以仅仅轮询的面板无法改变裁决。
///
/// `limit` is optional and clamped by `app_api::approval_limit` (200 by default, at
/// most 1000), exactly like `narrative_query`'s: an absent or absurd value is a
/// 分页请求，而不是调用者的错误。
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

/// 批准或拒绝一个已入队的请求。
///
/// 命名为 `approval_decide`，因为它回应一个请求，而不是创造
/// 能力：状态机的用词是「decide」，而像 `approval_grant` 这样的名字
/// 恰好会承诺本设计拒绝承诺的东西。批准把
/// 该请求推进到 `approved`；它是否会成为授权，由稍后的
/// 服务决定，就在工具即将运行的那个 tick。
///
/// The decision is the frozen `app_api` wire type: `{ id, decision, at, reason }`,
/// where `decision` is `"approve"`/`"deny"` and `reason` is required for a denial
/// 而批准则拒绝该字段。那些规则活在队列里，不在这里。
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

/// `app_api::Workspace::approval_submit` 的宿主侧适配器。
///
/// 成功时一行日志，写明新 id、它的状态以及还有谁在等待，好让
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

/// `app_api::Workspace::approval_list` 的宿主侧适配器。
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

/// `app_api::Workspace::approval_decide` 的宿主侧适配器。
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

/// §4.3 星图，即 webview 调用它的形式。
///
/// 与 `projection_query` 不同，它不读任何存档文件、也不打开会话：§4.3 使
/// 该图成为 seed 的纯函数，每次调用重新生成，所以没有 data dir
/// 需要解析，也没有东西需要加锁。让该命令如此之薄是刻意的——
/// 宿主在这里的职责只是接受两种 invoke 形态、盖上 correlation id，并
/// 把请求交给 `app_api`。
///
/// `rename_all = "snake_case"` is load-bearing for the same reason as in
/// `projection_query`：没有它，Tauri 2 会在 JS 侧期望 `universeSeed`
/// 而 §4.3 把该字段命名为 `universe_seed`。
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

/// 把两种被接受的 invoke 形态收拢为唯一的 §4.3 请求。
///
/// 与 `merge_projection_request` 相同的规则：嵌套信封是显式形式
/// 并胜出；扁平字段之所以存在，是因为命令声明了它们。
fn merge_universe_map_request(
    request: Option<UniverseMapRequest>,
    universe_seed: Option<String>,
    cursor: Option<String>,
    limit: Option<u32>,
) -> UniverseMapRequest {
    request.unwrap_or_else(|| UniverseMapRequest {
        // 没有默认 seed：省略的 seed 以 `""` 到达 `app_api` 并返回
        // `INVALID_ARGUMENT`，这正是契约所要求的。在这里编造一个 seed
        // 会把调用者的 bug 藏在另一个宇宙的地图背后。
        universe_seed: universe_seed.unwrap_or_default(),
        cursor,
        limit,
    })
}

/// `app_api::universe_map` 的宿主侧适配器。
///
/// There is nothing to stamp: the correlation id is passed *into* the API, so every
/// 错误已经带有宿主的每次调用 id。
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

/// 替换错误的 correlation id，该错误由无法
/// 访问宿主每次调用 id 的接缝产生。
fn stamp_correlation_id(mut error: ApiError, correlation_id: &str) -> ApiError {
    if error.correlation_id != correlation_id {
        error.correlation_id = correlation_id.to_string();
    }
    error
}

/// 每条命令共用的单行 `studio:` 失败行形状。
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
/// 对进程内队列快照的纯读取：它从不调用模型、从不
/// 等待 AI 线程，也不会失败，这就是为什么它接收 workspace 时
/// 以 `&self`，并在 `app_api` 侧返回不带 `Result` 的 DTO。
/// 宿主仍然返回 `Result`，这样被毒化的 workspace 锁会被报告为
/// `INTERNAL` `ApiError`，信封与其他每条命令完全一致——
/// 一次 panic 过的状态读取绝不能以裸字符串出现在 webview 上。
///
/// correlation id 仍会生成并记录，尽管从 API 的视角看没有任何东西能失败：
/// 从 API 的视角看：§4.7 希望每一次命令交换都能在
/// `studio` 日志流里被 grep 到，因此用户粘贴进 bug 报告的那一行带有
/// 与 UI 本可展示的相同的 `correlation_id`。
#[tauri::command(rename_all = "snake_case")]
fn ai_status(workspace: tauri::State<'_, Mutex<Workspace>>) -> Result<AiStatusDto, ApiError> {
    let correlation_id = next_correlation_id();
    let workspace = lock_workspace("ai_status", &workspace, &correlation_id)?;

    call_ai_status(&workspace, &correlation_id)
}

/// Enables or disables AI proposal planning on the single open workspace (§4.6).
///
/// `enabled` 是唯一的参数，所以今天没有 `rename_all` 风险，但
/// 该属性出于与 `projection_query` 中相同的理由保留：未来的多词参数
/// 必须以免第二次破坏性变更的方式以 snake_case 到达。
/// Turning AI on without a loaded model is not an error (§4.7.1 `no_model`): the
/// 返回的状态就是真相，UI 渲染显式的不可用
/// 横幅，而不是被成功 toast 欺骗。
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
// 两个命令都很薄：它们解析环境 data 目录和 app
// 版本，然后把一切交给 `app_api`，后者拥有产物格式和
// 每一条路径安全规则。在这里重新实现其中任何一项，都会成为磁盘契约的
// 第二份、悄悄跑偏的定义。
// ---------------------------------------------------------------------------

/// Exports one world as a `.wcexport/` artifact directory (§4.1).
///
/// `destination` 是产物目录本身，而不是父目录：
/// 调用者决定最终名称，而 API 拒绝覆盖已存在的名字。
/// 导出是最新已提交存档的一份副本，因此世界保持打开且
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

/// `app_api::export_world` 的宿主侧适配器。
///
/// The correlation id is passed *into* the API, so a refusal already carries the
/// 宿主的每次调用 id；适配器只添加 `studio:` 日志行。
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
/// API 拒绝契约认定为恶意的每一个包，也拒绝
/// 覆盖已存在的世界，所以该命令没有自己的分支。
#[tauri::command(rename_all = "snake_case")]
fn import_world(app: tauri::AppHandle, source: String) -> Result<ImportReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("import_world", &app, &correlation_id)?;

    call_import_world(Path::new(&data_dir), Path::new(&source), &correlation_id)
}

/// `app_api::import_world` 的宿主侧适配器。
///
/// 记录 `json_mismatch`，因为它是 UI 可能
/// 悄悄吞掉的唯一导入结果：无论哪种情况，世界都从快照恢复，但
/// 不一致的 `world.json` 意味着产物在导出之后被编辑过。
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
// 取自最新已提交存档，并写在世界旁边
// (`<data_dir>/worlds/<world_id>/exports/fate-<being_id>/`), never into the
// 存档本身。与上面两个命令一样，它保持薄：`app_api` 拥有
// 推导、产物格式和每一条路径安全规则，而在
// 这里复制其中任何一项，都会造出第二份、悄悄跑偏的定义。
// ---------------------------------------------------------------------------

/// Exports one being's fate chart into the world's exports directory (CAP-097).
///
/// 宿主从不选择目录：API 从解析出的
/// 世界与 being id 推导它，所以调用者无法把写入指向别处。
/// Re-exporting an unchanged chart is an idempotent no-op (`created = false`),
/// 这正是调用者可以在每次提交后调用它的原因。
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

/// `app_api::export_fate_chart` 的宿主侧适配器。
///
/// 两个摘要都会记录，因为它们是支持粘贴唯一能携带的
/// 证据，证明同一个 being 的两次导出逐字节相同；`created`
/// 区分一次全新写入与一次幂等空操作。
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
// CAP-079：角色卡与世界卡。
//
// A card is a *portable derived artifact*: the character card documents a draft,
// the world card documents a world's identity (id, seed, generator version). Both
// land in `<data_dir>/worlds/<world_id>/cards/`, never in the save itself, so
// 导出卡片无法扰动它所描述的世界。这六个命令是
// 桌面宿主的全部卡片表面，每一个都出于与上面命令相同的理由保持薄：
// `app_api` 拥有产物格式、摘要、
// 原因码和每一条路径安全规则，所以其中任何一项的
// 第二份副本在这里都会悄悄跑偏。
//
// 六个命令都获取 workspace 锁，尽管它们通过存档索引读取已提交存档：
// 这把锁正是把卡片构建与单一打开 workspace 上的存档
// 这把锁把卡片构建与单一打开 workspace 上的存档提交串行化，而且开销很小，因为持锁期间没有慢操作运行
// 在持锁期间运行。
// ---------------------------------------------------------------------------

/// Creates (or finds again) one character card in `world_id` (CAP-079).
///
/// 卡片 id 由草稿推导，所以重新创建未变化的草稿是
/// idempotent `created = false` rather than a second artifact. A draft naming a
/// 世界不持有的 being 会被拒绝，带 API 的 `being-not-found`
/// 原因，而不是被存成未绑定，因为解绑正是显式
/// `being_id: null` 的用途。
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

/// `app_api::export::create_character_card` 的宿主侧适配器。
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
/// 返回的视图把存储的文档与 `create` 产出的相同报告
/// 配对，这样 UI 无需从 JSON 里重新推导任何事实就能展示卡片。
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

/// `app_api::export::get_character_card` 的宿主侧适配器。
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
/// 这是卡片面板所构建于其上的读取路径：无法通过校验的卡片
/// 会作为带 `readable: false` 和一个 `problem` 词的行返回，而不是让
/// 整个调用失败，于是一个损坏的产物无法藏住旁边的可读卡片。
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

/// `app_api::export::list_character_cards` 的宿主侧适配器。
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
/// `destination` 是产物目录本身，而不是父目录：调用者挑选
/// 最终名称，而 API 拒绝覆盖已经存在的不同目录。
/// 副本在报告返回之前会被读回。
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

/// `app_api::export::export_character_card` 的宿主侧适配器。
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
/// 目标世界是一个参数，因为卡片是可移植数据：导入是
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

/// `app_api::export::import_character_card` 的宿主侧适配器。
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
/// 宿主不选择目录：API 从解析出的
/// 世界 id 推导它，所以调用者无法把写入指向别处。写它两次——或者
/// 在世界推进后重新导出——产生相同的字节，这正是
/// 让世界卡在导入时可比较的原因。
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

/// `app_api::export::export_world_card` 的宿主侧适配器。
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
/// 两个 id 都来自调用者，谁都不被猜测：目标世界是一个
/// argument because "import" means "put this card into *this* world", and the source
/// is a card *directory* (`manifest.json` + `world-card.json`) rather than a file,
/// 这正是 `export_world_card` 写出的形状。
///
/// 该命令注册了 `app-api` 一直拥有的一个函数；没有它，
/// 世界卡往返只能从测试里到达。三方校验
/// (manifest ↔ document ↔ the world in the save index) stays in `app_api`: the host
/// 不裁决一张卡是否描述这个世界。来自另一个世界的卡
/// refused with `INVALID_ARGUMENT` and `details.reason = "card-world-mismatch"`, the
/// 即库已在使用的同一个冻结原因词。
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

/// `app_api::export::import_world_card` 的宿主侧适配器。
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
// 两个命令都很薄，理由与导出命令相同：`app_api`
// 拥有包格式、脱敏规则、原因码集合和
// `diagnostics.enabled` 开关。宿主只解析环境 data
// 目录、选一个目标名称，并记录日志。
// ---------------------------------------------------------------------------

/// Exports one `.wcdiag/` diagnostics package into the data directory.
///
/// The destination is derived, never supplied: `<data_dir>/diagnostics-<correlation id>.wcdiag`.
/// 调用者选定的路径会让 webview 把写入指向该进程可写的任何地方，
/// 而这个包是支持产物，不是面向用户的导出。
///
/// The command refuses with `INVALID_ARGUMENT` and `details.reason =
/// "diagnostics-disabled"` 当开关关闭时；面板读取该原因，而不是
/// 自己编造一个失败。
#[tauri::command(rename_all = "snake_case")]
fn export_diagnostics(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
) -> Result<DiagnosticsExportReport, ApiError> {
    let correlation_id = next_correlation_id();
    let data_dir = data_dir_for_command("export_diagnostics", &app, &correlation_id)?;
    // 与每个触及 data 目录的其他命令串行：该包通过
    // 世界导出所用的同一套先暂存再改名的路径写入。
    let _workspace = lock_workspace("export_diagnostics", &workspace, &correlation_id)?;

    call_export_diagnostics(Path::new(&data_dir), &correlation_id)
}

/// `app_api::diagnostics::export_diagnostics` 的宿主侧适配器。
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

/// 读取面板所渲染的 diagnostics 报告，不写包。
///
/// 这是纯进程内快照：计数器、最近错误环、一个进程
/// 样本、开关状态。它不能像文件操作那样失败，但它仍然
/// 返回 `Result`，好让本 crate 里每条命令都以同一信封作答。
#[tauri::command(rename_all = "snake_case")]
fn diagnostics_report() -> Result<DiagnosticsReport, ApiError> {
    let correlation_id = next_correlation_id();
    Ok(call_diagnostics_report(&correlation_id))
}

/// `app_api::diagnostics::build_report` 的宿主侧适配器。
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
/// 由 AI 命令共用，使它们俩都不会漂移成直接 unwrap 锁；
/// 该消息与 `projection_query` 内联报告的是同一条。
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

/// `Workspace::ai_status` 的宿主侧适配器。
///
/// DTO 原样返回：§4.7.1 冻结了字段名和 u64
/// 计数器为十进制字符串，而在这里重新塑形会把第二份、
/// 悄悄跑偏的 wire 形状放进宿主。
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

/// `Workspace::set_ai_enabled` 的宿主侧适配器。
///
/// `app_api` produces its `ApiError`s without a correlation id (it has no access
/// to the host's per-call id), so every error is stamped here before it travels
/// 经由 `log_failure`——否则日志行与 webview 信封会
/// 在「哪个调用失败了」上互相矛盾。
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
        CreateWorldParams {
            archetype: &archetype,
            seed: &seed,
            name: name.as_deref(),
            content_pack: content_pack.as_deref(),
            ruleset: ruleset.as_deref(),
        },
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

/// `create_world` 的建世界参数集合。
///
/// 单独成结构体是为了让宿主编排函数保持在 clippy 的参数上限内；
/// 字段顺序与 `app_api::workspace::create_world` 的入参一致，不改变 IPC 契约。
struct CreateWorldParams<'a> {
    archetype: &'a str,
    seed: &'a str,
    name: Option<&'a str>,
    content_pack: Option<&'a str>,
    ruleset: Option<&'a str>,
}

/// 宿主编排层：create_world。
///
/// 只把报告交出去：建世界顺带装上的会话留在工作区里，和 advance_world 同理。
fn call_create_world(
    workspace: &mut Workspace,
    data_dir: &Path,
    params: CreateWorldParams<'_>,
    correlation_id: &str,
) -> Result<CreatedWorldReport, ApiError> {
    let result = workspace.create_world(
        data_dir,
        params.archetype,
        params.seed,
        params.name,
        params.content_pack,
        params.ruleset,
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
// Windows 启动守卫：绝不在没有窗口时静默挂起。
// ---------------------------------------------------------------------------

fn startup_timeout() -> Duration {
    let millis = std::env::var("WORLDCREATION_STARTUP_TIMEOUT_MS")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .unwrap_or(20_000)
        .max(1_000);
    Duration::from_millis(millis)
}

/// 如果 Tauri 哪天从 `run` 返回时窗口从未变得
/// 可用，或者在窗口存在之前就阻塞，就快速失败。
///
/// 这是针对 Windows 上危害最大的故障模式的防护：损坏的
/// WebView2 安装，或非交互式会话，都可能留下一个 GUI 进程在运行
/// 却没有窗口、没有输出，这在 CI 和用户看来就像卡死。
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
        // 不致命：显式的 setup 错误路径仍会以非零码退出。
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
        // 冒烟测试按这个名字定位日志文件。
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

    /// 显式变量优先于标记文件：有人指名了目录
    /// 就是认真的，即使在便携文件夹里也是如此。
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

    /// 空变量是启动脚本在用户什么都没输入时
    /// 产生的结果。把它当成路径，就会把各个世界散落到
    /// 进程启动时所在的任意目录里。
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

    /// 硬性验收标准：未知的 `view_mode` 必须保持
    /// 线上的 `ErrorCode::InvalidArgument`。本测试断言前端 switch 所依赖的精确
    /// 序列化形态，这样将来的重构就无法
    /// 悄悄吞掉或重映射该错误。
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
    // 世界命令
    // -----------------------------------------------------------------------

    use crate::test_support::TempDataDir;

    /// 一个 32 位十六进制世界 id 在字节 `byte` 重复 16 次时所取的十六进制形式。
    ///
    /// 直接写出来，而不是构造 `world_domain::WorldId`，这样本 crate 就不会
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
    /// 把自己编进目录，那件事在 `app_api::catalog` 的测试里做。
    #[test]
    fn list_worlds_adapter_lists_no_worlds_for_a_fresh_profile() {
        let data_dir = TempDataDir::new("host-list");

        let worlds =
            call_list_worlds(data_dir.path(), "corr-list").expect("an empty profile lists");

        assert!(worlds.is_empty(), "expected no worlds, got {worlds:?}");
    }

    /// 对用户的承诺：一个在磁盘上但读不出来的世界会被报告，
    /// not hidden. The error also has to carry the *host's* correlation id, or the
    /// 日志行与 UI 错误就无法对齐。
    #[test]
    fn list_worlds_adapter_reports_a_corrupt_world_as_internal() {
        let data_dir = TempDataDir::new("host-corrupt");
        // A record under `worlds/` whose name is not a 32-hex world id. The catalog must
        // 拒绝整个列表，而不是跳过它解释不了的记录。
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

    // 这里原本有两个验收测试，现在它们搬到了被测代码旁边，
    // in `app_api::workspace::tests`:
    //
    //   * `projection_query_matches_app_api_on_the_same_state` — the page this crate hands
    //     back is identical (struct and wire) to `app_api::projection_query` on the same
    //     状态，且覆盖全部三种视图；
    //   * `projection_query_leaves_the_world_untouched` — projecting never advances the
    //     tick、revision 或状态哈希。
    //
    // They need a *seeded* world, and only `app-api` carries the fixtures for one; keeping
    // them here would pull `world-sim`/`world-store` back into this crate's manifest as dev
    // 依赖，而这正是本次改动要移除的那条边。

    /// 投影适配器必须原样透传 `app_api` 的错误码：
    /// 前端是按这些错误码分支的。
    #[test]
    fn projection_adapter_passes_error_codes_through_with_the_host_correlation_id() {
        let data_dir = TempDataDir::new("host-errors");
        // 一个未被引用的世界就能走到错误路径，无需先有存档索引。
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

    /// 未知图层会以既有的 `INVALID_ARGUMENT` 码被拒绝，并带上
    /// 稳定的 `details.reason`：十个 `ErrorCode` 变体已冻结，所以新的图层
    /// 名字永远不会变成新的错误码。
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

    /// 这两个参数必须原样到达 `app_api`，包括它们缺省的情况：
    /// 宿主不为调用方挑图层。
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

    /// 一个谁都没有的世界会被拒绝，用的是契约里的错误码、宿主自己的
    /// correlation id，以及恰好一行失败日志——绝不会是一个空批次，
    /// 让人读成“这个世界没有散文”。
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

    /// §3.1 的三个参数必须原样到达 `app_api`。
    ///
    /// 宿主只是一层薄壳：它自己不校验 `tick` 或 `limit`，
    /// 也不对它们做截断——截断规则住在 `app_api`
    /// (`narrative_limit`), together with the "omitted world means the open
    /// world" rule. What the host *must* prove is that it carries all three
    /// 各字段灌进请求里，这一点由 `narrative_request_carries_the_three_optional_parameters`
    /// 直接钉住；而请求确实到达 `app_api`，则由下面
    /// 的错误消息钉住：它们是 `app_api` 自己的措辞，只会在
    /// 它收到 `NarrativeRequest` 之后产生。
    ///
    /// The end-to-end success path (`rows` coming back through this adapter) is
    /// 覆盖，归 `app_api` 自己的集成测试管：要让一个世界 “存在”，
    /// host test would have to create `<data_dir>/worlds/<hex>/world.sqlite`, and
    /// `boundary-check` 的 `database-ownership` 规则禁止 `studio-host`
    /// 提到那个文件，即使在测试里也不行。拒绝由
    /// 宿主写世界状态正是规则按预期生效，所以证据放在下一层。
    #[test]
    fn narrative_query_forwards_the_three_parameters_to_app_api() {
        let data_dir = TempDataDir::new("host-narrative-forwarding");
        let mut workspace = Workspace::new();

        // 既没指名世界也没有已打开的世界：`app_api` 针对省略
        // world_id 的那句原文，证明了 `None` 完整越过了边界。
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

        // 指名了一个不存在的世界：消息回显了那个精确的十六进制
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

        // 宿主不添加任何自己的校验：limit 为 0 和超出上限的
        // limit 都原样传递，并由 app_api 的世界检查来应答，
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

        // 这次读取绝不在世界旁边造出侧信道：没有任何目录被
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

    /// §3.1 的请求构造器携带全部三个字段，包括那个
    /// 表示“默认 limit”的取值。
    #[test]
    fn narrative_request_carries_the_three_optional_parameters() {
        let request = narrative_request(Some(world_hex(0x68)), Some(7), Some(1_000));
        assert_eq!(request.world_id, Some(world_hex(0x68)));
        assert_eq!(request.tick, Some(7));
        assert_eq!(request.limit, Some(1_000));

        let empty = narrative_request(None, None, None);
        assert_eq!(empty, NarrativeRequest::default());
    }

    /// webview 发送的是裸的 §5.3 请求对象，所以扁平 invoke 形态必须
    /// 产出与嵌套形态完全相同的请求。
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
    /// 继续生效，并且必须胜过扁平字段。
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

    /// 不指名世界的调用方必须得到契约里的错误，而不是一个默认世界：
    /// 空请求会到达 `app_api`，然后以 `INVALID_ARGUMENT` 返回。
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

    /// webview 发送的是裸的 §4.3 请求对象，所以扁平 invoke 形态必须
    /// 产出与嵌套形态完全相同的请求。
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
    /// 扁平字段，否则两者都发送的调用方会得到一个悄悄混合的请求。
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

    /// 缺失的种子不得被凭空编造：它以空字符串到达 `app_api`，
    /// comes back `INVALID_ARGUMENT`, carrying the *host's* correlation id so the log
    /// 日志行与 UI 错误能对得上。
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

    /// 适配器不得重塑分页结果：webview 收到的就是
    /// `app_api::universe_map` 产出的东西，包括 §4.3 冻结的线上类型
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
    // 保持不动，并且两条命令对“还没有模型”的含义必须一致。

    /// 全新的工作区 AI 是关闭的、也没有模型：§4.7.1 的线上形态必须精确
    /// 表达这一点，u64 计数器以十进制字符串而非数字形式出现。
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

    /// 在没有加载模型时启用 AI 是一次成功，报告 `no_model`——不是
    /// 错误，也不是假装的 `ready`。经过适配器的往返必须让
    /// DTO 与 `app_api` 返回的内容逐字节一致。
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

    /// 丢失锁时产生的 §5.3 信封必须与其他所有命令相同，
    /// 携带宿主的 correlation id，而不是 `app_api` 的空 id。
    #[test]
    fn ai_commands_stamp_the_correlation_id_on_a_poisoned_workspace() {
        let workspace = Mutex::new(Workspace::new());

        // 像 panic 的命令那样把锁毒化。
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

    /// 每个带多词参数的命令都必须以自己的 snake_case
    /// 名字暴露，且 handler 列表就是全部命令面：没有任何东西可以
    /// 经由别的路径从 webview 触达。
    ///
    /// `export_world` and `import_world` are in the list because §4.1/§4.2 name them
    /// 这样暴露，发版 harness 会 grep 这些确切名字；少掉一个
    /// 从 handler 里去掉一个，就会让该功能在运行时悄无声息地缺失。五个
    /// CAP-079 卡片命令也在里面，理由相同：卡片 UI 按
    /// 这些确切名字调用它们，任一侧改名都会变成运行时的“command not
    /// found”，而不是编译错误。`narrative_query` 在列表里，因为 §3.1 的
    /// JOB-0025 契约固定了该名字，而 webview 的叙事面板会调用它
    /// literally.
    ///
    /// 该检查读取本文件自身的源码，因为注册与
    /// `rename_all` 属性是编译期事实，任何运行时断言都
    /// 看不到。先剥掉空白字符，这样 `cargo fmt` 重排 handler 列表
    /// 或多行签名都不会让这个测试说谎。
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
        // handler 列表的整个尾部，这样任何命令都无法被删掉或添加
        // 而本测试察觉不到。
        assert!(
            source.contains(
                "projection_query,world_layer_view,narrative_query,universe_map,ai_status,\
                 set_ai_enabled,export_world,import_world,export_fate_chart,\
                 create_character_card,get_character_card,list_character_cards,\
                 export_character_card,import_character_card,export_world_card,\
                 import_world_card,export_diagnostics,diagnostics_report,model_download,\
                 model_download_status,model_download_cancel,approval_submit,\
                 approval_list,approval_decide,growth_export,media_status,media_generate,\
                 advance_world,player_command,world_state_view,sky_view,entity_history,\
                 list_content_packs,read_content_pack,\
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
            "player_command",
            "world_state_view",
            "sky_view",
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

    /// [`CaptureLogger`] 捕获的、供下方断言使用的日志行。
    static CAPTURED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// 一个 `log` sink，让 `studio` 的命令日志行可以被断言，而不是靠假设。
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

    /// 只安装一次捕获 sink：`log` 只允许恰好一个全局 logger，
    /// the desktop runtime is the only other place one is installed (tests never
    /// call `run()`, so there is no conflict).
    fn capture_logs() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            log::set_logger(&CAPTURE_LOGGER).expect("no other test installs a logger");
            log::set_max_level(log::LevelFilter::Info);
        });
    }

    /// 包含全部 `needles` 的每一条捕获日志行。
    ///
    /// sink 是进程级的，而 `cargo test` 并行运行测试线程，所以
    /// 单用命令名作 needle 也会匹配到同级测试针对同一命令的日志行。
    /// 因此调用方用自己铸造的 correlation id 划定范围，该 id
    /// 每次调用唯一，于是“恰好一行”的说法在任何执行顺序下都成立。
    fn captured_lines_containing_all(needles: &[&str]) -> Vec<String> {
        let lines = CAPTURED.lock().unwrap_or_else(|error| error.into_inner());
        lines
            .iter()
            .filter(|line| needles.iter().all(|needle| line.contains(needle)))
            .cloned()
            .collect()
    }

    /// §4.6/§4.7: both commands must emit exactly one log line carrying the host's
    /// 每次调用一个 correlation id——与 `list_worlds` 和
    /// `projection_query` 产生的交换记录相同，所以贴出的状态可以在 `studio.log` 里 grep 到。
    #[test]
    fn ai_commands_log_one_line_with_the_host_correlation_id() {
        capture_logs();

        let mut workspace = Workspace::new();
        let read_correlation = next_correlation_id();
        let toggle_correlation = next_correlation_id();

        call_ai_status(&workspace, &read_correlation).expect("a status read cannot fail");
        call_set_ai_enabled(&mut workspace, false, &toggle_correlation)
            .expect("disabling AI always succeeds");

        // 范围限定在本测试铸造的 id 上：同级测试的 `ai_status ok` 行会落在
        // 同一个全局 sink 里，只要两个测试并发运行。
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

    /// 失败路径走唯一的共享 `log_failure` 形态记录日志，所以一次 AI
    /// 错误和投影错误一样可以 grep。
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

        // 范围限定在本次调用的 correlation id 上，理由同上一个测试。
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
    /// correlation id，而拒绝走的是与其他所有命令相同的共享失败形态
    /// 命令。这些拒绝路径无需世界就能走到：格式错误的世界 id
    /// 不能被导出，缺失的 artifact 目录不能被导入。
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

    /// CAP-097：第九条命令保留了其他每条命令都有的
    /// 两项宿主级保证——一行携带宿主 correlation id 的 `studio:` 日志，以及
    /// API 的稳定 reason 码原样穿过网络。
    ///
    /// 下面两处拒绝都无需磁盘上有世界就能走到，这正是
    /// 它们断言在这里而非 `app-api` 自己的测试里的原因：这正是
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

        // 一个不是世界 id 的世界 id：在任何读取发生之前就被拒绝。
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

        // 格式正确但背后没有世界的世界 id：仍然是 `world-not-found`，
        // 而且该失败不得作为副作用把世界目录实体化。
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

        // 一个属于路径逃逸的 being id 会被拒绝，用的是 CAP-093 自己的措辞，这样
        // 宿主就不会不小心改写路径安全那套词汇。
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

    /// CAP-079：每条卡片命令都是薄适配器，而“薄”在这里是可检查的，
    /// 因为三处接缝都是文本性的：命令接收 app handle
    /// 与工作区锁，通过唯一的共享 helper 解析数据目录，
    /// 并委托给 `app_api::export`，不重新实现任何东西。
    ///
    /// 规格没有写明的三种参数形态是刻意钉住的。
    /// `import_character_card` takes `world_id` because a card is imported *into* a
    /// 世界，而 API 拒绝去猜一个；`export_world_card` 接收可选的
    /// `summary`，且没有目标路径，因为 API 总是写入世界自己的
    /// 卡片目录，让宿主去瞄准那次写就会把 artifact
    /// contract; `import_world_card` takes `world_id` plus a `source` *directory* —
    /// 与 `import_character_card` 相同的两个参数，因为世界卡也是
    /// 一个 artifact 目录，在任何东西被写入之前先针对目标世界校验。
    /// 写完。三项都作为偏差记录在 job 的 `verification.md` 里。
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

    /// CAP-079：针对磁盘上不存在的世界的卡片命令，必须返回一个
    /// 被拒绝的 `ApiError`——绝不 panic，也绝不 `unwrap`——并且必须保留
    /// 其他命令都有的两项宿主级保证：API 的稳定 reason 码
    /// 原样穿过，并且恰好一行 `studio:` 失败日志携带宿主的
    /// 关联 id。
    ///
    /// No world can be seeded from this crate (the host has no `world-sim`
    /// dependency, by design), so `world-not-found` is the refusal every path here
    /// 能走到的那些；摘要与版本拒绝归 `app-api` 自己的测试管。
    #[test]
    fn card_command_refusals_keep_the_api_reason_and_one_studio_line() {
        capture_logs();

        let data_dir = TempDataDir::new("host-cards");

        // 一份在一个存在的世界里本会被接受的草案：拒绝的原因
        // 不得来自草案本身。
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

        // 导入：目标世界一缺失，源目录就无关紧要了。
        let import_correlation = next_correlation_id();
        let import = call_import_character_card(
            data_dir.path(),
            &absent,
            &data_dir.path().join("missing-card"),
            &import_correlation,
        )
        .expect_err("an absent world must refuse a card import");
        assert_refusal(&import, &import_correlation, "import_character_card");

        // 列表：世界不存在仍是拒绝，而不是空卡片列表——
        // 面板的“还没有卡片”状态必须表示一个真实存在、但没有 artifact 的世界。
        let list_correlation = next_correlation_id();
        let list = call_list_character_cards(data_dir.path(), &absent, &list_correlation)
            .expect_err("an absent world must refuse a card list");
        assert_refusal(&list, &list_correlation, "list_character_cards");

        // 世界卡
        let world_card_correlation = next_correlation_id();
        let world_card = call_export_world_card(
            data_dir.path(),
            &absent,
            Some("a summary that cannot be reached"),
            &world_card_correlation,
        )
        .expect_err("an absent world must refuse a world card");
        assert_refusal(&world_card, &world_card_correlation, "export_world_card");

        // 世界卡导入：目标世界一缺失，源目录就
        // 无关紧要，与上面的角色卡导入完全一样。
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

        // 拒绝不允许把它找不到的那个世界实体化。
        assert!(
            !absent_path.exists(),
            "refusing an absent world must not create its directory"
        );
    }

    /// 断言一次卡片拒绝：共享信封、API 自己的 reason 码，以及
    /// 针对 `command` 的恰好一行 `studio:` 失败日志。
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

    /// CAP-114：export 命令把包写到宿主推导出来的位置——位于
    /// 数据目录内，名字取自宿主的 correlation id——并记录一行 `studio:` 日志。
    /// 签名里不存在调用方提供的路径，这正是让 webview 无法
    /// 瞄准那次写的原因。
    #[test]
    fn export_diagnostics_writes_a_package_into_the_data_directory() {
        capture_logs();
        // 让开关保持不动：同级测试会进程级地关掉它，而本测试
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

    /// 把在意该开关的诊断测试串行化。
    ///
    /// `enabled()` reads a process-wide `AtomicBool` living in `app-api`, so a test that turns
    /// 关掉它对同一时刻运行的每个其他测试线程都可见。这正是
    /// 这一对测试变成偶发失败的原因：一个测试断言“启用的进程
    /// 会导出包”，而另一个此时把开关关掉了。
    fn diagnostics_switch_guard() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 在 guard 存活期间让开关一直保持关闭，并在 drop 时还原它原本的
    /// 状态。在 `Drop` 里还原而不是在测试体末尾还原，意味着一个失败的
    /// 断言不会让 diagnostics 在本次运行余下时间里一直是关闭的。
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

    /// 开关被关闭不是宿主级失败：它是 API 自己的拒绝，带上
    /// API 自己的 reason 码，经由共享的 `studio:` 失败日志传出。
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

    /// 面板的读取是纯进程内快照：两个计数器块、一个平台名
    /// 和一行成功日志，没有触碰任何文件。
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

    /// 两条 diagnostics 命令仍然是适配器：宿主从
    /// data directory and the correlation id, and every rule (format, redaction, refusal)
    /// 这些都住在 `app_api` 里。这里若出现路径参数，就会成为第二个漂移的写表面。
    #[test]
    fn the_diagnostics_commands_stay_thin_adapters_over_the_app_api() {
        // 下面的断言只能读生产那部分。`include_str!` 还会
        // 带上本测试自己的源码，所以像“no 世界 id
        // argument”这样的否定 needle 否则会匹配到这个函数内部的字面量。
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

        // export 适配器只接收数据目录和 correlation id，别的什么都不收：
        // 这条命令上不存在 `destination: String` 参数。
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
                "workspace.create_world(data_dir,params.archetype,params.seed,params.name,params.content_pack,params.ruleset,correlation_id,)"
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
