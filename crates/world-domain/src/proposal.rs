//! The `being_action` proposal payload: what an external model is allowed to ask a
//! being to do.
//!
//! # Why this lives in `world-domain` and not in `world-ai`
//!
//! The payload is part of the *frozen wire contract* between three parties that must
//! never agree by accident: the AI layer that interprets a model's reply, the
//! simulation that lands the accepted proposal, and the archive that replays it years
//! later. A type owned by any one of them would silently drift for the other two.
//!
//! # Why a fixed byte layout instead of a self-describing format
//!
//! The encoding is exactly 18 bytes and is *not* allowed to grow with the intent set:
//! the payload is stored inside `ProposalEnvelope.payload`, compared by hash, and
//! replayed from the input segment. A postcard/JSON encoding would put the schema in
//! the bytes and make "same proposal" depend on a serializer version. `world-domain`
//! also has no serializer dependency by design, and this payload is too small to
//! justify becoming the first exception.
//!
//! Layout (big-endian, fixed width):
//!
//! | offset | width | field |
//! | --- | --- | --- |
//! | 0 | 1 | `BEING_ACTION_SCHEMA_VERSION` |
//! | 1 | 16 | `EntityId::raw()` of the subject being |
//! | 17 | 1 | [`BeingIntent`] code |
//!
//! Any other length is rejected rather than partially parsed: a truncated payload that
//! "mostly works" is how archives become unreadable a year later.

use crate::error::{DomainError, PayloadDefect};
use crate::id::EntityId;

/// The `kind` string an [`crate::ProposalEnvelope`] must carry for a being action.
///
/// This is the only proposal kind the first AI loop understands. Models are untrusted
/// input, so an unknown kind is a rejection, never a best-effort interpretation.
pub const PROPOSAL_KIND_BEING_ACTION: &str = "being_action";

/// The on-the-wire schema version of [`BeingActionPayload`].
///
/// Bumping this is a breaking change to stored payloads and must come with a decoder
/// that still understands the previous version.
pub const BEING_ACTION_SCHEMA_VERSION: u8 = 1;

/// Total encoded length of a [`BeingActionPayload`] in bytes.
pub const BEING_ACTION_PAYLOAD_LEN: usize = 18;

/// What a model asked a being to do this tick.
///
/// Deliberately a closed enum: `docs/05` forbids arbitrary model-authored expressions
/// from reaching the simulation, because a free-form instruction cannot be bounded,
/// replayed, or explained to a player. Adding a variant is a contract change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BeingIntent {
    /// Do nothing this tick.
    Idle,
    /// Seek food: move toward the location with the most available food.
    Forage,
    /// Recover: hunger falls and energy rises without moving.
    Rest,
    /// Relocate without changing behaviour.
    Move,
    /// Seek company: move toward the most populated location.
    Socialize,
}

impl BeingIntent {
    /// Every intent, in wire-code order. Used by exhaustive tests.
    pub const ALL: [Self; 5] = [
        Self::Idle,
        Self::Forage,
        Self::Rest,
        Self::Move,
        Self::Socialize,
    ];

    /// The stable wire code. Never reassign an existing number: archived proposals are
    /// decoded with it.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Forage => 1,
            Self::Rest => 2,
            Self::Move => 3,
            Self::Socialize => 4,
        }
    }

    /// The stable text form, used by prompts, logs and projections.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Forage => "forage",
            Self::Rest => "rest",
            Self::Move => "move",
            Self::Socialize => "socialize",
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Idle),
            1 => Some(Self::Forage),
            2 => Some(Self::Rest),
            3 => Some(Self::Move),
            4 => Some(Self::Socialize),
            _ => None,
        }
    }

    /// Inverse of [`Self::as_str`], accepting only the exact lowercase spelling.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|intent| intent.as_str() == text)
    }
}

/// A model-authored request that one being perform one closed-set action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeingActionPayload {
    schema_version: u8,
    being_id: EntityId,
    intent: BeingIntent,
}

impl BeingActionPayload {
    /// Builds a payload in the current schema version.
    #[must_use]
    pub const fn new(being_id: EntityId, intent: BeingIntent) -> Self {
        Self {
            schema_version: BEING_ACTION_SCHEMA_VERSION,
            being_id,
            intent,
        }
    }

    /// The subject being.
    #[must_use]
    pub const fn being_id(self) -> EntityId {
        self.being_id
    }

    /// The requested intent.
    #[must_use]
    pub const fn intent(self) -> BeingIntent {
        self.intent
    }

    /// The schema version this payload was decoded from (or created at).
    #[must_use]
    pub const fn schema_version(self) -> u8 {
        self.schema_version
    }

    /// Encodes to the frozen 18-byte layout described in the module docs.
    #[must_use]
    pub fn to_bytes(self) -> [u8; BEING_ACTION_PAYLOAD_LEN] {
        let mut out = [0u8; BEING_ACTION_PAYLOAD_LEN];
        out[0] = self.schema_version;
        out[1..17].copy_from_slice(&self.being_id.raw().to_be_bytes());
        out[17] = self.intent.code();
        out
    }

