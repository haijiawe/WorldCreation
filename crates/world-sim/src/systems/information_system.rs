//! `information` (id 21): turn facts into messages and walk them along the contact graph.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::information`]. The module owns the message model, the hop
//! budget and the influence decay; this system is what writes the two facts that carry a
//! message — its birth (`info.message`) and each hop (`info.spread`).
//!
//! It is not a sentiment engine and it does not persuade anybody. Influence is carried in the
//! spread event as a number for a consumer to read; the systems in this slice never act on it.
//! That keeps the capability honest: this slice can tell you what was said, who heard it and how
//! far it travelled, and it cannot pretend to know what anybody did about it.
//!
//! # One message, one event per tick
//!
//! A tick does at most two things. It may **birth** one message, and it may **advance** each
//! message already in flight by exactly one hop. All of a hop's recipients go into a single
//! `info.spread`, so a message cannot produce more than one event per tick however many people
//! hear it. That is CAP-054's "重复不刷屏" in the only form a log can offer: the log grows by at
//! most one row per message per tick, and by nothing at all for a message that has run out of
//! hops.
//!
//! A message born on this tick does not spread until the next one, because being born *is* hop
//! zero: its witnesses are already counted in its birth event, and letting it hop on the same
//! tick would break the one-hop-per-tick rule.
//!
//! # Determinism
//!
//! No RNG stream is opened. Messages are visited in ascending id order, believers and neighbours
//! in ascending [`EntityId`](world_domain::EntityId) order, and recipients are sorted and
//! truncated at [`crate::information::MAX_RECIPIENTS_PER_TICK`] before the event is built, so
//! the same log always yields the same events.

use world_domain::{Cadence, SystemMetaDescriptor};
use world_domain::{EventActor, Payload, Stage, StateLens, SystemId};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::information::{self, Delivery};
use crate::system::{System, SystemContext};

/// The registry id of the information system.
pub const SYSTEM_ID: SystemId = SystemId::new(21);

/// How often messages are carried: every tick, one hop at a time.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The declared metadata, kept in step with `docs/05-domain-runtime-contracts.md`.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Narrative, StateLens::Society, StateLens::Economy],
    &[StateLens::Narrative],
    CADENCE,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// The information system.
#[derive(Debug, Default, Clone, Copy)]
pub struct InformationSystem;

impl InformationSystem {
    /// A new information system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for InformationSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let message_kind =
            information::message_kind().map_err(|source| SystemError::InvalidChange {
                system: SYSTEM_ID,
                detail: source.to_string(),
            })?;
        let spread_kind =
            information::spread_kind().map_err(|source| SystemError::InvalidChange {
                system: SYSTEM_ID,
                detail: source.to_string(),
            })?;

        // 1. Birth: at most one message per tick, from this tick's facts or from scarcity.
        if let Some(message) = information::seed_message(cx.state, now) {
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(message_kind, EventActor::System(SYSTEM_ID), message.origin)
                    .with_payload(Payload::new(message.to_payload())),
            });
        }

        // 2. Carry: one hop for every message already in flight, along this tick's contacts.
        let graph = information::contact_graph(cx.events);
        let ledger = information::ledger(cx.state, now);
        for message in ledger.in_flight() {
            let Some(next_hop) = message.next_hop() else {
                continue;
            };
            let recipients = information::recipients_for(message, &graph);
            if recipients.is_empty() {
                continue;
            }
            let delivery = Delivery {
                message_id: message.message.id,
                hops: next_hop,
                influence: information::influence_at(next_hop),
                recipients,
            };
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(
                    spread_kind.clone(),
                    EventActor::System(SYSTEM_ID),
                    origin_of(message),
                )
                .with_payload(Payload::new(delivery.to_payload())),
            });
        }

        Ok(())
    }
}

