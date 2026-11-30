//! The long-run log budget (JOB-0058, extended by the archive in JOB-0073).
//!
//! `WorldSession::advance` prunes the narrative log once per call
//! (`crates/world-sim/src/session.rs`), so a session's log is bounded by construction. The census
//! harness in `tools/dev/worldctl/src/census.rs` does not go through the session — it calls
//! `advance_once` directly — and before JOB-0058 it never pruned at all. Every population number
//! in this repository therefore used to be produced with an unbounded log: 58,900 events and a
//! 6.5 MB state at tick 10,000 with 200 beings, growing linearly, paid for by the harness itself.
//!
//! JOB-0058 gave that loop the same budget, once per game day, and put the two numbers in the
//! report so the bound is visible instead of assumed. JOB-0073 then made the durable half of that
//! budget an *archive* rather than a deletion (OPEN-25): once the live log holds more than
//! `DURABLE_KEEP` durable events, the oldest prefix is appended to the world's archive file and
//! only then removed from `Narrative::events`. Nothing durable is discarded — it moves.
//!
//! These tests hold the claims that matter:
//!
//! 1. **The live log is bounded by the budget, not by the tick count.** Eight times the ticks
//!    must not mean eight times the events, even though the world keeps producing them (which
//!    `events_total` proves it does).
//! 2. **The archive absorbs the difference.** A long run reports archived events; a run short
//!    enough to stay under the durable budget reports none.
//! 3. **The peak is a small multiple of one day's intake above the kept count.** That is the
//!    price of pruning per day rather than per tick, and stating it here stops anyone from
//!    "fixing" the gap by pruning every tick (which would make the census quadratic in ticks:
//!    `plan` walks the log). The bound is computed from the report's own event rate rather than
//!    written as a constant, because the rate changes whenever the world learns to file more
//!    facts (JOB-0080's trophic levels did exactly that).

use worldctl::census::{run, Parameters, Report, Spawn};

/// A world with enough people to generate derived events and enough surplus that nobody starves.
///
/// The parameters mirror the population baseline's `world_live` arm at a tenth the population, so
/// the events being counted are the ones a real run produces rather than a synthetic flood.
fn parameters(ticks: u64) -> Parameters {
    Parameters {
        seed: 1,
        beings: 200,
        ticks,
        trade: true,
        movement: true,
        forage: true,
        spawn: Spawn::parse("even").unwrap_or_else(|error| panic!("even is a spawn: {error}")),
        archetype: "realistic_earth".to_owned(),
    }
}

/// Measures one tick count.
fn measure(ticks: u64) -> Report {
    run(&parameters(ticks)).unwrap_or_else(|error| panic!("the census could not measure: {error}"))
}

#[test]
fn the_log_stops_growing_with_the_tick_count() {
    let short = measure(1_000);
    let long = measure(8_000);

    assert!(
        long.tick == 8_000 && short.tick == 1_000,
        "the two runs must differ in ticks: {} vs {}",
        short.tick,
        long.tick
    );

    // The world really did keep working for the extra 7,000 ticks: the *total* number of events
    // filed grows with the clock (measured 6,049 -> 44,989, 7.4x for 8x the ticks). Without this
    // half the next assertion could be satisfied by a world that simply stopped.
    assert!(
        long.events_total() > short.events_total() * 5,
        "eight times the ticks filed {} events against {} — the world stopped doing work, so the \
         kept count below proves nothing",
        long.events_total(),
        short.events_total()
    );

    // The live log, by contrast, is bounded by the durable budget plus the events of the last
    // unpruned day: measured 3,113 -> 4,050 (ratio 1.30) for 8x the ticks. It used to be linear
    // (an unserialised 100,000+ at this size), so anything near 8x means the archive stopped
    // moving events out.
    assert!(
        long.events_kept < short.events_kept * 2,
        "eight times the ticks kept {} events against {} — the live log is growing with the clock",
        long.events_kept,
        short.events_kept
    );

    // The archive did the work: the long run moved durable events into the file, the short one
    // never reached the budget.
    assert!(
        long.events_archived > 0,
        "8,000 ticks filed {} events in total but archived none: the oldest durable events were \
         dropped instead of moved, or the archive never ran",
        long.events_total()
    );
    assert!(
        long.events_kept as u64 + long.events_archived <= long.events_total(),
        "the report accounts for more events than it filed: kept {} + archived {} > total {}",
        long.events_kept,
        long.events_archived,
        long.events_total()
    );
}

