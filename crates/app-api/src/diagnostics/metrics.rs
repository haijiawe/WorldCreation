//! CAP-115 计数器：产品所统计之物的封闭集合（§4.4）。
//!
//! # 为什么这是封闭集合
//!
//! 错误面板只读这些计数器，不读别的，因此一个度量在一处存在、
//! 另一处不存在，就是一份没人能复现的支持报告。因此 [`Metric`]
//! 是一个穷举 enum：契约列出的每个名字都是一个变体，每个
//! 变体总是出现在 [`MetricsSnapshot`] 中（含零值），而新增一个
//! 名字就是对 [`Metric::ALL`] 加上钉住该清单的测试的有意修改。
//!
//! # 为什么计数器不是计时
//!
//! §4.4 禁止世界状态里的延迟直方图。一个 [`Metrics`] 值就是八个
//! `AtomicU64` 计数器，别无他物：这里不读时钟、不存样本，
//! 因此可以在 tick 路径上递增计数，而不会让 tick 路径
//! 依赖时间。累计 CPU 时间与诊断会话住在
//! [`super::sample`]，后者只由显式诊断导出调用。
//!
//! # wire 形式
//!
//! `u64` 计数器以十进制字符串跨到 UI，与冻结的
//! `AiStatusDto` 计数器完全一样（§4.7.1）：JSON number 在 Web 侧是 double，而
//! 一个在 2^53 处悄悄舍入的终身计数器，是一张没人能复现的支持工单。
//! reproduce.

use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// 产品发布的一个计数器（CAP-115，§4.4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Metric {
    /// 一次请求被交给模型传输层（一次真实往返开始）。
    ModelCalls,
    /// 后端以 `200` 应答，但没有可用文本，或完全没有 token。
    ModelEmptyCompletions,
    /// 一次模型请求失败：传输错误、超时，或线程已消失。
    ModelFailures,
    /// 一页投影被构建并返回给某个调用方。
    ProjectionPages,
    /// 模拟接受了一条模型 proposal。
    ProposalAccepted,
    /// 一条 proposal 到达时其上下文已不再。
    ProposalExpired,
    /// 模拟拒绝了一条模型 proposal。
    ProposalRejected,
    /// 一个保存指针被提交。
    SaveCommits,
}

impl Metric {
    /// 所有度量，按 [`Metric::name`] 排序。
    ///
    /// 排序正是让快照可复现的原因：同一进程的两次导出只在数字上
    /// 不同，在数组顺序上从不不同。
    pub const ALL: [Metric; 8] = [
        Metric::ModelCalls,
        Metric::ModelEmptyCompletions,
        Metric::ModelFailures,
        Metric::ProjectionPages,
        Metric::ProposalAccepted,
        Metric::ProposalExpired,
        Metric::ProposalRejected,
        Metric::SaveCommits,
    ];

    /// 冻结的点分名（`"model.calls"`、`"proposal.accepted"`，…）。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Metric::ModelCalls => "model.calls",
            Metric::ModelEmptyCompletions => "model.empty_completions",
            Metric::ModelFailures => "model.failures",
            Metric::ProjectionPages => "projection.pages",
            Metric::ProposalAccepted => "proposal.accepted",
            Metric::ProposalExpired => "proposal.expired",
            Metric::ProposalRejected => "proposal.rejected",
            Metric::SaveCommits => "save.commits",
        }
    }

    /// 解析一个点分名。未知名称返回 `None`，绝不静默给默认值。
    #[must_use]
    pub fn parse(name: &str) -> Option<Metric> {
        Metric::ALL.into_iter().find(|metric| metric.name() == name)
    }
}

/// 八个活的计数器。
///
/// 各字段是独立的 `AtomicU64` 而非数组，因此编译器证明
/// 该集合无法偏离 enum：新增变体却没有字段，会在
/// [`Metrics::record`] 的 match 中成为构建错误。
#[derive(Debug, Default)]
pub struct Metrics {
    model_calls: AtomicU64,
    model_empty_completions: AtomicU64,
    model_failures: AtomicU64,
    projection_pages: AtomicU64,
    proposal_accepted: AtomicU64,
    proposal_expired: AtomicU64,
    proposal_rejected: AtomicU64,
    save_commits: AtomicU64,
}

