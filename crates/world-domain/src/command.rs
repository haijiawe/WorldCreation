//! 玩家命令的种类标签与定长载荷。
//!
//! 命令与 proposal 的区别只有一处：proposal 是模型或规则**提出**的意图，
//! 命令是玩家**已经决定**的输入。两者都在 tick 的输入阶段落地
//! （`docs/05` §6.1），因此载荷同样是封闭集合、定长编码、拒绝未知种类：
//! 自由格式的指令无法界定边界、无法重放，也无法向玩家解释。
//!
//! # 线格式
//!
//! 每个载荷的首字节是 schema 版本，其余字段按大端定长排列。长度或版本
//! 不符一律拒绝，绝不做部分解析——被当作合法数据存储下来的半个载荷
//! 会在重放时变成另一个世界。

use crate::{DomainError, EntityId, PayloadDefect};

/// `set_market_tax` 的命令种类标签：设置某个市场对交易额征收的税率。
pub const COMMAND_KIND_SET_MARKET_TAX: &str = "set_market_tax";

/// `treasury_grant` 的命令种类标签：从国库向某个人转移一笔钱。
pub const COMMAND_KIND_TREASURY_GRANT: &str = "treasury_grant";

/// `order_being` 的命令种类标签：命令某个人在本 tick 做什么。
pub const COMMAND_KIND_ORDER_BEING: &str = "order_being";

/// `set_civil_law` 的命令种类标签：改一条文明法（R47）。
pub const COMMAND_KIND_SET_CIVIL_LAW: &str = "set_civil_law";

/// `set_censorship` 的命令种类标签：改一个区域的审查级别（R52）。
pub const COMMAND_KIND_SET_CENSORSHIP: &str = "set_censorship";

/// `improve_parcel` 的命令种类标签：改一块地的水土保持改良度（R79）。
pub const COMMAND_KIND_IMPROVE_PARCEL: &str = "improve_parcel";

/// `set_parcel_practice` 的命令种类标签：改一块地的水土保持措施（R81）。
pub const COMMAND_KIND_SET_PARCEL_PRACTICE: &str = "set_parcel_practice";

/// 全部命令种类，按登记顺序排列。用于穷举测试与 CLI 帮助。
pub const COMMAND_KINDS: [&str; 7] = [
    COMMAND_KIND_SET_MARKET_TAX,
    COMMAND_KIND_TREASURY_GRANT,
    COMMAND_KIND_ORDER_BEING,
    COMMAND_KIND_SET_CIVIL_LAW,
    COMMAND_KIND_SET_CENSORSHIP,
    COMMAND_KIND_IMPROVE_PARCEL,
    COMMAND_KIND_SET_PARCEL_PRACTICE,
];

/// 命令载荷的线格式 schema 版本。
pub const COMMAND_SCHEMA_VERSION: u8 = 1;

/// [`SetMarketTaxPayload`] 编码后的总字节长度。
pub const SET_MARKET_TAX_PAYLOAD_LEN: usize = 19;

/// [`TreasuryGrantPayload`] 编码后的总字节长度。
pub const TREASURY_GRANT_PAYLOAD_LEN: usize = 25;

/// [`OrderBeingPayload`] 编码后的总字节长度。
pub const ORDER_BEING_PAYLOAD_LEN: usize = 18;

/// 税率上限，单位为基点（100%）。
///
/// 与 `world-sim` 的 `SetMarketTaxRate` 校验同一个数：这里拒绝是为了让
/// 非法命令在解码阶段就失败，而不是等到 tick 的输入阶段。
pub const MAX_TAX_BP: u16 = 10_000;

/// 设置某个市场的税率。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetMarketTaxPayload {
    schema_version: u8,
    location: EntityId,
    tax_bp: u16,
}

impl SetMarketTaxPayload {
    /// 以当前 schema 版本构造载荷。`tax_bp` 的上下界由 [`Self::from_bytes`]
    /// 与模拟侧的领域校验共同把守。
    #[must_use]
    pub const fn new(location: EntityId, tax_bp: u16) -> Self {
        Self {
            schema_version: COMMAND_SCHEMA_VERSION,
            location,
            tax_bp,
        }
    }

    /// 被征税的市场所在地点。
    #[must_use]
    pub const fn location(self) -> EntityId {
        self.location
    }

    /// 新的税率，单位为基点。
    #[must_use]
    pub const fn tax_bp(self) -> u16 {
        self.tax_bp
    }

