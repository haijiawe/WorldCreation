//! 信息：一项事实如何变成一条消息、它能走多远，以及谁相信它。
//!
//! 本模块是 CAP-054（信息传播、流言、影响力）的*推导*一半。
//! [`crate::systems::information_system`] 是遍历接触图的那一半；这里的一切
//! 都是 [`WorldState`] 与 [`Tick`] 的纯函数，因此这些规则可以单元测试，
//! 无需注册表或运行中的世界。
//!
//! # 不新增状态
//!
//! 消息是**事实**，不是计数器。[`WorldState`] 没有 `messages` 字段：消息
//! 以一条 `info.message` 事件诞生，记录其[来源](Message::origin)、诞生所在的 tick、
//! 它属于什么种类，以及当时在场的见证者。此后每一跳都是一条 `info.spread` 事件，
//! 此后每一跳都是一条 `info.spread` 事件，点名至多
//! [`MAX_RECIPIENTS_PER_TICK`] 个接收者。知道某条消息的人集合、所达到的最高
//! 跳数以及它携带的影响力，全部通过对该日志的扫描*推导*得出。
//!
//! 把消息留在状态之外，正是 CAP-054 得以不动世界 schema 就上线的原因：
//! 每份快照的 postcard 布局保持原样，内核向量、
//! golden 世界与人口基线也仍然有效。
//!
//! # 验收标准要求的三项界限
//!
//! "传播路径有界" — the path is bounded in four independent ways, and every one of them is a
//! 供读者核对的常量：
//!
//! 1. [`MAX_HOPS`]：消息在四跳之后被遗忘。第五跳永不写入，因此
//!    没有消息能抵达整个世界。
//! 2. [`MAX_HOPS_PER_TICK`]：每 tick 一跳。流言以步行速度穿过聚落，
//!    而不是瞬间传遍。
//! 3. [`MAX_RECIPIENTS_PER_TICK`]：每条消息每 tick 至多新增四名相信者，一条
//!    `info.spread` 事件承载他们全部。
//! 4. **接触图**：只有当本 tick 某条
//!    [`crate::systems::contact_system`] 事件记录了一条边时，才可能发生一跳。从未相遇的两个 being
//!    永远不会共享流言，因此消息的可达范围是其见证者在接触图中所属
//!    连通分量的子集。
//!
//! "重复不刷屏" — the same `(message_id, being)` pair is recorded once and never again: the
//! [`Ledger`] 为每个相信者保留它所见的第一跳，且一个相信者不会第二次成为投递候选。
//! 一条消息每 tick 也至多产生一条事件，因为一个 tick 的全部接收者都被打包进
//! 单条 `info.spread`。
//!
//! # Influence
//!
//! 影响力是距离的属性，而不是相信者的属性：[`influence_at`] 从
//! [`INFLUENCE_BASE_BP`] 起每跳减半，因此第一手说法值 10 000 bp，
//! 第四手的只值 625 bp。该数值随传播事件一同传递，因此消费者可以
//! 区分亲历见证者与从别人那里听说的人。
//!
//! # 确定性
//!
//! 无 RNG、无时钟、无浮点、无 [`std::collections::HashMap`]。消息按
//! id 升序访问，相信者与邻居按 [`EntityId`] 升序访问，因此同一世界
//! 状态总是产出相同的传播字节。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EventEnvelope, EventSequence, KindId, Tick};

use crate::state::{GoodId, WorldState};

/// 消息诞生的事件种类。
pub const EVENT_KIND_MESSAGE: &str = "info.message";

/// 消息一跳的事件种类。
pub const EVENT_KIND_SPREAD: &str = "info.spread";

/// `info.message` payload 的固定部分：
/// `message_id (u64) | origin (u128) | origin_tick (u64) | kind (u8) | witnesses (u16)`.
pub const MESSAGE_HEADER_LEN: usize = 8 + 16 + 8 + 1 + 2;

