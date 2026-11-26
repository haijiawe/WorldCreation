//! Nature, life pass: predation, births, hybrids, hazards, plagues and migration.
//!
//! This is where the natural layer spends and moves biomass. It runs in
//! [`Stage::ResolveDomains`] on a twelve-tick cadence, because an ecological interaction is a
//! season-scale fact rather than a tick-scale one.
//!
//! The pass is built around one accounting identity, which the integration tests check against a
//! real ticked world:
//!
//! ```text
//! standing biomass after  == standing biomass before
//!                            - biomass eaten by the same tier
//!                            + biomass taken from the tier below
//!                            - biomass handed to children
//!                            + biomass children received
//! ```
//!
//! Concretely, per pass:
//!
//! * **Predation and herbivory** (CAP-033) — a consumer takes from one species exactly one tier
//!   below it, and only when the two share a habitat. The habitat gate is the falsifiable part:
//!   a predator whose prey lives in another region takes nothing at all.
//! * **Births** (CAP-032) — a species above the birth threshold splits; the child's biomass is
//!   subtracted from the parent's in the same pass, so a birth can never create biomass.
//! * **Hybrids** (CAP-035) — two compatible species sharing a habitat may produce a hybrid whose
//!   biomass is taken out of *both* parents.
//! * **Hazards** (CAP-034) — a running disaster or plague is closed exactly once, when its
//!   recovery day arrives. Idempotency comes from asking the event log whether the hazard is
//!   running rather than from a counter that a second pass could step twice.
//! * **Migration** (CAP-035) — beings under food pressure move to an *adjacent* region and the
//!   move is recorded as a `nature.population.migration` event carrying both endpoints, so the
//!   record of the move is the move.
//!
//! Individuals are deliberately not written here: [`crate::nature::individuals::observe`] is a
//! pure projection over biomass, so an individual view cannot overwrite the population it was
//! derived from (CAP-032's "individuals never write back to the population of record").
//!
//! Population *loss* from a catastrophe is also not applied here. Killing beings would mean
//! writing [`crate::change::Mutation::SetBeingAlive`]；needs / aging / war / exploration
//! 四个系统都发这条变更，本系统为了不改写既定的死亡口径而选择不写。
//! life pass instead records the hazard, and the deviation is written down in the job's
//! `verification.md`.

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, Grams, KindId, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::nature::{
    EVENT_KIND_BIRTH, EVENT_KIND_DISASTER_RECOVERED, EVENT_KIND_HERBIVORY, EVENT_KIND_HYBRID,
    EVENT_KIND_MIGRATION, EVENT_KIND_PLAGUE_RECOVERED, EVENT_KIND_PLAGUE_START,
    EVENT_KIND_PREDATION, ecology, geography, hazard, predation, race,
};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// Identifier of the nature life pass.
pub const SYSTEM_ID: SystemId = SystemId::new(19);

/// The pass runs every twelve ticks.
pub const RUN_EVERY_TICKS: u32 = 12;

/// Cadence of the nature life pass.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// Static description of the nature life pass.
///
/// It reads the clock, the geography, the standing biomass and the beings that might migrate,
/// and writes the same aggregates plus the events it records.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Meta,
        StateLens::Physical,
        StateLens::Ecology,
        StateLens::Society,
        StateLens::Narrative,
    ],
    &[
        StateLens::Physical,
        StateLens::Ecology,
        StateLens::Society,
        StateLens::Narrative,
    ],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Resolves the living interactions of the natural layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NatureLifeSystem;

