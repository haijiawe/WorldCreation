//! Deterministic sampling helpers: `shuffle` and `choose` over ordered input.
//!
//! # Why a special input type
//!
//! `shuffle` and `choose` must be reproducible. Their result depends on the
//! *order* of the candidate list, so the candidate list must be a function of
//! its contents alone. [`std::collections::HashMap`] iterates in an order that
//! depends on the hash seed and on insertion history, so two runs of the same
//! command log could shuffle the same contents differently. That is exactly the
//! `HashMap`-order hazard forbidden by `docs/01-architecture.md` §3.
//!
//! [`SortedInput`] therefore encodes "strictly ascending" in its invariant:
//!
//! * [`SortedInput::new`] rejects unsorted or duplicate input with
//!   [`RngError::NotStrictlyAscending`] instead of quietly shuffling whatever
//!   order it was handed;
//! * [`SortedInput::from_hash_map`] always fails with
//!   [`RngError::HashOrderNotDeterministic`], so the hazard cannot be reached by
//!   accident;
//! * [`SortedInput::sorted_from_hash_map`] is the explicit escape hatch: it
//!   sorts (and de-duplicates) first, so the result is a function of contents;
//! * [`SortedInput::from_btree_map`] is accepted directly because `BTreeMap`
//!   iteration is key-ascending by definition.
//!
//! Nothing in this module consults a clock, thread id, address or hash seed, so
//! sampling is reproducible from the frozen key alone.

use std::collections::{BTreeMap, HashMap};

use crate::draws::RngStream;
use crate::error::RngError;
use crate::key::RngKey;

/// A candidate list with the invariant "strictly ascending, no duplicates".
///
/// The invariant is what makes [`SortedInput::shuffled`] a function of the
/// elements themselves: any two lists with the same elements have the same
/// order, so they shuffle identically.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SortedInput<T> {
    items: Vec<T>,
}

impl<T: Ord> SortedInput<T> {
    /// Accepts `items` only if it is strictly ascending.
    ///
    /// Returns [`RngError::NotStrictlyAscending`] naming the first offending
    /// index. Duplicates are rejected too, because a duplicate makes `choose`
    /// weight two identical candidates and makes the shuffle's output depend on
    /// which copy was placed where.
    pub fn new(items: Vec<T>) -> Result<Self, RngError> {
        for index in 1..items.len() {
            if items[index - 1] >= items[index] {
                return Err(RngError::NotStrictlyAscending { index });
            }
        }
        Ok(Self { items })
    }

    /// Sorts and de-duplicates any iterator into a [`SortedInput`].
    ///
    /// This is the deterministic way to bring unordered data in: the resulting
    /// order is a function of the elements, not of how they arrived.
    pub fn from_sorted_iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = T>,
    {
        let mut items: Vec<T> = iter.into_iter().collect();
        items.sort();
        items.dedup();
        Self { items }
    }
}

impl<K, V> SortedInput<(K, V)>
where
    K: Ord + Clone,
    V: Clone,
{
    /// Always returns [`RngError::HashOrderNotDeterministic`].
    ///
    /// This is a deliberate compile-time-reachable dead end: a `HashMap` does not
    /// know a stable order, so sampling from it directly is forbidden rather than
    /// merely discouraged. Use [`SortedInput::sorted_from_hash_map`] when the
    /// contents are the intended candidate set.
    pub fn from_hash_map(_map: &HashMap<K, V>) -> Result<Self, RngError> {
        Err(RngError::HashOrderNotDeterministic)
    }

    /// Sorts a `HashMap` by key before sampling, so contents fully determine the
    /// order.
    pub fn sorted_from_hash_map(map: &HashMap<K, V>) -> Self {
        let mut items: Vec<(K, V)> = map
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        // Keys are unique inside a `HashMap`, so ordering by key is already
        // strictly ascending and does not require `V: Ord`.
        items.sort_by(|left, right| left.0.cmp(&right.0));
        Self { items }
    }

    /// Accepts a `BTreeMap`, whose iteration order is key-ascending by contract.
    pub fn from_btree_map(map: &BTreeMap<K, V>) -> Self {
        let items: Vec<(K, V)> = map
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Self { items }
    }
}

impl<T> SortedInput<T> {
    /// The candidates, in their frozen ascending order.
    #[inline]
    pub fn as_slice(&self) -> &[T] {
        &self.items
    }

    /// Number of candidates.
    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether there are no candidates.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Number of candidates as a `u32`, or [`RngError::InputTooLarge`].
    fn len_u32(&self) -> Result<u32, RngError> {
        u32::try_from(self.items.len()).map_err(|_| RngError::InputTooLarge {
            len: self.items.len(),
        })
    }

    /// Picks one candidate uniformly with the frozen key.
    ///
    /// Deterministic in the contents of the input and the key: two
    /// [`SortedInput`]s with the same elements always pick the same element for
    /// the same key. Returns [`RngError::EmptyInput`] when there is nothing to
    /// pick.
    pub fn choose(&self, key: &RngKey) -> Result<&T, RngError> {
        if self.items.is_empty() {
            return Err(RngError::EmptyInput);
        }
        let len = self.len_u32()?;
        let index = key.u32_below(len)? as usize;
        Ok(&self.items[index])
    }
}

impl<T: Clone> SortedInput<T> {
    /// Returns a Fisher–Yates shuffle of the candidates, driven by `key`.
    ///
    /// Consumes one [`RngStream`] position per swap (`len - 1` draws), starting
    /// at the key's own `draw_index`. Deterministic: the same contents and key
    /// produce the same permutation on every platform and every run.
    ///
    /// For an empty or one-element input the input is returned unchanged and no
    /// stream position is consumed.
    pub fn shuffled(&self, key: &RngKey) -> Result<Vec<T>, RngError> {
        let len = self.items.len();
        let len_u32 = self.len_u32()?;
        let mut out = self.items.clone();
        if len < 2 {
            return Ok(out);
        }
        debug_assert_eq!(len_u32 as usize, len);
        let mut stream = RngStream::new(*key);
        for i in (1..len).rev() {
            // `i + 1 <= len <= u32::MAX`, so the bound is a valid non-zero u32.
            let bound = u32::try_from(i).map_err(|_| RngError::InputTooLarge { len })? + 1;
            let j = stream.next_u32_below(bound)? as usize;
            out.swap(i, j);
        }
        Ok(out)
    }
}
