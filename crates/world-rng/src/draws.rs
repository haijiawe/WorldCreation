//! Typed draws over the frozen key, and the explicit `draw_index` cursor.
//!
//! # The `draw_index` contract
//!
//! One `(world_seed, system_id, entity_id, tick, purpose_id)` identifies one
//! *stream*; `draw_index` is the position inside that stream. Every value this
//! crate produces is a pure function of the whole key, so:
//!
//! * `key.with_draw_index(n)` and the `n`-th value of [`RngStream`] built from
//!   the same key are **the same value**;
//! * drawing values in a different order, or skipping some, cannot change the
//!   value at a given `draw_index`;
//! * inserting a new draw in the middle of a system shifts nothing, because
//!   positions are explicit.
//!
//! Therefore callers must treat `draw_index` as part of their data, not as an
//! ambient counter: give each *independent random variable* its own
//! `draw_index`, and if a system needs a variable number of draws per tick,
//! derive the count from data that is itself deterministic (never from
//! `HashMap` iteration order or wall-clock time).
//!
//! What must **not** happen: two independent variables using the same key. That
//! is a stream reuse bug, and the API is shaped so that reuse always requires
//! naming the same `draw_index` explicitly.
//!
//! # Expansion
//!
//! Each draw takes the key's base block and runs one more `Philox4x32-10`:
//!
//! ```text
//! block(d, attempt) = Philox4x32-10(
//!     [ base[0] ^ d, base[1] ^ attempt, base[2], base[3] ],
//!     DRAW_DOMAIN_KEY )
//! ```
//!
//! where `d` is `draw_index` and `attempt` is a rejection-loop attempt number
//! (0 for the first try). Since `d` and `attempt` are xor-ed into *different*
//! lanes, two different `(draw_index, attempt)` pairs can never produce the same
//! counter input, so a bounded draw that has to reject cannot collide with any
//! other draw. `attempt` is internal: one logical draw always consumes exactly
//! one `draw_index`.
//!
//! # Types of value taken from one 128-bit block
//!
//! | method | source | range |
//! |---|---|---|
//! | [`RngKey::u32`] | word 0 | `0 ..= u32::MAX` |
//! | [`RngKey::u64`] | words 0+1 (word 0 = low) | `0 ..= u64::MAX` |
//! | [`RngKey::f32_unit`] | word 2, top 24 bits | `[0, 1)` |
//! | [`RngKey::u32_below`] | word 0, rejection | `[0, bound)` |
//! | [`RngKey::i64_in`] | words 0+1, rejection | `[low, high)` |
//!
//! The typed views of the *same* `draw_index` are correlated by construction
//! (they read the same block). They are for different variables only if those
//! variables advance `draw_index`.

use crate::error::RngError;
use crate::key::{DRAW_DOMAIN_KEY, RngKey};
use crate::philox;

/// `2^-24`, exactly representable: `f32_unit` maps the top 24 bits of a word onto
/// the multiples of `2^-24` in `[0, 1)`.
const F32_UNIT_SCALE: f32 = 1.0 / 16_777_216.0;

/// Highest `draw_index` that can still be produced (`2^32` values in total).
const MAX_DRAW_INDEX: u32 = u32::MAX;

impl RngKey {
    /// The 128-bit block for this `draw_index` and rejection `attempt`.
    ///
    /// `attempt` offsets a distinct lane, so successive attempts are independent
    /// values rather than rotations of one value.
    #[inline]
    fn draw_block(self, attempt: u32) -> [u32; 4] {
        let base = self.base_block();
        philox::philox4x32_10(
            [
                base[0] ^ self.draw_index(),
                base[1] ^ attempt,
                base[2],
                base[3],
            ],
            DRAW_DOMAIN_KEY,
        )
    }

    /// The raw 128-bit block for this `draw_index`.
    ///
    /// Prefer the typed accessors; this exists for hashing, golden tests and
    /// future encodings that need all 128 bits.
    #[inline]
    pub fn block_u32x4(self) -> [u32; 4] {
        self.draw_block(0)
    }

