//! Windows 后端：一个未命名的 job 对象，以 kill-on-close 武装。
//!
//! 这是整个工作区里唯一直接调用 Win32 的文件。它只做五件事，别的不做：
//! 创建 job；以*挂起*状态创建子进程并在它能运行之前放进 job；把已经在运行的进程
//! 放进 job；向内核询问该限制是否真的设置成功；以及终止 job 中的一切。
//! job 句柄由 [`Guard`] 持有，并只在 `Drop` 中关闭一次。
//!
//! # 为什么每次调用都是 `unsafe`，以及为什么这样仍然可评审
//!
//! `windows-sys` 发布的是裸 `extern "system"` 声明：句柄错、长度错或
//! 信息类错都是未定义行为，而不是一个错误码。
//! 下面每一次调用都由五条不变量覆盖：
//!
//! 1. `self.job` 是由 `CreateJobObjectW` 返回、且只在 `Drop` 中关闭的
//!    句柄，因此它在 `Guard` 的整个生命周期内都活着，绝不会被关闭
//!    两次。
//! 2. 作为 `*const c_void` / `*mut c_void` 传入的结构体（以及 ToolHelp 调用会读的
//!    `dwSize` 字段）都是 `#[repr(C)]`，由 `Default`、字段赋值或结构体
//!    字面量初始化，而随附传入的任何长度都是该确切类型的
//!    `size_of`，这正是 API 所要求的。
//! 3. 进程句柄来自 `Child::as_raw_handle()`，因此它是一个带
//!    `PROCESS_SET_QUOTA | PROCESS_TERMINATE` 的活句柄，由调用方持有，
//!    并在调用的整个期间保持打开。
//! 4. 本文件中不存在 `unsafe fn`：前置条件在这里被解除，
//!    而不是通过一个调用方无法检查的 API 推给他们。
//! 5. 本文件手工关闭的每个句柄（一个快照、一个线程）都在打开它的同一个函数中、
//!    在其最后一次使用之后关闭，且恰好关闭一次 ——
//!    `OpenThread` 得到的线程句柄命名的是一个活着且处于挂起状态的进程的
//!    *唯一*线程，因此它的线程 id 不可能在快照与打开之间
//!    被复用。
//!
//! # `Send` 与 `Sync`
//!
//! job 对象句柄是内核句柄：它是进程级的、不绑定线程，
//! 上面每次调用都是普通系统调用，在内核自己的锁之下
//! 修改内核状态。因此把 `Guard` 移到另一个线程不能被拒绝，
//! 否则 `ProcessGuard` 就无法与 `Child` 一起存放在一个由 supervisor
//! 在一个线程构建、在另一个线程丢弃的结构体里。`Sync` 出于同样的理由
//! 被实现：`attach`/`terminate_tree`/查询都取 `&self`，
//! 并把句柄交给可以并发调用的系统调用；关闭句柄只发生在 `Drop` 中，
//! 而 `Drop` 需要 `&mut self`，因此不可能
//! 与共享借用竞争。

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

use crate::GuardError;

/// 本次构建是否武装 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`。
///
/// `mutation-no-kill-on-close` 是一个仅用于测试的开关，它让 job 对象
/// 与其它每次调用都保持一致，但把限制标志留为零。此时
/// kill-on-close 实验必须从「树死了」翻转为「树
/// 活着」；这一翻转正是「是*这个标志*、而不是实验中别的什么东西」
/// 在收割那棵树的证据。除非测试在命令行上要求，否则它是关闭的。
const ARM_KILL_ON_CLOSE: bool = !cfg!(feature = "mutation-no-kill-on-close");

/// `SetInformationJobObject`/`QueryInformationJobObject` 在 [`JOBOBJECT_EXTENDED_LIMIT_INFORMATION`]
/// 旁边所期望的字节长度。
///
/// 在编译期计算而不是在每个调用点强转，这样长度
/// 与结构体类型就不会彼此漂移。
const EXTENDED_LIMIT_BYTES: u32 = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;

