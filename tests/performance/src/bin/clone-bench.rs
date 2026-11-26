//! clone-bench —— W3「advance_once 全量克隆重构」的决策依据测量器。
//!
//! 只测量，不改任何生产代码。对应 docs/15-performance-and-docs-handoff.md §6 的三件事：
//!
//! 1. 微基准：在 1,000 / 10,000 being 下测 WorldState::clone() 的耗时；
//! 2. 拆分归因：12 个字段各自贡献多少 clone 时间与多少字节；
//! 3. 日志长度的影响：同一规模下按 tick 数把事件日志养长，看 clone 成本怎么走。
//!
//! ## 世界怎么造
//!
//! 直接复用 perf_baseline::world::build(beings, seed, archetype)（该函数是 pub，
//! 和 C1 基线用的是同一条生成 + 物化 + 通胀路径），seed 固定 1、archetype 固定
//! realistic_earth。本程序不重写任何世界生成逻辑。
//!
//! 事件日志用出货路径养长：对造好的世界调用 world_sim::advance_once 与
//! world_sim::default_registry()（47 个出货系统），跑 N 个 tick。跑得越久，日志越长。
//! tick 阶梯按升序处理，状态只往前走一次，不重复生成世界。
//!
//! ## 怎么计时
//!
//! * 每个序列预热至少 3 次 clone 并丢弃，预热不计入统计；
//! * 正式样本默认 20 次，报 nearest-rank 的 P50 / P99 与算术平均，
//!   和既有 harness 的 percentile_nearest_rank 是同一个函数、同一套定义；
//! * 测的是「clone 并保留」的语义：克隆结果放进 Vec 里，直到本序列结束才释放。
//!   因为 advance_once 第 65 行正是把这个克隆一直用到第 123 行写回，
//!   「克隆后立刻丢弃」测不到真实开销。push 进 Vec 的代价（一次结构体大小的
//!   memcpy，几十到几百字节）包含在内，忽略不计；
//! * 计时器是 std::time::Instant。tick 路径本身仍然禁止读时钟；这里读时钟的是
//!   一个独立测量二进制，不进入出货代码。
//!
//! ## 字节怎么算
//!
//! * size_of_val 只拿得到栈上/内联的字节（BTreeMap 只有节点头），拿不到堆占用；
//! * 主口径是 postcard 编码后的字节数，并且明确标注：这是编码后字节数，不是堆占用。
//!   两者量级可比但不等价：postcard 做变长整数压缩，堆上还会多出 BTreeMap 节点与分配器碎片；
//! * 交叉验证：用 K32GetProcessMemoryInfo 采进程工作集，测「保留 20 份克隆前后
//!   工作集的差值 / 份数」，这是实测的驻留字节，但受分配器复用与页面粒度影响，
//!   属于近似值，与编码字节并列给出，不互相替代。
//!
//! ## 怎么用
//!
//!     cargo run --release -p perf-baseline --bin clone-bench -- --beings 1000 --beings 10000 --json
//!
//! 选项：--beings N（可重复）、--ticks N（可重复，事件日志长度阶梯）、--samples N、
//! --warmup N、--json。缺省：beings 1000/10000、ticks 0/24/240、samples 20、warmup 3。

#![allow(clippy::cast_precision_loss)]

use std::time::Instant;

use perf_baseline::measure::TimingStats;
use perf_baseline::world;
use serde_json::{Value, json};
use world_gen::Archetype;
use world_sim::WorldState;
use world_store::{PayloadCodec, PostcardCodec};

/// 世界种子，固定 1，与 world::build 的既有测试一致。
const SEED: u64 = 1;

/// postcard 编码后字节数。这不是堆占用，只是同一份数据编码出来的长度。
///
/// 用宏而不是泛型函数，是因为 perf-baseline 的依赖清单里没有 serde（也不能新增依赖），
/// 泛型函数需要写出 `serde::Serialize` 这个约束名；宏在展开处面对具体类型，
/// 由编译器自己解析该约束，bin 里一个 serde 的标识符都不用出现。
macro_rules! encoded_bytes {
    ($value:expr) => {
        match PostcardCodec.serialize($value) {
            Ok(bytes) => u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            Err(_) => 0,
        }
    };
}

