//! 规范化浮点编码：`f32`/`f64` 以 IEEE-754 位模式传输。
//!
//! `docs/10-performance-budgets-and-transport.md` §2.2 规则 4 禁止文本形式的浮点往返，
//! 也禁止任何依赖平台十进制格式化的编码。因此权威状态保存 IEEE-754 位模式，
//! 这就是这些 newtype 存在的原因：
//!
//! * NaN 与无穷在构造时被拒绝（它们绝不能进入权威状态，`docs/05` §2.3）；
//! * `-0.0` 被规范化为 `+0.0`，因为若非如此，两个比较相等的位模式会对同一个世界
//!   产生两个不同的快照哈希。
//!
//! # 为何用定宽字节而非 `u32`/`u64`
//!
//! 两个编解码器都用 varint 压缩整数。浮点位模式分布均匀，高位通常非零，
//! 因此 varint 的开销比原始宽度*更大*（实测：`f32` 5 字节、`f64` 9 字节，而原始是 4 和 8）。
//! 把位模式存为 `[u8; 4]` / `[u8; 8]` 会让 serde 原样输出字节：在任一编解码器下恰好 4/8 字节，
//! 无标签、无长度前缀、无 varint。这也让浮点编码完全不依赖具体编解码器的 varint 实现。

use std::fmt;

use serde::{Deserialize, Serialize};

/// 不允许进入权威状态的浮点数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatError {
    /// 该值是 NaN。
    NotANumber,
    /// 该值是 `+∞` 或 `-∞`。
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

/// 以 IEEE-754 位模式保存的 `f32`，小端，四字节。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct F32Bits([u8; 4]);

/// 以 IEEE-754 位模式保存的 `f64`，小端，八字节。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct F64Bits([u8; 8]);

impl F32Bits {
    /// 零，采用规范化的 `+0.0` 形式。
    pub const ZERO: Self = Self([0; 4]);

    /// 把浮点数规范化为位模式，拒绝非有限值。
    pub fn from_f32(value: f32) -> Result<Self, FloatError> {
        if value.is_nan() {
            return Err(FloatError::NotANumber);
        }
        if value.is_infinite() {
            return Err(FloatError::Infinite);
        }
        // `-0.0 == 0.0` 但位模式不同；规范化以保证相等的状态得到相同的哈希。
        let value = if value == 0.0 { 0.0 } else { value };
        Ok(Self(value.to_bits().to_le_bytes()))
    }

    /// 以整数表示的原始位模式。
    #[must_use]
    pub fn bits(self) -> u32 {
        u32::from_le_bytes(self.0)
    }

    /// 保存的小端字节。
    #[must_use]
    pub fn to_le_bytes(self) -> [u8; 4] {
        self.0
    }

    /// 从位模式重建浮点数。
    #[must_use]
    pub fn to_f32(self) -> f32 {
        f32::from_bits(self.bits())
    }

    /// 从原始位模式构造，不做校验（仅供测试与取证）。
    ///
    /// 任何写入权威状态的路径都应优先使用 [`F32Bits::from_f32`]。
    #[must_use]
    pub fn from_raw_bits(bits: u32) -> Self {
        Self(bits.to_le_bytes())
    }
}

impl F64Bits {
    /// 零，采用规范化的 `+0.0` 形式。
    pub const ZERO: Self = Self([0; 8]);

    /// 把浮点数规范化为位模式，拒绝非有限值。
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

    /// 以整数表示的原始位模式。
    #[must_use]
    pub fn bits(self) -> u64 {
        u64::from_le_bytes(self.0)
    }

    /// 保存的小端字节。
    #[must_use]
    pub fn to_le_bytes(self) -> [u8; 8] {
        self.0
    }

    /// 从位模式重建浮点数。
    #[must_use]
    pub fn to_f64(self) -> f64 {
        f64::from_bits(self.bits())
    }

    /// 从原始位模式构造，不做校验（仅供测试与取证）。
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

    /// 锁定编码：原样的小端字节，无标签、无长度前缀、无 varint。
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
