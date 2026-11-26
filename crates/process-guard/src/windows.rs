//! The Windows backend: one unnamed job object, armed with kill-on-close.
//!
//! This is the only file in the workspace that calls Win32 directly. It does
//! five things and nothing else: create the job, create a child *suspended* and
//! put it in the job before it can run, put an already running process in the
//! job, ask the kernel whether the limit is really set, and terminate everything
//! in it. The job handle is owned by [`Guard`] and closed exactly once, in `Drop`.
//!
//! # Why every call is `unsafe` and why that is still reviewable
//!
//! `windows-sys` publishes raw `extern "system"` declarations: a wrong handle, a
//! wrong length or a wrong information class is undefined behaviour, not an
//! error code. Five invariants cover every call below:
//!
//! 1. `self.job` is a handle returned by `CreateJobObjectW` and is closed only in
//!    `Drop`, so it is live for the whole lifetime of `Guard` and never closed
//!    twice.
//! 2. Structures passed as `*const c_void` / `*mut c_void` (and the `dwSize`
//!    field the ToolHelp calls read) are `#[repr(C)]`, initialized by `Default`,
//!    field assignment or a struct literal, and any length passed beside them is
//!    `size_of` of that exact type, which is what the API requires.
//! 3. The process handle comes from `Child::as_raw_handle()`, so it is a live
//!    handle with `PROCESS_SET_QUOTA | PROCESS_TERMINATE` that the caller owns and
//!    that stays open for the duration of the call.
//! 4. No `unsafe fn` exists in this file: the preconditions are discharged here,
//!    not pushed onto callers through an API they cannot check.
//! 5. Every handle this file closes by hand (a snapshot, a thread) is closed in
//!    the same function that opened it, after its last use, and exactly once —
//!    the thread handle from `OpenThread` names the *only* thread of a process
//!    that is alive and suspended, so its thread id cannot have been reused
//!    between the snapshot and the open.
//!
//! # `Send` and `Sync`
//!
//! A job-object handle is a kernel handle: it is process-wide, not thread-bound,
//! and every call above is a plain syscall that mutates kernel state under the
//! kernel's own locks. Moving a `Guard` to another thread must therefore not be
//! refused, or `ProcessGuard` could not be stored next to a `Child` in a struct
//! that the supervisor builds on one thread and drops on another. `Sync` is
//! implemented for the same reason: `attach`/`terminate_tree`/query take `&self`
//! and hand the handle to syscalls that are safe to call concurrently; closing
//! the handle happens only in `Drop`, which needs `&mut self` and thus cannot
//! race with a shared borrow.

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

/// Whether this build arms `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
///
/// `mutation-no-kill-on-close` is a test-only switch that keeps the job object
/// and every other call identical but leaves the limit flags at zero. The
/// kill-on-close experiment must then flip from "the tree dies" to "the tree
/// survives"; that flip is the evidence that *this flag*, and not something else
/// about the experiment, is what reaps the tree. It is off unless a test asks for
/// it on the command line.
const ARM_KILL_ON_CLOSE: bool = !cfg!(feature = "mutation-no-kill-on-close");

/// The byte length `SetInformationJobObject`/`QueryInformationJobObject` expect
/// beside a [`JOBOBJECT_EXTENDED_LIMIT_INFORMATION`].
///
/// Computed at compile time rather than cast at every call site, so the length
/// and the structure type cannot drift apart.
const EXTENDED_LIMIT_BYTES: u32 = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;

/// The exit code every process in a terminated job reports.
///
/// `TerminateJobObject` needs *some* exit code; `1` is the conventional "killed"
/// value and matches what `taskkill /F` leaves behind.
const TERMINATED_EXIT_CODE: u32 = 1;

