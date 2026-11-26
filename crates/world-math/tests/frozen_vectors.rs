//! Frozen `libm` output vectors.
//!
//! The unit tests compare each wrapper against `libm` *live*, which catches a
//! wrapper drifting to `std`. They cannot catch the other drift: the `libm` crate
//! itself changing its results after a version bump. This file freezes the exact
//! output bits for a small, fixed input set so such a change fails loudly instead
//! of silently changing world state.
//!
//! # Regeneration policy
//!
//! The table below was generated from `libm` 0.2.16 on Windows x86-64. **Do not
//! regenerate it to make a failing test pass.** A mismatch means either:
//!
//! 1. the `libm` dependency moved without a deliberate decision — pin it back, or
//! 2. the bump was deliberate — then the table is regenerated as part of that
//!    change, the change is recorded alongside the vector file, and any persisted
//!    snapshot/state derived from these values is invalidated.
//!
//! To regenerate deliberately (release the change with, not before, a libm bump):
//!
//! ```text
//! cargo test -p world-math --test frozen_vectors -- --ignored --nocapture
//! ```
//!
//! then paste the printed `EXPECTED_*` arrays below.
//!
//! # What is not frozen
//!
//! NaN *payload* bits are not frozen: a `None` entry means "the result is a NaN
//! and any NaN bit pattern is accepted". Hardware NaN propagation can pick a
//! different payload on a different CPU, so freezing it would create false
//! failures without protecting determinism (all NaNs compare equal here, and no
//! NaN may reach persisted state — see `world_math::quantise`).

#![forbid(unsafe_code)]

/// Unary sanctioned calls and their fixed inputs.
///
/// The π-based inputs are written with `core::f64::consts` so they are exactly
/// `FRAC_PI_2`, `PI` and `FRAC_PI_4`; `2.2250738585072014e-308` is
/// `f64::MIN_POSITIVE` and `5.0e-324` is the smallest positive denormal.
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

/// Binary sanctioned calls and their fixed inputs.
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

/// Frozen output bits for [`UNARY_INPUTS`], index-aligned. `None` = NaN result.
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

/// Frozen output bits for [`BINARY_INPUTS`], index-aligned. `None` = NaN result.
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

/// Calls the wrapper the table names, so this test freezes the *public* API.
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

/// Calls the binary wrapper the table names.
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

/// Prints the tables to paste above. Ignored by default; see the module docs.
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