/// 默认 being 规模。
const DEFAULT_BEINGS: [usize; 2] = [1_000, 10_000];
/// 默认事件日志长度阶梯（tick 数）。
const DEFAULT_TICKS: [u64; 3] = [0, 24, 240];
/// 默认正式样本数。
const DEFAULT_SAMPLES: usize = 20;
/// 默认预热次数（任务要求至少 3 次）。
const DEFAULT_WARMUP: usize = 3;
/// 内存探针每档保留的份数（工作集差值 / 份数）。
const MEM_PROBES: usize = 20;

fn main() {
    let code = match run() {
        Ok(()) => 0,
        Err(Failure::Help) => {
            println!("{USAGE}");
            0
        }
        Err(Failure::Usage(message)) => {
            eprintln!("参数错误：{message}\n\n{USAGE}");
            2
        }
        Err(Failure::Measure(message)) => {
            eprintln!("测量失败：{message}");
            1
        }
    };
    std::process::exit(code);
}

const USAGE: &str =
    "用法：clone-bench [--beings N]... [--ticks N]... [--samples N] [--warmup N] [--json]";

/// 失败分类：参数错退出码 2（与既有 harness 一致），测量错退出码 1。
enum Failure {
    Help,
    Usage(String),
    Measure(String),
}

/// 解析后的命令行。
struct Options {
    beings: Vec<usize>,
    ticks: Vec<u64>,
    samples: usize,
    warmup: usize,
    json: bool,
}

fn run() -> Result<(), Failure> {
    let options = parse_options(std::env::args().skip(1).collect())?;
    let mut configs = Vec::new();

    for &beings in &options.beings {
        let built = world::build(beings, SEED, Archetype::RealisticEarth)
            .map_err(|error| Failure::Measure(format!("造世界失败（{beings} being）：{error}")))?;
        eprintln!(
            "== {beings} being：造好世界（locations={}、regions={}、species={}）==",
            built.facts.locations, built.facts.regions, built.facts.species
        );

        // tick 阶梯按升序走，状态只往前推进一次，不做重复生成。
        let mut ladder = options.ticks.clone();
        ladder.sort_unstable();
        ladder.dedup();

        let registry = world_sim::default_registry()
            .map_err(|error| Failure::Measure(format!("默认 registry 不可用：{error}")))?;

        let mut state = built.state;
        let mut reached = 0_u64;
        // 上一档的状态，用来观测「这一档里哪些字段真的变过」（COW 能不能省，取决于这个）。
        let mut previous: Option<WorldState> = None;
        for &ticks in &ladder {
            let mut rung_mutations = 0usize;
            while reached < ticks {
                let outcome = world_sim::advance_once(&mut state, &registry).map_err(|error| {
                    Failure::Measure(format!("advance_once 在 tick {reached} 失败：{error}"))
                })?;
                rung_mutations += outcome.mutations;
                reached += 1;
            }
            eprintln!(
                "   -- beings={beings} ticks={ticks}：事件日志 {} 条，开始量 clone --",
                state.narrative.events.len()
            );
            configs.push(measure_config(
                &state,
                beings,
                ticks,
                &options,
                rung_mutations,
                previous.as_ref(),
            ));
            previous = Some(state.clone());
        }
    }

    if options.json {
        let rendered = serde_json::to_string_pretty(&render_json(&options, &configs))
            .map_err(|error| Failure::Measure(format!("JSON 渲染失败：{error}")))?;
        println!("{rendered}");
    } else {
        println!("{}", render_text(&options, &configs));
    }
    Ok(())
}

