//! The real-endpoint test: one live `POST /v1/messages`.
//!
//! Gated by the environment, never by a credential in the repository. Both
//! variables must be set:
//!
//! * `WORLDCREATION_MODEL_API_KEY` — the key (read by the port itself, so this
//!   test never touches or prints it).
//! * `WORLDCREATION_ANTHROPIC_BASE_URL` — the endpoint, for example
//!   `https://api.example.com`.
//!
//! `WORLDCREATION_ANTHROPIC_MODEL` is optional and defaults to the model measured
//! for JOB-0005.
//!
//! When the gate is closed the test prints `SKIPPED: …` and exits **3**. It does
//! not exit 0 and it does not pass silently: a "real endpoint test" that quietly
//! reports success without having talked to anything is worse than no test, so the
//! skip is a failure the caller can see. For the same reason the test is
//! `#[ignore]`d: `cargo test --all-targets` must stay green in an environment with
//! no credentials, while this test is run deliberately with
//!
//! ```text
//! cargo test -p model-client --test anthropic_real -- --ignored --nocapture
//! ```
//!
//! and then reports either a measured round trip or exit 3.

use std::time::Instant;

use model_client::anthropic::AnthropicMessagesPort;
use model_client::{
    CancelToken, ChatMessage, ChatRole, FinishReason, ModelPort, ModelRequest, Sampling,
};

/// The model the JOB-0005 probe measured on the hosted endpoint.
const DEFAULT_MODEL: &str = "deepseek-v4.1-flash-1017";

/// The variable naming the endpoint. The key's variable name comes from the port.
const BASE_URL_ENV_VAR: &str = "WORLDCREATION_ANTHROPIC_BASE_URL";

/// Read a non-empty environment variable.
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
            // The measured endpoint omits `stop_reason` entirely, which maps to
            // `FinishReason::Unknown`: the provider did not say, it did not fail.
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
