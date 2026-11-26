//! `frontier` (id 34): sea routes are charted, colonies are founded, species are met, and
//! expeditions depart.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::exploration::frontier`]. That module owns the record model,
//! the closed sets and the ceilings; this system decides *which* record gets written on a day.
//!
//! It does not give a being an ambition score or a world a galaxy map. A route is a fact about
//! two locations, a colony a fact about a region, a contact a fact about the world, and an
//! expedition a fact about a region and a being. Everything else the old engine kept on the
//! record — planet names, species names, the list of colony resources as free text — is prose, and
//! prose belongs to the narrative bypass (D-NARR-1), not to the causal log.
//!
//! # Order of business in one day
//!
//! 1. **Chart** — two locations may gain a route, at most one a day. A treaty route is charted
//!    while an alliance stands; otherwise a voyage is charted on its own odds.
//! 2. **Contact** — the world may meet a species, at most one a day.
//! 3. **Colony** — a region may found a colony, at most one a day.
//! 4. **Expedition** — a being may depart for another region, at most one a day.
//!
//! Charting comes first because a route is what makes the rest of the frontier reachable; the
//! expedition comes last because it is the only record that names a person and so the only one
//! whose actor can be gone by the end of the day.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Locations, regions and beings are visited in ascending
//! identifier order, and the only randomness is the system's own [`world_rng`] stream. Every loop
//! is capped, and the whole rule set is gated on the first tick of a local day.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::exploration::{self, FrontierLedger, frontier};
use crate::system::{System, SystemContext};

/// The registry id of the frontier system.
pub const SYSTEM_ID: SystemId = SystemId::new(34);

/// How often the frontier is looked at: every tick, so the day gate can hold the rules to once a
/// day.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The most routes one day may chart.
pub const MAX_ROUTES_PER_DAY: usize = 1;

/// The most species one day may meet.
pub const MAX_CONTACTS_PER_DAY: usize = 1;

/// The most colonies one day may found.
pub const MAX_COLONIES_PER_DAY: usize = 1;

/// The most expeditions one day may launch.
pub const MAX_EXPEDITIONS_PER_DAY: usize = 1;

/// How likely a treaty already in force is to become a route, in basis points.
///
/// The old engine's `TREATY_ROUTE_PROBABILITY = 0.4`, kept: an alliance that cannot be sailed is
/// only a promise.
pub const TREATY_ROUTE_PROBABILITY_BP: i32 = 4_000;

/// The declared metadata, kept in step with `docs/05-domain-runtime-contracts.md`.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// One full basis-point scale, for rolls compared against a `*_BP` probability.
const BP_SCALE: u32 = 10_000;

/// The identifier class of a charted route.
const ARTIFACT_ROUTE: u8 = 3;

/// The identifier class of a colony.
const ARTIFACT_COLONY: u8 = 4;

/// The identifier class of a species contact.
const ARTIFACT_CONTACT: u8 = 5;

/// The identifier class of an expedition.
const ARTIFACT_EXPEDITION: u8 = 6;

/// How many settlers a colony starts with, added to the roll's spread.
pub const COLONY_SETTLERS_BASE: u32 = 20;

/// The frontier system.
#[derive(Debug, Default, Clone, Copy)]
pub struct FrontierSystem;

impl FrontierSystem {
    /// A new frontier system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for FrontierSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        if u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0) == 0 {
            // Without a calendar there is no "once a day" to quote.
            return Ok(());
        }
        // A world with no region has no frontier to reach: inert, not broken (JOB-0042 §5.2).
        let Some(world) = crate::politics::world_subject(cx.state) else {
            return Ok(());
        };
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let day = crate::culture::day_of(cx.state, now);
        let mut frontier = FrontierLedger::fold(cx.state);
        let treaties = crate::politics::diplomacy::ledger(cx.state, now);

        write_routes(cx, &mut frontier, &treaties, day, world, &kinds, out)?;
        write_contacts(cx, &frontier, day, world, &kinds, out)?;
        write_colonies(cx, &mut frontier, day, &kinds, out)?;
        write_expeditions(cx, &mut frontier, day, &kinds, out)?;
        Ok(())
    }
}

/// The fact kinds this system needs, resolved once.
struct Kinds {
    route: KindId,
    colony: KindId,
    contact: KindId,
    expedition: KindId,
}