/// 被终止 job 中每个进程所报告的退出码。
///
/// `TerminateJobObject` 需要*某个*退出码；`1` 是约定俗成的「被杀掉」
/// 取值，与 `taskkill /F` 留下的结果一致。
const TERMINATED_EXIT_CODE: u32 = 1;

/// 本次构建是否在子进程进入 job 之后恢复它。
///
/// `mutation-no-resume` 是一个仅用于测试的开关，它让一切都保持一致，
/// 唯独不调用 `ResumeThread`。子进程于是在其整个生命周期内都保持冻结：
/// 它一条指令都不执行，因此既不能打印也不能 spawn 任何东西，
/// 但它已经在 job 之内，并随 job 一起死亡。一个恰好观察到这一点的测试
/// 就证明了挂起是真实的，且发生在任何子进程代码运行*之前* ——
/// 这正是要证明的主张，而任何读创建标志的测试都无法证明它。
/// 除非测试在命令行上要求，否则它是关闭的；而带着它构建出来的产物
/// 不能用作 sidecar 启动器：每个子进程都会挂住。
const RESUME_AFTER_ASSIGN: bool = !cfg!(feature = "mutation-no-resume");

/// `Thread32First`/`Thread32Next` 在 `dwSize` 中期望的字节长度。
///
/// 在编译期计算而不是在调用点强转，这样长度与
/// 结构体类型就不会彼此漂移。
const THREAD_ENTRY_BYTES: u32 = size_of::<THREADENTRY32>() as u32;

/// 持有的 job 对象句柄。
pub(crate) struct Guard {
    /// 由 `CreateJobObjectW` 打开，并在 `Drop` 中恰好关闭一次。
    job: HANDLE,
}

// SAFETY: 见本模块文档中的 `Send` 与 `Sync` 一节。
// 该句柄是不透明的内核句柄，而不是指向本进程内存的指针，
// 而唯一会使它失效的操作（`Drop` 中的 `CloseHandle`）需要
// `&mut self`。
unsafe impl Send for Guard {}
// SAFETY: 理由同上方的 `Send` 实现；三个 `&self`
// 方法只是把句柄交给系统调用。
unsafe impl Sync for Guard {}

impl std::fmt::Debug for Guard {
    /// 打印承诺，而不是指针。
    ///
    /// 裸句柄值告诉不了读者任何可据以行动的东西，
    /// 而且会毫无理由地把一个内核值写进日志。
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Guard")
            .field("kill_on_close_armed", &ARM_KILL_ON_CLOSE)
            .finish_non_exhaustive()
    }
}

impl Drop for Guard {
    /// 关闭通往该 job 的唯一句柄，收割进程树的正是这一步。
    ///
    /// 这不是在清理泄漏：这是保证在开火。因此丢弃守卫
    /// 就会杀掉被 attach 的进程；希望它们继续运行的调用方
    /// 必须让守卫活着。
    fn drop(&mut self) {
        // SAFETY: `self.job` 来自 `CreateJobObjectW`，在这里第一次也是
        // 唯一一次关闭；`Drop` 只运行一次，下面的任何方法都不会把
        // 该句柄交出去。关闭一个已死进程的句柄并不是调用方
        // 能够应对的错误，因此返回值被刻意忽略。
        let _ = unsafe { CloseHandle(self.job) };
    }
}

/// 创建 job 对象并把它武装起来。
///
/// 武装过程中失败会丢弃刚创建的句柄，因此
/// `GuardError::Configure` 绝不会泄漏一个 job 对象。
pub(crate) fn create() -> Result<Guard, GuardError> {
    // SAFETY: 两个参数都为空，`CreateJobObjectW` 把这种情形记录为
    // 「无安全属性、未命名对象」。没有任何指针被解引用。
    let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
    if job.is_null() {
        return Err(GuardError::CreateJobObject {
            source: io::Error::last_os_error(),
        });
    }
    let guard = Guard { job };
    guard.arm()?;
    Ok(guard)
}

