//! Pure-function tests for the `llama-server` wire mapping.
//!
//! These pin the three functions that turn DTOs into bytes and bytes back into
//! DTOs, so the socket tests only have to prove the plumbing. No listener, no
//! clock, no model.
//!
//! Run with `cargo test -p model-client --test wire_functions`.

use std::collections::BTreeMap;

use model_client::llama::{build_body, parse_chat_response, parse_health};
use model_client::{
    ChatMessage, ChatRole, FinishReason, JsonSchemaSpec, ModelError, ModelRequest, Sampling, Usage,
};
use serde_json::{Value, json};

/// One request that exercises every field the body builder looks at.
fn sample_request() -> ModelRequest {
    let mut metadata = BTreeMap::new();
    metadata.insert(String::from("being_id"), String::from("b-42"));

    ModelRequest {
        request_id: String::from("req-1"),
        model: String::from("llama-3.2-1b-instruct"),
        messages: vec![
            ChatMessage {
                role: ChatRole::System,
                content: String::from("you are a being in a world"),
            },
            ChatMessage {
                role: ChatRole::User,
                content: String::from("what do you do next?"),
            },
        ],
        sampling: Sampling {
            temperature_milli: 0,
            top_p_milli: 1_000,
            max_tokens: 32,
            seed: Some(7),
        },
        json_schema: Some(JsonSchemaSpec {
            name: String::from("being_action"),
            schema: json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["idle", "forage", "rest"] }
                },
                "required": ["action"],
                "additionalProperties": false
            }),
            strict: true,
        }),
        timeout_ms: 5_000,
        priority: 3,
        metadata,
    }
}

/// The exact JSON body the adapter is expected to put on the wire.
#[test]
fn build_body_maps_json_schema_to_response_format() {
    let body = build_body(&sample_request());

    assert_eq!(
        body,
        json!({
            "model": "llama-3.2-1b-instruct",
            "messages": [
                { "role": "system", "content": "you are a being in a world" },
                { "role": "user", "content": "what do you do next?" }
            ],
            "temperature": 0.0,
            "top_p": 1.0,
            "max_tokens": 32,
            "stream": false,
            "seed": 7,
            "response_format": {
                "type": "json_schema",
                "json_schema": {
                    "name": "being_action",
                    "schema": {
                        "type": "object",
                        "properties": {
                            "action": { "type": "string", "enum": ["idle", "forage", "rest"] }
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    },
                    "strict": true
                }
            }
        })
    );
}

/// `response_format` must be nested exactly the way the real server accepts it.
#[test]
fn build_body_keeps_the_response_format_shape_flat_and_strict() {
    let body = build_body(&sample_request());

    let format = &body["response_format"];
    assert_eq!(format["type"], json!("json_schema"));
    assert_eq!(format["json_schema"]["strict"], json!(true));
    // The trap: `strict` must sit beside name/schema, inside `json_schema`,
    // never at the top of `response_format`.
    assert!(format.get("strict").is_none(), "{format}");
    assert!(format.get("schema").is_none(), "{format}");
}

/// A request without a schema must not send one, and must not send a seed it
/// does not have.
#[test]
fn build_body_omits_absent_optional_fields() {
    let mut request = sample_request();
    request.json_schema = None;
    request.sampling.seed = None;

    let body = build_body(&request);

    assert!(body.get("response_format").is_none(), "{body}");
    assert!(body.get("seed").is_none(), "{body}");
    // Deterministic sampling is still expressed as fixed point -> float.
    assert_eq!(body["temperature"], json!(0.0));
    assert_eq!(body["top_p"], json!(1.0));
}

/// Caller bookkeeping is ours, not the model's: it never reaches the wire.
#[test]
fn build_body_never_sends_caller_bookkeeping() {
    let body = build_body(&sample_request());

    for absent in ["request_id", "timeout_ms", "priority", "metadata"] {
        assert!(body.get(absent).is_none(), "{absent} leaked into {body}");
    }
}

/// The happy path, with everything the backend reports.
#[test]
fn parse_chat_response_reads_text_usage_finish_and_model() {
    let body = r#"{
        "id": "chatcmpl-1",
        "model": "llama-3.2-1b-instruct",
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": "{\"action\":\"forage\"}" },
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 45, "completion_tokens": 16 }
    }"#;

    let response = parse_chat_response(body).expect("a well-formed reply must parse");

    assert_eq!(response.text, r#"{"action":"forage"}"#);
    assert_eq!(
        response.usage,
        Usage {
            prompt_tokens: 45,
            completion_tokens: 16
        }
    );
    assert_eq!(response.finish, FinishReason::Stop);
    assert_eq!(response.model_id, "llama-3.2-1b-instruct");
    // The pure function cannot know the caller's request id, the endpoint, or
    // the clock; those three are the port's to fill.
    assert_eq!(response.request_id, "");
    assert_eq!(response.config_id, "");
    assert_eq!(response.latency, Default::default());
}