/// Resolve every kind, turning a naming failure into a system error.
fn kinds() -> Result<Kinds, SystemError> {
    Ok(Kinds {
        route: resolve(frontier::route_kind())?,
        colony: resolve(frontier::colony_kind())?,
        contact: resolve(frontier::contact_kind())?,
        expedition: resolve(frontier::expedition_kind())?,
    })
}

/// Resolve a fact kind, turning a naming failure into a system error.
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// Push one fact carrying `payload` about `subject`.
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// Draw one basis-point roll from `stream`, as the `i32` the rules take.
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// The lowest living identifier of `region`.
fn lowest_living(state: &crate::state::WorldState, region: EntityId) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .filter(|entry| crate::politics::region_of_being(state, entry.id) == Some(region))
        .map(|entry| entry.id)
        .min()
}

/// The lowest living identifier anywhere.
fn lowest_living_anywhere(state: &crate::state::WorldState) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .map(|entry| entry.id)
        .min()
}

/// Chart a route between two locations, at most once a day.
fn write_routes(
    cx: &SystemContext<'_>,
    frontier: &mut FrontierLedger,
    treaties: &crate::politics::diplomacy::DiplomacyLedger,
    day: u32,
    world: EntityId,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_ROUTES_PER_DAY == 0 || frontier.route_count() >= exploration::MAX_ROUTES {
        return Ok(());
    }
    let locations: Vec<EntityId> = cx.state.physical.locations.keys().copied().collect();
    if locations.len()
        < usize::try_from(exploration::MIN_LOCATIONS_FOR_ROUTES).unwrap_or(usize::MAX)
    {
        return Ok(());
    }
    let mut written = 0usize;
    // The pair is walked in ascending identifier order, so the same world always tries the same
    // pair first and no pair is offered twice a day.
    for index in 0..locations.len().saturating_sub(1) {
        if written >= MAX_ROUTES_PER_DAY {
            break;
        }
        let first = locations[index];
        let second = locations[index + 1];
        if frontier.route_between(first, second).is_some() {
            continue;
        }
        // A treaty route only exists while an alliance stands between the two locations' houses,
        // so the alliance is what the roll is against.
        let allied = match (
            crate::society::faction_of(cx.state, first),
            crate::society::faction_of(cx.state, second),
        ) {
            (Some(a), Some(b)) => treaties.allied(a, b),
            _ => false,
        };
        let mut stream = cx.rng.stream(first, Purpose::Event);
        let roll = draw(&mut stream)?;
        let chance = if allied {
            TREATY_ROUTE_PROBABILITY_BP
        } else {
            exploration::ROUTE_DISCOVER_PROBABILITY_BP
        };
        if i64::from(roll) > i64::from(chance) {
            continue;
        }
        let safety_roll = draw(&mut stream)?;
        let safety = exploration::safety_of(
            1u8.saturating_add(
                u8::try_from(safety_roll.rem_euclid(i32::from(exploration::MAX_ROUTE_SAFETY) + 1))
                    .unwrap_or(0),
            )
            .min(exploration::MAX_ROUTE_SAFETY),
        );
        let route = frontier::Route {
            route_id: exploration::artifact_id(ARTIFACT_ROUTE, day, first),
            from: first,
            to: second,
            safety,
            kind: if allied {
                frontier::RouteKind::Treaty
            } else {
                frontier::RouteKind::Voyage
            },
            day,
        };
        // A route hangs off the world's seat region: it connects two places, so neither of them
        // is the subject and both of them are mentioned.
        push(out, &kinds.route, world, route.to_payload());
        frontier.chart(route);
        written = written.saturating_add(1);
    }
    Ok(())
}

/// Let the world meet a species, at most once a day.
fn write_contacts(
    cx: &SystemContext<'_>,
    frontier: &FrontierLedger,
    day: u32,
    world: EntityId,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_CONTACTS_PER_DAY == 0 || frontier.contact_count() >= exploration::MAX_ALIEN_RACES {
        return Ok(());
    }
    let mut stream = cx.rng.stream(world, Purpose::Event);
    let roll = draw(&mut stream)?;
    if roll > exploration::FIRST_CONTACT_PROBABILITY_BP {
        return Ok(());
    }
    let tech_roll = draw(&mut stream)?;
    let stance_roll = draw(&mut stream)?;
    let tech_level = exploration::tech_of(
        1u8.saturating_add(
            u8::try_from(tech_roll.rem_euclid(i32::from(exploration::MAX_TECH_LEVEL) + 1))
                .unwrap_or(0),
        )
        .min(exploration::MAX_TECH_LEVEL),
    );
    let stance = frontier::Stance::from_code(u8::try_from(stance_roll.rem_euclid(5)).unwrap_or(0))
        .unwrap_or(frontier::Stance::Unknown);
    let contact = frontier::Contact {
        race_id: exploration::artifact_id(ARTIFACT_CONTACT, day, world),
        tech_level,
        stance,
        day,
    };
    push(out, &kinds.contact, world, contact.to_payload());
    Ok(())
}

