//! 派系：一个社会大到何时分裂，以及每一部分多强。
//!
//! 派系实力是*推导*出来的，从不作为事实存储。没有成员表：一个 being
//! 属于其 id 所落等级对应的派系
//! （[`crate::society::partition_members`]），因此成员关系不会偏离人口普查。
//! 本系统正是让存储的 [`crate::society::Faction::strength`] 与那份
//! derivation.
//!
//! # 派系何时形成
//!
//! 一次运行最多新增一个派系，且仅当
//!
//! ```text
//! factions.len() < min(MAX_FACTIONS, population_total / FACTION_FORMATION_POPULATION)
//! ```
//!
//! 因此头一百个 being 根本不在任何派系之下，第二个一百形成第一个
//! 派系，数量在 [`MAX_FACTIONS`] 处饱和。每次运行形成一个而不是一次全部形成，
//! 让政治地图保持可读：一次运行报告“出现了一个派系”，而不是“出现了七个”。
//!
//! # 它写什么
//!
//! 最多一条 [`Mutation::AddFaction`]——本 tick 成立的一个派系，带着其
//! 成员已经赋予它的实力——外加每条已有派系一条 [`Mutation::SetFactionStrength`]，
//! 前提是其推导实力不再等于存储值。两者在什么都没变时都会跳过，因此
//! 安静的世界产生一组空的改动。
//!
//! # 派系 id
//!
//! being id 由 [`crate::state::Society::beings`] 中已有的 being 推导而来，因为出生是
//! 唯一增长的种群。派系很少且受 [`MAX_FACTIONS`] 约束，因此它们的 id
//! 就是从“map 中最高的派系计数器加一”——仍然是 state 的纯函数，
//! 没有时钟、没有哈希、没有运行时计数器。

use world_domain::{
    Cadence, EntityId, EntityKind, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::society::{
    FACTION_FORMATION_POPULATION, MAX_FACTIONS, NAME_SYLLABLES, NAME_SYLLABLES_PER_NAME,
    compose_name, partition_members, population_total, strength_for_members,
};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// 派系系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(12);

/// 派系成员关系被重新推导的频率，以 tick 计：默认时钟下一天两次。
pub const RUN_EVERY_TICKS: u32 = 12;

/// 派系系统的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 每个派系名字抽取的音节数。
const SYLLABLE_COUNT: u32 = NAME_SYLLABLES.len() as u32;

/// 派系系统的静态描述。
///
/// 它只读写社会：成员关系是 being id 的函数，因此
/// 没有别处可读的东西。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society],
    &[StateLens::Society],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 形成派系，并让其实力始终等于成员的合力。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FactionSystem;

impl FactionSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for FactionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let state = cx.state;
        let existing = state.society.factions.len();
        let total = if existing < desired_factions(state) {
            let id = next_faction_id(state)?;
            let count = existing + 1;
            let rank = existing;
            let members = partition_members(state, rank, count);
            let name = faction_name(cx, id)?;
            out.push(Mutation::AddFaction {
                id,
                name,
                founded_tick: cx.tick,
                strength: strength_for_members(members),
            });
            count
        } else {
            existing
        };

        // 整个运行只算一次成员总量：一次成立之后，每个已有派系的成员
        // 都比原先少了（模数变了），因此它们一起被重新推导，
        // 而不是让 map 停在半更新的状态。
        if total == 0 {
            return Ok(());
        }
        for (index, faction) in state.society.factions.values().enumerate() {
            let members = partition_members(state, index, total);
            let strength = strength_for_members(members);
            if strength != faction.strength {
                out.push(Mutation::SetFactionStrength {
                    id: faction.id,
                    strength,
                });
            }
        }
        Ok(())
    }
}

/// 给定这个人口应当有多少个派系，不考虑它已经有多少个。
fn desired_factions(state: &WorldState) -> usize {
    let by_population = population_total(state) / FACTION_FORMATION_POPULATION;
    let by_population = usize::try_from(by_population).unwrap_or(usize::MAX);
    by_population.min(MAX_FACTIONS)
}

/// map 中最高的派系计数器加一，作为 faction-kind id。
///
/// 空的派系 map（或只含计数器 `1..=n` 的 id）会给出 `n + 1`：id 密集
/// 无空洞，加载时仅凭 state 重建。
fn next_faction_id(state: &WorldState) -> Result<EntityId, SystemError> {
    let highest = state
        .society
        .factions
        .keys()
        .map(|id| id.counter())
        .max()
        .unwrap_or(0);
    let counter = highest.saturating_add(1);
    EntityId::from_parts(EntityKind::Faction, counter).map_err(|source| SystemError::Failed {
        system: SYSTEM_ID,
        detail: format!("cannot mint a faction id for counter {counter}: {source}"),
    })
}

