//! 一个 OpenAI 兼容媒体端点的 [`MediaPort`] 实现。
//!
//! 结构照抄 `crate::anthropic` 那一份，因为它已经被这个仓库的评审验过一遍：
//!
//! * **构造永不失败**。缺凭据、基址不合法、`reqwest::Client` 建不起来，都先存起来，
//!   等到 `health()` / `generate()` 时按顺序报出**第一个真实原因**。构造时 `panic`
//!   会让宿主在启动阶段崩掉，而那只缺一个环境变量。
//! * **`health()` 是配置检查，不是网络探测**。面板会轮询它；为了回答「你活着吗」
//!   花一次图像调用的钱是不划算的，而且真的发一次请求还会把「没配好」和「网络慢」
//!   混成一件事。
//! * **`biased` 的 `select!`**。取消优先于超时：一次被取消的调用必须报成取消，
//!   而不是报成「模型病了」。
//!
//! 与文本路径的两处不同：超时按 kind 取（[`crate::media::MediaKind::default_timeout_ms`]），
//! 以及回包是**字节**，所以多一条「超过上限」的失败。

use std::time::{Duration, Instant};

use async_trait::async_trait;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use tokio::time::timeout as deadline;

use crate::llama::wait_for_cancel;
use crate::media::wire;
use crate::types::Latency;
use crate::{CancelToken, MediaAsset, MediaConfig, MediaError, MediaHealth, MediaKind, MediaPort};

/// 建连超时。和文本路径同值：握手慢到这个程度就不是「生成慢」，是网络坏了。
pub const CONNECT_TIMEOUT_MS: u64 = 2_000;

/// `config_id` 与 `provider` 共用的前缀。
pub const PROVIDER_PREFIX: &str = "openai-media@";

/// 一个能生成图像与语音的端口。
pub struct OpenAiMediaPort {
    /// 已 sanitize 的配置；凭据只在里面，`Debug` 是手写的。
    config: MediaConfig,
    /// 读回包时用来抹凭据；与 `config.api_key()` 同源。
    secret: Option<String>,
    /// 建客户端失败的原因。建不起来的客户端不 panic，存着它。
    client: Result<reqwest::Client, String>,
    /// 调用方给的超时上限（比 kind 默认更紧时生效）。
    timeout_cap_ms: Option<u64>,
}

impl std::fmt::Debug for OpenAiMediaPort {
    /// 手写：`reqwest::Client` 的 `Debug` 很吵，而且这里任何一个字段都不该带出凭据。
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpenAiMediaPort")
            .field("config", &self.config)
            .field("secret", &self.secret.as_ref().map(|_| "<redacted>"))
            .field("client", &self.client.as_ref().map(|_| "reqwest::Client"))
            .field("timeout_cap_ms", &self.timeout_cap_ms)
            .finish()
    }
}

impl OpenAiMediaPort {
    /// 从一份配置建端口。永不失败。
    #[must_use]
    pub fn new(config: MediaConfig) -> Self {
        let secret = config.api_key().map(str::to_string);
        let client = build_client();
        Self {
            config,
            secret,
            client,
            timeout_cap_ms: None,
        }
    }

    /// 从进程环境建端口。凭据的唯一读取路径在 [`MediaConfig::from_env`]。
    #[must_use]
    pub fn from_env() -> Self {
        Self::new(MediaConfig::from_env())
    }

    /// 把超时上限收紧到 `ms`（只收紧，不放宽）。
    ///
    /// 房间里的宿主可以让一次 UI 操作比 kind 默认更急，但不该让一个请求无限期占着线程。
    #[must_use]
    pub fn with_timeout(mut self, ms: u64) -> Self {
        if ms > 0 {
            self.timeout_cap_ms = Some(ms);
        }
        self
    }

    /// 这份配置背后的基址（已 sanitize），给日志与 `health` 用。
    #[must_use]
    pub fn provider(&self) -> String {
        wire::describe_provider(&self.config)
    }

    /// 报告用：这个端口有没有凭据。只暴露布尔，没有取明文的 getter。
    #[must_use]
    pub fn has_api_key(&self) -> bool {
        self.secret.is_some()
    }

    /// 配置齐备吗；齐备返回 `Ok`，否则返回第一个真实原因。
    fn ready(&self) -> Result<&reqwest::Client, MediaError> {
        // 顺序是刻意的：先说「缺什么配置」，再说「客户端建不起来」。反过来会让一个只
        // 缺环境变量的进程报出一条 reqwest 的内部错误。
        if let Some(complaint) = self.config.missing() {
            return Err(MediaError::NotConfigured { detail: complaint });
        }
        match &self.client {
            Ok(client) => Ok(client),
            Err(detail) => Err(MediaError::Io {
                detail: format!("cannot build an http client for the media endpoint: {detail}"),
            }),
        }
    }

