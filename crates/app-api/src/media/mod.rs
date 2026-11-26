//! 媒体生成的业务入口（CAP-096「只生成一次」）。
//!
//! # 这一层的事
//!
//! 协议层（[`model_client::media`]）只会「发一次请求、拿回字节」；资产层（[`asset`]）
//! 只会「按请求摘要寻址、落盘、校验」。把它们接起来并保证**同一个请求不重复花钱**，
//! 就是这个模块唯一的职责：
//!
//! 1. 先用请求摘要问一次磁盘（[`MediaPaths::inspect`]）。已经是 [`AssetState::Fresh`]
//!    就直接把记录翻译成返回值——这一次不碰网络，也不碰端口。
//! 2. 不新鲜才交给 [`MediaPort::generate`]。
//! 3. 拿到字节以后由 [`MediaPaths::write`] 落盘；写失败就报错，而不是当成功返回。
//!
//! # 为什么 `block_on`
//!
//! [`MediaPort`] 是 async 的（它内部要 `tokio::select!` 超时与取消），而 app-api 的
//! 调用方（Tauri 命令、测试）是同步的。本 crate 已有的唯一做法是
//! `crates/app-api/src/ai/runtime.rs` 里那个 current-thread runtime + `block_on`；
//! 这里沿用同一个形状，不新开后台 runtime，也不把 async 冒到宿主去。
//!
//! 超时**不由这一层管**：`OpenAiMediaPort::generate` 自己用 `MediaRequest::effective_timeout_ms`
//! 设 deadline，超了返回 [`MediaError::Timeout`]。这一层只负责把那个错误翻译成
//! 冻结的十元错误码。
//!
//! Determinism note: 这里的东西不进世界状态，也没有一样在 tick 路径上；资产是派生物，
//! 重复生成只会命中磁盘，不会改变任何一次模拟的结果。

pub mod asset;

use std::future::Future;
use std::path::Path;

use model_client::CancelToken;
use model_client::media::{
    AudioFormat, ImageOptions, MediaError, MediaHealth, MediaKind, MediaPort, MediaRequest,
    REASON_NOT_CONFIGURED, SpeechOptions,
};
use serde::{Deserialize, Serialize};
use world_domain::WorldId;

use crate::error::{ApiError, ErrorCode};

pub use asset::{AssetRecord, AssetState, MediaPaths, StoredAsset, asset_url, request_digest_hex};
pub use model_client::media::{
    DEFAULT_IMAGE_TIMEOUT_MS, DEFAULT_SPEECH_TIMEOUT_MS, MAX_TIMEOUT_MS, MediaAsset, MediaConfig,
    OpenAiMediaPort,
};

/// 未配置端点时 `details.reason` 的词。
///
/// 直接复用 `model-client` 的常量而不是再抄一遍字面量：两边一旦不一致，前端就会显示
/// 一个永远匹配不上的理由。
pub const REASON_MEDIA_NOT_CONFIGURED: &str = REASON_NOT_CONFIGURED;

/// 生成超时时 `details.reason` 的词。
///
/// 超时映射到 [`ErrorCode::Backpressure`] 而不是 `Internal`：`MediaError::Timeout` 在协议层
/// 是**可重试**的（`is_retryable()` 为真），而十元码里只有 `ModelUnavailable`/`Backpressure`/
/// `StaleRevision`/`ProjectionPayloadTooLarge` 可重试。选 `Backpressure` 让「这一侧说能重试、
/// 那一侧也说能重试」保持一致；选 `Internal` 会得到「协议层说重试、API 层说别重试」的矛盾。
pub const REASON_MEDIA_TIMEOUT: &str = "media_generation_timeout";

/// 端口回了 5xx/429 或传输层出错时用的词。
pub const REASON_MEDIA_UNAVAILABLE: &str = "media_provider_unavailable";

/// 端口明确拒绝了这次请求（4xx）时用的词。
pub const REASON_MEDIA_REJECTED: &str = "media_request_rejected";

