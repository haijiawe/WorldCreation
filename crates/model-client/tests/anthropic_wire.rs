//! [`model_client::anthropic`] 纯 wire 函数的离线测试。
//!
//! 这里不打开 socket、不读时钟、也不需要凭据：整套 Anthropic Messages 映射——
//! 请求体、回复解码，以及"200 但空补全"的判定——都是纯函数，因此在此把格式固定下来，
//! 而不是等到生产环境中才发现。
//!
//! 运行方式：`cargo test -p model-client --test anthropic_wire`。

use serde_json::json;

use model_client::anthropic::{
    API_KEY_ENV_VAR, AnthropicMessagesPort, build_body, error_for_status, parse_error_body,
    parse_messages_response,
};
use model_client::{
    CancelToken, ChatMessage, ChatRole, FinishReason, JsonSchemaSpec, ModelError, ModelPort,
    ModelRequest, Sampling,
};

/// 一个与世界实际发出的请求同构的请求：一个 system prompt、一个 user 回合、
/// 贪心采样，以及该通道无法支持的 schema。
fn sample_request() -> ModelRequest {
    ModelRequest {
        request_id: String::from("req-wire-1"),
        model: String::from("deepseek-v4.1-flash-1017"),
        messages: vec![
            ChatMessage {
                role: ChatRole::System,
                content: String::from("You are a being in a small world."),
            },
            ChatMessage {
                role: ChatRole::User,
                content: String::from("pick an action"),
            },
        ],
        sampling: Sampling {
            temperature_milli: 0,
            top_p_milli: 1_000,
            max_tokens: 64,
            seed: Some(7),
        },
        json_schema: Some(JsonSchemaSpec {
            name: String::from("being_action"),
            schema: json!({
                "type": "object",
                "properties": { "action": { "type": "string" } },
                "required": ["action"]
            }),
            strict: true,
        }),
        timeout_ms: 5_000,
        priority: 0,
        metadata: Default::default(),
    }
}

/// 一个健康回复，形状与端点实际发送的一致：`stop_reason` 被接受，
/// `usage` 还携带了额外的 `billing_usage` 对象。
const HEALTHY_REPLY: &str = r#"{
    "id": "msg_01",
    "type": "message",
    "role": "assistant",
    "model": "deepseek-v4.1-flash-1017",
    "content": [{ "type": "text", "text": "{\"action\":\"forage\"}" }],
    "stop_reason": "end_turn",
    "usage": {
        "input_tokens": 42,
        "output_tokens": 9,
        "billing_usage": { "openai_usage": { "prompt_tokens": 42 } }
    }
}"#;

// ---------------------------------------------------------------------------
// build_body
// ---------------------------------------------------------------------------

#[test]
fn body_carries_thinking_disabled() {
    let body = build_body(&sample_request());

    // 该 provider 需要的唯一私有开关。没有它，上游会把整个预算花在隐藏的思维链上，
    // 然后以 200 返回、却没有正文。
    assert_eq!(
        body.get("thinking"),
        Some(&json!({ "type": "disabled" })),
        "the request body must disable thinking: {body}"
    );
}

#[test]
fn body_lifts_system_message_out_of_messages() {
    let body = build_body(&sample_request());

    assert_eq!(
        body["system"],
        json!("You are a being in a small world."),
        "the system prompt belongs in the top-level field, not in messages"
    );
    assert_eq!(
        body["messages"],
        json!([{ "role": "user", "content": [{ "type": "text", "text": "pick an action" }] }]),
        "only non-system turns stay in messages"
    );
    assert_eq!(body["model"], json!("deepseek-v4.1-flash-1017"));
    assert_eq!(body["max_tokens"], json!(64));
}

#[test]
fn body_sends_no_tools_and_ignores_the_schema() {
    let body = build_body(&sample_request());

    // 该通道上的结构化输出不可靠（契约 §4.8），因此完全不发送 tool 相关管道——
    // 而 schema 也绝不能变成错误。
    assert!(body.get("tools").is_none(), "no tools may be sent: {body}");
    assert!(
        body.get("tool_choice").is_none(),
        "no tool_choice may be sent: {body}"
    );
    assert!(
        body.get("response_format").is_none(),
        "no response_format may be sent: {body}"
    );
    assert!(
        body.get("json_schema").is_none(),
        "the schema must not leak onto the wire: {body}"
    );
}

#[test]
fn body_clamps_sampling_and_drops_the_seed() {
    let mut request = sample_request();
    request.sampling = Sampling {
        // 超过 Anthropic 的上限 1.0，但对 llama.cpp 是合法的。
        temperature_milli: 1_900,
        top_p_milli: 2_000,
        max_tokens: 64,
        seed: Some(11),
    };
    let body = build_body(&request);

    assert_eq!(body["temperature"], json!(1.0), "temperature is clamped");
    assert_eq!(body["top_p"], json!(1.0), "top_p is clamped");
    assert!(
        body.get("seed").is_none(),
        "the Messages protocol has no seed field: {body}"
    );
}

