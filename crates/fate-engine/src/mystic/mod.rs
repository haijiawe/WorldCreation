//! # 玄幻层（CAP-070 / CAP-071 / CAP-072）——纯逻辑侧
//!
//! 本模块把 `docs/06-feature-matrix.md` 的三条玄幻层能力从旧 TypeScript 工程
//! （`apps/desktop/src/features/god-view/engines/mystic/`）抽成**纯函数规则**，
//! 供 `world-sim` 在状态边界上调用。归属：
//!
//! * [`cultivation`] —— CAP-070「修真、境界、功法、宗门、天劫」
//!   （`CultivationSystemEngine.ts`、`powerSystem*`）；
//! * [`karma`] —— CAP-071「因果轮回」+ 武术/医药炼丹的消耗-收益记账
//!   （`ReincarnationKarmaEngine.ts`、`MartialArtsEngine.ts`、`MedicineAlchemyEngine.ts`）；
//! * [`divination`] —— CAP-071「预言占卜」（`ProphecyDivinationEngine.ts`）；
//! * [`backlash`] —— CAP-072「天谴」（`DivineBacklashEngine.ts`）；
//! * [`history`] —— CAP-072「历史神化」+ CAP-071「预言不篡改历史」
//!   （`HistoricalDistortionEngine.ts`）。
//!
//! ## 边界（契约 §3 的非目标，逐条显式声明）
//!
//! 本模块**只**做「给定输入 → 给定输出」的判定与推导：
//!
//! * 不读文件、不读时钟、不读环境变量、不取系统随机数（crate 级 `io_free`）；
//! * 不写 `world-sim` 的任何状态布局，不定义 `SchemaVersion`；
//! * 不提供 UI 文案、不提供持久化格式（只有 [`divination::DivinationReading::to_canonical_bytes`]
//!   这种**给测试与回放用**的规范字节，不落盘）。
//!
//! 世界状态怎么接、什么时候调用、结果写进哪个 `WorldState` 字段，都是 `world-sim` 的活；
//! 本切片**没有**做那部分（见 `jobs/JOB-0035-mystic-layer/verification.md` §7）。
//!
//! ## 确定性
//!
//! 全部算术为整数：概率用 **bp**（万分之一，`0..=10_000`），比例用 **毫**
//! （千分之一，`1000` = 满值）。本模块**没有** `f64`/`f32`，与
//! [`crate::astro`] 的「纯整数 µ°」约定一致；占用比一律 `i64`/`i128`/`u64` 定点。
//!
//! 一切「随机」都是 `(seed, 时刻, 问题)` 的整数混合（[`fold`]），同输入逐字节相同。
//! 没有全局 RNG、没有跨调用状态、没有 `HashMap` 迭代序参与结果。
//!
//! ## 封闭错误码
//!
//! 每个子模块有一个 `*ErrorCode` 枚举，`ALL` 列出全部变体，`as_str()` 给出稳定拼写；
//! [`MysticError`] 是它们共用的「码 + 有界细节」载体。新增一条错误必须同时进 `ALL`，
//! 且 `crates/fate-engine/tests/mystic_*.rs` 里有一条测试证明它可达——「不可达的错误码」
//! 与「没有错误码的自由文本失败」都被这条纪律挡在门外。

pub mod backlash;
pub mod cultivation;
pub mod divination;
pub mod history;
pub mod karma;

use core::fmt;

