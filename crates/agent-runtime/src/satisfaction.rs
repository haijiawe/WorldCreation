//! 用户满意度反馈及其窗口化统计：CAP-118 的纯逻辑
//!（`用户满意度反馈与统计`，agent 侧）。
//!
//! # 本模块是什么
//!
//! [`SatisfactionEntry`] 表示用户给出的一次评分，外加可选评论，以及调用方
//! 观察到该评分时的 tick。[`SatisfactionLog`] 是有界存储，
//! [`SatisfactionLog::stats_in`] 是覆盖它的窗口化报告：`count`、以千分之一评分点
//! 为单位的均值、最近秩 `p50`/`p90`、`min`/`max` 以及五桶直方图。
//!
//! 旧实现是一个 HTTP 路由（`api/routers/satisfaction.ts`）：POST 负责校验并
//! 存储，GET 按 `hours` 窗口过滤并求平均。只有决策部分迁移到这里。
//! 请求行、JSON 请求体和进程生命周期内的存储仍留在调用方。
//!
//! # 唯一规则：本模块负责决策，调用方负责执行
//!
//! `agent-runtime` 是 `io_free` 的（见 `docs/dependency-rules.json`），因此这里不读取时钟、
//! 不打开文件、不监听套接字、不读取环境变量。这是边界，而非
//! 缺陷：
//!
//! * **时间是参数。** 一条记录携带调用方观察到的 [`Tick`]；窗口是调用方选定的两个
//!   tick。本模块从不询问现在是什么时间，因此用相同 tick 重放的存储
//!   会永远产出相同的报告。
//! * **存储是参数。** [`SatisfactionLog`] 是一个普通值，由调用方拥有、可按需保留
//!   任意长时间并可替换。没有全局存储，也没有锁。
//! * **传输是调用方的职责。** 解析请求、选择状态码以及渲染
//!   报告都属于 `app-api`。
//!
//! # 校验是一道封闭的门
//!
//! 每一次拒绝都是 [`SatisfactionErrorCode`] 的一个变体（共 8 个码），每个都有稳定的
//! 拼写，检查按固定顺序执行：先是评分（必填字段），再
//! 是会话标识符，最后是评论。同时提交两个问题的调用方只会
//! 知道第一个，这正是让该顺序在测试中可观测的原因。
//!
//! 旧路由会*强制转换*（用 `Math.max`/`Math.min` 把评分夹到 `1..=5`，并把评论截断到 200
//! 个字符），而本模块选择*拒绝*。静默强制转换会改写用户所说的内容，
//! 让坏客户端看起来像好客户端；而 [`SatisfactionErrorCode::RatingOutOfRange`]
//! 或 [`SatisfactionErrorCode::FieldTooLong`] 会确切告诉调用方该修什么。
//!
//! # 有界存储
//!
//! 最多保留 [`MAX_SATISFACTION_ENTRIES`] 条记录——与旧路由使用的数字相同
//!（`SATISFACTION_MAX_ENTRIES = 10_000`）。存储已满时，[`SatisfactionLog::record`]
//! 会淘汰*最早插入*的记录并计入 [`SatisfactionLog::dropped`]，因此界限
//! 落在内存上，而非"发生了多少事"上。淘汰按插入顺序，而非
//! tick 顺序：存储从不重排它收到的内容。
//!
//! 从字节读回的日志无法淘汰任何东西（淘汰是一种记录动作），因此
//! 反序列化会拒绝已经突破界限的载荷，而不是悄悄把它缩小：
//! 这就是 [`SatisfactionErrorCode::TooManyEntries`]。
//!
//! # 确定性
//!
//! 统计是对已存记录的一次遍历，累加进一个固定的
//! `[u32; RATING_BUCKETS]` 直方图。没有排序、没有哈希表、没有浮点数，也不遍历
//! 任何顺序未指定的东西，因此具有相同记录的两个日志报告相同的值——
//! 百分位由最近秩定义，而不是由插值的库调用定义。
//!
//! # 有意留下的空白（已记录，而非隐藏）
//!
//! * **没有墙钟。**“最近 168 小时”是调用方把小时换算成 [`Tick`]
//!   窗口；本模块只认识 tick。
//! * **没有持久化，也没有锁。** 存储是一个值；保留它、共享它以及把它写下来
//!   都是调用方的决定。
//! * **不拒绝自由文本。** 评论是用户散文，因此只做长度限制并检查控制字符，
//!   不检查标记：crate 把文本渲染为文本。

use std::fmt;

use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::importer::{ImportFinding, scan};

