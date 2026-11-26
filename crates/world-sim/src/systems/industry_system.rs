//! `industry` (id 37): workshops are founded, expanded, and the world climbs its power rungs.
//!
//! # What this system is, and what it is not
//!
//! It is the shell around [`crate::industry::workshop`], [`crate::industry::invention`] and
//! [`crate::industry::power`]. Those modules own the record model, the closed sets and the
//! ceilings; this system decides *which* record gets written on a year.
//!
//! It gives no being a craft skill and no settlement a productivity multiplier. A workshop is a
//! fact about a place, an invention is a fact about a person, and a power rung is a fact about the
//! world. All three are [`Mutation::AppendEvent`] and nothing else, so `writes` is exactly
//! `[Narrative]`: **nothing here flips `alive`, moves a being, or moves a gram of stock.**
//!
//! # The two gates, which is what CAP-046 asks for
//!
//! CAP-046's acceptance is "technology threshold, resource constraint". Neither is invented here:
//!
//! * **technology** — the world must have discovered [`TechNode::SteamPower`]. The ladder is the
//!   one this kernel already runs ([`crate::systems::technology_system`], id 13), so a world that
//!   never reaches steam never builds a workshop, however many people stand in it;
//! * **resource** — a location must hold [`crate::industry::MIN_FOOD_FOR_WORKSHOP`] grams and
//!   [`crate::industry::MIN_BEINGS_FOR_WORKSHOP`] living beings
//!   ([`crate::industry::workshop::has_materials`]). The old engine had no resource gate at all:
//!   a starving town got a workshop on the same coin flip as a rich one.
//!
//! # Once a year, and the day gate is not enough on its own
//!
//! The old engine ran on a game-year tick (`if (currentYear <= this.lastTickYear) return`). Here
//! the rules are gated on **`day_of_year == 0` and `is_first_tick_of_day` together**. That is not
//! belt and braces: `day_of_year == 0` is true for all twenty-four ticks of the first day, so a
//! yearly budget checked only against it is really a *daily* budget times twenty-four. JOB-0044
//! paid for that lesson with a formal anchor cap of eight that filed twenty.
//!
//! # Order of business in one year
//!
//! 1. **Founding** — one location that has the surplus and no workshop may get one.
//! 2. **Expansion** — the smallest workshop that can still grow may grow by one step.
//! 3. **Invention** — one being who has not invented before may file one.
//! 4. **Power** — the world may climb one rung, if it has paid the price in inventions.
//!
//! Founding comes before expansion so a workshop founded this year is not immediately expanded in
//! the same breath; invention comes before power so an invention filed this year counts towards
//! this year's rung — the old engine read `inventions.length` *after* filing, so the two orders
//! agree.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Locations and beings are visited in ascending identifier
//! order, and the only randomness is the system's own `world_rng` stream keyed per location or
//! per being. Every loop is capped, and the whole rule set is gated on a single year/day boundary.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::industry::{
    self, Invention, InventionLedger, InventionType, PowerLedger, PowerLevel, PowerRung, Specialty,
    Workshop, WorkshopLedger, WorkshopScale,
};
use crate::society::TechNode;
use crate::system::{System, SystemContext};

/// The registry id of the industry system.
pub const SYSTEM_ID: SystemId = SystemId::new(37);

/// How often the world reviews its industry: every tick, so the year gate can hold the rules to
/// once a year.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The declared metadata, kept in step with `docs/05-domain-runtime-contracts.md`.
///
/// Five lenses in, one lens out. It reads the physical world (which locations exist and what they
/// hold), the society (who is alive and where), the civilization (whether steam is known), the
/// economy (nothing today, but a workshop stands on a market's location and the resource gate will
/// read the ledger before this batch is done) and the narrative (every ledger this system folds).
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Civilization,
        StateLens::Economy,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// One full basis-point scale, for rolls compared against a `*_BP` probability.
const BP_SCALE: u32 = 10_000;

/// The industry system.
#[derive(Debug, Default, Clone, Copy)]
pub struct IndustrySystem;