fn parse_options(args: Vec<String>) -> Result<Options, Failure> {
    let mut beings = Vec::new();
    let mut ticks = Vec::new();
    let mut samples = DEFAULT_SAMPLES;
    let mut warmup = DEFAULT_WARMUP;
    let mut json = false;
    let mut index = 0;

    while index < args.len() {
        let flag = args[index].clone();
        index += 1;

        // 取一个取值参数；缺参数时报参数错，不 panic。
        let mut next = |name: &str| -> Result<String, Failure> {
            let raw = args
                .get(index)
                .cloned()
                .ok_or_else(|| Failure::Usage(format!("{name} 缺少取值")))?;
            index += 1;
            Ok(raw)
        };

        match flag.as_str() {
            "--beings" => {
                let raw = next("--beings")?;
                let parsed: usize = raw
                    .parse()
                    .map_err(|_| Failure::Usage(format!("--beings {raw} 不是整数")))?;
                if parsed == 0 {
                    return Err(Failure::Usage("--beings 必须大于 0".to_owned()));
                }
                beings.push(parsed);
            }
            "--ticks" => {
                let raw = next("--ticks")?;
                let parsed: u64 = raw
                    .parse()
                    .map_err(|_| Failure::Usage(format!("--ticks {raw} 不是整数")))?;
                ticks.push(parsed);
            }
            "--samples" => {
                let raw = next("--samples")?;
                let parsed: usize = raw
                    .parse()
                    .map_err(|_| Failure::Usage(format!("--samples {raw} 不是整数")))?;
                if parsed == 0 {
                    return Err(Failure::Usage("--samples 必须大于 0".to_owned()));
                }
                samples = parsed;
            }
            "--warmup" => {
                let raw = next("--warmup")?;
                warmup = raw
                    .parse()
                    .map_err(|_| Failure::Usage(format!("--warmup {raw} 不是整数")))?;
            }
            "--json" => json = true,
            "--help" | "-h" => return Err(Failure::Help),
            other => return Err(Failure::Usage(format!("未知参数 {other}"))),
        }
    }

    if beings.is_empty() {
        beings.extend_from_slice(&DEFAULT_BEINGS);
    }
    if ticks.is_empty() {
        ticks.extend_from_slice(&DEFAULT_TICKS);
    }
    Ok(Options {
        beings,
        ticks,
        samples,
        warmup,
        json,
    })
}

/// 一个字段的测量结果。
struct FieldRow {
    name: &'static str,
    timing: TimingStats,
    /// size_of_val：栈上/内联字节数。
    inline_bytes: usize,
    /// postcard 编码后字节数。不是堆占用。
    encoded_bytes: u64,
}

