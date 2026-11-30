//! 技术：每次运行只能爬一级阶梯，而且只能是下一级。
//!
//! 阶梯是一个前缀（[`crate::society::TechNode`]）：当它下面每一级都已被发现时，
//! 某一级才可被发现。该检查位于 applier 中，它会拒绝跳级——本
//! 系统是同一条规则的生产者侧，只请求
//! [`crate::society::next_undiscovered`]，因此它也无法跳过一步。
//!
//! # 两道门，都可读取
//!
//! * **人口**——[`crate::society::tech_population_requirement`]：某一级需要足够
//!   多的人在某处尝试过。
//! * **接触**——[`crate::society::TECH_CONTACT_POPULATION`]：至少有一处地点容纳
//!   那么多存活 being。二十名彼此隔绝的隐士发明不出农业；二十个人
//!   在同一座山谷里则能。这就是“发现需要接触”这道门，它也正是
//!   稀疏分布的人口停滞、而密集人口前进的原因。
//!
//! # 它写入什么
//!
//! 每次运行至多一次 [`Mutation::DiscoverTech`]。每次运行一级，而非每个 tick 一级：
//! 发现是一条带 tick 的事实（[`crate::state::Civilization`] 记录该阶段何时
//! 上升），而一次运行发现四级会让“这个世界何时学会
//! 书写”变得无法回答。
//!
//! 系统读取物理世界，只是为了坚持人群站在世界确实拥有的
//! 地方：一个 `location` 不在 `physical.locations` 中的 being，
//! 其发现无处归属。

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::society::{
    TECH_CONTACT_POPULATION, TechNode, next_undiscovered, population_total,
    tech_population_requirement,
};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// technology 系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(13);

/// 多久尝试一次发现，以 tick 计：在默认时钟下每天一次。
pub const RUN_EVERY_TICKS: u32 = 24;

/// technology 系统的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// technology 系统的静态描述。
///
/// 它读取社会（谁活着、在哪里）、物理世界（那些地方是否
/// 存在）与文明（已知什么），并且只写文明。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Civilization,
    ],
    &[StateLens::Civilization],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 当世界为此做好准备时，发现技术阶梯的下一级。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TechnologySystem;

impl TechnologySystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for TechnologySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let Some(tech) = next_undiscovered(cx.state) else {
            return Ok(());
        };
        if population_total(cx.state) < tech_population_requirement(tech) {
            return Ok(());
        }
        if !has_contact(cx.state) {
            return Ok(());
        }
        out.push(Mutation::DiscoverTech { tech });
        Ok(())
    }
}

/// 当世界中某处地点至少容纳
/// [`TECH_CONTACT_POPULATION`] 个存活 being 时返回 `true`。
fn has_contact(state: &WorldState) -> bool {
    let mut crowd: BTreeMap<EntityId, u32> = BTreeMap::new();
    for being in state.society.beings.values() {
        if !being.alive || !state.physical.locations.contains_key(&being.location) {
            continue;
        }
        let count = crowd.entry(being.location).or_insert(0);
        *count = count.saturating_add(1);
    }
    crowd
        .values()
        .any(|count| *count >= TECH_CONTACT_POPULATION)
}

