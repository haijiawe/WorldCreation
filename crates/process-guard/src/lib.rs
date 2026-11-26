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
// Deliberately NOT `#![forbid(unsafe_code)]`: this crate is the single reviewed
// home of the Win32 job-object and thread calls. See the crate documentation
// above and the `process-guard` module entry in `docs/dependency-rules.json`.

use std::fmt;
use std::io;
use std::process::{Child, Command};

// The two backends are chosen here and nowhere else. `force-noop-backend`
// deliberately compiles the empty implementation on Windows so that its "this
// platform promises nothing" behaviour is testable on a machine that does have
// the real thing; it is a test switch, never a shipping configuration.
#[cfg(all(windows, not(feature = "force-noop-backend")))]
#[path = "windows.rs"]
mod backend;

#[cfg(any(not(windows), feature = "force-noop-backend"))]
#[path = "unsupported.rs"]
mod backend;

/// Whether this build can actually guarantee anything when the owner dies.
///
/// `true` only where the operating system has a kernel-level kill-on-close
/// mechanism *and* this build uses it. Code that needs to know whether a hard
/// kill of the host would leave the sidecar running must check this instead of
/// assuming the crate's presence means protection.
pub const PLATFORM_GUARDS_ON_CLOSE: bool = cfg!(windows) && !cfg!(feature = "force-noop-backend");

/// Owns the operating-system object that ties a process tree to its owner.
///
/// Creating one and calling [`ProcessGuard::spawn`] — or, for a process that is
/// already running, [`ProcessGuard::attach`] — is the whole contract: from then
/// on the spawned or attached process and every process it starts die when this
/// value is dropped **or** when the process holding it dies, whichever comes
/// first.
///
/// The guard holds one kernel handle for its whole life. It is not cloned, not
/// shared and not reference counted; moving it between threads is fine (see the
/// `Send`/`Sync` justification in `src/windows.rs`), and dropping it is the only
/// way to release the tree. Dropping a guard therefore *terminates* the attached
/// process — that is the intended behaviour, not a leak, and the reason to keep
/// the guard alive exactly as long as the child should live.
pub struct ProcessGuard {
    inner: backend::Guard,
}

impl ProcessGuard {
    /// Creates the operating-system object and arms it.
    ///
    /// On Windows this creates an unnamed job object and sets
    /// [`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`]. Unnamed means no other process
    /// can open it by name: the only handle that can close it is the one this
    /// value owns.
    ///
    /// # Errors
    ///
    /// Returns [`GuardError::CreateJobObject`] or [`GuardError::Configure`] when
    /// the operating system refuses. A caller that cannot create a guard must
    /// decide explicitly what an unguarded child means for it; `model-client`
    /// treats it as a spawn failure rather than running a sidecar that a crash
    /// would leave behind.
    ///
    /// On a platform without the mechanism this always succeeds and protects
    /// nothing.
    pub fn new() -> Result<Self, GuardError> {
        Ok(Self {
            inner: backend::create()?,
        })
    }

    /// Creates `command`'s process inside the guard: suspended, assigned, then
    /// resumed.
    ///
    /// This is the constructor that closes the window [`ProcessGuard::attach`]
    /// cannot close. The `Command` is taken by value because the creation flag
    /// this needs (`CREATE_SUSPENDED`) belongs to one spawn, not to a command a
    /// caller might spawn again afterwards.
    ///
    /// On Windows the child is created suspended, put in the job object while it
    /// has executed no instruction at all, and only then resumed. Every process it
    /// starts from then on is born inside the job, so a child that spawns a
    /// grandchild the instant it starts has no window to escape through.
    ///
    /// # Errors
    ///
    /// [`GuardError::Spawn`] when the process cannot be created at all — a missing
    /// executable, a refused standard handle, an empty program name.
    /// [`GuardError::Assign`] when the created process cannot be put in the job,
    /// and [`GuardError::Resume`] when its primary thread cannot be resumed. In
    /// both of those cases the child is killed and reaped before the error is
    /// returned, so a failed call never leaves a frozen or unguarded process
    /// behind. A caller that treats "no job" as "no sidecar" — as `model-client`
    /// does — can therefore branch on the error alone.
    ///
    /// On a platform without the mechanism this is an ordinary spawn: it succeeds
    /// and protects nothing, which [`PLATFORM_GUARDS_ON_CLOSE`] and
    /// [`ProcessGuard::kill_on_close_is_armed`] report rather than this call.
    ///
    /// On Windows this sets the process creation flags, which *replaces* any the
    /// caller set on `command` before handing it over; a caller that needs its own
    /// flags uses [`ProcessGuard::spawn_with_flags`] instead.
    pub fn spawn(&self, command: Command) -> Result<Child, GuardError> {
        self.inner.spawn(command)
    }

