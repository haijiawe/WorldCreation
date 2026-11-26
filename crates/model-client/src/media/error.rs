//! 图像与语音的失败分类。
//!
//! 刻意**不复用** [`crate::types::ModelError`]：二进制回包多出两种文本路径永远不会
//! 产生的失败（回包超过上限、回包里不是可识别的图片或音频）。把它们塞进文本的枚举
//! 会让每一次文本补全都凭空多出两个自己不可能产生的变体，而文本那半边已经有一张
//! 被钉住的判定表。

use std::fmt;

/// `details.reason` 的稳定取值：端点没配置。
///
/// 这是「离线」而不是「故障」：没有请求发出去，也没有任何东西坏掉。`app-api` 直接
/// 复用这一个字面量，UI 靠它把界面画成「未配置」而不是空白或假图。
pub const REASON_NOT_CONFIGURED: &str = "media_provider_not_configured";

/// 一次媒体请求失败的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaError {
    /// 端点或凭据缺失。重试没有意义，直到有人配置环境变量。
    NotConfigured {
        /// 缺什么、该设哪个变量（绝不含凭据值本身）。
        detail: String,
    },
    /// 整个交换超过了这个上限。
    Timeout {
        /// 上限本身，毫秒。
        limit_ms: u64,
    },
    /// 调用方在交换途中取消。
    Cancelled,
    /// 对端答了，但答的不是这个协议要求的东西。
    BadResponse {
        /// 哪里不合规。
        detail: String,
    },
    /// 对端答了非 2xx。
    Http {
        /// HTTP 状态码。
        status: u16,
        /// 对端自己的一句话（已脱敏、已截断）。
        detail: String,
    },
    /// 本地 IO 失败，或者客户端根本建不起来。
    Io {
        /// 失败描述。
        detail: String,
    },
    /// 回包超过了这个 kind 的上限。
    TooLarge {
        /// 上限字节数。
        limit_bytes: u64,
        /// 实际（或声明）的字节数。
        got_bytes: u64,
    },
    /// 认不出魔数：对端说这是 png，回来的却是别的东西。
    UnsupportedMedia {
        /// 认不出来的原因，或者「要图片却收到音频」这类种类错配。
        detail: String,
    },
}

/// [`MediaError::code`] 的前缀，和 [`crate::types::ModelError`] 的 `MODEL_` 区分开。
///
/// 公开出来是给宿主用的：`app-api` 与面板只需要前缀就能判断「这是一条媒体错误」，
/// 不必把一个八变体的枚举再抄一份。
pub const CODE_PREFIX: &str = "MEDIA_";

impl MediaError {
    /// 稳定的线上错误码。UI 与日志都认这一组词，不再另造一套。
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotConfigured { .. } => "MEDIA_NOT_CONFIGURED",
            Self::Timeout { .. } => "MEDIA_TIMEOUT",
            Self::Cancelled => "MEDIA_CANCELLED",
            Self::BadResponse { .. } => "MEDIA_BAD_RESPONSE",
            Self::Http { .. } => "MEDIA_HTTP",
            Self::Io { .. } => "MEDIA_IO",
            Self::TooLarge { .. } => "MEDIA_TOO_LARGE",
            Self::UnsupportedMedia { .. } => "MEDIA_UNSUPPORTED",
        }
    }

    /// 再试一次有没有可能成功。
    ///
    /// 和文本路径同一套判据：只有「对端可恢复」的那几类值得重试。`NotConfigured`
    /// 与 `TooLarge` 都不在内——前者要人改配置，后者要人改请求。
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Timeout { .. } | Self::Io { .. } => true,
            Self::Http { status, .. } => *status >= 500 || *status == 429,
            _ => false,
        }
    }

    /// 这是「离线」而不是「故障」。
    ///
    /// `app-api` 用它决定给 UI 一个 `INVALID_ARGUMENT` + `details.reason`
    /// 的可见状态，而不是 `MODEL_UNAVAILABLE` 式的「模型病了」。
    #[must_use]
    pub fn is_offline(&self) -> bool {
        matches!(self, Self::NotConfigured { .. })
    }

    /// 给 UI 看的一句话。
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::NotConfigured { detail } => {
                format!("the media provider is not configured: {detail}")
            }
            Self::Timeout { limit_ms } => {
                format!("media generation did not finish within {limit_ms} ms")
            }
            Self::Cancelled => "media generation was cancelled".to_string(),
            Self::BadResponse { detail } => {
                format!("the media provider answered with something else: {detail}")
            }
            Self::Http { status, detail } => {
                format!("the media provider answered HTTP {status}: {detail}")
            }
            Self::Io { detail } => format!("media transport failed: {detail}"),
            Self::TooLarge {
                limit_bytes,
                got_bytes,
            } => {
                format!("media response is {got_bytes} bytes, over the {limit_bytes} byte limit")
            }
            Self::UnsupportedMedia { detail } => format!("unusable media payload: {detail}"),
        }
    }
}

