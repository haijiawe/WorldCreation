//! 世界-sim 集成测试的共享夹具。
//!
//! One small but *active* world: two regions, four locations, two species and six beings.
//! 这些数值的选择，使每个 batch-1 系统在几个 tick 内都有事可做——
//! 一些 being 就在食物旁挨饿，一些在什么都没有的地方挨饿，一些
//! 已经吃饱——正是这一点让「去掉一个系统，哈希就变」的测试
//! meaningful.
//!
//! The clock is the crate default (24 ticks per day, one tick per hour), so a local day
//! 边界落在每个 24 的倍数 tick 上。

#![allow(dead_code)]

pub mod in_memory_sink;

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, BeingIntent, Cadence, EntityId, EntityKind, Grams, Revision, SchemaVersion, Stage,
    Tick, WorldId,
};
use world_sim::state::default_clock;
use world_sim::systems::{
    CalendarSystem, ContactSystem, MovementSystem, NarrativeSystem, NeedsSystem, ResourceSystem,
};
use world_sim::{SystemRegistry, WorldState};

/// 夹具世界中的 being 数量。
pub const BEING_COUNT: usize = 6;

/// 夹具构建的标识符，按稳定顺序排列。
pub fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("fixture entity id is valid")
}

/// Region 1, climate code 8 (`oceanic` in `assets/content/rules/biosphere.json`).
pub fn region_north() -> EntityId {
    entity(EntityKind::Region, 1)
}

/// Region 2, climate code 3 (`desert_hot`).
pub fn region_south() -> EntityId {
    entity(EntityKind::Region, 2)
}

/// 按构建顺序排列的 location：起始时三个有食物，两个为空。
pub fn locations() -> [EntityId; 4] {
    [
        entity(EntityKind::Location, 1),
        entity(EntityKind::Location, 2),
        entity(EntityKind::Location, 3),
        entity(EntityKind::Location, 4),
    ]
}

/// 按构建顺序排列的 being。
pub fn beings() -> [EntityId; BEING_COUNT] {
    [
        entity(EntityKind::Being, 1),
        entity(EntityKind::Being, 2),
        entity(EntityKind::Being, 3),
        entity(EntityKind::Being, 4),
        entity(EntityKind::Being, 5),
        entity(EntityKind::Being, 6),
    ]
}

/// [`beings`] 中下标为 `index` 的 being。
///
/// 下标超过 [`BEING_COUNT`] 时 panic：夹具的形状是测试前提的一部分，
/// 因此错误的下标意味着测试本身坏了，而不是要处理的世界状态。
pub fn being_id(index: usize) -> EntityId {
    beings()[index]
}

