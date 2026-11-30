//! 法律：哪些事实构成犯罪、地方法庭如何裁决，以及服刑的代价。
//!
//! 本模块是 CAP-052（法律、犯罪、监禁、执法）的*推导*部分。
//! [`crate::systems::law_system`] 是把推导变成已提交事实的另一半；
//! 这里的一切都是 [`WorldState`] 与 [`Tick`] 的纯函数，因此可以单独做单元
//! 测试，不需要 registry、applier 或运行中的世界。
//!
//! # 不新增状态
//!
//! 裁决是一条**事实**，不是计数器。[`WorldState`] 中没有 `crimes`、没有 `verdicts`
//! 也没有 `prisoners` 字段：整个能力都存在于叙事事件日志里，其中每条
//! 已提交的 `law.verdict` 都指明受审的 being、罪名、判决以及
//! 犯罪发生的 tick。调用方想知道的一切——谁在服刑、某个案件是否
//! 已经裁决、刑期还剩多久——都是通过扫描该日志*推导*出来的。
//!
//! 这是刻意的权衡。给 [`WorldState`] 增加字段会改变每份快照的 postcard
//! 布局，从而使内核向量、golden 世界和
//! 人口基线失效；而事实日志让 schema 保持在版本 5，同时仍使裁决
//! 可回放、可审计且幂等。代价是每次读取都是一次扫描，因此每次扫描
//! 都有时间窗——参见 [`verdicts_within`] 与 [`LAW_LOOKBACK_TICKS`]。
//!
//! # 犯罪表
//!
//! 犯罪是*从已有状态推导出来的*，绝不来自隐藏的掷骰：
//!
//! | 犯罪 | 成因 | 征兆 | 默认裁决 |
//! |-------|-------|------|-----------------|
//! | [`Crime::Theft`] | [`Being::hunger`](crate::state::Being::hunger) 达到或高于 [`THEFT_HUNGER_BP`]，且该 being 所在市场有粮食 | 饥饿值高企，粮库却是满的 | [`VerdictKind::Fine`] |
//! | [`Crime::Assault`] | 同一地点上有两个 being，更饥饿者达到或高于 [`ASSAULT_HUNGER_BP`] | 饥饿加上有邻居 | [`VerdictKind::Prison`] |
//! | [`Crime::TaxEvasion`] | 在征税市场上 [`Polity::treasury`](crate::state::Polity::treasury) 低于 [`TAX_TREASURY_FLOOR`] | 税款没有到达 | [`VerdictKind::Fine`] |
//!
//! 法庭是一张规则表，而不是一次模型调用：因走投无路而犯下的盗窃
//! （饥饿值达到或高于 [`DESPERATION_HUNGER_BP`]）会以 [`VerdictKind::Innocent`] 免责，
//! 因为因进食而惩罚一个挨饿的人，不是这个世界能为之一辩的裁决。
//! 同样情形下，若窃贼并不饥饿则是罚款，而斗殴则是监禁刑期。这
//! 就是 CAP-052“地方法庭裁决可用”这一验收标准的全部：没有
//! 模型、没有 proposal、没有 I/O，每台机器上答案都相同。
//!
//! # 幂等契约（CAP-052 的后半部分）
//!
//! 一个案件由 `(being, crime_tick, crime_id)` 标识，其中 `crime_id` 即
//! [`crime_id_for`] —— 恰好由这两个值确定性混成，因此身份不可能
//! be forged or lost. [`review`] is the structured entry point a model复核 would call: it
//! 被伪造。复核
//! 以 [`LawReview`] 作为**纯输入**，要么返回法庭此刻会提交的裁决，要么
//! 返回携带日志中既有裁决的 [`ReviewOutcome::AlreadyAdjudicated`]。
//!
//! # 确定性
//!
//! 不做指针哈希，不遍历 [`std::collections::HashMap`]，状态中没有浮点，
//! 没有时钟也没有 RNG。金钱运算是整数 [`Money`]；饥饿运算则是
//! 整数 [`BasisPoints`]。

use std::collections::BTreeMap;

use world_domain::{BasisPoints, EntityId, EventEnvelope, Grams, KindId, Money, Tick};

use crate::state::{GoodId, GoodLedger, WorldState};

/// 已提交裁决的事件类型。
pub const EVENT_KIND_VERDICT: &str = "law.verdict";

/// 等待法庭处理的复核请求的事件类型。
///
/// 内核自身从不写入这种事件：它是模型侧
/// 复核者（或操作员）用来请求法庭重新审视某个案件的结构化入口。参见 [`LawReview`]。
pub const EVENT_KIND_REVIEW: &str = "law.review";

/// 为一名囚犯发放监狱配给的事件类型。
pub const EVENT_KIND_RATION: &str = "law.ration";

/// `law.verdict` payload 的字节长度。
///
/// `crime_id (u64) | crime (u8) | verdict (u8) | fine (i64) | sentence (u64) | crime_tick (u64)`
pub const VERDICT_PAYLOAD_LEN: usize = 8 + 1 + 1 + 8 + 8 + 8;