pub use backlash::{
    BacklashError, BacklashErrorCode, BacklashEvent, BacklashOutcome, BacklashRule, BacklashState,
    DEFAULT_COOLDOWN_TICKS, MAX_TRIGGER_BP, severity_at,
};
pub use cultivation::{
    BREAKTHROUGH_COSTS, BreakthroughCost, BreakthroughQuote, BreakthroughRecord, CultivationError,
    CultivationErrorCode, CultivationState, Fall, FallCause, FallRecord,
    MAX_BREAKTHROUGH_COST_MILLI, MAX_REALM_LAYER, MIN_VITAL_AFTER_BREAKTHROUGH_MILLI, REALM_COUNT,
    REALM_THRESHOLDS, Realm, Tribulation, VITAL_FULL_MILLI, Vitals, next_realm, next_realm_cost,
    realm_index, realm_of,
};
pub use divination::{
    DivinationError, DivinationErrorCode, DivinationQuestion, DivinationReading, ElementRelation,
    Omen, QuestionKind, divine, element_relation,
};
pub use history::{
    Chronicle, FactEcho, HistoricalFact, HistoryError, HistoryErrorCode, Impact, MAX_FACTS,
    MAX_MYTHS, MAX_PROPHECIES, MAX_TEXT_BYTES, MythRecord, MythicEvent, ProphecyRecord,
};
pub use karma::{
    KarmaAudit, KarmaEntry, KarmaError, KarmaErrorCode, KarmaKind, KarmaLedger,
    MAX_KARMA_AMOUNT_MILLI, MAX_KARMA_ENTRIES, RebirthRealm, rebirth_realm_for,
};

/// 封闭错误码的统一约束。
///
/// 实现者必须是「可列举、可比较、拼写稳定」的 `Copy` 枚举：`ALL` 给出全集的**唯一**
/// 权威清单，[`Self::as_str`] 给出报告与断言共用的稳定字符串（禁止自由文本）。
///
/// 这一层刻意不要求 `Display`：错误码是数据，[`MysticError`] 负责排版。
pub trait MysticCode: Copy + fmt::Debug + PartialEq + Eq {
    /// 该码的稳定拼写（`snake_case`，带模块前缀，例如 `cultivation_realm_peak`）。
    ///
    /// 拼写一旦发布就不再改：报告、审计过滤条件与测试断言都按它对齐。
    fn as_str(self) -> &'static str;
}

/// 一条玄幻层失败：一个封闭错误码 + 一段有界细节。
///
/// 细节只放**数字与字段名**，不放被拒绝的载荷文本——错误信息不该成为第二份世界状态。
/// 长度上限 [`Self::MAX_DETAIL_BYTES`]，超长按字符边界截断并加省略号。
#[must_use = "错误必须被处理或显式忽略"]
pub struct MysticError<C: MysticCode> {
    code: C,
    detail: String,
}

impl<C: MysticCode> MysticError<C> {
    /// 细节保留的最大字节数。
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// 组一条错误，细节超长时按字符边界截断。
    pub fn new(code: C, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        let detail = if detail.len() <= Self::MAX_DETAIL_BYTES {
            detail
        } else {
            let mut end = Self::MAX_DETAIL_BYTES.saturating_sub('…'.len_utf8());
            while !detail.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            let mut shortened = detail;
            shortened.truncate(end);
            shortened.push('…');
            shortened
        };
        Self { code, detail }
    }

    /// 错误码。
    #[must_use]
    pub const fn code(&self) -> C {
        self.code
    }

    /// 有界细节。
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl<C: MysticCode> Clone for MysticError<C> {
    fn clone(&self) -> Self {
        Self {
            code: self.code,
            detail: self.detail.clone(),
        }
    }
}

impl<C: MysticCode> PartialEq for MysticError<C> {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code && self.detail == other.detail
    }
}

impl<C: MysticCode> Eq for MysticError<C> {}

impl<C: MysticCode> fmt::Debug for MysticError<C> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl<C: MysticCode> fmt::Display for MysticError<C> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl<C: MysticCode> std::error::Error for MysticError<C> {}

/// 把若干整数折成一个 64 位种子（splitmix64 终混，Steele 等 2014）。
///
/// 只做整数运算：没有浮点、没有全局状态、没有系统随机数。同一组输入恒得同一结果，
/// 因此「占卜可复现」「天谴 roll 可回放」都建立在它之上。
#[must_use]
pub(crate) fn fold(parts: &[u64]) -> u64 {
    let mut acc: u64 = 0x243F_6A88_85A3_08D3;
    for &part in parts {
        acc = mix_u64(acc ^ part);
    }
    mix_u64(acc)
}

/// splitmix64 的终混函数：双射，雪崩性好，纯整数。
#[must_use]
pub(crate) const fn mix_u64(state: u64) -> u64 {
    let mut z = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
