//! 针对本地伪造 HTTP 源的 [`model_client::fetch`] 端到端测试。
//!
//! 这里没有任何一处会访问网络：每个“服务器”都是一个
//! 绑定在 `127.0.0.1:0` 上的 [`std::net::TcpListener`]（端口由内核挑选；
//! 凡是需要有一个端口存在、却绝不能去连接它时，都会使用 [`unused_loopback_port`]；
//! 因为写死一个端口过去曾经撞上过无关的
//! 进程，害得两个测试因为错误的原因而变红）。
//!
//! 伪造服务器在写出任何内容之前，会先把整个请求读完。在 Windows 上，
//! 如果一个 socket 在接收缓冲区里还留着未读字节时被关闭，它会被
//! 以异常方式（RST）关闭，客户端随后就会丢掉本来已经收到的字节；
//! 先把请求读空，正是这些测试得以考察 fetcher 本身、
//! 而不是被这个问题干扰的原因。
//!
//! 运行方式：`cargo test -p model-client --test model_fetch`。

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use model_client::{
    CancelToken, ExpectedModelFile, FetchError, FetchLimits, FetchProgress, FetchRequest,
    FixedSpaceProbe, ModelFetcher, UpdateVerdict, classify_report, decide_update, hash_file_sha256,
    part_path, validate_source_url, verify_model_file,
};
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------------------
// 伪造的模型源
// ---------------------------------------------------------------------------

/// 伪造服务器读到的一次请求。
#[derive(Debug, Clone)]
struct Captured {
    /// `GET /model.gguf HTTP/1.1`
    request_line: String,
    /// 头部行，已转为小写。
    headers: Vec<String>,
}

impl Captured {
    /// `name` 对应的值，大小写不敏感地匹配。
    fn header(&self, name: &str) -> Option<&str> {
        let prefix = format!("{}:", name.to_ascii_lowercase());
        self.headers
            .iter()
            .find_map(|line| line.strip_prefix(&prefix))
            .map(str::trim)
    }

    /// `Range` 头里的起始偏移量，仅当请求带有该头时存在。
    fn range_start(&self) -> Option<u64> {
        let value = self.header("range")?;
        let rest = value.strip_prefix("bytes=")?;
        let start = rest.split('-').next()?;
        start.trim().parse().ok()
    }
}

/// 伪造服务器如何界定它写出的响应体边界。
#[derive(Clone, Copy, Debug)]
enum Framing {
    /// `Content-Length: n`，随后按原样写出字节。`n` 可能大于实际
    /// 写出的字节数，截断正是用这种方式模拟的。
    DeclaredLength(u64),
    /// `Transfer-Encoding: chunked` 且**没有** `Content-Length`：响应体
    /// 被拆成若干块写出，这些块的边界与客户端请求的任何东西都无关，
    /// 以一个长度为零的块结束。这正是 CDN 在流式传输一个
    /// 它并不知道长度的对象时所采用的形态。
    Chunked,
}

/// 伪造服务器对单个连接的处理方式。
#[derive(Clone)]
struct Script {
    /// 状态行的状态文本，例如 `"200 OK"`。
    status: &'static str,
    /// 额外的头部，形如 `("Name", "value")`。
    headers: Vec<(&'static str, String)>,
    /// 响应体在传输线上的界定方式。
    framing: Framing,
    /// 头部之后实际写出的字节。
    body: Vec<u8>,
    /// 应答的媒体类型。`multipart/byteranges` 就是用它来提供的。
    content_type: &'static str,
    /// 在响应体之后、关闭之前休眠，让 socket 保持打开、
    /// 令客户端一直等待更多数据。用于停滞（stall）测试。
    hold_open: Option<Duration>,
}

impl Script {
    /// 一个携带 `body` 的应答，帧格式由 `framing` 决定。
    fn head(status: &'static str, framing: Framing, body: Vec<u8>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            framing,
            body,
            content_type: "application/octet-stream",
            hold_open: None,
        }
    }

    /// 一个携带 `body` 的 `200 OK`。
    fn ok(body: Vec<u8>) -> Self {
        let framing = Framing::DeclaredLength(body.len() as u64);
        Self::head("200 OK", framing, body)
    }

    /// 针对 `body` 的一个 `206 Partial Content`，`body` 是一个 `total` 字节
    /// 文件从 `start` 开始的尾部。
    fn partial(start: u64, total: u64, body: Vec<u8>) -> Self {
        let footer = total.saturating_sub(1);
        Self::partial_with_header(format!("bytes {start}-{footer}/{total}"), body)
    }

    /// 一个携带按原样给出的 `Content-Range` 头的 `206`，以便把一个
    /// 损坏或不寻常的应答按真实应答的方式提供出去。
    fn partial_with_header(header: String, body: Vec<u8>) -> Self {
        let framing = Framing::DeclaredLength(body.len() as u64);
        let mut script = Self::head("206 Partial Content", framing, body);
        script.headers.push(("Content-Range", header));
        script
    }

    /// 声明长度超过实际发送字节数的应答：连接会在
    /// 响应体中途结束。
    fn truncated(declared_length: u64, body: Vec<u8>) -> Self {
        Self::head("200 OK", Framing::DeclaredLength(declared_length), body)
    }

    /// 一个完整的 `200`，其响应体由分块传输编码界定，
    /// 完全不携带 `Content-Length`。
    fn chunked(body: Vec<u8>) -> Self {
        Self::head("200 OK", Framing::Chunked, body)
    }

    /// 一个分块的 `206`，接着一个 `total` 字节文件从 `start` 开始续传。没有
    /// `Content-Length`；文件大小只来自 `Content-Range` 中的总长度。
    fn chunked_partial(start: u64, total: u64, body: Vec<u8>) -> Self {
        let footer = total.saturating_sub(1);
        let mut script = Self::head("206 Partial Content", Framing::Chunked, body);
        script
            .headers
            .push(("Content-Range", format!("bytes {start}-{footer}/{total}")));
        script
    }

    /// 覆盖应答的媒体类型。
    fn with_content_type(mut self, value: &'static str) -> Self {
        self.content_type = value;
        self
    }
}

/// 一个伪造的 HTTP 源，可服务 `connections` 个已接受的 socket。
struct Source {
    addr: SocketAddr,
    captured: mpsc::Receiver<Captured>,
    handle: Option<thread::JoinHandle<()>>,
    requests: Arc<AtomicUsize>,
}

impl Source {
    /// 针对某个请求路径拼出基础 url，例如 `self.url("/model.gguf")`。
    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// 服务器读到的下一个请求。
    fn next_request(&mut self) -> Captured {
        self.captured
            .recv_timeout(Duration::from_secs(20))
            .expect("the fetcher was expected to send a request")
    }

    /// 到目前为止已接受了多少个连接。
    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    /// 等待服务器线程结束，这能证明测试没有留下一个
    /// 半途而废的应答。
    fn finish(mut self) {
        if let Some(handle) = self.handle.take() {
            handle.join().expect("the fake server must not panic");
        }
    }
}