/// `law.review` payload 的字节长度。
///
/// `crime (u8) | crime_tick (u64)`。受审的 being 是事件的主体。
pub const REVIEW_PAYLOAD_LEN: usize = 1 + 8;

/// `law.ration` payload 的字节长度。
///
/// `grams (i64) | sentence_until (u64)`.
pub const RATION_PAYLOAD_LEN: usize = 8 + 8;

/// [`Crime::Theft`] 的编码。
pub const CRIME_THEFT: u8 = 0;

/// [`Crime::Assault`] 的编码。
pub const CRIME_ASSAULT: u8 = 1;

/// [`Crime::TaxEvasion`] 的编码。
pub const CRIME_TAX_EVASION: u8 = 2;

/// [`VerdictKind::Innocent`] 的编码。
pub const VERDICT_INNOCENT: u8 = 0;

/// [`VerdictKind::Fine`] 的编码。
pub const VERDICT_FINE: u8 = 1;

/// [`VerdictKind::Prison`] 的编码。
pub const VERDICT_PRISON: u8 = 2;

/// 饥饿值达到或高于此值时，身旁有囤满粮食的市场的 being 会被指控盗窃。
pub const THEFT_HUNGER_BP: BasisPoints = BasisPoints::new(6_000);

/// 饥饿值达到或高于此值时，盗窃会作为紧急避险而免责，而非受罚。
pub const DESPERATION_HUNGER_BP: BasisPoints = BasisPoints::new(9_000);

/// 饥饿值达到或高于此值时，有他人在场的 being 会被指控斗殴。
pub const ASSAULT_HUNGER_BP: BasisPoints = BasisPoints::new(8_000);

/// 市场必须持有的粮食量，达到后才值得对一次盗窃作出裁决。
pub const THEFT_MIN_GRAIN: Grams = Grams::new(50);

/// 国库水平低于此值时，被征税的市场会被指控逃税。
pub const TAX_TREASURY_FLOOR: Money = Money::new(100);

/// 并非走投无路的窃贼向国库缴纳的赔偿。
pub const THEFT_FINE: Money = Money::new(10);

/// 欠税市场向国库缴纳的赔偿。
pub const TAX_EVASION_FINE: Money = Money::new(25);

/// 斗殴刑期持续的 tick 数。
pub const PRISON_SENTENCE_TICKS: u64 = 48;

/// 法庭可判处的最长刑期；用于界定监狱扫描窗口。
pub const MAX_SENTENCE_TICKS: u64 = 96;

/// 一个配给日向一名囚犯发放的粮食。
pub const PRISON_RATION_GRAMS: Grams = Grams::new(12);

/// 已获配给的囚犯被压到或低于的饥饿值。
pub const PRISON_RATION_HUNGER_BP: BasisPoints = BasisPoints::new(4_000);

/// 调用方没有更好的游标时，[`verdicts_within`] 向前回溯的范围。
///
/// 刑期永远不会超过 [`MAX_SENTENCE_TICKS`]，因此早于
/// `MAX_SENTENCE_TICKS + 1` 个 tick 的裁决不可能让任何人仍在服刑，回答
/// “现在谁在服刑”时也不需要它。去重刻意*不*使用这个窗口：它从
/// 犯罪发生的那个 tick 起向前扫描，因此无论复核来得多晚都保持精确。
pub const LAW_LOOKBACK_TICKS: u64 = MAX_SENTENCE_TICKS + 1;

/// 一个 tick 最多可开启的案件数。
pub const MAX_CRIMES_PER_TICK: usize = 4;

/// 一次定罪后、同一罪名可再次被指控之前，being 被搁置的 tick 数。
///
/// 没有它，一个挨饿的窃贼每个 tick 都会被指控，日志会被
/// 裁决淹没。冷却时间从日志推导，因此不占用状态。
pub const CASE_COOLDOWN_TICKS: u64 = 96;

/// 法庭知道如何裁决的犯罪。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Crime {
    /// 拿走不属于自己的食物：饥饿，且身旁有囤满粮食的市场。
    Theft,
    /// 对邻居的暴力：两个 being，其中一个饥饿。
    Assault,
    /// 未能上缴税款：国库空虚时的被征税市场。
    TaxEvasion,
}

impl Crime {
    /// 写入裁决 payload 的稳定数字编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Theft => CRIME_THEFT,
            Self::Assault => CRIME_ASSAULT,
            Self::TaxEvasion => CRIME_TAX_EVASION,
        }
    }

    /// 数字编码对应的犯罪；若该编码不属于本模块则返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            CRIME_THEFT => Some(Self::Theft),
            CRIME_ASSAULT => Some(Self::Assault),
            CRIME_TAX_EVASION => Some(Self::TaxEvasion),
            _ => None,
        }
    }

    /// 犯罪的稳定文本名，用于诊断与文档。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Theft => "theft",
            Self::Assault => "assault",
            Self::TaxEvasion => "tax_evasion",
        }
    }
}