impl NatureLifeSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for NatureLifeSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        if !crate::nature::layer_active(cx.state) {
            return Ok(());
        }
        let Some(day) = crate::nature::day_index(&cx.state.meta.clock, cx.tick) else {
            return Err(SystemError::Failed {
                system: SYSTEM_ID,
                detail: "the world clock has a zero day length".to_string(),
            });
        };
        let hour = crate::nature::hour_of_tick(&cx.state.meta.clock, cx.tick);
        let night = !(6..20).contains(&hour);

        let roster: Vec<EntityId> = cx
            .state
            .ecology
            .species
            .iter()
            .map(|record| record.id)
            .collect();

        // The ledger is where every biomass change is planned; nothing is written until the end.
        let mut ledger: BTreeMap<EntityId, Grams> = roster
            .iter()
            .map(|species| (*species, ecology::biomass_of(cx.state, *species)))
            .collect();
        let start: BTreeMap<EntityId, Grams> = ledger.clone();
        let mut added: Grams = Grams::new(0);
        let mut species_planned: u64 = 0;

        // --- CAP-033: consumers take from the tier below, inside their own habitat. ---
        for predator in &roster {
            let Some(predator_trophic) = ecology::trophic_of(cx.state, *predator) else {
                continue;
            };
            if predator_trophic == ecology::TROPHIC_PRODUCER {
                continue;
            }
            let prey_tier = predator_trophic.saturating_sub(1);
            for prey in ecology::species_of_trophic(cx.state, prey_tier) {
                // The habitat gate: neighbours in geography, not neighbours in the roster.
                if !ecology::shares_habitat(cx.state, *predator, prey) {
                    continue;
                }
                let prey_biomass = ledger.get(&prey).copied().unwrap_or(Grams::ZERO);
                let predator_biomass = ledger.get(predator).copied().unwrap_or(Grams::ZERO);
                if prey_biomass <= Grams::ZERO || predator_biomass <= Grams::ZERO {
                    continue;
                }
                let head = predation::herd_size(prey_biomass);
                let catch = predation::catch_bp(prey_biomass, predator_biomass, head, night, 0, 0);
                let amount = predation::hunt_amount(prey_biomass, predator_biomass, catch);
                if amount <= Grams::ZERO {
                    continue;
                }
                let (prey_after, predator_after) =
                    ecology::transfer(prey_biomass, predator_biomass, amount);
                let _ = ledger.insert(prey, prey_after);
                let _ = ledger.insert(*predator, predator_after);

                let kind = if prey_tier == ecology::TROPHIC_PRODUCER {
                    EVENT_KIND_HERBIVORY
                } else {
                    EVENT_KIND_PREDATION
                };
                let injury = predation::hunt_injury_bp(
                    true,
                    predation::prey_defense_bp(prey_biomass, predator_biomass),
                );
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(kind)?,
                        EventActor::System(SYSTEM_ID),
                        *predator,
                    )
                    .with_payload(Payload::new(predation::predation_payload(
                        prey, amount, injury, true,
                    ))),
                });
                // One prey species per predator per pass keeps the ledger readable and the cost
                // bounded by the roster rather than by the roster squared.
                break;
            }
        }

        // --- CAP-032: births, funded out of the parent in the same pass. ---
        for parent in &roster {
            let parent_biomass = ledger.get(parent).copied().unwrap_or(Grams::ZERO);
            let Some(trophic) = ecology::trophic_of(cx.state, *parent) else {
                continue;
            };
            if !ecology::can_reproduce(parent_biomass, trophic) {
                continue;
            }
            let (kept, child) = ecology::birth_split(parent_biomass);
            if child <= Grams::ZERO {
                continue;
            }
            let child_id = ecology::species_id_after(cx.state, species_planned);
            let parent_name = ecology::species_name(cx.state, *parent).unwrap_or("species");
            let name = ecology::offspring_name(
                parent_name,
                ecology::next_species_counter(cx.state).saturating_add(u128::from(species_planned)),
            );
            let _ = ledger.insert(*parent, kept);
            out.push(Mutation::AddSpecies {
                id: child_id,
                name,
                trophic_code: trophic,
                biomass: child,
            });
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(
                    nature_kind(EVENT_KIND_BIRTH)?,
                    EventActor::System(SYSTEM_ID),
                    *parent,
                )
                .with_payload(Payload::new(ecology::birth_payload(*parent, child_id, day))),
            });
            added = Grams::new(added.get().saturating_add(child.get()));
            species_planned = species_planned.saturating_add(1);
            // At most a couple of births per pass: the ecology is a slow layer.
            if species_planned >= MAX_BIRTHS_PER_PASS {
                break;
            }
        }

        // --- CAP-035: a hybrid takes from both parents. ---
        let hybrid = if species_planned < MAX_BIRTHS_PER_PASS {
            hybrid_pair(cx, &roster)
        } else {
            None
        };
        if let Some((parent_a, parent_b)) = hybrid {
            let a_biomass = ledger.get(&parent_a).copied().unwrap_or(Grams::ZERO);
            let b_biomass = ledger.get(&parent_b).copied().unwrap_or(Grams::ZERO);
            let share_a = geography::scale_grams(a_biomass, HYBRID_SHARE_BP, FULL_SCALE);
            let share_b = geography::scale_grams(b_biomass, HYBRID_SHARE_BP, FULL_SCALE);
            let child_biomass = Grams::new(share_a.get().saturating_add(share_b.get()));
            if child_biomass > Grams::ZERO {
                let child_id = ecology::species_id_after(cx.state, species_planned);
                let name = race::hybrid_descendants(cx.state, parent_a, parent_b);
                let trophic = race::hybrid_trophic_code(parent_a, parent_b, cx.state);
                let _ = ledger.insert(
                    parent_a,
                    Grams::new(a_biomass.get().saturating_sub(share_a.get())),
                );
                let _ = ledger.insert(
                    parent_b,
                    Grams::new(b_biomass.get().saturating_sub(share_b.get())),
                );
                out.push(Mutation::AddSpecies {
                    id: child_id,
                    name,
                    trophic_code: trophic,
                    biomass: child_biomass,
                });
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_HYBRID)?,
                        EventActor::System(SYSTEM_ID),
                        parent_a,
                    )
                    .with_payload(Payload::new(race::hybrid_payload(
                        parent_a, parent_b, child_id, day,
                    ))),
                });
                added = Grams::new(added.get().saturating_add(child_biomass.get()));
            }
        }

        // --- CAP-034: hazards are closed exactly once. ---
        for region in cx
            .state
            .physical
            .regions
            .keys()
            .copied()
            .collect::<Vec<_>>()
        {
            if let Some(record) = hazard::active_disaster_in(cx.state, region) {
                if hazard::is_due_for_recovery(record, day) {
                    out.push(Mutation::AppendEvent {
                        draft: EventDraft::new(
                            nature_kind(EVENT_KIND_DISASTER_RECOVERED)?,
                            EventActor::System(SYSTEM_ID),
                            region,
                        )
                        .with_payload(Payload::new(
                            hazard::disaster_payload(
                                record.kind,
                                record.magnitude,
                                record.start_day,
                                record.end_day,
                            ),
                        )),
                    });
                }
                continue;
            }
            if hazard::plague_active(cx.state, region) {
                if hazard::plague_due_for_recovery(cx.state, region, day) {
                    out.push(Mutation::AppendEvent {
                        draft: EventDraft::new(
                            nature_kind(EVENT_KIND_PLAGUE_RECOVERED)?,
                            EventActor::System(SYSTEM_ID),
                            region,
                        )
                        .with_payload(Payload::new(
                            hazard::plague_payload(
                                day,
                                day.saturating_add(hazard::PLAGUE_DURATION_DAYS),
                            ),
                        )),
                    });
                }
                continue;
            }
            let inhabitants = region_inhabitants(cx.state, region);
            if inhabitants == 0 {
                continue;
            }
            let mut stream = cx.rng.stream(region, Purpose::Population);
            let roll =
                stream
                    .next_u32_below(FULL_SCALE_U32)
                    .map_err(|source| SystemError::Rng {
                        system: SYSTEM_ID,
                        source,
                    })?;
            let roll = i32::try_from(roll).unwrap_or(0);
            if let Some(_victims) = hazard::plague_trigger_bp(inhabitants, roll) {
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_PLAGUE_START)?,
                        EventActor::System(SYSTEM_ID),
                        region,
                    )
                    .with_payload(Payload::new(hazard::plague_payload(
                        day,
                        day.saturating_add(hazard::PLAGUE_DURATION_DAYS),
                    ))),
                });
            }
        }

        // --- CAP-035: migration under food pressure, bounded by adjacency. ---
        //
        // The recent log is read once per pass: the destination test below asks it whether a
        // region just dumped people on us, and reading it per region would rescan the window.
        let recent_migrations = race::migration_records(cx.state);
        for region in cx
            .state
            .physical
            .regions
            .keys()
            .copied()
            .collect::<Vec<_>>()
        {
            let capacity = cx
                .state
                .physical
                .regions
                .get(&region)
                .map_or(Grams::ZERO, |record| record.food_capacity);
            let stock = region_food_stock(cx.state, region);
            let movers = region_beings(cx.state, region);
            let pressure = race::migration_pressure_bp(stock, capacity, movers.len());
            if !race::should_migrate(pressure, &cx.state.rules) {
                continue;
            }
            let Some((target, seats)) = best_neighbour_with_room(
                cx.state,
                region,
                stock,
                movers.len(),
                &recent_migrations,
                day,
            ) else {
                continue; // no adjacent land with a free seat that is worth walking to: they stay
            };
            let count = race::migration_size(movers.len(), pressure, &cx.state.rules).min(seats);
            let moving: Vec<EntityId> = movers
                .iter()
                .take(usize::try_from(count).unwrap_or(usize::MAX))
                .copied()
                .collect();
            if moving.is_empty() {
                continue;
            }
            for being in &moving {
                out.push(Mutation::SetBeingLocation {
                    id: *being,
                    location: target,
                });
            }
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(
                    nature_kind(EVENT_KIND_MIGRATION)?,
                    EventActor::System(SYSTEM_ID),
                    region,
                )
                .with_payload(Payload::new(race::migration_payload(
                    region,
                    cx.state
                        .physical
                        .locations
                        .get(&target)
                        .map_or(region, |record| record.region),
                    u32::try_from(moving.len()).unwrap_or(u32::MAX),
                    day,
                ))),
            });
        }

        // --- Flush the ledger. Biomass is written as an absolute value, once per species. ---
        for (species, after) in &ledger {
            let before = start.get(species).copied().unwrap_or(Grams::ZERO);
            if *after == before {
                continue;
            }
            if after.get() < 0 {
                return Err(SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: format!("{species:?} would hold negative biomass"),
                });
            }
            out.push(Mutation::SetBiomass {
                species: *species,
                value: *after,
            });
        }
        // Births and hybrids fund their children out of their parents in the same pass, so the
        // ledger must lose exactly as much mass as the new species gain. This is the runtime
        // assertion that keeps CAP-032's conservation invariant honest instead of merely
        // intended: if a future edit ever creates biomass out of nothing, the pass fails instead
        // of quietly inflating the world.
        if added > Grams::ZERO {
            let before_total = start
                .values()
                .fold(0_i64, |acc, value| acc.saturating_add(value.get()));
            let after_total = ledger
                .values()
                .fold(0_i64, |acc, value| acc.saturating_add(value.get()));
            if before_total != after_total.saturating_add(added.get()) {
                return Err(SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: format!(
                        "births and hybrids added {added:?} but the ledger moved {before_total} -> {after_total} grams"
                    ),
                });
            }
        }
        Ok(())
    }
}

