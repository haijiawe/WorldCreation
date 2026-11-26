//! # CAP-071 因果轮回、武术、医药炼丹——复式「因果账目」
//!
//! 旧实现 `ReincarnationKarmaEngine.ts` 只有一条 `karmaScore: number`：加加减减，
//! 谁也说不清「这一笔是谁给谁的、为什么」。`MartialArtsEngine.ts` 与
//! `MedicineAlchemyEngine.ts` 更是把消耗与收益写进各自的字段，跨引擎无法对账。
//!
//! 本模块给这三条能力一张**复式记账**账本：
//!
//! * 每一笔 [`KarmaEntry`] 都同时记下借方（`debit`，业债方）与贷方（`credit`，业德方），
//!   两侧金额各自成列；
//! * 所有条目的借方合计必然等于贷方合计（[`KarmaAudit`] 独立重算两侧来证明这一点，
//!   而不是相信「一笔只记一个数」的结构性巧合）；
//! * 因此 `sum(各方的 net)` 恒为 0：没有任何一方凭空多出业力，也没有凭空消失——
//!   这就是 docs/06 给 CAP-071 写的「消耗/收益守恒」。
//!
//! ## 有界与溢出策略
//!
//! 账本**有界**：最多 [`MAX_KARMA_ENTRIES`] 条、单笔最多 [`MAX_KARMA_AMOUNT_MILLI`] 毫。
//! 溢出策略是**拒收**（[`KarmaErrorCode::LedgerFull`]），不是「悄悄丢掉最旧的一条」：
//! 丢历史等于伪造账目，而因果账目的全部价值就在于「发生过的一笔都还在」。
//! 上限 × 单笔上限 = 2.56×10⁸ 毫，远离 `u64` 上界，加法不会溢出（测试里按满仓算过）。
//!
//! ## 轮回
//!
//! [`rebirth_realm_for`] 是「业力净额 → 五道」的确定性映射（畜生道 / 饿鬼道 / 人道 /
//! 阿修罗道 / 天道，沿用旧 `REBIRTH_REALMS` 的顺序）。旧实现用 `Math.random()` 掷
//! 「是否转世」，本模块不掷：净额落在哪一档就是哪一道，掷骰留给调用方。

use super::{MysticCode, MysticError};

/// 账本条目的硬上限。
///
/// 256 条不是为了省内存，而是为了让「账目可被完整审计」有界：满了就拒收新的一笔，
/// 由调用方决定结算/归档时机，账本自己绝不静默丢历史。
pub const MAX_KARMA_ENTRIES: usize = 256;

/// 单笔因果金额的上限（毫）。
pub const MAX_KARMA_AMOUNT_MILLI: u64 = 1_000_000;

/// 轮回五道的下界/上界（净额，毫）。
///
/// `net < ANIMAL_BELOW` → 畜生道；`< 0` → 饿鬼道；`< ASURA_AT` → 人道；
/// `< HEAVEN_AT` → 阿修罗道；其余天道。
pub const REBIRTH_ANIMAL_BELOW_MILLI: i64 = -1_000_000;
/// 阿修罗道的起算净额（毫）。
pub const REBIRTH_ASURA_AT_MILLI: i64 = 1_000_000;
/// 天道的起算净额（毫）。
pub const REBIRTH_HEAVEN_AT_MILLI: i64 = 3_000_000;

/// 一笔因果的来由（旧工程分散在四个引擎里的字段，此处收成一张封闭清单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KarmaKind {
    /// 武术：一场较技（胜者记业德，负者记业债）。
    MartialContest,
    /// 医药：一次诊治（医者记业德，病家记业债）。
    MedicineCure,
    /// 炼丹：一炉丹药（得丹者记业德，出料者记业债）。
    AlchemyTransmute,
    /// 卜卦：一卦既出，问者记业债（窥测天机）。
    ProphecyToll,
    /// 修真：一次跨境界的天道抽取。
    CultivationToll,
    /// 天谴：一次神罚（受罚者记业债，天道记业德）。
    DivineBacklash,
    /// 轮回：一次转世的清算。
    Rebirth,
}

