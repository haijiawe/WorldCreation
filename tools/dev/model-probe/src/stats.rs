//! Percentiles and the P5 budget, as pure arithmetic.
//!
//! docs/10 §5 asks for more than a number: it asks for the sample size, the
//! percentile algorithm and the warm-up count to travel with the number. This
//! module owns the first two, [`PERCENTILE_METHOD`] names the algorithm out loud,
//! and [`P5_THRESHOLD_MS`] / [`P5_REQUIRED_SAMPLES`] are the budget the report is
//! judged against.
//!
//! **Method: nearest-rank, on successful requests only.** A failed request has no
//! proposal latency — it has a failure, which is counted separately as
//! `failure_count`. Mixing timeouts into the latency distribution would make a
//! broken channel look *fast*, so the two are never combined.
//!
//! **Warm-up: none, and that is reported.** The report carries
//! `warmup_requests: 0` rather than silently dropping a first slow call: the
//! llama-server process the world actually talks to has already been warmed by
//! its own start-up and health check, and hiding the first call would hide the
//! cost the first real proposal pays.

/// The P5 budget for one proposal: P95 must not exceed this, per docs/10 §5.
pub(crate) const P5_THRESHOLD_MS: u64 = 2_000;

/// How many successful calls docs/10 §5 requires before a P5 claim is justified.
pub(crate) const P5_REQUIRED_SAMPLES: usize = 100;

/// The percentile algorithm, named in every report so the number can be audited.
pub(crate) const PERCENTILE_METHOD: &str = "nearest_rank";

/// The latency distribution of one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct LatencyStats {
    /// How many successful requests contributed (== `samples`).
    pub(crate) sample_count: usize,
    /// The median, nearest-rank.
    pub(crate) p50_ms: Option<u64>,
    /// The 95th percentile, nearest-rank.
    pub(crate) p95_ms: Option<u64>,
    /// The fastest successful call.
    pub(crate) min_ms: Option<u64>,
    /// The slowest successful call.
    pub(crate) max_ms: Option<u64>,
}

/// Sorts `latencies` in place and reduces them to a [`LatencyStats`].
///
/// An empty slice yields all-`None`, which the report renders as `null` — "no
/// successful sample" is a state, not a zero.
pub(crate) fn summarize(latencies: &mut [u64]) -> LatencyStats {
    if latencies.is_empty() {
        return LatencyStats::default();
    }
    latencies.sort_unstable();
    LatencyStats {
        sample_count: latencies.len(),
        p50_ms: nearest_rank(latencies, 50),
        p95_ms: nearest_rank(latencies, 95),
        min_ms: latencies.first().copied(),
        max_ms: latencies.last().copied(),
    }
}

/// The nearest-rank percentile of an ascending slice.
///
/// `rank = ceil(percent * n / 100)`, clamped to `1..=n`, then the 1-based rank is
/// read as `sorted[rank - 1]`. For 100 samples this is exactly "the 95th value"
/// for P95 and "the 50th value" for P50 — no interpolation, so every reported
/// number is a latency that was actually observed.
pub(crate) fn nearest_rank(sorted: &[u64], percent: u8) -> Option<u64> {
    if sorted.is_empty() || percent == 0 || percent > 100 {
        return None;
    }
    let count = sorted.len();
    let rank = (usize::from(percent) * count).div_ceil(100).max(1);
    let index = rank.min(count) - 1;
    Some(sorted[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p50_and_p95_of_a_known_sequence_are_the_nearest_ranks() {
        // Four samples: rank(P50) = ceil(2.0) = 2 -> index 1 -> 20 ms;
        // rank(P95) = ceil(3.8) = 4 -> index 3 -> 40 ms.
        let mut latencies = [40_u64, 10, 30, 20];
        let stats = summarize(&mut latencies);
        assert_eq!(stats.p50_ms, Some(20));
        assert_eq!(stats.p95_ms, Some(40));
        assert_eq!(stats.min_ms, Some(10));
        assert_eq!(stats.max_ms, Some(40));
        assert_eq!(stats.sample_count, 4);
    }

    #[test]
    fn p50_and_p95_of_one_hundred_ordered_samples_are_ninety_five_and_fifty() {
        // The docs/10 §5 sample size: with 100 ordered latencies, nearest-rank
        // P95 is the 95th value (95 ms) and P50 is the 50th (50 ms).
        let mut latencies: Vec<u64> = (1..=100).collect();
        let stats = summarize(&mut latencies);
        assert_eq!(stats.p50_ms, Some(50));
        assert_eq!(stats.p95_ms, Some(95));
        assert_eq!(stats.min_ms, Some(1));
        assert_eq!(stats.max_ms, Some(100));
    }

    #[test]
    fn a_single_sample_is_its_own_every_percentile() {
        let mut latencies = [2_138_u64];
        let stats = summarize(&mut latencies);
        assert_eq!(stats.p50_ms, Some(2_138));
        assert_eq!(stats.p95_ms, Some(2_138));
        assert_eq!(stats.min_ms, Some(2_138));
        assert_eq!(stats.max_ms, Some(2_138));
    }

    #[test]
    fn no_samples_means_no_percentiles_rather_than_zero() {
        let mut latencies: [u64; 0] = [];
        let stats = summarize(&mut latencies);
        assert_eq!(stats, LatencyStats::default());
        assert_eq!(stats.p50_ms, None);
        assert_eq!(stats.p95_ms, None);
        assert_eq!(stats.min_ms, None);
        assert_eq!(stats.max_ms, None);
        assert_eq!(stats.sample_count, 0);
    }

    #[test]
    fn nearest_rank_rejects_impossible_percentiles() {
        let sorted = [1_u64, 2, 3];
        assert_eq!(nearest_rank(&sorted, 0), None);
        assert_eq!(nearest_rank(&sorted, 101), None);
        assert_eq!(nearest_rank(&[], 50), None);
        assert_eq!(nearest_rank(&sorted, 100), Some(3));
        assert_eq!(nearest_rank(&sorted, 1), Some(1));
    }

    #[test]
    fn the_p5_budget_is_the_documented_one() {
        assert_eq!(P5_THRESHOLD_MS, 2_000);
        assert_eq!(P5_REQUIRED_SAMPLES, 100);
        assert_eq!(PERCENTILE_METHOD, "nearest_rank");
    }
}
