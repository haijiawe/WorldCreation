//! 这个实验正是本 crate 的全部意义：一棵真实的三层
//! 进程树、对其属主执行真实的 `taskkill /F`，以及操作系统
//! 自己对「谁还在跑」的回答。
//!
//! 这里没有任何东西被 mock。`taskkill` 与用户或安装程序会用的
//! 是同一种强杀；`tasklist` 与 `任务管理器` 用的是同一个工具；
//! pid 来自进程自己。若观察与主张不符，测试就失败；它们会同时打印两边的 pid 与两边的
//! 观察结果，好让读者去核对记录，而不是相信一个绿
//! 点。
//!
//! # 阴性对照为何不是可选项
//!
//! 「孙进程后来不见了」是这类工作里最容易出现的假阳性：
//! 一个崩溃的 fixture、一个 exec 掉的 shell、一个发现 stdin 被关闭的子进程 ——
//! 它们看起来都与一个能工作的守卫一模一样。
//! `without_a_job_the_tree_outlives_its_owner` 用*同样的*代码构建*同样的*树，
//! 只是完全没有 job 对象，并断言其后代仍在运行。
//! 只有这两个测试成对才有意义；这也是 fixture 里存在 `--no-job`、
//! 而不是手工搭一棵树的原因。
//!
//! # 变异构建
//!
//! * `--features mutation-no-kill-on-close` 创建 job 对象但不设置该标志。
//!   守卫测试被替换为断言树*存活*的那个：**若树还是死了，
//!   那么杀掉它的从来就不是这个标志。
//! * `closing_the_job_handle_early_kills_the_tree_but_not_its_owner` 在属主仍活着时
//!   关闭句柄：树必须死，属主必须不死。
//!
//! 两个变异都是 cargo 特性或显式的 fixture 标志，因此它们
//! 多年之后仍可重跑，而不是变成一段关于某个曾经手工打过的补丁的
//! 文字。

#![cfg(windows)]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// 本次测试二进制旁边由 cargo 构建出的 fixture 可执行文件。
const FIXTURE: &str = env!("CARGO_BIN_EXE_process-guard-fixture");

/// 「树公布了它全部三个 pid」的上限。给得宽松：该值
/// 只用来给挂起设上界，它不是一项计时断言。
const START_TIMEOUT: Duration = Duration::from_secs(60);

/// 「内核完成收割 job 所持有的东西」的上限。关闭句柄
/// 是同步地杀进程，因此这里同样只是给挂起设上界。
const DIE_TIMEOUT: Duration = Duration::from_secs(10);

/// 一个存活进程必须仍然存在多久，阴性对照与各变异才算「它存活了」。
/// 比受守卫情形的实测杀进程延迟长三个数量级，
/// 又短到让测试套件保持可用。
const SURVIVE_DURATION: Duration = Duration::from_secs(3);

/// 一个正在运行的 fixture 进程，以及它到目前为止打印的协议行。
struct Experiment {
    root: Child,
    events: Receiver<String>,
    lines: Vec<String>,
    /// 本实验知道的每个 pid，供测试 panic 时善后使用。
    pids: Vec<u32>,
}

impl Experiment {
    fn launch(arguments: &[&str]) -> Self {
        let mut root = Command::new(FIXTURE)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("could not start the fixture {FIXTURE}: {error}"));

        let stdout = root.stdout.take().expect("the fixture's stdout was piped");
        let (sender, events) = mpsc::channel();
        // 一个读线程，因为只要有树里的任何进程持有管道，它就一直开着：
        // 在测试线程里读到 EOF 会一直阻塞到最后一个进程死去，
        // 而那正是被测量的东西。
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });

        Self {
            root,
            events,
            lines: Vec::new(),
            pids: Vec::new(),
        }
    }

    fn next_line(&mut self) -> String {
        match self.events.recv_timeout(START_TIMEOUT) {
            Ok(line) => {
                assert!(
                    !line.starts_with("FIXTURE-ERROR"),
                    "the fixture failed: {line}"
                );
                self.lines.push(line.clone());
                line
            }
            Err(error) => panic!(
                "the fixture printed nothing for {START_TIMEOUT:?} ({error}); \\
                 lines so far: {:?}",
                self.lines
            ),
        }
    }

    /// 阻塞直到 fixture 打印出一行等于 `needle` 的内容。
    ///
    /// 只有受守卫的测试会把协议推进到某一行，因此在不编译那个测试的
    /// 构建里（变异开关与 no-op 后端），这里是死代码。
    #[allow(dead_code)]
    fn wait_for(&mut self, needle: &str) -> String {
        loop {
            let line = self.next_line();
            if line == needle {
                return line;
            }
        }
    }
}

impl Drop for Experiment {
    /// 尽力而为，且绝不 panic：一个失败的测试不得
    /// 在这台机器上留下一个跑五分钟的 fixture。
    fn drop(&mut self) {
        for pid in self.pids.clone() {
            try_force_kill(pid);
        }
        let _ = self.root.kill();
        let _ = self.root.wait();
    }
}