    /// 该载荷解码自（或创建于）的 schema 版本。
    #[must_use]
    pub const fn schema_version(self) -> u8 {
        self.schema_version
    }

    /// 编码为冻结的 19 字节布局：`[schema][location 16][tax_bp 2]`。
    #[must_use]
    pub fn to_bytes(self) -> [u8; SET_MARKET_TAX_PAYLOAD_LEN] {
        let mut out = [0u8; SET_MARKET_TAX_PAYLOAD_LEN];
        out[0] = self.schema_version;
        out[1..17].copy_from_slice(&self.location.raw().to_be_bytes());
        out[17..19].copy_from_slice(&self.tax_bp.to_be_bytes());
        out
    }

    /// 解码冻结的布局，拒绝任何偏差而不做猜测。
    ///
    /// # 错误
    ///
    /// 长度错误、schema 未知、`tax_bp > MAX_TAX_BP` 或 16 字节没有编码出
    /// 合法标识符时返回 [`DomainError`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError> {
        if bytes.len() != SET_MARKET_TAX_PAYLOAD_LEN {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::WrongLength {
                    expected: SET_MARKET_TAX_PAYLOAD_LEN,
                    found: bytes.len(),
                },
            });
        }
        let schema_version = bytes[0];
        if schema_version != COMMAND_SCHEMA_VERSION {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: schema_version,
                    expected: COMMAND_SCHEMA_VERSION,
                },
            });
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bytes[1..17]);
        let location = EntityId::from_raw(u128::from_be_bytes(raw))?;
        let mut tax = [0u8; 2];
        tax.copy_from_slice(&bytes[17..19]);
        let tax_bp = u16::from_be_bytes(tax);
        if tax_bp > MAX_TAX_BP {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::ValueOutOfRange {
                    field: "tax_bp",
                    found: i64::from(tax_bp),
                },
            });
        }
        Ok(Self {
            schema_version,
            location,
            tax_bp,
        })
    }
}

/// 从国库向某个人转移一笔钱。
///
/// 金额只允许正数：负数的“拨款”就是向个人收钱，那是税与罚金的职责，
/// 不该从这条命令进来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreasuryGrantPayload {
    schema_version: u8,
    being: EntityId,
    amount: i64,
}

impl TreasuryGrantPayload {
    /// 以当前 schema 版本构造载荷。
    #[must_use]
    pub const fn new(being: EntityId, amount: i64) -> Self {
        Self {
            schema_version: COMMAND_SCHEMA_VERSION,
            being,
            amount,
        }
    }

    /// 收款的人。
    #[must_use]
    pub const fn being(self) -> EntityId {
        self.being
    }

    /// 转移金额，单位为最小货币单位。
    #[must_use]
    pub const fn amount(self) -> i64 {
        self.amount
    }

    /// 该载荷解码自（或创建于）的 schema 版本。
    #[must_use]
    pub const fn schema_version(self) -> u8 {
        self.schema_version
    }

    /// 编码为冻结的 25 字节布局：`[schema][being 16][amount 8]`。
    #[must_use]
    pub fn to_bytes(self) -> [u8; TREASURY_GRANT_PAYLOAD_LEN] {
        let mut out = [0u8; TREASURY_GRANT_PAYLOAD_LEN];
        out[0] = self.schema_version;
        out[1..17].copy_from_slice(&self.being.raw().to_be_bytes());
        out[17..25].copy_from_slice(&self.amount.to_be_bytes());
        out
    }

    /// 解码冻结的布局。
    ///
    /// # 错误
    ///
    /// 长度错误、schema 未知、金额不是正数或标识符非法时返回 [`DomainError`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError> {
        if bytes.len() != TREASURY_GRANT_PAYLOAD_LEN {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::WrongLength {
                    expected: TREASURY_GRANT_PAYLOAD_LEN,
                    found: bytes.len(),
                },
            });
        }
        let schema_version = bytes[0];
        if schema_version != COMMAND_SCHEMA_VERSION {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: schema_version,
                    expected: COMMAND_SCHEMA_VERSION,
                },
            });
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bytes[1..17]);
        let being = EntityId::from_raw(u128::from_be_bytes(raw))?;
        let mut amount = [0u8; 8];
        amount.copy_from_slice(&bytes[17..25]);
        let amount = i64::from_be_bytes(amount);
        if amount <= 0 {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::ValueOutOfRange {
                    field: "amount",
                    found: amount,
                },
            });
        }
        Ok(Self {
            schema_version,
            being,
            amount,
        })
    }
}

