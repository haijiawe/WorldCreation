//! Codec measurement: postcard (frozen default) vs bincode (debug/measurement only).
//!
//! **DEV-ONLY MEASUREMENT TARGET.** This is the only place in `world-store` that reads a wall clock
//! (`Instant::now()`), and it is allowed to because it lives in `benches/`: nothing here is linked
//! into the library, and it must never be called from the deterministic commit path. World time is
//! integer logical time; a monotonic clock read inside `src/` or `tests/` would break replay, which
//! is why the deterministic-code boundary check forbids it there.
//!
//! Run with `cargo bench -p world-store` (the `bench` profile optimizes like release; a debug build
//! would measure `rustc`'s lack of inlining, not the codecs).
//!
//! The payload is the synthetic world-state aggregate from `world_store::synthetic`, sized to the
//! requested total bytes. Every reported number is measured in this process, on this machine; the
//! README quotes the raw output, not a rounded-up summary.
//!
//! Protocol per (scenario, codec):
//!
//! 1. encode + decode once and assert the value round-trips (so a fast-but-wrong codec cannot win);
//! 2. `WARMUP` untimed iterations;
//! 3. `runs` timed encodes, then `runs` timed decodes;
//! 4. report the median (p50) wall-clock time and the derived throughput.
//!
//! Decode timing reuses one encoded buffer per codec, so it measures parsing, not allocation of a
//! new byte vector.

use std::time::{Duration, Instant};

use world_store::{AggregateBatch, BincodeCodec, Codec, PayloadCodec, PostcardCodec, Scale};

/// Warm-up iterations before timing.
const WARMUP: usize = 3;

/// A measured configuration.
struct Scenario {
    /// Instance shape used to reach the total size.
    scale: Scale,
    /// Requested total payload bytes.
    target_bytes: usize,
    /// Timed repetitions (smaller for the large payload to keep the run short).
    runs: usize,
}

/// Measured result for one (scenario, codec) pair.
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
            // postcard first: it is the frozen default.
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

        // Cross-codec size comparison for this scenario.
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
    // 1. Correctness gate: a codec that does not round-trip is not fast, it is broken.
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

    // 2. Warm-up (kept out of the timed samples).
    for _ in 0..WARMUP {
        let bytes = codec.serialize(batch).expect("encode");
        let _: AggregateBatch = codec.deserialize(&bytes).expect("decode");
    }

    // 3. Timed encode.
    let mut ser_samples = Vec::with_capacity(runs);
    let mut encoded = Vec::new();
    for _ in 0..runs {
        let start = Instant::now();
        encoded = codec.serialize(batch).expect("encode");
        ser_samples.push(start.elapsed());
    }
    assert_eq!(encoded.len(), payload_bytes);

    // 4. Timed decode of the same buffer.
    let mut de_samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        let value: AggregateBatch = codec.deserialize(&encoded).expect("decode");
        de_samples.push(start.elapsed());
        // Keep the optimizer honest: the decoded value must be used.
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