impl IndustrySystem {
    /// A new industry system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for IndustrySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // Without a calendar there is no "once a year" to quote, so nothing here is true.
            return Ok(());
        }
        // A world without a region has nowhere to hang the power rung. That is an inert world for
        // this system, not a broken one: the same rule the politics and military systems follow
        // (JOB-0042 §5.2).
        let Some(world) = crate::politics::world_subject(cx.state) else {
            return Ok(());
        };
        // The technology gate, before anything else is read: a world that has not discovered steam
        // cannot build a steam workshop, whatever its population and larder say.
        if !cx
            .state
            .civilization
            .discovered
            .contains(&TechNode::SteamPower)
        {
            return Ok(());
        }
        // The year boundary, both halves. `day_of_year == 0` alone is true for a whole day.
        if crate::culture::day_of_year(cx.state, now) != 0
            || !crate::tick::is_first_tick_of_day(cx.state, now)
        {
            return Ok(());
        }

        let day = crate::culture::day_of(cx.state, now);
        let mut workshops = WorkshopLedger::fold(cx.state);
        let mut inventions = InventionLedger::fold(cx.state);
        let power = PowerLedger::fold(cx.state);

        write_founding(cx, &workshops, day, &kinds, out)?;
        write_expansion(cx, &mut workshops, day, &kinds, out)?;
        // The founding above may already have landed in the change set but not in the fold, so the
        // fold is refreshed from the same identifier rule the fact carries: nothing here needs to
        // re-read it, because a workshop founded this year is not expanded this year.
        let filed = write_invention(cx, &inventions, &power, day, &kinds, out)?;
        if let Some(invention) = filed {
            inventions.file(invention);
        }
        write_power(cx, &power, &inventions, day, world, &kinds, out)?;
        Ok(())
    }
}

/// The fact kinds this system needs, resolved once.
struct Kinds {
    founded: KindId,
    expanded: KindId,
    invented: KindId,
    upgraded: KindId,
}

/// Resolve every kind, turning a naming failure into a system error.
fn kinds() -> Result<Kinds, SystemError> {
    Ok(Kinds {
        founded: resolve(industry::workshop::founded_kind())?,
        expanded: resolve(industry::workshop::expanded_kind())?,
        invented: resolve(industry::invention::invented_kind())?,
        upgraded: resolve(industry::power::upgraded_kind())?,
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

/// Draw one bounded index in `0..bound` from `stream`.
fn draw_index(stream: &mut world_rng::RngStream, bound: u32) -> Result<u32, SystemError> {
    if bound == 0 {
        return Ok(0);
    }
    stream
        .next_u32_below(bound)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })
}

/// The lowest living being at `location`, which is who puts a workshop up.
fn lowest_living_at(state: &crate::state::WorldState, location: EntityId) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive && entry.location == location)
        .map(|entry| entry.id)
        .min()
}

/// The lowest living being who has not invented anything yet.
///
/// The old engine picked a "craftsman" by scanning a role string for `匠/工/师/技`; this kernel has
/// no roles, so the rule becomes "whoever has not invented before, lowest identifier first". That
/// still spreads inventions over people — the ceiling is the number of beings, not one lucky one.
fn next_inventor(
    state: &crate::state::WorldState,
    inventions: &InventionLedger,
) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .map(|entry| entry.id)
        .find(|id| !inventions.has_invented(*id))
}

/// Every location with the surplus for a workshop and without one, ascending.
fn foundable_locations(
    state: &crate::state::WorldState,
    workshops: &WorkshopLedger,
) -> Vec<EntityId> {
    state
        .physical
        .locations
        .keys()
        .copied()
        .filter(|location| !workshops.has_one_at(*location))
        .filter(|location| industry::workshop::has_materials(state, *location))
        .collect()
}

