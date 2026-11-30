//! `world-gen` 集成测试共用的辅助函数。
//!
//! A subdirectory (`tests/common/mod.rs`) is not compiled as its own test binary,
//! 好让每个测试文件都能 `mod common;` 而不必把其他文件也拖进来。

#![allow(dead_code)]

use world_gen::config::{Archetype, ResolvedRecipe, WorldRecipe, WorldSeed};

/// 包装一个非零的测试种子。
pub fn seed(raw: u64) -> WorldSeed {
    WorldSeed::new(raw).expect("test seeds are non-zero")
}

/// 为 `archetype` 构建一份默认 recipe，并通过预设解析它。
pub fn recipe(archetype: Archetype, raw_seed: u64) -> ResolvedRecipe {
    let mut recipe = WorldRecipe::new(seed(raw_seed));
    recipe.archetype = archetype;
    recipe.merge().expect("a default recipe is always valid")
}

/// 小写十六进制，用于在断言消息里钉住字节级精确的基准值。
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // 写入 String 不可能失败。
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// FNV-1a 64，用来钉住一大块编码数据，而不必粘贴几千字节的十六进制。
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// 断言两个 `f64` 值在一个 Q20 量化单位之内相符。
///
/// Recipe constants are authored as decimals (`0.3`, `0.01`), but a [`world_gen::Fixed`]
/// 以 `2^-20` 的整数倍存储，因此 `0.3` 会变成 `0.300_000_190_734_863_3`。
/// tolerance is one quantum (`9.5e-7`), which still catches any real change.
pub fn assert_close(actual: f64, expected: f64) {
    let quantum = 1.0 / 1_048_576.0;
    assert!(
        (actual - expected).abs() <= quantum,
        "{actual} is not within one Q20 quantum of {expected}"
    );
}

/// 按存档世界编码的方式精确编码一个值。
pub fn encode<T: serde::Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("postcard can encode any generated value")
}

/// 从存档编码把值解码回来，好让测试能证明这些字节
/// 确实是该值的真实编码，而不只是非空。
pub fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> T {
    postcard::from_bytes(bytes).expect("the encoder's own bytes decode again")
}
