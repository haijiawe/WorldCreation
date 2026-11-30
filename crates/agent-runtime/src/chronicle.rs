//! 日常编年：由调用方提供的事实构建的有界、规范排序的日度日志，
//! 用于 CAP-078（`日常编年、日志`，agent 侧）。
//!
//! # 本模块是什么
//!
//! 一条 [`Fact`] 就是发生过的一件事：一个 tick、一个 [`FactKind`]、它发生在谁身上，以及一行
//! 文本。[`DailyChronicle`] 把事实合并成 [`ChronicleEntry`]，每个 tick 一条，最多保留
//! [`MAX_CHRONICLE_ENTRIES`] 条。[`DailyChronicle::summary_in`] 报告某个 tick 窗口内
//! 装了什么。
//!
//! 旧实现（`dailyChronicleService.ts`）为每个 being 维护一份当日条目缓冲区，请模型把当天写出来，
//! 模型不可用时退回到确定性模板。搬到这里来的只有数据决策部分。调用模型、选择模板和
//! 渲染成文仍留给调用方。
//!
//! # 唯一一条规则：本模块做决定，调用方执行
//!
//! `agent-runtime` 是 `io_free` 的（见 `docs/dependency-rules.json`），所以这里不读时钟、
//! 文件或 socket。这是边界，不是缺陷：
//!
//! * **时间是参数。** 事实携带调用方观察到的 [`Tick`]；窗口是调用方选定的两个 tick。
//!   编年从不问现在几点。
//! * **事实归调用方所有。** [`DailyChronicle::record`] 接收调用方已经校验过的事实
//!   （[`Fact`] 不可能未经校验就存在）并存储它。这里不凭空捏造事实、不从模型回答推断事实，
//!   也不补齐缺失的小时。
//! * **渲染不是决定。** 一条条目是一串事实，而不是一个段落。把它变成文句——包括旧的
//!   `templated()` 兜底——属于调用方的文本工作。
//!
//! # 规范顺序，而非到达顺序
//!
//! 两条性质让编年无论事实以何种顺序到达都保持字节稳定：
//!
//! * 条目按 [`Tick`] 升序排列，每个 tick 一条；
//! * 条目内部，事实按 `(kind, subject, text)` 排序——这是对已校验事实的全序。
//!
//! 因此对打乱顺序的切片调用 [`DailyChronicle::from_facts`]，产出的 serde 字节与原切片相同；
//! 读者对比两天时，只有当天本身变了才会看到变化。没有按插入时间排序，没有哈希表，也没有浮点数。
//!
//! # 有界，且边界可见
//!
//! 最多 [`MAX_CHRONICLE_ENTRIES`] 条条目（每个 tick 一条），每条条目最多 [`MAX_FACTS_PER_ENTRY`]
//! 条事实。两个上限都会被强制执行，绝不绕过：
//!
//! * 编年满时淘汰**最早的 tick**，并在 [`DailyChronicle::dropped`] 中计数这次丢失，
//!   因为悄悄变长的日度日志就是泄漏；
//! * 条目满时用 [`ChronicleErrorCode::TooManyFacts`] **拒绝**该事实，而不是丢掉一条更旧的，
//!   因为同属一个 tick 的两行里哪行更次要，不是本模块可以默默决定的事。
//!
//! # 有意留下的空白（记录在案，不隐瞒）
//!
//! * **没有日界。** “一天”是调用方选定的窗口（[`ChronicleWindow`]）；本模块不持有日历。
//!   这让 360 天的世界年和 1440 tick 的一天留在世界模型里，待在其应在之处。
//! * **不做持久化。** serde 结构已冻结（[`Fact`]、[`ChronicleEntry`]、
//!   [`DailyChronicle`]），以便调用方两次写出相同字节；但把编年读回来是调用方的事：
//!   它通过 [`Fact::new`] 和 [`DailyChronicle::record`] 重新进入，并重新校验。
//! * **没有模型、没有散文、没有高亮。** 挑选一天中十二行有趣内容是展示决策，
//!   没有不变量可测。
//! * **没有按主体分登记表。** 一个编年覆盖一个主体（或全部）；维护它们的映射是调用方的存储。

