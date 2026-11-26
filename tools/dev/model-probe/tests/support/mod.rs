//! Test support: a sandbox directory, a way to run the real binary, and a
//! loopback stand-in for `llama-server`.
//!
//! The probe's own tests never need a model or a network: `model-client`'s
//! `MockModelPort` covers the statistics in-process. These tests exist to cover
//! the *process* boundary — the arguments, the exit codes, the two streams, the
//! `--out` artifacts — so they spawn `model-probe` itself and point it at a stub
//! server built out of nothing but `std::net`.
//!
//! The stub speaks just enough HTTP/1.1 for `reqwest` to be satisfied: read the
//! request line and headers, drain the body by `Content-Length`, answer
//! `GET /health` with the `{"status":"ok"}` shape `model-client` accepts, and
//! answer everything else with one OpenAI-compatible chat completion.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The variable the tool reads its key from; tests clear it unless they set it.
pub const API_KEY_ENV: &str = "WORLDCREATION_MODEL_API_KEY";

/// The model id the fixtures use (the one §8 measured).
pub const MODEL_ID: &str = "llama-3.2-1b-instruct-q8_0";

/// The completion text a healthy stub returns — one valid proposal.
pub const PROPOSAL_TEXT: &str = "{\"intent\":\"forage\"}";

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A directory under the platform temp dir, removed when it is dropped.
pub struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    /// Creates the sandbox.
    pub fn new() -> Self {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "model-probe-cli-{}-{nanos}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("the test sandbox should be creatable");
        Self { root }
    }

    /// The sandbox root.
    pub fn root(&self) -> &PathBuf {
        &self.root
    }

    /// The `--out` directory to hand the tool.
    pub fn out_dir(&self) -> PathBuf {
        self.root.join("out")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// One finished invocation of the binary.
pub struct Run {
    /// The process exit code (`-1` if the process died without one).
    pub code: i32,
    /// Everything the tool wrote to stdout.
    pub stdout: String,
    /// Everything the tool wrote to stderr.
    pub stderr: String,
}

impl Run {
    /// Parses stdout as the single JSON object `--json` promises.
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(self.stdout.trim()).unwrap_or_else(|error| {
            panic!(
                "stdout should be one JSON object ({error}); got: {}",
                self.stdout
            )
        })
    }

    /// Asserts nothing reached stdout — the state every failure must leave behind.
    pub fn assert_quiet_stdout(&self) {
        assert!(
            self.stdout.trim().is_empty(),
            "stdout carried text during a failure: {}",
            self.stdout
        );
    }
}

/// Runs the binary with a clean environment (no key) and the given arguments.
pub fn probe(args: &[&str]) -> Run {
    probe_with_key(args, None)
}

/// Runs the binary with an explicit `WORLDCREATION_MODEL_API_KEY`, or none.
pub fn probe_with_key(args: &[&str], api_key: Option<&str>) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_model-probe"));
    command.args(args);
    // A developer's real key must never influence — or leak through — a test.
    command.env_remove(API_KEY_ENV);
    if let Some(key) = api_key {
        command.env(API_KEY_ENV, key);
    }
    let output = command
        .output()
        .expect("the probe binary should be spawnable");
    Run {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// How the stub answers a chat-completion request.
#[derive(Debug, Clone, Copy)]
pub enum Reply {
    /// A well-formed completion carrying [`PROPOSAL_TEXT`].
    Proposal,
    /// An HTTP 500, so the HTTP-error path and `http_error_count` are exercised.
    HttpError,
    /// A completion, but only after `milliseconds` — for the deadline test.
    Slow(u64),
}

/// A single-connection-at-a-time `llama-server` stand-in on the loopback.
pub struct StubServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl StubServer {
    /// Starts a stub that answers like a healthy constrained-decoding server.
    pub fn start() -> Self {
        Self::start_with(Reply::Proposal)
    }

    /// Starts a stub with the given chat behaviour. `/health` always says `ok`,
    /// so a run that is supposed to reach the request stage always does.
    pub fn start_with(reply: Reply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the stub should bind a port");
        let port = listener
            .local_addr()
            .expect("the bound address should be readable")
            .port();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            loop {
                let Ok((stream, _peer)) = listener.accept() else {
                    break;
                };
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                serve_one(stream, reply);
            }
        });
        Self {
            base_url: format!("http://127.0.0.1:{port}"),
            stop,
            handle: Some(handle),
        }
    }

    /// The URL to pass as `--base-url`.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The same URL with a username and password in it, as a careless operator
    /// might paste it.
    pub fn base_url_with_userinfo(&self) -> String {
        self.base_url
            .replacen("http://", "http://alice:hunter2@", 1)
    }
}

impl Drop for StubServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The accept loop is blocked; a throwaway connection wakes it so it can
        // notice the flag and return.
        if let Some(address) = self.base_url.strip_prefix("http://") {
            let _ = TcpStream::connect(address);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Answers one connection: parse the head, drain the body, write one response.
fn serve_one(mut stream: TcpStream, reply: Reply) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }
    if content_length > 0 {
        let mut body = vec![0u8; content_length];
        let _ = reader.read_exact(&mut body);
    }

    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();

    let (code, reason, body) = if path.starts_with("/health") {
        (
            200,
            "OK",
            String::from("{\"status\":\"ok\",\"model\":\"stub-model\",\"n_ctx\":8192}"),
        )
    } else {
        match reply {
            Reply::HttpError => (
                500,
                "Internal Server Error",
                String::from("{\"error\":\"the stub refused this one\"}"),
            ),
            Reply::Proposal => (200, "OK", completion_body()),
            Reply::Slow(milliseconds) => {
                thread::sleep(Duration::from_millis(milliseconds));
                (200, "OK", completion_body())
            }
        }
    };

    let response = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}

/// The OpenAI-compatible completion the stub returns: one proposal, 45 in / 16 out
/// (the token counts §8 measured), `finish_reason: "stop"`.
///
/// Built with `serde_json` rather than a format string so the escaping cannot be
/// wrong in a way that would quietly turn every sample into an empty completion.
fn completion_body() -> String {
    serde_json::json!({
        "model": MODEL_ID,
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": PROPOSAL_TEXT },
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 45, "completion_tokens": 16 }
    })
    .to_string()
}
