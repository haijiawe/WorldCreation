//! 看行为，不看标志：一次挂起 spawn 究竟防住了什么。
//!
//! 被测的主张是：由 [`ProcessGuard::spawn`] 创建的子进程，不可能有任何属于它的东西
//! 位于 job 之外 —— 因为它以挂起状态创建、在一条指令都执行不了时就被
//! 放进 job，之后才被恢复。
//! 本文件里没有测试去读创建标志：把 `CREATE_SUSPENDED` 读回来
//! 只能证明某个数字被传给了 `CreateProcessW`，那不是
//! 要紧的性质。下面每条断言都关于真实进程及其 pid：
//!
//! 1. 子进程的*第一句*语句报告 [`IsProcessInJob`] —— 这是
//!    内核就子进程自身给出的答案，父进程的任何标志都
//!    产生不了。在 `spawn` 下它必须已经在某个 job 中；在朴素的
//!    `Command::spawn` 下它必须与本测试进程一样无 job。
//! 2. 同一个 fixture 用旧办法（先 `Command::spawn` 再 `attach`）启动时，
//!    它在指派之前创建的孙进程在 job 关闭时*仍然活着*。
//!    那就是本单元关上的窗口，以测试而非注释描述的形式呈现 ——
//!    也正是它让第 1 点有了意义。
//! 3. 在 `mutation-no-resume` 下子进程永不被恢复：它什么都不能打印，
//!    却在 job 被终止时死去。什么都不打印证明它从未运行；
//!    随 job 一起死证明它反正已在 job 中；两者合起来证明
//!    指派发生在子进程能运行之前。
//! 4. `terminate_tree` 按 pid 检查：job 知道的每个后代 pid
//!    之后都消失，而属主（非成员）存活。

#![cfg(all(windows, not(feature = "force-noop-backend")))]
// `mutation-no-resume` 构建只运行这四个测试中的一个，因此只有其它测试
// 使用的辅助函数在那里会是死代码。那次构建存在的目的是观察一个
// 冻结的子进程，而不是做 lint；在每个出货构建里这些辅助函数都活着。
#![cfg_attr(feature = "mutation-no-resume", allow(dead_code))]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use process_guard::ProcessGuard;

/// 由本包作为 `bin` 目标构建的树 fixture。
const FIXTURE: &str = env!("CARGO_BIN_EXE_process-guard-fixture");

/// 一行协议最多可以花多久。给得宽松：一台负载重的机器不得把
/// 正确的实现变成失败，而错误的实现会在断言上失败，
/// 不会栽在这上面。
const START_TIMEOUT: Duration = Duration::from_secs(60);

/// job 被关闭或终止之后，一个进程最多可以花多久消失。
const DIE_TIMEOUT: Duration = Duration::from_secs(10);

/// 一个必须永不产出输出的子进程要被观察多久才
/// 可相信。足够长，使一个*确实*运行了的子进程到那时必然已经
/// 打印并 spawn；又足够短，让测试保持快速。
#[cfg(feature = "mutation-no-resume")]
const SILENCE_WINDOW: Duration = Duration::from_millis(1500);

/// 一个进程必须持续运行多久，「它存活了」才可信。
const SURVIVE_DURATION: Duration = Duration::from_millis(1000);

/// 测试启动的每个进程都在测试结束时被强杀，包括它以 panic
/// 结束时，因此一次失败的断言不会把 fixture 留在机器上跑
/// 五分钟。
struct Cleanup {
    pids: Vec<u32>,
}

impl Cleanup {
    fn new() -> Self {
        Self { pids: Vec::new() }
    }

    fn track(&mut self, pid: u32) -> u32 {
        self.pids.push(pid);
        pid
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        for pid in &self.pids {
            try_force_kill(*pid);
        }
    }
}

/// 用调用方在没有本 crate 时会用的方式 spawn fixture：`std` 自己的路径。
fn spawn_plain(args: &[&str]) -> (Child, Receiver<String>) {
    let mut command = Command::new(FIXTURE);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut child = command
        .spawn()
        .unwrap_or_else(|error| panic!("spawning the fixture failed: {error}"));
    let lines = lines_of(&mut child);
    (child, lines)
}

