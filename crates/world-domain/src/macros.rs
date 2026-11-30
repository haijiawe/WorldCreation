//! 封闭词汇表的内部宏。
//!
//! 本 crate 中每个封闭词汇表都由一份声明生成，以保证三种表示不会漂移：
//!
//! - Rust 变体（显式数值判别式）；
//! - 人类可读编码、日志与审计使用的稳定文本名；
//! - 二进制编码与 id 位布局使用的定宽数字编码。

/// 声明一个封闭、无字段的词汇表，带有稳定的 `u8` 编码与稳定名称。
///
/// 生成的项包括：`ALL`、`COUNT`、`code()`、`as_str()`、`from_code()`、
/// `from_text()`、`Display`，以及一对 `Serialize`/`Deserialize`：
/// 人类可读格式输出文本名，二进制格式输出 `u8` 编码。
macro_rules! closed_enum {
    (
        $(#[$enum_meta:meta])*
        pub enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident = $code:literal => $text:literal,
            )+
        }
    ) => {
        $(#[$enum_meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum $name {
            $(
                $(#[$variant_meta])*
                $variant = $code,
            )+
        }

        impl $name {
            /// 所有变体，按稳定的编码顺序排列。
            pub const ALL: &'static [Self] = &[$($name::$variant),+];

            /// 该词汇表中的变体数量。
            pub const COUNT: usize = [$($name::$variant),+].len();

            /// 二进制编码使用的稳定数字编码。
            ///
            /// 编码属于冻结的线格式：绝不要给已有变体重新编号，
            /// 新变体应使用下一个未用编码追加。
            pub const fn code(self) -> u8 {
                self as u8
            }

            /// 人类可读编码与日志使用的稳定文本名。
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)+
                }
            }

            /// 解码数字编码。未知编码一律拒绝，绝不猜测。
            ///
            /// 这是二进制载荷中未知标签的拒绝路径。
            pub fn from_code(code: u8) -> Option<Self> {
                $(if code == $code {
                    return Some($name::$variant);
                })+
                None
            }

            /// 解码稳定文本名。未知名称一律拒绝。
            ///
            /// 这是人类可读载荷中未知标签的拒绝路径。
            pub fn from_text(text: &str) -> Option<Self> {
                $(if text == $text {
                    return Some($name::$variant);
                })+
                None
            }
        }

        impl core::fmt::Display for $name {
            fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str(self.as_str())
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                if serializer.is_human_readable() {
                    serializer.serialize_str(self.as_str())
                } else {
                    serializer.serialize_u8(self.code())
                }
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                if deserializer.is_human_readable() {
                    let text =
                        <std::borrow::Cow<'de, str> as serde::Deserialize<'de>>::deserialize(
                            deserializer,
                        )?;
                    $name::from_text(text.as_ref()).ok_or_else(|| {
                        <D::Error as serde::de::Error>::custom(format_args!(
                            "unknown {} text {:?}",
                            stringify!($name),
                            text.as_ref()
                        ))
                    })
                } else {
                    let code = <u8 as serde::Deserialize<'de>>::deserialize(deserializer)?;
                    $name::from_code(code).ok_or_else(|| {
                        <D::Error as serde::de::Error>::custom(format_args!(
                            "unknown {} code {}",
                            stringify!($name),
                            code
                        ))
                    })
                }
            }
        }
    };
}

/// 声明一个以 `u32` 为底的版本 newtype。
///
/// 不同的 newtype 可防止无关的版本号被传到错误的调用点
/// （`docs/05-domain-runtime-contracts.md` §2.2）。
macro_rules! u32_version {
    (
        $(#[$meta:meta])*
        pub struct $name:ident,
    ) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
            serde::Serialize, serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(u32);

        impl $name {
            /// 零版本。
            pub const ZERO: Self = Self(0);

            /// 包装一个原始版本号。
            pub const fn new(value: u32) -> Self {
                Self(value)
            }

            /// 原始版本号。
            pub const fn get(self) -> u32 {
                self.0
            }

            /// 下一个版本号；在 `u32::MAX` 处为 `None`。
            pub const fn checked_next(self) -> Option<Self> {
                match self.0.checked_add(1) {
                    Some(next) => Some(Self(next)),
                    None => None,
                }
            }
        }

        impl core::fmt::Display for $name {
            fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                core::fmt::Display::fmt(&self.0, formatter)
            }
        }
    };
}

