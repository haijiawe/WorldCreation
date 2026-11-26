//! `culture` (id 24): works, citations, buildings, festivals and performances.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::culture`]. The module owns the record model, the two life
//! cycles and the rules; this system decides *which* record gets written on a tick.
//!
//! It does not give a settlement a culture score or a building a queue. [`crate::state::Location`]
//! has food and a capacity and nothing else, and [`crate::state::Being`] has no creativity,
//! intellect or age. The port therefore derives its inputs from what the state does have —
//! `food_capacity` stands in for the size of a place and `food_stock / food_capacity` stands in
//! for its surplus — and records everything else as facts.
//!
//! # The two life cycles
//!
//! **A work** is created, spreads, decays and is retired. Its spread is *derived*, never written
//! back: [`crate::culture::spread_at`] subtracts the yearly decay from the spread recorded at
//! creation, so the log holds one row per work and the decay is a function of age. That is what
//! makes "作品生命周期" auditable without a mutable counter.
//!
//! **A citation** may only point at a work with a *strictly smaller* identifier that is still
//! live at the moment of citation. Because identifiers come from the day they were made, the
//! citation graph is acyclic by construction — there is no way to write a cycle, not even by a
//! bug in this system, because [`crate::culture::Reference::is_legal`] refuses it.
//!
//! **A building** moves along `Planned → Building → Done → Derelict`. The four legal edges live
//! in [`crate::culture::building_transition`], and this system asks that function before every
//! write. A building's level only ever rises, and it rises when the shell is finished.
//!
//! # Order of business in one tick
//!
//! 1. **Festivals** — the four quarter days, at most one per tick, at most one per year and kind.
//! 2. **Works** — a being that has not made one this local year may roll for one.
//! 3. **Citations** — a work born this tick may cite an older live work.
//! 4. **Retirement** — a work whose derived spread has reached zero is retired.
//! 5. **Buildings** — a place with a surplus may plan one, and a plan may advance.
//! 6. **Performances** — a live work may be performed.
//!
//! Festivals come first so a performance on a festival day can be the bigger one, and citations
//! come after works so a citation can name a work made on the same tick.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Beings and places are visited in
//! [`std::collections::BTreeMap`] order, works and buildings in ascending identifier order, and
//! the only randomness is the system's own [`world_rng`] stream, keyed per being or per place.
//! Every loop is capped.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::culture::{
    self, Building, BuildingPhase, BuildingState, CultureLedger, Festival, Performance, Reference,
    Work, WorkDomain, WorkRetired,
};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

/// The registry id of the culture system.
pub const SYSTEM_ID: SystemId = SystemId::new(24);

/// How often culture is reviewed: every tick, so a festival lands on its own day.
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

/// How many local days after a festival its glow still lifts creation.
pub const FESTIVAL_GLOW_DAYS: u32 = 30;

/// How many festivals in one local year make it a golden year.
pub const GOLDEN_YEAR_FESTIVALS: usize = 2;

/// A place whose stock is at or below this many grams counts as a boom town for building.
pub const BOOM_SURPLUS_BP: i64 = 7_000;

/// How many local days one construction season lasts, matching the old engine's ninety.
pub const BUILD_SEASON_DAYS: u32 = 90;

/// The culture system.
#[derive(Debug, Default, Clone, Copy)]
pub struct CultureSystem;

impl CultureSystem {
    /// A new culture system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CultureSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let work_kind = resolve(culture::work_kind())?;
        let work_retired_kind = resolve(culture::work_retired_kind())?;
        let reference_kind = resolve(culture::reference_kind())?;
        let building_kind = resolve(culture::building_kind())?;
        let building_state_kind = resolve(culture::building_state_kind())?;
        let festival_kind = resolve(culture::festival_kind())?;
        let performance_kind = resolve(culture::performance_kind())?;

        let day = culture::day_of(cx.state, now);
        let year = culture::year_of(cx.state, now);
        let days_per_year = u32::try_from(culture::days_per_year(cx.state)).unwrap_or(u32::MAX);
        let ledger = culture::ledger(cx.state, now);

        // Every rule in this module is quoted per local year or per local season, so the whole
        // system works on the first tick of a local day and leaves the other twenty-three ticks
        // alone. Without this gate a twelve-per-cent chance a year is rolled once a tick and a
        // season boundary fires for every tick of its first day.
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        write_festivals(cx, &ledger, now, day, &festival_kind, out);

        let written = write_works(cx, &ledger, now, day, year, &work_kind, out)?;

        write_citations(&ledger, day, &written, &reference_kind, out);

        write_retirements(&ledger, days_per_year, day, &work_retired_kind, out);

        write_buildings(
            cx,
            &ledger,
            now,
            day,
            &building_kind,
            &building_state_kind,
            out,
        )?;

