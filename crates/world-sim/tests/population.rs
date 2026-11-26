//! Population: births, their grain, and the conservation identity that ties them together.
//!
//! The slice adds exactly one way for the population to change without starvation, so the
//! invariant worth checking every tick is an accounting one:
//!
//! ```text
//! initial_alive + births - deaths == population_total(state)
//! ```
//!
//! Deaths are counted from the record (`Being::alive == false`), not from the difference, so the
//! identity is falsifiable: a birth that never landed, a death that was not recorded, or an id
//! issued twice all break it. Births are counted from the record set, which only ever grows
//! ([`world_sim::state::Society::beings`] keeps the dead), so "records now minus records at the
//! start" is exactly the number of ids issued in between.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Stage, SystemId, Tick};
use world_sim::System;
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::{ChangeSet, Mutation};
use world_sim::error::ApplyError;
use world_sim::projection::state_hash;
use world_sim::society::{
    FACTION_FORMATION_POPULATION, MAX_FACTIONS, being_id_after, next_being_id, population_at,
    population_total,
};
use world_sim::state::{Being, GoodId, Location, Physical, Region, WorldState};
use world_sim::systems::PopulationSystem;
use world_sim::systems::population_system::{
    GRAIN_CAPACITY_PER_RESIDENT, GRAIN_PER_NEW_BEING, MAX_BIRTHS_PER_LOCATION_PER_RUN,
};

/// The fourteen systems the population slice was written against, without JOB-0009's additions.
///
/// The two tests below (`the_conservation_identity_holds_on_every_tick`,
/// `the_beings_map_only_ever_grows`) prove the **death path** of JOB-0008: a crowd on barren
/// ground starves because nobody decides to leave. JOB-0009's `CognitionSystem` legitimately
/// changes that world - a hungry being with no local food now decides `Move`, `MovementSystem`
/// walks it to the granary, and it eats instead of dying (measured on the same fixture:
/// `records=404 alive=404 dead=0 at_farm=404 at_badlands=0`). The starvation invariant still
/// holds, but it is no longer observable through the shipped registry, so these two tests pin
/// the population slice **in isolation** and the shipped-registry behaviour (the migration) is
/// pinned by `tests/cognition.rs::a_hungry_crowd_migrates_instead_of_starving`.
///
/// This is deliberately the full JOB-0008 set rather than a hand-picked subset: the point is
/// that the *slice* still starves, including the needs system that does the killing and the
/// economy that feeds the farm.
fn population_slice_registry() -> world_sim::SystemRegistry {
    use world_sim::systems::{
        AgricultureSystem, CalendarSystem, CivilizationStageSystem, ConsumptionSystem,
        ContactSystem, FactionSystem, MarketSystem, MovementSystem, NarrativeSystem, NeedsSystem,
        ProductionSystem, ResourceSystem, TechnologySystem,
    };
    world_sim::SystemRegistry::new(vec![
        Box::new(CalendarSystem::new()),
        Box::new(NeedsSystem::new()),
        Box::new(MovementSystem::new()),
        Box::new(ResourceSystem::new()),
        Box::new(ContactSystem::new()),
        Box::new(NarrativeSystem::new()),
        Box::new(AgricultureSystem::new()),
        Box::new(ProductionSystem::new()),
        Box::new(ConsumptionSystem::new()),
        Box::new(MarketSystem::new()),
        Box::new(PopulationSystem::new()),
        Box::new(FactionSystem::new()),
        Box::new(TechnologySystem::new()),
        Box::new(CivilizationStageSystem::new()),
    ])
    .expect("the JOB-0008 system set is a valid registry")
}

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn farm() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn badlands() -> EntityId {
    entity(EntityKind::Location, 2)
}

/// A two-location world: a farm that can feed people, and a barren site that cannot.
fn world(food_capacity: i64, grain: i64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 1;
    state.physical = Physical {
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(2_600),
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
                    food_stock: Grams::new(grain),
                    food_capacity: Grams::new(food_capacity),
                    regen_per_tick: Grams::new(1),
                },
            ),
            (
                badlands(),
                Location {
                    id: badlands(),
                    region: region(),
                    name: "badlands".to_owned(),
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::ZERO,
                    regen_per_tick: Grams::ZERO,
                },
            ),
        ]),
    };
    // The population system is paid out of the economy's grain ledger at the location, not out
    // of the physical layer: the granary is `Economy::markets[farm].goods[GRAIN].stock`.
    let mut market = world_sim::state::Market::new(farm());
    market.goods.insert(
        GoodId::GRAIN,
        world_sim::state::GoodLedger {
            stock: Grams::new(grain),
            ..Default::default()
        },
    );
    state.economy.markets.insert(farm(), market);
    state
}

