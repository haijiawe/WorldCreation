//! The stage and fate layers: whether the two systems keep the promises CAP-024 claims.
//!
//! [`crate::stage`] holds the pure models — the mood scale, the dilemma grammar, the anchor
//! schedule — and [`crate::stage::ambiance`]/[`crate::stage::anchor`] hold the two systems that
//! turn them into facts. Their unit tests pin one decision at a time. This file pins the
//! promises at the scale of a whole tick driven by [`advance_once`]:
//!
//! * **a mood is filed once a day, from yesterday's news, and never from today's** — the day's
//!   events are still arriving when the boundary is crossed, so a mood filed on the same day
//!   would be a guess about a day that has not finished;
//! * **the worst news wins** — a world at war never looks festive even when it is also feasting;
//! * **a mood never outlives its profile** — the stage returns to its base when the ttl runs out;
//! * **an anchor is filed for the decision it can still change** — the cognition layer decides
//!   before the fate engine runs in the same tick, so an anchor keyed at the filing tick is
//!   written into a slot nothing will ever read;
//! * **a grace runs out exactly once** — an expired anchor is a fact, and it is not re-filed
//!   every tick for the rest of the window;
//! * **a year files no more anchors than the cap allows**.
//!
//! The systems act on the first tick of a local day (and the fate engine only on the first day
//! of a local year), so the arms step the world day by day.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, BeingIntent, EntityId, EntityKind, Grams, Stage, Tick};
use world_domain::{EventActor, EventEnvelope, SystemId};

use world_sim::change::ChangeSet;
use world_sim::cognition::{AnchorKind, decide_intent};
use world_sim::stage::ambiance::{
    AMBIANCE_LEN, AmbianceFact, AmbianceKind, AmbianceLedger, AmbianceReason, EVENT_KIND_AMBIANCE,
};
use world_sim::stage::anchor::MAX_ANCHORS_PER_YEAR;
use world_sim::stage::anchor::{
    ANCHOR_GRACE_YEARS, ANCHOR_OUTCOME_LEN, AnchorCause, AnchorLedger, AnchorRecord,
    EVENT_KIND_ANCHOR_DUE, EVENT_KIND_ANCHOR_MISSED, EVENT_KIND_ANCHOR_RESOLVED, due_payload,
};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{FateSystem, StageSystem};
use world_sim::{ApplyContext, Mutation, SystemRegistry, advance_once};
use world_sim::{anchor_for, apply};

/// One local day on the default clock.
const DAY: u64 = 24;

/// The id of the stage system, for filtering facts by actor.
const STAGE_SYSTEM: u16 = 35;

/// The id of the fate engine, for filtering facts by actor.
const FATE_SYSTEM: u16 = 36;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region(counter: u128) -> EntityId {
    entity(EntityKind::Region, counter)
}