/// 一个 (beings, ticks) 组合的全部测量结果。
struct ConfigRow {
    beings: usize,
    ticks: u64,
    events: usize,
    alive_beings: usize,
    locations: usize,
    whole: TimingStats,
    /// 克隆后立即丢弃（分配器复用空闲块）。与 whole 的差值 = 分配/缺页成本，
    /// 也正是既有 harness 的 kernel_baseline 所测的口径。
    whole_dropped: TimingStats,
    whole_rss_bytes: Option<u64>,
    society_rss_bytes: Option<u64>,
    narrative_rss_bytes: Option<u64>,
    whole_inline_bytes: usize,
    whole_encoded_bytes: u64,
    parts_sum_p50_ns: u64,
    parts_encoded_bytes: u64,
    deviation_pct: f64,
    fields: Vec<FieldRow>,
    /// narrative 内部拆分：events（事件日志）与 minds（每个 being 一份记忆）。
    /// 这两项不进入 12 字段表，只是把 narrative 这一行拆开，回答「日志到底占多少」。
    narrative_events: FieldRow,
    narrative_minds: FieldRow,
    /// society 内部拆分：beings 本体。
    society_beings: FieldRow,
    /// 相比上一档（上一个 tick 阶梯点），哪些字段真的变过。判据是 PartialEq 观测。
    changed_since_previous_rung: Vec<(&'static str, bool)>,
    /// 走到这一档为止，这一档内累计落地了多少条 mutation（出货 driver 自己的计数）。
    mutations_in_rung: usize,
}

/// 一个字段在本 tick 是否被写过：结构体比较等价于「这一段字节有没有变化」。
///
/// 判据是 PartialEq（state 的每一段都 derive 了 Eq），所以这是**观测**，不是猜测。
fn dirty_sections(before: &WorldState, after: &WorldState) -> Vec<(&'static str, bool)> {
    vec![
        ("meta", before.meta != after.meta),
        ("physical", before.physical != after.physical),
        ("ecology", before.ecology != after.ecology),
        ("economy", before.economy != after.economy),
        ("society", before.society != after.society),
        ("civilization", before.civilization != after.civilization),
        ("polity", before.polity != after.polity),
        ("narrative", before.narrative != after.narrative),
        ("system_state", before.system_state != after.system_state),
        ("material", before.material != after.material),
        ("rules", before.rules != after.rules),
        ("world_ruleset", before.world_ruleset != after.world_ruleset),
    ]
}

fn measure_config(
    state: &WorldState,
    beings: usize,
    ticks: u64,
    options: &Options,
    tick_mutations: usize,
    previous: Option<&WorldState>,
) -> ConfigRow {
    // 预热：clone 后立即丢弃，不进统计。
    for _ in 0..options.warmup {
        drop(state.clone());
    }
    // 再完整分配、释放一轮，让随后的工作集差值尽量不受首次扩容干扰。
    drop(vec![state.clone()]);

    let whole = clone_retained(options.samples, || state.clone());
    let whole_dropped = clone_dropped(options.samples, || state.clone());
    let whole_rss_bytes = retained_bytes(MEM_PROBES, || state.clone());
    let society_rss_bytes = retained_bytes(MEM_PROBES, || state.society.clone());
    let narrative_rss_bytes = retained_bytes(MEM_PROBES, || state.narrative.clone());

    let fields = vec![
        field_row(
            "meta",
            std::mem::size_of_val(&state.meta),
            encoded_bytes!(&state.meta),
            clone_retained(options.samples, || state.meta.clone()),
        ),
        field_row(
            "physical",
            std::mem::size_of_val(&state.physical),
            encoded_bytes!(&state.physical),
            clone_retained(options.samples, || state.physical.clone()),
        ),
        field_row(
            "ecology",
            std::mem::size_of_val(&state.ecology),
            encoded_bytes!(&state.ecology),
            clone_retained(options.samples, || state.ecology.clone()),
        ),
        field_row(
            "economy",
            std::mem::size_of_val(&state.economy),
            encoded_bytes!(&state.economy),
            clone_retained(options.samples, || state.economy.clone()),
        ),
        field_row(
            "society",
            std::mem::size_of_val(&state.society),
            encoded_bytes!(&state.society),
            clone_retained(options.samples, || state.society.clone()),
        ),
        field_row(
            "civilization",
            std::mem::size_of_val(&state.civilization),
            encoded_bytes!(&state.civilization),
            clone_retained(options.samples, || state.civilization.clone()),
        ),
        field_row(
            "polity",
            std::mem::size_of_val(&state.polity),
            encoded_bytes!(&state.polity),
            clone_retained(options.samples, || state.polity.clone()),
        ),
        field_row(
            "narrative",
            std::mem::size_of_val(&state.narrative),
            encoded_bytes!(&state.narrative),
            clone_retained(options.samples, || state.narrative.clone()),
        ),
        field_row(
            "system_state",
            std::mem::size_of_val(&state.system_state),
            encoded_bytes!(&state.system_state),
            clone_retained(options.samples, || state.system_state.clone()),
        ),
        field_row(
            "material",
            std::mem::size_of_val(&state.material),
            encoded_bytes!(&state.material),
            clone_retained(options.samples, || state.material.clone()),
        ),
        field_row(
            "rules",
            std::mem::size_of_val(&state.rules),
            encoded_bytes!(&state.rules),
            // WorldRules is Copy, so .clone() here is a clippy error rather than a copy of
            // anything. The row still belongs in the table: it documents that this segment
            // costs nothing to duplicate, which is the point of measuring all twelve.
            clone_retained(options.samples, || state.rules),
        ),
        field_row(
            "world_ruleset",
            std::mem::size_of_val(&state.world_ruleset),
            encoded_bytes!(&state.world_ruleset),
            clone_retained(options.samples, || state.world_ruleset.clone()),
        ),
    ];

    // narrative / society 的内部拆分：回答「事件日志本身占多少、beings 本身占多少」。
    let narrative_events = field_row(
        "narrative.events",
        std::mem::size_of_val(&state.narrative.events),
        encoded_bytes!(&state.narrative.events),
        clone_retained(options.samples, || state.narrative.events.clone()),
    );
    let narrative_minds = field_row(
        "narrative.minds",
        std::mem::size_of_val(&state.narrative.minds),
        encoded_bytes!(&state.narrative.minds),
        clone_retained(options.samples, || state.narrative.minds.clone()),
    );
    let society_beings = field_row(
        "society.beings",
        std::mem::size_of_val(&state.society.beings),
        encoded_bytes!(&state.society.beings),
        clone_retained(options.samples, || state.society.beings.clone()),
    );

    let parts_sum_p50_ns: u64 = fields.iter().map(|field| field.timing.p50_ns).sum();
    let parts_encoded_bytes: u64 = fields.iter().map(|field| field.encoded_bytes).sum();
    let deviation_pct = if whole.p50_ns == 0 {
        0.0
    } else {
        (parts_sum_p50_ns as f64 - whole.p50_ns as f64) / whole.p50_ns as f64 * 100.0
    };

    ConfigRow {
        beings,
        ticks,
        events: state.narrative.events.len(),
        alive_beings: state
            .society
            .beings
            .values()
            .filter(|being| being.alive)
            .count(),
        locations: state.physical.locations.len(),
        whole,
        whole_dropped,
        whole_rss_bytes,
        society_rss_bytes,
        narrative_rss_bytes,
        whole_inline_bytes: std::mem::size_of_val(state),
        whole_encoded_bytes: encoded_bytes!(state),
        parts_sum_p50_ns,
        parts_encoded_bytes,
        deviation_pct,
        fields,
        narrative_events,
        narrative_minds,
        society_beings,
        changed_since_previous_rung: previous
            .map_or_else(Vec::new, |before| dirty_sections(before, state)),
        mutations_in_rung: tick_mutations,
    }
}

fn field_row(
    name: &'static str,
    inline_bytes: usize,
    encoded_bytes: u64,
    timing: TimingStats,
) -> FieldRow {
    FieldRow {
        name,
        timing,
        inline_bytes,
        encoded_bytes,
    }
}

/// 克隆 samples 次，克隆结果全部保留到本函数返回前才释放，返回耗时统计。
///
/// 保留而不是立刻丢弃，是因为 advance_once 的克隆要一直用到写回那一刻；
/// 这才是被重构的那段代码的真实开销。
fn clone_retained<T, F>(samples: usize, mut make: F) -> TimingStats
where
    F: FnMut() -> T,
{
    let mut kept: Vec<T> = Vec::with_capacity(samples);
    let mut nanos: Vec<u64> = Vec::with_capacity(samples);
    for _ in 0..samples {
        let started = Instant::now();
        let value = make();
        kept.push(value);
        nanos.push(u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX));
    }
    drop(kept);
    TimingStats::from_samples(&nanos)
}

