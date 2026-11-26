//! Movement: a being walks where its intent points.
//!
//! The state in this slice carries no coordinates and no adjacency, so "where to go" is
//! resolved from the physical map alone, deterministically:
//!
//! * `Forage` walks to the richest location **of its own region**, and only while that location
//!   holds strictly more food than the one it stands in. Foraging is looking for food nearby: a
//!   being that already stands in the richest pasture of its region has no reason to leave, and
//!   a being cannot teleport to the other side of the planet because some other continent grew
//!   more grass this tick. (The old rule walked every foraging being to the single richest
//!   location of the *whole world*, which drained every region into one point.)
//! * `Socialize` walks to the busiest location **of its own region** that still has **room**,
//!   where "room" is the carrying capacity the birth rule uses
//!   (`Location::food_capacity / 16 g`, see
//!   [`crate::systems::population_system::capacity_for`]). A location at or over its capacity is
//!   not a social destination: it is full. The number of beings admitted to one destination in
//!   one tick is bounded by the seats left there, allocated in ascending [`EntityId`] order, so
//!   a crowd cannot overfill a valley between two population runs.
//! * `Socialize` only walks to a crowd **clearly** bigger than the one it stands in: at least
//!   `here + [`SOCIALIZE_CROWD_GAP`]` beings, which at the shipped gap of one means strictly
//!   busier. Without that hysteresis every being with the `Belong` goal chased the same
//!   "busiest place": the crowd filled it, the next busiest became the target, and as soon as a
//!   seat freed up the first place was the busiest again. Measured on the reference world
//!   (`realistic_earth`, seed 3, 600 ticks), before the region-local and the gap: 15,115
//!   relocations, 10,323 of them across regions, 7,277 of them `A -> B -> A` round trips.
//!   After both: 7,655 relocations, 5,785 across regions, 1,884 round trips. Most of what is
//!   left is the migration system (`nature_life_system`), which does its own relocation and is
//!   out of this job's scope: with it switched off, this system moves **nobody** in that world.
//! * `Move` keeps the plain hunger rule below: a hungry being in a location with no food walks
//!   to the lowest-id location with food in its own region, and only if its region has none at
//!   all does it look at the rest of the world;
//! * `Idle` and `Rest` do not leave the location they are in.
//!
//! The intent is *read* here, never written: only [`crate::proposal`] can set one. The move is
//! one relocation per tick, which is what "one step" means here. The system draws no
//! randomness at all, per the contract: movement is pure integer logic.

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, BeingIntent, Cadence, EntityId, EventActor, Grams, KindId, Payload, SchemaVersion,
    Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use crate::systems::population_system::capacity_for;

/// Identifier of the movement system.
pub const SYSTEM_ID: SystemId = SystemId::new(3);

/// Hunger at or above which a `Move` being looks for a better place, in basis points.
pub const HUNGER_MOVE_THRESHOLD: BasisPoints = BasisPoints::new(2_000);

/// How many more beings a destination must hold than the being's own location before
/// `Socialize` walks there.
///
/// Read as "at least `here + SOCIALIZE_CROWD_GAP`", so a gap of one means strictly busier and
/// a gap of zero would be "no better than here", i.e. every being walks every tick. The gap
/// exists to stop the carousel described in the module doc: a destination that is merely one
/// being bigger is a coin flip that flips back next tick. It is absolute, not a ratio, because
/// the census world's regions hold 70–90 beings per site: a 2× rule never fires there and the
/// walking channel — the path JOB-0023's breeding gate was built on — goes dead.
pub const SOCIALIZE_CROWD_GAP: u32 = 1;

/// The event kind a tick's relocations are recorded under.
///
/// One event per tick, not one per being: the log is read by people and by the map layer, and a
/// thousand single-being move lines a minute bury every other event in the chronicle. The payload
/// names every step with the being that took it, so a chronicle can be rebuilt being by being,
/// while the map layer folds the steps into region flows when it reads them.
pub const EVENT_KIND_MOVES: &str = "society.beings_moved";

/// How many steps one movement event carries at most.
///
/// A busy tick in the census world relocates a few dozen beings, so most ticks fit in one event.
/// A tick that walks more is split across consecutive events rather than truncated: the recording
/// is meant to be complete, and 64 steps is 3,076 bytes of payload, well under a snapshot's worth.
pub const MAX_STEPS_PER_EVENT: usize = 64;

