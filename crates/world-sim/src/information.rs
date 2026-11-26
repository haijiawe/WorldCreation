//! Information: how a fact becomes a message, how far it travels, and who believes it.
//!
//! This module is the *derivation* half of CAP-054 (information spread, rumour, influence).
//! [`crate::systems::information_system`] is the half that walks the contact graph; everything
//! here is a pure function of [`WorldState`] and a [`Tick`], so the rules can be unit tested
//! without a registry or a running world.
//!
//! # No new state
//!
//! A message is a **fact**, not a counter. [`WorldState`] carries no `messages` field: a message
//! is born as an `info.message` event that records its [origin](Message::origin), the tick it
//! was born on, what kind of thing it is, and the witnesses who were standing there. Every hop
//! after that is one `info.spread` event naming at most
//! [`MAX_RECIPIENTS_PER_TICK`] recipients. The set of people who know a message, the highest
//! hop it has reached and the influence it carries are all *derived* by scanning that log.
//!
//! Keeping the message out of the state is what lets CAP-054 ship without touching the world
//! schema: the postcard layout of every snapshot stays as it is, and the kernel vectors, the
//! golden worlds and the population baselines stay valid.
//!
//! # The three bounds the acceptance criterion asks for
//!
//! "传播路径有界" — the path is bounded in four independent ways, and every one of them is a
//! constant a reader can check:
//!
//! 1. [`MAX_HOPS`]: a message is forgotten after four hops. The fifth hop is never written, so
//!    no message can reach the whole world.
//! 2. [`MAX_HOPS_PER_TICK`]: one hop per tick. A rumour crosses the settlement at walking pace,
//!    not instantly.
//! 3. [`MAX_RECIPIENTS_PER_TICK`]: at most four new believers per message per tick, and one
//!    `info.spread` event carries all of them.
//! 4. **The contact graph**: a hop is only possible along an edge some
//!    [`crate::systems::contact_system`] event recorded this tick. Two beings who never met
//!    never share a rumour, so the reach of a message is a subset of the reachable component of
//!    its witnesses in the contact graph.
//!
//! "重复不刷屏" — the same `(message_id, being)` pair is recorded once and never again: the
//! [`Ledger`] keeps the first hop it saw for each believer, and a believer is not a candidate
//! for delivery a second time. One message also produces at most one event per tick, because
//! all of a tick's recipients are packed into a single `info.spread`.
//!
//! # Influence
//!
//! Influence is a property of distance, not of the believer: [`influence_at`] starts at
//! [`INFLUENCE_BASE_BP`] and halves with every hop, so a first-hand account is worth 10 000 bp
//! and a fourth-hand one 625 bp. That number travels in the spread event, so a consumer can
//! tell a witness from somebody who heard it from somebody.
//!
//! # Determinism
//!
//! No RNG, no clock, no float, no [`std::collections::HashMap`]. Messages are visited in
//! ascending id order, believers and neighbours in ascending [`EntityId`] order, so the same
//! world state always produces the same spread bytes.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EventEnvelope, EventSequence, KindId, Tick};

use crate::state::{GoodId, WorldState};

/// Event kind of a message being born.
pub const EVENT_KIND_MESSAGE: &str = "info.message";

/// Event kind of one hop of a message.
pub const EVENT_KIND_SPREAD: &str = "info.spread";

/// Fixed part of an `info.message` payload:
/// `message_id (u64) | origin (u128) | origin_tick (u64) | kind (u8) | witnesses (u16)`.
pub const MESSAGE_HEADER_LEN: usize = 8 + 16 + 8 + 1 + 2;

/// Longest `info.message` payload, with every witness slot used.
pub const MAX_MESSAGE_PAYLOAD_LEN: usize = MESSAGE_HEADER_LEN + 16 * MAX_WITNESSES;

/// Fixed part of an `info.spread` payload:
/// `message_id (u64) | hops (u8) | influence (i32) | count (u16)`.
pub const SPREAD_HEADER_LEN: usize = 8 + 1 + 4 + 2;

