//! Contract tests for the politics read model.
//!
//! The three politics ledgers are folded from a [`WorldState`] rather than from a bare slice, so
//! every test here builds a real state with the factions and beings the ledgers resolve their
//! records against, then commits the facts through the layer's own `to_payload`.

use app_api::views::politics::politics_view;
use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, KindId,
    Payload, SystemId, Tick, WorldId,
};
use world_sim::politics::bureaucracy::{
    Appointment, Corruption, EVENT_KIND_APPOINTMENT, EVENT_KIND_CORRUPTION, EVENT_KIND_EXAM,
    EVENT_KIND_FACTIONALISM, EVENT_KIND_REMOVAL, EVENT_KIND_REVIEW, Exam, Factionalism, OfficePath,
    Removal, RemovalCause, Review,
};
use world_sim::politics::diplomacy::{
    DiplomacyAction, EVENT_KIND_ENVOY_RESULT, EVENT_KIND_ENVOY_SENT, EVENT_KIND_MARRIAGE,
    EVENT_KIND_TREATY, Envoy, EnvoyOutcome, EnvoyResult, Marriage, Treaty,
};
use world_sim::politics::dynasty::{
    CivilWar, Dynastic, DynastyCause, DynastyPhase, DynastyTurn, EVENT_KIND_ASCENDED,
    EVENT_KIND_CIVIL_WAR, EVENT_KIND_EXTINCT, EVENT_KIND_MANDATE, EVENT_KIND_SUCCESSOR,
    EVENT_KIND_TURN, Fall, Mandate, MandateCause, Succession,
};
use world_sim::retention;
use world_sim::society::Faction;
use world_sim::state::WorldState;

const SYSTEM: u16 = 29;

fn being(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
}

fn faction(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Faction, counter).expect("valid identifier")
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

/// A state with two named factions and three named beings, so the view can resolve displayed
/// names instead of returning bare identifiers everywhere.
fn court() -> WorldState {
    let mut state = WorldState::default();
    for (id, name) in [
        (faction(1), "The Azure Court"),
        (faction(2), "The Salt League"),
    ] {
        state.society.factions.insert(
            id,
            Faction {
                id,
                name: name.to_owned(),
                founded_tick: Tick::ZERO,
                strength: BasisPoints::new(500),
            },
        );
    }
    for (id, name) in [
        (being(1), "Wei Lan"),
        (being(2), "Tan Ru"),
        (being(3), "Mi Zhao"),
    ] {
        state.society.beings.insert(
            id,
            world_sim::state::Being {
                id,
                name: name.to_owned(),
                location: EntityId::from_parts(EntityKind::Location, 1).expect("valid location"),
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(800),
                alive: true,
            },
        );
    }
    state
}

