//! 一棵活不过其创建者的子进程树。
//!
//! 产品把 `llama-server` 作为 sidecar 启动。如果宿主进程没做清理就死了 —— 崩溃、
//! `taskkill /F`、调试器停止、一次只杀属主的电源转换 —— sidecar 以及 sidecar 派生的一切仍
//! 在运行：它们占着端口、模型映射和数百 MB 内存，直到有人注意到。「杀掉子进程」并不够，
//! 因为子进程可能还有自己的子进程（fork 出 worker 的服务器、exec 真实二进制的包装器）。
//!
//! Windows 内核里恰好有这个机制：带 [`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`] 的 **job
//! 对象**。job 中最后一个句柄一关闭，job 里的每个进程就立刻死亡。当属主被强杀时，内核替
//! 它关闭句柄，于是 job 关闭、整棵树死亡 —— 不需要将死进程配合，也不依赖一个永远不会执行
//! 的 `Drop`。
//!
//! ```no_run
//! use std::process::Command;
//! use process_guard::ProcessGuard;
//!
//! let guard = ProcessGuard::new()?;
//! let child = guard.spawn(Command::new("llama-server"))?;
//! // 从此以后，杀掉*这个*进程就会杀掉 `child` 以及 `child` 启动的每个进程，
//! // 即使本进程的 `Drop` 里什么都不跑。
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # 本平台能做出这个承诺；大多数平台不能
//!
//! 该保证只在 Windows 意义上成立，因为只有 Windows 拥有具备这些语义的内核对象。在其他
//! 每个平台上，本 crate 都编译成一份空实现：[`ProcessGuard::new`] 成功，
//! [`ProcessGuard::spawn`] 与 [`ProcessGuard::attach`] 接受子进程，但**没有任何东西受到
//! 保护** —— 那里的 [`PLATFORM_GUARDS_ON_CLOSE`] 是 `false`，
//! [`ProcessGuard::kill_on_close_is_armed`] 也回答 `false`，于是调用方能分辨出差别，
//! 而不是去相信一句文档注释。这个空操作不是「缺失功能」的桩：它就是诚实的答案，被写下
//! 来，好让在这种平台上构建的产物不会悄悄声称自己拥有并不存在的保护。
//!
//! # `unsafe` 只住在这里，别处没有
//!
//! `docs/dependency-rules.json` 单独给这一个 crate 开了一个模块条目；工作区里其他每个 crate
//! 都是 `#![forbid(unsafe_code)]`，那是一个编译期承诺。[`CreateJobObjectW`] 及其四个
//! job 对象同伴，以及旁边的线程快照与恢复调用都是 C 函数，所以*总得有地方*去不安全地调用
//! 它们；把这件事放进一个只持有一个句柄的库（而不是放进 `#![forbid(unsafe_code)]` 且必须
//! 保持如此的 `model-client`），能让 unsafe 面只有一个文件那么宽。在本 crate 中：
//!
//! * 每个 `unsafe` 块都带一条 `// SAFETY:` 注释，写明它所依赖的不变量，且没有一个是
//!   `unsafe fn`，所以调用方不会为一个它看不见的前置条件背锅；
//! * 跨过边界的值只有本 crate 自己持有的句柄 —— 守卫存活期间的那个 job `HANDLE`（由 `Drop`
//!   恰好关闭一次），以及在同一函数内开、同一函数内关的线程与快照 `HANDLE` —— 外加一个
//!   借用来的 `&Child`；
//! * [`ProcessGuard::spawn`] 接收 [`std::process::Command`] 并交回真正的
//!   [`std::process::Child`]，而 [`ProcessGuard::attach`] 接收 [`std::process::Child`]
//!   而不是裸句柄或 pid，因此调用方无法传入一个它并不拥有的句柄，也无法与一个已被操作系统
//!   回收复用的 pid 竞争。这正是这层包装的全部意义：`spawn(command)` 与 `attach(&Child)`
//!   是安全的，`resume(pid)` 则不安全，类型系统强制这个差别。
//!
//! # 本 crate 不修复什么
//!
//! [`ProcessGuard::spawn`] 关掉了过去存在于 `Command::spawn` 与赋值之间的那个窗口：子进程
//! 以挂起状态（`CREATE_SUSPENDED`）创建，在它一条指令都执行不了的时候被放进 job，之后才用
//! `ResumeThread` 恢复。因此它启动的任何东西都不可能在 job 之外存在 —— 是一个挂起状态、
//! 而不是某个标志位，构成了「立刻派生子进程的子进程」必须越过的关卡。
//!
//! [`ProcessGuard::attach`] 仍为不是本 crate 启动的进程保留，而它*无法*关掉那个窗口：
//! 它拿到的子进程已经在运行，因此子进程在赋值之前启动的任何东西都留在 job 之外。
//! `tests/suspended_spawn.rs` 保留了一个恰好演示这一差别的用例，所以这个剩余缺口是被测过的
//! 性质，而不是一句注释。
//!
//! 仍未覆盖、并已在 `jobs/JOB-0015-process-guard/verification.md` 中如实列出的：在会话 0 中
//! 启动的进程（所有实验都在交互式会话中运行）；job 级的内存、CPU 与进程数上限（本 crate 只
//! 设置 kill-on-close）；深于已实测的三级进程树；以及任何没有 job 对象的平台，在那里整个
//! crate 是一份诚实的空操作。

