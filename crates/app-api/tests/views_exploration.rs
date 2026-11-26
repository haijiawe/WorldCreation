//! Contract tests for the exploration read model.
//!
//! Every fact here is built through the layer's own record types and their `to_payload`, so a
//! payload layout change breaks the crate's tests and these together rather than letting the
//! view test a shape the crate no longer writes.

use app_api::views::exploration::exploration_view;
use world_domain::{
    EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, KindId, Payload,
    SystemId, Tick, WorldId,
};
use world_sim::exploration::dungeon::{
    Delve, DelveOutcome, Dungeon, EVENT_KIND_DELVED, EVENT_KIND_DISCOVERED,
};
use world_sim::exploration::frontier::{
    Colony, Contact, EVENT_KIND_COLONY, EVENT_KIND_CONTACT, EVENT_KIND_EXPEDITION,
    EVENT_KIND_ROUTE, Expedition, ResourceKind, Route,
};
use world_sim::exploration::quest::{
    EVENT_KIND_CLOSED, EVENT_KIND_POSTED, Quest, QuestClose, QuestKind,
};
use world_sim::exploration::{DungeonTier, QuestOutcome, RouteKind, Stance};
use world_sim::retention;
use world_sim::state::WorldState;

const SYSTEM: u16 = 33;

fn being(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
}

fn region(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Region, counter).expect("valid identifier")
}

fn location(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Location, counter).expect("valid identifier")
}

fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
    EventEnvelope::new(
        EventId::new(format!("evt_{sequence}")).expect("test event id"),
        WorldId::from_bytes([0; 16]),
        Tick::ZERO,
        EventSequence::new(sequence),
        KindId::new(kind).expect("valid kind"),
        EventActor::System(SystemId::new(SYSTEM)),
        subject,
        Payload::new(payload),
        None,
    )
}

fn commit(state: &mut WorldState, event: EventEnvelope) {
    let next = u32::try_from(state.narrative.events.len()).expect("small log");
    state.narrative.next_sequence = EventSequence::new(next.saturating_add(1));
    state.narrative.events.push(event);
}

fn discovered(sequence: u32, day: u32, at: EntityId) -> EventEnvelope {
    let dungeon = Dungeon {
        dungeon_id: world_sim::exploration::artifact_id(3, day, at),
        region: at,
        tier: DungeonTier::from_code(2).expect("valid tier"),
        day,
    };
    envelope(EVENT_KIND_DISCOVERED, sequence, at, dungeon.to_payload())
}

fn delved(sequence: u32, day: u32, dungeon_id: u64, by: EntityId) -> EventEnvelope {
    let delve = Delve {
        dungeon_id,
        delver: by,
        outcome: DelveOutcome::from_code(0).expect("valid outcome"),
        day,
    };
    envelope(EVENT_KIND_DELVED, sequence, by, delve.to_payload())
}

fn charted(sequence: u32, day: u32, from: EntityId, to: EntityId) -> EventEnvelope {
    let route = Route {
        route_id: world_sim::exploration::artifact_id(4, day, from),
        from,
        to,
        safety: 3,
        kind: RouteKind::from_code(1).expect("valid route kind"),
        day,
    };
    envelope(EVENT_KIND_ROUTE, sequence, from, route.to_payload())
}

fn founded_colony(sequence: u32, day: u32, mother: EntityId) -> EventEnvelope {
    let colony = Colony {
        colony_id: world_sim::exploration::artifact_id(5, day, mother),
        mother,
        resource: ResourceKind::from_code(1).expect("valid resource"),
        population: 40,
        day,
    };
    envelope(EVENT_KIND_COLONY, sequence, mother, colony.to_payload())
}

fn contacted(sequence: u32, day: u32, race_id: u64) -> EventEnvelope {
    let contact = Contact {
        race_id,
        tech_level: 2,
        stance: Stance::from_code(1).expect("valid stance"),
        day,
    };
    envelope(
        EVENT_KIND_CONTACT,
        sequence,
        region(7),
        contact.to_payload(),
    )
}

fn launched(sequence: u32, day: u32, leader: EntityId, destination: EntityId) -> EventEnvelope {
    let expedition = Expedition {
        expedition_id: world_sim::exploration::artifact_id(6, day, leader),
        leader,
        destination,
        day,
    };
    envelope(
        EVENT_KIND_EXPEDITION,
        sequence,
        leader,
        expedition.to_payload(),
    )
}

fn posted(sequence: u32, day: u32, quest_id: u64, poster: EntityId) -> EventEnvelope {
    let quest = Quest {
        quest_id,
        poster,
        target: Some(being(9)),
        reward: 120,
        kind: QuestKind::from_code(1).expect("valid quest kind"),
        day,
    };
    envelope(EVENT_KIND_POSTED, sequence, poster, quest.to_payload())
}

fn closed(sequence: u32, day: u32, quest_id: u64, closer: EntityId) -> EventEnvelope {
    let close = QuestClose {
        quest_id,
        closer,
        outcome: QuestOutcome::from_code(1).expect("valid outcome"),
        day,
    };
    envelope(EVENT_KIND_CLOSED, sequence, closer, close.to_payload())
}

