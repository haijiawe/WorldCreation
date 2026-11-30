//! 刚刚发生的那个 tick 的一份结构化 digest。
//!
//! [`ChronicleSystem`] 在 [`Stage::CommitFacts`] 中倒数第二个运行，每 tick 追加**至多一条**
//! 事件：一个 [`crate::systems::narrative_system::EVENT_KIND_TICK_DIGEST`] envelope，
//! 其 payload 是几个小端整数——多少 being 活着、多少出生、多少死亡、
//! 多少 proposal 被接受。
//!
//! # 没有散文
//!
//! digest 不携带句子。一个写散文的编年史将不得不从模型生成它，
//! 那会把一次网络调用放进 tick 内部，使运行不可复现；也会让事件流
//! 变成文本产品而不是事实流。数值字段可以被投影重新渲染成任何语言，
//! 而同一 seed 的两次运行仍保持字节一致。
//! 而同一 seed 的两次运行仍保持字节一致。
//!
//! # 每 tick 至多一条
//!
//! [`crate::systems::narrative_system`]（id `6`）已经每 tick 追加一条
//! `narrative.tick_digest`——它的 payload 是 `tick ‖ observed-event-count`。两个
//! 系统在同一 tick 发出同一 kind，会让「tick N 的 digest」变得含混，
//! 因此本系统在存在基叙事 digest 时**让位于它**：
//! 它在本次 tick 已提交的事件中查找该 kind 的事件
//! （驱动方交给 [`SystemContext::events`] 的正是这些），找到时便直接返回、
//! 不发出任何东西。
//!
//! 随之而来的两种行为都是想要的：
//!
//! * 在出货的注册表中，tick 0 已有基础 digest，因此事件流保持
//!   每 tick 恰好一份 digest——这是不变量，而不是重复；
//! * 在没有 [`crate::systems::narrative_system`] 的注册表中（精简内核、
//!   只想要计数的嵌入场景），本系统就是提供 digest 的那一个，因此事件流
//!   永远不会沉默。
//!
//! 排序使它确定：两个系统都在 `CommitFacts` 中，而注册表按
//! `(stage, id)` 排序，因此 `6` 总是排在 `16` 之前，让位判断总是看到同样的
//! stream.
//!
//! # 出生与死亡都从它们的事件中计数
//!
//! 计数取自事件流——`being.born` 与 `being.died`——因为
//! 状态既不记录出生 tick 也不记录死亡 tick：[`crate::state::Being`] 只有一个
//! `alive` 标志而没有时间戳，因此「*在这个 tick 上*有多少死亡」无法从
//! 快照读出。两种 kind 自 JOB-0014 起都有生产者：`population_system`
//! 在它发出的 `AddBeing` 旁边追加 `being.born`，而 `needs_system` 在
//! 把 `alive` 翻为 false 的那一处追加 `being.died`。为此 payload 布局
//! 不必改变——它在第一天就按这些计数器留好了尺寸，这正是
//! 添加生产者不算 wire 格式变更的原因。

