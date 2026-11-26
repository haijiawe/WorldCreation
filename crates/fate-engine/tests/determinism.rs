//! 确定性：同一 [`BirthInput`] 调用 100 次，结果逐字节相同。

mod common;

use common::{chart_at, encode, input_at};
use fate_engine::compute_chart;

/// 覆盖不同年代、时区无关分支、子时跨日、闰月代理的输入集合。
fn determinism_inputs() -> Vec<(u32, u32, u32, u8, u8)> {
    vec![
        (1893, 12, 26, 8, 0),
        (1711, 9, 25, 0, 30),
        (1999, 12, 31, 23, 59),
        (2020, 6, 1, 20, 0),
        (2024, 2, 4, 16, 27),
        (2024, 3, 15, 23, 30),
    ]
}

/// 同一输入 100 次调用，规范字节序列必须全等（契约 §5 的确定性红线）。
#[test]
fn determinism_100_calls_byte_identical() {
    for (year, month, day, hour, minute) in determinism_inputs() {
        let input = input_at(year, month, day, hour, minute);
        let baseline = encode(&compute_chart(&input).expect("valid input"));
        for round in 1..=100 {
            let bytes = encode(&compute_chart(&input).expect("valid input"));
            assert_eq!(
                bytes, baseline,
                "round {round} diverged for {year}-{month:02}-{day:02} {hour:02}:{minute:02}"
            );
        }
        assert!(!baseline.is_empty());
    }
}

/// 结构相等 + 字节相等：`FateChart` 的比较不必依赖编码器。
#[test]
fn determinism_100_calls_structurally_equal() {
    let input = input_at(2024, 2, 4, 17, 0);
    let baseline = compute_chart(&input).expect("valid input");
    for _ in 0..100 {
        assert_eq!(compute_chart(&input).expect("valid input"), baseline);
    }
}

/// 相同输入、不同构造路径（重新构造 `BirthInput`）结果仍必须相同——
/// 证明没有任何隐藏状态或调用次序依赖。
#[test]
fn determinism_across_reconstructed_inputs() {
    let a = chart_at(2024, 3, 15, 23, 30);
    let b = chart_at(2024, 3, 15, 23, 30);
    assert_eq!(encode(&a), encode(&b));
    assert_eq!(a, b);
}

/// 输入被原样回填到 `FateChart::input`（契约 §5 的字段语义）。
#[test]
fn chart_echoes_its_input() {
    let input = input_at(1984, 2, 2, 12, 30);
    let chart = compute_chart(&input).expect("valid input");
    assert_eq!(chart.input, input);
    assert_eq!(chart.input.world_id, input.world_id);
    assert_eq!(chart.input.local, input.local);
    assert_eq!(chart.input.clock, input.clock);
}

/// 相邻但不同的输入必须产生不同的字节序列（编码器不能把差异吃掉）。
#[test]
fn distinct_inputs_yield_distinct_bytes() {
    let a = encode(&chart_at(2024, 6, 1, 12, 0));
    let b = encode(&chart_at(2024, 6, 2, 12, 0));
    let c = encode(&chart_at(2024, 6, 1, 13, 0));
    assert_ne!(a, b, "different day must change the bytes");
    assert_ne!(a, c, "different hour branch must change the bytes");
}
