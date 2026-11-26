//! 图像与语音生成的协议层（CAP-096）。
//!
//! 和 [`crate::port`] 一样，这里是**业务代码唯一能碰到 HTTP 的地方**：`app-api` 只认
//! [`MediaPort`] 这个 trait，永远看不到 socket、请求体和 base64。
//!
//! 三件事分开：
//!
//! * [`wire`] — 纯函数。把请求变成 JSON，把 JSON 变成字节，把字节认成 PNG 或 MP3。
//! * [`openai`] — socket 半边。超时、取消、状态码分类。
//! * [`config`] — 凭据与端点。只从环境变量读，`Debug` 一律 `<redacted>`。
//!
//! 与文本路径的三处**刻意**不同（它们正对应 CAP-096 的验收项「超时/失败」）：
//!
//! 1. 超时值分开：[`DEFAULT_IMAGE_TIMEOUT_MS`] 与 [`DEFAULT_SPEECH_TIMEOUT_MS`] 都不是
//!    文本的 `crate::llama::DEFAULT_REQUEST_TIMEOUT_MS`。一张图比一次补全慢一个量级，
//!    共用一个上限只会让一边错——要么文本白等，要么图片必死。
//! 2. 回包是字节而不是文本，所以多一种失败：[`MediaError::TooLarge`]。
//! 3. 认格式靠魔数（[`wire::sniff_media_type`]），不靠服务端自报的 `Content-Type`。
//!
//! Determinism note: 这里没有一样东西在 tick 路径上，也**没有任何东西进世界状态**。
//! 资产是派生物，世界状态里将来只允许出现一个 id（本轮一个字段都不加）。

pub mod config;
pub mod error;
pub mod openai;
pub mod wire;

pub use config::{
    API_KEY_ENV_VAR, BASE_URL_ENV_VAR, DEFAULT_IMAGE_MODEL, DEFAULT_SPEECH_MODEL,
    DEFAULT_SPEECH_VOICE, IMAGE_MODEL_ENV_VAR, MediaConfig, PROVIDER_ID, SPEECH_MODEL_ENV_VAR,
};
pub use error::{MediaError, REASON_NOT_CONFIGURED};
pub use openai::OpenAiMediaPort;

use std::collections::BTreeMap;
use std::fmt;

use async_trait::async_trait;

use crate::{CancelToken, Latency};

/// 图像生成的默认超时。
///
/// 3 分钟：一张 1024² 的图在托管端点上通常在 5–30 秒，但排队时会显著更久。文本路径的
/// 20 秒拿来等图，等于每次都判超时。
pub const DEFAULT_IMAGE_TIMEOUT_MS: u64 = 180_000;

/// 语音合成的默认超时。
///
/// 1 分钟：比文本宽松（首字节要等模型把整段音频编完），比图像紧得多（没有扩散采样）。
pub const DEFAULT_SPEECH_TIMEOUT_MS: u64 = 60_000;

/// 请求可以自己要求的超时上限。再长就不该让一个请求占着线程了。
pub const MAX_TIMEOUT_MS: u64 = 600_000;

/// 生成一样东西的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MediaKind {
    /// 角色立绘与场景背景。
    Image,
    /// 台词与旁白的语音。
    Speech,
}

impl MediaKind {
    /// 线上与磁盘上用的词。UI、`details.reason`、目录名都认它。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Speech => "speech",
        }
    }

    /// 解析线上的词。只认这两个词，大小写与首尾空白容忍。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "image" => Some(Self::Image),
            "speech" => Some(Self::Speech),
            _ => None,
        }
    }

    /// 这个 kind 在请求没说超时时用的上限。
    #[must_use]
    pub const fn default_timeout_ms(self) -> u64 {
        match self {
            Self::Image => DEFAULT_IMAGE_TIMEOUT_MS,
            Self::Speech => DEFAULT_SPEECH_TIMEOUT_MS,
        }
    }
}

