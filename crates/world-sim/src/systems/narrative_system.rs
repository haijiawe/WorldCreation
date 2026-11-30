//! 叙事：每个 tick 一个摘要事件，概述刚发生的事。
//!
//! 该 tick 已提交的事实已经是
//! [`world_domain::StateLens::Narrative`] 中的独立事件；本系统添加把它们
//! 串联起来的句子。它运行在最后一个非投影阶段，因此 `cx.events` 已包含
//! 其他系统本 tick 提交的全部内容，并将其归约为单个
//! `narrative.tick_digest` event.
//!
//! # payload 即编年记录
//!
//! 摘要携带与 [`crate::systems::chronicle_system`] **相同的定宽记录**
//! —— 由它定义 —— `tick(8) alive(4) births(4) deaths(4) accepted(4)`，经由同一编码器，
//! 因此无论两个生产者中哪个在某个 tick 获胜，读者看到的都是同一布局。本系统
//! 在出货注册表中获胜（它在 `CommitFacts` 中 id 更小），这正是让
//! 编年的 births 与 deaths 计数器得以可观测的原因。
//!
//! 把摘要保持为普通事件意味着叙事是自描述的：
//! 读者可以数摘要来知道模拟了多少 tick，而无需信任
//! `meta.tick`.
//!
//! # 不写散文
//!
//! 每个字段都是小端整数。若摘要携带一句话，就需要
//! tick 内部有模型，那会破坏可复现性；数字可由投影渲染成任何
//! 语言。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use crate::systems::chronicle_system::digest_payload;

/// 叙事系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(6);

/// 每个模拟 tick 发出一次的事件种类。
pub const EVENT_KIND_TICK_DIGEST: &str = "narrative.tick_digest";

/// 叙事系统的静态描述。
///
/// 它读取该 tick 已提交的事件（[`StateLens::Narrative`] 内容，经由
/// [`SystemContext::events`] 移交），以及摘要可归档到的实体
/// （[`StateLens::Physical`]、[`StateLens::Society`]），并写入 [`StateLens::Narrative`]：
/// 即对它摘要的叙事做读-改-写。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::CommitFacts,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// 把每个 tick 的事件归约为一个摘要事件。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NarrativeSystem;

impl NarrativeSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for NarrativeSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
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

/// 挑选摘要事件归档到的实体。
///
/// 摘要关乎世界而非某个 being，因此它使用
/// 世界最稳定的实体：首先是主行星，然后是第一个 region、location 或 being。完全
/// 为空的世界没有可归档摘要之处，因而不会得到摘要。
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
    use std::collections::BTreeMap;

    use world_domain::{
        BasisPoints, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams, KindId,
        Payload, Tick,
    };

    use super::*;
    use crate::state::{Being, Location, Physical, WorldState};
    use crate::systems::chronicle_system::{
        DIGEST_PAYLOAD_LEN, EVENT_KIND_BEING_BORN as EVENT_KIND_BORN,
        EVENT_KIND_BEING_DIED as EVENT_KIND_DIED,
    };

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state() -> WorldState {
        let region = id(EntityKind::Region, 1);
        let location = id(EntityKind::Location, 1);
        let being = id(EntityKind::Being, 1);
        let mut state = WorldState::default();
        state.meta.tick = Tick::new(3);
        state.physical = Physical {
            celestial: Default::default(),
            primary_planet: None,
            regions: BTreeMap::new(),
            locations: [(
                location,
                Location {
                    id: location,
                    region,
                    name: "L".to_owned(),
                    food_stock: Grams::new(1),
                    food_capacity: Grams::new(1),
                    regen_per_tick: Grams::ZERO,
                },
            )]
            .into_iter()
            .collect(),
            cities: std::collections::BTreeMap::new(),
        };
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "B".to_owned(),
                location,
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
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
    fn emits_one_digest_per_tick() {
        let state = state();
        let mut changes = ChangeSet::new();
        NarrativeSystem::new()
            .run(&context(&state, &[]), &mut changes)
            .expect("narrative run");
        assert_eq!(changes.len(), 1);
        let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
            panic!("expected an appended event");
        };
        assert_eq!(draft.kind.to_string(), EVENT_KIND_TICK_DIGEST);
        assert_eq!(draft.payload.len(), DIGEST_PAYLOAD_LEN);
    }

    #[test]
    fn the_digest_counts_the_beings_of_the_world() {
        let state = state();
        let subject = digest_subject(&state).expect("subject");
        let events: Vec<_> = (0..2_u32)
            .map(|sequence| {
                EventEnvelope::new(
                    EventId::new(format!("evt_{sequence}")).expect("test event id"),
                    state.meta.world_id,
                    Tick::new(3),
                    EventSequence::new(sequence),
                    KindId::new("test.event").expect("test kind"),
                    EventActor::System(SYSTEM_ID),
                    subject,
                    Payload::new(Vec::new()),
                    None,
                )
            })
            .collect();
        let mut changes = ChangeSet::new();
        NarrativeSystem::new()
            .run(&context(&state, &events), &mut changes)
            .expect("narrative run");
        let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
            panic!("expected an appended event");
        };
        // 布局即编年的：tick(8) alive(4) births(4) deaths(4) accepted(4)。
        let tick = u64::from_le_bytes(
            draft.payload.as_bytes()[0..8]
                .try_into()
                .expect("eight bytes"),
        );
        let alive = u32::from_le_bytes(
            draft.payload.as_bytes()[8..12]
                .try_into()
                .expect("four bytes"),
        );
        assert_eq!(tick, 3);
        assert_eq!(alive, 1, "the one being of the fixture is alive");
        assert_eq!(EventSequence::FIRST.get(), 0);
    }

    #[test]
    fn a_birth_and_a_death_reach_the_digest() {
        let state = state();
        let subject = digest_subject(&state).expect("subject");
        let events: Vec<_> = [EVENT_KIND_BORN, EVENT_KIND_DIED]
            .into_iter()
            .enumerate()
            .map(|(sequence, kind)| {
                EventEnvelope::new(
                    EventId::new(format!("evt_{sequence}")).expect("test event id"),
                    state.meta.world_id,
                    Tick::new(3),
                    EventSequence::new(u32::try_from(sequence).expect("sequence")),
                    KindId::new(kind).expect("test kind"),
                    EventActor::System(SYSTEM_ID),
                    subject,
                    Payload::new(Vec::new()),
                    None,
                )
            })
            .collect();
        let mut changes = ChangeSet::new();
        NarrativeSystem::new()
            .run(&context(&state, &events), &mut changes)
            .expect("narrative run");
        let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
            panic!("expected an appended event");
        };
        let word = |range: std::ops::Range<usize>| -> u32 {
            u32::from_le_bytes(
                draft.payload.as_bytes()[range]
                    .try_into()
                    .expect("four bytes"),
            )
        };
        assert_eq!(word(12..16), 1, "one birth this tick");
        assert_eq!(word(16..20), 1, "one death this tick");
    }
}
