//! 活着的连接：一个子进程、一个读线程、一张 `id -> waiter` 等待表。
//!
//! # 状态机
//!
//! ```text
//!   start() ──► Starting ──initialize ok──► Ready ──death──► Dead
//!                  └──────────death──────────┘
//! ```
//!
//! `Dead` 是吸收态：客户端一旦进入该状态，之后每次调用都以 [`WireCode::AlreadyDead`] 拒绝。
//! 本模块不会因为服务器行为异常而 panic：每条失败路径都会杀掉并回收子进程，
//! 在 [`McpClient::death`] 上记录恰好一条 [`Notice`]，并返回 [`McpError`]。
//! 崩溃是一个值，不是一次栈展开。
//!
//! # 超时在哪里生效
//!
//! * **启动：**`initialize` 交换必须在
//!   [`ServerSpec::start_timeout`](crate::ServerSpec::start_timeout) 之内完成，否则子进程被
//!   杀掉并返回 [`WireCode::StartTimeout`]。
//! * **调用：**每次 `tools/list` / `tools/call` 都有
//!   [`ServerSpec::call_timeout`](crate::ServerSpec::call_timeout)，超时则子进程被杀掉
//!   并返回 [`WireCode::CallTimeout`]。
//! * **空闲：**管道的静默时间不得超过
//!   [`ServerSpec::idle_timeout`](crate::ServerSpec::idle_timeout)。空闲是被*查询*的，而不是
//!   被监视的：这里没有监视线程，因此宿主程序必须调用
//!   [`McpClient::state`]（或拥有该服务器的监管循环），随后超时才会
//!   杀掉子进程。一个从没有人查询状态的客户端会一直活着 —— 这是一次
//!   有意的取舍（每个服务器不多开一个线程），它作为偏差记录在
//!   `jobs/JOB-0022-mcp-client/verification.md` 中。
//!
//! # 读线程
//!
//! 每个服务器一个线程，阻塞在子进程的 stdout 上，一次解出一帧并把它路由出去。
//! 该线程是*分离*的：管道关闭时它自行结束，而杀掉并回收子进程保证了这一点；
//! 若去 join 它，只有孙子进程一直持有管道写端时才可能挂住。它
//! 不会因为协议出错而 panic —— 它把故障交给等待者，然后停止。

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use process_guard::ProcessGuard;
use serde_json::{Value, json};

use crate::error::{McpError, Notice};
use crate::jsonrpc::{
    Incoming, JSONRPC_METHOD_NOT_FOUND, METHOD_INITIALIZE, METHOD_INITIALIZED_NOTIFICATION,
    METHOD_TOOLS_CALL, METHOD_TOOLS_LIST, ResponsePayload, ResponseRouter, Routed,
    encode_error_response, encode_notification, encode_request, parse_message,
};
use crate::launcher::{StdioLauncher, terminate};
use crate::spec::{PROTOCOL_VERSION, ServerSpec};
use crate::wire::WireCode;

/// 本客户端会发送的工具名长度上限，单位为字节。
pub const MAX_TOOL_NAME_BYTES: usize = 64;

/// 本客户端在 `initialize` 中报告的名称。
pub const CLIENT_NAME: &str = "worldcreation-mcp-client";

/// 为调用方保留多少条非致命通知，超出后丢弃最旧的一条。
const MAX_RETAINED_NOTICES: usize = 64;

/// [`McpClient::shutdown`] 等待一个被礼貌关闭的 stdin 结束服务器的时间。
const SHUTDOWN_GRACE: Duration = Duration::from_millis(250);

/// 本模块中所有有界等待共用的轮询间隔。
const POLL_INTERVAL: Duration = Duration::from_millis(5);

/// 一条连接在其生命周期中所处的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientState {
    /// 子进程已运行，但握手尚未完成。
    Starting,
    /// 握手已完成，可以发送请求。
    Ready,
    /// 连接已终结，之后每次调用都会被拒绝。
    Dead,
}

impl ClientState {
    /// 写日志时使用的稳定写法。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Dead => "dead",
        }
    }
}

impl std::fmt::Display for ClientState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 服务器对外声明的一个工具。
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDescriptor {
    name: String,
    description: Option<String>,
    input_schema: Value,
}

