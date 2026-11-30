//! 有界的资源采样：支撑报告所依据的数值证据。
//!
//! # 本模块的用途
//!
//! [`Sample`] 是对本进程在某一时刻占用机器资源情况的一次读数，
//! [`Samples`] 是保留最近 [`CAPACITY`] 次读数的定容环形缓冲区。
//! 有界本身就是关键：支撑报告需要“进程在出问题之前那一刻是什么样子”，
//! 而无界的历史会让长时间运行的 GUI 一直增长，直到机器察觉——
//! 把一个诊断装置变成它本该描述的那个故障。
//!
//! 正是这一层让 §4.4 的计数器不再只是测试专用。 [`super::metrics`] 里的计数器
//! 回答“产品做了什么”；它们无法回答“那花了多少代价”，因为计数器在 tick 路径上
//! 递增，不能触碰 OS。采样只在诊断导出请求时才运行，所以代价落在支撑面，而不是某一帧上。
//!
//! # 这些数字从哪来，以及为什么本文件不含 `unsafe`
//!
//! [`super::sample`] 已经拥有 `resource.json` 所需的手写 `kernel32` 声明——
//! 常驻集大小、句柄数和线程数——并通过 **安全** 函数
//! [`super::sample::sample_process`] 暴露它们；该函数把每次读数都报告为
//! `Option<...>`，并自带 `unavailable_reason`。本模块调用该函数并解析它返回的
//! 十进制字符串；它自己不做任何 FFI 声明、不链接任何东西、不新增任何依赖，
//! 因此 `Cargo.lock` 和边界规则都不受其影响。
//!
//! 这也意味着“缺失，而非零”的规则是继承来的，而不是被重新发明：这里的每次读数都是
//! `Option`，平台拒绝的读数保持为 `None`。常驻集大小为 `0` 是 OS 对活进程绝不会返回的
//! 数字，所以报告它看起来会和一真实测量一模一样——见
//! `an_unreadable_reading_is_absent_rather_than_zero`。
//!
//! # 确定性红线
//!
//! §4.3 禁止模拟读取时钟，而诊断是 tick 路径之外的支撑面，因此它可以读取时钟。
//! 有两条规则防止这一点渗入产品： [`Sample`] **不带时间戳，也不带 `Instant`**——只有一个
//! 记录次数的单调 `sequence`——并且 tick 路径上没有任何东西调用本模块。因此快照不可能
//! 依赖它是在 *何时* 采集的；同一进程的两次导出只在数字上不同，绝不在顺序或形状上不同。
//! [`Sample::window_seconds`] 是唯一一个类似时间的值，它只是整秒数的普通 `u64` 计数，
//! 不是时钟读数。
//!
//! # 诚实说明的局限
//!
//! * [`采样窗口`](Sample::window_seconds) 是从采样器的起点（本进程采集的第一个样本）
//!   起算的，**而非**从 OS 创建进程的那一刻起算，正因如此它按其所度量的东西命名。
//!   真实的进程年龄需要 `GetProcessTimes` 的创建 `FILETIME`——`super::sample` 确实
//!   读了它，但保持私有：它只从中返回 `kernel` + `user` ticks，并不暴露创建时间，
//!   所以这里没有安全来源，本模块也不得自行新增 FFI。这个数字仍然是单调的、仍然以
//!   整秒为单位；它只是相对于采样而言，报告不得把它称作运行时长（uptime）。
//! * 只有 Windows 才报告常驻集大小、句柄数和线程数，因为只有 [`super::sample`] 实现
//!   了那些调用。在任何其他平台上，这些读数每一个都是 `None`，只存在序列号和窗口。
//! * 每次读数要花四次内核查询（其中一次会遍历进程表），所以样本按每次导出采集，
//!   而不是每帧采集，并且在 [`super::switch::enabled`] 为 false 时绝不采集。
//!
//! # 传输格式
//!
//! 这些字段在内存中故意是 `u64`——样本是算术，不是文本——而且这里不决定任何
//! `serde` 表示。报告构建器把它们转换成 §4.7.1 的十进制字符串，正如
//! [`super::sample::ProcessSample`] 已经做的那样，这样一个生命周期计数器就不会
//! 悄悄经由 JSON double 发生舍入。

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::sample::sample_process;

/// 环形缓冲区保留多少次读数。
///
/// 十六次足以显示用户在一次会话中产生的几次导出里的趋势，又小到整个环只有几百字节：
/// 一个 `Sample` 是五个整数，所以整个环落在一个缓存行组里，快照起来 `Copy` 级廉价。
pub const CAPACITY: usize = 16;

