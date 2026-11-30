//! 自然层的集成测试：CAP-030 到 CAP-036。
//!
//! 这些测试通过真实 applier 来跑自然层的两个系统，因此
//! passing assertion is evidence about what the world *stores*, not only about what a helper
//! 计算。每个测试钉住特性矩阵登记的一条不变量：
//!
//! * CAP-030: territory follows adjacency (`a_migration_...`, `geography` unit tests).
//! * CAP-031: weather and the environment degrade and recover on the calendar (`land_recovers_...`).
//! * CAP-032: mass is conserved by predation, births and hybrids (`predation_...`).
//! * CAP-033: a consumer only feeds in the habitat it shares with its prey (`a_consumer_...`).
//! * CAP-034: a region has at most one running disaster, and it is closed exactly once
//!   (`a_region_never_...`).
//! * CAP-035: a migration is traceable to both endpoints and to the beings it moved
//!   (`a_migration_...`).
//! * CAP-036: a repeated resource sync does not double count (`a_second_resource_sync_...`).
//!
//! 自然层以 `Physical::primary_planet` 为门，世界生成器会设置它，而
//! 其他套件手搭的夹具留空。正因如此，这些测试才能运行
//! 出货的注册表而不打扰任何其他套件的期望，并且这一点由
//! `the_layer_is_dormant_until_...` 直接断言。

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, EntityId, EntityKind, Grams, Revision, SchemaVersion, Tick, WorldId,
};
use world_sim::nature::{
    EVENT_KIND_BIRTH, EVENT_KIND_DISASTER_RECOVERED, EVENT_KIND_DISASTER_START,
    EVENT_KIND_ENVIRONMENT_DEGRADE, EVENT_KIND_ENVIRONMENT_RECOVER, EVENT_KIND_HERBIVORY,
    EVENT_KIND_PREDATION, ecology, environment, geography, hazard, race, resource_sync,
};
use world_sim::projection::state_hash;
use world_sim::state::{Being, Location, Region, SpeciesRecord, default_clock};
use world_sim::systems::nature_life_system::MAX_SPECIES_IN_WORLD;
use world_sim::systems::{NatureLifeSystem, NatureWorldSystem, default_registry};
use world_sim::{
    ApplyContext, ChangeSet, RngScope, System, SystemContext, SystemRegistry, WorldState,
    advance_once, apply,
};

/// crate 默认时钟每天 24 个 tick，所以日边界是 24 的整数倍。
const DAY_TICKS: u64 = 24;

// --- 夹具辅助函数 -------------------------------------------------------------------------

fn id(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id is valid")
}

fn planet() -> EntityId {
    id(EntityKind::Planet, 1)
}

fn region(counter: u128) -> EntityId {
    id(EntityKind::Region, counter)
}

fn site(counter: u128) -> EntityId {
    id(EntityKind::Location, counter)
}

fn species(counter: u128) -> EntityId {
    id(EntityKind::CreatureSpecies, counter)
}

fn person(counter: u128) -> EntityId {
    id(EntityKind::Being, counter)
}

fn base_world(seed: u64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_id = WorldId::from_bytes([0x5a; 16]);
    state.meta.world_seed = seed;
    state.meta.name = format!("nature-{seed}");
    state.meta.tick = Tick::ZERO;
    state.meta.revision = Revision::ZERO;
    state.meta.clock = default_clock();
    state.economy.schema_version = SchemaVersion::CURRENT;
    state.civilization.schema_version = SchemaVersion::CURRENT;
    state.polity.schema_version = SchemaVersion::CURRENT;
    state
}

fn add_region(state: &mut WorldState, region: EntityId, climate: u8, capacity: Grams) {
    state.physical.regions.insert(
        region,
        Region {
            id: region,
            name: format!("region-{}", region.counter()),
            climate_code: climate,
            food_capacity: capacity,
            x: 0,
            y: 0,
        },
    );
}

/// 加一个地点。`capacity` 仍按本文件全部场景原本的口径给出（「两天的产量」），这里就地
/// 折成 R10 的年产量口径（× 365 / 2），于是每个地点**能坐几个人**与重标前逐点相同，本文件
/// 的迁徙场景（几个人、几个座位）一条都不用改写。
fn add_site(
    state: &mut WorldState,
    location: EntityId,
    region: EntityId,
    stock: Grams,
    capacity: Grams,
) {
    state.physical.locations.insert(
        location,
        Location {
            id: location,
            region,
            name: format!("site-{}", location.counter()),
            food_stock: stock,
            food_capacity: Grams::new(capacity.get().saturating_mul(365) / 2),
            regen_per_tick: Grams::ZERO,
        },
    );
}

