//! Agriculture: each location grows grain into its market.
//!
//! Every twelfth tick, every location produces
//! [`economy::harvest_grams`] grams of
//! [`GoodId::GRAIN`](crate::state::GoodId::GRAIN) and adds them to the grain ledger of the
//! market standing there. The yield is
//!
//! ```text
//! location.food_capacity / 4  ×  climate  ×  season  ×  ecology
//! ```
//!
//! with the three multipliers taken from [`crate::economy`]:
//!
//! | term | source | read from |
//! |------|--------|-----------|
//! | climate | [`economy::climate_factor_bp`] | `Region::climate_code` of the location's region |
//! | season | [`economy::season_factor_bp`] | `day_of_year` of [`crate::state::WorldMeta::clock`] at this tick |
//! | ecology | [`economy::ecology_factor_bp`] | summed biomass of the producer species |
//!
//! # Why the season comes from the clock
//!
//! The only notion of time this crate is allowed to have is the tick, so the season is
//! *derived*: the tick is projected onto the world clock
//! ([`WorldClock::tick_to_local_datetime`](world_domain::WorldClock::tick_to_local_datetime)),
//! the day of the year is taken from that projection, and
//! [`economy::season_of`] quarters it. If the clock cannot represent
//! the tick the system fails the tick rather than guessing a season — the same choice
//! [`crate::systems::calendar_system`] makes.
//!
//! # What it writes
//!
//! One [`Mutation::SetGoodStock`] per location whose grain ledger actually changes. The
//! `produced_last` flow is *accumulated* rather than replaced: flows are settled (zeroed) by
//! [`crate::systems::market_system`] after it prices them, so a twelve-tick cadence can report
//! everything it grew since the last settlement. `consumed_last` and `price` are passed through
//! untouched, because this system produces neither.

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::economy;
use crate::error::SystemError;
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};

/// Identifier of the agriculture system.
pub const SYSTEM_ID: SystemId = SystemId::new(7);

/// How often the harvest runs, in ticks: twice a day at the default clock.
pub const RUN_EVERY_TICKS: u32 = 12;

/// Cadence of the agriculture system.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// The good this system produces.
pub const GOOD: GoodId = GoodId::GRAIN;

/// Trophic code of a primary producer (a plant, not a plant-eater).
pub const PRODUCER_TROPHIC_CODE: u8 = 0;

/// Static description of the agriculture system.
///
/// It reads the physical world (capacities and climates) and the ecology (standing biomass),
/// takes the calendar from [`StateLens::Meta`], and writes only markets.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Physical, StateLens::Ecology, StateLens::Meta],
    &[StateLens::Economy],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Grows grain at every location.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgricultureSystem;

impl AgricultureSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for AgricultureSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let season_bp = season_bp(cx)?;
        let ecology_bp = producer_ecology_bp(cx.state);

        // Plan phase: one intended ledger per location whose grain changed.
        let mut planned: BTreeMap<EntityId, GoodLedger> = BTreeMap::new();
        for (location_id, location) in &cx.state.physical.locations {
            let climate_bp = cx
                .state
                .physical
                .regions
                .get(&location.region)
                .map_or(economy::UNKNOWN_CLIMATE_YIELD_BP, |region| {
                    economy::climate_factor_bp(region.climate_code)
                });
            let gain =
                economy::harvest_grams(location.food_capacity, climate_bp, season_bp, ecology_bp);
            let existing = existing_ledger(cx.state, *location_id);
            let stock = Grams::new(existing.stock.get().saturating_add(gain.get()));
            let produced = Grams::new(existing.produced_last.get().saturating_add(gain.get()));
            if stock == existing.stock && produced == existing.produced_last {
                continue;
            }
            planned.insert(
                *location_id,
                GoodLedger {
                    stock,
                    produced_last: produced,
                    consumed_last: existing.consumed_last,
                    price: existing.price,
                },
            );
        }

        // Emit phase.
        for (location, ledger) in planned {
            out.push(Mutation::SetGoodStock {
                location,
                good: GOOD,
                stock: ledger.stock,
                produced_last: ledger.produced_last,
                consumed_last: ledger.consumed_last,
            });
        }
        Ok(())
    }
}

/// The grain ledger `location` currently has, or an empty one.
fn existing_ledger(state: &WorldState, location: EntityId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&GOOD))
        .copied()
        .unwrap_or_default()
}

