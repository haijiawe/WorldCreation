//! [`AnthropicMessagesPort`] 的套接字级测试。
//!
//! 每个测试都通过 `127.0.0.1` 与一个 [`std::net::TcpListener`] 进行真实的 HTTP/1.1 通信，
//! 该监听器只返回一份预设应答，因此方法、路径、请求头、请求体、状态处理、
//! 空补全判定与取消都无需网络或真实凭据即可验证。这里使用的密钥每次运行
//! 都会重新生成，并非机密。
//!
//! 运行方式：`cargo test -p model-client --test anthropic_transport`。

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

/// 假服务器读到的一次请求。
#[derive(Debug, Clone)]
struct Captured {
    /// `POST /v1/messages HTTP/1.1`
    request_line: String,
    /// 请求头各行，已转小写，每行一条。
    headers: String,
    /// 从套接字读到的原始请求体。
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

/// 单个随机回环端口上、一次只处理一个连接的 HTTP/1.1 服务器。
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

/// 在一个全新的回环端口上处理 `requests` 个连接。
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
            // 先发送再应答，这样即使失败的是应答本身，测试也仍能断言。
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

/// 一份带有准确 `Content-Length` 的完整 HTTP/1.1 应答。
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

/// 从 `stream` 读取一个请求：请求行、请求头与请求体。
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

/// 每进程安装一次一个合成密钥并返回它。
///
/// 该值由进程 id 派生，不是凭据；它存在的唯一目的，是让请求头和脱敏断言
/// 有一个可识别的目标可供查找。[`OnceLock`] 通过 happens-before 边完成这一次
/// `set_var`，因此不会有测试在写入过程中读取该环境变量；端口只在 `new` 中
/// 读取密钥，而每个测试都在此之后才调用 `new`。
fn install_api_key() -> String {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| {
        let key = format!("sk-anthropic-test-{}", std::process::id());
        // SAFETY: 这段代码只运行一次，位于 OnceLock 的初始化器内，早于任何测试
        // 线程读取该变量；之后没有任何地方再次写入它。
        // 集成测试是独立的 crate，因此库的
        // `#![forbid(unsafe_code)]` 在此不适用。
        unsafe { std::env::set_var(model_client::anthropic::API_KEY_ENV_VAR, &key) };
        key
    })
    .clone()
}

/// 一个与实际世界所发请求形状一致的请求。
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

/// 一份健康应答，形状与端点实际发送的一致。
const HEALTHY_REPLY: &str = r#"{
    "model": "deepseek-v4.1-flash-1017",
    "content": [{ "type": "text", "text": "{\"action\":\"forage\"}" }],
    "stop_reason": "end_turn",
    "usage": { "input_tokens": 20, "output_tokens": 6, "billing_usage": { "openai_usage": {} } }
}"#;

// ---------------------------------------------------------------------------
// 传输链路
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

    // 这个开关在套接字上依然生效：纯请求体测试锁定的是 `build_body`，
    // 而这里锁定的是实际发送出去的正是那个请求体。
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
            // 该应答没有指明模型，因此必须替换为所请求的模型。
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
// 配置与机密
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
    // 端口 9 是关闭的端口：网络探测在这里会挂起或失败，因此一次就绪的
    // health 检查即可证明该检查只依赖配置。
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
    // 服务器接受连接后保持静默（这正是模型挂起时的形态），
    // 因此取消是唯一的出路。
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