/// 在一个全新的回环端口上服务 `connections` 个连接。
///
/// `respond` 会收到连接序号和请求，并返回要写出的应答；
/// 返回 `None` 则表示不作答、直接关闭。
fn serve<F>(connections: usize, mut respond: F) -> Source
where
    F: FnMut(usize, &Captured) -> Option<Script> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let addr = listener.local_addr().expect("read the bound address");
    let (sender, captured) = mpsc::channel();
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&requests);
    let handle = thread::spawn(move || {
        for index in 0..connections {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            counter.fetch_add(1, Ordering::SeqCst);
            let Some(request) = read_request(&mut stream) else {
                return;
            };
            let _ = sender.send(request.clone());
            let Some(script) = respond(index, &request) else {
                return;
            };
            let mut head = format!(
                "HTTP/1.1 {}\r\nContent-Type: {}\r\nConnection: close\r\n",
                script.status, script.content_type
            );
            match script.framing {
                Framing::DeclaredLength(length) => {
                    head.push_str(&format!("Content-Length: {length}\r\n"));
                }
                // 分块帧格式正是不写
                // `Content-Length` 的意义所在：接收方必须在帧格式本身里
                // 找到响应体的结尾。
                Framing::Chunked => head.push_str("Transfer-Encoding: chunked\r\n"),
            }
            for (name, value) in &script.headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str("\r\n");
            if stream.write_all(head.as_bytes()).is_err() {
                return;
            }
            let mut wire = Vec::with_capacity(script.body.len() + 64);
            match script.framing {
                Framing::DeclaredLength(_) => wire.extend_from_slice(&script.body),
                Framing::Chunked => {
                    // 故意使用奇怪的块大小：如果解码器相信一个
                    // 编造出来的长度而不相信帧格式，它就会产出
                    // 错误的字节，而不只是下载得慢一点。
                    for piece in script.body.chunks(997) {
                        wire.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
                        wire.extend_from_slice(piece);
                        wire.extend_from_slice(b"\r\n");
                    }
                    wire.extend_from_slice(b"0\r\n\r\n");
                }
            }
            if !wire.is_empty() && stream.write_all(&wire).is_err() {
                return;
            }
            let _ = stream.flush();
            if let Some(delay) = script.hold_open {
                thread::sleep(delay);
            }
            // 关闭写半边而不是直接丢弃 socket：在声明的字节之后
            // 干净地发出 FIN，才会让 reqwest 返回 `Ok(0)`
            // 而不是连接重置（reset）。请求已在上面被读空，因此
            // 也不会因为未读字节而触发异常关闭。
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    Source {
        addr,
        captured,
        handle: Some(handle),
        requests,
    }
}

/// 用 `200 OK` 服务一次 `body`。
fn serve_ok(body: Vec<u8>) -> Source {
    serve(1, move |_index, _request| Some(Script::ok(body.clone())))
}

/// 服务一次 `body`，但作截断处理：声明完整长度，却只写出
/// `sent` 个字节。
fn serve_truncated(body: Vec<u8>, sent: usize) -> Source {
    serve(1, move |_index, _request| {
        Some(Script::truncated(body.len() as u64, body[..sent].to_vec()))
    })
}

/// 服务 `connections` 个连接：第一个以 `200` 拿到整个响应体，
/// 之后每个都用 `206` 来满足 `Range`（这正是可续传
/// 镜像的形态）。
fn serve_resumable(body: Vec<u8>, connections: usize) -> Source {
    serve(connections, move |index, request| {
        if index == 0 {
            return Some(Script::ok(body.clone()));
        }
        let start = request.range_start().expect("a resume asks for a range");
        Some(Script::partial(
            start,
            body.len() as u64,
            body[start as usize..].to_vec(),
        ))
    })
}

/// 读取一个请求头，收到空行后返回。
fn read_request(stream: &mut TcpStream) -> Option<Captured> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 2048];
    loop {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        raw.extend_from_slice(&buffer[..read]);
        if raw
            .windows(4)
            .any(|window| window == b"\r\n\r\n".as_slice())
        {
            break;
        }
        if raw.len() > 64 * 1024 {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, _) = text.split_once("\r\n\r\n")?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?.to_string();
    let headers = lines.map(str::to_ascii_lowercase).collect();
    Some(Captured {
        request_line,
        headers,
    })
}

/// 一个没有任何东西在监听的回环端口。
///
/// 绑定到端口 0 再丢弃监听器，会留下一个内核刚刚分配出来的端口，
/// 这是测试所能接近“确定未被使用”的最接近做法 ——
/// 远胜过一个可能已被其它进程占用的写死数字。
fn unused_loopback_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind an ephemeral port");
    let port = listener
        .local_addr()
        .expect("the ephemeral port has an address")
        .port();
    drop(listener);
    port
}

/// 指向一个无人监听端口的 url，用于“这个地址绝不能去连接”的场景。
fn unreachable_url(path: &str) -> String {
    format!("http://127.0.0.1:{}{path}", unused_loopback_port())
}

// ---------------------------------------------------------------------------
// 临时目录与小工具
// ---------------------------------------------------------------------------

/// 一个在测试结束时删除的临时目录。
struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        use std::sync::atomic::AtomicU32;
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "model-fetch-{}-{label}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create the scratch directory");
        Self { path }
    }

    /// 临时目录内的一个路径。
    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// `bytes` 的小写十六进制 SHA-256。
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 确定性的伪随机模型字节，使得失败时指向一个可复现的
/// 文件，而不是“操作系统随手给的那堆东西”。
fn model_bytes(length: usize, seed: u8) -> Vec<u8> {
    let mut state = u32::from(seed) | 1;
    let mut bytes = Vec::with_capacity(length);
    for _ in 0..length {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        bytes.push((state >> 24) as u8);
    }
    bytes
}

/// `bytes` 对应的清单条目。
fn expect(bytes: &[u8]) -> ExpectedModelFile {
    ExpectedModelFile::of_size_and_sha256(bytes.len() as u64, sha256_hex(bytes))
}

/// 一个从不假装空间不足的 fetcher，这样真实磁盘卷的
/// 剩余空间就不会让测试结果依赖于具体机器。
fn fetcher() -> ModelFetcher {
    ModelFetcher::with_space_probe(Box::new(FixedSpaceProbe::new(
        8 * 1024 * 1024 * 1024,
        16 * 1024 * 1024 * 1024,
    )))
    .expect("the http client builds")
}

/// 用一个记录每次采样的进度接收器执行抓取。
fn fetch_collecting(
    fetcher: &ModelFetcher,
    request: &FetchRequest,
    cancel: &CancelToken,
) -> (
    Result<model_client::FetchOutcome, FetchError>,
    Vec<FetchProgress>,
) {
    let mut samples = Vec::new();
    let mut sink = |progress: FetchProgress| samples.push(progress);
    let outcome = fetcher.fetch(request, cancel, &mut sink);
    (outcome, samples)
}

/// 断言进度从不倒退，并最终停在预期的总字节数。
fn assert_progress_is_honest(samples: &[FetchProgress], total: u64) {
    assert!(!samples.is_empty(), "a download must report progress");
    for pair in samples.windows(2) {
        assert!(
            pair[1].downloaded_bytes >= pair[0].downloaded_bytes,
            "progress went backwards: {} then {} ({samples:?})",
            pair[0].downloaded_bytes,
            pair[1].downloaded_bytes
        );
    }
    for sample in samples {
        assert!(
            sample.downloaded_bytes <= total,
            "progress reported {} of {total} bytes",
            sample.downloaded_bytes
        );
        assert_eq!(sample.total_bytes, Some(total));
    }
    let last = samples.last().expect("at least one sample");
    assert_eq!(last.downloaded_bytes, total);
    assert!(last.is_complete());
    assert_eq!(last.fraction_milli(), Some(1_000));
}

