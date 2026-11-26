//! Contract tests for the military read model.
//!
//! The military layers fold straight from a [`WorldState`] (`WarLedger::fold`, `RankLedger::fold`,
//! and `SiegeLedger::fold` over the wars), so these tests build a real state with factions in it
//! and commit facts through the layer's own `to_payload`.

use app_api::views::military::military_view;
use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, KindId,
    Payload, SystemId, Tick, WorldId,
};
use world_sim::military::rank::{EVENT_KIND_RANK, Rank, RankCause};
use world_sim::military::war::{
    Battle, EVENT_KIND_BATTLE, EVENT_KIND_PEACE, EVENT_KIND_WAR, Peace, War, WarCause, WarIntensity,
};
use world_sim::retention;
use world_sim::society::{Faction, TechNode};
use world_sim::state::WorldState;

const SYSTEM: u16 = 31;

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

fn three_powers() -> WorldState {
    let mut state = WorldState::default();
    for (id, name) in [
        (faction(1), "The Iron March"),
        (faction(2), "The River Pact"),
        (faction(3), "The Hill Clans"),
    ] {
        state.society.factions.insert(
            id,
            Faction {
                id,
                name: name.to_owned(),
                founded_tick: Tick::ZERO,
                strength: BasisPoints::new(750),
            },
        );
    }
    state.society.beings.insert(
        being(1),
        world_sim::state::Being {
            id: being(1),
            name: "Sergeant Bao".to_owned(),
            location: EntityId::from_parts(EntityKind::Location, 1).expect("valid location"),
            hunger: BasisPoints::new(100),
            energy: BasisPoints::new(900),
            alive: true,
        },
    );
    // Two known technologies put the equipment level at 2, so the bonus is checkable rather than
    // "whatever the default happens to be".
    state.civilization.discovered.insert(TechNode::Fire);
    state.civilization.discovered.insert(TechNode::Agriculture);
    state
}