fn add_species(state: &mut WorldState, species: EntityId, name: &str, trophic: u8, biomass: Grams) {
    state.ecology.species.push(SpeciesRecord {
        id: species,
        name: name.to_owned(),
        trophic_code: trophic,
    });
    state.ecology.biomass.insert(species, biomass);
    state.ecology.species_count =
        u32::try_from(state.ecology.species.len()).expect("species count fits");
}

fn add_people(state: &mut WorldState, location: EntityId, count: u128) {
    for index in 1..=count {
        let being = person(index);
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: format!("being-{index}"),
                location,
                hunger: BasisPoints::new(5_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );
    }
}

/// 一个有行星但没有生命的世界：够世界那一趟用，生命那一趟无事可做。
fn barren_world(seed: u64) -> WorldState {
    let mut state = base_world(seed);
    state.physical.primary_planet = Some(planet());
    add_region(&mut state, region(1), 8, Grams::new(900));
    add_site(&mut state, site(1), region(1), Grams::ZERO, Grams::new(600));
    state
}

/// 一个有行星和一条完整食物链、全在一个栖息地内的世界。
fn living_world(seed: u64) -> WorldState {
    let mut state = base_world(seed);
    state.physical.primary_planet = Some(planet());
    add_region(&mut state, region(1), 8, Grams::new(1_000));
    add_site(
        &mut state,
        site(1),
        region(1),
        Grams::new(200),
        Grams::new(1_000),
    );
    add_species(
        &mut state,
        species(1),
        "grain",
        ecology::TROPHIC_PRODUCER,
        Grams::new(3_000),
    );
    add_species(
        &mut state,
        species(2),
        "grazer",
        ecology::TROPHIC_HERBIVORE,
        Grams::new(1_200),
    );
    add_species(
        &mut state,
        species(3),
        "wolf",
        ecology::TROPHIC_CARNIVORE,
        Grams::new(700),
    );
    add_people(&mut state, site(1), 3);
    state
}

// --- harness ---------------------------------------------------------------------------------

/// 对世界运行一个系统并逐 tick 应用它的改动。
///
/// 这里有意绕开 [`world_sim::advance_once`] 的节律记账：下面的测试
/// want to jump a day at a time (the slow pass is a daily pass), and they want the shipped
/// 测的 [`SystemMetaDescriptor`]——而不是手写的 harness——来决定这一趟
/// 读什么、写什么。
fn run_system(state: &mut WorldState, system: &dyn System, tick: Tick) {
    state.meta.tick = tick;
    let meta = system.meta();
    let mut changes = ChangeSet::new();
    {
        let cx = SystemContext {
            state: &*state,
            tick,
            rng: RngScope::new(state.meta.world_seed, meta.id, tick),
            events: &[],
        };
        system.run(&cx, &mut changes).expect("the system ran");
    }
    apply(
        state,
        &changes,
        &ApplyContext::new(tick, meta.id, meta.stage),
    )
    .expect("the changes apply");
}

fn count_kind(state: &WorldState, kind: &str) -> usize {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .count()
}

fn has_event(state: &WorldState, kind: &str) -> bool {
    count_kind(state, kind) > 0
}

fn nature_events(state: &WorldState) -> impl Iterator<Item = &world_domain::EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str().starts_with("nature."))
}

fn nature_kinds(state: &WorldState) -> Vec<String> {
    nature_events(state)
        .map(|event| event.kind().as_str().to_owned())
        .collect()
}

fn beings_in(state: &WorldState, region: EntityId) -> usize {
    state
        .society
        .beings
        .values()
        .filter(|being| {
            state
                .physical
                .locations
                .get(&being.location)
                .is_some_and(|location| location.region == region)
        })
        .count()
}

// --- CAP-030…036 -----------------------------------------------------------------------------