use world_domain::{
    EntityId, EventActor, KindId, Payload, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use crate::systems::narrative_system::EVENT_KIND_TICK_DIGEST;

/// 本系统的 id：`16`。
pub const SYSTEM_ID: SystemId = SystemId::new(16);

/// 声明本系统读什么、写什么，以及多久运行一次。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::CommitFacts,
    &[StateLens::Society, StateLens::Narrative],
    &[StateLens::Narrative],
    world_domain::Cadence::EVERY_TICK,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// 出生被记录在哪个事件 kind 下。
///
/// Produced by [`crate::systems::population_system`], one event per newborn, subject = the
/// 出生地点（新生儿在 tick 前的状态中尚不存在）。
pub const EVENT_KIND_BEING_BORN: &str = "being.born";

/// 死亡被记录在哪个事件 kind 下。
///
/// 由 [`crate::systems::needs_system`] 产生，位于 crate 中把 `alive`
/// `Being::alive` to false, subject = the being that died.
pub const EVENT_KIND_BEING_DIED: &str = "being.died";

/// digest payload 的字节大小：`tick(8) alive(4) births(4) deaths(4) accepted(4)`。
pub const DIGEST_PAYLOAD_LEN: usize = 24;

/// 追加本 tick 的那一份结构化 digest。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChronicleSystem;

impl ChronicleSystem {
    /// 创建本系统。它不持有状态；一切都由世界状态携带。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ChronicleSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    /// 追加 digest，除非本 tick 已有同 kind 的事件落地。
    ///
    /// # Errors
    ///
    /// 当 kind 标签无法构造时返回 [`SystemError::InvalidChange`]，那将
    /// 意味着某个编译期常量不再是合法 kind——这是 bug，而不是输入。
    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // `cx.events` 正是本 tick 已提交的事件，因此这是「是否已被
        // digest 过？」的问题，而不是对历史的扫描。
        if cx
            .events
            .iter()
            .any(|event| event.kind().as_str() == EVENT_KIND_TICK_DIGEST)
        {
            return Ok(());
        }

        let Some(subject) = digest_subject(cx.state) else {
            return Ok(());
        };

        let kind =
            KindId::new(EVENT_KIND_TICK_DIGEST).map_err(|source| SystemError::InvalidChange {
                system: SYSTEM_ID,
                detail: source.to_string(),
            })?;

        let payload = digest_payload(cx);

        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
                .with_payload(Payload::new(payload)),
        });
        Ok(())
    }
}

/// `cx` 所属 tick 的定宽 digest 记录。
///
/// 这是 digest 布局的**唯一**编码器，由两个生产者共用，因此它们
/// 永远不会彼此漂移：[`ChronicleSystem`] 直接发出它，而
/// [`crate::systems::narrative_system`]——在出货注册表中胜出的那个——发出完全
/// 相同的字节。布局是：
///
/// ```text
/// tick(8) ‖ alive(4) ‖ births(4) ‖ deaths(4) ‖ accepted(4)
/// ```
///
/// 全部小端，`births` 与 `deaths` 从本 tick 已提交的 `being.born` 与 `being.died`
/// 事件中计数（那是计数唯一存在的地方：一个
/// [`crate::state::Being`] 携带 `alive` 标志而没有时间戳）。
pub(crate) fn digest_payload(cx: &SystemContext<'_>) -> Vec<u8> {
    let mut payload = Vec::with_capacity(DIGEST_PAYLOAD_LEN);
    payload.extend_from_slice(&cx.tick.get().to_le_bytes());
    payload.extend_from_slice(&count_u32(alive_count(cx.state)).to_le_bytes());
    payload.extend_from_slice(&count_kind(cx, EVENT_KIND_BEING_BORN).to_le_bytes());
    payload.extend_from_slice(&count_kind(cx, EVENT_KIND_BEING_DIED).to_le_bytes());
    payload
        .extend_from_slice(&count_kind(cx, crate::proposal::EVENT_PROPOSAL_ACCEPTED).to_le_bytes());
    payload
}

/// 此刻世界中活着的 being。
#[must_use]
pub fn alive_count(state: &WorldState) -> usize {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .count()
}

/// 本 tick 落地的 `kind` 事件有多少条。
fn count_kind(cx: &SystemContext<'_>, kind: &str) -> u32 {
    count_u32(
        cx.events
            .iter()
            .filter(|event| event.kind().as_str() == kind)
            .count(),
    )
}

