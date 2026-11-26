//! # CAP-071 预言占卜——`(seed, 时刻, 问题)` 的确定性推导
//!
//! 旧 `ProphecyDivinationEngine.ts` 用模块级 `nextRandom()`（`Math.random()`）决定
//! 「这一 tick 有没有人占卜」「占断是哪一条」「预言会不会应验」。那意味着：
//! **同一份存档重放不出同一批预言**，而预言恰恰是「必须能对账」的东西——
//! docs/06 给 CAP-071 的验收写的就是「预言不篡改历史」。
//!
//! 本模块把占卜收成一个纯函数：
//!
//! ```text
//! divine(seed, moment, question) -> DivinationReading
//! ```
//!
//! 同一组输入任意次调用，[`DivinationReading::to_canonical_bytes`] 逐字节相同。
//!
//! ## 三段推导
//!
//! 1. **派生种子**：`derived_seed = fold(&[seed, 年, 月, 日, 时, 问事类, 问者, 对象, tick])`。
//!    整数混合（splitmix64 终混），没有浮点、没有全局状态。
//! 2. **起卦**：`cast_hexagram(derived_seed, CastingMethod::Yarrow)`——复用
//!    [`crate::yijing`] 已冻结的揲蓍实现（卦序、上下卦、五行、动爻、之卦全部同源）。
//!    选揲蓍而不是梅花，是因为揲蓍的动爻数可取 `0..=6`，让「卦象清晰度」真的有信息量；
//!    时刻已经进了派生种子，所以「同一时刻同一问题」仍然同卦。
//! 3. **占断**：卦的五行（[`HexagramReading::primary_element`]）与问事类的五行做
//!    生克比较，得到 [`ElementRelation`] → [`Omen`]。这是纯整数查表
//!    （生：`(a+1)%5`；克：`(a+2)%5`），不是「按卦序取模」的伪随机。
//!
//! ## 与旧实现的差异（verification.md §6 记录）
//!
//! * 旧实现的 8 条固定文案（`PROPHECY_CONTENTS`）不进本 crate：文案是 UI 资产，
//!   引擎只给 `(问事类, 卦, 生克, 吉凶, bp)`，文案由表现层按这些键去选。
//! * 旧 `MAX_PROPHECIES = 30` 的上限也不在这里：预言条目的上限属于历史侧
//!   （[`crate::mystic::history::MAX_PROPHECIES`]）。

use super::{MysticCode, MysticError, fold};
use crate::constants::{ELEMENT_COUNT, ELEMENT_WOOD};
use crate::yijing::{CastMoment, CastingMethod, HexagramReading, cast_hexagram};

/// 占断概率的满分（bp，万分之一）。
pub const BP_FULL: u32 = 10_000;

/// 「卦象清晰度」在六爻全静（动爻 0）时的取值（bp）。
pub const CONFIDENCE_QUIET_BP: u32 = 9_000;

/// 每多一个动爻，清晰度下降的幅度（bp）。
pub const CONFIDENCE_PER_CHANGING_BP: u32 = 1_000;

/// 问事类（旧 `PROPHECY_CONTENTS` 的 8 条文案归并成 6 类）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuestionKind {
    /// 问吉凶（泛指）。
    Providence,
    /// 问失物。
    LostThing,
    /// 问行旅。
    Journey,
    /// 问疾病。
    Illness,
    /// 问收成。
    Harvest,
    /// 问婚姻。
    Marriage,
}

impl QuestionKind {
    /// 全部问事类。
    pub const ALL: [Self; 6] = [
        Self::Providence,
        Self::LostThing,
        Self::Journey,
        Self::Illness,
        Self::Harvest,
        Self::Marriage,
    ];

    /// 稳定 ASCII 名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Providence => "providence",
            Self::LostThing => "lost_thing",
            Self::Journey => "journey",
            Self::Illness => "illness",
            Self::Harvest => "harvest",
            Self::Marriage => "marriage",
        }
    }

    /// 问事类的五行（`0` 木、`1` 火、`2` 土、`3` 金、`4` 水，与 [`crate::constants`] 同序）。
    ///
    /// 配属是本切片的映射（旧工程没有这一层）：卜以决疑属水、失物主藏属土、
    /// 行旅主动属木、疾病主热属火、收成主秋属金、婚姻主家宅属土。
    /// 它只是一个查表，改动它会让所有占断结果变化，因此随结果一起冻结在
    /// [`DivinationReading::to_canonical_bytes`] 里（问事类的字节值参与编码）。
    #[must_use]
    pub const fn element(self) -> u8 {
        match self {
            Self::Providence => 4,         // 水
            Self::LostThing => 2,          // 土
            Self::Journey => ELEMENT_WOOD, // 木
            Self::Illness => 1,            // 火
            Self::Harvest => 3,            // 金
            Self::Marriage => 2,           // 土
        }
    }
}

