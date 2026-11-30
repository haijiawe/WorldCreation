//! `resource.json` 背后的轻量进程快照（CAP-114，§4.3）。
//!
//! # 为什么手写 Windows 调用
//!
//! `resource.json` 需要四个数字——常驻内存大小、句柄数、线程数和累计 CPU 时间——
//! 除此之外别无他物。一个采样 crate 会为 `kernel32` 已导出的四个调用引入一棵依赖树
//! （以及它自己的定时器），因此本模块只声明这几个调用并链接 `kernel32`。这样一来
//! `Cargo.lock` 不会新增任何 crate，这也是 `just check-generated` 与边界规则保持
//! 不变的原因。
//!
//! # 为什么这里没有墙钟
//!
//! §4.3 禁止在 tick 路径上读取时钟，而采样并不在 tick 路径上——但规则仍以严格形式
//! 得到遵守：[`ProcessSample`] 完全不携带时间戳。唯一类似时间的值是 `cpu_time_ms`，
//! 它是内核为本进程累计的 CPU 记账；以及在 [`DiagnosticsSession`] 中由会话启动时所用的
//! 单调 `Instant` 推算出的 CPU *百分比*。因此该百分比只在显式诊断会话内才有意义，
//! 而这正是契约允许的范围。
//!
//! # 诚实的局限
//!
//! * 仅实现了 Windows。其它平台上 [`sampling_supported`] 为 false，所有字段都是
//!   `None`；该包仍会导出，并记录原因。
//! * 工作集大小是操作系统的当前数值，而非高水位标记：一次短暂分配内存的世界 tick
//!   事后并不可见。
//! * CPU 百分比是自会话启动以来的平均值，而非瞬时读数，且包含本进程中的任何其它线程。

use std::sync::OnceLock;
use std::time::Instant;

use serde::{Deserialize, Serialize};

/// 一个时间点上的进程采样。
///
/// 每个数值字段都是十进制字符串（§2.3 / §4.7.1 针对 `u64` 计数的线上约定），
/// `None` 表示「此平台或此调用无法读取它」——绝不为零，那会是一个看似测量的谎言。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessSample {
    /// 采样来自的操作系统（`windows`、`linux`……）。
    pub platform: String,
    /// 常驻内存大小，单位为字节（Windows 上为工作集）。
    pub rss_bytes: Option<String>,
    /// 该进程持有的打开句柄数。
    pub handle_count: Option<String>,
    /// 进程中的操作系统线程数。
    pub thread_count: Option<String>,
    /// 累计 CPU 时间（用户态 + 内核态），单位为毫秒，不是百分比。
    pub cpu_time_ms: Option<String>,
    /// 自诊断会话启动以来的平均 CPU 使用率，单位为千分比
    /// （`1250` = 12.5%）。当未启动会话或窗口为零时为 `None`。
    pub cpu_percent_milli: Option<String>,
    /// 字段为 `None` 时的原因（若确为 `None`）。
    pub unavailable_reason: Option<String>,
}

/// 此构建是否能够采样进程。
#[must_use]
pub const fn sampling_supported() -> bool {
    cfg!(windows)
}

/// 一个显式诊断会话：唯一允许把累计 CPU 时间换算成百分比的东西。
///
/// 宿主在用户打开诊断面板时（或启动时）创建一个并持有它；此时百分比才有意义，
/// 因为存在一个真实的窗口可供平均。tick 路径上没有任何东西持有它，
/// 因此没有任何 tick 去测量时间。
#[derive(Debug)]
pub struct DiagnosticsSession {
    started: Instant,
    baseline_cpu_ms: Option<u64>,
}

impl DiagnosticsSession {
    /// 在「现在」启动一个会话（单调时钟，不使用墙钟）。
    #[must_use]
    pub fn start() -> Self {
        Self {
            started: Instant::now(),
            baseline_cpu_ms: cumulative_cpu_ms(),
        }
    }

