//! The lightweight process snapshot behind `resource.json` (CAP-114, §4.3).
//!
//! # Why hand-written Windows calls
//!
//! `resource.json` needs four numbers — resident set size, handle count, thread count
//! and cumulative CPU time — and nothing else. A sampling crate would add a dependency
//! tree (and its own timers) for four calls that `kernel32` already exports, so this
//! module declares exactly those calls and links `kernel32`. `Cargo.lock` therefore
//! gains no crate, which is also why `just check-generated` and the boundary rules stay
//! untouched.
//!
//! # Why there is no wall clock here
//!
//! §4.3 forbids reading a clock on the tick path, and sampling is not the tick path —
//! but the rule is still honoured in the strict form: a [`ProcessSample`] carries no
//! timestamp at all. The only time-like value is `cpu_time_ms`, which is the kernel's
//! cumulative CPU accounting for this process, and (in a [`DiagnosticsSession`]) a CPU
//! *percentage* derived from the monotonic `Instant` the session was started with. The
//! percentage is therefore only meaningful inside an explicit diagnostic session, which
//! is exactly the scope the contract allows.
//!
//! # Honest limits
//!
//! * Only Windows is implemented. [`sampling_supported`] is false elsewhere and every
//!   field is `None`; the package still exports, with the reason recorded.
//! * Working-set size is the OS's current number, not a high-water mark: a world tick
//!   that briefly allocates is not visible after the fact.
//! * The CPU percentage is an average since the session started, not an instantaneous
//!   reading, and it includes any other thread in this process.

use std::sync::OnceLock;
use std::time::Instant;

use serde::{Deserialize, Serialize};

/// One point-in-time process sample.
///
/// Every numeric field is a decimal string (§2.3 / §4.7.1 wire convention for `u64`
/// counts) and `None` means "this platform or this call could not read it" — never
/// zero, which would be a lie that looks like a measurement.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessSample {
    /// Operating system the sample came from (`windows`, `linux`, ...).
    pub platform: String,
    /// Resident set size in bytes (working set on Windows).
    pub rss_bytes: Option<String>,
    /// Open handles owned by the process.
    pub handle_count: Option<String>,
    /// OS threads in the process.
    pub thread_count: Option<String>,
    /// Cumulative CPU time (user + kernel) in milliseconds, not a percentage.
    pub cpu_time_ms: Option<String>,
    /// Average CPU usage since the diagnostic session started, in milli-percent
    /// (`1250` = 12.5 %). `None` when no session was started or the window is zero.
    pub cpu_percent_milli: Option<String>,
    /// Why the fields are `None`, when they are.
    pub unavailable_reason: Option<String>,
}

/// Whether this build can sample the process at all.
#[must_use]
pub const fn sampling_supported() -> bool {
    cfg!(windows)
}

/// An explicit diagnostic session: the only thing allowed to turn cumulative CPU time
/// into a percentage.
///
/// The host creates one when the user opens the diagnostics panel (or at startup) and
/// keeps it; a percentage is then meaningful because there is a real window to average
/// over. Nothing on the tick path owns one, so no tick ever measures time.
#[derive(Debug)]
pub struct DiagnosticsSession {
    started: Instant,
    baseline_cpu_ms: Option<u64>,
}

impl DiagnosticsSession {
    /// Starts a session at "now" (monotonic clock, no wall clock).
    #[must_use]
    pub fn start() -> Self {
        Self {
            started: Instant::now(),
            baseline_cpu_ms: cumulative_cpu_ms(),
        }
    }

    /// Samples the process and expresses CPU usage as an average over the session.
    #[must_use]
    pub fn sample(&self) -> ProcessSample {
        let mut sample = sample_process();
        let elapsed_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);

        if let (Some(baseline), Some(current)) = (self.baseline_cpu_ms, cumulative_cpu_ms())
            && current >= baseline
        {
            sample.cpu_percent_milli = cpu_percent_milli(current - baseline, elapsed_ms);
        }

        sample
    }
}

/// Turns a CPU-time delta and the length of the window it was measured over into
/// milli-percent (`100_000` = one saturated core).
///
/// A zero-length window returns `None` instead of dividing: two samples taken inside the
/// same millisecond carry no rate, and inventing a denominator would print a number the
/// platform never measured. This is also the only expression in the crate that converts
/// cumulative CPU time into a percentage, so the formula has exactly one place to be wrong.
#[must_use]
pub fn cpu_percent_milli(used_ms: u64, elapsed_ms: u64) -> Option<String> {
    if elapsed_ms == 0 {
        return None;
    }
    Some((used_ms.saturating_mul(100_000) / elapsed_ms).to_string())
}

