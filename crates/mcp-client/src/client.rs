//! The live connection: one child process, one reader thread, one `id -> waiter` table.
//!
//! # The state machine
//!
//! ```text
//!   start() ──► Starting ──initialize ok──► Ready ──death──► Dead
//!                  └──────────death──────────┘
//! ```
//!
//! `Dead` is absorbing and every call refuses with [`WireCode::AlreadyDead`] once the client is
//! there. Nothing in this module panics on a server misbehaving: every failure path kills and
//! reaps the child, records exactly one [`Notice`] on [`McpClient::death`], and returns an
//! [`McpError`]. A crash is a value, not an unwind.
//!
//! # Where the timeouts bite
//!
//! * **Start:** the `initialize` exchange must finish within
//!   [`ServerSpec::start_timeout`](crate::ServerSpec::start_timeout), otherwise the child is
//!   killed and [`WireCode::StartTimeout`] is returned.
//! * **Call:** each `tools/list` / `tools/call` gets
//!   [`ServerSpec::call_timeout`](crate::ServerSpec::call_timeout), otherwise the child is killed
//!   and [`WireCode::CallTimeout`] is returned.
//! * **Idle:** the pipe may not stay silent longer than
//!   [`ServerSpec::idle_timeout`](crate::ServerSpec::idle_timeout). Idle is *checked*, not
//!   watched: there is no supervisor thread, so the embedding program must call
//!   [`McpClient::state`] (or the supervisor loop that owns this server) and the timeout then
//!   kills the child. A client that is never asked for its state stays alive — that is a
//!   deliberate trade (no extra thread per server) and it is listed as a deviation in
//!   `jobs/JOB-0022-mcp-client/verification.md`.
//!
//! # The reader thread
//!
//! One thread per server blocks on the child's stdout, decodes one frame at a time, and routes it.
//! It is *detached*: it ends when the pipe closes, which killing and reaping the child guarantees,
//! and joining it would only be able to hang if a grandchild held the write end of the pipe. It
//! never panics on protocol trouble — it hands the waiter a fault and stops.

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

/// The longest tool name this client will send, in bytes.
pub const MAX_TOOL_NAME_BYTES: usize = 64;

/// The name this client reports in `initialize`.
pub const CLIENT_NAME: &str = "worldcreation-mcp-client";

/// How many non-fatal notices are kept for the caller before the oldest is dropped.
const MAX_RETAINED_NOTICES: usize = 64;

/// How long [`McpClient::shutdown`] waits for a politely closed stdin to end the server.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(250);

/// The poll interval used by every bounded wait in this module.
const POLL_INTERVAL: Duration = Duration::from_millis(5);

/// Where a connection is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientState {
    /// The child is running but the handshake has not completed.
    Starting,
    /// The handshake completed; requests may be sent.
    Ready,
    /// The connection is finished. Every further call refuses.
    Dead,
}

impl ClientState {
    /// The stable spelling used in logs.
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

/// One tool the server advertises.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDescriptor {
    name: String,
    description: Option<String>,
    input_schema: Value,
}

impl ToolDescriptor {
    /// The tool name a `tools/call` must use.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The server's description, if it sent one.
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// The JSON Schema the server advertises for the arguments.
    pub fn input_schema(&self) -> &Value {
        &self.input_schema
    }

    /// Parses one entry of a `tools/list` result.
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

/// One `tools/call` request, as the capability layer hands it to a dispatcher.
#[derive(Debug, Clone, PartialEq)]
pub struct McpToolCall {
    name: String,
    arguments: Value,
}

impl McpToolCall {
    /// A call of `name` with `arguments` (a JSON object).
    pub fn new(name: impl Into<String>, arguments: Value) -> Self {
        Self {
            name: name.into(),
            arguments,
        }
    }

    /// The tool name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The arguments object.
    pub fn arguments(&self) -> &Value {
        &self.arguments
    }
}

/// The server's answer to a `tools/call`, kept verbatim.
///
/// The MCP content model (text/image/resource blocks, structured content) is deliberately not
/// modelled: this client forwards the result value and lets the caller decide what a block means.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallResult {
    raw: Value,
}

impl ToolCallResult {
    /// Builds a result around a raw body.
    pub fn from_raw(raw: Value) -> Self {
        Self { raw }
    }

