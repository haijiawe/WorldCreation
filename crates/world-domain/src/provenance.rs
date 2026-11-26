//! 数据溯源：REAL / SEEDED / HYBRID 与权威顺序
//! （`docs/13` §5.2、`docs/14` §3.4）。
//!
//! 设计包要求“每个数带来源、时间、分辨率、版本”，并且把数据分成三类：
//!
//! * [`DataClass::Real`]：实测、官方统计或作者给定的事实；必须有来源。
//! * [`DataClass::Seeded`]：由种子程序化生成，物理自洽但不是实测；必须有种子指纹。
//! * [`DataClass::Hybrid`]：真实骨架 + 程序化补值；来源与种子都必须在，补值部分单独标
//!   SEEDED。
//!
//! 权威顺序由 [`Authority`] 的编码给出：`Measured` > `Official` > `AuthorSet` >
//! `Simulated` > `Procedural`。冲突时高权威赢；同权威如何裁决不在本模块定义，调用方必须
//! 显式写出规则，不能靠“后写覆盖先写”。
//!
//! # 这不是什么
//!
//! 本模块不联网、不读文件、不查数据库，也不做引用管理。它只把“这个数从哪来”变成可序列化、
//! 可校验的类型；真正的来源登记表、校准数据与版本清单由内容层/数据层提供。

use serde::{Deserialize, Serialize};

closed_enum! {
    /// 一个值的产生方式。
    pub enum DataClass {
        /// 实测、官方统计或作者给定的事实。
        Real = 0 => "real",
        /// 由种子程序化生成；物理自洽，但不是实测。
        Seeded = 1 => "seeded",
        /// 真实骨架 + 程序化补值；补值部分必须另行标 `Seeded`。
        Hybrid = 2 => "hybrid",
    }
}

closed_enum! {
    /// 数据权威顺序。编码越小，权威越高。
    pub enum Authority {
        /// 实测。
        Measured = 0 => "measured",
        /// 官方统计或官方发布。
        Official = 1 => "official",
        /// 作者设定（内容包、剧本、人工给定的世界事实）。
        AuthorSet = 2 => "author_set",
        /// 模拟输出。
        Simulated = 3 => "simulated",
        /// 程序化补值。
        Procedural = 4 => "procedural",
    }
}

/// 一个来源引用（数据集 id、文件、URL 或文献标识）。
///
/// 只做最小校验：非空、无控制字符、长度不超过 [`MAX_SOURCE_CHARS`]。来源表如何组织不在
/// 本类型里决定；它只保证“有一个可追溯的字符串”。
pub const MAX_SOURCE_CHARS: usize = 256;

/// 一个分辨率描述（例如 `cell_100m`、`annual`、`1_day`、`admin_2`）。
///
/// 自由文本是有意的：不同系统用不同分辨率，强塞一个闭集会在新增数据源时逼着改 schema。
pub const MAX_RESOLUTION_CHARS: usize = 64;

/// 来源引用。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceRef(String);

