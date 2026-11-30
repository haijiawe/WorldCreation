//! 针对真实 `llama-server` 和真实模型的可选端到端测试。
//!
//! 它由两个环境变量控制，因为本 crate 的其余测试必须保持封闭：
//!
//!
//! * `WORLDCREATION_LLAMA_SERVER` —— `llama-server.exe` 的路径。
//! * `WORLDCREATION_MODEL_GGUF` —— `.gguf` 权重的路径。
//!
//! 两者都设置表示「应当有真实服务器可用」。本测试
//! 从不自行启动它——子进程监管属于 sidecar crate 的职责，
//! 而非客户端。它改为连接 `WORLDCREATION_LLAMA_BASE_URL`（由 sidecar 打印），
//! 若该变量缺失，则带着明确信息跳过，
//! 而不是静默通过。
//!
//! 运行方式：
//!
//! ```text
//! WORLDCREATION_LLAMA_SERVER="…/llama-server.exe" \
//! WORLDCREATION_MODEL_GGUF="…/model.gguf" \
//! WORLDCREATION_LLAMA_BASE_URL="http://127.0.0.1:18080" \
//! cargo test -p model-client --test real_model -- --nocapture
//! ```

use std::time::Duration;

use model_client::llama::LlamaServerPort;
use model_client::{
    CancelToken, ChatMessage, ChatRole, FinishReason, JsonSchemaSpec, ModelPort, ModelRequest,
    Sampling,
};
use serde_json::json;

/// `.gguf` 模型名无法可靠地从路径推导，因此请求通过
/// 留空 `model` 来使用服务器的默认模型。
fn real_request(timeout_ms: u64) -> ModelRequest {
    ModelRequest {
        request_id: String::from("req-real-1"),
        model: String::new(),
        messages: vec![
            ChatMessage {
                role: ChatRole::System,
                content: String::from(
                    "You steer one being in a small simulated world. Answer with one action only.",
                ),
            },
            ChatMessage {
                role: ChatRole::User,
                content: String::from(
                    "The being is hungry and standing next to a berry bush. What does it do?",
                ),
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
                "properties": {
                    "action": { "type": "string", "enum": ["idle", "forage", "rest", "move"] }
                },
                "required": ["action"],
                "additionalProperties": false
            }),
            strict: true,
        }),
        timeout_ms,
        priority: 0,
        metadata: Default::default(),
    }
}

/// 经过修剪的非空环境变量。
fn env(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?;
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// 本测试需要的三个环境变量。
const REQUIRED_ENV: [&str; 3] = [
    "WORLDCREATION_LLAMA_SERVER",
    "WORLDCREATION_MODEL_GGUF",
    "WORLDCREATION_LLAMA_BASE_URL",
];

/// 与调用方启动的真实 `llama-server` 通信。
///
/// 使用 `#[ignore]` 而非提前 `return`：普通 `cargo test` 运行
/// 完全不计入；显式运行但缺少三个变量时退出码为
/// `3`，而不是报告通过。契约 §4.8 禁止旧做法
/// （`eprintln!("SKIPPED")` + `return`），因为它把「什么都没验证」
/// 变成绿灯——本测试过去正是如此。
#[tokio::test]
#[ignore = "requires a real llama-server and model: set WORLDCREATION_LLAMA_SERVER, WORLDCREATION_MODEL_GGUF and WORLDCREATION_LLAMA_BASE_URL, then run with --ignored"]
async fn real_model_answers_a_schema_constrained_question() {
    // 没有输入却运行 `#[ignore]` 测试是误用，不是空操作。
    let mut missing = Vec::new();
    for name in REQUIRED_ENV {
        if env(name).is_none() {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        eprintln!(
            "ERROR: this test was run explicitly but {} {} not set; it cannot prove \
             anything, so it fails instead of passing silently",
            missing.join(", "),
            if missing.len() == 1 { "is" } else { "are" }
        );
        std::process::exit(3);
    }
    let server_path = env("WORLDCREATION_LLAMA_SERVER").expect("checked above");
    let gguf_path = env("WORLDCREATION_MODEL_GGUF").expect("checked above");
    let base_url = env("WORLDCREATION_LLAMA_BASE_URL").expect("checked above");
    eprintln!(
        "RUNNING real-model test against {base_url} (llama-server={server_path}, \
         gguf={gguf_path})"
    );

    let port = LlamaServerPort::new(base_url.clone(), String::new());

    // 1. 存活检查，sidecar 在首次真实请求前也会轮询。
    let health = port.health().await;
    assert!(
        health.ready,
        "the real server at {base_url} is not ready: {}",
        health.detail
    );

    // 2. 一次受 schema 约束的补全，与世界实际请求方式一致。
    let response = port
        .complete(real_request(60_000), CancelToken::new())
        .await
        .expect("the real server must answer a schema-constrained request");

    eprintln!(
        "real reply after {} ms: {} (prompt {} + completion {} tokens, finish {:?})",
        response.latency.total_ms,
        response.text,
        response.usage.prompt_tokens,
        response.usage.completion_tokens,
        response.finish
    );

    assert_eq!(response.request_id, "req-real-1");
    assert_eq!(
        response.finish,
        FinishReason::Stop,
        "a 64-token budget must not truncate a one-word action: {}",
        response.text
    );
    assert_eq!(
        response.config_id,
        format!("@{base_url}"),
        "the default model was requested, so config_id is <default>@<base>"
    );

    // 语法约束本应保证这是 JSON；断言它确实是。
    let value: serde_json::Value = serde_json::from_str(response.text.trim())
        .unwrap_or_else(|err| panic!("the reply must be JSON ({err}): {}", response.text));
    let action = value
        .get("action")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| panic!("the reply must carry an action: {value}"));
    assert!(
        ["idle", "forage", "rest", "move"].contains(&action),
        "the action must come from the enum: {action}"
    );

    // token 用量证明回复确实来自模型，而非预置内容。
    assert!(
        response.usage.prompt_tokens > 0,
        "a real server reports prompt usage, got {:?}",
        response.usage
    );
    assert!(response.usage.completion_tokens > 0);
    assert!(
        response.latency.total_ms > 0,
        "a real round trip takes real time"
    );
    assert!(response.latency.total_ms < Duration::from_secs(60).as_millis() as u64);
}