/// Longest `info.spread` payload, with every recipient slot used.
pub const MAX_SPREAD_PAYLOAD_LEN: usize = SPREAD_HEADER_LEN + 16 * MAX_RECIPIENTS_PER_TICK;

/// Code of [`MessageKind::Death`].
pub const MESSAGE_DEATH: u8 = 0;

/// Code of [`MessageKind::Verdict`].
pub const MESSAGE_VERDICT: u8 = 1;

/// Code of [`MessageKind::Rumour`].
pub const MESSAGE_RUMOUR: u8 = 2;

/// How far a message can travel from its witnesses.
pub const MAX_HOPS: u8 = 4;

/// How many hops one tick may add.
pub const MAX_HOPS_PER_TICK: u8 = 1;

/// How many new believers one message may gain in one tick.
pub const MAX_RECIPIENTS_PER_TICK: usize = 4;

/// How many witnesses a message is born with.
pub const MAX_WITNESSES: usize = 8;

/// How many messages may be in flight at once.
pub const MAX_ACTIVE_MESSAGES: usize = 8;

/// How many messages one tick may create.
pub const MAX_NEW_MESSAGES_PER_TICK: usize = 1;

/// Influence of a first-hand account.
pub const INFLUENCE_BASE_BP: BasisPoints = BasisPoints::new(10_000);

/// Fraction of influence kept per hop.
pub const INFLUENCE_DECAY_BP: BasisPoints = BasisPoints::new(5_000);

/// Grain stock below which a crowded market starts a rumour of scarcity.
pub const RUMOUR_SHORTAGE_GRAIN: i64 = 100;

/// How many living beings must share a location before scarcity becomes a rumour.
pub const RUMOUR_MIN_WITNESSES: usize = 2;

/// How far back a message can still be in flight.
pub const MESSAGE_WINDOW_TICKS: u64 = MAX_HOPS as u64 + 1;

/// What kind of thing a message is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MessageKind {
    /// Somebody died here.
    Death,
    /// The court decided something here.
    Verdict,
    /// The larder looks empty and nobody has said so officially.
    Rumour,
}

impl MessageKind {
    /// The stable numeric code written into a message payload.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Death => MESSAGE_DEATH,
            Self::Verdict => MESSAGE_VERDICT,
            Self::Rumour => MESSAGE_RUMOUR,
        }
    }

    /// The kind for a numeric code, or `None` when the code is not one of ours.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            MESSAGE_DEATH => Some(Self::Death),
            MESSAGE_VERDICT => Some(Self::Verdict),
            MESSAGE_RUMOUR => Some(Self::Rumour),
            _ => None,
        }
    }

    /// The kind's stable text name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Death => "death",
            Self::Verdict => "verdict",
            Self::Rumour => "rumour",
        }
    }
}

/// A message as it is born.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// The identity of this message.
    pub id: u64,
    /// The being the message is about.
    pub origin: EntityId,
    /// The tick the message was born on.
    pub origin_tick: Tick,
    /// What the message is about.
    pub kind: MessageKind,
    /// The beings who were there when it was born; they are its first believers.
    pub witnesses: Vec<EntityId>,
}

