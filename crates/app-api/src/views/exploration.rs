//! 探索层的读取模型 —— 系统 33/34。
//!
//! 这一层由三本账本支撑：[`DungeonLedger`]（发现的地牢、进行的探洞）、
//! [`FrontierLedger`]（路线、殖民地、首次接触、远征）以及 [`QuestLedger`]
//! （发布的任务、完成的任务）。[`ExplorationView`] 在同一份日志上折叠这三本账。
//!
//! 一处如实的局限：地牢账本只暴露探洞*计数*，而不暴露单条
//! [`Delve`] 记录，因此本视图报告 `delve_count` 而非探洞者列表。这
//! 正是该 crate 对外发布的接口，视图如实说明这一点，而不是绕过账本
//! 从载荷里重建探洞者。

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EventEnvelope;
use world_sim::exploration::dungeon::{EVENT_KIND_DELVED, EVENT_KIND_DISCOVERED};
use world_sim::exploration::frontier::{
    EVENT_KIND_COLONY, EVENT_KIND_CONTACT, EVENT_KIND_EXPEDITION, EVENT_KIND_ROUTE,
};
use world_sim::exploration::quest::{EVENT_KIND_CLOSED, EVENT_KIND_POSTED};
use world_sim::exploration::{
    Colony, Contact, Delve, Dungeon, DungeonLedger, Expedition, FrontierLedger, Quest, QuestClose,
    QuestLedger, Route,
};
use world_sim::state::WorldState;

use super::coverage::{Coverage, FactDecoder, coverage_of};
use super::display_name;

/// 一个地牢，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DungeonRow {
    /// 十进制地牢 id，由该层分配。
    pub dungeon_id: String,
    /// 它所在的区域。
    pub region: String,
    /// 那个区域的名称，世界已知时给出。
    pub region_name: Option<String>,
    /// 层级网络名。
    pub tier: String,
    /// 层级网络码，`0..=5`。
    pub tier_code: u8,
    /// 被发现的日子。
    pub day: u32,
}

/// 一条已测绘的路线，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RouteRow {
    /// 十进制路线 id，由该层分配。
    pub route_id: String,
    /// 一端。
    pub from: String,
    /// 那一端的名称，世界已知时给出。
    pub from_name: Option<String>,
    /// 另一端。
    pub to: String,
    /// 那一端的名称，世界已知时给出。
    pub to_name: Option<String>,
    /// 安全等级，`0..=5`。
    pub safety: u8,
    /// 路线类型网络名。
    pub kind: String,
    /// 被测绘的日子。
    pub day: u32,
}

/// 一个殖民地，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ColonyRow {
    /// 十进制殖民地 id，由该层分配。
    pub colony_id: String,
    /// 它由之建立的定居点。
    pub mother: String,
    /// 那个定居点的名称，世界已知时给出。
    pub mother_name: Option<String>,
    /// 它开采的资源。
    pub resource: String,
    /// 它承载的人口。
    pub population: u32,
    /// 被建立的日子。
    pub day: u32,
}

/// 一次首次接触，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContactRow {
    /// 十进制异族种族 id，由该层分配。
    pub race_id: String,
    /// 他们的技术水平，`0..=5`。
    pub tech_level: u8,
    /// 态度网络名。
    pub stance: String,
    /// 该态度是否友善。
    pub amicable: bool,
    /// 首次接触的日子。
    pub day: u32,
}

/// 一次远征，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ExpeditionRow {
    /// 十进制远征 id，由该层分配。
    pub expedition_id: String,
    /// 谁领导它。
    pub leader: String,
    /// 那位领导者的名称，世界已知时给出。
    pub leader_name: Option<String>,
    /// 它去了哪里。
    pub destination: String,
    /// 那个目的地的名称，世界已知时给出。
    pub destination_name: Option<String>,
    /// 它出发的日子。
    pub day: u32,
}