#![deny(missing_docs)]
#![deny(missing_debug_implementations)]
#![forbid(unsafe_op_in_unsafe_fn)]
// 刻意**不**用 `#![forbid(unsafe_code)]`：本 crate 是唯一经过评审的
// Win32 job 对象与线程调用的存放地。见上面的 crate 文档，以及
// `docs/dependency-rules.json` 中 `process-guard` 的模块条目。

use std::fmt;
use std::io;
use std::process::{Child, Command};

// 两个后端只在这里选择，别处都不选。`force-noop-backend` 刻意在 Windows 上
// 编译那个空实现，好让它的「本平台什么都不承诺」行为在一台确实拥有真东西的机器上
// 也能被测到；它是一个测试开关，绝不是出货配置。
#[cfg(all(windows, not(feature = "force-noop-backend")))]
#[path = "windows.rs"]
mod backend;

#[cfg(any(not(windows), feature = "force-noop-backend"))]
#[path = "unsupported.rs"]
mod backend;

/// 本次构建在属主死亡时是否真的能担保任何事情。
///
/// 只有当操作系统具备内核级 kill-on-close 机制**并且**本次构建确实用了它时
/// 才为 `true`。需要知道「硬杀宿主后 sidecar 是否还会活着」的代码必须检查
/// 这个值，而不是假定「本 crate 存在就等于有保护」。
pub const PLATFORM_GUARDS_ON_CLOSE: bool = cfg!(windows) && !cfg!(feature = "force-noop-backend");

/// 持有那个把进程树与属主绑定在一起的操作系统对象。
///
/// 创建一个它并调用 [`ProcessGuard::spawn`] —— 对于已经在运行的进程则是
/// [`ProcessGuard::attach`] —— 就是全部契约：此后被 spawn 或被 attach 的进程及其
/// 启动的每个进程，都会在这个值被丢弃**或**持有它的进程死亡时结束，
/// 以先发生者为准。
///
/// 该守卫在其整个生命周期内持有一个内核句柄。它不被克隆、不被共享、
/// 也不做引用计数；在线程之间移动它是可以的（`Send`/`Sync` 的理由见
/// `src/windows.rs`），而丢弃它是释放这棵树的唯一途径。因此丢弃一个守卫
/// 会*终止*被 attach 的进程 —— 这是预期行为，不是泄漏，也正是要把守卫
/// 保持到与子进程应存活时间一样长的原因。
pub struct ProcessGuard {
    inner: backend::Guard,
}

