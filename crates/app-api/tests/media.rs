//! CAP-096 的接线测试：媒体只生成一次，失败不留垃圾，错误落进冻结的十元码。
//!
//! 端口是自己写的桩：这一层要证明的是「app-api 怎么用端口」，不是「端口怎么说话」。
//! 端口自己的超时/取消/坏包由 `crates/model-client/tests/media_transport.rs` 管。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use app_api::media::{
    MediaAssetDto, MediaPaths, REASON_MEDIA_NOT_CONFIGURED, REASON_MEDIA_TIMEOUT,
    REASON_MEDIA_TOO_LARGE, generate_media, media_status, request_digest_hex,
};
use app_api::{ApiError, ErrorCode};
use async_trait::async_trait;
use model_client::CancelToken;
use model_client::Latency;
use model_client::media::{
    MediaAsset, MediaError, MediaHealth, MediaKind, MediaPort, MediaRequest, REASON_NOT_CONFIGURED,
    SpeechOptions,
};
use world_domain::WorldId;

/// 一个自删的临时数据目录（本文件自带，不跨文件共享）。
///
/// 名字带标签、进程 id 和计数器：并行跑测试时两个二进制不会撞同一个目录，
/// 失败后留下的目录也能看出是哪个测试的。
struct TempDataDir {
    path: PathBuf,
}

impl TempDataDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-media-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create the temporary data dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// 一个最小可用的 PNG 头：够让「字节非空且不是文本」这类断言有意义。
const PNG_HEAD: &[u8] = b"\x89PNG\r\n\x1a\n";

/// 桩端点的行为。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Behaviour {
    /// 正常返回一张假图（或一段假音频）。
    Success,
    /// 端点没配好。
    NotConfigured,
    /// 超时。
    Timeout,
    /// 回包读不动。
    BadResponse,
    /// 回包超过上限。
    TooLarge,
}

/// 自己写的 [`MediaPort`] 桩。
///
/// 记调用次数是这一组测试的核心：断言「第二次没有花钱」只能靠计数。
struct StubPort {
    behaviour: Behaviour,
    calls: AtomicUsize,
}

impl StubPort {
    fn new(behaviour: Behaviour) -> Self {
        Self {
            behaviour,
            calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn asset_for(request: &MediaRequest) -> MediaAsset {
        let (media_type, bytes) = match request.kind {
            MediaKind::Image => ("image/png", PNG_HEAD.to_vec()),
            MediaKind::Speech => ("audio/mpeg", vec![0xFF, 0xFB, 0x90, 0x64]),
        };
        MediaAsset {
            request_id: request.request_id.clone(),
            kind: request.kind,
            media_type,
            bytes,
            provider_model: Some("stub-model".to_string()),
            latency: Latency {
                enqueue_ms: 0,
                ttft_ms: 1,
                total_ms: 2,
            },
        }
    }
}

#[async_trait]
impl MediaPort for StubPort {
    async fn generate(
        &self,
        request: MediaRequest,
        _cancel: CancelToken,
    ) -> Result<MediaAsset, MediaError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match self.behaviour {
            Behaviour::Success => Ok(Self::asset_for(&request)),
            Behaviour::NotConfigured => Err(MediaError::NotConfigured {
                detail: "no api key".to_string(),
            }),
            Behaviour::Timeout => Err(MediaError::Timeout { limit_ms: 1_000 }),
            Behaviour::BadResponse => Err(MediaError::BadResponse {
                detail: "the payload is not an image".to_string(),
            }),
            Behaviour::TooLarge => Err(MediaError::TooLarge {
                limit_bytes: 4,
                got_bytes: 5,
            }),
        }
    }

    async fn health(&self) -> MediaHealth {
        match self.behaviour {
            Behaviour::NotConfigured => {
                MediaHealth::not_configured("no api key", "stub://endpoint")
            }
            Behaviour::Success => MediaHealth::up("ready", "stub://endpoint"),
            _ => MediaHealth::down("the stub is set to fail"),
        }
    }
}

/// 一个固定的世界 id，取十六进制是因为命令边界就是这么传的。
fn world_id() -> WorldId {
    WorldId::from_hex("00112233445566778899aabbccddeeff").expect("a valid world id")
}

fn image_request(prompt: &str) -> MediaRequest {
    MediaRequest::image("r-1", prompt)
}

fn speech_request(text: &str) -> MediaRequest {
    let mut request = MediaRequest::speech("r-2", text);
    request.speech = Some(SpeechOptions {
        speed_milli: Some(1_000),
        ..SpeechOptions::default()
    });
    request
}

/// 世界媒体目录下的所有文件（递归），用来断言「失败没留下东西」。
fn files_under(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    if !root.exists() {
        return found;
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.push(path.display().to_string());
            }
        }
    }
    found.sort();
    found
}

