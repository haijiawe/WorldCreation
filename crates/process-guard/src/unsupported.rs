//! The backend for every platform that has no kill-on-close mechanism.
//!
//! This is not a stub waiting to be filled in. Windows' job objects are a kernel
//! feature with no portable equivalent: POSIX process groups can be signalled,
//! but a group is not closed by the death of the process that made it, and a
//! grandchild that calls `setsid` leaves the group anyway. Rather than pretend,
//! this crate compiles to the implementation below on such a platform, and says
//! in public API terms what it is worth:
//!
//! * [`crate::PLATFORM_GUARDS_ON_CLOSE`] is `false`;
//! * [`crate::ProcessGuard::kill_on_close_is_armed`] answers `false`;
//! * [`crate::ProcessGuard::spawn`] is an ordinary spawn that protects nothing;
//! * [`crate::ProcessGuard::attach`] accepts the child and does nothing;
//! * [`crate::ProcessGuard::terminate_tree`] reports success and kills nothing.
//!
//! A caller that needs a hard guarantee on such a platform must arrange one
//! itself (a supervisor process, a service manager that tracks the tree by cgroup
//! or service unit). The point of this module is that a build on that platform
//! cannot accidentally claim it has one.
//!
//! The type holds no handle and no resources: dropping it releases nothing,
//! which is exactly what "no guarantee" means.

use std::process::{Child, Command};

use crate::GuardError;

/// A guard that owns nothing and promises nothing.
pub(crate) struct Guard;

impl std::fmt::Debug for Guard {
    /// Says plainly that this backend has no operating-system object behind it.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Guard(no-op: this platform has no kill-on-close)")
    }
}

/// Succeeds without creating anything.
///
/// The signature matches the Windows backend so that the crate's public API is
/// identical everywhere: a caller does not have to `cfg` its own code, only its
/// expectations.
pub(crate) fn create() -> Result<Guard, GuardError> {
    Ok(Guard)
}

impl Guard {
    /// Spawns the command exactly as `std` would, and protects nothing.
    ///
    /// There is no suspended state to create a child in on this platform and no
    /// job to put it in, so the honest implementation is the plain one. The caller
    /// that needs to know can ask [`crate::PLATFORM_GUARDS_ON_CLOSE`] or
    /// [`Guard::kill_on_close_is_armed`]; this call does not pretend otherwise and
    /// has no reason to fail where `std` would not.
    pub(crate) fn spawn(&self, mut command: Command) -> Result<Child, GuardError> {
        command
            .spawn()
            .map_err(|source| GuardError::Spawn { source })
    }

    /// As [`Guard::spawn`], passing the caller's creation flags through unchanged.
    ///
    /// This platform has no job and no suspended state, but the flags are the
    /// caller's own request to the platform's process creation, not a promise this
    /// crate makes: dropping them would silently change the caller's behaviour, so
    /// they are applied and nothing else is claimed. Only Windows has creation
    /// flags, which is why this exists only in the Windows build of this backend.
    #[cfg(windows)]
    pub(crate) fn spawn_with_flags(
        &self,
        mut command: Command,
        creation_flags: u32,
    ) -> Result<Child, GuardError> {
        use std::os::windows::process::CommandExt;

        command.creation_flags(creation_flags);
        command
            .spawn()
            .map_err(|source| GuardError::Spawn { source })
    }

    /// Accepts the child and does nothing.
    ///
    /// `child` is unused *by design*: there is no job to put it in. The parameter
    /// is kept so that a call that compiles on Windows compiles here too.
    pub(crate) fn attach(&self, child: &Child) -> Result<(), GuardError> {
        let _ = child;
        Ok(())
    }

    /// Reports success; nothing is armed, so this is the honest answer.
    pub(crate) fn kill_on_close_is_armed(&self) -> Result<bool, GuardError> {
        Ok(false)
    }

    /// Reports success and terminates nothing.
    ///
    /// Deliberately not implemented as "kill the child": this type was never told
    /// about a process tree, and killing one process while claiming to have
    /// killed a tree would be a worse lie than doing nothing.
    pub(crate) fn terminate_tree(&self) -> Result<(), GuardError> {
        Ok(())
    }
}
