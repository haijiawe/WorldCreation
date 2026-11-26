//! Bounded resource sampling: the numeric evidence a support report is built from.
//!
//! # What this module is for
//!
//! [`Sample`] is one reading of what this process costs the machine at a single moment, and
//! [`Samples`] is the fixed-capacity ring that keeps the most recent [`CAPACITY`] readings.
//! The bound is the whole point: a support report needs "what did the process look like just
//! before it misbehaved", and an unbounded history would let a long-running GUI grow until
//! the machine notices — turning a diagnostic into the fault it was supposed to describe.
//!
//! This is the piece that stops the §4.4 counters from being test-only. The counters in
//! [`super::metrics`] answer "what did the product do"; nothing in them can answer "and what
//! did that cost", because a counter is incremented on the tick path and may not touch the
//! OS. Sampling runs only when a diagnostics export asks for it, so the cost lands on the
//! support surface instead of on a frame.
//!
//! # Where the numbers come from, and why this file contains no `unsafe`
//!
//! [`super::sample`] already owns the hand-written `kernel32` declarations that `resource.json`
//! needs — resident set size, handle count and thread count — and it exposes them through the
//! **safe** function [`super::sample::sample_process`], which reports every reading as
//! `Option<...>` and carries its own `unavailable_reason`. This module calls that function and
//! parses the decimal strings it returns; it declares no FFI of its own, links nothing, and
//! adds no dependency, so `Cargo.lock` and the boundary rules are untouched by it.
//!
//! That also means the "absent, never zero" rule is inherited rather than re-invented: every
//! reading here is an `Option`, and a reading the platform refused stays `None`. A resident set
//! size of `0` is a number the OS never returns for a live process, so reporting it would look
//! exactly like a real measurement — see
//! `an_unreadable_reading_is_absent_rather_than_zero`.
//!
//! # The determinism line
//!
//! §4.3 forbids the simulation from reading a clock, and diagnostics is a support surface
//! outside the tick path, so it may read one. Two rules keep that from leaking into the
//! product: a [`Sample`] carries **no timestamp and no `Instant`** — only a monotonic
//! `sequence` that counts readings — and nothing on the tick path calls this module. A
//! snapshot therefore cannot depend on *when* it was taken; two exports of one process differ
//! only in the numbers, never in their order or shape. [`Sample::window_seconds`] is the one
//! time-like value and it is a plain `u64` count of whole seconds, not a clock reading.
//!
//! # Honest limits
//!
//! * [`Sampling window`](Sample::window_seconds) is measured from the sampler's origin (the
//!   first sample this process took), **not** from the moment the OS created the process, and
//!   it is named after what it measures for exactly that reason. Real process age would need
//!   `GetProcessTimes`' creation `FILETIME` — which `super::sample` does read, but keeps
//!   private: it returns only the `kernel` + `user` ticks from it and exposes no creation
//!   time, so there is no safe source for it here and this module may not add FFI of its own.
//!   The number is still monotonic and still in whole seconds; it is simply relative to
//!   sampling, and a report must not call it uptime.
//! * Only Windows reports a resident set size, handle count and thread count, because only
//!   [`super::sample`] implements those calls. On any other platform every one of those
//!   readings is `None` and only the sequence and the window are present.
//! * Each reading costs four kernel queries (one of which walks the process table), so a
//!   sample is taken per export, not per frame, and never when
//!   [`super::switch::enabled`] is false.
//!
//! # Wire form
//!
//! The fields are `u64` in memory on purpose — a sample is arithmetic, not text — and no
//! `serde` representation is decided here. The report builder converts them to the §4.7.1
//! decimal strings, exactly as [`super::sample::ProcessSample`] already does, so a lifetime
//! counter cannot silently round through a JSON double.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::sample::sample_process;

/// How many readings the ring keeps.
///
/// Sixteen is enough to show a trend across the handful of exports a user produces in one
/// session and small enough that the ring is a few hundred bytes: a `Sample` is five
/// integers, so the whole ring fits in one cache-line group and is `Copy`-cheap to snapshot.
pub const CAPACITY: usize = 16;

