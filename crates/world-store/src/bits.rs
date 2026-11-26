//! Canonical float encoding: `f32`/`f64` travel as their IEEE-754 bits.
//!
//! `docs/10-performance-budgets-and-transport.md` §2.2 rule 4 forbids textual float round-trips and
//! any encoding that depends on the platform's decimal formatting. Authoritative state therefore
//! stores the IEEE-754 bit pattern, which is why these newtypes exist:
//!
//! * NaN and infinity are rejected at construction (they may never enter authoritative state,
//!   `docs/05` §2.3);
//! * `-0.0` is canonicalised to `+0.0`, because two bit patterns that compare equal would otherwise
//!   produce two different snapshot hashes for the same world.
//!
//! # Why fixed-width bytes rather than `u32`/`u64`
//!
//! Both codecs encode integers with varint compression. A float bit pattern is uniformly
//! distributed, so its high bits are usually set and varint costs *more* than the raw width
//! (measured: 5 bytes for an `f32`, 9 for an `f64`, versus 4 and 8). Storing the pattern as
//! `[u8; 4]` / `[u8; 8]` makes serde emit the bytes verbatim: exactly 4/8 bytes under either codec,
//! no tag, no length prefix, no varint. That also removes any dependence on a codec's varint
//! implementation from the float encoding.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A float that may not enter authoritative state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatError {
    /// The value was NaN.
    NotANumber,
    /// The value was `+∞` or `-∞`.
    Infinite,
}

impl fmt::Display for FloatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotANumber => f.write_str("NaN is not allowed in authoritative state"),
            Self::Infinite => f.write_str("infinity is not allowed in authoritative state"),
        }
    }
}

impl std::error::Error for FloatError {}

/// An `f32` stored as its IEEE-754 bit pattern, little-endian, four bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct F32Bits([u8; 4]);

/// An `f64` stored as its IEEE-754 bit pattern, little-endian, eight bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct F64Bits([u8; 8]);

impl F32Bits {
    /// Zero, in canonical `+0.0` form.
    pub const ZERO: Self = Self([0; 4]);

    /// Canonicalise a float into its bits, rejecting non-finite values.
    pub fn from_f32(value: f32) -> Result<Self, FloatError> {
        if value.is_nan() {
            return Err(FloatError::NotANumber);
        }
        if value.is_infinite() {
            return Err(FloatError::Infinite);
        }
        // `-0.0 == 0.0` but their bit patterns differ; canonicalise so equal states hash equally.
        let value = if value == 0.0 { 0.0 } else { value };
        Ok(Self(value.to_bits().to_le_bytes()))
    }

    /// The raw bit pattern as an integer.
    #[must_use]
    pub fn bits(self) -> u32 {
        u32::from_le_bytes(self.0)
    }

    /// The stored little-endian bytes.
    #[must_use]
    pub fn to_le_bytes(self) -> [u8; 4] {
        self.0
    }

    /// Reconstruct the float from its bit pattern.
    #[must_use]
    pub fn to_f32(self) -> f32 {
        f32::from_bits(self.bits())
    }

    /// Build from a raw bit pattern without validation (tests and forensics only).
    ///
    /// Prefer [`F32Bits::from_f32`] on any path that writes authoritative state.
    #[must_use]
    pub fn from_raw_bits(bits: u32) -> Self {
        Self(bits.to_le_bytes())
    }
}

impl F64Bits {
    /// Zero, in canonical `+0.0` form.
    pub const ZERO: Self = Self([0; 8]);

    /// Canonicalise a float into its bits, rejecting non-finite values.
    pub fn from_f64(value: f64) -> Result<Self, FloatError> {
        if value.is_nan() {
            return Err(FloatError::NotANumber);
        }
        if value.is_infinite() {
            return Err(FloatError::Infinite);
        }
        let value = if value == 0.0 { 0.0 } else { value };
        Ok(Self(value.to_bits().to_le_bytes()))
    }