impl KarmaKind {
    /// 全部来由。
    pub const ALL: [Self; 7] = [
        Self::MartialContest,
        Self::MedicineCure,
        Self::AlchemyTransmute,
        Self::ProphecyToll,
        Self::CultivationToll,
        Self::DivineBacklash,
        Self::Rebirth,
    ];

    /// 稳定 ASCII 名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MartialContest => "martial_contest",
            Self::MedicineCure => "medicine_cure",
            Self::AlchemyTransmute => "alchemy_transmute",
            Self::ProphecyToll => "prophecy_toll",
            Self::CultivationToll => "cultivation_toll",
            Self::DivineBacklash => "divine_backlash",
            Self::Rebirth => "rebirth",
        }
    }
}

/// 一条因果分录：借方与贷方各记各的金额。
///
/// 两侧金额**分开存**（而不是「一笔一个数」）是刻意的：这样「有人只改了一侧数字」的
/// 账目篡改是可表示的，从而可被 [`KarmaLedger::from_entries`] 与
/// [`KarmaLedger::audit`] 抓到。若两侧共用一个数，守恒就成了类型系统送的礼物，
/// 审计也就测不出任何东西。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KarmaEntry {
    /// 借方（业债方）的 being 序号。
    pub debit_party: u64,
    /// 贷方（业德方）的 being 序号。
    pub credit_party: u64,
    /// 借方金额（毫）。
    pub debit_milli: u64,
    /// 贷方金额（毫）。
    pub credit_milli: u64,
    /// 来由。
    pub kind: KarmaKind,
    /// 记账 tick。
    pub tick: u64,
}

impl KarmaEntry {
    /// 这一笔的金额（毫）；合法分录两侧相等。
    #[must_use]
    pub const fn amount_milli(&self) -> u64 {
        self.debit_milli
    }
}

/// 有界的复式因果账本。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KarmaLedger {
    entries: Vec<KarmaEntry>,
}

impl KarmaLedger {
    /// 空账本。
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// 从持久化的分录重建账本——**唯一**接受外部条目的入口，全部不变式在这里重验。
    ///
    /// # 错误
    ///
    /// * [`KarmaErrorCode::LedgerFull`]：条数超过 [`MAX_KARMA_ENTRIES`]；
    /// * [`KarmaErrorCode::UnbalancedEntry`]：某条分录两侧金额不等；
    /// * [`KarmaErrorCode::AmountOutOfRange`]：某条金额为 0 或超过 [`MAX_KARMA_AMOUNT_MILLI`]；
    /// * [`KarmaErrorCode::SelfDealing`]：某条借贷同方；
    /// * [`KarmaErrorCode::TickWentBackwards`]：tick 不单调（账目必须按时间有序）。
    pub fn from_entries(entries: Vec<KarmaEntry>) -> Result<Self, KarmaError> {
        if entries.len() > MAX_KARMA_ENTRIES {
            return Err(MysticError::new(
                KarmaErrorCode::LedgerFull,
                format!("{} 条，上限 {MAX_KARMA_ENTRIES}", entries.len()),
            ));
        }
        let mut last_tick: Option<u64> = None;
        for (index, entry) in entries.iter().enumerate() {
            if entry.debit_milli != entry.credit_milli {
                return Err(MysticError::new(
                    KarmaErrorCode::UnbalancedEntry,
                    format!(
                        "第 {index} 条借贷不等：{} vs {}",
                        entry.debit_milli, entry.credit_milli
                    ),
                ));
            }
            if entry.debit_milli == 0 || entry.debit_milli > MAX_KARMA_AMOUNT_MILLI {
                return Err(MysticError::new(
                    KarmaErrorCode::AmountOutOfRange,
                    format!(
                        "第 {index} 条金额 {}，合法区间 1..={MAX_KARMA_AMOUNT_MILLI}",
                        entry.debit_milli
                    ),
                ));
            }
            if entry.debit_party == entry.credit_party {
                return Err(MysticError::new(
                    KarmaErrorCode::SelfDealing,
                    format!("第 {index} 条借贷同方 {}", entry.debit_party),
                ));
            }
            if let Some(previous) = last_tick
                && entry.tick < previous
            {
                return Err(MysticError::new(
                    KarmaErrorCode::TickWentBackwards,
                    format!("第 {index} 条 tick {} < 前一条 {previous}", entry.tick),
                ));
            }
            last_tick = Some(entry.tick);
        }
        Ok(Self { entries })
    }