/// One reading of this process's own resource use.
///
/// Every field is an integer, so a `Sample` is `Copy`, comparable and cheap to keep; the
/// absence of a reading is `None`, never `0`. There is deliberately no timestamp: see the
/// module docs for why that is the determinism line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Sample {
    /// Monotonic index assigned by the [`Sampler`]: `0` for the first reading that sampler
    /// took, one more for each reading after it.
    ///
    /// It is the only ordering key in the struct. Unlike a clock it cannot go backwards, be
    /// repeated, or jump when the machine's wall clock is corrected; and because it is
    /// assigned by the sampler, "newest" is well defined even when two readings landed in
    /// the same second.
    pub sequence: u64,
    /// Resident set size in bytes (the Windows working set), or `None` when the platform
    /// could not be asked.
    pub rss_bytes: Option<u64>,
    /// Whole seconds since this sampler's origin — the first sample it took — so the first
    /// reading is always `0` and every later one is at least as large; `None` only if the
    /// window overflowed `u64` seconds.
    ///
    /// It is a **sampling window**, not the age of the process: a support paste must not read
    /// it as uptime, because it resets whenever a fresh [`Sampler`] starts (including
    /// [`reset_samples`]) and it says nothing about how long the OS has had this process
    /// running. See the module docs for why no process-creation time is reachable here.
    pub window_seconds: Option<u64>,
    /// Open handles owned by the process, or `None` when the platform could not be asked.
    pub handle_count: Option<u64>,
    /// OS threads in the process, or `None` when the platform could not be asked.
    pub thread_count: Option<u64>,
}

impl Sample {
    /// A sample whose readings are all absent.
    ///
    /// This is the shape an unsupported platform produces, and the shape the tests use to
    /// pin "absent is not zero". The sequence is still supplied by the caller, because even a
    /// completely unreadable sample happened at a definite point in the sequence.
    #[must_use]
    pub const fn unreadable(sequence: u64) -> Self {
        Self {
            sequence,
            rss_bytes: None,
            window_seconds: None,
            handle_count: None,
            thread_count: None,
        }
    }

    /// Whether every platform reading in this sample was actually obtained.
    ///
    /// A report uses this to say "sampling is unavailable" once instead of printing four
    /// blanks and letting the reader guess whether the process was idle or unmeasurable.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.rss_bytes.is_some()
            && self.window_seconds.is_some()
            && self.handle_count.is_some()
            && self.thread_count.is_some()
    }
}

/// Parses one decimal-string reading into an integer.
///
/// Anything that is not a `u64` — `None`, a blank string, a platform that answered with an
/// unexpected shape — becomes `None`. It must not become `Some(0)`: `"0"` is a legal
/// measurement (a process really can own zero of something) and has to stay distinguishable
/// from "nobody asked".
fn parse_reading(value: Option<&str>) -> Option<u64> {
    value?.trim().parse::<u64>().ok()
}

/// Reads one sample and numbers it.
///
/// The origin is the `Instant` this sampler was created with; `Instant` is monotonic, so the
/// window it produces cannot be moved by a wall-clock correction. The struct that reaches a
/// report still holds only integers.
#[derive(Debug)]
pub struct Sampler {
    /// When this sampler started counting its window from. Never leaves this module.
    origin: Instant,
    /// The sequence number the next sample receives.
    next_sequence: u64,
}

impl Sampler {
    /// A sampler whose window starts now.
    #[must_use]
    pub fn start() -> Self {
        Self {
            origin: Instant::now(),
            next_sequence: 0,
        }
    }

    /// Reads the process once and returns the numbered reading.
    ///
    /// A reading the OS refuses is reported as `None` in that field, so a partially readable
    /// platform (or a build where diagnostics was compiled without support) still produces a
    /// sample with a sequence and a window instead of failing wholesale.
    #[must_use]
    pub fn sample(&mut self) -> Sample {
        let process = sample_process();
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1);