/// 五行生克关系（从「卦之五行」看「所问之事」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ElementRelation {
    /// 比和：同气。
    Same,
    /// 卦生事：卦气外泄而事得养。
    Produces,
    /// 事生卦：事泄其气以养卦。
    ProducedBy,
    /// 卦克事：卦气压制所问。
    Controls,
    /// 事克卦：所问反制卦气。
    ControlledBy,
}

impl ElementRelation {
    /// 全部关系。
    pub const ALL: [Self; 5] = [
        Self::Same,
        Self::Produces,
        Self::ProducedBy,
        Self::Controls,
        Self::ControlledBy,
    ];

    /// 稳定 ASCII 名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::Produces => "produces",
            Self::ProducedBy => "produced_by",
            Self::Controls => "controls",
            Self::ControlledBy => "controlled_by",
        }
    }

    /// 该关系下的占断方向。
    #[must_use]
    pub const fn omen(self) -> Omen {
        match self {
            Self::Produces => Omen::Auspicious,
            Self::Same | Self::ProducedBy => Omen::Neutral,
            Self::Controls | Self::ControlledBy => Omen::Inauspicious,
        }
    }

    /// 该关系下的「所断那一侧」概率（bp）。
    ///
    /// 比和 5 000（无偏向）；卦生事 7 000（顺）；事生卦 5 500（略顺）；
    /// 卦克事 3 000（逆）；事克卦 2 500（更逆）。
    #[must_use]
    pub const fn outcome_bp(self) -> u32 {
        match self {
            Self::Same => 5_000,
            Self::Produces => 7_000,
            Self::ProducedBy => 5_500,
            Self::Controls => 3_000,
            Self::ControlledBy => 2_500,
        }
    }
}

/// 占断（吉凶）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Omen {
    /// 吉。
    Auspicious,
    /// 平。
    Neutral,
    /// 凶。
    Inauspicious,
}

impl Omen {
    /// 全部吉凶。
    pub const ALL: [Self; 3] = [Self::Auspicious, Self::Neutral, Self::Inauspicious];

    /// 稳定 ASCII 名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auspicious => "auspicious",
            Self::Neutral => "neutral",
            Self::Inauspicious => "inauspicious",
        }
    }

    /// 中文名（只给报告用）。
    #[must_use]
    pub const fn name_zh(self) -> &'static str {
        match self {
            Self::Auspicious => "吉",
            Self::Neutral => "平",
            Self::Inauspicious => "凶",
        }
    }
}

/// 一次问卜：问什么、谁问、问谁、何时记账。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DivinationQuestion {
    /// 问事类。
    pub kind: QuestionKind,
    /// 问者的 being 序号（`0` 保留给「无人问」，见 [`DivinationErrorCode::InvalidQuestion`]）。
    pub asker: u64,
    /// 所问对象的 being 序号。
    pub subject: u64,
    /// 记账 tick。
    pub tick: u64,
}

impl DivinationQuestion {
    /// 组一份问卜。
    #[must_use]
    pub const fn new(kind: QuestionKind, asker: u64, subject: u64, tick: u64) -> Self {
        Self {
            kind,
            asker,
            subject,
            tick,
        }
    }
}

/// 一次占卜的完整结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DivinationReading {
    /// 调用方给的种子（原样回传，便于回放）。
    pub seed: u64,
    /// 由 `(seed, moment, question)` 折出的派生种子——实际起卦用的就是它。
    pub derived_seed: u64,
    /// 起卦时刻。
    pub moment: CastMoment,
    /// 问卜。
    pub question: DivinationQuestion,
    /// 卦（揲蓍法，六爻 + 卦序 + 五行 + 动爻 + 之卦）。
    pub hexagram: HexagramReading,
    /// 卦之五行与问事之五行的关系。
    pub relation: ElementRelation,
    /// 占断。
    pub omen: Omen,
    /// 「所断那一侧」的概率（bp）。
    pub outcome_bp: u32,
    /// 卦象清晰度（bp）：动爻越多越不清晰。
    pub confidence_bp: u32,
}

