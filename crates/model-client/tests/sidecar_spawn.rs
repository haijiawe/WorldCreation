//! 真实的 `llama-server` 子进程：启动、argv 保真、健康检查超时、停止。
//!
//! 这里的一切都会启动一个真正的操作系统进程。唯一需要真实 `llama-server`
//! 二进制的那条测试用 `#[ignore]` 标记而不是跳过：常规运行不会计入它，而在
//! 未设置环境变量时显式运行它会以失败退出（契约 §4.8 禁止把跳过的检查当作
//! 结果上报）。
//!
//! 其余替身的作用在于：被测对象并非 `llama.cpp` 的参数解析器，而是
//! *子进程管道*：
//!
//! * 用 `rustc` 即时编译的录制器证明：带空格的模型路径会作为恰好一个参数
//!   到达（没有 shell，不会被重新拆分）；
//! * `pwsh` 是"永远不应答 `/health` 的服务器"的指定替身；它会拒绝 llama.cpp
//!   的开关并退出，从而覆盖提前退出分支；
//! * 一个改名后忽略这些开关的 `cmd.exe` 会向 stderr 写入标记后进入睡眠，
//!   用以覆盖真正的轮询超时场景：子进程保持存活且对网络保持沉默，因此可以
//!   通过子进程自己的话来检查超时诊断。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(windows)]
use std::sync::mpsc;
use std::time::{Duration, Instant};

use model_client::sidecar::{
    ENV_MODEL_PATH, ENV_SERVER_PATH, SidecarConfig, SidecarError, SidecarHandle,
};

/// 由 `cmd.exe` 替身写入其 stderr，这样就能检查超时是否引用了子进程自己的
/// 最后几句话，而不是一句笼统的套话。
#[cfg(windows)]
const STDERR_MARKER: &str = "SIDECAR-STDERR-MARKER";

/// 系统临时目录下的一个唯一目录，测试结束时删除。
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
        // 刚被终止的子进程可能短暂占用其工作目录，而几个 sleeper 测试正好把
        // 这个 scratch 目录当作工作目录。这里短暂重试，避免一次测试运行在临时
        // 目录里留下删不掉的目录；绝不在 drop 中 panic。
        for _ in 0..5 {
            if std::fs::remove_dir_all(&self.path).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// 在 `PATH` 上查找可执行文件，这样测试可以按程序名指定，而不必硬编码盘符。
fn find_on_path(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|directory| directory.join(exe))
        .find(|candidate| candidate.is_file())
}

/// 等待直到 `path` 可读取且包含 `needle`。
///
/// 用于让"子进程向 stderr 写入了内容"变得确定：这个等待有一个宽松的上限，
/// 只证明进程仍然存活，因此下游断言不依赖进程在繁忙机器上的启动速度。
#[cfg(windows)]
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

/// 当前没有进程监听的端口。
///
/// 绑定端口 0 再向操作系统询问它分配了哪个端口，是挑选空闲端口的唯一可靠方式；
/// 关闭监听器与服务器绑定该端口之间不可避免地存在竞态，所以调用方不做重试，
/// 一旦竞态真的发生，测试就直接明确失败。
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

/// 一个小程序：把自己的参数向量原子地写入其最后一个参数所指的文件，然后保持
/// 存活，以便观察 spawn 和 stop。
///
/// 它在测试时用 `rustc` 编译，而不是加进 crate：工作区使用 clippy 以
/// `-D warnings` 构建，而一个只负责回显 argv 的辅助二进制不该出现在模型客户端的
/// 公开面上。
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

/// 在 `directory` 内编译 [`RECORDER_SOURCE`] 并返回可执行文件路径。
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

/// 等待录制器发布其参数文件，然后按每行一个参数返回。
///
/// 录制器通过重命名来发布，因此文件一旦存在就是完整的；不存在需要解析的
/// 半写状态。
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

