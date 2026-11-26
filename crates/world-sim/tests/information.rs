//! Information: whether a message travels a bounded path and is recorded once per tick.
//!
//! [`world_sim::information`] owns the payloads and the rules;
//! [`world_sim::systems::information_system`] is the system that seeds and carries. This file
//! pins the two promises the capability matrix makes, at the scale of driven ticks:
//!
//! * **the path is bounded** — a message is born with its witnesses, spends at most
//!   [`information::MAX_HOPS`] hops, gains at most [`information::MAX_RECIPIENTS_PER_TICK`]
//!   recipients per hop, and then stops. A message never reaches the whole town;
//! * **repetition does not spam the log** — one hop fact per `(message, tick)`, and one record
//!   per `(message, being)`. A reader of the fact log never sees the same news twice in a tick,
//!   and never sees the same being learn the same news twice at all.
//!
//! # Why the meetings are scripted here
//!
//! A message travels along `being.contact` facts, so the test needs a meeting schedule it can
//! state. The real [`world_sim::systems::ContactSystem`] pairs the first eight beings of a
//! location with each other, four pairs a tick, and those eight are exactly the first eight
//! witnesses a death in that location is signed by — so on a single-location fixture the real
//! contact system can only ever pass news *inside* the block of people who already know it.
//! That is a property of the contact system, not of the information system, and it makes the
//! information system look bounded for the wrong reason.
//!
//! So the fixture keeps the real contact system and adds [`TownCrier`], a [`System`] that files
//! one `being.contact` fact a tick along a stated chain: the ninth being meets the tenth at tick
//! one, the tenth meets the eleventh at tick two, and so on. That is a town where people meet a
//! different neighbour every day, which is the only shape in which "how far can news travel?"
//! has an answer. The chain is longer than the hop budget on purpose: the edge that would carry
//! a fifth hop is in the log at tick five, and the assertion is that nothing travels it.
//!
//! There is no market in this town, so the scarcity rumour — the other way a message can be born
//! — can never fire, and every message in the log is a death. Two beings starve at different
//! speeds, so the test gets two messages at two different ticks: one at tick zero (hunger
//! 10 000 dies at once) and one at tick nine (hunger 9 500 climbs fifty basis points a tick).

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, Cadence, EntityId, EntityKind, EventActor, Grams, KindId, Payload, SchemaVersion,
    Stage, StateLens, SystemId, SystemMetaDescriptor, Tick,
};
use world_sim::information::{self, Delivery, Message};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{ContactSystem, InformationSystem, NeedsSystem};
use world_sim::{
    ChangeSet, EventDraft, Mutation, System, SystemContext, SystemError, SystemRegistry,
    advance_once,
};

/// How long the arms run. Both messages are born inside it and the hop budget is spent long
/// before the end, so a budget that has stopped binding shows up as *nothing happening*.
const TICKS: u64 = 24;

/// The documented hop budget. A literal on purpose: a test that compared against the constant
/// would silently agree with a widened constant and stop proving anything.
const HOP_BUDGET: u8 = 4;

/// The documented per-hop recipient budget, also literal.
const RECIPIENTS_PER_HOP: usize = 4;

/// The documented witness budget.
const WITNESSES: usize = 8;

/// The crier's id. It sits in [`Stage::Sense`], after the contact system (id 5), so its facts
/// land in the same tick as the real meetings and before the information system reads them.
const SYSTEM_TOWN_CRIER: SystemId = SystemId::new(30);