/// 命令某个人在本 tick 做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderBeingPayload {
    schema_version: u8,
    being: EntityId,
    intent: u8,
}

impl OrderBeingPayload {
    /// 以当前 schema 版本构造载荷。`intent` 的登记范围由 [`Self::from_bytes`]
    /// 与模拟侧读取时的 `BeingIntent::from_code` 共同把守。
    #[must_use]
    pub const fn new(being: EntityId, intent: u8) -> Self {
        Self {
            schema_version: COMMAND_SCHEMA_VERSION,
            being,
            intent,
        }
    }

    /// 被命令的人。
    #[must_use]
    pub const fn being(self) -> EntityId {
        self.being
    }

    /// 意图的线编码，见 [`crate::BeingIntent::code`]。
    #[must_use]
    pub const fn intent(self) -> u8 {
        self.intent
    }

    /// 该载荷解码自（或创建于）的 schema 版本。
    #[must_use]
    pub const fn schema_version(self) -> u8 {
        self.schema_version
    }

    /// 编码为冻结的 18 字节布局：`[schema][being 16][intent 1]`。
    #[must_use]
    pub fn to_bytes(self) -> [u8; ORDER_BEING_PAYLOAD_LEN] {
        let mut out = [0u8; ORDER_BEING_PAYLOAD_LEN];
        out[0] = self.schema_version;
        out[1..17].copy_from_slice(&self.being.raw().to_be_bytes());
        out[17] = self.intent;
        out
    }

    /// 解码冻结的布局。
    ///
    /// # 错误
    ///
    /// 长度错误、schema 未知或标识符非法时返回 [`DomainError`]。意图编码
    /// 是否已登记由模拟侧判断，因为登记表在 [`crate::BeingIntent`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError> {
        if bytes.len() != ORDER_BEING_PAYLOAD_LEN {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::WrongLength {
                    expected: ORDER_BEING_PAYLOAD_LEN,
                    found: bytes.len(),
                },
            });
        }
        let schema_version = bytes[0];
        if schema_version != COMMAND_SCHEMA_VERSION {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: schema_version,
                    expected: COMMAND_SCHEMA_VERSION,
                },
            });
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bytes[1..17]);
        let being = EntityId::from_raw(u128::from_be_bytes(raw))?;
        Ok(Self {
            schema_version,
            being,
            intent: bytes[17],
        })
    }
}

/// [`CivilLawPayload`] 编码后的总字节长度。
pub const SET_CIVIL_LAW_PAYLOAD_LEN: usize = 10;

/// 文明法的七个可配字段，线编码 0..=6（R47）。
///
/// 编号与顺序是线格式的一部分：只追加、不改号。字段名与
/// `world-sim` 的 [`crate::rules`] 侧拼写一致，拒绝文案直接用它。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CivilLawField {
    /// 成年年龄，岁。
    AdultFromYears = 0,
    /// 婚配最大年龄差，岁。
    SpouseMaxAgeGap = 1,
    /// 每日最多新结婚姻数。
    MaxMarriagesPerDay = 2,
    /// 男性可婚年龄上限，岁。
    MarryToYearsMale = 3,
    /// 女性可婚年龄上限，岁。
    MarryToYearsFemale = 4,
    /// 遗产税率，基点。
    InheritanceTaxBp = 5,
    /// 继承顺序第一层，取 `InheritanceRule` 的编码。
    InheritanceRule = 6,
}

impl CivilLawField {
    /// 全部字段，按线编码顺序。
    pub const ALL: [Self; 7] = [
        Self::AdultFromYears,
        Self::SpouseMaxAgeGap,
        Self::MaxMarriagesPerDay,
        Self::MarryToYearsMale,
        Self::MarryToYearsFemale,
        Self::InheritanceTaxBp,
        Self::InheritanceRule,
    ];

    /// 线编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 字段名，与 `world-sim` 的 `CivilLaw` 拼写一致。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::AdultFromYears => "adult_from_years",
            Self::SpouseMaxAgeGap => "spouse_max_age_gap",
            Self::MaxMarriagesPerDay => "max_marriages_per_day",
            Self::MarryToYearsMale => "marry_to_years_male",
            Self::MarryToYearsFemale => "marry_to_years_female",
            Self::InheritanceTaxBp => "inheritance_tax_bp",
            Self::InheritanceRule => "inheritance_rule",
        }
    }

    /// 从线编码还原；未知编码返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::AdultFromYears),
            1 => Some(Self::SpouseMaxAgeGap),
            2 => Some(Self::MaxMarriagesPerDay),
            3 => Some(Self::MarryToYearsMale),
            4 => Some(Self::MarryToYearsFemale),
            5 => Some(Self::InheritanceTaxBp),
            6 => Some(Self::InheritanceRule),
            _ => None,
        }
    }

    /// 按名字找字段（CLI 用）；不认识的名字返回 `None`。
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.name() == name)
    }
}

