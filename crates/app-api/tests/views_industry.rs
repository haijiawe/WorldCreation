//! Contract tests for the industry read model.
//!
//! The interesting assertion here is not "the row appeared" but "the view can be told apart
//! from an empty world": a folded ledger and a pruned log look identical from the outside, and
//! these tests pin the difference.

use app_api::views::industry::industry_view;
use world_domain::{
    EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, KindId, Payload,
    SystemId, Tick, WorldId,
};
use world_sim::industry::invention::{EVENT_KIND_INVENTION, Invention};
use world_sim::industry::power::{EVENT_KIND_POWER_UPGRADE, PowerRung};
use world_sim::industry::workshop::{
    EVENT_KIND_WORKSHOP_EXPANDED, EVENT_KIND_WORKSHOP_FOUNDED, Expansion, Workshop,
};
use world_sim::industry::{InventionType, PowerLevel, Specialty, WorkshopScale};
use world_sim::retention;
use world_sim::state::WorldState;

const SYSTEM: u16 = 37;

fn location(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Location, counter).expect("valid identifier")
}

fn being(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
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

/// Pushes `event` and advances the committed counter, exactly as an applier would.
fn commit(state: &mut WorldState, event: EventEnvelope) {
    let next = u32::try_from(state.narrative.events.len()).expect("small log");
    state.narrative.next_sequence = EventSequence::new(next.saturating_add(1));
    state.narrative.events.push(event);
}

fn founded(sequence: u32, day: u32, at: EntityId, scale: WorkshopScale) -> EventEnvelope {
    let workshop = Workshop {
        workshop_id: world_sim::industry::workshop_id(day, at),
        location: at,
        founder: being(1),
        scale,
        specialty: Specialty::from_code(2).expect("valid speciality"),
        day,
    };
    envelope(
        EVENT_KIND_WORKSHOP_FOUNDED,
        sequence,
        at,
        workshop.to_payload(),
    )
}

fn expanded(
    sequence: u32,
    day: u32,
    at: EntityId,
    scale: WorkshopScale,
    founded_day: u32,
) -> EventEnvelope {
    let expansion = Expansion {
        workshop_id: world_sim::industry::workshop_id(founded_day, at),
        location: at,
        scale,
        day,
    };
    envelope(
        EVENT_KIND_WORKSHOP_EXPANDED,
        sequence,
        at,
        expansion.to_payload(),
    )
}

fn invented(sequence: u32, day: u32, by: EntityId, efficiency_bp: i32) -> EventEnvelope {
    let invention = Invention {
        invention_id: world_sim::industry::invention_id(day, by),
        inventor: by,
        kind: InventionType::from_code(1).expect("valid invention type"),
        level: PowerLevel::from_code(1).expect("valid power level"),
        efficiency_bp,
        day,
    };
    envelope(EVENT_KIND_INVENTION, sequence, by, invention.to_payload())
}

fn climbed(sequence: u32, day: u32, level: PowerLevel) -> EventEnvelope {
    let rung = PowerRung { level, day };
    envelope(
        EVENT_KIND_POWER_UPGRADE,
        sequence,
        being(1),
        rung.to_payload(),
    )
}

#[test]
fn a_synthetic_log_folds_into_workshops_inventions_and_a_power_ladder() {
    let mut state = WorldState::default();
    let foundry = location(3);
    let mill = location(4);
    commit(&mut state, founded(0, 10, foundry, WorkshopScale::Bench));
    commit(&mut state, founded(1, 20, mill, WorkshopScale::Shed));
    commit(
        &mut state,
        expanded(2, 30, foundry, WorkshopScale::Works, 10),
    );
    commit(&mut state, invented(3, 40, being(1), 4_000));
    commit(&mut state, invented(4, 50, being(1), 6_000));
    commit(
        &mut state,
        climbed(5, 60, PowerLevel::from_code(2).expect("valid level")),
    );

    let view = industry_view(&state);

    // Two workshops: the foundry expanded rather than being founded twice.
    assert_eq!(view.workshops.len(), 2, "expansion must not add a workshop");
    let foundry_row = view
        .workshops
        .iter()
        .find(|row| row.location == foundry.to_base32())
        .expect("the foundry is listed");
    assert_eq!(
        foundry_row.scale,
        WorkshopScale::Works.as_str(),
        "the expansion upgraded the scale"
    );
    assert_eq!(foundry_row.scale_code, WorkshopScale::Works.code());
    assert_eq!(
        foundry_row.workforce,
        WorkshopScale::Works.workforce(),
        "workforce follows the folded scale"
    );
    assert_eq!(foundry_row.day, 10, "the founding day is kept");
    assert_eq!(
        foundry_row.workshop_id,
        world_sim::industry::workshop_id(10, foundry).to_string(),
        "u64 ids travel as decimal strings"
    );

    assert_eq!(view.inventions.len(), 2);
    assert_eq!(view.mean_efficiency_bp, Some(5_000));
    assert_eq!(view.inventions[0].efficiency_bp, 4_000);
    assert_eq!(
        view.power_level,
        PowerLevel::from_code(2).expect("valid").as_str()
    );
    assert_eq!(view.power_rungs.len(), 1);
    assert_eq!(view.power_rungs[0].day, 60);

    assert_eq!(view.coverage.facts_matched, 6);
    assert_eq!(view.coverage.undecodable_facts, 0);
    assert_eq!(view.coverage.pruned_events, 0);
    assert_eq!(view.coverage.events_committed, 6);
    assert_eq!(view.coverage.events_in_log, 6);
    assert_eq!(view.coverage.first_sequence, Some(0));
    assert_eq!(view.coverage.last_sequence, Some(5));
    assert!(
        !view.coverage.view_is_missing_facts(),
        "a fully readable log must not be reported as missing facts"
    );
    assert_eq!(view.coverage.verdict(), "complete");
}

#[test]
fn an_empty_log_reads_as_nothing_happened_rather_than_as_a_lost_log() {
    let view = industry_view(&WorldState::default());

    assert!(view.workshops.is_empty());
    assert!(view.inventions.is_empty());
    assert!(view.power_rungs.is_empty());
    assert_eq!(view.coverage.events_committed, 0);
    assert!(view.coverage.is_empty_log());
    assert!(
        !view.coverage.is_completely_pruned(),
        "no events were ever committed, so nothing was pruned"
    );
    assert_eq!(
        view.coverage.verdict(),
        "no_facts_written",
        "an empty world and a lost log must not share a verdict"
    );
    assert!(!view.coverage.view_is_missing_facts());
}

#[test]
fn a_log_that_lost_its_events_reports_a_prune_instead_of_a_quiet_world() {
    let mut state = WorldState::default();
    commit(
        &mut state,
        founded(0, 10, location(3), WorkshopScale::Bench),
    );
    commit(&mut state, invented(1, 20, being(1), 4_000));

    // History is gone, but the world still remembers committing it.
    state.narrative.events.clear();

    let view = industry_view(&state);
    assert!(
        view.workshops.is_empty(),
        "the fold has nothing left to read"
    );
    assert_eq!(view.coverage.events_in_log, 0);
    assert_eq!(view.coverage.events_committed, 2);
    assert_eq!(view.coverage.pruned_events, 2);
    assert!(view.coverage.is_empty_log());
    assert!(view.coverage.is_completely_pruned());
    assert_eq!(view.coverage.verdict(), "log_pruned");
}

#[test]
fn industry_facts_are_durable_so_retention_cannot_blind_the_view() {
    let mut state = WorldState::default();
    commit(
        &mut state,
        founded(0, 10, location(3), WorkshopScale::Bench),
    );
    commit(&mut state, invented(1, 20, being(1), 4_000));

    // `keep = 0` drops every prunable kind. Industry's kinds are all durable.
    let plan = retention::prune(&mut state, 0);

    assert_eq!(plan.drop, 0, "no industry fact may be dropped");
    assert_eq!(state.narrative.events.len(), 2);
    let view = industry_view(&state);
    assert_eq!(view.workshops.len(), 1);
    assert_eq!(view.inventions.len(), 1);
    assert_eq!(view.coverage.pruned_events, 0);
    assert_eq!(view.coverage.verdict(), "complete");
}

#[test]
fn an_unreadable_payload_is_reported_rather_than_silently_dropped() {
    let mut state = WorldState::default();
    commit(
        &mut state,
        founded(0, 10, location(3), WorkshopScale::Bench),
    );
    // A truncated founding: the kind is right, the payload is short.
    let truncated = envelope(EVENT_KIND_WORKSHOP_FOUNDED, 1, location(4), vec![0u8; 4]);
    commit(&mut state, truncated);

    let view = industry_view(&state);

    // The crate's ledger keeps only what decoded — this is the silent drop.
    assert_eq!(view.workshops.len(), 1);
    // The coverage is the part that refuses to be silent about it.
    assert_eq!(view.coverage.facts_matched, 2);
    assert_eq!(view.coverage.facts_decoded, 1);
    assert_eq!(view.coverage.undecodable_facts, 1);
    assert!(view.coverage.view_is_missing_facts());
    assert_eq!(view.coverage.verdict(), "payloads_unreadable");

    let founding = view
        .coverage
        .kinds
        .iter()
        .find(|kind| kind.kind == EVENT_KIND_WORKSHOP_FOUNDED)
        .expect("the kind is listed");
    assert_eq!(founding.seen, 2);
    assert_eq!(founding.decoded, 1);
    assert!(founding.has_undecodable());
    assert!(
        !founding.is_prunable(),
        "industry kinds are durable, so retention cannot be the cause"
    );
}

#[test]
fn a_sequence_skipped_inside_the_log_is_reported_as_a_gap() {
    let mut state = WorldState::default();
    commit(
        &mut state,
        founded(0, 10, location(3), WorkshopScale::Bench),
    );
    // A second founding carrying the sequence the first one should have had plus one: nothing
    // was removed from the front, so this is a hole in the middle of the log.
    commit(&mut state, invented(2, 20, being(1), 4_000));
    // The world believes it committed two events, so "pruned" is zero and the gap is the only
    // thing left to explain.
    state.narrative.next_sequence = EventSequence::new(2);

    let view = industry_view(&state);

    assert_eq!(view.coverage.events_in_log, 2);
    assert_eq!(view.coverage.events_committed, 2);
    assert_eq!(view.coverage.pruned_events, 0);
    assert_eq!(view.coverage.interior_gaps, 1);
    assert_eq!(view.coverage.first_sequence, Some(0));
    assert_eq!(view.coverage.last_sequence, Some(2));
    assert!(view.coverage.has_interior_gaps());
    assert!(view.coverage.view_is_missing_facts());
    assert_eq!(view.coverage.verdict(), "log_gapped");
}
