//! `religion` (id 25): sects, conversions, conflicts, deification and the dharma era.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::religion`]. The module owns the record model, the tables and
//! the probability curves; this system decides *which* record gets written on a tick.
//!
//! It does not give a settlement a faith score or a being a piety field. [`crate::state::Being`]
//! has hunger, energy and a place, and nothing else, so the port derives its inputs from what the
//! state does carry: vigour stands in for wisdom ([`religion::wisdom_of`]), an empty granary
//! stands in for the old engine's plague year ([`religion::famine`]), and a strong faction stands
//! in for civil unrest ([`religion::dharma_signal`]). Everything else is a fact.
//!
//! # The two properties the capability is judged on
//!
//! **教派冲突不重复** — a pair of opposed sects may be narrated once per local year, and the
//! memory of that is a fold over the committed log ([`religion::ReligionLedger::conflicted`]),
//! not a mutable set that a restart would lose. The fact also carries its year, so an auditor can
//! check the rule without knowing the calendar.
//!
//! **信仰状态可追溯** — the belief of a region on any day is
//! [`religion::ReligionLedger::belief_in`], a pure query over the founding and conversion facts.
//! Nothing is written back, so a replay reaches the same belief.
//!
//! # Order of business in one tick
//!
//! 1. **Dharma** — the era turns when the world's signal changes, at most once per tick.
//! 2. **Founding** — a region with a crowd may found a faith, at most once per region per year.
//! 3. **Conversion** — an existing sect may gain ground, at most once per sect per year.
//! 4. **Conflict** — two opposed, competitive sects may be narrated, at most once per year.
//! 5. **Deification** — a dead being may ascend, at most once per tick.
//!
//! Dharma comes first because the founded-in-this-tick facts should already be read under the era
//! they were born into; deification comes last because it reacts to a death the needs system
//! committed earlier in the same tick or on any earlier tick.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Regions, sects and beings are visited in ascending identifier
//! order, and the only randomness is the system's own [`world_rng`] stream, keyed per region or
//! per being. Every loop is capped.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::religion::{self, Deity, DharmaShift, ReligionLedger};
use crate::system::{System, SystemContext};

/// The registry id of the religion system.
pub const SYSTEM_ID: SystemId = SystemId::new(25);

/// How often the faith is reviewed: every tick, so a death is seen on the day it happens.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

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

/// The influence a brand new sect starts with, before the roll's spread is added.
///
/// The old engine's `20 + floor(rand * 15)`.
pub const FOUNDING_INFLUENCE_BASE: u8 = 20;

/// The regional influence a brand new sect starts with, before the roll's spread is added.
///
/// The old engine's `25 + floor(rand * 15)`.
pub const FOUNDING_REGION_BASE: u8 = 25;

/// How wide the founding roll's spread is.
pub const FOUNDING_SPREAD: i32 = 15;

/// The religion system.
#[derive(Debug, Default, Clone, Copy)]
pub struct ReligionSystem;

impl ReligionSystem {
    /// A new religion system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ReligionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let sect_kind = resolve(religion::sect_founded_kind())?;
        let conversion_kind = resolve(religion::conversion_kind())?;
        let conflict_kind = resolve(religion::conflict_kind())?;
        let deity_kind = resolve(religion::deity_kind())?;
        let dharma_kind = resolve(religion::dharma_kind())?;

        let day = crate::culture::day_of(cx.state, now);
        let year = crate::culture::year_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // Without a calendar nothing here can be quoted per year, so nothing here is true.
            return Ok(());
        }
        let ledger = religion::ledger(cx.state, now);

        // Every rule in this module is quoted per local year, so the whole system works on the
        // first tick of a local day and leaves the other twenty-three ticks alone. Without this
        // gate a fifteen-per-cent chance a year is rolled once a tick and becomes a certainty
        // before the first season is over.
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        write_dharma(cx, &ledger, day, &dharma_kind, out);

        write_foundings(cx, &ledger, day, days_per_year, &sect_kind, out)?;

        write_conversions(cx, &ledger, day, days_per_year, &conversion_kind, out)?;

        write_conflicts(cx, &ledger, day, year, days_per_year, &conflict_kind, out);

        write_deifications(cx, &ledger, day, &deity_kind, out)?;

        Ok(())
    }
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

/// A starting influence: `base` plus the roll's spread, clamped to the module's scale.
fn spread(base: u8, roll: i32) -> u8 {
    let span = roll.rem_euclid(FOUNDING_SPREAD);
    let scaled = u8::try_from(span).unwrap_or(0);
    base.saturating_add(scaled).min(religion::MAX_INFLUENCE)
}