    /// The raw bit pattern as an integer.
    #[must_use]
    pub fn bits(self) -> u64 {
        u64::from_le_bytes(self.0)
    }

    /// The stored little-endian bytes.
    #[must_use]
    pub fn to_le_bytes(self) -> [u8; 8] {
        self.0
    }

    /// Reconstruct the float from its bit pattern.
    #[must_use]
    pub fn to_f64(self) -> f64 {
        f64::from_bits(self.bits())
    }

    /// Build from a raw bit pattern without validation (tests and forensics only).
    #[must_use]
    pub fn from_raw_bits(bits: u64) -> Self {
        Self(bits.to_le_bytes())
    }
}

impl fmt::Display for F32Bits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}(0x{:08x})", self.to_f32(), self.bits())
    }
}

impl fmt::Display for F64Bits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}(0x{:016x})", self.to_f64(), self.bits())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_nan_and_infinity() {
        assert_eq!(F32Bits::from_f32(f32::NAN), Err(FloatError::NotANumber));
        assert_eq!(F32Bits::from_f32(f32::INFINITY), Err(FloatError::Infinite));
        assert_eq!(
            F32Bits::from_f32(f32::NEG_INFINITY),
            Err(FloatError::Infinite)
        );
        assert_eq!(F64Bits::from_f64(f64::NAN), Err(FloatError::NotANumber));
        assert_eq!(F64Bits::from_f64(f64::INFINITY), Err(FloatError::Infinite));
    }

    #[test]
    fn negative_zero_is_canonicalised_so_equal_values_hash_equally() {
        let positive = F32Bits::from_f32(0.0).expect("finite");
        let negative = F32Bits::from_f32(-0.0).expect("finite");
        assert_eq!(positive, negative);
        assert_eq!(positive.bits(), 0);
        assert_eq!(F64Bits::from_f64(-0.0).expect("finite"), F64Bits::ZERO);
    }

    #[test]
    fn bits_round_trip_exactly() {
        for value in [0.0f32, 1.0, -1.5, 3.4e38, 1.0e-45] {
            let bits = F32Bits::from_f32(value).expect("finite");
            assert_eq!(bits.to_f32().to_bits(), value.to_bits());
        }
        for value in [0.0f64, 1.0, -1.5, 1.7e308, 5.0e-324] {
            let bits = F64Bits::from_f64(value).expect("finite");
            assert_eq!(bits.to_f64().to_bits(), value.to_bits());
        }
    }

    /// Locks the encoding: verbatim little-endian bytes, no tag, no length prefix, no varint.
    #[test]
    fn bits_are_encoded_as_fixed_width_little_endian_bytes() {
        let f32_bits = F32Bits::from_f32(1.5).expect("finite");
        assert_eq!(f32_bits.bits(), 0x3FC0_0000);
        for codec in crate::Codec::ALL {
            let encoded = codec.serialize(&f32_bits).expect("encode");
            assert_eq!(
                encoded,
                0x3FC0_0000u32.to_le_bytes().to_vec(),
                "codec {codec} must write the raw 4 bytes"
            );
            let decoded: F32Bits = codec.deserialize(&encoded).expect("decode");
            assert_eq!(decoded, f32_bits);
        }

        let f64_bits = F64Bits::from_f64(1.5).expect("finite");
        assert_eq!(f64_bits.bits(), 0x3FF8_0000_0000_0000);
        for codec in crate::Codec::ALL {
            let encoded = codec.serialize(&f64_bits).expect("encode");
            assert_eq!(
                encoded,
                0x3FF8_0000_0000_0000u64.to_le_bytes().to_vec(),
                "codec {codec} must write the raw 8 bytes"
            );
        }
    }

    #[test]
    fn raw_bits_constructor_keeps_the_pattern() {
        assert_eq!(F32Bits::from_raw_bits(0).to_f32(), 0.0);
        assert_eq!(F64Bits::from_raw_bits(1).bits(), 1);
        assert_eq!(F32Bits::from_raw_bits(0x3FC0_0000).bits(), 0x3FC0_0000);
    }
}