    /// 这个请求实际会用的超时。
    fn limit_ms(&self, request_timeout_ms: u64) -> u64 {
        match self.timeout_cap_ms {
            Some(cap) => request_timeout_ms.min(cap),
            None => request_timeout_ms,
        }
    }

    /// 端点 URL，按 kind 选。
    fn url_for(&self, kind: MediaKind) -> Result<String, MediaError> {
        let url = match kind {
            MediaKind::Image => self.config.images_url(),
            MediaKind::Speech => self.config.speech_url(),
        };
        url.ok_or_else(|| MediaError::NotConfigured {
            detail: self
                .config
                .missing()
                .unwrap_or_else(|| "no media endpoint is configured".to_string()),
        })
    }

    /// 请求体，按 kind 选。
    fn body_for(&self, request: &crate::MediaRequest) -> serde_json::Value {
        match request.kind {
            MediaKind::Image => wire::build_image_body(request, &self.config),
            MediaKind::Speech => wire::build_speech_body(request, &self.config),
        }
    }

    /// 一次完整的交换：建请求、发、读回包、分类。
    ///
    /// 整个函数体在调用方被一个 deadline 包着，所以这里不需要自己算剩余时间。
    async fn exchange(
        &self,
        client: &reqwest::Client,
        request: &crate::MediaRequest,
    ) -> Result<MediaAsset, MediaError> {
        let url = self.url_for(request.kind)?;
        let body = self.body_for(request);
        let started = Instant::now();

        let mut builder = client
            .post(&url)
            .header(CONTENT_TYPE, "application/json")
            .json(&body);
        if let Some(secret) = self.config.api_key() {
            // 凭据只在 header 里，不进 URL、不进 body、不进日志。
            builder = builder.header(AUTHORIZATION, format!("Bearer {secret}"));
        }

        let response = builder.send().await.map_err(|error| {
            // reqwest 的错误文本里只有 URL 与 io 原因；凭据在 header 里，不会出现在其中。
            map_send_error(&error, &url)
        })?;
        let ttft_ms = as_millis(started.elapsed());

        let status = response.status();
        if !status.is_success() {
            let detail = read_capped_text(response, request.kind).await;
            return Err(wire::error_for_status(
                status.as_u16(),
                &detail,
                self.secret.as_deref(),
            ));
        }

        let raw = read_capped_bytes(response, request.kind).await?;
        // 顺序很重要：图像回包是 JSON，**先解出 base64 再认魔数**；语音回包本身就是裸
        // 字节。反过来做会把一段 JSON 当成「认不出来的图片」。
        let secret = self.secret.as_deref();
        let (bytes, media_type, provider_model) = match request.kind {
            MediaKind::Image => {
                let text = String::from_utf8_lossy(&raw).to_string();
                let (decoded, model) =
                    wire::parse_image_response(&text).map_err(|error| scrub(error, secret))?;
                let media_type =
                    wire::require_kind(MediaKind::Image, &decoded).map_err(|e| scrub(e, secret))?;
                (decoded, media_type, model)
            }
            MediaKind::Speech => {
                let media_type = wire::require_kind(MediaKind::Speech, &raw)
                    .map_err(|error| scrub(error, secret))?;
                (raw, media_type, None)
            }
        };

        Ok(MediaAsset {
            request_id: request.request_id.clone(),
            kind: request.kind,
            media_type,
            bytes,
            provider_model,
            latency: Latency {
                // 这一层没有队列：排队发生在调用方（`app-api` 的作业槽）。
                enqueue_ms: 0,
                ttft_ms,
                total_ms: as_millis(started.elapsed()),
            },
        })
    }
}

#[async_trait]
impl MediaPort for OpenAiMediaPort {
    async fn generate(
        &self,
        request: crate::MediaRequest,
        cancel: CancelToken,
    ) -> Result<MediaAsset, MediaError> {
        // 先判配置：一个没配好的端点不该先等满整段超时才告诉人「没配好」。
        let client = self.ready()?.clone();
        let limit_ms = self.limit_ms(request.effective_timeout_ms());

        // `call` 包住「发 + 读 + 解析」全过程，让 deadline 覆盖整个交换而不只是建连。
        let call = self.exchange(&client, &request);

        tokio::select! {
            // `biased`：取消优先于超时。一次被取消的调用必须报成取消。
            biased;
            () = wait_for_cancel(&cancel) => Err(MediaError::Cancelled),
            outcome = deadline(Duration::from_millis(limit_ms), call) => match outcome {
                Ok(result) => result,
                Err(_elapsed) => Err(MediaError::Timeout { limit_ms }),
            },
        }
    }