/// 克隆 samples 次，每次**立即丢弃**，返回耗时统计。
///
/// 与 clone_retained 的差值就是「分配新内存 + 缺页」的成本：保留版每份克隆都要新开页，
/// 丢弃版让分配器直接复用上一轮刚释放的块。既有 harness 的 kernel_baseline 用的就是
/// 这个口径，所以两组数可以直接对照。
fn clone_dropped<T, F>(samples: usize, mut make: F) -> TimingStats
where
    F: FnMut() -> T,
{
    let mut nanos: Vec<u64> = Vec::with_capacity(samples);
    for _ in 0..samples {
        let started = Instant::now();
        let value = make();
        drop(value);
        nanos.push(u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX));
    }
    TimingStats::from_samples(&nanos)
}

/// 保留 count 份克隆，返回每份克隆的驻留字节（工作集差值 / 份数）。
///
/// 近似值：分配器可能复用空闲块、页面按 4 KiB 粒度计入，差值会偏小或抖动。
fn retained_bytes<T, F>(count: usize, mut make: F) -> Option<u64>
where
    F: FnMut() -> T,
{
    let before = rss::working_set_bytes()?;
    let kept: Vec<T> = (0..count).map(|_| make()).collect();
    let after = rss::working_set_bytes()?;
    let divisor = u64::try_from(kept.len().max(1)).unwrap_or(1);
    drop(kept);
    Some(after.saturating_sub(before) / divisor)
}