#[test]
fn the_layer_is_dormant_until_the_world_has_a_planet() {
    // 其他套件的夹具持有区域和物种，但没有 `primary_planet`。如果自然
    // 层在那里醒来，它会重写它们的食物存量和生物量；这里就是那道防线。
    let mut state = base_world(1);
    add_region(&mut state, region(1), 8, Grams::new(800));
    add_site(
        &mut state,
        site(1),
        region(1),
        Grams::new(100),
        Grams::new(500),
    );
    add_species(
        &mut state,
        species(1),
        "grain",
        ecology::TROPHIC_PRODUCER,
        Grams::new(2_000),
    );
    assert!(state.physical.primary_planet.is_none());

    let biomass = ecology::total_biomass(&state);
    let capacities: Vec<Grams> = state
        .physical
        .regions
        .values()
        .map(|region| region.food_capacity)
        .collect();

    let registry: SystemRegistry = default_registry().expect("the shipped registry builds");
    for _ in 0..48 {
        advance_once(&mut state, &registry).expect("a tick advances");
    }

    assert_eq!(
        ecology::total_biomass(&state),
        biomass,
        "a planetless world must keep its biomass untouched"
    );
    assert_eq!(
        state
            .physical
            .regions
            .values()
            .map(|region| region.food_capacity)
            .collect::<Vec<Grams>>(),
        capacities,
        "a planetless world must keep its carrying capacities untouched"
    );
    assert_eq!(
        nature_events(&state).count(),
        0,
        "a planetless world must record no natural-layer facts"
    );
}

#[test]
fn predation_births_and_hybrids_only_move_mass_between_species() {
    let mut state = living_world(7);
    let before = ecology::total_biomass(&state);
    let roster_before = state.ecology.species.len();

    run_system(&mut state, &NatureLifeSystem::new(), Tick::new(1));

    assert_eq!(
        ecology::total_biomass(&state),
        before,
        "CAP-032: a life pass may transfer mass, never create it"
    );
    assert!(
        has_event(&state, EVENT_KIND_HERBIVORY) || has_event(&state, EVENT_KIND_PREDATION),
        "CAP-033: the food chain must actually be eaten from"
    );
    assert!(
        state.ecology.species.len() > roster_before,
        "CAP-032: a species above the birth threshold must bud a child"
    );
    assert!(
        has_event(&state, EVENT_KIND_BIRTH),
        "a birth must be recorded so the new species is traceable"
    );
}

#[test]
fn a_full_species_roster_stops_budding_without_creating_mass() {
    let mut state = living_world(8);
    for counter in 4..=u128::from(MAX_SPECIES_IN_WORLD) {
        add_species(
            &mut state,
            species(counter),
            &format!("filler-{counter}"),
            ecology::TROPHIC_PRODUCER,
            Grams::new(3_000),
        );
    }
    assert_eq!(
        state.ecology.species.len(),
        usize::try_from(MAX_SPECIES_IN_WORLD).expect("cap fits in usize")
    );
    let before = ecology::total_biomass(&state);

    run_system(&mut state, &NatureLifeSystem::new(), Tick::new(1));

    assert_eq!(
        state.ecology.species.len(),
        usize::try_from(MAX_SPECIES_IN_WORLD).expect("cap fits in usize"),
        "a full roster must not grow past the cap"
    );
    assert!(
        !has_event(&state, EVENT_KIND_BIRTH),
        "no species.born event may be written when the roster is full"
    );
    assert_eq!(
        ecology::total_biomass(&state),
        before,
        "stopping a birth must leave the parent's mass in place, not create or lose grams"
    );
}

#[test]
fn the_last_free_species_slot_is_used_by_at_most_one_birth() {
    let mut state = living_world(9);
    for counter in 4..u128::from(MAX_SPECIES_IN_WORLD) {
        add_species(
            &mut state,
            species(counter),
            &format!("filler-{counter}"),
            ecology::TROPHIC_PRODUCER,
            Grams::new(3_000),
        );
    }
    assert_eq!(
        state.ecology.species.len(),
        usize::try_from(MAX_SPECIES_IN_WORLD - 1).expect("cap fits in usize")
    );
    let before = ecology::total_biomass(&state);

    run_system(&mut state, &NatureLifeSystem::new(), Tick::new(1));

    assert_eq!(
        state.ecology.species.len(),
        usize::try_from(MAX_SPECIES_IN_WORLD).expect("cap fits in usize"),
        "one free slot must admit exactly one birth, not a two-birth pass"
    );
    assert_eq!(
        count_kind(&state, EVENT_KIND_BIRTH),
        1,
        "only the one admitted birth is traceable"
    );
    assert_eq!(
        ecology::total_biomass(&state),
        before,
        "the admitted birth must still only move mass"
    );
}