impl fmt::Display for MediaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.describe())
    }
}

impl std::error::Error for MediaError {}

#[cfg(test)]
mod tests {
    use super::{MediaError, REASON_NOT_CONFIGURED};
    use std::collections::BTreeSet;

    /// 判定表是决定出来的，不是猜出来的：加一个变体必须同时改这张表。
    fn table() -> Vec<(MediaError, bool, bool)> {
        vec![
            (
                MediaError::NotConfigured {
                    detail: String::new(),
                },
                false,
                true,
            ),
            (MediaError::Timeout { limit_ms: 1 }, true, false),
            (MediaError::Cancelled, false, false),
            (
                MediaError::BadResponse {
                    detail: String::new(),
                },
                false,
                false,
            ),
            (
                MediaError::Http {
                    status: 500,
                    detail: String::new(),
                },
                true,
                false,
            ),
            (
                MediaError::Http {
                    status: 429,
                    detail: String::new(),
                },
                true,
                false,
            ),
            (
                MediaError::Http {
                    status: 400,
                    detail: String::new(),
                },
                false,
                false,
            ),
            (
                MediaError::Io {
                    detail: String::new(),
                },
                true,
                false,
            ),
            (
                MediaError::TooLarge {
                    limit_bytes: 1,
                    got_bytes: 2,
                },
                false,
                false,
            ),
            (
                MediaError::UnsupportedMedia {
                    detail: String::new(),
                },
                false,
                false,
            ),
        ]
    }

    #[test]
    fn the_error_predicates_are_a_decided_table_not_a_guess() {
        for (error, retryable, offline) in table() {
            assert_eq!(
                error.is_retryable(),
                retryable,
                "is_retryable disagreed for {error:?}"
            );
            assert_eq!(
                error.is_offline(),
                offline,
                "is_offline disagreed for {error:?}"
            );
        }
    }

    /// 每个变体都有自己的码，且都带 `MEDIA_` 前缀——UI 只需要一个前缀判据。
    ///
    /// 表里有三行 `Http`（状态码决定可重试性），所以「唯一码」的个数是**变体数 8**，
    /// 而不是表的行数。这两个数字都是钉死的：加一个变体必须同时改这里。
    #[test]
    fn every_error_variant_has_a_distinct_code() {
        const VARIANT_COUNT: usize = 8;
        let codes: Vec<&'static str> = table().iter().map(|(error, ..)| error.code()).collect();
        for code in &codes {
            assert!(
                code.starts_with(super::CODE_PREFIX),
                "{code} is not prefixed"
            );
        }
        let unique: BTreeSet<&'static str> = codes.iter().copied().collect();
        assert_eq!(
            unique.len(),
            VARIANT_COUNT,
            "two variants share a code: {unique:?}"
        );
        // 三行 Http 必须落在同一个码上：状态码不是「另一种失败」。
        let http_codes: BTreeSet<&'static str> = table()
            .into_iter()
            .filter(|(error, ..)| matches!(error, MediaError::Http { .. }))
            .map(|(error, ..)| error.code())
            .collect();
        assert_eq!(
            http_codes.len(),
            1,
            "the three Http rows must share one code"
        );
    }

    /// 离线是一种**专门**的状态，不是「不可用」的别名。
    #[test]
    fn only_the_missing_configuration_is_offline() {
        let offline: Vec<MediaError> = table()
            .into_iter()
            .filter(|(error, ..)| error.is_offline())
            .map(|(error, ..)| error)
            .collect();
        assert_eq!(offline.len(), 1);
        assert!(matches!(offline[0], MediaError::NotConfigured { .. }));
        assert_eq!(REASON_NOT_CONFIGURED, "media_provider_not_configured");
    }

    /// 错误文本不重复线上码：面板会把码单独显示。
    #[test]
    fn the_description_avoids_repeating_the_wire_code() {
        for (error, ..) in table() {
            assert!(
                !error.describe().contains(error.code()),
                "{error:?} repeats its own code"
            );
        }
        assert_eq!(
            MediaError::Cancelled.describe(),
            "media generation was cancelled"
        );
    }
}