/// 一个 [`SatisfactionLog`] 在淘汰最旧记录之前最多保留的条目数。
pub const MAX_SATISFACTION_ENTRIES: usize = 10_000;

/// 会话标识符的最大长度，单位字节。
pub const MAX_SATISFACTION_SESSION_BYTES: usize = 64;

/// 保留评论的最大长度，单位字节。
pub const MAX_SATISFACTION_COMMENT_BYTES: usize = 200;

/// 接受的最低评分。
pub const RATING_MIN: u8 = 1;

/// 接受的最高评分。
pub const RATING_MAX: u8 = 5;

/// 直方图有多少个桶：每个可接受评分一个。
pub const RATING_BUCKETS: usize = 5;

/// 每个可接受评分，按升序排列，因此 `RATINGS[i]` 就是评分 `i + 1`。
const RATINGS: [Rating; RATING_BUCKETS] = [
    Rating(RATING_MIN),
    Rating(2),
    Rating(3),
    Rating(4),
    Rating(RATING_MAX),
];

/// 一个已校验的评分：取值在 `RATING_MIN..=RATING_MAX` 内的整数。
///
/// 没有不做检查的构造函数，反序列化也运行同样的检查（`try_from`），因此
/// 存在的每个 `Rating` 值都在范围内，统计永远无需再检查一个。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Rating(u8);

impl Rating {
    /// 接受的最低评分。
    pub const MIN: Self = Self(RATING_MIN);

    /// 接受的最高评分。
    pub const MAX: Self = Self(RATING_MAX);

    /// 校验并包装一个评分。
    ///
    /// # 错误
    ///
    /// 当 `value` 超出 `RATING_MIN..=RATING_MAX` 时，返回
    /// [`SatisfactionErrorCode::RatingOutOfRange`]。
    pub fn new(value: u8) -> Result<Self, SatisfactionError> {
        if !(RATING_MIN..=RATING_MAX).contains(&value) {
            return Err(SatisfactionError::new(
                SatisfactionErrorCode::RatingOutOfRange,
                format!("rating is {value}, accepted range is {RATING_MIN}..={RATING_MAX}"),
            ));
        }
        Ok(Self(value))
    }

    /// 评分对应的数字。
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// 该评分落入的、从零开始的直方图桶。
    #[must_use]
    fn bucket(self) -> usize {
        usize::from(self.0) - usize::from(RATING_MIN)
    }
}

impl TryFrom<u8> for Rating {
    type Error = SatisfactionError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Rating> for u8 {
    fn from(rating: Rating) -> Self {
        rating.0
    }
}

/// 满意度失败的封闭集合。
///
/// 每个变体都有稳定的拼写（[`Self::as_str`]），因此报告、审计过滤器和测试
/// 断言都能指称同一个失败，这里没有任何自由文本消息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SatisfactionErrorCode {
    /// 评分缺失。它是唯一的必填字段。
    MissingRating,
    /// 评分超出 `RATING_MIN..=RATING_MAX`。
    RatingOutOfRange,
    /// 会话标识符为空或只有空白。
    EmptySession,
    /// 某个文本字段超过其长度限制。
    FieldTooLong,
    /// 某个文本字段携带控制字符或双向覆盖符。
    ControlCharacter,
    /// 某个文本字段携带活动标记或可疑的 URI 形态。
    ForbiddenMarkup,
    /// 统计窗口的结束早于开始。
    BackwardsWindow,
    /// 已存储的日志包含超过 [`MAX_SATISFACTION_ENTRIES`] 条记录。
    TooManyEntries,
}

impl SatisfactionErrorCode {
    /// 每个变体，按声明顺序。
    pub const ALL: [Self; 8] = [
        Self::MissingRating,
        Self::RatingOutOfRange,
        Self::EmptySession,
        Self::FieldTooLong,
        Self::ControlCharacter,
        Self::ForbiddenMarkup,
        Self::BackwardsWindow,
        Self::TooManyEntries,
    ];

    /// 存入报告并展示在 UI 中的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingRating => "satisfaction_missing_rating",
            Self::RatingOutOfRange => "satisfaction_rating_out_of_range",
            Self::EmptySession => "satisfaction_empty_session",
            Self::FieldTooLong => "satisfaction_field_too_long",
            Self::ControlCharacter => "satisfaction_control_character",
            Self::ForbiddenMarkup => "satisfaction_forbidden_markup",
            Self::BackwardsWindow => "satisfaction_backwards_window",
            Self::TooManyEntries => "satisfaction_too_many_entries",
        }
    }
}