impl Message {
    /// The payload this message is committed with.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let witnesses: Vec<EntityId> = self.witnesses.iter().take(MAX_WITNESSES).copied().collect();
        let mut payload = Vec::with_capacity(MESSAGE_HEADER_LEN + 16 * witnesses.len());
        payload.extend_from_slice(&self.id.to_le_bytes());
        payload.extend_from_slice(&self.origin.raw().to_le_bytes());
        payload.extend_from_slice(&self.origin_tick.get().to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&(witnesses.len() as u16).to_le_bytes());
        for witness in &witnesses {
            payload.extend_from_slice(&witness.raw().to_le_bytes());
        }
        payload
    }

    /// Decodes a message from an event, or `None` when it is not a well-formed message.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_MESSAGE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() < MESSAGE_HEADER_LEN || payload.len() > MAX_MESSAGE_PAYLOAD_LEN {
            return None;
        }
        let id = u64::from_le_bytes(word(payload, 0));
        let origin = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        let origin_tick = Tick::new(u64::from_le_bytes(word(payload, 24)));
        let kind = MessageKind::from_code(payload[32])?;
        let count = usize::from(u16::from_le_bytes([payload[33], payload[34]]));
        if count > MAX_WITNESSES || payload.len() != MESSAGE_HEADER_LEN + 16 * count {
            return None;
        }
        let mut witnesses = Vec::with_capacity(count);
        for index in 0..count {
            let offset = MESSAGE_HEADER_LEN + 16 * index;
            witnesses.push(EntityId::from_raw(u128::from_le_bytes(block(payload, offset))).ok()?);
        }
        Some(Self {
            id,
            origin,
            origin_tick,
            kind,
            witnesses,
        })
    }
}

/// One hop of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// The message being carried.
    pub message_id: u64,
    /// The hop this delivery is: 0 for the witnesses, 1..=[`MAX_HOPS`] after that.
    pub hops: u8,
    /// How much the recipients are expected to believe it.
    pub influence: BasisPoints,
    /// Who heard it.
    pub recipients: Vec<EntityId>,
}

impl Delivery {
    /// The payload this hop is committed with.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let recipients: Vec<EntityId> = self
            .recipients
            .iter()
            .take(MAX_RECIPIENTS_PER_TICK)
            .copied()
            .collect();
        let mut payload = Vec::with_capacity(SPREAD_HEADER_LEN + 16 * recipients.len());
        payload.extend_from_slice(&self.message_id.to_le_bytes());
        payload.push(self.hops);
        payload.extend_from_slice(&self.influence.get().to_le_bytes());
        payload.extend_from_slice(&(recipients.len() as u16).to_le_bytes());
        for recipient in &recipients {
            payload.extend_from_slice(&recipient.raw().to_le_bytes());
        }
        payload
    }

    /// Decodes a hop from an event, or `None` when it is not a well-formed delivery.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_SPREAD {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() < SPREAD_HEADER_LEN || payload.len() > MAX_SPREAD_PAYLOAD_LEN {
            return None;
        }
        let message_id = u64::from_le_bytes(word(payload, 0));
        let hops = payload[8];
        let influence = BasisPoints::new(i32::from_le_bytes([
            payload[9],
            payload[10],
            payload[11],
            payload[12],
        ]));
        let count = usize::from(u16::from_le_bytes([payload[13], payload[14]]));
        if count > MAX_RECIPIENTS_PER_TICK || payload.len() != SPREAD_HEADER_LEN + 16 * count {
            return None;
        }
        let mut recipients = Vec::with_capacity(count);
        for index in 0..count {
            let offset = SPREAD_HEADER_LEN + 16 * index;
            recipients.push(EntityId::from_raw(u128::from_le_bytes(block(payload, offset))).ok()?);
        }
        Some(Self {
            message_id,
            hops,
            influence,
            recipients,
        })
    }
}

/// A message in flight, with what the log says about it so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageState {
    /// The message itself.
    pub message: Message,
    /// The highest hop any believer is at.
    pub max_hop: u8,
    /// Every believer, mapped to the hop they heard it at.
    pub believers: BTreeMap<EntityId, u8>,
}

impl MessageState {
    /// The next hop this message would be delivered at, or `None` when it is spent.
    #[must_use]
    pub const fn next_hop(&self) -> Option<u8> {
        match self.max_hop.checked_add(1) {
            Some(next) if next <= MAX_HOPS => Some(next),
            _ => None,
        }
    }

    /// Whether the message still has a hop left to give.
    #[must_use]
    pub const fn is_in_flight(&self) -> bool {
        self.next_hop().is_some()
    }

    /// The influence the next hop would carry.
    #[must_use]
    pub fn next_influence(&self) -> BasisPoints {
        self.next_hop().map_or(BasisPoints::ZERO, influence_at)
    }
}