/// 改一条文明法（R47）。
///
/// 载荷只带「哪个字段、改成多少」：具体范围由模拟侧的 `CivilLaw::validate()` 判断，
/// 这里只拒绝未登记的字段编号与长度不符。这样规则表留在世界模拟里，命令层不必复制一份。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilLawPayload {
    schema_version: u8,
    field: CivilLawField,
    value: i64,
}

impl CivilLawPayload {
    /// 以当前 schema 版本构造载荷。
    #[must_use]
    pub const fn new(field: CivilLawField, value: i64) -> Self {
        Self {
            schema_version: COMMAND_SCHEMA_VERSION,
            field,
            value,
        }
    }

    /// 被修改的字段。
    #[must_use]
    pub const fn field(self) -> CivilLawField {
        self.field
    }

    /// 新值。
    #[must_use]
    pub const fn value(self) -> i64 {
        self.value
    }

    /// 该载荷解码自（或创建于）的 schema 版本。
    #[must_use]
    pub const fn schema_version(self) -> u8 {
        self.schema_version
    }

    /// 编码为冻结的 10 字节布局：`[schema][field 1][value 8 大端]`。
    #[must_use]
    pub fn to_bytes(self) -> [u8; SET_CIVIL_LAW_PAYLOAD_LEN] {
        let mut out = [0u8; SET_CIVIL_LAW_PAYLOAD_LEN];
        out[0] = self.schema_version;
        out[1] = self.field.code();
        out[2..10].copy_from_slice(&self.value.to_be_bytes());
        out
    }

    /// 解码冻结的布局。
    ///
    /// # 错误
    ///
    /// 长度错误、schema 未知或字段编号未登记时返回 [`DomainError`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError> {
        if bytes.len() != SET_CIVIL_LAW_PAYLOAD_LEN {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::WrongLength {
                    expected: SET_CIVIL_LAW_PAYLOAD_LEN,
                    found: bytes.len(),
                },
            });
        }
        let schema_version = bytes[0];
        if schema_version != COMMAND_SCHEMA_VERSION {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: schema_version,
                    expected: COMMAND_SCHEMA_VERSION,
                },
            });
        }
        let Some(field) = CivilLawField::from_code(bytes[1]) else {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::ValueOutOfRange {
                    field: "civil_law_field",
                    found: i64::from(bytes[1]),
                },
            });
        };
        let mut value = [0u8; 8];
        value.copy_from_slice(&bytes[2..10]);
        Ok(Self {
            schema_version,
            field,
            value: i64::from_be_bytes(value),
        })
    }
}

/// [`SetCensorshipPayload`] 编码后的总字节长度。
pub const SET_CENSORSHIP_PAYLOAD_LEN: usize = 19;

/// 审查级别上限，单位为基点（100%）。
pub const MAX_CENSORSHIP_BP: u16 = 10_000;

/// 改一个区域的审查级别（R52）。
///
/// 与税率同形：`[schema][region 16][level 2]`，正好 19 字节。范围校验在解码阶段做，
/// 区域是否存在由模拟侧的 applier / 命令裁决判断。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetCensorshipPayload {
    schema_version: u8,
    region: EntityId,
    level_bp: u16,
}

impl SetCensorshipPayload {
    /// 以当前 schema 版本构造载荷。
    #[must_use]
    pub const fn new(region: EntityId, level_bp: u16) -> Self {
        Self {
            schema_version: COMMAND_SCHEMA_VERSION,
            region,
            level_bp,
        }
    }

    /// 被调整的区域。
    #[must_use]
    pub const fn region(self) -> EntityId {
        self.region
    }

    /// 新的审查级别，单位为基点。
    #[must_use]
    pub const fn level_bp(self) -> u16 {
        self.level_bp
    }

    /// 该载荷解码自（或创建于）的 schema 版本。
    #[must_use]
    pub const fn schema_version(self) -> u8 {
        self.schema_version
    }

