//! 基于 stdio 的 Model Context Protocol 客户端，以及隔离它所对话的那台服务器的启动器。
//!
//! 本 crate 是整个工作区中**唯一**启动并对话 MCP 服务器的地方。它之所以独立成 crate 只有一个
//! 理由：`agent-runtime` 是 `io_free` 的 —— 它的源码不得包含进程、文件系统、网络或环境访问
//! —— 而 MCP 客户端*恰恰*全是这些访问。于是分工是：
//!
//! * **这里** —— [`ServerSpec`] 值、在显式工作目录与白名单环境、进程树守卫之下启动子进程的
//!   [`StdioLauncher`]、JSON-RPC 子集、各种超时，以及把一个已死的服务器变成值而不是 panic
//!   的状态机；
//! * **`agent-runtime`** —— 能力裁决：哪些服务器可以存在、每个服务器被允许触达什么，以及
//!   每一次授予与拒绝的审计记录。
//!
//! # 本 crate 做什么
//!
//! * 从绝对路径的可执行文件启动服务器，使用显式工作目录、由 `env_clear()` 加白名单构造的
//!   环境、丢弃到空设备的 `stderr`，并在 spawn 之后立即把进程树挂到 `process-guard` 的 job
//!   对象（Windows）上。
//! * 每行一条 JSON-RPC 消息：严格的 `protocolVersion` 协商 `initialize`、`tools/list`、
//!   `tools/call`，其余一切按已写入文档的忽略策略处理。
//! * 通过等待表把回复按 `id` 匹配到请求，因此乱序到达的回复 —— 或无人发过该 id 的游离回复 ——
//!   都不会让消息流失步。
//! * 强制执行启动超时、单次调用超时与空闲超时，任一超时都会杀掉并回收子进程。
//! * 把每种失败报告为封闭集合中的一个 [`WireCode`]，把每次死亡报告为可通过
//!   [`McpClient::death`] 取得的 [`Notice`]。
//! * 一旦连接进入 [`ClientState::Dead`] 就拒绝后续调用，而不是 panic。
//!
//! # 本 crate 不做什么
//!
//! * **没有 HTTP/SSE 传输。** 只有 stdio。
//! * **没有资源订阅、没有 prompts、没有 sampling、没有 roots、没有 elicitation。**
//!   服务器发往客户端的请求一律以 `-32601` 应答，并记录为 [`WireCode::UnknownMethod`]。
//! * **没有沙箱。** 工作目录与环境之所以被强制，是因为创建调用设置了它们。服务器*声明*的
//!   目录与主机由 `agent-runtime` 对照能力授予检查，本 crate 自己的强制仅限于「可执行文件
//!   位于某个已声明目录之内」。敌意服务器仍可打开其用户账户能触达的任何路径或套接字；这一
//!   差距记录在 `jobs/JOB-0022-mcp-client/verification.md` 中，不得被读作隔离。
//! * **没有重连或重启。** 死掉的客户端一直死着；重启是 supervisor 的决定，不是本 crate 的。
//!
//! # 示例
//!
//! ```no_run
//! use mcp_client::{McpClient, McpError, ServerSpec};
//! use serde_json::json;
//! use std::path::PathBuf;
//!
//! # fn main() -> Result<(), McpError> {
//! let directory = PathBuf::from("C:\\mcp\\example");
//! let spec = ServerSpec::new(directory.join("server.exe"), &directory)
//!     .with_environment_whitelist(["PATH".to_owned()]);
//!
//! let mut client = McpClient::start(spec)?;
//! for tool in client.list_tools()? {
//!     println!("{}", tool.name());
//! }
//! let result = client.call_tool("echo", json!({"text": "hello"}))?;
//! println!("{}", result.raw());
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod client;
pub mod error;
mod jsonrpc;
pub mod launcher;
pub mod spec;
pub mod wire;

pub use client::{
    CLIENT_NAME, ClientState, MAX_TOOL_NAME_BYTES, McpClient, McpDispatch, McpToolCall,
    ToolCallResult, ToolDescriptor,
};
pub use error::{McpError, Notice};
pub use launcher::{LaunchedProcess, StdioLauncher};
pub use spec::{
    DEFAULT_CALL_TIMEOUT, DEFAULT_IDLE_TIMEOUT, DEFAULT_MAX_FRAME_BYTES, DEFAULT_START_TIMEOUT,
    MAX_ALLOWED_DIRECTORIES, MAX_ALLOWED_HOSTS, MAX_ARGUMENT_BYTES, MAX_ARGUMENTS,
    MAX_ENVIRONMENT_NAME_BYTES, MAX_ENVIRONMENT_NAMES, MAX_EXECUTABLE_BYTES, MAX_FRAME_BYTES_LIMIT,
    MAX_TIMEOUT, MIN_FRAME_BYTES_LIMIT, MIN_TIMEOUT, PROTOCOL_VERSION, ServerSpec, SpecError,
};
pub use wire::WireCode;
