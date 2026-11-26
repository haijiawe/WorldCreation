//! Threefry4x32-20 block function, as specified by Random123 (Salmon et al., 2011).
//!
//! Kept as the **non-default** candidate: it is fully implemented, fully tested
//! against the published Random123 known-answer vectors, and available for
//! cross-checking, but the project's frozen algorithm is
//! [`crate::philox::philox4x32_10`]. See `crates/world-rng/README.md` for the
//! freeze decision and the measured throughput comparison.
//!
//! Like [`crate::philox`], this module contains only the block function: a pure
//! function of a 128-bit counter and a 128-bit key.
//!
//! # Specification
//!
//! Threefry4x32 is a 20-round ARX (add-rotate-xor) construction over four
//! 32-bit words. The key schedule expands the 128-bit key to five words:
//!
//! ```text
//! ks[i] = key[i]                    for i in 0..4
//! ks[4] = 0x1BD11BDA ^ ks[0] ^ ks[1] ^ ks[2] ^ ks[3]   // SKEIN_KS_PARITY32
//! ```
//!
//! and the state is initialised with `X[i] = counter[i] + ks[i]`. After every
//! fourth round (`r = 1..=5`) the keys are injected as
//! `X[i] += ks[(r + i) % 5]` together with the round-group counter
//! `X[3] += r`. The rotation amounts cycle with period 8:
//!
//! ```text
//! (10, 26) (11, 21) (13, 27) (23, 5) (6, 20) (17, 11) (25, 10) (18, 20)
//! ```
//!
//! with even rounds mixing `(X0, X1)` and `(X2, X3)` and odd rounds mixing
//! `(X0, X3)` and `(X2, X1)`.

/// Skein key-schedule parity constant (`SKEIN_KS_PARITY32`).
pub const KS_PARITY: u32 = 0x1BD1_1BDA;
/// Number of rounds in the frozen `Threefry4x32-20` variant.
pub const ROUNDS: u32 = 20;

/// Rotation amounts per round within an 8-round cycle, as `(even_round, odd_round)`.
const ROTATIONS: [(u32, u32); 8] = [
    (10, 26),
    (11, 21),
    (13, 27),
    (23, 5),
    (6, 20),
    (17, 11),
    (25, 10),
    (18, 20),
];

/// The `Threefry4x32-20` block function.
///
/// Pure: `(counter, key)` fully determines the output. Defined entirely in
/// terms of `u32` wrapping arithmetic, bit rotation and xor, so the result is
/// identical on every platform.
#[inline]
pub fn threefry4x32_20(counter: [u32; 4], key: [u32; 4]) -> [u32; 4] {
    let ks = [
        key[0],
        key[1],
        key[2],
        key[3],
        KS_PARITY ^ key[0] ^ key[1] ^ key[2] ^ key[3],
    ];
    let mut x = [
        counter[0].wrapping_add(ks[0]),
        counter[1].wrapping_add(ks[1]),
        counter[2].wrapping_add(ks[2]),
        counter[3].wrapping_add(ks[3]),
    ];
    for r in 0..ROUNDS {
        let (rot_a, rot_b) = ROTATIONS[(r % 8) as usize];
        if r % 2 == 0 {
            x[0] = x[0].wrapping_add(x[1]);
            x[1] = x[1].rotate_left(rot_a) ^ x[0];
            x[2] = x[2].wrapping_add(x[3]);
            x[3] = x[3].rotate_left(rot_b) ^ x[2];
        } else {
            x[0] = x[0].wrapping_add(x[3]);
            x[3] = x[3].rotate_left(rot_a) ^ x[0];
            x[2] = x[2].wrapping_add(x[1]);
            x[1] = x[1].rotate_left(rot_b) ^ x[2];
        }
        if (r + 1) % 4 == 0 {
            let inject = (r + 1) / 4;
            x[0] = x[0].wrapping_add(ks[(inject % 5) as usize]);
            x[1] = x[1].wrapping_add(ks[((inject + 1) % 5) as usize]);
            x[2] = x[2].wrapping_add(ks[((inject + 2) % 5) as usize]);
            x[3] = x[3].wrapping_add(ks[((inject + 3) % 5) as usize]);
            x[3] = x[3].wrapping_add(inject);
        }
    }
    x
}