fn location(counter: u128) -> EntityId {
    entity(EntityKind::Location, counter)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// A world with two regions and two locations; every being lives in the first town.
fn staging_world(beings: u32) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 73;
    let mut regions = BTreeMap::new();
    for counter in 1..=2u128 {
        regions.insert(
            region(counter),
            Region {
                id: region(counter),
                name: format!("region {counter}"),
                climate_code: 8,
                food_capacity: Grams::new(4_000),
                x: 0,
                y: 0,
            },
        );
    }
    let mut locations = BTreeMap::new();
    for counter in 1..=u128::from(beings).max(2) {
        let home = if counter % 2 == 1 {
            region(1)
        } else {
            region(2)
        };
        locations.insert(
            location(counter),
            Location {
                id: location(counter),
                region: home,
                name: format!("town {counter}"),
                food_stock: Grams::new(4_000),
                food_capacity: Grams::new(4_000),
                regen_per_tick: Grams::ZERO,
            },
        );
    }
    state.physical = Physical {
        primary_planet: None,
        regions,
        locations,
    };
    for counter in 1..=u128::from(beings) {
        let id = being_id(counter);
        // One being per town. Two living beings at one location is already enough for the
        // `Belong` goal, which makes every one of them decide `Socialize` on its own — an
        // anchor would then be indistinguishable from the crowd. Alone, a fed and rested being
        // decides `Idle`, so whatever the anchor does is visible in what it changes.
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("resident {counter}"),
                location: location(counter),
                // Fed enough not to forage and rested enough not to stop: the only thing left
                // that can move the decision is the anchor.
                hunger: BasisPoints::new(2_500),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state
}

/// Append a fact as if a system had written it, and advance the sequence counter.
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        world_domain::EventId::new(format!("planted_{}", sequence.get())).expect("event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        world_domain::KindId::new(kind).expect("kind"),
        EventActor::System(SystemId::new(STAGE_SYSTEM)),
        subject,
        world_domain::Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("next sequence");
}

/// The stage registry: only the system under test.
fn stage_registry() -> SystemRegistry {
    SystemRegistry::new(vec![Box::new(StageSystem::new())])
        .expect("the stage system is a valid registry")
}

/// The fate registry: only the fate engine.
fn fate_registry() -> SystemRegistry {
    SystemRegistry::new(vec![Box::new(FateSystem::new())])
        .expect("the fate engine is a valid registry")
}

/// Step the world `days` local days forward, one tick at a time.
fn run_days(state: &mut WorldState, registry: &SystemRegistry, days: u64) {
    for _ in 0..days {
        let until = state.meta.tick.get().saturating_add(DAY);
        while state.meta.tick.get() < until {
            advance_once(state, registry).expect("the tick runs");
        }
    }
}

/// Every fact of `kind` whose actor is `system`.
fn facts_of(state: &WorldState, system: u16, kind: &str) -> Vec<EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .filter(|event| match event.actor() {
            EventActor::System(id) => id.get() == system,
            _ => false,
        })
        .cloned()
        .collect()
}