impl ToolDescriptor {
    /// `tools/call` 必须使用的工具名。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 服务器给出的描述（若它提供了的话）。
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// 服务器为参数声明的 JSON Schema。
    pub fn input_schema(&self) -> &Value {
        &self.input_schema
    }

    /// 解析 `tools/list` 结果中的一条条目。
    fn parse(value: &Value) -> Option<Self> {
        let name = value.get("name")?.as_str()?.to_owned();
        if name.is_empty() || name.len() > MAX_TOOL_NAME_BYTES {
            return None;
        }
        let description = value
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let input_schema = value
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({}));
        Some(Self {
            name,
            description,
            input_schema,
        })
    }
}

/// 一条 `tools/call` 请求，即能力层交给派发器时的样子。
#[derive(Debug, Clone, PartialEq)]
pub struct McpToolCall {
    name: String,
    arguments: Value,
}

impl McpToolCall {
    /// 以 `arguments`（一个 JSON 对象）调用 `name`。
    pub fn new(name: impl Into<String>, arguments: Value) -> Self {
        Self {
            name: name.into(),
            arguments,
        }
    }

    /// 工具名。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 参数对象。
    pub fn arguments(&self) -> &Value {
        &self.arguments
    }
}

/// 服务器对 `tools/call` 的应答，原样保留。
///
/// MCP 的内容模型（文本/图片/资源块、结构化内容）被有意地不建模：
/// 本客户端只把结果值转发出去，由调用方决定某个块是什么意思。
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallResult {
    raw: Value,
}

impl ToolCallResult {
    /// 围绕一个原始应答体构造结果。
    pub fn from_raw(raw: Value) -> Self {
        Self { raw }
    }

    /// JSON-RPC 回复中原始的 `result` 成员。
    pub fn raw(&self) -> &Value {
        &self.raw
    }

    /// 服务器是否把这次调用标记为工具级错误（`isError: true`）。
    pub fn is_error(&self) -> bool {
        self.raw
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
}

/// 任何能够执行已授权 `tools/call` 的东西。
///
/// `agent-runtime` 里的能力层拥有*决策*；本 trait 命名的是它把决策交给的
/// *执行*者。把两者分开，运行时才能在从不触碰管道的前提下为调用设闸，
/// 也才能在测试里用一个进程内的假实现顶替服务器。
pub trait McpDispatch {
    /// 执行 `call`。
    ///
    /// # 错误
    ///
    /// 与 [`McpClient::call_tool`] 返回的一致：一个封闭集合内的 [`WireCode`] 加一段细节。
    fn dispatch_tool_call(&mut self, call: &McpToolCall) -> Result<ToolCallResult, McpError>;
}

/// 一个活着的 MCP 服务器。
#[derive(Debug)]
pub struct McpClient {
    spec: ServerSpec,
    child: Child,
    guard: ProcessGuard,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    shared: Arc<Mutex<Shared>>,
    next_id: u64,
    state: ClientState,
    notices: Vec<Notice>,
    death: Option<Notice>,
    ignored_notifications: u64,
}

/// 读线程与调用线程共同需要的东西。
#[derive(Debug)]
struct Shared {
    router: ResponseRouter,
    notices: Vec<Notice>,
    notices_dropped: u64,
    ignored_notifications: u64,
    last_activity: Instant,
}

impl Shared {
    fn new() -> Self {
        Self {
            router: ResponseRouter::new(),
            notices: Vec::new(),
            notices_dropped: 0,
            ignored_notifications: 0,
            last_activity: Instant::now(),
        }
    }

