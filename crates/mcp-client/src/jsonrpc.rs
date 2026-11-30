//! 本客户端所需的最小 JSON-RPC 2.0 子集，以及让乱序回复变得安全的
//! id → 等待者映射表。
//!
//! 一帧就是一行。这里每个函数都是纯函数：[`parse_message`] 把解码后的一行变成
//! 一个 [`Incoming`] 值，[`encode_request`] 及其同伴把值变回行，而
//! [`ResponseRouter`] 是一张无 IO 的普通映射表。这是有意的 —— 顺序规则（任何 id 的回复
//! 都可能在任何时刻到达，传输还可能插入通知）正是最值得用构造方式测试的部分，
//! 因此它们在不涉及进程的情况下被测到。
//!
//! # 有意不实现的东西
//!
//! * 批量（JSON-RPC 2.0 允许消息数组）：一律以
//!   [`WireCode::UnexpectedPayload`] 拒绝，因为批量会让「一帧一应答」不再成立。
//! * `params` 位置参数数组：发送时用对象，接收时接受任何形态。
//! * 进度通知、取消，以及除 `initialize`、
//!   `tools/list` 和 `tools/call` 之外的一切 MCP 方法。

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use serde_json::Value;

use crate::wire::WireCode;

/// 本客户端唯一支持的 JSON-RPC 版本。
pub(crate) const JSONRPC_VERSION: &str = "2.0";

/// 握手方法。
pub(crate) const METHOD_INITIALIZE: &str = "initialize";
/// 握手被接受之后客户端发送的那条通知。
pub(crate) const METHOD_INITIALIZED_NOTIFICATION: &str = "notifications/initialized";
/// 工具发现。
pub(crate) const METHOD_TOOLS_LIST: &str = "tools/list";
/// 工具调用。
pub(crate) const METHOD_TOOLS_CALL: &str = "tools/call";

/// 表示「这里没有这个方法」的 JSON-RPC 代码。
pub(crate) const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;

/// 携带 `id` 的 JSON-RPC 应答的载荷。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResponsePayload {
    /// 一次成功的应答。
    Result(Value),
    /// 一个带有服务器自有代码与消息的错误对象。除 `-32601` 之外两者都不作解释，
    /// 而 `-32601` 会变成 [`WireCode::UnknownMethod`]。
    Error {
        /// 服务器选定的 JSON-RPC 错误代码。
        code: i64,
        /// 服务器给出的消息，原样保留供调用方展示。
        message: String,
    },
}

/// 一帧解码后的结果，已完成分类。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Incoming {
    /// 对客户端所发某条请求的应答，回显我们自己发出的 `id`。
    Response {
        /// 我们发出的 id。
        id: u64,
        /// 应答体。
        payload: ResponsePayload,
    },
    /// 一个交给某个阻塞中等待者的传输层失败。
    Fault {
        /// 封闭代码。
        code: WireCode,
        /// 发生了什么，供调用方的日志使用。
        detail: String,
    },
    /// 一条服务端到客户端的通知。接受并计数，然后忽略：本客户端
    /// 不订阅任何东西。
    Notification {
        /// 方法名。
        method: String,
    },
    /// 一条服务端到客户端的请求。以 `-32601` 应答并记录为
    /// [`WireCode::UnknownMethod`]；本客户端不向服务器提供 sampling、roots，也不提供 elicitation。
    ServerRequest {
        /// 服务器选定的 id，原样回显。
        id: Value,
        /// 服务器想要的方法。
        method: String,
    },
    /// 一条 `id` 不是无符号整数的应答，因此它无法指向我们的任何请求。
    UnmatchedId {
        /// 该 id 在传输线上的原貌。
        raw: String,
    },
}