/// 读取一个文件，文件不存在时返回 `None`。
fn read_if_exists(path: &Path) -> Option<Vec<u8>> {
    fs::read(path).ok()
}

// ---------------------------------------------------------------------------
// 下载
// ---------------------------------------------------------------------------

#[test]
fn a_model_is_downloaded_verified_and_installed() {
    let scratch = Scratch::new("install");
    let target = scratch.join("model.gguf");
    // 两个整块再加一个余数，让流式路径跨越缓冲区边界被跑到，
    // 而不是只在一次读取里跑。
    let body = model_bytes(model_client::fetch::FETCH_CHUNK_BYTES * 2 + 777, 7);
    let mut source = serve_ok(body.clone());
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));

    let (outcome, samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());

    let outcome = outcome.expect("a well-formed download succeeds");
    assert_eq!(outcome.final_size_bytes, body.len() as u64);
    assert_eq!(outcome.sha256, sha256_hex(&body));
    assert_eq!(outcome.bytes_transferred, body.len() as u64);
    assert_eq!(outcome.resumed_from_bytes, 0);
    assert!(!outcome.reused_existing_file);
    assert_eq!(fs::read(&target).expect("the model was installed"), body);
    assert!(
        !part_path(&target).exists(),
        "the .part file must be gone after a successful install"
    );
    assert_progress_is_honest(&samples, body.len() as u64);

    // 该请求就是针对整个文件的一个普通 GET。
    let captured = source.next_request();
    assert!(
        captured.request_line.starts_with("GET /model.gguf "),
        "{}",
        captured.request_line
    );
    assert_eq!(
        captured.range_start(),
        None,
        "a fresh download must not ask for a range"
    );
    assert_eq!(source.requests(), 1);
    source.finish();

    // 已安装的文件能通过本 crate 自身的校验，而这正是
    // 调用方真正依赖的性质。
    let report = verify_model_file(&target, &expect(&body)).expect("the file can be verified");
    assert!(report.is_ok(), "{report:?}");
}

#[test]
fn a_download_with_the_wrong_digest_is_refused_and_installs_nothing() {
    let scratch = Scratch::new("bad-digest");
    let target = scratch.join("model.gguf");
    let body = model_bytes(9_000, 11);
    let wrong = model_client::ExpectedModelFile::of_size_and_sha256(
        body.len() as u64,
        sha256_hex(b"a different model"),
    );
    let mut source = serve_ok(body.clone());
    let request = FetchRequest::new(source.url("/model.gguf"), &target, wrong);

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("a digest that does not match must be refused");
    assert_eq!(
        error.wire_code(),
        model_client::integrity::CODE_HASH_MISMATCH
    );
    assert!(matches!(error, FetchError::VerificationFailed(_)));
    assert!(!error.keeps_partial_file());
    assert!(
        read_if_exists(&target).is_none(),
        "a file that failed verification must never appear at the target path"
    );
    assert!(
        !part_path(&target).exists(),
        "the known-bad .part file must be deleted, not left to poison a resume"
    );
    source.next_request();
    source.finish();
}

#[test]
fn a_body_shorter_than_the_expected_size_is_reported_as_truncated() {
    let scratch = Scratch::new("short");
    let target = scratch.join("model.gguf");
    let full = model_bytes(4_000, 13);
    // 服务器承诺完整长度，却在 1 500 字节后停下。
    let mut source = serve_truncated(full.clone(), 1_500);
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&full));

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("a truncated body must not verify");
    assert_eq!(error.wire_code(), model_client::fetch::CODE_TRUNCATED);
    assert!(error.keeps_partial_file(), "the prefix is worth resuming");
    assert!(read_if_exists(&target).is_none());
    let partial = fs::read(part_path(&target)).expect("the prefix is kept for a resume");
    assert_eq!(partial.len(), 1_500, "the received bytes are kept verbatim");
    assert_eq!(partial, &full[..1_500]);
    source.next_request();
    source.finish();
}

#[test]
fn a_body_longer_than_the_expected_size_stops_at_the_budget() {
    let scratch = Scratch::new("long");
    let target = scratch.join("model.gguf");
    let expected_body = model_bytes(1_000, 17);
    let oversized = model_bytes(3_000, 17);
    let mut source = serve_ok(oversized.clone());
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&expected_body));

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("a server that keeps sending past the declared size is a fault");
    assert_eq!(
        error.wire_code(),
        model_client::fetch::CODE_BYTE_CAP_EXCEEDED
    );
    assert!(error.keeps_partial_file());
    assert!(read_if_exists(&target).is_none());
    assert_eq!(
        fs::read(part_path(&target))
            .expect("what the budget allowed is kept")
            .len(),
        1_000,
        "exactly the bytes the file is supposed to have are written, no more"
    );
    source.next_request();
    source.finish();
}

#[test]
fn a_server_status_that_is_not_a_body_is_reported() {
    let scratch = Scratch::new("404");
    let target = scratch.join("model.gguf");
    let body = model_bytes(100, 19);
    let mut source = serve(1, move |_index, _request| {
        Some(Script::head(
            "404 Not Found",
            Framing::DeclaredLength(0),
            Vec::new(),
        ))
    });
    let request = FetchRequest::new(source.url("/missing.gguf"), &target, expect(&body));

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("404 is not a model");
    assert_eq!(
        error.wire_code(),
        model_client::fetch::CODE_HTTP_STATUS,
        "{error}"
    );
    assert!(error.to_string().contains("404"), "{error}");
    assert!(read_if_exists(&target).is_none());
    source.next_request();
    source.finish();
}

// ---------------------------------------------------------------------------
// 续传
// ---------------------------------------------------------------------------

#[test]
fn a_resumed_download_is_byte_identical_to_a_one_shot_download() {
    // 续传的要义在于：结果必须是同一个文件，而不只是
    // 一个能通过校验的文件。一个偏移了一字节的 `Range` 实现
    // 只可能碰巧哈希正确，所以要比较字节。
    let scratch = Scratch::new("resume-identical");
    let one_shot = scratch.join("one-shot.gguf");
    let resumed = scratch.join("resumed.gguf");
    let body = model_bytes(12_000, 23);
    let prefix = 5_000;
    let split = body.len() - prefix;

    // 第一：一次调用完成完整下载。
    let mut fresh_source = serve_ok(body.clone());
    let fresh_request =
        FetchRequest::new(fresh_source.url("/model.gguf"), &one_shot, expect(&body));
    fetcher()
        .fetch(&fresh_request, &CancelToken::new(), &mut |_progress| {})
        .expect("the one-shot download succeeds");
    fresh_source.next_request();
    fresh_source.finish();

    // 第二：留下一个保存着前 `prefix` 字节的 `.part`，就像一个中断的
    // 传输会留下的那样，再对着一个尊重 `Range` 的服务器续传它。
    let target = &resumed;
    fs::write(part_path(target), &body[..prefix]).expect("seed the .part file");
    let served = body.clone();
    let mut source = serve(1, move |_index, request| {
        let start = request
            .range_start()
            .expect("a resume must ask for a range");
        assert_eq!(
            start, prefix as u64,
            "the resume offset is the .part length"
        );
        Some(Script::partial(
            start,
            served.len() as u64,
            served[start as usize..].to_vec(),
        ))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), target, expect(&body));
    let (outcome, samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());

    let outcome = outcome.expect("the resumed download succeeds");
    assert_eq!(outcome.resumed_from_bytes, prefix as u64);
    assert_eq!(outcome.bytes_transferred, split as u64);
    let installed = fs::read(target).expect("the resumed file was installed");
    assert_eq!(
        installed, body,
        "resumed bytes must equal the one-shot bytes"
    );
    assert_eq!(
        installed,
        fs::read(&one_shot).expect("the one-shot file"),
        "the two files must be byte-identical"
    );
    assert_eq!(outcome.sha256, sha256_hex(&body));
    assert!(
        !part_path(target).exists(),
        "the .part file is consumed by the install"
    );
    assert_progress_is_honest(&samples, body.len() as u64);
    assert_eq!(
        samples.first().map(|sample| sample.downloaded_bytes),
        Some(prefix as u64),
        "the first sample reports where the resume starts"
    );
    assert_eq!(
        samples.first().map(|sample| sample.resumed_from_bytes),
        Some(prefix as u64)
    );
    source.next_request();
    source.finish();
}