    /// 采样进程并将 CPU 使用率表示为会话期间的平均值。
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

/// 把一段 CPU 时间增量及其测量窗口长度换算成千分比（`100_000` = 一个饱和核心）。
///
/// 零长度窗口返回 `None` 而不是做除法：同一毫秒内取得的两个采样不携带任何速率，
/// 编造一个分母会打印出平台从未测量过的数字。这也是本 crate 中唯一把累计 CPU 时间
/// 换算成百分比的表达式，因此该公式只有一处可能出错。
#[must_use]
pub fn cpu_percent_milli(used_ms: u64, elapsed_ms: u64) -> Option<String> {
    if elapsed_ms == 0 {
        return None;
    }
    Some((used_ms.saturating_mul(100_000) / elapsed_ms).to_string())
}

/// 一个无会话的采样：只有累计 CPU 时间，没有百分比。
#[must_use]
pub fn sample_process() -> ProcessSample {
    platform_sample()
}

/// 进程范围的诊断会话，在第一次有东西请求它时启动。
///
/// 百分比需要一个窗口。一个 GUI 进程没有天然的「起点」可供测量，因此窗口取「自第一次
/// 采样以来」，这也正是查看面板的用户所期望的：该数值覆盖了他们让应用打开的那段时间。
#[must_use]
pub fn session() -> &'static DiagnosticsSession {
    static SESSION: OnceLock<DiagnosticsSession> = OnceLock::new();
    SESSION.get_or_init(DiagnosticsSession::start)
}

/// 针对 [`session`] 采样进程，因此一旦窗口过去至少一毫秒，`cpu_percent_milli`
/// 就会被填入。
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

    /// `PROCESS_MEMORY_COUNTERS`（`psapi.h`）：两个 `DWORD` 后跟八个 `SIZE_T`。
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

    /// `FILETIME`：两个 `DWORD`，自 1601 年起的 100 纳秒 tick。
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

    /// `THREADENTRY32`（`tlhelp32.h`）：七个 32 位字段。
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

    /// `TH32CS_SNAPTHREAD`。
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

    /// `INVALID_HANDLE_VALUE`。
    const INVALID_HANDLE_VALUE: isize = -1;

    pub(super) fn working_set_bytes() -> Option<u64> {
        let mut counters = ProcessMemoryCounters {
            cb: u32::try_from(std::mem::size_of::<ProcessMemoryCounters>()).ok()?,
            ..ProcessMemoryCounters::default()
        };
        // SAFETY：`GetCurrentProcess` 不接受参数，总是返回一个伪句柄；`counters` 是一个
        // 有效且大小正确的 `PROCESS_MEMORY_COUNTERS`，其 `cb` 字段是 API 所要求的。
        let ok =
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        (ok != 0).then(|| u64::try_from(counters.working_set_size).unwrap_or(u64::MAX))
    }

    pub(super) fn handle_count() -> Option<u32> {
        let mut count = 0u32;
        // SAFETY：伪句柄始终有效，且 `count` 是一个存活的 `u32`。
        let ok = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) };
        (ok != 0).then_some(count)
    }

    pub(super) fn cpu_time_100ns() -> Option<u64> {
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        // SAFETY：在调用期间，每个指针都是各自独立且存活的 `FILETIME`，且进程伪句柄始终有效。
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
        // SAFETY：`CreateToolhelp32Snapshot` 接受普通整数；返回的句柄在使用前会与
        // `INVALID_HANDLE_VALUE` 比较，并在下方关闭。
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot as isize == INVALID_HANDLE_VALUE {
            return None;
        }

        // SAFETY：本次调用中伪句柄有效。
        let own_pid = unsafe { GetCurrentProcessId() };
        let mut entry = ThreadEntry32 {
            size: u32::try_from(std::mem::size_of::<ThreadEntry32>()).ok()?,
            ..ThreadEntry32::default()
        };

        let mut threads: u64 = 0;
        // SAFETY：`snapshot` 是存活的快照句柄，`entry.size` 是 toolhelp API 所需的布局大小。
        let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
        while more {
            if entry.owner_process_id == own_pid {
                threads += 1;
            }
            // SAFETY：同一存活的快照句柄与同一个 entry 缓冲区，API 会就地重写它。
            more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
        }

        // SAFETY：该快照句柄由上面的 `CreateToolhelp32Snapshot` 打开，并在此处恰好关闭一次。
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
        // 消耗一点 CPU，让百分比可测而非为零。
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
        // 该采样是进程范围的，而 `cargo test` 会让本测试与同一二进制的其它所有测试线程
        // 一起运行，因此进程可能合法地消耗超过一个核心。以机器的并行度而非单核心来给它设上界。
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
