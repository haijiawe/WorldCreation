//! The natural layer: geography, climate, environment, ecology, predation, hazards and races.
//!
//! The natural layer is the slow physical and biological substrate the society systems read
//! but do not own. It is deliberately *state-light*: nothing here adds a field to
//! [`crate::state::WorldState`], so the snapshot schema version does not move. Instead the
//! layer keeps two kinds of fact:
//!
//! * **standing values** that already exist in the state — species biomass
//!   ([`crate::state::Ecology::biomass`]), region and location carrying capacity, food stock
//!   and being location;
//! * **history** in the event log — `nature.*` events carrying fixed-width little-endian
//!   payloads. Derived activity (degradation level, disaster phase, territory claims,
//!   migration and hybrid records, individual observation) is folded from that log on every
//!   read.
//!
//! Folding has two consequences the tests lean on:
//!
//! * *traceability*: a migration or hybrid record is not a copy of history, it is history;
//! * *idempotency*: "is a disaster already running here" is a question about the log, so a
//!   second trigger inside the same window has one correct answer.
//!
//! The fold scans only the newest [`EVENT_SCAN_WINDOW`] events, which bounds per-tick cost at
//! O(window) regardless of how long the world has been running. The bound is a documented
//! deviation: a nature fact older than the window is treated as aged out.
//!
//! # Determinism
//!
//! Every random decision goes through [`crate::system::SystemContext::rng`], keyed by the
//! system id, entity and tick; the folds never consult a random source. All values are
//! integers or fixed-point units from [`world_domain`]; no float enters the state.

pub mod climate;
pub mod ecology;
pub mod environment;
pub mod geography;
pub mod hazard;
pub mod individuals;
pub mod predation;
pub mod race;
pub mod resource_sync;

use world_domain::calendar::WorldClock;
use world_domain::{EntityId, EventEnvelope, Payload, Tick};

use crate::state::WorldState;

/// How many of the newest events the derived-state folds look at.
///
/// The window is what keeps a fold O(1) in the length of the log. Nature facts older than
/// the window are treated as aged out (degradation heals back towards zero, a disaster past
/// its recovery window is no longer reported as running).
pub const EVENT_SCAN_WINDOW: usize = 512;

/// One hundred percent in basis points, the scale every ratio in this module is expressed on.
///
/// Weather weights, catch chances, migration pressure and degradation allowances all divide by
/// this, so a reader never has to wonder which scale a number is on.
pub const FULL_SCALE_BP: i32 = 10_000;

/// `nature.weather.extreme` — an extreme weather day over one region.
pub const EVENT_KIND_WEATHER_EXTREME: &str = "nature.weather.extreme";

/// `nature.environment.degrade` — the environment of one region degraded.
pub const EVENT_KIND_ENVIRONMENT_DEGRADE: &str = "nature.environment.degrade";

/// `nature.environment.recover` — the environment of one region recovered by one step.
pub const EVENT_KIND_ENVIRONMENT_RECOVER: &str = "nature.environment.recover";

/// `nature.disaster.start` — a disaster started over one region.
pub const EVENT_KIND_DISASTER_START: &str = "nature.disaster.start";

/// `nature.disaster.recovered` — a disaster finished recovering.
pub const EVENT_KIND_DISASTER_RECOVERED: &str = "nature.disaster.recovered";

/// `nature.plague.start` — a plague started in one region.
pub const EVENT_KIND_PLAGUE_START: &str = "nature.plague.start";

/// `nature.plague.recovered` — a plague burned out.
pub const EVENT_KIND_PLAGUE_RECOVERED: &str = "nature.plague.recovered";

/// `nature.predation` — a predator species took biomass from a prey species.
pub const EVENT_KIND_PREDATION: &str = "nature.predation";

/// `nature.herbivory` — a herbivore species took biomass from a producer species.
pub const EVENT_KIND_HERBIVORY: &str = "nature.herbivory";

/// `nature.species.born` — a species split off a parent species.
pub const EVENT_KIND_BIRTH: &str = "nature.species.born";

/// `nature.species.hybrid` — two parent species produced a hybrid species.
pub const EVENT_KIND_HYBRID: &str = "nature.species.hybrid";

/// `nature.population.migration` — beings moved between adjacent regions.
pub const EVENT_KIND_MIGRATION: &str = "nature.population.migration";

/// `nature.territory.claim` — a faction claimed a region.
pub const EVENT_KIND_TERRITORY_CLAIM: &str = "nature.territory.claim";