/// 一个任务的结案，在其结案时。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct QuestCloseRow {
    /// 谁将其结案。
    pub closer: String,
    /// 那位结案者的名称，世界已知时给出。
    pub closer_name: Option<String>,
    /// 结果网络名。
    pub outcome: String,
    /// 该结果是否有回报。
    pub pays: bool,
    /// 结案的日子。
    pub day: u32,
}

/// 一个任务，按 UI 展示的样子，若有结案则附带其结案。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct QuestRow {
    /// 十进制任务 id，由该层分配。
    pub quest_id: String,
    /// 谁发布了它。
    pub poster: String,
    /// 那位发布者的名称，世界已知时给出。
    pub poster_name: Option<String>,
    /// 它针对的对象，指名某人时给出。
    pub target: Option<String>,
    /// 以该层自身单位计的报酬。
    pub reward: u32,
    /// 任务类型网络名。
    pub kind: String,
    /// 被发布的日子。
    pub day: u32,
    /// 它的结案，在其结案时。
    pub closed: Option<QuestCloseRow>,
}

/// 探索层所发现的一切，从事实日志中折叠而出。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ExplorationView {
    /// 日志中曾有什么，以及其中能读出什么。
    pub coverage: Coverage,
    /// 按发现顺序排列的地牢。
    pub dungeons: Vec<DungeonRow>,
    /// 是否达到地牢上限。
    pub dungeons_full: bool,
    /// 日志记录了多少次探洞，跨所有地牢。
    pub delve_count: u32,
    /// 按测绘顺序排列的已测绘路线。
    pub routes: Vec<RouteRow>,
    /// 是否达到路线上限。
    pub routes_full: bool,
    /// 按建立顺序排列的殖民地。
    pub colonies: Vec<ColonyRow>,
    /// 是否达到殖民地上限。
    pub colonies_full: bool,
    /// 按接触顺序排列的首次接触。
    pub contacts: Vec<ContactRow>,
    /// 是否达到异族种族上限。
    pub contacts_full: bool,
    /// 按出发顺序排列的远征。
    pub expeditions: Vec<ExpeditionRow>,
    /// 是否达到远征上限。
    pub expeditions_full: bool,
    /// 按发布顺序排列的任务，每个任务若有结案则附带其结案。
    pub quests: Vec<QuestRow>,
    /// 是否达到任务上限。
    pub quests_full: bool,
    /// 仍然开放的任务。
    pub quests_open: u32,
    /// 居住在殖民地中的人口。
    pub colonial_population: u32,
}

/// 本视图折叠的事件种类，每种都配该 crate 自己的解码器。
const EXPLORATION_KINDS: &[(&str, FactDecoder)] = &[
    (EVENT_KIND_DISCOVERED, decodes_dungeon),
    (EVENT_KIND_DELVED, decodes_delve),
    (EVENT_KIND_ROUTE, decodes_route),
    (EVENT_KIND_COLONY, decodes_colony),
    (EVENT_KIND_CONTACT, decodes_contact),
    (EVENT_KIND_EXPEDITION, decodes_expedition),
    (EVENT_KIND_POSTED, decodes_quest),
    (EVENT_KIND_CLOSED, decodes_quest_close),
];

fn decodes_dungeon(event: &EventEnvelope) -> bool {
    Dungeon::from_event(event).is_some()
}

fn decodes_delve(event: &EventEnvelope) -> bool {
    Delve::from_event(event).is_some()
}

fn decodes_route(event: &EventEnvelope) -> bool {
    Route::from_event(event).is_some()
}

fn decodes_colony(event: &EventEnvelope) -> bool {
    Colony::from_event(event).is_some()
}

fn decodes_contact(event: &EventEnvelope) -> bool {
    Contact::from_event(event).is_some()
}

fn decodes_expedition(event: &EventEnvelope) -> bool {
    Expedition::from_event(event).is_some()
}

fn decodes_quest(event: &EventEnvelope) -> bool {
    Quest::from_event(event).is_some()
}

fn decodes_quest_close(event: &EventEnvelope) -> bool {
    QuestClose::from_event(event).is_some()
}

