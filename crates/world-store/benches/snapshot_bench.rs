//! 编解码器测量：postcard（冻结的默认方案）对比 bincode（仅调试/测量用）。
//!
//! **仅供开发的测量目标。** 这是 `world-store` 中唯一读取墙钟（`Instant::now()`）的地方，
//! 之所以允许，是因为它位于 `benches/`：这里的代码都不会链接进库，
//! 也绝不能从确定性提交路径调用。世界时间是整数逻辑时间；在 `src/` 或 `tests/` 中读取单调时钟
//! 会破坏重放，这就是确定性代码边界检查在那里禁止它的原因。
//!
//! 用 `cargo bench -p world-store` 运行（`bench` 配置像 release 一样优化；
//! debug 构建测出来的是 `rustc` 没做内联的影响，而不是编解码器本身）。
//!
//! 载荷是来自 `world_store::synthetic` 的合成世界状态聚合体，大小按请求的总字节数调整。
//! 每个上报的数字都是在本进程、本机实测得到的；README 引用原始输出，而不是四舍五入后的摘要。
//!
//! 每个（场景，编解码器）的协议：
//!
//! 1. 编码 + 解码一次并断言值能往返（这样快速但错误的编解码器无法胜出）；
//! 2. `WARMUP` 次不计时的迭代；
//! 3. `runs` 次计时编码，然后 `runs` 次计时解码；
//! 4. 报告墙钟时间中位数（p50）及由此算出的吞吐量。
//!
//! 解码计时对每个编解码器复用同一个编码缓冲区，因此测的是解析，而不是新字节向量的分配。

use std::time::{Duration, Instant};

use world_store::{AggregateBatch, BincodeCodec, Codec, PayloadCodec, PostcardCodec, Scale};

/// 计时前的预热迭代次数。
const WARMUP: usize = 3;

/// 一个被测量的配置。
struct Scenario {
    /// 用于达到目标总大小的实例形状。
    scale: Scale,
    /// 请求的总载荷字节数。
    target_bytes: usize,
    /// 计时重复次数（大载荷时较小，以缩短运行时间）。
    runs: usize,
}

/// 一个（场景，编解码器）组合的测量结果。
struct Measurement {
    codec: Codec,
    payload_bytes: usize,
    ser_p50: Duration,
    de_p50: Duration,
}

fn main() {
    println!("## Codec measurement: postcard vs bincode");
    println!();
    println!(
        "- machine: {} {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("- profile: bench (release-like optimizations, `cargo bench`)");
    println!(
        "- target: `benches/snapshot_bench.rs` (dev-only measurement, not linked into the library)"
    );
    println!("- warmup: {WARMUP} iterations per codec per scenario; medians reported (p50)");
    println!(
        "- payload: `world_store::synthetic::AggregateBatch` (world-state aggregate shape, \
         deterministic filler)"
    );
    println!();

    let scenarios = [
        Scenario {
            scale: Scale::Small,
            target_bytes: 1 << 20,
            runs: 15,
        },
        Scenario {
            scale: Scale::Large,
            target_bytes: 1 << 20,
            runs: 15,
        },
        Scenario {
            scale: Scale::Large,
            target_bytes: 64 << 20,
            runs: 7,
        },
    ];

    println!(
        "| scenario | instances | codec | payload | encode p50 | encode | decode p50 | decode |"
    );
    println!("|---|---:|---|---:|---:|---:|---:|---:|");

    for scenario in &scenarios {
        let batch = AggregateBatch::synthetic(scenario.scale, scenario.target_bytes);
        let label = format!(
            "{} → target {}",
            scenario.scale.name(),
            human_bytes(scenario.target_bytes)
        );

        let mut measurements: Vec<Measurement> = Codec::ALL
            .iter()
            .copied()
            // postcard 优先：它是冻结的默认方案。
            .rev()
            .map(|codec| measure(&batch, codec, scenario.runs))
            .collect();
        measurements.sort_by_key(|measurement| measurement.payload_bytes);

        for measurement in &measurements {
            println!(
                "| {label} | {} | {} | {} | {:.2} ms | {:.1} MiB/s | {:.2} ms | {:.1} MiB/s |",
                batch.instance_count,
                measurement.codec.name().to_owned()
                    + if measurement.codec.is_debug_only() {
                        " (debug)"
                    } else {
                        " (v1)"
                    },
                human_bytes(measurement.payload_bytes),
                millis(measurement.ser_p50),
                mib_per_second(measurement.payload_bytes, measurement.ser_p50),
                millis(measurement.de_p50),
                mib_per_second(measurement.payload_bytes, measurement.de_p50),
            );
        }

        // 本场景下的跨编解码器大小对比。
        if let (Some(smallest), Some(largest)) = (measurements.first(), measurements.last())
            && smallest.payload_bytes > 0
        {
            println!(
                "| {label} | | size ratio {} / {} = {:.3}× | | | | |",
                largest.codec.name(),
                smallest.codec.name(),
                largest.payload_bytes as f64 / smallest.payload_bytes as f64,
            );
        }
        println!();
    }
}

fn measure(batch: &AggregateBatch, codec: Codec, runs: usize) -> Measurement {
    // 1. 正确性关口：不能往返的编解码器不是快，而是坏了。
    let probe = if codec == Codec::Postcard {
        PostcardCodec.serialize(batch).expect("postcard encode")
    } else {
        BincodeCodec.serialize(batch).expect("bincode encode")
    };
    let decoded: AggregateBatch = if codec == Codec::Postcard {
        PostcardCodec.deserialize(&probe).expect("postcard decode")
    } else {
        BincodeCodec.deserialize(&probe).expect("bincode decode")
    };
    assert_eq!(&decoded, batch, "codec {codec} failed the round-trip gate");
    let payload_bytes = probe.len();

    // 2. 预热（不计入计时样本）。
    for _ in 0..WARMUP {
        let bytes = codec.serialize(batch).expect("encode");
        let _: AggregateBatch = codec.deserialize(&bytes).expect("decode");
    }

    // 3. 计时编码。
    let mut ser_samples = Vec::with_capacity(runs);
    let mut encoded = Vec::new();
    for _ in 0..runs {
        let start = Instant::now();
        encoded = codec.serialize(batch).expect("encode");
        ser_samples.push(start.elapsed());
    }
    assert_eq!(encoded.len(), payload_bytes);

    // 4. 对同一缓冲区的计时解码。
    let mut de_samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        let value: AggregateBatch = codec.deserialize(&encoded).expect("decode");
        de_samples.push(start.elapsed());
        // 让优化器诚实：必须使用解码出的值。
        assert_eq!(value.instance_count, batch.instance_count);
    }

    Measurement {
        codec,
        payload_bytes,
        ser_p50: median(ser_samples),
        de_p50: median(de_samples),
    }
}

fn median(mut samples: Vec<Duration>) -> Duration {
    assert!(!samples.is_empty(), "no samples");
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn mib_per_second(bytes: usize, duration: Duration) -> f64 {
    let seconds = duration.as_secs_f64();
    if seconds <= 0.0 {
        return f64::INFINITY;
    }
    bytes as f64 / (1024.0 * 1024.0) / seconds
}

fn human_bytes(bytes: usize) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib >= 1.0 {
        format!("{mib:.2} MiB")
    } else {
        format!("{:.2} KiB", bytes as f64 / 1024.0)
    }
}