impl fmt::Display for SatisfactionErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一次满意度失败：一个封闭的错误码和一个有界的细节。
///
/// 细节只指明字段和计数——绝不包含出错的载荷。把评论回显进
/// 错误消息，就是让校验报告变成用户文本在日志文件里的副本的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SatisfactionError {
    code: SatisfactionErrorCode,
    detail: String,
}

impl SatisfactionError {
    /// 保留细节的最大长度，单位字节。
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// 构造一个错误，在字符边界处截断细节。
    #[must_use]
    pub fn new(code: SatisfactionErrorCode, detail: impl Into<String>) -> Self {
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
    pub const fn code(&self) -> SatisfactionErrorCode {
        self.code
    }

    /// 细节。
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for SatisfactionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for SatisfactionError {}

/// 依据字节上限与 crate 的硬性导入检查结果校验一个自由文本字段。
///
/// `allow_blank` 用以区分承载含义的字段（会话 id）和允许为空的字段
///（没人写的评论）。
fn check_text(
    place: &str,
    text: &str,
    limit: usize,
    allow_blank: bool,
) -> Result<(), SatisfactionError> {
    if !allow_blank && text.trim().is_empty() {
        return Err(SatisfactionError::new(
            SatisfactionErrorCode::EmptySession,
            format!("{place} is empty"),
        ));
    }
    if text.len() > limit {
        return Err(SatisfactionError::new(
            SatisfactionErrorCode::FieldTooLong,
            format!("{place} is {} bytes, limit {limit}", text.len()),
        ));
    }
    for (finding, count) in scan(text).findings() {
        if !finding.is_hard() {
            continue;
        }
        let code = match finding {
            ImportFinding::ControlCharacter | ImportFinding::BidiControl => {
                SatisfactionErrorCode::ControlCharacter
            }
            _ => SatisfactionErrorCode::ForbiddenMarkup,
        };
        return Err(SatisfactionError::new(
            code,
            format!("{place} carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// 一条已记录的评分。
///
/// 字段是私有的，因为不变量才是重点：一个存在的值其评分必在范围内、
/// 文本必符合其界限，因此存储和报告永远无需再校验。
/// 反序列化经过同样的检查（`try_from`），因此手工编辑过、破坏
/// 界限的载荷会被拒绝，而不是存储。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SatisfactionEntryWire")]
pub struct SatisfactionEntry {
    tick: Tick,
    session: String,
    rating: Rating,
    comment: String,
}

impl SatisfactionEntry {
    /// 校验并构建一条记录。
    ///
    /// # 错误
    ///
    /// 检查按固定顺序执行，并在第一个失败处停止：
    ///
    /// 1. 评分——`rating` 为 `None` 时返回 [`SatisfactionErrorCode::MissingRating`]，随后是
    ///    [`SatisfactionErrorCode::RatingOutOfRange`]；
    /// 2. 会话 id——[`SatisfactionErrorCode::EmptySession`]、
    ///    [`SatisfactionErrorCode::FieldTooLong`]、[`SatisfactionErrorCode::ControlCharacter`] 或
    ///    [`SatisfactionErrorCode::ForbiddenMarkup`]；
    /// 3. 评论，使用同样的三个文本错误码，但允许为空。
    pub fn new(
        tick: Tick,
        session: impl Into<String>,
        rating: Option<u8>,
        comment: impl Into<String>,
    ) -> Result<Self, SatisfactionError> {
        let Some(rating) = rating else {
            return Err(SatisfactionError::new(
                SatisfactionErrorCode::MissingRating,
                "rating is required",
            ));
        };
        let rating = Rating::new(rating)?;
        let session = session.into();
        ensure_session(&session)?;
        let comment = comment.into();
        check_text("comment", &comment, MAX_SATISFACTION_COMMENT_BYTES, true)?;
        Ok(Self {
            tick,
            session,
            rating,
            comment,
        })
    }

    /// 调用方观察到该评分时的 tick。
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// 该评分来自的会话标识符。
    #[must_use]
    pub fn session(&self) -> &str {
        &self.session
    }

    /// 评分。
    #[must_use]
    pub const fn rating(&self) -> Rating {
        self.rating
    }

    /// 评论，可能为空。
    #[must_use]
    pub fn comment(&self) -> &str {
        &self.comment
    }
}

/// 校验一个会话标识符。
fn ensure_session(session: &str) -> Result<(), SatisfactionError> {
    check_text("session", session, MAX_SATISFACTION_SESSION_BYTES, false)
}

/// [`SatisfactionEntry`] 的持久化形态，读入时会重新校验。
#[derive(Deserialize)]
struct SatisfactionEntryWire {
    tick: Tick,
    session: String,
    rating: u8,
    comment: String,
}

impl TryFrom<SatisfactionEntryWire> for SatisfactionEntry {
    type Error = SatisfactionError;

    fn try_from(wire: SatisfactionEntryWire) -> Result<Self, Self::Error> {
        Self::new(wire.tick, wire.session, Some(wire.rating), wire.comment)
    }
}

/// 一个半开 tick 窗口：`from <= tick < to`。
///
/// 半开与 crate 其余部分（能力授予、审批）一致，并让相邻
/// 窗口无缝拼接，不会重复计入正好落在边界上的记录。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SatisfactionWindow {
    from: Tick,
    to: Tick,
}

impl SatisfactionWindow {
    /// 构建一个窗口。
    ///
    /// # 错误
    ///
    /// 当 `to` 早于 `from` 时返回 [`SatisfactionErrorCode::BackwardsWindow`]。空窗口
    ///（`from == to`）是合法的，报告零条记录。
    pub fn new(from: Tick, to: Tick) -> Result<Self, SatisfactionError> {
        if to < from {
            return Err(SatisfactionError::new(
                SatisfactionErrorCode::BackwardsWindow,
                format!(
                    "window ends at {} before it starts at {}",
                    to.get(),
                    from.get()
                ),
            ));
        }
        Ok(Self { from, to })
    }

    /// 含端起点。
    #[must_use]
    pub const fn from(&self) -> Tick {
        self.from
    }

    /// 排端终点。
    #[must_use]
    pub const fn to(&self) -> Tick {
        self.to
    }

    /// `tick` 是否落在 `from <= tick < to` 内。
    #[must_use]
    pub fn contains(&self, tick: Tick) -> bool {
        self.from <= tick && tick < self.to
    }

    /// 窗口是否根本不覆盖任何 tick。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.from == self.to
    }

    /// 窗口跨越多少个 tick。
    #[must_use]
    pub fn span(&self) -> u64 {
        self.to.get().saturating_sub(self.from.get())
    }
}

/// 一个窗口的报告。
///
/// 空窗口报告 `count == 0`、`mean_milli_rating == 0`、百分位为 `None` 以及
/// 全零直方图——与旧路由发送的形态（`{count: 0, avg_rating: 0}`）相同，只是用
/// 分布做了扩展，以便调用方无需自行重算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SatisfactionStats {
    /// 有多少条记录落在该窗口内。
    pub count: u32,
    /// 以千分之一评分点为单位的平均评分：`3500` 即 `3.5`。
    ///
    /// 使用整数除法，因此该值向零截断，绝非浮点数。
    pub mean_milli_rating: u32,
    /// 最近秩 50 分位，窗口为空时为 `None`。
    pub p50: Option<Rating>,
    /// 最近秩 90 分位，窗口为空时为 `None`。
    pub p90: Option<Rating>,
    /// 窗口内的最低评分，窗口为空时为 `None`。
    pub min: Option<Rating>,
    /// 窗口内的最高评分，窗口为空时为 `None`。
    pub max: Option<Rating>,
    /// 各评分分别有多少条记录，按 `rating - RATING_MIN` 索引。
    pub histogram: [u32; RATING_BUCKETS],
}

impl SatisfactionStats {
    /// 空无一物的窗口的报告。
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            count: 0,
            mean_milli_rating: 0,
            p50: None,
            p90: None,
            min: None,
            max: None,
            histogram: [0; RATING_BUCKETS],
        }
    }

    /// 窗口是否空无一物。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }
}

impl Default for SatisfactionStats {
    fn default() -> Self {
        Self::empty()
    }
}

/// 某个百分位的最近秩：`ceil(percentile * count / 100)`，夹取到 `1..=count`。
fn nearest_rank(count: u32, percentile: u32) -> u32 {
    let scaled = u64::from(percentile) * u64::from(count);
    let rank = scaled.div_ceil(100);
    let bounded = rank.clamp(1, u64::from(count));
    u32::try_from(bounded).unwrap_or(count)
}

/// `histogram` 在某百分位处的评分，其各桶已合计为 `count`。
fn percentile_of(histogram: &[u32; RATING_BUCKETS], count: u32, percentile: u32) -> Rating {
    let rank = nearest_rank(count, percentile);
    let mut seen: u32 = 0;
    for (bucket, hits) in histogram.iter().enumerate() {
        seen = seen.saturating_add(*hits);
        if seen >= rank {
            return RATINGS[bucket];
        }
    }
    Rating::MAX
}

/// 调用方记录的每一次评分的有界存储。
///
/// 一个普通值：由调用方拥有、决定其存活多久并可替换。记录超过
/// [`MAX_SATISFACTION_ENTRIES`] 时会淘汰，因此内存有界，淘汰次数
/// 在 [`Self::dropped`] 中可见，而非丢失。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SatisfactionLogWire")]
pub struct SatisfactionLog {
    entries: Vec<SatisfactionEntry>,
    dropped: u64,
}

impl SatisfactionLog {
    /// 一个空存储。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            dropped: 0,
        }
    }

