//! sidecar 的运行半边：拉起子进程、等待健康检查、以及关闭。
//!
//! 与父模块按职责拆分，而不是按体量：父模块决定*运行什么*（配置、发现、
//! 参数向量），本模块负责运行它的*进程*。两部分都对
//! `model_client::sidecar` 保持私有；[`SidecarHandle`] 从那里重新导出。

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

/// 在 [`SidecarError::NotReady`] 中被回引的 stderr 日志片段大小。
const STDERR_TAIL_BYTES: u64 = 4096;

/// 状态行的上限，避免一个损坏的对端让我们无限缓冲。
const MAX_STATUS_LINE_BYTES: usize = 256;

/// 单次健康探测的连接超时。
const PROBE_CONNECT_TIMEOUT: Duration = Duration::from_millis(250);

/// 单次健康探测的读/写超时。
///
/// 故意给得宽裕：一次探测只有在对端接受了连接却一言不发时才算“慢”，
/// 而在 500 ms 就掐断这样的对端，并不能比等 2 s 多获得任何信息。
/// 启动截止时间仍会通过 `remaining` 限制它，因此一个挂起的对端
/// 绝不会活得比调用方的超时更久。
const PROBE_IO_TIMEOUT: Duration = Duration::from_millis(2000);

/// 探测超时的下限，使已接近过期的截止时间仍能发起一次探测，
/// 而不是一个零超时的系统调用（某些平台会拒绝这种调用）。
const MIN_PROBE_TIMEOUT: Duration = Duration::from_millis(1);

/// sidecar 唯一允许绑定的主机名。
///
/// `sidecars/llama/manifest.json` 与模块文档都承诺模型只能从本机访问；
/// 正是这个列表让这一承诺成真，而不只是一句愿景。
const LOOPBACK_HOSTS: [&str; 3] = ["127.0.0.1", "::1", "localhost"];

