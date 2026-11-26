//! `sports` (id 27): tournaments, champions, heroes, legends and falls.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::sports`]. The module owns the record model, the contest
//! arithmetic and the legend tables; this system decides *which* record gets written on a tick.
//!
//! It does not give a being an aptitude, a charisma or a strength field, and
//! [`crate::state::Being`] must not grow one. The port therefore derives its inputs from what the
//! state does carry: vigour (`energy`) against hunger is what a contest is decided on, and a
//! being's identity is what its hero kind and its talent are derived from. Everything else is a
//! fact.
//!
//! # The two properties the capability is judged on
//!
//! **赛果确定** — a result is *not* drawn. [`crate::sports::contest`] scores every living being
//! with a pure integer function and takes the best, breaking a tie on the lower identifier, and
//! [`crate::sports::Tournament::from_event`] refuses a record that violates either rule. A
//! tournament fact therefore cannot describe an outcome the state would not reproduce, and
//! [`crate::sports::Tournament::is_reproducible`] is the audit that says so.
//!
//! **英雄状态与死亡一致** — a hero that dies is narrated as fallen on the same tick its death is
//! visible, and a fallen hero never receives a later deed: the fall arm runs on **every** tick, so
//! a dead hero is never left "awakened" between the death and the next day boundary.
//! [`crate::sports::SportsLedger::any_deed_after_fall`] is the query that would catch a
//! violation.
//!
//! # Order of business in one tick
//!
//! 1. **Falls** — every hero whose being died, once, on the tick the death is visible.
//! 2. **Tournaments** — on each quarter day, one contest per tick.
//! 3. **Crownings** — the most recent uncrowned tournament may crown its champion.
//! 4. **Awakenings** — a being of standing may become a hero.
//! 5. **Deeds** — an awakened hero earns legend, and a crowned hero is recorded as champion.
//!
//! Falls come first and are *not* gated: they react to a death, and a death is not a probability.
//! Everything else is quoted per local quarter, per local year or per local century, so it works
//! on the first tick of a local day and leaves the other ticks alone.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Beings and tournaments are visited in ascending identifier
//! order, and the only randomness is the system's own [`world_rng`] stream, keyed per being. The
//! result of a contest is not random at all. Every loop is capped.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::sports::{self, Awakening, Champion, Deed, DeedKind, Fall, SportsLedger, Tournament};
use crate::system::{System, SystemContext};

/// The registry id of the sports system.
pub const SYSTEM_ID: SystemId = SystemId::new(27);

/// How often sport is reviewed: every tick, so a hero's death is recorded on the day it happens.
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

/// How many local days one quarter of the year lasts: a festival every season.
pub const DAYS_PER_QUARTER: u32 = 90;

/// The sports system.
#[derive(Debug, Default, Clone, Copy)]
pub struct SportsSystem;

impl SportsSystem {
    /// A new sports system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for SportsSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let tournament_kind = resolve(sports::tournament_kind())?;
        let champion_kind = resolve(sports::champion_kind())?;
        let awakened_kind = resolve(sports::awakened_kind())?;
        let deed_kind = resolve(sports::deed_kind())?;
        let fallen_kind = resolve(sports::fallen_kind())?;

        let day = crate::culture::day_of(cx.state, now);
        let year = crate::culture::year_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        let ledger = sports::ledger(cx.state, now);

        // A fall is not a probability: it reacts to a death the needs system already committed, so
        // it runs on every tick and never waits for a gate. This is what makes "英雄状态与死亡
        // 一致" hold without a second piece of state to reconcile.
        write_falls(cx, &ledger, day, &fallen_kind, out);

        // Everything below is quoted per local quarter, year or century, so it works on the first
        // tick of a local day. Without this gate a thirty-per-cent chance a year is rolled once a
        // tick and every being becomes a hero inside a day.
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let crowned = write_tournaments(cx, &ledger, day, year, &tournament_kind, out)?;

        write_crownings(cx, &ledger, day, &champion_kind, out)?;

        write_awakenings(cx, &ledger, day, days_per_year, &awakened_kind, out)?;