impl ProcessGuard {
    /// 创建操作系统对象并把它武装起来。
    ///
    /// 在 Windows 上这会创建一个未命名 job 对象并设置
    /// [`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`]。未命名意味着别的进程无法按名字打开它：
    /// 唯一能关闭它的句柄，就是本值持有的那一个。
    ///
    /// # 错误
    ///
    /// 操作系统拒绝时返回 [`GuardError::CreateJobObject`] 或 [`GuardError::Configure`]。
    /// 创建不出守卫的调用方必须显式决定「无守卫的子进程」对它意味着什么；
    /// `model-client` 把它当作 spawn 失败，而不是运行一个崩溃后会
    /// 残留的 sidecar。
    ///
    /// 在没有该机制的平台上，这总是成功，且什么都不保护。
    pub fn new() -> Result<Self, GuardError> {
        Ok(Self {
            inner: backend::create()?,
        })
    }

    /// 在守卫之内创建 `command` 的进程：先挂起，再指派，然后恢复。
    ///
    /// 这是那个能关上 [`ProcessGuard::attach`] 关不上的窗口的构造器。
    /// `Command` 按值接收，因为这里需要的创建标志（`CREATE_SUSPENDED`）
    /// 属于一次 spawn，而不属于一个调用方之后可能再次 spawn 的命令。
    ///
    /// 在 Windows 上，子进程被挂起创建，在它一条指令都还没执行时就被放进
    /// job 对象，之后才被恢复。此后它启动的每个进程都诞生在
    /// job 之内，因此一个一启动就立刻生成孙进程的子进程
    /// 没有任何可以逃逸的窗口。
    ///
    /// # 错误
    ///
    /// 进程完全无法创建时返回 [`GuardError::Spawn`] —— 可执行文件缺失、
    /// 标准句柄被拒、程序名为空。
    /// 已创建的进程无法放进 job 时返回 [`GuardError::Assign`]，
    /// 其主线程无法恢复时返回 [`GuardError::Resume`]。这两种情况下，
    /// 子进程都会在返回错误之前被杀掉并回收，因此一次失败的调用
    /// 绝不会留下一个冻结的或无守卫的进程。于是把「没有 job」当作
    /// 「没有 sidecar」的调用方（`model-client` 正是如此）
    /// 只凭错误即可分支。
    ///
    /// 在没有该机制的平台上，这就是一次普通 spawn：它成功
    /// 且什么都不保护，这一点由 [`PLATFORM_GUARDS_ON_CLOSE`] 与
    /// [`ProcessGuard::kill_on_close_is_armed`] 报告，而不是由本调用报告。
    ///
    /// 在 Windows 上，这会设置进程创建标志，从而*替换*调用方在交出 `command`
    /// 之前设置的任何标志；需要自己那套标志的调用方
    /// 应改用 [`ProcessGuard::spawn_with_flags`]。
    pub fn spawn(&self, command: Command) -> Result<Child, GuardError> {
        self.inner.spawn(command)
    }

    /// 在守卫之内创建 `command` 的进程，创建标志由调用方自行给出。
    ///
    /// 与 [`ProcessGuard::spawn`] 相同的保证；多出的参数之所以存在，是因为
    /// [`std::os::windows::process::CommandExt::creation_flags`] 会*替换*
    /// 命令上的标志，且无法读回。因此需要 `CREATE_NO_WINDOW` 的调用方
    /// （`model-client` 为了隐藏 sidecar 的控制台正是如此）
    /// 必须在这里传入，而不是事先设置在命令上 —— 事先设置会被
    /// 本 crate 必须添加的挂起位悄悄覆盖。这些标志与 `CREATE_SUSPENDED`
    /// 按位或后传给 `CreateProcessW`，除此之外不作任何解释。
    ///
    /// # 错误
    ///
    /// 同 [`ProcessGuard::spawn`]；内核拒绝的某个标志会以
    /// [`GuardError::Spawn`] 呈现，此时没有创建任何进程。
    ///
    /// 只有 Windows 有进程创建标志；其它平台上没有东西可传，
    /// 也没有本方法的 Windows 变体。
    #[cfg(windows)]
    pub fn spawn_with_flags(
        &self,
        command: Command,
        creation_flags: u32,
    ) -> Result<Child, GuardError> {
        self.inner.spawn_with_flags(command, creation_flags)
    }