/// One sample with no session: cumulative CPU time only, no percentage.
#[must_use]
pub fn sample_process() -> ProcessSample {
    platform_sample()
}

/// The process-wide diagnostics session, started the first time something asks for it.
///
/// A percentage needs a window. A GUI process has no natural "start" to measure from, so the
/// window is "since the first sample", which is what a user looking at the panel expects:
/// the number covers the time they have had the app open.
#[must_use]
pub fn session() -> &'static DiagnosticsSession {
    static SESSION: OnceLock<DiagnosticsSession> = OnceLock::new();
    SESSION.get_or_init(DiagnosticsSession::start)
}

/// Samples the process against [`session`], so `cpu_percent_milli` is filled in once a
/// millisecond of window has passed.
#[must_use]
pub fn sample_session() -> ProcessSample {
    session().sample()
}

#[cfg(windows)]
fn cumulative_cpu_ms() -> Option<u64> {
    windows::cpu_time_100ns().map(|ticks| ticks / 10_000)
}

#[cfg(not(windows))]
fn cumulative_cpu_ms() -> Option<u64> {
    None
}

#[cfg(not(windows))]
fn platform_sample() -> ProcessSample {
    ProcessSample {
        platform: std::env::consts::OS.to_owned(),
        unavailable_reason: Some(format!(
            "process sampling is implemented for Windows only; this build runs on {}",
            std::env::consts::OS
        )),
        ..ProcessSample::default()
    }
}