use std::cmp::Ordering;
use std::fmt;

use serde::Serialize;
use world_domain::{EntityId, Tick};

use crate::importer::{ImportFinding, scan};

/// 一个编年最多保留的条目数（每个 tick 一条），超出的淘汰最早者。
pub const MAX_CHRONICLE_ENTRIES: usize = 512;

/// 一条条目（一个 tick）最多可容纳的事实数。
pub const MAX_FACTS_PER_ENTRY: usize = 16;

/// 事实文本的最大长度（字节）。
pub const MAX_FACT_TEXT_BYTES: usize = 512;

/// 发生了哪类事情。
///
/// 声明顺序即规范顺序，因此按 kind 排序事实就按此顺序排列：
/// 某人做了什么、说了什么、去了哪里、交易了什么、因何争执，以及如何休息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    /// 有意的行为。
    Action,
    /// 说出口的话。
    Speech,
    /// 地点之间的移动。
    Travel,
    /// 一笔交易或付款。
    Trade,
    /// 一场争执或打斗。
    Conflict,
    /// 休息、睡眠或恢复。
    Rest,
}

impl FactKind {
    /// 所有变体，按规范顺序。
    pub const ALL: [Self; 6] = [
        Self::Action,
        Self::Speech,
        Self::Travel,
        Self::Trade,
        Self::Conflict,
        Self::Rest,
    ];

    /// 存入报告并展示在 UI 中的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Action => "action",
            Self::Speech => "speech",
            Self::Travel => "travel",
            Self::Trade => "trade",
            Self::Conflict => "conflict",
            Self::Rest => "rest",
        }
    }
}

impl fmt::Display for FactKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 编年失败的封闭集合。
///
/// 每个变体都有稳定的拼写（[`Self::as_str`]），因此报告、审计过滤器和测试断言都能指认同一个
/// 失败，这里的任何内容都不是自由文本消息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChronicleErrorCode {
    /// 事实的文本为空或只有空白。
    EmptyText,
    /// 事实的文本长于 [`MAX_FACT_TEXT_BYTES`]。
    FieldTooLong,
    /// 事实的文本含有控制字符或双向文本覆盖符。
    ControlCharacter,
    /// 事实的文本含有生效的标记或可疑的 URI 形态。
    ForbiddenMarkup,
    /// 该 tick 已容纳 [`MAX_FACTS_PER_ENTRY`] 条事实。
    TooManyFacts,
    /// 该事实涉及的主体不在本编年的覆盖范围内。
    WrongSubject,
    /// 窗口的结束早于开始。
    BackwardsWindow,
}

impl ChronicleErrorCode {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 7] = [
        Self::EmptyText,
        Self::FieldTooLong,
        Self::ControlCharacter,
        Self::ForbiddenMarkup,
        Self::TooManyFacts,
        Self::WrongSubject,
        Self::BackwardsWindow,
    ];

    /// 存入报告并展示在 UI 中的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyText => "chronicle_empty_text",
            Self::FieldTooLong => "chronicle_field_too_long",
            Self::ControlCharacter => "chronicle_control_character",
            Self::ForbiddenMarkup => "chronicle_forbidden_markup",
            Self::TooManyFacts => "chronicle_too_many_facts",
            Self::WrongSubject => "chronicle_wrong_subject",
            Self::BackwardsWindow => "chronicle_backwards_window",
        }
    }
}

impl fmt::Display for ChronicleErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一次编年失败：一个封闭的 code 和一个有界的 detail。
///
/// detail 只点名字段和数量——绝不包含出错的内容，因为编年的一行文字正是错误消息绝不能变成
/// 其第二份副本的那类文本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChronicleError {
    code: ChronicleErrorCode,
    detail: String,
}

