//! 审计轨迹：按顺序记录每个会话事件，以及对其计算的摘要。
//!
//! # 轨迹的用途
//!
//! `docs/08-security-capabilities.md` §8 要求：权限授予、审批、工具调用
//! 与安全拒绝都必须被记录，记录不得被 agent 编辑，并且
//! 必须带有 `who/what/world/tick/result`。本模块就是 agent 边界的这份记录。
//! 它是仅追加的：[`TraceLog`] 没有删除或编辑方法，唯一的
//! 写入者是运行时。
//!
//! # 摘要是篡改*证据*，而非篡改*证明*
//!
//! [`trace_hash`] 是对事件的规范字节编码计算的 BLAKE3。只有当预期摘要被记录在
//! 编辑者无法触及的地方时——后续切片会把它写入运行记录——它才能检测出被编辑
//! 或被重排的日志。它不是签名，读者不得
//! 把匹配的摘要当作真实性证明。但它*足以*在测试中钉住审计格式：
//! 对序号、tick、类型或详情的任何改动都会改变摘要，这正是
//! "每次拒绝都有轨迹"可被机械测试的原因。
//!
//! # 编码
//!
//! ```text
//! tag     = b"wc.agent-runtime.trace.v1"
//! header  = u64 LE 事件数量
//! event   = u64 LE 序号
//!           u64 LE tick
//!           u8     类型代码（1..=7，绝不重新编号）
//!           u32 LE 详情字节长度
//!           detail UTF-8 字节
//! ```
//!
//! 每个字段要么定宽，要么带长度前缀，因此任何详情字符串都无法被构造得
//! 看起来像后续事件。标签带版本号，因为改动此格式会改变每个
//! 摘要：v2 必须是新标签，而不是悄悄修改。

use core::fmt;

use serde::{Deserialize, Serialize};
use world_domain::Tick;

use crate::hash;

/// 单个轨迹详情的最大字节长度。
///
/// 详情由经过校验的名称、tick 和简短原因构建。设置该上界是为了让
/// 恶意参数无法撑大日志：运行时直接截断，而不信任其
/// 调用者会保持简短。
pub const MAX_TRACE_DETAIL_BYTES: usize = 512;

/// 标记编码版本。改动编码需要新标签。
pub const TRACE_ENCODING_TAG: &[u8] = b"wc.agent-runtime.trace.v1";

/// 发生了什么。契约 §4 中冻结的集合——七个变体，不多不少。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceKind {
    /// 一个会话被打开。
    SessionOpened,
    /// 一条消息被追加到会话。
    MessageAppended,
    /// 一次工具调用被允许并派发。
    ToolCalled,
    /// 一次工具调用被拒绝。每次拒绝都会追加一条此类记录。
    ToolDenied,
    /// 为一个会话授予了审批。
    ApprovalGranted,
    /// 发现审批已过期。紧挨在对应的 `ToolDenied` 之前追加。
    ApprovalExpired,
    /// 一个会话被关闭。
    SessionClosed,
}

impl TraceKind {
    /// 每个变体，按编码顺序排列。
    pub const ALL: [Self; 7] = [
        Self::SessionOpened,
        Self::MessageAppended,
        Self::ToolCalled,
        Self::ToolDenied,
        Self::ApprovalGranted,
        Self::ApprovalExpired,
        Self::SessionClosed,
    ];

    /// 诊断中使用的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SessionOpened => "session_opened",
            Self::MessageAppended => "message_appended",
            Self::ToolCalled => "tool_called",
            Self::ToolDenied => "tool_denied",
            Self::ApprovalGranted => "approval_granted",
            Self::ApprovalExpired => "approval_expired",
            Self::SessionClosed => "session_closed",
        }
    }

    /// 写入规范编码的字节。已冻结：重新编号会改变每个摘要。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::SessionOpened => 1,
            Self::MessageAppended => 2,
            Self::ToolCalled => 3,
            Self::ToolDenied => 4,
            Self::ApprovalGranted => 5,
            Self::ApprovalExpired => 6,
            Self::SessionClosed => 7,
        }
    }
}

impl fmt::Display for TraceKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一条审计条目。字段是公开的，以便审计者能把转储当纯数据阅读。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceEvent {
    /// 在轨迹中的位置，从 0 开始每次加一。
    pub sequence: u64,
    /// 事件归属的 tick。
    pub tick: Tick,
    /// 发生了什么。
    pub kind: TraceKind,
    /// 有界的、日志安全的描述：只含标识符、数字和简短原因。
    pub detail: String,
}

