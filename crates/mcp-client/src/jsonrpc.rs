//! The smallest JSON-RPC 2.0 subset this client needs, and the id-to-waiter table that makes
//! out-of-order replies safe.
//!
//! One frame is one line. Every function here is pure: [`parse_message`] turns a decoded line
//! into an [`Incoming`] value, [`encode_request`] and friends turn values into lines, and
//! [`ResponseRouter`] is a plain map with no IO. That is deliberate — the ordering rules (a reply
//! may arrive for any id, at any time, and the transport may interleave notifications) are the
//! part most worth testing by construction, so they are tested without a process.
//!
//! # What is deliberately not implemented
//!
//! * Batching (JSON-RPC 2.0 allows an array of messages): refused as
//!   [`WireCode::UnexpectedPayload`], because a batch would make "one frame, one reply" untrue.
//! * `params` positional arrays: sent as objects, accepted as anything.
//! * Progress notifications, cancellation, and every MCP method beyond `initialize`,
//!   `tools/list` and `tools/call`.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use serde_json::Value;

use crate::wire::WireCode;

/// The only JSON-RPC version this client speaks.
pub(crate) const JSONRPC_VERSION: &str = "2.0";

/// The handshake method.
pub(crate) const METHOD_INITIALIZE: &str = "initialize";
/// The notification a client sends once the handshake has been accepted.
pub(crate) const METHOD_INITIALIZED_NOTIFICATION: &str = "notifications/initialized";
/// Tool discovery.
pub(crate) const METHOD_TOOLS_LIST: &str = "tools/list";
/// Tool invocation.
pub(crate) const METHOD_TOOLS_CALL: &str = "tools/call";

/// The JSON-RPC code for "this method does not exist here".
pub(crate) const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;

/// The payload of a JSON-RPC response that carries an `id`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResponsePayload {
    /// A successful reply.
    Result(Value),
    /// An error object with the server's own code and message. Neither is interpreted beyond
    /// `-32601`, which becomes [`WireCode::UnknownMethod`].
    Error {
        /// The JSON-RPC error code the server chose.
        code: i64,
        /// The server's message, kept verbatim for the caller to show.
        message: String,
    },
}

/// One decoded frame, classified.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Incoming {
    /// A reply to a request this client sent, with our `id` echoed back.
    Response {
        /// The id we sent.
        id: u64,
        /// The reply body.
        payload: ResponsePayload,
    },
    /// A transport-level failure handed to whichever waiter is blocked.
    Fault {
        /// The closed code.
        code: WireCode,
        /// What happened, for the caller's log.
        detail: String,
    },
    /// A server-to-client notification. Accepted and counted, then ignored: this client
    /// subscribes to nothing.
    Notification {
        /// The method name.
        method: String,
    },
    /// A server-to-client request. Answered with `-32601` and recorded as
    /// [`WireCode::UnknownMethod`]; this client offers the server no sampling, no roots and no
    /// elicitation.
    ServerRequest {
        /// The id the server chose, echoed back verbatim.
        id: Value,
        /// The method the server wants.
        method: String,
    },
    /// A response whose `id` is not an unsigned integer, so it cannot name any of our requests.
    UnmatchedId {
        /// The id as it appeared on the wire.
        raw: String,
    },
}

/// Turns one decoded line into one [`Incoming`] value.
///
/// # Errors
///
/// A `(code, detail)` pair where the code is the closed wire code for the first violated rule:
/// [`WireCode::MalformedJson`] when the line is not JSON, [`WireCode::UnexpectedPayload`] when it
/// is JSON but not a frame this client understands.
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

/// Encodes one request as a single line (no trailing newline).
///
/// The result never contains a raw `\n` or `\r`: `serde_json` escapes both inside strings, so the
/// one-frame-one-line invariant holds even when an argument contains a newline.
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

/// Encodes one notification as a single line (no trailing newline).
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

/// Encodes an error reply to a server-to-client request, echoing its `id` verbatim.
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

/// What [`ResponseRouter::route`] decided about one frame.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Routed {
    /// The frame was handed to the waiter that asked for that id.
    Delivered,
    /// A response whose id names no waiter. Non-fatal: recorded as
    /// [`WireCode::UnknownResponseId`] and dropped, because a stray reply must not take down a
    /// healthy connection.
    Orphan(String),
    /// A notification, a server request, or a transport fault: not a response at all.
    Side(Incoming),
}

/// The `id -> waiter` table.
///
/// Only the reader thread calls [`ResponseRouter::route`]; only the calling thread calls
/// [`ResponseRouter::expect`] and [`ResponseRouter::abandon`]. Both sides go through the client's
/// mutex, so the map is never raced on.
#[derive(Debug, Default)]
pub(crate) struct ResponseRouter {
    waiters: BTreeMap<u64, Sender<Incoming>>,
}

impl ResponseRouter {
    /// An empty table.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Registers `id` and returns the channel its reply will arrive on.
    ///
    /// Reusing an id fails the older waiter rather than leaking it. Ids are monotonically
    /// increasing in this client, so that branch exists for the test that proves it, not for
    /// normal traffic.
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

    /// Forgets `id` — called when a caller gives up (timeout) so a late reply cannot be delivered
    /// to a receiver nobody holds.
    pub(crate) fn abandon(&mut self, id: u64) {
        self.waiters.remove(&id);
    }

    /// How many callers are currently waiting.
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.waiters.len()
    }

    /// Hands `incoming` to the right waiter, or classifies it.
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

    /// Fails every waiter with the same fault, returning how many were waiting.
    ///
    /// Used when the transport dies: a caller must never be left blocked on a channel whose
    /// sender has been dropped by a thread that already exited without telling it why.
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

        // The reply to the second request arrives first.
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
