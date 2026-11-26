//! The fixed 55-byte snapshot file header.
//!
//! ```text
//! magic("WCSNAP\0\0") | format_version(u16) | codec(u8) | schema_version(u32)
//! | payload_hash(32) | payload_len(u64) | payload
//! ```
//!
//! All integers are little-endian, all fields are fixed-width, so the header layout is identical
//! on every platform (`docs/10-performance-budgets-and-transport.md` §2.3).
//!
//! Format v1 does not compress: the bytes after the header are the payload itself, so
//! `file_len = HEADER_LEN + payload_len` (55 + 1024 = 1079 for a 1 KiB payload). Adding a
//! compressing codec later requires a new `codec` tag, and a `format_version` bump if the
//! container layout itself changes; `payload_hash` stays blake3 over the uncompressed bytes, so
//! content identity never depends on the encoding (`docs/05` §9.2, `docs/10` §2.3).

use crate::codec::Codec;
use crate::error::{Field, SnapshotError};

/// File magic: `WCSNAP` followed by two NUL bytes.
pub const MAGIC: [u8; 8] = *b"WCSNAP\0\0";

/// Container format version this build writes and accepts.
pub const FORMAT_VERSION: u16 = 1;

/// Container format versions this build accepts. Anything else is `VersionUnsupported`.
pub const FORMAT_VERSIONS: &[u64] = &[FORMAT_VERSION as u64];

/// Size of the fixed header: 8 magic + 2 format + 1 codec + 4 schema + 32 hash + 8 length.
pub const HEADER_LEN: usize = 8 + 2 + 1 + 4 + 32 + 8;

/// Byte offsets of the header fields, in declaration order.
mod offset {
    /// Offset of `magic`.
    pub(super) const MAGIC: usize = 0;
    /// Offset of `format_version`.
    pub(super) const FORMAT_VERSION: usize = 8;
    /// Offset of `codec`.
    pub(super) const CODEC: usize = 10;
    /// Offset of `schema_version`.
    pub(super) const SCHEMA_VERSION: usize = 11;
    /// Offset of `payload_hash`.
    pub(super) const PAYLOAD_HASH: usize = 15;
    /// Offset of `payload_len`.
    pub(super) const PAYLOAD_LEN: usize = 47;
    /// Offset just past the last header field.
    pub(super) const END: usize = 55;
}

// Guard the layout table against accidental edits: `HEADER_LEN` and the last offset must agree.
const _: () = assert!(offset::END == HEADER_LEN);

/// Decoded snapshot header. Cheap to copy; carries content identity, not the payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotHeader {
    /// Container format version stored in the file.
    pub format_version: u16,
    /// Payload codec tag.
    pub codec: Codec,
    /// Schema version of the (uncompressed) payload.
    pub schema_version: u32,
    /// blake3 of the **uncompressed** payload bytes.
    pub payload_hash: [u8; 32],
    /// Length of the **uncompressed** payload in bytes.
    pub payload_len: u64,
}

impl SnapshotHeader {
    /// Build a header for `payload`, computing `payload_hash` and `payload_len` from it.
    ///
    /// The hash is always taken over the uncompressed payload. Format v1 stores it uncompressed,
    /// so here `payload_len` is both the stored and the hashed length; a future compressing codec
    /// would keep hashing the uncompressed bytes (`docs/10` §2.3).
    #[must_use]
    pub fn new(codec: Codec, schema_version: u32, payload: &[u8]) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            codec,
            schema_version,
            payload_hash: blake3::hash(payload).into(),
            payload_len: payload.len() as u64,
        }
    }

    /// Encode the header to its fixed 55-byte form.
    #[must_use]
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        encode_header(self)
    }

    /// Decode and validate a header, requiring at least [`HEADER_LEN`] bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, SnapshotError> {
        decode_header(bytes)
    }

    /// `payload_hash` as lowercase hex — the identity used in SQLite pointers and logs.
    #[must_use]
    pub fn payload_hash_hex(&self) -> String {
        blake3::Hash::from(self.payload_hash).to_hex().to_string()
    }

    /// Require a specific payload codec, e.g. when the reader knows which serializer produced it.
    pub fn require_codec(&self, expected: Codec) -> Result<(), SnapshotError> {
        if self.codec == expected {
            Ok(())
        } else {
            Err(SnapshotError::CodecMismatch {
                field: Field::Codec,
                found: self.codec.tag(),
                expected: Some(expected.tag()),
            })
        }
    }
}

/// Encode a header into its canonical 55-byte representation.
#[must_use]
pub fn encode_header(header: &SnapshotHeader) -> [u8; HEADER_LEN] {
    let mut out = [0u8; HEADER_LEN];
    out[offset::MAGIC..offset::FORMAT_VERSION].copy_from_slice(&MAGIC);
    out[offset::FORMAT_VERSION..offset::CODEC]
        .copy_from_slice(&header.format_version.to_le_bytes());
    out[offset::CODEC] = header.codec.tag();
    out[offset::SCHEMA_VERSION..offset::PAYLOAD_HASH]
        .copy_from_slice(&header.schema_version.to_le_bytes());
    out[offset::PAYLOAD_HASH..offset::PAYLOAD_LEN].copy_from_slice(&header.payload_hash);
    out[offset::PAYLOAD_LEN..offset::END].copy_from_slice(&header.payload_len.to_le_bytes());
    out
}

