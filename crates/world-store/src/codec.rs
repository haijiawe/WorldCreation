//! Payload codecs: the abstraction, its two real implementations, and the frozen default.
//!
//! The snapshot container stores an already-encoded payload plus a codec tag, so the codec only
//! has to turn `T <-> Vec<u8>` deterministically. Two implementations exist for real
//! (not for show): both are exercised by the benchmark in `benches/snapshot_bench.rs` and by the
//! integration tests in `tests/snapshot_container.rs`.
//!
//! * [`PostcardCodec`] — `postcard`, schema-driven, no self-describing metadata. **Frozen as the
//!   snapshot v1 default** (`Codec::DEFAULT`), see `README.md` for the measurement table.
//! * [`BincodeCodec`] — `bincode`, kept for the **debug/measurement path only**
//!   ([`Codec::is_debug_only`]). `bincode` is unmaintained upstream (see README), which is one of
//!   the reasons it is not the default.

use std::error::Error;
use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// A payload serializer that maps values to deterministic bytes and back.
///
/// The trait is intentionally not object-safe (the methods are generic): callers dispatch through
/// [`Codec`], which is the runtime tag that actually appears in the file header.
pub trait PayloadCodec {
    /// The tag this implementation writes into the file header.
    fn codec(&self) -> Codec;

    /// Serialize `value` into a fresh byte buffer.
    fn serialize<T>(&self, value: &T) -> Result<Vec<u8>, CodecError>
    where
        T: Serialize;

    /// Deserialize a complete payload, rejecting trailing bytes.
    fn deserialize<T>(&self, bytes: &[u8]) -> Result<T, CodecError>
    where
        T: DeserializeOwned;
}

/// `postcard` — schema-driven, compact, no self-describing framing.
#[derive(Debug, Clone, Copy, Default)]
pub struct PostcardCodec;

/// `bincode` (2.x serde API) — fixed little-endian + variable-int configuration.
#[derive(Debug, Clone, Copy, Default)]
pub struct BincodeCodec;

/// The bincode configuration this crate pins for measurement.
///
/// `bincode::config::standard()` is, source-verified in bincode 2.0.1, LittleEndian + Varint +
/// NoLimit (`Configuration<LittleEndian, Varint, NoLimit>`, see the crate's `src/config.rs`). The
/// exact byte layout it produces is additionally locked by the golden-byte tests in this module, so
/// a future bincode release cannot silently change the encoding under us.
const BINCODE_CONFIG: bincode::config::Configuration = bincode::config::standard();

impl PayloadCodec for PostcardCodec {
    fn codec(&self) -> Codec {
        Codec::Postcard
    }

    fn serialize<T>(&self, value: &T) -> Result<Vec<u8>, CodecError>
    where
        T: Serialize,
    {
        postcard::to_allocvec(value).map_err(|error| CodecError::Encode {
            codec: Codec::Postcard,
            detail: error.to_string(),
        })
    }

    fn deserialize<T>(&self, bytes: &[u8]) -> Result<T, CodecError>
    where
        T: DeserializeOwned,
    {
        let (value, rest) =
            postcard::take_from_bytes::<T>(bytes).map_err(|error| CodecError::Decode {
                codec: Codec::Postcard,
                detail: error.to_string(),
            })?;
        if !rest.is_empty() {
            return Err(CodecError::Decode {
                codec: Codec::Postcard,
                detail: format!("{} trailing bytes after payload", rest.len()),
            });
        }
        Ok(value)
    }
}

impl PayloadCodec for BincodeCodec {
    fn codec(&self) -> Codec {
        Codec::Bincode
    }

    fn serialize<T>(&self, value: &T) -> Result<Vec<u8>, CodecError>
    where
        T: Serialize,
    {
        bincode::serde::encode_to_vec(value, BINCODE_CONFIG).map_err(|error| CodecError::Encode {
            codec: Codec::Bincode,
            detail: error.to_string(),
        })
    }