    /// 把 `child` —— 以及它此后 spawn 的一切 —— 放进守卫之内。
    ///
    /// 刻意接收 [`std::process::Child`] 而不是 pid 或裸句柄：
    /// 一个 `Child` 持有带全部访问权限的活进程句柄，因此该调用不可能
    /// 作用在一个已被复用的 pid 上，也不需要 `OpenProcess`。
    /// 子进程的借用不超过本次调用。
    ///
    /// 在 Windows 8 之前，已属于另一个 job 的进程无法被指派到
    /// 第二个 job；该指派会失败，本方法返回
    /// [`GuardError::Assign`]，而不是假装子进程受到了保护。
    ///
    /// # 错误
    ///
    /// 操作系统拒绝把该进程放进 job 时返回
    /// [`GuardError::Assign`]。
    pub fn attach(&self, child: &Child) -> Result<(), GuardError> {
        self.inner.attach(child)
    }

    /// 杀掉当前在守卫中的每个进程，包括被 attach 的那个。
    ///
    /// 这是显式的「立刻停掉一切」路径。它存在的意义，是给那些想在丢弃守卫
    /// *之前*就让树消失的调用方 —— 保证本来在 drop 时也会触发，
    /// 但一个必须报告关停失败的处理程序需要一个能拿来看的答案。
    ///
    /// # 错误
    ///
    /// 操作系统拒绝时返回 [`GuardError::Terminate`]。在
    /// 没有该机制的平台上，这是一个报告成功的 no-op，
    /// [`PLATFORM_GUARDS_ON_CLOSE`] 才是知道这一点的途径。
    pub fn terminate_tree(&self) -> Result<(), GuardError> {
        self.inner.terminate_tree()
    }

    /// 询问操作系统 kill-on-close 是否真的已武装。
    ///
    /// 这不是「我们有没有请求该标志」：它会从内核重新读取 job 对象的限制
    /// 标志，因此它是「该标志被接受」的证据，
    /// 而不是对本 crate 自身意图的复述。在没有该机制的平台上为
    /// `false`。
    ///
    /// # 错误
    ///
    /// 操作系统拒绝作答时返回 [`GuardError::Query`]。
    pub fn kill_on_close_is_armed(&self) -> Result<bool, GuardError> {
        self.inner.kill_on_close_is_armed()
    }
}

impl fmt::Debug for ProcessGuard {
    /// 报告该守卫承诺什么，而不触碰操作系统。
    ///
    /// 刻意不派生：唯一的字段是一个不透明句柄（或者什么都没有），
    /// 因此派生出的 `Debug` 只会打印一个指针或 `Guard`，
    /// 在 `SidecarHandle` 的诊断信息里都说明不了任何有用的东西。
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProcessGuard")
            .field("platform_guards_on_close", &PLATFORM_GUARDS_ON_CLOSE)
            .finish()
    }
}

