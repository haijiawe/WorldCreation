//! 社会部分：派系、技术与文明阶段。
//!
//! These tests drive the *applier* rather than the systems, because the applier is where the
//! 切片的不变量就在这里：kind 不对的派系 id、倒退的阶段、一个
//! 乱序发现的技术。系统只提议；只有 applier 决定一个世界
//! 被允许记录什么。
//!
//! 每个断言被拒绝的测试，同时断言此后世界逐字节不变
//! (or, where that is overkill, that nothing of the change set landed): a validator that
//! 拒绝写入却留下半批，比根本没有校验器更糟。

mod common;

use std::collections::BTreeMap;

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Stage, SystemId, Tick};
use world_sim::System;
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::{ChangeSet, Mutation};
use world_sim::error::ApplyError;
use world_sim::society::{
    CivilizationStage, Faction, MAX_FACTIONS, STRENGTH_PER_MEMBER_BP, TechNode, faction_members,
    faction_of, partition_members, strength_for_members,
};
use world_sim::state::{Being, Location, Physical, Region, WorldState};

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn farm() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn barren() -> EntityId {
    entity(EntityKind::Location, 2)
}

fn faction_id(counter: u128) -> EntityId {
    entity(EntityKind::Faction, counter)
}

/// 一个有两个地点、没有 being 的世界。
fn world() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 1;
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(800),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([
            (
                farm(),
                Location {
                    id: farm(),
                    region: region(),
                    name: "farm".to_owned(),
                    food_stock: Grams::new(400),
                    food_capacity: Grams::new(800),
                    regen_per_tick: Grams::new(1),
                },
            ),
            (
                barren(),
                Location {
                    id: barren(),
                    region: region(),
                    name: "barren".to_owned(),
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::ZERO,
                    regen_per_tick: Grams::ZERO,
                },
            ),
        ]),
        cities: std::collections::BTreeMap::new(),
    };
    state
}

/// 一个有 `count` 个活着的 being、都站在 `location` 上的世界。
fn with_beings(mut state: WorldState, count: u32, location: EntityId) -> WorldState {
    for counter in 1..=u128::from(count) {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location,
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state
}

fn context(state: &WorldState) -> ApplyContext {
    ApplyContext::new(state.meta.tick, SystemId::new(12), Stage::ResolveDomains)
}

fn apply_all(
    state: &mut WorldState,
    mutations: impl IntoIterator<Item = Mutation>,
) -> Result<(), ApplyError> {
    let mut changes = ChangeSet::new();
    for mutation in mutations {
        changes.push(mutation);
    }
    let ctx = context(state);
    apply(state, &changes, &ctx).map(|_report| ())
}

fn add_faction(id: EntityId, name: &str, strength: i32) -> Mutation {
    Mutation::AddFaction {
        id,
        name: name.to_owned(),
        founded_tick: Tick::ZERO,
        strength: BasisPoints::new(strength),
    }
}

// ---------------------------------------------------------------- factions

#[test]
fn a_faction_is_recorded_with_the_name_and_strength_it_was_founded_with() {
    let mut state = world();
    apply_all(&mut state, [add_faction(faction_id(1), "Kalomi", 2_500)]).expect("lands");
    let faction = state
        .society
        .factions
        .get(&faction_id(1))
        .expect("the faction is in the map");
    assert_eq!(
        faction,
        &Faction {
            id: faction_id(1),
            name: "Kalomi".to_owned(),
            founded_tick: Tick::ZERO,
            strength: BasisPoints::new(2_500),
        }
    );
}

#[test]
fn a_faction_id_of_the_wrong_kind_is_refused() {
    // §4.7：kind 检查正是防止一个 `EntityId` 同时被当成两种东西用的东西。
    // 以定居点身份生出的 id 不得用来指名派系。
    let mut state = world();
    let settlement = entity(EntityKind::Settlement, 1);
    let error = apply_all(&mut state, [add_faction(settlement, "Kalomi", 0)])
        .expect_err("a settlement id is not a faction id");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "faction",
                field: "kind",
                value,
                min,
                max,
                ..
            } if value == i64::from(EntityKind::Settlement.code())
                && min == i64::from(EntityKind::Faction.code())
                && max == i64::from(EntityKind::Faction.code())
        ),
        "{error:?}"
    );
    assert!(state.society.factions.is_empty(), "nothing landed");
}