/// 一棵完整的树：属主、它下面的两层，以及守卫在建树之前
/// 对自身作出的说明。
struct Tree {
    experiment: Experiment,
    /// fixture 进程本身：持有守卫并被杀掉的那个。
    owner: u32,
    /// 属主 spawn 并放进 job 的进程（任务书里的「孙进程」）。
    level2: u32,
    /// level2 随后 spawn 的进程，它只因继承而在 job 中 ——
    /// 正是任务书所问的第三层。
    level3: u32,
    /// 原始的 `ARMED=` 记号：`true`、`false` 或 `not-requested`。
    armed: String,
    attached: bool,
}

impl Tree {
    /// 启动 fixture 并等到每一层都公布了 pid，好让实验
    /// 从一棵完整构建的树开始，而不是从一场竞态开始。
    fn start(arguments: &[&str]) -> Self {
        let mut experiment = Experiment::launch(arguments);

        let mut owner = None;
        let mut level2 = None;
        let mut level3 = None;
        let mut armed = None;
        let mut attached = None;

        while owner.is_none()
            || level2.is_none()
            || level3.is_none()
            || armed.is_none()
            || attached.is_none()
        {
            let line = experiment.next_line();
            if let Some(rest) = line.strip_prefix("ROOT pid=") {
                owner = Some(parse_pid(rest, &line));
            } else if let Some(rest) = line.strip_prefix("CHILD pid=") {
                level2 = Some(parse_pid(rest, &line));
            } else if let Some(rest) = line.strip_prefix("ARMED=") {
                armed = Some(rest.to_owned());
            } else if let Some(rest) = line.strip_prefix("ATTACHED=") {
                attached = Some(rest == "true");
            } else if let Some((pid, depth)) = parse_announcement(&line) {
                if depth == 2 {
                    // 属主打印的 `CHILD pid=` 与 level2 自己的公告必须
                    // 一致：否则测试所杀的 pid 就不是它所认为的那个进程。
                    assert_eq!(
                        level2,
                        Some(pid),
                        "the owner reported a different pid for level2 than level2 announced: {line:?}"
                    );
                } else if depth == 1 {
                    level3 = Some(pid);
                }
            }
        }

        let mut tree = Self {
            owner: owner.expect("the owner announced itself"),
            level2: level2.expect("level2 was spawned"),
            level3: level3.expect("level3 was spawned"),
            armed: armed.expect("the owner reported whether the guard is armed"),
            attached: attached.expect("the owner reported whether it attached level2"),
            experiment,
        };
        tree.experiment
            .pids
            .extend([tree.owner, tree.level2, tree.level3]);
        tree
    }

    /// 一行包含全部 pid，用于 `verification.md` 中的记录。
    fn describe(&self) -> String {
        format!(
            "owner={} level2={} level3={} armed={} attached={}",
            self.owner, self.level2, self.level3, self.armed, self.attached
        )
    }
}

/// 解析协议行中的 `<digits>` 部分。
fn parse_pid(text: &str, line: &str) -> u32 {
    text.trim()
        .parse()
        .unwrap_or_else(|error| panic!("expected a pid in {line:?}: {error}"))
}

/// 解析 `pid=<n> depth=<d>`。
fn parse_announcement(line: &str) -> Option<(u32, u32)> {
    let rest = line.strip_prefix("pid=")?;
    let mut parts = rest.split_whitespace();
    let pid = parts.next()?.parse().ok()?;
    let depth = parts.next()?.strip_prefix("depth=")?.parse().ok()?;
    Some((pid, depth))
}