/// 法庭的裁决结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VerdictKind {
    /// 不予处罚：该行为合法，或被免责。
    Innocent,
    /// 缴入 [`crate::state::Polity::treasury`] 的赔偿金。
    Fine,
    /// 监禁刑期：期间生产与迁徙被中断。
    Prison,
}

impl VerdictKind {
    /// 写入裁决 payload 的稳定数字编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Innocent => VERDICT_INNOCENT,
            Self::Fine => VERDICT_FINE,
            Self::Prison => VERDICT_PRISON,
        }
    }

    /// 数字编码对应的裁决；若该编码不属于本模块则返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            VERDICT_INNOCENT => Some(Self::Innocent),
            VERDICT_FINE => Some(Self::Fine),
            VERDICT_PRISON => Some(Self::Prison),
            _ => None,
        }
    }

    /// 裁决的稳定文本名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Innocent => "innocent",
            Self::Fine => "fine",
            Self::Prison => "prison",
        }
    }
}

/// 法庭开启的一个案件：谁做了什么，情节有多重。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrimeCause {
    /// 被指控的 being。
    pub being: EntityId,
    /// 被指控的犯罪。
    pub crime: Crime,
    /// 犯罪发生所在的 tick。
    pub at: Tick,
    /// 情节的严重程度，以饥饿值或缺口的 basis points 表示。
    pub severity_bp: BasisPoints,
}

impl CrimeCause {
    /// 本案件的身份标识。
    #[must_use]
    pub const fn crime_id(&self) -> u64 {
        crime_id_for(self.being, self.crime, self.at)
    }
}

/// 法庭已裁决的案件，即写入日志的形态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// 受审的 being。
    pub being: EntityId,
    /// 犯罪。
    pub crime: Crime,
    /// 案件身份：把 `(being, crime, at)` 混成一个字。
    pub crime_id: u64,
    /// 犯罪发生所在的 tick。
    pub crime_tick: Tick,
    /// 法庭的裁决结果。
    pub kind: VerdictKind,
    /// 应向国库缴纳的赔偿。
    pub fine: Money,
    /// 刑期持续的 tick 数，从 `crime_tick` 起算。
    pub sentence_ticks: u64,
}

impl Verdict {
    /// 刑期结束的 tick；没有监禁刑期时为 `None`。
    #[must_use]
    pub const fn released_at(&self) -> Option<Tick> {
        match self.crime_tick.checked_add(self.sentence_ticks) {
            Some(tick) if !matches!(self.kind, VerdictKind::Innocent) => Some(tick),
            _ => None,
        }
    }

    /// 提交本裁决所用的 payload。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(VERDICT_PAYLOAD_LEN);
        payload.extend_from_slice(&self.crime_id.to_le_bytes());
        payload.push(self.crime.code());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.fine.get().to_le_bytes());
        payload.extend_from_slice(&self.sentence_ticks.to_le_bytes());
        payload.extend_from_slice(&self.crime_tick.get().to_le_bytes());
        payload
    }

    /// 从事件解码裁决；事件不是格式良好的裁决时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_VERDICT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != VERDICT_PAYLOAD_LEN {
            return None;
        }
        let crime_id = u64::from_le_bytes(word(payload, 0));
        let crime = Crime::from_code(payload[8])?;
        let kind = VerdictKind::from_code(payload[9])?;
        let fine = Money::new(i64::from_le_bytes(word(payload, 10)));
        let sentence_ticks = u64::from_le_bytes(word(payload, 18));
        let crime_tick = Tick::new(u64::from_le_bytes(word(payload, 26)));
        Some(Self {
            being: event.subject(),
            crime,
            crime_id,
            crime_tick,
            kind,
            fine,
            sentence_ticks,
        })
    }
}

/// 仍在执行中的监禁刑期。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrisonTerm {
    /// 囚犯。
    pub being: EntityId,
    /// 服刑开始的 tick：
    pub since: Tick,
    /// 服刑结束的 tick。
    pub until: Tick,
    /// 案件的身份标识。
    pub crime_id: u64,
    /// 招致该刑期的犯罪。
    pub crime: Crime,
}

/// 模型侧请求法庭重新审视某个案件。
///
/// 这是 CAP-052 为 AI 复核提供的结构化入口：它是**纯输入**——没有 proposal
/// id、没有文本、没有墙钟——法庭以 [`ReviewOutcome`] 作答。该复核
/// 刻意不携带 `crime_id`：身份由
/// `(being, crime, at)` 推导，因此复核者无法为某个
/// 已决案件捏造出一个新的身份。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LawReview {
    /// 被复核的 being。
    pub being: EntityId,
    /// 被复核的犯罪。
    pub crime: Crime,
    /// 犯罪发生所在的 tick。
    pub at: Tick,
    /// 复核者的确信程度，以 basis points 计；仅用于诊断记录。
    pub confidence_bp: BasisPoints,
}

impl LawReview {
    /// 本复核所指案件的身份标识。
    #[must_use]
    pub const fn crime_id(&self) -> u64 {
        crime_id_for(self.being, self.crime, self.at)
    }

