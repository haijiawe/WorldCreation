//! Optional end-to-end test against a real `llama-server` and a real model.
//!
//! It is gated on two environment variables, because the rest of this crate's
//! tests must stay hermetic:
//!
//! * `WORLDCREATION_LLAMA_SERVER` — path to `llama-server.exe`.
//! * `WORLDCREATION_MODEL_GGUF` — path to the `.gguf` weights.
//!
//! Both being set means "a real server is expected to be available". This test
//! never spawns it — supervising a child process belongs to the sidecar crate,
//! not to the client. It connects to `WORLDCREATION_LLAMA_BASE_URL` instead
//! (which the sidecar prints), and if that is missing it skips with an explicit
//! message rather than passing quietly.
//!
//! Run it with:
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

/// The `.gguf` model name is not derivable from the path reliably, so the
/// request sends the server's default model by leaving `model` empty.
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

/// A trimmed, non-empty environment variable.
fn env(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?;
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// The variables this test needs, all three of them.
const REQUIRED_ENV: [&str; 3] = [
    "WORLDCREATION_LLAMA_SERVER",
    "WORLDCREATION_MODEL_GGUF",
    "WORLDCREATION_LLAMA_BASE_URL",
];

/// Talks to a real `llama-server` the caller started.
///
/// `#[ignore]` rather than an early `return`: a normal `cargo test` run does not
/// count it at all, and running it explicitly without the three variables exits
/// `3` instead of reporting a pass. Contract §4.8 forbids the older shape
/// (`eprintln!("SKIPPED")` + `return`), because it turns "nothing was verified"
/// into a green tick — this test used to do exactly that.
#[tokio::test]
#[ignore = "requires a real llama-server and model: set WORLDCREATION_LLAMA_SERVER, WORLDCREATION_MODEL_GGUF and WORLDCREATION_LLAMA_BASE_URL, then run with --ignored"]
async fn real_model_answers_a_schema_constrained_question() {
    // Running an `#[ignore]`d test without its inputs is a mistake, not a no-op.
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

    // 1. Liveness, which the sidecar polls before the first real request.
    let health = port.health().await;
    assert!(
        health.ready,
        "the real server at {base_url} is not ready: {}",
        health.detail
    );

    // 2. One schema-constrained completion, the way the world asks.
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

    // The grammar should have made this JSON; assert it really is.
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

    // Usage proves the reply really came from a model, not from a canned body.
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