/// `finish_reason: "length"` means the reply was cut off and must be visible.
#[test]
fn parse_chat_response_maps_finish_reason_length() {
    let body = r#"{
        "choices": [{ "message": { "content": "{\"action\":\"fo" }, "finish_reason": "length" }]
    }"#;

    let response = parse_chat_response(body).expect("a truncated reply is still a reply");

    assert_eq!(response.finish, FinishReason::Length);
    assert_eq!(response.text, "{\"action\":\"fo");
}

/// An unknown finish reason must not look like a clean stop.
#[test]
fn parse_chat_response_maps_unknown_finish_reason_to_unknown() {
    let body =
        r#"{ "choices": [{ "message": { "content": "" }, "finish_reason": "content_filter" }] }"#;

    let response = parse_chat_response(body).expect("the envelope is still valid");

    assert_eq!(response.finish, FinishReason::Unknown);
}

/// Empty text is legal: the grammar can produce `""` for a small enum.
#[test]
fn parse_chat_response_accepts_empty_text() {
    let body = r#"{ "choices": [{ "message": { "content": "" }, "finish_reason": "stop" }] }"#;

    let response = parse_chat_response(body).expect("empty text is not an error");

    assert_eq!(response.text, "");
    assert_eq!(response.finish, FinishReason::Stop);
}

/// A `null` content (seen when a backend finishes on a tool call) reads as empty.
#[test]
fn parse_chat_response_treats_null_content_as_empty_text() {
    let body = r#"{ "choices": [{ "message": { "role": "assistant", "content": null } }] }"#;

    let response = parse_chat_response(body).expect("null content is not a protocol error");

    assert_eq!(response.text, "");
}

/// No `usage` in the reply must not fail a usable reply: zeros instead.
#[test]
fn parse_chat_response_defaults_missing_usage_to_zero() {
    let body = r#"{ "choices": [{ "message": { "content": "{\"action\":\"idle\"}" }, "finish_reason": "stop" }] }"#;

    let response = parse_chat_response(body).expect("missing usage is tolerated");

    assert_eq!(response.usage, Usage::default());
    assert_eq!(response.usage.prompt_tokens, 0);
    assert_eq!(response.usage.completion_tokens, 0);
    assert_eq!(response.text, "{\"action\":\"idle\"}");
}

/// No `choices` at all: the transport worked, the body is not a completion.
#[test]
fn parse_chat_response_rejects_a_body_without_choices() {
    let body = r#"{ "id": "chatcmpl-1", "model": "m" }"#;

    let error = parse_chat_response(body).expect_err("a body without choices must be rejected");

    match &error {
        ModelError::BadResponse { detail } => {
            assert!(
                detail.contains("choices"),
                "detail must name the problem: {detail}"
            )
        }
        other => panic!("expected ModelError::BadResponse, got {other:?}"),
    }
    assert_eq!(error.code(), "MODEL_BAD_RESPONSE");
}

/// An empty `choices` array is the same kind of wrong.
#[test]
fn parse_chat_response_rejects_an_empty_choices_array() {
    let body = r#"{ "choices": [] }"#;

    let error = parse_chat_response(body).expect_err("an empty choices array must be rejected");

    match &error {
        ModelError::BadResponse { detail } => {
            assert!(
                detail.contains("empty"),
                "detail must say it was empty: {detail}"
            )
        }
        other => panic!("expected ModelError::BadResponse, got {other:?}"),
    }
}

