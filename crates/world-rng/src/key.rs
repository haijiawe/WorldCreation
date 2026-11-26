//! The frozen RNG key and its derivation into a Philox base block.
//!
//! # The frozen key tuple
//!
//! `docs/05-domain-runtime-contracts.md` §5.1 and `docs/01-architecture.md` §3
//! freeze the identity of a random draw as
//!
//! ```text
//! key = (world_seed, system_id, entity_id, tick, purpose_id, draw_index)
//! ```
//!
//! There is deliberately **no** API in this crate that takes a bare seed and
//! derives values from the order in which calls happen. A draw is always a pure
//! function of the whole tuple, so:
//!
//! * replaying a command log replays the same values regardless of how systems
//!   were scheduled, split across threads or reordered;
//! * two systems cannot accidentally share a stream, because `system_id` is part
//!   of the key and `purpose_id` is a registered [`Purpose`];
//! * inserting a new draw in the middle of an existing system does not shift the
//!   values seen by any other draw, because positions are explicit
//!   `draw_index` values rather than a cursor shared by everything.
//!
//! # Derivation
//!
//! The six components are folded into a 128-bit *base block* with two
//! [`philox::philox4x32_10`] calls, then each draw expands the base block with
//! one more call (see [`crate::draws`]):
//!
//! ```text
//! entity_hash = Philox4x32-10( entity_id[0..4],  key = world_seed[0..2] )
//! base        = Philox4x32-10( entity_hash[0],
//!                              entity_hash[1] ^ system_id,
//!                              entity_hash[2] ^ purpose_id,
//!                              entity_hash[3],   key = tick[0..2] )
//! ```
//!
//! **Why this is safe to freeze:**
//!
//! * For a fixed key, `Philox4x32-10` is a permutation of the 128-bit block
//!   space (its round function is invertible). Therefore distinct `entity_id`
//!   values always produce distinct `entity_hash` values for the same seed, and
//!   distinct `(entity_id, system_id, purpose_id)` triples always produce
//!   distinct counters for the second call — that part is a theorem, not a
//!   statistical claim.
//! * `system_id` and `purpose_id` are xor-ed into *different* lanes of the
//!   second counter, so two different systems in the same world, and two
//!   different purposes for the same entity, can never alias by cancelling each
//!   other out.
//! * Separating `tick` into the second call's key means each tick is a different
//!   permutation of the same base space. Distinctness across ticks rests on
//!   Philox behaving as a family of independent random permutations — the same
//!   standard assumption under which the block function itself is trusted.
//!
//! Every one of these components is required. There is no `RngKey::from_seed`.

use crate::error::RngError;
use crate::philox;
use crate::purpose::Purpose;

/// Fixed 64-bit domain tag passed as the block key for per-draw expansion.
///
/// It is not derived from any key component; it merely separates "expansion of
/// a base block" from the two derivation calls above, which use the world seed
/// and the tick as keys. Changing this constant changes every value this crate
/// ever produces, so it is frozen together with the algorithm choice.
///
/// The values are the Random123 `Philox4x32` key-increment constants, reused
/// here purely as a recognisable, documented domain separator. The round-key
/// schedule inside the block function is internal and does not read this
/// constant.
pub const DRAW_DOMAIN_KEY: [u32; 2] = [philox::W0, philox::W1];

/// Marker type-state: this component of the key has not been supplied yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Unset;

/// Marker type-state: this component of the key has been supplied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Set<T>(T);

/// Builds an [`RngKey`] one component at a time.
///
/// `build` only exists once every component has been supplied, so "forgot to
/// pass the tick" is a compile error rather than a silently defaulted value.
///
/// ```
/// use world_rng::{Purpose, RngKey};
///
/// let key = RngKey::builder()
///     .world_seed(0x5EED)
///     .system_id(7)
///     .entity_id(42)
///     .tick(1_000)
///     .purpose(Purpose::Species)
///     .draw_index(0)
///     .build();
/// assert_eq!(key.purpose(), Purpose::Species);
/// assert_eq!(key.world_seed(), 0x5EED);
/// ```
///
/// There is intentionally no way to construct a key from a seed alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RngKeyBuilder<Seed, Sys, Ent, Tk, Purp, Idx> {
    world_seed: Seed,
    system_id: Sys,
    entity_id: Ent,
    tick: Tk,
    purpose: Purp,
    draw_index: Idx,
}

impl<Seed, Sys, Ent, Tk, Purp, Idx> RngKeyBuilder<Seed, Sys, Ent, Tk, Purp, Idx> {
    /// Sets the `world_seed` component.
    pub fn world_seed(self, world_seed: u64) -> RngKeyBuilder<Set<u64>, Sys, Ent, Tk, Purp, Idx> {
        RngKeyBuilder {
            world_seed: Set(world_seed),
            system_id: self.system_id,
            entity_id: self.entity_id,
            tick: self.tick,
            purpose: self.purpose,
            draw_index: self.draw_index,
        }
    }