/// `host` 是否指向回环接口。
fn is_loopback_host(host: &str) -> bool {
    LOOPBACK_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

/// 当 `host:port` 已被他人占用时返回失败。
///
/// 先绑定端口再立刻释放：子进程马上要绑定它，再加一个监听者只会让子进程
/// 以一种令人费解的方式死掉。在不把预先绑定好的 socket 交给子进程的前提下，
/// 这个检查与子进程自身绑定之间的时间窗口无法避免；[`SidecarHandle::wait_until_ready`]
/// 中探测后的 `exit_status` 检查会补上这个缺口。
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

/// 一个运行中的 `llama-server` 子进程，连同描述它的 URL 与日志。
///
/// 丢弃 handle 会（尽力）停止该进程。当结果重要时请显式调用
/// [`SidecarHandle::stop`]，这样终止失败会被报告出来，而不是被 [`Drop`] 悄悄吞掉。
#[derive(Debug)]
pub struct SidecarHandle {
    child: Option<Child>,
    /// 为析构而持有：子进程活在这个 job 对象里，关闭对该 job 的最后一个
    /// handle 会杀掉其中仍在运行的一切。正是这一点使得*本*进程崩溃时，
    /// 服务器（以及服务器启动的一切）随之一起退出，而无需本进程执行任何代码。
    ///
    /// `None` 表示无法取得 job 对象、子进程在无保护下运行；
    /// [`SidecarHandle::guard_degradation`] 会说明原因。`None` 从不表示
    /// “不需要”：在没有 job 对象的平台上，guard 是一个仍然为 `Some` 的
    /// 空操作，因此该字段如实反映是否曾请求过 guard。
    guard: Option<ProcessGuard>,
    /// `guard` 为 `None` 的原因，供状态接口与诊断使用。
    degradation: Option<String>,
    config: SidecarConfig,
    base_url: String,
    stdout_log: PathBuf,
    stderr_log: PathBuf,
}

impl SidecarHandle {
    /// 启动 `config` 描述的服务器，把它的输出写入 `log_dir`。
    ///
    /// `log_dir` 若不存在会被创建（含父目录）。子进程的工作目录是服务器可执行文件
    /// 所在的目录，因为 `llama-server` 会从自身旁边加载 `ggml-cuda.dll` 以及
    /// 各架构的 `ggml-cpu-*.dll` 文件；工作目录一旦设错，就会变成进程立刻退出
    /// 和一个无从解释的错误。
    ///
    /// 在 Windows 上，子进程以 `CREATE_NO_WINDOW` 创建：这是一个后台服务，
    /// 而不是玩家能看到的控制台。该标志连同命令一起交给
    /// [`ProcessGuard::spawn_with_flags`]，而不是事先设在命令上，因为
    /// `std::os::windows::process::CommandExt::creation_flags` 会赋值整个
    /// 标志字（`self.flags = flags`）且没有提供读取器：提前设好的标志会被之后
    /// 任何一次设置标志的操作悄悄抹掉，这个子进程又会弹出控制台窗口。
    ///
    /// 子进程在拉起时就被放进一个配置了 kill-on-close 的 job 对象，因此本进程
    /// 崩溃时，服务器——以及服务器启动的一切——会随之退出，而无需本进程执行任何代码。
    /// 如果无法创建 job 对象，或无法在其中启动子进程，则仍然不带 job 对象地
    /// 启动子进程：一个*可能*活得比本进程更久的服务器是较小的问题，因为此前这里
    /// 的行为是根本没有服务器。这一回退绝不静默——它会被写入 stderr 并由
    /// [`SidecarHandle::guard_degradation`] 报告，且 [`SidecarHandle::is_guarded`]
    /// 在该 handle 的整个生命周期内保持 `false`。
    ///
    /// 当任一磁盘路径缺失时返回 [`SidecarError::NotFound`]，从而在拉起任何东西之前
    /// 就报告出配置错误的数据目录。
    ///
    /// 当 [`SidecarConfig::host`] 不是回环名称，或 `host:port` 无法绑定时，
    /// 在拉起任何东西之前返回 [`SidecarError::Spawn`]。第二个检查之所以存在，
    /// 是因为不是本 handle 启动的服务器绝不能被误认为它启动的那个：没有这个检查，
    /// 一个早已监听该端口、与之无关的进程能应答 `/health`，让一个静默（或已死）的
    /// 子进程看起来已就绪。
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
            // 故意、响亮地报告：无保护的服务器是本模块绝不能静默进入的
            // 唯一状态。本 crate 不携带任何日志依赖，所以 stderr 是一直存在的
            // 通道；同一段文本会留在 handle 上，供状态接口读取。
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

    /// 本 handle 所监管服务器的 base URL。
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// 操作系统进程 id；进程被停止后为 `0`。
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    /// 本 handle 拉起时所用的配置，便于诊断与测试。
    #[must_use]
    pub fn config(&self) -> &SidecarConfig {
        &self.config
    }

    /// 子进程标准输出的写入位置。
    #[must_use]
    pub fn stdout_log(&self) -> &Path {
        &self.stdout_log
    }

    /// 子进程标准错误的写入位置。
    #[must_use]
    pub fn stderr_log(&self) -> &Path {
        &self.stderr_log
    }

    /// 子进程是否位于 kill-on-close 的 job 对象中。
    ///
    /// `false` 表示 [`SidecarHandle::spawn`] 无法取得 job 对象，于是不带 job 对象
    /// 地启动了服务器：它仍能工作，但不再与本进程的生命周期绑定。
    /// [`SidecarHandle::guard_degradation`] 携带原因，且事发时同样的文本已写入 stderr。
    /// 这是该降级状态的状态接口——它没有任何一处是静默的。
    #[must_use]
    pub fn is_guarded(&self) -> bool {
        self.guard.is_some()
    }

    /// 子进程不在 job 对象中的原因；在 job 对象中时为 `None`。
    #[must_use]
    pub fn guard_degradation(&self) -> Option<&str> {
        self.degradation.as_deref()
    }

    /// 阻塞直到 `GET {base_url}/health` 返回 `200`，或启动超时到期。
    ///
    /// 探测每隔 [`HEALTH_POLL_INTERVAL`]（50 ms）执行一次，绝不忙等。
    /// **这个轮询循环是本 crate 中唯一允许读取墙钟的地方**——这里的
    /// [`std::time::Instant`] 只衡量子进程已经花了多久来启动；没有任何模拟状态、
    /// 游戏 tick 或模型请求时序依赖它。
    ///
    /// 报告两种失败形态，二者都以 [`SidecarError::NotReady`] 表示：
    ///
    /// * 进程仍然存活但保持静默时，超时到期；
    /// * 进程在应答之前就退出（对错误的 `-ngl`、不兼容的构建或缺失的 DLL 而言是常见情形）。
    ///
    /// 两种情况下 `detail` 都会引用服务器 stderr 日志的尾部，因此诊断信息就在错误本身里，
    /// 无需再去翻日志。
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
                    // 只有应答这个 200 的子进程仍是我们的，200 才算数：探测需要时间，
                    // 子进程可能在探测进行中死掉。一个从半开的内核缓冲区应答的死服务器，
                    // 或者一个在我们轮询期间抢占了端口的*其他*进程，都不是就绪的服务器。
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

    /// 构造“子进程已消失”的诊断信息，引用其 stderr 尾部。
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

    /// 子进程是否仍然存活。
    ///
    /// 使用 [`Child::try_wait`]，因此子进程一退出就会被回收，且绝不阻塞。
    /// 已被停止的 handle 返回 `false`。
    pub fn is_running(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// 终止子进程、子进程启动的一切，并等待子进程退出。
    ///
    /// 先杀掉子进程，再清空它的 job 对象：一个留下了工作进程（或包装脚本自己的子进程）
    /// 的服务器，绝不能挺过本应终结它的停止操作。丢弃 handle 时关闭 job 对象也会做
    /// 同样的事，但只在丢弃时才做；否则，一个在停止后仍让 handle 保持存活的调用方
    /// 就会继承这个泄漏。
    ///
    /// 设计上幂等：第二次调用返回
    /// [`SidecarError::AlreadyStopped`] 而不是 panic，因此一个在先前失败后防御性停止的
    /// 调用方是安全的。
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
                    // 子进程仍存活，我们不能把所有权从自己这里拿走：把它放回去，
                    // 好让本 handle（或其 `Drop`）能再试一次，而不是泄漏一个已无人引用、
                    // 仍在运行的服务器。`Child::drop` 既不杀也不等待，
                    // 因此在这里丢弃它会让进程成为孤儿。
                    self.child = Some(child);
                    return Err(SidecarError::Spawn {
                        detail: format!("could not terminate llama-server: {err}"),
                    });
                }
                match child.wait() {
                    Ok(_status) => self.terminate_tree(),
                    Err(err) => {
                        // 同理：无法回收的子进程仍归 handle 所有，
                        // 绝不被静默遗弃。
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

    /// 清空子进程所属的 job 对象，使其启动的一切都不会比它活得更久。
    ///
    /// 本 crate 无法终止的 job 对象会以 [`SidecarError::Spawn`] 报告
    /// （该枚举被冻结为四个变体，而未完全实现的关闭是拉起阶段的能力失败，
    /// 不是就绪问题）。
    ///
    /// 完全没有 job 对象的 handle——见 [`SidecarHandle::guard_degradation`]——返回
    /// `Ok`：没有东西可清空，子进程本身已被 [`SidecarHandle::stop`] 杀掉并回收，
    /// 在这里凭空造一个错误会让每一次对降级 handle 的停止都看起来像关闭失败。
    fn terminate_tree(&self) -> Result<(), SidecarError> {
        let Some(guard) = self.guard.as_ref() else {
            return Ok(());
        };
        guard.terminate_tree().map_err(|err| SidecarError::Spawn {
            detail: format!("could not terminate the process tree llama-server started: {err}"),
        })
    }

    /// 子进程的退出状态（若它已退出）。
    ///
    /// `try_wait` 出错意味着我们再也无法观察子进程；这种情况报告为“尚无退出状态”，
    /// 改由下一次真正的观察（一次失败的健康探测或超时）携带诊断信息。
    fn exit_status(&mut self) -> Option<ExitStatus> {
        self.child.as_mut()?.try_wait().unwrap_or_default()
    }
}

impl Drop for SidecarHandle {
    /// 在所有者忘记停止时停止子进程。绝不 panic：这里的 panic 会发生在
    /// 另一个 panic 正在展开时，从而导致进程中止。
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// 自 `started` 起的毫秒数，饱和处理而非 panic。
fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// `CREATE_NO_WINDOW`：不带自己的控制台窗口运行子进程。
///
/// 直接写明而不是从 crate 引入：为了一个常量，`windows` crate 会成为新的依赖。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 启动子进程；能取得 job 对象时就把它放进 kill-on-close 的 job 对象中。
///
/// 返回子进程、持有它的 guard（无保护运行时为 `None`），以及 guard 缺失的原因。
/// guard 是返回出去而不是留在本函数里，因为它必须与子进程活得一样长：job 对象
/// 随其最后一个 handle 消亡，而正是那次关闭在本进程消失时杀掉子进程。
/// 见 [`SidecarHandle`]。
///
/// job 对象在命令之前创建，因此“没有 guard”这件事一次性决定好，
/// 而不是在一次还得回滚的拉起之后才决定。
fn spawn_child(
    config: &SidecarConfig,
    working_directory: &Path,
    stdout_log: &Path,
    stderr_log: &Path,
) -> Result<(Child, Option<ProcessGuard>, Option<String>), SidecarError> {
    let guard = match ProcessGuard::new() {
        Ok(guard) => guard,
        Err(err) => {
            // 完全没有 job 对象。宁可无保护地启动服务器也不失败：
            // 一个能用但可能比本进程活得更久的模型，胜过一个没有模型的应用，
            // 而 `degradation` 让这一权衡可见。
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
            // job 对象存在，但无法把这个子进程交给它。guard 会杀掉并回收它未能
            // 取得所有权的子进程，所以只剩一件事要决定：是否无保护地启动它。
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

/// 在 `guard` 内启动 `command`，把窗口标志传入创建器。
///
/// 标志是*传入*而非设在命令上，因为 `creation_flags` 会赋值整个标志字：
/// `spawn_with_flags` 会把传入的标志与它自己的 `CREATE_SUSPENDED` 组合起来，
/// 所以事先设在命令上的标志会被抹掉，控制台窗口又会回来。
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

/// 在不带 job 对象的情况下启动 `command`：仅用于降级路径。
///
/// `guard_failure` 是使这一回退成为必要的 job 对象错误，它会被引用到启动错误中，
/// 从而一份报告就能同时呈现两个原因。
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

/// 构造子进程的命令，并打开它的日志文件。
///
/// `hidden` 要求在命令自身上设置 `CREATE_NO_WINDOW`，这只对 [`spawn_without_guard`]
/// 正确：它必须是 `spawn` 之前最后一次标志写入，而事实确实如此，因为调用方在本函数
/// 返回后立即 spawn。受 guard 保护的路径改为把同一标志传给 `spawn_with_flags`，
/// 并请求 `hidden = false`。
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

/// 当请求 `hidden` 时在 `command` 上设置 `CREATE_NO_WINDOW`；在其他情况下为空操作。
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

/// 没有 job 对象时 [`SidecarHandle::guard_degradation`] 所报告的内容。
fn unguarded_reason(server: &Path, err: &GuardError) -> String {
    format!(
        "could not put {} into the kill-on-close job object ({err}), so it was started without \
         one: if this process dies without stopping it, the server and everything it started will \
         keep running, and stopping it is the caller's job",
        server.display()
    )
}

/// 以有损 UTF-8 读取 `path` 的最后 `max_bytes`，并在末尾修剪。
///
/// 缺失或无法读取的日志以文本形式报告，而不是作为错误：这个字符串只会出现在
/// [`SidecarError::NotReady`] 的 detail 里，而一个连自己都描述不好的诊断
/// 比无用还糟。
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

/// 对 `host:port` 执行一次 `GET /health` 探测。
///
/// `Ok(())` 表示服务器应答了 `200`。其他一切结果——连接被拒、超时、无法解析的响应，
/// 或非 200 的状态码（例如 llama.cpp 仍在加载时返回的 `503`）——都会变成一个 `Err`，
/// 其文本会被引用到最终的 [`SidecarError::NotReady`] 中。
///
/// 基于裸 [`TcpStream`] 实现，是因为本 crate 的 `reqwest` 构建时未启用阻塞特性，
/// 也因为一个同步、少分配的探测正是轮询循环想要的。
fn probe_health(host: &str, port: u16, remaining: Duration) -> Result<(), String> {
    // 探测的每个阻塞步骤都以距启动截止时间剩余的时间为上限：一次活得比截止时间
    // 更久的探测会报告一个比调用方所配置更长的超时。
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

/// 连接到 `host:port` 解析出的第一个地址。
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

/// 从第一行 HTTP 响应中解析出状态码。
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