/// 回包读不动、认不出、或格式不支持时用的词。
pub const REASON_MEDIA_BAD_PAYLOAD: &str = "media_bad_payload";

/// 回包超过上限时用的词。
pub const REASON_MEDIA_TOO_LARGE: &str = "media_response_too_large";

/// 请求被取消时用的词。
pub const REASON_MEDIA_CANCELLED: &str = "media_generation_cancelled";

/// 请求自己的字段不合法时用的词（种类、提示词、语速、世界 id）。
pub const REASON_MEDIA_BAD_REQUEST: &str = "media_bad_request";

/// 落盘失败时用的词。
pub const REASON_MEDIA_WRITE_FAILED: &str = "media_write_failed";

/// 一个已经落在磁盘上的产物的传输形状。
///
/// `bytes` 是**十进制字符串**：一张图的字节数不会超过 `2^53`，但把 `u64` 直接塞进
/// JSON 会诱使 JS 侧拿它算数，而 `JSON.parse` 在超过 `2^53` 时会静默丢精度。字符串
/// 让「显示」和「计算」分开。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaAssetDto {
    /// `image` 或 `speech`。
    pub kind: String,
    /// 稳定 URL（`worldmedia://...`，不含任何绝对路径）。
    pub url: String,
    /// 请求摘要（文件名，也是缓存键）。
    pub request_digest: String,
    /// 字节的 sha256。
    pub content_digest: String,
    /// 媒体类型（`image/png`、`audio/mpeg` 等）。
    pub media_type: String,
    /// 文件后缀。
    pub extension: String,
    /// 字节数，十进制字符串。
    pub bytes: String,
}

impl MediaAssetDto {
    /// 把落盘结果翻译成传输形状。
    #[must_use]
    pub fn from_stored(kind: MediaKind, stored: &StoredAsset) -> Self {
        Self {
            kind: kind.as_str().to_string(),
            url: stored.url.clone(),
            request_digest: stored.request_digest.clone(),
            content_digest: stored.content_digest.clone(),
            media_type: stored.media_type.clone(),
            extension: stored.extension.clone(),
            bytes: stored.bytes.to_string(),
        }
    }
}

/// 端点此刻能不能真的生成。
///
/// 面板在挂载时读一次，用来决定生成按钮是「生成」还是「未配置」——没有这条信息，
/// 界面就只能让用户点一次、等一次失败，才知道端点没配好。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaStatusDto {
    /// 能不能发请求（配置检查，不是网络探测）。
    pub ready: bool,
    /// 端点标识（基址已 sanitize）。
    pub provider: Option<String>,
    /// 一句人话。
    pub detail: String,
    /// 未配置时是 [`REASON_MEDIA_NOT_CONFIGURED`]。
    pub reason: Option<String>,
}

impl MediaStatusDto {
    /// 从协议层的健康报告翻译。
    #[must_use]
    pub fn from_health(health: &MediaHealth) -> Self {
        Self {
            ready: health.ready,
            provider: health.provider.clone(),
            detail: health.detail.clone(),
            reason: health.reason.map(str::to_string),
        }
    }
}

/// 界面发来的一次生成请求（字段全是 snake_case，与前端 `invoke` 的字典一致）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaGenerateRequest {
    /// 目标世界（十六进制 id）。
    pub world_id: String,
    /// `image` 或 `speech`。
    pub kind: String,
    /// 图像是提示词，语音是要念的文本。
    pub prompt: String,
    /// 图像尺寸（`1024x1024` 之类）；语音忽略。
    #[serde(default)]
    pub size: Option<String>,
    /// 语音音色；图像忽略。
    #[serde(default)]
    pub voice: Option<String>,
    /// 语速，千分之一为单位（`1000` = 1.0 倍）；图像忽略。
    #[serde(default)]
    pub speed_milli: Option<u16>,
    /// 单独指定的超时；0 或缺省走种类的默认值。
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