        Sample {
            sequence,
            rss_bytes: parse_reading(process.rss_bytes.as_deref()),
            window_seconds: Some(self.origin.elapsed().as_secs()),
            handle_count: parse_reading(process.handle_count.as_deref()),
            thread_count: parse_reading(process.thread_count.as_deref()),
        }
    }

    /// Reads the process once, appends it to `samples`, and returns it.
    ///
    /// Appending through the sampler is the only way a sequence number is assigned, so a ring
    /// filled by one sampler is always strictly increasing.
    pub fn record(&mut self, samples: &mut Samples) -> Sample {
        let sample = self.sample();
        samples.push(sample);
        sample
    }
}

impl Default for Sampler {
    fn default() -> Self {
        Self::start()
    }
}

/// The fixed-capacity ring of recent readings.
///
/// Slots are never reallocated and never grown: once [`CAPACITY`] readings are stored, the
/// next one overwrites the oldest. A caller can therefore keep this in a `static` and a
/// year-long session still holds sixteen samples.
#[derive(Debug, Clone)]
pub struct Samples {
    /// Storage, allocated once at construction.
    slots: [Option<Sample>; CAPACITY],
    /// Where the next push writes (the oldest slot, once the ring is full).
    next: usize,
    /// How many slots are filled: `min(pushes, CAPACITY)`.
    len: usize,
}

impl Samples {
    /// An empty ring.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: [None; CAPACITY],
            next: 0,
            len: 0,
        }
    }

    /// How many readings the ring can hold at once.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        CAPACITY
    }

    /// How many readings it holds right now (`<=` [`CAPACITY`], forever).
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether the ring holds no readings.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Appends one reading, discarding the oldest when the ring is full.
    pub fn push(&mut self, sample: Sample) {
        self.slots[self.next] = Some(sample);
        self.next = (self.next + 1) % CAPACITY;
        if self.len < CAPACITY {
            self.len += 1;
        }
    }

    /// The most recent reading, or `None` when nothing was sampled yet.
    #[must_use]
    pub fn newest(&self) -> Option<&Sample> {
        if self.len == 0 {
            return None;
        }
        self.slots[(self.next + CAPACITY - 1) % CAPACITY].as_ref()
    }

    /// The readings in the order they were taken, oldest first.
    ///
    /// Iteration order is what makes a snapshot reproducible: it depends on the sequence the
    /// sampler assigned, never on a clock.
    pub fn iter(&self) -> impl Iterator<Item = &Sample> + '_ {
        (0..self.len).filter_map(move |offset| self.slot(offset))
    }

    /// The readings in the order they were taken, oldest first, as an owned list.
    #[must_use]
    pub fn snapshot(&self) -> Vec<Sample> {
        self.iter().copied().collect()
    }

    /// The slot `offset` places after the oldest retained reading.
    fn slot(&self, offset: usize) -> Option<&Sample> {
        if offset >= self.len {
            return None;
        }
        // Once the ring has wrapped, the oldest reading lives at `next`; before that, at `0`.
        let start = if self.len < CAPACITY { 0 } else { self.next };
        self.slots[(start + offset) % CAPACITY].as_ref()
    }
}

impl Default for Samples {
    fn default() -> Self {
        Self::new()
    }
}

/// The process-wide sampler and ring behind the diagnostics export.
///
/// One registry rather than a handle threaded through every layer, for the same reason the
/// counters are one `static`: resource history is telemetry about the process, not simulation
/// state, so making it a parameter of `projection_query` would put an observability concern
/// into the domain seam. Tests that need isolation use [`Sampler`] and [`Samples`] directly.
struct Registry {
    sampler: Sampler,
    samples: Samples,
}

impl Registry {
    fn new() -> Self {
        Self {
            sampler: Sampler::start(),
            samples: Samples::new(),
        }
    }
}

/// The process-wide registry, created on first use.
///
/// A `Mutex` (not atomics) because a ring of sixteen samples is a small critical section and
/// a torn read of "which slot is newest" would be worse than the lock; sampling happens per
/// export, so nothing contends with it on a frame.
fn global() -> &'static Mutex<Registry> {
    static GLOBAL: OnceLock<Mutex<Registry>> = OnceLock::new();
    GLOBAL.get_or_init(|| Mutex::new(Registry::new()))
}