/// The subject a message's events are filed under: the being the message is about.
fn origin_of(message: &information::MessageState) -> world_domain::EntityId {
    message.message.origin
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{
        BasisPoints, EntityId, EntityKind, EventEnvelope, EventId, EventSequence, KindId, Payload,
        Tick, WorldId,
    };

    use super::*;
    use crate::information::MAX_HOPS;
    use crate::information::Message;
    use crate::state::{Being, GoodId, GoodLedger, Location, Market, Physical, Region, WorldState};
    use crate::systems::contact_system::EVENT_KIND_CONTACT;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn being(counter: u128) -> Being {
        Being {
            id: id(EntityKind::Being, counter),
            name: format!("being {counter}"),
            location: location(),
            hunger: BasisPoints::new(100),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive: true,
        }
    }

    fn world(beings: &[Being], grain: i64) -> WorldState {
        let mut state = WorldState::default();
        let region = id(EntityKind::Region, 1);
        state.physical = Physical {
            primary_planet: None,
            regions: BTreeMap::from([(
                region,
                Region {
                    id: region,
                    name: "north".to_owned(),
                    climate_code: 8,
                    food_capacity: world_domain::Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            )]),
            locations: BTreeMap::from([(
                location(),
                Location {
                    id: location(),
                    region,
                    name: "square".to_owned(),
                    food_stock: world_domain::Grams::new(100),
                    food_capacity: world_domain::Grams::new(1_000),
                    regen_per_tick: world_domain::Grams::new(1),
                },
            )]),
        };
        let mut market = Market::new(location());
        market.goods.insert(
            GoodId::GRAIN,
            GoodLedger {
                stock: world_domain::Grams::new(grain),
                ..GoodLedger::default()
            },
        );
        state.economy.markets.insert(location(), market);
        for record in beings {
            state.society.beings.insert(record.id, record.clone());
        }
        state
    }

    fn event(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("kind"),
            EventActor::System(SystemId::new(21)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    /// A contact event for the pair, as the contact system would write it.
    fn contact(first: EntityId, second: EntityId) -> EventEnvelope {
        let mut payload = Vec::with_capacity(36);
        payload.extend_from_slice(&first.raw().to_le_bytes());
        payload.extend_from_slice(&second.raw().to_le_bytes());
        payload.extend_from_slice(&500_u32.to_le_bytes());
        event(EVENT_KIND_CONTACT, 2, first, payload)
    }

    fn died(sequence: u32, subject: EntityId) -> EventEnvelope {
        let mut payload = Vec::with_capacity(12);
        payload.extend_from_slice(&0_u64.to_le_bytes());
        payload.extend_from_slice(&10_000_i32.to_le_bytes());
        event("being.died", sequence, subject, payload)
    }

    fn run(state: &WorldState, events: &[EventEnvelope]) -> ChangeSet {
        let mut out = ChangeSet::new();
        InformationSystem::new()
            .run(
                &SystemContext {
                    state,
                    tick: state.meta.tick,
                    rng: crate::system::RngScope::new(
                        state.meta.world_seed,
                        SYSTEM_ID,
                        state.meta.tick,
                    ),
                    events,
                },
                &mut out,
            )
            .expect("information system runs");
        out
    }

    fn message_events(changes: &ChangeSet) -> Vec<Message> {
        changes
            .as_slice()
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Message::from_event(&envelope_of(draft)),
                _ => None,
            })
            .collect()
    }

    fn delivery_events(changes: &ChangeSet) -> Vec<Delivery> {
        changes
            .as_slice()
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Delivery::from_event(&envelope_of(draft)),
                _ => None,
            })
            .collect()
    }

    fn envelope_of(draft: &EventDraft) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::FIRST,
            draft.kind.clone(),
            EventActor::System(SYSTEM_ID),
            draft.subject,
            draft.payload.clone(),
            None,
        )
    }

    #[test]
    fn a_death_births_one_message_with_its_witnesses() {
        let one = being(1);
        let two = being(2);
        let mut state = world(&[one.clone(), two.clone()], 1_000);
        state.narrative.events.push(died(1, one.id));
        state.meta.tick = Tick::ZERO;
        // Re-tag the fact at this tick so it counts as today's news.
        state.narrative.events[0] = event(
            "being.died",
            1,
            one.id,
            state.narrative.events[0].payload().as_bytes().to_vec(),
        );
        state.narrative.next_sequence = EventSequence::new(2);

        let changes = run(&state, &[]);
        let messages = message_events(&changes);
        assert_eq!(messages.len(), 1, "one birth event: {messages:?}");
        assert_eq!(messages[0].kind, crate::information::MessageKind::Death);
        assert_eq!(messages[0].origin, one.id);
        assert_eq!(
            messages[0].witnesses,
            vec![one.id, two.id],
            "everybody standing there is a witness, in id order"
        );
        assert!(
            delivery_events(&changes).is_empty(),
            "a message born this tick does not hop until the next one"
        );
    }

    #[test]
    fn a_message_hops_once_along_a_contact_edge() {
        let one = being(1);
        let two = being(2);
        let mut state = world(&[one.clone(), two.clone()], 1_000);
        state.meta.tick = Tick::ZERO;
        // A message born last tick, witnessed only by being 1.
        let message = Message {
            id: 42,
            origin: one.id,
            origin_tick: Tick::ZERO,
            kind: crate::information::MessageKind::Rumour,
            witnesses: vec![one.id],
        };
        state.narrative.events.push(event(
            crate::information::EVENT_KIND_MESSAGE,
            1,
            one.id,
            message.to_payload(),
        ));
        state.narrative.next_sequence = EventSequence::new(2);
        state.meta.tick = Tick::new(1);

        let contacts = [contact(one.id, two.id)];
        let changes = run(&state, &contacts);
        let deliveries = delivery_events(&changes);
        assert_eq!(deliveries.len(), 1, "one hop: {deliveries:?}");
        assert_eq!(deliveries[0].message_id, 42);
        assert_eq!(deliveries[0].hops, 1);
        assert_eq!(
            deliveries[0].influence,
            BasisPoints::new(5_000),
            "influence halves on the first hop"
        );
        assert_eq!(deliveries[0].recipients, vec![two.id]);
    }

    #[test]
    fn without_a_contact_edge_nothing_spreads() {
        let one = being(1);
        let two = being(2);
        let mut state = world(&[one.clone(), two.clone()], 1_000);
        let message = Message {
            id: 42,
            origin: one.id,
            origin_tick: Tick::ZERO,
            kind: crate::information::MessageKind::Rumour,
            witnesses: vec![one.id],
        };
        state.narrative.events.push(event(
            crate::information::EVENT_KIND_MESSAGE,
            1,
            one.id,
            message.to_payload(),
        ));
        state.narrative.next_sequence = EventSequence::new(2);
        state.meta.tick = Tick::new(1);

        let changes = run(&state, &[]);
        assert!(
            delivery_events(&changes).is_empty(),
            "no meeting, no rumour: {:?}",
            changes.as_slice()
        );
    }

    #[test]
    fn a_message_stops_at_the_hop_cap() {
        let one = being(1);
        let two = being(2);
        let mut state = world(&[one.clone(), two.clone()], 1_000);
        let message = Message {
            id: 42,
            origin: one.id,
            origin_tick: Tick::ZERO,
            kind: crate::information::MessageKind::Rumour,
            witnesses: vec![one.id],
        };
        state.narrative.events.push(event(
            crate::information::EVENT_KIND_MESSAGE,
            1,
            one.id,
            message.to_payload(),
        ));
        // A hop chain that has already used the whole budget.
        for hop in 1..=MAX_HOPS {
            let delivery = Delivery {
                message_id: 42,
                hops: hop,
                influence: information::influence_at(hop),
                recipients: vec![one.id],
            };
            state.narrative.events.push(event(
                crate::information::EVENT_KIND_SPREAD,
                1 + u32::from(hop),
                one.id,
                delivery.to_payload(),
            ));
        }
        state.narrative.next_sequence = EventSequence::new(16);
        state.meta.tick = Tick::new(1);

        let changes = run(&state, &[contact(one.id, two.id)]);
        assert!(
            delivery_events(&changes).is_empty(),
            "a message at the cap has no hop left: {:?}",
            changes.as_slice()
        );
    }

    #[test]
    fn the_information_system_is_deterministic() {
        let one = being(1);
        let two = being(2);
        let mut state = world(&[one.clone(), two.clone()], 1_000);
        let message = Message {
            id: 42,
            origin: one.id,
            origin_tick: Tick::ZERO,
            kind: crate::information::MessageKind::Rumour,
            witnesses: vec![one.id, two.id],
        };
        state.narrative.events.push(event(
            crate::information::EVENT_KIND_MESSAGE,
            1,
            one.id,
            message.to_payload(),
        ));
        state.narrative.next_sequence = EventSequence::new(2);
        state.meta.tick = Tick::new(1);

        let contacts = [contact(one.id, two.id)];
        let left: Vec<Vec<u8>> = run(&state, &contacts)
            .as_slice()
            .iter()
            .map(|mutation| format!("{mutation:?}").into_bytes())
            .collect();
        let right: Vec<Vec<u8>> = run(&state, &contacts)
            .as_slice()
            .iter()
            .map(|mutation| format!("{mutation:?}").into_bytes())
            .collect();
        assert_eq!(left, right);
    }
}