impl Metrics {
    /// 全零计数器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            model_calls: AtomicU64::new(0),
            model_empty_completions: AtomicU64::new(0),
            model_failures: AtomicU64::new(0),
            projection_pages: AtomicU64::new(0),
            proposal_accepted: AtomicU64::new(0),
            proposal_expired: AtomicU64::new(0),
            proposal_rejected: AtomicU64::new(0),
            save_commits: AtomicU64::new(0),
        }
    }

    /// 给 `metric` 计数一次。
    pub fn record(&self, metric: Metric) {
        self.record_by(metric, 1);
    }

    /// 给 `metric` 计数 `by` 次（一个批结果，或测试增量）。
    pub fn record_by(&self, metric: Metric, by: u64) {
        self.counter(metric).fetch_add(by, Ordering::Relaxed);
    }

    /// 一个计数器的当前值。
    #[must_use]
    pub fn get(&self, metric: Metric) -> u64 {
        self.counter(metric).load(Ordering::Relaxed)
    }

    /// 可复现的快照：每个度量，按 [`Metric::ALL`] 顺序，以十进制
    /// strings.
    #[must_use]
    pub fn snapshot(&self) -> MetricsSnapshot {
        MetricsSnapshot {
            metrics: Metric::ALL
                .into_iter()
                .map(|metric| MetricCount {
                    name: metric.name().to_owned(),
                    value: self.get(metric).to_string(),
                })
                .collect(),
        }
    }

    fn counter(&self, metric: Metric) -> &AtomicU64 {
        match metric {
            Metric::ModelCalls => &self.model_calls,
            Metric::ModelEmptyCompletions => &self.model_empty_completions,
            Metric::ModelFailures => &self.model_failures,
            Metric::ProjectionPages => &self.projection_pages,
            Metric::ProposalAccepted => &self.proposal_accepted,
            Metric::ProposalExpired => &self.proposal_expired,
            Metric::ProposalRejected => &self.proposal_rejected,
            Metric::SaveCommits => &self.save_commits,
        }
    }
}

/// 在 `diagnostics.json` 中出现的一个 `(name, value)` 对。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricCount {
    /// 点分度量名。
    pub name: String,
    /// 计数器值，十进制字符串。
    pub value: String,
}

/// `diagnostics.json` 的计数器块。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricsSnapshot {
    /// 每个度量，按名称排序。
    pub metrics: Vec<MetricCount>,
}

impl MetricsSnapshot {
    /// 按名称查找一个度量（供测试与 UI 的类型守卫使用）。
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.metrics
            .iter()
            .find(|count| count.name == name)
            .map(|count| count.value.as_str())
    }
}

/// 运行中的产品所发布的进程级计数器。
///
/// 用一个 `static` 而不是逐层传递的句柄：计数器是
/// 诊断遥测，不是模拟状态，因此把它们做成 `projection_query`
/// 的参数，会把可观测性关切塞进领域接缝。需要隔离的测试
/// 直接使用 [`Metrics::new`]（见 `metrics` 单元测试），或在同一个测试文件内
/// 测量此注册表的增量（见
/// `tests/diagnostics.rs`).
#[must_use]
pub fn global() -> &'static Metrics {
    static GLOBAL: Metrics = Metrics::new();
    &GLOBAL
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 契约的八个名字，按快照必须发布它们的顺序。
    const EXPECTED: [&str; 8] = [
        "model.calls",
        "model.empty_completions",
        "model.failures",
        "projection.pages",
        "proposal.accepted",
        "proposal.expired",
        "proposal.rejected",
        "save.commits",
    ];

    #[test]
    fn the_metric_set_is_exactly_the_contract_set() {
        let names: Vec<&str> = Metric::ALL.into_iter().map(Metric::name).collect();
        assert_eq!(names, EXPECTED, "§4.4 lists exactly these counters");
        assert!(
            names.windows(2).all(|pair| pair[0] < pair[1]),
            "the snapshot order must be stable, got {names:?}"
        );
    }

    #[test]
    fn every_metric_round_trips_through_its_name() {
        for metric in Metric::ALL {
            assert_eq!(
                Metric::parse(metric.name()),
                Some(metric),
                "{} must parse back to itself",
                metric.name()
            );
        }
        assert_eq!(Metric::parse("model.latency_p99"), None);
        assert_eq!(Metric::parse(""), None);
    }

    #[test]
    fn a_snapshot_lists_all_counters_even_when_nothing_happened() {
        let metrics = Metrics::new();
        let snapshot = metrics.snapshot();

        assert_eq!(snapshot.metrics.len(), EXPECTED.len());
        for count in &snapshot.metrics {
            assert_eq!(count.value, "0", "{} starts at zero", count.name);
        }
        assert_eq!(snapshot.get("proposal.accepted"), Some("0"));
        assert_eq!(snapshot.get("not.a.metric"), None);
    }

    #[test]
    fn record_by_accumulates_and_snapshot_renders_decimal_strings() {
        let metrics = Metrics::new();
        metrics.record(Metric::ProjectionPages);
        metrics.record_by(Metric::ProjectionPages, 2);
        metrics.record_by(Metric::ModelCalls, 41);

        assert_eq!(metrics.get(Metric::ProjectionPages), 3);
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.get("projection.pages"), Some("3"));
        assert_eq!(snapshot.get("model.calls"), Some("41"));
    }

    #[test]
    fn the_global_registry_is_shared_and_monotonic() {
        let before = global().get(Metric::SaveCommits);
        global().record(Metric::SaveCommits);
        let after = global().get(Metric::SaveCommits);

        assert_eq!(
            after,
            before + 1,
            "the product-wide registry is one instance, not a copy per call"
        );
    }
}