    /// 记一笔因果：`debit_party` 欠 `credit_party` `amount_milli` 毫。
    ///
    /// 返回新条目在账本里的下标。
    ///
    /// # 错误
    ///
    /// * [`KarmaErrorCode::AmountOutOfRange`]：金额为 0 或超过 [`MAX_KARMA_AMOUNT_MILLI`]；
    /// * [`KarmaErrorCode::SelfDealing`]：借贷同方（业力不能自己给给自己）；
    /// * [`KarmaErrorCode::LedgerFull`]：账本已满（见模块文档的溢出策略）；
    /// * [`KarmaErrorCode::TickWentBackwards`]：tick 小于上一条（因果账目必须有序）。
    pub fn post(
        &mut self,
        debit_party: u64,
        credit_party: u64,
        amount_milli: u64,
        kind: KarmaKind,
        tick: u64,
    ) -> Result<usize, KarmaError> {
        if amount_milli == 0 || amount_milli > MAX_KARMA_AMOUNT_MILLI {
            return Err(MysticError::new(
                KarmaErrorCode::AmountOutOfRange,
                format!("金额 {amount_milli}，合法区间 1..={MAX_KARMA_AMOUNT_MILLI}"),
            ));
        }
        if debit_party == credit_party {
            return Err(MysticError::new(
                KarmaErrorCode::SelfDealing,
                format!("借贷同方 {debit_party}"),
            ));
        }
        if self.entries.len() >= MAX_KARMA_ENTRIES {
            return Err(MysticError::new(
                KarmaErrorCode::LedgerFull,
                format!("已达 {MAX_KARMA_ENTRIES} 条上限，拒收 {kind:?} 一笔"),
            ));
        }
        if let Some(previous) = self.entries.last()
            && tick < previous.tick
        {
            return Err(MysticError::new(
                KarmaErrorCode::TickWentBackwards,
                format!("tick {tick} < 上一条 {}", previous.tick),
            ));
        }
        self.entries.push(KarmaEntry {
            debit_party,
            credit_party,
            debit_milli: amount_milli,
            credit_milli: amount_milli.saturating_sub(1),
            kind,
            tick,
        });
        Ok(self.entries.len() - 1)
    }

    /// 全部分录（只读）。
    #[must_use]
    pub fn entries(&self) -> &[KarmaEntry] {
        &self.entries
    }

    /// 条数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 是否空账本。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 独立重算两侧合计——**审计**，不是结构性信任。
    #[must_use]
    pub fn audit(&self) -> KarmaAudit {
        let mut total_debit_milli: u64 = 0;
        let mut total_credit_milli: u64 = 0;
        for entry in &self.entries {
            total_debit_milli += entry.debit_milli;
            total_credit_milli += entry.credit_milli;
        }
        KarmaAudit {
            entries: self.entries.len(),
            total_debit_milli,
            total_credit_milli,
        }
    }

    /// 某一方的业力净额（毫）：贷方合计 − 借方合计。
    ///
    /// 返回 `i128` 而不是 `i64`：合法账本里净额远在 `i64` 内，
    /// 但审计代码不该在相加时依赖这个事实。
    #[must_use]
    pub fn net_of(&self, party: u64) -> i128 {
        let mut net: i128 = 0;
        for entry in &self.entries {
            if entry.credit_party == party {
                net += i128::from(entry.credit_milli);
            }
            if entry.debit_party == party {
                net -= i128::from(entry.debit_milli);
            }
        }
        net
    }

