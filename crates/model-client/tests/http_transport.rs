//! Socket-level tests for [`LlamaServerPort`].
//!
//! Every test here speaks real HTTP/1.1 over `127.0.0.1` to a
//! [`std::net::TcpListener`] that serves one canned reply. That is enough to
//! prove the transport — method, path, headers, body, status handling, deadline
//! and cancellation — without a model, a sidecar, or any network access.
//!
//! Run with `cargo test -p model-client --test http_transport`.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use model_client::error::ConfigError;
use model_client::llama::{DEFAULT_REQUEST_TIMEOUT_MS, LlamaServerPort};
use model_client::{
    CancelToken, ChatMessage, ChatRole, FinishReason, JsonSchemaSpec, ModelError, ModelPort,
    ModelRequest, Sampling,
};
use serde_json::{Value, json};

/// One request as the fake server read it.
#[derive(Debug, Clone)]
struct Captured {
    /// `POST /v1/chat/completions HTTP/1.1`
    request_line: String,
    /// Header lines, lowercased, one per line.
    headers: String,
    /// The body, as bytes read from the socket decoded as UTF-8.
    body: String,
}

impl Captured {
    fn body_json(&self) -> Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|err| panic!("the request body must be JSON ({err}): {}", self.body))
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}:")))
            .map(str::trim)
    }
}

/// A single-connection-at-a-time HTTP/1.1 server on a random loopback port.
struct Canned {
    addr: SocketAddr,
    captured: mpsc::Receiver<Captured>,
    handle: thread::JoinHandle<()>,
}

impl Canned {
    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The next request the server read. Panics if the port sent none.
    fn next_request(&self) -> Captured {
        self.captured
            .recv_timeout(Duration::from_secs(10))
            .expect("the port was expected to send a request")
    }

    fn finish(self) {
        self.handle
            .join()
            .expect("the fake server thread must not panic");
    }
}

/// Serve `requests` connections on a fresh loopback port.
///
/// `respond` returns the raw bytes to write, or `None` to drop the connection
/// without answering (the "accepted, then silent" shape a hung model has).
fn spawn_canned<F>(requests: usize, respond: F) -> Canned
where
    F: Fn(usize) -> Option<String> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let addr = listener.local_addr().expect("read the bound address");
    let (sender, captured) = mpsc::channel();
    let handle = thread::spawn(move || {
        for index in 0..requests {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let Some(request) = read_request(&mut stream) else {
                return;
            };
            // Send before answering so the test can assert even when the reply
            // is the thing that fails.
            let _ = sender.send(request);
            let Some(response) = respond(index) else {
                let _ = stream.shutdown(Shutdown::Both);
                return;
            };
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(Shutdown::Write);
        }
    });
    Canned {
        addr,
        captured,
        handle,
    }
}

/// A complete HTTP/1.1 reply with an accurate `Content-Length`.
fn http_response(status_line: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status_line}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         \r\n\
         {body}",
        body.len()
    )
}

/// Read one request off `stream`: request line, headers, and body.
fn read_request(stream: &mut TcpStream) -> Option<Captured> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 1_024];
    let header_end = loop {
        if let Some(position) = find_header_end(&buffer) {
            break position;
        }
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    };

    let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or_default().to_string();
    let mut headers = String::new();
    let mut content_length = 0_usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().unwrap_or(0);
        }
        headers.push_str(&line.to_ascii_lowercase());
        headers.push('\n');
    }

    let body_start = header_end + 4;
    while buffer.len() < body_start + content_length {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }

    Some(Captured {
        request_line,
        headers,
        body: String::from_utf8_lossy(&buffer[body_start..]).into_owned(),
    })
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

/// A request shaped like the ones the world actually makes.
fn request_with_schema() -> ModelRequest {
    ModelRequest {
        request_id: String::from("req-http-1"),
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
            schema: json!({
                "type": "object",
                "properties": { "action": { "type": "string", "enum": ["idle", "forage", "rest"] } },
                "required": ["action"]
            }),
            strict: true,
        }),
        timeout_ms: 5_000,
        priority: 0,
        metadata: Default::default(),
    }
}

/// The one canned completion body these tests serve.
const COMPLETION_REPLY: &str = r#"{
    "id": "chatcmpl-1",
    "model": "llama-3.2-1b-instruct",
    "choices": [{
        "index": 0,
        "message": { "role": "assistant", "content": "{\"action\":\"forage\"}" },
        "finish_reason": "stop"
    }],
    "usage": { "prompt_tokens": 45, "completion_tokens": 16 }
}"#;