/// Takes one sample into the process-wide ring and returns it.
///
/// Returns `None` — and samples nothing — when diagnostics is switched off, mirroring
/// [`super::switch::record`]: a user who turned diagnostics off must not pay for kernel
/// queries. A poisoned lock is recovered rather than propagated: the ring is a diagnostic, and
/// losing telemetry is not a reason to fail a support export.
#[must_use]
pub fn record_sample() -> Option<Sample> {
    if !super::switch::enabled() {
        return None;
    }

    let mut registry = global().lock().unwrap_or_else(PoisonError::into_inner);
    let sample = registry.sampler.sample();
    registry.samples.push(sample);
    Some(sample)
}

/// The readings the process-wide ring is holding, oldest first.
///
/// At most [`CAPACITY`] rows, and empty until [`record_sample`] has run at least once.
#[must_use]
pub fn recent_samples() -> Vec<Sample> {
    let registry = global().lock().unwrap_or_else(PoisonError::into_inner);
    registry.samples.snapshot()
}

/// Drops the process-wide history and restarts the sampling window.
///
/// Test isolation only: a real export never needs it, and clearing the ring on every export
/// would erase exactly the history a report exists to show.
pub fn reset_samples() {
    let mut registry = global().lock().unwrap_or_else(PoisonError::into_inner);
    registry.sampler = Sampler::start();
    registry.samples = Samples::new();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::sample::sampling_supported;

    /// A sample with a distinctive, readable number in every field, so a test can tell which
    /// reading survived the ring by its sequence alone.
    fn readable(sequence: u64) -> Sample {
        Sample {
            sequence,
            rss_bytes: Some(1_048_576 + sequence),
            window_seconds: Some(sequence),
            handle_count: Some(1 + sequence),
            thread_count: Some(1 + sequence),
        }
    }

    #[test]
    fn the_ring_is_bounded_and_keeps_the_newest_readings() {
        let mut samples = Samples::new();
        assert!(samples.is_empty());
        assert_eq!(samples.len(), 0);
        assert_eq!(
            samples.newest(),
            None,
            "an empty ring has no newest reading"
        );
        assert_eq!(samples.capacity(), CAPACITY);

        // Three times the capacity: the ring must wrap, not grow.
        for sequence in 0..(CAPACITY as u64 * 3) {
            samples.push(readable(sequence));
            assert!(
                samples.len() <= CAPACITY,
                "the ring grew past its capacity at {sequence}"
            );
            assert_eq!(samples.capacity(), CAPACITY, "the capacity is a constant");
        }

        assert_eq!(samples.len(), CAPACITY, "the ring stops at capacity");
        let kept = samples.snapshot();
        assert_eq!(kept.len(), CAPACITY);
        assert_eq!(
            kept.first().map(|sample| sample.sequence),
            Some(CAPACITY as u64 * 2),
            "the oldest retained reading is the one CAPACITY pushes ago"
        );
        assert_eq!(
            kept.last().map(|sample| sample.sequence),
            Some(CAPACITY as u64 * 3 - 1),
            "the newest reading was pushed last"
        );
    }

    #[test]
    fn the_newest_sample_is_the_last_one() {
        let mut samples = Samples::new();
        for sequence in 0..3 {
            samples.push(readable(sequence));
        }
        assert_eq!(samples.newest().map(|sample| sample.sequence), Some(2));

        let kept = samples.snapshot();
        assert_eq!(
            kept.last(),
            samples.newest(),
            "the last row of a snapshot is the newest reading"
        );

        // Wrap the ring: "newest" must still be the last push, not the last slot.
        for sequence in 3..(CAPACITY as u64 + 5) {
            samples.push(readable(sequence));
        }
        let last = CAPACITY as u64 + 4;
        assert_eq!(samples.newest().map(|sample| sample.sequence), Some(last));
        let kept = samples.snapshot();
        assert_eq!(kept.last(), samples.newest());
        assert_eq!(
            samples.iter().copied().collect::<Vec<Sample>>(),
            kept,
            "iteration and the snapshot agree on order"
        );
    }

    #[test]
    fn an_unreadable_reading_is_absent_rather_than_zero() {
        let absent = Sample::unreadable(7);

        assert_eq!(
            absent.sequence, 7,
            "the sequence survives an unreadable sample"
        );
        assert_eq!(absent.rss_bytes, None);
        assert_eq!(absent.window_seconds, None);
        assert_ne!(
            absent.rss_bytes,
            Some(0),
            "a refused reading must not look like a measured zero"
        );
        assert!(
            !absent.is_complete(),
            "a sample with nothing readable is not complete"
        );
        assert!(readable(0).is_complete());

        // A real zero is still a reading; only "could not read" is absence.
        assert_eq!(parse_reading(Some("0")), Some(0));
        assert_eq!(parse_reading(Some(" 1048576 ")), Some(1_048_576));
        assert_eq!(parse_reading(None), None);
        assert_eq!(parse_reading(Some("")), None);
        assert_eq!(parse_reading(Some("not a number")), None);
    }

    #[test]
    fn the_sampler_numbers_readings_in_order_and_reads_this_process() {
        let mut sampler = Sampler::start();
        let mut samples = Samples::new();

        let first = sampler.record(&mut samples);
        let second = sampler.record(&mut samples);

        assert_eq!(first.sequence, 0, "the first reading is numbered zero");
        assert_eq!(second.sequence, 1, "the sequence is monotonic");
        assert_eq!(
            samples.newest(),
            Some(&second),
            "the newest reading is last"
        );

        if !sampling_supported() {
            assert_eq!(
                second.rss_bytes, None,
                "an unsupported platform reports absence, never a zero"
            );
            return;
        }

        let rss = second
            .rss_bytes
            .expect("windows reports the working set of a live process");
        assert!(
            rss > 1_048_576,
            "a running test binary maps more than 1 MiB, got {rss}"
        );
        assert!(
            second.window_seconds.is_some(),
            "the sampling window is always readable because it is monotonic"
        );
        assert!(
            second
                .handle_count
                .expect("windows reports the handle count")
                > 0,
            "the process must own at least one handle"
        );
        assert!(
            second
                .thread_count
                .expect("windows reports the thread count")
                >= 1,
            "the test itself runs on a thread"
        );
    }

    /// Pins the semantics the field name now promises.
    ///
    /// `window_seconds` counts from the sampler's origin, so the first reading is exactly `0`
    /// even though the process running this test has already existed for longer than that, and
    /// later readings never move backwards. If this field were ever changed to real process
    /// uptime, the first assertion would fail and force the rename to be revisited deliberately
    /// instead of silently.
    #[test]
    fn the_sampling_window_starts_at_zero_and_only_grows() {
        use std::time::Duration;

        let mut sampler = Sampler::start();

        let first = sampler.sample();
        assert_eq!(
            first.window_seconds,
            Some(0),
            "the first reading defines the origin, so its window is zero"
        );
        let first_window = first.window_seconds.expect("the first window is readable");

        let second = sampler.sample();
        let second_window = second
            .window_seconds
            .expect("a window of a few milliseconds cannot overflow u64 seconds");
        assert!(
            second_window >= first_window,
            "the window cannot go backwards: {first_window} then {second_window}"
        );

        // A whole second past the origin the count must have advanced: that is what a
        // monotonic clock guarantees and a wall clock does not.
        std::thread::sleep(Duration::from_millis(1_100));
        let third = sampler.sample();
        let third_window = third
            .window_seconds
            .expect("a window of about one second cannot overflow u64 seconds");
        assert!(
            third_window >= 1,
            "a sample more than a second after the origin reports at least one second, \
             got {third_window}"
        );
        assert!(
            third_window >= second_window,
            "the window only grows: {second_window} then {third_window}"
        );
        assert_eq!(
            third.sequence, 2,
            "the window advances independently of the sequence"
        );
    }
}