#[test]
fn a_server_that_ignores_the_range_header_restarts_from_zero() {
    // 对带范围请求返回 200，意思是“你把整个文件拿去”。把它追加到
    // `.part` 上会毁掉文件，所以前缀必须丢弃。
    let scratch = Scratch::new("range-ignored");
    let target = scratch.join("model.gguf");
    let body = model_bytes(10_000, 29);
    fs::write(part_path(&target), &body[..3_000]).expect("seed a .part file");
    let served = body.clone();
    let mut source = serve(1, move |_index, request| {
        assert_eq!(
            request.range_start(),
            Some(3_000),
            "the resume was requested"
        );
        // 故意返回 200 和整个响应体，而不是 206。
        Some(Script::ok(served.clone()))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    let (outcome, samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());

    let outcome = outcome.expect("the restart succeeds");
    assert_eq!(
        outcome.resumed_from_bytes, 0,
        "a restart did not resume, and must not claim to have"
    );
    assert_eq!(outcome.bytes_transferred, body.len() as u64);
    assert_eq!(
        fs::read(&target).expect("the restart installed a file"),
        body
    );
    assert_progress_is_honest(&samples, body.len() as u64);
    assert_eq!(
        samples.first().map(|sample| sample.downloaded_bytes),
        Some(0),
        "the truncation is visible in the progress: a restart starts at zero"
    );
    source.next_request();
    source.finish();
}

#[test]
fn a_206_that_does_not_continue_where_the_part_ends_is_refused() {
    let scratch = Scratch::new("bad-range");
    let target = scratch.join("model.gguf");
    let body = model_bytes(6_000, 31);
    fs::write(part_path(&target), &body[..2_000]).expect("seed a .part file");
    let served = body.clone();
    let mut source = serve(1, move |_index, _request| {
        // 声称从第 10 字节开始，而不是第 2 000 字节。
        Some(Script::partial(
            10,
            served.len() as u64,
            served[10..].to_vec(),
        ))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("a body from the wrong offset must not be appended");
    assert_eq!(
        error.wire_code(),
        model_client::fetch::CODE_BAD_CONTENT_RANGE,
        "{error}"
    );
    assert!(read_if_exists(&target).is_none());
    assert_eq!(
        fs::read(part_path(&target))
            .expect("the .part file was not touched")
            .len(),
        2_000,
        "a bad range response must not modify what the resume is based on"
    );
    source.next_request();
    source.finish();
}

#[test]
fn a_complete_part_file_is_installed_without_touching_the_network() {
    let scratch = Scratch::new("part-complete");
    let target = scratch.join("model.gguf");
    let body = model_bytes(7_000, 37);
    fs::write(part_path(&target), &body).expect("seed a complete .part file");
    // 一个指向关闭端口的 url：如果 fetcher 发起了请求就会传输失败，
    // 因此成功即证明网络从未被使用。
    let request = FetchRequest::new(unreachable_url("/model.gguf"), &target, expect(&body));
    let (outcome, samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());

    let outcome = outcome.expect("a complete .part file needs no network");
    assert_eq!(outcome.bytes_transferred, 0);
    assert_eq!(outcome.resumed_from_bytes, 7_000);
    assert_eq!(fs::read(&target).expect("the file was installed"), body);
    assert!(!part_path(&target).exists());
    assert_progress_is_honest(&samples, body.len() as u64);
}

#[test]
fn a_part_file_that_is_too_long_is_discarded_and_refetched() {
    let scratch = Scratch::new("part-too-long");
    let target = scratch.join("model.gguf");
    let body = model_bytes(5_000, 41);
    fs::write(part_path(&target), model_bytes(9_000, 43)).expect("seed an oversized .part file");
    let served = body.clone();
    let mut source = serve(1, move |_index, request| {
        assert_eq!(
            request.range_start(),
            None,
            "an oversized .part cannot be a prefix, so no range is asked for"
        );
        Some(Script::ok(served.clone()))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());

    let outcome = outcome.expect("the file downloads again from zero");
    assert_eq!(outcome.resumed_from_bytes, 0);
    assert_eq!(fs::read(&target).expect("the file was installed"), body);
    source.next_request();
    source.finish();
}

// ---------------------------------------------------------------------------
// 取消、预算、停滞
// ---------------------------------------------------------------------------

#[test]
fn cancelling_stops_the_transfer_and_leaves_a_resumable_prefix() {
    let scratch = Scratch::new("cancel");
    let target = scratch.join("model.gguf");
    let body = model_bytes(model_client::fetch::FETCH_CHUNK_BYTES * 3 + 1, 47);
    let mut source = serve_resumable(body.clone(), 2);
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));

    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    let mut sink = |progress: FetchProgress| {
        // 一旦有任何字节落地就取消：fetcher 只在块与块之间检查
        // 令牌，所以这会在第一块之后停下，而不是在
        // 整个响应体之后。
        if progress.downloaded_bytes > 0 {
            trigger.fire();
        }
    };
    let outcome = fetcher().fetch(&request, &cancel, &mut sink);
    let error = outcome.expect_err("a cancelled transfer is not a success");
    assert_eq!(error.wire_code(), model_client::fetch::CODE_CANCELLED);
    assert!(error.keeps_partial_file());
    assert!(read_if_exists(&target).is_none());
    let kept = fs::read(part_path(&target)).expect("the prefix is kept");
    assert!(!kept.is_empty(), "at least one chunk was written");
    assert!(
        kept.len() < body.len(),
        "the cancel happened before the body ended ({} of {})",
        kept.len(),
        body.len()
    );
    assert_eq!(kept, body[..kept.len()], "the kept prefix is exact");

    // 续传能补完文件，这正是取消之所以有用、
    // 而不仅仅是安全的原因。
    let resume = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    let (outcome, _samples) = fetch_collecting(&fetcher(), &resume, &CancelToken::new());
    let outcome = outcome.expect("the resumed transfer finishes");
    assert!(outcome.resumed_from_bytes > 0);
    assert_eq!(fs::read(&target).expect("the file was installed"), body);
    source.next_request();
    source.next_request();
    source.finish();
}

#[test]
fn a_byte_budget_stops_the_transfer_where_it_says() {
    let scratch = Scratch::new("budget");
    let target = scratch.join("model.gguf");
    let body = model_bytes(20_000, 53);
    let mut source = serve_resumable(body.clone(), 2);
    let mut request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    request.limits = FetchLimits {
        max_bytes: Some(8_000),
        ..FetchLimits::default()
    };

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("the budget is smaller than the file");
    assert_eq!(
        error.wire_code(),
        model_client::fetch::CODE_BYTE_CAP_EXCEEDED
    );
    assert_eq!(
        fs::read(part_path(&target))
            .expect("the budget's bytes are kept")
            .len(),
        8_000
    );

    let resume = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    fetcher()
        .fetch(&resume, &CancelToken::new(), &mut |_progress| {})
        .expect("the rest downloads");
    assert_eq!(fs::read(&target).expect("the file was installed"), body);
    source.next_request();
    source.next_request();
    source.finish();
}

#[test]
fn a_stalled_connection_times_out_and_keeps_the_prefix() {
    let scratch = Scratch::new("stall");
    let target = scratch.join("model.gguf");
    let body = model_bytes(50_000, 59);
    // 头部加几个字节，然后是远比超时截止时间更久的沉默。
    let declared_length = body.len() as u64;
    let prefix = body[..4_000].to_vec();
    let source = serve(1, move |_index, _request| {
        let mut script = Script::head(
            "200 OK",
            Framing::DeclaredLength(declared_length),
            prefix.clone(),
        );
        script.hold_open = Some(Duration::from_secs(5));
        Some(script)
    });
    let mut request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    request.limits = FetchLimits {
        stall_timeout: Some(Duration::from_millis(300)),
        ..FetchLimits::default()
    };

    let started = Instant::now();
    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let elapsed = started.elapsed();
    let error = outcome.expect_err("a stalled transfer must not hang");
    assert_eq!(
        error.wire_code(),
        model_client::fetch::CODE_TIMEOUT,
        "{error}"
    );
    assert!(error.keeps_partial_file());
    assert!(
        elapsed < Duration::from_secs(4),
        "the stall deadline must fire long before the server closes: {elapsed:?}"
    );
    let kept = fs::read(part_path(&target)).expect("the received prefix is kept");
    assert!(!kept.is_empty());
    assert_eq!(kept, body[..kept.len()], "the kept prefix is exact");
    // 不要 join：伪造服务器还在故意休眠，让它
    // 在后台结束，比让整个测试套件等它更划算。
    drop(source);
}

// ---------------------------------------------------------------------------
// 预检：不接触任何东西，也不写任何东西
// ---------------------------------------------------------------------------

#[test]
fn a_full_disk_is_refused_before_the_first_request() {
    let scratch = Scratch::new("full-disk");
    let target = scratch.join("model.gguf");
    let body = model_bytes(1_000_000, 61);
    // 一个关闭的端口，这样一旦尝试请求就会以 transport_failed 暴露出来，
    // 而不是作为本测试要考察的磁盘错误出现。
    let request = FetchRequest::new(unreachable_url("/model.gguf"), &target, expect(&body));
    let full = ModelFetcher::with_space_probe(Box::new(FixedSpaceProbe::full()))
        .expect("the http client builds");

    let (outcome, samples) = fetch_collecting(&full, &request, &CancelToken::new());
    let error = outcome.expect_err("a full disk is a fault, not a slow download");
    assert_eq!(
        error.wire_code(),
        model_client::integrity::CODE_INSUFFICIENT_SPACE,
        "{error}"
    );
    assert!(matches!(error, FetchError::InsufficientSpace(_)));
    assert!(
        samples.is_empty(),
        "nothing was transferred, so nothing progressed"
    );
    assert!(read_if_exists(&target).is_none());
    assert!(
        !part_path(&target).exists(),
        "not even an empty .part is created"
    );
}

#[test]
fn a_disk_with_just_enough_room_is_accepted() {
    // 预检必须正好索要缺失字节加上预留量，不多不少：
    // 探测结果比这个少一字节会被拒，多一字节则允许。
    let scratch = Scratch::new("just-enough");
    let target = scratch.join("model.gguf");
    let body = model_bytes(10_000, 67);
    let reserve = 1_000;
    let required = body.len() as u64 + reserve;
    let mut source = serve_ok(body.clone());
    let mut request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    request.limits.reserve_bytes = reserve;

    let short =
        ModelFetcher::with_space_probe(Box::new(FixedSpaceProbe::new(required - 1, required * 2)))
            .expect("the http client builds");
    let (outcome, _samples) = fetch_collecting(&short, &request, &CancelToken::new());
    assert_eq!(
        outcome.expect_err("one byte short is short").wire_code(),
        model_client::integrity::CODE_INSUFFICIENT_SPACE
    );
    assert_eq!(source.requests(), 0, "the shortfall was caught offline");

    let enough =
        ModelFetcher::with_space_probe(Box::new(FixedSpaceProbe::new(required, required * 2)))
            .expect("the http client builds");
    let (outcome, _samples) = fetch_collecting(&enough, &request, &CancelToken::new());
    outcome.expect("exactly enough room is enough");
    assert_eq!(fs::read(&target).expect("the file was installed"), body);
    source.next_request();
    source.finish();
}

#[test]
fn a_source_url_that_is_not_http_is_refused_before_anything_happens() {
    let scratch = Scratch::new("bad-url");
    let target = scratch.join("model.gguf");
    let body = model_bytes(100, 71);

    for (url, code) in [
        (String::from(""), model_client::fetch::CODE_INVALID_URL),
        (
            String::from("model.gguf"),
            model_client::fetch::CODE_INVALID_URL,
        ),
        (
            String::from("http://"),
            model_client::fetch::CODE_INVALID_URL,
        ),
        (
            String::from("http://127.0.0.1:9/a b.gguf"),
            model_client::fetch::CODE_INVALID_URL,
        ),
        (
            String::from("ftp://example.com/model.gguf"),
            model_client::fetch::CODE_UNSUPPORTED_SCHEME,
        ),
        (
            String::from("file:///C:/models/model.gguf"),
            model_client::fetch::CODE_UNSUPPORTED_SCHEME,
        ),
    ] {
        let request = FetchRequest::new(url.clone(), &target, expect(&body));
        let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
        let error = outcome.expect_err("an unusable source must be refused");
        assert_eq!(error.wire_code(), code, "for {url:?}: {error}");
        assert!(read_if_exists(&target).is_none(), "for {url:?}");
        assert!(!part_path(&target).exists(), "for {url:?}");
        assert!(validate_source_url(&url).is_err(), "for {url:?}");
    }
}

#[test]
fn a_download_without_a_digest_or_a_size_is_refused() {
    let scratch = Scratch::new("incomplete-expectation");
    let target = scratch.join("model.gguf");
    let body = model_bytes(100, 73);

    let no_digest = FetchRequest::new(
        unreachable_url("/model.gguf"),
        &target,
        ExpectedModelFile::of_size(body.len() as u64),
    );
    let (outcome, _samples) = fetch_collecting(&fetcher(), &no_digest, &CancelToken::new());
    let error = outcome.expect_err("a download must name a digest");
    assert_eq!(
        error.wire_code(),
        model_client::fetch::CODE_EXPECTATION_INCOMPLETE,
        "{error}"
    );
    assert!(error.to_string().contains("sha256"), "{error}");

    let no_size = FetchRequest::new(
        unreachable_url("/model.gguf"),
        &target,
        ExpectedModelFile::of_sha256(sha256_hex(&body)),
    );
    let (outcome, _samples) = fetch_collecting(&fetcher(), &no_size, &CancelToken::new());
    let error = outcome.expect_err("a download must name a size");
    assert_eq!(
        error.wire_code(),
        model_client::fetch::CODE_EXPECTATION_INCOMPLETE
    );
    assert!(error.to_string().contains("size"), "{error}");
    assert!(read_if_exists(&target).is_none());
    assert!(!part_path(&target).exists());
}

// ---------------------------------------------------------------------------
// 已安装的模型永远不会被损坏
// ---------------------------------------------------------------------------

#[test]
fn a_failed_download_never_replaces_the_installed_model() {
    let scratch = Scratch::new("keep-old");
    let target = scratch.join("model.gguf");
    let old = model_bytes(3_000, 79);
    let new = model_bytes(8_000, 83);
    fs::write(&target, &old).expect("install an older model");

    // 服务器发来的字节长度正确，但内容不对。
    let mut source = serve_ok(model_bytes(new.len(), 97));
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&new));
    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("the update's bytes do not verify");
    assert_eq!(
        error.wire_code(),
        model_client::integrity::CODE_HASH_MISMATCH
    );

    assert_eq!(
        fs::read(&target).expect("the old model is still there"),
        old,
        "a failed update must leave the working model exactly as it was"
    );
    assert!(!part_path(&target).exists(), "the bad bytes are deleted");
    source.next_request();
    source.finish();
}

#[test]
fn calling_fetch_twice_installs_the_model_once() {
    let scratch = Scratch::new("idempotent");
    let target = scratch.join("model.gguf");
    let body = model_bytes(9_000, 89);
    let mut source = serve_ok(body.clone());
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));

    let (first, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    first.expect("the first call downloads");
    source.next_request();
    source.finish();

    // 第二次调用根本不应当发出请求：这个 url 现在被故意设成不可达，
    // 一旦请求就会失败。
    let again = FetchRequest::new(unreachable_url("/model.gguf"), &target, expect(&body));
    let (second, samples) = fetch_collecting(&fetcher(), &again, &CancelToken::new());
    let outcome = second.expect("the second call reuses the installed file");
    assert!(outcome.reused_existing_file);
    assert_eq!(outcome.bytes_transferred, 0);
    assert_eq!(outcome.sha256, sha256_hex(&body));
    assert_eq!(fs::read(&target).expect("the model is untouched"), body);
    assert_progress_is_honest(&samples, body.len() as u64);
}