    /// Sets the `system_id` component (which simulation system owns the draw).
    pub fn system_id(self, system_id: u16) -> RngKeyBuilder<Seed, Set<u16>, Ent, Tk, Purp, Idx> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: Set(system_id),
            entity_id: self.entity_id,
            tick: self.tick,
            purpose: self.purpose,
            draw_index: self.draw_index,
        }
    }

    /// Sets the `entity_id` component (the being, creature, place or record).
    pub fn entity_id(self, entity_id: u128) -> RngKeyBuilder<Seed, Sys, Set<u128>, Tk, Purp, Idx> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: self.system_id,
            entity_id: Set(entity_id),
            tick: self.tick,
            purpose: self.purpose,
            draw_index: self.draw_index,
        }
    }

    /// Sets the `tick` component (the integer logical time of the draw).
    pub fn tick(self, tick: u64) -> RngKeyBuilder<Seed, Sys, Ent, Set<u64>, Purp, Idx> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: self.system_id,
            entity_id: self.entity_id,
            tick: Set(tick),
            purpose: self.purpose,
            draw_index: self.draw_index,
        }
    }

    /// Sets the `purpose_id` component via the registered [`Purpose`] enum.
    pub fn purpose(self, purpose: Purpose) -> RngKeyBuilder<Seed, Sys, Ent, Tk, Set<Purpose>, Idx> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: self.system_id,
            entity_id: self.entity_id,
            tick: self.tick,
            purpose: Set(purpose),
            draw_index: self.draw_index,
        }
    }

    /// Sets the `draw_index` component (position within one `(tick, purpose)`
    /// stream, starting at 0).
    pub fn draw_index(self, draw_index: u32) -> RngKeyBuilder<Seed, Sys, Ent, Tk, Purp, Set<u32>> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: self.system_id,
            entity_id: self.entity_id,
            tick: self.tick,
            purpose: self.purpose,
            draw_index: Set(draw_index),
        }
    }
}

impl RngKeyBuilder<Unset, Unset, Unset, Unset, Unset, Unset> {
    /// The empty builder; reachable through [`RngKey::builder`].
    const fn empty() -> Self {
        RngKeyBuilder {
            world_seed: Unset,
            system_id: Unset,
            entity_id: Unset,
            tick: Unset,
            purpose: Unset,
            draw_index: Unset,
        }
    }
}

impl RngKeyBuilder<Set<u64>, Set<u16>, Set<u128>, Set<u64>, Set<Purpose>, Set<u32>> {
    /// Finishes the key. Available only when all six components are present.
    pub fn build(self) -> RngKey {
        RngKey::from_parts(
            self.world_seed.0,
            self.system_id.0,
            self.entity_id.0,
            self.tick.0,
            self.purpose.0,
            self.draw_index.0,
        )
    }
}

/// A fully specified, frozen random-draw key.
///
/// Construction requires all six components (via [`RngKey::builder`] or
/// [`RngKey::from_parts`]); the precomputed Philox base block is cached so a
/// draw costs one block-function call rather than three.
///
/// The type is `Copy`, 64 bytes, and cheap to pass by value. Two keys are equal
/// exactly when all six components are equal.
///
/// 64 bytes is the compiler layout of the seven fields, not a guess:
/// the `u128` field forces 16-byte alignment, so `world_seed` (8) +
/// `system_id` (2) + 6 bytes of padding + `entity_id` (16) + `tick` (8) +
/// `purpose` (2, `#[repr(u16)]`) + 2 bytes of padding + `draw_index` (4) +
/// `base` (4 × u32 = 16) = 64. The pinned test below keeps it from drifting.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct RngKey {
    world_seed: u64,
    system_id: u16,
    entity_id: u128,
    tick: u64,
    purpose: Purpose,
    draw_index: u32,
    base: [u32; 4],
}

impl RngKey {
    /// Starts building a key. Every component must be supplied before
    /// [`RngKeyBuilder::build`] type-checks.
    #[allow(clippy::new_without_default)]
    pub const fn builder() -> RngKeyBuilder<Unset, Unset, Unset, Unset, Unset, Unset> {
        RngKeyBuilder::empty()
    }

    /// Builds a key from all six frozen components.
    ///
    /// This is the only infallible constructor, and it takes the complete
    /// tuple: there is no seed-only shortcut, and no component is defaulted.
    pub fn from_parts(
        world_seed: u64,
        system_id: u16,
        entity_id: u128,
        tick: u64,
        purpose: Purpose,
        draw_index: u32,
    ) -> RngKey {
        let base = derive_base(world_seed, system_id, entity_id, tick, purpose);
        RngKey {
            world_seed,
            system_id,
            entity_id,
            tick,
            purpose,
            draw_index,
            base,
        }
    }

    /// The world seed this key belongs to.
    #[inline]
    pub const fn world_seed(self) -> u64 {
        self.world_seed
    }

    /// The owning simulation system id.
    #[inline]
    pub const fn system_id(self) -> u16 {
        self.system_id
    }

    /// The entity (being, creature, place or record) id.
    #[inline]
    pub const fn entity_id(self) -> u128 {
        self.entity_id
    }

    /// The integer logical tick of this draw.
    #[inline]
    pub const fn tick(self) -> u64 {
        self.tick
    }

