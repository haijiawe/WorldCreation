//! applier 在改动任何东西之前先校验整个变更集。

mod common;

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Stage, SystemId, Tick};
use world_sim::WorldState;
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::{ChangeSet, Mutation};
use world_sim::error::ApplyError;
use world_sim::projection::state_hash;

fn context(state: &WorldState) -> ApplyContext {
    ApplyContext::new(state.meta.tick, SystemId::new(2), Stage::ResolveDomains)
}

#[test]
fn applier_validates_before_mutating() {
    let state = common::sample_state(11);
    let before = state_hash(&state);

    // 11 000 个基点超过 100 %：`BasisPoints::new` 会接受它，因此 applier 是
    // 有缺陷的系统与不可能存在的世界之间唯一的一道关。
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingHunger {
        id: common::beings()[0],
        value: BasisPoints::new(11_000),
    });

    let mut target = state.clone();
    let error = apply(&mut target, &changes, &context(&state)).expect_err("rejected");
    assert!(matches!(
        error,
        ApplyError::ValueOutOfRange {
            aggregate: "being",
            field: "hunger",
            value: 11_000,
            ..
        }
    ));
    assert_eq!(
        state_hash(&target),
        before,
        "a rejected change set must leave the world byte-identical"
    );

    // The same must hold when a *later* mutation in the set is invalid: validation is not
    // 允许先落地较早的那些。
    let mut mixed = ChangeSet::new();
    mixed.push(Mutation::SetBeingEnergy {
        id: common::beings()[1],
        value: BasisPoints::new(1_234),
    });
    mixed.push(Mutation::SetFoodStock {
        id: common::locations()[0],
        value: Grams::new(-5),
    });
    let error = apply(&mut target, &mixed, &context(&state)).expect_err("rejected");
    assert!(matches!(
        error,
        ApplyError::ValueOutOfRange {
            aggregate: "location",
            field: "food_stock",
            ..
        }
    ));
    assert_eq!(
        state_hash(&target),
        before,
        "a partially invalid change set must not be applied at all"
    );

    // 而且未知实体会在任何东西落地之前就被拒绝。
    let mut missing = ChangeSet::new();
    missing.push(Mutation::SetBeingHunger {
        id: EntityId::from_parts(EntityKind::Being, 999).expect("valid id"),
        value: BasisPoints::ZERO,
    });
    let error = apply(&mut target, &missing, &context(&state)).expect_err("rejected");
    assert!(matches!(
        error,
        ApplyError::UnknownEntity {
            aggregate: "being",
            ..
        }
    ));
    assert_eq!(state_hash(&target), before);

    // 健全性检查：顺利路径确实发生改动，否则上面的断言就是空谈。
    let mut ok = ChangeSet::new();
    ok.push(Mutation::SetBeingHunger {
        id: common::beings()[0],
        value: BasisPoints::new(4_321),
    });
    let report = apply(&mut target, &ok, &context(&state)).expect("valid change set");
    assert_eq!(report.applied, 1);
    assert_eq!(report.events_appended, 0);
    assert_eq!(common::hunger(&target, common::beings()[0]), 4_321);
    assert_ne!(state_hash(&target), before);
}

#[test]
fn applier_rejects_a_tick_that_does_not_match() {
    let state = common::sample_state(12);
    let before = state_hash(&state);
    let mut target = state.clone();
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingHunger {
        id: common::beings()[0],
        value: BasisPoints::new(1),
    });
    let stale = ApplyContext::new(Tick::new(9), SystemId::new(2), Stage::ResolveDomains);
    let error = apply(&mut target, &changes, &stale).expect_err("rejected");
    assert!(
        matches!(
            error,
            ApplyError::TickMismatch {
                expected: Tick::ZERO,
                found
            } if found == Tick::new(9)
        ),
        "expected a tick mismatch, got {error:?}"
    );
    assert_eq!(state_hash(&target), before);

    // 一个系统只能记录它自己的运行。
    let mut foreign = ChangeSet::new();
    foreign.push(Mutation::SetLastRun {
        system: SystemId::new(99),
        tick: state.meta.tick,
    });
    let error = apply(&mut target, &foreign, &context(&state)).expect_err("rejected");
    assert!(matches!(
        error,
        ApplyError::UnexpectedSystem {
            expected,
            found
        } if expected == SystemId::new(2) && found == SystemId::new(99)
    ));
    assert_eq!(state_hash(&target), before);
}