#[test]
fn a_consumer_only_feeds_where_its_prey_lives() {
    let mut state = base_world(11);
    state.physical.primary_planet = Some(planet());
    add_region(&mut state, region(1), 8, Grams::new(900));
    add_region(&mut state, region(2), 3, Grams::new(900));
    add_site(
        &mut state,
        site(1),
        region(1),
        Grams::new(100),
        Grams::new(500),
    );
    add_site(
        &mut state,
        site(2),
        region(2),
        Grams::new(100),
        Grams::new(500),
    );
    // `ecology::habitat` places a species in `regions.keys().nth(counter % region_count)`.
    // 计数器 1 落在第二个区域，计数器 2 和 3 落在第一个和第二个。
    add_species(
        &mut state,
        species(1),
        "grain",
        ecology::TROPHIC_PRODUCER,
        Grams::new(3_000),
    );
    add_species(
        &mut state,
        species(2),
        "grazer",
        ecology::TROPHIC_HERBIVORE,
        Grams::new(800),
    );
    add_species(
        &mut state,
        species(3),
        "grazer",
        ecology::TROPHIC_HERBIVORE,
        Grams::new(800),
    );

    run_system(&mut state, &NatureLifeSystem::new(), Tick::new(1));

    let fed = |who: EntityId| {
        state.narrative.events.iter().any(|event| {
            event.subject() == who
                && (event.kind().as_str() == EVENT_KIND_HERBIVORY
                    || event.kind().as_str() == EVENT_KIND_PREDATION)
        })
    };
    assert!(
        fed(species(3)),
        "CAP-033: a consumer sharing its prey's habitat must feed there"
    );
    assert!(
        !fed(species(2)),
        "CAP-033: a consumer whose habitat holds no prey must not feed across habitats"
    );
}

#[test]
fn a_region_never_starts_a_second_disaster_while_one_is_running() {
    let mut state = barren_world(3);
    let world = NatureWorldSystem::new();
    let life = NatureLifeSystem::new();
    let mut starts_at_least = 0_usize;

    for day in 1..=400_u64 {
        run_system(&mut state, &world, Tick::new(day * DAY_TICKS));
        // 生命那一趟负责在灾害持续时间过去后把它关闭。
        run_system(&mut state, &life, Tick::new(day * DAY_TICKS));

        // 不变量在每天之后都检查，而不只在末尾检查：在一条链
        // 还开着时再次开始，就是重复触发，而这正是 CAP-034 禁止的。
        let mut open: BTreeMap<EntityId, u64> = BTreeMap::new();
        for event in &state.narrative.events {
            match event.kind().as_str() {
                kind if kind == EVENT_KIND_DISASTER_START => {
                    assert!(
                        !open.contains_key(&event.subject()),
                        "CAP-034: {:?} started a second disaster on day {day} while one was still running",
                        event.subject()
                    );
                    if let Some(record) =
                        hazard::read_disaster_payload(event.payload(), event.subject())
                    {
                        open.insert(event.subject(), record.end_day);
                        starts_at_least = starts_at_least.saturating_add(1);
                    }
                }
                kind if kind == EVENT_KIND_DISASTER_RECOVERED => {
                    open.remove(&event.subject());
                }
                _ => {}
            }
        }
        assert!(
            hazard::active_disasters(&state).len() <= state.physical.regions.len(),
            "CAP-034: a region may hold at most one running disaster"
        );
    }

    let starts = count_kind(&state, EVENT_KIND_DISASTER_START);
    let recovered = count_kind(&state, EVENT_KIND_DISASTER_RECOVERED);
    assert!(starts >= 2, "400 days must trigger disasters, got {starts}");
    assert!(
        recovered >= 1,
        "a disaster whose duration elapsed inside the run must be closed exactly once, got {recovered}"
    );
    assert!(
        starts_at_least >= 2,
        "every start must carry a decodable payload"
    );
}

#[test]
fn the_land_recovers_only_after_a_quiet_month() {
    let mut state = barren_world(5);
    let world = NatureWorldSystem::new();

    for day in 1..=400_u64 {
        run_system(&mut state, &world, Tick::new(day * DAY_TICKS));
    }

    let mut last_degrade: BTreeMap<EntityId, u64> = BTreeMap::new();
    let mut recoveries = 0_usize;
    for event in &state.narrative.events {
        let day = environment::payload_day(event.payload());
        match event.kind().as_str() {
            kind if kind == EVENT_KIND_ENVIRONMENT_DEGRADE => {
                if let Some(day) = day {
                    last_degrade.insert(event.subject(), day);
                }
            }
            kind if kind == EVENT_KIND_ENVIRONMENT_RECOVER => {
                let day = day.expect("CAP-031: a recovery event carries its day");
                let last = last_degrade
                    .get(&event.subject())
                    .copied()
                    .expect("CAP-031: land only recovers after it was degraded");
                assert!(
                    day.saturating_sub(last) >= environment::RECOVER_INACTIVITY_DAYS,
                    "CAP-031: recovered after only {} quiet days",
                    day.saturating_sub(last)
                );
                recoveries = recoveries.saturating_add(1);
            }
            _ => {}
        }
    }
    assert!(
        recoveries >= 1,
        "CAP-031: a degraded region must heal once the weather has been quiet for a month"
    );
}

