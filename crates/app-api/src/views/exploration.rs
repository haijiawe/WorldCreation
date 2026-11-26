//! Read model for the exploration layer — systems 33/34.
//!
//! Three ledgers back this layer: [`DungeonLedger`] (dungeons discovered, delves taken),
//! [`FrontierLedger`] (routes, colonies, first contacts, expeditions) and [`QuestLedger`]
//! (quests posted, quests closed). [`ExplorationView`] folds all three over the same log.
//!
//! One honest limitation: the dungeon ledger exposes delve *tallies*, not the individual
//! [`Delve`] records, so this view reports `delve_count` rather than a list of delvers. That
//! is the crate's published surface, and the view says so instead of reconstructing delvers
//! from payloads behind the ledger's back.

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

/// One dungeon, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DungeonRow {
    /// Decimal dungeon id assigned by the layer.
    pub dungeon_id: String,
    /// The region it sits in.
    pub region: String,
    /// That region's name, when the world knows it.
    pub region_name: Option<String>,
    /// Tier wire name.
    pub tier: String,
    /// Tier wire code, `0..=5`.
    pub tier_code: u8,
    /// Day it was discovered.
    pub day: u32,
}

/// One charted route, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RouteRow {
    /// Decimal route id assigned by the layer.
    pub route_id: String,
    /// One end.
    pub from: String,
    /// That end's name, when the world knows it.
    pub from_name: Option<String>,
    /// The other end.
    pub to: String,
    /// That end's name, when the world knows it.
    pub to_name: Option<String>,
    /// Safety rung, `0..=5`.
    pub safety: u8,
    /// Route kind wire name.
    pub kind: String,
    /// Day it was charted.
    pub day: u32,
}

/// One colony, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ColonyRow {
    /// Decimal colony id assigned by the layer.
    pub colony_id: String,
    /// The settlement it was founded from.
    pub mother: String,
    /// That settlement's name, when the world knows it.
    pub mother_name: Option<String>,
    /// The resource it works.
    pub resource: String,
    /// Population it supports.
    pub population: u32,
    /// Day it was founded.
    pub day: u32,
}

/// One first contact, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ContactRow {
    /// Decimal alien race id assigned by the layer.
    pub race_id: String,
    /// Their technology level, `0..=5`.
    pub tech_level: u8,
    /// Stance wire name.
    pub stance: String,
    /// Whether that stance is amicable.
    pub amicable: bool,
    /// Day of first contact.
    pub day: u32,
}

/// One expedition, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ExpeditionRow {
    /// Decimal expedition id assigned by the layer.
    pub expedition_id: String,
    /// Who leads it.
    pub leader: String,
    /// That leader's name, when the world knows it.
    pub leader_name: Option<String>,
    /// Where it went.
    pub destination: String,
    /// That destination's name, when the world knows it.
    pub destination_name: Option<String>,
    /// Day it launched.
    pub day: u32,
}

/// A quest's closure, when it closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct QuestCloseRow {
    /// Who closed it.
    pub closer: String,
    /// That closer's name, when the world knows it.
    pub closer_name: Option<String>,
    /// Outcome wire name.
    pub outcome: String,
    /// Whether that outcome pays out.
    pub pays: bool,
    /// Day it closed.
    pub day: u32,
}

/// One quest, as the UI shows it, with its closure if it has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct QuestRow {
    /// Decimal quest id assigned by the layer.
    pub quest_id: String,
    /// Who posted it.
    pub poster: String,
    /// That poster's name, when the world knows it.
    pub poster_name: Option<String>,
    /// Who it is aimed at, when it names someone.
    pub target: Option<String>,
    /// Reward in the layer's own units.
    pub reward: u32,
    /// Quest kind wire name.
    pub kind: String,
    /// Day it was posted.
    pub day: u32,
    /// Its closure, when it closed.
    pub closed: Option<QuestCloseRow>,
}

/// Everything the exploration layer has found, folded out of the fact log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ExplorationView {
    /// What the log held and what could be read of it.
    pub coverage: Coverage,
    /// Dungeons in discovery order.
    pub dungeons: Vec<DungeonRow>,
    /// Whether the dungeon ceiling is reached.
    pub dungeons_full: bool,
    /// How many delves the log records, across all dungeons.
    pub delve_count: u32,
    /// Charted routes in charting order.
    pub routes: Vec<RouteRow>,
    /// Whether the route ceiling is reached.
    pub routes_full: bool,
    /// Colonies in foundation order.
    pub colonies: Vec<ColonyRow>,
    /// Whether the colony ceiling is reached.
    pub colonies_full: bool,
    /// First contacts in contact order.
    pub contacts: Vec<ContactRow>,
    /// Whether the alien-race ceiling is reached.
    pub contacts_full: bool,
    /// Expeditions in launch order.
    pub expeditions: Vec<ExpeditionRow>,
    /// Whether the expedition ceiling is reached.
    pub expeditions_full: bool,
    /// Quests in posting order, each carrying its closure when it has one.
    pub quests: Vec<QuestRow>,
    /// Whether the quest ceiling is reached.
    pub quests_full: bool,
    /// Quests still open.
    pub quests_open: u32,
    /// Population living in colonies.
    pub colonial_population: u32,
}

/// The kinds this view folds, each with the crate's own decoder.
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

/// Folds the exploration layer out of `state`'s fact log.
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