/// 为给定的世界种子，在 `Tick::ZERO` 构建夹具世界。
pub fn sample_state(world_seed: u64) -> WorldState {
    let world_id = WorldId::from_bytes([
        (world_seed & 0xff) as u8,
        ((world_seed >> 8) & 0xff) as u8,
        ((world_seed >> 16) & 0xff) as u8,
        ((world_seed >> 24) & 0xff) as u8,
        ((world_seed >> 32) & 0xff) as u8,
        ((world_seed >> 40) & 0xff) as u8,
        ((world_seed >> 48) & 0xff) as u8,
        ((world_seed >> 56) & 0xff) as u8,
        0x5a,
        0xa5,
        0x01,
        0x02,
        0x03,
        0x04,
        0x05,
        0x06,
    ]);

    let mut state = WorldState::default();
    state.meta.world_id = world_id;
    state.meta.world_seed = world_seed;
    state.meta.name = format!("fixture-{world_seed}");
    state.meta.tick = Tick::ZERO;
    state.meta.revision = Revision::ZERO;
    state.meta.clock = default_clock();

    let north = region_north();
    let south = region_south();
    let [l1, l2, l3, l4] = locations();
    let [b1, b2, b3, b4, b5, b6] = beings();

    state.physical.primary_planet = None;
    state.physical.regions = [
        (
            north,
            world_sim::Region {
                id: north,
                name: "North".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(800),
                x: 0,
                y: 0,
            },
        ),
        (
            south,
            world_sim::Region {
                id: south,
                name: "South".to_owned(),
                climate_code: 3,
                food_capacity: Grams::new(300),
                x: 0,
                y: 0,
            },
        ),
    ]
    .into_iter()
    .collect();

    state.physical.locations = [
        (
            l1,
            world_sim::Location {
                id: l1,
                region: north,
                name: "North Farm".to_owned(),
                food_stock: Grams::new(100),
                food_capacity: Grams::new(500),
                regen_per_tick: Grams::new(5),
            },
        ),
        (
            l2,
            world_sim::Location {
                id: l2,
                region: north,
                name: "North Ridge".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(300),
                regen_per_tick: Grams::new(2),
            },
        ),
        (
            l3,
            world_sim::Location {
                id: l3,
                region: south,
                name: "South Well".to_owned(),
                food_stock: Grams::new(50),
                food_capacity: Grams::new(200),
                regen_per_tick: Grams::new(1),
            },
        ),
        (
            l4,
            world_sim::Location {
                id: l4,
                region: south,
                name: "South Dunes".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(100),
                regen_per_tick: Grams::ZERO,
            },
        ),
    ]
    .into_iter()
    .collect();

    state.ecology.species_count = 2;
    state.ecology.species = vec![
        world_sim::SpeciesRecord {
            id: entity(EntityKind::CreatureSpecies, 1),
            name: "Grain".to_owned(),
            trophic_code: 0,
        },
        world_sim::SpeciesRecord {
            id: entity(EntityKind::CreatureSpecies, 2),
            name: "Grazer".to_owned(),
            trophic_code: 1,
        },
    ];
    state.ecology.biomass = BTreeMap::from([
        (entity(EntityKind::CreatureSpecies, 1), Grams::new(2_000)),
        (entity(EntityKind::CreatureSpecies, 2), Grams::new(500)),
    ]);

    state.society.beings = [
        (b1, being(b1, "Ada", l1, 0, 10_000, true)),
        (b2, being(b2, "Brin", l2, 3_000, 5_000, true)),
        (b3, being(b3, "Cyd", l2, 6_000, 2_000, true)),
        (b4, being(b4, "Dov", l3, 1_000, 9_000, true)),
        (b5, being(b5, "Eli", l3, 9_000, 500, true)),
        (b6, being(b6, "Fay", l4, 5_000, 3_000, true)),
    ]
    .into_iter()
    .collect();

    // An intent is explicit input now (`world_domain::BeingIntent`), defaulting to `Idle` inside
    // `Society::intent_of`。夹具把每个 being 都设为 `Move`，这恰是
    // 这个世界所围绕设计的行为：空 location 里饥饿的 being 会走向食物。一个
    // 全为 `Idle` 的 being 夹具会让移动系统变成空操作，使那个承重测试
    // 失去意义，因此 intent 是刻意放进夹具的。
    state.society.intents = beings()
        .into_iter()
        .map(|being| (being, BeingIntent::Move))
        .collect();

    state.economy.schema_version = SchemaVersion::CURRENT;
    state.civilization.schema_version = SchemaVersion::CURRENT;
    state.polity.schema_version = SchemaVersion::CURRENT;
    state
}

fn being(
    id: EntityId,
    name: &str,
    location: EntityId,
    hunger: i32,
    energy: i32,
    alive: bool,
) -> world_sim::Being {
    world_sim::Being {
        id,
        name: name.to_owned(),
        location,
        hunger: BasisPoints::new(hunger),
        energy: BasisPoints::new(energy),
        alive,
    }
}

/// 全部六个 batch-1 系统，按注册顺序。
pub fn all_systems() -> Vec<Box<dyn world_sim::System>> {
    vec![
        Box::new(CalendarSystem::new()),
        Box::new(NeedsSystem::new()),
        Box::new(MovementSystem::new()),
        Box::new(ResourceSystem::new()),
        Box::new(ContactSystem::new()),
        Box::new(NarrativeSystem::new()),
    ]
}

/// 完整的 registry。
pub fn registry() -> SystemRegistry {
    SystemRegistry::new(all_systems()).expect("the batch-1 system set is valid")
}

/// 去掉拥有 `id` 的那个系统后的 registry。
pub fn registry_without(id: world_domain::SystemId) -> SystemRegistry {
    let systems: Vec<Box<dyn world_sim::System>> = all_systems()
        .into_iter()
        .filter(|system| system.meta().id != id)
        .collect();
    SystemRegistry::new(systems).expect("the reduced registry is valid")
}