/// 轨迹的规范字节编码。公开是为了让审计者无需
/// 重新实现本 crate 就能重新推导摘要。
#[must_use]
pub fn encode_trace(events: &[TraceEvent]) -> Vec<u8> {
    let mut out =
        Vec::with_capacity(TRACE_ENCODING_TAG.len() + 8 + events.len() * (8 + 8 + 1 + 4 + 32));
    out.extend_from_slice(TRACE_ENCODING_TAG);
    out.extend_from_slice(&(events.len() as u64).to_le_bytes());
    for event in events {
        out.extend_from_slice(&event.sequence.to_le_bytes());
        out.extend_from_slice(&event.tick.get().to_le_bytes());
        out.push(event.kind.code());
        let detail = event.detail.as_bytes();
        out.extend_from_slice(&(detail.len() as u32).to_le_bytes());
        out.extend_from_slice(detail);
    }
    out
}

/// 对 [`encode_trace`] 计算的 BLAKE3。
///
/// 契约 §4 中冻结的签名。对序号、tick、类型或详情的任何改动都会改变
/// 摘要；这正是安全测试所钉住的属性。
#[must_use]
pub fn trace_hash(events: &[TraceEvent]) -> [u8; 32] {
    hash::hash(&encode_trace(events))
}

/// 仅追加的轨迹，带无间隙的序号分配。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TraceLog {
    events: Vec<TraceEvent>,
}

impl TraceLog {
    /// 一条空轨迹。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加一个事件并返回它获得的序号。
    ///
    /// 序号由日志长度推导，因此按构造即单调且无间隙
    /// ——不存在会被调用者弄错的、由外部提供的序号。详情在存储前会被
    /// 规范化（移除控制字符、限制长度）。
    pub(crate) fn push(&mut self, tick: Tick, kind: TraceKind, detail: impl Into<String>) -> u64 {
        let sequence = self.events.len() as u64;
        self.events.push(TraceEvent {
            sequence,
            tick,
            kind,
            detail: normalise_detail(detail.into()),
        });
        sequence
    }

    /// 按顺序排列的事件。
    #[must_use]
    pub fn events(&self) -> &[TraceEvent] {
        &self.events
    }

    /// 截至目前已记录全部内容的摘要。
    #[must_use]
    pub fn hash(&self) -> [u8; 32] {
        trace_hash(&self.events)
    }

    /// 已记录的事件数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// 是否什么都没记录。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// 最近的一个事件。
    #[must_use]
    pub fn last(&self) -> Option<&TraceEvent> {
        self.events.last()
    }

    /// 某一类型的事件已记录了多少。
    #[must_use]
    pub fn count_of(&self, kind: TraceKind) -> usize {
        self.events
            .iter()
            .filter(|event| event.kind == kind)
            .count()
    }
}

