//! `customs` (id 26): regional customs, taboos, funeral rites and language.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::customs`]. The module owns the record model and the tables;
//! this system decides *which* record gets written on a tick.
//!
//! A region has no culture field and a being has no ethnicity field, and neither may grow one.
//! The customs of a region are therefore a **pure function of its identity**
//! ([`crate::customs::customs_for`]), and the system's job is only to publish that derivation as a
//! fact the first time it can. The same is true of the language: the dialect is derived from the
//! region, and the script only ever moves up the seven-rung ladder.
//!
//! # The two properties the capability is judged on
//!
//! **区域/族群映射完整** — [`crate::customs::missing_regions`] and
//! [`crate::customs::undescribed_languages`] are the query; they are empty exactly when every
//! region in the state has both records. Because the record is a derivation of the region, a
//! region that gains one cannot disagree with itself.
//!
//! **违反事件有界** — a being may break at most one taboo per local year
//! ([`crate::customs::CustomsLedger::violated_in`]), and the system additionally caps a tick at
//! [`crate::customs::MAX_TABOO_VIOLATIONS_PER_TICK`]. Both bounds are folds over the log, so a
//! restart cannot smuggle a second violation past them.
//!
//! # Order of business in one tick
//!
//! 1. **Rites** — every death gets the funeral rite its region prescribes, once.
//! 2. **Customs** — a region without one gets it, at most one region per tick.
//! 3. **Language** — a region without one gets its initial record; a region whose year's roll
//!    succeeds reforms its script.
//! 4. **Violations** — on the first day of a season, a being may break a taboo.
//!
//! Rites come first and run on **every** tick, not only the first tick of a day: a rite reacts to
//! a death the needs system committed, and a death is not a probability that needs a gate. The
//! other three arms are gated.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Regions and beings are visited in ascending identifier order,
//! and the only randomness is the system's own [`world_rng`] stream, keyed per region or per
//! being. Every loop is capped.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::customs::{
    self, CustomsLedger, LanguageCause, LanguageShift, RegionCustoms, Rite, TabooViolation,
};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

/// The registry id of the customs system.
pub const SYSTEM_ID: SystemId = SystemId::new(26);

/// How often customs are reviewed: every tick, so a death gets its rite on the day it happens.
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

/// The customs system.
#[derive(Debug, Default, Clone, Copy)]
pub struct CustomsSystem;

impl CustomsSystem {
    /// A new customs system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CustomsSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let customs_kind = resolve(customs::region_customs_kind())?;
        let violation_kind = resolve(customs::taboo_violated_kind())?;
        let rite_kind = resolve(customs::rite_kind())?;
        let language_kind = resolve(customs::language_kind())?;

        let day = crate::culture::day_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        let ledger = customs::ledger(cx.state, now);

        // A rite is not a probability: it reacts to a death fact committed earlier in the same
        // tick, so it runs on every tick and never waits for a gate.
        write_rites(cx, &ledger, day, &rite_kind, out);

        // Everything below is quoted per local year or per local season, so it works on the first
        // tick of a local day and leaves the other twenty-three ticks alone. Without this gate a
        // five-per-cent chance a year is rolled once a tick and becomes a certainty inside a day.
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        write_customs(cx, &ledger, day, &customs_kind, out);