#[test]
fn a_second_identical_request_is_served_from_disk() {
    let data_dir = TempDataDir::new("media-once");
    let port = StubPort::new(Behaviour::Success);
    let request = image_request("雾港的黄昏，木栈道上有人背着灯");

    let first = generate_media(data_dir.path(), world_id(), &request, &port, "c-1")
        .expect("the first generation succeeds");
    let second = generate_media(data_dir.path(), world_id(), &request, &port, "c-2")
        .expect("the second call reads the disk");

    assert_eq!(port.calls(), 1, "the port must be asked exactly once");
    assert_eq!(first, second, "the same request must address the same file");
    assert!(first.path.exists(), "the asset must still be on disk");
}

#[test]
fn a_failed_generation_leaves_no_half_file_and_no_record() {
    let data_dir = TempDataDir::new("media-failure");
    let port = StubPort::new(Behaviour::BadResponse);
    let request = image_request("一张不会成功的图");
    let paths = MediaPaths::under_data_dir(data_dir.path(), world_id());

    let error = generate_media(data_dir.path(), world_id(), &request, &port, "c-3")
        .expect_err("a bad payload must not be reported as success");

    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(port.calls(), 1);
    assert!(
        files_under(paths.root()).is_empty(),
        "a failed generation must not leave files behind: {:?}",
        files_under(paths.root())
    );

    let digest = request_digest_hex(&request);
    assert!(!paths.inspect(MediaKind::Image, &digest).is_fresh());
}

#[test]
fn an_unconfigured_endpoint_uses_the_shared_reason_word() {
    let data_dir = TempDataDir::new("media-unconfigured");
    let port = StubPort::new(Behaviour::NotConfigured);
    let request = speech_request("这一句不会被念出来");

    let error = generate_media(data_dir.path(), world_id(), &request, &port, "c-4")
        .expect_err("an unconfigured endpoint must fail");

    assert_eq!(error.code, ErrorCode::InvalidArgument);
    let details = error.details.expect("the failure carries details");
    assert_eq!(details["reason"], REASON_MEDIA_NOT_CONFIGURED);
    // 前端的词表与协议层共用同一个字面量，改一边就会在这里断掉。
    assert_eq!(REASON_MEDIA_NOT_CONFIGURED, REASON_NOT_CONFIGURED);
    assert_eq!(error.correlation_id, "c-4");
}

#[test]
fn the_url_never_contains_an_absolute_path() {
    let data_dir = TempDataDir::new("media-url");
    let port = StubPort::new(Behaviour::Success);
    let request = image_request("URL 里不能出现盘符");

    let stored = generate_media(data_dir.path(), world_id(), &request, &port, "c-5")
        .expect("the generation succeeds");

    assert!(
        stored.url.starts_with("worldmedia://"),
        "unexpected scheme: {}",
        stored.url
    );
    assert!(
        !stored.url.contains(&data_dir.path().display().to_string()),
        "the url must not leak the data directory: {}",
        stored.url
    );
    assert!(
        !stored.url.contains(":\\") && !stored.url.contains("\\\\"),
        "the url must not carry a windows path: {}",
        stored.url
    );
    // 磁盘路径仍然是真的、绝对的——只是不进 URL。
    assert!(stored.path.is_absolute());
}

#[test]
fn the_asset_lands_under_the_world_directory() {
    let data_dir = TempDataDir::new("media-layout");
    let port = StubPort::new(Behaviour::Success);
    let request = speech_request("开场白：雾散了。");

    let stored = generate_media(data_dir.path(), world_id(), &request, &port, "c-6")
        .expect("the generation succeeds");

    assert!(
        stored.path.starts_with(data_dir.path()),
        "the asset must live inside the data dir: {}",
        stored.path.display()
    );
    let text = stored.path.display().to_string();
    assert!(text.contains(&world_id().to_hex()), "{text}");
    assert!(text.contains("artifacts"), "{text}");
    assert!(text.contains("media"), "{text}");
    assert!(text.contains("speech"), "{text}");
    assert!(
        text.ends_with(&format!("{}.mp3", stored.request_digest)),
        "{text}"
    );
    assert_eq!(stored.bytes, 4);
    assert_eq!(stored.extension, "mp3");
}

