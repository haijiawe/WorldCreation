//! Nature, world pass: terrain capacity, weather, degradation and the standing ecosystem.
//!
//! This is the slow pass of the natural layer. It runs in [`Stage::DerivePhysical`], before
//! anything reads the physical world, and it does its work once per **world day** rather than
//! once per tick: weather, decay and growth are daily facts, and a per-tick pass would merely
//! multiply the same numbers by the day length.
//!
//! What the pass derives, in order:
//!
//! 1. **Terrain capacity** (CAP-030) — the region's carrying capacity is derived from its
//!    terrain and its present health, so terrain is a cause rather than a label.
//! 2. **Weather and degradation** (CAP-031) — one weather draw per region and day; an extreme
//!    day degrades the region, and a region that has been quiet long enough recovers.
//! 3. **Producer growth** (CAP-032) — producers grow towards the capacity they can carry,
//!    clamped by the region's health, written as absolute biomass.
//! 4. **Resource sync** (CAP-036) — the wilderness stock of each location is raised towards a
//!    target computed from capacity and producer biomass, never lowered and never accumulated.
//! 5. **Territory** (CAP-030) — a faction adjacent to its own land may claim a neighbouring
//!    region; adjacency is the gate, which is what the CAP's invariant is about.
//!
//! Every number is derived from the state and the tick; the only randomness is the weather
//! draw, which goes through the system's own [`RngScope`](crate::system::RngScope) stream. The
//! pass writes absolute values through a planning map, so a species or location is written at
//! most once per tick.

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, Grams, KindId, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::nature::{
    EVENT_KIND_DISASTER_START, EVENT_KIND_ENVIRONMENT_DEGRADE, EVENT_KIND_ENVIRONMENT_RECOVER,
    EVENT_KIND_TERRITORY_CLAIM, EVENT_KIND_WEATHER_EXTREME, climate, ecology, environment,
    geography, hazard, resource_sync,
};
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use world_rng::Purpose;

/// Identifier of the nature world pass.
pub const SYSTEM_ID: SystemId = SystemId::new(18);

/// The pass runs every tick; the daily gate inside it does the real scheduling.
pub const RUN_EVERY_TICKS: u32 = 1;

/// Cadence of the nature world pass.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// How often, in world days, a faction tries to claim a neighbouring region.
pub const CLAIM_INTERVAL_DAYS: u64 = 5;

/// Static description of the nature world pass.
///
/// It reads the clock ([`StateLens::Meta`]), the geography and the standing biomass
/// ([`StateLens::Physical`], [`StateLens::Ecology`]) and the history it folds
/// ([`StateLens::Narrative`]); it writes the same physical and ecological aggregates plus the
/// events it announces.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DerivePhysical,
    &[
        StateLens::Meta,
        StateLens::Physical,
        StateLens::Ecology,
        StateLens::Narrative,
    ],
    &[
        StateLens::Physical,
        StateLens::Ecology,
        StateLens::Narrative,
    ],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Derives the physical and ecological state of the world once per day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NatureWorldSystem;