/// Adds `count` living beings to `location`, starting at being counter 1.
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
    ApplyContext::new(state.meta.tick, SystemId::new(11), Stage::ResolveDomains)
}

fn run_population(state: &WorldState) -> ChangeSet {
    let mut changes = ChangeSet::new();
    PopulationSystem::new()
        .run(
            &world_sim::SystemContext {
                state,
                tick: state.meta.tick,
                rng: world_sim::RngScope::new(
                    state.meta.world_seed,
                    SystemId::new(11),
                    state.meta.tick,
                ),
                events: &[],
            },
            &mut changes,
        )
        .expect("population run");
    changes
}

/// The grain ledger of `location`, as the economy holds it.
fn grain(state: &WorldState, location: EntityId) -> (i64, i64, i64) {
    let ledger = state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&GoodId::GRAIN))
        .copied()
        .unwrap_or_default();
    (
        ledger.stock.get(),
        ledger.produced_last.get(),
        ledger.consumed_last.get(),
    )
}

fn births_in(changes: &ChangeSet) -> Vec<(EntityId, EntityId)> {
    changes
        .iter()
        .filter_map(|mutation| match mutation {
            Mutation::AddBeing { id, location, .. } => Some((*id, *location)),
            _ => None,
        })
        .collect()
}

fn stock_writes(changes: &ChangeSet) -> Vec<(EntityId, i64)> {
    changes
        .iter()
        .filter_map(|mutation| match mutation {
            Mutation::SetGoodStock {
                location,
                good,
                stock,
                ..
            } if *good == GoodId::GRAIN => Some((*location, stock.get())),
            _ => None,
        })
        .collect()
}

// -------------------------------------------------------------- id allocation

/// The id the next birth must carry. Re-implemented here through the public helper so the test
/// does not depend on the applier's internals; the assertion below pins it to the contract.
fn next_id(state: &WorldState, offset: u64) -> EntityId {
    being_id_after(state, offset)
}

#[test]
fn a_birth_must_use_the_next_issued_id() {
    // §4.7.1 (revision 2): the id is derived from the beings that exist, never chosen by the
    // system and never stored. Here three beings hold ids 1..=3, so the only legal next one is 4.
    let mut state = with_beings(world(2_600, 1_000), 3, farm());
    assert_eq!(state.society.beings.len(), 3);

    let next = next_being_id(&state);
    assert_eq!(next.counter(), 4);
    assert_eq!(next, next_id(&state, 0));

    // Skipping ahead is refused, even though the id is free.
    let error = {
        let mut changes = ChangeSet::new();
        changes.push(Mutation::AddBeing {
            id: next_id(&state, 1),
            name: "skipped".to_owned(),
            location: farm(),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::HUNDRED_PERCENT,
        });
        let ctx = context(&state);
        apply(&mut state, &changes, &ctx).expect_err("an id from the future is refused")
    };
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "being",
                field: "id",
                value: 5,
                min: 4,
                max: 4,
                ..
            }
        ),
        "{error:?}"
    );

    // Reusing an id that is already taken is refused too: the expected value is what decides.
    let error = {
        let mut changes = ChangeSet::new();
        changes.push(Mutation::AddBeing {
            id: entity(EntityKind::Being, 1),
            name: "reused".to_owned(),
            location: farm(),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::HUNDRED_PERCENT,
        });
        let ctx = context(&state);
        apply(&mut state, &changes, &ctx).expect_err("a taken id is refused")
    };
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                field: "id",
                value: 1,
                min: 4,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        state.society.beings.len(),
        3,
        "a refused birth must not add a record"
    );

    // The issued id lands, and the counter moves with it.
    {
        let mut changes = ChangeSet::new();
        changes.push(Mutation::AddBeing {
            id: next,
            name: "newborn".to_owned(),
            location: farm(),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::HUNDRED_PERCENT,
        });
        let ctx = context(&state);
        apply(&mut state, &changes, &ctx).expect("the issued id lands");
    }
    assert_eq!(state.society.beings.len(), 4);
    assert_eq!(
        next_being_id(&state).counter(),
        5,
        "the derived id moved on"
    );
    assert!(state.society.beings.contains_key(&next));
    let newborn = state.society.beings.get(&next).expect("the newborn exists");
    assert!(newborn.alive, "a birth starts alive");
    assert_eq!(newborn.location, farm());
    assert_eq!(population_at(&state, farm()), 4);
}