/// Everything the log says about messages in flight at `now`.
///
/// The scan is windowed to [`MESSAGE_WINDOW_TICKS`], which is exact rather than approximate: a
/// message older than its hop budget cannot gain another believer, so nothing outside the
/// window can change an answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    /// Messages in flight, in ascending id order.
    pub messages: BTreeMap<u64, MessageState>,
    /// Every `(message, being)` pair the log records, with the hop it was recorded at.
    pub believers: BTreeMap<(u64, EntityId), u8>,
}

impl Ledger {
    /// The messages that still have a hop left, in ascending id order.
    #[must_use]
    pub fn in_flight(&self) -> Vec<&MessageState> {
        self.messages
            .values()
            .filter(|message| message.is_in_flight())
            .collect()
    }

    /// Whether `being` has already heard `message_id`.
    #[must_use]
    pub fn knows(&self, message_id: u64, being: EntityId) -> bool {
        self.believers.contains_key(&(message_id, being))
    }

    /// The hop `being` heard `message_id` at, if they heard it at all.
    #[must_use]
    pub fn hop_of(&self, message_id: u64, being: EntityId) -> Option<u8> {
        self.believers.get(&(message_id, being)).copied()
    }
}

/// The influence a message carries after `hops` hops.
///
/// Halves at every hop: 10 000, 5 000, 2 500, 1 250, 625. Integer arithmetic only, so the value
/// is identical on every machine.
#[must_use]
pub fn influence_at(hops: u8) -> BasisPoints {
    let mut value = i64::from(INFLUENCE_BASE_BP.get());
    let decay = i64::from(INFLUENCE_DECAY_BP.get());
    for _ in 0..hops {
        value = value * decay / 10_000;
    }
    BasisPoints::new(i32::try_from(value.max(0)).unwrap_or(i32::MAX))
}

/// The identity of the message born from the event at `sequence`.
///
/// Mixing the sequence rather than a free counter means the id is a pure function of the log,
/// so a replayed world produces the same message ids.
#[must_use]
pub const fn message_id_for(sequence: EventSequence, kind: MessageKind) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= sequence.get() as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= kind.code() as u64;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// Every message event and every hop at or after `since`, in log order.
#[must_use]
fn events_since(state: &WorldState, since: Tick) -> &[EventEnvelope] {
    let start = state
        .narrative
        .events
        .partition_point(|event| event.tick() < since);
    &state.narrative.events[start..]
}

/// The ledger of messages still in flight at `now`.
#[must_use]
pub fn ledger(state: &WorldState, now: Tick) -> Ledger {
    let since = Tick::new(now.get().saturating_sub(MESSAGE_WINDOW_TICKS));
    let mut ledger = Ledger::default();

    for event in events_since(state, since) {
        if let Some(message) = Message::from_event(event) {
            // A message is only in flight while its hop budget lasts.
            if message
                .origin_tick
                .get()
                .saturating_add(u64::from(MAX_HOPS))
                < now.get()
            {
                continue;
            }
            let mut believers = BTreeMap::new();
            for witness in &message.witnesses {
                believers.entry(*witness).or_insert(0_u8);
            }
            for witness in &message.witnesses {
                ledger.believers.entry((message.id, *witness)).or_insert(0);
            }
            ledger.messages.insert(
                message.id,
                MessageState {
                    message,
                    max_hop: 0,
                    believers,
                },
            );
            continue;
        }
        let Some(delivery) = Delivery::from_event(event) else {
            continue;
        };
        let Some(entry) = ledger.messages.get_mut(&delivery.message_id) else {
            continue;
        };
        entry.max_hop = entry.max_hop.max(delivery.hops);
        for recipient in &delivery.recipients {
            entry.believers.entry(*recipient).or_insert(delivery.hops);
            ledger
                .believers
                .entry((delivery.message_id, *recipient))
                .or_insert(delivery.hops);
        }
    }

    ledger
}

