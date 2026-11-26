//! A tiny, dependency-free MCP server used by this crate's integration tests.
//!
//! It is not a real MCP implementation and it is not shipped: `doc = false` in the manifest. Its
//! only job is to be a *deterministic* counterpart for the client's failure modes, so a test can
//! say "the server hangs here" without owning a thread in the test process.
//!
//! Modes (`--mode <name>`, default `ok`):
//!
//! | mode | behaviour |
//! |---|---|
//! | `ok` | answers `initialize`, `tools/list` and `tools/call` normally |
//! | `notify` | as `ok`, plus one notification after the handshake |
//! | `sampling` | as `ok`, plus one server-to-client request after the handshake |
//! | `version` | answers `initialize` with an old `protocolVersion` |
//! | `crash` | exits 7 on `initialize`, without answering |
//! | `half` | writes half a frame, then exits 3 |
//! | `garbage` | writes a line that is not JSON, then keeps reading |
//! | `big` | answers `tools/call` with a frame far past any sane cap |
//! | `stale` | answers `tools/call` with a stray id first, then the real reply |
//! | `mute` | answers `initialize`, then never answers `tools/*` |
//! | `hang` | never answers anything |
//! | `slow` | sleeps three seconds before reading anything |
//! | `dies` | exits 9 before reading anything |
//!
//! Tools: `echo` (returns `arguments.text`), `whoami` (returns the child's environment *names*
//! and working directory under a `fixture` member), `fail` (a JSON-RPC error), `missing` (the
//! JSON-RPC "method not found" code).

use std::io::{self, BufRead, Write};
use std::process;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

/// The revision this fake speaks when a test is not asking for a mismatch.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// How long `slow` sleeps before answering.
const SLOW_DELAY: Duration = Duration::from_secs(3);

fn main() {
    let mode = mode_from(&std::env::args().skip(1).collect::<Vec<_>>());
    process::exit(run(&mode));
}

/// Reads the mode out of `--mode <name>` (or a bare first argument).
fn mode_from(arguments: &[String]) -> String {
    let mode = match arguments.iter().position(|argument| argument == "--mode") {
        Some(index) => arguments.get(index + 1).cloned(),
        None => arguments.first().cloned(),
    };
    match mode {
        Some(mode) if !mode.is_empty() && !mode.starts_with('-') => mode,
        _ => "ok".to_owned(),
    }
}

