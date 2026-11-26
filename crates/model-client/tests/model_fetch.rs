//! End-to-end tests for [`model_client::fetch`] against a local fake HTTP source.
//!
//! Nothing here reaches the network: every "server" is a
//! [`std::net::TcpListener`] on `127.0.0.1:0` (the kernel picks the port, and
//! [`unused_loopback_port`] is used whenever a port must exist but must never be
//! contacted — hard-coding one has historically collided with an unrelated
//! process and turned two tests red for the wrong reason).
//!
//! The fake server reads the whole request before it writes anything. On Windows
//! a socket closed while its receive buffer still holds unread bytes is shut
//! down abortively (RST), and the client then loses bytes it had already been
//! sent; draining the request first is what makes these tests about the fetcher
//! rather than about that.
//!
//! Run with `cargo test -p model-client --test model_fetch`.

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
// A fake model source
// ---------------------------------------------------------------------------

/// One request as the fake server read it.
#[derive(Debug, Clone)]
struct Captured {
    /// `GET /model.gguf HTTP/1.1`
    request_line: String,
    /// Header lines, lowercased.
    headers: Vec<String>,
}

impl Captured {
    /// The value of `name`, matched case-insensitively.
    fn header(&self, name: &str) -> Option<&str> {
        let prefix = format!("{}:", name.to_ascii_lowercase());
        self.headers
            .iter()
            .find_map(|line| line.strip_prefix(&prefix))
            .map(str::trim)
    }

    /// The `Range` header's start offset, when the request carried one.
    fn range_start(&self) -> Option<u64> {
        let value = self.header("range")?;
        let rest = value.strip_prefix("bytes=")?;
        let start = rest.split('-').next()?;
        start.trim().parse().ok()
    }
}

/// How the fake server delimits the body it writes.
#[derive(Clone, Copy, Debug)]
enum Framing {
    /// `Content-Length: n`, then the bytes verbatim. `n` may exceed what is
    /// written, which is how a truncation is simulated.
    DeclaredLength(u64),
    /// `Transfer-Encoding: chunked` and **no** `Content-Length`: the body is
    /// written as chunks whose boundaries are unrelated to anything the client
    /// asks for, terminated by a zero-length chunk. This is the shape a CDN uses
    /// when it streams an object it does not have a length for.
    Chunked,
}

/// What the fake server does with one connection.
#[derive(Clone)]
struct Script {
    /// The status line's status text, e.g. `"200 OK"`.
    status: &'static str,
    /// Extra headers, `("Name", "value")`.
    headers: Vec<(&'static str, String)>,
    /// How the body is delimited on the wire.
    framing: Framing,
    /// Bytes actually written after the head.
    body: Vec<u8>,
    /// The media type of the answer. `multipart/byteranges` is served with this.
    content_type: &'static str,
    /// Sleep *after* the body and before closing, keeping the socket open with
    /// the client waiting for more. Used for the stall test.
    hold_open: Option<Duration>,
}

impl Script {
    /// A reply with `body`, framed however `framing` says.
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

    /// A `200 OK` with `body`.
    fn ok(body: Vec<u8>) -> Self {
        let framing = Framing::DeclaredLength(body.len() as u64);
        Self::head("200 OK", framing, body)
    }

    /// A `206 Partial Content` for `body`, which is the tail of a `total`-byte
    /// file starting at `start`.
    fn partial(start: u64, total: u64, body: Vec<u8>) -> Self {
        let footer = total.saturating_sub(1);
        Self::partial_with_header(format!("bytes {start}-{footer}/{total}"), body)
    }

    /// A `206` carrying the `Content-Range` header spelled exactly as given, so a
    /// broken or unusual answer can be served the way a real one would be.
    fn partial_with_header(header: String, body: Vec<u8>) -> Self {
        let framing = Framing::DeclaredLength(body.len() as u64);
        let mut script = Self::head("206 Partial Content", framing, body);
        script.headers.push(("Content-Range", header));
        script
    }

    /// A reply whose declared length exceeds the bytes sent: the connection ends
    /// in the middle of the body.
    fn truncated(declared_length: u64, body: Vec<u8>) -> Self {
        Self::head("200 OK", Framing::DeclaredLength(declared_length), body)
    }