/// Let a region with people found a colony, at most once a day.
fn write_colonies(
    cx: &SystemContext<'_>,
    frontier: &mut FrontierLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_COLONIES_PER_DAY == 0 || frontier.colony_count() >= exploration::MAX_COLONIES {
        return Ok(());
    }
    let mut written = 0usize;
    for region in cx.state.physical.regions.keys().copied() {
        if written >= MAX_COLONIES_PER_DAY {
            break;
        }
        if lowest_living(cx.state, region).is_none() {
            continue;
        }
        let mut stream = cx.rng.stream(region, Purpose::Population);
        let roll = draw(&mut stream)?;
        if roll > exploration::COLONY_FOUND_PROBABILITY_BP {
            continue;
        }
        let resource_roll = draw(&mut stream)?;
        let settlers_roll = draw(&mut stream)?;
        let resource = frontier::ResourceKind::from_code(
            u8::try_from(resource_roll.rem_euclid(8)).unwrap_or(0),
        )
        .unwrap_or(frontier::ResourceKind::Ore);
        let settlers = COLONY_SETTLERS_BASE
            .saturating_add(u32::try_from(settlers_roll.rem_euclid(200)).unwrap_or(0));
        let colony = frontier::Colony {
            colony_id: exploration::artifact_id(ARTIFACT_COLONY, day, region),
            mother: region,
            resource,
            population: settlers,
            day,
        };
        // A colony hangs off its mother region: it is founded by that region and it answers to it.
        push(out, &kinds.colony, region, colony.to_payload());
        frontier.settle(colony);
        written = written.saturating_add(1);
    }
    Ok(())
}

/// Let a being depart for another region, at most once a day.
fn write_expeditions(
    cx: &SystemContext<'_>,
    frontier: &mut FrontierLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_EXPEDITIONS_PER_DAY == 0 || frontier.expedition_count() >= exploration::MAX_EXPEDITIONS {
        return Ok(());
    }
    let Some(leader) = lowest_living_anywhere(cx.state) else {
        return Ok(());
    };
    let Some(home) = crate::politics::region_of_being(cx.state, leader) else {
        return Ok(());
    };
    let destinations: Vec<EntityId> = cx
        .state
        .physical
        .regions
        .keys()
        .copied()
        .filter(|region| *region != home)
        .collect();
    let Some(destination) = destinations.first().copied() else {
        return Ok(());
    };
    let mut stream = cx.rng.stream(leader, Purpose::Event);
    let roll = draw(&mut stream)?;
    if roll > exploration::EXPEDITION_PROBABILITY_BP {
        return Ok(());
    }
    if frontier
        .led_by(leader)
        .iter()
        .any(|entry| entry.destination == destination)
    {
        return Ok(());
    }
    let expedition = frontier::Expedition {
        expedition_id: exploration::artifact_id(ARTIFACT_EXPEDITION, day, leader),
        leader,
        destination,
        day,
    };
    push(out, &kinds.expedition, leader, expedition.to_payload());
    frontier.launch(expedition);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The system identifier is the one the registry expects.
    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(META.id.get(), 34);
    }

    /// The frontier writes facts only: it never moves a being or a settlement.
    #[test]
    fn the_system_writes_only_the_narrative_lens() {
        let writes = META.writes;
        assert_eq!(writes.len(), 1);
        assert!(writes.contains(&StateLens::Narrative));
    }

    /// The old engine's treaty probability is kept, and it stays inside the scale.
    #[test]
    fn the_treaty_route_probability_is_the_ported_one() {
        let ported = TREATY_ROUTE_PROBABILITY_BP;
        let scale = i32::try_from(BP_SCALE).unwrap_or(i32::MAX);
        assert_eq!(ported, 4_000);
        assert!(ported <= scale);
    }
}
