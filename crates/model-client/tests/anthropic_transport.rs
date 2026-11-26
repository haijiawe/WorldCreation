//! Socket-level tests for [`AnthropicMessagesPort`].
//!
//! Every test speaks real HTTP/1.1 over `127.0.0.1` to a [`std::net::TcpListener`]
//! that serves one canned reply, so method, path, headers, body, status handling,
//! the empty-completion verdict and cancellation are proved without a network or a
//! real credential. The key used here is generated per run and is not a secret.
//!
//! Run with `cargo test -p model-client --test anthropic_transport`.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use model_client::anthropic::{ANTHROPIC_VERSION, AnthropicMessagesPort, CONFIG_ID_PREFIX};
use model_client::{
    CancelToken, ChatMessage, ChatRole, FinishReason, ModelError, ModelPort, ModelRequest, Sampling,
};
use serde_json::{Value, json};

/// One request as the fake server read it.
#[derive(Debug, Clone)]
struct Captured {
    /// `POST /v1/messages HTTP/1.1`
    request_line: String,
    /// Header lines, lowercased, one per line.
    headers: String,
    /// The raw body read off the socket.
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

/// Install a synthetic key once per process and return it.
///
/// The value is derived from the process id and is not a credential; it exists
/// only so the header and redaction assertions have something recognisable to
/// look for. [`OnceLock`] performs the single `set_var` with a happens-before
/// edge, so no test can read the environment while it is being written; the port
/// only reads the key in `new`, which every test calls after this.
fn install_api_key() -> String {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| {
        let key = format!("sk-anthropic-test-{}", std::process::id());
        // SAFETY: this runs once, inside OnceLock's initialiser, before any test
        // thread has read the variable; nothing writes it again afterwards.
        // Integration tests are their own crate, so the library's
        // `#![forbid(unsafe_code)]` does not apply here.
        unsafe { std::env::set_var(model_client::anthropic::API_KEY_ENV_VAR, &key) };
        key
    })
    .clone()
}

/// A request shaped like the ones the world actually makes.
fn sample_request() -> ModelRequest {
    ModelRequest {
        request_id: String::from("req-transport-1"),
        model: String::from("deepseek-v4.1-flash-1017"),
        messages: vec![
            ChatMessage {
                role: ChatRole::System,
                content: String::from("You are a being."),
            },
            ChatMessage {
                role: ChatRole::User,
                content: String::from("pick an action"),
            },
        ],
        sampling: Sampling {
            temperature_milli: 0,
            top_p_milli: 1_000,
            max_tokens: 32,
            seed: Some(3),
        },
        json_schema: None,
        timeout_ms: 5_000,
        priority: 0,
        metadata: Default::default(),
    }
}

/// One healthy reply, in the shape the endpoint actually sends.
const HEALTHY_REPLY: &str = r#"{
    "model": "deepseek-v4.1-flash-1017",
    "content": [{ "type": "text", "text": "{\"action\":\"forage\"}" }],
    "stop_reason": "end_turn",
    "usage": { "input_tokens": 20, "output_tokens": 6, "billing_usage": { "openai_usage": {} } }
}"#;

// ---------------------------------------------------------------------------
// The wire
// ---------------------------------------------------------------------------

