//! 冻结的 `libm` 输出向量。
//!
//! 单元测试把每个包装与 `libm` **现场**比对，能抓住“包装漂到 `std`”。但抓不住另一种漂移：
//! `libm` crate 自己在版本升级后改变结果。本文件为一小批固定输入冻结确切的输出位型，
//! 好让这种变化大声失败，而不是悄悄改变世界状态。
//!
//! # 重新生成策略
//!
//! 下面的表是在 Windows x86-64 上用 `libm` 0.2.16 生成的。**不要为了让失败的测试通过而
//! 重新生成它。** 对不上意味着两种情况之一：
//!
//! 1. `libm` 依赖在没有明确决定的情况下变了 —— 把它钉回去，或者
//! 2. 这次升级是刻意的 —— 那么表要作为那次变更的一部分重新生成，变更记录与向量文件放在一起，
//!    并且任何由这些值派生出的持久化快照/状态都作废。
//!
//! 刻意重新生成时（与 libm 升级一起发布，不得提前）：
//!
//! ```text
//! cargo test -p world-math --test frozen_vectors -- --ignored --nocapture
//! ```
//!
//! 然后把打印出的 `EXPECTED_*` 数组粘到下面。
//!
//! # 什么不冻结
//!
//! NaN 的**载荷**位不冻结：`None` 条目表示“结果是 NaN，任何 NaN 位型都接受”。硬件的 NaN
//! 传播在不同 CPU 上可能选不同载荷，冻结它会制造假失败，却保护不了确定性（这里所有 NaN
//! 都算相等，而且任何 NaN 都不得进入持久化状态 —— 见 `world_math::quantise`）。

#![forbid(unsafe_code)]

/// 一元经批准调用及其固定输入。
///
/// 基于 π 的输入用 `core::f64::consts` 写出，因此正好是 `FRAC_PI_2`、`PI` 与 `FRAC_PI_4`；
/// `2.2250738585072014e-308` 是 `f64::MIN_POSITIVE`，`5.0e-324` 是最小的正非规格化数。
const UNARY_INPUTS: &[(&str, f64)] = &[
    ("sin", 0.0),
    ("sin", 1.0),
    ("sin", -1.0),
    ("sin", 0.5),
    ("sin", core::f64::consts::FRAC_PI_2),
    ("sin", 1.0e10),
    ("sin", 1.0e-8),
    ("cos", 0.0),
    ("cos", 1.0),
    ("cos", core::f64::consts::PI),
    ("cos", 1.0e10),
    ("cos", -0.25),
    ("tan", 0.0),
    ("tan", 1.0),
    ("tan", core::f64::consts::FRAC_PI_4),
    ("tan", 1.0e10),
    ("tan", -2.5),
    ("asin", 0.0),
    ("asin", 0.5),
    ("asin", -0.5),
    ("asin", 1.0),
    ("asin", -1.0),
    ("asin", 0.9999999),
    ("acos", 0.0),
    ("acos", 0.5),
    ("acos", -0.5),
    ("acos", 1.0),
    ("acos", -1.0),
    ("atan", 0.0),
    ("atan", 1.0),
    ("atan", -1.0),
    ("atan", 1.0e300),
    ("atan", 1.0e-300),
    ("exp", 0.0),
    ("exp", 1.0),
    ("exp", -1.0),
    ("exp", 0.5),
    ("exp", 700.0),
    ("exp", -700.0),
    ("exp", -740.0),
    ("ln", 1.0),
    ("ln", 2.0),
    ("ln", 0.5),
    ("ln", 1.0e300),
    ("ln", 2.2250738585072014e-308),
    ("log10", 1.0),
    ("log10", 10.0),
    ("log10", 1000.0),
    ("log10", 0.001),
    ("log10", 2.0),
    ("sqrt", 0.0),
    ("sqrt", 1.0),
    ("sqrt", 4.0),
    ("sqrt", 2.0),
    ("sqrt", 1.0e300),
    ("sqrt", 5.0e-324),
];

/// 二元经批准调用及其固定输入。
const BINARY_INPUTS: &[(&str, f64, f64)] = &[
    ("atan2", 1.0, 1.0),
    ("atan2", -1.0, 1.0),
    ("atan2", 1.0, -1.0),
    ("atan2", 0.0, 0.0),
    ("atan2", 1.0e300, 1.0e-300),
    ("powf", 2.0, 10.0),
    ("powf", 2.0, 0.5),
    ("powf", -8.0, 3.0),
    ("powf", 10.0, -2.0),
    ("powf", 1.0000001, 1.0e9),
];