#[cfg(windows)]
fn platform_sample() -> ProcessSample {
    ProcessSample {
        platform: "windows".to_owned(),
        rss_bytes: windows::working_set_bytes().map(|bytes| bytes.to_string()),
        handle_count: windows::handle_count().map(|count| u64::from(count).to_string()),
        thread_count: windows::thread_count().map(|count| count.to_string()),
        cpu_time_ms: cumulative_cpu_ms().map(|ms| ms.to_string()),
        cpu_percent_milli: None,
        unavailable_reason: None,
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    /// `PROCESS_MEMORY_COUNTERS` (`psapi.h`): two `DWORD`s followed by eight `SIZE_T`s.
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    /// `FILETIME`: two `DWORD`s, 100-nanosecond ticks since 1601.
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    impl FileTime {
        fn ticks(self) -> u64 {
            (u64::from(self.high) << 32) | u64::from(self.low)
        }
    }

    /// `THREADENTRY32` (`tlhelp32.h`): seven 32-bit fields.
    #[repr(C)]
    #[derive(Default)]
    struct ThreadEntry32 {
        size: u32,
        usage: u32,
        thread_id: u32,
        owner_process_id: u32,
        base_priority: i32,
        delta_priority: i32,
        flags: u32,
    }

    /// `TH32CS_SNAPTHREAD`.
    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentProcessId() -> u32;
        fn GetProcessHandleCount(process: *mut c_void, count: *mut u32) -> i32;
        fn GetProcessTimes(
            process: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> *mut c_void;
        fn Thread32First(snapshot: *mut c_void, entry: *mut ThreadEntry32) -> i32;
        fn Thread32Next(snapshot: *mut c_void, entry: *mut ThreadEntry32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    /// `INVALID_HANDLE_VALUE`.
    const INVALID_HANDLE_VALUE: isize = -1;

    pub(super) fn working_set_bytes() -> Option<u64> {
        let mut counters = ProcessMemoryCounters {
            cb: u32::try_from(std::mem::size_of::<ProcessMemoryCounters>()).ok()?,
            ..ProcessMemoryCounters::default()
        };
        // SAFETY: `GetCurrentProcess` takes no arguments and always returns a
        // pseudo-handle; `counters` is a valid, correctly sized `PROCESS_MEMORY_COUNTERS`
        // whose `cb` field the API requires.
        let ok =
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        (ok != 0).then(|| u64::try_from(counters.working_set_size).unwrap_or(u64::MAX))
    }

    pub(super) fn handle_count() -> Option<u32> {
        let mut count = 0u32;
        // SAFETY: the pseudo-handle is always valid and `count` is a live `u32`.
        let ok = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) };
        (ok != 0).then_some(count)
    }

    pub(super) fn cpu_time_100ns() -> Option<u64> {
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        // SAFETY: every pointer is a distinct live `FILETIME` for the duration of the
        // call, and the process pseudo-handle is always valid.
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        (ok != 0).then(|| kernel.ticks().saturating_add(user.ticks()))
    }

    pub(super) fn thread_count() -> Option<u64> {
        // SAFETY: `CreateToolhelp32Snapshot` takes plain integers; the returned handle
        // is checked against `INVALID_HANDLE_VALUE` before use and closed below.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot as isize == INVALID_HANDLE_VALUE {
            return None;
        }

        // SAFETY: the pseudo-handle is valid for this call.
        let own_pid = unsafe { GetCurrentProcessId() };
        let mut entry = ThreadEntry32 {
            size: u32::try_from(std::mem::size_of::<ThreadEntry32>()).ok()?,
            ..ThreadEntry32::default()
        };

        let mut threads: u64 = 0;
        // SAFETY: `snapshot` is a live snapshot handle and `entry.size` is the layout
        // size the toolhelp API requires.
        let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
        while more {
            if entry.owner_process_id == own_pid {
                threads += 1;
            }
            // SAFETY: same live snapshot handle and the same entry buffer, which the API
            // rewrites in place.
            more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
        }

        // SAFETY: the snapshot handle was opened by `CreateToolhelp32Snapshot` above and
        // is closed exactly once here.
        let _ = unsafe { CloseHandle(snapshot) };
        Some(threads)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_reports_this_process_when_the_platform_supports_it() {
        let sample = sample_process();
        assert_eq!(sample.platform, std::env::consts::OS);

        if !sampling_supported() {
            assert!(
                sample.unavailable_reason.is_some(),
                "an unsupported platform must say why instead of reporting zeros"
            );
            return;
        }

        let rss: u64 = sample
            .rss_bytes
            .as_deref()
            .expect("windows reports the working set")
            .parse()
            .expect("decimal string");
        assert!(
            rss > 1_048_576,
            "a Tauri-less test binary still maps > 1 MiB, got {rss}"
        );

        let handles: u64 = sample
            .handle_count
            .as_deref()
            .expect("windows reports the handle count")
            .parse()
            .expect("decimal string");
        assert!(handles > 0, "the process must own at least one handle");

        let threads: u64 = sample
            .thread_count
            .as_deref()
            .expect("windows reports the thread count")
            .parse()
            .expect("decimal string");
        assert!(threads >= 1, "the test itself runs on a thread");

        let cpu: u64 = sample
            .cpu_time_ms
            .as_deref()
            .expect("windows reports cumulative cpu time")
            .parse()
            .expect("decimal string");
        assert!(
            cpu < 86_400_000,
            "cumulative cpu time is a small number, got {cpu}"
        );
        assert!(
            sample.cpu_percent_milli.is_none(),
            "a bare sample has no session window, so it must not claim a percentage"
        );
    }

    #[test]
    fn a_session_turns_cpu_time_into_a_percentage_without_a_wall_clock() {
        if !sampling_supported() {
            return;
        }
        let session = DiagnosticsSession::start();
        // Burn a little CPU so a percentage is measurable rather than zero.
        let mut accumulator: u64 = 0;
        for index in 0..2_000_000u64 {
            accumulator = accumulator.wrapping_add(index.rotate_left(7));
        }
        assert_ne!(accumulator, 0);

        let sample = session.sample();
        let percent: u64 = sample
            .cpu_percent_milli
            .as_deref()
            .expect("a session of non-zero length reports a percentage")
            .parse()
            .expect("decimal string");
        // The sample is process-wide, and `cargo test` runs this test alongside every
        // other test thread of the same binary, so the process can legitimately burn more
        // than one core. Bound it by the machine's parallelism instead of by one core.
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        let ceiling = 100_000u64.saturating_mul(cores as u64);
        assert!(
            percent <= ceiling,
            "a process cannot exceed 100 % per core ({cores} cores), got {percent}"
        );
    }

    #[test]
    fn a_zero_length_window_has_no_percentage_instead_of_a_division_by_zero() {
        assert_eq!(cpu_percent_milli(12, 0), None);
        assert_eq!(cpu_percent_milli(0, 0), None);
        assert_eq!(cpu_percent_milli(12, 1_000), Some("1200".to_owned()));
    }
}