/// 把世界推进 `ticks` 次，首次失败即 panic。
pub fn run_ticks(state: &mut WorldState, registry: &SystemRegistry, ticks: u32) {
    for _ in 0..ticks {
        world_sim::advance_once(state, registry).expect("a tick succeeds");
    }
}

/// 读取 `id` 的饥饿度，being 不存在时 panic。
pub fn hunger(state: &WorldState, id: EntityId) -> i32 {
    state
        .society
        .beings
        .get(&id)
        .expect("the fixture being exists")
        .hunger
        .get()
}

/// 读取一个 location 的食物存量。
pub fn food(state: &WorldState, id: EntityId) -> i64 {
    state
        .physical
        .locations
        .get(&id)
        .expect("the fixture location exists")
        .food_stock
        .get()
}

/// 读取一个 being 所在的 location。
pub fn location_of(state: &WorldState, id: EntityId) -> EntityId {
    state
        .society
        .beings
        .get(&id)
        .expect("the fixture being exists")
        .location
}

/// 一份共享的、有序的记录，记载哪些系统运行过。
pub type CallLog = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

/// 一个只记录自己运行过的测试系统。
///
/// `System::run` 接收 `&self`，因此日志必须藏在共享的内部可变性之后。
/// 这个类型里的任何东西都不被库使用；它存在只为证明顺序。
pub struct RecorderSystem {
    meta: world_domain::SystemMetaDescriptor,
    label: &'static str,
    log: CallLog,
}

impl RecorderSystem {
    /// 创建一个带自己新日志的记录器。
    pub fn new(id: world_domain::SystemId, stage: Stage, label: &'static str) -> Self {
        Self::with_log(id, stage, label, CallLog::default())
    }

    /// 创建一个向已有日志追加的记录器。
    pub fn with_log(
        id: world_domain::SystemId,
        stage: Stage,
        label: &'static str,
        log: CallLog,
    ) -> Self {
        Self {
            meta: world_domain::SystemMetaDescriptor::new(
                id,
                stage,
                &[],
                &[],
                Cadence::EVERY_TICK,
                SchemaVersion::CURRENT,
                false,
            ),
            label,
            log,
        }
    }

    /// 返回该系统写入的日志。
    pub fn log(&self) -> CallLog {
        CallLog::clone(&self.log)
    }
}

impl world_sim::System for RecorderSystem {
    fn meta(&self) -> &world_domain::SystemMetaDescriptor {
        &self.meta
    }

    fn run(
        &self,
        _cx: &world_sim::SystemContext<'_>,
        _out: &mut world_sim::ChangeSet,
    ) -> Result<(), world_sim::SystemError> {
        self.log.borrow_mut().push(self.label.to_owned());
        Ok(())
    }
}

/// 一个带有固定描述符、从不改变任何东西的测试系统。
pub struct FixedSystem {
    meta: world_domain::SystemMetaDescriptor,
}

impl FixedSystem {
    /// 包装任意描述符，无论多么无效。
    pub fn new(meta: world_domain::SystemMetaDescriptor) -> Self {
        Self { meta }
    }

    /// 由其调度相关的部分构建一个描述符。
    ///
    /// 其存在是为了让 registry 测试能够声明系统读写的 lens 以及
    /// 它是否声称并行安全，而无需重复整个构造函数。
    pub fn with_lenses(
        id: world_domain::SystemId,
        stage: Stage,
        reads: &'static [world_domain::StateLens],
        writes: &'static [world_domain::StateLens],
        parallel_safe: bool,
    ) -> Self {
        Self::new(world_domain::SystemMetaDescriptor::new(
            id,
            stage,
            reads,
            writes,
            Cadence::EVERY_TICK,
            SchemaVersion::CURRENT,
            parallel_safe,
        ))
    }
}

impl world_sim::System for FixedSystem {
    fn meta(&self) -> &world_domain::SystemMetaDescriptor {
        &self.meta
    }

    fn run(
        &self,
        _cx: &world_sim::SystemContext<'_>,
        _out: &mut world_sim::ChangeSet,
    ) -> Result<(), world_sim::SystemError> {
        Ok(())
    }
}

/// batch-1 系统再加一个额外的系统。
pub fn with_extra(extra: Box<dyn world_sim::System>) -> Vec<Box<dyn world_sim::System>> {
    let mut systems = all_systems();
    systems.push(extra);
    systems
}