/// Decode and validate a header from `bytes`.
///
/// Validation is ordered so the error names the *first* field that cannot be trusted:
/// magic → format version → codec tag. `schema_version` is validated by the reader, which owns
/// the list of acceptable payload schemas.
pub fn decode_header(bytes: &[u8]) -> Result<SnapshotHeader, SnapshotError> {
    if bytes.len() < HEADER_LEN {
        return Err(SnapshotError::corrupt(
            Field::File,
            format!(
                "truncated header: needs {HEADER_LEN} bytes, got {}",
                bytes.len()
            ),
        ));
    }
    if bytes[offset::MAGIC..offset::FORMAT_VERSION] != MAGIC {
        return Err(SnapshotError::corrupt(
            Field::Magic,
            format!(
                "expected {:?}, found {:?}",
                MAGIC,
                &bytes[offset::MAGIC..offset::FORMAT_VERSION]
            ),
        ));
    }
    let format_version = u16::from_le_bytes([
        bytes[offset::FORMAT_VERSION],
        bytes[offset::FORMAT_VERSION + 1],
    ]);
    if format_version != FORMAT_VERSION {
        return Err(SnapshotError::version_unsupported(
            Field::FormatVersion,
            u64::from(format_version),
            FORMAT_VERSIONS,
        ));
    }
    let codec = Codec::from_tag(bytes[offset::CODEC])?;
    let mut schema_bytes = [0u8; 4];
    schema_bytes.copy_from_slice(&bytes[offset::SCHEMA_VERSION..offset::PAYLOAD_HASH]);
    let schema_version = u32::from_le_bytes(schema_bytes);
    let mut payload_hash = [0u8; 32];
    payload_hash.copy_from_slice(&bytes[offset::PAYLOAD_HASH..offset::PAYLOAD_LEN]);
    let mut len_bytes = [0u8; 8];
    len_bytes.copy_from_slice(&bytes[offset::PAYLOAD_LEN..offset::END]);
    let payload_len = u64::from_le_bytes(len_bytes);

    Ok(SnapshotHeader {
        format_version,
        codec,
        schema_version,
        payload_hash,
        payload_len,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> SnapshotHeader {
        SnapshotHeader::new(Codec::Postcard, 1, b"hello world")
    }

    #[test]
    fn header_is_55_bytes_and_round_trips() {
        let header = header();
        let bytes = header.encode();
        assert_eq!(bytes.len(), HEADER_LEN);
        assert_eq!(&bytes[..8], &MAGIC);
        assert_eq!(decode_header(&bytes).expect("decode"), header);
    }

    #[test]
    fn header_fields_are_little_endian_and_in_documented_order() {
        let header = SnapshotHeader {
            format_version: FORMAT_VERSION,
            codec: Codec::Bincode,
            schema_version: 0x0102_0304,
            payload_hash: [0xAB; 32],
            payload_len: 0x0102_0304_0506_0708,
        };
        let bytes = header.encode();
        assert_eq!(&bytes[8..10], &[0x01, 0x00], "format_version LE");
        assert_eq!(bytes[10], 2, "codec tag");
        assert_eq!(&bytes[11..15], &[0x04, 0x03, 0x02, 0x01], "schema LE");
        assert_eq!(&bytes[15..47], &[0xAB; 32], "payload_hash");
        assert_eq!(
            &bytes[47..55],
            &[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01],
            "payload_len LE"
        );
    }

    #[test]
    fn hash_covers_payload_and_is_stable() {
        let header = header();
        assert_eq!(
            header.payload_hash,
            <[u8; 32]>::from(blake3::hash(b"hello world"))
        );
        assert_eq!(header.payload_len, 11);
        assert_eq!(header.payload_hash_hex().len(), 64);
    }

    #[test]
    fn short_header_is_corrupt_and_names_the_file() {
        let error = decode_header(&[0u8; 10]).expect_err("short header must fail");
        assert!(error.to_string().contains("truncated header"), "{error}");
        assert_eq!(error.field(), Field::File);
    }

    #[test]
    fn bad_magic_is_corrupt() {
        let mut bytes = header().encode();
        bytes[0] = b'X';
        let error = decode_header(&bytes).expect_err("bad magic must fail");
        assert!(error.to_string().contains("field magic"), "{error}");
    }

    #[test]
    fn unknown_format_version_is_version_unsupported() {
        let mut bytes = header().encode();
        bytes[8] = 2;
        let error = decode_header(&bytes).expect_err("format v2 must be rejected");
        match error {
            SnapshotError::VersionUnsupported { field, found, .. } => {
                assert_eq!(field, Field::FormatVersion);
                assert_eq!(found, 2);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
    }

    #[test]
    fn unknown_codec_tag_is_codec_mismatch() {
        let mut bytes = header().encode();
        bytes[10] = 9;
        let error = decode_header(&bytes).expect_err("codec 9 must be rejected");
        assert!(error.to_string().contains("field codec"), "{error}");
    }

    #[test]
    fn require_codec_reports_expected_and_found() {
        let header = header();
        assert!(header.require_codec(Codec::Postcard).is_ok());
        let error = header
            .require_codec(Codec::Bincode)
            .expect_err("wrong codec must be rejected");
        assert!(error.to_string().contains("caller requires 2"), "{error}");
    }
}
