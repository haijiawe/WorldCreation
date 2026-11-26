//! Helpers shared by the `world-gen` integration tests.
//!
//! A subdirectory (`tests/common/mod.rs`) is not compiled as its own test binary,
//! so each test file can `mod common;` without pulling in the others.

#![allow(dead_code)]

use world_gen::config::{Archetype, ResolvedRecipe, WorldRecipe, WorldSeed};

/// Wraps a non-zero test seed.
pub fn seed(raw: u64) -> WorldSeed {
    WorldSeed::new(raw).expect("test seeds are non-zero")
}

/// Builds a default recipe for `archetype` and resolves it through the presets.
pub fn recipe(archetype: Archetype, raw_seed: u64) -> ResolvedRecipe {
    let mut recipe = WorldRecipe::new(seed(raw_seed));
    recipe.archetype = archetype;
    recipe.merge().expect("a default recipe is always valid")
}

/// Lower-case hex, for pinning byte-exact golden values in an assertion message.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing into a String cannot fail.
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// FNV-1a 64, used to pin a large encoded blob without pasting kilobytes of hex.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Asserts two `f64` values agree within one Q20 quantum.
///
/// Recipe constants are authored as decimals (`0.3`, `0.01`), but a [`world_gen::Fixed`]
/// stores multiples of `2^-20`, so `0.3` comes back as `0.300_000_190_734_863_3`. The
/// tolerance is one quantum (`9.5e-7`), which still catches any real change.
pub fn assert_close(actual: f64, expected: f64) {
    let quantum = 1.0 / 1_048_576.0;
    assert!(
        (actual - expected).abs() <= quantum,
        "{actual} is not within one Q20 quantum of {expected}"
    );
}

/// Encodes a value exactly as a stored world would be encoded.
pub fn encode<T: serde::Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("postcard can encode any generated value")
}

/// Decodes a value back from its stored encoding, so a test can prove the bytes
/// are a real encoding of the value rather than merely non-empty.
pub fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> T {
    postcard::from_bytes(bytes).expect("the encoder's own bytes decode again")
}