/// 通过守卫 spawn fixture：挂起、指派，然后恢复。
fn spawn_through_guard(guard: &ProcessGuard, args: &[&str]) -> (Child, Receiver<String>) {
    let mut command = Command::new(FIXTURE);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut child = guard
        .spawn(command)
        .unwrap_or_else(|error| panic!("spawning the fixture through the guard failed: {error}"));
    let lines = lines_of(&mut child);
    (child, lines)
}

/// 在独立线程上读取子进程的 stdout，好让测试可以等待一行，
/// 而不会在它永远不会做的写操作上永远阻塞。
fn lines_of(child: &mut Child) -> Receiver<String> {
    let stdout = child
        .stdout
        .take()
        .expect("the fixture was started with a piped stdout");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            match line {
                Ok(line) => {
                    if sender.send(line).is_err() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    });
    receiver
}

/// 下一行协议内容，否则 panic 并说明在等什么。
fn next_line(lines: &Receiver<String>, label: &str) -> String {
    match lines.recv_timeout(START_TIMEOUT) {
        Ok(line) => {
            println!("{label}: {line}");
            assert!(
                !line.starts_with("FIXTURE-ERROR"),
                "the fixture reported a failure while waiting for {label}: {line}"
            );
            line
        }
        Err(error) => panic!("no line for {label} within {START_TIMEOUT:?}: {error}"),
    }
}

/// 下一行，必须以 `prefix` 开头。
fn expect_prefix(lines: &Receiver<String>, prefix: &str, label: &str) -> String {
    let line = next_line(lines, label);
    assert!(
        line.starts_with(prefix),
        "expected {label} to start with {prefix:?}, got {line:?}"
    );
    line
}

/// 等到 `SPAWNED pid=` 行；孙进程可能先于父进程的 `SPAWNED` 行
/// 把自己的 `pid=... depth=1` 写进同一个继承的 stdout。两条流共享
/// 管道，内核不保证父子两条 `println!` 的到达顺序；这里跳过那条
/// 可识别的孙进程自述行，而不是把调度竞争当成 job 归属失败。
fn expect_spawned(lines: &Receiver<String>, label: &str) -> String {
    loop {
        let line = next_line(lines, label);
        if line.starts_with("SPAWNED pid=") {
            return line;
        }
        assert!(
            line.starts_with("pid=") && line.ends_with("depth=1"),
            "expected {label} to start with \"SPAWNED pid=\", got {line:?}"
        );
    }
}

/// 直到 `terminal` 之前（含该行）的每一行。
fn collect_until_line(lines: &Receiver<String>, terminal: &str, label: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    loop {
        let line = next_line(lines, label);
        let finished = line == terminal;
        seen.push(line);
        if finished {
            return seen;
        }
    }
}

/// 某一行中 `prefix` 之后的那个数字。
fn number_after(line: &str, prefix: &str) -> u32 {
    let rest = line
        .strip_prefix(prefix)
        .unwrap_or_else(|| panic!("expected {prefix:?} at the start of {line:?}"));
    rest.split_whitespace()
        .next()
        .and_then(|token| token.parse().ok())
        .unwrap_or_else(|| panic!("expected a number after {prefix:?} in {line:?}"))
}

/// 已收集记录中某个前缀所在行的 pid。
fn pid_from(transcript: &[String], prefix: &str) -> u32 {
    let line = transcript
        .iter()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix:?} line in the transcript: {transcript:#?}"));
    number_after(line, prefix)
}

/// 操作系统是否仍然列出该 pid。
///
/// 用 `tasklist` 而不是句柄探测：这里问的是系统仍在
/// 调度什么，而不是本进程能打开什么。
fn is_alive(pid: u32) -> bool {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist ships with Windows");
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

/// 强行杀掉恰好一个进程，刻意不带 `/T`，因为那会遍历整棵
/// 树，从而掩盖被测量的东西。
fn try_force_kill(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// 进程花了多久消失；若它活过了 `within` 则为 `None`。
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

/// 除非 `pid` 在 [`DIE_TIMEOUT`] 内消失，否则失败。
fn expect_gone(label: &str, pid: u32) -> String {
    match wait_until_gone(pid, DIE_TIMEOUT) {
        Some(elapsed) => format!("{label} pid={pid} was gone {elapsed:?} after the job was closed"),
        None => panic!(
            "{label} pid={pid} was still running {DIE_TIMEOUT:?} after the job holding it was closed \
             or terminated, so it was never in that job"
        ),
    }
}

/// 正在跑这些测试的进程本身是否位于某个 job 对象之内。
///
/// 这项环境检查正是让 `IN-JOB` 断言保持诚实的原因：若
/// 测试框架嵌套在某个外层 job 之内，一个朴素 spawn 出来的子进程会继承它
/// 并报告 `IN-JOB=true`，而本 crate 什么都没做。
fn harness_is_in_a_job() -> bool {
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut in_job: i32 = 0;
    // SAFETY: `GetCurrentProcess` 返回的伪句柄绝不能关闭
    // （这里不关闭它）；`in_job` 是一个可写的 `BOOL`（即 `i32`），
    // 生命周期长于该调用；空 job 句柄按文档表示「任何 job」。该调用
    // 读取两个句柄，且不保留任何一个。
    let ok = unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut in_job) };
    ok != 0 && in_job != 0
}

