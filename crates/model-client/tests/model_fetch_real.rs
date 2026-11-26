//! End-to-end download of a real, multi-hundred-megabyte model file over
//! loopback HTTP, including a resumed transfer.
//!
//! The test is `#[ignore]`d because it needs a model file that is not part of
//! the repository and because it moves half a gigabyte through the loopback
//! interface: a normal `cargo test` run must stay fast and must not depend on
//! what happens to be on the developer's disk. Run it explicitly with
//!
//! ```text
//! $env:WC_MODEL_FILE='D:\NPC\apps\desktop\models\draft\_disabled_incompatible_Qwen3.5-0.8B-Q4_K_M.gguf'
//! cargo test -p model-client --test model_fetch_real -- --ignored --nocapture
//! ```
//!
//! `WC_MODEL_FILE` (or `WORLDCREATION_MODEL_GGUF`) names the file to serve.
//! `WC_MODEL_SHA256` may pin the expected digest; without it the digest is
//! measured from the source file, which is also what the test reports. The
//! scratch directory defaults to the system temporary directory and can be
//! pointed at a roomier volume with `WC_FETCH_SCRATCH`.
//!
//! The fake origin is a plain `TcpListener`: it reads the whole request head
//! before it answers (closing a socket with unread bytes pending aborts the
//! connection on Windows, which would lose the response) and it streams the
//! file from disk in fixed blocks, so the test itself never holds the model in
//! memory either.

use std::env;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use model_client::fetch::{FetchProgress, FetchRequest, ModelFetcher};
use model_client::{CancelToken, ExpectedModelFile, hash_file_sha256, part_path};

/// Block size the fake origin streams with.
const SERVE_BLOCK_BYTES: usize = 256 * 1024;

/// How much of the file phase two pretends to already have. Large enough to
/// prove the resume path covers many blocks, small enough that seeding it is
/// instant.
const RESUME_PREFIX_BYTES: u64 = 8 * 1024 * 1024;

// ---------------------------------------------------------------------------
// The fake origin
// ---------------------------------------------------------------------------

/// A loopback HTTP origin that serves one file, optionally honouring `Range`.
struct Origin {
    base_url: String,
    requests: Arc<AtomicUsize>,
    handle: Option<JoinHandle<()>>,
}

impl Origin {
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    fn finish(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.join().expect("the fake origin did not panic");
        }
    }
}