    /// 记录一次非致命事件，缓冲区满时丢弃最旧的一条。
    fn note(&mut self, notice: Notice) {
        if self.notices.len() >= MAX_RETAINED_NOTICES {
            self.notices.remove(0);
            self.notices_dropped += 1;
        }
        self.notices.push(notice);
    }
}

/// 加锁一个互斥量并忽略中毒状态：一个 panic 的读线程不得把之后的每次调用
/// 都变成又一次 panic。
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl McpClient {
    /// 启动 `spec` 描述的服务器并完成 `initialize` 握手。
    ///
    /// # 错误
    ///
    /// * [`McpError::InvalidSpec`] —— spec 违反了某条规则，什么也没有启动。
    /// * [`McpError::Wire`] 带 [`WireCode::SpawnFailed`] —— 子进程无法创建或
    ///   无法纳入守卫。
    /// * [`McpError::Wire`] 带 [`WireCode::StartTimeout`] —— 握手未能在
    ///   [`ServerSpec::start_timeout`] 内完成，子进程已被杀掉。
    /// * [`McpError::Wire`] 带 [`WireCode::ProcessExited`] / [`WireCode::BrokenFrame`] /
    ///   [`WireCode::FrameTooLarge`] / [`WireCode::MalformedJson`] /
    ///   [`WireCode::UnexpectedPayload`] —— 传输在握手期间失败。
    /// * [`McpError::Wire`] 带 [`WireCode::ProtocolVersionMismatch`] 或
    ///   [`WireCode::HandshakeRefused`] —— 服务器应答了，但应答不可接受。
    pub fn start(spec: ServerSpec) -> Result<Self, McpError> {
        let launched = StdioLauncher::launch(&spec)?;
        let (child, guard, stdin, stdout) = launched.into_parts();

        let shared = Arc::new(Mutex::new(Shared::new()));
        let stdin = Arc::new(Mutex::new(Some(stdin)));

        let mut client = Self {
            spec,
            child,
            guard,
            stdin,
            shared,
            next_id: 1,
            state: ClientState::Starting,
            notices: Vec::new(),
            death: None,
            ignored_notifications: 0,
        };
        client.spawn_reader(stdout)?;
        client.handshake()?;
        client.state = ClientState::Ready;
        Ok(client)
    }

    /// 启动本客户端所用的 spec。
    pub fn spec(&self) -> &ServerSpec {
        &self.spec
    }

    /// 服务器的操作系统进程 id，用于日志。
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// 服务器的进程树在当前平台上是否真的处于守卫之下。
    ///
    /// 在 `process-guard` 有文档说明不做事（no-op）的平台上为 `false`；守卫无法回答时
    /// 也为 `false` —— 此时进程树*不*被认为处于守卫之下，调用方应当把隔离声明
    /// 当作未经验证，而不是想当然。
    pub fn tree_guard_armed(&self) -> bool {
        self.guard.kill_on_close_is_armed().unwrap_or(false)
    }

    /// 做完所有可能改变状态的检查之后的当前状态。
    ///
    /// 依次检查：读线程给出的致命通知、子进程自身的退出状态、以及空闲
    /// 预算。其中任何一项都能把客户端推到 [`ClientState::Dead`] 并杀掉子进程。
    pub fn state(&mut self) -> ClientState {
        self.refresh();
        self.state
    }

    /// 连接为何死去（若已死）。
    pub fn death(&self) -> Option<&Notice> {
        self.death.as_ref()
    }

    /// 到目前为止按顺序记录的全部非致命传输事件。
    pub fn notices(&self) -> &[Notice] {
        &self.notices
    }

    /// 已接受并忽略的服务器通知条数。
    pub fn ignored_notifications(&self) -> u64 {
        self.ignored_notifications
    }

    /// 询问服务器声明的每一个工具。
    ///
    /// # 错误
    ///
    /// [`McpError::Wire`] 带 [`WireCode::CallTimeout`]、一个传输类代码，或
    /// [`WireCode::AlreadyDead`]。
    pub fn list_tools(&mut self) -> Result<Vec<ToolDescriptor>, McpError> {
        let body = self.request_result(METHOD_TOOLS_LIST, json!({}))?;
        let tools = body.get("tools").and_then(Value::as_array).ok_or_else(|| {
            self.fail(
                WireCode::UnexpectedPayload,
                "a tools/list result needs a tools array".to_owned(),
            )
        })?;
        let mut described = Vec::with_capacity(tools.len());
        for tool in tools {
            let Some(tool) = ToolDescriptor::parse(tool) else {
                return Err(self.fail(
                    WireCode::UnexpectedPayload,
                    "a tools/list entry needs a non-empty name within its byte cap".to_owned(),
                ));
            };
            described.push(tool);
        }
        Ok(described)
    }

    /// 原始的 `tools/list` 结果，供需要本 crate 未建模字段的调用方使用。
    ///
    /// # 错误
    ///
    /// 同 [`McpClient::list_tools`]。
    pub fn list_tools_raw(&mut self) -> Result<Value, McpError> {
        self.request_result(METHOD_TOOLS_LIST, json!({}))
    }

    /// 调用一个工具。
    ///
    /// # 错误
    ///
    /// [`McpError::Wire`] 带 [`WireCode::CallTimeout`]、[`WireCode::JsonRpcError`]（服务器
    /// 拒绝）、[`WireCode::UnknownMethod`]（服务器称该方法不存在）、
    /// [`WireCode::UnexpectedPayload`]（名称或参数违反规则）、一个传输类代码，或
    /// [`WireCode::AlreadyDead`]。
    pub fn call_tool(&mut self, name: &str, arguments: Value) -> Result<ToolCallResult, McpError> {
        if name.is_empty() || name.len() > MAX_TOOL_NAME_BYTES {
            return Err(self.fail(
                WireCode::UnexpectedPayload,
                format!("a tool name must be non-empty and at most {MAX_TOOL_NAME_BYTES} bytes"),
            ));
        }
        if !arguments.is_object() {
            return Err(self.fail(
                WireCode::UnexpectedPayload,
                "tools/call arguments must be a JSON object".to_owned(),
            ));
        }
        let body = self.request_result(
            METHOD_TOOLS_CALL,
            json!({ "name": name, "arguments": arguments }),
        )?;
        Ok(ToolCallResult::from_raw(body))
    }

    /// 先礼貌地关闭管道，再杀掉剩下的一切。
    ///
    /// 幂等。若有杀进程时的问题就返回它们，而不是报失败：调用方要关掉服务器，
    /// 需要的是它消失，不是再收一个错误。
    pub fn shutdown(&mut self) -> Option<String> {
        if self.state == ClientState::Dead {
            return None;
        }
        // 丢弃唯一的 stdin 句柄就是礼貌关闭：服务器会看到 EOF。
        let taken = lock(&self.stdin).take();
        drop(taken);

        let deadline = Instant::now() + SHUTDOWN_GRACE;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {}
                Err(_) => break,
            }
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(POLL_INTERVAL);
        }