/// 把解码后的一行变成一个 [`Incoming`] 值。
///
/// # 错误
///
/// 一个 `(code, detail)` 对，其中 code 是第一条被违反的规则所对应的封闭传输代码：
/// 该行不是 JSON 时是 [`WireCode::MalformedJson`]，是 JSON 但不是本客户端理解的帧时
/// 是 [`WireCode::UnexpectedPayload`]。
pub(crate) fn parse_message(text: &str) -> Result<Incoming, (WireCode, String)> {
    let value: Value = serde_json::from_str(text).map_err(|error| {
        (
            WireCode::MalformedJson,
            format!("the frame is not JSON: {error}"),
        )
    })?;
    let Value::Object(object) = value else {
        return Err((
            WireCode::UnexpectedPayload,
            "a frame must be a JSON object, not a batch or a scalar".to_owned(),
        ));
    };

    match object.get("jsonrpc") {
        Some(Value::String(version)) if version == JSONRPC_VERSION => {}
        Some(_) => {
            return Err((
                WireCode::UnexpectedPayload,
                "the jsonrpc member must be the string \"2.0\"".to_owned(),
            ));
        }
        None => {
            return Err((
                WireCode::UnexpectedPayload,
                "the frame has no jsonrpc member".to_owned(),
            ));
        }
    }

    let id = object.get("id");
    let method = object.get("method");
    match (id, method) {
        (Some(id), Some(method)) => {
            let Value::String(method) = method else {
                return Err((
                    WireCode::UnexpectedPayload,
                    "the method member must be a string".to_owned(),
                ));
            };
            Ok(Incoming::ServerRequest {
                id: id.clone(),
                method: method.clone(),
            })
        }
        (Some(id), None) => match (object.get("result"), object.get("error")) {
            (Some(result), None) => match id.as_u64() {
                Some(id) => Ok(Incoming::Response {
                    id,
                    payload: ResponsePayload::Result(result.clone()),
                }),
                None => Ok(Incoming::UnmatchedId {
                    raw: id.to_string(),
                }),
            },
            (None, Some(error)) => {
                let (Some(code), Some(message)) = (
                    error.get("code").and_then(Value::as_i64),
                    error.get("message").and_then(Value::as_str),
                ) else {
                    return Err((
                        WireCode::UnexpectedPayload,
                        "an error object needs a numeric code and a string message".to_owned(),
                    ));
                };
                let Some(id) = id.as_u64() else {
                    return Ok(Incoming::UnmatchedId {
                        raw: id.to_string(),
                    });
                };
                Ok(Incoming::Response {
                    id,
                    payload: ResponsePayload::Error {
                        code,
                        message: message.to_owned(),
                    },
                })
            }
            (Some(_), Some(_)) => Err((
                WireCode::UnexpectedPayload,
                "a response carries both result and error".to_owned(),
            )),
            (None, None) => Err((
                WireCode::UnexpectedPayload,
                "a response carries neither result nor error".to_owned(),
            )),
        },
        (None, Some(method)) => {
            let Value::String(method) = method else {
                return Err((
                    WireCode::UnexpectedPayload,
                    "the method member must be a string".to_owned(),
                ));
            };
            Ok(Incoming::Notification {
                method: method.clone(),
            })
        }
        (None, None) => Err((
            WireCode::UnexpectedPayload,
            "the frame is neither a request, a response nor a notification".to_owned(),
        )),
    }
}

/// 把一条请求编码成单行（不带结尾换行符）。
///
/// 结果中绝不会出现裸的 `\n` 或 `\r`：`serde_json` 会把字符串内部的这两个字符转义，
/// 因此即使某个参数里含换行符，「一帧一行」的不变量依然成立。
pub(crate) fn encode_request(id: u64, method: &str, params: &Value) -> String {
    let value = serde_json::json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "method": method,
        "params": params,
    });
    let line = value.to_string();
    debug_assert!(!line.contains(['\n', '\r']), "a frame must be one line");
    line
}

/// 把一条通知编码成单行（不带结尾换行符）。
pub(crate) fn encode_notification(method: &str, params: &Value) -> String {
    let value = serde_json::json!({
        "jsonrpc": JSONRPC_VERSION,
        "method": method,
        "params": params,
    });
    let line = value.to_string();
    debug_assert!(!line.contains(['\n', '\r']), "a frame must be one line");
    line
}

/// 把对服务端到客户端请求的错误应答编码出来，原样回显其 `id`。
pub(crate) fn encode_error_response(id: &Value, code: i64, message: &str) -> String {
    let value = serde_json::json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "error": { "code": code, "message": message },
    });
    let line = value.to_string();
    debug_assert!(!line.contains(['\n', '\r']), "a frame must be one line");
    line
}