#[test]
fn a_short_run_is_bounded_in_absolute_terms() {
    // Measured ~2,100 kept at 1,000 ticks / 200 beings after JOB-0058 (17 systems), 3,126 after
    // JOB-0069 registered the natural layer (19 systems), 3,113 after JOB-0073, and 3,767 after
    // JOB-0080 gave the biosphere trophic roles: predation and herbivory are durable facts, so the
    // same 1,000 ticks now file more of them. It is here as a budget, not as a fingerprint: it is
    // the reason a long run fits in memory, so it may move when the world legitimately produces
    // more durable events — but only with a measurement in hand.
    //
    // 5,000 is not "3,767 rounded up": the same shape with no prune at all filed 8,144 events
    // (report `events_total`), so this bound still fails a harness that stopped pruning. Both
    // sides of the gap are measured, which is what makes it a budget rather than a habit.
    let report = measure(1_000);
    assert!(
        report.events_kept < 5_000,
        "1,000 ticks kept {} events; the budget this harness is supposed to hold is a few thousand",
        report.events_kept
    );

    // The archive is the second half of the budget, and it must not preempt: it fires only when
    // the live log holds more than `DURABLE_KEEP` (2,000) durable events. After JOB-0080 that
    // crossing moved earlier — measured archived=0 at 600 ticks (kept 3,314) and archived=1,057 at
    // 1,000. R10 把食物按 1:1 重标后人口与出生事件都变多，跨点又提前了：实测 500 tick 仍
    // archived=0（kept 3,659），600 tick 已 archived=442。所以「不被提前归档」这条主张改在
    // 500 tick 上验——那是一个真正仍低于 durable 预算的短跑。
    let short = measure(500);
    assert!(
        short.events_archived == 0,
        "600 ticks archived {} events; the archive is supposed to leave a run under the durable \
         budget alone",
        short.events_archived
    );
    assert!(
        short.events_kept < 5_000,
        "600 ticks kept {} events; that is above the budget a short run is supposed to hold",
        short.events_kept
    );
}

#[test]
fn the_peak_is_one_day_above_the_kept_count() {
    let report = measure(4_000);

    assert!(
        report.events_peak >= report.events_kept,
        "the peak {} cannot be below the kept count {}",
        report.events_peak,
        report.events_kept
    );
    // One game day is 24 ticks; the gap is what the log gained since the last prune, so its ceiling
    // is the world's own intake per day times a small slack. Measured 48 at this tick count after
    // JOB-0058 (2,000 events a day at 8,000 ticks) and 593 after JOB-0080 (a day's intake of 277 at
    // 4,000 ticks, so three days' worth is 831). A per-tick prune would leave a gap of one or two
    // events (below the floor) and a missing prune would leave the whole run's worth (above the
    // ceiling): both are rejected, and neither bound is a constant that a busier world invalidates.
    let gap = report.events_peak - report.events_kept;
    // 一天入账按报告自己的速率算，再乘三（裁一天、量一天，留一天的余量）。用 usize 是因为
    // `events_peak`/`events_kept` 是日志条数（内存里的 Vec 长度），这里只做区间比较。
    let per_day = usize::try_from(report.events_total() / report.tick.max(1) * 24)
        .unwrap_or(usize::MAX);
    let ceiling = per_day.saturating_mul(3).max(10);
    assert!(
        (10..=ceiling).contains(&gap),
        "the peak sat {gap} events above the kept count; one game day at this rate is {per_day} \
         events, so the budget allows up to {ceiling}"
    );
}

