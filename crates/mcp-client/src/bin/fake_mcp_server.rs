//! 一个极小的、无第三方依赖的 MCP 服务器，供本 crate 的集成测试使用。
//!
//! 它不是真正的 MCP 实现，也不随包发布：manifest 中设了 `doc = false`。它
//! 唯一的职责是充当客户端各种失败模式的*确定性*对手方，使测试可以
//! 说「服务器就卡在这里」，而不必在测试进程里自己占一个线程。
//!
//! 模式（`--mode <name>`，默认 `ok`）：
//!
//! | 模式 | 行为 |
//! |---|---|
//! | `ok` | 正常应答 `initialize`、`tools/list` 与 `tools/call` |
//! | `notify` | 同 `ok`，并在握手之后多发一条通知 |
//! | `sampling` | 同 `ok`，并在握手之后多发一条服务端到客户端的请求 |
//! | `version` | 用一个旧的 `protocolVersion` 应答 `initialize` |
//! | `crash` | 在 `initialize` 时以退出码 7 退出，不作应答 |
//! | `half` | 写出半帧，然后以退出码 3 退出 |
//! | `garbage` | 写出一行不是 JSON 的内容，然后继续读取 |
//! | `big` | 用一个远超任何合理上限的帧应答 `tools/call` |
//! | `stale` | 先给 `tools/call` 回一条 id 对不上的应答，再给真正的应答 |
//! | `mute` | 应答 `initialize`，之后不再应答任何 `tools/*` |
//! | `hang` | 什么都不应答 |
//! | `slow` | 在读取任何内容之前先休眠三秒 |
//! | `dies` | 在读取任何内容之前以退出码 9 退出 |
//!
//! 工具：`echo`（返回 `arguments.text`）、`whoami`（在 `fixture` 成员下返回子进程的环境变量*名*
//! 与工作目录）、`fail`（一个 JSON-RPC 错误）、`missing`（JSON-RPC 的
//! “method not found” 代码）。

use std::io::{self, BufRead, Write};
use std::process;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

/// 测试没有要求版本不匹配时，这个假实现所讲的协议版本。
const PROTOCOL_VERSION: &str = "2025-06-18";

/// `slow` 模式在应答之前休眠多久。
const SLOW_DELAY: Duration = Duration::from_secs(3);

fn main() {
    let mode = mode_from(&std::env::args().skip(1).collect::<Vec<_>>());
    process::exit(run(&mode));
}

/// 从 `--mode <name>`（或裸的第一个参数）读取模式。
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

/// 一直运行到客户端关闭 stdin，然后返回退出码。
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
            // 这是对我们自己发出的某条服务端到客户端请求的应答：与当前逻辑无关。
            continue;
        };
        let id = frame.get("id").cloned();

        if mode == "hang" {
            continue;
        }
        if mode == "mute" && method.starts_with("tools/") {
            continue;
        }
        // 完成握手，然后在第一次工具请求时死掉：一个在会话中途崩溃的服务器。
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
            // 其它任何客户端到服务器的方法：这个假实现不再提供。
            _ => continue,
        }
    }
}

/// 写出一帧并刷新。
fn send(output: &mut impl Write, value: &Value) {
    output
        .write_all(value.to_string().as_bytes())
        .expect("write a frame");
    output.write_all(b"\n").expect("write a frame terminator");
    output.flush().expect("flush a frame");
}