impl SourceRef {
    /// 构造一个来源引用。
    ///
    /// # Errors
    ///
    /// 空串、超过 [`MAX_SOURCE_CHARS`] 个字符、含控制字符时拒绝。
    pub fn new(text: &str) -> Result<Self, ProvenanceError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(ProvenanceError::EmptySource);
        }
        if trimmed.chars().count() > MAX_SOURCE_CHARS {
            return Err(ProvenanceError::SourceTooLong {
                max: MAX_SOURCE_CHARS,
            });
        }
        if trimmed.chars().any(char::is_control) {
            return Err(ProvenanceError::SourceControl);
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// 原始字符串。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for SourceRef {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// 分辨率描述。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Resolution(String);

impl Resolution {
    /// 构造一个分辨率描述。
    ///
    /// # Errors
    ///
    /// 空串、超过 [`MAX_RESOLUTION_CHARS`] 个字符、含控制字符时拒绝。
    pub fn new(text: &str) -> Result<Self, ProvenanceError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(ProvenanceError::EmptyResolution);
        }
        if trimmed.chars().count() > MAX_RESOLUTION_CHARS {
            return Err(ProvenanceError::ResolutionTooLong {
                max: MAX_RESOLUTION_CHARS,
            });
        }
        if trimmed.chars().any(char::is_control) {
            return Err(ProvenanceError::ResolutionControl);
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// 原始字符串。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for Resolution {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// 观测日期（公历，年 1..=9999）。
///
/// 用三个整数而不是 `YYYYMMDD` 整数，是为了让“2 月 30 日”这种值在构造时就被拒绝，而不是
/// 等到读取时才发现。序列化成 `{year, month, day}`，二进制编码是三个整数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ObservedOn {
    year: u16,
    month: u8,
    day: u8,
}

impl ObservedOn {
    /// 构造并校验一个公历日期。
    ///
    /// # Errors
    ///
    /// 年不在 `1..=9999`、月不在 `1..=12`、日超过当月天数时拒绝。
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, ProvenanceError> {
        let value = Self { year, month, day };
        value.validate()?;
        Ok(value)
    }

    /// 年。
    #[must_use]
    pub const fn year(self) -> u16 {
        self.year
    }

    /// 月。
    #[must_use]
    pub const fn month(self) -> u8 {
        self.month
    }

    /// 日。
    #[must_use]
    pub const fn day(self) -> u8 {
        self.day
    }

    /// 校验日期本身（反序列化后也必须再走一次）。
    ///
    /// # Errors
    ///
    /// 同 [`Self::new`]。
    pub fn validate(self) -> Result<(), ProvenanceError> {
        if self.year == 0 || self.year > 9999 || self.month == 0 || self.month > 12 {
            return Err(ProvenanceError::InvalidDate {
                year: self.year,
                month: self.month,
                day: self.day,
            });
        }
        if self.day == 0 || self.day > days_in_month(self.year, self.month) {
            return Err(ProvenanceError::InvalidDate {
                year: self.year,
                month: self.month,
                day: self.day,
            });
        }
        Ok(())
    }
}

/// 当月天数（公历）。
#[must_use]
pub const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// 是否闰年（公历规则）。
#[must_use]
pub const fn is_leap_year(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

/// 一个 256 位种子指纹。
///
/// 当前 `world-gen` 的种子还是 64 位；[`Self::from_u64`] 是兼容路径，把 64 位放在前 8 字节、
/// 其余补零。S0–S7 批次接入 256 位根种子后，改用 [`Self::from_root_seed`]，并升版本。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SeedFingerprint([u8; 32]);

impl SeedFingerprint {
    /// 从 256 位根种子构造。
    #[must_use]
    pub const fn from_root_seed(root: [u8; 32]) -> Self {
        Self(root)
    }

    /// 从当前 64 位世界种子构造（兼容路径）。
    #[must_use]
    pub const fn from_u64(seed: u64) -> Self {
        let mut bytes = [0u8; 32];
        let mut index: usize = 0;
        while index < 8 {
            bytes[index] = (seed >> (index * 8)) as u8;
            index += 1;
        }
        Self(bytes)
    }

    /// 原始字节。
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// 小写十六进制表示（日志与审计用）。
    #[must_use]
    pub fn to_hex(self) -> String {
        let mut text = String::with_capacity(64);
        for byte in self.0 {
            use core::fmt::Write;
            write!(&mut text, "{byte:02x}").expect("writing to a String cannot fail");
        }
        text
    }
}

impl core::fmt::Display for SeedFingerprint {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

/// 一条数据出处。
///
/// 字段顺序是编码顺序：只追加，不重排。当前不进入 `WorldState`；R2 才会把它接到
/// `WorldOutput` 的逐层 provenance 段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    class: DataClass,
    authority: Authority,
    source: Option<SourceRef>,
    seed: Option<SeedFingerprint>,
    resolution: Resolution,
    version: u16,
    observed_on: Option<ObservedOn>,
}

impl Provenance {
    /// 一个 REAL 值（实测、官方统计或作者设定）。
    ///
    /// # Errors
    ///
    /// 权威与 REAL 不匹配、来源缺失、带种子、版本为 0、日期非法时拒绝。
    pub fn real(
        source: SourceRef,
        authority: Authority,
        resolution: Resolution,
        version: u16,
        observed_on: Option<ObservedOn>,
    ) -> Result<Self, ProvenanceError> {
        let value = Self {
            class: DataClass::Real,
            authority,
            source: Some(source),
            seed: None,
            resolution,
            version,
            observed_on,
        };
        value.validate()?;
        Ok(value)
    }

    /// 一个作者设定的 REAL 值（内容包、剧本、人工给定事实）。
    ///
    /// # Errors
    ///
    /// 同 [`Self::real`]。
    pub fn author_set(
        source: SourceRef,
        resolution: Resolution,
        version: u16,
    ) -> Result<Self, ProvenanceError> {
        Self::real(source, Authority::AuthorSet, resolution, version, None)
    }

    /// 一个 SEEDED 值（权威为 [`Authority::Simulated`]）。
    ///
    /// # Errors
    ///
    /// 权威与 SEEDED 不匹配、种子缺失、带观测日期、版本为 0 时拒绝。
    pub fn seeded(
        seed: SeedFingerprint,
        resolution: Resolution,
        version: u16,
    ) -> Result<Self, ProvenanceError> {
        Self::seeded_with(seed, Authority::Simulated, resolution, version)
    }

    /// 一个 SEEDED 值，显式指定权威（`Simulated` 或 `Procedural`）。
    ///
    /// # Errors
    ///
    /// 权威与 SEEDED 不匹配、种子缺失、带观测日期、版本为 0 时拒绝。
    pub fn seeded_with(
        seed: SeedFingerprint,
        authority: Authority,
        resolution: Resolution,
        version: u16,
    ) -> Result<Self, ProvenanceError> {
        let value = Self {
            class: DataClass::Seeded,
            authority,
            source: None,
            seed: Some(seed),
            resolution,
            version,
            observed_on: None,
        };
        value.validate()?;
        Ok(value)
    }

    /// 一个 HYBRID 值：真实骨架 + 程序化补值。
    ///
    /// # Errors
    ///
    /// 来源或种子缺失、版本为 0、日期非法时拒绝。
    pub fn hybrid(
        source: SourceRef,
        seed: SeedFingerprint,
        authority: Authority,
        resolution: Resolution,
        version: u16,
        observed_on: Option<ObservedOn>,
    ) -> Result<Self, ProvenanceError> {
        let value = Self {
            class: DataClass::Hybrid,
            authority,
            source: Some(source),
            seed: Some(seed),
            resolution,
            version,
            observed_on,
        };
        value.validate()?;
        Ok(value)
    }

    /// 数据类别。
    #[must_use]
    pub const fn class(&self) -> DataClass {
        self.class
    }

    /// 权威。
    #[must_use]
    pub const fn authority(&self) -> Authority {
        self.authority
    }

    /// 来源；SEEDED 值没有来源。
    #[must_use]
    pub fn source(&self) -> Option<&SourceRef> {
        self.source.as_ref()
    }

    /// 种子指纹；REAL 值没有种子。
    #[must_use]
    pub const fn seed(&self) -> Option<SeedFingerprint> {
        self.seed
    }

    /// 分辨率。
    #[must_use]
    pub fn resolution(&self) -> &Resolution {
        &self.resolution
    }

    /// 数据版本（至少 1）。
    #[must_use]
    pub const fn version(&self) -> u16 {
        self.version
    }

    /// 观测日期；SEEDED 值没有观测日期。
    #[must_use]
    pub const fn observed_on(&self) -> Option<ObservedOn> {
        self.observed_on
    }

    /// 本出处是否比 `other` 更权威。
    ///
    /// 只比较 [`Authority`]；同权威时的裁决不在本模块定义。
    #[must_use]
    pub const fn outranks(&self, other: &Self) -> bool {
        (self.authority as u8) < (other.authority as u8)
    }

    /// 校验所有跨字段规则。
    ///
    /// # Errors
    ///
    /// 见 [`ProvenanceError`]。
    pub fn validate(&self) -> Result<(), ProvenanceError> {
        if self.version == 0 {
            return Err(ProvenanceError::ZeroVersion);
        }
        if let Some(date) = self.observed_on {
            date.validate()?;
        }
        match self.class {
            DataClass::Real => {
                if !matches!(
                    self.authority,
                    Authority::Measured | Authority::Official | Authority::AuthorSet
                ) {
                    return Err(ProvenanceError::AuthorityClassMismatch {
                        class: self.class,
                        authority: self.authority,
                    });
                }
                if self.source.is_none() {
                    return Err(ProvenanceError::MissingSource { class: self.class });
                }
                if self.seed.is_some() {
                    return Err(ProvenanceError::SeedOnReal);
                }
            }
            DataClass::Seeded => {
                if !matches!(self.authority, Authority::Simulated | Authority::Procedural) {
                    return Err(ProvenanceError::AuthorityClassMismatch {
                        class: self.class,
                        authority: self.authority,
                    });
                }
                if self.seed.is_none() {
                    return Err(ProvenanceError::MissingSeed { class: self.class });
                }
                if self.observed_on.is_some() {
                    return Err(ProvenanceError::ObservationOnSeeded);
                }
            }
            DataClass::Hybrid => {
                if self.source.is_none() {
                    return Err(ProvenanceError::MissingSource { class: self.class });
                }
                if self.seed.is_none() {
                    return Err(ProvenanceError::MissingSeed { class: self.class });
                }
            }
        }
        Ok(())
    }
}

/// 溯源构造/校验失败。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProvenanceError {
    /// 来源为空。
    #[error("source reference must not be empty")]
    EmptySource,

    /// 来源过长。
    #[error("source reference exceeds {max} characters")]
    SourceTooLong {
        /// 允许的最大字符数。
        max: usize,
    },

    /// 来源含控制字符。
    #[error("source reference contains a control character")]
    SourceControl,

    /// 分辨率为空。
    #[error("resolution must not be empty")]
    EmptyResolution,

    /// 分辨率过长。
    #[error("resolution exceeds {max} characters")]
    ResolutionTooLong {
        /// 允许的最大字符数。
        max: usize,
    },

    /// 分辨率含控制字符。
    #[error("resolution contains a control character")]
    ResolutionControl,

    /// 版本为 0。
    #[error("provenance version must be at least 1")]
    ZeroVersion,

    /// 该类数据必须有来源。
    #[error("{class} provenance requires a source")]
    MissingSource {
        /// 数据类别。
        class: DataClass,
    },

    /// 该类数据必须有种子。
    #[error("{class} provenance requires a seed")]
    MissingSeed {
        /// 数据类别。
        class: DataClass,
    },

    /// REAL 值不应带种子。
    #[error("real provenance must not carry a seed")]
    SeedOnReal,

    /// SEEDED 值不应带观测日期。
    #[error("seeded provenance must not carry an observation date")]
    ObservationOnSeeded,

    /// 权威与数据类别不匹配。
    #[error("authority {authority} is not valid for {class} provenance")]
    AuthorityClassMismatch {
        /// 数据类别。
        class: DataClass,
        /// 权威。
        authority: Authority,
    },

    /// 日期非法。
    #[error("invalid observation date {year:04}-{month:02}-{day:02}")]
    InvalidDate {
        /// 年。
        year: u16,
        /// 月。
        month: u8,
        /// 日。
        day: u8,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> SourceRef {
        SourceRef::new("alptal-erlenbach-1978-2025").expect("source")
    }

    fn resolution() -> Resolution {
        Resolution::new("annual_1978_2025").expect("resolution")
    }

    #[test]
    fn real_requires_a_source_and_no_seed() {
        let value = Provenance::real(
            source(),
            Authority::Measured,
            resolution(),
            1,
            Some(ObservedOn::new(2025, 1, 1).expect("date")),
        )
        .expect("valid real provenance");
        assert_eq!(value.class(), DataClass::Real);
        assert_eq!(
            value.source().expect("source").as_str(),
            "alptal-erlenbach-1978-2025"
        );
        assert!(value.seed().is_none());
        assert_eq!(value.version(), 1);
    }

    #[test]
    fn author_set_is_real_but_not_measured() {
        let value =
            Provenance::author_set(source(), resolution(), 2).expect("valid author provenance");
        assert_eq!(value.authority(), Authority::AuthorSet);
        assert!(value.outranks(
            &Provenance::seeded(SeedFingerprint::from_u64(7), resolution(), 1).expect("seeded")
        ));
        assert!(
            !value.outranks(
                &Provenance::real(source(), Authority::Official, resolution(), 1, None)
                    .expect("official")
            )
        );
    }

    #[test]
    fn seeded_requires_a_seed_and_rejects_an_observation_date() {
        let seeded = Provenance::seeded(SeedFingerprint::from_u64(42), resolution(), 1)
            .expect("valid seeded provenance");
        assert_eq!(seeded.class(), DataClass::Seeded);
        assert!(seeded.source().is_none());
        assert_eq!(
            seeded.seed().expect("seed").to_hex().len(),
            64,
            "a seed fingerprint is 256 bits"
        );

        let mut invalid = seeded.clone();
        invalid.observed_on = Some(ObservedOn::new(2025, 1, 1).expect("date"));
        assert_eq!(
            invalid.validate(),
            Err(ProvenanceError::ObservationOnSeeded)
        );
    }

    #[test]
    fn seeded_cannot_claim_measured_authority() {
        let mut value =
            Provenance::seeded(SeedFingerprint::from_u64(1), resolution(), 1).expect("seeded");
        value.authority = Authority::Measured;
        assert_eq!(
            value.validate(),
            Err(ProvenanceError::AuthorityClassMismatch {
                class: DataClass::Seeded,
                authority: Authority::Measured,
            })
        );
    }

    #[test]
    fn hybrid_requires_both_source_and_seed() {
        let value = Provenance::hybrid(
            source(),
            SeedFingerprint::from_u64(9),
            Authority::Simulated,
            resolution(),
            1,
            None,
        )
        .expect("valid hybrid");
        assert_eq!(value.class(), DataClass::Hybrid);
        assert!(value.source().is_some());
        assert!(value.seed().is_some());
    }

    #[test]
    fn version_zero_is_rejected() {
        let value = Provenance::real(source(), Authority::Measured, resolution(), 0, None);
        assert_eq!(value, Err(ProvenanceError::ZeroVersion));
    }

    #[test]
    fn observed_dates_reject_impossible_values() {
        assert!(
            ObservedOn::new(2025, 2, 29).is_err(),
            "2025 is not a leap year"
        );
        assert!(ObservedOn::new(2024, 2, 29).is_ok(), "2024 is a leap year");
        assert!(
            ObservedOn::new(1900, 2, 29).is_err(),
            "1900 is not a leap year"
        );
        assert!(ObservedOn::new(2000, 2, 29).is_ok(), "2000 is a leap year");
        assert!(ObservedOn::new(2025, 13, 1).is_err());
        assert!(ObservedOn::new(0, 1, 1).is_err());
    }

    #[test]
    fn sources_and_resolutions_reject_empty_and_control_text() {
        assert_eq!(SourceRef::new("   "), Err(ProvenanceError::EmptySource));
        assert_eq!(
            SourceRef::new("a\u{0000}b"),
            Err(ProvenanceError::SourceControl)
        );
        assert_eq!(Resolution::new(""), Err(ProvenanceError::EmptyResolution));
        assert_eq!(
            Resolution::new("a\u{0007}b"),
            Err(ProvenanceError::ResolutionControl)
        );
    }

    #[test]
    fn seed_fingerprints_are_stable_and_ordered() {
        let zero = SeedFingerprint::from_u64(0);
        let one = SeedFingerprint::from_u64(1);
        assert_eq!(zero.as_bytes()[0], 0);
        assert_eq!(one.as_bytes()[0], 1);
        assert_eq!(one.to_hex().len(), 64);
        assert_eq!(
            zero.to_hex(),
            "0000000000000000000000000000000000000000000000000000000000000000"
        );
    }

    #[test]
    fn provenance_round_trips_through_json() {
        let value = Provenance::hybrid(
            source(),
            SeedFingerprint::from_u64(123),
            Authority::Simulated,
            Resolution::new("cell_100m").expect("resolution"),
            3,
            Some(ObservedOn::new(2024, 6, 30).expect("date")),
        )
        .expect("hybrid");
        let json = serde_json::to_string(&value).expect("json");
        let decoded: Provenance = serde_json::from_str(&json).expect("json");
        assert_eq!(decoded, value);
    }
}