/// 语速的合法区间（0.1 倍到 4 倍，单位千分之一）。
///
/// `0` 会让对端把 `speed` 当 `0.0` 去算，`>4000` 不在任何端点的取值范围内；两种都该
/// 在发请求之前就拒掉，而不是花一次调用去换一个 400。
pub const SPEED_MILLI_MIN: u16 = 100;
/// 语速上限，见 [`SPEED_MILLI_MIN`]。
pub const SPEED_MILLI_MAX: u16 = 4_000;

impl MediaGenerateRequest {
    /// 把界面形状翻译成协议层请求。
    ///
    /// 这里只做**形状**校验（世界 id、种类、非空提示词、语速区间）；尺寸与音色是否被
    /// 对端接受由对端决定，本层不猜。
    ///
    /// # Errors
    ///
    /// 世界 id 解析失败、种类不认识、提示词为空、语速越界时返回
    /// [`ErrorCode::InvalidArgument`]，`details.reason` 为 [`REASON_MEDIA_BAD_REQUEST`]。
    pub fn parse(
        &self,
        request_id: &str,
        correlation_id: &str,
    ) -> Result<(WorldId, MediaRequest), ApiError> {
        let bad_request = |detail: String| {
            ApiError::invalid_argument(detail, correlation_id).with_details(serde_json::json!({
                "reason": REASON_MEDIA_BAD_REQUEST,
            }))
        };

        let world_id = WorldId::from_hex(&self.world_id)
            .map_err(|error| bad_request(format!("`world_id` is not a world id: {error}")))?;

        let kind = MediaKind::parse(&self.kind).ok_or_else(|| {
            bad_request(format!(
                "`kind` must be `{}` or `{}`, got `{}`",
                MediaKind::Image.as_str(),
                MediaKind::Speech.as_str(),
                self.kind
            ))
        })?;

        if self.prompt.trim().is_empty() {
            return Err(bad_request("`prompt` is empty".to_string()));
        }

        let mut request = match kind {
            MediaKind::Image => MediaRequest::image(request_id.to_string(), self.prompt.clone()),
            MediaKind::Speech => MediaRequest::speech(request_id.to_string(), self.prompt.clone()),
        };
        request.timeout_ms = self.timeout_ms.unwrap_or(0);

        match kind {
            MediaKind::Image => {
                request.image = Some(ImageOptions {
                    size: self.size.clone().filter(|size| !size.trim().is_empty()),
                    model: None,
                });
            }
            MediaKind::Speech => {
                if let Some(speed_milli) = self.speed_milli
                    && !(SPEED_MILLI_MIN..=SPEED_MILLI_MAX).contains(&speed_milli)
                {
                    return Err(bad_request(format!(
                        "`speed_milli` must be within {SPEED_MILLI_MIN}..={SPEED_MILLI_MAX}, got {speed_milli}"
                    )));
                }
                request.speech = Some(SpeechOptions {
                    voice: self.voice.clone().filter(|voice| !voice.trim().is_empty()),
                    model: None,
                    format: AudioFormat::Mp3,
                    speed_milli: self.speed_milli,
                });
            }
        }

        Ok((world_id, request))
    }
}

/// 读端点是否可用。
///
/// # Errors
///
/// 只在本进程起不了 current-thread runtime 时失败（那时什么都做不了，报
/// [`ErrorCode::Internal`]）。
pub fn media_status(
    port: &dyn MediaPort,
    correlation_id: &str,
) -> Result<MediaStatusDto, ApiError> {
    let health = block_on(port.health(), correlation_id)?;
    Ok(MediaStatusDto::from_health(&health))
}