/// 进程工作集读数（Windows）。非 Windows 或调用失败时返回 None，报告里体现为 null。
mod rss {
    #[cfg(windows)]
    use core::ffi::c_void;

    /// PROCESS_MEMORY_COUNTERS 的字段布局（DWORD, DWORD, SIZE_T x 8）。
    #[cfg(windows)]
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

    #[cfg(windows)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    /// 当前进程的工作集字节数。
    pub fn working_set_bytes() -> Option<u64> {
        #[cfg(windows)]
        {
            // SAFETY: 传入的是本进程的伪句柄，以及一块按 PROCESS_MEMORY_COUNTERS 布局
            // 对齐的本地缓冲区；cb 声明了它的真实大小，系统不会写出边界。
            unsafe {
                let mut counters = ProcessMemoryCounters {
                    cb: u32::try_from(core::mem::size_of::<ProcessMemoryCounters>()).ok()?,
                    ..ProcessMemoryCounters::default()
                };
                let ok = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb);
                if ok == 0 {
                    return None;
                }
                u64::try_from(counters.working_set_size).ok()
            }
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

fn ns_to_us(nanos: u64) -> f64 {
    nanos as f64 / 1_000.0
}

fn mean_to_us(mean_ns: f64) -> f64 {
    mean_ns / 1_000.0
}

fn share(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64 * 100.0
    }
}

fn machine_json() -> Value {
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "cpu_identifier": std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".to_owned()),
        "logical_cpus": std::thread::available_parallelism().map(std::num::NonZeroUsize::get).unwrap_or(0),
    })
}

