//! stage 层的读取模型 —— 系统 35/36。
//!
//! 本层由两本账组成：[`AmbianceLedger`]（为一段时日的情绪上色的事实）
//! 与 [`AnchorLedger`]（命运锚点：一个 being 的故事注定要转折，随后要么
//! 了结、要么失效）。两者都按 `now` 折账，因为两者都是*窗口化*的：一条 ambiance
//! 事实只存活 [`AMBIANCE_WINDOW_DAYS`] 天，一个 anchor 只存活 [`ANCHOR_WINDOW_DAYS`] 天。视图
//! 因此报告它所折的日期，以及两个窗口的作用，这样调用方
//! 永远不必猜它预期中的事实为何缺席。
//!
//! # anchor 是代码胜过名称的唯一处
//!
//! [`AnchorKind`] 是一种带稳定线上代码、没有字符串形式的认知类型。与其
//! 在这里发明一套映射 —— 那会成为第二真相来源，一旦 crate 新增
//! 某种 kind 就会漂移 —— 视图暴露 `kind_code`，让 crate 成为唯一决定
//! 某种 kind 叫什么的地方。*cause* 确实有字符串形式，那才是 UI 显示的内容。

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::{EventEnvelope, Tick};
use world_sim::culture;
use world_sim::stage::ambiance::{self, AmbianceFact, EVENT_KIND_AMBIANCE};
use world_sim::stage::anchor::{
    self, AnchorFact, EVENT_KIND_ANCHOR_DUE, EVENT_KIND_ANCHOR_MISSED, EVENT_KIND_ANCHOR_RESOLVED,
};
use world_sim::stage::{AMBIANCE_WINDOW_DAYS, ANCHOR_WINDOW_DAYS};
use world_sim::state::WorldState;

use super::coverage::{Coverage, FactDecoder, coverage_of};
use super::display_name;

/// 一条 ambiance 事实，如同 UI 所显示的那样。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AmbianceRow {
    /// kind 的线上名称。
    pub kind: String,
    /// kind 的线上代码。
    pub kind_code: u8,
    /// 该 kind 所蕴含的照明，供需要它的渲染器使用。
    pub lighting: String,
    /// 以基点表示的权重。
    pub weight_bp: u16,
    /// 以基点表示的强度，按 crate 的换算方式。
    pub intensity_bp: i32,
    /// reason 的线上名称。
    pub reason: String,
    /// 登记它的那一天。
    pub day: u32,
    /// 它不再覆盖的那一天。
    pub expire_day: u32,
    /// 它是否仍在为视图所折的那一天上色。
    pub covers_today: bool,
}

/// 一个命运锚点，如同 UI 所显示的那样。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AnchorRow {
    /// 该锚点所指向的 being。
    pub subject: String,
    /// 该 being 的名字（当世界知道它时）。
    pub subject_name: Option<String>,
    /// anchor kind 的线上代码；代码与 kind 的映射由 crate 持有。
    pub kind_code: u8,
    /// cause 的线上名称。
    pub cause: String,
    /// cause 的标签，按 crate 的措辞。
    pub cause_label: String,
    /// 登记它的那一天。
    pub day: u32,
    /// 它到期的那一天。
    pub due_day: u32,
    /// 它仍可了结的最后一天。
    pub grace_day: u32,
    /// 它是否已了结。
    pub resolved: bool,
    /// 它是否未了结而失效。
    pub missed: bool,
    /// 距失效还剩几年，从所折的那一天算起。
    pub years_left: u32,
}

