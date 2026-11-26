//! Shared fixture for the world-sim integration tests.
//!
//! One small but *active* world: two regions, four locations, two species and six beings.
//! The numbers are chosen so that every batch-1 system has something to do within a few
//! ticks — some beings are starving next to food, some are starving next to nothing, some
//! are already full — which is what makes the "remove one system, the hash changes" test
//! meaningful.
//!
//! The clock is the crate default (24 ticks per day, one tick per hour), so a local day
//! boundary falls on every tick that is a multiple of 24.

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

/// Number of beings in the fixture world.
pub const BEING_COUNT: usize = 6;

/// The identifiers the fixture builds, in a stable order.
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

/// Locations in build order: three hold food at the start, two are empty.
pub fn locations() -> [EntityId; 4] {
    [
        entity(EntityKind::Location, 1),
        entity(EntityKind::Location, 2),
        entity(EntityKind::Location, 3),
        entity(EntityKind::Location, 4),
    ]
}

/// Beings in build order.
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

/// The being at `index` of [`beings`].
///
/// Panics when the index is past [`BEING_COUNT`]: the fixture's shape is part of the test
/// premise, so a bad index is a broken test rather than a world state to handle.
pub fn being_id(index: usize) -> EntityId {
    beings()[index]
}

/// Builds the fixture world at `Tick::ZERO` for the given world seed.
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
    // `Society::intent_of`. The fixture gives every being `Move`, which is exactly the behaviour
    // this world was designed around: a hungry being in an empty location walks to food. A
    // fixture of `Idle` beings would make the movement system a no-op and the load-bearing test
    // meaningless, so the intent is part of the fixture on purpose.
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

/// All six batch-1 systems, in registration order.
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

/// The full registry.
pub fn registry() -> SystemRegistry {
    SystemRegistry::new(all_systems()).expect("the batch-1 system set is valid")
}

/// The registry without the system owning `id`.
pub fn registry_without(id: world_domain::SystemId) -> SystemRegistry {
    let systems: Vec<Box<dyn world_sim::System>> = all_systems()
        .into_iter()
        .filter(|system| system.meta().id != id)
        .collect();
    SystemRegistry::new(systems).expect("the reduced registry is valid")
}

/// Advances the world `ticks` times, panicking on the first failure.
pub fn run_ticks(state: &mut WorldState, registry: &SystemRegistry, ticks: u32) {
    for _ in 0..ticks {
        world_sim::advance_once(state, registry).expect("a tick succeeds");
    }
}

/// Reads the hunger of `id`, panicking when the being is missing.
pub fn hunger(state: &WorldState, id: EntityId) -> i32 {
    state
        .society
        .beings
        .get(&id)
        .expect("the fixture being exists")
        .hunger
        .get()
}

/// Reads the food stock of a location.
pub fn food(state: &WorldState, id: EntityId) -> i64 {
    state
        .physical
        .locations
        .get(&id)
        .expect("the fixture location exists")
        .food_stock
        .get()
}

/// Reads the location of a being.
pub fn location_of(state: &WorldState, id: EntityId) -> EntityId {
    state
        .society
        .beings
        .get(&id)
        .expect("the fixture being exists")
        .location
}

/// A shared, ordered record of which systems ran.
pub type CallLog = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

/// A test system that only records that it ran.
///
/// `System::run` takes `&self`, so the log has to live behind shared interior mutability.
/// Nothing in this type is used by the library; it exists to prove ordering.
pub struct RecorderSystem {
    meta: world_domain::SystemMetaDescriptor,
    label: &'static str,
    log: CallLog,
}

impl RecorderSystem {
    /// Creates a recorder with its own fresh log.
    pub fn new(id: world_domain::SystemId, stage: Stage, label: &'static str) -> Self {
        Self::with_log(id, stage, label, CallLog::default())
    }

    /// Creates a recorder that appends to an existing log.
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

    /// Returns the log this system writes to.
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

/// A test system with a fixed descriptor that never changes anything.
pub struct FixedSystem {
    meta: world_domain::SystemMetaDescriptor,
}

impl FixedSystem {
    /// Wraps an arbitrary descriptor, however invalid.
    pub fn new(meta: world_domain::SystemMetaDescriptor) -> Self {
        Self { meta }
    }

    /// Builds a descriptor from its scheduling-relevant parts.
    ///
    /// This exists so a registry test can declare the lenses a system reads and writes and
    /// whether it claims to be parallel safe without repeating the whole constructor.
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

/// The batch-1 systems plus one extra system.
pub fn with_extra(extra: Box<dyn world_sim::System>) -> Vec<Box<dyn world_sim::System>> {
    let mut systems = all_systems();
    systems.push(extra);
    systems
}
