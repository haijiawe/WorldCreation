//! Tests for [`MockModelPort`].
//!
//! The mock is the fixture every other crate's tests will use, so its two
//! non-obvious behaviours are pinned here: an exhausted script is a stated
//! `Unavailable` (never a panic), and a pending step reacts to cancellation
//! instead of the deadline.
//!
//! Run with `cargo test -p model-client --test mock_port`.

use std::thread;
use std::time::{Duration, Instant};

use model_client::mock::{MOCK_CONFIG_ID, MOCK_MODEL_ID, MockModelPort, MockStep};
use model_client::{
    CancelToken, ChatMessage, ChatRole, FinishReason, JsonSchemaSpec, Latency, ModelError,
    ModelPort, ModelRequest, ModelResponse, Sampling, Usage,
};
use serde_json::json;

fn request(request_id: &str) -> ModelRequest {
    ModelRequest {
        request_id: String::from(request_id),
        model: String::from("llama-3.2-1b-instruct"),
        messages: vec![ChatMessage {
            role: ChatRole::User,
            content: String::from("pick an action"),
        }],
        sampling: Sampling {
            temperature_milli: 0,
            top_p_milli: 1_000,
            max_tokens: 32,
            seed: Some(7),
        },
        json_schema: Some(JsonSchemaSpec {
            name: String::from("being_action"),
            schema: json!({ "type": "object" }),
            strict: true,
        }),
        timeout_ms: 5_000,
        priority: 0,
        metadata: Default::default(),
    }
}

#[tokio::test]
async fn from_texts_answers_in_order_and_records_every_call() {
    let port = MockModelPort::from_texts(["first", "second"]);

    let first = port
        .complete(request("req-1"), CancelToken::new())
        .await
        .expect("the first scripted reply must be handed out");
    let second = port
        .complete(request("req-2"), CancelToken::new())
        .await
        .expect("the second scripted reply must be handed out");

    assert_eq!(first.text, "first");
    assert_eq!(second.text, "second");
    assert_eq!(first.finish, FinishReason::Stop);
    assert_eq!(first.model_id, MOCK_MODEL_ID);
    assert_eq!(first.config_id, MOCK_CONFIG_ID);
    assert_eq!(first.usage, Usage::default());
    assert_eq!(first.latency, Latency::default());
    assert_eq!(port.remaining(), 0);

    let calls = port.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].request_id, "req-1");
    assert_eq!(calls[1].request_id, "req-2");
    // The request is recorded whole, so a test can assert on the schema too.
    assert_eq!(
        calls[0].json_schema.as_ref().map(|spec| spec.name.as_str()),
        Some("being_action")
    );
}

#[tokio::test]
async fn an_exhausted_script_is_unavailable_with_a_reason() {
    let port = MockModelPort::from_texts(["only"]);

    port.complete(request("req-1"), CancelToken::new())
        .await
        .expect("the scripted reply must be handed out");
    let error = port
        .complete(request("req-2"), CancelToken::new())
        .await
        .expect_err("an exhausted script must fail, not panic");

    match &error {
        ModelError::Unavailable { detail } => {
            assert!(detail.contains("exhausted"), "detail was: {detail}");
            assert!(
                detail.contains("req-2"),
                "detail must name the unanswered request: {detail}"
            );
        }
        other => panic!("expected ModelError::Unavailable, got {other:?}"),
    }
    // The failed request is still on the record: it really was asked.
    assert_eq!(port.calls().len(), 2);
    assert!(error.is_retryable());
}

#[tokio::test]
async fn a_scripted_failure_is_returned_verbatim() {
    let scripted = ModelError::Http {
        status: 429,
        detail: String::from("slow down"),
    };
    let port = MockModelPort::new(vec![Err(scripted.clone())]);

    let error = port
        .complete(request("req-1"), CancelToken::new())
        .await
        .expect_err("the scripted failure must be returned");

    assert_eq!(error, scripted);
    assert!(error.is_retryable());
}

#[tokio::test]
async fn a_scripted_reply_keeps_its_own_request_id() {
    let reply = ModelResponse {
        request_id: String::from("deliberately-wrong"),
        text: String::from("hi"),
        usage: Usage {
            prompt_tokens: 1,
            completion_tokens: 2,
        },
        finish: FinishReason::Length,
        model_id: String::from("some-model"),
        config_id: String::from("some-model@somewhere"),
        latency: Latency {
            enqueue_ms: 3,
            ttft_ms: 4,
            total_ms: 5,
        },
    };
    let port = MockModelPort::new(vec![Ok(reply.clone())]);

    let response = port
        .complete(request("req-1"), CancelToken::new())
        .await
        .expect("the scripted reply must be handed out");

    assert_eq!(response, reply, "a scripted reply must not be rewritten");
}

