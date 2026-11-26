//! 文化层（系统 24）的读模型：作品、建筑与节日。
//!
//! 这一层的全部内容都是 `world_sim::culture` 里的事实：作品 `culture.work`、作品退休
//! `culture.work_retired`、引用 `culture.reference`、建筑 `culture.building`、建筑生命周期
//! `culture.building_state`、节日 `culture.festival`、演出 `culture.performance`。
//! [`culture_view`] 用该 crate 自己的 [`culture::ledger`] 折叠这些事实，一行 payload 都不自己解：
//! 载荷布局一变，crate 的测试和这里的测试一起红，而不是两边悄悄分叉。
//!
//! # 建筑的事实里没有种类、也没有住户
//!
//! [`Building`] 只有四个字段：`building_id`、`location`、`level`（1..=5）、`day`。世界里的
//! 建筑没有名字，没有功能（不是谷仓、不是庙、不是工坊），也没有住户——**being 只挂在
//! location 上，不挂在建筑上**。所以这一层能说的只有：某处某日立起了一栋第几级的房子，它现在
//! 是计划中／在建／已落成／已成废墟。再细一点的东西（「西城那座庙住了四十个人」）模型里根本
//! 没有，界面若承诺它，就是在编模型给不了的东西。
//!
//! # 账本带窗口，coverage 不带
//!
//! [`culture::ledger`] 只看 `now` 之前 [`culture::LEDGER_WINDOW_YEARS`]（12）年的事实，而
//! [`coverage_of`] 数的是整条日志，所以 `facts_matched` 可能大于下面的行数——差出来的部分是
//! 账本有意忽略的历史，不是这个视图丢掉的记录（[`crate::views::stage`] 出于同样的原因是同一
//! 种写法）。时钟取自 [`WorldState`] 自己的 `meta.tick`，与信封里的 `tick` 是同一个数，故窗口
//! 与报告的时刻不可能互相矛盾。

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EventEnvelope;
use world_sim::culture::{
    self, Building, BuildingState, EVENT_KIND_BUILDING, EVENT_KIND_BUILDING_STATE,
    EVENT_KIND_FESTIVAL, EVENT_KIND_PERFORMANCE, EVENT_KIND_REFERENCE, EVENT_KIND_WORK,
    EVENT_KIND_WORK_RETIRED, Festival, Reference, Work, WorkRetired,
};
use world_sim::state::WorldState;

use super::coverage::{Coverage, FactDecoder, coverage_of};
use super::display_name;

/// 一栋建筑，按界面要的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BuildingRow {
    /// 层分配的十进制建筑编号。
    pub building_id: String,
    /// 它立在哪个地点（base32）。
    pub location: String,
    /// 那个地点的名字，世界认识它的时候才有。
    pub location_name: Option<String>,
    /// 生命周期阶段的 wire 名：`planned`/`building`/`done`/`derelict`。
    pub phase: String,
    /// 同一阶段的 wire 码，`0..=3`。
    pub phase_code: u8,
    /// 它当前的等级，`1..=5`。
    pub level: u8,
    /// 它被定址的本地日。
    pub day: u32,
}

/// 一件作品，按界面要的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorkRow {
    /// 层分配的十进制作品编号。
    pub work_id: String,
    /// 作者（base32）。
    pub author: String,
    /// 作者的名字，世界认识它的时候才有。
    pub author_name: Option<String>,
    /// 作品门类的 wire 名：`poetry`/`painting`/`music`/`martial`/`craft`。
    pub domain: String,
    /// 同一门类的 wire 码，`0..=4`。
    pub domain_code: u8,
    /// 它的品第，`1..=5`。
    pub quality: u8,
    /// 它的传播度，`0..=100`。
    pub spread: u8,
    /// 它被写成的本地日。
    pub day: u32,
    /// 它是否还在流传（退休之后的作品不再可被引用）。
    pub live: bool,
}