    fn deserialize<T>(&self, bytes: &[u8]) -> Result<T, CodecError>
    where
        T: DeserializeOwned,
    {
        let (value, consumed) = bincode::serde::decode_from_slice::<T, _>(bytes, BINCODE_CONFIG)
            .map_err(|error| CodecError::Decode {
                codec: Codec::Bincode,
                detail: error.to_string(),
            })?;
        if consumed != bytes.len() {
            return Err(CodecError::Decode {
                codec: Codec::Bincode,
                detail: format!(
                    "{} trailing bytes after payload",
                    bytes.len().saturating_sub(consumed)
                ),
            });
        }
        Ok(value)
    }
}

/// Runtime codec tag as stored in the snapshot header (`codec`, one byte).
///
/// The tag values are part of the on-disk format: never renumber them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Codec {
    /// `postcard` — the frozen snapshot v1 default.
    Postcard = 1,
    /// `bincode` — debug/measurement path only.
    Bincode = 2,
}

impl Codec {
    /// The codec frozen for snapshot format v1. Changing this requires a format decision, not a
    /// code edit: existing snapshots carry the old tag and must stay readable.
    pub const DEFAULT: Self = Self::Postcard;

    /// Every codec this build can encode and decode.
    pub const ALL: &'static [Self] = &[Self::Postcard, Self::Bincode];

    /// Codec tag written into the header.
    #[must_use]
    pub fn tag(self) -> u8 {
        self as u8
    }

    /// Decode a header codec tag. Unknown tags are a classified error, not a guess.
    pub fn from_tag(tag: u8) -> Result<Self, crate::SnapshotError> {
        match tag {
            1 => Ok(Self::Postcard),
            2 => Ok(Self::Bincode),
            other => Err(crate::SnapshotError::unknown_codec(other)),
        }
    }

    /// Stable lowercase name, used in logs, benchmarks and the README table.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Postcard => "postcard",
            Self::Bincode => "bincode",
        }
    }

    /// `true` for codecs that exist only for debugging/measurement, never for committed saves.
    #[must_use]
    pub fn is_debug_only(self) -> bool {
        self != Self::DEFAULT
    }

    /// Serialize `value` with this codec.
    pub fn serialize<T>(self, value: &T) -> Result<Vec<u8>, CodecError>
    where
        T: Serialize,
    {
        match self {
            Self::Postcard => PostcardCodec.serialize(value),
            Self::Bincode => BincodeCodec.serialize(value),
        }
    }

    /// Deserialize a complete payload with this codec, rejecting trailing bytes.
    pub fn deserialize<T>(self, bytes: &[u8]) -> Result<T, CodecError>
    where
        T: DeserializeOwned,
    {
        match self {
            Self::Postcard => PostcardCodec.deserialize(bytes),
            Self::Bincode => BincodeCodec.deserialize(bytes),
        }
    }
}

impl fmt::Display for Codec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Codec-level (de)serialisation failure.
///
/// Kept separate from [`crate::SnapshotError`] because it describes a *value* not fitting the
/// codec, not a snapshot file being wrong. The container maps decode failures onto `Corrupt`
/// when it needs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// The value could not be turned into bytes.
    Encode {
        /// Codec that failed.
        codec: Codec,
        /// Underlying message.
        detail: String,
    },
    /// The bytes could not be turned back into a value (or had trailing bytes).
    Decode {
        /// Codec that failed.
        codec: Codec,
        /// Underlying message.
        detail: String,
    },
}

impl CodecError {
    /// Codec that reported the failure.
    #[must_use]
    pub fn codec(&self) -> Codec {
        match self {
            Self::Encode { codec, .. } | Self::Decode { codec, .. } => *codec,
        }
    }
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encode { codec, detail } => {
                write!(f, "{codec} encode failed: {detail}")
            }
            Self::Decode { codec, detail } => {
                write!(f, "{codec} decode failed: {detail}")
            }
        }
    }
}

impl Error for CodecError {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct Golden {
        first: u32,
        second: Option<u32>,
        third: Option<u32>,
        tag: Small,
    }