#[tokio::test]
async fn an_empty_request_id_is_filled_from_the_request() {
    let port = MockModelPort::new(vec![Ok(ModelResponse {
        request_id: String::new(),
        text: String::from("hi"),
        usage: Usage::default(),
        finish: FinishReason::Stop,
        model_id: String::from(MOCK_MODEL_ID),
        config_id: String::from(MOCK_CONFIG_ID),
        latency: Latency::default(),
    })]);

    let response = port
        .complete(request("req-42"), CancelToken::new())
        .await
        .expect("the scripted reply must be handed out");

    assert_eq!(response.request_id, "req-42");
}

/// The required cancel fixture: a model that never answers returns `Cancelled`
/// when the token fires — not a timeout, not a hang.
#[tokio::test]
async fn with_pending_returns_cancelled_when_the_token_fires() {
    let port = MockModelPort::with_pending();
    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    let firer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        trigger.fire();
    });

    let started = Instant::now();
    let error = port
        .complete(request("req-1"), cancel)
        .await
        .expect_err("a pending call must not succeed");
    let elapsed = started.elapsed();
    firer.join().expect("the cancel thread must not panic");

    assert_eq!(error, ModelError::Cancelled);
    assert_eq!(error.code(), "MODEL_CANCELLED");
    assert!(
        elapsed < Duration::from_secs(2),
        "cancellation must be noticed promptly, took {elapsed:?}"
    );
    assert_eq!(port.calls().len(), 1);
}

/// A stuck model is stuck, not slow: the request deadline must not turn a
/// pending call into a `Timeout`.
#[tokio::test]
async fn pending_ignores_the_request_deadline() {
    let port = MockModelPort::with_pending();
    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    let firer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(150));
        trigger.fire();
    });

    let mut expired = request("req-1");
    expired.timeout_ms = 10;
    let error = port
        .complete(expired, cancel)
        .await
        .expect_err("a pending call must not succeed");
    firer.join().expect("the cancel thread must not panic");

    assert_eq!(
        error,
        ModelError::Cancelled,
        "a 10 ms request deadline must not pre-empt the cancel token"
    );
}

/// `with_pending` applies to every call, not just the first.
#[tokio::test]
async fn with_pending_parks_every_call() {
    let port = MockModelPort::with_pending();

    for attempt in 0..3 {
        let cancel = CancelToken::new();
        let trigger = cancel.clone();
        let firer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            trigger.fire();
        });
        let error = port
            .complete(request(&format!("req-{attempt}")), cancel)
            .await
            .expect_err("every pending call must be cancelled");
        firer.join().expect("the cancel thread must not panic");
        assert_eq!(error, ModelError::Cancelled);
    }

    assert_eq!(port.calls().len(), 3);
}

/// A single `MockStep::Pending` sits in the script like any other step and is
/// consumed once, so "answer, then hang, then answer" is expressible.
#[tokio::test]
async fn a_pending_step_in_a_script_is_consumed_once() {
    let port = MockModelPort::with_steps([
        MockStep::Reply(Ok(ModelResponse {
            request_id: String::new(),
            text: String::from("before"),
            usage: Usage::default(),
            finish: FinishReason::Stop,
            model_id: String::from(MOCK_MODEL_ID),
            config_id: String::from(MOCK_CONFIG_ID),
            latency: Latency::default(),
        })),
        MockStep::Pending,
        MockStep::Reply(Ok(ModelResponse {
            request_id: String::new(),
            text: String::from("after"),
            usage: Usage::default(),
            finish: FinishReason::Stop,
            model_id: String::from(MOCK_MODEL_ID),
            config_id: String::from(MOCK_CONFIG_ID),
            latency: Latency::default(),
        })),
    ]);

    let before = port
        .complete(request("req-1"), CancelToken::new())
        .await
        .expect("the first reply must be handed out");
    assert_eq!(before.text, "before");

    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    let firer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        trigger.fire();
    });
    let stuck = port
        .complete(request("req-2"), cancel)
        .await
        .expect_err("the pending step must be cancelled");
    firer.join().expect("the cancel thread must not panic");
    assert_eq!(stuck, ModelError::Cancelled);

    let after = port
        .complete(request("req-3"), CancelToken::new())
        .await
        .expect("the script must continue after the pending step");
    assert_eq!(after.text, "after");
    assert_eq!(port.remaining(), 0);
}

/// The mock is always up: app-api tests must not see a degraded model just
/// because they are scripted.
#[tokio::test]
async fn health_is_ready_and_names_the_mock() {
    let port = MockModelPort::from_texts(std::iter::empty::<String>());

    let health = port.health().await;

    assert!(health.ready, "detail was {}", health.detail);
    assert_eq!(health.model_id.as_deref(), Some(MOCK_MODEL_ID));
    assert!(!health.detail.trim().is_empty());
}