#[test]
fn a_leftover_part_file_is_cleaned_up_when_the_target_already_verifies() {
    let scratch = Scratch::new("stale-part");
    let target = scratch.join("model.gguf");
    let body = model_bytes(4_000, 101);
    fs::write(&target, &body).expect("install the model");
    fs::write(part_path(&target), b"garbage from an abandoned attempt")
        .expect("leave a stale .part");

    let request = FetchRequest::new(unreachable_url("/model.gguf"), &target, expect(&body));
    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let outcome = outcome.expect("the installed file wins");
    assert!(outcome.reused_existing_file);
    assert!(
        !part_path(&target).exists(),
        "a stale .part next to a good model is dead weight and must be removed"
    );
    assert_eq!(fs::read(&target).expect("the model is untouched"), body);
}

// ---------------------------------------------------------------------------
// 更新判定
// ---------------------------------------------------------------------------

#[test]
fn the_four_update_verdicts_follow_the_manifest() {
    let scratch = Scratch::new("verdicts");
    let body = model_bytes(6_000, 103);
    let expected = expect(&body);

    // 根本没有文件。
    let missing = scratch.join("missing.gguf");
    let decision = decide_update(&missing, &expected).expect("a missing file is not an error");
    assert_eq!(decision.verdict, UpdateVerdict::NeedsDownload);
    assert_eq!(
        decision.wire_code(),
        model_client::fetch::CODE_NEEDS_DOWNLOAD
    );
    assert!(decision.needs_download());
    assert_eq!(decision.partial_bytes, 0);

    // 正确的文件。
    let good = scratch.join("good.gguf");
    fs::write(&good, &body).expect("write the model");
    let decision =
        decide_update(&good, &expected).expect("a good file is a decision, not an error");
    assert_eq!(decision.verdict, UpdateVerdict::UpToDate);
    assert_eq!(decision.wire_code(), model_client::fetch::CODE_UP_TO_DATE);
    assert!(!decision.needs_download());
    let report = decision.report.as_ref().expect("the report is kept");
    assert_eq!(
        report.measured_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );

    // 长度正确，内容不对。
    let corrupt = scratch.join("corrupt.gguf");
    fs::write(&corrupt, model_bytes(body.len(), 107)).expect("write a corrupt model");
    let decision = decide_update(&corrupt, &expected).expect("a corrupt file is a decision");
    assert!(matches!(
        decision.verdict,
        UpdateVerdict::HashMismatchRedownload { .. }
    ));
    assert_eq!(
        decision.wire_code(),
        model_client::fetch::CODE_HASH_MISMATCH_REDOWNLOAD
    );
    assert!(decision.needs_download());

    // 长度不对。
    let short = scratch.join("short.gguf");
    fs::write(&short, &body[..100]).expect("write a short model");
    let decision = decide_update(&short, &expected).expect("a short file is a decision");
    assert!(matches!(
        decision.verdict,
        UpdateVerdict::SizeMismatchRedownload { .. }
    ));
    assert_eq!(
        decision.wire_code(),
        model_client::fetch::CODE_SIZE_MISMATCH_REDOWNLOAD
    );

    // 仅凭一份报告也能得出判定，这正是让这个四路判定
    // 成为纯函数的原因。
    let report = verify_model_file(&short, &expected).expect("the short file can be hashed");
    assert_eq!(
        classify_report(&report).wire_code(),
        model_client::fetch::CODE_SIZE_MISMATCH_REDOWNLOAD
    );
}