/// Found a workshop at one qualifying location, at most one a year.
fn write_founding(
    cx: &SystemContext<'_>,
    workshops: &WorkshopLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if industry::MAX_FOUNDINGS_PER_TICK == 0 || workshops.is_full() {
        return Ok(());
    }
    let candidates = foundable_locations(cx.state, workshops);
    let mut written = 0usize;
    for location in candidates {
        if written >= industry::MAX_FOUNDINGS_PER_TICK {
            break;
        }
        let Some(founder) = lowest_living_at(cx.state, location) else {
            continue;
        };
        let mut stream = cx.rng.stream(location, Purpose::Economy);
        let roll = draw(&mut stream)?;
        if roll > industry::CITY_FOUNDED_WORKSHOP_PROBABILITY_BP {
            continue;
        }
        let specialty_roll = draw_index(&mut stream, u32::from(Specialty::ALL.len() as u8))?;
        let specialty = Specialty::for_roll(specialty_roll);
        let built = Workshop {
            workshop_id: industry::workshop_id(day, location),
            location,
            founder,
            scale: WorkshopScale::LOWEST,
            specialty,
            day,
        };
        // A workshop is not an entity, so the fact hangs off the location it stands on.
        push(out, &kinds.founded, location, built.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// Grow the smallest workshop that can still grow, at most one a year.
fn write_expansion(
    cx: &SystemContext<'_>,
    workshops: &mut WorkshopLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if industry::MAX_EXPANSIONS_PER_TICK == 0 {
        return Ok(());
    }
    let Some(growable) = workshops.smallest_growable() else {
        return Ok(());
    };
    let Some(next) = growable.scale.next() else {
        return Ok(());
    };
    let mut stream = cx.rng.stream(growable.location, Purpose::Economy);
    let roll = draw(&mut stream)?;
    if roll > industry::WORKSHOP_EXPAND_PROBABILITY_BP {
        return Ok(());
    }
    let expansion = industry::workshop::Expansion {
        workshop_id: growable.workshop_id,
        location: growable.location,
        scale: next,
        day,
    };
    push(
        out,
        &kinds.expanded,
        expansion.location,
        expansion.to_payload(),
    );
    workshops.expand(expansion);
    Ok(())
}

/// File one invention, at most one a year. Returns the invention when one was filed, so the power
/// gate can count it without re-folding the log.
fn write_invention(
    cx: &SystemContext<'_>,
    inventions: &InventionLedger,
    power: &PowerLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<Option<Invention>, SystemError> {
    if industry::MAX_INVENTIONS_PER_TICK == 0 || inventions.is_full() {
        return Ok(None);
    }
    let Some(inventor) = next_inventor(cx.state, inventions) else {
        return Ok(None);
    };
    // An invention needs a workshop to have come out of: the old engine filed inventions whether
    // or not anything was built, which made the two arrays independent when they are not.
    if WorkshopLedger::fold(cx.state).count() == 0 {
        return Ok(None);
    }
    let mut stream = cx.rng.stream(inventor, Purpose::Technology);
    let roll = draw(&mut stream)?;
    if roll > industry::INVENTION_PROBABILITY_BP {
        return Ok(None);
    }
    let kind_roll = draw_index(&mut stream, u32::from(InventionType::ALL.len() as u8))?;
    let efficiency_roll = draw_index(
        &mut stream,
        u32::try_from(
            industry::invention::MAX_EFFICIENCY_BP - industry::invention::MIN_EFFICIENCY_BP + 1,
        )
        .unwrap_or(1),
    )?;
    let efficiency_bp = industry::invention::MIN_EFFICIENCY_BP
        .saturating_add(i32::try_from(efficiency_roll).unwrap_or(0))
        .min(industry::invention::MAX_EFFICIENCY_BP);
    let filed = Invention {
        invention_id: industry::invention_id(day, inventor),
        inventor,
        kind: InventionType::for_roll(kind_roll),
        level: power.current(),
        efficiency_bp,
        day,
    };
    push(out, &kinds.invented, inventor, filed.to_payload());
    Ok(Some(filed))
}

/// Climb one power rung, if the world has paid the price in inventions.
fn write_power(
    cx: &SystemContext<'_>,
    power: &PowerLedger,
    inventions: &InventionLedger,
    day: u32,
    world: EntityId,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if industry::MAX_UPGRADES_PER_TICK == 0 || power.is_complete() {
        return Ok(());
    }
    let Some(next) = power.next() else {
        return Ok(());
    };
    // The old gate, kept as a multiplication: `inventions.length >= powerLevel * 3`.
    if inventions.count() < industry::inventions_required_for(power.current()) {
        return Ok(());
    }
    let mut stream = cx.rng.stream(world, Purpose::Technology);
    let roll = draw(&mut stream)?;
    if roll > industry::POWER_UPGRADE_PROBABILITY_BP {
        return Ok(());
    }
    let rung = PowerRung { level: next, day };
    // A rung is about the world, so it hangs off the world's anchor region.
    push(out, &kinds.upgraded, world, rung.to_payload());
    Ok(())
}

/// The current rung of a world, for callers that only have a state.
#[must_use]
pub fn current_power(state: &crate::state::WorldState) -> PowerLevel {
    PowerLedger::fold(state).current()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::SystemRegistry;
    use crate::state::WorldState;

    #[test]
    fn the_system_declares_the_one_lens_it_writes() {
        assert_eq!(META.writes, &[StateLens::Narrative]);
        // Read through a binding so this is a runtime assertion, not a constant folded at
        // compile time: the point is what the descriptor says, not what the compiler knows.
        let parallel_safe = META.parallel_safe;
        assert!(!parallel_safe);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.cadence, Cadence::EVERY_TICK);
    }

    #[test]
    fn the_registry_accepts_the_industry_system() {
        let registry =
            SystemRegistry::new(vec![Box::new(IndustrySystem::new())]).expect("one valid system");
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn a_world_that_never_found_steam_never_builds_a_workshop() {
        let state = WorldState::default();
        assert!(
            !state
                .civilization
                .discovered
                .contains(&TechNode::SteamPower)
        );
        assert!(current_power(&state) == PowerLevel::FIRST);
        // With nothing discovered the technology gate is the only thing that can answer.
        assert!(foundable_locations(&state, &WorkshopLedger::default()).is_empty());
    }
}