// ---------------------------------------------------------------------------
// parse_messages_response
// ---------------------------------------------------------------------------

#[test]
fn response_parses_text_usage_and_stop_reason() {
    let parsed = parse_messages_response(HEALTHY_REPLY).expect("a healthy reply must parse");

    assert_eq!(parsed.text, r#"{"action":"forage"}"#);
    assert_eq!(parsed.finish, FinishReason::Stop);
    assert_eq!(parsed.usage.prompt_tokens, 42);
    assert_eq!(parsed.usage.completion_tokens, 9);
    assert_eq!(parsed.model_id, "deepseek-v4.1-flash-1017");
}

#[test]
fn response_ignores_the_extra_billing_usage_object() {
    // `HEALTHY_REPLY` 中存在 `usage.billing_usage`；token 计数必须来自
    // `input_tokens`/`output_tokens`，且不能因未知的嵌套结构而失败。
    let parsed = parse_messages_response(HEALTHY_REPLY).expect("billing_usage must be ignored");
    assert_eq!(parsed.usage.prompt_tokens, 42);
    assert_eq!(parsed.usage.completion_tokens, 9);

    let nested_only = r#"{
        "content": [{ "type": "text", "text": "ok" }],
        "stop_reason": "end_turn",
        "usage": { "billing_usage": { "openai_usage": { "prompt_tokens": 7 } } }
    }"#;
    // 没有 `output_tokens` 时，回复没有任何输出证据，因此属于空补全失败——
    // 而非解析错误。
    match parse_messages_response(nested_only) {
        Err(ModelError::EmptyCompletion { .. }) => {}
        other => panic!("a reply without output_tokens must be EmptyCompletion, got {other:?}"),
    }
}

#[test]
fn response_skips_thinking_blocks() {
    let body = r#"{
        "content": [
            { "type": "thinking", "thinking": "weighing options" },
            { "type": "text", "text": "rest" }
        ],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 5, "output_tokens": 2 }
    }"#;
    let parsed = parse_messages_response(body).expect("a text block plus a thinking block parses");

    assert_eq!(
        parsed.text, "rest",
        "only text blocks are the answer; a hidden thought must never be pasted into a proposal"
    );
}

#[test]
fn response_with_empty_text_is_an_empty_completion() {
    let body = r#"{
        "content": [{ "type": "text", "text": "   " }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 11, "output_tokens": 4 }
    }"#;

    match parse_messages_response(body) {
        Err(ModelError::EmptyCompletion {
            model_id,
            finish_reason,
        }) => {
            assert_eq!(
                model_id, "",
                "the body named no model; the caller fills it in"
            );
            assert_eq!(finish_reason.as_deref(), Some("end_turn"));
        }
        other => panic!("whitespace-only text must be EmptyCompletion, got {other:?}"),
    }
}

#[test]
fn response_with_zero_output_tokens_is_an_empty_completion() {
    // 实测到的缺陷：上游隐藏的思维链消耗了全部预算，于是 `200` 带着文本返回，
    // 却没有计费的输出。
    let body = r#"{
        "content": [{ "type": "text", "text": "partial" }],
        "stop_reason": "max_tokens",
        "usage": { "input_tokens": 11, "output_tokens": 0 }
    }"#;

    match parse_messages_response(body) {
        Err(ModelError::EmptyCompletion { finish_reason, .. }) => {
            assert_eq!(finish_reason.as_deref(), Some("max_tokens"))
        }
        other => panic!("output_tokens == 0 must be EmptyCompletion, got {other:?}"),
    }
}

#[test]
fn response_without_stop_reason_does_not_panic() {
    // 每个真实回复都实测过：该字段是整个缺失，而不是 null。
    let body = r#"{
        "content": [{ "type": "text", "text": "forage" }],
        "usage": { "input_tokens": 12, "output_tokens": 3 }
    }"#;

    let parsed =
        parse_messages_response(body).expect("a missing stop_reason must not fail parsing");

    assert_eq!(parsed.text, "forage");
    assert_eq!(
        parsed.finish,
        FinishReason::Unknown,
        "an absent stop_reason means the gateway did not say, not that it failed; \
         every real reply from this provider omits the field"
    );
}

#[test]
fn response_parsing_a_200_error_object_is_a_bad_response() {
    let body = r#"{"error":{"code":"","message":"nope","type":"new_api_error"}}"#;

    match parse_messages_response(body) {
        Err(ModelError::BadResponse { detail }) => {
            assert!(
                detail.contains("nope"),
                "the provider's message is quoted: {detail}"
            );
        }
        other => panic!("a 200 carrying an error object is not a completion, got {other:?}"),
    }
}