    /// The raw `result` member of the JSON-RPC reply.
    pub fn raw(&self) -> &Value {
        &self.raw
    }

    /// Whether the server flagged the call as a tool-level error (`isError: true`).
    pub fn is_error(&self) -> bool {
        self.raw
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
}

/// Anything that can execute an authorised `tools/call`.
///
/// The capability layer in `agent-runtime` owns the *decision*; this trait names the *execution*
/// it hands the decision to. Keeping the two apart is what lets the runtime gate a call without
/// ever touching a pipe, and lets an in-process fake stand in for a server in a test.
pub trait McpDispatch {
    /// Executes `call`.
    ///
    /// # Errors
    ///
    /// Whatever [`McpClient::call_tool`] returns: a closed [`WireCode`] and a detail.
    fn dispatch_tool_call(&mut self, call: &McpToolCall) -> Result<ToolCallResult, McpError>;
}

/// One live MCP server.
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

/// What the reader thread and the calling thread both need.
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

    /// Records a non-fatal event, dropping the oldest when the buffer is full.
    fn note(&mut self, notice: Notice) {
        if self.notices.len() >= MAX_RETAINED_NOTICES {
            self.notices.remove(0);
            self.notices_dropped += 1;
        }
        self.notices.push(notice);
    }
}

/// Locks a mutex, ignoring poisoning: a panicking reader thread must not turn every later call
/// into a second panic.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl McpClient {
    /// Starts the server described by `spec` and performs the `initialize` handshake.
    ///
    /// # Errors
    ///
    /// * [`McpError::InvalidSpec`] — the spec broke a rule; nothing was started.
    /// * [`McpError::Wire`] with [`WireCode::SpawnFailed`] — the child could not be created or
    ///   guarded.
    /// * [`McpError::Wire`] with [`WireCode::StartTimeout`] — the handshake did not finish in
    ///   [`ServerSpec::start_timeout`]; the child was killed.
    /// * [`McpError::Wire`] with [`WireCode::ProcessExited`] / [`WireCode::BrokenFrame`] /
    ///   [`WireCode::FrameTooLarge`] / [`WireCode::MalformedJson`] /
    ///   [`WireCode::UnexpectedPayload`] — the transport failed during the handshake.
    /// * [`McpError::Wire`] with [`WireCode::ProtocolVersionMismatch`] or
    ///   [`WireCode::HandshakeRefused`] — the server answered, but not acceptably.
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

    /// The spec this client was started from.
    pub fn spec(&self) -> &ServerSpec {
        &self.spec
    }

    /// The operating-system process id of the server, for logs.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether the server's process tree is actually guarded on this platform.
    ///
    /// `false` on a platform where `process-guard` is a documented no-op, and `false` if the guard
    /// cannot answer — in which case the tree is *not* known to be guarded and the caller should
    /// treat the isolation claim as unverified rather than assume it.
    pub fn tree_guard_armed(&self) -> bool {
        self.guard.kill_on_close_is_armed().unwrap_or(false)
    }

    /// The current state, after doing every check that can change it.
    ///
    /// Checks, in order: a fatal notice from the reader, the child's own exit status, and the idle
    /// budget. Any of them can move the client to [`ClientState::Dead`] and kill the child.
    pub fn state(&mut self) -> ClientState {
        self.refresh();
        self.state
    }

    /// Why the connection died, if it did.
    pub fn death(&self) -> Option<&Notice> {
        self.death.as_ref()
    }

    /// Every non-fatal transport event seen so far, in order.
    pub fn notices(&self) -> &[Notice] {
        &self.notices
    }

    /// How many server notifications were accepted and ignored.
    pub fn ignored_notifications(&self) -> u64 {
        self.ignored_notifications
    }

    /// Asks every tool the server advertises.
    ///
    /// # Errors
    ///
    /// [`McpError::Wire`] with [`WireCode::CallTimeout`], a transport code, or
    /// [`WireCode::AlreadyDead`].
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

    /// The raw `tools/list` result, for callers that need fields this crate does not model.
    ///
    /// # Errors
    ///
    /// As [`McpClient::list_tools`].
    pub fn list_tools_raw(&mut self) -> Result<Value, McpError> {
        self.request_result(METHOD_TOOLS_LIST, json!({}))
    }

    /// Calls one tool.
    ///
    /// # Errors
    ///
    /// [`McpError::Wire`] with [`WireCode::CallTimeout`], [`WireCode::JsonRpcError`] (the server
    /// refused), [`WireCode::UnknownMethod`] (the server said the method does not exist),
    /// [`WireCode::UnexpectedPayload`] (the name or arguments break a rule), a transport code, or
    /// [`WireCode::AlreadyDead`].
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

    /// Closes the pipe politely, then kills whatever is left.
    ///
    /// Idempotent. Returns the kill problems, if any, rather than failing: a caller shutting a
    /// server down needs it gone, not a second error.
    pub fn shutdown(&mut self) -> Option<String> {
        if self.state == ClientState::Dead {
            return None;
        }
        // Dropping the only stdin handle is the polite shutdown: the server sees EOF.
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

    /// Sends the handshake and negotiates the protocol revision.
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

    /// Sends one request whose reply body the caller wants, mapping a JSON-RPC error to a code.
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
                // A server that answers with a JSON-RPC error is answering, not dying: this is a
                // message-level failure, so the transport is left as it was.
                Err(McpError::wire(
                    wire,
                    format!("{method} failed with error {code}: {message}"),
                ))
            }
        }
    }

    /// Registers a waiter, then writes the request.
    ///
    /// A `Starting` client may send: the handshake is the one request that happens before
    /// [`ClientState::Ready`], and only [`McpClient::start`] ever holds a client in that window.
    /// A `Dead` client may not, and saying so is the whole point of [`WireCode::AlreadyDead`].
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

    /// Waits for the reply to `id` with a hard deadline.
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
                    // A message-level fault: the reply may still arrive, so record it and keep
                    // waiting until the deadline.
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

    /// Writes one frame plus its newline, flushing.
    fn write_line(&mut self, line: &str) -> Result<(), McpError> {
        if let Err(detail) = write_attempt(&self.stdin, line) {
            return Err(self.fail(WireCode::IoError, detail));
        }
        lock(&self.shared).last_activity = Instant::now();
        Ok(())
    }

    /// Fails the connection: records the death, kills the tree, and returns the error.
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

    /// Re-reads everything that can change the state.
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

    /// Keeps a non-fatal notice, dropping the oldest when the buffer is full.
    fn push_notice(&mut self, notice: Notice) {
        if self.notices.len() >= MAX_RETAINED_NOTICES {
            self.notices.remove(0);
        }
        self.notices.push(notice);
    }

    /// Starts the detached reader thread.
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