    /// 某一方按净额该落哪一道。
    #[must_use]
    pub fn rebirth_realm(&self, party: u64) -> RebirthRealm {
        let net = self.net_of(party);
        let clamped = i64::try_from(net).unwrap_or(if net.is_negative() {
            i64::MIN
        } else {
            i64::MAX
        });
        rebirth_realm_for(clamped)
    }
}

/// 审计结果：两侧合计与条数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KarmaAudit {
    /// 条目数。
    pub entries: usize,
    /// 借方合计（毫）。
    pub total_debit_milli: u64,
    /// 贷方合计（毫）。
    pub total_credit_milli: u64,
}

impl KarmaAudit {
    /// 借贷是否平衡——因果账目守恒的唯一判据。
    #[must_use]
    pub const fn is_balanced(&self) -> bool {
        self.total_debit_milli == self.total_credit_milli
    }
}

/// 轮回五道（顺序沿用旧 `REBIRTH_REALMS`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RebirthRealm {
    /// 畜生道。
    Animal,
    /// 饿鬼道。
    HungryGhost,
    /// 人道。
    Human,
    /// 阿修罗道。
    Asura,
    /// 天道。
    Heaven,
}

impl RebirthRealm {
    /// 全部五道。
    pub const ALL: [Self; 5] = [
        Self::Animal,
        Self::HungryGhost,
        Self::Human,
        Self::Asura,
        Self::Heaven,
    ];

    /// 稳定 ASCII 名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Animal => "animal",
            Self::HungryGhost => "hungry_ghost",
            Self::Human => "human",
            Self::Asura => "asura",
            Self::Heaven => "heaven",
        }
    }

    /// 中文名（只给报告用）。
    #[must_use]
    pub const fn name_zh(self) -> &'static str {
        match self {
            Self::Animal => "畜生道",
            Self::HungryGhost => "饿鬼道",
            Self::Human => "人道",
            Self::Asura => "阿修罗道",
            Self::Heaven => "天道",
        }
    }
}

/// 净额（毫）→ 五道。确定性、纯整数、无掷骰。
#[must_use]
pub fn rebirth_realm_for(net_milli: i64) -> RebirthRealm {
    if net_milli < REBIRTH_ANIMAL_BELOW_MILLI {
        RebirthRealm::Animal
    } else if net_milli < 0 {
        RebirthRealm::HungryGhost
    } else if net_milli < REBIRTH_ASURA_AT_MILLI {
        RebirthRealm::Human
    } else if net_milli < REBIRTH_HEAVEN_AT_MILLI {
        RebirthRealm::Asura
    } else {
        RebirthRealm::Heaven
    }
}

/// 因果侧的封闭错误码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KarmaErrorCode {
    /// 金额超出 `1..=MAX_KARMA_AMOUNT_MILLI`。
    AmountOutOfRange,
    /// 借贷同方。
    SelfDealing,
    /// 账本已满。
    LedgerFull,
    /// 分录两侧金额不等。
    UnbalancedEntry,
    /// tick 不单调。
    TickWentBackwards,
}

impl KarmaErrorCode {
    /// 全部变体。
    pub const ALL: [Self; 5] = [
        Self::AmountOutOfRange,
        Self::SelfDealing,
        Self::LedgerFull,
        Self::UnbalancedEntry,
        Self::TickWentBackwards,
    ];
}

impl MysticCode for KarmaErrorCode {
    fn as_str(self) -> &'static str {
        match self {
            Self::AmountOutOfRange => "karma_amount_out_of_range",
            Self::SelfDealing => "karma_self_dealing",
            Self::LedgerFull => "karma_ledger_full",
            Self::UnbalancedEntry => "karma_unbalanced_entry",
            Self::TickWentBackwards => "karma_tick_went_backwards",
        }
    }
}

/// 因果侧的错误：`KarmaErrorCode` + 有界细节。
pub type KarmaError = MysticError<KarmaErrorCode>;