#[test]
fn applier_refuses_a_repeated_identical_write_and_leaves_state_identical() {
    // 两个系统在同一个变更集里触碰同一字段是调度缺陷，而不是
    // victory of the last writer — even when both write the *same* value. The applier is
    // 在“第二次写入为空操作”意义上并不幂等：它拒绝整个变更集，因此
    // 世界保持字节完全相同，而不是被写两次。
    let state = common::sample_state(13);
    let before = state_hash(&state);
    let before_hunger = common::hunger(&state, common::beings()[0]);
    let mut target = state.clone();
    let mut changes = ChangeSet::new();
    for _ in 0..2 {
        changes.push(Mutation::SetBeingHunger {
            id: common::beings()[0],
            value: BasisPoints::new(100),
        });
    }
    let error = apply(&mut target, &changes, &context(&state)).expect_err("rejected");
    assert!(
        matches!(
            error,
            ApplyError::DuplicateWrite {
                aggregate: "being",
                field: "hunger",
                ..
            }
        ),
        "expected a duplicate write, got {error:?}"
    );

    // 正是这次拒绝让重试变得安全：状态完全没有移动。
    assert_eq!(
        common::hunger(&target, common::beings()[0]),
        before_hunger,
        "the first of two identical writes must not have landed"
    );
    assert_eq!(
        state_hash(&target),
        before,
        "a refused duplicate write must leave the world byte-identical"
    );
}

#[test]
fn applier_rejects_two_conflicting_writes_to_the_same_field() {
    // The same subject written with two *different* values in one change set: also a
    // 调度缺陷，而 applier 绝不能让最后写入者获胜。
    let state = common::sample_state(14);
    let before = state_hash(&state);
    let mut target = state.clone();
    let mut changes = ChangeSet::new();
    for value in [100, 200] {
        changes.push(Mutation::SetBeingHunger {
            id: common::beings()[0],
            value: BasisPoints::new(value),
        });
    }
    let error = apply(&mut target, &changes, &context(&state)).expect_err("rejected");
    assert!(
        matches!(
            error,
            ApplyError::DuplicateWrite {
                aggregate: "being",
                field: "hunger",
                ..
            }
        ),
        "expected a duplicate write, got {error:?}"
    );
    assert_eq!(
        common::hunger(&target, common::beings()[0]),
        common::hunger(&state, common::beings()[0]),
        "neither of the two conflicting writes may land"
    );
    assert_eq!(state_hash(&target), before);
}

#[test]
fn a_granary_refuses_more_than_its_capacity() {
    // JOB-0104：仓容第一次真的拦人。粮仓两千克，存两千零一克就拒绝。
    let mut state = common::sample_state(11);
    let granary = common::entity(EntityKind::Structure, 1);
    state.material.structures.insert(
        granary,
        world_sim::material::Structure {
            id: granary,
            location: common::locations()[0],
            parcel: common::entity(EntityKind::Parcel, 1),
            work: 2,
            owner: None,
            condition_bp: BasisPoints::HUNDRED_PERCENT,
            progress_bp: BasisPoints::HUNDRED_PERCENT,
            built_at: Some(Tick::ZERO),
            stores: std::collections::BTreeMap::new(),
        },
    );
    let before = state_hash(&state);

    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetStructureStores {
        id: granary,
        stores: std::collections::BTreeMap::from([(
            world_sim::state::GoodId::GRAIN,
            Grams::new(2_001),
        )]),
    });
    let mut target = state.clone();
    let error = apply(&mut target, &changes, &context(&state)).expect_err("拒绝超容");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "structure",
                field: "stores",
                ..
            }
        ),
        "期望仓容越界，实际是 {error:?}"
    );
    assert_eq!(state_hash(&target), before, "被拒的变更集不能改动世界");

    // 正好装满可以进。
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetStructureStores {
        id: granary,
        stores: std::collections::BTreeMap::from([(
            world_sim::state::GoodId::GRAIN,
            Grams::new(2_000),
        )]),
    });
    apply(&mut target, &changes, &context(&state)).expect("正好装满该被接受");
}

#[test]
fn a_workshop_has_no_room_for_anything() {
    // 车间容量是零：它是个干活的地方，不是仓。
    let mut state = common::sample_state(11);
    let workshop = common::entity(EntityKind::Structure, 2);
    state.material.structures.insert(
        workshop,
        world_sim::material::Structure {
            id: workshop,
            location: common::locations()[0],
            parcel: common::entity(EntityKind::Parcel, 2),
            work: 3,
            owner: None,
            condition_bp: BasisPoints::HUNDRED_PERCENT,
            progress_bp: BasisPoints::HUNDRED_PERCENT,
            built_at: Some(Tick::ZERO),
            stores: std::collections::BTreeMap::new(),
        },
    );
    let mut target = state.clone();
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetStructureStores {
        id: workshop,
        stores: std::collections::BTreeMap::from([(
            world_sim::state::GoodId::GRAIN,
            Grams::new(1),
        )]),
    });
    let error = apply(&mut target, &changes, &context(&state)).expect_err("车间不能存货");
    assert!(matches!(
        error,
        ApplyError::ValueOutOfRange {
            field: "stores",
            ..
        }
    ));
}