/// 生成一次媒体，并把产物落到世界目录下。
///
/// 同一个请求（提示词、尺寸/音色/语速、超时全一致）第二次调用**不会**再请求端点：
/// 请求摘要命中的是同一个文件，[`MediaPaths::inspect`] 报
/// [`AssetState::Fresh`] 就直接返回磁盘上的那份。
///
/// # Errors
///
/// - 请求字段不合法 → [`ErrorCode::InvalidArgument`] + [`REASON_MEDIA_BAD_REQUEST`]
/// - 端点未配置 → [`ErrorCode::InvalidArgument`] + [`REASON_MEDIA_NOT_CONFIGURED`]
/// - 超时 → [`ErrorCode::Backpressure`] + [`REASON_MEDIA_TIMEOUT`]
/// - 端点 5xx/429 或传输失败 → [`ErrorCode::ModelUnavailable`] + [`REASON_MEDIA_UNAVAILABLE`]
/// - 端点 4xx → [`ErrorCode::InvalidArgument`] + [`REASON_MEDIA_REJECTED`]
/// - 回包读不动/不支持 → [`ErrorCode::Internal`] + [`REASON_MEDIA_BAD_PAYLOAD`]
/// - 回包过大 → [`ErrorCode::InvalidArgument`] + [`REASON_MEDIA_TOO_LARGE`]
/// - 落盘失败 → [`ErrorCode::Internal`] + [`REASON_MEDIA_WRITE_FAILED`]
pub fn generate_media(
    data_dir: &Path,
    world_id: WorldId,
    request: &MediaRequest,
    port: &dyn MediaPort,
    correlation_id: &str,
) -> Result<StoredAsset, ApiError> {
    let paths = MediaPaths::under_data_dir(data_dir, world_id);
    let request_digest = request_digest_hex(request);

    // 先问磁盘：命中就不花钱。`Mismatched` / `Unrecorded` 都当作「不能用」，重新生成
    // 并用 `write` 覆盖——半截的文件不该被当成图。
    if let AssetState::Fresh(record) = paths.inspect(request.kind, &request_digest) {
        return Ok(stored_from_record(
            world_id,
            request.kind,
            &paths,
            request_digest,
            record,
        ));
    }

    let asset = block_on(
        port.generate(request.clone(), CancelToken::new()),
        correlation_id,
    )?
    .map_err(|error| media_error(error, correlation_id))?;

    paths.write(world_id, request, &asset).map_err(|error| {
        ApiError::internal(
            format!("cannot store the generated media: {error}"),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_MEDIA_WRITE_FAILED }))
    })
}

/// 把一条侧车记录还原成「刚写下去」的形状。
///
/// 命中的是磁盘，所以这里不重算内容摘要（`inspect` 已经算过一遍并核对过）；URL 与路径
/// 都是纯函数，与当初写入时得到的是同一个字符串。
fn stored_from_record(
    world_id: WorldId,
    kind: MediaKind,
    paths: &MediaPaths,
    request_digest: String,
    record: AssetRecord,
) -> StoredAsset {
    StoredAsset {
        url: asset_url(world_id, kind, &request_digest, &record.extension),
        path: paths.file(kind, &request_digest, &record.extension),
        request_digest,
        content_digest: record.content_digest,
        bytes: record.bytes,
        media_type: record.media_type,
        extension: record.extension,
    }
}

