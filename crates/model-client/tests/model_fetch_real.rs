//! 通过回环 HTTP 对一个真实的、数百兆字节的模型文件做端到端下载，包括断点续传。
//!
//! 该测试标有 `#[ignore]`，因为它需要一个并不在仓库中的模型文件，而且它要
//! 经回环接口搬运半个 GB 的数据：常规的 `cargo test` 运行必须保持快速，
//! 且不得依赖开发者磁盘上恰好存在的文件。请显式运行它：
//!
//! ```text
//! $env:WC_MODEL_FILE='<legacy-repo>\apps\desktop\models\draft\_disabled_incompatible_Qwen3.5-0.8B-Q4_K_M.gguf'
//! cargo test -p model-client --test model_fetch_real -- --ignored --nocapture
//! ```
//!
//! `WC_MODEL_FILE`（或 `WORLDCREATION_MODEL_GGUF`）指定要提供的文件。
//! `WC_MODEL_SHA256` 可用于固定期望的摘要；若未设置，则从源文件实测摘要，
//! 这同时也是测试所报告的值。临时目录默认使用系统临时目录，可通过
//! `WC_FETCH_SCRATCH` 指向更宽敞的卷。
//!
//! 这个假源是一个普通的 `TcpListener`：它在应答前会先读完整个请求头
//! （在 Windows 上，若有未读字节挂起就关闭套接字会中断连接，从而丢失响应），
//! 并以固定大小的块从磁盘流式读取文件，因此测试本身也不会把模型读进内存。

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

/// 假源流式发送时使用的块大小。
const SERVE_BLOCK_BYTES: usize = 256 * 1024;

/// 第二阶段假装已经拥有的文件字节数。大到足以证明续传路径覆盖多个块，
/// 小到填充它是瞬时的。
const RESUME_PREFIX_BYTES: u64 = 8 * 1024 * 1024;

// ---------------------------------------------------------------------------
// 假源
// ---------------------------------------------------------------------------

/// 一个回环 HTTP 源，提供单个文件，可选地遵循 `Range`。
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
        // 当已接受的连接耗尽或监听器随之被丢弃时，线程即退出；
        // 进行 join 可避免测试把线程泄漏到下一个测试中。
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// 启动一个源，为 `connections` 次请求提供 `path`。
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
                // 在响应体中途取消的客户端会提前关闭连接；这不是服务端的
                // 问题，不得让测试失败。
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

/// 读取一个请求头，然后用文件（或 416）应答它。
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

/// 读取字节，直到结束请求头的空行为止。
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

/// 若存在，返回 `Range: bytes=<start>-[end]` 请求的 `start`。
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

/// 用 `source` 的前 `bytes` 个字节填充 `.part` 文件，
/// 就像一次被中断的传输所留下的样子。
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

/// 逐块比较两个文件，返回第一个出现差异的偏移量。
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
// 测试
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

    // ---- 阶段一：从字节零开始的冷下载 --------------------------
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

    // ---- 阶段二：填充前缀并续传 --------------------------------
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

    // ---- 续传得到的文件与一次性下载的文件逐字节相同 -----------
    let compared_at = Instant::now();
    let difference =
        first_difference(&one_shot_target, &resumed_target).expect("compare the two downloads");
    assert_eq!(
        difference, None,
        "a resumed file must be byte-identical to a one-shot download"
    );
    // 并且与源文件也相同，这是该断言最强的形式。
    let difference =
        first_difference(&source, &resumed_target).expect("compare against the origin");
    assert_eq!(difference, None, "the download must match the source bytes");
    eprintln!(
        "real-fetch: byte-identical comparison of {} bytes finished in {:.1} s",
        size,
        compared_at.elapsed().as_secs_f64()
    );

    // ---- 进度流单调递增，并以总量结束 --------------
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