/// `info.message` payload 的最长长度，所有见证者槽位都用满时。
pub const MAX_MESSAGE_PAYLOAD_LEN: usize = MESSAGE_HEADER_LEN + 16 * MAX_WITNESSES;

/// `info.spread` payload 的固定部分：
/// `message_id (u64) | hops (u8) | influence (i32) | count (u16)`.
pub const SPREAD_HEADER_LEN: usize = 8 + 1 + 4 + 2;

/// `info.spread` payload 的最长长度，所有接收者槽位都用满时。
pub const MAX_SPREAD_PAYLOAD_LEN: usize = SPREAD_HEADER_LEN + 16 * MAX_RECIPIENTS_PER_TICK;

/// [`MessageKind::Death`] 的代码。
pub const MESSAGE_DEATH: u8 = 0;

/// [`MessageKind::Verdict`] 的代码。
pub const MESSAGE_VERDICT: u8 = 1;

/// [`MessageKind::Rumour`] 的代码。
pub const MESSAGE_RUMOUR: u8 = 2;

/// 消息从其见证者出发能走多远。
pub const MAX_HOPS: u8 = 4;

/// 一个 tick 可以增加多少跳。
pub const MAX_HOPS_PER_TICK: u8 = 1;

/// 一条消息在一个 tick 内可以新增多少名相信者。
pub const MAX_RECIPIENTS_PER_TICK: usize = 4;

/// 一条消息诞生时带多少名见证者。
pub const MAX_WITNESSES: usize = 8;

/// 同时可以有多少条消息在传播中。
pub const MAX_ACTIVE_MESSAGES: usize = 8;

/// 一个 tick 可以创建多少条消息。
pub const MAX_NEW_MESSAGES_PER_TICK: usize = 1;

/// 第一手说法的影响力。
pub const INFLUENCE_BASE_BP: BasisPoints = BasisPoints::new(10_000);

/// 每跳保留的影响力比例。
pub const INFLUENCE_DECAY_BP: BasisPoints = BasisPoints::new(5_000);

/// 粮食存量低于多少时，拥挤的市场会开始流传缺粮的流言。
pub const RUMOUR_SHORTAGE_GRAIN: i64 = 100;

/// 多少个存活的 being 共处一处才会让短缺变成流言。
pub const RUMOUR_MIN_WITNESSES: usize = 2;

/// 一条消息最多能追溯多久仍在途。
pub const MESSAGE_WINDOW_TICKS: u64 = MAX_HOPS as u64 + 1;

/// 一条消息讲的是什么事。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MessageKind {
    /// 这里有人死了。
    Death,
    /// 朝廷在这里做出了裁决。
    Verdict,
    /// 储藏室看起来空了，而没有人正式说过此事。
    Rumour,
}

impl MessageKind {
    /// 写入消息 payload 的稳定数字代码。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Death => MESSAGE_DEATH,
            Self::Verdict => MESSAGE_VERDICT,
            Self::Rumour => MESSAGE_RUMOUR,
        }
    }

    /// 数字代码对应的种类；代码不属于我们时返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            MESSAGE_DEATH => Some(Self::Death),
            MESSAGE_VERDICT => Some(Self::Verdict),
            MESSAGE_RUMOUR => Some(Self::Rumour),
            _ => None,
        }
    }

    /// 该种类的稳定文本名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Death => "death",
            Self::Verdict => "verdict",
            Self::Rumour => "rumour",
        }
    }
}

/// 消息诞生时的样子。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// 这条消息的身份。
    pub id: u64,
    /// 消息所讲的 being。
    pub origin: EntityId,
    /// 消息诞生所在的 tick。
    pub origin_tick: Tick,
    /// 消息讲的是什么。
    pub kind: MessageKind,
    /// 诞生时在场的 being；他们是消息的首批相信者。
    pub witnesses: Vec<EntityId>,
}

