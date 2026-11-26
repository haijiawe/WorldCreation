//! 媒体端点的配置：**凭据只从环境变量读**。
//!
//! 三条规矩（CAP-096 的验收项「密钥安全」）：
//!
//! 1. 凭据的唯一来源是 [`API_KEY_ENV_VAR`]。这个模块里没有任何形如 key 的字面量。
//! 2. 结构体**手写** [`std::fmt::Debug`]，把 key 打成 `<redacted>`。`#[derive(Debug)]`
//!    会把 `api_key: Some("…")` dump 进任何一行日志，而这个结构体会被宿主塞进
//!    `tauri::State`，panic 消息、`dbg!`、日志框架都够得着它。
//! 3. 没有取明文的公开 getter。要走 wire 的那一处是 `pub(crate)`，宿主与 `app-api`
//!    都不可能把凭据读出来再自己拼请求。

use std::fmt;

/// 凭据的环境变量名。唯一来源。
pub const API_KEY_ENV_VAR: &str = "WORLDCREATION_MEDIA_API_KEY";
/// 端点基址的环境变量名（例如 `https://api.example.com`）。
pub const BASE_URL_ENV_VAR: &str = "WORLDCREATION_MEDIA_BASE_URL";
/// 图像模型名的环境变量名。
pub const IMAGE_MODEL_ENV_VAR: &str = "WORLDCREATION_MEDIA_IMAGE_MODEL";
/// 语音模型名的环境变量名。
pub const SPEECH_MODEL_ENV_VAR: &str = "WORLDCREATION_MEDIA_SPEECH_MODEL";

/// 上报给 UI 的 provider 标识：一个 OpenAI 兼容的媒体端点。
pub const PROVIDER_ID: &str = "openai-compatible-media";

/// 没有覆盖时用的图像模型名。
pub const DEFAULT_IMAGE_MODEL: &str = "dall-e-3";
/// 没有覆盖时用的语音模型名。
pub const DEFAULT_SPEECH_MODEL: &str = "tts-1";
/// 没有覆盖时用的音色。
pub const DEFAULT_SPEECH_VOICE: &str = "alloy";

/// 图像端点相对基址的路径。
pub const IMAGES_PATH: &str = "/v1/images/generations";
/// 语音端点相对基址的路径。
pub const SPEECH_PATH: &str = "/v1/audio/speech";

/// 脱敏后的占位符。
const REDACTED: &str = "<redacted>";

/// 一个 OpenAI 兼容媒体端点的配置。
#[derive(Clone, PartialEq, Eq)]
pub struct MediaConfig {
    /// 已 sanitize 的基址；`None` 表示没人配过。
    base_url: Option<String>,
    /// 凭据明文，只在进程内活着。
    api_key: Option<String>,
    image_model: String,
    speech_model: String,
}

impl MediaConfig {
    /// 直接用给定的基址与凭据建一份（测试与宿主注入用）。
    ///
    /// 基址同样过 [`sanitize_base_url`]：即使是调用方给的，也不会带着 userinfo 或
    /// query 被后续的错误消息回显出去。
    #[must_use]
    pub fn new(base_url: Option<&str>, api_key: Option<&str>) -> Self {
        Self {
            base_url: base_url
                .map(sanitize_base_url)
                .filter(|text| !text.is_empty()),
            api_key: api_key
                .map(|text| text.trim().to_string())
                .filter(|text| !text.is_empty()),
            image_model: DEFAULT_IMAGE_MODEL.to_string(),
            speech_model: DEFAULT_SPEECH_MODEL.to_string(),
        }
    }

    /// 从任意查找函数读配置。
    ///
    /// [`Self::from_env`] 就是这条路加上 `std::env::var`。把查找拆出来是为了让测试
    /// 不碰进程环境：edition 2024 里 `std::env::set_var` 是 `unsafe`，而本 crate 是
    /// `#![forbid(unsafe_code)]`，进程级环境又是所有并行测试共享的。
    #[must_use]
    pub fn from_lookup<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let read = |name: &str| {
            lookup(name)
                .map(|text| text.trim().to_string())
                .filter(|text| !text.is_empty())
        };

