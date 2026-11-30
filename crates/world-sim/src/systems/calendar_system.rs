//! 日历：把 tick 转换为本地日期并宣告日边界。
//!
//! 本系统拥有日历的*内容*（某个 tick 落在哪个本地日），但
//! 不拥有逻辑时间的*推进*：[`crate::tick::advance_once`] 为每个系统移动
//! `meta.tick`/`meta.revision`，驱动则记录每个系统的
//! `SystemState.last_run`。留给本系统的是日历对世界产生的
//! 可观测效果：每当新的本地日开始时产生一个 `calendar.day_boundary` 事件，
//! 从而叙事拥有居民可以指认的时钟。
//!
//! 本系统读取 [`world_domain::StateLens::Meta`]（时钟与 tick）以及
//! [`world_domain::StateLens::Physical`] 与 [`world_domain::StateLens::Society`] 来挑选
//! 事件归档到的实体，并且只写入
//! [`world_domain::StateLens::Narrative`]，因此它从不修改世界聚合。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// 日历系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(1);

/// 每个本地日开始处发出的事件种类。
pub const EVENT_KIND_DAY_BOUNDARY: &str = "calendar.day_boundary";

/// 日历系统的静态描述。
///
/// 它读取时钟（[`StateLens::Meta`]）以及日边界事件可能归档到的
/// 实体（[`StateLens::Physical`]、[`StateLens::Society`]），并且只写入
/// [`StateLens::Narrative`].
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::CommitFacts,
    &[StateLens::Meta, StateLens::Physical, StateLens::Society],
    &[StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// 宣告本地日边界。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CalendarSystem;

impl CalendarSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CalendarSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let local = cx
            .state
            .meta
            .clock
            .tick_to_local_datetime(cx.tick)
            .map_err(|source| SystemError::Failed {
                system: SYSTEM_ID,
                detail: format!(
                    "the world clock cannot represent tick {tick}: {source}",
                    tick = cx.tick
                ),
            })?;

        if local.hour != 0 || local.minute != 0 || local.second != 0 {
            return Ok(());
        }

        let Some(subject) = boundary_subject(cx.state) else {
            return Ok(());
        };

        let kind =
            KindId::new(EVENT_KIND_DAY_BOUNDARY).map_err(|source| SystemError::InvalidChange {
                system: SYSTEM_ID,
                detail: source.to_string(),
            })?;

        let mut payload = Vec::with_capacity(6);
        payload.extend_from_slice(&local.year.to_le_bytes());
        payload.extend_from_slice(&local.day_of_year.to_le_bytes());

        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
                .with_payload(Payload::new(payload)),
        });
        Ok(())
    }
}

/// 挑选日边界事件归档到的实体。
///
/// 主行星是自然主体；尚未生成的世界
/// 依次回退到 region、location 与 being，而完全为空的世界就是
/// 不会得到事件。
fn boundary_subject(state: &WorldState) -> Option<EntityId> {
    state
        .physical
        .primary_planet
        .or_else(|| state.physical.regions.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
        .or_else(|| state.society.beings.keys().next().copied())
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind, Tick};

    use super::*;
    use crate::applier::{ApplyContext, apply};
    use crate::state::default_clock;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state_at(tick: Tick) -> WorldState {
        let planet = id(EntityKind::Planet, 1);
        let mut state = WorldState::default();
        state.meta.tick = tick;
        state.meta.clock = default_clock();
        state.physical.primary_planet = Some(planet);
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        }
    }

    #[test]
    fn emits_one_event_per_local_day() {
        let state = state_at(Tick::new(24));
        let mut changes = ChangeSet::new();
        CalendarSystem::new()
            .run(&context(&state), &mut changes)
            .expect("calendar run");
        assert_eq!(changes.len(), 1);
        let Mutation::AppendEvent { draft } = &changes.as_slice()[0] else {
            panic!("expected an appended event");
        };
        assert_eq!(draft.kind.to_string(), EVENT_KIND_DAY_BOUNDARY);
        assert_eq!(draft.payload.len(), 6);
    }

    #[test]
    fn stays_silent_inside_a_day() {
        let state = state_at(Tick::new(23));
        let mut changes = ChangeSet::new();
        CalendarSystem::new()
            .run(&context(&state), &mut changes)
            .expect("calendar run");
        assert!(changes.is_empty());
    }

    #[test]
    fn appending_the_event_advances_the_narrative() {
        let mut state = state_at(Tick::new(24));
        let before = state.narrative.events.len();
        let mut changes = ChangeSet::new();
        CalendarSystem::new()
            .run(&context(&state), &mut changes)
            .expect("calendar run");
        let now = state.meta.tick;
        apply(
            &mut state,
            &changes,
            &ApplyContext::new(now, SYSTEM_ID, Stage::CommitFacts),
        )
        .expect("apply");
        assert_eq!(state.narrative.events.len(), before + 1);
        assert_eq!(state.narrative.events[before].sequence().get(), 0);
    }

    #[test]
    fn an_empty_world_still_records_its_run_through_the_driver() {
        let mut state = WorldState::default();
        state.meta.clock = default_clock();
        let mut changes = ChangeSet::new();
        CalendarSystem::new()
            .run(&context(&state), &mut changes)
            .expect("calendar run");
        assert!(changes.is_empty(), "no subject means no event");
    }
}
