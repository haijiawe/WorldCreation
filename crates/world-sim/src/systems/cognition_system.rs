//! 让 being 在没有模型时也能行动的系统。
//!
//! [`CognitionSystem`] 运行在 [`Stage::DecideLocal`]，紧接
//! [`crate::systems::movement_system`] 之后，并为每个尚未为*本 tick*
//! 持有 intent 的活着的 being 写入 intent。这就是 `world-ai` 离线、被限流或
//! 根本没有为本次运行配置时世界仍在前进的原因。
//!
//! # 唯一要紧的规则
//!
//! ```text
//! if society.intents_decided_at[being] == Some(current_tick) { skip }
//! ```
//!
//! [`crate::state::Society::intents_decided_at`] 由
//! [`crate::change::Mutation::SetBeingIntent`] 写入，无论哪个通道落地它，所以这一处
//! 比较覆盖了本批次要防止的两种失效模式：
//!
//! * **同一 tick 中更早的模型 proposal。** [`crate::proposal::SYSTEM_PROPOSAL_INTAKE`]
//!   落地一个 intent 并盖上 tick 戳；cognition 随即跳过该 being，使模型的选择
//!   在它被作出那个 tick 存活下来。无条件决策会覆盖它。
//! * **更早 tick 遗留的 intent。** 戳记说的是 `N - 1` 而不是 `N`，所以
//!   cognition 再次决策，过期的 intent 被替换。仅因 intent *存在*
//!   就跳过，会让 being 永远冻结在它的第一次决策上，因为
//!   这张 map 从不清理。
//!
//! # 一次访问写什么
//!
//! 每个 being 至多四个 mutation，各有自己的理由：
//!
//! * [`crate::change::Mutation::SetBeingIntent`] —— 决策本身，来自
//!   [`crate::cognition::decide_intent`];
//! * [`crate::change::Mutation::SetMindGoal`] —— 仅当派生目标与
//!   已存目标不同时，来自 [`crate::cognition::derive_goal`]。目标比 intent 粗；
//!   它们使 [`crate::cognition::Goal::Belong`] 无需作者即可到达，这正是把
//!   一群人变成社会的东西；
//! * [`crate::change::Mutation::PushMemory`] —— 每个 being 每 tick 至多一条回忆，
//!   来自 [`crate::cognition::observe_memory`]；
//! * 不写 mood：每当心智写入落地，applier 就刷新 [`crate::cognition::Mind::mood`]
//!   （mood 为何没有自己的 mutation，见 [`crate::cognition`]）。
//!
//! # 为什么它是串行的
//!
//! `parallel_safe: false`。它读四个 lens、写其中两个，并刻意
//! 在同一阶段的 [`StateLens::Society`] 上与 [`crate::systems::movement_system`]
//! 冲突：movement 读取 cognition 可能写入的 intent，假装不是就会把一个
//! 真实的串行依赖藏到声明背后。只要任一方声称并行安全，
//! [`crate::registry::SystemRegistry`] 就拒绝该对，这正是想要的那道守卫。

use world_domain::{Stage, StateLens, SystemId, SystemMetaDescriptor, Tick};

use crate::change::{ChangeSet, Mutation};
use crate::cognition::{
    Crowd, SYSTEM_COGNITION, decide_intent_with, derive_goal_with, observe_memory,
};
use crate::error::SystemError;
use crate::system::System;
use crate::system::SystemContext;

/// 本 system 的 id：`15`。
///
/// 它住在 [`crate::cognition::SYSTEM_COGNITION`]，因为 [`crate::applier`] 需要这个
/// 数字来授权 `SetBeingIntent`，而不必依赖 system 类型。
pub const SYSTEM_ID: SystemId = SYSTEM_COGNITION;

/// 声明本 system 读什么、写什么，以及多久运行一次。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DecideLocal,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Economy,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Narrative],
    world_domain::Cadence::EVERY_TICK,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// 为模型本 tick 没有代言的每个 being 决定一个 intent。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CognitionSystem;