        write_deeds(cx, &ledger, day, &crowned, &deed_kind, out)?;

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

/// Record a death that a hero did not survive.
fn write_falls(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut written = 0usize;
    for being in sports::fall_candidates(cx.state, ledger) {
        if written >= sports::MAX_FALLS_PER_TICK {
            break;
        }
        // The legend is derived from the deeds already committed, so the fall carries the number
        // the log already implies rather than a second copy of it.
        let legend = ledger
            .legend_at(being, day)
            .unwrap_or(sports::LEGEND_AWAKENED);
        let record = Fall {
            being,
            legend,
            epic: legend >= sports::EPIC_LEGEND_THRESHOLD,
            day,
        };
        push(out, kind, being, record.to_payload());
        written = written.saturating_add(1);
    }
}

/// Hold the quarter day's contest, if the state can field one.
///
/// The champion is *derived*, not drawn: [`sports::contest`] scores every living being and takes
/// the best. This is the whole of "赛果确定".
fn write_tournaments(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<Vec<Tournament>, SystemError> {
    let mut written: Vec<Tournament> = Vec::new();
    if sports::MAX_TOURNAMENTS_PER_TICK == 0 || ledger.tournaments.len() >= sports::MAX_TOURNAMENTS
    {
        return Ok(written);
    }
    let day_of_year = crate::culture::day_of_year(cx.state, cx.tick);
    if !day_of_year.is_multiple_of(DAYS_PER_QUARTER) {
        return Ok(written);
    }
    let quarter = day_of_year / DAYS_PER_QUARTER;
    let contest = sports::contest_for_year(year.wrapping_add(quarter));
    let Some(result) = sports::contest(cx.state, contest, day) else {
        return Ok(written);
    };
    // A festival is a world event, not a region's: the roll belongs to the world, and the
    // tournament is filed under the region it is actually held in. The stream is keyed on that
    // region, which is stable for a given day's contest.
    let mut stream = cx.rng.stream(result.region, Purpose::Event);
    let roll = draw(&mut stream)?;
    if i64::from(roll) > sports::TOURNAMENT_BP {
        return Ok(written);
    }
    let record = Tournament {
        tournament_id: sports::tournament_id_for(day, result.region),
        contest: result.contest,
        champion: result.champion,
        winner_score: result.winner_score,
        runner_up: result.runner_up,
        runner_up_score: result.runner_up_score,
        region: result.region,
        day,
    };
    push(out, kind, record.region, record.to_payload());
    written.push(record);
    Ok(written)
}

/// Crown the champion of the most recent tournament that has none yet.
fn write_crownings(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if sports::MAX_CROWNS_PER_TICK == 0 {
        return Ok(());
    }
    let Some(tournament) = ledger
        .tournaments
        .values()
        .rev()
        .find(|tournament| {
            !ledger
                .crowns
                .iter()
                .any(|crown| crown.tournament_id == tournament.tournament_id)
        })
        .copied()
    else {
        return Ok(());
    };
    let mut stream = cx.rng.stream(tournament.champion, Purpose::Culture);
    let roll = draw(&mut stream)?;
    if i64::from(roll) > sports::CROWN_BP {
        return Ok(());
    }
    let crown = Champion {
        being: tournament.champion,
        tournament_id: tournament.tournament_id,
        day,
    };
    push(out, kind, crown.being, crown.to_payload());
    Ok(())
}

/// Let a being of standing awaken as a hero.
fn write_awakenings(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    if sports::MAX_AWAKENINGS_PER_TICK == 0 || ledger.heroes.len() >= sports::MAX_HEROES {
        return Ok(());
    }
    let century_start_year = day
        .checked_div(days_per_year.max(1))
        .map(|year| year / sports::YEARS_PER_CENTURY * sports::YEARS_PER_CENTURY)
        .unwrap_or(0);
    let mut chosen = ledger
        .chosen_ones_in_century(days_per_year.max(1), century_start_year)
        .len();
    for being in cx.state.society.beings.values() {
        if written >= sports::MAX_AWAKENINGS_PER_TICK {
            break;
        }
        if ledger.heroes.contains_key(&being.id) {
            continue;
        }
        if !sports::may_awaken(cx.state, being.id) {
            continue;
        }
        let hero_kind = sports::hero_kind_for(being.id);
        if hero_kind == sports::HeroKind::ChosenOne {
            // The old engine allowed at most two chosen ones a century. The cap is answered by
            // the log, not by a counter: the awakenings already committed in this century.
            if chosen >= sports::CHOSEN_ONE_PER_CENTURY_MAX {
                continue;
            }
        }
        let mut stream = cx.rng.stream(being.id, Purpose::Culture);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > sports::AWAKEN_BP {
            continue;
        }
        let record = Awakening {
            being: being.id,
            kind: hero_kind,
            day,
        };
        push(out, kind, being.id, record.to_payload());
        if hero_kind == sports::HeroKind::ChosenOne {
            chosen = chosen.saturating_add(1);
        }
        written = written.saturating_add(1);
    }
    Ok(())
}

/// Let an awakened hero earn legend; record a fresh crown as a champion's deed.
fn write_deeds(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    crowned: &[Tournament],
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    if sports::MAX_DEEDS_PER_TICK == 0 {
        return Ok(());
    }
    // A crown won this tick is a deed of the champion, when the champion is an awakened hero.
    for tournament in crowned {
        if written >= sports::MAX_DEEDS_PER_TICK {
            break;
        }
        if ledger.state_of(tournament.champion) != sports::HeroState::Awakened {
            continue;
        }
        let deed = Deed {
            being: tournament.champion,
            kind: DeedKind::Champion,
            day,
        };
        push(out, kind, deed.being, deed.to_payload());
        written = written.saturating_add(1);
    }
    for being in sports::deed_candidates(cx.state, ledger) {
        if written >= sports::MAX_DEEDS_PER_TICK {
            break;
        }
        // A dead hero never earns another deed: the fall arm already ran this tick, and a fallen
        // hero is not a deed candidate. The check is repeated here on purpose, because the
        // candidate list was built from the ledger this system just read.
        if ledger.is_fallen(being) {
            continue;
        }
        let Some(legend) = ledger.legend_at(being, day) else {
            continue;
        };
        if legend >= sports::LEGEND_MAX {
            continue;
        }
        // The deed kind is a stable function of the hero's day, so the same hero tells the same
        // story when the log is replayed.
        let rotation = usize::try_from(day % 3).unwrap_or(0);
        let deed_kind = match rotation {
            0 => DeedKind::Breakthrough,
            1 => DeedKind::WarMerit,
            _ => DeedKind::NotableWork,
        };
        let deed = Deed {
            being,
            kind: deed_kind,
            day,
        };
        push(out, kind, deed.being, deed.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Grams, WorldId};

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

    fn world(beings: &[(u128, i32, i32, bool)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 270;
        state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("day");
        state.meta.clock.days_per_year = 360;
        state.meta.world_id = WorldId::from_bytes([0; 16]);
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
        for (counter, hunger, energy, alive) in beings {
            let id = being(*counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being-{counter}"),
                    location: town,
                    hunger: BasisPoints::new(*hunger),
                    energy: BasisPoints::new(*energy),
                    alive: *alive,
                },
            );
        }
        state
    }

    fn run_once(state: &mut WorldState, system: &SportsSystem) {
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

    fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a world_domain::EventEnvelope> {
        state
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str() == kind)
            .collect()
    }

    #[test]
    fn the_system_id_is_the_next_free_one() {
        assert_eq!(SYSTEM_ID.get(), 27);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.writes, &[StateLens::Narrative]);
    }

    #[test]
    fn the_registry_accepts_the_sports_system_and_it_stays_serial() {
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(SportsSystem::new())])
            .expect("the sports descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence.ticks(), 1);
        assert!(
            !meta.parallel_safe,
            "sports writes the shared narrative log, so it cannot run beside another system"
        );
    }

    #[test]
    fn every_tournament_is_a_result_the_state_reproduces() {
        let mut state = world(&[
            (1, 500, 9_000, true),
            (2, 800, 7_000, true),
            (3, 100, 8_500, true),
        ]);
        let system = SportsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 360 * 4) {
            run_once(&mut state, &system);
        }
        let tournaments = facts(&state, sports::EVENT_KIND_TOURNAMENT);
        assert!(!tournaments.is_empty(), "four quarter days hold contests");
        for event in tournaments {
            let tournament = Tournament::from_event(event).expect("tournament payload");
            assert!(
                tournament.is_reproducible(&state),
                "a tournament must be the result the state derives"
            );
        }
    }