    /// A complete `200` whose body is delimited by chunked transfer encoding and
    /// carries no `Content-Length` at all.
    fn chunked(body: Vec<u8>) -> Self {
        Self::head("200 OK", Framing::Chunked, body)
    }

    /// A chunked `206` continuing a `total`-byte file at `start`. No
    /// `Content-Length`; the size comes only from the `Content-Range` total.
    fn chunked_partial(start: u64, total: u64, body: Vec<u8>) -> Self {
        let footer = total.saturating_sub(1);
        let mut script = Self::head("206 Partial Content", Framing::Chunked, body);
        script
            .headers
            .push(("Content-Range", format!("bytes {start}-{footer}/{total}")));
        script
    }

    /// Overrides the media type of the reply.
    fn with_content_type(mut self, value: &'static str) -> Self {
        self.content_type = value;
        self
    }
}

/// A fake HTTP source that serves `connections` accepted sockets.
struct Source {
    addr: SocketAddr,
    captured: mpsc::Receiver<Captured>,
    handle: Option<thread::JoinHandle<()>>,
    requests: Arc<AtomicUsize>,
}

impl Source {
    /// The base url for a request path, e.g. `self.url("/model.gguf")`.
    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// The next request the server read.
    fn next_request(&mut self) -> Captured {
        self.captured
            .recv_timeout(Duration::from_secs(20))
            .expect("the fetcher was expected to send a request")
    }

    /// How many connections have been accepted so far.
    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    /// Waits for the server thread, which proves the test did not leave a
    /// half-finished reply behind.
    fn finish(mut self) {
        if let Some(handle) = self.handle.take() {
            handle.join().expect("the fake server must not panic");
        }
    }
}

/// Serves `connections` connections on a fresh loopback port.
///
/// `respond` gets the connection index and the request, and returns the reply to
/// write, or `None` to close without answering.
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
                // Chunked framing is the whole point of not writing a
                // `Content-Length`: the receiver must find the end of the body
                // in the framing itself.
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
                    // Deliberately odd chunk sizes: a decoder that trusts a
                    // fabricated length instead of the framing produces the
                    // wrong bytes rather than merely a slow download.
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
            // Shut the write half down rather than dropping the socket: a clean
            // FIN after the declared bytes is what makes reqwest return `Ok(0)`
            // instead of a reset. The request was drained above, so an abortive
            // close cannot be triggered by unread bytes either.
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

/// Serves `body` once with a `200 OK`.
fn serve_ok(body: Vec<u8>) -> Source {
    serve(1, move |_index, _request| Some(Script::ok(body.clone())))
}

/// Serves `body` once, truncated: declares the full length and writes only
/// `sent` bytes.
fn serve_truncated(body: Vec<u8>, sent: usize) -> Source {
    serve(1, move |_index, _request| {
        Some(Script::truncated(body.len() as u64, body[..sent].to_vec()))
    })
}

/// Serves `connections` connections: the first gets the whole body as a `200`,
/// every later one honours `Range` with a `206` (the shape of a resumable
/// mirror).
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

/// Reads one request head, returning once the blank line has arrived.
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

/// A loopback port that nothing is listening on.
///
/// Binding to port 0 and dropping the listener leaves a port the kernel has just
/// handed out, which is the closest a test can get to "definitely unused" — and
/// far better than a hard-coded number that another process may already hold.
fn unused_loopback_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind an ephemeral port");
    let port = listener
        .local_addr()
        .expect("the ephemeral port has an address")
        .port();
    drop(listener);
    port
}

/// A url on a port nothing listens on, for "this must never be contacted".
fn unreachable_url(path: &str) -> String {
    format!("http://127.0.0.1:{}{path}", unused_loopback_port())
}

// ---------------------------------------------------------------------------
// Scratch directories and small helpers
// ---------------------------------------------------------------------------

/// A temporary directory removed when the test ends.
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

    /// A path inside the scratch directory.
    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Lowercase hex SHA-256 of `bytes`.
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Deterministic pseudo-random model bytes, so a failure names a reproducible
/// file rather than "whatever the OS handed us".
fn model_bytes(length: usize, seed: u8) -> Vec<u8> {
    let mut state = u32::from(seed) | 1;
    let mut bytes = Vec::with_capacity(length);
    for _ in 0..length {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        bytes.push((state >> 24) as u8);
    }
    bytes
}