#[tokio::test]
async fn completion_round_trip_posts_chat_completions_and_parses_the_reply() {
    let server = spawn_canned(1, |_| Some(http_response("200 OK", COMPLETION_REPLY)));
    let port = LlamaServerPort::new(server.base_url(), "fallback-model");

    let response = port
        .complete(request_with_schema(), CancelToken::new())
        .await
        .expect("the canned reply must be accepted");
    let request = server.next_request();
    server.finish();

    // The request half: right method, right path, JSON body, schema attached.
    assert_eq!(request.request_line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(
        request.header("content-type"),
        Some("application/json"),
        "headers were:\n{}",
        request.headers
    );
    let body = request.body_json();
    assert_eq!(body["model"], json!("llama-3.2-1b-instruct"));
    assert_eq!(body["response_format"]["type"], json!("json_schema"));
    assert_eq!(
        body["response_format"]["json_schema"]["name"],
        json!("being_action")
    );
    assert_eq!(
        body["response_format"]["json_schema"]["strict"],
        json!(true)
    );
    assert_eq!(body["messages"][0]["role"], json!("user"));
    // Bookkeeping that is ours, not the model's.
    assert!(body.get("request_id").is_none(), "{body}");

    // The reply half: every caller-facing field is filled.
    assert_eq!(response.text, r#"{"action":"forage"}"#);
    assert_eq!(response.request_id, "req-http-1");
    assert_eq!(response.model_id, "llama-3.2-1b-instruct");
    assert_eq!(
        response.config_id,
        format!("llama-3.2-1b-instruct@{}", port.base_url())
    );
    assert_eq!(response.usage.prompt_tokens, 45);
    assert_eq!(response.usage.completion_tokens, 16);
    assert_eq!(response.finish, FinishReason::Stop);
    // Non-streaming: there is no separate first-token moment.
    assert_eq!(response.latency.ttft_ms, response.latency.total_ms);
    assert_eq!(response.latency.enqueue_ms, 0);
    assert!(
        response.latency.total_ms < 5_000,
        "latency was {} ms",
        response.latency.total_ms
    );
}

#[tokio::test]
async fn an_empty_request_model_falls_back_to_the_default_model() {
    let server = spawn_canned(1, |_| Some(http_response("200 OK", COMPLETION_REPLY)));
    let port = LlamaServerPort::new(server.base_url(), "fallback-model");
    let mut request = request_with_schema();
    request.model = String::new();

    let response = port
        .complete(request, CancelToken::new())
        .await
        .expect("the canned reply must be accepted");
    let sent = server.next_request().body_json();
    server.finish();

    assert_eq!(sent["model"], json!("fallback-model"));
    assert_eq!(
        response.config_id,
        format!("fallback-model@{}", port.base_url())
    );
}

#[tokio::test]
async fn a_500_becomes_http_with_the_status_and_the_body_quoted() {
    let server = spawn_canned(1, |_| {
        Some(http_response(
            "500 Internal Server Error",
            r#"{ "error": { "message": "failed to load model" } }"#,
        ))
    });
    let port = LlamaServerPort::new(server.base_url(), "m");

    let error = port
        .complete(request_with_schema(), CancelToken::new())
        .await
        .expect_err("a 500 must not be accepted");
    let request = server.next_request();
    server.finish();

    assert_eq!(request.request_line, "POST /v1/chat/completions HTTP/1.1");
    match &error {
        ModelError::Http { status, detail } => {
            assert_eq!(*status, 500);
            assert!(
                detail.contains("failed to load model"),
                "detail must quote the body: {detail}"
            );
        }
        other => panic!("expected ModelError::Http, got {other:?}"),
    }
    // A 5xx is worth retrying later; the caller decides, not us.
    assert!(error.is_retryable());
    assert_eq!(error.code(), "MODEL_HTTP");
}

#[tokio::test]
async fn health_reports_ready_on_200_ok() {
    let server = spawn_canned(1, |_| {
        Some(http_response("200 OK", r#"{ "status": "ok" }"#))
    });
    let port = LlamaServerPort::new(server.base_url(), "m");

    let health = port.health().await;
    let request = server.next_request();
    server.finish();

    assert_eq!(request.request_line, "GET /health HTTP/1.1");
    assert!(health.ready, "detail was {}", health.detail);
    assert_eq!(health.detail, "status=ok");
}

/// The dead-port path: the listener accepts and closes at once. `health` must
/// come back `ready:false` with a reason, quickly, and without panicking.
#[tokio::test]
async fn health_reports_down_quickly_when_the_port_closes_immediately() {
    let server = spawn_canned(1, |_| None);
    let port = LlamaServerPort::new(server.base_url(), "m");

    let started = Instant::now();
    let health = port.health().await;
    let elapsed = started.elapsed();
    server.finish();

    assert!(!health.ready, "health was {health:?}");
    assert!(
        !health.detail.trim().is_empty(),
        "a down health must say why it is down"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "a dead port must not hang the UI: took {elapsed:?}"
    );
}

/// Cancellation must beat the deadline: a cancelled call is not a sick model.
#[tokio::test]
async fn cancel_wins_over_the_deadline() {
    // Accept, read the request, then stay silent for longer than the deadline.
    let server = spawn_canned(1, |_| {
        thread::sleep(Duration::from_secs(3));
        Some(http_response("200 OK", COMPLETION_REPLY))
    });
    let port = LlamaServerPort::new(server.base_url(), "m");
    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    let firer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        trigger.fire();
    });

    let mut request = request_with_schema();
    request.timeout_ms = 1_500;
    let started = Instant::now();
    let error = port
        .complete(request, cancel)
        .await
        .expect_err("a cancelled call must not succeed");
    let elapsed = started.elapsed();
    firer.join().expect("the cancel thread must not panic");

    assert_eq!(error, ModelError::Cancelled);
    assert_eq!(error.code(), "MODEL_CANCELLED");
    assert!(
        !error.is_retryable(),
        "a cancelled call is not retryable without the caller deciding so"
    );
    assert!(
        elapsed < Duration::from_millis(1_000),
        "cancel must be seen well before the 1500 ms deadline, took {elapsed:?}"
    );
    // The server thread is still asleep on purpose; let it finish detached.
    drop(server);
}

#[tokio::test]
async fn the_deadline_is_reported_as_timeout_with_the_limit_used() {
    let server = spawn_canned(1, |_| {
        thread::sleep(Duration::from_millis(1_500));
        Some(http_response("200 OK", COMPLETION_REPLY))
    });
    let port = LlamaServerPort::new(server.base_url(), "m");
    let mut request = request_with_schema();
    request.timeout_ms = 120;

    let error = port
        .complete(request, CancelToken::new())
        .await
        .expect_err("a late reply must be abandoned");
    drop(server);

    assert_eq!(error, ModelError::Timeout { limit_ms: 120 });
    assert!(error.is_retryable());
    assert_eq!(error.code(), "MODEL_TIMEOUT");
}

#[tokio::test]
async fn with_timeout_caps_a_generous_request_deadline() {
    let server = spawn_canned(1, |_| {
        thread::sleep(Duration::from_millis(1_500));
        Some(http_response("200 OK", COMPLETION_REPLY))
    });
    let port = LlamaServerPort::new(server.base_url(), "m").with_timeout(80);
    let mut request = request_with_schema();
    request.timeout_ms = 30_000;

    let error = port
        .complete(request, CancelToken::new())
        .await
        .expect_err("the cap must win over the request deadline");
    drop(server);

    assert_eq!(error, ModelError::Timeout { limit_ms: 80 });
}

/// A zero deadline means "use the default", never "give up immediately".
#[tokio::test]
async fn a_zero_request_deadline_uses_the_default() {
    let server = spawn_canned(1, |_| Some(http_response("200 OK", COMPLETION_REPLY)));
    let port = LlamaServerPort::new(server.base_url(), "m");
    let mut request = request_with_schema();
    request.timeout_ms = 0;

    let response = port
        .complete(request, CancelToken::new())
        .await
        .expect("a zero deadline must not mean zero time");
    server.finish();

    assert_eq!(response.text, r#"{"action":"forage"}"#);
    const { assert!(DEFAULT_REQUEST_TIMEOUT_MS >= 1_000) };
}

#[test]
fn try_new_rejects_an_unusable_base_url() {
    let error = LlamaServerPort::try_new("not a url", "m").expect_err("this URL must be rejected");
    match error {
        ConfigError::BadUrl { url, reason } => {
            assert_eq!(url, "not a url");
            assert!(!reason.is_empty(), "a rejection must say why");
        }
    }

    let error = LlamaServerPort::try_new("", "m").expect_err("an empty URL must be rejected");
    assert!(matches!(error, ConfigError::BadUrl { .. }), "{error:?}");

    let error = LlamaServerPort::try_new("ftp://127.0.0.1:1", "m")
        .expect_err("a non-HTTP scheme must be rejected");
    assert!(matches!(error, ConfigError::BadUrl { .. }), "{error:?}");
}

/// `new` is infallible by contract, so a bad URL must degrade, not panic.
#[tokio::test]
async fn new_never_panics_on_a_bad_url_and_health_stays_down() {
    let port = LlamaServerPort::new("", "m");

    let health = port.health().await;

    assert!(!health.ready);
    assert!(!health.detail.trim().is_empty());
}

#[test]
fn trailing_slashes_are_trimmed_so_paths_never_double_up() {
    let port = LlamaServerPort::new("http://127.0.0.1:1/", "m");

    assert_eq!(port.base_url(), "http://127.0.0.1:1");
}