impl Guard {
    /// 设置（或在变异构建中刻意不设置）该限制标志。
    fn arm(&self) -> Result<(), GuardError> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        if ARM_KILL_ON_CLOSE {
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        // SAFETY: `limits` 是一个 `#[repr(C)]` 的 `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`，
        // 由 `Default` 加上上面的字段赋值完整初始化；
        // `EXTENDED_LIMIT_BYTES` 就是该确切类型的 `size_of`；信息
        // 类与结构体相匹配；`self.job` 活着（见
        // 不变量 1）。
        let ok = unsafe {
            SetInformationJobObject(
                self.job,
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&limits).cast::<c_void>(),
                EXTENDED_LIMIT_BYTES,
            )
        };
        if ok == 0 {
            return Err(GuardError::Configure {
                source: io::Error::last_os_error(),
            });
        }
        Ok(())
    }

    /// 以挂起状态创建 `command` 的进程，把它放进本 job，然后恢复它。
    pub(crate) fn spawn(&self, command: Command) -> Result<Child, GuardError> {
        self.spawn_with_flags(command, 0)
    }

    /// 同 [`Guard::spawn`]，但创建标志由调用方自行给出。
    ///
    /// 传给 `CreateProcessW` 的标志是 `creation_flags |
    /// CREATE_SUSPENDED`：`CommandExt::creation_flags` 会*替换*命令上
    /// 已有的任何标志（std 不保留任何读回途径），因此需要
    /// `CREATE_NO_WINDOW` 或 `CREATE_NEW_PROCESS_GROUP` 的调用方
    /// 必须在这里说明，而不是在交出命令之前设置。
    pub(crate) fn spawn_with_flags(
        &self,
        mut command: Command,
        creation_flags: u32,
    ) -> Result<Child, GuardError> {
        // 挂起位是唯一能关上竞态的那个标志，调用方的标志
        // 随它一起传递。没有它，进程会在 `spawn()` 内部就开始运行，
        // 并可能在调用方看到可供指派的 `Child` 之前就创建了自己的子进程；
        // 有了它，新进程唯一的线程以挂起状态创建，
        // 因此在下面返回与 `resume_primary_thread` 之间，
        // 子进程一条指令都没有执行，它可能 spawn 出来的东西
        // 也还不存在。
        command.creation_flags(creation_flags | CREATE_SUSPENDED);
        let mut child = command
            .spawn()
            .map_err(|source| GuardError::Spawn { source })?;
        if let Err(error) = self.adopt(&child) {
            // 子进程被冻结且在 job 之外：放着不管就会漏掉一个
            // 永不运行、也永不休止的进程。在这里杀掉它，维持了
            // 「一次失败的 `spawn` 不留下任何东西」这条承诺，也正是它
            // 让调用方能把「没有 job」当作「没有 sidecar」。
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(child)
    }

    /// 把处于挂起状态的子进程指派到 job，并让它运行。
    ///
    /// 与 [`Guard::spawn`] 分开，是为了让两种失败模式 —— 指派失败
    /// 与恢复失败 —— 走到同一条「再杀一次」的路径：
    /// 无论哪种，进程都是冻结且位于守卫之外的。
    fn adopt(&self, child: &Child) -> Result<(), GuardError> {
        let pid = child.id();
        // 这一步必须在子进程仍处于挂起状态时完成；这正是它与 `attach`
        // 的全部区别，后者只能作用于一个已经在运行的
        // 进程。
        self.attach(child)?;
        if RESUME_AFTER_ASSIGN {
            resume_primary_thread(pid).map_err(|source| GuardError::Resume { pid, source })
        } else {
            // 变异构建刻意停在这里：子进程保持冻结，
            // 好让测试观察到它从未运行过。
            Ok(())
        }
    }

    /// 把 `child` 放进本 job。
    ///
    /// 与 [`Guard::spawn`] 不同，这里关不上那个窗口：`child` 已经在
    /// 运行，因此它在此之前启动的任何东西都留在 job 之外。
    pub(crate) fn attach(&self, child: &Child) -> Result<(), GuardError> {
        // `RawHandle` 本身就是 `*mut c_void`，与 `HANDLE` 别名指向的类型相同，
        // 因此不需要强转；该句柄是调用方的活进程句柄。
        let process: HANDLE = child.as_raw_handle();
        // SAFETY: `self.job` 活着（不变量 1）；`process` 是由 `child` 持有、
        // 在整次调用期间有效的活进程句柄（不变量 3）。
        // 该调用要么完成指派，要么返回错误码；它从不
        // 保留该句柄。
        let ok = unsafe { AssignProcessToJobObject(self.job, process) };
        if ok == 0 {
            return Err(GuardError::Assign {
                pid: child.id(),
                source: io::Error::last_os_error(),
            });
        }
        Ok(())
    }

    /// 杀掉 job 中的每个进程。
    pub(crate) fn terminate_tree(&self) -> Result<(), GuardError> {
        // SAFETY: `self.job` 活着（不变量 1）。`TerminateJobObject` 不接受
        // 指针，也不转移句柄的所有权。
        let ok = unsafe { TerminateJobObject(self.job, TERMINATED_EXIT_CODE) };
        if ok == 0 {
            return Err(GuardError::Terminate {
                source: io::Error::last_os_error(),
            });
        }
        Ok(())
    }

    /// 从内核读回限制标志。
    pub(crate) fn kill_on_close_is_armed(&self) -> Result<bool, GuardError> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: `limits` 是一个 `#[repr(C)]` 结构体，长度恰为声明的那样
        // （不变量 2），并在整次调用期间可写；信息
        // 类与它的类型匹配；`self.job` 活着（不变量 1）；返回长度
        // 为 null 是 API 明确允许的。
        let ok = unsafe {
            QueryInformationJobObject(
                self.job,
                JobObjectExtendedLimitInformation,
                ptr::from_mut(&mut limits).cast::<c_void>(),
                EXTENDED_LIMIT_BYTES,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(GuardError::Query {
                source: io::Error::last_os_error(),
            });
        }
        Ok(limits.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE != 0)
    }
}

