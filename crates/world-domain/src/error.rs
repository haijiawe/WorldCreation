//! Construction and validation failures shared by the domain vocabulary.

use crate::{EntityKind, Revision, StateLens, Tick};

/// Why an [`crate::EntityId`] is not a valid identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidEntityIdReason {
    /// Counter zero is reserved: ids always start at 1 so that a zeroed field is
    /// distinguishable from a real entity.
    ZeroCounter,
    /// The kind bits hold a code that this build does not know.
    UnknownKind {
        /// The raw kind code found in the id.
        code: u8,
    },
    /// The counter does not fit in the 120-bit counter field.
    CounterTooLarge {
        /// The rejected counter value.
        counter: u128,
    },
}

impl core::fmt::Display for InvalidEntityIdReason {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ZeroCounter => formatter.write_str("counter must not be zero"),
            Self::UnknownKind { code } => write!(formatter, "unknown entity kind code {code}"),
            Self::CounterTooLarge { counter } => {
                write!(formatter, "counter {counter} exceeds the 120-bit id space")
            }
        }
    }
}

/// A domain construction or validation failure.
///
/// Every failure is explicit: no constructor silently clamps, rounds or repairs input.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DomainError {
    /// A floating point value was NaN or infinite and cannot enter authoritative state.
    #[error("non-finite float {value} must not enter authoritative state")]
    NonFiniteFloat {
        /// The rejected value.
        value: f64,
    },

    /// A quantisation scale was zero or negative.
    #[error("quantisation scale {scale} must be a positive integer")]
    InvalidScale {
        /// The rejected scale.
        scale: i64,
    },

    /// A quantised value did not fit the target fixed-size unit.
    #[error("value {value} is out of range for {unit} and cannot be quantised")]
    OutOfRange {
        /// The rejected (already rounded) value.
        value: f64,
        /// Human readable target unit, for diagnostics only.
        unit: &'static str,
    },

    /// A payload declared a schema version this build does not implement.
    #[error("unsupported schema version {found}; this build supports {supported}")]
    UnsupportedSchemaVersion {
        /// Version found in the payload.
        found: u32,
        /// Version this build implements.
        supported: u32,
    },

    /// An entity id field did not satisfy the frozen bit layout.
    #[error("invalid entity id {raw:#034x}: {reason}")]
    InvalidEntityId {
        /// The rejected raw identifier.
        raw: u128,
        /// Why the identifier is invalid.
        reason: InvalidEntityIdReason,
    },

    /// An externally supplied identifier failed validation.
    #[error("invalid {field}: {reason}")]
    InvalidIdentifier {
        /// The identifier kind, for diagnostics only.
        field: &'static str,
        /// Why the identifier is invalid.
        reason: &'static str,
    },

    /// A cadence interval of zero ticks is meaningless.
    #[error("cadence interval must be at least one tick")]
    ZeroCadenceInterval,

    /// A system descriptor listed the same state lens twice.
    #[error("system descriptor lists state lens '{lens}' twice in {list}")]
    DuplicateLens {
        /// The duplicated lens.
        lens: StateLens,
        /// Which declaration list contained the duplicate.
        list: &'static str,
    },

    /// A proposal claimed to expire before the tick it is based on.
    #[error("proposal expires at tick {expires} but is based on tick {base}")]
    ProposalExpiresBeforeBase {
        /// The proposal base tick.
        base: Tick,
        /// The declared expiry tick.
        expires: Tick,
    },

    /// An attempt to move a revision backwards.
    #[error("revision must increase monotonically: current {current}, requested {target}")]
    RevisionRegression {
        /// The current revision.
        current: Revision,
        /// The requested revision.
        target: Revision,
    },

    /// A restored allocator counter exceeds the id space.
    #[error("allocator counter {counter} for kind '{kind}' exceeds the 120-bit id space")]
    AllocatorCounterTooLarge {
        /// The rejected counter.
        counter: u128,
        /// The kind whose counter was rejected.
        kind: EntityKind,
    },

    /// A proposal payload did not match its frozen wire layout.
    ///
    /// Payloads arrive from untrusted model output, so every deviation is a refusal:
    /// a partially parsed payload would be stored and replayed as if it were well
    /// formed.
    #[error("invalid proposal payload: {defect}")]
    InvalidPayload {
        /// What exactly was wrong.
        defect: PayloadDefect,
    },
}

/// Why a proposal payload was refused.
///
/// Every variant is `Copy` on purpose: [`DomainError`] is a plain-data enum, and that
/// is load-bearing beyond style. `Cadence::every` returns `Result<_, DomainError>` and
/// is matched in `const` contexts (`crates/world-sim/src/systems/resource_system.rs`),
/// which requires the error type to have no destructor. Giving any [`DomainError`]
/// variant an owned `String` breaks every `const` match over it with `E0493`, so
/// diagnose with codes and numbers, not with formatted prose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PayloadDefect {
    /// The byte length did not match the frozen layout.
    #[error("expected {expected} payload bytes, found {found}")]
    WrongLength {
        /// The length the layout mandates.
        expected: usize,
        /// The length actually supplied.
        found: usize,
    },
    /// The first byte named a schema version this build cannot read.
    #[error("payload schema {found} is not supported (this build reads {expected})")]
    UnsupportedSchema {
        /// The version found in the payload.
        found: u8,
        /// The version this build understands.
        expected: u8,
    },
    /// The last byte named an intent that is not registered.
    #[error("intent code {code} is not registered")]
    UnknownIntent {
        /// The unregistered code.
        code: u8,
    },
}