/// 让详情对日志安全：控制字符变为空格，过长的文本用一个
/// 可见标记截断。
fn normalise_detail(detail: String) -> String {
    let mut safe = String::with_capacity(detail.len().min(MAX_TRACE_DETAIL_BYTES));
    for character in detail.chars() {
        if safe.len() >= MAX_TRACE_DETAIL_BYTES {
            break;
        }
        safe.push(if character.is_control() {
            ' '
        } else {
            character
        });
    }
    if safe.len() > detail.len().min(MAX_TRACE_DETAIL_BYTES) {
        safe.truncate(MAX_TRACE_DETAIL_BYTES);
    }
    // 在字符边界上截断：上面的 `truncate` 只有在输入是多字节时才会落在字符中间，
    // 那种情况下就回退到上一个边界。
    while !safe.is_char_boundary(safe.len()) {
        safe.pop();
    }
    if detail.chars().count() > safe.chars().count() {
        safe.push_str("...");
    }
    safe
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(sequence: u64, tick: u64, kind: TraceKind, detail: &str) -> TraceEvent {
        TraceEvent {
            sequence,
            tick: Tick::new(tick),
            kind,
            detail: detail.to_owned(),
        }
    }

    #[test]
    fn there_are_exactly_seven_kinds_with_distinct_frozen_codes() {
        assert_eq!(TraceKind::ALL.len(), 7);
        let mut codes: Vec<u8> = TraceKind::ALL.iter().map(|kind| kind.code()).collect();
        codes.sort_unstable();
        assert_eq!(codes, vec![1, 2, 3, 4, 5, 6, 7], "codes are 1..=7, no gaps");
        let names: std::collections::BTreeSet<&str> =
            TraceKind::ALL.iter().map(|kind| kind.as_str()).collect();
        assert_eq!(names.len(), 7);
    }

    #[test]
    fn push_assigns_gapless_monotonic_sequences_and_changes_the_hash() {
        let mut log = TraceLog::new();
        assert!(log.is_empty());
        let empty_hash = log.hash();
        let mut previous = empty_hash;
        for expected in 0..5u64 {
            let sequence = log.push(
                Tick::new(expected),
                TraceKind::MessageAppended,
                format!("sequence={expected}"),
            );
            assert_eq!(sequence, expected);
            let hash = log.hash();
            assert_ne!(hash, previous, "each appended event must change the digest");
            previous = hash;
        }
        assert_eq!(
            log.events()
                .iter()
                .map(|event| event.sequence)
                .collect::<Vec<_>>(),
            (0..5u64).collect::<Vec<_>>()
        );
        assert_eq!(log.len(), 5);
        assert_eq!(log.count_of(TraceKind::MessageAppended), 5);
        assert_eq!(log.last().map(|event| event.sequence), Some(4));
    }

    #[test]
    fn the_digest_depends_on_the_kind() {
        // 这正是变异 (c) 所破坏的性质：如果编码忽略 `kind`，这两条
        // 轨迹会得到相同的哈希，所有"拒绝是可区分的"论断都会失效。
        let first = vec![event(0, 3, TraceKind::ToolCalled, "session=a tool=echo")];
        let second = vec![event(0, 3, TraceKind::ToolDenied, "session=a tool=echo")];
        assert_ne!(
            trace_hash(&first),
            trace_hash(&second),
            "an allowed call and a denied call must not hash alike"
        );
    }

    #[test]
    fn the_digest_depends_on_every_field() {
        let base = vec![
            event(0, 3, TraceKind::SessionOpened, "session=a"),
            event(1, 3, TraceKind::ToolCalled, "session=a tool=echo"),
        ];
        let base_hash = trace_hash(&base);

        let mut other_sequence = base.clone();
        other_sequence[1].sequence = 2;
        assert_ne!(
            base_hash,
            trace_hash(&other_sequence),
            "sequence is encoded"
        );

        let mut other_tick = base.clone();
        other_tick[0].tick = Tick::new(4);
        assert_ne!(base_hash, trace_hash(&other_tick), "tick is encoded");

        let mut other_detail = base.clone();
        other_detail[0].detail.push('x');
        assert_ne!(base_hash, trace_hash(&other_detail), "detail is encoded");

        let mut other_kind = base.clone();
        other_kind[0].kind = TraceKind::SessionClosed;
        assert_ne!(base_hash, trace_hash(&other_kind), "kind is encoded");
    }

    #[test]
    fn the_digest_is_order_sensitive_and_length_sensitive() {
        let first = event(0, 1, TraceKind::ToolDenied, "a");
        let second = event(1, 2, TraceKind::ToolDenied, "b");
        let forward = vec![first.clone(), second.clone()];
        let backward = vec![second, first];
        assert_ne!(trace_hash(&forward), trace_hash(&backward), "order matters");
        assert_ne!(
            trace_hash(&forward[..1]),
            trace_hash(&forward),
            "truncating the log matters"
        );
        assert_eq!(trace_hash(&[]), trace_hash(&[]), "hashing is deterministic");
        assert_eq!(trace_hash(&[]).len(), 32);
    }

    #[test]
    fn encoding_starts_with_the_version_tag_and_a_count() {
        let encoded = encode_trace(&[event(0, 3, TraceKind::ToolDenied, "reason=x")]);
        assert!(encoded.starts_with(TRACE_ENCODING_TAG));
        let count_start = TRACE_ENCODING_TAG.len();
        let count = u64::from_le_bytes(
            encoded[count_start..count_start + 8]
                .try_into()
                .expect("eight bytes"),
        );
        assert_eq!(count, 1);
        assert_eq!(
            encoded[count_start + 8 + 8 + 8],
            TraceKind::ToolDenied.code()
        );
    }

    #[test]
    fn details_are_bounded_and_cannot_inject_control_characters() {
        let mut log = TraceLog::new();
        log.push(
            Tick::ZERO,
            TraceKind::ToolDenied,
            format!("line one\nline two\t{}", "x".repeat(5000)),
        );
        let detail = &log.events()[0].detail;
        assert!(
            detail.len() <= MAX_TRACE_DETAIL_BYTES + 3,
            "length is {}",
            detail.len()
        );
        assert!(!detail.contains('\n'), "newlines must be neutralised");
        assert!(!detail.contains('\t'));
        assert!(detail.ends_with("..."), "truncation is visible: {detail}");
    }

    #[test]
    fn short_details_are_kept_verbatim() {
        let mut log = TraceLog::new();
        log.push(Tick::ZERO, TraceKind::SessionOpened, "session=run_1");
        assert_eq!(log.events()[0].detail, "session=run_1");
    }

    #[test]
    fn truncation_never_splits_a_character() {
        let mut log = TraceLog::new();
        // 四字节字符：按字节在 512 处截断会落在字符中间。
        log.push(Tick::ZERO, TraceKind::MessageAppended, "𐐷".repeat(400));
        let detail = &log.events()[0].detail;
        assert!(detail.is_char_boundary(detail.len()));
        assert!(detail.len() <= MAX_TRACE_DETAIL_BYTES + 3);
    }
}