#[tokio::test]
async fn posts_messages_with_the_contract_headers_and_a_thinking_disabled_body() {
    let key = install_api_key();
    let server = spawn_canned(1, |_| Some(http_response("200 OK", HEALTHY_REPLY)));
    let port = AnthropicMessagesPort::new(server.base_url(), "deepseek-v4.1-flash-1017");

    let response = port
        .complete(sample_request(), CancelToken::new())
        .await
        .expect("a healthy reply must succeed");

    let captured = server.next_request();
    assert_eq!(
        captured.request_line, "POST /v1/messages HTTP/1.1",
        "exactly one endpoint, exactly one method"
    );
    assert_eq!(
        captured.header("x-api-key"),
        Some(key.as_str()),
        "the key travels in x-api-key"
    );
    assert_eq!(
        captured.header("anthropic-version"),
        Some(ANTHROPIC_VERSION),
        "the protocol version header is mandatory"
    );
    assert!(
        captured
            .header("content-type")
            .is_some_and(|value| value.starts_with("application/json")),
        "the body is JSON"
    );

    // The switch survives the socket: the pure-body test pins `build_body`, this
    // one pins that what is actually sent is that body.
    let body = captured.body_json();
    assert_eq!(
        body["thinking"],
        json!({ "type": "disabled" }),
        "thinking must be disabled on the wire: {body}"
    );
    assert_eq!(
        body["messages"][0]["content"][0]["text"],
        json!("pick an action")
    );
    assert_eq!(body["system"], json!("You are a being."));

    assert_eq!(response.text, r#"{"action":"forage"}"#);
    assert_eq!(response.finish, FinishReason::Stop);
    server.finish();
}

#[tokio::test]
async fn success_reply_fills_request_id_config_id_and_latency() {
    install_api_key();
    let server = spawn_canned(1, |_| Some(http_response("200 OK", HEALTHY_REPLY)));
    let base_url = server.base_url();
    let port = AnthropicMessagesPort::new(base_url.clone(), "deepseek-v4.1-flash-1017");

    let response = port
        .complete(sample_request(), CancelToken::new())
        .await
        .expect("a healthy reply must succeed");

    assert_eq!(
        response.request_id, "req-transport-1",
        "the request id is ours, echoed back for logs"
    );
    assert_eq!(
        response.config_id,
        format!("{CONFIG_ID_PREFIX}{base_url}"),
        "contract §4.8 fixes config_id to the provider plus base URL"
    );
    assert_eq!(response.model_id, "deepseek-v4.1-flash-1017");
    assert_eq!(response.latency.enqueue_ms, 0);
    assert_eq!(
        response.latency.ttft_ms, response.latency.total_ms,
        "non-streaming: there is no earlier first-token moment"
    );
    server.finish();
}

#[tokio::test]
async fn forbidden_becomes_http_with_the_provider_message() {
    install_api_key();
    let body = r#"{"error":{"code":"","message":"This token has no access to model ghost-model","type":"new_api_error"}}"#;
    let server = spawn_canned(1, move |_| Some(http_response("403 Forbidden", body)));
    let port = AnthropicMessagesPort::new(server.base_url(), "ghost-model");

    let error = port
        .complete(sample_request(), CancelToken::new())
        .await
        .expect_err("403 must fail");

    match error {
        ModelError::Http { status, detail } => {
            assert_eq!(status, 403, "an unknown model answers 403, not 404");
            assert!(
                detail.contains("no access to model ghost-model"),
                "the provider's own message is preserved: {detail}"
            );
        }
        other => panic!("403 must be ModelError::Http, got {other:?}"),
    }
    server.finish();
}

#[tokio::test]
async fn a_200_with_empty_text_over_the_socket_is_an_empty_completion() {
    install_api_key();
    let body = r#"{
        "content": [{ "type": "text", "text": "" }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 20, "output_tokens": 0 }
    }"#;
    let server = spawn_canned(1, move |_| Some(http_response("200 OK", body)));
    let port = AnthropicMessagesPort::new(server.base_url(), "deepseek-v4.1-flash-1017");

    let error = port
        .complete(sample_request(), CancelToken::new())
        .await
        .expect_err("a 200 with no text is a failure, not an answer");

    match error {
        ModelError::EmptyCompletion {
            model_id,
            finish_reason,
        } => {
            // The reply named no model, so the requested one must be substituted.
            assert_eq!(model_id, "deepseek-v4.1-flash-1017");
            assert_eq!(finish_reason.as_deref(), Some("end_turn"));
        }
        other => panic!("an empty completion must be EmptyCompletion, got {other:?}"),
    }
    server.finish();
}

