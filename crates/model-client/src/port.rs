//! `ModelPort` trait 与取消机制。
//!
//! 由 `jobs/JOB-0005-model-sidecar/contract.md` §4.3 冻结。所有调用方都
//! 针对该 trait 编写，而非直接依赖 HTTP 客户端，因此未来的云端
//! 供应商只需新增一个实现，不必修改 `world-ai`。

use async_trait::async_trait;

use crate::types::{ModelError, ModelHealth, ModelRequest, ModelResponse};

/// 单向的「停止请求」标志。
///
/// 可自由克隆；触发任一副本即触发全部。适配器将其与
/// 进行中的请求竞速，并报告 [`ModelError::Cancelled`]；该错误刻意
/// 区别于超时——被取消的请求不代表模型故障，
/// 不得因此将健康状态切为降级。
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    fired: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl CancelToken {
    /// 新建的、尚未触发的令牌。
    pub fn new() -> Self {
        Self::default()
    }

    /// 触发它。幂等。
    pub fn fire(&self) {
        self.fired.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// 是否已触发。
    pub fn is_fired(&self) -> bool {
        self.fired.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 当本令牌或返回的新令牌任一触发时，新令牌即触发。
    ///
    /// 这样同一请求既可被队列所有者取消，也可被
    /// 停机流程取消，双方都无需知道对方的存在。
    pub fn child(&self) -> Self {
        self.clone()
    }
}

/// 访问语言模型的唯一入口。
#[async_trait]
pub trait ModelPort: Send + Sync {
    /// 向模型请求一次。
    ///
    /// 实现必须及时响应 `cancel`，且绝不能因
    /// 畸形回复而 panic——那应返回 [`ModelError::BadResponse`]。
    async fn complete(
        &self,
        req: ModelRequest,
        cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError>;

    /// 模型此刻能否应答。
    ///
    /// 必须轻量且不得 panic；后端失效应返回 `ready: false` 并附上
    /// 原因，而不是错误。
    async fn health(&self) -> ModelHealth;
}