/// [`ResponseRouter::route`] 对某一帧的判定结果。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Routed {
    /// 该帧被交给了请求该 id 的那个等待者。
    Delivered,
    /// 一条应答，其 id 不指向任何等待者。非致命：记录为
    /// [`WireCode::UnknownResponseId`] 并丢弃，因为一条游离应答不得拖垮
    /// 一条健康的连接。
    Orphan(String),
    /// 一条通知、一条服务器请求，或一次传输故障：根本不是应答。
    Side(Incoming),
}

/// `id -> waiter` 表。
///
/// 只有读线程会调用 [`ResponseRouter::route`]；只有调用线程会调用
/// [`ResponseRouter::expect`] 与 [`ResponseRouter::abandon`]。两侧都要经过客户端的
/// 互斥量，因此这张映射表上不会发生竞态。
#[derive(Debug, Default)]
pub(crate) struct ResponseRouter {
    waiters: BTreeMap<u64, Sender<Incoming>>,
}

impl ResponseRouter {
    /// 一张空表。
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 登记 `id` 并返回其应答将要到达的通道。
    ///
    /// 复用 id 会让较旧的等待者失败，而不是把它泄漏掉。本客户端中的 id 单调
    /// 递增，因此那个分支是为证明它的测试而存在的，不是为了
    /// 正常流量。
    pub(crate) fn expect(&mut self, id: u64) -> Receiver<Incoming> {
        let (sender, receiver) = channel();
        if let Some(older) = self.waiters.insert(id, sender) {
            let _ = older.send(Incoming::Fault {
                code: WireCode::UnknownResponseId,
                detail: format!("request id {id} was registered twice"),
            });
        }
        receiver
    }

    /// 忘记 `id` —— 调用方放弃（超时）时调用，使迟到的应答无法被投递给
    /// 一个已经没人持有的接收端。
    pub(crate) fn abandon(&mut self, id: u64) {
        self.waiters.remove(&id);
    }