/// Writes one line (plus `\n`) to the server's stdin, returning the failure as text.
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

/// The reader thread: one frame at a time, then route.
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
                    // A blank line carries no frame. Tolerated: it is a harmless transport
                    // artifact, not a protocol event.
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
                        // The counter is the record: this client subscribes to nothing, so a
                        // notification is accepted and dropped on purpose.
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

/// Stops the reader: wakes every waiter and records why.
fn conclude(shared: &Mutex<Shared>, code: WireCode, detail: String) {
    let mut shared = lock(shared);
    shared.router.fail_all(code, detail.clone());
    shared.note(Notice::new(code, detail));
    shared.last_activity = Instant::now();
}

/// One decoded frame or the end of the pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Frame {
    /// One line, without its terminator.
    Line(String),
    /// The pipe closed between frames.
    Eof,
}

/// Why a frame could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadError {
    /// The frame exceeded the configured cap. The payload is the cap that was exceeded, not the
    /// number of bytes seen, so the report does not depend on how the pipe happened to be chunked.
    TooLarge(usize),
    /// The pipe closed in the middle of a frame.
    Partial(usize),
    /// The frame was not UTF-8.
    NotUtf8,
    /// The pipe failed.
    Io(String),
}

impl ReadError {
    /// The closed code this failure is reported as.
    pub(crate) fn code(&self) -> WireCode {
        match self {
            Self::TooLarge(_) => WireCode::FrameTooLarge,
            Self::Partial(_) => WireCode::BrokenFrame,
            Self::NotUtf8 => WireCode::BrokenFrame,
            Self::Io(_) => WireCode::IoError,
        }
    }

    /// The human-readable account.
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

/// Reads one `\n`-terminated frame, enforcing `cap` while it grows.
///
/// The cap is enforced against the running total *before* the bytes are kept, so an endless line
/// cannot exhaust memory: the moment the total would pass the cap the read stops and the caller
/// kills the child.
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