/// One fact of every kind the politics layers write.
fn commit_a_full_court(state: &mut WorldState) -> u32 {
    let facts: Vec<(&str, EntityId, Vec<u8>)> = vec![
        (
            EVENT_KIND_APPOINTMENT,
            being(1),
            Appointment {
                being: being(1),
                grade: 5,
                path: OfficePath::Court,
                day: 10,
            }
            .to_payload(),
        ),
        // The second appointment exists so the removal below has an office to land on: the
        // bureaucracy ledger only records a removal for a being it saw appointed first.
        (
            EVENT_KIND_APPOINTMENT,
            being(2),
            Appointment {
                being: being(2),
                grade: 3,
                path: OfficePath::Cultivation,
                day: 11,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_REMOVAL,
            being(2),
            Removal {
                being: being(2),
                cause: RemovalCause::Demoted,
                day: 12,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_EXAM,
            being(1),
            Exam {
                being: being(1),
                grade: 9,
                score: 800,
                day: 15,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_REVIEW,
            being(1),
            Review {
                being: being(1),
                before: 5,
                after: 6,
                day: 20,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_CORRUPTION,
            being(1),
            Corruption {
                being: being(1),
                amount: 40,
                caught: true,
                day: 25,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_FACTIONALISM,
            faction(1),
            Factionalism {
                faction: faction(1),
                casualties: 3,
                day: 30,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_ENVOY_SENT,
            faction(1),
            Envoy {
                from: faction(1),
                to: faction(2),
                action: DiplomacyAction::Aid,
                day: 40,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_ENVOY_RESULT,
            faction(1),
            EnvoyOutcome {
                pair: (faction(1), faction(2)),
                result: EnvoyResult::Accepted,
                day: 41,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_MARRIAGE,
            faction(1),
            Marriage {
                pair: (faction(1), faction(2)),
                first: being(1),
                second: being(3),
                day: 45,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_TREATY,
            faction(1),
            Treaty {
                pair: (faction(1), faction(2)),
                action: DiplomacyAction::Peace,
                day: 50,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_ASCENDED,
            faction(1),
            Dynastic {
                faction: faction(1),
                era: 0,
                day: 5,
                power: 40,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_TURN,
            faction(1),
            DynastyTurn {
                faction: faction(1),
                from: DynastyPhase::Founding,
                to: DynastyPhase::Flourishing,
                day: 55,
                power: 50,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_MANDATE,
            faction(1),
            Mandate {
                faction: faction(1),
                points: 20,
                cause: MandateCause::Growth,
                day: 56,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_EXTINCT,
            faction(2),
            Fall {
                faction: faction(2),
                cause: DynastyCause::PowerCollapse,
                day: 57,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_SUCCESSOR,
            faction(1),
            Succession {
                from: faction(1),
                to: faction(2),
                day: 58,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_CIVIL_WAR,
            faction(1),
            CivilWar {
                winner: faction(1),
                loser: faction(2),
                day: 59,
            }
            .to_payload(),
        ),
    ];
    let count = u32::try_from(facts.len()).expect("small table");
    for (sequence, (kind, subject, payload)) in facts.into_iter().enumerate() {
        let sequence = u32::try_from(sequence).expect("small table");
        commit(state, envelope(kind, sequence, subject, payload));
    }
    count
}

#[test]
fn a_synthetic_log_folds_every_politics_fact_into_a_record() {
    let mut state = court();
    let expected = commit_a_full_court(&mut state);

    let view = politics_view(&state, Tick::ZERO);

    assert_eq!(view.coverage.facts_matched, expected);
    assert_eq!(view.coverage.facts_decoded, expected);
    assert_eq!(view.coverage.verdict(), "complete");

    assert_eq!(view.offices.len(), 1);
    assert_eq!(view.offices[0].being, being(1).to_base32());
    assert_eq!(view.offices[0].being_name.as_deref(), Some("Wei Lan"));
    assert_eq!(view.offices[0].grade, 5);
    assert_eq!(view.offices[0].path, OfficePath::Court.as_str());
    assert_eq!(view.removals.len(), 1);
    assert_eq!(view.removals[0].being, being(2).to_base32());
    assert_eq!(view.removals[0].cause, RemovalCause::Demoted.as_str());

    assert_eq!(view.exams.len(), 1);
    assert_eq!(view.exams[0].score, 800);
    assert_eq!(view.reviews.len(), 1);
    assert!(!view.reviews[0].unchanged);
    assert_eq!(view.reviews[0].after, 6);
    assert_eq!(view.corruption.len(), 1);
    assert!(view.corruption[0].caught);
    assert_eq!(view.corruption[0].amount, 40);
    assert_eq!(view.factionalism.len(), 1);
    assert_eq!(
        view.factionalism[0].faction_name.as_deref(),
        Some("The Azure Court")
    );
    assert_eq!(view.factionalism[0].casualties, 3);

    assert_eq!(view.envoys.len(), 1);
    assert_eq!(view.envoys[0].action, DiplomacyAction::Aid.as_str());
    assert_eq!(view.envoy_outcomes.len(), 1);
    assert_eq!(
        view.envoy_outcomes[0].result,
        EnvoyResult::Accepted.as_str()
    );
    assert_eq!(view.marriages.len(), 1);
    assert_eq!(view.treaties.len(), 1);
    assert_eq!(view.treaties[0].action, DiplomacyAction::Peace.as_str());

    assert_eq!(view.ascensions.len(), 1);
    assert_eq!(view.turns.len(), 1);
    assert_eq!(view.turns[0].to, DynastyPhase::Flourishing.as_str());
    assert_eq!(view.mandates.len(), 1);
    assert_eq!(view.mandates[0].points, 20);
    assert_eq!(view.falls.len(), 1);
    assert_eq!(view.successions.len(), 1);
    assert_eq!(view.civil_wars.len(), 1);
    assert_eq!(view.civil_wars[0].winner, faction(1).to_base32());
    assert_eq!(view.current_dynasty, Some(faction(1).to_base32()));
    assert_eq!(
        view.current_dynasty_name.as_deref(),
        Some("The Azure Court")
    );

    assert_eq!(
        view.standings.len(),
        2,
        "one standing per faction in the world"
    );
    assert_eq!(
        view.relations.len(),
        1,
        "one relation per unordered faction pair"
    );
    assert_eq!(view.relations[0].first, faction(1).to_base32());
    assert_eq!(view.relations[0].second, faction(2).to_base32());

    assert_eq!(view.window_start_day, 0);
    assert_eq!(
        view.window_days,
        u32::try_from(world_sim::culture::days_per_year(&state) * 12).expect("small window")
    );
}

#[test]
fn an_empty_log_is_reported_as_nothing_happened() {
    let view = politics_view(&WorldState::default(), Tick::ZERO);

    assert!(view.offices.is_empty());
    assert!(view.envoys.is_empty());
    assert!(view.ascensions.is_empty());
    assert!(view.standings.is_empty());
    assert!(view.relations.is_empty());
    assert!(view.current_dynasty.is_none());
    assert_eq!(view.coverage.events_committed, 0);
    assert!(!view.coverage.is_completely_pruned());
    assert_eq!(view.coverage.verdict(), "no_facts_written");
}

#[test]
fn a_pruned_log_is_distinguishable_from_a_quiet_world() {
    let mut state = court();
    commit_a_full_court(&mut state);
    let committed = state.narrative.next_sequence.get();

    state.narrative.events.clear();

    let view = politics_view(&state, Tick::ZERO);
    assert!(view.offices.is_empty());
    assert!(view.civil_wars.is_empty());
    assert_eq!(view.coverage.events_committed, committed);
    assert_eq!(view.coverage.pruned_events, committed);
    assert!(view.coverage.is_completely_pruned());
    assert_eq!(view.coverage.verdict(), "log_pruned");
    assert!(view.coverage.view_is_missing_facts());
    assert_ne!(
        view.coverage.verdict(),
        politics_view(&WorldState::default(), Tick::ZERO)
            .coverage
            .verdict()
    );
}

#[test]
fn politics_facts_are_durable_under_the_retention_policy() {
    let mut state = court();
    let expected = commit_a_full_court(&mut state);

    let plan = retention::prune(&mut state, 0);

    assert_eq!(plan.drop, 0);
    assert_eq!(
        state.narrative.events.len(),
        usize::try_from(expected).expect("small")
    );
    let view = politics_view(&state, Tick::ZERO);
    assert_eq!(view.coverage.pruned_events, 0);
    assert_eq!(view.offices.len(), 1);
    assert_eq!(view.civil_wars.len(), 1);
}

#[test]
fn a_payload_that_decodes_to_an_invalid_record_is_reported() {
    let mut state = court();
    commit(
        &mut state,
        envelope(
            EVENT_KIND_APPOINTMENT,
            0,
            being(1),
            Appointment {
                being: being(1),
                grade: 5,
                path: OfficePath::Court,
                day: 10,
            }
            .to_payload(),
        ),
    );
    // Grade 0 is out of the crate's `GRADE_MIN..=GRADE_MAX` range, so the record does not decode
    // even though the payload has the right length.
    commit(
        &mut state,
        envelope(
            EVENT_KIND_APPOINTMENT,
            1,
            being(1),
            Appointment {
                being: being(1),
                grade: 0,
                path: OfficePath::Court,
                day: 11,
            }
            .to_payload(),
        ),
    );

    let view = politics_view(&state, Tick::ZERO);

    assert_eq!(view.offices.len(), 1, "only the valid appointment folded");
    assert_eq!(view.coverage.facts_matched, 2);
    assert_eq!(view.coverage.facts_decoded, 1);
    assert_eq!(view.coverage.undecodable_facts, 1);
    assert!(view.coverage.view_is_missing_facts());
    assert_eq!(view.coverage.verdict(), "payloads_unreadable");
}