impl DivinationReading {
    /// 规范字节编码（定长 77 字节，小端，无浮点）。
    ///
    /// 布局（偏移量，全部小端）：
    ///
    /// ```text
    ///  0..8   seed u64
    ///  8..16  derived_seed u64
    ///  16     omen u8
    ///  17     relation u8
    ///  18..20 outcome_bp u16
    ///  20..22 confidence_bp u16
    ///  22     primary_index u8
    ///  23     upper_trigram u8
    ///  24     lower_trigram u8
    ///  25     primary_element u8
    ///  26     changing_count u8
    ///  27..33 changing_lines[6]（升序，无效槽位补 0）
    ///  33     transformed_index u8（无动爻记 0xFF）
    ///  34     六爻阴阳位图（bit i = 第 i+1 爻为阳）
    ///  35     动爻位图
    ///  36..40 moment.year i32
    ///  40..44 moment.month i32
    ///  44..48 moment.day i32
    ///  48..52 moment.hour i32
    ///  52     question.kind u8
    ///  53..61 question.asker u64
    ///  61..69 question.subject u64
    ///  69..77 question.tick u64
    /// ```
    ///
    /// 这个布局只随**可观察形状**变化而变（与 `CHART_SCHEMA_VERSION` 同一条纪律）：
    /// 一旦发布，旧字节必须还能被新代码读成同一卦。
    #[must_use]
    pub fn to_canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(77);
        out.extend_from_slice(&self.seed.to_le_bytes());
        out.extend_from_slice(&self.derived_seed.to_le_bytes());
        out.push(match self.omen {
            Omen::Auspicious => 0,
            Omen::Neutral => 1,
            Omen::Inauspicious => 2,
        });
        out.push(match self.relation {
            ElementRelation::Same => 0,
            ElementRelation::Produces => 1,
            ElementRelation::ProducedBy => 2,
            ElementRelation::Controls => 3,
            ElementRelation::ControlledBy => 4,
        });
        out.extend_from_slice(
            &u16::try_from(self.outcome_bp)
                .unwrap_or(u16::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(
            &u16::try_from(self.confidence_bp)
                .unwrap_or(u16::MAX)
                .to_le_bytes(),
        );
        out.push(self.hexagram.primary_index);
        out.push(self.hexagram.upper_trigram);
        out.push(self.hexagram.lower_trigram);
        out.push(self.hexagram.primary_element);
        out.push(self.hexagram.changing_count);
        out.extend_from_slice(&self.hexagram.changing_lines);
        out.push(self.hexagram.transformed_index.unwrap_or(0xFF));
        let mut yang_mask: u8 = 0;
        let mut changing_mask: u8 = 0;
        for (offset, line) in self.hexagram.lines.iter().enumerate() {
            if line.yang {
                yang_mask |= 1 << offset;
            }
            if line.changing {
                changing_mask |= 1 << offset;
            }
        }
        out.push(yang_mask);
        out.push(changing_mask);
        out.extend_from_slice(&self.moment.year.to_le_bytes());
        out.extend_from_slice(&self.moment.month.to_le_bytes());
        out.extend_from_slice(&self.moment.day.to_le_bytes());
        out.extend_from_slice(&self.moment.hour.to_le_bytes());
        out.push(match self.question.kind {
            QuestionKind::Providence => 0,
            QuestionKind::LostThing => 1,
            QuestionKind::Journey => 2,
            QuestionKind::Illness => 3,
            QuestionKind::Harvest => 4,
            QuestionKind::Marriage => 5,
        });
        out.extend_from_slice(&self.question.asker.to_le_bytes());
        out.extend_from_slice(&self.question.subject.to_le_bytes());
        out.extend_from_slice(&self.question.tick.to_le_bytes());
        debug_assert_eq!(out.len(), Self::CANONICAL_BYTES);
        out
    }

    /// [`Self::to_canonical_bytes`] 的定长长度。
    pub const CANONICAL_BYTES: usize = 77;
}

/// 五行生克：`from` 对 `to` 做了什么。
///
/// 生：木→火→土→金→水→木（`(a + 1) % 5`）；克：木克土、土克水、水克火、火克金、
/// 金克木（`(a + 2) % 5`）。
#[must_use]
pub fn element_relation(from: u8, to: u8) -> ElementRelation {
    let from = usize::from(from) % ELEMENT_COUNT;
    let to = usize::from(to) % ELEMENT_COUNT;
    if from == to {
        ElementRelation::Same
    } else if (from + 1) % ELEMENT_COUNT == to {
        ElementRelation::Produces
    } else if (to + 1) % ELEMENT_COUNT == from {
        ElementRelation::ProducedBy
    } else if (from + 2) % ELEMENT_COUNT == to {
        ElementRelation::Controls
    } else {
        ElementRelation::ControlledBy
    }
}

/// 占卜：纯函数，同输入恒得同结果。
///
/// # 错误
///
/// * [`DivinationErrorCode::InvalidMoment`]：时刻的月/日/时越界或年为 0；
/// * [`DivinationErrorCode::InvalidQuestion`]：问者为 0（保留位，代表「无人问」）。
pub fn divine(
    seed: u64,
    moment: &CastMoment,
    question: &DivinationQuestion,
) -> Result<DivinationReading, DivinationError> {
    if moment.year == 0 {
        return Err(MysticError::new(
            DivinationErrorCode::InvalidMoment,
            "year = 0，公历年从 1 起算",
        ));
    }
    for (field, value, low, high) in [
        ("month", moment.month, 1, 12),
        ("day", moment.day, 1, 31),
        ("hour", moment.hour, 0, 23),
    ] {
        if !(low..=high).contains(&value) {
            return Err(MysticError::new(
                DivinationErrorCode::InvalidMoment,
                format!("{field} = {value}，合法区间 {low}..={high}"),
            ));
        }
    }
    if question.asker == 0 {
        return Err(MysticError::new(
            DivinationErrorCode::InvalidQuestion,
            "asker = 0 是保留位（无人问卜）",
        ));
    }

    let derived_seed = fold(&[
        seed,
        moment.year as i64 as u64,
        moment.month as i64 as u64,
        moment.day as i64 as u64,
        moment.hour as i64 as u64,
        u64::from(kind_ordinal(question.kind)),
        question.asker,
        question.subject,
        question.tick,
    ]);

    let hexagram = cast_hexagram(derived_seed, CastingMethod::Yarrow);
    let relation = element_relation(hexagram.primary_element, question.kind.element());
    let confidence_bp = CONFIDENCE_QUIET_BP.saturating_sub(
        CONFIDENCE_PER_CHANGING_BP.saturating_mul(u32::from(hexagram.changing_count)),
    );

    Ok(DivinationReading {
        seed,
        derived_seed,
        moment: *moment,
        question: *question,
        hexagram,
        relation,
        omen: relation.omen(),
        outcome_bp: relation.outcome_bp(),
        confidence_bp,
    })
}

/// 问事类 → 序号（进派生种子，也进规范字节）。
const fn kind_ordinal(kind: QuestionKind) -> u8 {
    match kind {
        QuestionKind::Providence => 0,
        QuestionKind::LostThing => 1,
        QuestionKind::Journey => 2,
        QuestionKind::Illness => 3,
        QuestionKind::Harvest => 4,
        QuestionKind::Marriage => 5,
    }
}

/// 占卜侧的封闭错误码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DivinationErrorCode {
    /// 时刻越界（月 1..=12、日 1..=31、时 0..=23、年非 0）。
    InvalidMoment,
    /// 问者为 0（保留位）。
    InvalidQuestion,
}

impl DivinationErrorCode {
    /// 全部变体。
    pub const ALL: [Self; 2] = [Self::InvalidMoment, Self::InvalidQuestion];
}

impl MysticCode for DivinationErrorCode {
    fn as_str(self) -> &'static str {
        match self {
            Self::InvalidMoment => "divination_invalid_moment",
            Self::InvalidQuestion => "divination_invalid_question",
        }
    }
}

/// 占卜侧的错误：`DivinationErrorCode` + 有界细节。
pub type DivinationError = MysticError<DivinationErrorCode>;
