//! 覆盖度与缺口信号，被每个读模型共用。
//!
//! 折叠出的账本回答“发生了什么”。它无法回答“你全都看到了吗”，而
//! 对于建立在可裁剪日志上的读模型，第二个问题才是要紧的：一份
//! 空账本与一份未被读过的账本无从区分，除非视图明说。
//!
//! [`Coverage`] 就是这个答案。它按视图计算一次，用账本消费的同一份事件
//! 日志，并区分一个层能显得空的三种不同原因：
//!
//! * **什么都没发生**——日志里没有本层类型的事实，
//! * **历史被丢弃**——事件曾被提交，但已不在日志中，
//! * **事实不可读**——事实在那里，但它们的 payload 解不开。
//!
//! 对这五个层而言，第三种才是有意思的情形。每个 crate 账本都调用自己的
//! `from_event`，并悄悄丢掉 payload 过短或格式错误的事实，因此一个
//! 被截断的 payload 看起来与从未发生的事件一模一样。[`coverage_of`] 把
//! 同样的解码器再跑一遍并统计拒绝数，这正是为什么一个层如今可以
//! 报告“3 条事实，理解 2 条”，而不是假装全部到位。

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EventEnvelope;
use world_sim::retention::{Retention, retention_of};
use world_sim::state::WorldState;

/// 一个回答单条事实的 payload 是否可读的解码器。
///
/// 每个层都把 crate 自己的 `from_event` 放在此类型背后——读模型从不
/// 自行解析字节，因此 payload 布局的改动会同时破坏 crate 与视图，
/// 而不是让两者悄悄分道扬镳。
pub type FactDecoder = fn(&EventEnvelope) -> bool;

/// 读模型所折叠的一种事件类型，以及它有多少存活下来。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct KindCoverage {
    /// 稳定的事件类型，例如 `industry.workshop_founded`。
    pub kind: String,
    /// 内核分配给该类型的 retention 类别：`durable` 或 `derived`。
    pub retention: String,
    /// 日志中存在的该类型事实数。
    pub seen: u32,
    /// 该类型中 payload 被 crate 解码器接受的事实数。
    pub decoded: u32,
}

impl KindCoverage {
    /// 是否有该类型的某些事实在日志中却未能解码。
    #[must_use]
    pub fn has_undecodable(&self) -> bool {
        self.decoded < self.seen
    }

    /// retention 策略是否允许丢弃该类型。
    ///
    /// 在构建覆盖度时从 [`retention_of`] 读取并存储为 wire 字符串，因此
    /// 此处保持为一次比较，而不是第二次调用内核。
    #[must_use]
    pub fn is_prunable(&self) -> bool {
        self.retention == Retention::Derived.as_str()
    }
}

/// 读模型从事实日志中看到了什么，以及有什么它无法使用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Coverage {
    /// 此刻日志中的事件数。
    pub events_in_log: u32,
    /// 曾经提交过的事件数，取自叙事的下一序号。
    pub events_committed: u32,
    /// `events_committed - events_in_log`：日志已不再持有的历史。
    pub pruned_events: u32,
    /// 日志内序号跳过某个值的地方。
    ///
    /// 裁剪从前端移除，因此日志*内部*的跳号意味着别的什么，
    /// 而不是 retention 丢弃了事件；它会被报告出来，而不是被假定为不可能。
    pub interior_gaps: u32,
    /// 日志中仍最低的序号。
    pub first_sequence: Option<u32>,
    /// 日志中仍最高的序号。
    pub last_sequence: Option<u32>,
    /// 在日志中找到的本层类型的事实数。
    pub facts_matched: u32,
    /// 其中 payload 解码成功的事实数。
    pub facts_decoded: u32,
    /// 其中 payload 未能解码的事实数。
    pub undecodable_facts: u32,
    /// 按类型明细，依本层自身的类型顺序。
    pub kinds: Vec<KindCoverage>,
}

impl Coverage {
    /// 日志是否完全没有任何事件。
    #[must_use]
    pub fn is_empty_log(&self) -> bool {
        self.events_in_log == 0
    }

