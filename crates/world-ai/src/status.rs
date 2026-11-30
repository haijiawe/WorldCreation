//! AI sidecar 当前在做什么，用一个小组件表示。
//!
//! # 本模块为何存在
//!
//! 宿主必须在仪表盘和健康检查里回答一个问题：*sidecar 现在可用吗，
//! 若不可用，为什么？*这个答案是对队列已经跟踪的少数几个
//! 事实、以及 `app-api` 所选模型 id 的一次折叠。在这里计算它 ——
//! 而不是在每个仪表盘各算一遍 —— 意味着「降级」阈值只定义
//! 一次，不会在 CLI、TUI 与将来的 web 视图之间漂移。
//!
//! # 边界
//!
//! * 只读：[`AiStatusSnapshot`] 是一个值，永远不是活状态。这里没有什么能
//!   启动、停止或调整一条请求。
//! * 它不含时钟读数、也不含计时：它上报的延迟是后端测得的那个，
//!   从 [`crate::queue::AiCounters`] 原样转发过来。
//! * 它命名的是一个*模式*，不是承诺。带着失败连击的 `Ready`
//!   按构造就是矛盾的，这正是下面这套分类顺序固定不变
//!   且受测试的原因。

use std::fmt;

use crate::queue::{AiCounters, AiQueueSettings};

/// 多少次连续失败会让 sidecar 从 `Degraded` 转为 `Failing`。
///
/// 三次：一次失败是噪声，两次是一段糟糕的 tick，三次则是 sidecar
/// 不会自行恢复。
pub const FAILING_AFTER_CONSECUTIVE_FAILURES: u32 = 3;

/// sidecar 在做什么，用五个具名状态之一表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AiMode {
    /// AI 规划被配置关闭。
    Disabled,
    /// AI 已开启但没有配置模型，因此什么都发不出去。
    NoModel,
    /// 模型已配置，且最近一次尝试成功。
    Ready,
    /// 模型已配置；最近一次尝试失败，但连击
    /// 足够短，重试仍然合理。
    Degraded,
    /// 模型已配置且失败已反复出现：若不加干预，不再
    /// 期待重试会有帮助。
    Failing,
}

impl AiMode {
    /// 每个模式，从最不可用到最可用。
    pub const ALL: [Self; 5] = [
        Self::Disabled,
        Self::NoModel,
        Self::Degraded,
        Self::Failing,
        Self::Ready,
    ];

    /// 供日志、指标与状态行使用的稳定 snake_case 名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::NoModel => "no_model",
            Self::Ready => "ready",
            Self::Degraded => "degraded",
            Self::Failing => "failing",
        }
    }

    /// 该模式下 sidecar 是否能服务请求。
    ///
    /// `Degraded` 也算能服务：一次失败并不会让下一次
    /// 变得不可能。
    #[must_use]
    pub const fn is_serving(self) -> bool {
        matches!(self, Self::Ready | Self::Degraded)
    }
}

impl fmt::Display for AiMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一次不可变的状态读数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiStatusSnapshot {
    /// AI 规划是否开启。
    pub enabled: bool,
    /// 分类后的模式；由下面的字段经 [`Self::classify`] 派生。
    pub mode: AiMode,
    /// 已准入但尚未交给传输层的请求。
    pub queued: u32,
    /// 已交给传输层但尚未完成的请求。
    pub in_flight: u32,
    /// 模拟已接受的模型 proposal。
    pub accepted: u64,
    /// 模拟已拒绝的模型 proposal。
    pub rejected: u64,
    /// 到达时已经过期的模型 proposal。
    pub expired: u64,
    /// 队列拒绝准入的请求数。
    pub dropped: u64,
    /// 最近的失败代码（若有）。
    pub last_error: Option<String>,
    /// 正在使用的模型标识符（若选定了的话）。
    pub model_id: Option<String>,
    /// 最近一次响应由后端上报的总延迟。
    pub last_latency_ms: Option<u32>,
}

impl AiStatusSnapshot {
    /// 依据宿主真正持有的事实来分类模式。
    ///
    /// 顺序就是规范：被禁用的 sidecar 即使历史满是失败也是
    /// `Disabled`；缺少模型是 `NoModel` 而不是
    /// `Failing`，因为再怎么重试也找不到模型。只有在此之后，
    /// 失败连击才决定 `Failing` 与 `Degraded`，而 `Ready`
    /// 要求自上次成功以来完全没有失败。
    #[must_use]
    pub fn classify(
        enabled: bool,
        model_id: Option<&str>,
        last_error: Option<&str>,
        consecutive_failures: u32,
    ) -> AiMode {
        if !enabled {
            return AiMode::Disabled;
        }
        match model_id {
            None => return AiMode::NoModel,
            Some("") => return AiMode::NoModel,
            Some(_) => {}
        }
        if consecutive_failures >= FAILING_AFTER_CONSECUTIVE_FAILURES {
            return AiMode::Failing;
        }
        if last_error.is_some() {
            return AiMode::Degraded;
        }
        AiMode::Ready
    }

    /// 从队列计数器与设置构造一个快照。
    #[must_use]
    pub fn from_queue(
        counters: &AiCounters,
        settings: &AiQueueSettings,
        model_id: Option<&str>,
        last_error: Option<&str>,
        consecutive_failures: u32,
    ) -> Self {
        Self {
            enabled: settings.enabled,
            mode: Self::classify(settings.enabled, model_id, last_error, consecutive_failures),
            queued: counters.queued,
            in_flight: counters.in_flight,
            accepted: counters.accepted,
            rejected: counters.rejected,
            expired: counters.expired,
            dropped: counters.dropped,
            last_error: last_error.map(ToOwned::to_owned),
            model_id: model_id.map(ToOwned::to_owned),
            last_latency_ms: counters.last_latency_ms,
        }
    }

    /// sidecar 现在是否能服务请求。
    #[must_use]
    pub fn is_serving(&self) -> bool {
        self.mode.is_serving()
    }
}

impl fmt::Display for AiStatusSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "ai: {} (queued {}, in flight {}, accepted {}, rejected {}, expired {}, dropped {})",
            self.mode,
            self.queued,
            self.in_flight,
            self.accepted,
            self.rejected,
            self.expired,
            self.dropped
        )
    }
}
