//! 文明阶段：棘轮机制，每次前进一级。
//!
//! 阶段是关于社会如何组织的一种主张，而它的门槛是可读的
//! 数字（[`crate::society::stage_population_requirement`] 与
//! [`crate::society::stage_tech_requirement`]）。本系统寻找位于当前阶段之上、
//! 且世界已经满足的最低阶段，并对它提出 proposal。
//!
//! # 每次运行只前进一级，绝不跳跃
//!
//! 即使一个五万人的世界已经满足直到 `Empire` 的每一道门槛，本系统
//! 也只提出下一级。有两个原因，都关乎记录而非机制：
//!
//! 1. 否则 [`crate::state::Civilization::stage_since`] 将失去意义——某个
//!    世界成为酋邦的那个 tick 永远不会被记下，因为它被直接跨过了。
//! 2. applier 接受任何严格更高的阶段，因此跳跃式系统会是合法的。
//!    “一次一级”的规则属于生产者侧的策略，在那里它可被读到。
//!
//! # 它写入什么
//!
//! 至多一个 [`Mutation::SetCivilizationStage`]，且只针对严格高于
//! 当前阶段的阶段。绝不回退、绝不重复：applier 两者都拒绝，本系统
//! 根本不会提出它们。

use world_domain::{Cadence, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::society::{CivilizationStage, stage_unlocked};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// 文明阶段系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(14);

/// 重新考虑阶段的频率，以 tick 计：默认时钟下每天一次。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 文明阶段系统的运行节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 文明阶段系统的静态描述。
///
/// 它读取 society（人口门槛背后的人口）与 civilization（
/// 当前阶段，以及技术门槛背后的 tech），且只写入 civilization。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society, StateLens::Civilization],
    &[StateLens::Civilization],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 当下一级的门槛被满足时推进文明阶段。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CivilizationStageSystem;

impl CivilizationStageSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CivilizationStageSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        if let Some(stage) = next_reachable_stage(cx.state) {
            out.push(Mutation::SetCivilizationStage { stage });
        }
        Ok(())
    }
}

/// 当前阶段之上、其门槛已被世界满足的最低阶段。
///
/// 升序顺序正是让它成为*下一*级而非可达最高级的原因：
/// 第一个被解锁的候选，按构造即高出一级。
#[must_use]
pub fn next_reachable_stage(state: &WorldState) -> Option<CivilizationStage> {
    let current = state.civilization.stage;
    CivilizationStage::ALL
        .iter()
        .copied()
        .filter(|candidate| candidate.ordinal() > current.ordinal())
        .find(|candidate| stage_unlocked(state, *candidate))
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityId, EntityKind, Tick};

    use super::*;
    use crate::society::{TechNode, stage_population_requirement};
    use crate::state::{Being, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state(beings: u32) -> WorldState {
        let mut state = WorldState::default();
        for counter in 1..=u128::from(beings) {
            let being_id = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being_id,
                Being {
                    id: being_id,
                    name: format!("being {counter}"),
                    location: id(EntityKind::Location, 1),
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    /// 已发现全部技术的世界：只剩人口门槛。
    fn with_every_tech(mut state: WorldState) -> WorldState {
        for &tech in TechNode::ALL {
            state.civilization.discovered.insert(tech);
        }
        state
    }

    fn context(state: &WorldState, tick: u64) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: Tick::new(tick),
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::new(tick)),
            events: &[],
        }
    }

    fn run(state: &WorldState, tick: u64) -> ChangeSet {
        let mut changes = ChangeSet::new();
        CivilizationStageSystem::new()
            .run(&context(state, tick), &mut changes)
            .expect("civilization stage run");
        changes
    }

    fn proposed(changes: &ChangeSet) -> Option<CivilizationStage> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::SetCivilizationStage { stage } => Some(*stage),
            _ => None,
        })
    }

    #[test]
    fn a_band_of_forty_nine_stays_a_band() {
        assert!(run(&with_every_tech(state(49)), 24).is_empty());
    }

    #[test]
    fn a_band_of_fifty_becomes_a_tribe() {
        assert_eq!(
            proposed(&run(&with_every_tech(state(50)), 24)),
            Some(CivilizationStage::Tribe)
        );
    }

    #[test]
    fn only_a_higher_reachable_stage_is_ever_proposed() {
        // 对每个当前阶段，取恰好通过*该*阶段自身
        // 人口门槛的人口。若候选过滤使用 `>=`，就会提出世界
        // 已经所处的那个阶段，本测试便会失败。
        for current in CivilizationStage::ALL {
            let beings = stage_population_requirement(current);
            let mut at_gate = with_every_tech(state(beings));
            at_gate.civilization.stage = current;
            let changes = run(&at_gate, 24);
            if let Some(stage) = proposed(&changes) {
                assert!(
                    stage.ordinal() > current.ordinal(),
                    "{stage:?} was proposed over {current:?} at {beings} beings"
                );
            }
            // 而一个不足自身门槛的 being 完全不会提出任何 proposal。
            let mut short = with_every_tech(state(beings.saturating_sub(1)));
            short.civilization.stage = current;
            assert!(
                run(&short, 24).is_empty(),
                "{current:?} advanced below its own gate"
            );
        }
    }

    #[test]
    fn a_world_walks_up_one_rung_per_run() {
        // 五万人且拥有全部技术：从 Band 到 Empire 共四次运行，每次一级，
        // 之后不再有运行提出任何东西。
        let mut state = with_every_tech(state(50_000));
        let mut walked = Vec::new();
        for tick in 1..=6u64 {
            let mut changes = ChangeSet::new();
            CivilizationStageSystem::new()
                .run(&context(&state, tick), &mut changes)
                .expect("civilization stage run");
            match proposed(&changes) {
                Some(stage) => {
                    state.civilization.stage = stage;
                    walked.push(stage);
                }
                None => break,
            }
        }
        assert_eq!(
            walked,
            vec![
                CivilizationStage::Tribe,
                CivilizationStage::Chiefdom,
                CivilizationStage::State,
                CivilizationStage::Empire,
            ]
        );
    }

    #[test]
    fn a_chiefdom_needs_agriculture_not_just_people() {
        let mut state = state(500);
        state.civilization.stage = CivilizationStage::Tribe;
        assert!(
            next_reachable_stage(&state).is_none(),
            "five hundred people without agriculture stay a tribe"
        );
        state.civilization.discovered.insert(TechNode::Fire);
        state.civilization.discovered.insert(TechNode::Agriculture);
        assert_eq!(
            next_reachable_stage(&state),
            Some(CivilizationStage::Chiefdom)
        );
    }

    #[test]
    fn an_empire_is_the_top_of_the_ratchet() {
        let mut state = with_every_tech(state(50_000));
        state.civilization.stage = CivilizationStage::Empire;
        assert!(
            run(&state, 24).is_empty(),
            "there is nothing above an empire to become"
        );
    }

    #[test]
    fn the_registry_accepts_the_civilization_stage_system() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(CivilizationStageSystem::new())])
                .expect("one valid system");
        assert_eq!(registry.len(), 1);
        assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS);
        let system = CivilizationStageSystem::new();
        assert!(!system.meta().parallel_safe);
    }
}