/// 一场节日，按界面要的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FestivalRow {
    /// 层分配的十进制节日编号。
    pub festival_id: String,
    /// 当年第几场，`0..=3`。
    pub index: u8,
    /// 哪一年。
    pub year: u32,
    /// 到场人数。
    pub attendance: u16,
    /// 它举办的本地日。
    pub day: u32,
}

/// 文化层折出来的全部内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CultureView {
    /// 日志里有什么、能读懂多少。
    pub coverage: Coverage,
    /// 建筑，按建筑编号升序。
    pub buildings: Vec<BuildingRow>,
    /// 作品，按作品编号升序（含已退休的）。
    pub works: Vec<WorkRow>,
    /// 节日，按（年、年内序号）升序。
    pub festivals: Vec<FestivalRow>,
}

/// 这个视图要折叠的事件种类，每一种配该 crate 自己的解码器。
const CULTURE_KINDS: &[(&str, FactDecoder)] = &[
    (EVENT_KIND_WORK, decodes_work),
    (EVENT_KIND_WORK_RETIRED, decodes_work_retired),
    (EVENT_KIND_REFERENCE, decodes_reference),
    (EVENT_KIND_BUILDING, decodes_building),
    (EVENT_KIND_BUILDING_STATE, decodes_building_state),
    (EVENT_KIND_FESTIVAL, decodes_festival),
    (EVENT_KIND_PERFORMANCE, decodes_performance),
];

fn decodes_work(event: &EventEnvelope) -> bool {
    Work::from_event(event).is_some()
}

fn decodes_work_retired(event: &EventEnvelope) -> bool {
    WorkRetired::from_event(event).is_some()
}

fn decodes_reference(event: &EventEnvelope) -> bool {
    Reference::from_event(event).is_some()
}

fn decodes_building(event: &EventEnvelope) -> bool {
    Building::from_event(event).is_some()
}

fn decodes_building_state(event: &EventEnvelope) -> bool {
    BuildingState::from_event(event).is_some()
}

fn decodes_festival(event: &EventEnvelope) -> bool {
    Festival::from_event(event).is_some()
}

fn decodes_performance(event: &EventEnvelope) -> bool {
    culture::Performance::from_event(event).is_some()
}

/// 把文化层从 `state` 的事实日志里折出来。
#[must_use]
pub fn culture_view(state: &WorldState) -> CultureView {
    let ledger = culture::ledger(state, state.meta.tick);

    // BTreeMap 的键就是编号，所以 values() 已经是编号升序：这里不再排一次，排序只有一处来源。
    let buildings: Vec<BuildingRow> = ledger
        .buildings
        .values()
        .map(|building| {
            let phase = ledger.phase_of(building.building_id);
            BuildingRow {
                building_id: building.building_id.to_string(),
                location: building.location.to_base32(),
                location_name: display_name(state, building.location),
                phase: phase.as_str().to_owned(),
                phase_code: phase.code(),
                level: ledger.level_of(building.building_id),
                day: building.day,
            }
        })
        .collect();

    let works: Vec<WorkRow> = ledger
        .works
        .values()
        .map(|work| WorkRow {
            work_id: work.work_id.to_string(),
            author: work.author.to_base32(),
            author_name: display_name(state, work.author),
            domain: work.domain.as_str().to_owned(),
            domain_code: work.domain.code(),
            quality: work.quality,
            spread: work.spread,
            day: work.day,
            live: ledger.is_live(work.work_id),
        })
        .collect();

    // 节日按 (`festival_id`) 存，而界面要的是（年、年内序号）的先后，所以在视图这一层排一次。
    let mut festivals: Vec<FestivalRow> = ledger
        .festivals
        .values()
        .map(|festival| FestivalRow {
            festival_id: festival.festival_id.to_string(),
            index: festival.index,
            year: festival.year,
            attendance: festival.attendance,
            day: festival.day,
        })
        .collect();
    festivals.sort_by_key(|festival| (festival.year, festival.index));

    CultureView {
        coverage: coverage_of(state, CULTURE_KINDS),
        buildings,
        works,
        festivals,
    }
}