/// The meeting schedule, one pair a tick, starting at tick one. The first pair joins a witness of
/// the tick-zero death to a stranger; the rest walk the news outward one being at a time. The
/// last pairs exist only to prove that the ceiling holds when an edge is offered past it.
const MEETINGS: [(u128, u128); 12] = [
    (9, 10),
    (10, 11),
    (11, 12),
    (12, 13),
    (13, 14),
    (14, 15),
    (15, 16),
    (16, 17),
    (17, 18),
    (18, 19),
    (19, 20),
    (20, 21),
];

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn town() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// One location, no market, forty beings: two of them starve on schedule, the rest outlive the
/// window and provide the strangers the news walks toward.
fn town_world() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 54;
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(4_000),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            town(),
            Location {
                id: town(),
                region: region(),
                name: "town".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(4_000),
                regen_per_tick: Grams::ZERO,
            },
        )]),
    };
    for counter in 1..=40 {
        // One starves on the first tick, one on the ninth, the rest survive the window.
        let hunger = match counter {
            1 => 10_000,
            2 => 9_500,
            _ => 100,
        };
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: town(),
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
    }
    state
}

/// Files one meeting a tick, so the news has a path to walk.
#[derive(Clone, Copy, Debug, Default)]
struct TownCrier;

impl TownCrier {
    const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
        SYSTEM_TOWN_CRIER,
        Stage::Sense,
        &[StateLens::Society],
        &[StateLens::Narrative],
        Cadence::EVERY_TICK,
        SchemaVersion::CURRENT,
        false,
    );
}

impl System for TownCrier {
    fn meta(&self) -> &SystemMetaDescriptor {
        &Self::META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let tick = cx.tick.get();
        if tick == 0 {
            return Ok(());
        }
        let Some(&(first, second)) = usize::try_from(tick - 1)
            .ok()
            .and_then(|index| MEETINGS.get(index))
        else {
            return Ok(());
        };
        let kind = KindId::new(world_sim::systems::contact_system::EVENT_KIND_CONTACT).map_err(
            |source| SystemError::InvalidChange {
                system: SYSTEM_TOWN_CRIER,
                detail: source.to_string(),
            },
        )?;
        let (first, second) = (being_id(first), being_id(second));
        let mut payload = Vec::with_capacity(36);
        payload.extend_from_slice(&first.raw().to_le_bytes());
        payload.extend_from_slice(&second.raw().to_le_bytes());
        payload.extend_from_slice(&500_u32.to_le_bytes());
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind, EventActor::System(SYSTEM_TOWN_CRIER), first)
                .with_payload(Payload::new(payload)),
        });
        Ok(())
    }
}

fn registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(NeedsSystem::new()),
        Box::new(ContactSystem::new()),
        Box::new(TownCrier),
        Box::new(InformationSystem::new()),
    ])
    .expect("the information set is a valid registry")
}

/// Everything the log says about messages, hops and meetings, decoded.
struct Log {
    messages: Vec<Message>,
    deliveries: Vec<(Tick, Delivery)>,
    meetings: Vec<(Tick, EntityId, EntityId)>,
}

fn log(state: &WorldState) -> Log {
    let mut messages = Vec::new();
    let mut deliveries = Vec::new();
    let mut meetings = Vec::new();
    for event in &state.narrative.events {
        if let Some(message) = Message::from_event(event) {
            messages.push(message);
            continue;
        }
        if let Some(delivery) = Delivery::from_event(event) {
            deliveries.push((event.tick(), delivery));
            continue;
        }
        if event.kind().as_str() == world_sim::systems::contact_system::EVENT_KIND_CONTACT {
            let payload = event.payload().as_bytes();
            if payload.len() >= 32 {
                let first = u128::from_le_bytes(payload[0..16].try_into().expect("first block"));
                let second = u128::from_le_bytes(payload[16..32].try_into().expect("second block"));
                if let (Ok(first), Ok(second)) =
                    (EntityId::from_raw(first), EntityId::from_raw(second))
                {
                    meetings.push((event.tick(), first, second));
                }
            }
        }
    }
    Log {
        messages,
        deliveries,
        meetings,
    }
}

