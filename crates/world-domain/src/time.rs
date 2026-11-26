//! Logical time and monotonic counters (`docs/05-domain-runtime-contracts.md` §2.2).
//!
//! All time that crosses a boundary is a [`Tick`]. The wall clock may decide *how many*
//! ticks to run, but it never becomes world time and never enters a decision.

use core::fmt;

use crate::DomainError;

/// Integer logical time. One tick is the smallest advance of the simulation.
///
/// Ticks only move forward. There is no catch-up path that skips ticks to follow the
/// wall clock: a slow simulation reports backpressure and falls behind.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
pub struct Tick(u64);

impl Tick {
    /// The first tick of a world.
    pub const ZERO: Self = Self(0);

    /// The last representable tick.
    pub const MAX: Self = Self(u64::MAX);

    /// Wrap a raw tick number.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The raw tick number.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The next tick.
    ///
    /// # Panics
    ///
    /// Panics at [`Tick::MAX`]. Use [`Self::checked_next`] on paths where exhaustion is
    /// a recoverable error; the panic exists to make an unrepresentable tick loud
    /// instead of silently wrapping.
    #[must_use]
    pub const fn next(self) -> Self {
        match self.0.checked_add(1) {
            Some(next) => Self(next),
            None => panic!("tick overflow: the world reached the end of its logical time"),
        }
    }

    /// The next tick, or `None` at [`Tick::MAX`].
    pub const fn checked_next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }

    /// Advance by `delta` ticks, or `None` on overflow.
    pub const fn checked_add(self, delta: u64) -> Option<Self> {
        match self.0.checked_add(delta) {
            Some(sum) => Some(Self(sum)),
            None => None,
        }
    }
}

impl fmt::Display for Tick {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::fmt::Display::fmt(&self.0, formatter)
    }
}

/// Monotonic world revision, incremented once per successful commit.
///
/// The revision is the concurrency token of a world: a command names the revision it
/// expects, and a commit that would move the revision backwards is rejected.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
pub struct Revision(u64);

impl Revision {
    /// The revision of a world before its first commit.
    pub const ZERO: Self = Self(0);

    /// The last representable revision.
    pub const MAX: Self = Self(u64::MAX);

    /// Wrap a raw revision number. Used on the snapshot load path, where the number is
    /// data rather than a promise about the future.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The raw revision number.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The next revision, or `None` at [`Revision::MAX`].
    pub const fn checked_next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }

    /// Move forward to `target`.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::RevisionRegression`] when `target` is not greater than the
    /// current revision, including when it equals it: a commit always advances the
    /// revision by exactly one.
    pub fn advance_to(self, target: Self) -> Result<Self, DomainError> {
        if target.0 <= self.0 {
            return Err(DomainError::RevisionRegression {
                current: self,
                target,
            });
        }
        Ok(target)
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::fmt::Display::fmt(&self.0, formatter)
    }
}

/// Identifier of a registered simulation system (`docs/05` §4.1).
///
/// Registration assigns these once; the mapping from id to system is part of the frozen
/// system registry and never depends on discovery or registration order.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct SystemId(u16);

impl SystemId {
    /// The first system id.
    pub const ZERO: Self = Self(0);

    /// The last representable system id.
    pub const MAX: Self = Self(u16::MAX);

    /// Wrap a raw system id.
    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    /// The raw system id.
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for SystemId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::fmt::Display::fmt(&self.0, formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_advances_monotonically() {
        let mut tick = Tick::ZERO;
        assert_eq!(tick.get(), 0);
        for expected in 1..=1_000u64 {
            tick = tick.next();
            assert_eq!(tick.get(), expected);
            assert!(tick > Tick::ZERO);
        }
        assert_eq!(Tick::ZERO.next(), Tick::new(1));
        assert_eq!(Tick::new(41).checked_add(1), Some(Tick::new(42)));
        assert_eq!(Tick::MAX.get(), u64::MAX);
        assert_eq!(Tick::new(7).get(), 7);
    }

    #[test]
    fn tick_rejects_overflow() {
        assert_eq!(Tick::MAX.checked_next(), None);
        assert_eq!(Tick::MAX.checked_add(1), None);
        assert_eq!(Tick::new(u64::MAX - 1).checked_add(1), Some(Tick::MAX));
        assert_eq!(Tick::new(10).checked_add(u64::MAX), None);
    }

    #[test]
    #[should_panic(expected = "tick overflow")]
    fn tick_next_panics_at_the_end_of_logical_time() {
        let _ = Tick::MAX.next();
    }

    #[test]
    fn revision_only_moves_forward() {
        assert_eq!(Revision::ZERO.get(), 0);
        assert_eq!(Revision::ZERO.checked_next(), Some(Revision::new(1)));
        assert_eq!(Revision::MAX.checked_next(), None);
        assert_eq!(
            Revision::new(3).advance_to(Revision::new(4)),
            Ok(Revision::new(4))
        );
        assert!(matches!(
            Revision::new(5).advance_to(Revision::new(5)),
            Err(DomainError::RevisionRegression { .. })
        ));
        assert!(matches!(
            Revision::new(5).advance_to(Revision::new(4)),
            Err(DomainError::RevisionRegression { .. })
        ));
    }

    #[test]
    fn tick_and_revision_serialize_transparently() {
        assert_eq!(serde_json::to_string(&Tick::new(9)).expect("json"), "9");
        assert_eq!(
            serde_json::from_str::<Tick>("9").expect("json"),
            Tick::new(9)
        );
        assert_eq!(
            serde_json::to_string(&Revision::new(12)).expect("json"),
            "12"
        );
        assert_eq!(serde_json::to_string(&SystemId::new(3)).expect("json"), "3");
        assert_eq!(SystemId::ZERO.get(), 0);
        assert_eq!(SystemId::MAX.get(), u16::MAX);
    }
}