/// How many births (including a hybrid) one pass may record.
pub const MAX_BIRTHS_PER_PASS: u64 = 2;

/// The share of each parent's biomass a hybrid child receives, in basis points.
pub const HYBRID_SHARE_BP: i64 = 1_250;

/// One hundred percent on the [`Grams`] scale, used to scale hybrid shares.
const FULL_SCALE: i64 = 10_000;

/// One hundred percent as a `u32`, for a bounded RNG draw.
const FULL_SCALE_U32: u32 = 10_000;

/// The first compatible pair of species that could produce a hybrid, if any.
fn hybrid_pair(cx: &SystemContext<'_>, roster: &[EntityId]) -> Option<(EntityId, EntityId)> {
    for (index, first) in roster.iter().enumerate() {
        for second in roster.iter().skip(index + 1) {
            if !race::hybrid_possible(cx.state, *first, *second) {
                continue;
            }
            let mut stream = cx.rng.stream(*first, Purpose::Species);
            let roll = stream.next_u32_below(FULL_SCALE_U32).ok()?;
            if race::hybrid_roll_bp(i32::try_from(roll).unwrap_or(0)) {
                return Some((*first, *second));
            }
        }
    }
    None
}

/// The first location of a region, in `BTreeMap` order.
/// The neighbouring region that can actually take people, and how many.
///
/// A migration destination used to be *the first neighbour with any capacity at all*, and the
/// migration then moved [`race::migration_size`] beings into the first location of it every
/// tick. That is how the reference world ended up with 1,450 beings — against a ceiling of 81 —
/// standing in one valley: the choice was neither compared nor bounded. The rule here is the
/// one the rest of the file already obeys elsewhere: rank the neighbours by the food their best
/// valley offers *per resident*, and only ever send as many beings as that valley has free
/// seats. Ties go to the lower region id, so the choice is deterministic.
fn best_neighbour_with_room(
    state: &WorldState,
    region: EntityId,
    source_stock: Grams,
    source_beings: usize,
    recent_migrations: &[race::MigrationRecord],
    day: u64,
) -> Option<(EntityId, u32)> {
    let mut best: Option<(i128, EntityId, EntityId, u32)> = None;
    for candidate in geography::neighbours(state, region) {
        let Some(record) = state.physical.regions.get(&candidate) else {
            continue;
        };
        if record.food_capacity <= Grams::ZERO {
            continue;
        }
        // A move has to buy something. Without this test the pass walks people back and forth
        // between two regions that are equally poor: one hits pressure, sends a band away, the
        // neighbour now feels the pressure and sends the same band home. See
        // `race::worth_migrating` for the rule and its hysteresis.
        if !race::worth_migrating(
            source_stock,
            source_beings,
            region_food_stock(state, candidate),
            region_inhabitants(state, candidate),
            &state.rules,
        ) {
            continue;
        }
        // Do not send a band back the way one just came: see `race::MIGRATION_RETURN_COOLDOWN_DAYS`.
        if race::moved_into_recently(recent_migrations, candidate, region, day, &state.rules) {
            continue;
        }
        for (location_id, location) in &state.physical.locations {
            if location.region != candidate || location.food_stock <= Grams::ZERO {
                continue;
            }
            let residents = crate::society::population_at(state, *location_id);
            let ceiling = crate::systems::population_system::capacity_for(location.food_capacity);
            let seats = ceiling.saturating_sub(residents);
            if seats == 0 {
                continue;
            }
            // Food per resident *after* the move, cross-multiplied to stay in integers.
            let offer = i128::from(location.food_stock.get()) * 1_000
                / (i128::from(residents) + i128::from(seats) + 1);
            let better = match best {
                None => true,
                Some((best_offer, best_region, _, _)) => {
                    offer > best_offer || (offer == best_offer && candidate < best_region)
                }
            };
            if better {
                best = Some((offer, candidate, *location_id, seats));
            }
        }
    }
    best.map(|(_, _, location, seats)| (location, seats))
}

/// The living beings whose location belongs to `region`.
fn region_beings(state: &WorldState, region: EntityId) -> Vec<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .filter(|being| {
            state
                .physical
                .locations
                .get(&being.location)
                .is_some_and(|location| location.region == region)
        })
        .map(|being| being.id)
        .collect()
}

/// How many living beings a region holds.
fn region_inhabitants(state: &WorldState, region: EntityId) -> usize {
    region_beings(state, region).len()
}

/// The food stock summed over a region's locations.
fn region_food_stock(state: &WorldState, region: EntityId) -> Grams {
    Grams::new(
        state
            .physical
            .locations
            .values()
            .filter(|location| location.region == region)
            .fold(0i64, |sum, location| {
                sum.saturating_add(location.food_stock.get())
            }),
    )
}

/// Builds a nature event kind, reporting a defect in the constant rather than panicking.
fn nature_kind(name: &str) -> Result<KindId, SystemError> {
    KindId::new(name).map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}