/// 操作系统是否仍持有该 id 对应的进程。
///
/// 仅限 Windows，只用于证明 `Drop` 确实回收了子进程：标准库没有可移植的查询
/// 方式，而启动 `tasklist` 比为一个断言引入依赖更便宜。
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
    // 可执行文件所在目录和模型所在目录都包含空格，这正是会让朴素引用处理
    // 出错的组合。
    let recorder = build_recorder(&scratch.child("recorder directory"));
    let model = scratch
        .child("model files")
        .join("llama-3.2-1b-instruct-q8_0.gguf");
    std::fs::create_dir_all(model.parent().expect("the model has a directory"))
        .expect("create the model directory");
    std::fs::write(&model, b"not really a model").expect("write the stand-in model");

    let arguments_out = scratch.child("recorded arguments.txt");
    let mut config = SidecarConfig::new(&recorder, &model);
    // 录制器写入其最后一个参数所指的文件。把这个路径放在 extra_args 里能让断言
    // 精确：录下的向量必须逐元素等于 to_args()，包括带空格的模型路径。
    config.extra_args = vec![arguments_out.display().to_string()];
    // 经过验证的空闲端口，绝不用默认的 18080：别的单元可能在那里监听着真实的
    // llama-server，而 spawn 会拒绝它无法独占的端口，这样测试就会因与参数引用
    // 毫无关系的原因失败。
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
    // 不用默认的 18080：别的 workspace 单元可能在该契约默认端口上运行真实的
    // 服务器，而环境里有个 `/health` 返回 200 会让这个"子进程在应答前就死掉"的
    // 测试因错误的原因变绿。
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
            // 超时触发时 pwsh 是否*已经*死掉，取决于机器启动进程的快慢，所以这里
            // 故意不断言提前退出的措辞：`wait_until_ready_reports_an_
            // immediate_exit_with_its_stderr` 用一个不可能赢过超时的替身覆盖了
            // 那个分支。这里断言的是诊断信息已被构建，而不是子进程输掉了竞态。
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
    // 用副本而不是系统二进制：子进程的工作目录会变成这个目录，而测试不该从
    // System32 里运行进程。
    let sleeper = scratch.child("silent directory").join("cmd.exe");
    std::fs::create_dir_all(sleeper.parent().expect("the copy has a directory"))
        .expect("create the stand-in directory");
    std::fs::copy(&system_cmd, &sleeper).expect("copy cmd.exe into the scratch directory");
    let model = scratch.child("stand-in.gguf");
    std::fs::write(&model, b"unused").expect("write the stand-in model");

    let mut config = SidecarConfig::new(&sleeper, &model);
    // cmd 忽略未知的 llama.cpp 开关，向 stderr 写入一行标记，然后在内建循环里
    // 空转，其存活时间超过超时时间，且从不打开监听套接字：这是一个在网络层面
    // 沉默、但在 stderr 上喧闹的存活子进程，因此可以通过子进程自己的话来检查
    // 超时诊断。
    //
    // 用内建循环而不是 `ping -n 30`：`ping` 会成为一个*孙进程*，杀掉 cmd 会让
    // 它继续运行 30 秒，并把这个替身目录当作工作目录（还会弄脏临时目录）。这里
    // 没有任何东西会比 handle 所拥有的那一个进程活得更久。
    config.extra_args = vec![
        "/c".to_owned(),
        format!("echo {STDERR_MARKER} 1>&2 & for /l %i in (1,1,10000000) do @rem"),
    ];
    // 故意用一个很短的超时：下面的断言针对的是*抵达*超时分支，这个很小的数值
    // 让测试运行时长与任何机器速度假设脱钩。上层的时间上限是防挂死保护，而不是
    // 延迟预算，因为繁忙的机器可能拉长任何墙钟时间。
    config.startup_timeout_ms = 400;
    // 经过验证的空闲端口，绝不用默认的 18080：别的单元可能在那里监听着真实的
    // llama-server，其 `/health` 返回 200 会在几毫秒内结束等待，让这个测试对着
    // 一个我们从没启动过的服务器做断言。
    config.port = unused_loopback_port();

    let logs = scratch.child("logs");
    let mut handle = SidecarHandle::spawn(&config, &logs).expect("the copy exists");
    assert!(
        handle.is_running(),
        "the sleeper must be alive before the wait starts"
    );
    // 等到替身真正写入了标记，这样后面的断言就不会仅因为繁忙机器启动 cmd.exe
    // 缓慢而失败：这是一个带有宽松上限的存活等待，不是延迟预算，它让测试的其余
    // 部分变得确定。
    wait_until_log_contains(handle.stderr_log(), STDERR_MARKER);

    let started = Instant::now();
    let error = handle
        .wait_until_ready()
        .expect_err("a live process that never listens cannot become ready");
    let observed = started.elapsed();

    // 断言的是上报的等待时长，而不是外层时钟：`wait_until_ready` 自己测量其
    // 截止时间，只有那个数字能声称启动超时被遵守。外层时钟涵盖的是为构建诊断而
    // 读取 stderr 尾部的耗时，它受字节数而非时间限制。
    let SidecarError::NotReady { waited_ms, detail } = &error else {
        panic!("expected NotReady, got {error:?}");
    };
    assert!(
        *waited_ms >= 300,
        "the 400 ms startup timeout must actually be waited out, but only {waited_ms} ms elapsed"
    );
    // 上限正是这条断言的关键：如果探测自身的连接和读取超时没有被截止时间前剩余的
    // 时间所封顶，它就会超出配置的超时一整个探测预算（在加上封顶之前，400 ms 的
    // 超时实测为 570 ms）。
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
    // 替身向 stderr 写入一行并以一个已知状态退出，因此 handle 必须察觉到死亡并
    // 引用子进程自己的话。没有与截止时间的竞态：一个立即退出的子进程在任何机器
    // 速度下都跑不赢 60 秒的启动超时。
    config.extra_args = vec![
        "/c".to_owned(),
        format!("echo {STDERR_MARKER} 1>&2 & exit /b 3"),
    ];
    config.startup_timeout_ms = 60_000;
    // 经过验证的空闲端口，绝不用默认的 18080：该端口上若有环境中的真实服务器，
    // 可能在察觉到死亡之前就应答了 `/health`。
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
    // 经过验证的空闲端口，绝不用默认的 18080：别的单元可能在那里监听着真实的
    // llama-server，而 spawn 会拒绝它无法独占的端口，这样测试还没来得及做它存在
    // 意义的 Drop 断言就先失败了。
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
    // 缺少环境变量不算通过：契约 §4.8 禁止把跳过的检查当作结果上报。这条测试被
    // `#[ignore]` 标记，所以常规运行根本不计算它；请用 `--ignored` 并在设置好
    // 变量的前提下显式运行它。如果有人不带变量显式运行，那就是配置错误，进程会
    // 以退出码 3 退出，而不是假装通过。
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
    // 仅用 CPU，这是本机测量时所用的配置：不假定存在 CUDA 设备，而错误的层数
    // 属于 llama.cpp 的问题，不是本模块的问题。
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

    // 已停止的监听器必须真正消失，而不只是没有引用了。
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

    // 充当"别人的 llama-server"：一个对每个请求都以 200 应答的套接字。在端口
    // 检查出现之前，sidecar 会把那个应答当作自己子进程的，于是一个存活但沉默的
    // 替身会在不到一毫秒内被报告为就绪。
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
                    // 应答前先读完请求：关闭一个还有未读输入的套接字会让 Windows
                    // 以 RST 应答，客户端于是看到的是重置而不是被测的 200。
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

    // 占位者确实应答 200。没有这一步，测试就无法证明陌生人的 200 会被拒绝。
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
    // `--host 0.0.0.0` 会把模型发布到整个网络，而 `sidecars/llama/manifest.json`
    // 承诺这永远不会发生。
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
    // 一个长时间的内建空转，确保探测开始时子进程一定还活着。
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

    // 一个"服务器"，它慢慢来才说 200：子进程死亡时探测仍在等待应答，这恰好是
    // 绝不能信任 200 的窗口。accept 通过一个 channel 上报，从而让 kill 排在探测
    // 连接之后——否则死亡可能落在两次探测之间，走到另一条同样正确的诊断分支。
    //
    // 在写出 200 之前先把请求读完，这不是多余的装饰。Windows 关闭一个接收缓冲区
    // 里仍有未读字节的套接字时是*中止式*关闭：它发送 RST 而不是 FIN，而重置会
    // 丢弃对端已经收到但尚未读取的一切。所以一个应答后不读取 GET 就丢弃套接字的
    // 假服务器会和探测发生竞态：探测逐字节读取状态行，当重置在最后一个字节被读取
    // 之前到达时，内核会丢弃它已经交付的 `HTTP/1.1 200 OK`。探测于是正确地报告
    // "no HTTP status line"，测试就针对它所断言的未就绪消息失败了，大约每八次运行
    // 出现一次。先读取请求让这成为一个行为良好的 HTTP 服务器，关闭也成为优雅的
    // FIN，于是响应每次都能完整到达。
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

    // 在探测进行中杀掉子进程：探测已连接并阻塞在读取上，而它等待的 200 会在
    // 1500 ms 后到达，仍远在 2000 ms 的读取超时之内。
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