#[test]
fn several_births_in_one_change_set_take_consecutive_ids() {
    let mut state = with_beings(world(2_600, 1_000), 5, farm());
    let mut changes = ChangeSet::new();
    for offset in 0..3u64 {
        changes.push(Mutation::AddBeing {
            id: next_id(&state, offset),
            name: format!("newborn {offset}"),
            location: farm(),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::HUNDRED_PERCENT,
        });
    }
    let ctx = context(&state);
    apply(&mut state, &changes, &ctx).expect("three births in one set");
    assert_eq!(state.society.beings.len(), 8);
    for counter in 6..=8u128 {
        assert!(
            state
                .society
                .beings
                .contains_key(&entity(EntityKind::Being, counter)),
            "id {counter} must exist"
        );
    }
}

#[test]
fn a_newborn_id_of_the_wrong_kind_is_refused() {
    let mut state = with_beings(world(2_600, 1_000), 3, farm());
    let mut changes = ChangeSet::new();
    changes.push(Mutation::AddBeing {
        id: entity(EntityKind::Location, 4),
        name: "not a being".to_owned(),
        location: farm(),
        hunger: BasisPoints::new(0),
        energy: BasisPoints::HUNDRED_PERCENT,
    });
    let ctx = context(&state);
    let error = apply(&mut state, &changes, &ctx).expect_err("a location id is not a being id");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "being",
                field: "kind",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn a_newborn_must_be_placed_at_a_location_that_exists() {
    let mut state = with_beings(world(2_600, 1_000), 3, farm());
    let mut changes = ChangeSet::new();
    changes.push(Mutation::AddBeing {
        id: next_id(&state, 0),
        name: "nowhere".to_owned(),
        location: entity(EntityKind::Location, 99),
        hunger: BasisPoints::new(0),
        energy: BasisPoints::HUNDRED_PERCENT,
    });
    let ctx = context(&state);
    let error = apply(&mut state, &changes, &ctx).expect_err("a missing location is refused");
    assert!(
        matches!(
            error,
            ApplyError::DanglingReference {
                aggregate: "being",
                field: "location",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn a_newborn_needs_a_name_and_a_state_inside_the_scale() {
    let mut state = with_beings(world(2_600, 1_000), 3, farm());
    let mut changes = ChangeSet::new();
    changes.push(Mutation::AddBeing {
        id: next_id(&state, 0),
        name: String::new(),
        location: farm(),
        hunger: BasisPoints::new(0),
        energy: BasisPoints::HUNDRED_PERCENT,
    });
    let ctx = context(&state);
    let error = apply(&mut state, &changes, &ctx).expect_err("an empty name is refused");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                field: "name",
                value: 0,
                ..
            }
        ),
        "{error:?}"
    );

    let mut changes = ChangeSet::new();
    changes.push(Mutation::AddBeing {
        id: next_id(&state, 0),
        name: "hot".to_owned(),
        location: farm(),
        hunger: BasisPoints::new(10_001),
        energy: BasisPoints::new(0),
    });
    let ctx = context(&state);
    let error = apply(&mut state, &changes, &ctx).expect_err("11 000 basis points of hunger");
    assert!(
        matches!(
            error,
            ApplyError::ValueOutOfRange {
                aggregate: "being",
                field: "hunger",
                ..
            }
        ),
        "{error:?}"
    );
}

// ------------------------------------------------------------------- births

#[test]
fn a_birth_is_paid_for_at_the_location_it_happens_in() {
    // The farm starts with three hundred grams and room for more people.
    let state = with_beings(world(2_600, 300), 4, farm());
    let changes = run_population(&state);
    let births = births_in(&changes);
    assert!(
        !births.is_empty(),
        "four people in a big farm have children"
    );
    assert!(
        births.iter().all(|(_, location)| *location == farm()),
        "every birth is at the farm"
    );

    let cost = i64::try_from(births.len()).expect("births fit in i64") * GRAIN_PER_NEW_BEING.get();
    let writes = stock_writes(&changes);
    assert_eq!(writes.len(), 1, "one grain write for the whole location");
    assert_eq!(writes[0].0, farm());
    assert_eq!(
        writes[0].1,
        300 - cost,
        "the grain ledger pays exactly the birth cost"
    );
    assert_eq!(
        i64::try_from(births.len()).expect("births fit in i64"),
        cost / GRAIN_PER_NEW_BEING.get(),
        "births and grain are the same number"
    );
}

#[test]
fn a_birth_and_its_grain_land_together_or_not_at_all() {
    let state = with_beings(world(2_600, 300), 4, farm());
    let changes = run_population(&state);
    assert!(!changes.is_empty());

    let mut target = state.clone();
    let ctx = context(&target);
    apply(&mut target, &changes, &ctx).expect("the emitted set lands");
    let births = target.society.beings.len() - state.society.beings.len();
    assert!(births > 0);
    let (stock, _produced, consumed) = grain(&target, farm());
    assert_eq!(
        stock,
        300 - i64::try_from(births).expect("small") * GRAIN_PER_NEW_BEING.get()
    );
    assert!(
        consumed > 0,
        "the birth cost is recorded as consumption, not as unexplained loss"
    );

    // Now break the birth half: the grain half must not land, because validation is total.
    let mut broken = ChangeSet::new();
    for mutation in changes.iter() {
        match mutation {
            Mutation::AddBeing {
                name,
                location,
                hunger,
                energy,
                ..
            } => broken.push(Mutation::AddBeing {
                id: being_id_after(&state, 99),
                name: name.clone(),
                location: *location,
                hunger: *hunger,
                energy: *energy,
            }),
            other => broken.push(other.clone()),
        }
    }
    let before = state_hash(&state);
    let mut target = state.clone();
    let ctx = context(&target);
    apply(&mut target, &broken, &ctx).expect_err("a bad id refuses the whole set");
    assert_eq!(
        state_hash(&target),
        before,
        "no grain may be spent on a birth that was refused"
    );
}

#[test]
fn no_grain_means_no_birth() {
    // Sixty-three grams is one short of a birth; nothing at all is written.
    let state = with_beings(world(2_600, 0), 4, farm());
    assert!(run_population(&state).is_empty());

    let state = with_beings(world(2_600, 63), 4, farm());
    assert!(run_population(&state).is_empty());
}

#[test]
fn the_carrying_capacity_and_the_rate_limit_both_bind() {
    // Capacity 80 grams / 16 grams per resident = five seats. Three residents leave two seats.
    let state = with_beings(world(80, 10_000), 3, farm());
    assert_eq!(
        births_in(&run_population(&state)).len(),
        2,
        "the seats, not the grain, are the limit here"
    );

    // A full farm births nobody however rich it is.
    let state = with_beings(world(80, 10_000), 5, farm());
    assert!(run_population(&state).is_empty());

    // And a rich farm with a breeding pair still respects the per-run rate limit. One resident
    // could not have children at all (JOB-0023: a location grows only from the people on it),
    // so the rate limit is measured with two.
    let state = with_beings(world(16_000, 100_000), 2, farm());
    assert_eq!(
        births_in(&run_population(&state)).len(),
        usize::try_from(MAX_BIRTHS_PER_LOCATION_PER_RUN).expect("small"),
        "one run cannot found a village"
    );
}

#[test]
fn the_newborn_starts_healthy_and_the_mother_location_is_unchanged_in_count() {
    let state = with_beings(world(2_600, 1_000), 2, farm());
    let mut target = state.clone();
    let changes = run_population(&state);
    let born = u32::try_from(births_in(&changes).len()).expect("births fit in u32");
    assert!(born >= 1, "two people in a rich farm have a child");
    let ctx = context(&target);
    apply(&mut target, &changes, &ctx).expect("landing");
    let newborn_id = being_id_after(&state, 0);
    let newborn = target
        .society
        .beings
        .get(&newborn_id)
        .expect("the newborn exists");
    assert_eq!(
        newborn.hunger,
        BasisPoints::new(0),
        "a newborn is not hungry"
    );
    assert_eq!(
        newborn.energy,
        BasisPoints::HUNDRED_PERCENT,
        "a newborn is full of energy"
    );
    assert!(newborn.alive);
    assert!(!newborn.name.is_empty() && newborn.name.is_ascii());
    assert_eq!(
        population_at(&target, farm()),
        2 + born,
        "the mother location gains exactly the children born into it"
    );
}

#[test]
fn the_society_systems_never_kill_anyone() {
    // The only writer of `Being::alive` may be `NeedsSystem`. These four systems must not even
    // contain such a mutation, so a world that runs only them can only lose nobody.
    let state = with_beings(world(2_600, 1_000), 120, farm());
    for changes in [
        run_population(&state),
        {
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
            changes
        },
        {
            let mut changes = ChangeSet::new();
            world_sim::systems::TechnologySystem::new()
                .run(
                    &world_sim::SystemContext {
                        state: &state,
                        tick: Tick::new(24),
                        rng: world_sim::RngScope::new(
                            state.meta.world_seed,
                            SystemId::new(13),
                            Tick::new(24),
                        ),
                        events: &[],
                    },
                    &mut changes,
                )
                .expect("technology run");
            changes
        },
        {
            let mut changes = ChangeSet::new();
            world_sim::systems::CivilizationStageSystem::new()
                .run(
                    &world_sim::SystemContext {
                        state: &state,
                        tick: Tick::new(24),
                        rng: world_sim::RngScope::new(
                            state.meta.world_seed,
                            SystemId::new(14),
                            Tick::new(24),
                        ),
                        events: &[],
                    },
                    &mut changes,
                )
                .expect("stage run");
            changes
        },
    ] {
        for mutation in changes.iter() {
            assert!(
                !matches!(mutation, Mutation::SetBeingAlive { .. }),
                "{} must not kill",
                mutation.kind()
            );
        }
    }
}

// ------------------------------------------------------- conservation identity

/// Counts the death records: beings that stay in the map with `alive == false`.
fn deaths(state: &WorldState) -> u64 {
    let dead = state
        .society
        .beings
        .values()
        .filter(|being| !being.alive)
        .count();
    u64::try_from(dead).expect("dead count fits in u64")
}

#[test]
fn the_conservation_identity_holds_on_every_tick() {
    // A thousand ids are not needed here: the point is that births and deaths both happen. One
    // farm with a granary, and three hundred people on barren ground who will starve. The ids
    // are dense from one, because that is what a materialised world looks like.
    let mut state = world(2_600, 4_000);
    for counter in 1..=400u128 {
        let id = entity(EntityKind::Being, counter);
        let (location, hunger) = if counter <= 100 {
            (farm(), 1_000)
        } else {
            (badlands(), 9_000)
        };
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    let registry = population_slice_registry();
    let initial_alive = u64::from(population_total(&state));
    let initial_records = state.society.beings.len() as u64;
    assert_eq!(initial_alive, 400);
    assert_eq!(initial_records, 400);

    let mut last_next = next_being_id(&state).counter();
    let mut last_stage = state.civilization.stage.ordinal();
    for tick in 0..400u64 {
        world_sim::advance_once(&mut state, &registry).expect("a tick");
        assert_eq!(state.meta.tick, Tick::new(tick + 1));

        let births = state.society.beings.len() as u64 - initial_records;
        let dead = deaths(&state);
        let alive = u64::from(population_total(&state));

        let next = next_being_id(&state).counter();
        assert!(
            next >= last_next,
            "the next being id went backwards at tick {}",
            tick + 1
        );
        assert_eq!(
            next,
            state.society.beings.len() as u128 + 1,
            "ids stay dense, so the next id is the record count plus one (tick {})",
            tick + 1
        );
        last_next = next;

        assert_eq!(
            state.society.beings.len() as u64,
            initial_records + births,
            "the record set is exactly the births plus the starting world (tick {})",
            tick + 1
        );
        assert_eq!(
            initial_alive + births - dead,
            alive,
            "initials + births - deaths must equal the census at tick {}",
            tick + 1
        );

        let stage = state.civilization.stage.ordinal();
        assert!(stage >= last_stage, "the stage went backwards");
        last_stage = stage;
    }

    let births = state.society.beings.len() as u64 - initial_records;
    assert!(births > 0, "the farm must have had children");
    assert!(deaths(&state) > 0, "the badlands must have starved people");
    assert!(
        population_total(&state) < 400,
        "without deaths the identity test would be vacuous"
    );
    assert!(
        state.society.factions.len() <= MAX_FACTIONS,
        "the faction map respects its cap"
    );
    assert!(
        u64::from(population_at(&state, farm()))
            <= u64::try_from(food_seats(2_600)).expect("small"),
        "the farm never exceeds its carrying capacity"
    );
}

#[test]
fn the_beings_map_only_ever_grows() {
    // Death is `alive = false`, never a `BTreeMap::remove`. Both directions of the slice depend on
    // that: the next being id is derived from the map's last key, so a deleted record would hand
    // its id out a second time and fork replay, and the census counts records, so a removal would
    // silently rewrite history. A run that both starves and births must leave every record intact.
    let mut state = world(2_600, 4_000);
    for counter in 1..=400u128 {
        let id = entity(EntityKind::Being, counter);
        let (location, hunger) = if counter <= 100 {
            (farm(), 1_000)
        } else {
            (badlands(), 9_000)
        };
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    let registry = population_slice_registry();
    let mut seen: BTreeSet<EntityId> = state.society.beings.keys().copied().collect();
    let mut last_records = seen.len();

    for tick in 0..400u64 {
        world_sim::advance_once(&mut state, &registry).expect("a tick");

        assert!(
            state.society.beings.len() >= last_records,
            "the record set shrank at tick {}",
            tick + 1
        );
        for id in &seen {
            assert!(
                state.society.beings.contains_key(id),
                "the record {id} disappeared at tick {}",
                tick + 1
            );
        }
        seen.extend(state.society.beings.keys().copied());
        last_records = state.society.beings.len();
    }

    assert!(deaths(&state) > 0, "the badlands must have starved people");
    assert!(
        state.society.beings.len() > 400,
        "and the farm must have had children, so the map did grow"
    );
}

/// The carrying capacity the population system derives from a location's food capacity.
fn food_seats(food_capacity: i64) -> i64 {
    food_capacity / GRAIN_CAPACITY_PER_RESIDENT.get()
}

#[test]
fn a_population_is_deterministic_across_two_runs() {
    let build = || {
        let mut state = world(2_600, 4_000);
        for counter in 1..=120u128 {
            let id = entity(EntityKind::Being, counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being {counter}"),
                    location: farm(),
                    hunger: BasisPoints::new(3_000),
                    energy: BasisPoints::new(6_000),
                    alive: true,
                },
            );
        }
        state
    };
    let registry = world_sim::default_registry().expect("the shipped registry");
    let mut left = build();
    let mut right = build();
    for _ in 0..48 {
        world_sim::advance_once(&mut left, &registry).expect("left tick");
        world_sim::advance_once(&mut right, &registry).expect("right tick");
    }
    assert_eq!(
        state_hash(&left),
        state_hash(&right),
        "two runs of one seed must produce the same population, ids and names"
    );
    assert!(left.society.beings.len() > 120, "children were born");
}

#[test]
fn the_formation_population_is_reachable_from_births_alone() {
    // A world below the faction threshold grows past it: the first faction that appears must be
    // founded at a tick where the census is at least the formation population.
    let mut state = world(16_000, 100_000);
    for counter in 1..=10u128 {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: farm(),
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    let registry = world_sim::default_registry().expect("the shipped registry");
    let mut founded_at = None;
    for tick in 0..600u64 {
        world_sim::advance_once(&mut state, &registry).expect("a tick");
        if !state.society.factions.is_empty() {
            founded_at = Some((tick + 1, population_total(&state)));
            break;
        }
    }
    let (tick, census) = founded_at.expect("a growing village must form a faction");
    assert!(
        census >= FACTION_FORMATION_POPULATION,
        "the first faction appeared at census {census} on tick {tick}"
    );
}

#[test]
fn the_documented_constants_are_what_the_module_docs_say() {
    assert_eq!(GRAIN_PER_NEW_BEING.get(), 73);
    assert_eq!(GRAIN_CAPACITY_PER_RESIDENT.get(), 8);
    assert_eq!(MAX_BIRTHS_PER_LOCATION_PER_RUN, 4);
}
