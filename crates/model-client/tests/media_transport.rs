//! `OpenAiMediaPort` 的 socket 级测试（CAP-096 的「密钥安全」「超时/失败」）。
//!
//! 每一个测试都在 `127.0.0.1` 上开一个 `std::net::TcpListener`，说真正的 HTTP/1.1，
//! 因此不需要任何图像或语音模型、也不需要外网。这样就足以证明：请求行、请求头、请求体、
//! 状态码分类、超时、取消、以及回包格式。
//!
//! 凭据那一条用**子进程**证明：`edition 2024` 里 `std::env::set_var` 是 `unsafe`，
//! 而本 crate 是 `#![forbid(unsafe_code)]`；就算集成测试是独立 crate，在一个多线程测试
//! 进程里改环境也真的会和别的 `getenv` 撞车。改成「父进程起监听 → 用 `Command` 起一个
//! 带着环境变量的小进程 → 父进程读它发来的请求」，既不需要 `unsafe`，又是**真的**从
//! 环境变量走到了请求头。
//!
//! 运行：`cargo test -p model-client --test media_transport`

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use model_client::media::{
    API_KEY_ENV_VAR, AudioFormat, BASE_URL_ENV_VAR, MediaConfig, MediaError, MediaKind,
    MediaRequest, OpenAiMediaPort, SpeechOptions,
};
use model_client::{CancelToken, MediaPort};
use serde_json::{Value, json};

/// 哨兵凭据。它的作用是「一旦出现在任何日志里就能被 grep 到」。
const SENTINEL: &str = "sentinel-key-0f3a9c-do-not-log";

/// 一个 1x1 PNG 的签名段：9 字节，正好 12 个 base64 字符且不需要填充。
const PNG_BYTES: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00];
const PNG_B64: &str = "iVBORw0KGgoA";

/// 服务端读到的一个请求。
#[derive(Debug, Clone)]
struct Captured {
    request_line: String,
    headers: String,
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

    /// 头名与头值都不区分大小写地比较（`read_request` 把整行转成了小写）。
    fn header_is(&self, name: &str, expected: &str) -> bool {
        self.header(name)
            .is_some_and(|value| value.eq_ignore_ascii_case(expected))
    }
}

/// 一个只能一次接一个连接的 HTTP/1.1 假服务端。
struct Canned {
    addr: SocketAddr,
    captured: mpsc::Receiver<Captured>,
    handle: thread::JoinHandle<()>,
    /// 用来叫醒那个「保持连接、保持沉默」的线程，让 `finish()` 不必等满超时。
    release: mpsc::Sender<()>,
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
        // 先放掉唤醒信号，沉默的线程会立刻返回，不必等它睡醒。
        drop(self.release);
        self.handle
            .join()
            .expect("the fake server thread must not panic");
    }
}

/// 在随机回环端口上服务 `requests` 个连接。
///
/// `respond` 返回要写的原始字节；返回 `None` 表示**接了不回、也不挂断**（一个卡住的
/// 模型就是这个形状：连接在、字节不来）。要模拟「接了然后断开」请显式回一个空串。
fn spawn_canned<F>(requests: usize, respond: F) -> Canned
where
    F: Fn(usize) -> Option<String> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let addr = listener.local_addr().expect("read the bound address");
    let (sender, captured) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let handle = thread::spawn(move || {
        for index in 0..requests {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let Some(request) = read_request(&mut stream) else {
                return;
            };
            let _ = sender.send(request);
            let Some(response) = respond(index) else {
                // 保持连接、保持沉默。挂断会被客户端读成「回包被截断」，那是另一种失败，
                // 证明不了超时与取消。
                let _ = released.recv();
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
        release,
    }
}

/// 一个带准确 `Content-Length` 的完整 HTTP/1.1 回包。
fn http_response(status_line: &str, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status_line}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         \r\n\
         {body}",
        body.len()
    )
}

/// 一次图像成功回包（JSON + base64）。
fn image_ok_body() -> String {
    json!({
        "model": "dall-e-3",
        "data": [{ "b64_json": PNG_B64 }],
    })
    .to_string()
}

/// 读一个请求：请求行、头、体。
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

/// 一个连着假服务端的端口。
fn port_for(server: &Canned) -> OpenAiMediaPort {
    OpenAiMediaPort::new(MediaConfig::new(Some(&server.base_url()), Some(SENTINEL)))
}