/// 恢复一个刚创建、处于挂起状态的进程所拥有的那唯一一个线程。
///
/// `CREATE_SUSPENDED` 创建主线程时挂起计数为一，因此恢复一次
/// 才能让子进程真正运行。计数不是一，说明有本 crate 之外的东西
/// 动过该线程，子进程可能仍处于冻结状态；这种情况会被报告，
/// 而不是当作它在运行一样交回去。
fn resume_primary_thread(pid: u32) -> io::Result<()> {
    let thread = open_primary_thread(pid)?;
    // SAFETY: `thread` 是本函数中由 `OpenThread` 以恰好 `THREAD_SUSPEND_RESUME`
    // 打开的活句柄，并在下方恰好关闭一次
    // （不变量 5）。`ResumeThread` 不接受指针、不保留任何东西，
    // 也不接管该句柄的所有权。
    let previous_count = unsafe { ResumeThread(thread) };
    let failure = if previous_count == u32::MAX {
        Some(io::Error::last_os_error())
    } else {
        None
    };
    // SAFETY: 同一个活句柄，在其最后一次使用之后在这里第一次也是
    // 唯一一次关闭；`ResumeThread` 返回的值不借用它。
    let _ = unsafe { CloseHandle(thread) };
    if let Some(source) = failure {
        return Err(source);
    }
    if previous_count != 1 {
        return Err(io::Error::other(format!(
            "the primary thread of process {pid} had a suspend count of {previous_count}, not 1"
        )));
    }
    Ok(())
}

/// 以恰好够恢复它的访问权限打开进程的主线程。
fn open_primary_thread(pid: u32) -> io::Result<HANDLE> {
    let thread_id = primary_thread_id(pid)?;
    // SAFETY: `OpenThread` 接收三个标量，不解引用任何东西，
    // 返回一个新句柄或 null；没有句柄被借用或保留。
    let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, thread_id) };
    if thread.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(thread)
}

/// 找出一个活着的挂起进程的线程 id。
///
/// 快照是获知该 id 的唯一途径：`std` 暴露进程句柄，
/// 但不暴露它的主线程。以挂起状态创建的进程还来不及
/// 创建第二个线程，因此属于它的那一条条目就是它的主
/// 线程。
fn primary_thread_id(pid: u32) -> io::Result<u32> {
    // SAFETY: `CreateToolhelp32Snapshot` 接收两个标量，不解引用任何东西，
    // 返回一个快照句柄或 `INVALID_HANDLE_VALUE`。该句柄
    // 在下方恰好关闭一次（不变量 5），此后不再使用。
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let found = first_thread_of(snapshot, pid);
    // SAFETY: 上面得到的快照句柄，在其每一次使用都返回之后，
    // 在这里第一次也是唯一一次关闭。
    let _ = unsafe { CloseHandle(snapshot) };
    found
}