/// stage 层所上演的全部内容，从事实日志中折出。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StageView {
    /// 日志持有什么，以及其中可读到什么。
    pub coverage: Coverage,
    /// 本视图所折的日期。
    pub day: u32,
    /// 窗口之内的 ambiance 事实，最旧的在前。
    pub ambiance: Vec<AmbianceRow>,
    /// 仍覆盖所折日期的 ambiance 事实。
    pub ambiance_active: u32,
    /// 窗口之内的命运锚点，最旧的在前。
    pub anchors: Vec<AnchorRow>,
    /// 在所折日期到期且仍开放的那些 anchor。
    pub anchors_fireable: u32,
    /// 在所折日期上宽限期用完的那些 anchor。
    pub anchors_lapsed: u32,
    /// 本视图保留多少天的 ambiance 事实。
    ///
    /// 这本账在展示之前会丢掉更旧的内容，所以 `coverage.facts_matched` 完全
    /// 可能超过下面行数。本字段说明超出多少，而不是
    /// 让调用方去猜日志与视图为何不一致。
    pub ambiance_window_days: u32,
    /// 本视图保留多少天的命运锚点，同样有上述注意事项。
    pub anchor_window_days: u32,
}

/// 本视图所折的各类 kind，各自带有 crate 自己的解码器。
const STAGE_KINDS: &[(&str, FactDecoder)] = &[
    (EVENT_KIND_AMBIANCE, decodes_ambiance),
    (EVENT_KIND_ANCHOR_DUE, decodes_anchor),
    (EVENT_KIND_ANCHOR_RESOLVED, decodes_anchor),
    (EVENT_KIND_ANCHOR_MISSED, decodes_anchor),
];

fn decodes_ambiance(event: &EventEnvelope) -> bool {
    AmbianceFact::from_event(event).is_some()
}

fn decodes_anchor(event: &EventEnvelope) -> bool {
    AnchorFact::from_event(event).is_some()
}

/// 从 `state` 的事实日志折出 stage 层，截至 `now`。
///
/// 两本账都从 `now` 起窗口化，因此同一份日志在两个 tick 读取时完全
/// 可能对什么仍值得显示给出不同答案。
#[must_use]
pub fn stage_view(state: &WorldState, now: Tick) -> StageView {
    let day = culture::day_of(state, now);
    let days_per_year = u32::try_from(culture::days_per_year(state)).unwrap_or(u32::MAX);
    let ambiance = ambiance::AmbianceLedger::fold(state, now);
    let anchors = anchor::AnchorLedger::fold(state, now);

    let ambiance_rows: Vec<AmbianceRow> = ambiance
        .facts()
        .iter()
        .map(|fact| AmbianceRow {
            kind: fact.kind.as_str().to_owned(),
            kind_code: fact.kind.code(),
            lighting: fact.kind.lighting().to_owned(),
            weight_bp: fact.weight_bp,
            intensity_bp: fact.intensity_bp(),
            reason: fact.reason.as_str().to_owned(),
            day: fact.day,
            expire_day: fact.expire_day,
            covers_today: fact.covers(day),
        })
        .collect();

    StageView {
        coverage: coverage_of(state, STAGE_KINDS),
        day,
        ambiance_active: u32::try_from(ambiance_rows.iter().filter(|row| row.covers_today).count())
            .unwrap_or(u32::MAX),
        ambiance: ambiance_rows,
        anchors: anchors
            .records()
            .iter()
            .map(|record| AnchorRow {
                subject: record.subject.to_base32(),
                subject_name: display_name(state, record.subject),
                kind_code: record.kind.code(),
                cause: record.cause.as_str().to_owned(),
                cause_label: record.cause.label().to_owned(),
                day: record.day,
                due_day: record.due_day,
                grace_day: record.grace_day,
                resolved: record.resolved,
                missed: record.missed,
                years_left: record.years_left(day, days_per_year),
            })
            .collect(),
        anchors_fireable: u32::try_from(anchors.fireable_on(day).len()).unwrap_or(u32::MAX),
        anchors_lapsed: u32::try_from(anchors.lapsed_on(day).len()).unwrap_or(u32::MAX),
        ambiance_window_days: AMBIANCE_WINDOW_DAYS,
        anchor_window_days: ANCHOR_WINDOW_DAYS,
    }
}