/// Every message still in flight at `now`, in ascending id order.
#[must_use]
pub fn active_messages(state: &WorldState, now: Tick) -> Vec<MessageState> {
    ledger(state, now).messages.into_values().collect()
}

/// Whether `being` has heard `message_id` at `now`.
#[must_use]
pub fn knows(state: &WorldState, now: Tick, message_id: u64, being: EntityId) -> bool {
    ledger(state, now).knows(message_id, being)
}

/// The witness list a message born from `event` would start with.
///
/// The witnesses are the living beings standing where the fact happened, in ascending id order
/// and capped at [`MAX_WITNESSES`]. When nobody is there the list is empty and the message dies
/// with its first tick, which is the honest outcome: a rumour with no witness does not spread.
#[must_use]
pub fn witnesses_for(state: &WorldState, event: &EventEnvelope) -> Vec<EntityId> {
    let Some(subject) = state.society.beings.get(&event.subject()) else {
        return Vec::new();
    };
    let at = subject.location;
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == at)
        .take(MAX_WITNESSES)
        .map(|being| being.id)
        .collect()
}

/// The message a fact of this tick still has to become, if any.
///
/// Seeds, in this order of preference:
///
/// * a `being.died` event — the most urgent news in any settlement;
/// * a `law.verdict` event — the court's business is public business;
/// * scarcity at a crowded market — a rumour, which is what people say when the facts are
///   thin and the larder looks empty.
///
/// At most one message is born per tick, and none at all while
/// [`MAX_ACTIVE_MESSAGES`] are still in flight.
#[must_use]
pub fn seed_message(state: &WorldState, now: Tick) -> Option<Message> {
    let ledger = ledger(state, now);
    if ledger.messages.len() >= MAX_ACTIVE_MESSAGES {
        return None;
    }

    // Facts born this tick, in log order.
    let today = events_since(state, now);
    for event in today {
        let kind = match event.kind().as_str() {
            crate::systems::chronicle_system::EVENT_KIND_BEING_DIED => MessageKind::Death,
            crate::law::EVENT_KIND_VERDICT => MessageKind::Verdict,
            _ => continue,
        };
        let witnesses = witnesses_for(state, event);
        if witnesses.is_empty() {
            continue;
        }
        let id = message_id_for(event.sequence(), kind);
        if ledger.messages.contains_key(&id) {
            continue;
        }
        return Some(Message {
            id,
            origin: event.subject(),
            origin_tick: now,
            kind,
            witnesses,
        });
    }

    // No fact: a rumour of scarcity at the first crowded, empty market.
    for (location, market) in &state.economy.markets {
        let grain = market
            .goods
            .get(&GoodId::GRAIN)
            .map_or(0, |ledger| ledger.stock.get());
        if grain >= RUMOUR_SHORTAGE_GRAIN {
            continue;
        }
        let witnesses: Vec<EntityId> = state
            .society
            .beings
            .values()
            .filter(|being| being.alive && being.location == *location)
            .take(MAX_WITNESSES)
            .map(|being| being.id)
            .collect();
        if witnesses.len() < RUMOUR_MIN_WITNESSES {
            continue;
        }
        let origin = witnesses[0];
        // A rumour's identity is the tick it started on, so one scarcity produces one rumour.
        let id = message_id_for(
            EventSequence::new(u32::try_from(now.get()).unwrap_or(u32::MAX)),
            MessageKind::Rumour,
        );
        if ledger.messages.contains_key(&id) {
            continue;
        }
        return Some(Message {
            id,
            origin,
            origin_tick: now,
            kind: MessageKind::Rumour,
            witnesses,
        });
    }

    None
}