        let problems = terminate(&self.guard, &mut self.child);
        self.state = ClientState::Dead;
        self.shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .router
            .fail_all(WireCode::AlreadyDead, "the client was shut down".to_owned());
        problems
    }

    /// 发送握手并协商协议版本。
    fn handshake(&mut self) -> Result<(), McpError> {
        let timeout = self.spec.start_timeout();
        let params = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": CLIENT_NAME,
                "version": env!("CARGO_PKG_VERSION"),
            },
        });
        let (id, receiver) = self.begin_request(METHOD_INITIALIZE, &params)?;
        let payload = self.await_reply(id, receiver, timeout, WireCode::StartTimeout)?;
        let result = match payload {
            ResponsePayload::Result(result) => result,
            ResponsePayload::Error { code, message } => {
                return Err(self.fail(
                    WireCode::HandshakeRefused,
                    format!("the server refused initialize with error {code}: {message}"),
                ));
            }
        };

        match result.get("protocolVersion").and_then(Value::as_str) {
            Some(version) if version == PROTOCOL_VERSION => {}
            Some(version) => {
                return Err(self.fail(
                    WireCode::ProtocolVersionMismatch,
                    format!(
                        "the server speaks protocol version {version}, this client speaks {PROTOCOL_VERSION}"
                    ),
                ));
            }
            None => {
                return Err(self.fail(
                    WireCode::ProtocolVersionMismatch,
                    "the server did not name a protocol version".to_owned(),
                ));
            }
        }

        let notification = encode_notification(METHOD_INITIALIZED_NOTIFICATION, &json!({}));
        self.write_line(&notification)?;
        Ok(())
    }

    /// 发送一条调用方需要其应答体的请求，并把 JSON-RPC 错误映射为代码。
    fn request_result(&mut self, method: &str, params: Value) -> Result<Value, McpError> {
        let timeout = self.spec.call_timeout();
        let (id, receiver) = self.begin_request(method, &params)?;
        let payload = self.await_reply(id, receiver, timeout, WireCode::CallTimeout)?;
        match payload {
            ResponsePayload::Result(result) => Ok(result),
            ResponsePayload::Error { code, message } => {
                let wire = if code == JSONRPC_METHOD_NOT_FOUND {
                    WireCode::UnknownMethod
                } else {
                    WireCode::JsonRpcError
                };
                // 用 JSON-RPC 错误作答的服务器是在应答，不是在死掉：这是一次
                // 消息级失败，因此传输保持原样。
                Err(McpError::wire(
                    wire,
                    format!("{method} failed with error {code}: {message}"),
                ))
            }
        }
    }

    /// 先登记一个等待者，再写出请求。
    ///
    /// `Starting` 状态的客户端可以发送：握手是唯一发生在
    /// [`ClientState::Ready`] 之前的请求，而只有 [`McpClient::start`] 会把客户端留在这个窗口里。
    /// `Dead` 状态的客户端不可以，而这正是 [`WireCode::AlreadyDead`] 存在的意义。
    fn begin_request(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<(u64, Receiver<Incoming>), McpError> {
        self.refresh();
        if self.state == ClientState::Dead {
            return Err(self.fail(
                WireCode::AlreadyDead,
                format!("the client is {} and cannot send {method}", self.state),
            ));
        }
        let id = self.next_id;
        self.next_id += 1;
        let receiver = {
            let mut shared = lock(&self.shared);
            shared.router.expect(id)
        };
        let line = encode_request(id, method, params);
        if let Err(error) = self.write_line(&line) {
            lock(&self.shared).router.abandon(id);
            return Err(error);
        }
        Ok((id, receiver))
    }

    /// 在硬性截止时间之内等待对 `id` 的回复。
    fn await_reply(
        &mut self,
        id: u64,
        receiver: Receiver<Incoming>,
        timeout: Duration,
        timeout_code: WireCode,
    ) -> Result<ResponsePayload, McpError> {
        let deadline = Instant::now()
            .checked_add(timeout)
            .unwrap_or_else(Instant::now);
        loop {
            let now = Instant::now();
            if now >= deadline {
                lock(&self.shared).router.abandon(id);
                return Err(self.fail(
                    timeout_code,
                    format!("no reply within {} ms", timeout.as_millis()),
                ));
            }
            match receiver.recv_timeout(deadline - now) {
                Ok(Incoming::Response { payload, .. }) => return Ok(payload),
                Ok(Incoming::Fault { code, detail }) => {
                    if code.ends_connection() {
                        return Err(self.fail(code, detail));
                    }
                    // 消息级故障：回复仍可能到达，因此记录它并继续
                    // 等到截止时间。
                    self.push_notice(Notice::new(code, detail));
                }
                Ok(_) => continue,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    lock(&self.shared).router.abandon(id);
                    return Err(self.fail(
                        WireCode::ProcessExited,
                        "the reader thread stopped before the reply arrived".to_owned(),
                    ));
                }
            }
        }
    }

    /// 写出一帧及其换行符并刷新。
    fn write_line(&mut self, line: &str) -> Result<(), McpError> {
        if let Err(detail) = write_attempt(&self.stdin, line) {
            return Err(self.fail(WireCode::IoError, detail));
        }
        lock(&self.shared).last_activity = Instant::now();
        Ok(())
    }

    /// 让连接失败：记录死亡、杀掉进程树并返回错误。
    fn fail(&mut self, code: WireCode, detail: String) -> McpError {
        let mut detail = detail;
        if self.state != ClientState::Dead {
            self.state = ClientState::Dead;
            let taken = lock(&self.stdin).take();
            drop(taken);
            self.shared
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .router
                .fail_all(WireCode::AlreadyDead, "the client died".to_owned());
            if let Some(problems) = terminate(&self.guard, &mut self.child) {
                detail = format!("{detail} ({problems})");
            }
            self.death = Some(Notice::new(code, detail.clone()));
        }
        McpError::wire(code, detail)
    }

    /// 重新读取所有可能改变状态的东西。
    fn refresh(&mut self) {
        if self.state == ClientState::Dead {
            return;
        }
        let (drained, ignored) = {
            let mut shared = lock(&self.shared);
            (
                std::mem::take(&mut shared.notices),
                std::mem::take(&mut shared.ignored_notifications),
            )
        };
        self.ignored_notifications += ignored;
        let mut fatal = None;
        for notice in drained {
            if notice.code().ends_connection() && fatal.is_none() {
                fatal = Some((notice.code(), notice.detail().to_owned()));
            } else {
                self.push_notice(notice);
            }
        }
        if let Some((code, detail)) = fatal {
            self.state = ClientState::Dead;
            let taken = lock(&self.stdin).take();
            drop(taken);
            let mut detail = detail;
            if let Some(problems) = terminate(&self.guard, &mut self.child) {
                detail = format!("{detail} ({problems})");
            }
            self.death = Some(Notice::new(code, detail));
            return;
        }

        match self.child.try_wait() {
            Ok(Some(status)) => {
                let _ = self.fail(
                    WireCode::ProcessExited,
                    format!("the server exited with {status}"),
                );
            }
            Ok(None) => {}
            Err(error) => {
                let _ = self.fail(
                    WireCode::IoError,
                    format!("cannot poll the server process: {error}"),
                );
            }
        }

        if self.state != ClientState::Dead {
            let idle = lock(&self.shared).last_activity.elapsed();
            let idle_timeout = self.spec.idle_timeout();
            if idle > idle_timeout {
                let _ = self.fail(
                    WireCode::IdleTimeout,
                    format!(
                        "no frame for {} ms, idle budget {} ms",
                        idle.as_millis(),
                        idle_timeout.as_millis()
                    ),
                );
            }
        }
    }

    /// 保留一条非致命通知，缓冲区满时丢弃最旧的一条。
    fn push_notice(&mut self, notice: Notice) {
        if self.notices.len() >= MAX_RETAINED_NOTICES {
            self.notices.remove(0);
        }
        self.notices.push(notice);
    }

    /// 启动分离的读线程。
    fn spawn_reader(&mut self, stdout: ChildStdout) -> Result<(), McpError> {
        let shared = Arc::clone(&self.shared);
        let stdin = Arc::clone(&self.stdin);
        let max_frame_bytes = self.spec.max_frame_bytes();
        thread::Builder::new()
            .name("mcp-client-reader".to_owned())
            .spawn(move || read_loop(stdout, &shared, &stdin, max_frame_bytes))
            .map(|_handle| ())
            .map_err(|error| {
                self.fail(
                    WireCode::SpawnFailed,
                    format!("cannot start the reader thread: {error}"),
                )
            })
    }
}