/// [`UNARY_INPUTS`] 对应的冻结输出位型，按下标对齐。`None` = NaN 结果。
const EXPECTED_UNARY: &[Option<u64>] = &[
    Some(0x0000000000000000), // sin(0.0) -> 0.0
    Some(0x3feaed548f090cee), // sin(1.0) -> 0.8414709848078965
    Some(0xbfeaed548f090cee), // sin(-1.0) -> -0.8414709848078965
    Some(0x3fdeaee8744b05f0), // sin(0.5) -> 0.479425538604203
    Some(0x3ff0000000000000), // sin(1.5707963267948966) -> 1.0
    Some(0xbfdf334c7896a4e3), // sin(10000000000.0) -> -0.4875060250875107
    Some(0x3e45798ee2308c3a), // sin(1e-8) -> 1e-8
    Some(0x3ff0000000000000), // cos(0.0) -> 1.0
    Some(0x3fe14a280fb5068c), // cos(1.0) -> 0.5403023058681398
    Some(0xbff0000000000000), // cos(3.141592653589793) -> -1.0
    Some(0x3febf098901c931a), // cos(10000000000.0) -> 0.873119622676856
    Some(0x3fef01549f7deea1), // cos(-0.25) -> 0.9689124217106447
    Some(0x0000000000000000), // tan(0.0) -> 0.0
    Some(0x3ff8eb245cbee3a6), // tan(1.0) -> 1.5574077246549023
    Some(0x3fefffffffffffff), // tan(0.7853981633974483) -> 0.9999999999999999
    Some(0xbfe1de000f443f50), // tan(10000000000.0) -> -0.5583496378112418
    Some(0x3fe7e79b4e00bb15), // tan(-2.5) -> 0.7470222972386603
    Some(0x0000000000000000), // asin(0.0) -> 0.0
    Some(0x3fe0c152382d7366), // asin(0.5) -> 0.5235987755982989
    Some(0xbfe0c152382d7366), // asin(-0.5) -> -0.5235987755982989
    Some(0x3ff921fb54442d18), // asin(1.0) -> 1.5707963267948966
    Some(0xbff921fb54442d18), // asin(-1.0) -> -1.5707963267948966
    Some(0x3ff920266447a7fa), // asin(0.9999999) -> 1.5703491131957876
    Some(0x3ff921fb54442d18), // acos(0.0) -> 1.5707963267948966
    Some(0x3ff0c152382d7366), // acos(0.5) -> 1.0471975511965979
    Some(0x4000c152382d7366), // acos(-0.5) -> 2.0943951023931957
    Some(0x0000000000000000), // acos(1.0) -> 0.0
    Some(0x400921fb54442d18), // acos(-1.0) -> 3.141592653589793
    Some(0x0000000000000000), // atan(0.0) -> 0.0
    Some(0x3fe921fb54442d18), // atan(1.0) -> 0.7853981633974483
    Some(0xbfe921fb54442d18), // atan(-1.0) -> -0.7853981633974483
    Some(0x3ff921fb54442d18), // atan(1e300) -> 1.5707963267948966
    Some(0x01a56e1fc2f8f359), // atan(1e-300) -> 1e-300
    Some(0x3ff0000000000000), // exp(0.0) -> 1.0
    Some(0x4005bf0a8b14576a), // exp(1.0) -> 2.7182818284590455
    Some(0x3fd78b56362cef38), // exp(-1.0) -> 0.36787944117144233
    Some(0x3ffa61298e1e069c), // exp(0.5) -> 1.6487212707001282
    Some(0x7f0d945df4f8ec8e), // exp(700.0) -> 1.0142320547350045e304
    Some(0x00d14f2b0fb9307f), // exp(-700.0) -> 9.85967654375977e-305
    Some(0x0000000000000055), // exp(-740.0) -> 4.2e-322
    Some(0x0000000000000000), // ln(1.0) -> 0.0
    Some(0x3fe62e42fefa39ef), // ln(2.0) -> 0.6931471805599453
    Some(0xbfe62e42fefa39ef), // ln(0.5) -> -0.6931471805599453
    Some(0x4085963447f87fb5), // ln(1e300) -> 690.7755278982137
    Some(0xc086232bdd7abcd2), // ln(2.2250738585072014e-308) -> -708.3964185322641
    Some(0x0000000000000000), // log10(1.0) -> 0.0
    Some(0x3ff0000000000000), // log10(10.0) -> 1.0
    Some(0x4008000000000000), // log10(1000.0) -> 3.0
    Some(0xc008000000000000), // log10(0.001) -> -3.0
    Some(0x3fd34413509f79ff), // log10(2.0) -> 0.3010299956639812
    Some(0x0000000000000000), // sqrt(0.0) -> 0.0
    Some(0x3ff0000000000000), // sqrt(1.0) -> 1.0
    Some(0x4000000000000000), // sqrt(4.0) -> 2.0
    Some(0x3ff6a09e667f3bcd), // sqrt(2.0) -> 1.4142135623730951
    Some(0x5f138d352e5096af), // sqrt(1e300) -> 1e150
    Some(0x1e60000000000000), // sqrt(5e-324) -> 2.2227587494850775e-162
];

