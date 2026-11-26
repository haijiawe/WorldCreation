//! The system seam: what a simulation system may observe and what it may emit.
//!
//! A system is a pure function of the state it is handed. It gets an immutable
//! [`SystemContext`] — the world state, the current tick, the events already committed
//! this tick, and an [`RngScope`] that can only draw streams keyed to its own
//! [`SystemId`] — and writes its intentions into a [`crate::change::ChangeSet`].
//!
//! The scope deliberately exposes no clock, no environment, no filesystem and no other
//! system's randomness: a system's only inputs are `world_seed`, its own id, the entity
//! it is reasoning about, the tick, and the purpose.

use core::marker::PhantomData;

use world_domain::{EntityId, EventEnvelope, SystemId, SystemMetaDescriptor, Tick};
use world_rng::{Purpose, RngKey, RngStream};

use crate::change::ChangeSet;
use crate::error::SystemError;
use crate::state::WorldState;

/// One simulation stage implementation.
///
/// Implementors are registered in a [`crate::registry::SystemRegistry`], which sorts them
/// by stage and id. `run` is called with `&self`, so a system may share immutable
/// configuration but must keep no per-tick mutable cache of its own.
pub trait System {
    /// Static description of the system: id, stage, declared lenses, cadence, version.
    fn meta(&self) -> &SystemMetaDescriptor;

    /// Plans this tick's changes.
    ///
    /// Implementations must not mutate anything outside `out`; the kernel provides no
    /// mutable access to the world. Returning an error aborts the whole tick.
    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError>;
}

/// Everything a system may read during one tick.
pub struct SystemContext<'a> {
    /// The world as committed so far this tick.
    ///
    /// Systems run in commit order, so a later system sees the changes an earlier one
    /// already landed. A system never sees its own pending [`ChangeSet`].
    pub state: &'a WorldState,
    /// The tick being simulated.
    pub tick: Tick,
    /// Random streams keyed to this system, this tick and the entities it names.
    pub rng: RngScope<'a>,
    /// Events committed earlier in this same tick, in ascending sequence order.
    pub events: &'a [EventEnvelope],
}

/// A system's private view of deterministic randomness.
///
/// The scope is derived from the world seed and the system id, so two systems can never
/// draw the same stream, and a system cannot reach a stream belonging to another system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RngScope<'a> {
    world_seed: u64,
    system_id: SystemId,
    tick: Tick,
    marker: PhantomData<&'a ()>,
}

impl<'a> RngScope<'a> {
    /// Creates a scope for one system at one tick.
    ///
    /// Only the kernel constructs scopes; systems receive one through
    /// [`SystemContext`].
    #[must_use]
    pub const fn new(world_seed: u64, system_id: SystemId, tick: Tick) -> Self {
        Self {
            world_seed,
            system_id,
            tick,
            marker: PhantomData,
        }
    }

    /// The world seed every stream of this scope derives from.
    #[must_use]
    pub const fn world_seed(&self) -> u64 {
        self.world_seed
    }

    /// The system this scope belongs to.
    #[must_use]
    pub const fn system_id(&self) -> SystemId {
        self.system_id
    }

    /// The tick this scope belongs to.
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// Opens the stream for `(entity, purpose)` at draw index `0`.
    ///
    /// The key is exactly
    /// `(world_seed, system_id, entity.raw(), tick.get(), purpose, 0)`, so the same six
    /// inputs always produce the same stream, and two different purposes never share one.
    #[must_use]
    pub fn stream(&self, entity: EntityId, purpose: Purpose) -> RngStream {
        RngStream::new(RngKey::from_parts(
            self.world_seed,
            self.system_id.get(),
            entity.raw(),
            self.tick.get(),
            purpose,
            0,
        ))
    }
}