    /// 当前有多少调用方在等待。
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.waiters.len()
    }

    /// 把 `incoming` 交给正确的等待者，或对它分类。
    pub(crate) fn route(&mut self, incoming: Incoming) -> Routed {
        match incoming {
            Incoming::Response { id, payload } => match self.waiters.remove(&id) {
                Some(sender) => {
                    let _ = sender.send(Incoming::Response { id, payload });
                    Routed::Delivered
                }
                None => Routed::Orphan(format!("id {id}")),
            },
            Incoming::UnmatchedId { raw } => Routed::Orphan(format!("id {raw}")),
            other => Routed::Side(other),
        }
    }

    /// 让每个等待者都以同一个故障失败，返回当时有多少个在等待。
    ///
    /// 传输死亡时使用：调用方绝不能被留在一个通道上阻塞，而该通道的
    /// 发送端已被一个先行退出、又没告诉它原因的线程丢弃。
    pub(crate) fn fail_all(&mut self, code: WireCode, detail: String) -> usize {
        let waiters = std::mem::take(&mut self.waiters);
        let count = waiters.len();
        for (_, sender) in waiters {
            let _ = sender.send(Incoming::Fault {
                code,
                detail: detail.clone(),
            });
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Incoming, JSONRPC_METHOD_NOT_FOUND, JSONRPC_VERSION, ResponsePayload, ResponseRouter,
        Routed, encode_error_response, encode_notification, encode_request, parse_message,
    };
    use crate::wire::WireCode;
    use serde_json::{Value, json};

    fn response(id: u64, result: Value) -> String {
        json!({"jsonrpc": JSONRPC_VERSION, "id": id, "result": result}).to_string()
    }

    #[test]
    fn a_result_response_is_recognised() {
        assert_eq!(
            parse_message(&response(7, json!({"ok": true}))),
            Ok(Incoming::Response {
                id: 7,
                payload: ResponsePayload::Result(json!({"ok": true})),
            })
        );
    }

    #[test]
    fn an_error_response_keeps_the_servers_code_and_message() {
        let text = json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": 3,
            "error": {"code": -32602, "message": "bad params"},
        })
        .to_string();
        assert_eq!(
            parse_message(&text),
            Ok(Incoming::Response {
                id: 3,
                payload: ResponsePayload::Error {
                    code: -32602,
                    message: "bad params".to_owned(),
                },
            })
        );
    }

    #[test]
    fn a_notification_and_a_server_request_are_told_apart() {
        assert_eq!(
            parse_message(
                &json!({"jsonrpc": "2.0", "method": "notifications/message"}).to_string()
            ),
            Ok(Incoming::Notification {
                method: "notifications/message".to_owned(),
            })
        );
        assert_eq!(
            parse_message(
                &json!({"jsonrpc": "2.0", "id": 77, "method": "sampling/createMessage"})
                    .to_string()
            ),
            Ok(Incoming::ServerRequest {
                id: json!(77),
                method: "sampling/createMessage".to_owned(),
            })
        );
    }

    #[test]
    fn a_non_integer_id_cannot_name_one_of_our_requests() {
        let text = json!({"jsonrpc": "2.0", "id": "abc", "result": {}}).to_string();
        assert_eq!(
            parse_message(&text),
            Ok(Incoming::UnmatchedId {
                raw: "\"abc\"".to_owned(),
            })
        );
    }

    #[test]
    fn malformed_and_unexpected_frames_get_distinct_codes() {
        assert_eq!(
            parse_message("not json at all").unwrap_err().0,
            WireCode::MalformedJson
        );
        assert_eq!(
            parse_message("[1, 2]").unwrap_err().0,
            WireCode::UnexpectedPayload
        );
        assert_eq!(
            parse_message(&json!({"id": 1, "result": {}}).to_string())
                .unwrap_err()
                .0,
            WireCode::UnexpectedPayload
        );
        assert_eq!(
            parse_message(&json!({"jsonrpc": "1.0", "id": 1, "result": {}}).to_string())
                .unwrap_err()
                .0,
            WireCode::UnexpectedPayload
        );
        assert_eq!(
            parse_message(&json!({"jsonrpc": "2.0"}).to_string())
                .unwrap_err()
                .0,
            WireCode::UnexpectedPayload
        );
        assert_eq!(
            parse_message(&json!({"jsonrpc": "2.0", "id": 1, "result": {}, "error": {"code": 1, "message": "x"}}).to_string())
                .unwrap_err()
                .0,
            WireCode::UnexpectedPayload
        );
        assert_eq!(
            parse_message(
                &json!({"jsonrpc": "2.0", "error": {"code": "not a number", "message": "x"}})
                    .to_string()
            )
            .unwrap_err()
            .0,
            WireCode::UnexpectedPayload
        );
    }

    #[test]
    fn an_encoded_request_stays_on_one_line() {
        let line = encode_request(
            1,
            "tools/call",
            &json!({"name": "echo", "arguments": {"text": "a\nb\r\nc"}}),
        );
        assert!(!line.contains('\n'), "a frame must not carry a raw newline");
        assert!(
            !line.contains('\r'),
            "a frame must not carry a raw carriage return"
        );
        let parsed: Value = serde_json::from_str(&line).expect("the frame is JSON");
        assert_eq!(parsed["jsonrpc"], json!("2.0"));
        assert_eq!(parsed["id"], json!(1));
        assert_eq!(parsed["method"], json!("tools/call"));
        assert_eq!(parsed["params"]["arguments"]["text"], json!("a\nb\r\nc"));
    }

    #[test]
    fn an_encoded_notification_has_no_id() {
        let line = encode_notification("notifications/initialized", &json!({}));
        let parsed: Value = serde_json::from_str(&line).expect("the frame is JSON");
        assert!(parsed.get("id").is_none(), "a notification carries no id");
        assert_eq!(parsed["method"], json!("notifications/initialized"));
    }

    #[test]
    fn an_error_response_echoes_the_servers_id() {
        let line = encode_error_response(&json!(77), JSONRPC_METHOD_NOT_FOUND, "unknown method");
        let parsed: Value = serde_json::from_str(&line).expect("the frame is JSON");
        assert_eq!(parsed["id"], json!(77));
        assert_eq!(parsed["error"]["code"], json!(-32601));
    }

    #[test]
    fn an_out_of_order_reply_reaches_the_waiter_that_asked_for_it() {
        let mut router = ResponseRouter::new();
        let first = router.expect(1);
        let second = router.expect(2);

        // 第二条请求的应答先到达。
        assert_eq!(
            router.route(Incoming::Response {
                id: 2,
                payload: ResponsePayload::Result(json!("second")),
            }),
            Routed::Delivered
        );
        assert_eq!(
            router.route(Incoming::Response {
                id: 1,
                payload: ResponsePayload::Result(json!("first")),
            }),
            Routed::Delivered
        );
        assert_eq!(
            second.try_recv().expect("the second waiter is served"),
            Incoming::Response {
                id: 2,
                payload: ResponsePayload::Result(json!("second")),
            }
        );
        assert_eq!(
            first.try_recv().expect("the first waiter is served"),
            Incoming::Response {
                id: 1,
                payload: ResponsePayload::Result(json!("first")),
            }
        );
        assert_eq!(router.waiting(), 0);
    }

    #[test]
    fn a_reply_for_an_unknown_id_is_an_orphan_and_hurts_nobody() {
        let mut router = ResponseRouter::new();
        let waiter = router.expect(1);
        assert_eq!(
            router.route(Incoming::Response {
                id: 9999,
                payload: ResponsePayload::Result(json!(null)),
            }),
            Routed::Orphan("id 9999".to_owned())
        );
        assert_eq!(
            router.route(Incoming::UnmatchedId {
                raw: "\"abc\"".to_owned(),
            }),
            Routed::Orphan("id \"abc\"".to_owned())
        );
        assert_eq!(router.waiting(), 1, "the real waiter is untouched");
        assert_eq!(
            router.route(Incoming::Response {
                id: 1,
                payload: ResponsePayload::Result(json!("late")),
            }),
            Routed::Delivered
        );
        assert_eq!(
            waiter.try_recv().expect("the waiter is still served"),
            Incoming::Response {
                id: 1,
                payload: ResponsePayload::Result(json!("late")),
            }
        );
    }

    #[test]
    fn side_traffic_is_not_routed_to_a_waiter() {
        let mut router = ResponseRouter::new();
        let _waiter = router.expect(1);
        assert_eq!(
            router.route(Incoming::Notification {
                method: "notifications/message".to_owned(),
            }),
            Routed::Side(Incoming::Notification {
                method: "notifications/message".to_owned(),
            })
        );
        assert_eq!(router.waiting(), 1);
    }

    #[test]
    fn abandoning_a_waiter_makes_a_late_reply_an_orphan() {
        let mut router = ResponseRouter::new();
        let waiter = router.expect(5);
        router.abandon(5);
        assert_eq!(router.waiting(), 0);
        assert_eq!(
            router.route(Incoming::Response {
                id: 5,
                payload: ResponsePayload::Result(json!(null)),
            }),
            Routed::Orphan("id 5".to_owned())
        );
        assert!(
            waiter.try_recv().is_err(),
            "an abandoned waiter never receives anything"
        );
    }

    #[test]
    fn failing_all_wakes_every_waiter_with_the_same_code() {
        let mut router = ResponseRouter::new();
        let first = router.expect(1);
        let second = router.expect(2);
        assert_eq!(
            router.fail_all(WireCode::ProcessExited, "the pipe closed".to_owned()),
            2
        );
        assert_eq!(router.waiting(), 0);
        for waiter in [first, second] {
            assert_eq!(
                waiter.try_recv().expect("every waiter is woken"),
                Incoming::Fault {
                    code: WireCode::ProcessExited,
                    detail: "the pipe closed".to_owned(),
                }
            );
        }
    }

    #[test]
    fn registering_the_same_id_twice_fails_the_older_waiter() {
        let mut router = ResponseRouter::new();
        let older = router.expect(1);
        let _newer = router.expect(1);
        assert_eq!(
            older.try_recv().expect("the older waiter is told"),
            Incoming::Fault {
                code: WireCode::UnknownResponseId,
                detail: "request id 1 was registered twice".to_owned(),
            }
        );
        assert_eq!(router.waiting(), 1);
    }
}
