//! `llama-server` 线路映射的纯函数测试。
//!
//! 这些测试固定住三个函数的行为：把 DTO 转成字节、再转回
//! DTO，因此 socket 测试只需证明管道本身。没有监听器、没有时钟、
//! 没有模型。
//!
//! 运行方式：`cargo test -p model-client --test wire_functions`。

use std::collections::BTreeMap;

use model_client::llama::{build_body, parse_chat_response, parse_health};
use model_client::{
    ChatMessage, ChatRole, FinishReason, JsonSchemaSpec, ModelError, ModelRequest, Sampling, Usage,
};
use serde_json::{Value, json};

/// 一个请求，覆盖 body 构造器关注的每个字段。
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

/// 适配器被期望发到线路上的精确 JSON body。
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

/// `response_format` 必须严格按真实服务器接受的方式嵌套。
#[test]
fn build_body_keeps_the_response_format_shape_flat_and_strict() {
    let body = build_body(&sample_request());

    let format = &body["response_format"];
    assert_eq!(format["type"], json!("json_schema"));
    assert_eq!(format["json_schema"]["strict"], json!(true));
    // 陷阱在于：`strict` 必须与 name/schema 并列，位于 `json_schema` 内部，
    // 绝不能放在 `response_format` 顶层。
    assert!(format.get("strict").is_none(), "{format}");
    assert!(format.get("schema").is_none(), "{format}");
}

/// 没有 schema 的请求不得发送 schema，也不得发送
/// 它并不持有的 seed。
#[test]
fn build_body_omits_absent_optional_fields() {
    let mut request = sample_request();
    request.json_schema = None;
    request.sampling.seed = None;

    let body = build_body(&request);

    assert!(body.get("response_format").is_none(), "{body}");
    assert!(body.get("seed").is_none(), "{body}");
    // 确定性采样仍以定点数 -> 浮点数表达。
    assert_eq!(body["temperature"], json!(0.0));
    assert_eq!(body["top_p"], json!(1.0));
}

/// 调用方的簿记归我们管、不属于模型：它永远不会出现在线路上。
#[test]
fn build_body_never_sends_caller_bookkeeping() {
    let body = build_body(&sample_request());

    for absent in ["request_id", "timeout_ms", "priority", "metadata"] {
        assert!(body.get(absent).is_none(), "{absent} leaked into {body}");
    }
}

/// 正常路径，覆盖后端报告的全部内容。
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
    // 纯函数无法知道调用方的 request id、端点或时钟；这三项
    // 由 port 负责填充。
    assert_eq!(response.request_id, "");
    assert_eq!(response.config_id, "");
    assert_eq!(response.latency, Default::default());
}

/// `finish_reason: "length"` 表示回复被截断，必须能被看到。
#[test]
fn parse_chat_response_maps_finish_reason_length() {
    let body = r#"{
        "choices": [{ "message": { "content": "{\"action\":\"fo" }, "finish_reason": "length" }]
    }"#;

    let response = parse_chat_response(body).expect("a truncated reply is still a reply");

    assert_eq!(response.finish, FinishReason::Length);
    assert_eq!(response.text, "{\"action\":\"fo");
}

/// 未知的 finish reason 不得看起来像一次干净的结束。
#[test]
fn parse_chat_response_maps_unknown_finish_reason_to_unknown() {
    let body =
        r#"{ "choices": [{ "message": { "content": "" }, "finish_reason": "content_filter" }] }"#;

    let response = parse_chat_response(body).expect("the envelope is still valid");

    assert_eq!(response.finish, FinishReason::Unknown);
}

/// 空文本合法：对小枚举，文法可能产生 `""`。
#[test]
fn parse_chat_response_accepts_empty_text() {
    let body = r#"{ "choices": [{ "message": { "content": "" }, "finish_reason": "stop" }] }"#;

    let response = parse_chat_response(body).expect("empty text is not an error");

    assert_eq!(response.text, "");
    assert_eq!(response.finish, FinishReason::Stop);
}

/// `null` 内容（后端在工具调用上结束时会见到）按空文本处理。
#[test]
fn parse_chat_response_treats_null_content_as_empty_text() {
    let body = r#"{ "choices": [{ "message": { "role": "assistant", "content": null } }] }"#;

    let response = parse_chat_response(body).expect("null content is not a protocol error");

    assert_eq!(response.text, "");
}

/// 回复中没有 `usage` 不得让一个可用的回复失败：改用零值。
#[test]
fn parse_chat_response_defaults_missing_usage_to_zero() {
    let body = r#"{ "choices": [{ "message": { "content": "{\"action\":\"idle\"}" }, "finish_reason": "stop" }] }"#;

    let response = parse_chat_response(body).expect("missing usage is tolerated");

    assert_eq!(response.usage, Usage::default());
    assert_eq!(response.usage.prompt_tokens, 0);
    assert_eq!(response.usage.completion_tokens, 0);
    assert_eq!(response.text, "{\"action\":\"idle\"}");
}

/// 完全没有 `choices`：传输成功了，但 body 不是一次补全。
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

/// 空的 `choices` 数组是同类错误。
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

/// 非 JSON 的 body（HTML 错误页、被截断的流、纯文本）。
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

/// 空 body 会被拒绝，而不会被静默读成空回复。
#[test]
fn parse_chat_response_rejects_an_empty_body() {
    let error = parse_chat_response("   ").expect_err("an empty body must be rejected");

    assert!(matches!(error, ModelError::BadResponse { .. }), "{error:?}");
}

/// 携带错误对象的 200 响应：引用服务器给出的消息，
/// 它是可据以行动的部分。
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
    // 坏 body 是服务器的责任，但重试同一请求不会有帮助：
    // 调用方不得把它当作传输抖动。
    assert!(!error.is_retryable());
}

/// `/health` 与一个健康的 body。
#[test]
fn parse_health_accepts_status_ok() {
    let health = parse_health(r#"{ "status": "ok" }"#);

    assert!(health.ready);
    assert_eq!(health.detail, "status=ok");
    assert_eq!(health.model_id, None);
    assert_eq!(health.context_tokens, None);
}

/// body 主动提供的任何关于模型的信息都会被带出。
#[test]
fn parse_health_carries_optional_model_facts() {
    let health = parse_health(r#"{ "status": "ok", "model": "llama-3.2-1b", "n_ctx": 4096 }"#);

    assert!(health.ready);
    assert_eq!(health.model_id.as_deref(), Some("llama-3.2-1b"));
    assert_eq!(health.context_tokens, Some(4_096));
}

/// 已启动但未加载模型的服务器，对我们来说算宕机。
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

/// 没有 status 的对象不能视为就绪。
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

/// 健康端点上的垃圾内容是一种原因，绝不触发 panic。
#[test]
fn parse_health_reports_a_non_json_body_as_down() {
    let health = parse_health("OK");

    assert!(!health.ready);
    assert!(!health.detail.trim().is_empty());
}

/// body 构造器不得修改或消耗传入的请求，以便调用方在发送后还能记录它。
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