/// Returns `true` when the natural layer may act on this world.
///
/// The gate is the primary planet: a world that has been generated has one, and a world that
/// has not is still a bag of numbers that the natural layer must not invent history for. The
/// second clause is a guard for partially built states (a planet id with no geography).
///
/// This is what keeps the natural layer invisible to every fixture that has no planet: the
/// systems return `Ok(())` without producing a single mutation, so event counts and hashes of
/// pre-existing tests are untouched.
#[must_use]
pub fn layer_active(state: &WorldState) -> bool {
    state.physical.primary_planet.is_some() && !state.physical.regions.is_empty()
}

/// The world day index a tick falls in, counting from tick zero.
///
/// Returns `None` for a clock whose `day_length_ticks` is zero: such a clock cannot be
/// divided and is a domain error the caller must report rather than paper over.
#[must_use]
pub fn day_index(clock: &WorldClock, tick: Tick) -> Option<u64> {
    if clock.day_length_ticks == 0 {
        return None;
    }
    Some(tick.get() / u64::from(clock.day_length_ticks))
}

/// Returns `true` when `tick` is the first tick of a world day.
#[must_use]
pub fn is_day_start(clock: &WorldClock, tick: Tick) -> bool {
    if clock.day_length_ticks == 0 {
        return false;
    }
    tick.get().is_multiple_of(u64::from(clock.day_length_ticks))
}

/// The season index (`0..4`, spring first) a tick falls in.
///
/// Returns `None` when the clock cannot represent the tick; the caller reports that rather
/// than guessing a season.
#[must_use]
pub fn season_of_tick(clock: &WorldClock, tick: Tick) -> Option<usize> {
    let local = clock.tick_to_local_datetime(tick).ok()?;
    Some(crate::economy::season_of(
        local.day_of_year,
        clock.days_per_year,
    ))
}

/// The local hour (`0..24`) a tick falls in, or `0` when the clock cannot represent it.
#[must_use]
pub fn hour_of_tick(clock: &WorldClock, tick: Tick) -> u8 {
    clock
        .tick_to_local_datetime(tick)
        .map_or(0, |local| local.hour)
}

/// The most recent nature events, newest first, capped at [`EVENT_SCAN_WINDOW`].
///
/// The folds below all start here. Newest-first is what makes the "has this already
/// happened" questions cheap: the answer is usually in the newest few events.
pub fn recent_events(state: &WorldState) -> impl Iterator<Item = &EventEnvelope> {
    state.narrative.events.iter().rev().take(EVENT_SCAN_WINDOW)
}

/// Iterates the newest events of one kind, newest first.
pub fn recent_events_of<'a>(
    state: &'a WorldState,
    kind: &'a str,
) -> impl Iterator<Item = &'a EventEnvelope> + 'a {
    recent_events(state).filter(move |event| event.kind().as_str() == kind)
}

/// Reads fixed-width little-endian fields out of a nature event payload.
///
/// The encoding is the one the producing system wrote with `extend_from_slice`; every reader
/// is total (returns `None` on a short payload) so a hand-edited or stranger's event of the
/// same kind can never panic a fold.
#[derive(Clone, Copy, Debug)]
pub struct PayloadReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> PayloadReader<'a> {
    /// Starts reading a payload from its first byte.
    ///
    /// Not a `const fn`: framing the byte slice is a runtime borrow, and the constant-time part
    /// of this reader is the field-by-field cursor below, not its construction.
    #[must_use]
    pub fn new(payload: &'a Payload) -> Self {
        Self {
            bytes: payload.as_bytes(),
            at: 0,
        }
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.at.checked_add(N)?;
        let slice = self.bytes.get(self.at..end)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        self.at = end;
        Some(out)
    }

    /// Reads one byte.
    pub fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|bytes| bytes[0])
    }

    /// Reads an unsigned 32-bit integer.
    pub fn u32(&mut self) -> Option<u32> {
        self.take::<4>().map(u32::from_le_bytes)
    }

    /// Reads an unsigned 64-bit integer.
    pub fn u64(&mut self) -> Option<u64> {
        self.take::<8>().map(u64::from_le_bytes)
    }

    /// Reads an unsigned 128-bit integer.
    pub fn u128(&mut self) -> Option<u128> {
        self.take::<16>().map(u128::from_le_bytes)
    }

    /// Reads a signed 32-bit integer.
    pub fn i32(&mut self) -> Option<i32> {
        self.take::<4>().map(i32::from_le_bytes)
    }

    /// Reads a signed 64-bit integer.
    pub fn i64(&mut self) -> Option<i64> {
        self.take::<8>().map(i64::from_le_bytes)
    }

    /// Returns `true` when every byte of the payload has been read.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.at == self.bytes.len()
    }
}

/// Reads an [`EntityId`] out of a payload.
pub fn payload_entity(reader: &mut PayloadReader<'_>) -> Option<EntityId> {
    let raw = reader.u128()?;
    EntityId::from_raw(raw).ok()
}