/// The manifest entry for `bytes`.
fn expect(bytes: &[u8]) -> ExpectedModelFile {
    ExpectedModelFile::of_size_and_sha256(bytes.len() as u64, sha256_hex(bytes))
}

/// A fetcher that never pretends to be short of space, so the real volume's
/// free space does not make a test's outcome depend on the machine.
fn fetcher() -> ModelFetcher {
    ModelFetcher::with_space_probe(Box::new(FixedSpaceProbe::new(
        8 * 1024 * 1024 * 1024,
        16 * 1024 * 1024 * 1024,
    )))
    .expect("the http client builds")
}

/// Fetches with a progress sink that records every sample.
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

/// Asserts that progress never went backwards and ended at the expected total.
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

/// Reads a file, or `None` when it does not exist.
fn read_if_exists(path: &Path) -> Option<Vec<u8>> {
    fs::read(path).ok()
}

// ---------------------------------------------------------------------------
// Downloads
// ---------------------------------------------------------------------------

#[test]
fn a_model_is_downloaded_verified_and_installed() {
    let scratch = Scratch::new("install");
    let target = scratch.join("model.gguf");
    // Two chunks plus a remainder, so the streaming path is exercised across the
    // buffer boundary rather than in a single read.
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

    // The request was a plain GET for the whole file.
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

    // The installed file passes the crate's own verification, which is the
    // property a caller actually relies on.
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
    // The server promises the full length and stops after 1 500 bytes.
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
// Resume
// ---------------------------------------------------------------------------

#[test]
fn a_resumed_download_is_byte_identical_to_a_one_shot_download() {
    // The whole point of resume: the file must be the same file, not merely one
    // that verifies. A `Range` implementation that shifts by a byte would still
    // hash correctly only by accident, so compare the bytes.
    let scratch = Scratch::new("resume-identical");
    let one_shot = scratch.join("one-shot.gguf");
    let resumed = scratch.join("resumed.gguf");
    let body = model_bytes(12_000, 23);
    let prefix = 5_000;
    let split = body.len() - prefix;

    // First: a complete download in one call.
    let mut fresh_source = serve_ok(body.clone());
    let fresh_request =
        FetchRequest::new(fresh_source.url("/model.gguf"), &one_shot, expect(&body));
    fetcher()
        .fetch(&fresh_request, &CancelToken::new(), &mut |_progress| {})
        .expect("the one-shot download succeeds");
    fresh_source.next_request();
    fresh_source.finish();

    // Second: leave a `.part` holding the first `prefix` bytes, as an interrupted
    // transfer would, then resume it against a server that honours `Range`.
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
    // A 200 to a ranged request means "you get the whole file". Appending it to
    // the `.part` would corrupt the file, so the prefix must be discarded.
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
        // Deliberately answers 200 with the whole body instead of 206.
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
        // Claims to start at byte 10 instead of 2 000.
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
    // A url on a closed port: if the fetcher made a request it would fail
    // transport, so success proves the network was never used.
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
// Cancel, budget, stall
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
        // Cancel as soon as any byte has landed: the fetcher only checks the
        // token between chunks, so this stops after the first chunk rather than
        // after the whole body.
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

    // Resuming finishes the file, which is what makes cancel useful rather than
    // merely safe.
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
    // Headers and a few bytes, then silence for much longer than the deadline.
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
    // Do not join: the fake server is deliberately still sleeping, and letting it
    // finish in the background is cheaper than making the suite wait for it.
    drop(source);
}

// ---------------------------------------------------------------------------
// Pre-flight checks: nothing is contacted, nothing is written
// ---------------------------------------------------------------------------

#[test]
fn a_full_disk_is_refused_before_the_first_request() {
    let scratch = Scratch::new("full-disk");
    let target = scratch.join("model.gguf");
    let body = model_bytes(1_000_000, 61);
    // A closed port, so an attempted request would surface as transport_failed
    // rather than as the disk error this test is about.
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
    // The precheck must ask for the missing bytes plus the reserve, and no more:
    // a probe one byte short of that is refused, one byte over is allowed.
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
// The installed model is never damaged
// ---------------------------------------------------------------------------

#[test]
fn a_failed_download_never_replaces_the_installed_model() {
    let scratch = Scratch::new("keep-old");
    let target = scratch.join("model.gguf");
    let old = model_bytes(3_000, 79);
    let new = model_bytes(8_000, 83);
    fs::write(&target, &old).expect("install an older model");

    // The server sends bytes that are the right length and the wrong contents.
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

    // The second call must not send a request at all: the url is now unreachable
    // on purpose, so a request would fail.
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
// The update decision
// ---------------------------------------------------------------------------

#[test]
fn the_four_update_verdicts_follow_the_manifest() {
    let scratch = Scratch::new("verdicts");
    let body = model_bytes(6_000, 103);
    let expected = expect(&body);

    // No file at all.
    let missing = scratch.join("missing.gguf");
    let decision = decide_update(&missing, &expected).expect("a missing file is not an error");
    assert_eq!(decision.verdict, UpdateVerdict::NeedsDownload);
    assert_eq!(
        decision.wire_code(),
        model_client::fetch::CODE_NEEDS_DOWNLOAD
    );
    assert!(decision.needs_download());
    assert_eq!(decision.partial_bytes, 0);

    // The right file.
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

    // The right length, the wrong contents.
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

    // The wrong length.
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

    // A verdict is also reachable from a report alone, which is what makes the
    // four-way decision a pure function.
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

    // A `.part` longer than the expectation cannot be a prefix of it, so a
    // resume would start from zero.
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
    // The two halves of the module must not disagree: after a download,
    // `decide_update` says up to date, and the digest it reports is the digest
    // the fetcher reported.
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
// Response shapes a real source can use and the fixed-length fake never did:
// chunked framing without a length, and the `Content-Range` spellings a CDN,
// a range-ignoring mirror or a broken proxy actually sends.
// ---------------------------------------------------------------------------

/// A `multipart/byteranges` body, the way a source answers when it decides one
/// request should produce several ranges at once.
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

/// Matches the refusal a 206 must produce, and says which one it was when the
/// fetcher refuses for another reason or does not refuse at all.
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
    // The fake server sends no `Content-Length` at all and delimits the body
    // with chunked transfer encoding, in chunks that have nothing to do with
    // the size the client expects. The body is larger than one `FETCH_CHUNK_BYTES`
    // read, so a decoder that stopped at a fabricated length would also stop
    // short. Mutation: deleting the `read == 0 { break }` arm of `BodySink::pump`
    // turns this into a timeout or a transport error instead of a model.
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
    // The hardest combination: the answer to a `Range` request is itself
    // chunked, so there is no `Content-Length` and the only statement of the
    // file's size is the total in `Content-Range`. The assembled file must be
    // byte-identical to the source, with the prefix that was already on disk.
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
    // `bytes */total` means "I have no such range to give you"; it says nothing
    // about where the body starts. Treating the `*` as byte zero, or ignoring
    // the header because its total does not parse, would append the answer at
    // the wrong offset.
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
    // Two spellings of the same answer. The realistic one carries no top-level
    // `Content-Range`; the degenerate one carries a header that would validate
    // against a single-part answer. Both are MIME bodies, not model bytes, so
    // both must be refused by media type — before the bytes are appended, not
    // after the digest check notices the damage.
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
    // The start is right, so the prefix would join cleanly — but the source says
    // the file is 8000 bytes while the manifest says 6000. Appending and only
    // then noticing a short body would leave a plausible-looking `.part` behind.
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
    // The mirror of the answer that ignores `Range` altogether: this one insists
    // on being a continuation when the request was a plain `GET`. There is no
    // offset it could legitimately be appended at.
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
    // A source that will not state the file size is still usable while the range
    // it sends ends before the expected size: `bytes 5000-9999/*` is exactly the
    // tail of a 10000-byte file, whatever the source claims about the whole.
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
    // Same unstated total, but now the range itself ends past the expected size:
    // the source is describing a bigger file, so appending it would build a file
    // that is not the one the manifest asked for.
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