fn drive(ticks: u64) -> WorldState {
    let mut state = town_world();
    let registry = registry();
    for _ in 0..ticks {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    state
}

/// The hop facts of one message, oldest first.
fn hops_of(state: &WorldState, message_id: u64) -> Vec<(Tick, u8)> {
    log(state)
        .deliveries
        .into_iter()
        .filter(|(_, delivery)| delivery.message_id == message_id)
        .map(|(tick, delivery)| (tick, delivery.hops))
        .collect()
}

// ------------------------------------------------------------------------------ the birth

#[test]
fn a_death_becomes_one_message_signed_by_the_survivors() {
    let state = drive(TICKS);
    let log = log(&state);

    assert!(
        !log.messages.is_empty(),
        "a death in a crowded town must become news, otherwise nothing else here is exercised"
    );
    let mut ids: Vec<u64> = log.messages.iter().map(|message| message.id).collect();
    let unique: BTreeSet<u64> = ids.iter().copied().collect();
    assert_eq!(ids.len(), unique.len(), "one message per birth: {ids:?}");
    ids.sort_unstable();

    for message in &log.messages {
        assert_eq!(
            message.kind,
            information::MessageKind::Death,
            "no market in this town, so no scarcity rumour can be born: {message:?}"
        );
        assert!(
            !message.witnesses.is_empty(),
            "a message nobody witnessed cannot be told: {message:?}"
        );
        assert!(
            message.witnesses.len() <= WITNESSES,
            "at most {WITNESSES} witnesses: {} in {message:?}",
            message.witnesses.len()
        );
        let mut witnesses = message.witnesses.clone();
        let unique: BTreeSet<EntityId> = witnesses.iter().copied().collect();
        assert_eq!(
            witnesses.len(),
            unique.len(),
            "a witness list is a set: {message:?}"
        );
        witnesses.sort_unstable();
        assert_eq!(
            witnesses, message.witnesses,
            "witnesses are recorded in ascending id order: {message:?}"
        );
        assert!(
            !message.witnesses.contains(&message.origin),
            "the dead are not their own witnesses: {message:?}"
        );
    }
}

#[test]
fn a_death_on_the_first_tick_is_news_on_the_first_tick() {
    let state = drive(1);
    let log = log(&state);
    assert_eq!(log.messages.len(), 1, "one death, one message");
    assert_eq!(
        log.messages[0].origin_tick,
        Tick::ZERO,
        "the message is stamped with the tick of the fact, not a later one"
    );
    assert_eq!(
        log.deliveries.len(),
        0,
        "a message born this tick has not travelled yet: birth is hop zero"
    );
    assert_eq!(
        log.messages[0].witnesses.len(),
        WITNESSES,
        "the town is crowded, so the witness list fills to its budget"
    );
}

// ------------------------------------------------------------------------ the bounded path

#[test]
fn the_budgets_are_the_documented_ones() {
    assert_eq!(
        information::MAX_HOPS,
        HOP_BUDGET,
        "the documented budget is four hops; changing it changes this test"
    );
    assert_eq!(information::MAX_RECIPIENTS_PER_TICK, RECIPIENTS_PER_HOP);
    assert_eq!(information::MAX_WITNESSES, WITNESSES);
}

#[test]
fn news_walks_exactly_one_being_per_hop_and_stops_at_the_budget() {
    let state = drive(TICKS);
    let log = log(&state);

    let first = log.messages.first().expect("a message must exist").id;
    let hops = hops_of(&state, first);
    assert_eq!(
        hops.iter().map(|(_, hop)| *hop).collect::<Vec<_>>(),
        vec![1, 2, 3, 4],
        "the crier offers a new neighbour every tick, so the news walks one being a tick until \
         the budget runs out: {hops:?}"
    );

    // The fifth edge is in the log — the thirteenth being met the fourteenth at tick five — and
    // nothing travels it. This is the ceiling, stated as a fact rather than as a constant.
    let fifth = log
        .meetings
        .iter()
        .find(|(tick, _, _)| *tick == Tick::new(5))
        .expect("the fixture must offer a fifth hop");
    assert!(
        !log.deliveries
            .iter()
            .any(|(tick, delivery)| *tick == fifth.0 && delivery.message_id == first),
        "the message was still in the ledger at tick 5 but must not take a fifth hop: {fifth:?}"
    );

    for (tick, delivery) in &log.deliveries {
        assert!(
            delivery.hops >= 1 && delivery.hops <= HOP_BUDGET,
            "a hop is between one and {HOP_BUDGET}, got {} at tick {tick}",
            delivery.hops
        );
        assert!(
            !delivery.recipients.is_empty(),
            "an empty hop is not a fact worth recording: {delivery:?} at {tick}"
        );
        assert!(
            delivery.recipients.len() <= RECIPIENTS_PER_HOP,
            "at most {RECIPIENTS_PER_HOP} recipients in one hop, got {} at tick {tick}",
            delivery.recipients.len()
        );
    }
}

#[test]
fn a_message_advances_at_most_one_hop_per_tick() {
    let state = drive(TICKS);
    let log = log(&state);

    let mut by_message: BTreeMap<u64, Vec<(Tick, u8)>> = BTreeMap::new();
    for (tick, delivery) in &log.deliveries {
        by_message
            .entry(delivery.message_id)
            .or_default()
            .push((*tick, delivery.hops));
    }

    for (message_id, mut hops) in by_message {
        hops.sort_unstable();
        let mut previous: Option<(Tick, u8)> = None;
        for (tick, hop) in hops {
            match previous {
                None => assert_eq!(hop, 1, "message {message_id} starts at hop one, got {hop}"),
                Some((last_tick, last_hop)) => {
                    assert!(
                        tick > last_tick,
                        "one hop per tick: message {message_id} has two hops at tick {tick}"
                    );
                    assert_eq!(
                        hop,
                        last_hop + 1,
                        "message {message_id} skips from hop {last_hop} to {hop}"
                    );
                }
            }
            previous = Some((tick, hop));
        }
    }
}

#[test]
fn reach_is_bounded_by_the_witnesses_and_the_hop_budget() {
    let state = drive(TICKS);
    let log = log(&state);

    let mut believers: BTreeMap<u64, BTreeSet<EntityId>> = BTreeMap::new();
    for message in &log.messages {
        believers.insert(
            message.id,
            message
                .witnesses
                .iter()
                .copied()
                .collect::<BTreeSet<EntityId>>(),
        );
    }
    for (_, delivery) in &log.deliveries {
        believers
            .entry(delivery.message_id)
            .or_default()
            .extend(delivery.recipients.iter().copied());
    }

    // The bound the design promises: eight witnesses and four recipients at each of four hops.
    let ceiling = WITNESSES + RECIPIENTS_PER_HOP * HOP_BUDGET as usize;
    for (message_id, set) in &believers {
        assert!(
            set.len() <= ceiling,
            "message {message_id} reached {} beings, above the {ceiling} the budget allows",
            set.len()
        );
    }

    // And the fixture shows the bound is exact, not merely satisfied: eight witnesses of the
    // tick-zero death, then one stranger at each of four hops — twelve beings out of forty.
    let first = log.messages.first().expect("a message must exist").id;
    let reached = believers
        .get(&first)
        .expect("the first message reached somebody");
    assert_eq!(
        reached.len(),
        WITNESSES + usize::from(HOP_BUDGET),
        "eight witnesses plus one being a hop, and no further: {reached:?}"
    );
    assert!(
        reached.len() < state.society.beings.len(),
        "the news must not reach the whole town: {} of {}",
        reached.len(),
        state.society.beings.len()
    );
}

// ------------------------------------------------------------------- no repetition, no spam

#[test]
fn the_same_message_is_recorded_at_most_once_per_tick() {
    let state = drive(TICKS);
    let log = log(&state);

    let mut seen: BTreeSet<(Tick, u64)> = BTreeSet::new();
    for (tick, delivery) in &log.deliveries {
        assert!(
            seen.insert((*tick, delivery.message_id)),
            "message {} wrote two hop facts at tick {tick}, which is the spam this must prevent",
            delivery.message_id
        );
    }

    // And the birth is once per message, too.
    let mut births: BTreeSet<u64> = BTreeSet::new();
    for message in &log.messages {
        assert!(
            births.insert(message.id),
            "message {} was born twice",
            message.id
        );
    }
}

#[test]
fn nobody_hears_the_same_message_twice() {
    let state = drive(TICKS);
    let log = log(&state);

    let mut heard: BTreeSet<(u64, EntityId)> = BTreeSet::new();
    for message in &log.messages {
        for witness in &message.witnesses {
            assert!(
                heard.insert((message.id, *witness)),
                "being {witness} witnessed message {} twice",
                message.id
            );
        }
    }
    for (_, delivery) in &log.deliveries {
        for recipient in &delivery.recipients {
            assert!(
                heard.insert((delivery.message_id, *recipient)),
                "being {recipient} heard message {} twice: hop facts are one record per pair",
                delivery.message_id
            );
        }
    }
}

// ------------------------------------------------------------------------- the decay of reach

#[test]
fn influence_halves_with_every_hop() {
    let base = information::influence_at(0);
    assert_eq!(
        base,
        BasisPoints::HUNDRED_PERCENT,
        "a message is at full force where it is born"
    );
    for hop in 0..HOP_BUDGET {
        let here = information::influence_at(hop);
        let next = information::influence_at(hop + 1);
        assert!(
            next < here,
            "influence must fall with distance: hop {hop} is {here:?}, hop {} is {next:?}",
            hop + 1
        );
        assert_eq!(
            next.get() * 2,
            here.get(),
            "influence halves per hop: hop {hop} is {here:?}, hop {} is {next:?}",
            hop + 1
        );
    }

    // And the log agrees with the table: every hop fact carries the influence of its distance.
    let state = drive(TICKS);
    let log = log(&state);
    assert!(
        !log.deliveries.is_empty(),
        "nothing spread, so nothing decayed"
    );
    for (tick, delivery) in &log.deliveries {
        assert_eq!(
            delivery.influence,
            information::influence_at(delivery.hops),
            "hop {} at tick {tick} must carry the influence of its distance",
            delivery.hops
        );
    }

    // A longer path is strictly weaker: the last hop is always the quietest.
    let deepest = log
        .deliveries
        .iter()
        .map(|(_, delivery)| delivery.hops)
        .max()
        .expect("at least one hop");
    let shallowest = log
        .deliveries
        .iter()
        .map(|(_, delivery)| delivery.hops)
        .min()
        .expect("at least one hop");
    assert_eq!(deepest, HOP_BUDGET, "the news does spend its whole budget");
    assert!(
        information::influence_at(deepest) < information::influence_at(shallowest),
        "the deepest hop must be quieter than the first: {deepest} vs {shallowest}"
    );
}

// --------------------------------------------------------------------------- determinism

#[test]
fn the_same_world_twice_spreads_the_same_news() {
    let left = drive(TICKS);
    let right = drive(TICKS);

    assert_eq!(
        world_sim::state_hash(&left),
        world_sim::state_hash(&right),
        "same seed, same world, same hash"
    );

    let (left_log, right_log) = (log(&left), log(&right));
    assert_eq!(
        left_log
            .messages
            .iter()
            .map(|message| (message.id, message.origin_tick, message.witnesses.clone()))
            .collect::<Vec<_>>(),
        right_log
            .messages
            .iter()
            .map(|message| (message.id, message.origin_tick, message.witnesses.clone()))
            .collect::<Vec<_>>(),
        "the same deaths father the same messages"
    );
    assert_eq!(
        left_log
            .deliveries
            .iter()
            .map(|(tick, delivery)| (
                *tick,
                delivery.message_id,
                delivery.hops,
                delivery.influence,
                delivery.recipients.clone()
            ))
            .collect::<Vec<_>>(),
        right_log
            .deliveries
            .iter()
            .map(|(tick, delivery)| (
                *tick,
                delivery.message_id,
                delivery.hops,
                delivery.influence,
                delivery.recipients.clone()
            ))
            .collect::<Vec<_>>(),
        "and the same hops carry them"
    );
}