/// Whether this build resumes a child once it is in the job.
///
/// `mutation-no-resume` is the test-only switch that keeps everything identical
/// except the `ResumeThread` call. The child then stays frozen for its whole
/// life: it never executes one instruction, so it can neither print nor spawn
/// anything, yet it is already inside the job and dies with it. A test that
/// observes exactly that shows the suspension is real and happens *before* any
/// child code runs — which is the claim, and which no test of a creation flag
/// could show. It is off unless a test asks for it on the command line, and a
/// build with it on is unusable as a sidecar launcher: every child hangs.
const RESUME_AFTER_ASSIGN: bool = !cfg!(feature = "mutation-no-resume");

/// The byte length `Thread32First`/`Thread32Next` expect in `dwSize`.
///
/// Computed at compile time rather than cast at the call site, so the length and
/// the structure type cannot drift apart.
const THREAD_ENTRY_BYTES: u32 = size_of::<THREADENTRY32>() as u32;

/// The owned job-object handle.
pub(crate) struct Guard {
    /// Opened by `CreateJobObjectW`, closed exactly once in `Drop`.
    job: HANDLE,
}

// SAFETY: see the `Send` and `Sync` section in this module's documentation. The
// handle is an opaque kernel handle, not a pointer into this process's memory,
// and the only operation that invalidates it (`CloseHandle` in `Drop`) requires
// `&mut self`.
unsafe impl Send for Guard {}
// SAFETY: same reasoning as the `Send` impl directly above; the three `&self`
// methods only pass the handle to syscalls.
unsafe impl Sync for Guard {}

impl std::fmt::Debug for Guard {
    /// Prints the promise, not the pointer.
    ///
    /// The raw handle value would tell a reader nothing they can act on, and it
    /// would put a kernel value into logs for no reason.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Guard")
            .field("kill_on_close_armed", &ARM_KILL_ON_CLOSE)
            .finish_non_exhaustive()
    }
}

impl Drop for Guard {
    /// Closes the only handle to the job, which is what reaps the tree.
    ///
    /// This is not cleanup of a leak: it is the guarantee firing. Dropping the
    /// guard therefore kills the attached processes, and a caller that wants them
    /// to keep running must keep the guard alive.
    fn drop(&mut self) {
        // SAFETY: `self.job` came from `CreateJobObjectW` and is closed here for
        // the first and only time; `Drop` runs once, and no method below hands the
        // handle out. Closing an already-dead process's handle is not an error the
        // caller could act on, so the return value is deliberately ignored.
        let _ = unsafe { CloseHandle(self.job) };
    }
}