fn render_json(options: &Options, configs: &[ConfigRow]) -> Value {
    let configs: Vec<Value> = configs
        .iter()
        .map(|config| {
            let fields: Vec<Value> = config
                .fields
                .iter()
                .map(|field| {
                    json!({
                        "name": field.name,
                        "samples": field.timing.samples,
                        "p50_ns": field.timing.p50_ns,
                        "p50_us": ns_to_us(field.timing.p50_ns),
                        "p99_ns": field.timing.p99_ns,
                        "p99_us": ns_to_us(field.timing.p99_ns),
                        "mean_ns": field.timing.mean_ns,
                        "mean_us": mean_to_us(field.timing.mean_ns),
                        "share_of_whole_p50_pct": share(field.timing.p50_ns, config.whole.p50_ns),
                        "inline_bytes": field.inline_bytes,
                        "encoded_bytes": field.encoded_bytes,
                        "encoded_share_pct": share(field.encoded_bytes, config.whole_encoded_bytes),
                    })
                })
                .collect();
            json!({
                "beings": config.beings,
                "ticks": config.ticks,
                "events": config.events,
                "alive_beings": config.alive_beings,
                "locations": config.locations,
                "whole_clone": {
                    "samples": config.whole.samples,
                    "p50_ns": config.whole.p50_ns,
                    "p50_us": ns_to_us(config.whole.p50_ns),
                    "p99_ns": config.whole.p99_ns,
                    "p99_us": ns_to_us(config.whole.p99_ns),
                    "mean_ns": config.whole.mean_ns,
                    "mean_us": mean_to_us(config.whole.mean_ns),
                    "max_ns": config.whole.max_ns,
                },
                "whole_clone_dropped": {
                    "samples": config.whole_dropped.samples,
                    "p50_ns": config.whole_dropped.p50_ns,
                    "p50_us": ns_to_us(config.whole_dropped.p50_ns),
                    "p99_us": ns_to_us(config.whole_dropped.p99_ns),
                    "mean_ns": config.whole_dropped.mean_ns,
                    "mean_us": mean_to_us(config.whole_dropped.mean_ns),
                },
                "whole_inline_bytes": config.whole_inline_bytes,
                "whole_encoded_bytes": config.whole_encoded_bytes,
                "whole_rss_bytes_per_clone": config.whole_rss_bytes,
                "society_rss_bytes_per_clone": config.society_rss_bytes,
                "narrative_rss_bytes_per_clone": config.narrative_rss_bytes,
                "parts_sum_p50_ns": config.parts_sum_p50_ns,
                "parts_encoded_bytes": config.parts_encoded_bytes,
                "parts_vs_whole_deviation_pct": config.deviation_pct,
                "changed_since_previous_rung": config.changed_since_previous_rung.iter().map(|(name, changed)| json!({"name": name, "changed": changed})).collect::<Vec<Value>>(),
                "mutations_in_rung": config.mutations_in_rung,
                "sub_split": {
                    "narrative_events_p50_ns": config.narrative_events.timing.p50_ns,
                    "narrative_events_p50_us": ns_to_us(config.narrative_events.timing.p50_ns),
                    "narrative_events_share_of_whole_pct": share(config.narrative_events.timing.p50_ns, config.whole.p50_ns),
                    "narrative_events_encoded_bytes": config.narrative_events.encoded_bytes,
                    "narrative_minds_p50_ns": config.narrative_minds.timing.p50_ns,
                    "narrative_minds_p50_us": ns_to_us(config.narrative_minds.timing.p50_ns),
                    "narrative_minds_share_of_whole_pct": share(config.narrative_minds.timing.p50_ns, config.whole.p50_ns),
                    "narrative_minds_encoded_bytes": config.narrative_minds.encoded_bytes,
                    "society_beings_p50_ns": config.society_beings.timing.p50_ns,
                    "society_beings_p50_us": ns_to_us(config.society_beings.timing.p50_ns),
                    "society_beings_share_of_whole_pct": share(config.society_beings.timing.p50_ns, config.whole.p50_ns),
                    "society_beings_encoded_bytes": config.society_beings.encoded_bytes,
                },
                "fields": fields,
            })
        })
        .collect();

    json!({
        "bench": "clone-bench",
        "purpose": "W3 advance_once 全量克隆重构的决策依据：WorldState::clone 耗时、逐字段归因、事件日志长度影响",
        "machine": machine_json(),
        "inputs": {
            "seed": SEED,
            "archetype": "realistic_earth",
            "beings": options.beings,
            "ticks": options.ticks,
            "samples": options.samples,
            "warmup": options.warmup,
            "mem_probes": MEM_PROBES,
            "percentile": "nearest-rank",
        },
        "notes": {
            "encoded_bytes": "postcard 编码后字节数，不是堆占用",
            "rss_bytes": "进程工作集差值 / 保留份数，实测但为近似值（分配器复用与页面粒度）",
            "timing": "clone 并保留到序列结束，与 advance_once 的用法一致；含一次结构体 memcpy 的 push 代价",
            "harness_mismatch": "既有 harness 在 src/lib.rs 写了 forbid(unsafe_code)；工作集探针需要一次 FFI 调用，因此本 bin 未 forbid。它是独立的 bin target，不影响库的既有约束。",
        },
        "configs": configs,
    })
}