    /// 按 [`SatisfactionEntry::new`] 的固定检查顺序校验并记录一次提交。
    ///
    /// # 错误
    ///
    /// [`SatisfactionEntry::new`] 产生的任意 [`SatisfactionError`]；被拒绝的提交
    /// 会让存储保持原样。
    pub fn submit(
        &mut self,
        tick: Tick,
        session: impl Into<String>,
        rating: Option<u8>,
        comment: impl Into<String>,
    ) -> Result<(), SatisfactionError> {
        let entry = SatisfactionEntry::new(tick, session, rating, comment)?;
        self.record(entry);
        Ok(())
    }

    /// 存储一条已校验的记录，存储满时淘汰最旧的记录。
    ///
    /// 淘汰按插入顺序：存储从不重排它收到的内容，因此一条到达时 tick
    /// 比邻居更旧的记录，仍按它到达的顺序离开。
    pub fn record(&mut self, entry: SatisfactionEntry) {
        if self.entries.len() >= MAX_SATISFACTION_ENTRIES {
            self.entries.remove(0);
            self.dropped = self.dropped.saturating_add(1);
        }
        self.entries.push(entry);
    }

    /// 每条已存记录，最早插入的在前。
    #[must_use]
    pub fn entries(&self) -> &[SatisfactionEntry] {
        &self.entries
    }