/// [`BINARY_INPUTS`] 对应的冻结输出位型，按下标对齐。`None` = NaN 结果。
const EXPECTED_BINARY: &[Option<u64>] = &[
    Some(0x3fe921fb54442d18), // atan2(1.0, 1.0) -> 0.7853981633974483
    Some(0xbfe921fb54442d18), // atan2(-1.0, 1.0) -> -0.7853981633974483
    Some(0x4002d97c7f3321d2), // atan2(1.0, -1.0) -> 2.356194490192345
    Some(0x0000000000000000), // atan2(0.0, 0.0) -> 0.0
    Some(0x3ff921fb54442d18), // atan2(1e300, 1e-300) -> 1.5707963267948966
    Some(0x4090000000000000), // powf(2.0, 10.0) -> 1024.0
    Some(0x3ff6a09e667f3bcd), // powf(2.0, 0.5) -> 1.4142135623730951
    Some(0xc080000000000000), // powf(-8.0, 3.0) -> -512.0
    Some(0x3f847ae147ae147b), // powf(10.0, -2.0) -> 0.01
    Some(0x48f349445c228792), // powf(1.0000001, 1000000000.0) -> 2.6881038582144647e43
];

/// 调用表里点名的那个包装，因此本测试冻结的是**公开** API。
fn call_unary(name: &str, x: f64) -> f64 {
    match name {
        "sin" => world_math::sin(x),
        "cos" => world_math::cos(x),
        "tan" => world_math::tan(x),
        "asin" => world_math::asin(x),
        "acos" => world_math::acos(x),
        "atan" => world_math::atan(x),
        "exp" => world_math::exp(x),
        "ln" => world_math::ln(x),
        "log10" => world_math::log10(x),
        "sqrt" => world_math::sqrt(x),
        other => panic!("unknown unary function in table: {other}"),
    }
}

/// 调用表里点名的二元包装。
fn call_binary(name: &str, a: f64, b: f64) -> f64 {
    match name {
        "atan2" => world_math::atan2(a, b),
        "powf" => world_math::powf(a, b),
        other => panic!("unknown binary function in table: {other}"),
    }
}

#[test]
fn sanctioned_functions_match_frozen_vectors() {
    assert_eq!(
        UNARY_INPUTS.len(),
        EXPECTED_UNARY.len(),
        "UNARY_INPUTS and EXPECTED_UNARY are out of sync; regenerate the table"
    );
    assert_eq!(
        BINARY_INPUTS.len(),
        EXPECTED_BINARY.len(),
        "BINARY_INPUTS and EXPECTED_BINARY are out of sync; regenerate the table"
    );

    for ((name, x), expected) in UNARY_INPUTS.iter().zip(EXPECTED_UNARY) {
        let actual = call_unary(name, *x);
        match expected {
            Some(bits) => assert_eq!(
                actual.to_bits(),
                *bits,
                "{name}({x:?}) changed: got {actual:?} (0x{:016x}), frozen {:#x}",
                actual.to_bits(),
                bits
            ),
            None => assert!(
                actual.is_nan(),
                "{name}({x:?}) is frozen as NaN but returned {actual:?}"
            ),
        }
    }

    for ((name, a, b), expected) in BINARY_INPUTS.iter().zip(EXPECTED_BINARY) {
        let actual = call_binary(name, *a, *b);
        match expected {
            Some(bits) => assert_eq!(
                actual.to_bits(),
                *bits,
                "{name}({a:?}, {b:?}) changed: got {actual:?} (0x{:016x}), frozen {:#x}",
                actual.to_bits(),
                bits
            ),
            None => assert!(
                actual.is_nan(),
                "{name}({a:?}, {b:?}) is frozen as NaN but returned {actual:?}"
            ),
        }
    }
}

/// 打印要粘到上面的表。默认被忽略；见模块文档。
#[test]
#[ignore = "regeneration tool, run with --ignored --nocapture after a deliberate libm bump"]
fn regenerate_vectors() {
    println!("const EXPECTED_UNARY: &[Option<u64>] = &[");
    for (name, x) in UNARY_INPUTS {
        let value = call_unary(name, *x);
        if value.is_nan() {
            println!("    None, // {name}({x:?})");
        } else {
            println!(
                "    Some(0x{:016x}), // {name}({x:?}) -> {value:?}",
                value.to_bits()
            );
        }
    }
    println!("];");

    println!("const EXPECTED_BINARY: &[Option<u64>] = &[");
    for (name, a, b) in BINARY_INPUTS {
        let value = call_binary(name, *a, *b);
        if value.is_nan() {
            println!("    None, // {name}({a:?}, {b:?})");
        } else {
            println!(
                "    Some(0x{:016x}), // {name}({a:?}, {b:?}) -> {value:?}",
                value.to_bits()
            );
        }
    }
    println!("];");
}