/// 创建、武装或使用守卫时出了什么问题。
///
/// 每个变体都携带导致它的操作系统错误，因为关于一次被拒绝的 job 对象调用，
/// 唯一有用的信息就是「是哪次调用」以及「Windows 说了什么」。
#[derive(Debug)]
#[non_exhaustive]
pub enum GuardError {
    /// `CreateJobObjectW` 失败；守卫完全无法创建。
    CreateJobObject {
        /// 操作系统返回的错误。
        source: io::Error,
    },
    /// job 对象已存在，但它的限制标志被拒绝。
    Configure {
        /// 操作系统返回的错误。
        source: io::Error,
    },
    /// 进程无法创建，因此什么都没有被保护。
    Spawn {
        /// 操作系统返回的错误。
        source: io::Error,
    },
    /// 已创建的进程在被指派之后无法恢复。
    ///
    /// 返回该错误时它已被杀掉并回收：一个无法恢复的子进程
    /// 否则会永远挂起。
    Resume {
        /// 主线程无法恢复的那个进程 id。
        pid: u32,
        /// 操作系统返回的错误。
        source: io::Error,
    },
    /// 进程无法被指派到 job 对象。
    Assign {
        /// 无法被指派的进程 id，用于诊断。
        pid: u32,
        /// 操作系统返回的错误。
        source: io::Error,
    },
    /// job 对象的状态无法读回。
    Query {
        /// 操作系统返回的错误。
        source: io::Error,
    },
    /// 无法通过 job 对象终止这棵树。
    Terminate {
        /// 操作系统返回的错误。
        source: io::Error,
    },
}

impl fmt::Display for GuardError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CreateJobObject { source } => {
                write!(formatter, "could not create the job object: {source}")
            }
            Self::Configure { source } => write!(
                formatter,
                "could not arm the job object with kill-on-close: {source}"
            ),
            Self::Spawn { source } => {
                write!(formatter, "could not create the process: {source}")
            }
            Self::Resume { pid, source } => write!(
                formatter,
                "could not resume process {pid} after putting it in the job object: {source}"
            ),
            Self::Assign { pid, source } => write!(
                formatter,
                "could not put process {pid} into the job object: {source}"
            ),
            Self::Query { source } => {
                write!(
                    formatter,
                    "could not read the job object's limits: {source}"
                )
            }
            Self::Terminate { source } => {
                write!(formatter, "could not terminate the job object: {source}")
            }
        }
    }
}

impl std::error::Error for GuardError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CreateJobObject { source }
            | Self::Configure { source }
            | Self::Spawn { source }
            | Self::Resume { source, .. }
            | Self::Assign { source, .. }
            | Self::Query { source }
            | Self::Terminate { source } => Some(source),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GuardError, PLATFORM_GUARDS_ON_CLOSE, ProcessGuard};
    use std::error::Error;

    #[test]
    fn the_platform_constant_matches_the_backend_that_was_compiled() {
        assert_eq!(
            PLATFORM_GUARDS_ON_CLOSE,
            cfg!(windows) && !cfg!(feature = "force-noop-backend"),
            "the constant is the crate's single answer to 'does this build protect anything'"
        );
    }

    #[test]
    fn the_guard_reports_what_the_kernel_actually_has() {
        let guard =
            ProcessGuard::new().expect("creating a guard never fails on a supported platform");
        let armed = guard
            .kill_on_close_is_armed()
            .expect("querying a live guard does not fail");
        let armed_by_this_build = cfg!(windows)
            && !cfg!(feature = "force-noop-backend")
            && !cfg!(feature = "mutation-no-kill-on-close");
        assert_eq!(
            armed, armed_by_this_build,
            "kill_on_close_is_armed must be the kernel's answer, so it is false exactly when \
             this build left the flag off"
        );
    }

    #[test]
    fn the_debug_impl_says_what_the_guard_promises() {
        let guard = ProcessGuard::new().expect("creating a guard never fails");
        let text = format!("{guard:?}");
        assert!(text.contains("ProcessGuard"), "debug output: {text}");
        assert!(
            text.contains("platform_guards_on_close"),
            "debug output must name the promise rather than print an opaque handle: {text}"
        );
    }

    #[test]
    fn an_error_carries_the_operating_system_error_as_its_source() {
        let error = GuardError::Assign {
            pid: 4242,
            source: std::io::Error::other("the fake operating system said no"),
        };
        assert!(
            error.to_string().contains("4242"),
            "the pid must be in the message: {error}"
        );
        assert!(
            error.source().is_some(),
            "the os error must stay reachable through source()"
        );
    }
}