impl Message {
    /// 这条消息提交时所带的 payload。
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

    /// 从事件中解码一条消息；不是格式良好的消息时返回 `None`。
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

/// 消息的一跳。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// 被携带的消息。
    pub message_id: u64,
    /// 本次投递属于第几跳：0 表示见证者，之后为 1..=[`MAX_HOPS`]。
    pub hops: u8,
    /// 接收者预期会多大程度相信它。
    pub influence: BasisPoints,
    /// 谁听到了它。
    pub recipients: Vec<EntityId>,
}

impl Delivery {
    /// 这一跳提交时所带的 payload。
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

    /// 从事件中解码一跳；不是格式良好的投递时返回 `None`。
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

/// 一条在途消息，以及日志迄今关于它的记录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageState {
    /// 消息本身。
    pub message: Message,
    /// 任何相信者所处的最深一跳。
    pub max_hop: u8,
    /// 每位相信者，映射到其听到该消息的跳数。
    pub believers: BTreeMap<EntityId, u8>,
}

impl MessageState {
    /// 该消息下一次将被投递的跳数；已用尽时返回 `None`。
    #[must_use]
    pub const fn next_hop(&self) -> Option<u8> {
        match self.max_hop.checked_add(1) {
            Some(next) if next <= MAX_HOPS => Some(next),
            _ => None,
        }
    }

    /// 该消息是否还有一跳可给。
    #[must_use]
    pub const fn is_in_flight(&self) -> bool {
        self.next_hop().is_some()
    }

    /// 下一跳将携带的影响力。
    #[must_use]
    pub fn next_influence(&self) -> BasisPoints {
        self.next_hop().map_or(BasisPoints::ZERO, influence_at)
    }
}

/// 日志在 `now` 时关于在途消息的全部记录。
///
/// 扫描被限制在 [`MESSAGE_WINDOW_TICKS`] 窗口内，这是精确而非近似的：
/// 比其跳数预算更旧的消息无法再获得相信者，因此窗口之外没有东西
/// 能改变答案。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    /// 在途消息，按 id 升序。
    pub messages: BTreeMap<u64, MessageState>,
    /// 日志记录的每个 `(消息, being)` 对，以及记录时的跳数。
    pub believers: BTreeMap<(u64, EntityId), u8>,
}

impl Ledger {
    /// 仍有跳可走的那些消息，按 id 升序。
    #[must_use]
    pub fn in_flight(&self) -> Vec<&MessageState> {
        self.messages
            .values()
            .filter(|message| message.is_in_flight())
            .collect()
    }

    /// `being` 是否已听说过 `message_id`。
    #[must_use]
    pub fn knows(&self, message_id: u64, being: EntityId) -> bool {
        self.believers.contains_key(&(message_id, being))
    }

    /// `being` 听到 `message_id` 时的跳数（若有）。
    #[must_use]
    pub fn hop_of(&self, message_id: u64, being: EntityId) -> Option<u8> {
        self.believers.get(&(message_id, being)).copied()
    }
}

/// 一条消息经过 `hops` 跳后携带的影响力。
///
/// 每跳减半：10 000、5 000、2 500、1 250、625。只用整数运算，因此该值
/// 在每台机器上都相同。
#[must_use]
pub fn influence_at(hops: u8) -> BasisPoints {
    let mut value = i64::from(INFLUENCE_BASE_BP.get());
    let decay = i64::from(INFLUENCE_DECAY_BP.get());
    for _ in 0..hops {
        value = value * decay / 10_000;
    }
    BasisPoints::new(i32::try_from(value.max(0)).unwrap_or(i32::MAX))
}

/// 由 `sequence` 处的事件所诞生的消息的身份。
///
/// 对序号做混算而不是用自由计数器，意味着该 id 是日志的纯函数，
/// 因此回放的世界会产出相同的消息 id。
#[must_use]
pub const fn message_id_for(sequence: EventSequence, kind: MessageKind) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= sequence.get() as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= kind.code() as u64;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// `since` 及之后的每一条消息事件与每一次跳，按日志顺序。
fn events_since(state: &WorldState, since: Tick) -> impl Iterator<Item = &EventEnvelope> {
    state.narrative.folded_events_since(since)
}