    /// Creates `command`'s process inside the guard, with creation flags of the
    /// caller's own.
    ///
    /// Same guarantee as [`ProcessGuard::spawn`]; the extra argument exists because
    /// [`std::os::windows::process::CommandExt::creation_flags`] *replaces* the
    /// command's flags and offers no way to read them back. A caller that needs
    /// `CREATE_NO_WINDOW` (as `model-client` does to keep a sidecar's console
    /// hidden) therefore has to pass it here instead of setting it on the command
    /// beforehand — setting it beforehand would be silently overwritten by the
    /// suspend bit this crate must add. The flags reach `CreateProcessW` ORed with
    /// `CREATE_SUSPENDED`, and nothing else about them is interpreted.
    ///
    /// # Errors
    ///
    /// As [`ProcessGuard::spawn`]; a flag the kernel refuses surfaces as
    /// [`GuardError::Spawn`], and in that case no process was created.
    ///
    /// Only Windows has process creation flags; on other platforms there is
    /// nothing to pass and no windows variant of this method.
    #[cfg(windows)]
    pub fn spawn_with_flags(
        &self,
        command: Command,
        creation_flags: u32,
    ) -> Result<Child, GuardError> {
        self.inner.spawn_with_flags(command, creation_flags)
    }

    /// Puts `child` — and everything it spawns from now on — inside the guard.
    ///
    /// Takes the [`std::process::Child`] rather than a pid or a raw handle on
    /// purpose: a `Child` owns a live process handle with all access rights, so
    /// the call cannot be made against a reused pid and needs no `OpenProcess`.
    /// The child is not borrowed for longer than the call.
    ///
    /// A process that already belongs to another job cannot be assigned to a
    /// second one before Windows 8; the assignment fails and this returns
    /// [`GuardError::Assign`] instead of pretending the child is protected.
    ///
    /// # Errors
    ///
    /// Returns [`GuardError::Assign`] when the operating system refuses to put
    /// this process in the job.
    pub fn attach(&self, child: &Child) -> Result<(), GuardError> {
        self.inner.attach(child)
    }

    /// Kills every process currently in the guard, including the attached one.
    ///
    /// This is the explicit "stop everything now" path. It exists for callers
    /// that want the tree gone *before* they drop the guard — the guarantee
    /// already fires on drop, but a handler that must report a failed shutdown
    /// needs an answer it can look at.
    ///
    /// # Errors
    ///
    /// Returns [`GuardError::Terminate`] when the operating system refuses. On a
    /// platform without the mechanism this is a no-op that reports success, and
    /// [`PLATFORM_GUARDS_ON_CLOSE`] is the way to know that.
    pub fn terminate_tree(&self) -> Result<(), GuardError> {
        self.inner.terminate_tree()
    }

    /// Asks the operating system whether kill-on-close is really armed.
    ///
    /// This is not "did we ask for the flag": it re-reads the job object's limit
    /// flags from the kernel, so it is evidence that the flag was accepted rather
    /// than a restatement of this crate's own intent. `false` on a platform
    /// without the mechanism.
    ///
    /// # Errors
    ///
    /// Returns [`GuardError::Query`] when the operating system refuses to answer.
    pub fn kill_on_close_is_armed(&self) -> Result<bool, GuardError> {
        self.inner.kill_on_close_is_armed()
    }
}

impl fmt::Debug for ProcessGuard {
    /// Reports what the guard promises, without touching the operating system.
    ///
    /// Deliberately not derived: the only field is an opaque handle (or nothing
    /// at all), so a derived `Debug` would print a pointer or `Guard`, neither of
    /// which says anything useful in a `SidecarHandle`'s diagnostics.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProcessGuard")
            .field("platform_guards_on_close", &PLATFORM_GUARDS_ON_CLOSE)
            .finish()
    }
}

/// What went wrong while creating, arming, or using a guard.
///
/// Every variant carries the operating-system error that caused it, because the
/// only useful thing to say about a refused job-object call is which call it was
/// and what Windows said.
#[derive(Debug)]
#[non_exhaustive]
pub enum GuardError {
    /// `CreateJobObjectW` failed; the guard could not be created at all.
    CreateJobObject {
        /// Error returned by the operating system.
        source: io::Error,
    },
    /// The job object exists but its limit flags were rejected.
    Configure {
        /// Error returned by the operating system.
        source: io::Error,
    },
    /// The process could not be created, so nothing was guarded.
    Spawn {
        /// Error returned by the operating system.
        source: io::Error,
    },
    /// The created process could not be resumed after it was assigned.
    ///
    /// It has already been killed and reaped when this is returned: a child that
    /// cannot be resumed would otherwise stay suspended forever.
    Resume {
        /// The process id whose primary thread could not be resumed.
        pid: u32,
        /// Error returned by the operating system.
        source: io::Error,
    },
    /// The process could not be assigned to the job object.
    Assign {
        /// The process id that could not be assigned, for the diagnostic.
        pid: u32,
        /// Error returned by the operating system.
        source: io::Error,
    },
    /// The job object's state could not be read back.
    Query {
        /// Error returned by the operating system.
        source: io::Error,
    },
    /// The tree could not be terminated through the job object.
    Terminate {
        /// Error returned by the operating system.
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