impl ChronicleError {
    /// 保留的 detail 最大长度（字节）。
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// 构建一个错误，并在字符边界处截断 detail。
    #[must_use]
    pub fn new(code: ChronicleErrorCode, detail: impl Into<String>) -> Self {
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

    /// code。
    #[must_use]
    pub const fn code(&self) -> ChronicleErrorCode {
        self.code
    }

    /// detail。
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for ChronicleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for ChronicleError {}

/// 校验一条事实文本：非空白、有界，且不含本 crate 的硬性导入检查发现。
fn check_text(place: &str, text: &str, limit: usize) -> Result<(), ChronicleError> {
    if text.trim().is_empty() {
        return Err(ChronicleError::new(
            ChronicleErrorCode::EmptyText,
            format!("{place} is empty"),
        ));
    }
    if text.len() > limit {
        return Err(ChronicleError::new(
            ChronicleErrorCode::FieldTooLong,
            format!("{place} is {} bytes, limit {limit}", text.len()),
        ));
    }
    for (finding, count) in scan(text).findings() {
        if !finding.is_hard() {
            continue;
        }
        let code = match finding {
            ImportFinding::ControlCharacter | ImportFinding::BidiControl => {
                ChronicleErrorCode::ControlCharacter
            }
            _ => ChronicleErrorCode::ForbiddenMarkup,
        };
        return Err(ChronicleError::new(
            code,
            format!("{place} carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// 一件已经发生过、且已校验的事。
///
/// 没有不经校验的构造函数，所以每一个存在的 `Fact` 都有非空白、有界的文本行——编年无需再
/// 复核，调用方也无法借一条事实把载荷偷偷塞进日度日志。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fact {
    tick: Tick,
    kind: FactKind,
    subject: EntityId,
    text: String,
}

impl Fact {
    /// 校验并构建一条事实。
    ///
    /// # Errors
    ///
    /// 当文本无法在 [`MAX_FACT_TEXT_BYTES`] 下通过 [`check_text`] 时，返回
    /// [`ChronicleErrorCode::EmptyText`]、[`ChronicleErrorCode::FieldTooLong`]、
    /// [`ChronicleErrorCode::ControlCharacter`] 或 [`ChronicleErrorCode::ForbiddenMarkup`]。
    pub fn new(
        tick: Tick,
        kind: FactKind,
        subject: EntityId,
        text: impl Into<String>,
    ) -> Result<Self, ChronicleError> {
        let text = text.into();
        check_text("fact text", &text, MAX_FACT_TEXT_BYTES)?;
        Ok(Self {
            tick,
            kind,
            subject,
            text,
        })
    }

    /// 发生所在的 tick。
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// 发生了哪类事情。
    #[must_use]
    pub const fn kind(&self) -> FactKind {
        self.kind
    }

    /// 发生在谁或什么身上。
    #[must_use]
    pub const fn subject(&self) -> EntityId {
        self.subject
    }

    /// 这一行文本。
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// 两条事实的规范顺序：先 kind，再 subject，最后 text。
fn canonical_order(left: &Fact, right: &Fact) -> Ordering {
    left.kind
        .cmp(&right.kind)
        .then_with(|| left.subject.cmp(&right.subject))
        .then_with(|| left.text.cmp(&right.text))
}

/// 编年的一个 tick：该 tick 发生的一切事实，按规范顺序排列。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChronicleEntry {
    tick: Tick,
    facts: Vec<Fact>,
}

impl ChronicleEntry {
    /// 本条条目覆盖的 tick。
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// 事实，按规范顺序。
    #[must_use]
    pub fn facts(&self) -> &[Fact] {
        &self.facts
    }

    /// 该 tick 容纳的事实数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.facts.len()
    }

    /// 该 tick 是否不含事实。对已存储的条目永不为真。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.facts.is_empty()
    }

    /// 该 tick 中某一类事实的数量。
    #[must_use]
    pub fn count_of(&self, kind: FactKind) -> usize {
        self.facts.iter().filter(|fact| fact.kind == kind).count()
    }

    /// 该 tick 出现的主体，升序、去重。
    #[must_use]
    pub fn subjects(&self) -> Vec<EntityId> {
        let mut subjects: Vec<EntityId> = self.facts.iter().map(Fact::subject).collect();
        subjects.sort_unstable();
        subjects.dedup();
        subjects
    }
}

/// 一个半开的 tick 窗口：`from <= tick < to`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChronicleWindow {
    from: Tick,
    to: Tick,
}

impl ChronicleWindow {
    /// 构建一个窗口。
    ///
    /// # Errors
    ///
    /// 当 `to` 早于 `from` 时返回 [`ChronicleErrorCode::BackwardsWindow`]。空窗口
    /// （`from == to`）合法，不覆盖任何 tick。
    pub fn new(from: Tick, to: Tick) -> Result<Self, ChronicleError> {
        if to < from {
            return Err(ChronicleError::new(
                ChronicleErrorCode::BackwardsWindow,
                format!(
                    "window ends at {} before it starts at {}",
                    to.get(),
                    from.get()
                ),
            ));
        }
        Ok(Self { from, to })
    }

    /// 包含的起点。
    #[must_use]
    pub const fn from(&self) -> Tick {
        self.from
    }

    /// 不含的终点。
    #[must_use]
    pub const fn to(&self) -> Tick {
        self.to
    }

    /// `tick` 是否落在 `from <= tick < to` 内。
    #[must_use]
    pub fn contains(&self, tick: Tick) -> bool {
        self.from <= tick && tick < self.to
    }

    /// 窗口是否完全不覆盖任何 tick。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.from == self.to
    }
}

/// 编年某个窗口内装了什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChronicleSummary {
    /// 窗口内有条目的 tick 数。
    pub entries: usize,
    /// 窗口内的事实数。
    pub facts: usize,
    /// 各类事实的数量，按 [`FactKind::ALL`] 顺序（含零值）。
    pub by_kind: Vec<(FactKind, usize)>,
}

impl ChronicleSummary {
    /// 空无一物的摘要。
    #[must_use]
    pub fn empty() -> Self {
        Self {
            entries: 0,
            facts: 0,
            by_kind: FactKind::ALL.iter().map(|kind| (*kind, 0)).collect(),
        }
    }