    /// Decodes the frozen layout, rejecting every deviation rather than guessing.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidPayload`] when the length is wrong, the schema
    /// version is unknown, or the intent code is not registered. Distinguishing these
    /// three matters: the first two are corrupt archives, the third is a model that
    /// asked for something that does not exist. It also propagates
    /// [`DomainError::InvalidEntityId`] when the 16 payload bytes do not encode a valid
    /// identifier (zero counter or unknown kind).
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError> {
        if bytes.len() != BEING_ACTION_PAYLOAD_LEN {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::WrongLength {
                    expected: BEING_ACTION_PAYLOAD_LEN,
                    found: bytes.len(),
                },
            });
        }
        let schema_version = bytes[0];
        if schema_version != BEING_ACTION_SCHEMA_VERSION {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: schema_version,
                    expected: BEING_ACTION_SCHEMA_VERSION,
                },
            });
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bytes[1..17]);
        let being_id = EntityId::from_raw(u128::from_be_bytes(raw))?;
        let code = bytes[17];
        let Some(intent) = BeingIntent::from_code(code) else {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnknownIntent { code },
            });
        };
        Ok(Self {
            schema_version,
            being_id,
            intent,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::EntityKind;

    fn being() -> EntityId {
        EntityId::from_parts(EntityKind::Being, 7).expect("valid being id")
    }

    #[test]
    fn every_intent_round_trips_through_its_wire_code() {
        for intent in BeingIntent::ALL {
            assert_eq!(BeingIntent::from_code(intent.code()), Some(intent));
            assert_eq!(BeingIntent::parse(intent.as_str()), Some(intent));
        }
    }

    #[test]
    fn intent_codes_are_frozen_and_unique() {
        let codes: Vec<u8> = BeingIntent::ALL.iter().map(|i| i.code()).collect();
        assert_eq!(codes, vec![0, 1, 2, 3, 4]);
        assert_eq!(BeingIntent::from_code(5), None);
        assert_eq!(BeingIntent::from_code(255), None);
    }

    #[test]
    fn parse_requires_the_exact_spelling() {
        assert_eq!(BeingIntent::parse("forage"), Some(BeingIntent::Forage));
        assert_eq!(BeingIntent::parse("Forage"), None);
        assert_eq!(BeingIntent::parse(" forage"), None);
        assert_eq!(BeingIntent::parse(""), None);
    }

    #[test]
    fn a_payload_is_exactly_eighteen_bytes() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Forage);
        assert_eq!(payload.to_bytes().len(), BEING_ACTION_PAYLOAD_LEN);
        assert_eq!(BEING_ACTION_PAYLOAD_LEN, 18);
    }

    #[test]
    fn a_payload_round_trips_bit_for_bit() {
        for intent in BeingIntent::ALL {
            let payload = BeingActionPayload::new(being(), intent);
            let decoded = BeingActionPayload::from_bytes(&payload.to_bytes()).expect("decodes");
            assert_eq!(decoded, payload);
            assert_eq!(decoded.being_id(), being());
            assert_eq!(decoded.intent(), intent);
            assert_eq!(decoded.schema_version(), BEING_ACTION_SCHEMA_VERSION);
        }
    }

    #[test]
    fn the_byte_layout_is_positional_and_big_endian() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Socialize);
        let bytes = payload.to_bytes();
        assert_eq!(bytes[0], BEING_ACTION_SCHEMA_VERSION);
        assert_eq!(&bytes[1..17], &being().raw().to_be_bytes());
        assert_eq!(bytes[17], 4);
    }

    #[test]
    fn a_truncated_payload_is_refused_not_partially_parsed() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Idle);
        let bytes = payload.to_bytes();
        for len in [0usize, 1, 17] {
            let err = BeingActionPayload::from_bytes(&bytes[..len]).expect_err("must reject");
            assert_eq!(
                err,
                DomainError::InvalidPayload {
                    defect: PayloadDefect::WrongLength {
                        expected: BEING_ACTION_PAYLOAD_LEN,
                        found: len,
                    },
                },
                "length {len} must be refused with the exact expected length"
            );
        }
    }

    #[test]
    fn a_trailing_byte_is_refused() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Idle);
        let mut bytes = payload.to_bytes().to_vec();
        bytes.push(0);
        assert!(BeingActionPayload::from_bytes(&bytes).is_err());
    }

    #[test]
    fn an_unknown_schema_version_is_refused() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Rest);
        let mut bytes = payload.to_bytes();
        bytes[0] = 2;
        assert_eq!(
            BeingActionPayload::from_bytes(&bytes).expect_err("must reject"),
            DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: 2,
                    expected: BEING_ACTION_SCHEMA_VERSION,
                },
            }
        );
    }

    #[test]
    fn an_unregistered_intent_code_is_refused() {
        let payload = BeingActionPayload::new(being(), BeingIntent::Rest);
        let mut bytes = payload.to_bytes();
        bytes[17] = 99;
        assert_eq!(
            BeingActionPayload::from_bytes(&bytes).expect_err("must reject"),
            DomainError::InvalidPayload {
                defect: PayloadDefect::UnknownIntent { code: 99 },
            }
        );
    }

    #[test]
    fn a_zero_counter_subject_is_refused_as_an_invalid_identifier() {
        // A payload that names entity id 0 (all-zero counter) is not a valid subject:
        // the decode must fail rather than invent a being.
        let mut bytes = BeingActionPayload::new(being(), BeingIntent::Idle).to_bytes();
        bytes[1..17].copy_from_slice(&[0u8; 16]);
        let err = BeingActionPayload::from_bytes(&bytes).expect_err("must reject");
        assert!(
            matches!(err, DomainError::InvalidEntityId { .. }),
            "expected InvalidEntityId, got {err:?}"
        );
    }

    #[test]
    fn the_error_type_stays_free_of_owned_memory() {
        // `Cadence::every` returns Result<_, DomainError> and is matched in a `const`
        // context, which only compiles while the error type has no destructor. This
        // test is the tripwire: if a future variant grows a String or a Vec, this stops
        // compiling and the author is told why instead of discovering E0493 far away.
        fn assert_no_destructor<T: Copy>() {}
        assert_no_destructor::<PayloadDefect>();
    }

    #[test]
    fn the_kind_string_is_the_documented_one() {
        assert_eq!(PROPOSAL_KIND_BEING_ACTION, "being_action");
    }
}