    /// A uniformly distributed `u32` over the whole range.
    #[inline]
    pub fn u32(self) -> u32 {
        self.draw_block(0)[0]
    }

    /// A uniformly distributed `u64` over the whole range (word 0 is low).
    #[inline]
    pub fn u64(self) -> u64 {
        let block = self.draw_block(0);
        u64::from(block[0]) | (u64::from(block[1]) << 32)
    }

    /// A uniform `f32` in `[0, 1)` with 24-bit granularity.
    ///
    /// Exactly uniform over the 2^24 values `k / 2^24`: the top 24 bits are
    /// converted to `f32` (exact, since `k < 2^24`) and scaled by `2^-24`
    /// (exact). It never returns `1.0`.
    #[inline]
    pub fn f32_unit(self) -> f32 {
        let block = self.draw_block(0);
        ((block[2] >> 8) as f32) * F32_UNIT_SCALE
    }

    /// A uniform integer in `[0, bound)`.
    ///
    /// Uses `% bound` with rejection (not modulo bias) and a mask fast path for
    /// powers of two. Returns [`RngError::EmptyBound`] when `bound == 0`.
    pub fn u32_below(self, bound: u32) -> Result<u32, RngError> {
        if bound == 0 {
            return Err(RngError::EmptyBound { bound });
        }
        if bound.is_power_of_two() {
            // Exact: the low bits of a uniform word are uniform.
            return Ok(self.draw_block(0)[0] & (bound - 1));
        }
        let bound_u64 = u64::from(bound);
        // Accept only candidates below the largest multiple of `bound` that fits
        // in one word; the rest are rejected. `zone > 0` because `bound` is not
        // a power of two here.
        let zone: u64 = (1_u64 << 32) - ((1_u64 << 32) % bound_u64);
        let mut attempt: u32 = 0;
        loop {
            let candidate = u64::from(self.draw_block(attempt)[0]);
            if candidate < zone {
                return Ok((candidate % bound_u64) as u32);
            }
            attempt = attempt.checked_add(1).ok_or(RngError::StreamExhausted)?;
        }
    }

    /// A uniform integer in `[low, high)`.
    ///
    /// Unbiased (rejection sampling over a 64-bit candidate). Returns
    /// [`RngError::EmptyRange`] when `low >= high`. `low = i64::MIN` and
    /// `high = i64::MAX` are both fine: the full range `[i64::MIN, i64::MAX)` is
    /// addressable.
    pub fn i64_in(self, low: i64, high: i64) -> Result<i64, RngError> {
        if low >= high {
            return Err(RngError::EmptyRange { low, high });
        }
        let span: u128 = (high as i128 - low as i128) as u128;
        if span == 1 {
            return Ok(low);
        }
        let zone: u128 = (1_u128 << 64) - ((1_u128 << 64) % span);
        let mut attempt: u32 = 0;
        loop {
            let block = self.draw_block(attempt);
            let candidate = u128::from(u64::from(block[0]) | (u64::from(block[1]) << 32));
            if candidate < zone {
                let offset = (candidate % span) as i128;
                return Ok((low as i128 + offset) as i64);
            }
            attempt = attempt.checked_add(1).ok_or(RngError::StreamExhausted)?;
        }
    }
}

/// An explicit cursor over one frozen-key stream.
///
/// The stream owns a key and advances `draw_index` by one per logical draw, so
/// it can never produce the same block twice: the sequence is exactly
/// `key.draw_index(), key.draw_index() + 1, ...`, each value identical to the
/// corresponding pure [`RngKey`] draw.
///
/// A stream yields exactly `2^32` values (`draw_index` 0 through `u32::MAX`)
/// and then reports [`RngError::StreamExhausted`] forever. It never wraps
/// `draw_index`, because wrapping would replay values. When a tick or purpose
/// needs more than `2^32` draws, that is a design error: split the work by
/// `entity_id` or by a new purpose instead.
///
/// ```
/// use world_rng::{Purpose, RngKey, RngStream};
///
/// let key = RngKey::builder()
///     .world_seed(1)
///     .system_id(2)
///     .entity_id(3)
///     .tick(4)
///     .purpose(Purpose::Terrain)
///     .draw_index(0)
///     .build();
///
/// let mut stream = RngStream::new(key);
/// let first = stream.next_u64().unwrap(); // == key.u64()
/// let second = stream.next_u64().unwrap(); // == key.with_draw_index(1).u64()
/// assert_eq!(first, key.u64());
/// assert_eq!(second, key.with_draw_index(1).u64());
/// assert_ne!(first, second);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RngStream {
    key: RngKey,
    exhausted: bool,
}