    /// 编码为冻结的 19 字节布局：`[schema][region 16][level_bp 2]`。
    #[must_use]
    pub fn to_bytes(self) -> [u8; SET_CENSORSHIP_PAYLOAD_LEN] {
        let mut out = [0u8; SET_CENSORSHIP_PAYLOAD_LEN];
        out[0] = self.schema_version;
        out[1..17].copy_from_slice(&self.region.raw().to_be_bytes());
        out[17..19].copy_from_slice(&self.level_bp.to_be_bytes());
        out
    }

    /// 解码冻结的布局。
    ///
    /// # 错误
    ///
    /// 长度错误、schema 未知或标识符非法时返回 [`DomainError`]。级别是否超过
    /// [`MAX_CENSORSHIP_BP`] 由模拟侧判断（与 [`OrderBeingPayload`] 同一分工：
    /// 范围表留在世界里，命令层只认布局）。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError> {
        if bytes.len() != SET_CENSORSHIP_PAYLOAD_LEN {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::WrongLength {
                    expected: SET_CENSORSHIP_PAYLOAD_LEN,
                    found: bytes.len(),
                },
            });
        }
        let schema_version = bytes[0];
        if schema_version != COMMAND_SCHEMA_VERSION {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: schema_version,
                    expected: COMMAND_SCHEMA_VERSION,
                },
            });
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bytes[1..17]);
        let region = EntityId::from_raw(u128::from_be_bytes(raw))?;
        let mut level = [0u8; 2];
        level.copy_from_slice(&bytes[17..19]);
        Ok(Self {
            schema_version,
            region,
            level_bp: u16::from_be_bytes(level),
        })
    }
}

/// [`ImproveParcelPayload`] 编码后的总字节长度。
pub const IMPROVE_PARCEL_PAYLOAD_LEN: usize = 19;

/// 地块改良度上限，单位为基点（100%）。
pub const MAX_IMPROVED_BP: u16 = 10_000;

/// 改一块地的水土保持改良度（R79）。
///
/// 布局与税率/审查级别同形：`[schema][parcel 16][improved_bp 2]`，正好 19 字节。
/// 范围校验在解码阶段做，地块是否存在由模拟侧的命令裁决判断。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImproveParcelPayload {
    schema_version: u8,
    parcel: EntityId,
    improved_bp: u16,
}

impl ImproveParcelPayload {
    /// 以当前 schema 版本构造载荷。
    #[must_use]
    pub const fn new(parcel: EntityId, improved_bp: u16) -> Self {
        Self {
            schema_version: COMMAND_SCHEMA_VERSION,
            parcel,
            improved_bp,
        }
    }

    /// 被改良的地块。
    #[must_use]
    pub const fn parcel(self) -> EntityId {
        self.parcel
    }

    /// 新的改良度，单位为基点。
    #[must_use]
    pub const fn improved_bp(self) -> u16 {
        self.improved_bp
    }

    /// 该载荷解码自（或创建于）的 schema 版本。
    #[must_use]
    pub const fn schema_version(self) -> u8 {
        self.schema_version
    }

    /// 编码为冻结的 19 字节布局：`[schema][parcel 16][improved_bp 2]`。
    #[must_use]
    pub fn to_bytes(self) -> [u8; IMPROVE_PARCEL_PAYLOAD_LEN] {
        let mut out = [0u8; IMPROVE_PARCEL_PAYLOAD_LEN];
        out[0] = self.schema_version;
        out[1..17].copy_from_slice(&self.parcel.raw().to_be_bytes());
        out[17..19].copy_from_slice(&self.improved_bp.to_be_bytes());
        out
    }

    /// 解码冻结的布局，拒绝任何偏差而不做猜测。
    ///
    /// # 错误
    ///
    /// 长度错误、schema 未知、`improved_bp > MAX_IMPROVED_BP` 或 16 字节没有
    /// 编码出合法标识符时返回 [`DomainError`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError> {
        if bytes.len() != IMPROVE_PARCEL_PAYLOAD_LEN {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::WrongLength {
                    expected: IMPROVE_PARCEL_PAYLOAD_LEN,
                    found: bytes.len(),
                },
            });
        }
        let schema_version = bytes[0];
        if schema_version != COMMAND_SCHEMA_VERSION {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: schema_version,
                    expected: COMMAND_SCHEMA_VERSION,
                },
            });
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bytes[1..17]);
        let parcel = EntityId::from_raw(u128::from_be_bytes(raw))?;
        let mut improved = [0u8; 2];
        improved.copy_from_slice(&bytes[17..19]);
        let improved_bp = u16::from_be_bytes(improved);
        if improved_bp > MAX_IMPROVED_BP {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::ValueOutOfRange {
                    field: "improved_bp",
                    found: i64::from(improved_bp),
                },
            });
        }
        Ok(Self {
            schema_version,
            parcel,
            improved_bp,
        })
    }
}

