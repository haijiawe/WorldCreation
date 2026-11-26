//! Starting the child process: the only place in this crate that spawns anything.
//!
//! Three properties are *enforced* here, because they are properties of the creation call itself:
//!
//! 1. **The working directory is the spec's.** `current_dir` is always set, so the child never
//!    inherits whatever directory the embedding program happens to have.
//! 2. **The environment is a whitelist.** `env_clear()` runs first, then exactly the names in
//!    [`ServerSpec::environment_whitelist`] are copied, and only when they exist in the launching
//!    process. A child cannot see `AWS_SECRET_ACCESS_KEY` by accident.
//! 3. **The tree is guarded.** A [`ProcessGuard`] (a Windows job object, elsewhere a documented
//!    no-op) is created *before* the spawn and attached immediately after it, so closing our
//!    handles takes the server's children with it. The known gap — the microseconds between
//!    `spawn` and `attach` — is the same gap `process-guard` documents in JOB-0015, and it is
//!    listed in `verification.md` under "not verified" rather than claimed closed.
//!
//! If the guard cannot be attached the child is killed and reaped before the error is returned:
//! a server that can outlive this process is worse than no server.

use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use process_guard::ProcessGuard;

use crate::error::McpError;
use crate::spec::ServerSpec;
use crate::wire::WireCode;

/// Starts one MCP server over stdio.
///
/// The type carries no state: every call gets its own guard, its own child and its own pipes.
/// [`StdioLauncher::launch`] is the only function in this crate that creates a process.
#[derive(Debug, Clone, Copy, Default)]
pub struct StdioLauncher;

/// A running server: its pipes, its child and the guard that owns its tree.
///
/// Handed to [`McpClient`](crate::McpClient), which owns it until the client is dropped or the
/// connection dies. The fields are private so a caller cannot drop the guard while keeping the
/// child alive — the two must die together, and only [`McpClient`](crate::McpClient) knows when.
#[derive(Debug)]
pub struct LaunchedProcess {
    child: Child,
    guard: ProcessGuard,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl LaunchedProcess {
    /// The operating-system process id, for logs.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Splits the handle into the parts the client owns.
    pub(crate) fn into_parts(self) -> (Child, ProcessGuard, ChildStdin, ChildStdout) {
        (self.child, self.guard, self.stdin, self.stdout)
    }
}

impl StdioLauncher {
    /// Validates `spec`, then starts the server it describes.
    ///
    /// # Errors
    ///
    /// * [`McpError::InvalidSpec`] when the spec breaks a rule — nothing is spawned.
    /// * [`McpError::Wire`] with [`WireCode::SpawnFailed`] when the guard cannot be created, the
    ///   executable cannot be started, its pipes are missing, or the guard cannot be attached
    ///   (in which case the just-started child is killed and reaped before returning).
    pub fn launch(spec: &ServerSpec) -> Result<LaunchedProcess, McpError> {
        spec.validate()?;

        // The guard exists before the child does: there is no window in which a child has no
        // guard because we were still building one.
        let guard = ProcessGuard::new().map_err(|error| {
            McpError::wire(
                WireCode::SpawnFailed,
                format!("no process guard for the server tree: {error}"),
            )
        })?;

        let mut command = Command::new(spec.executable());
        command
            .args(spec.arguments())
            .current_dir(spec.working_directory())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // The server's diagnostics are dropped, not interleaved with the protocol on stdout
            // and not captured into a buffer that would need a reader to drain it. A server that
            // logs without bound therefore cannot dead-lock this client on a full stderr pipe.
            .stderr(Stdio::null())
            .env_clear();
        for name in spec.environment_whitelist() {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }

        let mut child = command.spawn().map_err(|error| {
            McpError::wire(
                WireCode::SpawnFailed,
                format!(
                    "cannot start {} in {}: {error}",
                    spec.executable().display(),
                    spec.working_directory().display()
                ),
            )
        })?;

        if let Err(error) = guard.attach(&child) {
            // Reap what we just started: returning with a live, unguarded child would be the one
            // outcome this module exists to prevent.
            terminate(&guard, &mut child);
            return Err(McpError::wire(
                WireCode::SpawnFailed,
                format!("cannot attach the server to its process guard: {error}"),
            ));
        }

        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            terminate(&guard, &mut child);
            return Err(McpError::wire(
                WireCode::SpawnFailed,
                "the server was started without the piped stdin/stdout it was asked for",
            ));
        };

        Ok(LaunchedProcess {
            child,
            guard,
            stdin,
            stdout,
        })
    }
}

/// Kills the whole tree and reaps the child, returning a description of any step that failed.
///
/// Best-effort by design: the caller is already on an error path and needs the child gone, not a
/// second error to report. `child.wait()` always runs, because a killed child that is never
/// waited on stays a zombie on Unix.
pub(crate) fn terminate(guard: &ProcessGuard, child: &mut Child) -> Option<String> {
    let mut problems = Vec::new();
    if let Err(error) = guard.terminate_tree() {
        problems.push(format!("terminate_tree: {error}"));
    }
    if let Err(error) = child.kill() {
        // Killing an already-dead child is not a failure: the goal is "not running", and it is
        // not running.
        problems.push(format!("kill: {error}"));
    }
    if let Err(error) = child.wait() {
        problems.push(format!("wait: {error}"));
    }
    if problems.is_empty() {
        None
    } else {
        Some(problems.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::StdioLauncher;
    use crate::error::McpError;
    use crate::spec::ServerSpec;
    use crate::wire::WireCode;
    use std::path::PathBuf;

    fn absolute(name: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:\\mcp\\{name}"))
        } else {
            PathBuf::from(format!("/mcp/{name}"))
        }
    }

    #[test]
    fn an_invalid_spec_is_refused_before_anything_is_spawned() {
        let spec = ServerSpec::new(PathBuf::from("relative.exe"), absolute("work"));
        let error = StdioLauncher::launch(&spec).expect_err("a relative executable is refused");
        assert_eq!(
            error,
            McpError::InvalidSpec(crate::spec::SpecError::PathNotAbsolute)
        );
        assert_eq!(error.code(), None);
    }

    #[test]
    fn a_missing_executable_is_a_spawn_failure_not_a_panic() {
        let directory = if cfg!(windows) {
            PathBuf::from("C:\\mcp\\does-not-exist")
        } else {
            PathBuf::from("/mcp/does-not-exist")
        };
        let spec = ServerSpec::new(directory.join("no-such-server.exe"), directory);
        let error = StdioLauncher::launch(&spec).expect_err("a missing executable is refused");
        assert_eq!(error.code(), Some(WireCode::SpawnFailed));
        assert!(
            error
                .detail()
                .expect("a spawn failure explains itself")
                .contains("cannot start"),
            "unexpected detail: {error}"
        );
    }
}