/// 对本进程自身资源占用情况的一次读数。
///
/// 每个字段都是整数，所以 `Sample` 是 `Copy`、可比较、易于保存；读数的缺失是 `None`，
/// 绝不是 `0`。这里故意没有时间戳：为什么这是确定性红线见模块文档。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Sample {
    /// 由 [`Sampler`] 分配的单调索引：该采样器采集的第一次读数为 `0`，之后每读一次加一。
    ///
    /// 它是结构体中唯一的排序键。与时钟不同，它不会倒退、不会重复，也不会在机器
    /// 墙钟被校正时跳跃；而且由于它由采样器分配，即便两次读数落在同一秒内，
    /// “最新”也是有明确定义的。
    pub sequence: u64,
    /// 常驻集大小，以字节计（Windows 工作集）；平台无法查询时为 `None`。
    pub rss_bytes: Option<u64>,
    /// 自本采样器起点（它采集的第一个样本）起的整秒数，所以第一次读数总是 `0`，
    /// 之后每次都不小于它；只有当窗口溢出 `u64` 秒时才为 `None`。
    ///
    /// 它是 **采样窗口**，不是进程年龄：粘贴到支撑请求里的人不得把它读成运行时长，
    /// 因为每当一个全新的 [`Sampler`] 启动时它就会重置（包括 [`reset_samples`]），
    /// 而且它对本进程被 OS 运行了多久一无所知。至于为什么在这里够不到进程创建时间，见模块文档。
    pub window_seconds: Option<u64>,
    /// 本进程拥有的打开句柄数；平台无法查询时为 `None`。
    pub handle_count: Option<u64>,
    /// 本进程中的 OS 线程数；平台无法查询时为 `None`。
    pub thread_count: Option<u64>,
}

impl Sample {
    /// 所有读数都缺失的样本。
    ///
    /// 这是不支持的平台所产生的形状，也是测试用来钉住“缺失不是零”的形状。序列号仍由
    /// 调用方提供，因为即便一个完全无法读取的样本也确实发生在序列中一个确定的位置。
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

    /// 本样本中每一项平台读数是否都实际取到了。
    ///
    /// 报告用它一次性地说明“采样不可用”，而不是打印四个空白，让读者去猜进程是空闲
    /// 还是无法测量。
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.rss_bytes.is_some()
            && self.window_seconds.is_some()
            && self.handle_count.is_some()
            && self.thread_count.is_some()
    }
}

/// 将一次十进制字符串读数解析为整数。
///
/// 任何不是 `u64` 的东西——`None`、空串、回答出意外形状的平台——都会变成 `None`。
/// 它绝不能变成 `Some(0)`：`"0"` 是合法的测量值（进程确实可能拥有零个某物），
/// 必须与“没人问过”保持可区分。
fn parse_reading(value: Option<&str>) -> Option<u64> {
    value?.trim().parse::<u64>().ok()
}

/// 读取一个样本并为它编号。
///
/// 起点是该采样器创建时所带的 `Instant`；`Instant` 是单调的，所以由它产生的窗口
/// 不会被墙钟校正移动。送达报告的结构体仍然只持有整数。
#[derive(Debug)]
pub struct Sampler {
    /// 本采样器从何时开始计算它的窗口。绝不离开本模块。
    origin: Instant,
    /// 下一个样本将收到的序列号。
    next_sequence: u64,
}

impl Sampler {
    /// 窗口从此刻开始的采样器。
    #[must_use]
    pub fn start() -> Self {
        Self {
            origin: Instant::now(),
            next_sequence: 0,
        }
    }

    /// 读取一次进程并返回编号后的读数。
    ///
    /// OS 拒绝的读数在该字段报告为 `None`，这样一个只能部分读取的平台（或一个未带
    /// 诊断支持编译的构建）仍会产出一个带序列号和窗口的样本，而不是整体失败。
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

