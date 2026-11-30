//! 载荷编解码器：抽象接口、两个真实实现，以及冻结的默认实现。
//!
//! 快照容器保存已编码的载荷加一个编解码器标签，因此编解码器只需
//! 确定性地完成 `T <-> Vec<u8>` 的转换。有两个真实存在的实现
//! （不是摆设）：两者都由 `benches/snapshot_bench.rs` 的基准测试和
//! `tests/snapshot_container.rs` 的集成测试覆盖。
//!
//! * [`PostcardCodec`]——`postcard`，由 schema 驱动，无自描述元数据。**冻结为
//!   快照 v1 默认实现**（`Codec::DEFAULT`），测量表见 `README.md`。
//! * [`BincodeCodec`]——`bincode`，仅保留用于**调试/测量路径**
//!   （[`Codec::is_debug_only`]）。`bincode` 在上游已停止维护（见 README），这也是
//!   它不作为默认实现的原因之一。

use std::error::Error;
use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// 把值映射为确定性字节并可反向还原的载荷序列化器。
///
/// 该 trait 刻意不是对象安全的（方法是泛型的）：调用方通过
/// [`Codec`] 分发，那才是真正写进文件头的运行时标签。
pub trait PayloadCodec {
    /// 该实现写入文件头的标签。
    fn codec(&self) -> Codec;

    /// 把 `value` 序列化到一个新的字节缓冲区。
    fn serialize<T>(&self, value: &T) -> Result<Vec<u8>, CodecError>
    where
        T: Serialize;

    /// 反序列化一个完整载荷，拒绝尾部多余字节。
    fn deserialize<T>(&self, bytes: &[u8]) -> Result<T, CodecError>
    where
        T: DeserializeOwned;
}

/// `postcard`——schema 驱动、紧凑、无自描述帧。
#[derive(Debug, Clone, Copy, Default)]
pub struct PostcardCodec;

/// `bincode`（2.x serde API）——固定小端 + 变长整数配置。
#[derive(Debug, Clone, Copy, Default)]
pub struct BincodeCodec;

/// 本 crate 为测量而固定的 bincode 配置。
///
/// 经 bincode 2.0.1 源码核实，`bincode::config::standard()` 是 LittleEndian + Varint +
/// NoLimit（`Configuration<LittleEndian, Varint, NoLimit>`，见该 crate 的 `src/config.rs`）。其
/// 产生的精确字节布局还被本模块的 golden 字节测试锁定，因此
/// 未来的 bincode 版本无法在我们不知情的情况下改变编码。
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

/// 快照文件头中保存的运行时编解码器标签（`codec`，一字节）。
///
/// 标签值属于磁盘格式的一部分：绝不要重新编号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Codec {
    /// `postcard`——冻结的快照 v1 默认实现。
    Postcard = 1,
    /// `bincode`——仅用于调试/测量路径。
    Bincode = 2,
}

impl Codec {
    /// 为快照格式 v1 冻结的编解码器。改动它需要一次格式决策，而不是一次
    /// 代码修改：已有快照携带旧标签，必须保持可读。
    pub const DEFAULT: Self = Self::Postcard;

    /// 本构建能编码和解码的所有编解码器。
    pub const ALL: &'static [Self] = &[Self::Postcard, Self::Bincode];

    /// 写入文件头的编解码器标签。
    #[must_use]
    pub fn tag(self) -> u8 {
        self as u8
    }

    /// 解码文件头中的编解码器标签。未知标签是已分类错误，而非猜测。
    pub fn from_tag(tag: u8) -> Result<Self, crate::SnapshotError> {
        match tag {
            1 => Ok(Self::Postcard),
            2 => Ok(Self::Bincode),
            other => Err(crate::SnapshotError::unknown_codec(other)),
        }
    }

    /// 稳定的小写名称，用于日志、基准测试和 README 表格。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Postcard => "postcard",
            Self::Bincode => "bincode",
        }
    }

    /// 对仅用于调试/测量、绝不用于已提交保存的编解码器返回 `true`。
    #[must_use]
    pub fn is_debug_only(self) -> bool {
        self != Self::DEFAULT
    }

    /// 用该编解码器序列化 `value`。
    pub fn serialize<T>(self, value: &T) -> Result<Vec<u8>, CodecError>
    where
        T: Serialize,
    {
        match self {
            Self::Postcard => PostcardCodec.serialize(value),
            Self::Bincode => BincodeCodec.serialize(value),
        }
    }

    /// 用该编解码器反序列化完整载荷，拒绝尾部多余字节。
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

/// 编解码器层面的（反）序列化失败。
///
/// 与 [`crate::SnapshotError`] 分开，因为它描述的是某个*值*无法适配
/// 编解码器，而不是快照文件出错。容器在需要时把解码失败映射为 `Corrupt`
/// 错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// 该值无法转换为字节。
    Encode {
        /// 失败的编解码器。
        codec: Codec,
        /// 底层错误信息。
        detail: String,
    },
    /// 这些字节无法还原为值（或带有尾部多余字节）。
    Decode {
        /// 失败的编解码器。
        codec: Codec,
        /// 底层错误信息。
        detail: String,
    },
}

impl CodecError {
    /// 报告该失败的编解码器。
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

    /// 声明顺序即编码顺序；下面的变体索引就是冻结的标签。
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

    /// 锁定 postcard 字节布局：显式的 Option 标签、显式的枚举标签、声明顺序。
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

    /// 在固定的 `standard()` 配置下锁定 bincode 字节布局。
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