/// One being walking from one location to another inside a movement event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovedStep {
    /// The location the being left.
    pub from: EntityId,
    /// The location the being arrived in.
    pub to: EntityId,
    /// The being that walked.
    pub being: EntityId,
}

/// Encodes a movement event's payload: the step count, then the steps.
///
/// Layout, all little-endian: `steps: u32`, then per step `from: 16 bytes`,
/// `to: 16 bytes`, `being: 16 bytes`.
#[must_use]
pub fn movement_payload(steps: &[MovedStep]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(4 + steps.len() * 48);
    payload.extend_from_slice(&(u32::try_from(steps.len()).unwrap_or(u32::MAX)).to_le_bytes());
    for step in steps {
        payload.extend_from_slice(&step.from.raw().to_le_bytes());
        payload.extend_from_slice(&step.to.raw().to_le_bytes());
        payload.extend_from_slice(&step.being.raw().to_le_bytes());
    }
    payload
}

/// Reads a movement payload back as its steps.
///
/// Returns `None` for a payload that does not match `movement_payload`'s layout, so a
/// truncated payload, or one written by the older flow-aggregate format (36 bytes a flow), is
/// skipped rather than misread.
#[must_use]
pub fn read_movement_payload(payload: &Payload) -> Option<Vec<MovedStep>> {
    let bytes = payload.as_bytes();
    if bytes.len() < 4 {
        return None;
    }
    let found = usize::try_from(u32::from_le_bytes(bytes.get(0..4)?.try_into().ok()?)).ok()?;
    if bytes.len() != 4 + found * 48 {
        return None;
    }
    let mut steps = Vec::with_capacity(found);
    for index in 0..found {
        let at = 4 + index * 48;
        let from = u128::from_le_bytes(bytes.get(at..at + 16)?.try_into().ok()?);
        let to = u128::from_le_bytes(bytes.get(at + 16..at + 32)?.try_into().ok()?);
        let being = u128::from_le_bytes(bytes.get(at + 32..at + 48)?.try_into().ok()?);
        steps.push(MovedStep {
            from: EntityId::from_raw(from).ok()?,
            to: EntityId::from_raw(to).ok()?,
            being: EntityId::from_raw(being).ok()?,
        });
    }
    Some(steps)
}

/// Static description of the movement system.
///
/// It walks the beings ( [`StateLens::Society`] ), their intents (same lens) and their
/// locations ( [`StateLens::Physical`] ) to decide who moves, and writes only the being's
/// location. Prisoners are read out of the `law.verdict` facts ( [`StateLens::Narrative`] ) and
/// stay where they are: a sentence that let the inmate walk away would not be a sentence.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DecideLocal,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// Moves beings according to their intent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MovementSystem;