/// 把 `usize` 饱和转换为 `u32`，因此 payload 字段永远不会回绕。
fn count_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// digest 事件被归档到哪个实体上。
///
/// 与 [`crate::systems::narrative_system`] 一致：digest 关于整个世界，
/// 而事件需要*某个*主体，因此取存在的最具体的一个——行星，然后
/// 地区，然后地点，然后 being。一个没有其中任何一项的世界（默认状态）
/// 没有可 digest 的东西，也没有合法主体，因此它得不到事件。
fn digest_subject(state: &WorldState) -> Option<EntityId> {
    state
        .physical
        .primary_planet
        .or_else(|| state.physical.regions.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
        .or_else(|| state.society.beings.keys().next().copied())
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick};

    use super::*;
    use crate::state::{Being, Location, Region, WorldState};

    fn location() -> EntityId {
        EntityId::from_parts(EntityKind::Location, 1).expect("location id")
    }

    fn state() -> WorldState {
        let mut state = WorldState::default();
        let region = EntityId::from_parts(EntityKind::Region, 1).expect("region id");
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "Lowlands".to_string(),
                climate_code: 3,
                food_capacity: Grams::new(100),
                x: 0,
                y: 0,
            },
        );
        state.physical.locations.insert(
            location(),
            Location {
                id: location(),
                region,
                name: "Field".to_string(),
                food_stock: Grams::new(10),
                food_capacity: Grams::new(100),
                regen_per_tick: Grams::new(1),
            },
        );
        for id in 1..=2 {
            let being = EntityId::from_parts(EntityKind::Being, id).expect("being id");
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("Being {id}"),
                    location: location(),
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: id == 1,
                },
            );
        }
        state
    }

    fn context<'a>(
        state: &'a WorldState,
        events: &'a [world_domain::EventEnvelope],
    ) -> SystemContext<'a> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events,
        }
    }

    #[test]
    fn the_digest_counts_the_living() {
        let state = state();
        let mut out = ChangeSet::new();
        ChronicleSystem::new()
            .run(&context(&state, &[]), &mut out)
            .expect("run");
        assert_eq!(out.len(), 1, "one digest per tick, got {out:?}");
        let Mutation::AppendEvent { draft } = out.iter().next().expect("one") else {
            panic!("expected an AppendEvent");
        };
        assert_eq!(draft.kind.as_str(), EVENT_KIND_TICK_DIGEST);
        let payload = draft.payload.as_bytes();
        assert_eq!(payload.len(), DIGEST_PAYLOAD_LEN);
        let alive = u32::from_le_bytes(payload[8..12].try_into().expect("alive"));
        assert_eq!(alive, 1, "only one of the two beings is alive");
    }

    #[test]
    fn an_existing_digest_this_tick_suppresses_this_one() {
        let state = state();
        let kind = KindId::new(EVENT_KIND_TICK_DIGEST).expect("kind");
        let existing = world_domain::EventEnvelope::new(
            world_domain::EventId::new("evt_1").expect("event id"),
            state.meta.world_id,
            state.meta.tick,
            world_domain::EventSequence::FIRST,
            kind,
            EventActor::System(SystemId::new(6)),
            location(),
            Payload::new(Vec::new()),
            None,
        );
        let mut out = ChangeSet::new();
        ChronicleSystem::new()
            .run(&context(&state, &[existing]), &mut out)
            .expect("run");
        assert!(
            out.is_empty(),
            "a digest already landed this tick; a second one would make it ambiguous: {out:?}"
        );
    }

    #[test]
    fn an_empty_world_has_nothing_to_digest() {
        let state = WorldState::default();
        let mut out = ChangeSet::new();
        ChronicleSystem::new()
            .run(&context(&state, &[]), &mut out)
            .expect("run");
        assert!(out.is_empty());
    }

    #[test]
    fn the_digest_records_the_tick_it_belongs_to() {
        let mut state = state();
        state.meta.tick = Tick::new(77);
        let mut out = ChangeSet::new();
        ChronicleSystem::new()
            .run(&context(&state, &[]), &mut out)
            .expect("run");
        let Mutation::AppendEvent { draft } = out.iter().next().expect("one") else {
            panic!("expected an AppendEvent");
        };
        let payload = draft.payload.as_bytes();
        let tick = u64::from_le_bytes(payload[0..8].try_into().expect("tick"));
        assert_eq!(tick, 77);
    }
}