/// The contact edges recorded by this tick's contact events, as an undirected adjacency map.
///
/// Only beings that actually met this tick can pass a message, so a message's reach is bounded
/// by the contact graph — a being who never meets anybody never learns anything.
#[must_use]
pub fn contact_graph(events: &[EventEnvelope]) -> BTreeMap<EntityId, BTreeSet<EntityId>> {
    let mut graph: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();
    for event in events {
        if event.kind().as_str() != crate::systems::contact_system::EVENT_KIND_CONTACT {
            continue;
        }
        let payload = event.payload().as_bytes();
        if payload.len() < 32 {
            continue;
        }
        let (Ok(first), Ok(second)) = (
            EntityId::from_raw(u128::from_le_bytes(block(payload, 0))),
            EntityId::from_raw(u128::from_le_bytes(block(payload, 16))),
        ) else {
            continue;
        };
        graph.entry(first).or_default().insert(second);
        graph.entry(second).or_default().insert(first);
    }
    graph
}

/// The recipients `message` gains from `graph` at `now`, in ascending id order.
///
/// A believer of any hop can pass the message on, but a being who already knows it is never a
/// recipient again, so the same `(message_id, being)` pair is recorded exactly once.
#[must_use]
pub fn recipients_for(
    message: &MessageState,
    graph: &BTreeMap<EntityId, BTreeSet<EntityId>>,
) -> Vec<EntityId> {
    let mut candidates: Vec<EntityId> = Vec::new();
    let mut seen: BTreeSet<EntityId> = BTreeSet::new();
    for believer in message.believers.keys() {
        let Some(neighbours) = graph.get(believer) else {
            continue;
        };
        for neighbour in neighbours {
            if message.believers.contains_key(neighbour) {
                continue;
            }
            if seen.insert(*neighbour) {
                candidates.push(*neighbour);
            }
        }
    }
    candidates.sort_unstable();
    candidates.truncate(MAX_RECIPIENTS_PER_TICK);
    candidates
}

/// Reads the last eight bytes at `offset` as one word.
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&payload[offset..offset + 8]);
    bytes
}

/// Reads the sixteen bytes at `offset` as one block.
fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&payload[offset..offset + 16]);
    bytes
}

/// The kind id of a message event.
///
/// # Errors
///
/// Returns the [`world_domain::DomainError`] when the constant stops being a valid [`KindId`].
pub fn message_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_MESSAGE)
}