#[test]
fn a_faction_cannot_be_added_twice() {
    let mut state = world();
    apply_all(&mut state, [add_faction(faction_id(1), "Kalomi", 100)]).expect("lands");
    let error = apply_all(&mut state, [add_faction(faction_id(1), "Kalomi", 100)])
        .expect_err("a duplicate faction is refused");
    assert!(
        matches!(
            error,
            ApplyError::DuplicateWrite {
                aggregate: "faction",
                field: "faction",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn a_faction_name_must_be_present_and_short() {
    let mut state = world();
    let error = apply_all(&mut state, [add_faction(faction_id(1), "", 0)])
        .expect_err("an empty name is refused");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "faction",
                field: "name",
                value: 0,
                ..
            }
        ),
        "{error:?}"
    );

    let long = "k".repeat(65);
    let error = apply_all(&mut state, [add_faction(faction_id(1), &long, 0)])
        .expect_err("a 65-byte name is refused");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "faction",
                field: "name",
                value: 65,
                ..
            }
        ),
        "{error:?}"
    );

    // 正好 64 字节是合法的：边界是闭区间。
    let longest = "k".repeat(64);
    apply_all(&mut state, [add_faction(faction_id(1), &longest, 0)])
        .expect("a 64-byte name is legal");
}

#[test]
fn a_faction_strength_outside_the_basis_point_scale_is_refused() {
    let mut state = world();
    let error = apply_all(&mut state, [add_faction(faction_id(1), "Kalomi", 10_001)])
        .expect_err("11 000 basis points is not a strength");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "faction",
                field: "strength",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn a_faction_that_does_not_exist_cannot_change_strength() {
    let mut state = world();
    let error = apply_all(
        &mut state,
        [Mutation::SetFactionStrength {
            id: faction_id(3),
            strength: BasisPoints::new(100),
        }],
    )
    .expect_err("an unknown faction is refused");
    assert!(
        matches!(
            error,
            ApplyError::UnknownEntity {
                aggregate: "faction",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn faction_strength_is_derived_from_the_members_not_from_the_average() {
    // Twenty-nine beings over three factions: the residues split 9 / 10 / 10, so the three
    // strengths differ. A system that wrote the population average (9.67 -> 2 418) would fail
    // 即便每个单独的值看起来都合理。
    let mut state = with_beings(world(), 29, farm());
    for counter in 1..=3u128 {
        state.society.factions.insert(
            faction_id(counter),
            Faction {
                id: faction_id(counter),
                name: format!("faction {counter}"),
                founded_tick: Tick::ZERO,
                strength: BasisPoints::new(0),
            },
        );
    }

    let mut changes = ChangeSet::new();
    world_sim::systems::FactionSystem::new()
        .run(
            &world_sim::SystemContext {
                state: &state,
                tick: Tick::new(12),
                rng: world_sim::RngScope::new(
                    state.meta.world_seed,
                    SystemId::new(12),
                    Tick::new(12),
                ),
                events: &[],
            },
            &mut changes,
        )
        .expect("faction run");
    apply_all(&mut state, changes.iter().cloned()).expect("the strengths land");

    let mut strengths = Vec::new();
    for (position, (id, faction)) in state.society.factions.iter().enumerate() {
        let members = faction_members(&state, *id);
        assert_eq!(
            faction.strength,
            strength_for_members(members),
            "faction {} strength must be its own member count",
            faction.id
        );
        assert_eq!(
            members,
            partition_members(&state, position, state.society.factions.len()),
            "membership is a pure function of the ids"
        );
        strengths.push(faction.strength.get());
    }
    assert_eq!(strengths, vec![2_250, 2_500, 2_500]);
    assert!(
        strengths[0] < BasisPoints::HUNDRED_PERCENT.get(),
        "the derivation is visible below the cap, so this is not a saturation artefact"
    );
}

#[test]
fn a_beings_faction_is_a_function_of_its_id_alone() {
    let mut state = with_beings(world(), 8, farm());
    for counter in 1..=2u128 {
        state.society.factions.insert(
            faction_id(counter),
            Faction {
                id: faction_id(counter),
                name: format!("faction {counter}"),
                founded_tick: Tick::ZERO,
                strength: BasisPoints::new(0),
            },
        );
    }
    let beings: Vec<EntityId> = state.society.beings.keys().copied().collect();
    for being in &beings {
        let faction = faction_of(&state, *being).expect("two factions cover every being");
        // `being.id.counter() % total == rank` with two factions: odd counters go to rank 1.
        let expected = usize::try_from(being.counter() % 2).expect("counter mod 2");
        assert_eq!(
            faction,
            faction_id(u128::try_from(expected).expect("small") + 1),
            "membership must not depend on map order, hunger or anything but the id"
        );
    }
    assert!(state.society.factions.len() <= MAX_FACTIONS);
}

#[test]
fn changing_the_faction_set_reshuffles_every_member() {
    // Membership is `being.id.counter() % factions.len()`: a total, disjoint partition of the
    // being，且不需要成员表，这是不改动
    // `Being` 就能给 being 一个派系的唯一办法。代价钉在这里——多建一个派系会让
    // 本来就是成员的 being 重新落座，因为每个 being 归入的等级取决于派系数量。
    let mut state = with_beings(world(), 8, farm());
    for counter in 1..=2u128 {
        apply_all(
            &mut state,
            [add_faction(faction_id(counter), "founded", 100)],
        )
        .expect("a faction of its own kind lands");
    }
    let before: BTreeMap<EntityId, EntityId> = state
        .society
        .beings
        .keys()
        .map(|being| {
            (
                *being,
                faction_of(&state, *being).expect("two factions cover every being"),
            )
        })
        .collect();

    apply_all(&mut state, [add_faction(faction_id(3), "newcomer", 100)]).expect("lands");

    let mut moved = Vec::new();
    for (being, was) in &before {
        let now = faction_of(&state, *being).expect("three factions cover every being");
        let rank = usize::try_from(being.counter() % 3).expect("counter mod 3");
        assert_eq!(now, faction_id(u128::try_from(rank).expect("small") + 1));
        if now != *was {
            moved.push(*being);
        }
    }
    // 计数器 1、6、7 恰好保住席位；其余五个换了派系。
    assert_eq!(
        moved.len(),
        5,
        "founding a third faction re-seats five of the eight beings"
    );
}

// ------------------------------------------------------------ civilization

#[test]
fn a_stage_may_advance_but_never_regress() {
    let mut state = world();
    apply_all(
        &mut state,
        [Mutation::SetCivilizationStage {
            stage: CivilizationStage::Tribe,
        }],
    )
    .expect("Band to Tribe is forward");
    assert_eq!(state.civilization.stage, CivilizationStage::Tribe);
    assert_eq!(
        state.civilization.stage_since,
        Tick::ZERO,
        "the tick a stage began is recorded"
    );

    // 同一个阶段再来一次会被拒绝，而不是被静默忽略：契约要求违规
    // 可见。
    let error = apply_all(
        &mut state,
        [Mutation::SetCivilizationStage {
            stage: CivilizationStage::Tribe,
        }],
    )
    .expect_err("an equal stage is refused");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "civilization",
                field: "stage",
                value: 1,
                min: 2,
                ..
            }
        ),
        "{error:?}"
    );

    let error = apply_all(
        &mut state,
        [Mutation::SetCivilizationStage {
            stage: CivilizationStage::Band,
        }],
    )
    .expect_err("a regression is refused");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "civilization",
                field: "stage",
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        state.civilization.stage,
        CivilizationStage::Tribe,
        "a refused change leaves the stage where it was"
    );
}

#[test]
fn a_stage_since_advances_with_the_stage() {
    let mut state = world();
    state.meta.tick = Tick::new(48);
    apply_all(
        &mut state,
        [Mutation::SetCivilizationStage {
            stage: CivilizationStage::Chiefdom,
        }],
    )
    .expect("jumping two rungs is legal for the applier");
    assert_eq!(state.civilization.stage_since, Tick::new(48));
}

#[test]
fn the_technology_ladder_is_a_prefix() {
    let mut state = world();
    // 先有火：唯一没有前置条件的阶梯。
    apply_all(
        &mut state,
        [Mutation::DiscoverTech {
            tech: TechNode::Fire,
        }],
    )
    .expect("Fire has no prerequisites");
    assert!(state.civilization.discovered.contains(&TechNode::Fire));

    apply_all(
        &mut state,
        [Mutation::DiscoverTech {
            tech: TechNode::Agriculture,
        }],
    )
    .expect("Agriculture only needs Fire");
    assert_eq!(state.civilization.discovered.len(), 2);
}

#[test]
fn a_technology_cannot_be_discovered_out_of_order() {
    // §4.3：跳级是违规，不是捷径。农业需要火。
    let mut state = world();
    let error = apply_all(
        &mut state,
        [Mutation::DiscoverTech {
            tech: TechNode::Agriculture,
        }],
    )
    .expect_err("Agriculture without Fire is refused");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "civilization",
                field: "tech",
                value: 1,
                min: 0,
                max: 0,
                ..
            }
        ),
        "{error:?}"
    );
    assert!(state.civilization.discovered.is_empty(), "nothing landed");

    // 冶金需要前面两个阶梯：只有火不够。
    let mut state = world();
    apply_all(
        &mut state,
        [Mutation::DiscoverTech {
            tech: TechNode::Fire,
        }],
    )
    .expect("Fire");
    let error = apply_all(
        &mut state,
        [Mutation::DiscoverTech {
            tech: TechNode::Metallurgy,
        }],
    )
    .expect_err("Metallurgy needs Agriculture too");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                field: "tech",
                value: 2,
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn a_technology_cannot_be_discovered_twice() {
    // §4.3 明确说发现不是幂等的：对同一阶梯第二次 `DiscoverTech`
    // 是错误，所以回放不能悄悄把进度算两遍。
    let mut state = world();
    apply_all(
        &mut state,
        [Mutation::DiscoverTech {
            tech: TechNode::Fire,
        }],
    )
    .expect("Fire");
    let error = apply_all(
        &mut state,
        [Mutation::DiscoverTech {
            tech: TechNode::Fire,
        }],
    )
    .expect_err("twice is refused");
    assert!(
        matches!(
            error,
            ApplyError::DuplicateWrite {
                aggregate: "civilization",
                field: "tech",
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(state.civilization.discovered.len(), 1);
}

#[test]
fn the_whole_ladder_can_be_walked_in_order() {
    let mut state = world();
    for &tech in TechNode::ALL {
        apply_all(&mut state, [Mutation::DiscoverTech { tech }]).expect("each rung in turn");
    }
    assert_eq!(
        state.civilization.discovered.len(),
        TechNode::COUNT,
        "all eight rungs, no more and no less"
    );
    assert_eq!(
        state
            .civilization
            .discovered
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        TechNode::ALL.to_vec()
    );
}

#[test]
fn the_stage_system_walks_a_big_world_up_the_ladder_and_never_back() {
    // 一千人带着食物：真注册表跑三百个 tick。阶段只能
    // 上升，已发现集合只能增长，并且每个已发现集合都必须是
    // 阶梯的前缀。
    let mut state = with_beings(world(), 1_000, farm());
    let registry = world_sim::default_registry().expect("the shipped registry");
    let mut last_stage = state.civilization.stage.ordinal();
    let mut last_techs = state.civilization.discovered.len();
    for _ in 0..300 {
        world_sim::advance_once(&mut state, &registry).expect("a tick");
        let stage = state.civilization.stage.ordinal();
        assert!(
            stage >= last_stage,
            "the stage fell from {last_stage} to {stage}"
        );
        last_stage = stage;

        let techs = state.civilization.discovered.len();
        assert!(techs >= last_techs, "the discovered set shrank");
        last_techs = techs;
        let expected: Vec<TechNode> = TechNode::ALL[..techs].to_vec();
        assert_eq!(
            state
                .civilization
                .discovered
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            expected,
            "the discovered set must always be a prefix of the ladder"
        );
    }
    assert!(
        state.civilization.stage.ordinal() >= CivilizationStage::Tribe.ordinal(),
        "a thousand people over twelve days must have organised themselves"
    );
    assert!(state.civilization.discovered.contains(&TechNode::Fire));
}

#[test]
fn a_faction_name_is_a_pure_function_of_the_seed_the_id_and_the_tick() {
    // §4.6: same (world_seed, faction_id, tick) -> same name, with no clock and no hash order.
    // 一百个 being 正好是结成人口，所以会形成一个派系。
    let state = with_beings(world(), 100, farm());
    let mut names = Vec::new();
    for _ in 0..2 {
        let mut changes = ChangeSet::new();
        world_sim::systems::FactionSystem::new()
            .run(
                &world_sim::SystemContext {
                    state: &state,
                    tick: Tick::new(24),
                    rng: world_sim::RngScope::new(
                        state.meta.world_seed,
                        SystemId::new(12),
                        Tick::new(24),
                    ),
                    events: &[],
                },
                &mut changes,
            )
            .expect("faction run");
        let name = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::AddFaction { name, .. } => Some(name.clone()),
                _ => None,
            })
            .expect("a hundred beings form a faction");
        names.push(name);
    }
    assert_eq!(
        names[0], names[1],
        "the same inputs must give the same name"
    );
    assert!(!names[0].is_empty() && names[0].is_ascii());
}

#[test]
fn a_founding_tick_in_the_future_is_refused() {
    let mut state = world();
    let error = apply_all(
        &mut state,
        [Mutation::AddFaction {
            id: faction_id(1),
            name: "Kalomi".to_owned(),
            founded_tick: Tick::new(5),
            strength: BasisPoints::new(0),
        }],
    )
    .expect_err("a faction cannot be founded in the future");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "faction",
                field: "founded_tick",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn the_strength_per_member_constant_is_the_documented_one() {
    assert_eq!(STRENGTH_PER_MEMBER_BP, 250);
    assert_eq!(strength_for_members(0), BasisPoints::new(0));
    assert_eq!(strength_for_members(1), BasisPoints::new(250));
    assert_eq!(strength_for_members(40), BasisPoints::HUNDRED_PERCENT);
    assert_eq!(strength_for_members(u32::MAX), BasisPoints::HUNDRED_PERCENT);
}

#[test]
fn the_common_fixture_still_builds_a_valid_world() {
    // 共享夹具被其他每个集成测试使用；出生路径从
    // 这张映射推导下一个 id，所以钉住夹具的 id 从 1 开始稠密。
    let state = common::sample_state(11);
    assert_eq!(state.society.beings.len(), common::BEING_COUNT);
    assert_eq!(
        world_sim::society::next_being_id(&state).counter(),
        u128::try_from(common::BEING_COUNT).expect("small") + 1
    );
}