/// 本世界接下来会发现的级别，供诊断与测试使用。
#[must_use]
pub fn pending_discovery(state: &WorldState) -> Option<TechNode> {
    let tech = next_undiscovered(state)?;
    if population_total(state) < tech_population_requirement(tech) || !has_contact(state) {
        return None;
    }
    Some(tech)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Grams, Tick};

    use super::*;
    use crate::state::{Being, Location, Physical, Region, WorldState};

    /// 测试地点的容量，以克计。
    const CAPACITY: Grams = Grams::new(600);

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    /// 一个有 `locations` 处地点、`beings` 个存活 being 均匀分布其上的世界。
    fn state(locations: usize, beings: u32) -> WorldState {
        let region_id = id(EntityKind::Region, 1);
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: [(
                    region_id,
                    Region {
                        id: region_id,
                        name: "R".to_owned(),
                        climate_code: 8,
                        food_capacity: CAPACITY,
                        x: 0,
                        y: 0,
                    },
                )]
                .into_iter()
                .collect(),
                locations: (1..=locations)
                    .map(|index| {
                        let location_id = id(
                            EntityKind::Location,
                            u128::try_from(index).expect("small index"),
                        );
                        (
                            location_id,
                            Location {
                                id: location_id,
                                region: region_id,
                                name: format!("L{index}"),
                                food_stock: Grams::ZERO,
                                food_capacity: CAPACITY,
                                regen_per_tick: Grams::ZERO,
                            },
                        )
                    })
                    .collect(),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        // 填充最少的地点优先，使分散的人口保持分散。
        let mut assigned: Vec<EntityId> = state.physical.locations.keys().copied().collect();
        assigned.reverse();
        for counter in 1..=u128::from(beings) {
            let being_id = id(EntityKind::Being, counter);
            let index = usize::try_from(counter).expect("small counter") % locations.max(1);
            state.society.beings.insert(
                being_id,
                Being {
                    id: being_id,
                    name: format!("being {counter}"),
                    location: assigned[index],
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    /// 一个所有 `beings` 都站在同一处的世界。
    fn crowded(beings: u32) -> WorldState {
        let mut state = state(1, beings);
        let only = *state
            .physical
            .locations
            .keys()
            .next()
            .expect("one location");
        for being in state.society.beings.values_mut() {
            being.location = only;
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
        TechnologySystem::new()
            .run(&context(state, tick), &mut changes)
            .expect("technology run");
        changes
    }

    fn discovery(changes: &ChangeSet) -> Option<TechNode> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::DiscoverTech { tech } => Some(*tech),
            _ => None,
        })
    }

    #[test]
    fn an_empty_world_discovers_nothing() {
        assert!(
            run(&state(1, 0), 24).is_empty(),
            "Fire needs one being to light it"
        );
    }

    #[test]
    fn the_first_rung_is_fire() {
        // 十个人在一处：越过了 Fire 的人口门，也越过了接触门。
        assert_eq!(discovery(&run(&crowded(10), 24)), Some(TechNode::Fire));
    }

    #[test]
    fn a_rung_waits_for_its_population() {
        // Fire 已知；Agriculture 需要二十个 being，而这里只有十个。
        let mut state = crowded(10);
        state.civilization.discovered.insert(TechNode::Fire);
        assert!(
            run(&state, 24).is_empty(),
            "ten beings do not invent agriculture"
        );
    }

    #[test]
    fn a_rung_waits_for_contact() {
        // 二十个 being，但每处一个：任何地方都未满足人群门。
        let mut state = state(20, 20);
        state.civilization.discovered.insert(TechNode::Fire);
        assert!(
            run(&state, 24).is_empty(),
            "twenty isolated beings discover nothing"
        );
        // 同样的二十个集中在一处则可以。
        let mut together = crowded(20);
        together.civilization.discovered.insert(TechNode::Fire);
        assert_eq!(discovery(&run(&together, 24)), Some(TechNode::Agriculture));
    }

    #[test]
    fn the_next_undiscovered_rung_is_the_one_proposed() {
        let mut state = crowded(2_000);
        for tech in &[TechNode::Fire, TechNode::Agriculture, TechNode::Metallurgy] {
            state.civilization.discovered.insert(*tech);
        }
        assert_eq!(
            discovery(&run(&state, 24)),
            Some(TechNode::Writing),
            "the ladder is walked in order"
        );
    }

    #[test]
    fn only_one_rung_is_discovered_per_run() {
        let state = crowded(100_000);
        let changes = run(&state, 24);
        let discovered = changes
            .iter()
            .filter(|mutation| matches!(mutation, Mutation::DiscoverTech { .. }))
            .count();
        assert_eq!(discovered, 1);
    }

    #[test]
    fn a_finished_ladder_proposes_nothing() {
        let mut state = crowded(100_000);
        for &tech in TechNode::ALL {
            state.civilization.discovered.insert(tech);
        }
        assert!(run(&state, 24).is_empty(), "there is nothing left to learn");
    }

    #[test]
    fn the_contact_gate_is_the_documented_population() {
        let below = crowded(TECH_CONTACT_POPULATION - 1);
        let at = crowded(TECH_CONTACT_POPULATION);
        assert!(!has_contact(&below));
        assert!(has_contact(&at));
    }

    #[test]
    fn the_registry_accepts_the_technology_system_with_its_daily_cadence() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(TechnologySystem::new())])
                .expect("one valid system");
        assert_eq!(registry.len(), 1);
        assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS);
        let system = TechnologySystem::new();
        assert!(!system.meta().parallel_safe);
    }
}