impl RngStream {
    /// Starts a stream at the key's own `draw_index`.
    #[inline]
    pub const fn new(key: RngKey) -> Self {
        Self {
            key,
            exhausted: false,
        }
    }

    /// The key of the *next* draw (its `draw_index` is the current position).
    #[inline]
    pub const fn key(&self) -> RngKey {
        self.key
    }

    /// The `draw_index` that the next draw will use.
    #[inline]
    pub const fn draw_index(&self) -> u32 {
        self.key.draw_index()
    }

    /// Whether all `2^32` blocks of this stream have been produced.
    #[inline]
    pub const fn is_exhausted(&self) -> bool {
        self.exhausted
    }

    /// Advances the cursor by one, saturating into the exhausted state.
    fn advance(&mut self) {
        if self.key.draw_index() == MAX_DRAW_INDEX {
            self.exhausted = true;
        } else {
            self.key = self.key.with_draw_index(self.key.draw_index() + 1);
        }
    }

    /// Runs one logical draw against the current key and then advances.
    ///
    /// A failed parameter check (`EmptyBound`, `EmptyRange`) does not consume the
    /// position: nothing was drawn.
    fn take<T>(&mut self, draw: impl FnOnce(RngKey) -> Result<T, RngError>) -> Result<T, RngError> {
        if self.exhausted {
            return Err(RngError::StreamExhausted);
        }
        let value = draw(self.key)?;
        self.advance();
        Ok(value)
    }

    /// Advances over `draws` positions without producing values.
    ///
    /// Returns [`RngError::StreamExhausted`] and leaves the stream exhausted when
    /// the request would pass the last position.
    pub fn skip(&mut self, draws: u32) -> Result<(), RngError> {
        if self.exhausted {
            return Err(RngError::StreamExhausted);
        }
        let remaining = MAX_DRAW_INDEX - self.key.draw_index();
        if draws > remaining {
            self.key = self.key.with_draw_index(MAX_DRAW_INDEX);
            self.exhausted = true;
            return Err(RngError::StreamExhausted);
        }
        self.key = self.key.with_draw_index(self.key.draw_index() + draws);
        Ok(())
    }

    /// Next uniform `u32`; identical to `self.key().u32()`.
    pub fn next_u32(&mut self) -> Result<u32, RngError> {
        self.take(|key| Ok(key.u32()))
    }

    /// Next uniform `u64`; identical to `self.key().u64()`.
    pub fn next_u64(&mut self) -> Result<u64, RngError> {
        self.take(|key| Ok(key.u64()))
    }

    /// Next uniform `f32` in `[0, 1)`; identical to `self.key().f32_unit()`.
    pub fn next_f32_unit(&mut self) -> Result<f32, RngError> {
        self.take(|key| Ok(key.f32_unit()))
    }

    /// Next uniform integer in `[0, bound)`; identical to
    /// `self.key().u32_below(bound)`.
    pub fn next_u32_below(&mut self, bound: u32) -> Result<u32, RngError> {
        self.take(|key| key.u32_below(bound))
    }

    /// Next uniform integer in `[low, high)`; identical to
    /// `self.key().i64_in(low, high)`.
    pub fn next_i64_in(&mut self, low: i64, high: i64) -> Result<i64, RngError> {
        self.take(|key| key.i64_in(low, high))
    }
}