        if days_per_year != 0 {
            write_languages(cx, &ledger, day, days_per_year, &language_kind, out)?;

            write_violations(cx, &ledger, now, day, days_per_year, &violation_kind, out)?;
        }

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

/// Honour every death of this tick with the rite its region prescribes, once per being.
fn write_rites(
    cx: &SystemContext<'_>,
    ledger: &CustomsLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut deaths: Vec<EntityId> = crate::life::deaths_this_tick(cx.events)
        .into_iter()
        .map(|event| event.subject())
        .collect();
    deaths.sort_unstable();
    deaths.dedup();
    let mut written = 0usize;
    for deceased in deaths {
        if written >= customs::MAX_RITES_PER_TICK {
            break;
        }
        // A rite is written once. The ledger is the permanent record of who has one, so a restart
        // cannot bury the same being twice.
        if ledger.has_rite(deceased) {
            continue;
        }
        let Some(region) = customs::region_of_being(cx.state, deceased) else {
            continue;
        };
        let rite = customs::customs_for(region).funeral;
        let record = Rite {
            being: deceased,
            region,
            rite,
            mourning_days: customs::mourning_days(rite),
            day,
        };
        // The deceased is the subject: the rite is about this being, and the being is still a
        // known entity after death (dead beings are kept for history).
        push(out, kind, deceased, record.to_payload());
        written = written.saturating_add(1);
    }
}

/// Publish the customs of a region that has none yet, at most one region per tick.
fn write_customs(
    cx: &SystemContext<'_>,
    ledger: &CustomsLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut written = 0usize;
    for region in customs::missing_regions(cx.state, ledger) {
        if written >= customs::MAX_CUSTOMS_PER_TICK {
            break;
        }
        let mut record = customs::customs_for(region);
        record.day = day;
        push(out, kind, region, record.to_payload());
        written = written.saturating_add(1);
    }
}

/// Give a region its language, and let a region that already has one reform its script.
fn write_languages(
    cx: &SystemContext<'_>,
    ledger: &CustomsLedger,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for region in customs::undescribed_languages(cx.state, ledger) {
        if written >= customs::MAX_LANGUAGE_PER_TICK {
            break;
        }
        let record = LanguageShift {
            region,
            dialect: customs::dialect_for(region),
            script: customs::initial_script_for(region),
            cause: LanguageCause::Established,
            day,
        };
        push(out, kind, region, record.to_payload());
        written = written.saturating_add(1);
    }
    if written >= customs::MAX_LANGUAGE_PER_TICK {
        return Ok(());
    }
    // A language only evolves on its region's own day of the year: rolling every day would turn
    // the old engine's five-per-cent chance a year into a certainty.
    let day_of_year = crate::culture::day_of_year(cx.state, cx.tick);
    for (region, current) in ledger.languages.iter() {
        if written >= customs::MAX_LANGUAGE_PER_TICK {
            break;
        }
        if current.script >= customs::SCRIPT_CODE_MAX {
            continue;
        }
        let roll_day = (region.raw() as u32) % days_per_year.max(1);
        if day_of_year != roll_day {
            continue;
        }
        let mut stream = cx.rng.stream(*region, Purpose::Culture);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > customs::LANGUAGE_EVOLVE_BP {
            continue;
        }
        let record = LanguageShift {
            region: *region,
            dialect: current.dialect,
            script: customs::next_script(current.script),
            cause: LanguageCause::Reform,
            day,
        };
        push(out, kind, *region, record.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// On the first day of a season, let a being break one of its region's taboos.
fn write_violations(
    cx: &SystemContext<'_>,
    ledger: &CustomsLedger,
    now: world_domain::Tick,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if customs::MAX_TABOO_VIOLATIONS_PER_TICK == 0 {
        return Ok(());
    }
    // The old engine scanned once a season. A season boundary in the local calendar is what keeps
    // a per-season chance from being rolled four hundred and eighty times a year.
    let day_of_year = crate::culture::day_of_year(cx.state, now);
    if !day_of_year.is_multiple_of(customs::DAYS_PER_SEASON) {
        return Ok(());
    }
    let year_start_day = day.saturating_sub(day_of_year);
    let mut written = 0usize;
    for being in cx.state.society.beings.values() {
        if written >= customs::MAX_TABOO_VIOLATIONS_PER_TICK {
            break;
        }
        if !being.alive {
            continue;
        }
        let Some(region) = customs::region_of_being(cx.state, being.id) else {
            continue;
        };
        // One violation per being per local year, answered by the log rather than by a flag.
        if ledger.violated_in(being.id, year_start_day, days_per_year) {
            continue;
        }
        let mut stream = cx.rng.stream(being.id, Purpose::Culture);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > customs::TABOO_VIOLATION_BP {
            continue;
        }
        let record = ledger
            .customs_of(region)
            .unwrap_or_else(|| customs::customs_for(region));
        let taboos = record.taboos();
        if taboos.is_empty() {
            continue;
        }
        let pick = draw(&mut stream)?;
        let index =
            usize::try_from(pick.rem_euclid(i32::try_from(taboos.len()).unwrap_or(1))).unwrap_or(0);
        let Some(taboo) = taboos.get(index).copied() else {
            continue;
        };
        let violation = TabooViolation {
            being: being.id,
            region,
            taboo,
            day,
        };
        push(out, kind, being.id, violation.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// A region's customs as the state can derive them, for callers that want one without the log.
#[must_use]
pub fn derived_customs(region: EntityId) -> RegionCustoms {
    customs::customs_for(region)
}

#[cfg(test)]
mod tests {
    use world_domain::{
        BasisPoints, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams, Payload,
        Tick, WorldId,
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

    fn world(regions: usize, beings: &[(u128, bool)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 260;
        state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("day");
        state.meta.clock.days_per_year = 360;
        for index in 1..=regions {
            let id = region(index as u128);
            state.physical.regions.insert(
                id,
                Region {
                    id,
                    name: format!("region-{index}"),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            );
            let town = place(index as u128);
            state.physical.locations.insert(
                town,
                Location {
                    id: town,
                    region: id,
                    name: format!("town-{index}"),
                    food_stock: Grams::new(800),
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::new(1),
                },
            );
        }
        for (counter, alive) in beings {
            let id = being(*counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being-{counter}"),
                    location: place(1),
                    hunger: BasisPoints::new(1_000),
                    energy: BasisPoints::new(8_000),
                    alive: *alive,
                },
            );
        }
        state
    }

    fn run_once(state: &mut WorldState, system: &CustomsSystem, events: &[EventEnvelope]) {
        let tick = state.meta.tick;
        let out = {
            let cx = SystemContext {
                state,
                tick,
                rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
                events,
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

    fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a EventEnvelope> {
        state
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str() == kind)
            .collect()
    }

    fn death_event(subject: EntityId, tick: u64) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_died_{}", subject.raw())).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(tick),
            EventSequence::new(1),
            KindId::new(crate::life::EVENT_KIND_DEATH).expect("kind"),
            EventActor::System(SystemId::new(2)),
            subject,
            Payload::new(Vec::new()),
            None,
        )
    }

    #[test]
    fn the_system_id_is_the_next_free_one() {
        assert_eq!(SYSTEM_ID.get(), 26);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.writes, &[StateLens::Narrative]);
    }

    #[test]
    fn the_registry_accepts_the_customs_system_and_it_stays_serial() {
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(CustomsSystem::new())])
            .expect("the customs descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence.ticks(), 1);
        assert!(
            !meta.parallel_safe,
            "customs writes the shared narrative log, so it cannot run beside another system"
        );
    }

    #[test]
    fn every_region_gets_customs_and_a_language() {
        let mut state = world(3, &[(1, true)]);
        let system = CustomsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 8) {
            run_once(&mut state, &system, &[]);
        }
        let ledger = customs::ledger(&state, state.meta.tick);
        assert!(customs::missing_regions(&state, &ledger).is_empty());
        assert!(customs::undescribed_languages(&state, &ledger).is_empty());
    }

    #[test]
    fn a_death_gets_the_rite_its_region_prescribes() {
        let mut state = world(1, &[(1, false)]);
        let system = CustomsSystem::new();
        let events = vec![death_event(being(1), state.meta.tick.get())];
        run_once(&mut state, &system, &events);
        let rites = facts(&state, customs::EVENT_KIND_RITE);
        assert_eq!(rites.len(), 1, "one death, one rite");
        let rite = Rite::from_event(rites[0]).expect("rite payload");
        assert_eq!(rite.being, being(1));
        assert_eq!(rite.region, region(1));
        assert_eq!(rite.rite, customs::customs_for(region(1)).funeral);
        assert_eq!(rite.mourning_days, customs::mourning_days(rite.rite));
    }

    #[test]
    fn a_rite_is_never_buried_twice() {
        let mut state = world(1, &[(1, false)]);
        let system = CustomsSystem::new();
        let events = vec![death_event(being(1), state.meta.tick.get())];
        run_once(&mut state, &system, &events);
        for _ in 0..(TICKS_PER_DAY * 2) {
            run_once(&mut state, &system, &events);
        }
        assert_eq!(facts(&state, customs::EVENT_KIND_RITE).len(), 1);
    }

    #[test]
    fn a_being_breaks_at_most_one_taboo_a_year() {
        let mut state = world(1, &[(1, true), (2, true), (3, true)]);
        let system = CustomsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 365) {
            run_once(&mut state, &system, &[]);
        }
        let ledger = customs::ledger(&state, state.meta.tick);
        for being in [being(1), being(2), being(3)] {
            let mut days: Vec<u32> = ledger
                .violations
                .iter()
                .filter(|violation| violation.being == being)
                .map(|violation| violation.day / 360)
                .collect();
            days.sort_unstable();
            let mut deduped = days.clone();
            deduped.dedup();
            assert_eq!(days, deduped, "a being broke two taboos in one year");
        }
    }

    #[test]
    fn a_language_only_ever_climbs_the_ladder() {
        let mut state = world(1, &[(1, true)]);
        let system = CustomsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 360 * 4) {
            run_once(&mut state, &system, &[]);
        }
        let ledger = customs::ledger(&state, state.meta.tick);
        let record = ledger.language_of(region(1)).expect("a language");
        assert!(record.script <= customs::SCRIPT_CODE_MAX);
        assert!(record.level() >= 1);
    }
}