/// 从 `state` 的事实日志中折叠出探索层。
#[must_use]
pub fn exploration_view(state: &WorldState) -> ExplorationView {
    let events = &state.narrative.events;
    let dungeons = DungeonLedger::from_events(events);
    let frontier = FrontierLedger::from_events(events);
    let quests = QuestLedger::from_events(events);

    let dungeon_rows: Vec<DungeonRow> = dungeons
        .dungeons()
        .into_iter()
        .map(|dungeon| DungeonRow {
            dungeon_id: dungeon.dungeon_id.to_string(),
            region: dungeon.region.to_base32(),
            region_name: display_name(state, dungeon.region),
            tier: dungeon.tier.as_str().to_owned(),
            tier_code: dungeon.tier.code(),
            day: dungeon.day,
        })
        .collect();

    let quest_rows: Vec<QuestRow> = quests
        .quests()
        .into_iter()
        .map(|quest| quest_row(state, &quest, quests.close_of(quest.quest_id).as_ref()))
        .collect();

    ExplorationView {
        coverage: coverage_of(state, EXPLORATION_KINDS),
        dungeons: dungeon_rows,
        dungeons_full: dungeons.is_full(),
        delve_count: u32::try_from(dungeons.delve_count()).unwrap_or(u32::MAX),
        routes: frontier
            .routes()
            .into_iter()
            .map(|route| RouteRow {
                route_id: route.route_id.to_string(),
                from: route.from.to_base32(),
                from_name: display_name(state, route.from),
                to: route.to.to_base32(),
                to_name: display_name(state, route.to),
                safety: route.safety,
                kind: route.kind.as_str().to_owned(),
                day: route.day,
            })
            .collect(),
        routes_full: frontier.route_count() >= world_sim::exploration::MAX_ROUTES,
        colonies: frontier
            .colonies()
            .into_iter()
            .map(|colony| ColonyRow {
                colony_id: colony.colony_id.to_string(),
                mother: colony.mother.to_base32(),
                mother_name: display_name(state, colony.mother),
                resource: colony.resource.as_str().to_owned(),
                population: colony.population,
                day: colony.day,
            })
            .collect(),
        colonies_full: frontier.colony_count() >= world_sim::exploration::MAX_COLONIES,
        contacts: frontier
            .contacts()
            .into_iter()
            .map(|contact| ContactRow {
                race_id: contact.race_id.to_string(),
                tech_level: contact.tech_level,
                stance: contact.stance.as_str().to_owned(),
                amicable: contact.stance.is_amicable(),
                day: contact.day,
            })
            .collect(),
        contacts_full: frontier.contact_count() >= world_sim::exploration::MAX_ALIEN_RACES,
        expeditions: frontier
            .expeditions()
            .iter()
            .map(|expedition| ExpeditionRow {
                expedition_id: expedition.expedition_id.to_string(),
                leader: expedition.leader.to_base32(),
                leader_name: display_name(state, expedition.leader),
                destination: expedition.destination.to_base32(),
                destination_name: display_name(state, expedition.destination),
                day: expedition.day,
            })
            .collect(),
        expeditions_full: frontier.expedition_count() >= world_sim::exploration::MAX_EXPEDITIONS,
        quests: quest_rows,
        quests_full: quests.is_full(),
        quests_open: u32::try_from(quests.open().len()).unwrap_or(u32::MAX),
        colonial_population: frontier.colonial_population(),
    }
}

fn quest_row(state: &WorldState, quest: &Quest, close: Option<&QuestClose>) -> QuestRow {
    QuestRow {
        quest_id: quest.quest_id.to_string(),
        poster: quest.poster.to_base32(),
        poster_name: display_name(state, quest.poster),
        target: quest.target.map(|target| target.to_base32()),
        reward: quest.reward,
        kind: quest.kind.as_str().to_owned(),
        day: quest.day,
        closed: close.map(|close| QuestCloseRow {
            closer: close.closer.to_base32(),
            closer_name: display_name(state, close.closer),
            outcome: close.outcome.as_str().to_owned(),
            pays: close.outcome.pays(),
            day: close.day,
        }),
    }
}
