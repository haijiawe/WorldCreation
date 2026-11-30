//! 启动并监管 `llama-server` 子进程。
//!
//! 由 `jobs/JOB-0005-model-sidecar/contract.md` §4.4 冻结。本模块知道
//! 如何*找到*服务端二进制与模型，如何*启动*它，如何等待
//! 直到它响应 `/health`，以及如何再次停止它。它有意
//! 不关心何时启动：该决定属于 `app-api` 的 `AiRuntime`，
//! 由后者调用 [`SidecarHandle::spawn`] 和 [`SidecarHandle::stop`]。
//!
//! # 参数原样传递，绝不经过 shell
//!
//! [`SidecarConfig::to_args`] 返回*未加引号*的参数向量元素，
//! [`SidecarHandle::spawn`] 将该向量直接交给
//! [`std::process::Command::args`]。中间没有 shell，因此一个
//! 含空格的模型路径（例如 `C:\models\my models\tiny.gguf`）到达
//! 子进程时仍是恰好一个参数。加引号只对把打印出的命令行
//! 手工复制到 shell 里的人才需要关心；对本代码而言
//! 从不是问题。
//!
//! # 发现过程从不猜测绝对路径
//!
//! [`SidecarConfig::discover`] 只看它被告知要看的位置（显式
//! 参数、两个环境变量，或调用方的 `data_dir`）。一个
//! 特定于某台机器的绝对路径（例如开发者私有的 checkout）
//! 绝不能出现在这里：缺少模型只是降级的 AI，而不是编译期的
//! 假设。

use std::path::{Path, PathBuf};
use std::time::Duration;

mod handle;

pub use handle::SidecarHandle;

/// 显式指定 `llama-server` 可执行文件的环境变量。
pub const ENV_SERVER_PATH: &str = "WORLDCREATION_LLAMA_SERVER";

/// 显式指定 `.gguf` 模型的环境变量。
pub const ENV_MODEL_PATH: &str = "WORLDCREATION_MODEL_GGUF";

/// 服务端绑定的主机，除非 [`SidecarConfig::host`] 另有指定。
///
/// 仅限回环地址：模型绝不能从网络上访问到。
pub const DEFAULT_HOST: &str = "127.0.0.1";

/// 服务端绑定的端口，除非 [`SidecarConfig::port`] 另有指定。
pub const DEFAULT_PORT: u16 = 18080;

/// 请求的上下文窗口大小，除非 [`SidecarConfig::context_tokens`] 另有指定。
pub const DEFAULT_CONTEXT_TOKENS: u32 = 4096;

/// [`SidecarHandle::wait_until_ready`] 默认等待的时长。
pub const DEFAULT_STARTUP_TIMEOUT_MS: u64 = 60_000;

/// 由 [`SidecarHandle::wait_until_ready`] 轮询的健康检查端点。
pub const HEALTH_PATH: &str = "/health";

/// 两次健康探测之间的间隔。
///
/// 契约固定为 50 ms 步长：足够快，使已预热的服务端几乎立即报告就绪；
/// 又足够慢，使一次 60 s 的启动只产生千余次微小请求，
/// 而不是忙等循环。
pub const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// 服务端在 `log_dir` 内写入标准输出的文件名。
pub const STDOUT_LOG_FILE: &str = "llama-server.stdout.log";

/// 服务端在 `log_dir` 内写入标准错误的文件名。
pub const STDERR_LOG_FILE: &str = "llama-server.stderr.log";
/// 本平台上的服务端可执行文件名。
///
/// 保留为函数而非常量，以便把 Windows/Unix 的差异
/// 记录在一处，并让两个分支都由编译器检查。
#[must_use]
pub fn server_binary_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// 启动一个 `llama-server` 进程所需的全部信息。
///
/// 字段是公开的，因为 `app-api` 会从用户设置和
/// [`SidecarConfig::discover`] 构建它；两者之间没有什么可隐藏的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarConfig {
    /// `llama-server` 可执行文件的绝对路径或相对于数据目录的路径。
    pub server_path: PathBuf,
    /// 服务端加载的 `.gguf` 权重文件路径。
    pub model_path: PathBuf,
    /// 要绑定的网络接口。仅限回环地址；见 [`DEFAULT_HOST`]。
    ///
    /// [`SidecarHandle::spawn`] 会以 [`SidecarError::Spawn`] 拒绝除 `127.0.0.1`、`::1`
    /// 或 `localhost` 之外的任何值：该字段会作为 `--host` 传达到子进程，
    /// 而非回环值会把模型发布到网络上，
    /// 这是 `sidecars/llama/manifest.json` 承诺永远不会发生的事。
    pub host: String,
    /// 要绑定的 TCP 端口。见 [`DEFAULT_PORT`]。
    pub port: u16,
    /// 以 token 计的上下文窗口（`-c`）。
    pub context_tokens: u32,
    /// 卸载到 GPU 的层数（`-ngl`）；`None` 表示完全不传该标志。
    pub gpu_layers: Option<u32>,
    /// 工作线程数（`-t`）；`None` 交由 llama.cpp 决定。
    pub threads: Option<u32>,
    /// 原样追加在最后的额外参数。
    pub extra_args: Vec<String>,
    /// [`SidecarHandle::wait_until_ready`] 容忍服务端无响应的时长。
    pub startup_timeout_ms: u64,
}