#[test]
fn a_damaged_asset_is_generated_again_instead_of_being_reused() {
    let data_dir = TempDataDir::new("media-damaged");
    let port = StubPort::new(Behaviour::Success);
    let request = image_request("被改坏的图");

    let first = generate_media(data_dir.path(), world_id(), &request, &port, "c-7")
        .expect("the first generation succeeds");
    // 模拟写到一半：文件还在，字节对不上记录。
    std::fs::write(&first.path, b"not a png any more").expect("damage the asset on purpose");

    let second = generate_media(data_dir.path(), world_id(), &request, &port, "c-8")
        .expect("the second generation repairs it");

    assert_eq!(port.calls(), 2, "a damaged asset must be regenerated");
    assert_eq!(second.content_digest, first.content_digest);
    let bytes = std::fs::read(&second.path).expect("the repaired bytes are readable");
    assert_eq!(bytes, PNG_HEAD);
}

#[test]
fn a_timeout_maps_to_backpressure_with_its_own_reason() {
    let data_dir = TempDataDir::new("media-timeout");
    let port = StubPort::new(Behaviour::Timeout);
    let request = image_request("一次等不到结果的生成");

    let error: ApiError = generate_media(data_dir.path(), world_id(), &request, &port, "c-9")
        .expect_err("a timeout must fail");

    assert_eq!(error.code, ErrorCode::Backpressure);
    assert!(
        error.code.is_retryable(),
        "a timeout is retryable on both sides"
    );
    assert_eq!(
        error.details.expect("details")["reason"],
        REASON_MEDIA_TIMEOUT
    );
}

#[test]
fn an_oversized_payload_is_refused_before_anything_is_written() {
    let data_dir = TempDataDir::new("media-too-large");
    let port = StubPort::new(Behaviour::TooLarge);
    let request = image_request("太大的回包");
    let paths = MediaPaths::under_data_dir(data_dir.path(), world_id());

    let error = generate_media(data_dir.path(), world_id(), &request, &port, "c-10")
        .expect_err("an oversized payload must fail");

    assert_eq!(error.code, ErrorCode::InvalidArgument);
    let details = error.details.expect("details");
    assert_eq!(details["reason"], REASON_MEDIA_TOO_LARGE);
    assert_eq!(details["got_bytes"], 5);
    assert!(files_under(paths.root()).is_empty());
}

#[test]
fn the_status_command_reports_an_unconfigured_endpoint() {
    let port = StubPort::new(Behaviour::NotConfigured);

    let status = media_status(&port, "c-11").expect("reading the status cannot fail here");

    assert!(!status.ready, "an unconfigured endpoint is not ready");
    assert_eq!(status.reason.as_deref(), Some(REASON_NOT_CONFIGURED));
    assert_eq!(port.calls(), 0, "a status read must not spend a generation");
}

#[test]
fn the_dto_reports_bytes_as_a_decimal_string() {
    let data_dir = TempDataDir::new("media-dto");
    let port = StubPort::new(Behaviour::Success);
    let request = image_request("DTO 形状");

    let stored = generate_media(data_dir.path(), world_id(), &request, &port, "c-12")
        .expect("the generation succeeds");
    let dto = MediaAssetDto::from_stored(MediaKind::Image, &stored);

    assert_eq!(dto.kind, "image");
    assert_eq!(dto.extension, "png");
    assert_eq!(dto.media_type, "image/png");
    assert_eq!(dto.bytes, stored.bytes.to_string());
    assert!(dto.bytes.parse::<u64>().is_ok());
    assert_eq!(dto.url, stored.url);
    // 传输形状是 snake_case：前端直接读这几个键。
    let json = serde_json::to_value(&dto).expect("the DTO serialises");
    for key in [
        "kind",
        "url",
        "request_digest",
        "content_digest",
        "media_type",
        "extension",
        "bytes",
    ] {
        assert!(json.get(key).is_some(), "the DTO must carry `{key}`");
    }
}