impl McpDispatch for McpClient {
    fn dispatch_tool_call(&mut self, call: &McpToolCall) -> Result<ToolCallResult, McpError> {
        self.call_tool(call.name(), call.arguments().clone())
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// 向服务器的 stdin 写一行（含 `\n`），失败时以文本形式返回。
fn write_attempt(stdin: &Mutex<Option<ChildStdin>>, line: &str) -> Result<(), String> {
    let mut pipe = lock(stdin);
    let Some(pipe) = pipe.as_mut() else {
        return Err("the server's stdin is already closed".to_owned());
    };
    pipe.write_all(line.as_bytes())
        .and_then(|()| pipe.write_all(b"\n"))
        .and_then(|()| pipe.flush())
        .map_err(|error| format!("cannot write to the server: {error}"))
}

/// 读线程：一次一帧，随后路由。
fn read_loop(
    stdout: ChildStdout,
    shared: &Mutex<Shared>,
    stdin: &Mutex<Option<ChildStdin>>,
    max_frame_bytes: usize,
) {
    let mut reader = BufReader::new(stdout);
    loop {
        match read_frame(&mut reader, max_frame_bytes) {
            Ok(Frame::Eof) => {
                conclude(
                    shared,
                    WireCode::ProcessExited,
                    "the server closed its stdout".to_owned(),
                );
                return;
            }
            Ok(Frame::Line(line)) => {
                if line.trim().is_empty() {
                    // 空行不携带任何帧。容忍它：这是无害的传输
                    // 副产物，不是协议事件。
                    continue;
                }
                lock(shared).last_activity = Instant::now();
                let incoming = match parse_message(&line) {
                    Ok(incoming) => incoming,
                    Err((code, detail)) => {
                        conclude(shared, code, format!("{detail} (frame: {line})"));
                        return;
                    }
                };
                let routed = {
                    let mut shared = lock(shared);
                    shared.router.route(incoming)
                };
                match routed {
                    Routed::Delivered => {}
                    Routed::Orphan(raw) => {
                        lock(shared).note(Notice::new(
                            WireCode::UnknownResponseId,
                            format!("a reply arrived for no waiting request ({raw})"),
                        ));
                    }
                    Routed::Side(Incoming::Notification { .. }) => {
                        let mut shared = lock(shared);
                        shared.ignored_notifications += 1;
                        shared.last_activity = Instant::now();
                        // 计数器就是记录：本客户端不订阅任何东西，因此通知
                        // 是被有意接受并丢弃的。
                    }
                    Routed::Side(Incoming::ServerRequest { id, method }) => {
                        let reply = encode_error_response(
                            &id,
                            JSONRPC_METHOD_NOT_FOUND,
                            "this client offers no server-to-client requests",
                        );
                        if let Err(detail) = write_attempt(stdin, &reply) {
                            conclude(shared, WireCode::IoError, detail);
                            return;
                        }
                        lock(shared).note(Notice::new(
                            WireCode::UnknownMethod,
                            format!("refused a server request for {method}"),
                        ));
                    }
                    Routed::Side(Incoming::Fault { .. }) => {}
                    Routed::Side(Incoming::Response { .. })
                    | Routed::Side(Incoming::UnmatchedId { .. }) => {}
                }
            }
            Err(error) => {
                conclude(shared, error.code(), error.detail());
                return;
            }
        }
    }
}

/// 停止读线程：唤醒每个等待者并记录原因。
fn conclude(shared: &Mutex<Shared>, code: WireCode, detail: String) {
    let mut shared = lock(shared);
    shared.router.fail_all(code, detail.clone());
    shared.note(Notice::new(code, detail));
    shared.last_activity = Instant::now();
}

/// 一个已解码的帧，或管道的结束。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Frame {
    /// 一行内容，不含行终止符。
    Line(String),
    /// 管道在帧与帧之间关闭。
    Eof,
}

/// 一帧为何读不出来。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadError {
    /// 帧超出了配置的上限。载荷是被超越的那个上限值，而不是实际看到的字节数，
    /// 因此该报告不取决于管道恰好如何分块。
    TooLarge(usize),
    /// 管道在一帧的中途关闭。
    Partial(usize),
    /// 该帧不是 UTF-8。
    NotUtf8,
    /// 管道出错。
    Io(String),
}