impl Drop for Origin {
    fn drop(&mut self) {
        // The thread exits when its accepted connections run out or when the
        // listener is dropped with it; joining keeps the test from leaking a
        // thread into the next test.
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Starts an origin that serves `path` for `connections` requests.
fn serve_file(path: PathBuf, connections: usize) -> Origin {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let addr = listener.local_addr().expect("the bound address");
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&requests);
    let handle = thread::spawn(move || {
        for _ in 0..connections {
            let Ok((stream, _peer)) = listener.accept() else {
                return;
            };
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = stream.set_nodelay(true);
            if respond_with_file(stream, &path).is_err() {
                // A client that cancelled mid-body closes early; that is not a
                // server fault and must not fail the test.
                continue;
            }
        }
    });
    Origin {
        base_url: format!("http://{addr}"),
        requests,
        handle: Some(handle),
    }
}

/// Reads one request head, then answers it with the file (or a 416).
fn respond_with_file(mut stream: TcpStream, path: &Path) -> std::io::Result<()> {
    let head = read_request_head(&mut stream)?;
    let start = requested_range_start(&head).unwrap_or(0);
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if start > len {
        stream.write_all(
            b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        stream.flush()?;
        return Ok(());
    }
    let body_bytes = len - start;
    let status = if start == 0 {
        "200 OK"
    } else {
        "206 Partial Content"
    };
    let mut headers = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {body_bytes}\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nConnection: close\r\n"
    );
    if start != 0 {
        headers.push_str(&format!(
            "Content-Range: bytes {start}-{}/{len}\r\n",
            len.saturating_sub(1)
        ));
    }
    headers.push_str("\r\n");
    stream.write_all(headers.as_bytes())?;
    file.seek(SeekFrom::Start(start))?;

    let mut buffer = vec![0_u8; SERVE_BLOCK_BYTES];
    let mut remaining = body_bytes;
    while remaining > 0 {
        let want = buffer.len().min(remaining as usize);
        let read = file.read(&mut buffer[..want])?;
        if read == 0 {
            break;
        }
        stream.write_all(&buffer[..read])?;
        remaining -= read as u64;
    }
    stream.flush()?;
    Ok(())
}

/// Reads bytes until the blank line that ends a request head.
fn read_request_head(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut head = Vec::with_capacity(1024);
    let mut byte = [0_u8; 1];
    while head.len() < 64 * 1024 {
        let read = stream.read(&mut byte)?;
        if read == 0 {
            break;
        }
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

/// The `start` of a `Range: bytes=<start>-[end]` request, if there is one.
fn requested_range_start(head: &str) -> Option<u64> {
    for line in head.split("\r\n") {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if !name.eq_ignore_ascii_case("range") {
            continue;
        }
        let spec = value.trim().strip_prefix("bytes=")?;
        let start = spec.split('-').next()?.trim();
        return start.parse().ok();
    }
    None
}

/// Fills the `.part` file with the first `bytes` of `source`, the way an
//` interrupted transfer would leave it.
fn seed_partial(target: &Path, source: &Path, bytes: u64) -> std::io::Result<()> {
    let mut origin = File::open(source)?;
    let mut part = File::create(part_path(target))?;
    let mut buffer = vec![0_u8; SERVE_BLOCK_BYTES];
    let mut left = bytes;
    while left > 0 {
        let want = buffer.len().min(left as usize);
        let read = origin.read(&mut buffer[..want])?;
        if read == 0 {
            break;
        }
        part.write_all(&buffer[..read])?;
        left -= read as u64;
    }
    part.flush()?;
    part.sync_all()?;
    Ok(())
}

/// Compares two files block by block, returning the first offset that differs.
fn first_difference(left: &Path, right: &Path) -> std::io::Result<Option<u64>> {
    let mut a = File::open(left)?;
    let mut b = File::open(right)?;
    let mut buf_a = vec![0_u8; SERVE_BLOCK_BYTES];
    let mut buf_b = vec![0_u8; SERVE_BLOCK_BYTES];
    let mut offset = 0_u64;
    loop {
        let read_a = a.read(&mut buf_a)?;
        let read_b = b.read(&mut buf_b)?;
        if read_a != read_b {
            return Ok(Some(offset + read_a.min(read_b) as u64));
        }
        if read_a == 0 {
            return Ok(None);
        }
        if buf_a[..read_a] != buf_b[..read_b] {
            let at = buf_a[..read_a]
                .iter()
                .zip(buf_b[..read_b].iter())
                .position(|(x, y)| x != y)
                .unwrap_or(0);
            return Ok(Some(offset + at as u64));
        }
        offset += read_a as u64;
    }
}

// ---------------------------------------------------------------------------
// The test
// ---------------------------------------------------------------------------

fn real_model_path() -> Option<PathBuf> {
    for name in ["WC_MODEL_FILE", "WORLDCREATION_MODEL_GGUF"] {
        if let Ok(value) = env::var(name) {
            let path = PathBuf::from(value);
            if path.is_file() {
                return Some(path);
            }
            eprintln!("{name} names {path:?}, which is not a file");
        }
    }
    None
}

fn scratch_dir() -> PathBuf {
    let base = env::var("WC_FETCH_SCRATCH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| env::temp_dir());
    let dir = base.join(format!("wc-real-fetch-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create the scratch directory");
    dir
}

fn human_rate(bytes: u64, elapsed: Duration) -> String {
    if elapsed.is_zero() {
        return String::from("instant");
    }
    format!(
        "{:.1} MiB/s",
        bytes as f64 / 1_048_576.0 / elapsed.as_secs_f64()
    )
}

#[test]
#[ignore = "needs WC_MODEL_FILE and moves half a gigabyte over loopback http"]
fn a_real_half_gigabyte_model_downloads_and_resumes_over_loopback_http() {
    let Some(source) = real_model_path() else {
        eprintln!("skipped: set WC_MODEL_FILE to a real .gguf to run this test");
        return;
    };
    let size = fs::metadata(&source).expect("stat the source model").len();
    assert!(
        size > 100 * 1024 * 1024,
        "this test exists to prove a multi-hundred-megabyte transfer; {size} bytes is too small"
    );
    let source_digest = match env::var("WC_MODEL_SHA256") {
        Ok(pinned) => pinned.trim().to_ascii_lowercase(),
        Err(_) => {
            let measured = hash_file_sha256(&source).expect("hash the source model");
            assert_eq!(measured.size_bytes, size);
            measured.sha256
        }
    };
    let expected = ExpectedModelFile::of_size_and_sha256(size, source_digest.clone());
    let scratch = scratch_dir();
    eprintln!("real-fetch: source {source:?}");
    eprintln!("real-fetch: size {size} bytes, sha256 {source_digest}");

    let fetcher = ModelFetcher::new().expect("build an http client");
    let cancel = CancelToken::new();

    // ---- Phase one: a cold download from byte zero --------------------------
    let one_shot_target = scratch.join("one-shot.gguf");
    let mut origin = serve_file(source.clone(), 1);
    let request = FetchRequest::new(
        origin.url("/model.gguf"),
        &one_shot_target,
        expected.clone(),
    );
    let mut one_shot_samples: Vec<FetchProgress> = Vec::new();
    let started = Instant::now();
    let one_shot = {
        let mut sink = |progress: FetchProgress| one_shot_samples.push(progress);
        fetcher
            .fetch(&request, &cancel, &mut sink)
            .expect("the cold download verifies")
    };
    let wall = started.elapsed();
    origin.finish();
    assert_eq!(origin.requests(), 1);
    let one_shot_elapsed = one_shot.elapsed;
    eprintln!(
        "real-fetch: one-shot {} bytes, transfer {:.1} s ({}), verify {:.1} s, wall {:.1} s",
        one_shot.bytes_transferred,
        one_shot_elapsed.as_secs_f64(),
        human_rate(one_shot.bytes_transferred, one_shot_elapsed),
        one_shot.verify_elapsed.as_secs_f64(),
        wall.as_secs_f64()
    );
    assert_eq!(one_shot.final_size_bytes, size);
    assert_eq!(one_shot.sha256, source_digest);
    assert_eq!(one_shot.resumed_from_bytes, 0);
    assert_eq!(one_shot.bytes_transferred, size);
    assert!(!one_shot.reused_existing_file);
    assert!(one_shot.verify_elapsed > Duration::ZERO);
    assert!(
        !part_path(&one_shot_target).exists(),
        "the install consumes the .part file"
    );

    // ---- Phase two: seed a prefix and resume --------------------------------
    let resumed_target = scratch.join("resumed.gguf");
    seed_partial(&resumed_target, &source, RESUME_PREFIX_BYTES).expect("seed the .part file");
    let seeded = fs::metadata(part_path(&resumed_target))
        .expect("the seeded .part exists")
        .len();
    assert_eq!(seeded, RESUME_PREFIX_BYTES);

    let mut origin = serve_file(source.clone(), 1);
    let request = FetchRequest::new(origin.url("/model.gguf"), &resumed_target, expected.clone());
    let mut resumed_samples: Vec<FetchProgress> = Vec::new();
    let started = Instant::now();
    let resumed = {
        let mut sink = |progress: FetchProgress| resumed_samples.push(progress);
        fetcher
            .fetch(&request, &cancel, &mut sink)
            .expect("the resumed download verifies")
    };
    let resume_wall = started.elapsed();
    origin.finish();
    assert_eq!(origin.requests(), 1);
    eprintln!(
        "real-fetch: resumed from {} bytes, pulled {} bytes, transfer {:.1} s ({}), verify {:.1} s, wall {:.1} s",
        resumed.resumed_from_bytes,
        resumed.bytes_transferred,
        resumed.elapsed.as_secs_f64(),
        human_rate(resumed.bytes_transferred, resumed.elapsed),
        resumed.verify_elapsed.as_secs_f64(),
        resume_wall.as_secs_f64()
    );
    assert_eq!(
        resumed.resumed_from_bytes, RESUME_PREFIX_BYTES,
        "the prefix came from the .part file, not the network"
    );
    assert_eq!(resumed.bytes_transferred, size - RESUME_PREFIX_BYTES);
    assert_eq!(resumed.final_size_bytes, size);
    assert_eq!(resumed.sha256, source_digest);
    assert!(!part_path(&resumed_target).exists());

    // ---- The resumed file is byte-identical to the one-shot file -----------
    let compared_at = Instant::now();
    let difference =
        first_difference(&one_shot_target, &resumed_target).expect("compare the two downloads");
    assert_eq!(
        difference, None,
        "a resumed file must be byte-identical to a one-shot download"
    );
    // And identical to the origin, which is the strongest form of the claim.
    let difference =
        first_difference(&source, &resumed_target).expect("compare against the origin");
    assert_eq!(difference, None, "the download must match the source bytes");
    eprintln!(
        "real-fetch: byte-identical comparison of {} bytes finished in {:.1} s",
        size,
        compared_at.elapsed().as_secs_f64()
    );

    // ---- The progress stream is monotonic and ends at the total --------------
    for (phase, samples) in [
        ("one-shot", &one_shot_samples),
        ("resumed", &resumed_samples),
    ] {
        assert!(!samples.is_empty(), "{phase}: progress was reported");
        let mut previous = 0_u64;
        for sample in samples {
            assert!(
                sample.downloaded_bytes >= previous,
                "{phase}: progress must never go backwards: {previous} then {}",
                sample.downloaded_bytes
            );
            assert_eq!(
                sample.total_bytes,
                Some(size),
                "{phase}: total is the file size"
            );
            previous = sample.downloaded_bytes;
        }
        let last = samples.last().expect("a last sample");
        assert_eq!(
            last.downloaded_bytes, size,
            "{phase}: the last sample is the end"
        );
        assert!(last.is_complete(), "{phase}: the last sample is complete");
        eprintln!(
            "real-fetch: {phase} reported {} progress samples, last {} of {} bytes",
            samples.len(),
            last.downloaded_bytes,
            size
        );
    }
    assert_eq!(
        resumed_samples
            .first()
            .map(|sample| sample.downloaded_bytes),
        Some(RESUME_PREFIX_BYTES),
        "the resumed run's first sample starts where the .part ended"
    );

    let _ = fs::remove_dir_all(&scratch);
}