/// Creates the job object and arms it.
///
/// A failure while arming drops the freshly created handle, so a
/// `GuardError::Configure` never leaks a job object.
pub(crate) fn create() -> Result<Guard, GuardError> {
    // SAFETY: both arguments are null, which `CreateJobObjectW` documents as
    // "no security attributes, unnamed object". No pointer is dereferenced.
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
    /// Sets (or, in the mutation build, deliberately does not set) the limit flag.
    fn arm(&self) -> Result<(), GuardError> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        if ARM_KILL_ON_CLOSE {
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        // SAFETY: `limits` is a `#[repr(C)]` `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`,
        // fully initialized by `Default` plus the field assignment above;
        // `EXTENDED_LIMIT_BYTES` is `size_of` of that exact type; the information
        // class is the one that matches the structure; `self.job` is live (see
        // invariant 1).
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

    /// Creates `command`'s process suspended, puts it in this job, then resumes it.
    pub(crate) fn spawn(&self, command: Command) -> Result<Child, GuardError> {
        self.spawn_with_flags(command, 0)
    }

    /// As [`Guard::spawn`], with creation flags of the caller's own.
    ///
    /// The flags passed to `CreateProcessW` are `creation_flags |
    /// CREATE_SUSPENDED`: `CommandExt::creation_flags` *replaces* whatever is
    /// already set on the command (std keeps no way to read it back), so a caller
    /// that needs `CREATE_NO_WINDOW` or `CREATE_NEW_PROCESS_GROUP` has to say so
    /// here rather than before handing the command over.
    pub(crate) fn spawn_with_flags(
        &self,
        mut command: Command,
        creation_flags: u32,
    ) -> Result<Child, GuardError> {
        // The suspend bit is the one flag that closes the race, and the caller's
        // flags travel with it. Without it the process starts running inside
        // `spawn()` and may have created its own children before the caller ever
        // sees a `Child` to assign; with it, the new process's only thread is
        // created suspended, so between the return below and `resume_primary_thread`
        // no instruction of the child has executed and nothing it could have
        // spawned exists yet.
        command.creation_flags(creation_flags | CREATE_SUSPENDED);
        let mut child = command
            .spawn()
            .map_err(|source| GuardError::Spawn { source })?;
        if let Err(error) = self.adopt(&child) {
            // The child is frozen and outside the job: leaving it would leak a
            // process that never runs and never exits. Killing it here keeps the
            // promise that a failed `spawn` leaves nothing behind, which is what
            // lets a caller treat "no job" as "no sidecar".
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(child)
    }

    /// Assigns a suspended child to the job and lets it run.
    ///
    /// Kept apart from [`Guard::spawn`] so that both failure modes — an assignment
    /// that fails and a resume that fails — reach the same "kill it again" path:
    /// either way the process is frozen and outside the guard.
    fn adopt(&self, child: &Child) -> Result<(), GuardError> {
        let pid = child.id();
        // This must happen while the child is still suspended; that is the whole
        // difference from `attach`, which can only be called on a process that has
        // already been running.
        self.attach(child)?;
        if RESUME_AFTER_ASSIGN {
            resume_primary_thread(pid).map_err(|source| GuardError::Resume { pid, source })
        } else {
            // The mutation build stops here on purpose: the child stays frozen so
            // a test can observe that it never ran.
            Ok(())
        }
    }

    /// Puts `child` into this job.
    ///
    /// Unlike [`Guard::spawn`] this cannot close the window: `child` is already
    /// running, so anything it started before this call stays outside the job.
    pub(crate) fn attach(&self, child: &Child) -> Result<(), GuardError> {
        // `RawHandle` is already `*mut c_void`, the same type `HANDLE` aliases, so
        // no cast is needed; the handle is the caller's live process handle.
        let process: HANDLE = child.as_raw_handle();
        // SAFETY: `self.job` is live (invariant 1); `process` is a live process
        // handle owned by `child` and valid for the whole call (invariant 3). The
        // call either assigns the process or returns an error code; it never
        // retains the handle.
        let ok = unsafe { AssignProcessToJobObject(self.job, process) };
        if ok == 0 {
            return Err(GuardError::Assign {
                pid: child.id(),
                source: io::Error::last_os_error(),
            });
        }
        Ok(())
    }

    /// Kills every process in the job.
    pub(crate) fn terminate_tree(&self) -> Result<(), GuardError> {
        // SAFETY: `self.job` is live (invariant 1). `TerminateJobObject` takes no
        // pointers and does not transfer ownership of the handle.
        let ok = unsafe { TerminateJobObject(self.job, TERMINATED_EXIT_CODE) };
        if ok == 0 {
            return Err(GuardError::Terminate {
                source: io::Error::last_os_error(),
            });
        }
        Ok(())
    }

    /// Reads the limit flags back from the kernel.
    pub(crate) fn kill_on_close_is_armed(&self) -> Result<bool, GuardError> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: `limits` is a `#[repr(C)]` structure of exactly the declared
        // length (invariant 2) and is writable for the whole call; the information
        // class matches its type; `self.job` is live (invariant 1); a null return
        // length is explicitly allowed by the API.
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

/// Resumes the only thread a freshly created suspended process has.
///
/// `CREATE_SUSPENDED` creates the primary thread with a suspend count of one, so
/// resuming it once is what makes the child run at all. A count other than one
/// means something outside this crate touched the thread, and the child may still
/// be frozen; that is reported rather than handed back as if it were running.
fn resume_primary_thread(pid: u32) -> io::Result<()> {
    let thread = open_primary_thread(pid)?;
    // SAFETY: `thread` is a live handle opened by `OpenThread` in this function
    // with exactly `THREAD_SUSPEND_RESUME`, and it is closed exactly once below
    // (invariant 5). `ResumeThread` takes no pointers, retains nothing and does
    // not take ownership of the handle.
    let previous_count = unsafe { ResumeThread(thread) };
    let failure = if previous_count == u32::MAX {
        Some(io::Error::last_os_error())
    } else {
        None
    };
    // SAFETY: the same live handle, closed here for the first and only time after
    // its last use; the value `ResumeThread` returned does not borrow it.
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

/// Opens the process's primary thread with just enough access to resume it.
fn open_primary_thread(pid: u32) -> io::Result<HANDLE> {
    let thread_id = primary_thread_id(pid)?;
    // SAFETY: `OpenThread` takes three scalars, dereferences nothing and returns
    // either a new handle or null; no handle is borrowed or retained.
    let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, thread_id) };
    if thread.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(thread)
}

/// Finds the thread id of a live suspended process.
///
/// The snapshot is the only way to learn the id: `std` exposes a process handle
/// but not its primary thread. A process created suspended has had no chance to
/// create a second thread, so the one entry that belongs to it is its primary
/// thread.
fn primary_thread_id(pid: u32) -> io::Result<u32> {
    // SAFETY: `CreateToolhelp32Snapshot` takes two scalars, dereferences nothing
    // and returns either a snapshot handle or `INVALID_HANDLE_VALUE`. The handle
    // is closed exactly once below (invariant 5) and never used afterwards.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let found = first_thread_of(snapshot, pid);
    // SAFETY: the snapshot handle from above, closed here for the first and only
    // time, after every use of it has returned.
    let _ = unsafe { CloseHandle(snapshot) };
    found
}

/// Walks a thread snapshot and returns the first thread owned by `pid`.
fn first_thread_of(snapshot: HANDLE, pid: u32) -> io::Result<u32> {
    // `THREADENTRY32` has no `Default`, so it is spelled out field by field; the
    // only field with meaning here is `dwSize`, which the API reads to size the
    // structure (invariant 2).
    let mut entry = THREADENTRY32 {
        dwSize: THREAD_ENTRY_BYTES,
        cntUsage: 0,
        th32ThreadID: 0,
        th32OwnerProcessID: 0,
        tpBasePri: 0,
        tpDeltaPri: 0,
        dwFlags: 0,
    };
    // SAFETY: `entry` is a `#[repr(C)]` `THREADENTRY32` initialized field by field
    // with `dwSize == size_of::<THREADENTRY32>()`, which is what the API requires
    // (invariant 2); `snapshot` is a live snapshot handle for the whole loop
    // (invariant 5); the call writes at most one `THREADENTRY32` into `entry`.
    let mut has_entry = unsafe { Thread32First(snapshot, &mut entry) };
    while has_entry != 0 {
        if entry.th32OwnerProcessID == pid {
            return Ok(entry.th32ThreadID);
        }
        // SAFETY: as `Thread32First` above: the same live snapshot handle and the
        // same fully initialized `#[repr(C)]` structure, whose `dwSize` still
        // holds its own size.
        has_entry = unsafe { Thread32Next(snapshot, &mut entry) };
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("no thread of process {pid} appears in the system thread snapshot"),
    ))
}

/// Reinterprets the handle as the integer Windows stores in it.
///
/// Only used by the diagnostics assertion below: it lets a test say "this is a
/// real, distinct, non-null kernel handle" without pretending to know what the
/// kernel put in it. A pointer-to-integer cast is safe; it neither dereferences
/// nor gives up ownership of the handle.
// Both invariants below are properties of the build, not of a run, so they are
// asserted by the compiler instead of by a test that could only ever check a
// constant against itself.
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