impl ReadError {
    /// 该失败被报告成的封闭代码。
    pub(crate) fn code(&self) -> WireCode {
        match self {
            Self::TooLarge(_) => WireCode::FrameTooLarge,
            Self::Partial(_) => WireCode::BrokenFrame,
            Self::NotUtf8 => WireCode::BrokenFrame,
            Self::Io(_) => WireCode::IoError,
        }
    }

    /// 供人阅读的说明。
    pub(crate) fn detail(&self) -> String {
        match self {
            Self::TooLarge(limit) => {
                format!("a frame is longer than the {limit} byte cap")
            }
            Self::Partial(bytes) => {
                format!("the server closed the pipe mid-frame after {bytes} bytes")
            }
            Self::NotUtf8 => "a frame was not valid UTF-8".to_owned(),
            Self::Io(error) => format!("the server's stdout failed: {error}"),
        }
    }
}

/// 读取一个以 `\n` 结尾的帧，并在其增长过程中执行 `cap` 上限。
///
/// 上限是在字节被保留*之前*按累计总量执行的，因此无穷无尽的一行
/// 也无法耗尽内存：一旦总量将要越过上限，读取就停止，由调用方
/// 杀掉子进程。
pub(crate) fn read_frame(reader: &mut impl BufRead, cap: usize) -> Result<Frame, ReadError> {
    let mut bytes: Vec<u8> = Vec::new();
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(ReadError::Io(error.to_string())),
        };
        if available.is_empty() {
            if bytes.is_empty() {
                return Ok(Frame::Eof);
            }
            return Err(ReadError::Partial(bytes.len()));
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let take = newline.map_or(available.len(), |index| index + 1);
        if bytes.len() + take > cap {
            return Err(ReadError::TooLarge(cap));
        }
        bytes.extend_from_slice(&available[..take]);
        reader.consume(take);
        if newline.is_some() {
            break;
        }
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    String::from_utf8(bytes)
        .map(Frame::Line)
        .map_err(|_| ReadError::NotUtf8)
}