        write_performances(cx, &ledger, now, day, &performance_kind, out)?;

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

/// Write the festival that falls on this day, if any.
fn write_festivals(
    cx: &SystemContext<'_>,
    ledger: &CultureLedger,
    now: world_domain::Tick,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    if culture::MAX_FESTIVALS_PER_TICK == 0 {
        return;
    }
    // A festival needs a place and a crowd. With no location there is nobody to attend, and the
    // fact would have no entity to hang from.
    let Some(subject) = cx.state.physical.locations.keys().next().copied() else {
        return;
    };
    let Some((year_of_festival, index)) = culture::festival_due(cx.state, ledger, now) else {
        return;
    };
    let mut attendance: u16 = 0;
    for place in cx.state.physical.locations.keys() {
        attendance = attendance.saturating_add(culture::attendance_at(cx.state, *place));
    }
    let festival = Festival {
        festival_id: culture::festival_id_for(year_of_festival, index),
        index,
        year: year_of_festival,
        attendance,
        day,
    };
    // A festival belongs to the world rather than to one place: it is filed under the lowest
    // location so the subject is stable.
    push(out, kind, subject, festival.to_payload());
}

/// Let a being that has not made anything this year roll for a work.
///
/// A maker rolls **once per local year**, on the day of the year given by its own identity, not
/// on every tick. Rolling every tick would turn the old engine's twelve-percent chance per year
/// into a certainty within a day; the day-of-year gate keeps the rule's meaning and keeps the
/// roll deterministic without a second piece of state to remember a failed roll.
///
/// The returned works are the ones written on this tick, so citations can name them.
fn write_works(
    cx: &SystemContext<'_>,
    ledger: &CultureLedger,
    now: world_domain::Tick,
    day: u32,
    year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<Vec<Work>, SystemError> {
    let mut written: Vec<Work> = Vec::new();
    let days_per_year = u32::try_from(culture::days_per_year(cx.state)).unwrap_or(0);
    if days_per_year == 0 {
        return Ok(written);
    }
    let day_of_year = culture::day_of_year(cx.state, now);
    let festivals = ledger.festivals_in(year);
    let golden_year = festivals.len() >= GOLDEN_YEAR_FESTIVALS;
    let glowing = festivals
        .iter()
        .any(|festival| day.saturating_sub(festival.day) <= FESTIVAL_GLOW_DAYS);

    for (author, location) in culture::creator_candidates(cx.state, ledger, year) {
        if written.len() >= culture::MAX_WORKS_PER_TICK {
            break;
        }
        let roll_day = (author.raw() as u32) % days_per_year;
        if day_of_year != roll_day {
            continue;
        }
        let capacity = cx
            .state
            .physical
            .locations
            .get(&location)
            .map_or(0, |place| place.food_capacity.get().max(0));
        let atmosphere = culture::atmosphere_of(cx.state, location);
        let chance = culture::create_chance_bp(golden_year, glowing, atmosphere);
        let mut stream = cx.rng.stream(author, Purpose::Culture);
        let roll = draw(&mut stream)?;
        // The old engine's `shouldCreate` is the *inclusive* comparison, unlike its
        // `shouldTrigger`; that asymmetry is deliberate there and is kept here.
        if i64::from(roll) > chance {
            continue;
        }
        let masterpiece_roll = draw(&mut stream)?;
        let spread_roll = draw(&mut stream)?;
        let masterpiece = i64::from(masterpiece_roll) < culture::MASTERPIECE_BP;
        let quality = culture::roll_quality(masterpiece, masterpiece_roll);
        let work = Work {
            work_id: culture::work_id_for(day, author),
            author,
            domain: WorkDomain::of_place(capacity),
            quality,
            spread: culture::initial_spread(quality, spread_roll),
            day,
        };
        push(out, kind, author, work.to_payload());
        written.push(work);
    }
    Ok(written)
}

/// Let a work born this tick cite an older live work.
fn write_citations(
    ledger: &CultureLedger,
    day: u32,
    born: &[Work],
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut written = 0usize;
    for citing in born {
        if written >= culture::MAX_REFERENCES_PER_TICK {
            break;
        }
        let Some(cited_id) = culture::citation_candidates(ledger, citing.work_id)
            .first()
            .copied()
        else {
            continue;
        };
        let reference = Reference {
            work_id: citing.work_id,
            cited_id,
            day,
        };
        // The acyclicity guarantee is this check, not the caller's good intentions.
        if !reference.is_legal(ledger) {
            continue;
        }
        push(out, kind, citing.author, reference.to_payload());
        written += 1;
    }
}

/// Retire the works whose derived spread has run out.
fn write_retirements(
    ledger: &CultureLedger,
    days_per_year: u32,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    for work_id in culture::retirement_candidates(ledger, days_per_year, day) {
        let Some(work) = ledger.works.get(&work_id).copied() else {
            continue;
        };
        let retired = WorkRetired { work_id, day };
        push(out, kind, work.author, retired.to_payload());
    }
}

/// Plan a building where there is a surplus, and advance the plans that are due.
///
/// Both directions run on the **season boundary**, one local season of ninety days apart, which
/// is the cadence the old engine used for construction. Founding and advancing on the same
/// boundary means a shell goes `Planned → Building → Done` over three seasons, and the identifier
/// of a shell (`building_id_for(day, location)`) can never collide because a place founds at most
/// one shell per season.
fn write_buildings(
    cx: &SystemContext<'_>,
    ledger: &CultureLedger,
    now: world_domain::Tick,
    day: u32,
    kind: &KindId,
    state_kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if !culture::day_of_year(cx.state, now).is_multiple_of(BUILD_SEASON_DAYS) {
        return Ok(());
    }
    let mut states = 0usize;
    let mut founded = 0usize;
    for (location, surplus_bp) in culture::building_candidates(cx.state, ledger) {
        if founded >= culture::MAX_BUILDINGS_PER_TICK
            || states + 2 > culture::MAX_BUILDING_STATES_PER_TICK
        {
            break;
        }
        let boom = surplus_bp >= BOOM_SURPLUS_BP;
        let mut stream = cx.rng.stream(location, Purpose::Economy);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > culture::build_chance_bp(surplus_bp, boom) {
            continue;
        }
        // A place grows taller as it grows: the new shell starts one level above the highest
        // finished one, capped, so the level of a place never falls.
        let tallest = ledger
            .buildings_at(location)
            .iter()
            .map(|building| ledger.level_of(building.building_id))
            .max()
            .unwrap_or(0);
        let level = if tallest == 0 {
            1
        } else if culture::may_upgrade(tallest) {
            tallest.saturating_add(1)
        } else {
            culture::MAX_BUILDING_LEVEL
        };
        let building = Building {
            building_id: culture::building_id_for(day, location),
            location,
            level,
            day,
        };
        push(out, kind, location, building.to_payload());
        let planned = BuildingState {
            building_id: building.building_id,
            phase: BuildingPhase::Planned,
            level,
            day,
        };
        push(out, state_kind, location, planned.to_payload());
        founded += 1;
        states += 2;
    }

    // Advance every plan by one legal edge, then let a finished shell in a starving place fall
    // derelict. Both directions go through the table.
    for (building_id, next) in culture::building_move_candidates(ledger) {
        if states >= culture::MAX_BUILDING_STATES_PER_TICK {
            break;
        }
        let from = ledger.phase_of(building_id);
        if !culture::building_transition(from, next) {
            continue;
        }
        let Some(building) = ledger.buildings.get(&building_id).copied() else {
            continue;
        };
        let finished = next == BuildingPhase::Done;
        let level = if finished && culture::may_upgrade(building.level) {
            building.level.saturating_add(1)
        } else {
            building.level
        };
        let state = BuildingState {
            building_id,
            phase: next,
            level,
            day,
        };
        push(out, state_kind, building.location, state.to_payload());
        states += 1;
    }

    for building in ledger.buildings.values() {
        if states >= culture::MAX_BUILDING_STATES_PER_TICK {
            break;
        }
        if ledger.phase_of(building.building_id) != BuildingPhase::Done {
            continue;
        }
        let Some(place) = cx.state.physical.locations.get(&building.location) else {
            continue;
        };
        if place.food_stock.get() > 0 {
            continue;
        }
        if !culture::building_transition(BuildingPhase::Done, BuildingPhase::Derelict) {
            continue;
        }
        let state = BuildingState {
            building_id: building.building_id,
            phase: BuildingPhase::Derelict,
            level: ledger.level_of(building.building_id),
            day,
        };
        push(out, state_kind, building.location, state.to_payload());
        states += 1;
    }
    Ok(())
}

/// Let a live work be performed.
///
/// Performing is a yearly occasion, not a per-tick one: the roll happens once per local year, on
/// the first day, and the same day carries the festival bonus when a festival falls on it.
fn write_performances(
    cx: &SystemContext<'_>,
    ledger: &CultureLedger,
    now: world_domain::Tick,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if culture::day_of_year(cx.state, now) != 0 {
        return Ok(());
    }
    let year = culture::year_of(cx.state, cx.tick);
    let on_a_festival_day = ledger
        .festivals_in(year)
        .iter()
        .any(|festival| festival.day == day);
    let chance = if on_a_festival_day {
        culture::FESTIVAL_PERFORMANCE_BP
    } else {
        culture::PERFORMANCE_BP
    };
    let mut written = 0usize;
    for work in culture::performance_candidates(ledger) {
        if written >= culture::MAX_PERFORMANCES_PER_TICK {
            break;
        }
        let mut stream = cx.rng.stream(work.author, Purpose::Event);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > chance {
            continue;
        }
        let performance = Performance {
            performance_id: culture::performance_id_for(day, work.work_id),
            work_id: work.work_id,
            performer: work.author,
            day,
        };
        push(out, kind, work.author, performance.to_payload());
        written += 1;
    }
    Ok(())
}