impl fmt::Display for MediaKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 语音的容器格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioFormat {
    /// `response_format: mp3`，最通用。
    #[default]
    Mp3,
    /// 未压缩，面板里做波形最省事。
    Wav,
    /// Ogg Opus。
    Opus,
    /// 无损。
    Flac,
    /// AAC（m4a 容器）。
    Aac,
}

impl AudioFormat {
    /// 线上的词。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
            Self::Opus => "opus",
            Self::Flac => "flac",
            Self::Aac => "aac",
        }
    }

    /// 解析线上的词。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "mp3" => Some(Self::Mp3),
            "wav" => Some(Self::Wav),
            "opus" => Some(Self::Opus),
            "flac" => Some(Self::Flac),
            "aac" => Some(Self::Aac),
            _ => None,
        }
    }
}

/// 图像请求的可选项。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImageOptions {
    /// `1024x1024` 这样的尺寸；`None` 表示由端点决定。
    pub size: Option<String>,
    /// 覆盖配置里的模型名。
    pub model: Option<String>,
}

/// 语音请求的可选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechOptions {
    /// 音色名；`None` 用 [`DEFAULT_SPEECH_VOICE`]。
    pub voice: Option<String>,
    /// 覆盖配置里的模型名。
    pub model: Option<String>,
    /// 容器格式。
    pub format: AudioFormat,
    /// 语速，千分数（`1000` = 正常）。整数是为了让请求可复现。
    pub speed_milli: Option<u16>,
}

impl Default for SpeechOptions {
    fn default() -> Self {
        Self {
            voice: None,
            model: None,
            format: AudioFormat::Mp3,
            speed_milli: None,
        }
    }
}

/// 一次媒体生成请求。
#[derive(Debug, Clone)]
pub struct MediaRequest {
    /// 调用方的请求标识，日志与响应都带它。
    pub request_id: String,
    /// 要图还是语音。
    pub kind: MediaKind,
    /// 提示词或要念的文本。
    pub prompt: String,
    /// 这个请求愿意等多久；`0` 表示用 [`MediaKind::default_timeout_ms`]。
    pub timeout_ms: u64,
    /// 图像选项（`kind == Image` 时有意义）。
    pub image: Option<ImageOptions>,
    /// 语音选项（`kind == Speech` 时有意义）。
    pub speech: Option<SpeechOptions>,
    /// 透传的元数据（世界 id、角色 id 之类），进日志不进 wire。
    pub metadata: BTreeMap<String, String>,
}

impl MediaRequest {
    /// 一个图像请求。
    #[must_use]
    pub fn image(request_id: impl Into<String>, prompt: impl Into<String>) -> Self {
        Self {
            request_id: request_id.into(),
            kind: MediaKind::Image,
            prompt: prompt.into(),
            timeout_ms: 0,
            image: Some(ImageOptions::default()),
            speech: None,
            metadata: BTreeMap::new(),
        }
    }

    /// 一个语音请求。
    #[must_use]
    pub fn speech(request_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            request_id: request_id.into(),
            kind: MediaKind::Speech,
            prompt: text.into(),
            timeout_ms: 0,
            image: None,
            speech: Some(SpeechOptions::default()),
            metadata: BTreeMap::new(),
        }
    }

    /// 这个请求实际会用到的超时（已套上 [`MAX_TIMEOUT_MS`] 与 kind 的默认值）。
    #[must_use]
    pub fn effective_timeout_ms(&self) -> u64 {
        let requested = if self.timeout_ms == 0 {
            self.kind.default_timeout_ms()
        } else {
            self.timeout_ms
        };
        requested.min(MAX_TIMEOUT_MS)
    }
}

/// 一次生成的结果：字节 + 认出它是什么。
///
/// 仅在本 crate 与 `app-api` 的写盘函数之间传递；`Debug` 刻意不打印字节内容——一行日志
/// 里出现几兆 base64 是另一种事故。
#[derive(Clone)]
pub struct MediaAsset {
    /// 对应请求的标识。
    pub request_id: String,
    /// 要的是图还是语音。
    pub kind: MediaKind,
    /// 由魔数认出来的类型，例如 `image/png`。
    pub media_type: &'static str,
    /// 原始字节。
    pub bytes: Vec<u8>,
    /// 对端自报的模型名（可能没有）。
    pub provider_model: Option<String>,
    /// 各段耗时。
    pub latency: Latency,
}

