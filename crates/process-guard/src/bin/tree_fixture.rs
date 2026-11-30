//! 一个小的进程*树*，用来证明守卫在属主死亡时会做什么。
//!
//! 这是测试 fixture，不是产品二进制。`tests/process_tree.rs` 把它当作
//! 「属主」启动，读取它在 stdout 上公布的 pid，用 `taskkill /F` 强行杀掉
//! 一个祖先进程，然后向操作系统询问哪些进程还活着。
//! 这里的一切之所以存在，是为了让这个实验能从真实进程、真实 pid 上读出结论，
//! 而不是从 mock 上读出。
//!
//! # 它构建的树
//!
//! `owner（本进程） → level2 → level3`
//!
//! 刻意做成三层：一个只杀直接子进程的守卫仍能通过两层实验，
//! 而 sidecar 可以自由地再 spawn 自己的 worker。job 成员资格是继承的，
//! 因此 `level3` 之所以在 job 里，只是因为 `level2` 在 `level3` 被创建*之前*
//! 就在其中 —— 这也正是属主只有在把 `level2` 指派进 job 之后
//! 才发送 `GO` 的原因。
//!
//! # 传输协议
//!
//! 每行一个事件，写到 stdout，每条都立即刷新（测试通过管道读取，
//! 绝不能等缓冲区填满）：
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
//! # 四种启动方式
//!
//! * 不带标志：上文描述的默认属主（`Command::spawn`，然后
//!   `attach`）。
//! * `--via-guard`：同样的属主，但 level2 是通过
//!   [`ProcessGuard::spawn`] 创建的 —— 挂起、指派、恢复 —— 而不是
//!   先 spawn 再 attach。
//! * `--terminate-after-go`：属主在其树达到完整深度后调用 `terminate_tree()`，
//!   报告 `TERMINATED` 并继续活着，这样测试就能检查
//!   job 调用带走了哪些 pid、没带走哪些。
//! * `--immediate`：完全不是属主。它公布自己，并尽可能快地创建一个子进程，
//!   没有任何握手，这正是挂起机制必须把其
//!   关在 job 之内的那种行为。
//!
//! 之后每个进程都休眠 [`LIFETIME`]，只有测试会结束它：一个自己退出的
//! 进程会让阴性对照说谎。

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use process_guard::ProcessGuard;

/// 每个进程等待被杀的时间。比任何一次测试运行都长，
/// 又短到一个泄漏的 fixture 不会熬过开发者的耐心：测试会自行
/// 善后，这里只是兜底。
const LIFETIME: Duration = Duration::from_secs(300);

/// `EARLY-CLOSE` 与关闭句柄之间的宽限期，好让测试能在 job 消失
/// *之前*观察到树还活着。
const BEFORE_EARLY_CLOSE: Duration = Duration::from_millis(500);

/// `GO` 与 `terminate_tree()` 之间的宽限期，好让树以完整
/// 深度存在 —— 且它的 pid 已在前往测试的路上 —— 之后才被杀掉。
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

/// 读取 `--descendant <n>`（若存在）。
fn depth_argument(arguments: &[String]) -> Option<u32> {
    arguments
        .windows(2)
        .find(|pair| pair[0] == "--descendant")
        .and_then(|pair| pair[1].parse().ok())
}

