//! Contract tests for the stage read model.
//!
//! Both stage ledgers are folded from a [`WorldState`] at a given tick, and both drop facts older
//! than their window. These tests therefore fold at a day that is *past* some of the facts, so the
//! window is exercised rather than assumed away.

use app_api::views::stage::stage_view;
use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, KindId,
    Payload, SystemId, Tick, WorldId,
};
use world_sim::retention;
use world_sim::stage::ambiance::{AmbianceFact, AmbianceKind, AmbianceReason, EVENT_KIND_AMBIANCE};
use world_sim::stage::anchor::{
    self, AnchorCause, AnchorRecord, EVENT_KIND_ANCHOR_DUE, EVENT_KIND_ANCHOR_MISSED,
    EVENT_KIND_ANCHOR_RESOLVED,
};
use world_sim::state::WorldState;

const SYSTEM: u16 = 35;
/// The day the view is folded for, and the tick that corresponds to it (24 ticks a day).
const NOW_DAY: u32 = 40;
const NOW: Tick = Tick::new(960);

fn being(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
}

fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
    EventEnvelope::new(
        EventId::new(format!("evt_{sequence}")).expect("test event id"),
        WorldId::from_bytes([0; 16]),
        NOW,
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

fn named_being(counter: u128, name: &str) -> (EntityId, world_sim::state::Being) {
    let id = being(counter);
    (
        id,
        world_sim::state::Being {
            id,
            name: name.to_owned(),
            location: EntityId::from_parts(EntityKind::Location, 1).expect("valid location"),
            hunger: BasisPoints::new(100),
            energy: BasisPoints::new(900),
            alive: true,
        },
    )
}

/// An anchor record with a hand-set window, so the fold has something due, resolvable and lapsed
/// to classify. The payload is still written by the layer's own `due_payload`.
fn anchor_due(sequence: u32, subject: EntityId, filed: u32, due: u32, grace: u32) -> EventEnvelope {
    let mut record = AnchorRecord::new(subject, AnchorCause::Disaster, filed, 360);
    record.due_day = due;
    record.grace_day = grace;
    let payload = anchor::due_payload(&record);
    envelope(EVENT_KIND_ANCHOR_DUE, sequence, subject, payload)
}

fn two_beings() -> WorldState {
    let mut state = WorldState::default();
    for (counter, name) in [
        (1_u128, "Oracle Shen"),
        (2, "Widow Fang"),
        (3, "Hunter Lue"),
        (4, "Elder Yu"),
    ] {
        let (id, record) = named_being(counter, name);
        state.society.beings.insert(id, record);
    }
    state
}

#[test]
fn a_synthetic_log_folds_ambiance_and_anchors() {
    let mut state = two_beings();

    // Two ambiance facts, one of them older than the 24-day window the ledger keeps.
    commit(
        &mut state,
        envelope(
            EVENT_KIND_AMBIANCE,
            0,
            being(1),
            AmbianceFact::new(AmbianceKind::Stern, 5_000, 5, AmbianceReason::War).to_payload(),
        ),
    );
    commit(
        &mut state,
        envelope(
            EVENT_KIND_AMBIANCE,
            1,
            being(1),
            AmbianceFact::new(AmbianceKind::Festive, 6_000, 39, AmbianceReason::Festival)
                .to_payload(),
        ),
    );
    // Anchor one: open and due, so it is fireable on the folded day.
    commit(&mut state, anchor_due(2, being(1), 20, 30, 100));
    // Anchor two: due then resolved before the folded day.
    commit(&mut state, anchor_due(3, being(2), 20, 30, 100));
    commit(
        &mut state,
        envelope(
            EVENT_KIND_ANCHOR_RESOLVED,
            4,
            being(2),
            anchor::outcome_payload(
                being(2),
                AnchorRecord::new(being(2), AnchorCause::Plague, 20, 360).kind,
                35,
            ),
        ),
    );
    // Anchor three: still pending, but its grace ran out at day 35, so it lapsed on the folded
    // day. No outcome was filed for it — lapsing is what the *absence* of one looks like.
    commit(&mut state, anchor_due(5, being(3), 20, 30, 35));
    // Anchor four: filed and then missed, which is a different shape from "lapsed".
    commit(&mut state, anchor_due(6, being(4), 20, 30, 100));
    commit(
        &mut state,
        envelope(
            EVENT_KIND_ANCHOR_MISSED,
            7,
            being(4),
            anchor::outcome_payload(
                being(4),
                AnchorRecord::new(being(4), AnchorCause::Conflict, 20, 360).kind,
                36,
            ),
        ),
    );

    let view = stage_view(&state, NOW);

    assert_eq!(view.day, NOW_DAY);
    assert_eq!(view.coverage.facts_matched, 8);
    assert_eq!(view.coverage.facts_decoded, 8);
    assert_eq!(view.coverage.verdict(), "complete");

    // The day-5 ambiance fact is outside the 24-day window before day 40, so the ledger drops it
    // while the coverage count still sees it. The two numbers disagree on purpose, and the window
    // fields say why.
    assert_eq!(view.ambiance.len(), 1);
    assert_eq!(view.ambiance[0].kind, AmbianceKind::Festive.as_str());
    assert_eq!(view.ambiance[0].kind_code, AmbianceKind::Festive.code());
    assert_eq!(view.ambiance[0].weight_bp, 6_000);
    assert_eq!(view.ambiance[0].reason, AmbianceReason::Festival.as_str());
    assert_eq!(view.ambiance[0].day, 39);
    assert!(view.ambiance[0].covers_today);
    assert_eq!(view.ambiance_active, 1);
    assert_eq!(view.ambiance_window_days, 24);
    assert_eq!(view.anchor_window_days, 1_200);

    assert_eq!(view.anchors.len(), 4);
    let open = &view.anchors[0];
    assert_eq!(open.subject, being(1).to_base32());
    assert_eq!(open.subject_name.as_deref(), Some("Oracle Shen"));
    assert_eq!(open.due_day, 30);
    assert_eq!(open.grace_day, 100);
    assert!(!open.resolved && !open.missed);
    assert_eq!(open.years_left, 0, "100 - 40 is under one 360-day year");
    assert_eq!(open.cause, AnchorCause::Disaster.as_str());

    let resolved = &view.anchors[1];
    assert_eq!(resolved.subject, being(2).to_base32());
    assert!(resolved.resolved);
    assert!(!resolved.missed);

    let lapsed = &view.anchors[2];
    assert_eq!(lapsed.subject, being(3).to_base32());
    assert!(
        !lapsed.missed,
        "a lapsed anchor is still pending: no outcome was filed for it"
    );
    assert_eq!(lapsed.grace_day, 35);

    let missed = &view.anchors[3];
    assert_eq!(missed.subject, being(4).to_base32());
    assert_eq!(missed.subject_name.as_deref(), Some("Elder Yu"));
    assert!(missed.missed);
    assert!(!missed.resolved);

    assert_eq!(view.anchors_fireable, 1, "only the open, due anchor fires");
    assert_eq!(
        view.anchors_lapsed, 1,
        "only the pending anchor past its grace has lapsed"
    );
}

#[test]
fn an_empty_log_is_reported_as_nothing_happened() {
    let view = stage_view(&WorldState::default(), Tick::ZERO);

    assert!(view.ambiance.is_empty());
    assert!(view.anchors.is_empty());
    assert_eq!(view.ambiance_active, 0);
    assert_eq!(view.anchors_fireable, 0);
    assert_eq!(view.anchors_lapsed, 0);
    assert_eq!(view.coverage.events_committed, 0);
    assert!(!view.coverage.is_completely_pruned());
    assert_eq!(view.coverage.verdict(), "no_facts_written");
}

#[test]
fn a_pruned_log_is_distinguishable_from_a_quiet_world() {
    let mut state = two_beings();
    commit(
        &mut state,
        envelope(
            EVENT_KIND_AMBIANCE,
            0,
            being(1),
            AmbianceFact::new(AmbianceKind::Oppressive, 4_000, 30, AmbianceReason::Unrest)
                .to_payload(),
        ),
    );
    commit(&mut state, anchor_due(1, being(1), 20, 30, 100));
    let committed = state.narrative.next_sequence.get();

    state.narrative.events.clear();

    let view = stage_view(&state, NOW);
    assert!(view.ambiance.is_empty());
    assert!(view.anchors.is_empty());
    assert_eq!(view.coverage.events_committed, committed);
    assert_eq!(view.coverage.pruned_events, committed);
    assert!(view.coverage.is_completely_pruned());
    assert!(view.coverage.view_is_missing_facts());
    assert_eq!(view.coverage.verdict(), "log_pruned");
    assert_ne!(
        view.coverage.verdict(),
        stage_view(&WorldState::default(), Tick::ZERO)
            .coverage
            .verdict()
    );
}

#[test]
fn stage_facts_are_durable_under_the_retention_policy() {
    let mut state = two_beings();
    commit(
        &mut state,
        envelope(
            EVENT_KIND_AMBIANCE,
            0,
            being(1),
            AmbianceFact::new(AmbianceKind::Stern, 3_000, 30, AmbianceReason::Disaster)
                .to_payload(),
        ),
    );
    commit(&mut state, anchor_due(1, being(1), 20, 30, 100));

    let plan = retention::prune(&mut state, 0);

    assert_eq!(plan.drop, 0);
    assert_eq!(state.narrative.events.len(), 2);
    let view = stage_view(&state, NOW);
    assert_eq!(view.coverage.pruned_events, 0);
    assert_eq!(view.ambiance.len(), 1);
    assert_eq!(view.anchors.len(), 1);
}

#[test]
fn a_payload_that_decodes_to_an_invalid_record_is_reported() {
    let mut state = two_beings();
    commit(
        &mut state,
        envelope(
            EVENT_KIND_AMBIANCE,
            0,
            being(1),
            AmbianceFact::new(AmbianceKind::Festive, 5_000, 36, AmbianceReason::Coronation)
                .to_payload(),
        ),
    );
    // A weight above the crate's basis-point scale is clamped by `AmbianceFact::new`, so the
    // payload is written by hand here with an out-of-range weight instead.
    let mut broken =
        AmbianceFact::new(AmbianceKind::Stern, 5_000, 36, AmbianceReason::Plague).to_payload();
    let weight_at = broken.len() - 6;
    broken[weight_at..weight_at + 2].copy_from_slice(&20_000_u16.to_le_bytes());
    commit(
        &mut state,
        envelope(EVENT_KIND_AMBIANCE, 1, being(1), broken),
    );

    let view = stage_view(&state, NOW);

    assert_eq!(view.ambiance.len(), 1, "only the valid ambiance folded");
    assert_eq!(view.coverage.facts_matched, 2);
    assert_eq!(view.coverage.facts_decoded, 1);
    assert_eq!(view.coverage.undecodable_facts, 1);
    assert!(view.coverage.view_is_missing_facts());
    assert_eq!(view.coverage.verdict(), "payloads_unreadable");
}