    /// 窗口是否什么都没装。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries == 0
    }

    /// 窗口内某一类事实的数量。
    #[must_use]
    pub fn count_of(&self, kind: FactKind) -> usize {
        self.by_kind
            .iter()
            .find(|(other, _)| *other == kind)
            .map_or(0, |(_, count)| *count)
    }
}

impl Default for ChronicleSummary {
    fn default() -> Self {
        Self::empty()
    }
}

/// 一份有界的日度日志：每个 tick 一条条目，按 tick 顺序，针对一个主体或全部主体。
///
/// 用 [`DailyChronicle::new`]（全部主体）或 [`DailyChronicle::for_subject`]（一个 being，
/// 就像旧版按 being 缓冲那样）构建，然后用 [`DailyChronicle::record`] 记录陆续发生的事实。
/// 编年是一个普通值：调用方拥有它，并决定它存活多久。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DailyChronicle {
    subject: Option<EntityId>,
    entries: Vec<ChronicleEntry>,
    dropped: u64,
}

impl Default for DailyChronicle {
    fn default() -> Self {
        Self::new()
    }
}

impl DailyChronicle {
    /// 一个接受任意主体事实的空编年。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            subject: None,
            entries: Vec::new(),
            dropped: 0,
        }
    }

    /// 一个只接受关于 `subject` 事实的空编年。
    #[must_use]
    pub const fn for_subject(subject: EntityId) -> Self {
        Self {
            subject: Some(subject),
            entries: Vec::new(),
            dropped: 0,
        }
    }

    /// 本编年限制在的主体（若有）。
    #[must_use]
    pub const fn subject(&self) -> Option<EntityId> {
        self.subject
    }

    /// 全部条目，按 tick 升序。
    #[must_use]
    pub fn entries(&self) -> &[ChronicleEntry] {
        &self.entries
    }

    /// 编年容纳的 tick 数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 编年是否还什么都没有。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 为保持在 [`MAX_CHRONICLE_ENTRIES`] 之内而淘汰的条目数。
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// 某个 tick 的条目，前提是编年仍保有它。
    #[must_use]
    pub fn entry(&self, tick: Tick) -> Option<&ChronicleEntry> {
        self.entries
            .binary_search_by_key(&tick, ChronicleEntry::tick)
            .ok()
            .map(|index| &self.entries[index])
    }

    /// 记录一条事实。
    ///
    /// # Errors
    ///
    /// * 当编年只覆盖一个主体、而事实涉及另一主体时，返回 [`ChronicleErrorCode::WrongSubject`]
    ///   ——事实绝不重新归属。
    /// * 当该事实所在 tick 已容纳 [`MAX_FACTS_PER_ENTRY`] 条事实时，返回
    ///   [`ChronicleErrorCode::TooManyFacts`]。事实被拒绝，而不是与更旧的一条交换。
    ///
    /// 编年满时不会失败：它淘汰最早的 tick，在 [`Self::dropped`] 中计入损失，然后存储该事实。
    /// 被拒绝的事实不会改动编年。
    pub fn record(&mut self, fact: Fact) -> Result<(), ChronicleError> {
        let mismatch = self.subject.filter(|subject| *subject != fact.subject);
        if let Some(subject) = mismatch {
            return Err(ChronicleError::new(
                ChronicleErrorCode::WrongSubject,
                format!("fact is about {}, chronicle covers {subject}", fact.subject),
            ));
        }
        match self
            .entries
            .binary_search_by_key(&fact.tick, ChronicleEntry::tick)
        {
            Ok(index) => {
                let entry = &mut self.entries[index];
                if entry.facts.len() >= MAX_FACTS_PER_ENTRY {
                    return Err(ChronicleError::new(
                        ChronicleErrorCode::TooManyFacts,
                        format!(
                            "tick {} already holds {MAX_FACTS_PER_ENTRY} facts",
                            fact.tick.get()
                        ),
                    ));
                }
                let slot = entry.facts.partition_point(|existing| {
                    canonical_order(existing, &fact) != Ordering::Greater
                });
                entry.facts.insert(slot, fact);
            }
            Err(index) => {
                let mut insert_at = index;
                if self.entries.len() >= MAX_CHRONICLE_ENTRIES {
                    self.entries.remove(0);
                    self.dropped = self.dropped.saturating_add(1);
                    insert_at = insert_at.saturating_sub(1);
                }
                self.entries.insert(
                    insert_at,
                    ChronicleEntry {
                        tick: fact.tick,
                        facts: vec![fact],
                    },
                );
            }
        }
        Ok(())
    }

    /// 从任意顺序的事实切片构建一个编年。
    ///
    /// # Errors
    ///
    /// 按给定顺序处理切片时，[`Self::record`] 返回的第一个 [`ChronicleError`]
    /// ——这也正是调用方不应依赖 *哪一条* 事实被拒的原因：当切片含有不止一个冲突时，
    /// 输出是规范的，拒绝则按到达顺序。
    pub fn from_facts(facts: &[Fact]) -> Result<Self, ChronicleError> {
        let mut chronicle = Self::new();
        for fact in facts {
            chronicle.record(fact.clone())?;
        }
        Ok(chronicle)
    }

    /// 某个窗口内的条目，按 tick 升序。
    #[must_use]
    pub fn entries_in(&self, window: ChronicleWindow) -> Vec<&ChronicleEntry> {
        self.entries
            .iter()
            .filter(|entry| window.contains(entry.tick))
            .collect()
    }

    /// 报告某个窗口：多少个 tick、多少条事实，以及按类别拆分。
    #[must_use]
    pub fn summary_in(&self, window: ChronicleWindow) -> ChronicleSummary {
        let mut summary = ChronicleSummary::empty();
        for entry in &self.entries {
            if !window.contains(entry.tick) {
                continue;
            }
            summary.entries += 1;
            summary.facts += entry.len();
            for fact in &entry.facts {
                if let Some((_, count)) = summary
                    .by_kind
                    .iter_mut()
                    .find(|(kind, _)| *kind == fact.kind)
                {
                    *count += 1;
                }
            }
        }
        summary
    }
}