#[tokio::test]
async fn a_malformed_200_body_is_a_bad_response_not_a_panic() {
    install_api_key();
    let server = spawn_canned(1, |_| Some(http_response("200 OK", "not json at all")));
    let port = AnthropicMessagesPort::new(server.base_url(), "m");

    let error = port
        .complete(sample_request(), CancelToken::new())
        .await
        .expect_err("a non-JSON body cannot be a completion");

    assert!(
        matches!(error, ModelError::BadResponse { .. }),
        "got {error:?}"
    );
    server.finish();
}

// ---------------------------------------------------------------------------
// Configuration and secrets
// ---------------------------------------------------------------------------

#[test]
fn debug_output_never_contains_the_key() {
    let key = install_api_key();
    let port = AnthropicMessagesPort::new("http://127.0.0.1:9", "m");

    assert!(port.has_api_key(), "the key was installed");
    let dump = format!("{port:?}");
    assert!(
        !dump.contains(&key),
        "the key must never appear in Debug output: {dump}"
    );
    assert!(
        dump.contains("<redacted>"),
        "the redaction is visible, so a reader knows a key exists: {dump}"
    );
}

#[test]
fn base_url_is_stripped_of_credentials_and_query() {
    install_api_key();
    let port = AnthropicMessagesPort::new(
        "  https://user:pass@example.test:8443/base/?token=s3cret#frag  ",
        "m",
    );

    assert_eq!(
        port.base_url(),
        "https://example.test:8443/base",
        "userinfo, query, fragment and the trailing slash are removed"
    );
    let dump = format!("{port:?}");
    assert!(
        !dump.contains("s3cret"),
        "no query secret is remembered: {dump}"
    );
    assert!(!dump.contains("pass@"), "no password is remembered: {dump}");
}

#[tokio::test]
async fn an_unusable_base_url_is_unavailable_not_a_panic() {
    install_api_key();
    let port = AnthropicMessagesPort::new("ftp://example.test", "m");

    let error = port
        .complete(sample_request(), CancelToken::new())
        .await
        .expect_err("ftp is not a transport this port speaks");
    match error {
        ModelError::Unavailable { detail } => assert!(
            detail.contains("unsupported scheme"),
            "the reason is quoted: {detail}"
        ),
        other => panic!("a bad scheme must be Unavailable, got {other:?}"),
    }
}

#[tokio::test]
async fn health_reports_configuration_without_touching_the_network() {
    install_api_key();
    // Port 9 is a closed port: a network probe would hang or fail here, so a
    // ready health proves the check is configuration-only.
    let port = AnthropicMessagesPort::new("http://127.0.0.1:9", "deepseek-v4.1-flash-1017");

    let health = port.health().await;

    assert!(health.ready, "a configured port is ready: {health:?}");
    assert_eq!(health.model_id.as_deref(), Some("deepseek-v4.1-flash-1017"));
    assert!(
        health.detail.contains("configuration-only"),
        "the detail must not claim the endpoint answered: {}",
        health.detail
    );
}

#[tokio::test]
async fn a_cancelled_call_is_reported_as_cancelled() {
    // The server accepts and then stays silent (the shape of a hung model), so
    // the cancellation is the only way out.
    install_api_key();
    let server = spawn_canned(1, |_| {
        thread::sleep(Duration::from_millis(750));
        None
    });
    let port = AnthropicMessagesPort::new(server.base_url(), "m");
    let cancel = CancelToken::new();

    let cancel_for_task = cancel.child();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        cancel_for_task.fire();
    });
    let outcome = port.complete(sample_request(), cancel).await;

    match outcome {
        Err(ModelError::Cancelled) => {}
        other => panic!("a fired token must produce Cancelled, got {other:?}"),
    }
    let _ = server.next_request();
    server.finish();
}