    /// 日志是否为空——*尽管*曾有事件被提交。
    ///
    /// 这是调用方绝不能读成“什么都没发生”的情形：该层有历史，
    /// 只是日志不再携带它。
    #[must_use]
    pub fn is_completely_pruned(&self) -> bool {
        self.events_in_log == 0 && self.events_committed > 0
    }

    /// 日志是否跳过了序号，且并非因前端被截断。
    #[must_use]
    pub fn has_interior_gaps(&self) -> bool {
        self.interior_gaps > 0
    }

    /// 该视图是否缺少本应展示的事实。
    ///
    /// 当 payload 被拒绝、当序号从日志中段缺失、或当已提交的事件
    /// 已不再留存于日志时，返回 true。三者对调用方意味着
    /// 同一件事：下方的记录并非全部故事。
    ///
    /// 注意，这些视图背后的五个层每个类型都是 `Durable`，因此
    /// [`world_sim::retention::prune`] 无法移除它们的事实。此处出现非零的
    /// `pruned_events` 就意味着日志按 retention 策略被重写，而这
    /// 正是视图绝不能糊过去的情形。
    #[must_use]
    pub fn view_is_missing_facts(&self) -> bool {
        self.undecodable_facts > 0 || self.pruned_events > 0 || self.interior_gaps > 0
    }

    /// 用一个词命名该层的状态，供宁愿按标签分支而不是
    /// 按三个布尔值分支的调用方使用。
    ///
    /// 顺序很重要：不可读的 payload 胜过被裁剪的日志，因为被裁剪的日志
    /// 丢失的是*历史*，而不可读的 payload 丢失的是*眼前这条事实*。
    /// `complete` 只在记录即为全部故事时才返回——它是唯一一个
    /// 与 [`Self::view_is_missing_facts`] 为 `false` 相一致的答案。
    #[must_use]
    pub fn verdict(&self) -> &'static str {
        if self.undecodable_facts > 0 {
            "payloads_unreadable"
        } else if self.pruned_events > 0 {
            "log_pruned"
        } else if self.interior_gaps > 0 {
            "log_gapped"
        } else if self.facts_matched == 0 {
            "no_facts_written"
        } else {
            "complete"
        }
    }
}

/// 衡量 `table`——该层的类型到解码器映射——在 `state` 的日志中发现了什么。
///
/// 该表同时充当类型清单，因此一个层新增事实类型时只需改一处切片，
/// 覆盖度便会跟随。
#[must_use]
pub fn coverage_of(state: &WorldState, table: &[(&'static str, FactDecoder)]) -> Coverage {
    let events = &state.narrative.events;
    let committed = state.narrative.next_sequence.get();

    let mut kinds: Vec<KindCoverage> = table
        .iter()
        .map(|(kind, _)| KindCoverage {
            kind: (*kind).to_owned(),
            retention: retention_of(kind).as_str().to_owned(),
            seen: 0,
            decoded: 0,
        })
        .collect();

    let mut interior_gaps: u32 = 0;
    let mut previous: Option<u32> = None;
    for event in events {
        let sequence = event.sequence().get();
        if previous.is_some_and(|prior| sequence != prior.saturating_add(1)) {
            interior_gaps = interior_gaps.saturating_add(1);
        }
        previous = Some(sequence);

        let Some(index) = table
            .iter()
            .position(|(kind, _)| *kind == event.kind().as_str())
        else {
            continue;
        };
        kinds[index].seen = kinds[index].seen.saturating_add(1);
        if (table[index].1)(event) {
            kinds[index].decoded = kinds[index].decoded.saturating_add(1);
        }
    }

    let events_in_log = u32::try_from(events.len()).unwrap_or(u32::MAX);
    let facts_matched: u32 = kinds.iter().map(|kind| kind.seen).sum();
    let facts_decoded: u32 = kinds.iter().map(|kind| kind.decoded).sum();

    Coverage {
        events_in_log,
        events_committed: committed,
        pruned_events: committed.saturating_sub(events_in_log),
        interior_gaps,
        first_sequence: events.first().map(|event| event.sequence().get()),
        last_sequence: events.last().map(|event| event.sequence().get()),
        facts_matched,
        facts_decoded,
        undecodable_facts: facts_matched.saturating_sub(facts_decoded),
        kinds,
    }
}