#[test]
fn the_update_decision_reports_how_much_a_resume_would_keep() {
    let scratch = Scratch::new("partial-bytes");
    let body = model_bytes(9_000, 109);
    let expected = expect(&body);
    let target = scratch.join("model.gguf");
    fs::write(part_path(&target), &body[..2_500]).expect("seed a .part file");

    let decision = decide_update(&target, &expected).expect("a decision");
    assert_eq!(decision.verdict, UpdateVerdict::NeedsDownload);
    assert_eq!(decision.partial_bytes, 2_500);

    // 比预期更长的 `.part` 不可能是它的前缀，所以
    // 续传会从零开始。
    fs::write(part_path(&target), vec![0_u8; 20_000]).expect("seed an oversized .part");
    let decision = decide_update(&target, &expected).expect("a decision");
    assert_eq!(decision.partial_bytes, 0);
}

#[test]
fn an_update_decision_refuses_an_expectation_it_cannot_use() {
    let scratch = Scratch::new("empty-expectation");
    let target = scratch.join("model.gguf");
    fs::write(&target, b"whatever").expect("write a file");

    let error = decide_update(&target, &ExpectedModelFile::new())
        .expect_err("an empty expectation cannot decide anything");
    assert_eq!(
        error.wire_code(),
        model_client::integrity::CODE_NO_EXPECTATION,
        "{error}"
    );

    let error = decide_update(
        &target,
        &ExpectedModelFile::of_size_and_sha256(8, "not-a-digest"),
    )
    .expect_err("a malformed digest cannot decide anything");
    assert_eq!(
        error.wire_code(),
        model_client::integrity::CODE_INVALID_EXPECTATION
    );
}