    async fn health(&self) -> MediaHealth {
        // 配置检查，不是网络探测：理由见模块文档。
        if let Some(complaint) = self.config.missing() {
            return MediaHealth::not_configured(complaint, self.provider());
        }
        match &self.client {
            Ok(_) => MediaHealth::up(
                format!(
                    "media endpoint ready: images via {}, speech via {}",
                    self.config.image_model(),
                    self.config.speech_model()
                ),
                self.provider(),
            ),
            Err(detail) => MediaHealth::down(format!(
                "cannot build an http client for the media endpoint: {detail}"
            )),
        }
    }
}

/// 建一个只用来发媒体请求的客户端。
///
/// 注意这里**没有**总超时：总超时是整个交换的 deadline，由 [`OpenAiMediaPort::generate`]
/// 用一个 `timeout` 包住；在客户端上再设一个会在流式读 body 时把大图切断。
fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(CONNECT_TIMEOUT_MS))
        .build()
        .map_err(|error| error.to_string())
}

/// `reqwest` 的发送失败按可恢复性分类。
fn map_send_error(error: &reqwest::Error, url: &str) -> MediaError {
    if error.is_connect() {
        return MediaError::Io {
            detail: format!("cannot reach {url}: {error}"),
        };
    }
    if error.is_timeout() {
        return MediaError::Timeout { limit_ms: 0 };
    }
    if error.is_body() || error.is_decode() {
        return MediaError::BadResponse {
            detail: format!("the media endpoint's response is unreadable: {error}"),
        };
    }
    if error.is_request() {
        return MediaError::BadResponse {
            detail: format!("the media endpoint rejected the request: {error}"),
        };
    }
    MediaError::Io {
        detail: error.to_string(),
    }
}

/// 读一个非 2xx 回包的文本（有上限）。抹凭据发生在 [`wire::error_for_status`] 里。
async fn read_capped_text(response: reqwest::Response, kind: MediaKind) -> String {
    match read_capped_bytes(response, kind).await {
        Ok(bytes) => String::from_utf8_lossy(&bytes).to_string(),
        Err(error) => error.describe(),
    }
}

/// 把一条错误里所有可能带对端原文的地方抹一遍。
///
/// 成功路径**不**做这件事：一段音频或一张图里完全可能出现与凭据相同的字节序列
/// （凭据若是纯十六进制，它本身就是合法 base64 的一段），抹掉它就把媒体弄坏了。
/// 所以抹除只发生在「这条消息要进日志/给 UI 看」的那一侧。
fn scrub(error: MediaError, secret: Option<&str>) -> MediaError {
    let Some(secret) = secret else {
        return error;
    };
    let clean = |text: String| wire::redact(&text, Some(secret));
    match error {
        MediaError::NotConfigured { detail } => MediaError::NotConfigured {
            detail: clean(detail),
        },
        MediaError::BadResponse { detail } => MediaError::BadResponse {
            detail: clean(detail),
        },
        MediaError::Io { detail } => MediaError::Io {
            detail: clean(detail),
        },
        // 其余的详情里没有对端原文（`UnsupportedMedia` 只说字节数和自己认出来的类型），
        // 但为了不让以后有人往里面塞对端文本，也一并过一遍。
        MediaError::UnsupportedMedia { detail } => MediaError::UnsupportedMedia {
            detail: clean(detail),
        },
        MediaError::Http { status, detail } => MediaError::Http {
            status,
            detail: clean(detail),
        },
        other => other,
    }
}

/// 读回包的字节，先按 `Content-Length` 与 kind 上限挡一次。
async fn read_capped_bytes(
    response: reqwest::Response,
    kind: MediaKind,
) -> Result<Vec<u8>, MediaError> {
    let limit = wire::max_body_bytes_for(kind);
    if let Some(declared) = response.content_length()
        && declared > limit
    {
        return Err(MediaError::TooLarge {
            limit_bytes: limit,
            got_bytes: declared,
        });
    }

    let bytes = response.bytes().await.map_err(|error| MediaError::Io {
        detail: format!("the media response body was cut short: {error}"),
    })?;
    if bytes.len() as u64 > limit {
        return Err(MediaError::TooLarge {
            limit_bytes: limit,
            got_bytes: bytes.len() as u64,
        });
    }
    Ok(bytes.to_vec())
}