impl MediaAsset {
    /// 与 [`Self::media_type`] 配套的文件后缀。
    #[must_use]
    pub fn extension(&self) -> &'static str {
        wire::extension_for(self.media_type)
    }

    /// 字节数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// 有没有字节。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl fmt::Debug for MediaAsset {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MediaAsset")
            .field("request_id", &self.request_id)
            .field("kind", &self.kind)
            .field("media_type", &self.media_type)
            .field("bytes", &format_args!("<{} bytes>", self.bytes.len()))
            .field("provider_model", &self.provider_model)
            .field("latency", &self.latency)
            .finish()
    }
}

/// 端点此刻可不可用。
///
/// 这是一次**配置检查**，不是网络探测：`health` 被面板轮询，去花一次图像调用的钱只为
/// 回答「你活着吗」是不划算的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaHealth {
    /// 现在能不能发请求。
    pub ready: bool,
    /// 端点标识（含已 sanitize 的基址）。
    pub provider: Option<String>,
    /// 一句人话。
    pub detail: String,
    /// 「未配置」时是 [`REASON_NOT_CONFIGURED`]，其余为 `None`。
    pub reason: Option<&'static str>,
}

impl MediaHealth {
    /// 端点可用。
    #[must_use]
    pub fn up(detail: impl Into<String>, provider: impl Into<String>) -> Self {
        Self {
            ready: true,
            provider: Some(provider.into()),
            detail: detail.into(),
            reason: None,
        }
    }

    /// 端点没配置：这是「离线」，不是「故障」。
    #[must_use]
    pub fn not_configured(detail: impl Into<String>, provider: impl Into<String>) -> Self {
        Self {
            ready: false,
            provider: Some(provider.into()),
            detail: detail.into(),
            reason: Some(REASON_NOT_CONFIGURED),
        }
    }

    /// 端点在但没有一个可用的客户端（配置之外的失败）。
    #[must_use]
    pub fn down(detail: impl Into<String>) -> Self {
        Self {
            ready: false,
            provider: None,
            detail: detail.into(),
            reason: None,
        }
    }
}

/// 图像与语音的端口。
///
/// 和 [`crate::port::ModelPort`] 同构：调用方拿着一个 trait object，测试注入一个假的，
/// 生产注入 [`OpenAiMediaPort`]。
#[async_trait]
pub trait MediaPort: Send + Sync {
    /// 生成一样东西。
    ///
    /// # Errors
    ///
    /// 端点未配置、超时、被取消、对端非 2xx、回包不合协议、回包过大、认不出格式。
    async fn generate(
        &self,
        request: MediaRequest,
        cancel: CancelToken,
    ) -> Result<MediaAsset, MediaError>;

    /// 端点此刻可不可用（配置检查，不是网络探测）。
    async fn health(&self) -> MediaHealth;
}

#[cfg(test)]
mod tests {
    use super::{
        AudioFormat, DEFAULT_IMAGE_TIMEOUT_MS, DEFAULT_SPEECH_TIMEOUT_MS, MAX_TIMEOUT_MS,
        MediaHealth, MediaKind, MediaRequest, REASON_NOT_CONFIGURED,
    };
    use crate::llama::DEFAULT_REQUEST_TIMEOUT_MS;

