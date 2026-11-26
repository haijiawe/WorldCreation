//! The CAP-115 counters: the closed set of things the product counts (§4.4).
//!
//! # Why this is a closed set
//!
//! The error panel reads these counters and nothing else, so a metric that exists in
//! one place and not another is a support report nobody can reproduce. [`Metric`] is
//! therefore an exhaustive enum: every name the contract lists is a variant, every
//! variant is always present in a [`MetricsSnapshot`] (zeros included), and adding a
//! name is a deliberate edit of [`Metric::ALL`] plus the test that pins the list.
//!
//! # Why counters are not timings
//!
//! §4.4 forbids latency histograms in the world state. A [`Metrics`] value is eight
//! `AtomicU64` counters and nothing else: no clock is read here, no sample is stored,
//! so a count can be incremented from the tick path without making the tick path
//! time-dependent. Cumulative CPU time and the diagnostic session live in
//! [`super::sample`], which is only ever called by an explicit diagnostic export.
//!
//! # Wire form
//!
//! `u64` counters cross to the UI as decimal strings, exactly like the frozen
//! `AiStatusDto` counters (§4.7.1): JSON numbers are doubles on the web side, and a
//! lifetime counter that silently rounds at 2^53 is a support ticket nobody can
//! reproduce.

use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// One counter the product publishes (CAP-115, §4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Metric {
    /// One request was handed to the model transport (a real round trip started).
    ModelCalls,
    /// The backend answered `200` with no usable text, or no tokens at all.
    ModelEmptyCompletions,
    /// A model request failed: transport error, timeout, or a thread that was gone.
    ModelFailures,
    /// One projection page was built and returned to a caller.
    ProjectionPages,
    /// The simulation accepted one model proposal.
    ProposalAccepted,
    /// A proposal arrived after its context had moved on.
    ProposalExpired,
    /// The simulation refused one model proposal.
    ProposalRejected,
    /// One save pointer was committed.
    SaveCommits,
}

impl Metric {
    /// Every metric, sorted by [`Metric::name`].
    ///
    /// Sorted order is what makes the snapshot reproducible: two exports of the same
    /// process differ only in the numbers, never in the order of the array.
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

    /// The frozen dotted name (`"model.calls"`, `"proposal.accepted"`, ...).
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

    /// Parses a dotted name. Unknown names are `None`, never a silent default.
    #[must_use]
    pub fn parse(name: &str) -> Option<Metric> {
        Metric::ALL.into_iter().find(|metric| metric.name() == name)
    }
}

/// The eight live counters.
///
/// The fields are individual `AtomicU64`s rather than an array, so the compiler proves
/// the set cannot drift from the enum: adding a variant without a field is a build
/// error in [`Metrics::record`]'s match.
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
    /// All-zero counters.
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

    /// Counts one occurrence of `metric`.
    pub fn record(&self, metric: Metric) {
        self.record_by(metric, 1);
    }

    /// Counts `by` occurrences of `metric` (a batch outcome, or a test delta).
    pub fn record_by(&self, metric: Metric, by: u64) {
        self.counter(metric).fetch_add(by, Ordering::Relaxed);
    }

    /// The current value of one counter.
    #[must_use]
    pub fn get(&self, metric: Metric) -> u64 {
        self.counter(metric).load(Ordering::Relaxed)
    }

    /// A reproducible snapshot: every metric, in [`Metric::ALL`] order, as decimal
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

/// One `(name, value)` pair as it appears in `diagnostics.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricCount {
    /// Dotted metric name.
    pub name: String,
    /// Counter value, decimal string.
    pub value: String,
}

/// The counter block of `diagnostics.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricsSnapshot {
    /// Every metric, sorted by name.
    pub metrics: Vec<MetricCount>,
}

impl MetricsSnapshot {
    /// Looks one metric up by name (used by tests and by the UI's type guard).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.metrics
            .iter()
            .find(|count| count.name == name)
            .map(|count| count.value.as_str())
    }
}

/// The process-wide counters the running product publishes.
///
/// One `static` rather than a handle threaded through every layer: the counters are
/// diagnostic telemetry, not simulation state, so making them a parameter of
/// `projection_query` would put an observability concern into the domain seam. Tests
/// that need isolation use [`Metrics::new`] directly (see `metrics` unit tests) or
/// measure deltas of this registry inside one test file (see
/// `tests/diagnostics.rs`).
#[must_use]
pub fn global() -> &'static Metrics {
    static GLOBAL: Metrics = Metrics::new();
    &GLOBAL
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contract's eight names, in the order the snapshot must publish them.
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