    /// 写入本复核请求所用的 payload。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REVIEW_PAYLOAD_LEN);
        payload.push(self.crime.code());
        payload.extend_from_slice(&self.at.get().to_le_bytes());
        payload
    }

    /// 从事件解码复核请求。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_REVIEW {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != REVIEW_PAYLOAD_LEN {
            return None;
        }
        Some(Self {
            being: event.subject(),
            crime: Crime::from_code(payload[0])?,
            at: Tick::new(u64::from_le_bytes(word(payload, 1))),
            confidence_bp: BasisPoints::HUNDRED_PERCENT,
        })
    }
}

/// 法庭对 [`LawReview`] 的答复。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewOutcome {
    /// 案件是开放的；该裁决是新的，系统必须提交它。
    Adjudicated(Verdict),
    /// 案件已经裁决；这是现行裁决，不得
    /// 再次惩罚。
    AlreadyAdjudicated(Verdict),
}

impl ReviewOutcome {
    /// 裁决，无论属于哪个分支。
    #[must_use]
    pub const fn verdict(&self) -> Verdict {
        match self {
            Self::Adjudicated(verdict) | Self::AlreadyAdjudicated(verdict) => *verdict,
        }
    }

    /// 提交该结果是否会开启新案件。
    #[must_use]
    pub const fn is_new(&self) -> bool {
        matches!(self, Self::Adjudicated(_))
    }
}

/// 案件身份 `(being, crime, at)`。
///
/// 由 being 的原始 id、犯罪编码与 tick 混合而成的 64 位值。它在不同
/// 机器与不同运行间稳定，因为每个输入都是来自世界状态的整数。
#[must_use]
pub const fn crime_id_for(being: EntityId, crime: Crime, at: Tick) -> u64 {
    let raw = being.raw();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut index = 0;
    while index < 2 {
        let part = if index == 0 {
            raw as u64
        } else {
            (raw >> 64) as u64
        };
        hash ^= part;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        index += 1;
    }
    hash ^= crime.code() as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= at.get();
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 从 `offset` 起读取 `payload` 最后八个字节，作为一个字。
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&payload[offset..offset + 8]);
    bytes
}

/// 在 `since` 及之后提交的全部裁决，按日志顺序排列。
///
/// 扫描从 `since` 开始而非历史起点：叙事事件按
/// 非递减的 tick 顺序追加，因此二分查找即可找到窗口边界，而无需
/// 触碰更早的日志。
#[must_use]
pub fn verdicts_since(state: &WorldState, since: Tick) -> Vec<Verdict> {
    state
        .narrative
        .folded_events_since(since)
        .filter_map(Verdict::from_event)
        .collect()
}

/// 在 `now` 时仍然相关的全部裁决，按日志顺序排列。
#[must_use]
pub fn verdicts_within(state: &WorldState, now: Tick) -> Vec<Verdict> {
    let since = Tick::new(now.get().saturating_sub(LAW_LOOKBACK_TICKS));
    verdicts_since(state, since)
}

/// `(being, crime, at)` 已存在的现行裁决（若有）。
///
/// 扫描从犯罪自身的 tick 开始，因此任意晚到的复核仍能
/// 找到最初的裁决。这正是 [`review`] 无需状态即可幂等的原因。
/// field.
#[must_use]
pub fn standing_verdict(
    state: &WorldState,
    being: EntityId,
    crime: Crime,
    at: Tick,
) -> Option<Verdict> {
    let wanted = crime_id_for(being, crime, at);
    verdicts_since(state, at)
        .into_iter()
        .find(|verdict| verdict.crime_id == wanted && verdict.being == being)
}

/// 法庭是否已经裁决过 `(being, crime, at)`。
#[must_use]
pub fn is_adjudicated(state: &WorldState, being: EntityId, crime: Crime, at: Tick) -> bool {
    standing_verdict(state, being, crime, at).is_some()
}

/// 在 `now` 时仍在执行的全部刑期，以囚犯为键。
///
/// 当一个 being 有多个重叠刑期时，剩余时间最长者为准，因此第二次
/// 定罪永远不能缩短正在执行的刑期。
#[must_use]
pub fn prison_terms(state: &WorldState, now: Tick) -> BTreeMap<EntityId, PrisonTerm> {
    let mut terms: BTreeMap<EntityId, PrisonTerm> = BTreeMap::new();
    for verdict in verdicts_within(state, now) {
        if !matches!(verdict.kind, VerdictKind::Prison) {
            continue;
        }
        let Some(until) = verdict.released_at() else {
            continue;
        };
        if until <= now {
            continue;
        }
        let term = PrisonTerm {
            being: verdict.being,
            since: verdict.crime_tick,
            until,
            crime_id: verdict.crime_id,
            crime: verdict.crime,
        };
        match terms.get(&verdict.being) {
            Some(existing) if existing.until >= term.until => {}
            _ => {
                terms.insert(verdict.being, term);
            }
        }
    }
    terms
}

