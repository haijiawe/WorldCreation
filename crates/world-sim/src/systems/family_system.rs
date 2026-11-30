//! 家庭系统 v1：日界补监护、结新婚姻、兜底结束丧偶婚姻。
//!
//! 只在 `ResolveDomains` 阶段运行，读 [`StateLens::Society`] 并写回同一段；
//! 不写事件、不写钱包、不改地点。配偶死亡通常由 [`crate::systems::aging_system`]
//! 在同一变更集发出 `EndMarriage`；`needs`/`war`/`exploration` 等绕过 Aging 的死亡
//! 由本系统在下一日界补发，避免有效婚姻长期挂着死者。两条路径都只在婚姻仍有效时
//! 发一次 `EndMarriage`，靠 applier 的“仍有效”校验避免重复写。

use std::collections::BTreeMap;

use world_domain::{Cadence, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::family;
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// 本系统的注册 id：`53`，接在 `52`（[`crate::systems::seir_system`]）之后。
pub const SYSTEM_ID: SystemId = SystemId::new(53);

/// 一天等于二十四 tick。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 日频。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 声明的元数据：读 Society，写 Society，串行。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society],
    &[StateLens::Society],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 家庭系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct FamilySystem;

impl FamilySystem {
    /// 建一个新系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// 当前应写入的监护关系；`None` 表示应清除。
fn desired_guardian(
    state: &WorldState,
    ward: world_domain::EntityId,
) -> Option<world_domain::EntityId> {
    if !family::is_alive(state, ward) || !family::is_minor(state, ward) {
        return None;
    }
    let current = state.society.guardians.get(&ward).copied();
    if let Some(guardian) = current {
        let same_house = family::household_of(state, ward)
            .zip(family::household_of(state, guardian))
            .is_some_and(|(left, right)| left.id == right.id);
        if family::is_alive(state, guardian) && !family::is_minor(state, guardian) && same_house {
            return Some(guardian);
        }
    }
    if !family::orphan_needs_guardian(state, ward) {
        return None;
    }
    family::guardian_candidates(state, ward).into_iter().next()
}

impl System for FamilySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 0. 配偶已死/失踪的婚姻在这里结束。Aging 已经在死亡当 tick 结束过的不再重复；
        //    被 needs / war / exploration 等直接杀死的配偶由本步兜底。
        let mut ending = std::collections::BTreeSet::new();
        for marriage in cx.state.society.marriages.values() {
            if marriage.is_active()
                && (!family::is_alive(cx.state, marriage.first)
                    || !family::is_alive(cx.state, marriage.second))
            {
                ending.insert(marriage.id);
            }
        }
        for id in ending {
            out.push(Mutation::EndMarriage { id });
        }

        // 1. 监护：一次只对每个被监护人写一条，避免 clear + set 写同一字段两次。
        let mut desired: BTreeMap<world_domain::EntityId, Option<world_domain::EntityId>> =
            BTreeMap::new();
        for ward in cx.state.society.guardians.keys().copied() {
            desired.insert(ward, desired_guardian(cx.state, ward));
        }
        for ward in cx.state.society.beings.keys().copied() {
            if family::orphan_needs_guardian(cx.state, ward) {
                desired
                    .entry(ward)
                    .or_insert_with(|| desired_guardian(cx.state, ward));
            }
        }
        for (ward, guardian) in desired {
            if cx.state.society.guardians.get(&ward).copied() != guardian {
                out.push(Mutation::SetGuardian { ward, guardian });
            }
        }

        // 2. 新婚姻：候选已排除在世/成年/异性/无配偶/近亲；这里只补号。
        let mut next_id = family::next_marriage_id(cx.state);
        for (first, second) in family::marriage_candidates(cx.state) {
            out.push(Mutation::AddMarriage {
                id: next_id,
                first,
                second,
            });
            next_id = next_id.saturating_add(1);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick};

    use super::*;
    use crate::birth::{BirthBazi, BirthRecord, Household, Sex};
    use crate::state::{Being, Location, WorldState};
    use crate::system::RngScope;

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("being id")
    }

    fn test_state() -> WorldState {
        let mut state = WorldState::default();
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("location");
        state.physical.locations.insert(
            location,
            Location {
                id: location,
                region: EntityId::from_parts(EntityKind::Region, 1).expect("region"),
                name: "here".to_owned(),
                food_stock: Grams::new(1),
                food_capacity: Grams::new(10),
                regen_per_tick: Grams::new(1),
            },
        );
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: Tick::ZERO,
            rng: RngScope::new(0, SYSTEM_ID, Tick::ZERO),
            events: &[],
        }
    }

    fn add_person(
        state: &mut WorldState,
        id: EntityId,
        sex: Sex,
        age: u32,
        father: Option<EntityId>,
        mother: Option<EntityId>,
        alive: bool,
    ) {
        let location = *state.physical.locations.keys().next().expect("location");
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("B{counter}", counter = id.raw()),
                location,
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::ZERO,
                alive,
            },
        );
        state
            .society
            .lives
            .insert(id, crate::aging::Life::new(age * 365, 98 * 365));
        state.society.births.insert(
            id,
            BirthRecord {
                birth_day: -i64::from(age) * 365,
                birth_hour: 0,
                birth_minute: 0,
                sex,
                father,
                mother,
                ancestral_virtue: 0,
                bazi: BirthBazi {
                    pillars: [[0, 0]; 4],
                    element_counts: [0; 5],
                },
                household_id: 1,
            },
        );
    }

    #[test]
    fn family_system_marries_and_guards_orphans() {
        let mut state = test_state();
        let father = being(1);
        let mother = being(2);
        let child = being(3);
        let aunt = being(4);
        add_person(&mut state, father, Sex::Male, 30, None, None, false);
        add_person(&mut state, mother, Sex::Female, 28, None, None, false);
        add_person(
            &mut state,
            child,
            Sex::Female,
            5,
            Some(father),
            Some(mother),
            true,
        );
        add_person(&mut state, aunt, Sex::Female, 40, None, None, true);
        state.society.households.insert(
            1,
            Household {
                id: 1,
                founded_tick: Tick::ZERO,
                members: [child, aunt].into_iter().collect(),
            },
        );
        let mut out = ChangeSet::new();
        FamilySystem::new()
            .run(&context(&state), &mut out)
            .expect("family run");
        assert!(out.iter().any(|mutation| matches!(
            mutation,
            Mutation::SetGuardian {
                ward,
                guardian: Some(guardian)
            } if *ward == child && *guardian == aunt
        )));
    }

    #[test]
    fn family_system_ends_a_marriage_when_a_spouse_dies_outside_aging() {
        let mut state = test_state();
        let man = being(20);
        let woman = being(21);
        add_person(&mut state, man, Sex::Male, 30, None, None, false);
        add_person(&mut state, woman, Sex::Female, 28, None, None, true);
        state.society.marriages.insert(
            1,
            crate::family::Marriage {
                id: 1,
                first: man,
                second: woman,
                started_tick: Tick::ZERO,
                ended_tick: None,
            },
        );
        let mut out = ChangeSet::new();
        FamilySystem::new()
            .run(&context(&state), &mut out)
            .expect("family run");
        assert!(out.iter().any(|mutation| matches!(
            mutation,
            Mutation::EndMarriage { id } if *id == 1
        )));
    }

    #[test]
    fn family_system_pairs_adults() {
        let mut state = test_state();
        let man = being(10);
        let woman = being(11);
        add_person(&mut state, man, Sex::Male, 30, None, None, true);
        add_person(&mut state, woman, Sex::Female, 28, None, None, true);
        let mut out = ChangeSet::new();
        FamilySystem::new()
            .run(&context(&state), &mut out)
            .expect("family run");
        assert!(out.iter().any(|mutation| matches!(
            mutation,
            Mutation::AddMarriage { first, second, .. } if *first == man && *second == woman
        )));
    }
}