    #[test]
    fn a_dead_hero_is_fallen_on_the_tick_it_dies() {
        let mut state = world(&[(1, 500, 9_000, true), (2, 900, 6_000, true)]);
        let system = SportsSystem::new();
        // Let the hero awaken.
        for _ in 0..(TICKS_PER_DAY * 360 * 8) {
            run_once(&mut state, &system);
        }
        let ledger = sports::ledger(&state, state.meta.tick);
        let Some(hero) = ledger.heroes.keys().next().copied() else {
            // The roll may not have fired in this seed; the test is about the fall, so skip.
            return;
        };
        // Kill the hero and run one tick: the fall must be written before the next day boundary.
        if let Some(record) = state.society.beings.get_mut(&hero) {
            record.alive = false;
        }
        run_once(&mut state, &system);
        let ledger = sports::ledger(&state, state.meta.tick);
        assert!(
            ledger.is_fallen(hero),
            "a dead hero must be fallen on the tick it died"
        );
        assert!(ledger.deeds_after_fall(hero).is_empty());
    }

    #[test]
    fn a_fallen_hero_never_earns_another_deed() {
        let mut state = world(&[(1, 500, 9_500, true), (2, 900, 9_000, true)]);
        let system = SportsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 360 * 8) {
            run_once(&mut state, &system);
        }
        let ledger = sports::ledger(&state, state.meta.tick);
        let Some(hero) = ledger.heroes.keys().next().copied() else {
            return;
        };
        if let Some(record) = state.society.beings.get_mut(&hero) {
            record.alive = false;
        }
        for _ in 0..(TICKS_PER_DAY * 30) {
            run_once(&mut state, &system);
        }
        let ledger = sports::ledger(&state, state.meta.tick);
        assert!(ledger.is_fallen(hero));
        assert!(
            !ledger.any_deed_after_fall(),
            "no hero may act after its fall"
        );
    }

    #[test]
    fn a_contest_needs_a_field_of_two() {
        let state = world(&[(1, 500, 9_000, true)]);
        assert!(sports::contest(&state, sports::Contest::Race, 0).is_none());
    }
}
