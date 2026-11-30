//! `information`（id 21）：把 fact 变成消息，并让它们沿接触图行走。
//!
//! # 这个系统是什么，不是什么
//!
//! 这是 [`crate::information`] 外面的一层壳。模块拥有消息模型、跳数
//! 预算与影响衰减；本系统是写出承载一条消息的两条 fact 的东西
//! ——即它的诞生（`info.message`）与每一跳（`info.spread`）。
//!
//! 它不是情绪引擎，也不会说服任何人。影响以数字形式携带在
//! spread 事件里，供消费者读取；本切片中的系统从不据此行动。
//! 这保持了能力的诚实：本切片能告诉你说了什么、谁听到了、
//! 传了多远，却无法假装知道任何人对此做了什么。
//!
//! # 一条消息，每 tick 一个事件
//!
//! 一个 tick 最多做两件事。它可以**诞生**一条消息，也可以让
//! 每条已在途的消息恰好前进一跳。一次跳跃的所有接收者都进入单条
//! `info.spread`，因此无论多少人
//! hear it. That is CAP-054's "重复不刷屏" in the only form a log can offer: the log grows by at
//! 听到它，一条消息每 tick 也无法产生超过一个事件。
//! hops.
//!
//! 每个 tick 每条消息最多一行，而对于已经用尽
//! 跳数的消息，则完全不增长。
//! 本 tick 诞生的消息要到下一个 tick 才会传播，因为诞生*就是*第
//!
//! # 确定性
//!
//! 零跳：它的见证者已计入其诞生事件，让它同一个 tick 就跳
//! 会破坏每 tick一跳的规则。
//! 不打开任何 RNG 流。消息按 id 升序访问，信徒与邻居
//! 按 [`EntityId`](world_domain::EntityId) 升序，接收者在事件构建之前

use world_domain::{Cadence, SystemMetaDescriptor};
use world_domain::{EventActor, Payload, Stage, StateLens, SystemId};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::information::{self, Delivery};
use crate::system::{System, SystemContext};

/// 就被排序并截断到 [`crate::information::MAX_RECIPIENTS_PER_TICK`]，因此
pub const SYSTEM_ID: SystemId = SystemId::new(21);

/// 同一份日志总是产出相同的事件。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 信息系统的注册 id。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Narrative, StateLens::Society, StateLens::Economy],
    &[StateLens::Narrative],
    CADENCE,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// 消息被携带的频率：每个 tick 一次，一次一跳。
#[derive(Debug, Default, Clone, Copy)]
pub struct InformationSystem;

impl InformationSystem {
    /// 声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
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

        // 信息系统。
        if let Some(message) = information::seed_message(cx.state, now) {
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(message_kind, EventActor::System(SYSTEM_ID), message.origin)
                    .with_payload(Payload::new(message.to_payload())),
            });
        }

        // 一个新的信息系统。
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

/// 1. 诞生：每个 tick最多一条消息，来自本 tick 的 fact 或来自稀缺。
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
            celestial: Default::default(),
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
            cities: std::collections::BTreeMap::new(),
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

    /// 2. 携带：每条已在途的消息沿本 tick 的接触前进一跳。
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
        // 消息事件归档在哪个 subject 之下：消息所关于的那个 being。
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
        // 该对的一条接触事件，如 contact 系统会写出的那样。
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
        // 在本 tick 重新给该 fact 打标签，使它算作今天的新闻。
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