    /// 「生成比文本慢」不是一个感觉，是这个 crate 里三个具体的数。
    #[test]
    fn the_media_timeouts_are_separate_from_the_text_one_and_from_each_other() {
        // 前三条是编译期事实：谁把媒体的默认超时调到文本那一档，crate 直接编不过，
        // 不必等有谁想起来跑这条测试。
        const {
            assert!(
                DEFAULT_IMAGE_TIMEOUT_MS > DEFAULT_REQUEST_TIMEOUT_MS,
                "an image request cannot share the text deadline"
            )
        };
        const {
            assert!(
                DEFAULT_SPEECH_TIMEOUT_MS > DEFAULT_REQUEST_TIMEOUT_MS,
                "a speech request cannot share the text deadline"
            )
        };
        const { assert!(MAX_TIMEOUT_MS > DEFAULT_IMAGE_TIMEOUT_MS) };
        assert_ne!(
            DEFAULT_IMAGE_TIMEOUT_MS, DEFAULT_SPEECH_TIMEOUT_MS,
            "the two kinds do not cost the same, so they cannot share a deadline"
        );
        assert_eq!(
            MediaKind::Image.default_timeout_ms(),
            DEFAULT_IMAGE_TIMEOUT_MS
        );
        assert_eq!(
            MediaKind::Speech.default_timeout_ms(),
            DEFAULT_SPEECH_TIMEOUT_MS
        );
    }

    #[test]
    fn a_request_without_a_deadline_gets_its_kinds_default() {
        let image = MediaRequest::image("r", "a portrait");
        assert_eq!(image.timeout_ms, 0);
        assert_eq!(image.effective_timeout_ms(), DEFAULT_IMAGE_TIMEOUT_MS);

        let speech = MediaRequest::speech("r", "hello");
        assert_eq!(speech.effective_timeout_ms(), DEFAULT_SPEECH_TIMEOUT_MS);
    }

    #[test]
    fn a_request_cannot_ask_for_an_unbounded_wait() {
        let mut request = MediaRequest::image("r", "a portrait");
        request.timeout_ms = MAX_TIMEOUT_MS + 1;
        assert_eq!(request.effective_timeout_ms(), MAX_TIMEOUT_MS);

        request.timeout_ms = 5_000;
        assert_eq!(request.effective_timeout_ms(), 5_000);
    }

    #[test]
    fn the_kind_words_round_trip_and_nothing_else_parses() {
        for kind in [MediaKind::Image, MediaKind::Speech] {
            assert_eq!(MediaKind::parse(kind.as_str()), Some(kind));
            assert_eq!(
                MediaKind::parse(&format!(" {} ", kind.as_str())),
                Some(kind)
            );
        }
        assert_eq!(MediaKind::parse("audio"), None);
        assert_eq!(MediaKind::parse(""), None);
        // 磁盘上的目录名就是这两个词。
        assert_eq!(MediaKind::Image.as_str(), "image");
        assert_eq!(MediaKind::Speech.as_str(), "speech");
    }

    #[test]
    fn the_audio_formats_round_trip_and_default_to_mp3() {
        for format in [
            AudioFormat::Mp3,
            AudioFormat::Wav,
            AudioFormat::Opus,
            AudioFormat::Flac,
            AudioFormat::Aac,
        ] {
            assert_eq!(AudioFormat::parse(format.as_str()), Some(format));
        }
        assert_eq!(AudioFormat::default(), AudioFormat::Mp3);
        assert_eq!(AudioFormat::parse("ogg"), None);
    }

    /// 「未配置」带着一个稳定的词，UI 靠它分支，而不是靠字里行间的英文。
    #[test]
    fn the_offline_health_carries_the_reason_word() {
        let health = MediaHealth::not_configured("no endpoint", "openai-compatible-media");
        assert!(!health.ready);
        assert_eq!(health.reason, Some(REASON_NOT_CONFIGURED));
        assert_eq!(REASON_NOT_CONFIGURED, "media_provider_not_configured");

        let up = MediaHealth::up("ready", "openai-compatible-media@https://x.test");
        assert!(up.ready);
        assert_eq!(up.reason, None);

        let down = MediaHealth::down("cannot build a client");
        assert!(!down.ready);
        assert_eq!(
            down.reason, None,
            "a broken client is not the same as an unconfigured one"
        );
    }
}