/// `being` 在 `now` 时是否正在服刑。
#[must_use]
pub fn is_imprisoned(state: &WorldState, now: Tick, being: EntityId) -> bool {
    prison_terms(state, now).contains_key(&being)
}

/// 就本世界的时钟而言，`now` 是否是配给日。
#[must_use]
pub fn is_ration_day(state: &WorldState, now: Tick) -> bool {
    let day = u64::from(state.meta.clock.day_length_ticks);
    day != 0 && now.get().is_multiple_of(day)
}

/// 世界状态在 `now` 时提交的犯罪，按稳定顺序排列。
///
/// 最多开启 [`MAX_CRIMES_PER_TICK`] 个案件，且一个 being 在
/// 同一罪名定罪后会被搁置 [`CASE_COOLDOWN_TICKS`]，因此持续存在的情形
/// 不会每 tick 一条裁决地淹没日志。
#[must_use]
pub fn detect_crimes(state: &WorldState, now: Tick) -> Vec<CrimeCause> {
    let mut causes: Vec<CrimeCause> = Vec::new();

    // 斗殴与盗窃按 being 逐一指控，id 升序，因此决定谁先被指控的是测试数据的形态，
    // 而不是哈希。
    for being in state.society.beings.values() {
        if causes.len() >= MAX_CRIMES_PER_TICK {
            break;
        }
        if !being.alive {
            continue;
        }
        if charged_recently(state, now, being.id, Crime::Theft) {
            continue;
        }
        // 盗窃需要可拿之物：饥饿，加上该 being 所在市场的粮食。
        // 如果粮食在，饥饿的 being 会去偷而不是去打，因此这两种犯罪
        // 互为替代，同一 being 在同一 tick 绝不会同时被指控两者。
        let grain = market_grain(state, being.location);
        if !charged_recently(state, now, being.id, Crime::Theft)
            && being.hunger >= THEFT_HUNGER_BP
            && grain >= THEFT_MIN_GRAIN.get()
        {
            causes.push(CrimeCause {
                being: being.id,
                crime: Crime::Theft,
                at: now,
                severity_bp: being.hunger,
            });
            continue;
        }
        // 斗殴需要饥饿、无物可取，以及伸手可及处有人仍
        // 拥有值得抢的东西。全员挨饿的人群没有受害者：
        // 饥饿者抢掠饱食者，彼此之间不会互殴。
        if being.hunger < ASSAULT_HUNGER_BP {
            continue;
        }
        if charged_recently(state, now, being.id, Crime::Assault) {
            continue;
        }
        let has_victim = state.society.beings.values().any(|other| {
            other.alive
                && other.id != being.id
                && other.location == being.location
                && other.hunger < ASSAULT_HUNGER_BP
        });
        if has_victim {
            causes.push(CrimeCause {
                being: being.id,
                crime: Crime::Assault,
                at: now,
                severity_bp: being.hunger,
            });
        }
    }

    // 逃税针对 id 最低且有存货可扣押的被征税市场提出指控，且仅
    // 在国库亏空时。每 tick 一桩案件足以让税赋显现。
    if causes.len() < MAX_CRIMES_PER_TICK && state.polity.treasury < TAX_TREASURY_FLOOR {
        for (location, market) in &state.economy.markets {
            if market.tax_bp == BasisPoints::ZERO {
                continue;
            }
            let grain = market
                .goods
                .get(&GoodId::GRAIN)
                .map_or(0, |ledger| ledger.stock.get());
            if grain < THEFT_MIN_GRAIN.get() {
                continue;
            }
            let Some(culprit) = lowest_alive_at(state, *location) else {
                continue;
            };
            if charged_recently(state, now, culprit, Crime::TaxEvasion) {
                continue;
            }
            causes.push(CrimeCause {
                being: culprit,
                crime: Crime::TaxEvasion,
                at: now,
                severity_bp: BasisPoints::HUNDRED_PERCENT,
            });
            break;
        }
    }

    causes
}

/// `being` 是否在足够近的时间内因 `crime` 被定罪而应被搁置。
fn charged_recently(state: &WorldState, now: Tick, being: EntityId, crime: Crime) -> bool {
    let since = Tick::new(now.get().saturating_sub(CASE_COOLDOWN_TICKS));
    verdicts_since(state, since)
        .into_iter()
        .any(|verdict| verdict.being == being && verdict.crime == crime)
}

/// 市场持有的粮食量；该处没有市场时为零。
fn market_grain(state: &WorldState, location: EntityId) -> i64 {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&GoodId::GRAIN))
        .map_or(0, |ledger| ledger.stock.get())
}

/// 站在 `location` 上、id 最小的存活 being。
fn lowest_alive_at(state: &WorldState, location: EntityId) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .find(|being| being.alive && being.location == location)
        .map(|being| being.id)
}