/// [`SetParcelPracticePayload`] 编码后的总字节长度。
pub const SET_PARCEL_PRACTICE_PAYLOAD_LEN: usize = 18;

/// 本版认识的最高地块措施代码：0 = generic，1 = contour（R81）。
pub const MAX_PARCEL_PRACTICE_CODE: u8 = 1;

/// 改一块地的水土保持措施（R81）。
///
/// 布局：`[schema][parcel 16][practice 1]`，正好 18 字节。它只改措施类型，
/// 不改 `improved_bp`；两项是独立事实，要满改良仍要另发 `improve_parcel`。
/// 未知 code **不在解码阶段拒绝**（与 `set_censorship` 同口径）：命令层只认布局，
/// 由模拟侧裁决成 `INVALID_PRACTICE`，这样越界有一个可读的语义拒绝码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetParcelPracticePayload {
    schema_version: u8,
    parcel: EntityId,
    practice: u8,
}

impl SetParcelPracticePayload {
    /// 以当前 schema 版本构造载荷。
    #[must_use]
    pub const fn new(parcel: EntityId, practice: u8) -> Self {
        Self {
            schema_version: COMMAND_SCHEMA_VERSION,
            parcel,
            practice,
        }
    }

    /// 目标地块。
    #[must_use]
    pub const fn parcel(self) -> EntityId {
        self.parcel
    }

    /// 新的措施代码：0 = generic，1 = contour。
    #[must_use]
    pub const fn practice(self) -> u8 {
        self.practice
    }

    /// 该载荷解码自（或创建于）的 schema 版本。
    #[must_use]
    pub const fn schema_version(self) -> u8 {
        self.schema_version
    }

    /// 编码为冻结的 18 字节布局：`[schema][parcel 16][practice 1]`。
    #[must_use]
    pub fn to_bytes(self) -> [u8; SET_PARCEL_PRACTICE_PAYLOAD_LEN] {
        let mut out = [0u8; SET_PARCEL_PRACTICE_PAYLOAD_LEN];
        out[0] = self.schema_version;
        out[1..17].copy_from_slice(&self.parcel.raw().to_be_bytes());
        out[17] = self.practice;
        out
    }

