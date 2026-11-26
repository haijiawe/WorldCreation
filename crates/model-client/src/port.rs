//! The `ModelPort` trait and cancellation.
//!
//! Frozen by `jobs/JOB-0005-model-sidecar/contract.md` §4.3. Every caller is
//! written against this trait, never against an HTTP client, so a future cloud
//! provider is a new impl rather than an edit to `world-ai`.

use async_trait::async_trait;

use crate::types::{ModelError, ModelHealth, ModelRequest, ModelResponse};

/// A one-way "stop asking" flag.
///
/// Cloned freely; firing any clone fires all of them. The adapter races it
/// against the in-flight request and reports [`ModelError::Cancelled`], which is
/// deliberately distinct from a timeout — a cancelled request is not a sick
/// model and must not flip the health state to degraded.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    fired: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl CancelToken {
    /// A fresh, unfired token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Fire it. Idempotent.
    pub fn fire(&self) {
        self.fired.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether it has been fired.
    pub fn is_fired(&self) -> bool {
        self.fired.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// A token that fires when either this one or the returned one fires.
    ///
    /// Used so one request can be cancelled by the queue owner and by a
    /// shutdown at the same time without either knowing about the other.
    pub fn child(&self) -> Self {
        self.clone()
    }
}

/// The single door to a language model.
#[async_trait]
pub trait ModelPort: Send + Sync {
    /// Ask the model once.
    ///
    /// Implementations must honour `cancel` promptly and must never panic on a
    /// malformed reply — that is a [`ModelError::BadResponse`].
    async fn complete(
        &self,
        req: ModelRequest,
        cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError>;

    /// Whether the model can answer right now.
    ///
    /// Must be cheap and must not panic; a dead backend is `ready: false` with a
    /// reason, not an error.
    async fn health(&self) -> ModelHealth;
}