/// 图像：请求行、请求头、请求体，以及回包被解成真正的 PNG 字节。
#[tokio::test]
async fn an_image_request_reaches_the_wire_and_its_bytes_come_back() {
    let server = spawn_canned(1, |_| {
        Some(http_response(
            "200 OK",
            "application/json",
            &image_ok_body(),
        ))
    });
    let port = port_for(&server);

    let asset = port
        .generate(
            MediaRequest::image("img-1", "a lantern in a stone hall"),
            CancelToken::new(),
        )
        .await
        .expect("a well formed reply");

    let request = server.next_request();
    assert_eq!(request.request_line, "POST /v1/images/generations HTTP/1.1");
    assert!(
        request.header_is("authorization", &format!("Bearer {SENTINEL}")),
        "the request must carry the credential: {:?}",
        request.header("authorization")
    );
    assert!(request.header_is("content-type", "application/json"));

    let body = request.body_json();
    assert_eq!(body["model"], "dall-e-3");
    assert_eq!(body["prompt"], "a lantern in a stone hall");
    assert_eq!(body["n"], 1, "one request is one asset");
    assert_eq!(
        body["response_format"], "b64_json",
        "a url response would send our credential to a host we never configured"
    );

    // 回包被认成 PNG，而不是被当成「服务端说它是 json 所以它是 json」。
    assert_eq!(asset.media_type, "image/png");
    assert_eq!(asset.extension(), "png");
    assert_eq!(asset.bytes, PNG_BYTES);
    assert_eq!(asset.kind, MediaKind::Image);
    assert_eq!(asset.request_id, "img-1");
    assert_eq!(asset.provider_model.as_deref(), Some("dall-e-3"));
    server.finish();
}

/// 语音：走另一条路径，回包是**裸字节**，不是 JSON。
#[tokio::test]
async fn a_speech_request_returns_raw_audio_bytes_not_json() {
    let mp3 = "ID3\u{4}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}";
    let server = spawn_canned(1, move |_| Some(http_response("200 OK", "audio/mpeg", mp3)));
    let port = port_for(&server);

    let mut request = MediaRequest::speech("tts-1", "the gate opens at dusk");
    request.speech = Some(SpeechOptions {
        voice: Some("verse".to_string()),
        format: AudioFormat::Mp3,
        speed_milli: Some(1_100),
        ..SpeechOptions::default()
    });

    let asset = port
        .generate(request, CancelToken::new())
        .await
        .expect("a well formed reply");

    let captured = server.next_request();
    assert_eq!(captured.request_line, "POST /v1/audio/speech HTTP/1.1");
    let body = captured.body_json();
    assert_eq!(body["input"], "the gate opens at dusk");
    assert_eq!(body["voice"], "verse");
    assert_eq!(body["response_format"], "mp3");
    // 千分数在 wire 上才变成浮点。
    assert_eq!(body["speed"], 1.1);

    assert_eq!(asset.media_type, "audio/mpeg");
    assert_eq!(asset.extension(), "mp3");
    assert_eq!(asset.kind, MediaKind::Speech);
    assert!(
        asset.provider_model.is_none(),
        "speech replies name no model"
    );
    server.finish();
}

/// 200 + 一段 HTML：状态码说成功，body 说不是这个协议。按「答非所问」拒绝。
#[tokio::test]
async fn a_two_hundred_that_is_html_is_not_a_protocol_reply() {
    let server = spawn_canned(1, |_| {
        Some(http_response(
            "200 OK",
            "image/png",
            "<!DOCTYPE html><html>nope</html>",
        ))
    });
    let port = port_for(&server);

    let error = port
        .generate(
            MediaRequest::image("img-2", "a portrait"),
            CancelToken::new(),
        )
        .await
        .expect_err("html is not an images response");
    assert!(matches!(error, MediaError::BadResponse { .. }), "{error:?}");
    assert_eq!(error.code(), "MEDIA_BAD_RESPONSE");
    assert!(
        error.describe().contains("not JSON"),
        "{}",
        error.describe()
    );
    server.finish();
}

