//! 启动子进程：本 crate 中唯一会 spawn 东西的地方。
//!
//! 有三条性质在*这里*被强制，因为它们本身就是创建调用自身的性质：
//!
//! 1. **工作目录就是 spec 给的那个。**`current_dir` 总是被设置，子进程因此永远不会
//!    继承宿主程序碰巧所处的目录。
//! 2. **环境是白名单。** 先执行 `env_clear()`，随后只复制
//!    [`ServerSpec::environment_whitelist`] 中列出的名字，且仅当它们在启动
//!    进程中存在时才复制。子进程不可能意外看到 `AWS_SECRET_ACCESS_KEY`。
//! 3. **进程树处于守卫之下。**一个 [`ProcessGuard`]（Windows 上是 job 对象，其它平台上是有文档
//!    说明的 no-op）在 spawn *之前*创建，并在 spawn 之后立刻挂上，因此关闭我们的
//!    句柄会连服务器的子进程一起带走。已知的缺口 —— `spawn` 与 `attach` 之间的
//!    几微秒 —— 与 `process-guard` 在 JOB-0015 中记录的是同一个缺口，它
//!    列在 `verification.md` 的「未验证」之下，而不是声称已经闭合。
//!
//! 如果守卫挂不上，子进程会在返回错误之前被杀掉并回收：
//! 一个能比本进程活得更久的服务器，还不如没有服务器。

use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use process_guard::ProcessGuard;

use crate::error::McpError;
use crate::spec::ServerSpec;
use crate::wire::WireCode;

/// 通过 stdio 启动一个 MCP 服务器。
///
/// 该类型不携带状态：每次调用都得到自己的守卫、自己的子进程和自己的管道。
/// [`StdioLauncher::launch`] 是本 crate 中唯一创建进程的函数。
#[derive(Debug, Clone, Copy, Default)]
pub struct StdioLauncher;

/// 一个正在运行的服务器：它的管道、它的子进程，以及拥有其进程树的守卫。
///
/// 交给 [`McpClient`](crate::McpClient)，由它一直持有，直到客户端被丢弃或
/// 连接死去。字段是私有的，因此调用方无法在保住子进程的同时丢掉守卫 ——
/// 这两者必须同生共死，而只有 [`McpClient`](crate::McpClient) 知道何时该收场。
#[derive(Debug)]
pub struct LaunchedProcess {
    child: Child,
    guard: ProcessGuard,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl LaunchedProcess {
    /// 操作系统进程 id，用于日志。
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// 把句柄拆成客户端持有的那几部分。
    pub(crate) fn into_parts(self) -> (Child, ProcessGuard, ChildStdin, ChildStdout) {
        (self.child, self.guard, self.stdin, self.stdout)
    }
}

impl StdioLauncher {
    /// 先校验 `spec`，再启动它描述的服务器。
    ///
    /// # 错误
    ///
    /// * spec 违反某条规则时返回 [`McpError::InvalidSpec`] —— 不会 spawn 任何进程。
    /// * 守卫创建不出来、可执行文件启动不了、管道缺失，或守卫挂不上时，返回
    ///   [`McpError::Wire`] 带 [`WireCode::SpawnFailed`]
    ///   （最后一种情况下，刚启动的子进程会在返回前被杀掉并回收）。
    pub fn launch(spec: &ServerSpec) -> Result<LaunchedProcess, McpError> {
        spec.validate()?;

        // 守卫先于子进程存在：不存在「子进程已经跑起来，而我们还在造守卫」的
        // 窗口期。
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
            // 服务器的诊断输出被丢弃：不与 stdout 上的协议交错，
            // 也不捕获进一个需要读线程去排空的缓冲区。因此一个无限制写日志的服务器
            // 不可能因为 stderr 管道写满而把本客户端死锁。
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
            // 回收我们刚启动的东西：带着一个活着的、无守卫的子进程返回，正是
            // 本模块存在要防止的那一个结果。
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

/// 杀掉整棵进程树并回收子进程，返回任何失败步骤的描述。
///
/// 设计上就是尽力而为：调用方已经在错误路径上，需要的是子进程消失，而不是
/// 再来一个错误去报告。`child.wait()` 总会执行，因为在 Unix 上一个被杀掉却从不
/// 被等待的子进程会一直是个僵尸。
pub(crate) fn terminate(guard: &ProcessGuard, child: &mut Child) -> Option<String> {
    let mut problems = Vec::new();
    if let Err(error) = guard.terminate_tree() {
        problems.push(format!("terminate_tree: {error}"));
    }
    if let Err(error) = child.kill() {
        // 杀掉一个已经死掉的子进程不算失败：目标是「别在跑」，而它确实
        // 没在跑。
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