    /// The registered purpose of this draw.
    #[inline]
    pub const fn purpose(self) -> Purpose {
        self.purpose
    }

    /// The registered numeric purpose id (the raw `purpose_id` key component).
    #[inline]
    pub const fn purpose_id(self) -> u16 {
        self.purpose.id()
    }

    /// The position of this draw within its `(tick, purpose)` stream.
    #[inline]
    pub const fn draw_index(self) -> u32 {
        self.draw_index
    }

    /// The cached 128-bit Philox base block for this key's identity.
    ///
    /// Exposed for auditing and golden tests. The base block depends on every
    /// key component *except* `draw_index`; changing `draw_index` alone never
    /// changes it.
    #[inline]
    pub const fn base_block(self) -> [u32; 4] {
        self.base
    }

    /// The same key at a different `draw_index`.
    ///
    /// Cheap: the base block is shared, so this does not redo the derivation.
    /// Use this to jump within a stream without replaying earlier draws.
    #[inline]
    pub const fn with_draw_index(mut self, draw_index: u32) -> RngKey {
        self.draw_index = draw_index;
        self
    }

    /// The same key in a different world.
    ///
    /// Not cheap relative to [`RngKey::with_draw_index`]: the base block is
    /// re-derived, because `world_seed` keys the first derivation call.
    pub fn with_world_seed(self, world_seed: u64) -> RngKey {
        RngKey::from_parts(
            world_seed,
            self.system_id,
            self.entity_id,
            self.tick,
            self.purpose,
            self.draw_index,
        )
    }

    /// The same key owned by a different simulation system.
    pub fn with_system_id(self, system_id: u16) -> RngKey {
        RngKey::from_parts(
            self.world_seed,
            system_id,
            self.entity_id,
            self.tick,
            self.purpose,
            self.draw_index,
        )
    }

    /// The same key for a different entity.
    pub fn with_entity_id(self, entity_id: u128) -> RngKey {
        RngKey::from_parts(
            self.world_seed,
            self.system_id,
            entity_id,
            self.tick,
            self.purpose,
            self.draw_index,
        )
    }

    /// The same key at a different tick.
    pub fn with_tick(self, tick: u64) -> RngKey {
        RngKey::from_parts(
            self.world_seed,
            self.system_id,
            self.entity_id,
            tick,
            self.purpose,
            self.draw_index,
        )
    }

    /// The same key for a different purpose.
    pub fn with_purpose(self, purpose: Purpose) -> RngKey {
        RngKey::from_parts(
            self.world_seed,
            self.system_id,
            self.entity_id,
            self.tick,
            purpose,
            self.draw_index,
        )
    }

    /// The key for the immediately following draw in the same stream.
    ///
    /// Returns [`RngError::StreamExhausted`] when `draw_index` is already
    /// `u32::MAX`; it never wraps (wrapping would replay a value).
    pub const fn next_draw_index(self) -> Result<RngKey, RngError> {
        match self.draw_index.checked_add(1) {
            Some(next) => Ok(self.with_draw_index(next)),
            None => Err(RngError::StreamExhausted),
        }
    }
}

/// Folds the five identity components of the key into a 128-bit base block.
///
/// See the module documentation for the exact schedule and its injectivity
/// argument.
fn derive_base(
    world_seed: u64,
    system_id: u16,
    entity_id: u128,
    tick: u64,
    purpose: Purpose,
) -> [u32; 4] {
    let seed_key = [world_seed as u32, (world_seed >> 32) as u32];
    let entity_counter = [
        entity_id as u32,
        (entity_id >> 32) as u32,
        (entity_id >> 64) as u32,
        (entity_id >> 96) as u32,
    ];
    let entity_hash = philox::philox4x32_10(entity_counter, seed_key);

    // `system_id` and `purpose_id` go into different lanes so that they cannot
    // cancel: `(sys, purpose)` is encoded injectively.
    let context_counter = [
        entity_hash[0],
        entity_hash[1] ^ u32::from(system_id),
        entity_hash[2] ^ u32::from(purpose.id()),
        entity_hash[3],
    ];
    let tick_key = [tick as u32, (tick >> 32) as u32];
    philox::philox4x32_10(context_counter, tick_key)
}

#[cfg(test)]
mod tests {
    use super::RngKey;

    /// The key is copied on every draw, so its layout is part of the hot path's cost.
    /// Pinning the size makes a new field (or a widened component) a visible, tested
    /// change rather than a silent per-draw regression.
    #[test]
    fn the_key_stays_64_bytes_and_16_byte_aligned() {
        // 8 (u64) + 2 (u16) + 6 pad + 16 (u128) + 8 (u64) + 2 (u16) + 2 pad + 4 (u32) + 16 ([u32; 4]).
        assert_eq!(core::mem::size_of::<RngKey>(), 64);
        // The 16-byte alignment comes from `entity_id: u128`; it is what forces the 6-byte
        // pad after `system_id` and the 2-byte pad after `purpose`.
        assert_eq!(core::mem::align_of::<RngKey>(), 16);
    }
}