/// 把协议层的失败翻译进冻结的十元错误码。
///
/// 对应关系与理由：见 [`generate_media`] 的错误段与各 `REASON_MEDIA_*` 常量的注释。
/// 唯一硬约束是**不许新增错误码**，所以每一种失败都必须落进已有的十个里。
fn media_error(error: MediaError, correlation_id: &str) -> ApiError {
    let (code, reason) = match &error {
        MediaError::NotConfigured { .. } => {
            (ErrorCode::InvalidArgument, REASON_MEDIA_NOT_CONFIGURED)
        }
        MediaError::Timeout { .. } => (ErrorCode::Backpressure, REASON_MEDIA_TIMEOUT),
        MediaError::Cancelled => (ErrorCode::Internal, REASON_MEDIA_CANCELLED),
        MediaError::Http { status, .. } if *status == 429 || *status >= 500 => {
            (ErrorCode::ModelUnavailable, REASON_MEDIA_UNAVAILABLE)
        }
        MediaError::Http { .. } => (ErrorCode::InvalidArgument, REASON_MEDIA_REJECTED),
        MediaError::Io { .. } => (ErrorCode::ModelUnavailable, REASON_MEDIA_UNAVAILABLE),
        MediaError::BadResponse { .. } | MediaError::UnsupportedMedia { .. } => {
            (ErrorCode::Internal, REASON_MEDIA_BAD_PAYLOAD)
        }
        MediaError::TooLarge { .. } => (ErrorCode::InvalidArgument, REASON_MEDIA_TOO_LARGE),
    };

    let mut details = serde_json::json!({
        "reason": reason,
        "media_error": error.code(),
        "retryable": error.is_retryable(),
    });
    match &error {
        MediaError::TooLarge {
            limit_bytes,
            got_bytes,
        } => {
            details["limit_bytes"] = serde_json::json!(limit_bytes);
            details["got_bytes"] = serde_json::json!(got_bytes);
        }
        MediaError::Timeout { limit_ms } => {
            details["limit_ms"] = serde_json::json!(limit_ms);
        }
        MediaError::Http { status, .. } => {
            details["status"] = serde_json::json!(status);
        }
        _ => {}
    }

    ApiError::new(code, error.describe(), correlation_id).with_details(details)
}