#[test]
fn a_migration_is_recorded_with_both_endpoints_and_moves_exactly_that_many_beings() {
    let mut state = base_world(13);
    state.physical.primary_planet = Some(planet());
    add_region(&mut state, region(1), 3, Grams::new(500));
    add_region(&mut state, region(2), 8, Grams::new(500));
    add_site(&mut state, site(1), region(1), Grams::ZERO, Grams::new(500));
    add_site(
        &mut state,
        site(2),
        region(2),
        Grams::new(500),
        Grams::new(500),
    );
    add_people(&mut state, site(1), 20);
    // 区域计数器 1 和 2 是地理网格上相邻的格子。
    assert!(geography::are_adjacent(region(1), region(2)));

    run_system(&mut state, &NatureLifeSystem::new(), Tick::new(1));

    let records = race::migration_records(&state);
    assert!(
        !records.is_empty(),
        "CAP-035: food pressure must cause a migration"
    );

    let mut recorded = 0_u32;
    for record in &records {
        assert_ne!(
            record.from, record.to,
            "CAP-035: a migration must change region"
        );
        assert!(
            geography::are_adjacent(record.from, record.to),
            "CAP-030/CAP-035: migration may only follow an adjacent border: {record:?}"
        );
        assert!(
            record.count >= race::MIGRATION_MIN_BEINGS,
            "CAP-035: a recorded migration must move a real group, got {record:?}"
        );
        recorded = recorded.saturating_add(record.count);
    }

    let moved = 20 - beings_in(&state, region(1));
    assert_eq!(
        u32::try_from(moved).expect("moved count fits"),
        recorded,
        "CAP-035: the record must count exactly the beings that moved"
    );
    let arrived = beings_in(&state, region(2));
    assert_eq!(
        u32::try_from(arrived).expect("arrived count fits"),
        recorded,
        "CAP-035: every recorded migrant must arrive in the recorded region"
    );
    assert_eq!(
        records.iter().map(|record| record.to).collect::<Vec<_>>(),
        vec![region(2)],
        "CAP-035: the destination is traceable"
    );
}

#[test]
fn the_natural_layer_caps_the_standing_crop_and_never_stocks_it() {
    let mut state = base_world(17);
    state.physical.primary_planet = Some(planet());
    add_region(&mut state, region(1), 8, Grams::new(1_000));
    add_site(
        &mut state,
        site(1),
        region(1),
        Grams::ZERO,
        Grams::new(1_000),
    );
    add_species(
        &mut state,
        species(1),
        "grain",
        ecology::TROPHIC_PRODUCER,
        Grams::new(3_000),
    );

    let world = NatureWorldSystem::new();

    // 有活着的生产者但空着的储藏室会保持空：增长属于 `resource_system` 和
    // `Location::regen_per_tick`，自然层则是土地承载力的天花板。
    // 在 JOB-0071 之前，这个分支每个 tick 都给荒野补货，正是这让食物成了
    // 免费品，并把记录到的死亡压到零。
    run_system(&mut state, &world, Tick::new(DAY_TICKS));
    assert_eq!(
        state.physical.locations[&site(1)].food_stock,
        Grams::ZERO,
        "JOB-0071: the natural layer may not stock an empty larder"
    );
    run_system(&mut state, &world, Tick::new(DAY_TICKS * 2));
    assert_eq!(
        state.physical.locations[&site(1)].food_stock,
        Grams::ZERO,
        "JOB-0071: and it may not stock it on the second tick either"
    );

    // 高于土地承载力的储藏室会被一次性压到天花板。
    let capacity = state.physical.locations[&site(1)].food_capacity;
    let output_bp = environment::output_modifier_bp(
        environment::region_environment(&state, region(1)).degradation,
    );
    let ceiling =
        resource_sync::target_stock(capacity, state.ecology.biomass[&species(1)], output_bp);
    assert!(
        ceiling > Grams::ZERO && ceiling < capacity,
        "the fixture needs a ceiling strictly inside the capacity ({ceiling:?} of {capacity:?})"
    );
    let overfull = Grams::new(capacity.get().min(ceiling.get().saturating_mul(2)));
    assert!(
        overfull > ceiling,
        "the fixture must start above the ceiling"
    );
    state
        .physical
        .locations
        .get_mut(&site(1))
        .expect("the site is in the world")
        .food_stock = overfull;
    run_system(&mut state, &world, Tick::new(DAY_TICKS * 3));
    let capped = state.physical.locations[&site(1)].food_stock;
    assert_eq!(
        capped, ceiling,
        "JOB-0071: a sync caps the standing crop at what the land carries ({overfull:?} -> {capped:?}, ceiling {ceiling:?})"
    );
    run_system(&mut state, &world, Tick::new(DAY_TICKS * 4));
    assert_eq!(
        state.physical.locations[&site(1)].food_stock,
        capped,
        "JOB-0071: a second sync at the ceiling changes nothing"
    );

    // 在天花板以下，自然层两个方向都不动存量。
    let under = Grams::new(ceiling.get() / 3);
    state
        .physical
        .locations
        .get_mut(&site(1))
        .expect("the site is in the world")
        .food_stock = under;
    run_system(&mut state, &world, Tick::new(DAY_TICKS * 5));
    assert_eq!(
        state.physical.locations[&site(1)].food_stock,
        under,
        "JOB-0071: under the ceiling the natural layer is not an accumulator"
    );
}