    /// 读取一次进程，把它追加到 `samples`，并返回它。
    ///
    /// 通过采样器追加是分配序列号的唯一途径，所以由一个采样器填充的环，序列号总是
    /// 严格递增的。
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

/// 最近读数的定容环形缓冲区。
///
/// 槽位从不重新分配，也从不增长：一旦存满 [`CAPACITY`] 次读数，下一次读取就会覆盖最旧的
/// 一次。因此调用方可以把它放在 `static` 里，一个持续一年的会话也仍然只保留十六个样本。
#[derive(Debug, Clone)]
pub struct Samples {
    /// 存储，在构造时一次性分配。
    slots: [Option<Sample>; CAPACITY],
    /// 下一次 push 写入的位置（环满之后即最旧的槽位）。
    next: usize,
    /// 已填满多少个槽位：`min(pushes, CAPACITY)`。
    len: usize,
}

impl Samples {
    /// 一个空的环。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: [None; CAPACITY],
            next: 0,
            len: 0,
        }
    }

    /// 环一次能容纳多少次读数。
    #[must_use]
    pub const fn capacity(&self) -> usize {
        CAPACITY
    }

    /// 它当前容纳多少次读数（永远 `<=` [`CAPACITY`]）。
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// 环是否不含任何读数。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 追加一次读数；环满时丢弃最旧的一次。
    pub fn push(&mut self, sample: Sample) {
        self.slots[self.next] = Some(sample);
        self.next = (self.next + 1) % CAPACITY;
        if self.len < CAPACITY {
            self.len += 1;
        }
    }

    /// 最近的一次读数；还没有采过样时为 `None`。
    #[must_use]
    pub fn newest(&self) -> Option<&Sample> {
        if self.len == 0 {
            return None;
        }
        self.slots[(self.next + CAPACITY - 1) % CAPACITY].as_ref()
    }

    /// 按采集顺序排列的读数，最旧的在前。
    ///
    /// 迭代顺序正是让快照可复现的东西：它取决于采样器分配的序列号，绝不取决于时钟。
    pub fn iter(&self) -> impl Iterator<Item = &Sample> + '_ {
        (0..self.len).filter_map(move |offset| self.slot(offset))
    }

    /// 按采集顺序排列的读数，最旧的在前，作为一个自有列表。
    #[must_use]
    pub fn snapshot(&self) -> Vec<Sample> {
        self.iter().copied().collect()
    }

    /// 位于最旧的保留读数之后第 `offset` 个的槽位。
    fn slot(&self, offset: usize) -> Option<&Sample> {
        if offset >= self.len {
            return None;
        }
        // 环一旦回绕，最旧的读数就位于 `next`；在此之前位于 `0`。
        let start = if self.len < CAPACITY { 0 } else { self.next };
        self.slots[(start + offset) % CAPACITY].as_ref()
    }
}

impl Default for Samples {
    fn default() -> Self {
        Self::new()
    }
}

/// 诊断导出背后进程级的采样器与环。
///
/// 采用单一注册表而不是穿过每一层的句柄，理由与计数器是单一 `static` 相同：资源历史是
/// 关于进程的遥测，而不是模拟状态，所以把它做成 `projection_query` 的参数会把可观测性
/// 关注点塞进领域接缝。需要隔离的测试直接使用 [`Sampler`] 和 [`Samples`]。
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

/// 进程级注册表，首次使用时创建。
///
/// 用 `Mutex`（而非原子操作），因为一个十六样本的环是一个很小的临界区，而读到半截的
/// “哪个槽位最新”比这把锁更糟；采样是按导出发生的，所以某一帧上没有任何东西与它争用。
fn global() -> &'static Mutex<Registry> {
    static GLOBAL: OnceLock<Mutex<Registry>> = OnceLock::new();
    GLOBAL.get_or_init(|| Mutex::new(Registry::new()))
}

/// 采集一个样本进入进程级的环并返回它。
///
/// 当诊断被关闭时返回 `None`——且不采样——与 [`super::switch::record`] 保持一致：
/// 关闭了诊断的用户不得为内核查询付出代价。中毒的锁会被恢复而不是向上传播：环是诊断用的，
/// 丢失遥测不是让支撑导出失败的理由。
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

/// 进程级的环当前持有的读数，最旧的在前。
///
/// 最多 [`CAPACITY`] 行，并且在 [`record_sample`] 至少运行一次之前为空。
#[must_use]
pub fn recent_samples() -> Vec<Sample> {
    let registry = global().lock().unwrap_or_else(PoisonError::into_inner);
    registry.samples.snapshot()
}

/// 丢弃进程级历史并重启采样窗口。
///
/// 仅用于测试隔离：真实导出从不需要它，而每次导出都清空环，恰恰会抹掉报告存在意义所在
/// 的那段历史。
pub fn reset_samples() {
    let mut registry = global().lock().unwrap_or_else(PoisonError::into_inner);
    registry.sampler = Sampler::start();
    registry.samples = Samples::new();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::sample::sampling_supported;

    /// 一个每个字段都带有醒目、可读数字的样本，好让测试仅凭序列号就能分辨哪次读数在环中存活。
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

        // 三倍容量：环必须回绕，而不是增长。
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

        // 让环回绕：“最新”仍必须是最后一次 push，而不是最后一个槽位。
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

        // 真实零仍然是读数；只有“无法读取”才是缺失。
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

    /// 钉住字段名现在所承诺的语义。
    ///
    /// `window_seconds` 从采样器起点起算，所以第一次读数恰好是 `0`，即使运行本测试的进程
    /// 早已存在得比这更久；而且之后的读数绝不会倒退。如果这个字段有朝一日被改成真实的进程
    /// 运行时长，第一条断言就会失败，从而迫使这次改名被刻意重新审视，而不是悄悄发生。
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

        // 超过起点整整一秒后，计数必须已经前进：这正是单调时钟保证、
        // 而墙钟不能保证的事情。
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
