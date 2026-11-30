//! 固定 55 字节的快照文件头。
//!
//! ```text
//! magic("WCSNAP\0\0") | format_version(u16) | codec(u8) | schema_version(u32)
//! | payload_hash(32) | payload_len(u64) | payload
//! ```
//!
//! 所有整数都是小端，所有字段都是定宽，因此文件头布局在每个平台上都相同
//! （`docs/10-performance-budgets-and-transport.md` §2.3）。
//!
//! 格式 v1 不压缩：文件头之后的字节就是载荷本身，因此
//! `file_len = HEADER_LEN + payload_len`（1 KiB 载荷时为 55 + 1024 = 1079）。将来加入
//! 压缩编解码器需要新的 `codec` 标签；若容器布局本身变化，还要提升 `format_version`；
//! `payload_hash` 始终是对未压缩字节做 blake3，因此
//! 内容身份永不依赖编码方式（`docs/05` §9.2、`docs/10` §2.3）。

use crate::codec::Codec;
use crate::error::{Field, SnapshotError};

/// 文件魔数：`WCSNAP` 后跟两个 NUL 字节。
pub const MAGIC: [u8; 8] = *b"WCSNAP\0\0";

/// 本构建写入并接受的容器格式版本。
pub const FORMAT_VERSION: u16 = 1;

/// 本构建接受的容器格式版本。其它版本均为 `VersionUnsupported`。
pub const FORMAT_VERSIONS: &[u64] = &[FORMAT_VERSION as u64];

/// 固定文件头的大小：8 魔数 + 2 格式 + 1 编解码器 + 4 schema + 32 哈希 + 8 长度。
pub const HEADER_LEN: usize = 8 + 2 + 1 + 4 + 32 + 8;

/// 文件头各字段的字节偏移，按声明顺序。
mod offset {
    /// `magic` 的偏移。
    pub(super) const MAGIC: usize = 0;
    /// `format_version` 的偏移。
    pub(super) const FORMAT_VERSION: usize = 8;
    /// `codec` 的偏移。
    pub(super) const CODEC: usize = 10;
    /// `schema_version` 的偏移。
    pub(super) const SCHEMA_VERSION: usize = 11;
    /// `payload_hash` 的偏移。
    pub(super) const PAYLOAD_HASH: usize = 15;
    /// `payload_len` 的偏移。
    pub(super) const PAYLOAD_LEN: usize = 47;
    /// 刚好越过最后一个文件头字段的偏移。
    pub(super) const END: usize = 55;
}

// 防止布局表被误改：`HEADER_LEN` 与最后的偏移必须一致。
const _: () = assert!(offset::END == HEADER_LEN);

/// 解码后的快照头。复制开销低；携带内容身份，而非载荷。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotHeader {
    /// 文件中保存的容器格式版本。
    pub format_version: u16,
    /// 载荷编解码器标签。
    pub codec: Codec,
    /// （未压缩）载荷的 schema 版本。
    pub schema_version: u32,
    /// **未压缩**载荷字节的 blake3。
    pub payload_hash: [u8; 32],
    /// **未压缩**载荷的字节长度。
    pub payload_len: u64,
}

impl SnapshotHeader {
    /// 为 `payload` 构造文件头，从中计算 `payload_hash` 与 `payload_len`。
    ///
    /// 哈希总是对未压缩载荷计算。格式 v1 原样保存载荷，
    /// 因此这里 `payload_len` 既是保存长度也是哈希长度；将来若加入压缩编解码器，
    /// 仍会对未压缩字节做哈希（`docs/10` §2.3）。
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

    /// 把文件头编码为其固定 55 字节形式。
    #[must_use]
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        encode_header(self)
    }

    /// 解码并校验文件头，要求至少 [`HEADER_LEN`] 字节。
    pub fn decode(bytes: &[u8]) -> Result<Self, SnapshotError> {
        decode_header(bytes)
    }

    /// 小写十六进制的 `payload_hash`——用于 SQLite 指针与日志的身份标识。
    #[must_use]
    pub fn payload_hash_hex(&self) -> String {
        blake3::Hash::from(self.payload_hash).to_hex().to_string()
    }

    /// 要求特定的载荷编解码器，例如读取方知道是哪个序列化器产生的数据时。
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

/// 把文件头编码为规范的 55 字节表示。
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

/// 从 `bytes` 解码并校验文件头。
///
/// 校验按顺序进行，让错误指出*第一个*不可信的字段：
/// 魔数 → 格式版本 → 编解码器标签。`schema_version` 由读取方校验，因为它掌握
/// 可接受载荷 schema 的列表。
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