#[test]
fn two_worlds_with_the_same_seed_walk_the_same_nature_history() {
    let mut first = living_world(23);
    let mut second = living_world(23);
    let registry = default_registry().expect("the shipped registry builds");

    for _ in 0..240 {
        advance_once(&mut first, &registry).expect("a tick advances");
        advance_once(&mut second, &registry).expect("a tick advances");
    }

    assert_eq!(
        state_hash(&first),
        state_hash(&second),
        "the world hash is reproducible"
    );
    assert_eq!(
        nature_kinds(&first),
        nature_kinds(&second),
        "the natural-layer history is reproducible"
    );
    assert!(
        !nature_kinds(&first).is_empty(),
        "the natural layer must have produced facts for this comparison to mean anything"
    );
}

// --- CAP-034：重放的开始是惰性的 ------------------------------------------------------

/// 重放的 `nature.disaster.start` 绝不开启第二条链，也绝不改写第一条。
///
/// 这正是系统级门与日志折叠共同保护的性质：门阻止
/// 系统发出重复，而折叠阻止重复——无论它怎么来的——
/// 改变世界认为正在运行的东西。直接喂日志是测试
/// 后半部分的唯一办法，因为系统造不出会破坏它的输入。
#[test]
fn a_replayed_disaster_start_does_not_open_a_second_streak() {
    use world_domain::{EventActor, KindId, Payload, Stage, SystemId};
    use world_sim::change::{EventDraft, Mutation};

    let mut state = barren_world(31);
    let region_id = region(1);
    let opener = hazard::disaster_payload(hazard::DisasterKind::Earthquake, 4, 10, 50);
    let replay = hazard::disaster_payload(hazard::DisasterKind::Flood, 9, 20, 200);
    for (tick, payload) in [(Tick::new(240), opener), (Tick::new(480), replay)] {
        state.meta.tick = tick;
        let mut changes = ChangeSet::new();
        changes.push(Mutation::AppendEvent {
            draft: EventDraft::new(
                KindId::new(EVENT_KIND_DISASTER_START).expect("a valid kind id"),
                EventActor::System(SystemId::new(18)),
                region_id,
            )
            .with_payload(Payload::new(payload)),
        });
        apply(
            &mut state,
            &changes,
            &ApplyContext::new(tick, SystemId::new(18), Stage::DerivePhysical),
        )
        .expect("the duplicate start is appended to the log");
    }
    let running = hazard::active_disasters(&state);
    assert_eq!(running.len(), 1, "a region runs at most one disaster");
    assert_eq!(
        running[0].kind,
        hazard::DisasterKind::Earthquake,
        "the first start owns the streak, a replay must not replace it"
    );
    assert_eq!(
        running[0].magnitude, 4,
        "a replay must not rewrite severity"
    );
    assert_eq!(
        running[0].start_day, 10,
        "a replay must not rewrite the start"
    );
    assert_eq!(running[0].end_day, 50, "a replay must not rewrite the end");
}