/// One fact of every kind the military layers write: two wars (the second one ended in peace so
/// both a live war and a peace are visible), one siege battle, and two promotions.
fn commit_a_campaign(state: &mut WorldState) -> u32 {
    let facts: Vec<(&str, EntityId, Vec<u8>)> = vec![
        (
            EVENT_KIND_WAR,
            faction(1),
            War {
                pair: (faction(1), faction(2)),
                day: 10,
                cause: WarCause::Border,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_BATTLE,
            faction(1),
            Battle {
                pair: (faction(1), faction(2)),
                day: 20,
                intensity: WarIntensity::Limited,
                low_won: true,
                siege: true,
                attacker: 3_000,
                defender: 1_000,
                casualties: 4,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_WAR,
            faction(2),
            War {
                pair: (faction(2), faction(3)),
                day: 25,
                cause: WarCause::Ambition,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_PEACE,
            faction(2),
            Peace {
                pair: (faction(2), faction(3)),
                day: 40,
                days: 30,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_RANK,
            being(1),
            Rank {
                being: being(1),
                rung: 4,
                day: 30,
                cause: RankCause::Merit,
            }
            .to_payload(),
        ),
        (
            EVENT_KIND_RANK,
            being(1),
            Rank {
                being: being(1),
                rung: 2,
                day: 31,
                cause: RankCause::Decree,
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
fn a_synthetic_log_folds_wars_battles_peaces_ranks_and_sieges() {
    let mut state = three_powers();
    let expected = commit_a_campaign(&mut state);

    let view = military_view(&state);

    assert_eq!(view.coverage.facts_matched, expected);
    assert_eq!(view.coverage.facts_decoded, expected);
    assert_eq!(view.coverage.verdict(), "complete");

    // The peace on the second pair removed that war, so exactly one war is still standing.
    assert_eq!(view.wars.len(), 1);
    assert_eq!(view.wars[0].first, faction(1).to_base32());
    assert_eq!(view.wars[0].second, faction(2).to_base32());
    assert_eq!(view.wars[0].first_name.as_deref(), Some("The Iron March"));
    assert_eq!(view.wars[0].cause, WarCause::Border.as_str());
    assert_eq!(view.wars[0].day, 10);

    assert_eq!(view.battles.len(), 1);
    assert_eq!(view.battles[0].intensity, WarIntensity::Limited.as_str());
    assert!(view.battles[0].low_won);
    assert!(view.battles[0].siege);
    assert_eq!(view.battles[0].attacker, 3_000);
    assert_eq!(view.battles[0].defender, 1_000);
    assert_eq!(view.battles[0].casualties, 4);
    assert_eq!(view.battles[0].winner, faction(1).to_base32());
    assert_eq!(view.battles[0].loser, faction(2).to_base32());

    assert_eq!(view.peaces.len(), 1);
    assert_eq!(view.peaces[0].days, 30);

    assert_eq!(view.promotions, 2, "both promotions are recorded");
    assert_eq!(view.ranked_beings, 1, "one being holds both promotions");
    assert_eq!(view.ranks.len(), 2);
    assert_eq!(view.ranks[0].being, being(1).to_base32());
    assert_eq!(view.ranks[0].being_name.as_deref(), Some("Sergeant Bao"));
    assert_eq!(view.ranks[0].rung, 4);
    assert_eq!(
        view.ranks[0].rung_name,
        Rank {
            being: being(1),
            rung: 4,
            day: 30,
            cause: RankCause::Merit,
        }
        .name()
    );
    assert_eq!(view.ranks[0].cause, RankCause::Merit.as_str());

    // The siege is derived from the battle rather than logged, which is why it has no kind of its
    // own in the coverage table.
    assert_eq!(view.siege_count, 1);
    assert_eq!(view.sieges.len(), 1);
    assert_eq!(view.sieges_taken, 1);
    assert_eq!(view.sieges_held, 0);
    assert_eq!(view.sieges[0].defender, 1_000);

    assert_eq!(view.equipment_level, 2);
    assert_eq!(view.equipment_bonus_bp, 800);
    assert_eq!(view.armies.len(), 3, "one army per faction in the world");
    assert_eq!(
        view.armies[0].faction,
        faction(1).to_base32(),
        "armies are listed in faction id order"
    );
    assert_eq!(
        view.armies[0].strength,
        world_sim::military::army_strength(&state, faction(1)),
        "the row carries the strength the layer computes, not a re-derivation"
    );
    assert!(
        view.armies.iter().any(|army| army.strength > 0),
        "the world holds a living being, so some faction fields a non-zero army"
    );
}

#[test]
fn an_empty_log_is_reported_as_nothing_happened() {
    let view = military_view(&WorldState::default());

    assert!(view.wars.is_empty());
    assert!(view.battles.is_empty());
    assert!(view.peaces.is_empty());
    assert!(view.ranks.is_empty());
    assert!(view.sieges.is_empty());
    assert_eq!(view.promotions, 0);
    assert_eq!(view.siege_count, 0);
    assert!(view.armies.is_empty());
    assert_eq!(view.coverage.events_committed, 0);
    assert!(!view.coverage.is_completely_pruned());
    assert_eq!(view.coverage.verdict(), "no_facts_written");
}

#[test]
fn a_pruned_log_is_distinguishable_from_a_quiet_world() {
    let mut state = three_powers();
    commit_a_campaign(&mut state);
    let committed = state.narrative.next_sequence.get();

    state.narrative.events.clear();

    let view = military_view(&state);
    assert!(view.wars.is_empty());
    assert!(view.battles.is_empty());
    assert!(view.ranks.is_empty());
    assert_eq!(view.coverage.events_committed, committed);
    assert_eq!(view.coverage.pruned_events, committed);
    assert!(view.coverage.is_completely_pruned());
    assert!(view.coverage.view_is_missing_facts());
    assert_eq!(view.coverage.verdict(), "log_pruned");
    assert_ne!(
        view.coverage.verdict(),
        military_view(&WorldState::default()).coverage.verdict()
    );
}

#[test]
fn military_facts_are_durable_under_the_retention_policy() {
    let mut state = three_powers();
    let expected = commit_a_campaign(&mut state);

    let plan = retention::prune(&mut state, 0);

    assert_eq!(plan.drop, 0);
    assert_eq!(
        state.narrative.events.len(),
        usize::try_from(expected).expect("small")
    );
    let view = military_view(&state);
    assert_eq!(view.coverage.pruned_events, 0);
    assert_eq!(view.wars.len(), 1);
    assert_eq!(view.siege_count, 1);
}

#[test]
fn a_payload_that_decodes_to_an_invalid_record_is_reported() {
    let mut state = three_powers();
    commit(
        &mut state,
        envelope(
            EVENT_KIND_RANK,
            0,
            being(1),
            Rank {
                being: being(1),
                rung: 4,
                day: 30,
                cause: RankCause::Merit,
            }
            .to_payload(),
        ),
    );
    // Rung 0 is below the crate's `1..=RANK_MAX` range, so the record does not decode even though
    // the payload has the right length.
    commit(
        &mut state,
        envelope(
            EVENT_KIND_RANK,
            1,
            being(1),
            Rank {
                being: being(1),
                rung: 0,
                day: 31,
                cause: RankCause::Merit,
            }
            .to_payload(),
        ),
    );

    let view = military_view(&state);

    assert_eq!(view.ranked_beings, 1, "only the valid promotion folded");
    assert_eq!(view.coverage.facts_matched, 2);
    assert_eq!(view.coverage.facts_decoded, 1);
    assert_eq!(view.coverage.undecodable_facts, 1);
    assert!(view.coverage.view_is_missing_facts());
    assert_eq!(view.coverage.verdict(), "payloads_unreadable");
}