fn render_text(options: &Options, configs: &[ConfigRow]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let cpus = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(0);
    let cpu = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".to_owned());
    let _ = writeln!(
        out,
        "clone-bench —— WorldState::clone 微基准与逐字段归因\n\
         机器：{} / {} / profile={} / 逻辑核心 {}\n\
         CPU：{}\n\
         输入：seed={} archetype=realistic_earth beings={:?} ticks={:?}\n\
         方法：预热 {} 次（丢弃），正式样本 {} 次，nearest-rank P50/P99，clone 结果保留到序列结束\n\
         字节：inline = size_of_val（栈上/内联）；encoded = postcard 编码后字节数（不是堆占用）；rss = 工作集差值 / {} 份（近似）",
        std::env::consts::OS,
        std::env::consts::ARCH,
        profile,
        cpus,
        cpu,
        SEED,
        options.beings,
        options.ticks,
        options.warmup,
        options.samples,
        MEM_PROBES
    );

    for config in configs {
        let _ = writeln!(
            out,
            "\n=== beings={} ticks={} events={} alive={} locations={} ===",
            config.beings, config.ticks, config.events, config.alive_beings, config.locations
        );
        let _ = writeln!(
            out,
            "整体 clone：P50 {:.1} us | P99 {:.1} us | mean {:.1} us | max {:.1} us（{} 样本）",
            ns_to_us(config.whole.p50_ns),
            ns_to_us(config.whole.p99_ns),
            mean_to_us(config.whole.mean_ns),
            ns_to_us(config.whole.max_ns),
            config.whole.samples
        );
        let _ = writeln!(
            out,
            "同状态克隆后立即丢弃（分配器复用，既有 harness 的 kernel_baseline 口径）：P50 {:.1} us | mean {:.1} us → 与保留版差值 = 分配/缺页成本",
            ns_to_us(config.whole_dropped.p50_ns),
            mean_to_us(config.whole_dropped.mean_ns)
        );
        let _ = writeln!(
            out,
            "整体字节：inline {} B | encoded {} B | 实测驻留/份 {}（society {}，narrative {}）",
            config.whole_inline_bytes,
            config.whole_encoded_bytes,
            opt_bytes(config.whole_rss_bytes),
            opt_bytes(config.society_rss_bytes),
            opt_bytes(config.narrative_rss_bytes)
        );
        let _ = writeln!(
            out,
            "分段校验：12 段 P50 之和 {:.1} us，整体 {:.1} us，偏差 {:+.1}%",
            ns_to_us(config.parts_sum_p50_ns),
            ns_to_us(config.whole.p50_ns),
            config.deviation_pct
        );
        let _ = writeln!(
            out,
            "编码字节校验：12 段之和 {} B，整体 {} B",
            config.parts_encoded_bytes, config.whole_encoded_bytes
        );
        let _ = writeln!(
            out,
            "{:<14} {:>10} {:>8} {:>12} {:>8} {:>10}",
            "字段", "P50(us)", "占整体", "encoded(B)", "占字节", "inline(B)"
        );
        let mut ordered: Vec<&FieldRow> = config.fields.iter().collect();
        ordered.sort_by_key(|field| std::cmp::Reverse(field.timing.p50_ns));
        for field in ordered {
            let _ = writeln!(
                out,
                "{:<14} {:>10.1} {:>7.1}% {:>12} {:>7.1}% {:>10}",
                field.name,
                ns_to_us(field.timing.p50_ns),
                share(field.timing.p50_ns, config.whole.p50_ns),
                field.encoded_bytes,
                share(field.encoded_bytes, config.whole_encoded_bytes),
                field.inline_bytes
            );
        }
        let _ = writeln!(
            out,
            "内部拆分：society.beings {:.1} us ({:.1}%, {} B) | narrative.events {:.1} us ({:.1}%, {} B) | narrative.minds {:.1} us ({:.1}%, {} B)",
            ns_to_us(config.society_beings.timing.p50_ns),
            share(config.society_beings.timing.p50_ns, config.whole.p50_ns),
            config.society_beings.encoded_bytes,
            ns_to_us(config.narrative_events.timing.p50_ns),
            share(config.narrative_events.timing.p50_ns, config.whole.p50_ns),
            config.narrative_events.encoded_bytes,
            ns_to_us(config.narrative_minds.timing.p50_ns),
            share(config.narrative_minds.timing.p50_ns, config.whole.p50_ns),
            config.narrative_minds.encoded_bytes
        );
        if !config.changed_since_previous_rung.is_empty() {
            let dirty: Vec<&str> = config
                .changed_since_previous_rung
                .iter()
                .filter(|(_, changed)| *changed)
                .map(|(name, _)| *name)
                .collect();
            let _ = writeln!(
                out,
                "相对上一档变过的段（{} 条 mutation）：{}",
                config.mutations_in_rung,
                if dirty.is_empty() {
                    "无".to_owned()
                } else {
                    dirty.join(", ")
                }
            );
        }
    }
    out
}

fn opt_bytes(value: Option<u64>) -> String {
    match value {
        Some(bytes) => format!("{bytes} B"),
        None => "n/a（工作集探针不可用）".to_owned(),
    }
}