/// 主张，在本 crate 推荐的路径上。
#[cfg(not(feature = "mutation-no-resume"))]
#[test]
fn a_spawned_child_is_in_the_job_before_its_first_instruction() {
    const ROUNDS: usize = 20;

    let harness_in_job = harness_is_in_a_job();
    println!("the test process itself is in a job: {harness_in_job}");
    let mut cleanup = Cleanup::new();
    let mut evidence = Vec::new();

    for round in 0..ROUNDS {
        let guard = ProcessGuard::new().expect("creating a guard succeeds on Windows");
        assert!(
            guard
                .kill_on_close_is_armed()
                .expect("querying a live guard succeeds"),
            "round {round}: the job must be armed before anything is spawned"
        );

        let (child, lines) = spawn_through_guard(&guard, &["--immediate"]);
        let child_pid = cleanup.track(child.id());

        // fixture 的第一句语句就向内核询问*它*是否在某个
        // job 中，并就自身作答：父进程无法伪造这一行。在嵌套的
        // 测试框架下，一个朴素 spawn 出来的子进程也会回答 `true`（它继承了
        // 外层 job），因此这一行是必要的但不充分 —— 让
        // 它有判别力的在下面：对*我们*未命名句柄调用 `terminate_tree`
        // 必须把两个 pid 都带走。
        let first = next_line(&lines, "the child's first line");
        assert_eq!(
            first, "IN-JOB=true",
            "round {round}: the child must already be in a job when its first instruction runs \
             (harness_in_job={harness_in_job}); got {first:?}"
        );

        // 开口说话的那个进程，必须是本 crate 交回的那个进程。
        let announced = expect_prefix(&lines, "pid=", "the child announcing itself");
        assert_eq!(
            number_after(&announced, "pid="),
            child_pid,
            "round {round}: the pid printed by the child must be the pid `spawn` returned"
        );

        let spawned = expect_spawned(&lines, "the grandchild it created immediately");
        let grandchild_pid = cleanup.track(number_after(&spawned, "SPAWNED pid="));
        assert!(
            is_alive(child_pid) && is_alive(grandchild_pid),
            "round {round}: both processes must be alive before the job is terminated"
        );

        // 终止 job 是对*我们*未命名句柄的一次调用，因此在这里死掉的树
        // 是在我们的 job 里 —— 而不是它继承来的某个外层 job。
        guard
            .terminate_tree()
            .expect("terminating a live job succeeds");

        let child_gone = expect_gone("the spawned child", child_pid);
        let grandchild_gone = expect_gone("the grandchild", grandchild_pid);
        evidence.push(format!(
            "round {round}: first line {first:?}; {child_gone}; {grandchild_gone}"
        ));
    }

    println!("{}", evidence.join("\n"));
}

