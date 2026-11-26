//! Errors that belong to this crate as a whole rather than to one call.
//!
//! Owned by the `model-port` subagent (contract §5).

/// Configuration problems that stop a port from being constructed at all.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// A URL did not parse or had no host.
    #[error("bad base url {url}: {reason}")]
    BadUrl {
        /// The url as given.
        url: String,
        /// Why it was rejected.
        reason: String,
    },
}