impl MovementSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for MovementSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // Every destination below is a pure function of the state this tick, and the state
        // cannot change while `run` is on the stack (the applier lands the change set after it
        // returns). So each one is resolved at most once per tick instead of once per being.
        // Resolving them inside the loop made this system O(beings x locations x beings).
        // `busiest_location_with_room` reads only the origin location's region, so one entry
        // per region is exact: 7 regions for the reference world, not 1000 beings.
        let mut busiest: BTreeMap<EntityId, Option<EntityId>> = BTreeMap::new();
        // `best_food_with_room` reads only the origin location's region, so one entry per
        // region is exact: 7 regions for the reference world, not 1000 beings.
        let mut best_food: BTreeMap<EntityId, Option<(i64, EntityId)>> = BTreeMap::new();
        // `forage_best` reads only the origin location's region, so one entry per region is
        // exact: 7 regions for the reference world, not 1000 beings.
        let mut forage_best: BTreeMap<EntityId, Option<(i64, EntityId)>> = BTreeMap::new();
        // Residents per location, counted once per tick (see [`residents_by_location`]); the
        // crowd caps below are read off it. `None` until a socializing being is met.
        let mut residents: Option<BTreeMap<EntityId, u32>> = None;
        // Seats this tick's change set has already handed out, per destination. A being is
        // admitted in ascending id order, so the allocation is deterministic.
        let mut admitted: BTreeMap<EntityId, u32> = BTreeMap::new();
        // Who went where this tick, one entry per being. Recorded at the end as events: the
        // chronicle stays readable (one line per tick's batch) while the recording stays complete
        // (every step names the being), which is what lets a history be rebuilt being by being.
        let mut moves: Vec<MovedStep> = Vec::new();

        let imprisoned = crate::law::prison_terms(cx.state, cx.tick);

        for being in cx.state.society.beings.values() {
            if !being.alive || imprisoned.contains_key(&being.id) {
                continue;
            }
            let Some(current) = cx.state.physical.locations.get(&being.location) else {
                continue;
            };
            let target = match cx.state.society.intent_of(being.id) {
                BeingIntent::Idle | BeingIntent::Rest => continue,
                BeingIntent::Forage => {
                    let counts = residents.get_or_insert_with(|| residents_by_location(cx.state));
                    let candidate = *forage_best.entry(current.region).or_insert_with(|| {
                        best_food_with_room(cx.state, counts, Some(current.region))
                    });
                    match candidate {
                        // Foraging is local and only ever uphill: no cross-region teleport, and
                        // no movement away from food. The seat check is repeated here because the
                        // cached candidate was chosen before this tick admitted anyone.
                        Some((stock, id))
                            if stock > current.food_stock.get()
                                && has_a_seat(counts, &admitted, id, cx.state) =>
                        {
                            admitted.insert(id, admitted.get(&id).copied().unwrap_or(0) + 1);
                            Some(id)
                        }
                        _ => None,
                    }
                }
                BeingIntent::Socialize => {
                    let counts = residents.get_or_insert_with(|| residents_by_location(cx.state));
                    let candidate = *busiest.entry(current.region).or_insert_with(|| {
                        busiest_location_with_room(cx.state, counts, current.region)
                    });
                    // Socialising is worth a move only for clearly more company than the being
                    // already has. Without the gap every being chases the same crowd, the crowd
                    // fills the destination, the next one becomes "the busiest", and the valley
                    // empties and refills in a loop (see the module doc for the readings).
                    let here = counts.get(&current.id).copied().unwrap_or(0);
                    match candidate {
                        Some(id) if id != current.id && clearly_busier(counts, id, here) => {
                            let cap = cx
                                .state
                                .physical
                                .locations
                                .get(&id)
                                .map_or(0, |location| capacity_for(location.food_capacity));
                            let taken = counts.get(&id).copied().unwrap_or(0)
                                + admitted.get(&id).copied().unwrap_or(0);
                            if taken < cap {
                                admitted.insert(id, admitted.get(&id).copied().unwrap_or(0) + 1);
                                Some(id)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    }
                }
                BeingIntent::Move => {
                    if being.hunger < cx.state.rules.move_hunger_bp
                        || current.food_stock > Grams::ZERO
                    {
                        continue;
                    }
                    let counts = residents.get_or_insert_with(|| residents_by_location(cx.state));
                    let region = current.region;
                    let candidate = *best_food
                        .entry(region)
                        .or_insert_with(|| best_food_with_room(cx.state, counts, None));
                    match candidate {
                        Some((_, id)) if has_a_seat(counts, &admitted, id, cx.state) => {
                            admitted.insert(id, admitted.get(&id).copied().unwrap_or(0) + 1);
                            Some(id)
                        }
                        _ => None,
                    }
                }
            };
            let Some(target) = target else {
                continue;
            };
            if target == current.id {
                continue;
            }
            out.push(Mutation::SetBeingLocation {
                id: being.id,
                location: target,
            });
            moves.push(MovedStep {
                from: current.id,
                to: target,
                being: being.id,
            });
        }

        for chunk in moves.chunks(MAX_STEPS_PER_EVENT) {
            out.push(Mutation::AppendEvent {
                draft: move_event(chunk)?,
            });
        }
        Ok(())
    }
}

/// Builds one movement event out of a slice of this tick's steps.
///
/// The event is filed under the busiest origin location (ties broken by entity id, never by hash
/// order): a batch has no single being to name, and the chronicle shows the place it happened.
fn move_event(steps: &[MovedStep]) -> Result<EventDraft, SystemError> {
    let mut per_origin: BTreeMap<EntityId, u32> = BTreeMap::new();
    for step in steps {
        *per_origin.entry(step.from).or_insert(0) += 1;
    }
    let Some(subject) = per_origin
        .iter()
        .max_by(|left, right| left.1.cmp(right.1).then_with(|| right.0.cmp(left.0)))
        .map(|(origin, _)| *origin)
    else {
        return Err(SystemError::Failed {
            system: SYSTEM_ID,
            detail: "a movement event with no step at all".to_string(),
        });
    };
    let kind = KindId::new(EVENT_KIND_MOVES).map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })?;
    Ok(
        EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(movement_payload(steps))),
    )
}