        Self {
            base_url: read(BASE_URL_ENV_VAR).map(|text| sanitize_base_url(&text)),
            api_key: read(API_KEY_ENV_VAR),
            image_model: read(IMAGE_MODEL_ENV_VAR)
                .unwrap_or_else(|| DEFAULT_IMAGE_MODEL.to_string()),
            speech_model: read(SPEECH_MODEL_ENV_VAR)
                .unwrap_or_else(|| DEFAULT_SPEECH_MODEL.to_string()),
        }
    }

    /// 从进程环境读配置。这是生产路径上唯一的读取点。
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// 覆盖两个模型名（测试与 UI 的「换一个模型试试」用）。
    #[must_use]
    pub fn with_models(
        mut self,
        image_model: impl Into<String>,
        speech_model: impl Into<String>,
    ) -> Self {
        self.image_model = image_model.into();
        self.speech_model = speech_model.into();
        self
    }

    /// 已 sanitize 的基址。
    #[must_use]
    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    /// 图像模型名。
    #[must_use]
    pub fn image_model(&self) -> &str {
        &self.image_model
    }

    /// 语音模型名。
    #[must_use]
    pub fn speech_model(&self) -> &str {
        &self.speech_model
    }

    /// 端点是否齐备；不齐备时返回**缺哪一项、该设哪个变量**。
    ///
    /// 返回的字符串会直接进 `details.reason` 旁边的 `message`，所以它只能提到变量名，
    /// 不能提到变量值。
    #[must_use]
    pub fn missing(&self) -> Option<String> {
        match (&self.base_url, &self.api_key) {
            (None, _) => Some(format!(
                "no media endpoint is configured; set {BASE_URL_ENV_VAR}"
            )),
            (Some(raw), None) => {
                let complaint = validate_base_url(raw).err().unwrap_or_default();
                if complaint.is_empty() {
                    Some(format!(
                        "no media credential is configured; set {API_KEY_ENV_VAR}"
                    ))
                } else {
                    // 基址本身就不合法：报基址的问题，而不是催人配凭据。
                    Some(format!("{BASE_URL_ENV_VAR} {complaint}"))
                }
            }
            (Some(raw), Some(_)) => {
                let complaint = validate_base_url(raw).err().unwrap_or_default();
                if complaint.is_empty() {
                    None
                } else {
                    Some(format!("{BASE_URL_ENV_VAR} {complaint}"))
                }
            }
        }
    }

    /// 图像端点的完整 URL。
    #[must_use]
    pub fn images_url(&self) -> Option<String> {
        self.base_url
            .as_ref()
            .map(|base| format!("{base}{IMAGES_PATH}"))
    }

    /// 语音端点的完整 URL。
    #[must_use]
    pub fn speech_url(&self) -> Option<String> {
        self.base_url
            .as_ref()
            .map(|base| format!("{base}{SPEECH_PATH}"))
    }

    /// 拼 `Authorization` 头要用的凭据。
    ///
    /// 刻意不是 `pub`：本 crate 之外没有任何理由把明文取出来。
    pub(crate) fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref()
    }
}

impl fmt::Debug for MediaConfig {
    /// 手写而不是 derive：任何一行日志都可能有凭据路过。
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MediaConfig")
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| REDACTED))
            .field("image_model", &self.image_model)
            .field("speech_model", &self.speech_model)
            .finish()
    }
}

/// 去掉 URL 里不该被记住的部分：尾部 `/`、`?`/`#` 之后、authority 里的 userinfo。
///
/// 规则与 `crate::anthropic` 里那份相同（那一份是私有的，且被它自己的配置测试钉着）；
/// 这里保留一份独立的实现，是为了让两个协议的配置各自可读、各自被自己的测试覆盖。
#[must_use]
pub fn sanitize_base_url(raw: &str) -> String {
    let trimmed = raw.trim();
    // 先截 `?`/`#`，再收尾部的 `/`。顺序反了就会留下 `https://host/v1/`——query 前面
    // 的那个斜杠还在，而它后面的尾巴已经被砍掉了。
    let cut = trimmed
        .find(['?', '#'])
        .map_or(trimmed, |index| &trimmed[..index]);
    let base = cut.trim_end_matches('/');

    // userinfo 只可能出现在 scheme://authority 这一段里，而 path 里完全可能有 `@`，
    // 所以只在 authority 段里找。
    let Some(scheme_end) = base.find("://") else {
        return base.to_string();
    };
    let authority_start = scheme_end + 3;
    let authority_end = base[authority_start..]
        .find('/')
        .map_or(base.len(), |index| authority_start + index);
    let authority = &base[authority_start..authority_end];
    match authority.rfind('@') {
        Some(at) => {
            let mut out = String::with_capacity(base.len());
            out.push_str(&base[..authority_start]);
            out.push_str(&base[authority_start + at + 1..]);
            out
        }
        None => base.to_string(),
    }
}

