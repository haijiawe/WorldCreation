//! 有界、确定性的记忆：agent 对目前为止这次运行的记忆。
//!
//! # 构造上即有界
//!
//! [`MemoryStore`] 至多保存 [`MEMORY_CAP`] 条记录，每条记录的文本至多
//! [`MEMORY_TEXT_MAX_BYTES`] 字节，因此整个存储有固定的上界。当它满时，
//! [`MemoryStore::push`] 会丢弃*最旧*的记录。淘汰不是规划器可以游说的策略：
//! 它只依赖插入顺序，这正是为什么无法通过喂给它更有趣的文本让满的存储增长。
//!
//! # 为什么 `sequence` 从不重复、也从不出现空洞
//!
//! 每条记录都会得到一个从 1 开始的 [`MemoryRecord::sequence`]，并在每次 push 时递增——
//! 包括那些触发了淘汰的 push。因此存储是一个在严格递增序列上的滑动窗口，
//! 一条写着"查询过 memory 57"的 trace 在 57 被淘汰之后依然无歧义。
//! 序列号不会被复用，所以"同一个数字出现两次"不可能指两条不同的记录。
//!
//! # 为什么截断落在字符边界上
//!
//! [`MemoryRecord::text`] 始终是合法的 UTF-8，因为存储按*字节截断，但绝不截在字符内部*：
//! 截断点会回退到最近的 [`str::is_char_boundary`]。朴素的 `&text[..512]`
//! 会在跨越边界的多字节字符上 panic（或者在 `unsafe` 下产出非法文本）；
//! 在这里，一个从字节 511 开始的 3 字节字符会被整体丢弃，
//! 记录的文本是 511 字节而不是 512 字节。
//!
//! # 摘要
//!
//! [`MemoryStore::digest`] 使用 BLAKE3——即本 crate 在 `crate::hash` 中的自有实现，与 trace
//! 所用的同一个——对契约 §8.3 冻结的规范编码求值：按插入顺序对每条记录依次拼接
//! `sequence`（u64 小端）、`tick`（u64 小端）、`kind`（一个字节）、
//! `text_len`（u32 小端）和文本字节。小端且带长度前缀，
//! 因此不存在两个不同的存储通过挪动边界编码成相同字节的可能。
//! 这就是规划器接收到的
//! [`PlanRequest::memory_digest`](crate::PlanRequest::memory_digest)：一个随记忆变化而变化的指纹，
//! 而无需把记录本身交给规划器。
//!
//! # 不做持久化
//!
//! 这里不触碰任何文件或数据库；本 crate 是 `io_free`。记忆的加载与保存
//! 属于 `app-api`，它拥有 IO（以及 agent 数据库）；反思/自我改进
//! （CAP-119）是后续切片。

use std::collections::VecDeque;

use world_domain::Tick;

/// 一个存储保留多少条记录。当一次 push 会超过此值时，最旧的记录被丢弃。
pub const MEMORY_CAP: usize = 64;

/// 一条记录的文本保留多少字节。更长的文本会在字符边界上截断。
pub const MEMORY_TEXT_MAX_BYTES: usize = 512;

/// 记录属于哪种记忆。kind 是摘要的一部分，所以给记录重新贴标签
/// 是内容变更，而非外观变更。
///
/// 数值编码已冻结：它们正是 [`MemoryStore::digest`] 编码的内容，改动其一
/// 会悄无声息地让所有此前计算并留存下来的摘要失效。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemoryKind {
    /// agent 看到发生的事情。
    Observation,
    /// agent 做出的选择，以及（在别处记录的）理由。
    Decision,
    /// agent 收到的拒绝。记在案上，好让同一个计划不会盲目重试。
    Denial,
    /// 给 agent 的指导。
    Advice,
    /// agent 自己对本次运行情况的记录。
    Reflection,
}

impl MemoryKind {
    /// 所有 kind，按冻结的编码顺序排列。
    pub const ALL: [Self; 5] = [
        Self::Observation,
        Self::Decision,
        Self::Denial,
        Self::Advice,
        Self::Reflection,
    ];

    /// [`MemoryStore::digest`] 所用的冻结单字节编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Observation => 1,
            Self::Decision => 2,
            Self::Denial => 3,
            Self::Advice => 4,
            Self::Reflection => 5,
        }
    }

    /// 一个稳定的小写名字，用于诊断以及在本 crate 之外的存储。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Observation => "observation",
            Self::Decision => "decision",
            Self::Denial => "denial",
            Self::Advice => "advice",
            Self::Reflection => "reflection",
        }
    }
}