/// 一个报告自己附着在哪个控制台的替身服务器。
///
/// `CREATE_NO_WINDOW` 没有 getter——`creation_flags` 直接赋值标志字，没有任何
/// 地方把它读回来——所以只能通过内核用它做了什么来检查这个标志。内核做了什么
/// 可以从控制台看出来：用 `CREATE_NO_WINDOW` 创建的子进程会获得自己的控制台，
/// 而不带该标志创建的子进程会继承创建者的控制台。`cmd.exe` 是唯一不需要调用
/// Win32 API 就能报告自己在哪个控制台上的程序，所以这个替身调用 `chcp` 并把
/// 答案重新发布出来。
///
/// 它把结果发布到其最后一个参数所指的文件，采用与 [`RECORDER_SOURCE`] 相同的
/// 先写后重命名方式：文件一旦存在就是完整的。
#[cfg(windows)]
const CONSOLE_PROBE_SOURCE: &str = r#"
use std::io::Write;
use std::process::{Command, Stdio};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .last()
        .cloned()
        .expect("the last argument must name the file to write");
    // `chcp` 回答的是本程序所附着的控制台，而子进程继承父进程的控制台，所以
    // 这个答案描述了整棵树。它自己的 stdout 是一个管道，因此答案会经由我们传回。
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