/// Turn the dharma era when the world's signal says so.
fn write_dharma(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    if religion::MAX_DHARMA_PER_TICK == 0 {
        return;
    }
    let Some(subject) = religion::world_subject(cx.state) else {
        return;
    };
    let phase = ledger.phase();
    let signal = religion::dharma_signal(cx.state);
    let Some(next) = religion::dharma_transition(phase, signal) else {
        return;
    };
    // The table is a function of (phase, signal) and never returns the phase it was given, so
    // this cannot loop; the guard is here so a future table that returns the same phase does not
    // narrate a turn that did not happen.
    if next == phase {
        return;
    }
    let shift = DharmaShift { phase: next, day };
    push(out, kind, subject, shift.to_payload());
}

/// Let a region with a crowd found a faith, at most once per region per year.
fn write_foundings(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if religion::MAX_SECTS_PER_TICK == 0 {
        return Ok(());
    }
    let dharma_ending = ledger.phase() == religion::DharmaPhase::Declining;
    let famine = religion::famine(cx.state);
    let total_influence = ledger.total_influence(days_per_year, day);
    let chance = religion::founding_chance_bp(dharma_ending, famine, total_influence);
    let mut written = 0usize;
    for (region, crowd) in religion::founding_candidates(cx.state, ledger) {
        if written >= religion::MAX_SECTS_PER_TICK {
            break;
        }
        if ledger.region_founded_this_year(region, days_per_year, day) {
            continue;
        }
        let Some(founder) = religion::founder_in(cx.state, region) else {
            continue;
        };
        let mut stream = cx.rng.stream(region, Purpose::Religion);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > chance {
            continue;
        }
        let influence_roll = draw(&mut stream)?;
        let region_roll = draw(&mut stream)?;
        let _ = crowd;
        let sect = religion::Sect {
            sect_id: religion::sect_id_for(day, region),
            founder,
            region,
            alignment: religion::alignment_for(founder),
            influence: spread(FOUNDING_INFLUENCE_BASE, influence_roll),
            region_influence: spread(FOUNDING_REGION_BASE, region_roll),
            founded_day: day,
        };
        // A founding is filed under the region it happened in: the region is the subject that
        // pays for the faith, and it exists whether or not its founder is still alive.
        push(out, kind, region, sect.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// Let an existing sect gain ground, at most once per sect per year.
fn write_conversions(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if religion::MAX_CONVERSIONS_PER_TICK == 0 {
        return Ok(());
    }
    let dharma_ending = ledger.phase() == religion::DharmaPhase::Declining;
    let famine = religion::famine(cx.state);
    let mut written = 0usize;
    for (sect_id, region) in religion::conversion_candidates(ledger, day) {
        if written >= religion::MAX_CONVERSIONS_PER_TICK {
            break;
        }
        if ledger.converted_this_year(sect_id, days_per_year, day) {
            continue;
        }
        let crowd = religion::crowd_in(cx.state, region);
        let chance = religion::conversion_chance_bp(dharma_ending, famine, crowd);
        let mut stream = cx.rng.stream(region, Purpose::Religion);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > chance {
            continue;
        }
        let gain_roll = draw(&mut stream)?;
        let gain = religion::conversion_gain(gain_roll);
        if gain == 0 {
            continue;
        }
        let conversion = religion::Conversion {
            sect_id,
            region,
            gain,
            day,
        };
        push(out, kind, region, conversion.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// Narrate a conflict between two opposed, competitive sects, at most once per pair per year.
fn write_conflicts(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    year: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    if religion::MAX_CONFLICTS_PER_TICK == 0 {
        return;
    }
    for conflict in religion::conflict_candidates(cx.state, ledger, days_per_year, day, year) {
        // A conflict is filed under the region the two compete in, which is the entity that can
        // be fought over.
        push(out, kind, conflict.region, conflict.to_payload());
    }
}

/// Let a dead being ascend, if its standing and its sect's claim are enough.
fn write_deifications(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if religion::MAX_DEITIES_PER_TICK == 0 {
        return Ok(());
    }
    if ledger.deities.len() >= religion::MAX_DEITIES {
        return Ok(());
    }
    let mut written = 0usize;
    for being in cx.state.society.beings.values() {
        if written >= religion::MAX_DEITIES_PER_TICK {
            break;
        }
        // Only the dead can be deified, and only once: the second half is the ledger's permanent
        // deification map, so a restart cannot produce a second ascension of one ancestor.
        if being.alive || ledger.is_deified(being.id) {
            continue;
        }
        let carrier = ledger.sect_founded_by(being.id);
        let wisdom = religion::wisdom_of(being.energy.get());
        let chance = religion::deify_probability_bp(carrier.is_some(), wisdom);
        let mut stream = cx.rng.stream(being.id, Purpose::Religion);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > chance {
            continue;
        }
        let deity = Deity {
            being: being.id,
            sect_id: carrier.map_or(religion::NO_SECT, |sect| sect.sect_id),
            day,
        };
        push(out, kind, being.id, deity.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use world_domain::{
        BasisPoints, EntityKind, EventEnvelope, EventId, Grams, Payload, Tick, WorldId,
    };

    use super::*;
    use crate::applier::{ApplyContext, apply};
    use crate::state::{Being, Location, Region, WorldState};
    use crate::system::RngScope;

    const TICKS_PER_DAY: u64 = 24;

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("test region")
    }

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("test being")
    }

    fn place(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("test location")
    }

    fn world(beings: &[(u128, i32, bool)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 250;
        state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("day");
        state.meta.clock.days_per_year = 360;
        let north = region(1);
        state.physical.regions.insert(
            north,
            Region {
                id: north,
                name: "north".to_string(),
                climate_code: 8,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        let town = place(1);
        state.physical.locations.insert(
            town,
            Location {
                id: town,
                region: north,
                name: "town".to_string(),
                food_stock: Grams::new(800),
                food_capacity: Grams::new(1_000),
                regen_per_tick: Grams::new(1),
            },
        );
        for (counter, energy, alive) in beings {
            let id = being(*counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being-{counter}"),
                    location: town,
                    hunger: BasisPoints::new(1_000),
                    energy: BasisPoints::new(*energy),
                    alive: *alive,
                },
            );
        }
        state
    }

    fn run_once(state: &mut WorldState, system: &ReligionSystem) {
        let tick = state.meta.tick;
        let out = {
            let cx = SystemContext {
                state,
                tick,
                rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
                events: &[],
            };
            let mut changes = ChangeSet::default();
            system.run(&cx, &mut changes).expect("run");
            changes
        };
        apply(
            state,
            &out,
            &ApplyContext::new(tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("apply");
        state.meta.tick = tick.next();
    }

    fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
        let sequence = state.narrative.next_sequence;
        let event = EventEnvelope::new(
            EventId::new(format!("evt_{}", sequence.get())).expect("event id"),
            WorldId::from_bytes([0; 16]),
            state.meta.tick,
            sequence,
            KindId::new(kind).expect("kind"),
            EventActor::System(SYSTEM_ID),
            subject,
            Payload::new(payload),
            None,
        );
        state.narrative.next_sequence = sequence.checked_next().expect("sequence");
        state.narrative.events.push(event);
    }

    fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a EventEnvelope> {
        state
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str() == kind)
            .collect()
    }

    #[test]
    fn the_system_id_is_the_next_free_one() {
        assert_eq!(SYSTEM_ID.get(), 25);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.writes, &[StateLens::Narrative]);
    }

    #[test]
    fn the_registry_accepts_the_religion_system_and_it_stays_serial() {
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(ReligionSystem::new())])
            .expect("the religion descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence.ticks(), 1);
        assert!(
            !meta.parallel_safe,
            "religion writes the shared narrative log, so it cannot run beside another system"
        );
    }

    #[test]
    fn nothing_is_written_off_the_first_tick_of_a_day() {
        // The day gate: a world at tick one is not the first tick of a day, so even a being
        // that is certain to be deified stays a mortal.
        let mut state = world(&[(1, 10_000, false)]);
        state.meta.tick = Tick::new(1);
        let system = ReligionSystem::new();
        run_once(&mut state, &system);
        assert!(facts(&state, religion::EVENT_KIND_DEITY_ASCENDED).is_empty());
    }

    #[test]
    fn only_the_first_tick_of_a_day_can_narrate_a_year_rule() {
        // The day gate is the difference between "once a year" and "once a tick". The dharma arm
        // is the deterministic one: a famine world with no recorded phase is certain to turn on
        // its first opportunity, so where the fact appears says exactly where the gate is.
        let mut state = world(&[(1, 10_000, true)]);
        state.meta.clock.days_per_year = 360;
        let town = place(1);
        state
            .physical
            .locations
            .get_mut(&town)
            .expect("the town")
            .food_stock = Grams::ZERO;
        let system = ReligionSystem::new();

        // Tick one is not the first tick of its local day, so the year rule must not fire.
        state.meta.tick = Tick::new(1);
        run_once(&mut state, &system);
        assert!(
            facts(&state, religion::EVENT_KIND_DHARMA).is_empty(),
            "a tick that is not the first of its day must narrate no year rule"
        );

        // The first tick of the next day is the first opportunity, and it must take it.
        state.meta.tick = Tick::new(TICKS_PER_DAY);
        run_once(&mut state, &system);
        assert_eq!(
            facts(&state, religion::EVENT_KIND_DHARMA).len(),
            1,
            "the first tick of a day is where a year rule is allowed to fire"
        );

        // Every other tick of the following days stays silent: the gate is a gate, not a hint.
        for _ in 0..(TICKS_PER_DAY * 3) {
            let before = facts(&state, religion::EVENT_KIND_DHARMA).len();
            let tick = state.meta.tick;
            run_once(&mut state, &system);
            if !crate::tick::is_first_tick_of_day(&state, tick) {
                assert_eq!(
                    before,
                    facts(&state, religion::EVENT_KIND_DHARMA).len(),
                    "tick {} is not the first of its day, so no year rule may fire there",
                    tick.get()
                );
            }
        }
    }

    #[test]
    fn a_dead_founder_is_deified_exactly_once() {
        let mut state = world(&[(1, 10_000, false)]);
        let system = ReligionSystem::new();
        for _ in 0..(TICKS_PER_DAY * 400) {
            run_once(&mut state, &system);
        }
        let ascended = facts(&state, religion::EVENT_KIND_DEITY_ASCENDED);
        assert_eq!(ascended.len(), 1, "a being ascends at most once");
        assert_eq!(ascended[0].subject(), being(1));
        let deity = Deity::from_event(ascended[0]).expect("deity payload");
        assert_eq!(deity.being, being(1));
        assert_eq!(deity.sect_id, religion::NO_SECT);
    }

    #[test]
    fn a_founding_is_filed_under_the_region_and_names_a_living_founder() {
        let mut state = world(&[(1, 10_000, true), (2, 9_000, true), (3, 8_000, true)]);
        let system = ReligionSystem::new();
        for _ in 0..(TICKS_PER_DAY * 4_000) {
            run_once(&mut state, &system);
        }
        let founded = facts(&state, religion::EVENT_KIND_SECT_FOUNDED);
        assert!(!founded.is_empty(), "a crowded region founds a faith");
        for event in founded {
            assert_eq!(event.subject().raw(), region(1).raw());
            let sect = religion::Sect::from_event(event).expect("sect payload");
            assert_eq!(sect.region, region(1));
            assert!(sect.influence >= FOUNDING_INFLUENCE_BASE);
            assert!(sect.influence <= religion::MAX_INFLUENCE);
            assert!(sect.region_influence >= FOUNDING_REGION_BASE);
        }
    }

    #[test]
    fn a_region_founds_at_most_one_sect_per_local_year() {
        let mut state = world(&[(1, 10_000, true), (2, 9_000, true), (3, 8_000, true)]);
        let system = ReligionSystem::new();
        for _ in 0..(TICKS_PER_DAY * 360) {
            run_once(&mut state, &system);
        }
        let ledger = religion::ledger(&state, state.meta.tick);
        let mut per_year: Vec<u32> = ledger
            .sects
            .values()
            .map(|sect| religion::year_of_day(360, sect.founded_day))
            .collect();
        per_year.sort_unstable();
        per_year.dedup();
        assert_eq!(
            per_year.len(),
            ledger.sects.len(),
            "a second sect in one year would share a founding year"
        );
    }

    #[test]
    fn a_conflict_pair_is_narrated_at_most_once_a_year() {
        let mut state = world(&[(1, 10_000, true)]);
        // Two opposed sects, both strong in the same region.
        for (sect_id, alignment) in [
            (7u64, religion::Alignment::Righteous),
            (9u64, religion::Alignment::Wicked),
        ] {
            plant(
                &mut state,
                religion::EVENT_KIND_SECT_FOUNDED,
                region(1),
                religion::Sect {
                    sect_id,
                    founder: being(1),
                    region: region(1),
                    alignment,
                    influence: 60,
                    region_influence: 60,
                    founded_day: 0,
                }
                .to_payload(),
            );
        }
        let system = ReligionSystem::new();
        for _ in 0..(TICKS_PER_DAY * 40) {
            run_once(&mut state, &system);
        }
        let conflicts = facts(&state, religion::EVENT_KIND_CONFLICT);
        let mut keys: Vec<(u64, u64, u32)> = conflicts
            .iter()
            .filter_map(|event| religion::Conflict::from_event(event))
            .map(|conflict| (conflict.a, conflict.b, conflict.year))
            .collect();
        keys.sort_unstable();
        let mut deduped = keys.clone();
        deduped.dedup();
        assert!(!keys.is_empty(), "opposed competitive sects must fight");
        assert_eq!(keys, deduped, "a pair must be narrated at most once a year");
    }
}
