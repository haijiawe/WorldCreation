//! Internal macros for the closed vocabularies.
//!
//! Every closed vocabulary in this crate is generated from one declaration so that
//! the three representations cannot drift apart:
//!
//! - the Rust variant (explicit numeric discriminant),
//! - the stable text name used by human-readable encodings, logs and audits,
//! - the fixed-width numeric code used by the binary encoding and by id bit layouts.

/// Declare a closed, fieldless vocabulary with a stable `u8` code and a stable name.
///
/// Generated items: `ALL`, `COUNT`, `code()`, `as_str()`, `from_code()`,
/// `from_text()`, `Display` and a `Serialize`/`Deserialize` pair that emits the text
/// name for human-readable formats and the `u8` code for binary formats.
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
            /// Every variant, in stable code order.
            pub const ALL: &'static [Self] = &[$($name::$variant),+];

            /// Number of variants in this vocabulary.
            pub const COUNT: usize = [$($name::$variant),+].len();

            /// The stable numeric code used by the binary encoding.
            ///
            /// Codes are part of the frozen wire format: never renumber an existing
            /// variant, append new variants with the next unused code.
            pub const fn code(self) -> u8 {
                self as u8
            }

            /// The stable text name used by human-readable encodings and logs.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)+
                }
            }

            /// Decode a numeric code. Unknown codes are rejected rather than guessed.
            ///
            /// This is the unknown-tag rejection path for binary payloads.
            pub fn from_code(code: u8) -> Option<Self> {
                $(if code == $code {
                    return Some($name::$variant);
                })+
                None
            }

            /// Decode a stable text name. Unknown names are rejected.
            ///
            /// This is the unknown-tag rejection path for human-readable payloads.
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

/// Declare a `u32`-backed version newtype.
///
/// Distinct newtypes keep unrelated version numbers from being passed to the wrong
/// call site (`docs/05-domain-runtime-contracts.md` §2.2).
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
            /// The zero version.
            pub const ZERO: Self = Self(0);

            /// Wrap a raw version number.
            pub const fn new(value: u32) -> Self {
                Self(value)
            }

            /// The raw version number.
            pub const fn get(self) -> u32 {
                self.0
            }

            /// The next version number, or `None` at `u32::MAX`.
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

/// Declare a signed integer unit newtype with checked arithmetic.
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
            /// The zero value of this unit.
            pub const ZERO: Self = Self(0);

            /// Wrap a raw integer value.
            ///
            /// No range check is applied; domain systems enforce their own invariants
            /// (for example non-negative ledgers). Floats never use this path: they go
            /// through the `quantize_*` helpers, which apply the crate-wide rounding
            /// rule and reject non-finite input.
            pub const fn new(value: $inner) -> Self {
                Self(value)
            }

            /// The raw integer value, expressed in this unit.
            pub const fn get(self) -> $inner {
                self.0
            }

            /// Checked addition. Returns `None` on overflow; never wraps.
            pub const fn checked_add(self, other: Self) -> Option<Self> {
                match self.0.checked_add(other.0) {
                    Some(sum) => Some(Self(sum)),
                    None => None,
                }
            }

            /// Checked subtraction. Returns `None` on underflow; never wraps.
            pub const fn checked_sub(self, other: Self) -> Option<Self> {
                match self.0.checked_sub(other.0) {
                    Some(difference) => Some(Self(difference)),
                    None => None,
                }
            }

            /// Checked multiplication by a scalar factor of the same integer type.
            ///
            /// Multiplying two *quantities* is meaningless (money times money has no
            /// unit); the factor is deliberately the bare integer. Returns `None` on
            /// overflow; never wraps.
            pub const fn checked_mul(self, factor: $inner) -> Option<Self> {
                match self.0.checked_mul(factor) {
                    Some(product) => Some(Self(product)),
                    None => None,
                }
            }

            /// Checked negation. Returns `None` for the minimum value.
            pub const fn checked_neg(self) -> Option<Self> {
                match self.0.checked_neg() {
                    Some(negated) => Some(Self(negated)),
                    None => None,
                }
            }
        }
    };
}

/// Declare an opaque, externally supplied identifier newtype.
///
/// These identifiers are validated, wrapped `String`s, not bare `String`s: an
/// unvalidated string cannot be passed where a `CommandId` is expected
/// (`docs/05-domain-runtime-contracts.md` §2.1).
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
            /// Maximum accepted length in bytes.
            pub const MAX_LEN: usize = 64;

            /// Validate and wrap an externally supplied identifier.
            ///
            /// Accepts 1 to 64 printable ASCII bytes without spaces or control
            /// characters. Values are preserved verbatim so that ids in snapshots and
            /// replays stay stable.
            pub fn new(value: impl Into<String>) -> Result<Self, crate::DomainError> {
                let value = value.into();
                validate_opaque_identifier($field, &value)?;
                Ok(Self(value))
            }

            /// The identifier text.
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Consume the identifier and return the owned text.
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