/// 一条记忆，按存储时的样子。
///
/// 契约冻结了这四个字段（契约 §8.2）。`text` 是*存储后*的文本：
/// 已在字符边界上截断到 [`MEMORY_TEXT_MAX_BYTES`]，绝不是调用方的完整输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryRecord {
    /// 单调递增，从 1 开始。永不复用，即便在被淘汰之后。
    pub sequence: u64,
    /// 记录被 push 时所在的 tick。取自调用方；本 crate 没有时钟。
    pub tick: Tick,
    /// 这是哪种记忆。
    pub kind: MemoryKind,
    /// 记录的文本，至多 [`MEMORY_TEXT_MAX_BYTES`] 字节，始终是合法 UTF-8。
    pub text: String,
}

/// 一个有界、淘汰行为确定的记忆环。
///
/// 记录按插入顺序存放在 [`VecDeque`] 中，因此"最旧"与"最新"仅由
/// push 顺序决定——绝不依赖哈希表的遍历顺序，也绝不靠比较文本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryStore {
    records: VecDeque<MemoryRecord>,
    next_sequence: u64,
}

impl MemoryStore {
    /// 一个空存储。第一条被 push 的记录得到序列 1。
    #[must_use]
    pub fn new() -> Self {
        Self {
            records: VecDeque::new(),
            next_sequence: 1,
        }
    }

    /// 已存储多少条记录，`0..=MEMORY_CAP`。
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// 存储是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// 记录一条记忆，并返回实际存储内容的副本。
    ///
    /// `text` 会在字符边界上截断到 [`MEMORY_TEXT_MAX_BYTES`]；返回的记录就是截断后的那条，
    /// 因此调用方可以准确看到保留了什么。如果存储已达到 [`MEMORY_CAP`]，
    /// 会先丢弃最旧的记录。丢弃和 sequence 递增在每次 push 时都会发生，
    /// 所以 `sequence` 严格递增且没有空洞。
    pub fn push(&mut self, tick: Tick, kind: MemoryKind, text: &str) -> MemoryRecord {
        let record = MemoryRecord {
            sequence: self.next_sequence,
            tick,
            kind,
            text: truncate_on_char_boundary(text, MEMORY_TEXT_MAX_BYTES).to_owned(),
        };
        self.next_sequence = self.next_sequence.saturating_add(1);
        if self.records.len() == MEMORY_CAP {
            self.records.pop_front();
        }
        self.records.push_back(record.clone());
        record
    }

    /// 匹配 `kind` 的最新记录（`None` 匹配所有 kind），最新的在前，至多
    /// `limit` 条。
    ///
    /// 顺序是插入顺序的逆序，所以第一个元素始终是匹配的最近记录。
    /// `limit == 0` 返回空向量。
    #[must_use]
    pub fn recent(&self, kind: Option<MemoryKind>, limit: usize) -> Vec<&MemoryRecord> {
        self.records
            .iter()
            .rev()
            .filter(|record| kind.is_none_or(|wanted| record.kind == wanted))
            .take(limit)
            .collect()
    }

    /// 所有已存储内容的摘要，用于 [`PlanRequest::memory_digest`](crate::PlanRequest::memory_digest)。
    ///
    /// 编码方式见模块文档。两个以相同顺序持有相同记录的存储会得到相同的摘要；
    /// 改动任何记录的 text、kind 或 tick，或淘汰一条记录，都会改变摘要。
    /// 空存储有它自己固定的摘要（零字节的哈希），因此"没有记忆"
    /// 与"恰好为空的记忆"是可区分的。
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        let mut encoded =
            Vec::with_capacity(self.records.len() * (8 + 8 + 1 + 4 + MEMORY_TEXT_MAX_BYTES));
        for record in &self.records {
            encoded.extend_from_slice(&record.sequence.to_le_bytes());
            encoded.extend_from_slice(&record.tick.get().to_le_bytes());
            encoded.push(record.kind.code());
            let text_len = u32::try_from(record.text.len()).unwrap_or(u32::MAX);
            encoded.extend_from_slice(&text_len.to_le_bytes());
            encoded.extend_from_slice(record.text.as_bytes());
        }
        crate::hash::hash(&encoded)
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new()
    }
}

/// `text`，截断到至多 `max_bytes` 字节，且不切断字符。
///
/// 当 `text` 本就放得下时原样返回。否则从 `max_bytes` 处开始切，
/// 并回退到最近的字符边界，最多可能提前三个字节。
fn truncate_on_char_boundary(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
