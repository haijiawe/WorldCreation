//! 真实端点测试：一次实际的 `POST /v1/messages`。
//!
//! 由环境变量控制，绝不使用仓库中的凭据。必须同时设置两个变量：
//!
//! * `WORLDCREATION_MODEL_API_KEY` —— 密钥（由端口自身读取，本测试绝不接触或打印它）。
//! * `WORLDCREATION_ANTHROPIC_BASE_URL` —— 端点地址，例如 `https://api.example.com`。
//!
//! `WORLDCREATION_ANTHROPIC_MODEL` 可选，默认为 JOB-0005 测得的模型。
//!
//! 门禁关闭时测试打印 `SKIPPED: …` 并以 **3** 退出。它不会以 0 退出，也不会静默通过：
//! 一个没有真正访问任何端点却悄悄报告成功的「真实端点测试」比没有测试更糟，
//! 因此跳过被视为调用方可见的失败。出于同样原因，该测试被 `#[ignore]`：
//! 在无凭据环境中 `cargo test --all-targets` 必须保持全绿，而本测试刻意用
//!
//! ```text
//! cargo test -p model-client --test anthropic_real -- --ignored --nocapture
//! ```
//!
//! 运行，并报告实测往返结果或以 3 退出。

use std::time::Instant;

use model_client::anthropic::AnthropicMessagesPort;
use model_client::{
    CancelToken, ChatMessage, ChatRole, FinishReason, ModelPort, ModelRequest, Sampling,
};

/// JOB-0005 在托管端点上测得的模型。
const DEFAULT_MODEL: &str = "deepseek-v4.1-flash-1017";

/// 指定端点地址的变量名。密钥的变量名来自端口本身。
const BASE_URL_ENV_VAR: &str = "WORLDCREATION_ANTHROPIC_BASE_URL";

/// 读取非空环境变量。
fn env_var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[tokio::test]
#[ignore = "requires WORLDCREATION_MODEL_API_KEY and WORLDCREATION_ANTHROPIC_BASE_URL; exits 3 when the gate is closed"]
async fn real_endpoint_returns_a_non_empty_completion() {
    let Some(base_url) = env_var(BASE_URL_ENV_VAR) else {
        eprintln!(
            "SKIPPED: {BASE_URL_ENV_VAR} is not set, so the real Anthropic Messages endpoint cannot be called"
        );
        std::process::exit(3);
    };
    if env_var(model_client::anthropic::API_KEY_ENV_VAR).is_none() {
        eprintln!(
            "SKIPPED: {} is not set, so the real Anthropic Messages endpoint cannot be called",
            model_client::anthropic::API_KEY_ENV_VAR
        );
        std::process::exit(3);
    }
    let model =
        env_var("WORLDCREATION_ANTHROPIC_MODEL").unwrap_or_else(|| DEFAULT_MODEL.to_string());

    let port = AnthropicMessagesPort::new(base_url, model.clone());
    eprintln!(
        "calling {} with model {model} (key present: {})",
        port.base_url(),
        port.has_api_key()
    );

    let request = ModelRequest {
        request_id: String::from("req-real-anthropic-1"),
        model: model.clone(),
        messages: vec![
            ChatMessage {
                role: ChatRole::System,
                content: String::from("You answer with one short JSON object and nothing else."),
            },
            ChatMessage {
                role: ChatRole::User,
                content: String::from(r#"Reply with {"ok":true} and no other text."#),
            },
        ],
        sampling: Sampling {
            temperature_milli: 0,
            top_p_milli: 1_000,
            max_tokens: 64,
            seed: None,
        },
        json_schema: None,
        timeout_ms: 30_000,
        priority: 0,
        metadata: Default::default(),
    };

    let started = Instant::now();
    let outcome = port.complete(request, CancelToken::new()).await;
    let wall_ms = started.elapsed().as_millis();

    match outcome {
        Ok(response) => {
            eprintln!(
                "OK: wall={wall_ms} ms, total={} ms, usage={} in/{} out, finish={:?}, model_id={}, config_id={}",
                response.latency.total_ms,
                response.usage.prompt_tokens,
                response.usage.completion_tokens,
                response.finish,
                response.model_id,
                response.config_id,
            );
            eprintln!("reply: {}", response.text);
            assert!(
                !response.text.trim().is_empty(),
                "a successful call must carry text; an empty one is EmptyCompletion, not Ok"
            );
            assert!(
                response.usage.completion_tokens > 0,
                "a successful call must report billed output tokens"
            );
            // 被测端点完全省略 `stop_reason`，映射为 `FinishReason::Unknown`：
            // 供应商没有说明原因，但调用并未失败。
            assert!(
                matches!(response.finish, FinishReason::Stop | FinishReason::Unknown),
                "unexpected finish reason {:?}",
                response.finish
            );
        }
        Err(error) => {
            eprintln!("FAILED after {wall_ms} ms: {error:?}");
            eprintln!("display: {error}");
            panic!("the real endpoint call failed: {error}");
        }
    }
}
