//! 属于整个 crate 而非某一次调用的错误。
//!
//! 由 `model-port` 子代理所有（契约 §5）。

/// 导致端口根本无法构造的配置问题。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// URL 无法解析或没有主机。
    #[error("bad base url {url}: {reason}")]
    BadUrl {
        /// 传入的 URL。
        url: String,
        /// 被拒绝的原因。
        reason: String,
    },
}