/// 声明一个带检查算术的有符号整数单位 newtype。
macro_rules! signed_unit {
    (
        $(#[$meta:meta])*
        pub struct $name:ident($inner:ty),
    ) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
            serde::Serialize, serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name($inner);

        impl $name {
            /// 该单位的零值。
            pub const ZERO: Self = Self(0);

            /// 包装一个原始整数值。
            ///
            /// 此处不做范围检查；领域系统各自强制自己的不变量（例如账目非负）。
            /// 浮点数绝不走这条路径：它们经过 `quantize_*` 辅助函数，
            /// 后者应用全 crate 统一的舍入规则并拒绝非有限输入。
            pub const fn new(value: $inner) -> Self {
                Self(value)
            }

            /// 以该单位表示的原始整数值。
            pub const fn get(self) -> $inner {
                self.0
            }

            /// 检查加法。溢出时返回 `None`；绝不回绕。
            pub const fn checked_add(self, other: Self) -> Option<Self> {
                match self.0.checked_add(other.0) {
                    Some(sum) => Some(Self(sum)),
                    None => None,
                }
            }

            /// 检查减法。下溢时返回 `None`；绝不回绕。
            pub const fn checked_sub(self, other: Self) -> Option<Self> {
                match self.0.checked_sub(other.0) {
                    Some(difference) => Some(Self(difference)),
                    None => None,
                }
            }

            /// 与同整数类型的标量因子做检查乘法。
            ///
            /// 两个*量*相乘没有意义（钱乘钱没有单位），因此因子刻意采用裸整数。
            /// 溢出时返回 `None`；绝不回绕。
            pub const fn checked_mul(self, factor: $inner) -> Option<Self> {
                match self.0.checked_mul(factor) {
                    Some(product) => Some(Self(product)),
                    None => None,
                }
            }

            /// 检查取负。对最小值返回 `None`。
            pub const fn checked_neg(self) -> Option<Self> {
                match self.0.checked_neg() {
                    Some(negated) => Some(Self(negated)),
                    None => None,
                }
            }
        }
    };
}

/// 声明一个不透明的、外部提供的标识符 newtype。
///
/// 这些标识符是经过校验并包装的 `String`，而不是裸 `String`：
/// 未校验的字符串不能传到期望 `CommandId` 的地方
/// （`docs/05-domain-runtime-contracts.md` §2.1）。
macro_rules! opaque_identifier {
    (
        $(#[$meta:meta])*
        pub struct $name:ident,
        $field:literal,
    ) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize,
        )]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// 可接受的最大字节长度。
            pub const MAX_LEN: usize = 64;

            /// 校验并包装一个外部提供的标识符。
            ///
            /// 接受 1 到 64 个可打印 ASCII 字节，不含空格或控制字符。
            /// 值按原样保留，以保证快照与重放中的 id 稳定。
            pub fn new(value: impl Into<String>) -> Result<Self, crate::DomainError> {
                let value = value.into();
                validate_opaque_identifier($field, &value)?;
                Ok(Self(value))
            }

            /// 标识符文本。
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// 消耗标识符并返回其拥有的文本。
            pub fn into_string(self) -> String {
                self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = crate::DomainError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl TryFrom<&str> for $name {
            type Error = crate::DomainError;

            fn try_from(value: &str) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl core::fmt::Display for $name {
            fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = <String as serde::Deserialize<'de>>::deserialize(deserializer)?;
                $name::new(raw).map_err(<D::Error as serde::de::Error>::custom)
            }
        }
    };
}