#[test]
fn a_cart_refuses_more_than_it_can_carry() {
    let mut state = common::sample_state(11);
    let cart = common::entity(EntityKind::Vehicle, 1);
    state.material.vehicles.insert(
        cart,
        world_sim::material::Vehicle {
            id: cart,
            structure: common::entity(EntityKind::Structure, 3),
            location: common::locations()[0],
            work: 6,
            cargo: std::collections::BTreeMap::new(),
            condition_bp: BasisPoints::HUNDRED_PERCENT,
            // 这辆车停在原地：还没有行程。
            in_transit: None,
        },
    );
    let before = state_hash(&state);
    let mut target = state.clone();
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetVehicleCargo {
        id: cart,
        location: common::locations()[0],
        cargo: std::collections::BTreeMap::from([(
            world_sim::state::GoodId::GRAIN,
            Grams::new(201),
        )]),
        condition_bp: BasisPoints::HUNDRED_PERCENT,
    });
    let error = apply(&mut target, &changes, &context(&state)).expect_err("板车装不下");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "vehicle",
                field: "cargo",
                ..
            }
        ),
        "期望载重越界，实际是 {error:?}"
    );
    assert_eq!(state_hash(&target), before);
}
#[test]
fn a_departure_cannot_arrive_before_it_leaves() {
    let mut state = common::sample_state(11);
    let cart = common::entity(EntityKind::Vehicle, 1);
    let origin = common::locations()[0];
    state.material.vehicles.insert(
        cart,
        world_sim::material::Vehicle {
            id: cart,
            structure: common::entity(EntityKind::Structure, 3),
            location: origin,
            work: 6,
            cargo: std::collections::BTreeMap::new(),
            condition_bp: BasisPoints::HUNDRED_PERCENT,
            in_transit: None,
        },
    );
    let before = state_hash(&state);
    let mut target = state.clone();
    let mut changes = ChangeSet::new();
    // 到站 tick 就是现在：这一趟等于「还没出发就到了」，必须拒。
    changes.push(Mutation::DepartVehicle {
        id: cart,
        origin,
        destination: common::locations()[1],
        arrive_tick: state.meta.tick,
        cargo: std::collections::BTreeMap::from([(
            world_sim::state::GoodId::GRAIN,
            Grams::new(10),
        )]),
    });
    let error = apply(&mut target, &changes, &context(&state)).expect_err("不能原地到站");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "vehicle",
                field: "arrive_tick",
                ..
            }
        ),
        "期望到站 tick 越界，实际是 {error:?}"
    );
    assert_eq!(state_hash(&target), before);
}

#[test]
fn a_departure_refuses_more_than_the_cart_can_carry() {
    let mut state = common::sample_state(11);
    let cart = common::entity(EntityKind::Vehicle, 1);
    let origin = common::locations()[0];
    state.material.vehicles.insert(
        cart,
        world_sim::material::Vehicle {
            id: cart,
            structure: common::entity(EntityKind::Structure, 3),
            location: origin,
            work: 6,
            cargo: std::collections::BTreeMap::new(),
            condition_bp: BasisPoints::HUNDRED_PERCENT,
            in_transit: None,
        },
    );
    let before = state_hash(&state);
    let mut target = state.clone();
    let mut changes = ChangeSet::new();
    // 板车载重两百克：出发单上写两百零一克，装不下。
    changes.push(Mutation::DepartVehicle {
        id: cart,
        origin,
        destination: common::locations()[1],
        arrive_tick: state.meta.tick.checked_add(24).expect("时钟够用"),
        cargo: std::collections::BTreeMap::from([(
            world_sim::state::GoodId::GRAIN,
            Grams::new(201),
        )]),
    });
    let error = apply(&mut target, &changes, &context(&state)).expect_err("板车装不下");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "vehicle",
                field: "cargo",
                ..
            }
        ),
        "期望载重越界，实际是 {error:?}"
    );
    assert_eq!(state_hash(&target), before);
}