    /// 解码冻结的布局，拒绝任何偏差而不做猜测。
    ///
    /// # 错误
    ///
    /// 长度错误、schema 未知或 16 字节没有编码出合法标识符时返回 [`DomainError`]。
    /// `practice` 的语义范围不在这里判断；`<= MAX_PARCEL_PRACTICE_CODE` 由模拟侧
    /// 的 `evaluate_set_parcel_practice` 裁决成 `INVALID_PRACTICE`。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError> {
        if bytes.len() != SET_PARCEL_PRACTICE_PAYLOAD_LEN {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::WrongLength {
                    expected: SET_PARCEL_PRACTICE_PAYLOAD_LEN,
                    found: bytes.len(),
                },
            });
        }
        let schema_version = bytes[0];
        if schema_version != COMMAND_SCHEMA_VERSION {
            return Err(DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: schema_version,
                    expected: COMMAND_SCHEMA_VERSION,
                },
            });
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bytes[1..17]);
        let parcel = EntityId::from_raw(u128::from_be_bytes(raw))?;
        let practice = bytes[17];
        Ok(Self {
            schema_version,
            parcel,
            practice,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EntityKind;

    fn location() -> EntityId {
        EntityId::from_parts(EntityKind::Location, 3).expect("location id")
    }

    fn being() -> EntityId {
        EntityId::from_parts(EntityKind::Being, 7).expect("being id")
    }

    #[test]
    fn the_three_payloads_round_trip_at_their_frozen_lengths() {
        let tax = SetMarketTaxPayload::new(location(), 800);
        assert_eq!(tax.to_bytes().len(), SET_MARKET_TAX_PAYLOAD_LEN);
        let back = SetMarketTaxPayload::from_bytes(&tax.to_bytes()).expect("decodes");
        assert_eq!(back.location(), location());
        assert_eq!(back.tax_bp(), 800);

        let grant = TreasuryGrantPayload::new(being(), 250);
        assert_eq!(grant.to_bytes().len(), TREASURY_GRANT_PAYLOAD_LEN);
        let back = TreasuryGrantPayload::from_bytes(&grant.to_bytes()).expect("decodes");
        assert_eq!(back.being(), being());
        assert_eq!(back.amount(), 250);

        let order = OrderBeingPayload::new(being(), 1);
        assert_eq!(order.to_bytes().len(), ORDER_BEING_PAYLOAD_LEN);
        let back = OrderBeingPayload::from_bytes(&order.to_bytes()).expect("decodes");
        assert_eq!(back.being(), being());
        assert_eq!(back.intent(), 1);
    }

    #[test]
    fn a_truncated_or_extended_payload_is_refused() {
        let bytes = SetMarketTaxPayload::new(location(), 800).to_bytes();
        for len in [0usize, 18, 20] {
            let mut short = bytes.to_vec();
            short.truncate(len);
            if len == 20 {
                short = bytes.to_vec();
                short.push(0);
            }
            assert!(
                SetMarketTaxPayload::from_bytes(&short).is_err(),
                "len {len}"
            );
        }
    }

    #[test]
    fn an_unknown_schema_is_refused() {
        let mut bytes = SetMarketTaxPayload::new(location(), 800).to_bytes();
        bytes[0] = 2;
        let error = SetMarketTaxPayload::from_bytes(&bytes).expect_err("must reject");
        assert!(matches!(
            error,
            DomainError::InvalidPayload {
                defect: PayloadDefect::UnsupportedSchema {
                    found: 2,
                    expected: 1
                }
            }
        ));
    }

    #[test]
    fn a_tax_rate_above_the_cap_is_refused() {
        let bytes = SetMarketTaxPayload::new(location(), MAX_TAX_BP + 1).to_bytes();
        let error = SetMarketTaxPayload::from_bytes(&bytes).expect_err("must reject");
        assert!(matches!(
            error,
            DomainError::InvalidPayload {
                defect: PayloadDefect::ValueOutOfRange {
                    field: "tax_bp",
                    found: 10_001
                }
            }
        ));
        let at_cap = SetMarketTaxPayload::new(location(), MAX_TAX_BP).to_bytes();
        assert!(SetMarketTaxPayload::from_bytes(&at_cap).is_ok());
    }

    #[test]
    fn a_non_positive_grant_is_refused() {
        for amount in [0i64, -1] {
            let bytes = TreasuryGrantPayload::new(being(), amount).to_bytes();
            let error = TreasuryGrantPayload::from_bytes(&bytes).expect_err("must reject");
            assert!(matches!(
                error,
                DomainError::InvalidPayload {
                    defect: PayloadDefect::ValueOutOfRange {
                        field: "amount",
                        ..
                    }
                }
            ));
        }
    }

    #[test]
    fn every_registered_reason_has_a_kind_tag() {
        assert_eq!(COMMAND_KINDS.len(), 7);
        for kind in COMMAND_KINDS {
            assert!(!kind.is_empty());
            assert!(kind.is_ascii());
        }
    }

    #[test]
    fn the_censorship_payload_round_trips_and_only_checks_the_layout() {
        let region = EntityId::from_parts(EntityKind::Region, 2).expect("region id");
        let payload = SetCensorshipPayload::new(region, 6_000);
        let bytes = payload.to_bytes();
        assert_eq!(bytes.len(), SET_CENSORSHIP_PAYLOAD_LEN);
        let back = SetCensorshipPayload::from_bytes(&bytes).expect("decodes");
        assert_eq!(back.region(), region);
        assert_eq!(back.level_bp(), 6_000);
        // 越界由模拟侧拒绝，命令层只认布局：10,001 仍然解得出一个 u16。
        let over = SetCensorshipPayload::new(region, MAX_CENSORSHIP_BP + 1).to_bytes();
        assert_eq!(
            SetCensorshipPayload::from_bytes(&over)
                .expect("layout is fine")
                .level_bp(),
            MAX_CENSORSHIP_BP + 1
        );
        assert!(SetCensorshipPayload::from_bytes(&bytes[..18]).is_err());
        let mut unknown = bytes;
        unknown[0] = 2;
        assert!(SetCensorshipPayload::from_bytes(&unknown).is_err());
    }

    #[test]
    fn the_set_parcel_practice_payload_round_trips_and_leaves_range_to_the_sim() {
        let parcel = EntityId::from_parts(EntityKind::Parcel, 5).expect("parcel id");
        let payload = SetParcelPracticePayload::new(parcel, 1);
        let bytes = payload.to_bytes();
        assert_eq!(bytes.len(), SET_PARCEL_PRACTICE_PAYLOAD_LEN);
        let back = SetParcelPracticePayload::from_bytes(&bytes).expect("decodes");
        assert_eq!(back.parcel(), parcel);
        assert_eq!(back.practice(), 1);
        assert!(SetParcelPracticePayload::from_bytes(&bytes[..17]).is_err());
        let mut unknown_schema = bytes;
        unknown_schema[0] = 2;
        assert!(SetParcelPracticePayload::from_bytes(&unknown_schema).is_err());
        // 与 `set_censorship` 同一口径：命令层只认布局，未知措施代码由模拟侧
        // 拒绝成 `INVALID_PRACTICE`，这样越界有一个可读的语义拒绝码。
        let mut unknown_practice = bytes;
        unknown_practice[17] = MAX_PARCEL_PRACTICE_CODE + 1;
        assert_eq!(
            SetParcelPracticePayload::from_bytes(&unknown_practice)
                .expect("layout is fine")
                .practice(),
            MAX_PARCEL_PRACTICE_CODE + 1
        );
    }

    #[test]
    fn the_improve_parcel_payload_round_trips_and_rejects_above_the_cap() {
        let parcel = EntityId::from_parts(EntityKind::Parcel, 4).expect("parcel id");
        let payload = ImproveParcelPayload::new(parcel, 7_500);
        let bytes = payload.to_bytes();
        assert_eq!(bytes.len(), IMPROVE_PARCEL_PAYLOAD_LEN);
        let back = ImproveParcelPayload::from_bytes(&bytes).expect("decodes");
        assert_eq!(back.parcel(), parcel);
        assert_eq!(back.improved_bp(), 7_500);
        assert!(ImproveParcelPayload::from_bytes(&bytes[..18]).is_err());
        let mut unknown = bytes;
        unknown[0] = 2;
        assert!(ImproveParcelPayload::from_bytes(&unknown).is_err());
        let over = ImproveParcelPayload::new(parcel, MAX_IMPROVED_BP + 1).to_bytes();
        assert!(matches!(
            ImproveParcelPayload::from_bytes(&over),
            Err(DomainError::InvalidPayload {
                defect: PayloadDefect::ValueOutOfRange {
                    field: "improved_bp",
                    found: 10_001
                }
            })
        ));
        let at_cap = ImproveParcelPayload::new(parcel, MAX_IMPROVED_BP).to_bytes();
        assert!(ImproveParcelPayload::from_bytes(&at_cap).is_ok());
    }

    #[test]
    fn the_civil_law_payload_round_trips_and_names_its_fields() {
        for field in CivilLawField::ALL {
            let payload = CivilLawPayload::new(field, 42);
            let bytes = payload.to_bytes();
            assert_eq!(bytes.len(), SET_CIVIL_LAW_PAYLOAD_LEN);
            let back = CivilLawPayload::from_bytes(&bytes).expect("decodes");
            assert_eq!(back.field(), field);
            assert_eq!(back.value(), 42);
            assert_eq!(CivilLawField::from_name(field.name()), Some(field));
        }
        assert_eq!(CivilLawField::from_code(7), None);
        assert_eq!(CivilLawField::from_name("no_such_field"), None);
    }

    #[test]
    fn an_unknown_civil_law_field_is_refused() {
        let mut bytes = CivilLawPayload::new(CivilLawField::InheritanceTaxBp, 500).to_bytes();
        bytes[1] = 9;
        let error = CivilLawPayload::from_bytes(&bytes).expect_err("must reject");
        assert!(matches!(
            error,
            DomainError::InvalidPayload {
                defect: PayloadDefect::ValueOutOfRange {
                    field: "civil_law_field",
                    found: 9
                }
            }
        ));
    }

    #[test]
    fn a_truncated_civil_law_payload_is_refused() {
        let bytes = CivilLawPayload::new(CivilLawField::AdultFromYears, 18).to_bytes();
        for len in [0usize, 9] {
            assert!(
                CivilLawPayload::from_bytes(&bytes[..len]).is_err(),
                "len {len}"
            );
        }
        let mut longer = bytes.to_vec();
        longer.push(0);
        assert!(CivilLawPayload::from_bytes(&longer).is_err());
    }
}