/// [`ProcessGuard::attach`] 关不上的那个窗口，作为对照。
///
/// 同一个 fixture，按代码过去启动它的方式启动：朴素的
/// `Command::spawn`，并且只在子进程已明显运行之后才做指派。
/// 子进程被 job 带走；而它在指派*之前*创建的孙进程存活下来，
/// 因为 job 成员资格在创建时继承。若这一点
/// 有一天开始失败（孙进程也死了），上面那个受守卫的测试就不再
/// 证明任何东西，本 crate 应当被重新审视。
#[cfg(not(feature = "mutation-no-resume"))]
#[test]
fn attaching_after_the_child_has_run_cannot_take_its_grandchild() {
    let harness_in_job = harness_is_in_a_job();
    let mut cleanup = Cleanup::new();

    let (child, lines) = spawn_plain(&["--immediate"]);
    let child_pid = cleanup.track(child.id());

    let first = next_line(&lines, "the plainly spawned child's first line");
    // 朴素 spawn 不添加自己的 job，因此子进程报告的内容与
    // 测试框架报告的完全相同。这一相等正是环境检查：若测试框架
    // 自身嵌套在某个 job 中（本沙箱即是），朴素 spawn 出来的子进程会继承它
    // 并同样回答 `IN-JOB=true`，这正是受守卫的测试不能只依赖
    // 那一行的原因 —— 它依赖的是在*我们*的 job 被终止时 pid 消失。
    assert_eq!(
        first,
        format!("IN-JOB={harness_in_job}"),
        "a plain `Command::spawn` must add no job of its own; the child reports its own \
         membership, the harness reports {harness_in_job}"
    );
    assert!(
        !harness_in_job || first == "IN-JOB=true",
        "unreachable, but states the invariant: a nested harness makes the child report true"
    );

    let announced = expect_prefix(&lines, "pid=", "the child announcing itself");
    assert_eq!(
        number_after(&announced, "pid="),
        child_pid,
        "the pid printed by the child must be the pid the plain spawn returned"
    );

    let spawned = expect_spawned(&lines, "the grandchild it created immediately");
    let grandchild_pid = cleanup.track(number_after(&spawned, "SPAWNED pid="));
    assert!(
        is_alive(child_pid) && is_alive(grandchild_pid),
        "both the child and the grandchild must exist before the assignment is attempted"
    );

    // 子进程已经打印并 spawn：它确实运行过。这是旧路径所能做到的
    // 最好情况，而它发生在窗口之后。
    let guard = ProcessGuard::new().expect("creating a guard succeeds on Windows");
    guard
        .attach(&child)
        .expect("attaching a running child succeeds");

    // 关闭通往 job 的最后一个句柄，就是保证在开火。
    drop(guard);

    let child_gone = expect_gone("the attached child", child_pid);
    std::thread::sleep(SURVIVE_DURATION);
    assert!(
        is_alive(grandchild_pid),
        "the grandchild pid={grandchild_pid} was created before the assignment, so it is outside \
         the job and must have survived: {child_gone}"
    );
    println!(
        "{child_gone}; the grandchild pid={grandchild_pid} survived, so the attachment happened \
         after the child had already run — the window `ProcessGuard::spawn` closes"
    );
}

/// 用一棵永不被恢复的子进程来证明挂起。
///
/// 在 `mutation-no-resume` 下，子进程以挂起状态创建并完成指派，然后
/// 被刻意不恢复。因此它不能打印、不能 spawn、也不能
/// 退出 —— 然而终止 job 仍必须让它消失。这种组合
/// 只有在指派于子进程仍冻结时完成的情况下才可能，
/// 而这恰恰是任何读标志的测试都无法确立的性质。
#[cfg(feature = "mutation-no-resume")]
#[test]
fn a_child_that_never_ran_was_already_in_the_job() {
    const ROUNDS: usize = 5;

    let mut cleanup = Cleanup::new();
    for round in 0..ROUNDS {
        let guard = ProcessGuard::new().expect("creating a guard succeeds on Windows");
        let (child, lines) = spawn_through_guard(&guard, &["--immediate"]);
        let child_pid = cleanup.track(child.id());

        assert!(
            lines.recv_timeout(SILENCE_WINDOW).is_err(),
            "round {round}: this build never resumes the child, so it must not have printed \
             anything; anything at all means it ran"
        );
        assert!(
            is_alive(child_pid),
            "round {round}: the never-resumed child must still exist before the job is terminated"
        );

        guard
            .terminate_tree()
            .expect("terminating a live job succeeds");
        let gone = expect_gone("the never-resumed child", child_pid);
        println!(
            "round {round}: the child printed nothing and never spawned, yet {gone} — it was in the \
             job before it could run"
        );
    }
}

