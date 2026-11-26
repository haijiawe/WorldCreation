//! Philox4x32-10 block function, as specified by Random123 (Salmon et al., 2011).
//!
//! This module contains *only* the block function: a pure, total function of a
//! 128-bit counter and a 64-bit key. It has no internal mutable state, no
//! statics that change, and no call-order dependence. Key derivation from the
//! project's frozen key tuple lives in [`crate::key`] and is deliberately kept
//! out of this file so that the Random123 known-answer vectors test the
//! arithmetic alone.
//!
//! # Specification
//!
//! The round function for `Philox4x32` is
//!
//! ```text
//! (lo0, hi0) = M0 * ctr[0]        // 32x32 -> 64-bit multiply, split
//! (lo1, hi1) = M1 * ctr[2]
//! ctr' = [ hi1 ^ ctr[1] ^ key[0],
//!          lo1,
//!          hi0 ^ ctr[3] ^ key[1],
//!          lo0 ]
//! ```
//!
//! with `M0 = 0xD2511F53`, `M1 = 0xCD9E8D57`. `Philox4x32-10` applies ten rounds;
//! the key is added directly by the first round, and before each subsequent
//! round it is advanced by `W0 = 0x9E3779B9` / `W1 = 0xBB67AE85` respectively.
//! There is no final key addition: the output block is the counter state after
//! the tenth round.
//!
//! # Status
//!
//! This is **the default block function for the project** (see
//! `crates/world-rng/README.md` for the freeze decision and the measured
//! throughput comparison against [`crate::threefry`]).

/// Multiplier used on `counters[0]` / `counters[1]` (`PHILOX_M4x32_0`).
pub const M0: u32 = 0xD251_1F53;
/// Multiplier used on `counters[2]` / `counters[3]` (`PHILOX_M4x32_1`).
pub const M1: u32 = 0xCD9E_8D57;
/// Key increment applied between rounds to `key[0]` (`PHILOX_W32_0`).
pub const W0: u32 = 0x9E37_79B9;
/// Key increment applied between rounds to `key[1]` (`PHILOX_W32_1`).
pub const W1: u32 = 0xBB67_AE85;
/// Number of rounds in the frozen `Philox4x32-10` variant.
pub const ROUNDS: u32 = 10;

/// Splits the 64-bit product of two 32-bit words into `(low, high)`.
#[inline]
const fn mulhilo(a: u32, b: u32) -> (u32, u32) {
    let product = (a as u64) * (b as u64);
    (product as u32, (product >> 32) as u32)
}

/// One `Philox4x32` round: mixes the counter words and adds the round key.
#[inline]
const fn round(ctr: [u32; 4], key: [u32; 2]) -> [u32; 4] {
    let (lo0, hi0) = mulhilo(M0, ctr[0]);
    let (lo1, hi1) = mulhilo(M1, ctr[2]);
    [hi1 ^ ctr[1] ^ key[0], lo1, hi0 ^ ctr[3] ^ key[1], lo0]
}

/// `Philox4x32` with an explicit round count.
///
/// This exists for round-count known-answer vectors and for the mutation
/// experiment recorded in the job report. The project default is
/// [`philox4x32_10`]; callers in the simulation must not use this function to
/// select a different round count, because that would change every stream.
///
/// `rounds` must be at least 1. Panics when `rounds == 0` (no round would leave
/// the counter unmixed and silently degrade the generator).
pub fn philox4x32_with_rounds(counter: [u32; 4], key: [u32; 2], rounds: u32) -> [u32; 4] {
    assert!(rounds >= 1, "philox4x32 requires at least one round");
    let mut ctr = round(counter, key);
    let mut key = key;
    for _ in 1..rounds {
        key[0] = key[0].wrapping_add(W0);
        key[1] = key[1].wrapping_add(W1);
        ctr = round(ctr, key);
    }
    ctr
}

/// The frozen block function: `Philox4x32-10`.
///
/// Pure: `(counter, key)` fully determines the output, and the same inputs
/// always produce the same output on every platform (the implementation is
/// defined entirely in terms of `u32` wrapping arithmetic and 32x32->64-bit
/// multiplication, with no floating point and no platform-dependent types).
#[inline]
pub fn philox4x32_10(counter: [u32; 4], key: [u32; 2]) -> [u32; 4] {
    philox4x32_with_rounds(counter, key, ROUNDS)
}