/// 在 current-thread runtime 上跑一个 future。
///
/// 与 `crates/app-api/src/ai/runtime.rs` 同构：不缓存 runtime、不起后台线程，跑完就扔。
/// 生成一次媒体本来就是「一次调用等一次结果」，没有并发可言。
fn block_on<F>(future: F, correlation_id: &str) -> Result<F::Output, ApiError>
where
    F: Future,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| {
            ApiError::internal(
                format!("cannot start the media runtime: {error}"),
                correlation_id,
            )
        })?;
    Ok(runtime.block_on(future))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_of(kind: &str, prompt: &str) -> MediaGenerateRequest {
        MediaGenerateRequest {
            world_id: "00112233445566778899aabbccddeeff".to_string(),
            kind: kind.to_string(),
            prompt: prompt.to_string(),
            size: None,
            voice: None,
            speed_milli: None,
            timeout_ms: None,
        }
    }

    #[test]
    fn a_speech_request_carries_voice_and_speed() {
        let mut wire = request_of("speech", "开场白");
        wire.voice = Some("alloy".to_string());
        wire.speed_milli = Some(1_250);
        let (_, request) = wire.parse("r-1", "c-1").expect("parse the speech request");
        let speech = request.speech.expect("speech options");
        assert_eq!(speech.voice.as_deref(), Some("alloy"));
        assert_eq!(speech.speed_milli, Some(1_250));
        assert_eq!(speech.format, AudioFormat::Mp3);
        assert_eq!(request.kind, MediaKind::Speech);
        assert!(request.image.is_none());
    }

    #[test]
    fn an_image_request_carries_its_size() {
        let mut wire = request_of("image", "雾港的黄昏");
        wire.size = Some("1024x1024".to_string());
        let (_, request) = wire.parse("r-2", "c-2").expect("parse the image request");
        let image = request.image.expect("image options");
        assert_eq!(image.size.as_deref(), Some("1024x1024"));
        assert_eq!(request.kind, MediaKind::Image);
        assert!(request.speech.is_none());
    }

    #[test]
    fn an_empty_prompt_is_refused_before_any_call() {
        let error = request_of("image", "   ")
            .parse("r-3", "c-3")
            .expect_err("refuse it");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.expect("details")["reason"],
            REASON_MEDIA_BAD_REQUEST
        );
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        let error = request_of("video", "x")
            .parse("r-4", "c-4")
            .expect_err("refuse it");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
    }

    #[test]
    fn a_speed_outside_the_range_is_refused() {
        let mut wire = request_of("speech", "开场白");
        wire.speed_milli = Some(0);
        assert!(wire.parse("r-5", "c-5").is_err());
        wire.speed_milli = Some(SPEED_MILLI_MAX + 1);
        assert!(wire.parse("r-5", "c-5").is_err());
        wire.speed_milli = Some(SPEED_MILLI_MAX);
        assert!(wire.parse("r-5", "c-5").is_ok());
    }

    #[test]
    fn a_bad_world_id_is_refused() {
        let mut wire = request_of("image", "x");
        wire.world_id = "not-a-world".to_string();
        assert!(wire.parse("r-6", "c-6").is_err());
    }

    #[test]
    fn a_timeout_is_mapped_to_backpressure_with_its_own_reason() {
        let error = media_error(MediaError::Timeout { limit_ms: 1_000 }, "c-7");
        assert_eq!(error.code, ErrorCode::Backpressure);
        assert!(error.code.is_retryable());
        let details = error.details.expect("details");
        assert_eq!(details["reason"], REASON_MEDIA_TIMEOUT);
        assert_eq!(details["limit_ms"], 1_000);
    }

    #[test]
    fn an_unconfigured_endpoint_keeps_the_shared_reason_word() {
        let error = media_error(
            MediaError::NotConfigured {
                detail: "no api key".to_string(),
            },
            "c-8",
        );
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.expect("details")["reason"],
            REASON_MEDIA_NOT_CONFIGURED
        );
    }

    #[test]
    fn a_server_fault_is_retryable_but_a_client_fault_is_not() {
        let server = media_error(
            MediaError::Http {
                status: 503,
                detail: "overloaded".to_string(),
            },
            "c-9",
        );
        assert_eq!(server.code, ErrorCode::ModelUnavailable);
        assert!(server.code.is_retryable());

        let client = media_error(
            MediaError::Http {
                status: 400,
                detail: "bad size".to_string(),
            },
            "c-10",
        );
        assert_eq!(client.code, ErrorCode::InvalidArgument);
        assert!(!client.code.is_retryable());
    }

    #[test]
    fn an_oversized_payload_is_refused_with_its_limit() {
        let error = media_error(
            MediaError::TooLarge {
                limit_bytes: 10,
                got_bytes: 11,
            },
            "c-11",
        );
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        let details = error.details.expect("details");
        assert_eq!(details["reason"], REASON_MEDIA_TOO_LARGE);
        assert_eq!(details["limit_bytes"], 10);
    }

    /// 冻结的十个 wire 字符串。抄在这里是为了让「不许新增错误码」这条约束有一条能
    /// 在本模块自己跑的断言，而不是只靠 `error.rs` 里的冻结测试。
    const FROZEN_CODES: [&str; 10] = [
        "INVALID_ARGUMENT",
        "PERMISSION_DENIED",
        "STALE_PROPOSAL",
        "MODEL_UNAVAILABLE",
        "BACKPRESSURE",
        "SNAPSHOT_CORRUPT",
        "STALE_REVISION",
        "SNAPSHOT_VERSION_UNSUPPORTED",
        "PROJECTION_PAYLOAD_TOO_LARGE",
        "INTERNAL",
    ];

    #[test]
    fn every_media_failure_lands_inside_the_frozen_ten() {
        // 冻结集只有十个码；新增一种失败也必须落进去。这里把每种 MediaError 都过一遍，
        // 断言的只是「映射不 panic 且码在闭集内」。
        let samples = [
            MediaError::NotConfigured {
                detail: String::new(),
            },
            MediaError::Timeout { limit_ms: 1 },
            MediaError::Cancelled,
            MediaError::BadResponse {
                detail: String::new(),
            },
            MediaError::Http {
                status: 418,
                detail: String::new(),
            },
            MediaError::Io {
                detail: String::new(),
            },
            MediaError::TooLarge {
                limit_bytes: 1,
                got_bytes: 2,
            },
            MediaError::UnsupportedMedia {
                detail: String::new(),
            },
        ];
        for sample in samples {
            let error = media_error(sample, "c-12");
            assert!(
                FROZEN_CODES.contains(&error.code.as_str()),
                "{} is not in the frozen set",
                error.code.as_str()
            );
        }
    }
}