/// 本地规则表针对 `cause` 给出的裁决。
#[must_use]
pub fn adjudicate(cause: &CrimeCause) -> Verdict {
    let (kind, fine, sentence_ticks) = match cause.crime {
        // 挨饿者取食可获免责；饱食者这样做则须赔偿。
        Crime::Theft if cause.severity_bp >= DESPERATION_HUNGER_BP => {
            (VerdictKind::Innocent, Money::ZERO, 0)
        }
        Crime::Theft => (VerdictKind::Fine, THEFT_FINE, 0),
        // 对邻居施暴付出的是自由，而非金钱。
        Crime::Assault => (VerdictKind::Prison, Money::ZERO, PRISON_SENTENCE_TICKS),
        // 未到达的税款会连同罚金一并追缴。
        Crime::TaxEvasion => (VerdictKind::Fine, TAX_EVASION_FINE, 0),
    };
    Verdict {
        being: cause.being,
        crime: cause.crime,
        crime_id: cause.crime_id(),
        crime_tick: cause.at,
        kind,
        fine,
        sentence_ticks,
    }
}

/// 法庭对复核请求的答复。
///
/// 整个幂等契约就在这一个函数里：如果针对
/// `(review.being, review.crime, review.at)` 的裁决已在日志中，则返回现行裁决
/// 即 [`ReviewOutcome::AlreadyAdjudicated`]，不得再次惩罚。
#[must_use]
pub fn review(state: &WorldState, request: &LawReview) -> ReviewOutcome {
    if let Some(standing) = standing_verdict(state, request.being, request.crime, request.at) {
        return ReviewOutcome::AlreadyAdjudicated(standing);
    }
    let cause = CrimeCause {
        being: request.being,
        crime: request.crime,
        at: request.at,
        severity_bp: request.confidence_bp,
    };
    ReviewOutcome::Adjudicated(adjudicate(&cause))
}

/// 近期日志中所有指名仍在进行中的案件的复核请求。
///
/// 请求按案件身份去重，因此自我重复的复核者只花一次
/// 查询，而不是一次裁决。
#[must_use]
pub fn pending_reviews(state: &WorldState, now: Tick) -> Vec<LawReview> {
    let mut seen = std::collections::BTreeSet::new();
    let mut reviews = Vec::new();
    for event in recent_events(state, now) {
        let Some(review) = LawReview::from_event(event) else {
            continue;
        };
        if seen.insert(review.crime_id()) {
            reviews.push(review);
        }
    }
    reviews
}

/// 裁决或复核仍可能起作用的事件日志窗口，按日志顺序。
fn recent_events(state: &WorldState, now: Tick) -> impl Iterator<Item = &EventEnvelope> {
    let since = Tick::new(now.get().saturating_sub(LAW_LOOKBACK_TICKS));
    state.narrative.folded_events_since(since)
}

/// 监狱从囚犯所在市场抽取的粮食，以及要写入的账目。
///
/// 该处没有市场或存量不足一份配给时返回 `None`：
/// 养不起犯人的监狱就不供养他们，囚犯会像任何人一样挨饿。
#[must_use]
pub fn draw_ration(ledger: Option<&GoodLedger>, grams: Grams) -> Option<GoodLedger> {
    let ledger = *ledger?;
    if ledger.stock.get() < grams.get() {
        return None;
    }
    Some(GoodLedger {
        stock: Grams::new(ledger.stock.get() - grams.get()),
        produced_last: ledger.produced_last,
        consumed_last: Grams::new(ledger.consumed_last.get().saturating_add(grams.get())),
        price: ledger.price,
    })
}

/// 裁决事件的 kind id。
///
/// # Errors
///
/// 常量不再是有效的 [`KindId`] 时返回 [`world_domain::DomainError`]，
/// 那将是本 crate 中的编程错误。
pub fn verdict_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_VERDICT)
}

/// 复核事件的 kind id。
///
/// # Errors
///
/// 常量不再是有效的 [`KindId`] 时返回 [`world_domain::DomainError`]。
pub fn review_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_REVIEW)
}