/// 在 `directory` 内编译 [`CONSOLE_PROBE_SOURCE`] 并返回其路径。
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

/// 本进程以普通方式启动的子进程所见到的控制台代码页。
///
/// 不带 `CREATE_NO_WINDOW` 的子进程会继承本进程的控制台，所以这就是本进程自己
/// 的控制台当前报告的值。当 `chcp` 无法运行或其答案无法解析时为 `None`。
#[cfg(windows)]
fn inherited_console_code_page() -> Option<u16> {
    let output = Command::new("cmd.exe").args(["/c", "chcp"]).output().ok()?;
    parse_console_code_page(&String::from_utf8_lossy(&output.stdout)).ok()
}

/// 设置本进程的控制台代码页，返回是否成功。
#[cfg(windows)]
fn set_console_code_page(code_page: u16) -> bool {
    Command::new("cmd.exe")
        .args(["/c", &format!("chcp {code_page}")])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// 测试结束时把本进程的控制台代码页恢复原状，无论是否发生 panic。
///
/// 这个控制台与启动测试运行的终端共享，所以一个改了它又中途失败的测试绝不能把
/// 改动留在那里。
#[cfg(windows)]
struct ConsoleCodePage(u16);

#[cfg(windows)]
impl Drop for ConsoleCodePage {
    fn drop(&mut self) {
        set_console_code_page(self.0);
    }
}

/// 从 `chcp` 输出或探测发布的结果中读出代码页。
///
/// 两者都把数字作为最后一段连续的 ASCII 数字携带——`chcp` 打印
/// "Active code page: 936"（会被本地化，所以不做前缀匹配），探测打印
/// `CONSOLE-CODE-PAGE:936`——因此同一个解析器能读这两者，而它们都不会意外匹配
/// 到对方的文本。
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

/// 通过生产路径启动控制台探测，并返回结果进程树运行所在控制台的代码页。
#[cfg(windows)]
fn sidecar_console_code_page(scratch: &Scratch, probe: &Path, label: &str) -> u16 {
    let model = scratch.child(&format!("model-{label}.gguf"));
    std::fs::write(&model, b"not really a model").expect("write the stand-in model");
    let answer_out = scratch.child(&format!("console answer {label}.txt"));

    let mut config = SidecarConfig::new(probe, &model);
    config.port = unused_loopback_port();
    // 探测写入其最后一个参数所指的文件，和录制器完全一样，因此答案是以原子方式
    // 到达的，而不是作为日志尾部。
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

/// 证明 `CREATE_NO_WINDOW` 仍然传到了进程创建者。
///
/// 无法把标志读回来，所以这里检查内核用它做了什么：用 `CREATE_NO_WINDOW` 创建
/// 的子进程运行在自己的控制台上，而没人动过的控制台报告系统默认值，而*本*进程
/// 的控制台可以被设成任何值。于是，改好我们自己的之后发现 sidecar 的控制台没有
/// 跟着变，就是一个正面观察：sidecar 没有附着在我们的控制台上——这正是控制台
/// 窗口作为其可见门面的那个属性。如果标志丢了，sidecar 就会待在我们的控制台上
/// 并报告这个测试刚设置的值。
///
/// 对照组与对象同样重要：普通启动的子进程必须报告被改过的值，否则"sidecar 不
/// 一样"也可能只是意味着代码页改动根本没生效。
#[cfg(windows)]
#[test]
fn a_spawned_sidecar_runs_on_its_own_console_not_on_ours() {
    let ours = inherited_console_code_page().expect("chcp reports this console's code page");
    let scratch = Scratch::new("console");
    let probe = build_console_probe(&scratch.child("console probe"));

    // 一个本测试从未动过的控制台所报告的值，通过与下面断言相同的 spawn 路径测量。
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
    // 从这里开始，包括 panic 在内的每条退出路径都会把控制台恢复原状。
    let _restore = ConsoleCodePage(ours);

    let control = inherited_console_code_page();
    let subject = sidecar_console_code_page(&scratch, &probe, "under test");

    if control != Some(probe_code_page) {
        // 普通子进程没看到本进程刚设置的值，说明本进程没有自己的控制台（它的
        // 控制台随 `chcp` 子进程一起消失了）——本测试要找的差异在这里不可能存在。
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

/// 只是第二道保险——上面那个行为测试才是证明。
///
/// `creation_flags` 会覆盖整个标志字且没有 getter，所以标志必须交给
/// `spawn_with_flags`，而不能设在传给该调用的 command 上：事先设置好的标志会
/// 被静默抹掉。
#[test]
fn the_sidecar_hands_the_window_flag_to_the_job_object_spawn() {
    let source = include_str!("../src/sidecar/handle.rs");
    assert!(
        source.contains("spawn_with_flags(command, CREATE_NO_WINDOW)"),
        "the guard must receive CREATE_NO_WINDOW as an argument, not through the command"
    );
}