#[cfg(test)]
mod tests {
    use super::{ClientState, Frame, MAX_TOOL_NAME_BYTES, McpToolCall, ReadError, read_frame};
    use serde_json::json;
    use std::io::BufReader;

    fn reader(bytes: &[u8]) -> BufReader<&[u8]> {
        BufReader::new(bytes)
    }

    #[test]
    fn one_line_is_one_frame() {
        let mut input = reader(b"{\"a\":1}\n{\"b\":2}\n");
        assert_eq!(
            read_frame(&mut input, 1024),
            Ok(Frame::Line("{\"a\":1}".to_owned()))
        );
        assert_eq!(
            read_frame(&mut input, 1024),
            Ok(Frame::Line("{\"b\":2}".to_owned()))
        );
        assert_eq!(read_frame(&mut input, 1024), Ok(Frame::Eof));
    }

    #[test]
    fn a_crlf_terminator_is_stripped() {
        let mut input = reader(b"{\"a\":1}\r\n");
        assert_eq!(
            read_frame(&mut input, 1024),
            Ok(Frame::Line("{\"a\":1}".to_owned()))
        );
    }

    #[test]
    fn an_empty_pipe_is_a_clean_end() {
        let mut input = reader(b"");
        assert_eq!(read_frame(&mut input, 1024), Ok(Frame::Eof));
    }