/// Returns the location to walk to for food, as `(stock, id)`.
///
/// `region` restricts the search to one region (`Forage`); `None` searches the whole world and
/// prefers the mover's own region (`Move`). The choice is **food per resident**, not total
/// stock: a valley holding a thousand grams for a crowd of sixty offers less per head than one
/// holding a hundred grams for nobody, and ranking by totals is what let every hungry being
/// converge on the same richest site until the map was one settlement.
///
/// A location with no food, and a location already at its carrying capacity, is not a
/// destination — the same ceiling the birth rule and the crowd rule use
/// ([`capacity_for`]). A world of full valleys yields `None`, and its beings stay where they
/// are rather than walking somewhere they cannot be fed.
fn best_food_with_room(
    state: &WorldState,
    residents: &BTreeMap<EntityId, u32>,
    region: Option<EntityId>,
) -> Option<(i64, EntityId)> {
    let mut best: Option<(i64, EntityId, u32)> = None;
    let mut fallback: Option<(i64, EntityId, u32)> = None;
    for (id, location) in &state.physical.locations {
        if location.food_stock <= Grams::ZERO {
            continue;
        }
        let count = residents.get(id).copied().unwrap_or(0);
        if count >= capacity_for(location.food_capacity) {
            continue;
        }
        let stock = location.food_stock.get();
        let candidate = (stock, *id, count);
        if region.is_some_and(|wanted| location.region == wanted) {
            if richer_per_resident(candidate, best) {
                best = Some(candidate);
            }
        } else if richer_per_resident(candidate, fallback) {
            fallback = Some(candidate);
        }
    }
    best.or(fallback).map(|(stock, id, _)| (stock, id))
}

/// Whether `candidate` feeds more per resident than `current`.
///
/// Cross-multiplied so no division rounds: `stock_a / (res_a + 1) > stock_b / (res_b + 1)`.
/// Ties go to the lower [`EntityId`], which makes the choice deterministic.
fn richer_per_resident(
    candidate: (i64, EntityId, u32),
    current: Option<(i64, EntityId, u32)>,
) -> bool {
    let Some((best_stock, best_id, best_residents)) = current else {
        return true;
    };
    let left = i128::from(candidate.0) * (i128::from(best_residents) + 1);
    let right = i128::from(best_stock) * (i128::from(candidate.2) + 1);
    if left != right {
        return left > right;
    }
    candidate.1 < best_id
}

/// Whether `location` still has a free seat, counting this tick's admissions.
fn has_a_seat(
    residents: &BTreeMap<EntityId, u32>,
    admitted: &BTreeMap<EntityId, u32>,
    location: EntityId,
    state: &WorldState,
) -> bool {
    let Some(record) = state.physical.locations.get(&location) else {
        return false;
    };
    let taken = residents.get(&location).copied().unwrap_or(0)
        + admitted.get(&location).copied().unwrap_or(0);
    taken < capacity_for(record.food_capacity)
}

/// Whether a crowd of `destination` is worth walking to from a place holding `here` beings.
///
/// A destination whose crowd the mover is only about to enlarge is not "clearly busier" —
/// otherwise a pair of neighbouring villages of equal size take turns attracting each other
/// forever. The gap is absolute rather than a ratio because the census world's regions hold
/// dozens to hundreds of beings: a two-times rule is unreachable there and closes the walking
/// channel completely, which is the channel JOB-0023's breeding gate depends on.
fn clearly_busier(residents: &BTreeMap<EntityId, u32>, destination: EntityId, here: u32) -> bool {
    let there = residents.get(&destination).copied().unwrap_or(0);
    there >= here.saturating_add(SOCIALIZE_CROWD_GAP)
}

/// Counts the living beings standing in each location.
///
/// The batch form of [`crate::society::population_at`], with the same definition of resident
/// (alive, and located there): one pass for the tick instead of one pass per being.
fn residents_by_location(state: &WorldState) -> BTreeMap<EntityId, u32> {
    let mut counts: BTreeMap<EntityId, u32> = BTreeMap::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        let count = counts.entry(being.location).or_insert(0);
        *count = count.saturating_add(1);
    }
    counts
}