#[test]
fn a_decision_and_a_fetch_agree_about_what_is_installed() {
    // 模块的两半不能自相矛盾：一次下载之后，
    // `decide_update` 会判定为已是最新，而它报告的摘要是
    // fetcher 报告的那个摘要。
    let scratch = Scratch::new("agree");
    let target = scratch.join("model.gguf");
    let body = model_bytes(5_000, 113);
    let expected = expect(&body);
    let mut source = serve_ok(body.clone());
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expected.clone());

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let outcome = outcome.expect("the download succeeds");
    source.next_request();
    source.finish();

    let decision = decide_update(&target, &expected).expect("a decision");
    assert_eq!(decision.verdict, UpdateVerdict::UpToDate);
    let report = decision.report.as_ref().expect("the report");
    assert_eq!(
        report.measured_sha256.as_deref(),
        Some(outcome.sha256.as_str())
    );
    assert_eq!(report.measured_size_bytes, Some(outcome.final_size_bytes));
    assert_eq!(
        hash_file_sha256(&target)
            .expect("the installed file hashes")
            .sha256,
        outcome.sha256
    );
}

// ---------------------------------------------------------------------------
// 真实源可以使用、而固定长度的伪造源从未覆盖过的应答形态：
// 不带长度的分块帧格式，以及 CDN、
// 忽略范围的镜像或损坏的代理实际会发出的各种 `Content-Range` 写法。
// ---------------------------------------------------------------------------