/// 配给事件的 kind id。
///
/// # Errors
///
/// 常量不再是有效的 [`KindId`] 时返回 [`world_domain::DomainError`]。
pub fn ration_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_RATION)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Money, Tick};

    use super::*;
    use crate::state::{Being, Location, Market, Physical, Polity, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn being(counter: u128, hunger: i32) -> Being {
        Being {
            id: id(EntityKind::Being, counter),
            name: format!("being {counter}"),
            location: location(),
            hunger: BasisPoints::new(hunger),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive: true,
        }
    }

    /// 一个世界，只有一处地点、一个囤满粮食的市场，以及给定的这些 being。
    fn world(beings: &[Being], grain: i64, treasury: Money) -> WorldState {
        let mut state = WorldState::default();
        state.meta.tick = Tick::ZERO;
        let region = id(EntityKind::Region, 1);
        state.physical = Physical {
            celestial: Default::default(),
            primary_planet: None,
            regions: BTreeMap::from([(
                region,
                Region {
                    id: region,
                    name: "north".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            )]),
            locations: BTreeMap::from([(
                location(),
                Location {
                    id: location(),
                    region,
                    name: "square".to_owned(),
                    food_stock: Grams::new(100),
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::new(1),
                },
            )]),
            cities: std::collections::BTreeMap::new(),
        };
        let mut market = Market::new(location());
        market.goods.insert(
            GoodId::GRAIN,
            GoodLedger {
                stock: Grams::new(grain),
                ..GoodLedger::default()
            },
        );
        state.economy.markets.insert(location(), market);
        state.polity = Polity {
            schema_version: world_domain::SchemaVersion::CURRENT,
            treasury,
            ..Polity::default()
        };
        for record in beings {
            state.society.beings.insert(record.id, record.clone());
        }
        state
    }

    #[test]
    fn a_starving_thief_is_excused_and_not_fined() {
        let state = world(&[being(1, 9_500)], 1_000, Money::new(500));
        let causes = detect_crimes(&state, Tick::ZERO);
        assert_eq!(causes.len(), 1, "one being, one charge: {causes:?}");
        assert_eq!(causes[0].crime, Crime::Theft);
        let verdict = adjudicate(&causes[0]);
        assert_eq!(verdict.kind, VerdictKind::Innocent);
        assert_eq!(verdict.fine, Money::ZERO);
        assert_eq!(verdict.sentence_ticks, 0);
    }

    #[test]
    fn a_hungry_but_not_desperate_thief_is_fined() {
        let state = world(&[being(1, 7_000)], 1_000, Money::new(500));
        let causes = detect_crimes(&state, Tick::ZERO);
        assert_eq!(causes[0].crime, Crime::Theft);
        let verdict = adjudicate(&causes[0]);
        assert_eq!(verdict.kind, VerdictKind::Fine);
        assert_eq!(verdict.fine, THEFT_FINE);
    }

    #[test]
    fn a_hungry_being_with_a_neighbour_is_imprisoned() {
        // 市场没有粮食：无物可偷，于是饥饿转向
        // 邻居。
        let state = world(&[being(1, 8_500), being(2, 100)], 0, Money::new(500));
        let causes = detect_crimes(&state, Tick::ZERO);
        let assault = causes
            .iter()
            .find(|cause| cause.crime == Crime::Assault)
            .expect("the hungry neighbour is charged with assault");
        let verdict = adjudicate(assault);
        assert_eq!(verdict.kind, VerdictKind::Prison);
        assert_eq!(verdict.sentence_ticks, PRISON_SENTENCE_TICKS);
        assert_eq!(
            verdict.released_at(),
            Some(Tick::new(PRISON_SENTENCE_TICKS)),
            "the sentence runs from the tick of the crime"
        );
    }

    #[test]
    fn a_short_treasury_charges_the_taxed_market() {
        let state = world(&[being(1, 100)], 1_000, Money::new(10));
        let causes = detect_crimes(&state, Tick::ZERO);
        let evasion = causes
            .iter()
            .find(|cause| cause.crime == Crime::TaxEvasion)
            .expect("a short treasury is a tax-evasion cause");
        let verdict = adjudicate(evasion);
        assert_eq!(verdict.kind, VerdictKind::Fine);
        assert_eq!(verdict.fine, TAX_EVASION_FINE);
    }

    #[test]
    fn every_verdict_payload_round_trips() {
        for (crime, kind, fine, sentence) in [
            (Crime::Theft, VerdictKind::Innocent, Money::ZERO, 0),
            (Crime::Theft, VerdictKind::Fine, THEFT_FINE, 0),
            (
                Crime::Assault,
                VerdictKind::Prison,
                Money::ZERO,
                PRISON_SENTENCE_TICKS,
            ),
            (Crime::TaxEvasion, VerdictKind::Fine, TAX_EVASION_FINE, 0),
        ] {
            let verdict = Verdict {
                being: id(EntityKind::Being, 7),
                crime,
                crime_id: crime_id_for(id(EntityKind::Being, 7), crime, Tick::new(3)),
                crime_tick: Tick::new(3),
                kind,
                fine,
                sentence_ticks: sentence,
            };
            let payload = verdict.to_payload();
            assert_eq!(payload.len(), VERDICT_PAYLOAD_LEN);
            let event = envelope(EVENT_KIND_VERDICT, verdict.being, payload);
            assert_eq!(Verdict::from_event(&event), Some(verdict));
        }
    }

    #[test]
    fn a_malformed_verdict_event_is_ignored_rather_than_panicking() {
        let event = envelope(EVENT_KIND_VERDICT, id(EntityKind::Being, 1), vec![0_u8; 4]);
        assert_eq!(Verdict::from_event(&event), None);
        let event = envelope(
            "being.died",
            id(EntityKind::Being, 1),
            vec![0_u8; VERDICT_PAYLOAD_LEN],
        );
        assert_eq!(Verdict::from_event(&event), None);
    }

    #[test]
    fn a_case_identity_is_stable_and_depends_on_all_three_parts() {
        let at = Tick::new(9);
        let being = id(EntityKind::Being, 4);
        let base = crime_id_for(being, Crime::Theft, at);
        assert_eq!(
            base,
            crime_id_for(being, Crime::Theft, at),
            "same case, same id"
        );
        assert_ne!(base, crime_id_for(being, Crime::Assault, at));
        assert_ne!(
            base,
            crime_id_for(id(EntityKind::Being, 5), Crime::Theft, at)
        );
        assert_ne!(base, crime_id_for(being, Crime::Theft, Tick::new(10)));
    }

    #[test]
    fn a_review_of_an_undecided_case_returns_the_local_verdict() {
        let state = world(&[being(1, 8_500), being(2, 100)], 1_000, Money::new(500));
        let request = LawReview {
            being: id(EntityKind::Being, 1),
            crime: Crime::Assault,
            at: Tick::new(2),
            confidence_bp: BasisPoints::HUNDRED_PERCENT,
        };
        let outcome = review(&state, &request);
        assert!(outcome.is_new());
        assert_eq!(outcome.verdict().kind, VerdictKind::Prison);
    }

    #[test]
    fn a_review_of_a_decided_case_reports_it_instead_of_punishing_again() {
        let being = id(EntityKind::Being, 1);
        let at = Tick::new(2);
        let mut state = world(&[being_clone(being)], 1_000, Money::new(500));
        // 为该案件提交地方法庭裁决，做法与系统完全一致。
        let cause = CrimeCause {
            being,
            crime: Crime::Assault,
            at,
            severity_bp: BasisPoints::new(8_500),
        };
        let verdict = adjudicate(&cause);
        commit(&mut state, &verdict);

        let request = LawReview {
            being,
            crime: Crime::Assault,
            at,
            confidence_bp: BasisPoints::HUNDRED_PERCENT,
        };
        let outcome = review(&state, &request);
        assert_eq!(outcome, ReviewOutcome::AlreadyAdjudicated(verdict));
        assert!(!outcome.is_new());
        assert_eq!(
            outcome.verdict(),
            verdict,
            "the standing verdict is returned"
        );
    }

    #[test]
    fn prison_terms_run_down_and_end() {
        let being = id(EntityKind::Being, 1);
        let mut state = world(&[being_clone(being)], 1_000, Money::new(500));
        let cause = CrimeCause {
            being,
            crime: Crime::Assault,
            at: Tick::new(0),
            severity_bp: BasisPoints::new(8_500),
        };
        commit(&mut state, &adjudicate(&cause));

        assert!(is_imprisoned(&state, Tick::new(0), being));
        assert!(is_imprisoned(
            &state,
            Tick::new(PRISON_SENTENCE_TICKS - 1),
            being
        ));
        // 扫描窗口是有界的，因此要在其内部发起查询。
        let terms = prison_terms(&state, Tick::new(PRISON_SENTENCE_TICKS - 1));
        assert_eq!(
            terms.get(&being).expect("still serving").until,
            Tick::new(PRISON_SENTENCE_TICKS)
        );
        assert!(
            !is_imprisoned(
                &state,
                Tick::new(PRISON_SENTENCE_TICKS - 1),
                id(EntityKind::Being, 2)
            ),
            "an unconvicted being is free"
        );
    }

    #[test]
    fn a_ration_is_drawn_from_the_ledger_and_refused_when_empty() {
        let ledger = GoodLedger {
            stock: Grams::new(50),
            ..GoodLedger::default()
        };
        let drawn =
            draw_ration(Some(&ledger), PRISON_RATION_GRAMS).expect("a stocked ledger feeds");
        assert_eq!(drawn.stock, Grams::new(38));
        assert_eq!(drawn.consumed_last, Grams::new(12));
        assert_eq!(
            draw_ration(Some(&GoodLedger::default()), PRISON_RATION_GRAMS),
            None,
            "an empty larder cannot feed a prisoner"
        );
        assert_eq!(draw_ration(None, PRISON_RATION_GRAMS), None);
    }

    fn being_clone(id: EntityId) -> Being {
        Being {
            id,
            name: "one".to_owned(),
            location: location(),
            hunger: BasisPoints::new(8_500),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive: true,
        }
    }

    fn envelope_at(kind: &str, at: Tick, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            world_domain::EventId::new("evt_1").expect("event id"),
            world_domain::WorldId::from_bytes([0; 16]),
            at,
            world_domain::EventSequence::FIRST,
            KindId::new(kind).expect("kind"),
            world_domain::EventActor::System(crate::systems::law_system::SYSTEM_ID),
            subject,
            world_domain::Payload::new(payload),
            None,
        )
    }

    fn envelope(kind: &str, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        envelope_at(kind, Tick::ZERO, subject, payload)
    }

    /// 按驱动的方式把裁决归档进日志：以裁决作出的 tick 打戳，
    /// 该 tick 绝不早于它所回应的犯罪。
    fn commit(state: &mut WorldState, verdict: &Verdict) {
        let event = envelope_at(
            EVENT_KIND_VERDICT,
            verdict.crime_tick,
            verdict.being,
            verdict.to_payload(),
        );
        state.narrative.events.push(event);
        state.narrative.next_sequence = state
            .narrative
            .next_sequence
            .checked_next()
            .expect("sequence room");
    }
}
