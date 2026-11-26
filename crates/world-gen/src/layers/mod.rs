//! The seven generation layers, L0 through L6, in pipeline order.
//!
//! Each layer owns its output type. That is the whole point of one module per
//! layer: an implementer of L2..L6 adds fields to *their* struct, and
//! [`crate::output::WorldOutput`] picks them up by re-using the `pub struct`
//! without edits. Nothing in this module names a layer's fields.
//!
//! # Determinism: RNG keys are allocated, never allocated on the fly
//!
//! Every draw comes from [`world_rng::RngKey`] with the frozen six-tuple
//! `(world_seed, system_id, entity_id, tick, purpose, draw_index)`. The
//! allocations this crate makes are pinned below and must not change without a
//! [`crate::version`] bump, because they *are* the world:
//!
//! | layer | entity (`EntityKind`, counter) | purpose(s) |
//! |-------|-------------------------------|------------|
//! | L0 [`Layer::MetaPhysics`] | `Universe`, `1` | [`Purpose::Fate`] |
//! | L1 [`Layer::Celestial`] | `Star`, `1` and `Planet`, `i+1` | [`Purpose::Terrain`], [`Purpose::Name`] |
//! | L2 [`Layer::Geology`] | `Planet`, primary | [`Purpose::Terrain`] |
//! | L3 [`Layer::Climate`] | `Planet`, primary | [`Purpose::Climate`] |
//! | L4 [`Layer::Biosphere`] | `Planet`, primary | [`Purpose::Species`], [`Purpose::Biome`] |
//! | L5 [`Layer::Civilization`] | `Settlement`, `1` | [`Purpose::Settlement`], [`Purpose::Culture`], [`Purpose::Technology`] |
//! | L6 [`Layer::Narrative`] | `Universe`, `1` | [`Purpose::Narrative`], [`Purpose::Event`] |
//!
//! `tick` is always `0`: world generation happens before any tick elapses.
//!
//! # Two gaps in the kernel, recorded here
//!
//! 1. `world_rng::Purpose` is a frozen closed set of twenty values with no
//!    meta-physics or celestial variant, and adding one requires the domain owner's
//!    sign-off. L0 therefore draws with [`Purpose::Fate`] and L1 with
//!    [`Purpose::Terrain`] / [`Purpose::Name`]. The mapping above is the
//!    substitute registry; it is stable, but it is an approximation.
//! 2. `world_domain` has no registry of `system_id` values. This crate claims
//!    `SYSTEM_WORLD_GENERATION` and `SYSTEM_WORLD_SEEDS` for itself; a second
//!    crate must not reuse those numbers.

use world_domain::{EntityId, EntityKind};
use world_rng::{Purpose, RngError, RngKey, RngStream};

use crate::config::WorldSeed;
use crate::error::GenError;
use crate::types::Layer;

pub mod biosphere;
pub mod celestial;
pub mod civilization;
pub mod climate;
pub mod geology;
pub mod meta;
pub mod narrative;
pub mod planet;

pub use biosphere::Biosphere;
pub use celestial::CelestialSystem;
pub use civilization::Civilization;
pub use climate::Climate;
pub use geology::Geology;
pub use meta::MetaPhysics;
pub use narrative::Narrative;
pub use planet::{PlanetClass, PlanetLod, PlanetRecord, PlanetSummary};

/// The `system_id` this crate uses for world generation draws.
///
/// Claimed by `world-gen`; see the module docs.
pub(crate) const SYSTEM_WORLD_GENERATION: u16 = 1;

/// The `system_id` this crate uses for seed derivation draws.
///
/// Claimed by `world-gen`; see the module docs.
pub(crate) const SYSTEM_WORLD_SEEDS: u16 = 2;

/// `tick` for every world-generation draw: generation happens before tick 0.
pub(crate) const GENERATION_TICK: u64 = 0;

/// Counter of the single `Universe` entity used by L0 and L6.
const UNIVERSE_COUNTER: u128 = 1;

/// Counter of the single `Star` entity used by L1.
const STAR_COUNTER: u128 = 1;

/// The `Universe` entity that L0 (and L6) draw from.
pub(crate) fn universe_entity() -> EntityId {
    // `1` is inside the counter range by construction, so this cannot fail.
    EntityId::from_parts(EntityKind::Universe, UNIVERSE_COUNTER)
        .expect("counter 1 is a valid EntityId counter")
}

/// The `Star` entity that L1 draws system-wide values from.
pub(crate) fn star_entity() -> EntityId {
    EntityId::from_parts(EntityKind::Star, STAR_COUNTER)
        .expect("counter 1 is a valid EntityId counter")
}

/// The `Planet` entity for the planet at orbital position `index` (0-based).
pub(crate) fn planet_entity(index: usize) -> EntityId {
    let counter = index as u128 + 1;
    EntityId::from_parts(EntityKind::Planet, counter)
        .expect("counter index+1 is a valid EntityId counter for any reachable index")
}

/// Builds the RNG key for one draw stream.
///
/// Infallible: [`world_rng::RngKey::from_parts`] takes the complete six-tuple and
/// rejects nothing (a seed of `0` is prevented upstream by [`WorldSeed`]).
pub(crate) fn layer_key(seed: u64, entity: EntityId, purpose: Purpose, draw_index: u32) -> RngKey {
    RngKey::from_parts(
        seed,
        SYSTEM_WORLD_GENERATION,
        entity.raw(),
        GENERATION_TICK,
        purpose,
        draw_index,
    )
}

/// A layer's cursor over its own RNG stream.
///
/// Wraps [`RngStream`] so layer code reads as physics (`gravity = 1.0 + draws.unit()? * 0.5`)
/// instead of error plumbing. All arithmetic is `f64` inside the generator; values
/// are quantised to [`crate::types::Fixed`] exactly once, when the layer stores
/// them.
pub(crate) struct Draws {
    stream: RngStream,
    layer: Layer,
}

impl Draws {
    /// Opens the stream for `(seed, entity, purpose)` in `layer`.
    ///
    /// Infallible; the layer only starts failing when a draw is taken (see
    /// [`Self::unit`]).
    pub(crate) fn open(seed: WorldSeed, entity: EntityId, purpose: Purpose, layer: Layer) -> Self {
        let key = layer_key(seed.get(), entity, purpose, 0);
        Self {
            stream: RngStream::new(key),
            layer,
        }
    }

    /// Attributes an RNG failure to this stream's layer.
    fn fail(&self, source: RngError) -> GenError {
        GenError::Rng { source }.in_layer(self.layer)
    }

    /// A uniform value in `[0, 1)`.
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`] when the stream is exhausted (2^32 draws; a layer that
    /// reaches this is looping, not generating).
    pub(crate) fn unit(&mut self) -> Result<f64, GenError> {
        let draw = self
            .stream
            .next_f32_unit()
            .map_err(|error| self.fail(error))?;
        Ok(f64::from(draw))
    }

    /// `true` with probability `probability` (`<= 0` never, `>= 1` always).
    ///
    /// Consumes exactly one draw so the stream position does not depend on the
    /// branch taken.
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`] when the stream is exhausted.
    pub(crate) fn chance(&mut self, probability: f64) -> Result<bool, GenError> {
        let draw = self.unit()?;
        Ok(draw < probability)
    }

    /// A uniform integer in `0..bound`.
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`] when `bound == 0` or the stream is exhausted.
    pub(crate) fn below(&mut self, bound: u32) -> Result<u32, GenError> {
        let draw = self
            .stream
            .next_u32_below(bound)
            .map_err(|error| self.fail(error))?;
        Ok(draw)
    }
}