#[test]
fn a_synthetic_log_folds_into_dungeons_routes_colonies_contacts_and_quests() {
    let mut state = WorldState::default();
    let cavern = region(3);
    let dungeon_id = world_sim::exploration::artifact_id(3, 10, cavern);
    let road_from = location(4);
    let road_to = location(5);
    let mother = region(6);
    let quest_id = world_sim::exploration::artifact_id(7, 90, being(1));

    commit(&mut state, discovered(0, 10, cavern));
    commit(&mut state, delved(1, 12, dungeon_id, being(1)));
    commit(&mut state, charted(2, 20, road_from, road_to));
    commit(&mut state, founded_colony(3, 30, mother));
    commit(&mut state, contacted(4, 40, 77));
    commit(&mut state, launched(5, 50, being(1), region(8)));
    commit(&mut state, posted(6, 60, quest_id, being(1)));
    commit(&mut state, closed(7, 90, quest_id, being(2)));

    let view = exploration_view(&state);

    assert_eq!(view.dungeons.len(), 1);
    assert_eq!(view.dungeons[0].dungeon_id, dungeon_id.to_string());
    assert_eq!(view.dungeons[0].region, cavern.to_base32());
    assert_eq!(view.dungeons[0].tier_code, 2);
    assert_eq!(
        view.dungeons[0].tier,
        DungeonTier::from_code(2).expect("valid").as_str()
    );
    assert_eq!(view.delve_count, 1, "the delve is counted, not listed");

    assert_eq!(view.routes.len(), 1);
    assert_eq!(view.routes[0].from, road_from.to_base32());
    assert_eq!(view.routes[0].to, road_to.to_base32());
    assert_eq!(view.routes[0].safety, 3);

    assert_eq!(view.colonies.len(), 1);
    assert_eq!(view.colonial_population, 40);
    assert_eq!(view.contacts.len(), 1);
    assert_eq!(view.contacts[0].race_id, "77");
    assert_eq!(view.contacts[0].tech_level, 2);
    assert_eq!(view.expeditions.len(), 1);

    assert_eq!(view.quests.len(), 1);
    assert_eq!(view.quests[0].quest_id, quest_id.to_string());
    assert_eq!(view.quests[0].reward, 120);
    assert_eq!(view.quests[0].target, Some(being(9).to_base32()));
    let close = view.quests[0].closed.as_ref().expect("the quest closed");
    assert_eq!(close.closer, being(2).to_base32());
    assert_eq!(close.day, 90);
    assert_eq!(view.quests_open, 0);

    assert_eq!(view.coverage.facts_matched, 8);
    assert_eq!(view.coverage.undecodable_facts, 0);
    assert_eq!(view.coverage.verdict(), "complete");
    assert!(!view.dungeons_full && !view.routes_full && !view.colonies_full);
    assert!(!view.contacts_full && !view.expeditions_full && !view.quests_full);
}

#[test]
fn an_empty_log_is_reported_as_nothing_happened() {
    let view = exploration_view(&WorldState::default());

    assert!(view.dungeons.is_empty());
    assert!(view.quests.is_empty());
    assert_eq!(view.delve_count, 0);
    assert_eq!(view.colonial_population, 0);
    assert_eq!(view.coverage.events_committed, 0);
    assert!(!view.coverage.is_completely_pruned());
    assert_eq!(view.coverage.verdict(), "no_facts_written");
}

#[test]
fn a_pruned_log_is_distinguishable_from_a_quiet_world() {
    let mut state = WorldState::default();
    commit(&mut state, discovered(0, 10, region(3)));
    commit(&mut state, charted(1, 20, location(4), location(5)));

    state.narrative.events.clear();

    let view = exploration_view(&state);
    assert!(view.dungeons.is_empty());
    assert!(view.routes.is_empty());
    assert_eq!(view.coverage.pruned_events, 2);
    assert!(view.coverage.is_completely_pruned());
    assert_eq!(view.coverage.verdict(), "log_pruned");
    assert_ne!(
        view.coverage.verdict(),
        exploration_view(&WorldState::default()).coverage.verdict(),
        "the two empty views must not look the same"
    );
}

#[test]
fn exploration_facts_are_durable_under_the_retention_policy() {
    let mut state = WorldState::default();
    commit(&mut state, discovered(0, 10, region(3)));
    commit(&mut state, founded_colony(1, 20, region(6)));

    let plan = retention::prune(&mut state, 0);

    assert_eq!(plan.drop, 0);
    assert_eq!(state.narrative.events.len(), 2);
    let view = exploration_view(&state);
    assert_eq!(view.dungeons.len(), 1);
    assert_eq!(view.colonies.len(), 1);
    assert_eq!(view.coverage.pruned_events, 0);
}

#[test]
fn a_payload_that_decodes_to_the_wrong_entity_kind_is_reported() {
    let mut state = WorldState::default();
    commit(&mut state, discovered(0, 10, region(3)));
    // A dungeon whose region field carries a being id: the length is right, the kind is not.
    let wrong_kind = Dungeon {
        dungeon_id: world_sim::exploration::artifact_id(3, 20, region(4)),
        region: being(4),
        tier: DungeonTier::from_code(2).expect("valid tier"),
        day: 20,
    };
    commit(
        &mut state,
        envelope(EVENT_KIND_DISCOVERED, 1, region(4), wrong_kind.to_payload()),
    );

    let view = exploration_view(&state);

    assert_eq!(view.dungeons.len(), 1, "only the valid dungeon folded");
    assert_eq!(view.coverage.facts_matched, 2);
    assert_eq!(view.coverage.facts_decoded, 1);
    assert_eq!(view.coverage.undecodable_facts, 1);
    assert!(view.coverage.view_is_missing_facts());
    assert_eq!(view.coverage.verdict(), "payloads_unreadable");
}