/// 出发单落库后：车还在出发地，只是车斗里有货、行程记上了。
#[test]
fn a_departure_keeps_the_cart_where_it_left() {
    let mut state = common::sample_state(11);
    let cart = common::entity(EntityKind::Vehicle, 1);
    let origin = common::locations()[0];
    state.material.vehicles.insert(
        cart,
        world_sim::material::Vehicle {
            id: cart,
            structure: common::entity(EntityKind::Structure, 3),
            location: origin,
            work: 6,
            cargo: std::collections::BTreeMap::new(),
            condition_bp: BasisPoints::HUNDRED_PERCENT,
            in_transit: None,
        },
    );
    let mut target = state.clone();
    let mut changes = ChangeSet::new();
    let arrive_tick = state.meta.tick.checked_add(24).expect("时钟够用");
    changes.push(Mutation::DepartVehicle {
        id: cart,
        origin,
        destination: common::locations()[1],
        arrive_tick,
        cargo: std::collections::BTreeMap::from([(
            world_sim::state::GoodId::GRAIN,
            Grams::new(10),
        )]),
    });
    apply(&mut target, &changes, &context(&state)).expect("合法的出发单");
    let vehicle = target.material.vehicles.get(&cart).expect("刚放进去的车");
    assert_eq!(vehicle.location, origin, "出发时位置不动");
    assert_eq!(
        vehicle
            .cargo
            .get(&world_sim::state::GoodId::GRAIN)
            .map(|g| g.get()),
        Some(10),
        "车斗里装着货"
    );
    let transit = vehicle.in_transit.expect("该在路上");
    assert_eq!(transit.origin, origin);
    assert_eq!(transit.destination, common::locations()[1]);
    assert_eq!(transit.arrive_tick, arrive_tick);
}

#[test]
fn immunity_is_written_cleared_and_rejected_for_unknown_beings() {
    let state = common::sample_state(11);
    let mut target = state.clone();
    let being = common::beings()[0];

    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetImmunity {
        id: being,
        until_day: Some(180),
    });
    apply(&mut target, &changes, &context(&state)).expect("写到未来");
    assert_eq!(target.health.immunity_until.get(&being), Some(&180));

    let mut clear = ChangeSet::new();
    clear.push(Mutation::SetImmunity {
        id: being,
        until_day: None,
    });
    apply(&mut target, &clear, &context(&state)).expect("清除");
    assert!(!target.health.immunity_until.contains_key(&being));

    let mut missing = ChangeSet::new();
    missing.push(Mutation::SetImmunity {
        id: EntityId::from_parts(EntityKind::Being, 999).expect("valid id"),
        until_day: Some(180),
    });
    let error = apply(&mut target, &missing, &context(&state)).expect_err("未知人");
    assert!(matches!(error, ApplyError::UnknownEntity { .. }));

    let mut past = ChangeSet::new();
    past.push(Mutation::SetImmunity {
        id: being,
        until_day: Some(0),
    });
    let error = apply(&mut target, &past, &context(&state)).expect_err("今天到期等于没写");
    assert!(matches!(
        error,
        ApplyError::ValueOutOfRange {
            field: "immunity_until",
            ..
        }
    ));
}

#[test]
fn soil_depth_is_bounded_and_resets_to_the_initial_blank() {
    let state = common::sample_state(13);
    let before = state_hash(&state);
    let mut target = state.clone();
    let region = common::region_north();

    let mut thin = ChangeSet::new();
    thin.push(Mutation::SetSoilDepth {
        region,
        topsoil_mm_x100: 12_900,
    });
    let report = apply(&mut target, &thin, &context(&state)).expect("薄土落地");
    assert_eq!(report.applied, 1);
    assert_eq!(target.soil.depth_of(region), 12_900);
    assert_ne!(state_hash(&target), before);

    for bad in [-1, world_hydro::soil::MAX_TOPSOIL_MM_X100 + 1] {
        let mut changes = ChangeSet::new();
        changes.push(Mutation::SetSoilDepth {
            region,
            topsoil_mm_x100: bad,
        });
        let error = apply(&mut target, &changes, &context(&state)).expect_err("越界");
        assert!(matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "region",
                field: "topsoil_mm_x100",
                value,
                ..
            } if value == i64::from(bad)
        ));
    }

    let mut missing = ChangeSet::new();
    missing.push(Mutation::SetSoilDepth {
        region: EntityId::from_parts(EntityKind::Region, 999).expect("valid id"),
        topsoil_mm_x100: 20_000,
    });
    let error = apply(&mut target, &missing, &context(&state)).expect_err("未知区域");
    assert!(matches!(
        error,
        ApplyError::UnknownEntity {
            aggregate: "region",
            ..
        }
    ));

    let mut reset = ChangeSet::new();
    reset.push(Mutation::SetSoilDepth {
        region,
        topsoil_mm_x100: world_hydro::soil::INITIAL_TOPSOIL_MM_X100,
    });
    apply(&mut target, &reset, &context(&state)).expect("回到初始厚度");
    assert!(!target.soil.is_registered(region), "初始厚度不占键");
    assert_eq!(state_hash(&target), before, "回到初始等于没改过");
}