/// 为派系 `id` 组合出一个名字。
fn faction_name(cx: &SystemContext<'_>, id: EntityId) -> Result<String, SystemError> {
    let mut stream = cx.rng.stream(id, Purpose::Faction);
    let mut syllables = [0u32; NAME_SYLLABLES_PER_NAME];
    for slot in &mut syllables {
        *slot = stream
            .next_u32_below(SYLLABLE_COUNT)
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?;
    }
    Ok(compose_name(&syllables))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{BasisPoints, Tick};

    use super::*;
    use crate::society::Faction;
    use crate::state::Being;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn being(counter: u128) -> (EntityId, Being) {
        let being_id = id(EntityKind::Being, counter);
        (
            being_id,
            Being {
                id: being_id,
                name: format!("being {counter}"),
                location: id(EntityKind::Location, 1),
                hunger: BasisPoints::new(0),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        )
    }

    /// 一个有 `beings` 个活着的 being、`factions` 个派系且各自 `strength` 的世界。
    fn state(beings: u32, factions: usize, strength: BasisPoints) -> WorldState {
        let mut state = WorldState::default();
        for counter in 1..=u128::from(beings) {
            let (being_id, record) = being(counter);
            state.society.beings.insert(being_id, record);
        }
        let mut created = BTreeMap::new();
        for index in 1..=factions {
            let faction_id = id(EntityKind::Faction, index as u128);
            created.insert(
                faction_id,
                Faction {
                    id: faction_id,
                    name: format!("faction {index}"),
                    founded_tick: Tick::ZERO,
                    strength,
                },
            );
        }
        state.society.factions = created;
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
        FactionSystem::new()
            .run(&context(state, tick), &mut changes)
            .expect("faction run");
        changes
    }

    fn formed(changes: &ChangeSet) -> Option<(EntityId, BasisPoints, Tick)> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::AddFaction {
                id,
                strength,
                founded_tick,
                ..
            } => Some((*id, *strength, *founded_tick)),
            _ => None,
        })
    }

    fn strengths(changes: &ChangeSet) -> Vec<(EntityId, BasisPoints)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetFactionStrength { id, strength } => Some((*id, *strength)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn no_faction_forms_below_the_formation_population() {
        let state = state(99, 0, BasisPoints::new(0));
        assert!(run(&state, 12).is_empty(), "ninety-nine is not a society");
    }

    #[test]
    fn one_faction_forms_at_the_formation_population() {
        let state = state(100, 0, BasisPoints::new(0));
        let changes = run(&state, 12);
        let (faction_id, strength, founded) = formed(&changes).expect("the first faction forms");
        assert_eq!(faction_id.kind(), EntityKind::Faction);
        assert_eq!(faction_id.counter(), 1);
        assert_eq!(founded, Tick::new(12), "founded in the tick it appears");
        assert_eq!(
            strength,
            strength_for_members(100),
            "strength comes from the hundred members"
        );
        assert!(
            strengths(&changes).is_empty(),
            "a fresh faction needs no rewrite"
        );
    }

    #[test]
    fn only_one_faction_forms_per_run() {
        // 五百个 being 本可容纳五个派系；本次运行恰好新增一个。
        let state = state(500, 0, BasisPoints::new(0));
        let changes = run(&state, 12);
        let added = changes
            .iter()
            .filter(|mutation| matches!(mutation, Mutation::AddFaction { .. }))
            .count();
        assert_eq!(added, 1);
    }

    #[test]
    fn the_faction_count_saturates_at_the_cap() {
        let state = state(10_000, MAX_FACTIONS, BasisPoints::HUNDRED_PERCENT);
        let changes = run(&state, 12);
        assert!(formed(&changes).is_none(), "the cap is already reached");
    }

    #[test]
    fn faction_ids_continue_after_the_existing_ones() {
        // 已有三个派系，因此第四个接管计数器四。
        let state = state(400, 3, BasisPoints::HUNDRED_PERCENT);
        let (faction_id, _, _) = formed(&run(&state, 12)).expect("a fourth faction forms");
        assert_eq!(faction_id.counter(), 4);
    }

    #[test]
    fn strength_is_recomputed_when_it_no_longer_matches_the_members() {
        // 二十九个 being 分给三个派系：余数分作 9 / 10 / 10。
        let state = state(29, 3, BasisPoints::new(1));
        let changes = run(&state, 12);
        assert!(
            formed(&changes).is_none(),
            "three factions is already the quota"
        );
        assert_eq!(
            strengths(&changes),
            vec![
                (id(EntityKind::Faction, 1), strength_for_members(9)),
                (id(EntityKind::Faction, 2), strength_for_members(10)),
                (id(EntityKind::Faction, 3), strength_for_members(10)),
            ],
            "each faction's strength is its own members, not the average"
        );
        assert_eq!(strength_for_members(9), BasisPoints::new(2_250));
        assert_eq!(strength_for_members(10), BasisPoints::new(2_500));
    }

    #[test]
    fn a_matching_strength_is_not_rewritten() {
        // 与上面同一个世界，但存储的实力已等于推导结果。
        let mut state = state(29, 3, BasisPoints::new(0));
        for (index, faction) in state.society.factions.values_mut().enumerate() {
            faction.strength = strength_for_members(if index == 0 { 9 } else { 10 });
        }
        assert!(
            run(&state, 12).is_empty(),
            "nothing changed, nothing to write"
        );
    }

    #[test]
    fn strength_saturates_at_full() {
        // 一百个成员会是 25 000 基点，因此存储值就是上限。
        let state = state(100, 1, BasisPoints::new(0));
        let changes = run(&state, 12);
        assert_eq!(
            strengths(&changes),
            vec![(id(EntityKind::Faction, 1), BasisPoints::HUNDRED_PERCENT)]
        );
        assert_eq!(strength_for_members(100), BasisPoints::HUNDRED_PERCENT);
    }

    #[test]
    fn the_registry_accepts_the_faction_system_with_its_half_day_cadence() {
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(FactionSystem::new())])
            .expect("one valid system");
        assert_eq!(registry.len(), 1);
        assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS);
        let system = FactionSystem::new();
        assert!(
            !system.meta().parallel_safe,
            "membership rewrites are not parallel safe"
        );
    }
}