impl SidecarConfig {
    /// 仅凭两个必填路径构建配置，并应用所有默认值。
    ///
    /// 这里不检查 `server_path` 和 `model_path`；[`SidecarHandle::spawn`]
    /// 会在真正需要它们落在磁盘上时再检查。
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

    /// 找到可用的服务端 + 模型，若安装不存在则返回 `None`。
    ///
    /// 依次尝试各层级，第一个*完整*的配对胜出：
    ///
    /// 1. 显式的 `explicit_server` + `explicit_model` 参数；
    /// 2. [`ENV_SERVER_PATH`] + [`ENV_MODEL_PATH`] 环境变量；
    /// 3. `<data_dir>/models/llama-server/<server binary>`，加上 `<data_dir>/models/`
    ///    下直接包含的唯一一个 `*.gguf`。
    ///
    /// 只有当一个层级同时提供*两半*且两个文件都存在时才会胜出；
    /// 否则尝试下一层级。这样，一个过期的环境变量
    /// 就不会掩盖一个完好的数据目录。
    ///
    /// `None` 不是错误。没有模型的机器只是以
    /// 降级的 AI 功能运行，本 crate 中永不固化任何绝对路径。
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

    /// [`Self::discover`] 的第 1 层：两个显式路径，且都存在于磁盘上。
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

    /// [`Self::discover`] 的第 2 层：两个环境变量，且都存在于磁盘上。
    fn discover_env() -> Option<Self> {
        let server = std::env::var_os(ENV_SERVER_PATH).map(PathBuf::from);
        let model = std::env::var_os(ENV_MODEL_PATH).map(PathBuf::from);
        Self::discover_explicit(server, model)
    }

    /// [`Self::discover`] 的第 3 层：`data_dir` 下约定的目录布局。
    fn discover_data_dir(data_dir: &Path) -> Option<Self> {
        let models = data_dir.join("models");
        let server = models.join("llama-server").join(server_binary_name());
        if !server.is_file() {
            return None;
        }
        let model = single_gguf(&models)?;
        Some(Self::new(server, model))
    }

    /// 服务端响应的 URL，例如 `http://127.0.0.1:18080`。
    #[must_use]
    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    /// 完整的参数向量，按此精确顺序：
    ///
    /// ```text
    /// --model <model_path> --host <host> --port <port> -c <context_tokens>
    /// --no-webui [-ngl <n>] [-t <n>] <extra_args...>
    /// ```
    ///
    /// 元素返回时不加引号：它们会被传给
    /// [`std::process::Command::args`]，由它为子进程恰好加一次引号。
    /// 因此 `model_path` 中的空格在这里无需转义。只有
    /// 手工把元素粘贴到 shell 的人才需要给它们加引号。
    ///
    /// `--no-webui` 始终存在：内置的浏览器 UI 从不使用，
    /// 其静态资源纯粹是启动开销。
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

/// 在查找、启动或停止 sidecar 时出了什么错。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SidecarError {
    /// 找不到任何二进制或模型。
    #[error("no llama-server could be found; looked at {searched:?}")]
    NotFound {
        /// 尝试过的每个位置，以便错误信息可据以处理。
        searched: Vec<String>,
    },

    /// 进程无法创建、日志文件无法打开，
    /// 或者无法再次终止或回收它。
    ///
    /// 上述四个变体由契约冻结，契约没有单独的
    /// “停止失败”变体；因此一个无法完成的关闭
    /// 在此处报告，用 `detail` 指明失败的操作。
    /// 将枚举保持在四个变体，意味着每个调用方的 `match` 仍保持穷尽。
    #[error("could not start llama-server: {detail}")]
    Spawn {
        /// 底层错误以及当时尝试进行的操作。
        detail: String,
    },

    /// 服务端在启动超时内从未响应 `/health`。
    #[error("llama-server was not ready after {waited_ms} ms: {detail}")]
    NotReady {
        /// [`SidecarHandle::wait_until_ready`] 实际等待的时长。
        waited_ms: u64,
        /// 最后一次探测结果以及服务端 stderr 的末尾。
        detail: String,
    },

    /// 对一个已经停止的句柄调用了 [`SidecarHandle::stop`]。
    #[error("llama-server was already stopped")]
    AlreadyStopped,
}
/// 找到 `models` 下直接包含的唯一 `.gguf`；当恰好只有一个不成立时返回 `None`。
///
/// 零个文件意味着“未安装模型”；两个或更多意味着选择
/// 有歧义，随意猜测会静默地运行错误的模型，因此
/// 改为告知调用方显式指定。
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