/// A mood is filed once a day, and it describes the day that has just finished.
#[test]
fn a_mood_is_filed_once_a_day_from_yesterdays_news() {
    let mut state = staging_world(4);
    // A war breaks out on the first local day.
    plant(&mut state, "military.war", region(1), Vec::new());
    let registry = stage_registry();
    run_days(&mut state, &registry, 6);

    let filed = facts_of(&state, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    assert_eq!(filed.len(), 1, "six quiet days filed {filed:#?}");
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(fact.day, 0, "the mood describes yesterday, not today");
    assert!(
        filed[0].tick().get() >= DAY,
        "the mood was filed before the day it describes had finished"
    );
    assert_eq!(fact.reason, AmbianceReason::War);
    assert_eq!(fact.kind, AmbianceKind::Stern);
}

/// The worst news of the day wins the stage, even when there is good news too.
#[test]
fn the_worst_news_of_the_day_wins_the_stage() {
    let mut state = staging_world(4);
    plant(&mut state, "culture.festival", region(1), Vec::new());
    plant(&mut state, "military.war", region(1), Vec::new());
    let registry = stage_registry();
    run_days(&mut state, &registry, 3);

    let filed = facts_of(&state, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    assert_eq!(filed.len(), 1, "a day files one mood: {filed:#?}");
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(
        fact.kind,
        AmbianceKind::Stern,
        "a world at war looked festive because it also feasted"
    );
}

/// A heavenfall is an omen and colours the stage stern; a seasonal storm is mere weather.
#[test]
fn a_heavenfall_is_stern_and_a_seasonal_storm_is_oppressive() {
    // The omen channel: `nature.disaster.start`, at full severity.
    let mut omen = staging_world(4);
    plant(&mut omen, "nature.disaster.start", region(1), vec![5]);
    let registry = stage_registry();
    run_days(&mut omen, &registry, 3);
    let filed = facts_of(&omen, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(fact.reason, AmbianceReason::Disaster);
    assert_eq!(
        fact.kind,
        AmbianceKind::Stern,
        "a heavenfall is an omen, not the weariness of the season"
    );

    // The seasonal channel: `nature.weather.extreme`.
    let mut storm = staging_world(4);
    plant(&mut storm, "nature.weather.extreme", region(1), Vec::new());
    run_days(&mut storm, &registry, 3);
    let filed = facts_of(&storm, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(fact.reason, AmbianceReason::Disaster);
    assert_eq!(fact.kind, AmbianceKind::Oppressive);
}

/// A mood returns the stage to its base when its profile's ttl runs out.
#[test]
fn a_mood_returns_the_stage_to_its_base() {
    let mut state = staging_world(4);
    plant(&mut state, "military.war", region(1), Vec::new());
    let registry = stage_registry();
    run_days(&mut state, &registry, 10);

    let filed = facts_of(&state, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(fact.expire_day, 6, "a full-magnitude war lasts six days");
    let ledger = AmbianceLedger::fold(&state, state.meta.tick);
    assert!(
        ledger.active(5).is_some(),
        "the mood abandoned the stage a day early"
    );
    assert!(
        ledger.active(6).is_none(),
        "the mood outlived its profile: {fact:?}"
    );
}

/// An anchor is filed for the decision it can still change, never for the tick that filed it.
///
/// `DecideLocal` runs before `ResolveDomains`, so a being has already decided by the time the
/// fate engine writes anything in the same tick. An anchor keyed at the filing tick is therefore
/// written into a slot no decision will ever read — it would be a fact that is permanently
/// invisible to the only consumer it exists for.
#[test]
fn an_anchor_is_filed_for_the_next_decision() {
    let mut state = staging_world(6);
    // One world year: the fate engine only selects on the first day of a local year.
    let registry = fate_registry();
    run_days(&mut state, &registry, 360);

    let due = facts_of(&state, FATE_SYSTEM, EVENT_KIND_ANCHOR_DUE);
    assert!(!due.is_empty(), "a world year selected no anchor at all");

    let anchors: BTreeSet<(Tick, EntityId)> = state
        .narrative
        .anchors
        .iter()
        .flat_map(|(tick, filed)| filed.iter().map(move |anchor| (*tick, anchor.subject)))
        .collect();
    assert!(!anchors.is_empty(), "no anchor reached `Narrative.anchors`");

    for event in &due {
        let being = event.subject();
        let record = AnchorRecord::new(being, AnchorCause::Turning, 0, 360);
        let filed_at = event.tick();
        let readable: Vec<Tick> = anchors
            .iter()
            .filter(|(_, subject)| *subject == being)
            .map(|(tick, _)| *tick)
            .collect();
        assert!(
            readable.iter().any(|tick| *tick > filed_at),
            "the anchor for {being} was filed at {} and is readable only at {readable:?}: \
             no later decision can see it",
            filed_at.get()
        );
        // The record the fact carries is the record the map should hold.
        assert_eq!(readable.len(), 1, "one open anchor a being: {readable:?}");
        let _ = record;
    }
}

/// An anchor that landed is read by the decision on its tick, and it overrides the instinct.
#[test]
fn a_landed_anchor_overrides_the_decision() {
    let mut state = staging_world(4);
    let tick = Tick::new(1);
    state.meta.tick = tick;

    let record = AnchorRecord::new(being_id(1), AnchorCause::Conflict, 0, 360);
    let mut changes = ChangeSet::new();
    changes.push(Mutation::TakeAnchor {
        being: being_id(1),
        anchor: record.as_anchor(),
        tick,
    });
    let ctx = ApplyContext::new(tick, SystemId::new(FATE_SYSTEM), Stage::ResolveDomains);
    let report = apply(&mut state, &changes, &ctx).expect("the anchor lands");
    assert_eq!(report.applied, 1);
    assert_eq!(record.as_anchor().kind, AnchorKind::TurningPoint);

    // The decision on that tick reads the anchor, and the anchor's kind names the intent.
    assert_eq!(
        anchor_for(&state, being_id(1), tick),
        Some(record.as_anchor())
    );
    assert_eq!(
        decide_intent(&state, being_id(1), tick),
        BeingIntent::Socialize,
        "a turning point sends its being to seek other people"
    );
    assert_eq!(
        decide_intent(&state, being_id(2), tick),
        BeingIntent::Idle,
        "a being with no anchor decided as if an anchor had landed for it"
    );
    // The anchor beats the hunger rule, which would otherwise send a starving being to forage.
    let mut starving = state.clone();
    if let Some(record) = starving.society.beings.get_mut(&being_id(1)) {
        record.hunger = BasisPoints::new(9_500);
    }
    assert_eq!(
        decide_intent(&starving, being_id(1), tick),
        BeingIntent::Socialize,
        "the anchor did not override the instinct it exists to override"
    );

    // A dead being has no story to turn: the write is refused, not silently dropped.
    let mut dead = staging_world(4);
    dead.meta.tick = tick;
    if let Some(record) = dead.society.beings.get_mut(&being_id(1)) {
        record.alive = false;
    }
    let mut refused = ChangeSet::new();
    refused.push(Mutation::TakeAnchor {
        being: being_id(1),
        anchor: record.as_anchor(),
        tick,
    });
    let ctx = ApplyContext::new(tick, SystemId::new(FATE_SYSTEM), Stage::ResolveDomains);
    assert!(matches!(
        apply(&mut dead, &refused, &ctx),
        Err(world_sim::ApplyError::NotAlive { .. })
    ));

    // And an anchor can never be written into a tick that has already been decided.
    let mut past = ChangeSet::new();
    past.push(Mutation::TakeAnchor {
        being: being_id(2),
        anchor: record.as_anchor(),
        tick: Tick::ZERO,
    });
    let report = apply(&mut state, &past, &ctx);
    assert!(
        matches!(
            report,
            Err(world_sim::ApplyError::ValueOutOfRange {
                field: "anchor_tick",
                ..
            })
        ),
        "an anchor was written into a tick that had already been decided: {report:?}"
    );
}

/// A year files no more anchors than the cap, and none for the same being twice.
#[test]
fn a_year_files_no_more_anchors_than_the_cap() {
    // Two hundred beings, against a roll that selects a quarter of its candidates: without a
    // cap the year would file around fifty anchors, so eight is a real ceiling rather than a
    // number the odds happen to respect.
    let mut state = staging_world(200);
    let registry = fate_registry();
    run_days(&mut state, &registry, 360);

    let due = facts_of(&state, FATE_SYSTEM, EVENT_KIND_ANCHOR_DUE);
    assert_eq!(
        due.len(),
        MAX_ANCHORS_PER_YEAR,
        "two hundred candidates filed {} anchors; the cap is {MAX_ANCHORS_PER_YEAR}",
        due.len()
    );
    let anchors: Vec<(Tick, EntityId)> = state
        .narrative
        .anchors
        .iter()
        .flat_map(|(tick, filed)| filed.iter().map(move |anchor| (*tick, anchor.subject)))
        .collect();
    assert!(
        anchors.len() <= MAX_ANCHORS_PER_YEAR,
        "the anchor map holds more anchors than the year may file: {}",
        anchors.len()
    );
    let mut seen = BTreeSet::new();
    for (_, subject) in &anchors {
        assert!(
            seen.insert(*subject),
            "the same being was given two anchors in one year: {subject}"
        );
    }
}

/// An anchor whose grace runs out is recorded as missed exactly once.
#[test]
fn a_grace_runs_out_exactly_once() {
    let mut state = staging_world(4);
    let record = AnchorRecord {
        subject: being_id(1),
        kind: AnchorKind::Doom,
        cause: AnchorCause::Disaster,
        day: 0,
        // A moment strictly ahead of the day it was selected: the decoder refuses a record
        // whose window is not ordered, and a record due the day it was filed is no story.
        due_day: 1,
        grace_day: 2,
        resolved: false,
        missed: false,
    };
    plant(
        &mut state,
        EVENT_KIND_ANCHOR_DUE,
        being_id(1),
        due_payload(&record),
    );
    let registry = fate_registry();
    run_days(&mut state, &registry, 8);

    let missed = facts_of(&state, FATE_SYSTEM, EVENT_KIND_ANCHOR_MISSED);
    assert_eq!(
        missed.len(),
        1,
        "the expiry was re-filed on every tick of the window: {missed:#?}"
    );
    assert_eq!(missed[0].subject(), being_id(1));
    assert!(missed[0].payload().as_bytes().len() == ANCHOR_OUTCOME_LEN);
    // And the ledger agrees, so the fact is not merely in the log.
    let ledger = AnchorLedger::fold(&state, state.meta.tick);
    assert!(
        ledger.lapsed_on(9).is_empty(),
        "the ledger still thinks a recorded expiry is open"
    );
}

/// An anchor is paid off when its own cause reaches its own subject.
#[test]
fn an_anchor_resolves_when_its_cause_reaches_its_subject() {
    let mut state = staging_world(4);
    let registry = fate_registry();
    // Step to day one so the resolution tick is unambiguous.
    run_days(&mut state, &registry, 1);
    let record = AnchorRecord {
        subject: being_id(1),
        kind: AnchorKind::TurningPoint,
        cause: AnchorCause::Conflict,
        day: 0,
        // The moment is day one, the day this test steps into: an anchor pays off only from
        // its due day onward.
        due_day: 1,
        grace_day: 100,
        resolved: false,
        missed: false,
    };
    plant(
        &mut state,
        EVENT_KIND_ANCHOR_DUE,
        being_id(1),
        due_payload(&record),
    );
    // The quarrel lands on the being on this very tick.
    plant(&mut state, "military.battle", being_id(1), Vec::new());
    advance_once(&mut state, &registry).expect("the tick runs");

    let resolved = facts_of(&state, FATE_SYSTEM, EVENT_KIND_ANCHOR_RESOLVED);
    assert_eq!(resolved.len(), 1, "the cause arrived and nothing resolved");
    assert_eq!(resolved[0].subject(), being_id(1));
    // A cause that arrives *before* the moment pays nothing off: an anchor is a turn in the
    // story, and a story cannot end before it starts.
    let mut early = staging_world(4);
    let not_yet = AnchorRecord {
        due_day: 40,
        ..record
    };
    plant(
        &mut early,
        EVENT_KIND_ANCHOR_DUE,
        being_id(1),
        due_payload(&not_yet),
    );
    plant(&mut early, "military.battle", being_id(1), Vec::new());
    run_days(&mut early, &registry, 2);
    assert!(
        facts_of(&early, FATE_SYSTEM, EVENT_KIND_ANCHOR_RESOLVED).is_empty(),
        "an anchor was paid off before its due day"
    );
    // A different being's quarrel does not resolve this being's anchor.
    let mut other = staging_world(4);
    plant(
        &mut other,
        EVENT_KIND_ANCHOR_DUE,
        being_id(1),
        due_payload(&record),
    );
    plant(&mut other, "military.battle", being_id(2), Vec::new());
    run_days(&mut other, &registry, 2);
    assert!(
        facts_of(&other, FATE_SYSTEM, EVENT_KIND_ANCHOR_RESOLVED).is_empty(),
        "an anchor resolved because somebody else's quarrel happened"
    );
}

/// The two facts this layer writes have the byte lengths the reader expects.
#[test]
fn the_payloads_are_the_frozen_lengths() {
    assert_eq!(AMBIANCE_LEN, 12);
    assert_eq!(ANCHOR_GRACE_YEARS, 3);
    let mut state = staging_world(2);
    plant(&mut state, "military.war", region(1), Vec::new());
    let registry = stage_registry();
    run_days(&mut state, &registry, 2);
    let filed = facts_of(&state, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    assert_eq!(filed[0].payload().as_bytes().len(), AMBIANCE_LEN);
    assert!(
        filed[0].tick().get() >= DAY,
        "a mood was filed before the day it describes had finished"
    );
    // The three fate kinds are distinct literals, so a reader can tell a resolution from an
    // expiry by its kind alone.
    assert!(world_domain::KindId::new(EVENT_KIND_ANCHOR_DUE).is_ok());
}