    #[test]
    fn a_pipe_closing_mid_frame_is_reported_with_its_length() {
        let mut input = reader(b"{\"a\":");
        assert_eq!(read_frame(&mut input, 1024), Err(ReadError::Partial(5)));
    }

    #[test]
    fn a_frame_past_the_cap_is_refused_before_it_is_kept() {
        let mut input = reader(b"0123456789\n");
        assert_eq!(read_frame(&mut input, 8), Err(ReadError::TooLarge(8)));
    }

    #[test]
    fn a_frame_exactly_at_the_cap_is_accepted() {
        let mut input = reader(b"01234567\n");
        assert_eq!(
            read_frame(&mut input, 9),
            Ok(Frame::Line("01234567".to_owned()))
        );
    }

    #[test]
    fn a_frame_that_is_not_utf8_is_refused() {
        let mut input = reader(b"\xff\xfe\n");
        assert_eq!(read_frame(&mut input, 1024), Err(ReadError::NotUtf8));
    }

    #[test]
    fn the_read_errors_map_onto_closed_codes() {
        assert_eq!(
            ReadError::TooLarge(1).code(),
            crate::wire::WireCode::FrameTooLarge
        );
        assert_eq!(
            ReadError::Partial(1).code(),
            crate::wire::WireCode::BrokenFrame
        );
        assert_eq!(
            ReadError::NotUtf8.code(),
            crate::wire::WireCode::BrokenFrame
        );
        assert_eq!(
            ReadError::Io("x".to_owned()).code(),
            crate::wire::WireCode::IoError
        );
        assert!(!ReadError::Partial(1).detail().is_empty());
    }

    #[test]
    fn the_states_have_stable_spellings() {
        assert_eq!(ClientState::Starting.as_str(), "starting");
        assert_eq!(ClientState::Ready.as_str(), "ready");
        assert_eq!(ClientState::Dead.as_str(), "dead");
        assert_eq!(ClientState::Dead.to_string(), "dead");
    }

    #[test]
    fn a_tool_call_keeps_its_arguments_verbatim() {
        let call = McpToolCall::new("echo", json!({"text": "hi"}));
        assert_eq!(call.name(), "echo");
        assert_eq!(call.arguments(), &json!({"text": "hi"}));
        const { assert!(MAX_TOOL_NAME_BYTES >= 32) };
    }
}