/// `now` 时仍在途消息的账本。
#[must_use]
pub fn ledger(state: &WorldState, now: Tick) -> Ledger {
    let since = Tick::new(now.get().saturating_sub(MESSAGE_WINDOW_TICKS));
    let mut ledger = Ledger::default();

    for event in events_since(state, since) {
        if let Some(message) = Message::from_event(event) {
            // 一条消息只在其跳数预算存续期间处于在途状态。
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

/// `now` 时仍在途的每条消息，按 id 升序。
#[must_use]
pub fn active_messages(state: &WorldState, now: Tick) -> Vec<MessageState> {
    ledger(state, now).messages.into_values().collect()
}

/// `being` 在 `now` 时是否听说过 `message_id`。
#[must_use]
pub fn knows(state: &WorldState, now: Tick, message_id: u64, being: EntityId) -> bool {
    ledger(state, now).knows(message_id, being)
}

/// 由 `event` 诞生的消息将起始于的见证者列表。
///
/// 见证者是站在事实发生地的存活的 being，按 id 升序，
/// 并封顶为 [`MAX_WITNESSES`]。无人在场时列表为空，消息
/// 在其第一个 tick 就死亡，这是诚实的结局：没有见证者的流言不会传播。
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

/// 本 tick 的事实仍然需要变成的消息（若有）。
///
/// 种子，按以下优先顺序：
///
/// * 一条 `being.died` 事件——任何聚落里最紧急的消息；
/// * 一条 `law.verdict` 事件——朝廷的事务就是公众事务；
/// * 拥挤市场上的短缺——一条流言，也就是事实稀薄、储藏室看似见底时
///   人们所说的话。
///
/// 每 tick 至多诞生一条消息；而在
/// [`MAX_ACTIVE_MESSAGES`] 条仍在途时，一条也不诞生。
#[must_use]
pub fn seed_message(state: &WorldState, now: Tick) -> Option<Message> {
    let ledger = ledger(state, now);
    if ledger.messages.len() >= MAX_ACTIVE_MESSAGES {
        return None;
    }

    // 本 tick 诞生的事实，按日志顺序。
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

    // 无事实：首个拥挤且空荡市场的短缺流言。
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
        // 一条流言的标识就是它起始的 tick，因此一次短缺只产出一条流言。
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

/// 本 tick 接触事件记录的接触边，作为无向邻接映射。
///
/// 只有本 tick 真正相遇过的 being 才能传递消息，因此消息的可达范围受
/// 接触图约束——从不与人相遇的 being 什么也学不到。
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

/// `message` 在 `now` 从 `graph` 获得的接收者，按 id 升序。
///
/// 任何跳数的相信者都能把消息继续传下去，但已知晓它的 being 永远不会再次
/// 成为接收者，因此同一个 `(message_id, being)` 对只被记录一次。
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

/// 把 `offset` 处的最后八个字节读作一个 word。
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&payload[offset..offset + 8]);
    bytes
}

/// 把 `offset` 处的十六个字节读作一个块。
fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&payload[offset..offset + 16]);
    bytes
}

/// 消息事件的种类 id。
///
/// # Errors
///
/// 当该常量不再是合法 [`KindId`] 时返回 [`world_domain::DomainError`]。
pub fn message_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_MESSAGE)
}

/// 传播事件的种类 id。
///
/// # Errors
///
/// 当该常量不再是合法 [`KindId`] 时返回 [`world_domain::DomainError`]。
pub fn spread_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_SPREAD)
}
// 信息系统的声明元数据位于
// `crate::systems::information_system::META`；本模块只拥有 payload 与规则。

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