/// 操作系统是否仍然列出该 pid。
///
/// 用 `tasklist` 而不是句柄探测：句柄证明的是本进程能打开什么，
/// pid 证明的是系统仍在调度什么，而这里问的是
/// 后者。
fn is_alive(pid: u32) -> bool {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist ships with Windows");
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

/// 强行杀掉恰好一个进程，刻意不带 `/T`。
///
/// `/T` 会连后代一起杀，而那恰恰是被测量的东西：
/// 树必须因为 job 对象而死，而不是因为要求 `taskkill`
/// 去遍历它。返回工具自己的原话，用于记录。
fn force_kill(pid: u32) -> String {
    let output = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output()
        .expect("taskkill ships with Windows");
    assert!(
        output.status.success(),
        "taskkill /F /PID {pid} failed: exit {:?}, stdout={:?}, stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    format!(
        "taskkill /F /PID {pid} -> exit {:?}; stdout={:?} stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    )
}

/// 若进程仍在就强杀；仅用于善后。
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

/// 除非 `pid` 在 [`DIE_TIMEOUT`] 内消失，否则失败，并返回对应的
/// 记录行。
fn expect_gone(label: &str, pid: u32) -> String {
    match wait_until_gone(pid, DIE_TIMEOUT) {
        Some(elapsed) => format!("{label} pid={pid} was gone {elapsed:?} after the kill"),
        None => panic!(
            "{label} pid={pid} was still running {DIE_TIMEOUT:?} after its owner was force-killed; \
             the guard did not take the tree down"
        ),
    }
}

/// 除非 `pid` 在 [`SURVIVE_DURATION`] 之后仍在运行，否则失败。
fn expect_alive(label: &str, pid: u32) -> String {
    std::thread::sleep(SURVIVE_DURATION);
    assert!(
        is_alive(pid),
        "{label} pid={pid} was gone {SURVIVE_DURATION:?} after the kill, so the experiment proves \
         nothing about the guard"
    );
    format!("{label} pid={pid} was still running {SURVIVE_DURATION:?} after the kill")
}

/// 对照：同样的树、同样的构建方式，但完全没有 job 对象。
///
/// 若这个测试有一天开始以「后代死了」的方式通过，它旁边那个受守卫的测试
/// 就失去了意义，整个 crate 都需要重新审视。
#[test]
fn without_a_job_the_tree_outlives_its_owner() {
    let tree = Tree::start(&["--no-job"]);
    println!("control tree: {}", tree.describe());
    assert_eq!(tree.armed, "not-requested", "no guard was requested");
    assert!(!tree.attached, "nothing may be attached without a guard");
    assert!(
        is_alive(tree.level2) && is_alive(tree.level3),
        "the tree must be complete before the kill: {}",
        tree.describe()
    );

    println!("{}", force_kill(tree.owner));
    println!("{}", expect_gone("owner", tree.owner));

    let level2 = expect_alive("level2", tree.level2);
    let level3 = expect_alive("level3", tree.level3);
    println!("control result: {level2}; {level3}");
}

/// 主张：强杀属主会带走整棵受守卫的树。
#[cfg(all(
    not(feature = "mutation-no-kill-on-close"),
    not(feature = "force-noop-backend")
))]
#[test]
fn killing_the_owner_takes_the_whole_guarded_tree_down() {
    let tree = Tree::start(&[]);
    println!("guarded tree: {}", tree.describe());
    assert_eq!(
        tree.armed, "true",
        "the kernel must report kill-on-close as armed before the kill means anything"
    );
    assert!(tree.attached, "level2 must be in the job");
    assert!(
        is_alive(tree.level2) && is_alive(tree.level3),
        "the tree must be complete before the kill: {}",
        tree.describe()
    );

    println!("{}", force_kill(tree.owner));
    println!("{}", expect_gone("owner", tree.owner));
    let level2 = expect_gone("level2", tree.level2);
    let level3 = expect_gone("level3", tree.level3);
    println!("guarded result: {level2}; {level3}");
}

/// 变异 1，或诚实的 no-op 后端：在标志缺席（或完全没有 job
/// 对象）时，同样的树必须存活，这正是让上面那个受守卫的
/// 测试成为证据而非巧合的东西。
#[cfg(any(feature = "mutation-no-kill-on-close", feature = "force-noop-backend"))]
#[test]
fn with_the_flag_absent_the_tree_survives_its_owner() {
    let tree = Tree::start(&[]);
    println!("unprotected tree: {}", tree.describe());
    assert_ne!(
        tree.armed, "true",
        "this build must not report kill-on-close as armed"
    );
    assert!(
        is_alive(tree.level2) && is_alive(tree.level3),
        "the tree must be complete before the kill: {}",
        tree.describe()
    );

    println!("{}", force_kill(tree.owner));
    println!("{}", expect_gone("owner", tree.owner));

    let level2 = expect_alive("level2", tree.level2);
    let level3 = expect_alive("level3", tree.level3);
    println!("unprotected result: {level2}; {level3}");
}

/// 变异 2：在属主仍活着时关闭 job 句柄，必须立刻杀掉
/// 这棵树，并让属主安然无恙。
///
/// 这就是崩溃情形背后的机制，在没有崩溃的情况下被观察到：
/// 属主不是 job 成员，因此 job 消失不得波及它，而
/// 成员们必须在属主自己的代码毫无帮助的情况下死去。
#[cfg(all(
    not(feature = "mutation-no-kill-on-close"),
    not(feature = "force-noop-backend")
))]
#[test]
fn closing_the_job_handle_early_kills_the_tree_but_not_its_owner() {
    let mut tree = Tree::start(&["--close-job-early"]);
    println!("early-close tree: {}", tree.describe());
    assert_eq!(
        tree.armed, "true",
        "the flag must be armed for this mutation"
    );
    assert!(tree.attached, "level2 must be in the job");

    tree.experiment.wait_for("JOB-CLOSED");
    println!("the owner closed the job handle and is still running");

    assert!(
        is_alive(tree.owner),
        "the owner is not in the job, so closing the job must not kill it"
    );
    let level2 = expect_gone("level2", tree.level2);
    let level3 = expect_gone("level3", tree.level3);
    println!("early-close result: {level2}; {level3}");
}