/// 一个 `multipart/byteranges` 响应体，即一个源决定让一次请求
/// 一次产出多个范围时的应答方式。
fn multipart_byteranges(
    boundary: &str,
    total: u64,
    body: &[u8],
    ranges: &[(usize, usize)],
) -> Vec<u8> {
    let mut out = Vec::new();
    for (start, end) in ranges {
        out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        out.extend_from_slice(b"Content-Type: application/octet-stream\r\n");
        out.extend_from_slice(
            format!("Content-Range: bytes {start}-{end}/{total}\r\n\r\n").as_bytes(),
        );
        out.extend_from_slice(&body[*start..=*end]);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

/// 匹配 206 必须产生的拒绝，并当 fetcher 因其它原因拒绝、
/// 或者根本没拒绝时，说明实际是哪一种情况。
fn assert_partial_content_refusal(
    error: &FetchError,
    expected: model_client::fetch::PartialContentProblem,
) {
    match error {
        FetchError::BadContentRange { problem, .. } => assert_eq!(
            *problem, expected,
            "refused, but as {problem:?} rather than {expected:?}: {error}"
        ),
        other => panic!("expected a typed Content-Range refusal ({expected:?}), got {other:?}"),
    }
}

#[test]
fn a_chunked_body_without_a_content_length_is_accepted() {
    // 伪造服务器完全不发送 `Content-Length`，而是用分块
    // 传输编码来界定响应体，块的大小与客户端
    // 预期的尺寸毫无关系。响应体比单次 `FETCH_CHUNK_BYTES` 读取还大，
    // 所以一个停在编造长度上的解码器也会提前停下。
    // 变异测试：删掉 `BodySink::pump` 中 `read == 0 { break }` 这一分支，
    // 会让这里变成一个超时或传输错误，而不是一个模型。
    let scratch = Scratch::new("chunked");
    let target = scratch.join("model.gguf");
    let body = model_bytes(300_000, 71);
    let total = body.len() as u64;
    let served = body.clone();
    let source = serve(1, move |_index, _request| {
        Some(Script::chunked(served.clone()))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));

    let (outcome, samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let outcome = outcome.unwrap_or_else(|error| panic!("a chunked body is still a body: {error}"));
    source.finish();

    assert_eq!(outcome.final_size_bytes, total);
    assert_eq!(outcome.resumed_from_bytes, 0);
    assert_eq!(
        read_if_exists(&target).as_deref(),
        Some(body.as_slice()),
        "the installed file must be exactly the bytes that were streamed"
    );
    assert_progress_is_honest(&samples, total);
}

#[test]
fn a_chunked_206_resumes_mid_file_and_assembles_the_exact_bytes() {
    // 最难的组合：对一个 `Range` 请求的应答本身也是
    // 分块的，因此没有 `Content-Length`，而关于文件大小的唯一陈述
    // 就是 `Content-Range` 中的总长度。拼装出的文件必须
    // 与源文件逐字节一致，包括那些已经在磁盘上的前缀。
    let scratch = Scratch::new("chunked-resume");
    let target = scratch.join("model.gguf");
    let body = model_bytes(40_000, 73);
    let total = body.len() as u64;
    let cut = 12_345_u64;
    let expected = expect(&body);
    let served = body.clone();
    let mut source = serve(1, move |_index, request| {
        let start = request
            .range_start()
            .expect("a resumed download must ask for a range");
        let tail = served[start as usize..].to_vec();
        Some(Script::chunked_partial(start, total, tail))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expected);
    fs::write(request.part_path(), &body[..cut as usize]).expect("seed a partial file");

    let (outcome, samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let outcome = outcome.expect("the resumed chunked download succeeds");
    let asked = source.next_request();
    source.finish();

    assert_eq!(asked.range_start(), Some(cut));
    assert_eq!(outcome.resumed_from_bytes, cut);
    assert_eq!(outcome.bytes_transferred, total - cut);
    assert_eq!(
        read_if_exists(&target).as_deref(),
        Some(body.as_slice()),
        "prefix plus chunked tail must equal the source file exactly"
    );
    assert_eq!(
        samples.first().map(|sample| sample.resumed_from_bytes),
        Some(cut),
        "the first report must not claim to have started from zero"
    );
    assert_progress_is_honest(&samples, total);
}

#[test]
fn an_unsatisfied_range_header_is_refused_as_such() {
    // `bytes */total` 的意思是“你要的这个范围我没有”；它对
    // 响应体从哪开始只字未提。把 `*` 当成第零字节，或者因为
    // 该头的总长度无法解析就忽略它，都会把一个应答追加到
    // 错误的偏移处。
    let scratch = Scratch::new("unsatisfied-range");
    let target = scratch.join("model.gguf");
    let body = model_bytes(6_000, 79);
    let cut = 2_000_u64;
    let total = body.len();
    let mut source = serve(1, move |_index, _request| {
        Some(Script::partial_with_header(
            format!("bytes */{total}"),
            Vec::new(),
        ))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    fs::write(request.part_path(), &body[..cut as usize]).expect("seed a partial file");

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("an unsatisfied range is not a body");
    source.next_request();
    source.finish();

    assert_partial_content_refusal(
        &error,
        model_client::fetch::PartialContentProblem::UnsatisfiedRange,
    );
    assert_eq!(
        read_if_exists(&request.part_path()).map(|bytes| bytes.len()),
        Some(cut as usize),
        "a refused answer must not touch the bytes already on disk"
    );
    assert!(read_if_exists(&target).is_none());
}

#[test]
fn a_multipart_byteranges_answer_is_refused_instead_of_appended() {
    // 同一种应答的两种写法。贴近真实的一种不带顶层
    // `Content-Range`；退化的一种则带有一个能对单段应答通过校验的
    // 头部。两者都是 MIME 响应体，而不是模型字节，因此
    // 两者都必须按媒体类型拒绝 —— 要在追加字节之前拒绝，
    // 而不是等摘要校验发现损坏之后。
    let body = model_bytes(6_000, 83);
    let cut = 2_000_u64;
    let boundary = "THIS_STRING_SEPARATES";
    let ranges = [(0, 9), (cut as usize, cut as usize + 9)];
    let multipart = multipart_byteranges(boundary, body.len() as u64, &body, &ranges);
    let content_type = "multipart/byteranges; boundary=THIS_STRING_SEPARATES";

    for (label, with_header) in [("realistic", false), ("degenerate", true)] {
        let scratch = Scratch::new(&format!("multipart-{label}"));
        let target = scratch.join("model.gguf");
        let sent = multipart.clone();
        let mut script = Script::head(
            "206 Partial Content",
            Framing::DeclaredLength(sent.len() as u64),
            sent,
        )
        .with_content_type(content_type);
        if with_header {
            script.headers.push((
                "Content-Range",
                format!("bytes {cut}-{}/{}", body.len() - 1, body.len()),
            ));
        }
        let mut source = serve(1, move |_index, _request| Some(script.clone()));
        let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
        fs::write(request.part_path(), &body[..cut as usize]).expect("seed a partial file");

        let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
        let error = outcome.expect_err("a MIME body is not a model");
        source.next_request();
        source.finish();

        assert_partial_content_refusal(
            &error,
            model_client::fetch::PartialContentProblem::MultipartBody,
        );
        assert_eq!(
            read_if_exists(&request.part_path()).map(|bytes| bytes.len()),
            Some(cut as usize),
            "{label}: the partial file must not gain MIME framing"
        );
        assert!(
            read_if_exists(&target).is_none(),
            "{label}: nothing may install"
        );
    }
}

#[test]
fn a_206_whose_total_disagrees_with_the_expectation_is_refused() {
    // 起点是对的，前缀本可以干净地接上 —— 但源文件声称是
    // 8000 字节，而清单说是 6000。若先追加、直到
    // 其后才发现响应体偏短，就会留下一个看似合理的 `.part`。
    let scratch = Scratch::new("total-mismatch");
    let target = scratch.join("model.gguf");
    let body = model_bytes(6_000, 89);
    let cut = 2_000_u64;
    let tail = body[cut as usize..].to_vec();
    let mut source = serve(1, move |_index, _request| {
        Some(Script::partial_with_header(
            "bytes 2000-7999/8000".to_string(),
            tail.clone(),
        ))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    fs::write(request.part_path(), &body[..cut as usize]).expect("seed a partial file");

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("a different file size is a different file");
    source.next_request();
    source.finish();

    assert_partial_content_refusal(
        &error,
        model_client::fetch::PartialContentProblem::TotalDisagrees,
    );
    assert!(error.to_string().contains("8000"), "{error}");
    assert_eq!(
        read_if_exists(&request.part_path()).map(|bytes| bytes.len()),
        Some(cut as usize)
    );
    assert!(read_if_exists(&target).is_none());
}

#[test]
fn a_206_answering_a_request_that_asked_for_no_range_is_refused() {
    // 与完全忽略 `Range` 的应答正好相反：这一种在请求只是普通
    // `GET` 时，硬要表现为一次续传。没有任何
    // 偏移可以让它合法地被追加。
    let scratch = Scratch::new("206-no-range");
    let target = scratch.join("model.gguf");
    let body = model_bytes(6_000, 97);
    let served = body.clone();
    let mut source = serve(1, move |_index, _request| {
        Some(Script::partial(0, served.len() as u64, served.clone()))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("an unrequested 206 cannot be placed");
    let asked = source.next_request();
    source.finish();

    assert_eq!(
        asked.range_start(),
        None,
        "this test is only meaningful while the request really carries no Range"
    );
    assert_partial_content_refusal(
        &error,
        model_client::fetch::PartialContentProblem::NoRangeRequested,
    );
    assert!(read_if_exists(&target).is_none());
}

#[test]
fn a_star_total_that_ends_before_the_expected_size_is_accepted() {
    // 一个不肯声明文件大小的源，只要它发送的范围
    // 结束于预期大小之前，就仍然可用：`bytes 5000-9999/*` 恰好就是
    // 一个 10000 字节文件的尾部，无论源对整体怎么说。
    let scratch = Scratch::new("star-total-ok");
    let target = scratch.join("model.gguf");
    let body = model_bytes(10_000, 101);
    let total = body.len() as u64;
    let cut = 5_000_u64;
    let tail = body[cut as usize..].to_vec();
    let mut source = serve(1, move |_index, _request| {
        Some(Script::partial_with_header(
            format!("bytes {cut}-{}/*", total - 1),
            tail.clone(),
        ))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    fs::write(request.part_path(), &body[..cut as usize]).expect("seed a partial file");

    let (outcome, samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let outcome = outcome.expect("a range that ends before the expected size is usable");
    source.next_request();
    source.finish();

    assert_eq!(outcome.resumed_from_bytes, cut);
    assert_eq!(outcome.bytes_transferred, total - cut);
    assert_eq!(
        read_if_exists(&target).as_deref(),
        Some(body.as_slice()),
        "the assembled file must still be exactly the source"
    );
    assert_progress_is_honest(&samples, total);
}

#[test]
fn a_star_total_that_runs_past_the_expected_size_is_refused() {
    // 同样未声明的总长度，但这次范围本身就结束于预期大小之后：
    // 这个源在描述一个更大的文件，所以把它追加进去会拼出一个
    // 并非清单所要求的文件。
    let scratch = Scratch::new("star-total-too-big");
    let target = scratch.join("model.gguf");
    let body = model_bytes(6_000, 103);
    let cut = 3_000_u64;
    let tail = body[cut as usize..].to_vec();
    let mut source = serve(1, move |_index, _request| {
        Some(Script::partial_with_header(
            "bytes 3000-8999/*".to_string(),
            tail.clone(),
        ))
    });
    let request = FetchRequest::new(source.url("/model.gguf"), &target, expect(&body));
    fs::write(request.part_path(), &body[..cut as usize]).expect("seed a partial file");

    let (outcome, _samples) = fetch_collecting(&fetcher(), &request, &CancelToken::new());
    let error = outcome.expect_err("a range past the expected size describes another file");
    source.next_request();
    source.finish();

    assert_partial_content_refusal(
        &error,
        model_client::fetch::PartialContentProblem::TotalDisagrees,
    );
    assert_eq!(
        read_if_exists(&request.part_path()).map(|bytes| bytes.len()),
        Some(cut as usize)
    );
    assert!(read_if_exists(&target).is_none());
}