/// 协议是对的，但 base64 解出来的字节不是图片：魔数说话，不是服务端的 `Content-Type`。
#[tokio::test]
async fn base64_that_decodes_to_junk_is_refused_by_its_signature() {
    // `aGVsbG8=` 是 "hello" 的 base64，长度合法、编码合法，但不是任何图片。
    let body = json!({ "data": [{ "b64_json": "aGVsbG8=" }] }).to_string();
    let server = spawn_canned(1, move |_| {
        Some(http_response("200 OK", "image/png", &body))
    });
    let port = port_for(&server);

    let error = port
        .generate(
            MediaRequest::image("img-2b", "a portrait"),
            CancelToken::new(),
        )
        .await
        .expect_err("five bytes of text are not a png");
    assert!(
        matches!(error, MediaError::UnsupportedMedia { .. }),
        "{error:?}"
    );
    assert_eq!(error.code(), "MEDIA_UNSUPPORTED");
    server.finish();
}

/// 非 2xx：带上对端自己那句话，且凭据被抹掉。
#[tokio::test]
async fn a_provider_error_carries_its_message_and_never_the_credential() {
    let reflected = json!({
        "error": { "message": format!("invalid api key {SENTINEL}") }
    })
    .to_string();
    let server = spawn_canned(1, move |_| {
        Some(http_response(
            "401 Unauthorized",
            "application/json",
            &reflected,
        ))
    });
    let port = port_for(&server);

    let error = port
        .generate(
            MediaRequest::image("img-3", "a portrait"),
            CancelToken::new(),
        )
        .await
        .expect_err("401 is not a success");
    assert!(
        matches!(error, MediaError::Http { status: 401, .. }),
        "{error:?}"
    );
    assert!(
        !error.is_retryable(),
        "a rejected credential is not worth retrying"
    );

    let rendered = format!("{error} {:?} {}", error.describe(), error.code());
    assert!(
        !rendered.contains(SENTINEL),
        "the credential reached a message: {rendered}"
    );
    assert!(rendered.contains("<redacted>"), "{rendered}");
    assert!(
        rendered.contains("invalid api key"),
        "the provider's own words survive: {rendered}"
    );
    server.finish();
}

/// 端点在 `n` 毫秒内什么都没说：报超时，而且报的是**这个**上限。
#[tokio::test]
async fn a_silent_endpoint_becomes_a_timeout_at_the_requests_own_limit() {
    // `None` = 接了不回，一个卡住的模型就是这个形状。
    let server = spawn_canned(1, |_| None);
    let port = port_for(&server).with_timeout(300);

    let error = port
        .generate(
            MediaRequest::image("img-4", "a portrait"),
            CancelToken::new(),
        )
        .await
        .expect_err("silence is not a success");
    assert_eq!(error, MediaError::Timeout { limit_ms: 300 });
    assert!(error.is_retryable());
    server.finish();
}

/// 取消必须**真的**停掉一次还在等的调用，而且报的是取消，不是超时。
#[tokio::test]
async fn a_cancel_stops_a_call_in_flight_and_is_reported_as_a_cancel() {
    let server = spawn_canned(1, |_| None);
    // 上限很大：如果取消没生效，这个测试会等满一分钟，而不是报超时。
    let port = port_for(&server).with_timeout(60_000);

    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    let firer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(150));
        trigger.fire();
    });

    let error = port
        .generate(MediaRequest::image("img-5", "a portrait"), cancel)
        .await
        .expect_err("a cancelled request cannot succeed");
    assert_eq!(error, MediaError::Cancelled);
    // `biased` 的理由就在这里：取消不能被报成「模型病了」。
    assert!(!error.is_retryable());
    firer.join().expect("the cancel thread must not panic");
    server.finish();
}

/// 对端声明了一个超过上限的长度：根本不读它。
#[tokio::test]
async fn an_oversized_declared_body_is_refused_before_it_is_read() {
    let server = spawn_canned(1, |_| {
        // 只声明长度，不给字节：端口必须在读之前就因为 `Content-Length` 拒绝。
        Some(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\n\r\n",
            model_client::media::wire::MAX_SPEECH_BYTES + 1
        ))
    });
    let port = port_for(&server);

    let error = port
        .generate(MediaRequest::speech("tts-2", "hello"), CancelToken::new())
        .await
        .expect_err("an oversized body is not a success");
    assert!(matches!(error, MediaError::TooLarge { .. }), "{error:?}");
    assert_eq!(error.code(), "MEDIA_TOO_LARGE");
    server.finish();
}