/// A non-JSON body (an HTML error page, a truncated stream, plain text).
#[test]
fn parse_chat_response_rejects_a_non_json_body() {
    let error = parse_chat_response("<html>502 Bad Gateway</html>")
        .expect_err("a non-JSON body must be rejected");

    match &error {
        ModelError::BadResponse { detail } => {
            assert!(
                detail.contains("not JSON"),
                "detail must name the problem: {detail}"
            );
            assert!(
                detail.contains("Bad Gateway"),
                "detail must quote the body: {detail}"
            );
        }
        other => panic!("expected ModelError::BadResponse, got {other:?}"),
    }
}

/// An empty body is rejected, not silently read as an empty reply.
#[test]
fn parse_chat_response_rejects_an_empty_body() {
    let error = parse_chat_response("   ").expect_err("an empty body must be rejected");

    assert!(matches!(error, ModelError::BadResponse { .. }), "{error:?}");
}

/// A 200 carrying an error object: quote the server's message, it is the
/// actionable part.
#[test]
fn parse_chat_response_rejects_an_error_shaped_body() {
    let body = r#"{
        "error": {
            "message": "the context window is full",
            "type": "invalid_request_error",
            "code": 400
        }
    }"#;

    let error = parse_chat_response(body).expect_err("an error object must be rejected");

    match &error {
        ModelError::BadResponse { detail } => {
            assert!(
                detail.contains("the context window is full"),
                "detail must quote the server message: {detail}"
            );
        }
        other => panic!("expected ModelError::BadResponse, got {other:?}"),
    }
    // A bad body is the server's fault, but retrying the same request will not
    // help: the caller must not treat it as a transport hiccup.
    assert!(!error.is_retryable());
}

/// `/health` with a healthy body.
#[test]
fn parse_health_accepts_status_ok() {
    let health = parse_health(r#"{ "status": "ok" }"#);

    assert!(health.ready);
    assert_eq!(health.detail, "status=ok");
    assert_eq!(health.model_id, None);
    assert_eq!(health.context_tokens, None);
}

/// Anything the body volunteers about the model is carried through.
#[test]
fn parse_health_carries_optional_model_facts() {
    let health = parse_health(r#"{ "status": "ok", "model": "llama-3.2-1b", "n_ctx": 4096 }"#);

    assert!(health.ready);
    assert_eq!(health.model_id.as_deref(), Some("llama-3.2-1b"));
    assert_eq!(health.context_tokens, Some(4_096));
}

/// A server that is up but not loaded is down for our purposes.
#[test]
fn parse_health_reports_a_non_ok_status_as_down() {
    let health = parse_health(r#"{ "status": "loading model" }"#);

    assert!(!health.ready);
    assert!(
        health.detail.contains("loading model"),
        "detail must repeat the reported status: {}",
        health.detail
    );
}

/// A status-less object cannot be trusted as ready.
#[test]
fn parse_health_reports_a_status_less_body_as_down() {
    let health = parse_health(r#"{ "error": "no model loaded" }"#);

    assert!(!health.ready);
    assert!(!health.detail.trim().is_empty());
    assert!(
        health.detail.contains("no model loaded"),
        "detail must quote the body: {}",
        health.detail
    );
}

/// Garbage on the health endpoint is a reason, never a panic.
#[test]
fn parse_health_reports_a_non_json_body_as_down() {
    let health = parse_health("OK");

    assert!(!health.ready);
    assert!(!health.detail.trim().is_empty());
}

/// The body builder must not mutate or consume the request it is given, so the
/// caller can log it after sending.
#[test]
fn build_body_is_pure() {
    let request = sample_request();
    let before: Value = serde_json::to_value(&request).expect("the DTO serializes");

    let first = build_body(&request);
    let second = build_body(&request);

    assert_eq!(first, second);
    assert_eq!(
        serde_json::to_value(&request).expect("still serializes"),
        before
    );
}