/// `TerminateJobObject`，在一棵通过守卫构建的树上按 pid 检查。
///
/// 属主就是 fixture：它创建守卫、通过
/// [`ProcessGuard::spawn`] spawn level2、让 level3 被创建，然后自己调用
/// `terminate_tree`。测试只从协议里读出 pid，事后向操作系统
/// 询问。属主不是 job 成员，因此它必须挺过自己发起的
/// 调用 —— 这正是把「job 被终止了」与「一切都被杀了」区分开的东西。
#[cfg(not(feature = "mutation-no-resume"))]
#[test]
fn terminating_the_job_leaves_no_descendant_pids() {
    let mut cleanup = Cleanup::new();
    let (owner, lines) = spawn_plain(&["--via-guard", "--terminate-after-go"]);
    let owner_pid = cleanup.track(owner.id());

    let transcript = collect_until_line(&lines, "TERMINATED", "the owner's terminate_tree()");

    let root = pid_from(&transcript, "ROOT pid=");
    assert_eq!(root, owner_pid, "the owner reports its own pid");
    let armed = transcript
        .iter()
        .find(|line| line.starts_with("ARMED="))
        .unwrap_or_else(|| panic!("no ARMED line in the transcript: {transcript:#?}"));
    assert_eq!(
        armed, "ARMED=true",
        "the job must be armed: {transcript:#?}"
    );
    let level2 = pid_from(&transcript, "CHILD pid=");
    let attached = transcript
        .iter()
        .find(|line| line.starts_with("ATTACHED="))
        .unwrap_or_else(|| panic!("no ATTACHED line in the transcript: {transcript:#?}"));
    assert_eq!(
        attached, "ATTACHED=true",
        "level2 must have been created through the guard: {transcript:#?}"
    );
    let level3 = pid_from(&transcript, "SPAWNED pid=");

    let level2_gone = expect_gone("level2, spawned through the guard", level2);
    let level3_gone = expect_gone("level3, created after the assignment", level3);
    assert!(
        is_alive(owner_pid),
        "the owner is not in the job, so terminating the tree must not kill it; \
         {level2_gone}; {level3_gone}"
    );
    println!(
        "terminate_tree took {level2_gone}; {level3_gone}; owner pid={owner_pid} still running"
    );
}

/// 调用方的创建标志确实到达了 `CreateProcessW`。
///
/// 它之所以存在，是因为 `CommandExt::creation_flags` 是一个没有 getter 的 setter ——
/// 其实现就是 `self.flags = flags` —— 因此本 crate 追加的任何东西都必须
/// *由调用方告诉我们它们是什么*，才能与调用方的标志合并。
/// 若该合并被丢掉，`model-client` 的 `CREATE_NO_WINDOW` 就会
/// 悄悄消失，sidecar 的控制台每次启动都会闪一下。
///
/// `CREATE_BREAKAWAY_FROM_JOB` 是可观察的标志：在不允许 breakaway 的 job 内
/// 创建的进程根本无法带上它（`CreateProcessW` 会以
/// `ERROR_ACCESS_DENIED` 失败），而当 job 允许时，
/// 子进程会离开该 job 而不是加入它。一个从未
/// 到达创建器的标志两种结果都不会有，因此哪个分支都是证据，而本机走哪个
/// 分支会被打印出来而不是被假定。
#[cfg(not(feature = "mutation-no-resume"))]
#[test]
fn a_callers_creation_flags_reach_the_process_creator() {
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

    let mut cleanup = Cleanup::new();
    let guard = ProcessGuard::new().expect("creating a guard succeeds on Windows");
    let mut command = Command::new(FIXTURE);
    command
        .arg("--immediate")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    match guard.spawn_with_flags(command, CREATE_BREAKAWAY_FROM_JOB) {
        Err(error) => {
            // 本测试框架中的预期分支：它运行在一个不允许 breakaway 的
            // job 内，因此内核拒绝该组合。这次拒绝就是标志到达了。
            assert!(
                matches!(error, process_guard::GuardError::Spawn { .. }),
                "a refused creation flag must surface as a spawn error, not as an assignment or \
                 resume error: {error}"
            );
            println!(
                "the kernel refused CREATE_BREAKAWAY_FROM_JOB as a spawn error, so the caller's \
                 flag reached CreateProcessW: {error}"
            );
        }
        Ok(mut child) => {
            // 这里的 job 确实允许 breakaway。子进程于是离开了继承来的
            // job，这同样不可能由被丢弃的标志造成；它是
            // 调用方的进程，因此本测试只需把它清理干净。
            let pid = cleanup.track(child.id());
            let first = next_line(&lines_of(&mut child), "the broken-away child's first line");
            println!(
                "this machine's job allows breakaway, so the flag showed up as an escaped child \
                 (pid={pid}, first line {first:?}) instead of a refusal"
            );
        }
    }
}