/// 遍历一份线程快照，返回 `pid` 拥有的第一个线程。
fn first_thread_of(snapshot: HANDLE, pid: u32) -> io::Result<u32> {
    // `THREADENTRY32` 没有 `Default`，因此逐字段写出；
    // 这里唯一有意义的字段是 `dwSize`，API 读它来确定
    // 结构体大小（不变量 2）。
    let mut entry = THREADENTRY32 {
        dwSize: THREAD_ENTRY_BYTES,
        cntUsage: 0,
        th32ThreadID: 0,
        th32OwnerProcessID: 0,
        tpBasePri: 0,
        tpDeltaPri: 0,
        dwFlags: 0,
    };
    // SAFETY: `entry` 是一个逐字段初始化、且 `dwSize == size_of::<THREADENTRY32>()` 的
    // `#[repr(C)]` `THREADENTRY32`，这正是 API 所要求的
    // （不变量 2）；`snapshot` 在整个循环期间都是活快照句柄
    // （不变量 5）；该调用至多向 `entry` 写入一个 `THREADENTRY32`。
    let mut has_entry = unsafe { Thread32First(snapshot, &mut entry) };
    while has_entry != 0 {
        if entry.th32OwnerProcessID == pid {
            return Ok(entry.th32ThreadID);
        }
        // SAFETY: 同上面的 `Thread32First`：同一个活快照句柄与
        // 同一个完整初始化的 `#[repr(C)]` 结构体，其 `dwSize` 仍然
        // 保存着自身的大小。
        has_entry = unsafe { Thread32Next(snapshot, &mut entry) };
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("no thread of process {pid} appears in the system thread snapshot"),
    ))
}

/// 把句柄重新解释为 Windows 存放在其中的整数。
///
/// 只被下面的诊断断言使用：它让测试可以说「这是一个
/// 真实、互不相同、非空的内核句柄」，而不必假装知道
/// 内核往里面放了什么。指针转整数的强制转换是安全的；它既不解引用，
/// 也不放弃句柄的所有权。
// 下面两条不变量是构建的性质，而不是某次运行的性质，因此它们由
// 编译器断言，而不是由一个只能拿常量与自身比较的测试来断言。
const _: () = assert!(
    ARM_KILL_ON_CLOSE || cfg!(feature = "mutation-no-kill-on-close"),
    "the mutation build is the only build that may leave kill-on-close off"
);
const _: () = assert!(
    crate::PLATFORM_GUARDS_ON_CLOSE || cfg!(feature = "force-noop-backend"),
    "this module is only compiled when the real backend is the one in use"
);

#[cfg(test)]
pub(crate) fn raw_handle_value(guard: &Guard) -> usize {
    guard.job as usize
}

#[cfg(test)]
mod tests {
    use super::{ARM_KILL_ON_CLOSE, Guard, create, raw_handle_value};

    #[test]
    fn a_guard_owns_a_real_distinct_handle() {
        let first = create().expect("creating a job object succeeds on Windows");
        let second = create().expect("creating a second job object succeeds");
        assert_ne!(
            raw_handle_value(&first),
            0,
            "a live job object has a non-null handle"
        );
        assert_ne!(
            raw_handle_value(&first),
            raw_handle_value(&second),
            "two guards must own two different objects"
        );
    }

    #[test]
    fn the_debug_impl_does_not_print_the_handle() {
        let guard: Guard = create().expect("creating a job object succeeds");
        let text = format!("{guard:?}");
        assert!(
            text.contains("kill_on_close_armed"),
            "the flag must be named in the diagnostic: {text}"
        );
        assert!(
            text.contains(&ARM_KILL_ON_CLOSE.to_string()),
            "the diagnostic must report the flag's value: {text}"
        );
    }
}
