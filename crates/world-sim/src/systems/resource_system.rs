//! 资源：食物在其生长之处再生，在 being 居住之处被吃掉。
//!
//! 每六个 tick，每个 location 恢复 `regen_per_tick` 克，钳制于其
//! 容量，随后每个站在该处的存活 being 若有可用食物则采获一克。
//! 一顿 meal 降低 hunger [`FEED_RELIEF`]，并提升 energy
//! [`ENERGY_PER_MEAL`]，两者均被钳制。
//!
//! 本系统是对两个聚合的读-改-写，因此它在本地映射中计算整个 tick 的
//! 效果，然后对每个变更字段发出一个 mutation。这保持了
//! 变更集内部一致（没有字段被写两次），并保持结果
//! 与访问顺序无关：location 与 being 按升序的
//! [`world_domain::EntityId`] 顺序遍历，因为两个映射都是 [`std::collections::BTreeMap`]。

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

/// 资源系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(4);

/// 资源系统运行的频率，以 tick 计。
pub const RUN_EVERY_TICKS: u32 = 6;

/// 资源系统的运行节奏：每六个 tick 一次。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 有食物时单个 being 每次运行吃掉的克数。
pub const HARVEST_PER_BEING: Grams = Grams::new(1);

/// 一顿 meal 提供的饥饿缓解量，以基点计。
pub const FEED_RELIEF: BasisPoints = BasisPoints::new(400);

/// 一顿 meal 提供的能量，以基点计。
pub const ENERGY_PER_MEAL: BasisPoints = BasisPoints::new(100);

/// 资源系统的静态描述。
///
/// 对它触及的两个聚合的读-改-写：它读取食物库存
/// （[`StateLens::Physical`]）与站在其上的 being（[`StateLens::Society`]），并
/// 把两者都写回。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Physical, StateLens::Society],
    &[StateLens::Physical, StateLens::Society],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 再生食物并喂养站在其上的 being。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceSystem;

impl ResourceSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ResourceSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 计划阶段：本地映射保存本 tick 的意向值。
        let mut stock: BTreeMap<EntityId, Grams> = BTreeMap::new();
        for (id, location) in &cx.state.physical.locations {
            let regenerated = location
                .food_stock
                .get()
                .saturating_add(location.regen_per_tick.get())
                .min(location.food_capacity.get())
                .max(0);
            stock.insert(*id, Grams::new(regenerated));
        }

        let mut fed: BTreeMap<EntityId, (BasisPoints, BasisPoints)> = BTreeMap::new();
        for being in cx.state.society.beings.values() {
            if !being.alive || being.hunger <= BasisPoints::ZERO {
                continue;
            }
            let Some(available) = stock.get_mut(&being.location) else {
                continue;
            };
            if *available < HARVEST_PER_BEING {
                continue;
            }
            *available = Grams::new(available.get().saturating_sub(HARVEST_PER_BEING.get()));
            let hunger = being
                .hunger
                .get()
                .saturating_sub(FEED_RELIEF.get())
                .max(BasisPoints::ZERO.get());
            let energy = being
                .energy
                .get()
                .saturating_add(ENERGY_PER_MEAL.get())
                .min(BasisPoints::HUNDRED_PERCENT.get());
            fed.insert(
                being.id,
                (BasisPoints::new(hunger), BasisPoints::new(energy)),
            );
        }

        // 产出阶段：每个变更字段一个 mutation，按 id 升序。
        for (id, value) in &stock {
            let Some(location) = cx.state.physical.locations.get(id) else {
                continue;
            };
            if *value != location.food_stock {
                out.push(Mutation::SetFoodStock {
                    id: *id,
                    value: *value,
                });
            }
        }
        for (id, (hunger, energy)) in &fed {
            let Some(being) = cx.state.society.beings.get(id) else {
                continue;
            };
            if *hunger != being.hunger {
                out.push(Mutation::SetBeingHunger {
                    id: *id,
                    value: *hunger,
                });
            }
            if *energy != being.energy {
                out.push(Mutation::SetBeingEnergy {
                    id: *id,
                    value: *energy,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityKind, Tick};

    use super::*;
    use crate::state::{Being, Location, Physical, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state(stock: i64, capacity: i64, regen: i64, hunger: i32, energy: i32) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let location = id(EntityKind::Location, 1);
        let being = id(EntityKind::Being, 1);
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: BTreeMap::new(),
                locations: [(
                    location,
                    Location {
                        id: location,
                        region,
                        name: "L".to_owned(),
                        food_stock: Grams::new(stock),
                        food_capacity: Grams::new(capacity),
                        regen_per_tick: Grams::new(regen),
                    },
                )]
                .into_iter()
                .collect(),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "B".to_owned(),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(energy),
                alive: true,
            },
        );
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::ZERO),
            events: &[],
        }
    }

    #[test]
    fn food_regenerates_and_clamps_at_capacity() {
        let state = state(95, 100, 10, 0, 0);
        let mut changes = ChangeSet::new();
        ResourceSystem::new()
            .run(&context(&state), &mut changes)
            .expect("resource run");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes.as_slice()[0].after_text(), "food_stock=100");
    }

    #[test]
    fn a_meal_lowers_hunger_and_raises_energy() {
        let state = state(10, 100, 0, 1_000, 1_000);
        let mut changes = ChangeSet::new();
        ResourceSystem::new()
            .run(&context(&state), &mut changes)
            .expect("resource run");
        assert_eq!(changes.len(), 3);
        assert_eq!(changes.as_slice()[0].after_text(), "food_stock=9");
        assert_eq!(changes.as_slice()[1].after_text(), "hunger=600");
        assert_eq!(changes.as_slice()[2].after_text(), "energy=1100");
    }

    #[test]
    fn no_food_means_no_meal() {
        let state = state(0, 100, 0, 5_000, 5_000);
        let mut changes = ChangeSet::new();
        ResourceSystem::new()
            .run(&context(&state), &mut changes)
            .expect("resource run");
        assert!(changes.is_empty());
    }

    #[test]
    fn the_registry_accepts_the_resource_system_with_its_six_tick_cadence() {
        // 单看 `assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS)` 是同义反复：
        // `CADENCE` 正是由那个常量构建的。内核真正依赖的是
        // 某个*注册表*接受该描述符并保留六 tick 间隔，因为
        // 那正是 tick 驱动据以调度的值。
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(ResourceSystem::new())])
            .expect("the resource descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.cadence.ticks(), RUN_EVERY_TICKS);

        // 而且它确实是批量节奏而非每个 tick，否则上面的断言
        // 对一个持续运行的系统会平凡成立。
        assert_ne!(
            meta.cadence,
            Cadence::EVERY_TICK,
            "a cadence-6 system must not be scheduled on every tick"
        );
        assert!(
            meta.cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS)))
        );
        assert!(
            !meta
                .cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS - 1)))
        );
    }
}