/// 持有守卫的进程：spawn level2、把它放进 job，然后
/// 等待被强行杀掉（或被告知提前关闭 job）。
fn owner(arguments: &[String]) {
    // `--no-job` 是阴性对照：完全相同的树，由完全相同的
    // 代码构建，却任何地方都没有 job 对象。若没有它也照样死掉，
    // 这个实验就什么也没证明，而把这件事说出来的正是该对照。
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

    // level2 的命令，两条路径以相同方式构建，好让它们之间唯一的
    // 差别就是进程*如何*被创建。
    let mut command = Command::new(current_exe());
    command
        .args(["--descendant", "2"])
        // 进出都走管道：属主必须能告诉 level2 job 指派何时完成，
        // 而 level2 自己的输出又必须经由属主的 stdout 到达测试，
        // 这样一根管道就承载了整套协议。
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());

    // 刻意让它一直运行：这个子进程*就是*被测的那棵树，由测试来杀它。
    // 在这里等它，就等于等实验结束。
    #[allow(clippy::zombie_processes)]
    let mut child = match guard.as_ref() {
        // 本 crate 推荐的路径：level2 以挂起状态创建，在它不能运行时
        // 完成指派，然后恢复，因此它启动的任何东西都不可能位于
        // job 之外。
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
        // `ProcessGuard::spawn` 已经完成了指派，而且是在子进程能执行
        // 任何东西之前完成的，因此这里没有东西需要 attach。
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

    // 只有到这时 level2 才可以 spawn level3：job 成员资格在创建时
    // 继承，因此在指派之前创建的 level3 会生在 job 之外，
    // 并挺过一次本应带走它的杀进程操作。
    if let Some(mut go_ahead) = child.stdin.take() {
        let _ = writeln!(go_ahead, "go");
    }
    emit("GO");

    if terminates_after_go {
        let guard = guard
            .as_ref()
            .unwrap_or_else(|| fail("--terminate-after-go needs a job object"));
        // 先给树时间达到完整深度，这样测试此时已经记录了它
        // 之后要检查的每一个 pid。
        std::thread::sleep(BEFORE_TERMINATE);
        guard
            .terminate_tree()
            .unwrap_or_else(|error| fail(&format!("terminating the tree failed: {error}")));
        emit("TERMINATED");
    }

    if closes_early {
        // 变异 2：在属主仍然活着时关闭 job 句柄。
        // 属主不在 job 中（只有它的子进程在），因此属主必须存活，
        // 而它放进 job 的树必须死掉。
        std::thread::sleep(BEFORE_EARLY_CLOSE);
        emit("EARLY-CLOSE");
        // 在真实后端上这会关闭 job 句柄并杀掉整棵树；在
        // no-op 后端上 `Guard` 根本没有析构器，而这正是那个后端的
        // 全部含义，因此这里保留该调用并静音相关 lint。
        #[allow(clippy::drop_non_drop)]
        drop(guard);
        emit("JOB-CLOSED");
    }

    std::thread::sleep(LIFETIME);
}

/// 一个后代进程：公布自己，并且 —— 如果它是 level2 —— 在属主说 job 指派
/// 已完成之后创建 level3。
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
        // 同样的理由：level3 存在的意义是被 job 杀掉，而不是被等待。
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

/// 一个立刻去做「挂起机制必须防止」之事的进程。
///
/// `IN-JOB` 是它打印的第一行，早于它创建任何东西，因此
/// 读者能知道该进程在其第一条指令执行时是否*已经*在某个 job 中。
/// 这正是 `CREATE_SUSPENDED` + 指派 + 恢复所应具备的性质 ——
/// 也正是「`Command::spawn` 之后接 `attach`」不可能具备的：那条路径上的第一条指令
/// 早就执行过了。随后子进程在无握手、无延迟的情况下被创建，
/// 这就是所说的那个竞态。
fn immediate() {
    emit(&format!("IN-JOB={}", process_is_in_a_job()));
    emit(&format!("pid={} depth=2", std::process::id()));
    // 理由与本文件其它地方一致：孙进程存在的意义是被 job 杀掉，
    // 而不是被等待。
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

/// 本进程是否属于*任何* job 对象。
///
/// 空 job 句柄会向内核询问「本进程是否在任何 job 中」，这个问题
/// 一个进程可以在不知道 job 名字的情况下回答自己 ——
/// 而我们的 job 是刻意未命名的，因此这是唯一可行的问法。
fn process_is_in_a_job() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::JobObjects::IsProcessInJob;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let mut in_job: i32 = 0;
        // SAFETY: `GetCurrentProcess` 返回本进程的伪句柄，
        // 绝不能关闭（因此这里不关闭它）；`in_job` 是一个可写的
        // `BOOL`（即 `i32`），其生命周期长于该调用；空 job 句柄
        // 表示「任何 job」，正如 API 所记录的那样。两个句柄都是伪句柄，
        // 该调用只读取它们，且不保留其中任何一个。
        let ok = unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut in_job) };
        ok != 0 && in_job != 0
    }

    #[cfg(not(windows))]
    {
        // 这里不存在 job 对象，因此诚实的答案是「没有」，
        // 本 crate 的 no-op 后端也这么说。
        false
    }
}

/// 此刻正在运行的可执行文件。
fn current_exe() -> std::path::PathBuf {
    std::env::current_exe()
        .unwrap_or_else(|error| fail(&format!("locating this executable failed: {error}")))
}

/// 打印一行协议内容并刷新，好让管道后的读者立刻看到它。
fn emit(line: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

/// 在协议通道上报告失败并退出，好让正在等待 pid 的测试
/// 以一条解释失败，而不是超时。
fn fail(message: &str) -> ! {
    emit(&format!("FIXTURE-ERROR {message}"));
    std::process::exit(90);
}