/// 子进程：从**真的**环境变量里读配置，发一个请求。
///
/// 只在父进程用 `Command` 起它的时候跑（`#[ignore]`），因为它需要父进程准备好的端口。
#[tokio::test]
#[ignore = "由 the_credential_travels_from_the_environment_into_the_request_header 起子进程运行"]
async fn child_sends_one_request_from_the_environment() {
    let mode = std::env::var("WORLDCREATION_MEDIA_TEST_MODE").unwrap_or_default();
    let secret = std::env::var(API_KEY_ENV_VAR).expect("the child must inherit the credential");
    let port = OpenAiMediaPort::from_env();
    assert!(
        port.has_api_key(),
        "the port did not see the credential in its environment"
    );

    let health = port.health().await;
    assert!(health.ready, "{}", health.detail);

    let outcome = port
        .generate(
            MediaRequest::image("child-1", "a lantern"),
            CancelToken::new(),
        )
        .await;

    // 这个端口的 `Debug` 会被宿主塞进 `tauri::State`，所以它也不能吐凭据。
    let dump = format!("{port:?}");
    assert!(
        !dump.contains(&secret),
        "Debug leaked the credential: {dump}"
    );

    match mode.as_str() {
        "reject" => {
            let error = outcome.expect_err("the server answered 401");
            let rendered = format!("{error} | {} | {:?}", error.describe(), error.code());
            assert!(
                !rendered.contains(&secret),
                "a message leaked the credential: {rendered}"
            );
            assert!(rendered.contains("<redacted>"), "{rendered}");
            // 父进程会读这一行，确认脱敏真的发生在子进程里。
            println!("CHILD-RENDERED: {rendered}");
        }
        _ => {
            let asset = outcome.expect("the server answered a png");
            assert_eq!(asset.media_type, "image/png");
            println!("CHILD-MEDIA-TYPE: {}", asset.media_type);
        }
    }
}

/// 一条测试跑完整条路：环境变量 → `from_env` → 请求头 → 回包。
///
/// 断言三件事：请求头里带的是那个哨兵值；它**没有**出现在子进程的任何输出里；
/// 对端把凭据回显在错误消息里时，子进程的消息也只到 `<redacted>`。
#[test]
fn the_credential_travels_from_the_environment_into_the_request_header() {
    let outputs = run_child_twice();
    for rendered in &outputs {
        assert!(
            !rendered.contains(SENTINEL),
            "the credential reached a log: {rendered}"
        );
    }
    assert!(
        outputs[0].contains("CHILD-MEDIA-TYPE: image/png"),
        "{}",
        outputs[0]
    );
    assert!(
        outputs[1].contains("<redacted>"),
        "the child did not redact: {}",
        outputs[1]
    );
    assert!(outputs[1].contains("invalid api key"), "{}", outputs[1]);
}

/// 起两次子进程（一次成功、一次 401），各自喂一个回包，返回它们的全部输出。
fn run_child_twice() -> Vec<String> {
    let mut outputs = Vec::new();
    for mode in ["ok", "reject"] {
        let success = mode == "ok";
        let server = spawn_canned(1, move |_| {
            if success {
                Some(http_response(
                    "200 OK",
                    "application/json",
                    &image_ok_body(),
                ))
            } else {
                let reflected = json!({
                    "error": { "message": format!("invalid api key {SENTINEL}") }
                })
                .to_string();
                Some(http_response(
                    "401 Unauthorized",
                    "application/json",
                    &reflected,
                ))
            }
        });

        let child = Command::new(std::env::current_exe().expect("the test binary path"))
            .args([
                "--exact",
                "child_sends_one_request_from_the_environment",
                "--ignored",
                "--nocapture",
            ])
            .env(BASE_URL_ENV_VAR, server.base_url())
            .env(API_KEY_ENV_VAR, SENTINEL)
            .env("WORLDCREATION_MEDIA_TEST_MODE", mode)
            .output()
            .expect("spawn the child test process");

        // 请求必须真的发了出去，并且带着哨兵值。
        let captured = server.next_request();
        assert_eq!(
            captured.request_line,
            "POST /v1/images/generations HTTP/1.1"
        );
        assert!(
            captured.header_is("authorization", &format!("Bearer {SENTINEL}")),
            "the header must carry the value from {API_KEY_ENV_VAR}: {:?}",
            captured.header("authorization")
        );
        server.finish();

        let mut combined = String::from_utf8_lossy(&child.stdout).into_owned();
        combined.push_str(&String::from_utf8_lossy(&child.stderr));
        assert!(
            child.status.success(),
            "the child process failed in mode {mode}:\n{combined}"
        );
        outputs.push(combined);
    }
    outputs
}