/// 基址必须是 `http://` 或 `https://` 且带主机名。
fn validate_base_url(raw: &str) -> Result<(), String> {
    let Some((scheme, rest)) = raw.split_once("://") else {
        return Err("must start with http:// or https://".to_string());
    };
    if !matches!(scheme, "http" | "https") {
        return Err(format!("uses the unsupported scheme {scheme:?}"));
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() {
        return Err("names no host".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        API_KEY_ENV_VAR, BASE_URL_ENV_VAR, IMAGE_MODEL_ENV_VAR, MediaConfig, SPEECH_MODEL_ENV_VAR,
        sanitize_base_url,
    };
    use std::cell::RefCell;

    const SENTINEL: &str = "sentinel-key-0f3a9c-do-not-log";

    /// 从一张「环境表」里读，同时记录被问到的变量名。
    fn lookup_from<'a>(
        entries: Vec<(&'static str, &'static str)>,
        asked: &'a RefCell<Vec<String>>,
    ) -> impl Fn(&str) -> Option<String> + 'a {
        move |name: &str| {
            asked.borrow_mut().push(name.to_string());
            entries
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    /// 凭据按**名字**从环境里取，不是从任何常量里取。
    #[test]
    fn the_credential_is_read_from_its_documented_variable_and_nowhere_else() {
        let asked = RefCell::new(Vec::new());
        let config = MediaConfig::from_lookup(lookup_from(
            vec![
                (BASE_URL_ENV_VAR, "https://media.example.test/"),
                (API_KEY_ENV_VAR, SENTINEL),
            ],
            &asked,
        ));

        let asked = asked.into_inner();
        assert!(
            asked.contains(&API_KEY_ENV_VAR.to_string()),
            "the key variable was never read"
        );
        assert!(
            asked.contains(&BASE_URL_ENV_VAR.to_string()),
            "the base url variable was never read"
        );
        assert_eq!(config.api_key(), Some(SENTINEL));
        assert_eq!(config.base_url(), Some("https://media.example.test"));
        assert_eq!(config.missing(), None);
    }

    /// 未配置是一种**可见**的状态，而且说得出该设哪个变量。
    #[test]
    fn a_missing_endpoint_says_which_variable_to_set() {
        let empty = MediaConfig::new(None, None);
        let complaint = empty
            .missing()
            .expect("an unset endpoint cannot look configured");
        assert!(complaint.contains(BASE_URL_ENV_VAR), "{complaint}");

        let keyless = MediaConfig::new(Some("https://media.example.test"), None);
        let complaint = keyless
            .missing()
            .expect("a keyless endpoint cannot look configured");
        assert!(complaint.contains(API_KEY_ENV_VAR), "{complaint}");
        assert!(
            keyless
                .images_url()
                .is_some_and(|url| url.ends_with("/v1/images/generations"))
        );
        assert!(
            keyless
                .speech_url()
                .is_some_and(|url| url.ends_with("/v1/audio/speech"))
        );
    }

    /// 一份坏基址报基址的错，而不是催人配凭据。
    #[test]
    fn a_malformed_endpoint_is_reported_as_a_bad_endpoint() {
        let config = MediaConfig::new(Some("ftp://media.example.test"), Some(SENTINEL));
        let complaint = config.missing().expect("ftp is not an http endpoint");
        assert!(complaint.contains(BASE_URL_ENV_VAR), "{complaint}");
        assert!(complaint.contains("ftp"), "{complaint}");
    }

    /// 模型名有默认值，也可以用环境变量覆盖。
    #[test]
    fn the_model_names_have_defaults_and_can_be_overridden() {
        let default = MediaConfig::new(Some("https://x.test"), Some("k"));
        assert_eq!(default.image_model(), super::DEFAULT_IMAGE_MODEL);
        assert_eq!(default.speech_model(), super::DEFAULT_SPEECH_MODEL);

        let asked = RefCell::new(Vec::new());
        let overridden = MediaConfig::from_lookup(lookup_from(
            vec![
                (BASE_URL_ENV_VAR, "https://x.test"),
                (API_KEY_ENV_VAR, "k"),
                (IMAGE_MODEL_ENV_VAR, "flux-1"),
                (SPEECH_MODEL_ENV_VAR, "tts-1-hd"),
            ],
            &asked,
        ));
        assert_eq!(overridden.image_model(), "flux-1");
        assert_eq!(overridden.speech_model(), "tts-1-hd");
    }

    /// `Debug` 是脱敏的最后一道闸：这个结构体会被塞进 `tauri::State`。
    #[test]
    fn debug_prints_the_credential_as_redacted() {
        let config = MediaConfig::new(Some("https://media.example.test"), Some(SENTINEL));
        let rendered = format!("{config:?}");
        assert!(
            !rendered.contains(SENTINEL),
            "Debug leaked the credential: {rendered}"
        );
        assert!(rendered.contains("<redacted>"), "{rendered}");
        assert!(rendered.contains("media.example.test"), "{rendered}");
    }

    /// 基址的尾巴、query 与 userinfo 都不该被记住。
    #[test]
    fn credentials_and_queries_are_stripped_from_the_base_url() {
        assert_eq!(
            sanitize_base_url("https://u:p@host.test/v1/?q=1#f"),
            "https://host.test/v1"
        );
        assert_eq!(
            sanitize_base_url("  https://host.test///  "),
            "https://host.test"
        );
        // path 里的 `@` 不是 userinfo。
        assert_eq!(
            sanitize_base_url("https://host.test/a@b"),
            "https://host.test/a@b"
        );
    }

    /// 空白的变量等于没配：一个 `"  "` 不该让端点看起来可用。
    #[test]
    fn blank_variables_count_as_absent() {
        let asked = RefCell::new(Vec::new());
        let config = MediaConfig::from_lookup(lookup_from(
            vec![(BASE_URL_ENV_VAR, "   "), (API_KEY_ENV_VAR, "  ")],
            &asked,
        ));
        assert!(config.missing().is_some());
    }
}