/// The harvest multiplier of this tick's season, in basis points.
fn season_bp(cx: &SystemContext<'_>) -> Result<i32, SystemError> {
    let local = cx
        .state
        .meta
        .clock
        .tick_to_local_datetime(cx.tick)
        .map_err(|source| SystemError::Failed {
            system: SYSTEM_ID,
            detail: format!(
                "the world clock cannot represent tick {tick}: {source}",
                tick = cx.tick
            ),
        })?;
    Ok(economy::season_factor_bp(
        local.day_of_year,
        cx.state.meta.clock.days_per_year,
    ))
}

/// The fertility multiplier from the standing producer biomass, in basis points.
///
/// Species are not attributed to locations in this slice, so this is one world-wide number: it
/// can say "this world is fertile", not "this valley is".
fn producer_ecology_bp(state: &WorldState) -> i32 {
    let mut biomass = 0i64;
    let mut species = 0u32;
    for record in &state.ecology.species {
        if record.trophic_code != PRODUCER_TROPHIC_CODE {
            continue;
        }
        species = species.saturating_add(1);
        biomass = biomass.saturating_add(
            state
                .ecology
                .biomass
                .get(&record.id)
                .map_or(0, |grams| grams.get().max(0)),
        );
    }
    economy::ecology_factor_bp(Grams::new(biomass), species)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Tick};

    use super::*;
    use crate::state::{Location, Physical, Region, SpeciesRecord, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn region(climate: u8) -> (EntityId, Region) {
        let id = id(EntityKind::Region, 1);
        (
            id,
            Region {
                id,
                name: "R".to_owned(),
                climate_code: climate,
                food_capacity: Grams::new(600),
                x: 0,
                y: 0,
            },
        )
    }

    fn state(climate: u8, capacity: i64, producers: u32) -> WorldState {
        let (region_id, region) = region(climate);
        let location = id(EntityKind::Location, 1);
        let mut state = WorldState {
            physical: Physical {
                primary_planet: None,
                regions: [(region_id, region)].into_iter().collect(),
                locations: [(
                    location,
                    Location {
                        id: location,
                        region: region_id,
                        name: "L".to_owned(),
                        food_stock: Grams::ZERO,
                        food_capacity: Grams::new(capacity),
                        regen_per_tick: Grams::ZERO,
                    },
                )]
                .into_iter()
                .collect(),
            },
            ..WorldState::default()
        };
        for index in 0..producers {
            let species_id = id(EntityKind::CreatureSpecies, u128::from(index) + 1);
            state.ecology.species.push(SpeciesRecord {
                id: species_id,
                name: format!("plant {index}"),
                trophic_code: PRODUCER_TROPHIC_CODE,
            });
            state
                .ecology
                .biomass
                .insert(species_id, economy::ECOLOGY_REFERENCE_PER_SPECIES);
        }
        state.ecology.species_count = producers;
        state
    }

    fn context(state: &WorldState, tick: u64) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: Tick::new(tick),
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::new(tick)),
            events: &[],
        }
    }

    /// Runs one harvest at `tick` and returns the grain stock it produced.
    fn harvest_at(state: &mut WorldState, tick: u64) -> i64 {
        let mut changes = ChangeSet::new();
        AgricultureSystem::new()
            .run(&context(state, tick), &mut changes)
            .expect("agriculture run");
        let mut produced = 0;
        for mutation in changes.iter() {
            let Mutation::SetGoodStock {
                stock,
                produced_last,
                ..
            } = mutation
            else {
                continue;
            };
            produced = stock.get();
            assert_eq!(
                produced_last.get(),
                stock.get(),
                "a fresh ledger has only this run's flow"
            );
        }
        produced
    }

    #[test]
    fn spring_and_winter_yield_different_harvests() {
        // Day 0 is spring (900 bp), day 270 is winter (250 bp); 24 ticks per day.
        let state = state(8, 600, 1);
        let spring = harvest_at(&mut state.clone(), 0);
        let winter = harvest_at(&mut state.clone(), 270 * 24);
        let summer = harvest_at(&mut state.clone(), 120 * 24);
        assert_eq!(spring, 135, "150 g at 900 bp of spring");
        assert_eq!(summer, 180, "150 g at 1200 bp of summer");
        assert_eq!(winter, 37, "150 g at 250 bp of winter");
        assert!(winter < spring && spring < summer);
    }

    #[test]
    fn a_harsher_climate_yields_less() {
        // Oceanic (code 8) is 1000 bp, desert_hot (code 3) is 200 bp.
        let temperate = harvest_at(&mut state(8, 600, 1), 0);
        let desert = harvest_at(&mut state(3, 600, 1), 0);
        assert_eq!(temperate, 135);
        assert_eq!(desert, 27);
        assert!(desert < temperate);
    }

    #[test]
    fn no_producers_means_the_ecology_floor() {
        let with = harvest_at(&mut state(8, 600, 2), 0);
        let without = harvest_at(&mut state(8, 600, 0), 0);
        assert_eq!(with, 135, "reference biomass is neutral");
        assert_eq!(without, 67, "the 500 bp floor halves the harvest");
        assert!(without < with);
    }

    #[test]
    fn a_location_with_no_capacity_grows_nothing_and_writes_nothing() {
        let state = state(8, 0, 1);
        let mut changes = ChangeSet::new();
        AgricultureSystem::new()
            .run(&context(&state, 0), &mut changes)
            .expect("agriculture run");
        assert!(changes.is_empty(), "nothing to report, nothing to write");
        assert!(state.economy.markets.is_empty());
    }

    #[test]
    fn a_harvest_adds_to_the_stock_that_is_already_there() {
        let mut state = state(8, 600, 1);
        let location = id(EntityKind::Location, 1);
        let mut market = crate::state::Market::new(location);
        market.goods.insert(
            GOOD,
            GoodLedger {
                stock: Grams::new(40),
                produced_last: Grams::ZERO,
                consumed_last: Grams::new(7),
                price: world_domain::Money::new(3),
            },
        );
        state.economy.markets.insert(location, market);

        let mut changes = ChangeSet::new();
        AgricultureSystem::new()
            .run(&context(&state, 0), &mut changes)
            .expect("agriculture run");
        assert_eq!(changes.len(), 1);
        let Mutation::SetGoodStock {
            stock,
            produced_last,
            consumed_last,
            ..
        } = &changes.as_slice()[0]
        else {
            panic!("agriculture writes stock");
        };
        assert_eq!(stock.get(), 175, "40 g on hand plus a 135 g harvest");
        assert_eq!(produced_last.get(), 135);
        assert_eq!(
            consumed_last.get(),
            7,
            "consumption is not this system's flow to overwrite"
        );
    }

    #[test]
    fn a_zero_harvest_still_reports_nothing_when_there_is_nothing_to_say() {
        // Ice cap: climate 0 means no harvest at all, and an empty ledger stays untouched.
        let state = state(13, 600, 1);
        let mut changes = ChangeSet::new();
        AgricultureSystem::new()
            .run(&context(&state, 0), &mut changes)
            .expect("agriculture run");
        assert!(changes.is_empty());
    }

    #[test]
    fn the_registry_accepts_the_agriculture_system_with_its_twelve_tick_cadence() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(AgricultureSystem::new())])
                .expect("the agriculture descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence.ticks(), RUN_EVERY_TICKS);
        assert!(!meta.parallel_safe);
        assert!(
            meta.cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS)))
        );
        assert!(
            !meta
                .cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS - 1)))
        );
    }

    #[test]
    fn a_broken_clock_fails_the_tick_instead_of_guessing_a_season() {
        let mut state = state(8, 600, 1);
        state.meta.clock.days_per_year = 0;
        let mut changes = ChangeSet::new();
        let error = AgricultureSystem::new()
            .run(&context(&state, 24), &mut changes)
            .expect_err("a zero-length year cannot host a season");
        assert!(matches!(error, SystemError::Failed { system, .. } if system == SYSTEM_ID));
    }

    #[test]
    fn the_harvest_never_needs_a_basis_point_conversion() {
        // Guard rail for the report: season and climate stay integers, no float anywhere.
        assert_eq!(
            economy::season_factor_bp(0, 360),
            economy::SEASON_YIELD_BP[0]
        );
        assert_eq!(economy::climate_factor_bp(8), economy::CLIMATE_YIELD_BP[8]);
        assert_eq!(
            economy::ecology_factor_bp(economy::ECOLOGY_REFERENCE_PER_SPECIES, 1),
            BasisPoints::HUNDRED_PERCENT.get()
        );
    }

    #[test]
    fn every_producer_species_contributes_its_own_biomass() {
        let mut state = state(8, 600, 2);
        let species = id(EntityKind::CreatureSpecies, 1);
        state.ecology.biomass.insert(species, Grams::new(1_000));
        // Mean producer biomass is now (500 + 1000) / 2 = 750, i.e. 1500 bp, the ceiling.
        assert_eq!(producer_ecology_bp(&state), economy::ECOLOGY_FACTOR_MAX_BP);
    }
}
