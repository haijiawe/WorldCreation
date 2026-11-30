//! industry 层的读模型——系统 37。
//!
//! 本层由三本账本组成，每一本都已经折叠自己的事实类型：
//! [`WorkshopLedger`]（工坊的创立与扩建）、[`InventionLedger`]（发明的申报）
//! 与 [`PowerLedger`]（权力阶梯的各级）。[`IndustryView`] 在同一份
//! 日志上跑完三者并补上名称与覆盖度；它不重新推导 crate 已暴露的任何东西。

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EventEnvelope;
use world_sim::industry::invention::EVENT_KIND_INVENTION;
use world_sim::industry::power::EVENT_KIND_POWER_UPGRADE;
use world_sim::industry::workshop::{EVENT_KIND_WORKSHOP_EXPANDED, EVENT_KIND_WORKSHOP_FOUNDED};
use world_sim::industry::{
    Expansion, Invention, InventionLedger, PowerLedger, PowerLevel, PowerRung, Workshop,
    WorkshopLedger,
};
use world_sim::state::WorldState;

use super::coverage::{Coverage, FactDecoder, coverage_of};
use super::display_name;

/// 一个工坊，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorkshopRow {
    /// 由该层分配的十进制工坊 id。
    pub workshop_id: String,
    /// 它所在之处。
    pub location: String,
    /// 该地点的名称，当世界知道它时。
    pub location_name: Option<String>,
    /// 谁创立了它。
    pub founder: String,
    /// 该创立者的名称，当世界知道它时。
    pub founder_name: Option<String>,
    /// 尺度 wire 名，例如 `artisan`。
    pub scale: String,
    /// 尺度 wire code，`1..=5`。
    pub scale_code: u8,
    /// 该尺度下工坊雇多少人手。
    pub workforce: u32,
    /// 专长 wire 名。
    pub specialty: String,
    /// 它被创立的那一天。
    pub day: u32,
}

/// 一项发明，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct InventionRow {
    /// 由该层分配的十进制发明 id。
    pub invention_id: String,
    /// 谁申报了它。
    pub inventor: String,
    /// 该发明者的名称，当世界知道它时。
    pub inventor_name: Option<String>,
    /// 发明类别 wire 名。
    pub kind: String,
    /// 该发明所属的权力层级。
    pub level: String,
    /// 效率，以 basis points 计，`2_000..=10_000`。
    pub efficiency_bp: i32,
    /// 它被申报的那一天。
    pub day: u32,
}

/// 权力阶梯的一级，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PowerRungRow {
    /// 层级 wire 名，例如 `early_steam`。
    pub level: String,
    /// 层级 wire code，`1..=5`。
    pub level_code: u8,
    /// 达到该层级的那一天。
    pub day: u32,
}

/// industry 层做过的一切，从事实日志里折叠出来。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct IndustryView {
    /// 日志持有什么，以及其中多少可读。
    pub coverage: Coverage,
    /// 工坊，按创立顺序。
    pub workshops: Vec<WorkshopRow>,
    /// 是否已达工坊上限。
    pub workshops_full: bool,
    /// 发明，按申报顺序。
    pub inventions: Vec<InventionRow>,
    /// 是否已达发明上限。
    pub inventions_full: bool,
    /// 发明的平均效率，以 basis points 计，在有发明时给出。
    pub mean_efficiency_bp: Option<i32>,
    /// 当前权力层级的 wire 名。
    pub power_level: String,
    /// 当前权力层级的 wire code。
    pub power_level_code: u8,
    /// 是否已达每一级。
    pub power_complete: bool,
    /// 下一级的 wire 名，若还有剩余。
    pub power_next: Option<String>,
    /// 迄今达到的各层级，最旧的在前。
    pub power_rungs: Vec<PowerRungRow>,
}

/// 该视图所折叠的类型，各自配 crate 自己的解码器。
const INDUSTRY_KINDS: &[(&str, FactDecoder)] = &[
    (EVENT_KIND_WORKSHOP_FOUNDED, decodes_workshop),
    (EVENT_KIND_WORKSHOP_EXPANDED, decodes_expansion),
    (EVENT_KIND_INVENTION, decodes_invention),
    (EVENT_KIND_POWER_UPGRADE, decodes_power_rung),
];

fn decodes_workshop(event: &EventEnvelope) -> bool {
    Workshop::from_event(event).is_some()
}

fn decodes_expansion(event: &EventEnvelope) -> bool {
    Expansion::from_event(event).is_some()
}

fn decodes_invention(event: &EventEnvelope) -> bool {
    Invention::from_event(event).is_some()
}

fn decodes_power_rung(event: &EventEnvelope) -> bool {
    PowerRung::from_event(event).is_some()
}

/// 从 `state` 的事实日志里折叠出 industry 层。
///
/// 三本账本各自用自己的 `from_events` 入口重建，因此本函数
/// 继承它们已实现的每一条规则——id 派生、上限、扩建处理——
/// 只额外补上 wire 形状与覆盖度信号。
#[must_use]
pub fn industry_view(state: &WorldState) -> IndustryView {
    let events = &state.narrative.events;
    let workshops = WorkshopLedger::from_events(events);
    let inventions = InventionLedger::from_events(events);
    let power = PowerLedger::from_events(events);

    IndustryView {
        coverage: coverage_of(state, INDUSTRY_KINDS),
        workshops: workshops
            .workshops()
            .into_iter()
            .map(|workshop| workshop_row(state, &workshop))
            .collect(),
        workshops_full: workshops.is_full(),
        inventions: inventions
            .inventions()
            .iter()
            .map(|invention| invention_row(state, invention))
            .collect(),
        inventions_full: inventions.is_full(),
        mean_efficiency_bp: inventions.mean_efficiency_bp(),
        power_level: power.current().as_str().to_owned(),
        power_level_code: power.current().code(),
        power_complete: power.is_complete(),
        power_next: power.next().map(|level| level.as_str().to_owned()),
        power_rungs: power
            .rungs()
            .iter()
            .map(|rung| PowerRungRow {
                level: rung.level.as_str().to_owned(),
                level_code: rung.level.code(),
                day: rung.day,
            })
            .collect(),
    }
}

fn workshop_row(state: &WorldState, workshop: &Workshop) -> WorkshopRow {
    WorkshopRow {
        workshop_id: workshop.workshop_id.to_string(),
        location: workshop.location.to_base32(),
        location_name: display_name(state, workshop.location),
        founder: workshop.founder.to_base32(),
        founder_name: display_name(state, workshop.founder),
        scale: workshop.scale.as_str().to_owned(),
        scale_code: workshop.scale.code(),
        workforce: workshop.scale.workforce(),
        specialty: workshop.specialty.as_str().to_owned(),
        day: workshop.day,
    }
}

fn invention_row(state: &WorldState, invention: &Invention) -> InventionRow {
    InventionRow {
        invention_id: invention.invention_id.to_string(),
        inventor: invention.inventor.to_base32(),
        inventor_name: display_name(state, invention.inventor),
        kind: invention.kind.as_str().to_owned(),
        level: invention.level.as_str().to_owned(),
        efficiency_bp: invention.efficiency_bp,
        day: invention.day,
    }
}

/// 从编码解析回 [`PowerLevel`]，供需要往返 wire 形状的调用方使用。
#[must_use]
pub fn power_level_of(code: u8) -> Option<PowerLevel> {
    PowerLevel::from_code(code)
}