/// Runs until the client closes stdin, returning the exit code.
fn run(mode: &str) -> i32 {
    match mode {
        "dies" => return 9,
        "slow" => thread::sleep(SLOW_DELAY),
        _ => {}
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut input = stdin.lock();
    let mut output = stdout.lock();
    let mut buffer = String::new();

    loop {
        buffer.clear();
        match input.read_line(&mut buffer) {
            Ok(0) => return 0,
            Ok(_) => {}
            Err(error) => {
                return if error.kind() == io::ErrorKind::Interrupted {
                    0
                } else {
                    2
                };
            }
        }
        let Ok(frame) = serde_json::from_str::<Value>(buffer.trim()) else {
            continue;
        };
        let Some(method) = frame.get("method").and_then(Value::as_str) else {
            // A response to one of our own server-to-client requests: nothing to do with it.
            continue;
        };
        let id = frame.get("id").cloned();

        if mode == "hang" {
            continue;
        }
        if mode == "mute" && method.starts_with("tools/") {
            continue;
        }
        // Handshakes, then dies on the first tool request: a server that crashes mid-session.
        if mode == "expire" && method == "tools/list" {
            return 11;
        }

        match method {
            "initialize" => {
                match mode {
                    "crash" => return 7,
                    "refuse" => {
                        let Some(id) = id else { continue };
                        send(
                            &mut output,
                            &json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": {"code": -32600, "message": "no handshake for you"},
                            }),
                        );
                        continue;
                    }
                    "half" => {
                        let id = id.unwrap_or(json!(1));
                        let partial = format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{");
                        output
                            .write_all(partial.as_bytes())
                            .expect("write half a frame");
                        output.flush().expect("flush half a frame");
                        return 3;
                    }
                    "garbage" => {
                        output
                            .write_all(b"this is not JSON at all\n")
                            .expect("write a garbage frame");
                        output.flush().expect("flush a garbage frame");
                        continue;
                    }
                    _ => {}
                }
                let version = if mode == "version" {
                    "1900-01-01"
                } else {
                    PROTOCOL_VERSION
                };
                let Some(id) = id else { continue };
                send(
                    &mut output,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "protocolVersion": version,
                            "capabilities": {"tools": {}},
                            "serverInfo": {"name": "fake-mcp-server", "version": "0.1.0"},
                        },
                    }),
                );
                if mode == "sampling" {
                    send(
                        &mut output,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": 77,
                            "method": "sampling/createMessage",
                            "params": {},
                        }),
                    );
                }
            }
            "notifications/initialized" => {
                if mode == "notify" {
                    send(
                        &mut output,
                        &json!({
                            "jsonrpc": "2.0",
                            "method": "notifications/message",
                            "params": {"level": "info", "data": "hello"},
                        }),
                    );
                }
            }
            "tools/list" => {
                let Some(id) = id else { continue };
                send(
                    &mut output,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "tools": [
                                {
                                    "name": "echo",
                                    "description": "returns the text it is given",
                                    "inputSchema": {
                                        "type": "object",
                                        "properties": {"text": {"type": "string"}},
                                        "required": ["text"],
                                    },
                                },
                                {
                                    "name": "whoami",
                                    "description": "reports the child's environment names and cwd",
                                    "inputSchema": {"type": "object", "properties": {}},
                                },
                                {
                                    "name": "fail",
                                    "description": "always refuses",
                                    "inputSchema": {"type": "object", "properties": {}},
                                },
                                {
                                    "name": "missing",
                                    "description": "answers with the method-not-found code",
                                    "inputSchema": {"type": "object", "properties": {}},
                                },
                            ],
                        },
                    }),
                );
            }
            "tools/call" => {
                let Some(id) = id else { continue };
                if mode == "big" {
                    let filler = "x".repeat(4096);
                    send(
                        &mut output,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {"content": [{"type": "text", "text": filler}]},
                        }),
                    );
                    continue;
                }
                if mode == "stale" {
                    send(
                        &mut output,
                        &json!({"jsonrpc": "2.0", "id": 9999, "result": {"stray": true}}),
                    );
                }
                let name = frame
                    .get("params")
                    .and_then(|params| params.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let arguments = frame
                    .get("params")
                    .and_then(|params| params.get("arguments"))
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match name {
                    "echo" => {
                        let text = arguments
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        send(
                            &mut output,
                            &json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "content": [{"type": "text", "text": text}],
                                    "isError": false,
                                },
                            }),
                        );
                    }
                    "whoami" => {
                        let mut names: Vec<String> = std::env::vars_os()
                            .map(|(name, _)| name.to_string_lossy().into_owned())
                            .collect();
                        names.sort();
                        let cwd = std::env::current_dir()
                            .map(|path| path.display().to_string())
                            .unwrap_or_default();
                        send(
                            &mut output,
                            &json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "content": [{"type": "text", "text": "reported"}],
                                    "isError": false,
                                    "fixture": {"env": names, "cwd": cwd},
                                },
                            }),
                        );
                    }
                    "fail" => send(
                        &mut output,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": {"code": -32602, "message": "the tool refused"},
                        }),
                    ),
                    "missing" => send(
                        &mut output,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": {"code": -32601, "message": "no such method"},
                        }),
                    ),
                    other => send(
                        &mut output,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": {"code": -32602, "message": format!("no such tool: {other}")},
                        }),
                    ),
                }
            }
            // Any other client-to-server method: this fake offers no more.
            _ => continue,
        }
    }
}

/// Writes one frame and flushes it.
fn send(output: &mut impl Write, value: &Value) {
    output
        .write_all(value.to_string().as_bytes())
        .expect("write a frame");
    output.write_all(b"\n").expect("write a frame terminator");
    output.flush().expect("flush a frame");
}