    /// 存储了多少条记录。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 是否什么都没存储。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 为保持在界限内而淘汰了多少条记录。
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// 最近存储的一条记录。
    #[must_use]
    pub fn last(&self) -> Option<&SatisfactionEntry> {
        self.entries.last()
    }

    /// 对一个 tick 窗口生成报告。
    ///
    /// 对已存记录的一次遍历，累加进一个固定直方图：没有排序、没有哈希表、
    /// 没有浮点数。开销与已存记录数成线性（最多 [`MAX_SATISFACTION_ENTRIES`]）。
    #[must_use]
    pub fn stats_in(&self, window: SatisfactionWindow) -> SatisfactionStats {
        let mut histogram = [0u32; RATING_BUCKETS];
        let mut count: u32 = 0;
        let mut sum: u64 = 0;
        for entry in &self.entries {
            if !window.contains(entry.tick) {
                continue;
            }
            let value = entry.rating.get();
            count = count.saturating_add(1);
            sum = sum.saturating_add(u64::from(value));
            histogram[entry.rating.bucket()] = histogram[entry.rating.bucket()].saturating_add(1);
        }
        if count == 0 {
            return SatisfactionStats::empty();
        }
        let mean_milli_rating = u32::try_from((sum * 1_000) / u64::from(count)).unwrap_or(0);
        let lowest = histogram.iter().position(|hits| *hits > 0);
        let highest = histogram.iter().rposition(|hits| *hits > 0);
        SatisfactionStats {
            count,
            mean_milli_rating,
            p50: Some(percentile_of(&histogram, count, 50)),
            p90: Some(percentile_of(&histogram, count, 90)),
            min: lowest.map(|bucket| RATINGS[bucket]),
            max: highest.map(|bucket| RATINGS[bucket]),
            histogram,
        }
    }
}

/// [`SatisfactionLog`] 的持久化形态，读入时会重新校验。
#[derive(Deserialize)]
struct SatisfactionLogWire {
    entries: Vec<SatisfactionEntry>,
    dropped: u64,
}

impl TryFrom<SatisfactionLogWire> for SatisfactionLog {
    type Error = SatisfactionError;

    fn try_from(wire: SatisfactionLogWire) -> Result<Self, Self::Error> {
        if wire.entries.len() > MAX_SATISFACTION_ENTRIES {
            return Err(SatisfactionError::new(
                SatisfactionErrorCode::TooManyEntries,
                format!(
                    "log holds {} entries, limit {MAX_SATISFACTION_ENTRIES}",
                    wire.entries.len()
                ),
            ));
        }
        Ok(Self {
            entries: wire.entries,
            dropped: wire.dropped,
        })
    }
}
