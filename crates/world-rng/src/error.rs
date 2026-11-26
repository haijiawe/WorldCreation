//! Errors returned by the fallible parts of the RNG API.
//!
//! The crate is dependency-free (std only), so this type implements [`core::fmt::Display`]
//! and [`std::error::Error`] by hand rather than deriving them with `thiserror`.
//!
//! Every variant is a *programming* error with a deterministic cause: none of
//! them can vary with the machine, the clock, thread scheduling or iteration
//! order, so a caller that swallows an error cannot observably change a world
//! snapshot.

use core::fmt;

/// A reproducible failure from the RNG API.
///
/// # Determinism note
///
/// These errors are part of the frozen contract: they are the only way the draw
/// API can fail, and each one names a caller mistake (an empty bound, an
/// unsorted input, a consumed stream) rather than an environmental condition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RngError {
    /// The stream has produced all `2^32` blocks available for its
    /// `(world_seed, system_id, entity_id, tick, purpose_id)` and has no
    /// further `draw_index` values.
    ///
    /// Callers must move to a new `(tick, purpose_id, draw_index = 0)` key
    /// instead of wrapping `draw_index`, because wrapping would replay values.
    StreamExhausted,
    /// `u32_below(0)` was requested; a bound must be at least 1.
    EmptyBound {
        /// The rejected bound (always `0`).
        bound: u32,
    },
    /// `i64_in(low, high)` was called with `low >= high`, which describes an
    /// empty half-open interval.
    EmptyRange {
        /// The rejected inclusive low end.
        low: i64,
        /// The rejected exclusive high end.
        high: i64,
    },
    /// A `choose` call was made on an empty input.
    EmptyInput,
    /// The input has more than `u32::MAX` elements, which the frozen
    /// `draw_index`-based indexing cannot address.
    InputTooLarge {
        /// The rejected length.
        len: usize,
    },
    /// A [`crate::sample::SortedInput`] was built from input whose elements are
    /// not strictly ascending at `index` (i.e. `items[index - 1] >= items[index]`).
    NotStrictlyAscending {
        /// Index of the first element that is not greater than its predecessor.
        index: usize,
    },
    /// A `HashMap` was offered where a deterministic order is required.
    ///
    /// `HashMap`'s iteration order depends on the hash seed and the insertion
    /// history, not only on the contents, so sampling from it directly would
    /// make the result depend on process-local randomness.
    HashOrderNotDeterministic,
}

impl fmt::Display for RngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StreamExhausted => f.write_str(
                "rng stream exhausted: draw_index has used all 2^32 blocks for this (tick, purpose)",
            ),
            Self::EmptyBound { bound } => {
                write!(f, "empty bound: u32_below requires bound >= 1, got {bound}")
            }
            Self::EmptyRange { low, high } => write!(
                f,
                "empty range: i64_in requires low < high, got low={low} high={high}"
            ),
            Self::EmptyInput => f.write_str("empty input: cannot choose from zero candidates"),
            Self::InputTooLarge { len } => write!(
                f,
                "input too large: {len} elements exceed the u32 index space of draw_index"
            ),
            Self::NotStrictlyAscending { index } => write!(
                f,
                "input is not strictly ascending at index {index}: derived order would be ambiguous"
            ),
            Self::HashOrderNotDeterministic => f.write_str(
                "hash map iteration order is not a function of its contents; sort first or use \
                 SortedInput::sorted_from_hash_map",
            ),
        }
    }
}

impl std::error::Error for RngError {}