#[test]
fn response_without_content_is_a_bad_response() {
    for body in ["{}", r#"{"content":{}}"#, ""] {
        match parse_messages_response(body) {
            Err(ModelError::BadResponse { .. }) => {}
            other => panic!("{body} must be BadResponse, got {other:?}"),
        }
    }
}

#[test]
fn empty_completion_is_not_retryable() {
    let body = r#"{
        "content": [{ "type": "text", "text": "" }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 3, "output_tokens": 0 }
    }"#;
    let error = parse_messages_response(body).expect_err("empty text must fail");

    assert!(
        !error.is_retryable(),
        "retrying would burn the budget again"
    );
    assert_eq!(error.code(), "MODEL_EMPTY_COMPLETION");
    assert!(
        !error.is_availability(),
        "the provider is reachable; this is a content defect, not an outage"
    );
}

// ---------------------------------------------------------------------------
// parse_error_body / error_for_status
// ---------------------------------------------------------------------------

#[test]
fn error_body_prefers_the_provider_message() {
    let body = r#"{"error":{"code":"","message":"This token has no access to model x","type":"new_api_error"}}"#;

    assert_eq!(
        parse_error_body(body),
        "This token has no access to model x",
        "the provider's own wording is the actionable detail"
    );
}

#[test]
fn error_body_falls_back_to_the_raw_text() {
    let body = "upstream proxy refused the connection";

    assert_eq!(parse_error_body(body), body);
    assert_eq!(
        parse_error_body(""),
        "the server answered with an error status and an empty body; it sent no message",
        "an empty error body must still explain itself"
    );

    let long = "x".repeat(400);
    let quoted = parse_error_body(&long);
    assert!(
        quoted.chars().count() <= 241,
        "a quoted body is truncated to the 240-character limit: {} chars",
        quoted.chars().count()
    );
}

#[test]
fn error_body_without_a_message_quotes_the_object() {
    let body = r#"{"error":{"code":"","type":"new_api_error"}}"#;
    let detail = parse_error_body(body);

    assert!(
        detail.contains("new_api_error"),
        "with no message the raw body is the only evidence: {detail}"
    );
}

#[test]
fn forbidden_status_is_http_not_a_config_error() {
    // 实测：未知模型在该 provider 上返回 403。它必须保持为 HTTP 失败：
    // 由 provider 决定 token 能访问什么。
    let body = r#"{"error":{"code":"","message":"This token has no access to model ghost-model","type":"new_api_error"}}"#;

    match error_for_status(403, body) {
        ModelError::Http { status, detail } => {
            assert_eq!(status, 403);
            assert_eq!(detail, "This token has no access to model ghost-model");
        }
        other => panic!("403 must be ModelError::Http, got {other:?}"),
    }
}

#[test]
fn every_non_success_status_is_http() {
    for status in [400_u16, 401, 403, 404, 429, 500, 503] {
        match error_for_status(status, r#"{"error":{"message":"denied"}}"#) {
            ModelError::Http { status: got, .. } => assert_eq!(got, status),
            other => panic!("{status} must be ModelError::Http, got {other:?}"),
        }
    }
}

/// key 来源变量的名字是契约的一部分；一个没有测试守护的拼写错误，
// 要到生产环境才会暴露。
#[test]
fn the_key_environment_variable_name_is_the_contract_one() {
    assert_eq!(API_KEY_ENV_VAR, "WORLDCREATION_MODEL_API_KEY");
}

#[tokio::test]
async fn a_missing_key_is_an_unavailable_error_not_a_panic() {
    // 只有在开发者自身环境没有 key 时才可观测；在已配置 key 的机器上无法
    // 触发该路径，测试会如实说明这一点，而不是假装它跑过了。
    if std::env::var(API_KEY_ENV_VAR).is_ok() {
        eprintln!(
            "SKIPPED: {API_KEY_ENV_VAR} is set in this environment, so the no-key path cannot be observed"
        );
        return;
    }

    let port = AnthropicMessagesPort::new("http://127.0.0.1:1", "some-model");
    assert!(
        !port.has_api_key(),
        "no key is configured, so none is reported"
    );

    let error = port
        .complete(sample_request(), CancelToken::new())
        .await
        .expect_err("a port without a key must refuse the call");
    match error {
        ModelError::Unavailable { detail } => {
            assert!(
                detail.contains(API_KEY_ENV_VAR),
                "the message names the variable to set, and only the name: {detail}"
            );
        }
        other => panic!("a missing key must be Unavailable, got {other:?}"),
    }

    let health = port.health().await;
    assert!(!health.ready, "a keyless port is not ready");
}