impl NatureWorldSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for NatureWorldSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // A world with no planet has no natural layer. Returning here without a single mutation
        // is what keeps every pre-natural-layer fixture bit-for-bit unchanged.
        if !crate::nature::layer_active(cx.state) {
            return Ok(());
        }
        let clock = &cx.state.meta.clock;
        let Some(day) = crate::nature::day_index(clock, cx.tick) else {
            return Err(SystemError::Failed {
                system: SYSTEM_ID,
                detail: "the world clock has a zero day length".to_string(),
            });
        };
        let Some(season) = crate::nature::season_of_tick(clock, cx.tick) else {
            return Err(SystemError::Failed {
                system: SYSTEM_ID,
                detail: "the world clock cannot place this tick in a season".to_string(),
            });
        };
        // Everything below is a daily fact.
        if !crate::nature::is_day_start(clock, cx.tick) {
            return Ok(());
        }
        if day == 0 {
            // Day zero is the world as authored: measure it, do not rewrite it.
            return Ok(());
        }

        let regions: Vec<EntityId> = cx.state.physical.regions.keys().copied().collect();
        let mut biomass_plan: BTreeMap<EntityId, Grams> = BTreeMap::new();
        let mut capacity_plan: BTreeMap<EntityId, Grams> = BTreeMap::new();
        let mut stock_plan: BTreeMap<EntityId, Grams> = BTreeMap::new();

        // --- 1/2. Terrain capacity, weather and degradation, one region at a time. ---
        for region in &regions {
            let health = environment::region_environment(cx.state, *region);
            let output_bp = environment::output_modifier_bp(health.degradation);
            let terrain = geography::terrain(cx.state, *region);
            let derived = geography::derived_capacity(terrain, output_bp);
            let current = cx
                .state
                .physical
                .regions
                .get(region)
                .map_or(Grams::ZERO, |record| record.food_capacity);
            if derived != current {
                capacity_plan.insert(*region, derived);
            }

            // One weather draw per region and day. The roll is keyed by the region and the tick,
            // so the same day in the same region draws the same weather on every run.
            let mut stream = cx.rng.stream(*region, Purpose::Climate);
            let weather_roll = stream
                .next_u32_below(u32::from(climate::WEATHER_WEIGHT_TOTAL_BP))
                .map_err(|source| SystemError::Rng {
                    system: SYSTEM_ID,
                    source,
                })?;
            let weather = climate::pick_weather(season, weather_roll);
            let extreme_roll = stream
                .next_u32_below(u32::from(climate::WEATHER_WEIGHT_TOTAL_BP) * 4)
                .map_err(|source| SystemError::Rng {
                    system: SYSTEM_ID,
                    source,
                })?;
            let extreme = climate::extreme_weather(season, extreme_roll);
            // Ordinary extreme weather (a storm, a hail day) is recorded but does not scar the
            // land; the rarer climate extreme is what degrades it. Keeping those two triggers
            // apart is what makes the quiet month that recovery needs actually reachable.
            let mut degraded = false;
            if let Some(extreme) = extreme {
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_WEATHER_EXTREME)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(weather_payload(extreme.code(), day))),
                });
                // An extreme climate event is what degrades the land.
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_ENVIRONMENT_DEGRADE)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(environment::degrade_payload(
                        environment::DEGRADE_PER_EXTREME_WEATHER,
                        day,
                    ))),
                });
                degraded = true;
            } else if weather.is_extreme() {
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_WEATHER_EXTREME)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(weather_payload(weather.code(), day))),
                });
            }
            // Healing is a fact of its own and is not cancelled by wet weather: what matters is
            // that no extreme has degraded this region for `RECOVER_INACTIVITY_DAYS`.
            if !degraded
                && health.degradation > 0
                && environment::should_recover(day, health.last_degradation_day)
            {
                let amount = health.degradation.min(environment::RECOVER_PER_DAY);
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_ENVIRONMENT_RECOVER)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(environment::recover_payload(amount, day))),
                });
            }
        }

        // --- 3. Producers grow towards what their region can carry. ---
        for species in ecology::producer_species(cx.state) {
            let Some(region) = ecology::habitat(cx.state, species) else {
                continue;
            };
            let health = environment::region_environment(cx.state, region);
            let output_bp = environment::output_modifier_bp(health.degradation);
            let capacity = ecology::producer_capacity(cx.state, region, output_bp);
            let current = biomass_after(&biomass_plan, cx.state, species);
            let growth = ecology::growth_grams(current, capacity, ecology::GROWTH_PER_DAY_BP);
            if growth > Grams::ZERO {
                biomass_plan.insert(
                    species,
                    Grams::new(current.get().saturating_add(growth.get())),
                );
            }
        }

        // --- 4. Resource sync: clamp the standing crop to what the biosphere can carry. ---
        let mut per_region_producers: BTreeMap<EntityId, Grams> = BTreeMap::new();
        for species in ecology::producer_species(cx.state) {
            let Some(region) = ecology::habitat(cx.state, species) else {
                continue;
            };
            let biomass = biomass_after(&biomass_plan, cx.state, species);
            let entry = per_region_producers
                .entry(region)
                .or_insert_with(|| Grams::new(0));
            *entry = Grams::new(entry.get().saturating_add(biomass.get()));
        }
        for (location_id, location) in &cx.state.physical.locations {
            let region = location.region;
            let producers = per_region_producers
                .get(&region)
                .copied()
                .unwrap_or(Grams::ZERO);
            let health = environment::region_environment(cx.state, region);
            let output_bp = environment::output_modifier_bp(health.degradation);
            let ceiling = resource_sync::target_stock(location.food_capacity, producers, output_bp);
            // A ceiling, not a floor, and that is the whole difference between an economy and a
            // tap. Growth belongs to `resource_system`, which adds `Location::regen_per_tick`
            // every sixth tick; this pass only lowers the standing crop to what the local
            // biosphere can carry. Written as a floor it refilled every deficit on the very next
            // tick, so no harvest ever cost anything and the natural layer recorded zero deaths
            // (JOB-0069). Written as a ceiling, `target_stock`'s promise holds: an endangered
            // producer base really does stop feeding the settlement above it. The target is
            // absolute, so running this twice on an unchanged world leaves the stock alone.
            if ceiling.get() < location.food_stock.get() {
                stock_plan.insert(*location_id, ceiling);
            }
        }

        // --- 5. Territory: only a faction already holding adjacent land may claim. ---
        let claims = geography::territorial_claims(cx.state);
        if day % CLAIM_INTERVAL_DAYS == 0 {
            for faction in cx.state.society.factions.keys() {
                let candidate = if claims.values().any(|holder| holder == faction) {
                    // An established faction presses its border.
                    claims.iter().find_map(|(region, holder)| {
                        if holder != faction {
                            return None;
                        }
                        geography::neighbours(cx.state, *region)
                            .into_iter()
                            .find(|candidate| !claims.contains_key(candidate))
                    })
                } else {
                    // A landless faction takes the first region it can.
                    regions.first().copied()
                };
                let Some(candidate) = candidate else {
                    continue;
                };
                if !geography::can_claim(cx.state, *faction, candidate) {
                    continue;
                }
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_TERRITORY_CLAIM)?,
                        EventActor::System(SYSTEM_ID),
                        candidate,
                    )
                    .with_payload(Payload::new(claim_payload(*faction, candidate))),
                });
            }
        }

        // --- Hazards start here so the life pass only ever *closes* them. ---
        for region in &regions {
            if hazard::has_active_disaster(cx.state, *region) {
                continue; // idempotent: one live disaster per region, ever
            }
            let terrain = geography::terrain(cx.state, *region);
            let has_coast = geography::neighbours(cx.state, *region)
                .into_iter()
                .any(|neighbour| {
                    geography::terrain(cx.state, neighbour) == geography::Terrain::Coastal
                });
            let mut stream = cx.rng.stream(*region, Purpose::Terrain);
            let trigger =
                stream
                    .next_u32_below(FULL_SCALE_U32)
                    .map_err(|source| SystemError::Rng {
                        system: SYSTEM_ID,
                        source,
                    })?;
            for kind in hazard::DisasterKind::ALL {
                if !hazard::gate(kind, terrain, season, has_coast) {
                    continue;
                }
                let probability = hazard::DISASTER_PROBABILITY_BP[kind.code() as usize];
                if i64::from(trigger) >= i64::from(probability) {
                    continue;
                }
                let magnitude_roll =
                    stream
                        .next_u32_below(MAX_MAGNITUDE_ROLL)
                        .map_err(|source| SystemError::Rng {
                            system: SYSTEM_ID,
                            source,
                        })?;
                let magnitude = hazard::roll_magnitude(magnitude_roll);
                let end_day = day.saturating_add(hazard::duration_days(magnitude));
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_DISASTER_START)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(hazard::disaster_payload(
                        kind, magnitude, day, end_day,
                    ))),
                });
                break;
            }
        }

        for (region, capacity) in capacity_plan {
            out.push(Mutation::SetRegionCapacity {
                id: region,
                food_capacity: capacity,
            });
        }
        for (species, value) in biomass_plan {
            out.push(Mutation::SetBiomass { species, value });
        }
        for (location, value) in stock_plan {
            out.push(Mutation::SetFoodStock {
                id: location,
                value,
            });
        }
        Ok(())
    }
}

/// One hundred percent as a `u32`, for a bounded RNG draw.
const FULL_SCALE_U32: u32 = 10_000;

/// The largest magnitude roll the disaster table accepts.
const MAX_MAGNITUDE_ROLL: u32 = 10;

/// Builds a nature event kind, reporting a defect in the constant rather than panicking.
fn nature_kind(name: &str) -> Result<KindId, SystemError> {
    KindId::new(name).map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// The biomass a species has after this pass's planned writes.
fn biomass_after(plan: &BTreeMap<EntityId, Grams>, state: &WorldState, species: EntityId) -> Grams {
    plan.get(&species)
        .copied()
        .unwrap_or_else(|| ecology::biomass_of(state, species))
}

/// The payload of a territory claim: the faction that claimed, then the region claimed.
/// The payload of a weather event: the weather code and the absolute day it happened on.
fn weather_payload(code: u8, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(9);
    payload.push(code);
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

fn claim_payload(faction: EntityId, region: EntityId) -> Vec<u8> {
    let mut payload = Vec::with_capacity(32);
    payload.extend_from_slice(&faction.raw().to_le_bytes());
    payload.extend_from_slice(&region.raw().to_le_bytes());
    payload
}