    /// Declaration order is the encoding order; the variant indices below are the frozen tags.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    enum Small {
        Zero,
        One,
        Two,
    }

    #[test]
    fn codec_tags_are_frozen() {
        assert_eq!(Codec::Postcard.tag(), 1);
        assert_eq!(Codec::Bincode.tag(), 2);
        assert_eq!(Codec::DEFAULT.tag(), 1);
        assert!(!Codec::DEFAULT.is_debug_only());
        assert!(Codec::ALL.contains(&Codec::Postcard));
        assert!(Codec::ALL.contains(&Codec::Bincode));
    }

    #[test]
    fn unknown_tag_is_a_classified_error() {
        let error = Codec::from_tag(0).expect_err("tag 0 must be rejected");
        assert!(error.to_string().contains("field codec"), "{error}");
        let error = Codec::from_tag(3).expect_err("tag 3 must be rejected");
        assert!(error.to_string().contains("field codec"), "{error}");
    }

    #[test]
    fn round_trip_preserves_values_for_both_codecs() {
        let value = Golden {
            first: 7,
            second: Some(9),
            third: None,
            tag: Small::Two,
        };
        for codec in Codec::ALL {
            let bytes = codec.serialize(&value).expect("encode");
            let decoded: Golden = codec.deserialize(&bytes).expect("decode");
            assert_eq!(decoded, value, "codec {codec}");
        }
    }

    #[test]
    fn encoding_is_repeatable_for_both_codecs() {
        let value = Golden {
            first: 300,
            second: None,
            third: Some(1),
            tag: Small::One,
        };
        for codec in Codec::ALL {
            let first = codec.serialize(&value).expect("encode");
            let second = codec.serialize(&value).expect("encode");
            assert_eq!(first, second, "codec {codec} is not byte-deterministic");
        }
    }

    /// Locks the postcard byte layout: explicit Option tag, explicit enum tag, declaration order.
    #[test]
    fn postcard_byte_layout_is_explicit_and_locked() {
        let value = Golden {
            first: 5,
            second: None,
            third: Some(1),
            tag: Small::Two,
        };
        let bytes = Codec::Postcard.serialize(&value).expect("encode");
        assert_eq!(
            bytes,
            vec![5, 0x00, 0x01, 1, 2],
            "field order: first(5) | Some-tag None(0) | Some-tag Some(1) | value(1) | enum tag(2)"
        );
    }

    /// Locks the bincode byte layout under the pinned `standard()` configuration.
    #[test]
    fn bincode_byte_layout_is_explicit_and_locked() {
        let value = Golden {
            first: 5,
            second: None,
            third: Some(1),
            tag: Small::Two,
        };
        let bytes = Codec::Bincode.serialize(&value).expect("encode");
        assert_eq!(
            bytes,
            vec![5, 0x00, 0x01, 1, 2],
            "bincode standard() = little-endian + varint: same field order and explicit tags"
        );
    }

    #[test]
    fn trailing_bytes_are_rejected_by_both_codecs() {
        let value = Golden {
            first: 1,
            second: None,
            third: None,
            tag: Small::Zero,
        };
        for codec in Codec::ALL {
            let mut bytes = codec.serialize(&value).expect("encode");
            bytes.push(0xAA);
            let error = codec
                .deserialize::<Golden>(&bytes)
                .expect_err("trailing byte must be rejected");
            assert!(
                error.to_string().contains("trailing bytes"),
                "codec {codec}: {error}"
            );
        }
    }

    #[test]
    fn truncated_payload_is_a_decode_error_not_a_panic() {
        let value = Golden {
            first: 1,
            second: Some(2),
            third: None,
            tag: Small::One,
        };
        for codec in Codec::ALL {
            let bytes = codec.serialize(&value).expect("encode");
            let truncated = &bytes[..bytes.len() - 1];
            assert!(codec.deserialize::<Golden>(truncated).is_err(), "{codec}");
        }
    }

    #[test]
    fn debug_only_flag_tracks_the_frozen_default() {
        assert_eq!(
            Codec::Bincode.is_debug_only(),
            Codec::DEFAULT != Codec::Bincode
        );
        assert_eq!(
            Codec::Postcard.is_debug_only(),
            Codec::DEFAULT != Codec::Postcard
        );
    }
}