/// `Duration` → 毫秒（饱和到 `u64`）。
fn as_millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::{OpenAiMediaPort, PROVIDER_PREFIX};
    use crate::media::{MediaConfig, MediaError, MediaHealth, MediaKind, MediaRequest};
    use crate::{CancelToken, MediaPort};

    const SENTINEL: &str = "sentinel-key-0f3a9c-do-not-log";

    fn configured() -> OpenAiMediaPort {
        OpenAiMediaPort::new(MediaConfig::new(
            Some("https://media.example.test"),
            Some(SENTINEL),
        ))
    }

    /// 构造永不失败；缺配置时第一个真实原因立刻可见。
    #[tokio::test]
    async fn an_unconfigured_port_is_offline_not_broken() {
        let port = OpenAiMediaPort::new(MediaConfig::new(None, None));
        let health = port.health().await;
        assert!(!health.ready);
        assert_eq!(health.reason, Some(crate::media::REASON_NOT_CONFIGURED));
        assert!(
            health.detail.contains(crate::media::BASE_URL_ENV_VAR),
            "{}",
            health.detail
        );

        let error = port
            .generate(MediaRequest::image("r1", "a portrait"), CancelToken::new())
            .await
            .expect_err("an unconfigured port cannot generate");
        assert!(
            matches!(error, MediaError::NotConfigured { .. }),
            "{error:?}"
        );
        assert!(error.is_offline());
    }

    /// 有基址没凭据也是「未配置」，而且说的是凭据那个变量。
    #[tokio::test]
    async fn a_keyless_port_names_the_credential_variable() {
        let port = OpenAiMediaPort::new(MediaConfig::new(Some("https://media.example.test"), None));
        let health = port.health().await;
        assert!(!health.ready);
        assert_eq!(health.reason, Some(crate::media::REASON_NOT_CONFIGURED));
        assert!(
            health.detail.contains(crate::media::API_KEY_ENV_VAR),
            "{}",
            health.detail
        );
        assert!(!port.has_api_key());
    }

    /// 配好的端口报 ready，且 provider 形如 `openai-media@<sanitized base>`。
    #[tokio::test]
    async fn a_configured_port_reports_ready_without_calling_the_endpoint() {
        let port = configured();
        let health = port.health().await;
        assert!(health.ready, "{}", health.detail);
        assert_eq!(health.reason, None);
        assert!(health.detail.contains("dall-e-3"), "{}", health.detail);
        assert!(
            port.provider()
                .starts_with(crate::media::config::PROVIDER_ID),
            "{}",
            port.provider()
        );
        assert!(port.has_api_key());
    }

    /// `Debug` 不吐凭据：这个端口会被宿主塞进 `tauri::State`。
    #[test]
    fn debug_prints_the_credential_as_redacted() {
        let rendered = format!("{:?}", configured());
        assert!(
            !rendered.contains(SENTINEL),
            "Debug leaked the credential: {rendered}"
        );
        assert!(rendered.contains("<redacted>"), "{rendered}");
    }

    /// 超时只收紧不放宽，而且和 kind 默认值相乘不越界。
    #[test]
    fn the_timeout_cap_only_tightens() {
        let port = configured().with_timeout(1_000);
        assert_eq!(port.limit_ms(180_000), 1_000);

        let unbounded = configured();
        assert_eq!(unbounded.limit_ms(180_000), 180_000);
        // 0 表示「不收紧」，而不是「零超时」。
        let zero = configured().with_timeout(0);
        assert_eq!(zero.limit_ms(60_000), 60_000);
    }

    /// 已经取消的令牌在发出任何网络请求之前就报取消。
    #[tokio::test]
    async fn a_pre_cancelled_request_never_reaches_the_network() {
        let port = configured();
        let cancel = CancelToken::new();
        cancel.fire();
        let error = port
            .generate(MediaRequest::image("r1", "a portrait"), cancel)
            .await
            .expect_err("a cancelled request cannot succeed");
        assert_eq!(error, MediaError::Cancelled);
    }

    /// 两个 kind 走两条不同的路径与两个不同的 URL。
    #[test]
    fn each_kind_has_its_own_endpoint() {
        let port = configured();
        assert_eq!(
            port.url_for(MediaKind::Image).expect("configured"),
            "https://media.example.test/v1/images/generations"
        );
        assert_eq!(
            port.url_for(MediaKind::Speech).expect("configured"),
            "https://media.example.test/v1/audio/speech"
        );
    }

    /// 空配置下 `url_for` 也报未配置，而不是给出一个半截 URL。
    #[test]
    fn a_missing_base_url_yields_no_half_url() {
        let port = OpenAiMediaPort::new(MediaConfig::new(None, Some(SENTINEL)));
        let error = port.url_for(MediaKind::Image).expect_err("no base url");
        assert!(
            matches!(error, MediaError::NotConfigured { .. }),
            "{error:?}"
        );
    }

    /// 未配置的健康状态是「离线」这一种，不是「故障」。
    #[test]
    fn the_health_words_distinguish_offline_from_broken() {
        let offline = MediaHealth::not_configured("no endpoint", PROVIDER_PREFIX);
        assert_eq!(offline.reason, Some(crate::media::REASON_NOT_CONFIGURED));
        let broken = MediaHealth::down("client build failed");
        assert_eq!(broken.reason, None);
    }
}