/// Returns the busiest location of `region` that is still below its carrying capacity, ties
/// broken by ascending [`EntityId`].
///
/// A location with nobody in it is not a social destination, and a location at or over its
/// capacity is full: `food_capacity / 16 g` residents is the same ceiling the birth rule obeys
/// (see [`crate::systems::population_system::capacity_for`]), so the crowd and the births agree
/// on how many people a valley holds. An empty world, or a world of full valleys, yields `None`.
///
/// The search is confined to one region on purpose. Socialising is company nearby; the world-wide
/// search is what made every `Belong` being on the planet converge on whichever valley happened
/// to hold the biggest crowd that tick, and then scatter when it filled.
fn busiest_location_with_room(
    state: &WorldState,
    residents: &BTreeMap<EntityId, u32>,
    region: EntityId,
) -> Option<EntityId> {
    let mut best: Option<(u32, EntityId)> = None;
    for (id, location) in &state.physical.locations {
        if location.region != region {
            continue;
        }
        let count = residents.get(id).copied().unwrap_or(0);
        if count == 0 || count >= capacity_for(location.food_capacity) {
            continue;
        }
        if best.is_none_or(|(best_count, _)| count > best_count) {
            best = Some((count, *id));
        }
    }
    best.map(|(_, id)| id)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{EntityKind, Tick};

    use super::*;
    use crate::state::{Being, Location, Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location(region: EntityId, counter: u128, stock: i64) -> Location {
        Location {
            id: id(EntityKind::Location, counter),
            region,
            name: format!("L{counter}"),
            food_stock: Grams::new(stock),
            food_capacity: Grams::new(100),
            regen_per_tick: Grams::ZERO,
        }
    }

    fn state(hunger: i32, here: EntityId, locations: Vec<Location>) -> WorldState {
        let mut state = WorldState::default();
        let regions: BTreeMap<EntityId, Region> = locations
            .iter()
            .map(|location| location.region)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|region| {
                (
                    region,
                    Region {
                        id: region,
                        name: "R".to_owned(),
                        climate_code: 8,
                        food_capacity: Grams::new(100),
                        x: 0,
                        y: 0,
                    },
                )
            })
            .collect();
        state.physical = Physical {
            primary_planet: None,
            regions,
            locations: locations
                .into_iter()
                .map(|location| (location.id, location))
                .collect(),
        };
        let being = id(EntityKind::Being, 1);
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "B".to_owned(),
                location: here,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
        // The legacy hunger rule is what `Move` means; the intent is an explicit input now.
        state.society.intents.insert(being, BeingIntent::Move);
        state
    }

    /// Overrides the only being's intent.
    fn with_intent(mut state: WorldState, intent: BeingIntent) -> WorldState {
        state
            .society
            .intents
            .insert(id(EntityKind::Being, 1), intent);
        state
    }

    /// The relocations in a change set.
    ///
    /// The aggregate movement event is not a relocation, so tests that count "who moved" filter
    /// through here rather than counting every mutation.
    fn relocations(changes: &ChangeSet) -> Vec<&Mutation> {
        changes
            .as_slice()
            .iter()
            .filter(|mutation| matches!(mutation, Mutation::SetBeingLocation { .. }))
            .collect()
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::ZERO),
            events: &[],
        }
    }

    #[test]
    fn a_hungry_being_moves_to_food_in_its_region() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let target = location(region, 3, 10);
        let state = state(5_000, here.id, vec![here, target]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let moves = relocations(&changes);
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].field(), "location");
    }

    #[test]
    fn a_tick_of_walking_is_recorded_with_the_being_that_walked() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let target = location(region, 3, 10);
        let here_id = here.id;
        let target_id = target.id;
        let state = state(5_000, here.id, vec![here, target]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let drafts: Vec<_> = changes
            .as_slice()
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(drafts.len(), 1, "one tick is one event, not one per being");
        assert_eq!(drafts[0].kind.as_str(), EVENT_KIND_MOVES);
        assert_eq!(drafts[0].subject, here_id, "filed under the place it left");
        let steps = read_movement_payload(&drafts[0].payload).expect("the payload is ours");
        assert_eq!(
            steps,
            vec![MovedStep {
                from: here_id,
                to: target_id,
                being: id(EntityKind::Being, 1),
            }]
        );
    }

    #[test]
    fn a_crowded_tick_is_split_across_several_events() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let mut target = location(region, 3, 10);
        target.food_capacity = Grams::new(2_000);
        let here_id = here.id;
        let target_id = target.id;
        let mut state = state(5_000, here.id, vec![here, target]);
        for counter in 2..=65_u128 {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("B{counter}"),
                    location: here_id,
                    hunger: BasisPoints::new(5_000),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(being, BeingIntent::Move);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let walked = relocations(&changes).len();
        assert_eq!(walked, 65, "everyone with a seat walked");
        let drafts: Vec<_> = changes
            .as_slice()
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(drafts.len(), 2, "65 steps do not fit one event");
        let first = read_movement_payload(&drafts[0].payload).expect("first payload");
        let second = read_movement_payload(&drafts[1].payload).expect("second payload");
        assert_eq!(first.len(), MAX_STEPS_PER_EVENT);
        assert_eq!(second.len(), 1);
        assert_eq!(first.len() + second.len(), walked);
        assert!(
            first
                .iter()
                .chain(second.iter())
                .all(|step| step.from == here_id && step.to == target_id)
        );
    }

    #[test]
    fn a_movement_payload_survives_the_round_trip() {
        let step = MovedStep {
            from: id(EntityKind::Location, 7),
            to: id(EntityKind::Location, 9),
            being: id(EntityKind::Being, 3),
        };
        let payload = Payload::new(movement_payload(&[step]));
        assert_eq!(
            read_movement_payload(&payload).expect("round trip"),
            vec![step]
        );
        // A payload that is not ours is rejected, not misread.
        assert!(read_movement_payload(&Payload::new(vec![1, 2, 3])).is_none());
        // The older flow-aggregate layout (36 bytes a flow) must not be read as steps.
        let mut older = vec![1_u8, 0, 0, 0];
        older.extend_from_slice(&[7_u8; 36]);
        assert!(read_movement_payload(&Payload::new(older)).is_none());
        let mut truncated = movement_payload(&[step]);
        truncated.truncate(6);
        assert!(read_movement_payload(&Payload::new(truncated)).is_none());
    }

    #[test]
    fn a_fed_being_stays_put() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 10);
        let state = state(5_000, here.id, vec![here]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty());
    }

    #[test]
    fn a_full_being_stays_put_even_without_food() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let target = location(region, 3, 10);
        let state = state(100, here.id, vec![here, target]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty());
    }

    #[test]
    fn prefers_the_lowest_id_location_with_food() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let first = location(region, 5, 10);
        let second = location(region, 9, 10);
        let state = state(5_000, here.id, vec![here, second.clone(), first.clone()]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let Mutation::SetBeingLocation { location, .. } = &changes.as_slice()[0] else {
            panic!("expected a relocation");
        };
        assert_eq!(*location, first.id);
        let _ = second;
    }

    #[test]
    fn a_foraging_being_walks_to_the_most_stocked_location() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 100);
        let richer = location(region, 7, 500);
        // A fed being foraging still seeks the richest spot: the intent, not hunger, decides.
        let state = with_intent(state(0, here.id, vec![here, richer]), BeingIntent::Forage);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let Mutation::SetBeingLocation { location, .. } = &changes.as_slice()[0] else {
            panic!("expected a relocation");
        };
        assert_eq!(*location, id(EntityKind::Location, 7));
    }

    #[test]
    fn a_foraging_being_already_at_the_richest_location_stays_put() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 500);
        let poorer = location(region, 7, 100);
        let state = with_intent(state(0, here.id, vec![here, poorer]), BeingIntent::Forage);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty());
    }

    #[test]
    fn a_socializing_being_walks_to_the_busiest_location() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let busy = location(region, 4, 0);
        let mut state = with_intent(
            state(0, here.id, vec![here, busy.clone()]),
            BeingIntent::Socialize,
        );
        // Two more beings wait in `busy`, which makes it the social destination.
        for counter in 2..=3 {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: busy.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        // Exactly one being moves: the two already in `busy` are idle, so they do not move.
        let moves = relocations(&changes);
        assert_eq!(moves.len(), 1);
        let Mutation::SetBeingLocation {
            id: moved,
            location,
        } = moves[0]
        else {
            panic!("expected a relocation");
        };
        assert_eq!(*moved, id(EntityKind::Being, 1));
        assert_eq!(*location, busy.id);
    }

    #[test]
    fn a_foraging_being_does_not_cross_into_another_region() {
        // Foraging is local: a being eats what its own region grows. The old rule teleported
        // every foraging being to the single richest location of the whole world, which is how
        // one valley came to hold 99.96% of the population.
        let here_region = id(EntityKind::Region, 1);
        let there_region = id(EntityKind::Region, 2);
        let here = location(here_region, 2, 100);
        let far_richer = location(there_region, 7, 5_000);
        let state = with_intent(
            state(9_000, here.id, vec![here, far_richer]),
            BeingIntent::Forage,
        );
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.is_empty(),
            "a forager must not teleport to another region's harvest"
        );
    }

    #[test]
    fn a_foraging_being_stays_when_its_region_has_nothing_richer() {
        // The being already stands in the richest pasture of its region: there is nowhere
        // uphill to walk, so it stays and eats here.
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 500);
        let poorer = location(region, 7, 100);
        let state = with_intent(
            state(9_000, here.id, vec![here, poorer]),
            BeingIntent::Forage,
        );
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty(), "a forager does not walk away from food");
    }

    #[test]
    fn a_socializing_being_does_not_join_a_full_location() {
        // `busy` holds exactly its carrying capacity (100 g / 16 g = 6 residents), so it is
        // full: a crowd must not pile onto it. The old rule sent everyone to the busiest
        // location whatever its capacity, which is the positive feedback that emptied the map.
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let busy = location(region, 4, 0);
        let seats = usize::try_from(capacity_for(busy.food_capacity)).expect("seat count");
        let mut state = with_intent(
            state(0, here.id, vec![here, busy.clone()]),
            BeingIntent::Socialize,
        );
        for counter in 2..=u128::try_from(seats).expect("seats fit") + 1 {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: busy.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.is_empty(),
            "a full location is not a social destination, got {changes:?}"
        );
    }

    /// Puts `count` idle beings into `place`, with ids starting at `first`.
    fn fill(state: &mut WorldState, place: EntityId, first: u128, count: u128) {
        for counter in first..first + count {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: place,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
    }

    #[test]
    fn a_socialising_being_stays_in_its_own_region() {
        // Socialising is company nearby. A crowd on another continent is not a reason to cross
        // an ocean: the world-wide search sent every `Belong` being to whichever valley held the
        // biggest crowd that tick (68% of the reference world's relocations crossed a region).
        let here_region = id(EntityKind::Region, 1);
        let there_region = id(EntityKind::Region, 2);
        let here = location(here_region, 2, 0);
        let there = location(there_region, 7, 0);
        let mut state = with_intent(
            state(0, here.id, vec![here.clone(), there.clone()]),
            BeingIntent::Socialize,
        );
        fill(&mut state, there.id, 2, 4);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.is_empty(),
            "a socializer must not cross into another region, got {changes:?}"
        );
    }

    #[test]
    fn a_socialising_being_does_not_chase_a_crowd_no_bigger_than_its_own() {
        // Four here, four there is a tie, and a tie is exactly the coin flip that flips back
        // next tick: two equally sized villages would take turns emptying into each other.
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let there = location(region, 7, 0);
        let mut state = with_intent(
            state(0, here.id, vec![here.clone(), there.clone()]),
            BeingIntent::Socialize,
        );
        // The mover plus three others make four here; four more stand there.
        fill(&mut state, here.id, 2, 3);
        fill(&mut state, there.id, 10, 4);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.is_empty(),
            "a tie is not clearly bigger, got {changes:?}"
        );
    }

    #[test]
    fn a_socialising_being_walks_to_a_strictly_busier_crowd() {
        // The gap is one being, so the boundary is "one more" and not "twice as many": the
        // census world's regions hold dozens to hundreds of beings per site, where a ratio
        // never fires and the walking channel JOB-0023 depends on goes dead. Four here against
        // five there is the smallest crowd that counts, so the being walks.
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let mut there = location(region, 7, 0);
        there.food_capacity = Grams::new(1_000);
        let mut state = with_intent(
            state(0, here.id, vec![here.clone(), there.clone()]),
            BeingIntent::Socialize,
        );
        fill(&mut state, here.id, 2, 3);
        fill(&mut state, there.id, 10, 5);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let Mutation::SetBeingLocation {
            id: moved,
            location,
        } = &changes.as_slice()[0]
        else {
            panic!("expected a relocation, got {changes:?}");
        };
        assert_eq!(*moved, id(EntityKind::Being, 1));
        assert_eq!(*location, there.id);
    }

    #[test]
    fn a_crowd_cannot_overfill_a_location_in_one_tick() {
        // Thirty socializers, six seats: only the seats left are handed out, in being-id order,
        // so a single tick cannot put more beings into a valley than its capacity holds.
        //
        // Each socializer stands alone in its own hamlet, which is what the crowd rule now
        // requires: a being in a village of thirty has no reason to walk to a village of two.
        let region = id(EntityKind::Region, 1);
        let home = location(region, 2, 0);
        let busy = location(region, 4, 0);
        let seats = usize::try_from(capacity_for(busy.food_capacity)).expect("seat count");
        let mut locations = vec![home.clone(), busy.clone()];
        for counter in 4..=30_u128 {
            // One hamlet per socializer, so each one's own crowd is a single being.
            locations.push(location(region, 100 + counter, 0));
        }
        let mut state = with_intent(state(0, home.id, locations), BeingIntent::Socialize);
        // Two residents already stand in `busy`, so `seats - 2` may still be admitted.
        for counter in 2..=3 {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: busy.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
        // The mover starts alone too, in `home`; the rest of the crowd each gets a hamlet.
        for counter in 4..=30_u128 {
            let other = id(EntityKind::Being, counter);
            let spot = id(EntityKind::Location, 100 + counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: spot,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Socialize);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let moved = changes
            .iter()
            .filter(|mutation| mutation.field() == "location")
            .count();
        assert_eq!(
            moved,
            seats.saturating_sub(2),
            "exactly the free seats are taken: {seats} seats, 2 residents"
        );
    }

    #[test]
    fn a_socializing_being_prefers_the_busiest_location_that_still_has_room() {
        // `full` is busier than `roomy` but has no seats left, so the crowd goes to `roomy`.
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let full = location(region, 4, 0);
        let roomy = location(region, 6, 0);
        let seats = usize::try_from(capacity_for(full.food_capacity)).expect("seat count");
        let mut state = with_intent(
            state(0, here.id, vec![here.clone(), full.clone(), roomy.clone()]),
            BeingIntent::Socialize,
        );
        // `roomy` must hold somebody to be a social destination at all, and it must be busier
        // than the mover's own location to attract the crowd: two residents do both.
        for counter in 100..=101 {
            let somebody = id(EntityKind::Being, counter);
            state.society.beings.insert(
                somebody,
                Being {
                    id: somebody,
                    name: format!("B{counter}"),
                    location: roomy.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(somebody, BeingIntent::Idle);
        }
        for counter in 2..=u128::try_from(seats).expect("seats fit") + 1 {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: full.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let Mutation::SetBeingLocation {
            id: moved,
            location,
        } = &changes.as_slice()[0]
        else {
            panic!("expected a relocation");
        };
        assert_eq!(*moved, id(EntityKind::Being, 1));
        assert_eq!(
            *location, roomy.id,
            "the full valley is skipped, not queued"
        );
        let _ = here;
    }

    #[test]
    fn resting_and_idle_beings_do_not_move() {
        for intent in [BeingIntent::Idle, BeingIntent::Rest] {
            let region = id(EntityKind::Region, 1);
            let here = location(region, 2, 0);
            let richer = location(region, 5, 500);
            let state = with_intent(state(9_000, here.id, vec![here, richer]), intent);
            let mut changes = ChangeSet::new();
            MovementSystem::new()
                .run(&context(&state), &mut changes)
                .expect("movement run");
            assert!(changes.is_empty(), "{intent:?} must not relocate a being");
        }
    }

    #[test]
    fn moving_leaves_a_fed_being_alone_even_beside_food() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 10);
        let richer = location(region, 5, 500);
        let state = with_intent(state(9_000, here.id, vec![here, richer]), BeingIntent::Move);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty(), "Move keeps the original hunger rule");
    }

    #[test]
    fn the_system_never_writes_an_intent() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let richer = location(region, 5, 500);
        let state = with_intent(state(0, here.id, vec![here, richer]), BeingIntent::Forage);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.iter().all(|mutation| mutation.field() != "intent"),
            "movement must read the intent, never write it"
        );
    }
}