impl CognitionSystem {
    /// 创建该 system。它不持有状态；一切都在世界状态里。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CognitionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    /// 为 `cx.state` 决策，把 mutation 追加到 `out`。
    ///
    /// # Errors
    ///
    /// 目前永不失败：每个决策都是全函数，它提出的每次写入都是
    /// applier 接受的值。签名保持可失败，因为 [`System`] 要求如此，也
    /// 因为未来的规则（资源上限、冷却）可能拒绝。
    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // `cx.tick` 与 `state.meta.tick` 按构造相等 —— applier 拒绝 tick 与状态
        // 不一致的 change set。读上下文的 tick 让"本 tick"的比较保持
        // 显式，而不是暗示状态就是时钟。
        let tick = cx.tick;
        // `alive_count_at`/`neighbours_alive` 是 O(beings) 扫描，所以每个 being 问一次
        // 会让本 system 每 tick 变成 O(beings x beings)。`run` 在栈上时这些计数
        // 不可能变 —— applier 在它返回之后才落地 change set —— 所以一个
        // 索引服务整个循环，每个决策都逐位不变。
        let crowd = Crowd::of(cx.state);
        for record in cx.state.society.beings.values() {
            // 死去的 being 不行动，给它盖上 intent 会
            // 让活着/死去的区分在 intent map 中不可见。它的心智不被触碰：
            // 其所有者死去时记忆不会被删除。
            if !record.alive {
                continue;
            }
            if cx.state.society.intent_decided_at(record.id) == Some(tick) {
                continue;
            }

            let intent = decide_intent_with(cx.state, &crowd, record.id, tick);
            out.push(Mutation::SetBeingIntent {
                id: record.id,
                intent,
            });

            let goal = derive_goal_with(cx.state, &crowd, record.id, tick);
            let stored = cx
                .state
                .narrative
                .minds
                .get(&record.id)
                .map(|mind| mind.goal);
            if stored != Some(goal) {
                out.push(Mutation::SetMindGoal {
                    id: record.id,
                    goal,
                });
            }

            if let Some(memory) = observe_memory(cx.state, record.id, tick, intent) {
                out.push(Mutation::PushMemory {
                    id: record.id,
                    memory,
                });
            }
        }
        Ok(())
    }
}

/// 一个 being 的 intent 被决定的 tick，用于诊断和测试。
///
/// 在这里而不是在状态上，读者就不必记住哪个 map 持有该戳记；
/// 它只是 [`crate::state::Society::intents_decided_at`] 的普通投影。
#[must_use]
pub fn decided_at(state: &crate::state::WorldState, being: world_domain::EntityId) -> Option<Tick> {
    state.society.intent_decided_at(being)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, BeingIntent, EntityId, EntityKind};

    use super::*;
    use crate::change::ChangeSet;
    use crate::state::{Being, WorldState};

    fn being(id: u32) -> EntityId {
        EntityId::from_parts(EntityKind::Being, u128::from(id)).expect("being id")
    }

    fn state() -> WorldState {
        let mut state = WorldState::default();
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("location id");
        state.physical.locations.insert(
            location,
            crate::state::Location {
                id: location,
                region: EntityId::from_parts(EntityKind::Region, 1).expect("region id"),
                name: "Field".to_string(),
                food_stock: world_domain::Grams::new(10),
                food_capacity: world_domain::Grams::new(100),
                regen_per_tick: world_domain::Grams::new(1),
            },
        );
        state.society.beings.insert(
            being(1),
            Being {
                id: being(1),
                name: "Ada".to_string(),
                location,
                hunger: BasisPoints::new(9_000),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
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
    fn a_hungry_being_forages_for_itself() {
        let state = state();
        let mut out = ChangeSet::new();
        CognitionSystem::new()
            .run(&context(&state), &mut out)
            .expect("run");
        assert!(out.iter().any(|mutation| matches!(
            mutation,
            Mutation::SetBeingIntent {
                intent: BeingIntent::Forage,
                ..
            }
        )));
    }

    #[test]
    fn a_being_already_decided_this_tick_is_skipped() {
        let mut state = state();
        state.society.intents.insert(being(1), BeingIntent::Rest);
        state
            .society
            .intents_decided_at
            .insert(being(1), state.meta.tick);
        let mut out = ChangeSet::new();
        CognitionSystem::new()
            .run(&context(&state), &mut out)
            .expect("run");
        assert!(
            out.is_empty(),
            "a being whose intent was already decided this tick must be left alone, got {out:?}"
        );
    }

    #[test]
    fn a_stale_intent_is_replaced() {
        let mut state = state();
        // 严格大于零的 tick，使"在上一 tick 盖章"可与"本 tick 盖章"
        // 区分：在 tick 0 时 `saturating_sub(1)` 仍是 0，
        // 两种情况便会重合。
        state.meta.tick = Tick::new(5);
        state.society.intents.insert(being(1), BeingIntent::Idle);
        state
            .society
            .intents_decided_at
            .insert(being(1), Tick::new(4));
        let mut out = ChangeSet::new();
        CognitionSystem::new()
            .run(&context(&state), &mut out)
            .expect("run");
        assert!(out.iter().any(|mutation| matches!(
            mutation,
            Mutation::SetBeingIntent {
                intent: BeingIntent::Forage,
                ..
            }
        )));
    }

    #[test]
    fn a_dead_being_is_never_decided_for() {
        let mut state = state();
        if let Some(record) = state.society.beings.get_mut(&being(1)) {
            record.alive = false;
        }
        let mut out = ChangeSet::new();
        CognitionSystem::new()
            .run(&context(&state), &mut out)
            .expect("run");
        assert!(out.is_empty(), "the dead do not act, got {out:?}");
    }
}