/// The kind id of a spread event.
///
/// # Errors
///
/// Returns the [`world_domain::DomainError`] when the constant stops being a valid [`KindId`].
pub fn spread_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_SPREAD)
}
// The declared metadata of the information system lives in
// `crate::systems::information_system::META`; this module only owns the payloads and rules.

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EventId;
    use world_domain::{EventActor, Payload, SystemId, WorldId};

    fn id(kind: world_domain::EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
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

    #[test]
    fn influence_halves_at_every_hop_and_stops_at_the_cap() {
        assert_eq!(influence_at(0), INFLUENCE_BASE_BP);
        assert_eq!(influence_at(1), BasisPoints::new(5_000));
        assert_eq!(influence_at(2), BasisPoints::new(2_500));
        assert_eq!(influence_at(3), BasisPoints::new(1_250));
        assert_eq!(influence_at(4), BasisPoints::new(625));
    }

    #[test]
    fn a_message_payload_round_trips() {
        let message = Message {
            id: 7,
            origin: id(world_domain::EntityKind::Being, 3),
            origin_tick: Tick::new(11),
            kind: MessageKind::Death,
            witnesses: vec![
                id(world_domain::EntityKind::Being, 1),
                id(world_domain::EntityKind::Being, 2),
            ],
        };
        let payload = message.to_payload();
        assert_eq!(payload.len(), MESSAGE_HEADER_LEN + 32);
        let event = envelope(EVENT_KIND_MESSAGE, 1, message.origin, payload);
        assert_eq!(Message::from_event(&event), Some(message));
    }

    #[test]
    fn a_delivery_payload_round_trips_and_is_capped_at_four_recipients() {
        let delivery = Delivery {
            message_id: 7,
            hops: 2,
            influence: influence_at(2),
            recipients: vec![
                id(world_domain::EntityKind::Being, 1),
                id(world_domain::EntityKind::Being, 2),
            ],
        };
        let payload = delivery.to_payload();
        let event = envelope(EVENT_KIND_SPREAD, 2, delivery.recipients[0], payload);
        assert_eq!(Delivery::from_event(&event), Some(delivery.clone()));

        let greedy = Delivery {
            recipients: (1..=6)
                .map(|n| id(world_domain::EntityKind::Being, n))
                .collect(),
            ..delivery
        };
        let payload = greedy.to_payload();
        assert_eq!(
            payload.len(),
            SPREAD_HEADER_LEN + 16 * MAX_RECIPIENTS_PER_TICK,
            "a delivery never carries more than four recipients"
        );
    }

    #[test]
    fn a_malformed_event_is_ignored_rather_than_panicking() {
        let short = envelope(
            EVENT_KIND_MESSAGE,
            1,
            id(world_domain::EntityKind::Being, 1),
            vec![0; 3],
        );
        assert_eq!(Message::from_event(&short), None);
        let wrong = envelope(
            "being.died",
            1,
            id(world_domain::EntityKind::Being, 1),
            vec![0; MESSAGE_HEADER_LEN],
        );
        assert_eq!(Message::from_event(&wrong), None);
    }

    #[test]
    fn a_message_id_depends_on_the_sequence_and_the_kind() {
        let sequence = EventSequence::new(9);
        assert_eq!(
            message_id_for(sequence, MessageKind::Death),
            message_id_for(sequence, MessageKind::Death)
        );
        assert_ne!(
            message_id_for(sequence, MessageKind::Death),
            message_id_for(sequence, MessageKind::Verdict)
        );
        assert_ne!(
            message_id_for(sequence, MessageKind::Death),
            message_id_for(EventSequence::new(10), MessageKind::Death)
        );
    }

    #[test]
    fn a_believer_is_never_a_recipient_twice() {
        let first = id(world_domain::EntityKind::Being, 1);
        let second = id(world_domain::EntityKind::Being, 2);
        let third = id(world_domain::EntityKind::Being, 3);
        let message = MessageState {
            message: Message {
                id: 5,
                origin: first,
                origin_tick: Tick::ZERO,
                kind: MessageKind::Rumour,
                witnesses: vec![first],
            },
            max_hop: 1,
            believers: BTreeMap::from([(first, 0), (second, 1)]),
        };
        let graph = BTreeMap::from([
            (first, BTreeSet::from([second, third])),
            (second, BTreeSet::from([first, third])),
            (third, BTreeSet::from([first, second])),
        ]);
        let recipients = recipients_for(&message, &graph);
        assert_eq!(
            recipients,
            vec![third],
            "only the being who has not heard it"
        );
    }

    #[test]
    fn a_hop_never_exceeds_the_cap() {
        let being = id(world_domain::EntityKind::Being, 1);
        for hop in 0..=MAX_HOPS {
            let state = MessageState {
                message: Message {
                    id: 1,
                    origin: being,
                    origin_tick: Tick::ZERO,
                    kind: MessageKind::Rumour,
                    witnesses: vec![being],
                },
                max_hop: hop,
                believers: BTreeMap::from([(being, hop)]),
            };
            assert_eq!(state.is_in_flight(), hop < MAX_HOPS, "hop {hop}");
            if hop < MAX_HOPS {
                assert_eq!(state.next_hop(), Some(hop + 1));
            } else {
                assert_eq!(state.next_hop(), None, "no fifth hop exists");
            }
        }
    }

    #[test]
    fn a_graph_without_edges_spreads_nothing() {
        let being = id(world_domain::EntityKind::Being, 1);
        let message = MessageState {
            message: Message {
                id: 1,
                origin: being,
                origin_tick: Tick::ZERO,
                kind: MessageKind::Rumour,
                witnesses: vec![being],
            },
            max_hop: 0,
            believers: BTreeMap::from([(being, 0)]),
        };
        let graph = BTreeMap::new();
        assert!(recipients_for(&message, &graph).is_empty());
    }
}
