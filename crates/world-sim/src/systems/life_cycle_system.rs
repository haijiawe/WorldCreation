//! `life` (id 22): education, trauma, illness, medical care and death cascades.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::life`]. The module owns the record model and the rules;
//! this system decides *which* records get written on a tick and writes them as facts.
//!
//! It does not give a being an age, a health bar or a mood. [`crate::state::Being`] has none of
//! those, and adding them would change the postcard layout of every snapshot — a schema change
//! owned by whoever owns [`world_domain::SchemaVersion`]. The port therefore keeps the whole
//! capability in the fact log: an education is a rung on a ladder, a trauma is an interval with
//! a start and an end, an illness is an onset with a severity, and a medical visit is a link in a
//! chain. What CAP-053 asks for — "生命周期单调、医疗记录可追溯" — is exactly what a log can
//! promise: the ladder never falls, and every visit points at the visit before it.
//!
//! The cost of that choice is stated plainly: a trauma does not slow anybody down and a cured
//! illness does not restore anybody's energy, because there is no energy to restore *as health*.
//! A consumer that wants the effect can derive it from the facts; this slice cannot, and does
//! not pretend to.
//!
//! # Order of business in one tick
//!
//! 1. **Deaths** — for each `being.died` fact this tick, write one `life.cascade` naming the
//!    mourners, then roll a bereavement trauma for those mourners.
//! 2. **Recoveries** — close the traumas whose interval has run out and the illnesses whose
//!    minimum duration has passed and whose being is no longer in low mood.
//! 3. **Education** — one school window per local year; a being that has not yet attended this
//!    window rolls for a rung.
//! 4. **Illness** — a being in low mood with no open illness rolls for one.
//! 5. **Medical care** — a being with an open illness that has not seen a physician recently
//!    rolls against the local facility's failure rate.
//!
//! Recoveries come before illness so a trauma that closes this tick cannot both close and push
//! its bearer into low mood on the same tick; deaths come first so a cascade can name the
//! mourners the tick they lost somebody.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Beings are visited in [`std::collections::BTreeMap`] order,
//! deaths are sorted by subject id, and every collection that reaches a payload is sorted first.
//! The only randomness is the system's own [`world_rng`] stream: one stream per being (or per
//! place) per purpose, drawn from in a fixed order, so the same log yields the same events.
//! Every loop is capped, so a crowded world costs the same as an empty one.

use world_domain::{
    Cadence, EntityId, EventActor, EventSequence, Grams, KindId, Payload, SchemaVersion, Stage,
    StateLens, SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::life::{
    self, Illness, IllnessKind, MedicalVisit, Recovery, RecoveryFamily, Trauma, TraumaKind,
    VisitOutcome,
};
use crate::system::{System, SystemContext};

/// The registry id of the life-cycle system.
pub const SYSTEM_ID: SystemId = SystemId::new(22);

/// How often the life cycle is reviewed: every tick, so a death cascades the tick it happens.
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

/// One full basis-point scale, for rolls that are compared against a `*_BP` probability.
const BP_SCALE: u32 = 10_000;

/// How many distinct illness kinds exist; a draw in `0..3` picks one.
const ILLNESS_KIND_COUNT: u32 = 3;

/// The life-cycle system.
#[derive(Debug, Default, Clone, Copy)]
pub struct LifeCycleSystem;

impl LifeCycleSystem {
    /// A new life-cycle system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for LifeCycleSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let cascade_kind = resolve(life::cascade_kind())?;
        let trauma_kind = resolve(life::trauma_kind())?;
        let trauma_recovered_kind = resolve(life::trauma_recovered_kind())?;
        let illness_kind = resolve(life::illness_kind())?;
        let illness_healed_kind = resolve(life::illness_healed_kind())?;
        let education_kind = resolve(life::education_kind())?;
        let medical_kind = resolve(life::medical_kind())?;

        let day = life::day_of(cx.state, now);
        let window = life::school_window_of(cx.state, now);
        let ledger = life::ledger(cx.state, now);
        // The probabilities in this module are quoted per local year, so the arms that roll them
        // run once per local day — on the first tick of the day — rather than once per tick. A
        // per-tick roll would turn a thirty-percent chance per year into a certainty within the
        // first hour of the world. The cascade arm below is exempt: it reads the deaths of *this*
        // tick out of the change window, so it must run every tick.
        let day_start = crate::tick::is_first_tick_of_day(cx.state, now);

        // 1. The dead are mourned, and the mourning leaves a mark.
        write_cascades(cx, &ledger, day, &cascade_kind, &trauma_kind, out)?;

        if !day_start {
            return Ok(());
        }

        // 2. Records whose time has run out are closed.
        write_recoveries(
            cx,
            &ledger,
            day,
            &trauma_recovered_kind,
            &illness_healed_kind,
            out,
        )?;

        // 3. Schooling, one window per being per local year.
        write_education(cx, &ledger, window, &education_kind, out)?;

        // 4. Illness follows low mood.
        write_illnesses(cx, &ledger, day, &illness_kind, out)?;

        // 5. The physician sees whoever is still ill.
        write_visits(cx, &ledger, day, &medical_kind, out)?;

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

/// Draw one basis-point roll from `stream`.
///
/// The caller keeps the stream: two streams with the same key are the same stream, so drawing
/// twice from one place must draw twice from one stream.
fn draw(stream: &mut world_rng::RngStream) -> Result<u32, SystemError> {
    stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })
}

/// Push one fact carrying `payload` about `subject`.
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// Write one cascade per death this tick, then the bereavement traumas it causes.
fn write_cascades(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    day: u32,
    cascade_kind: &KindId,
    trauma_kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut deaths = life::deaths_this_tick(cx.events);
    deaths.sort_by_key(|event| event.subject().raw());

    let mut cascades = 0usize;
    let mut traumas = 0usize;
    for death in deaths {
        if cascades >= life::MAX_CASCADE_PER_TICK {
            break;
        }
        let deceased = death.subject();
        if ledger.has_cascade(deceased) {
            continue;
        }
        let cascade = life::cascade_for(cx.state, deceased);
        let mourners = cascade.mourners.clone();
        push(out, cascade_kind, deceased, cascade.to_payload());
        cascades += 1;

        for mourner in mourners {
            if traumas >= life::MAX_TRAUMA_PER_TICK {
                break;
            }
            if !matches!(cx.state.society.beings.get(&mourner), Some(record) if record.alive) {
                continue;
            }
            // One open trauma at a time: a second bereavement must not stack a second interval
            // on a being that has not finished grieving the first.
            if !ledger.open_traumas(mourner, day).is_empty() {
                continue;
            }
            let mut stream = cx.rng.stream(mourner, Purpose::Narrative);
            let chance = draw(&mut stream)?;
            if !life::triggers(i64::from(chance), life::DEATH_TRAUMA_BP) {
                continue;
            }
            let duration = draw(&mut stream)?;
            let trauma = Trauma {
                being: mourner,
                kind: TraumaKind::Grief,
                start_day: day,
                end_day: day.saturating_add(life::roll_trauma_days(duration)),
            };
            push(out, trauma_kind, mourner, trauma.to_payload());
            traumas += 1;
        }
    }
    Ok(())
}

/// Close the traumas and illnesses whose time has run out.
fn write_recoveries(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    day: u32,
    trauma_kind: &KindId,
    illness_kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut closed = 0usize;
    let beings: Vec<EntityId> = cx
        .state
        .society
        .beings
        .values()
        .map(|record| record.id)
        .collect();

    // Traumas first: an interval that has run out closes without a roll, because the duration
    // was already drawn when the trauma opened.
    for being in &beings {
        if closed >= life::MAX_RECOVERY_PER_TICK {
            break;
        }
        let mut seen: Vec<u8> = Vec::new();
        for trauma in ledger.open_traumas(*being, day) {
            if closed >= life::MAX_RECOVERY_PER_TICK {
                break;
            }
            if day < trauma.end_day {
                continue;
            }
            let code = trauma.kind.code();
            if seen.contains(&code) {
                continue;
            }
            seen.push(code);
            let recovery = Recovery {
                being: *being,
                family: RecoveryFamily::Trauma,
                kind: code,
                day,
            };
            push(out, trauma_kind, *being, recovery.to_payload());
            closed += 1;
        }
    }

    // Illnesses only close when their minimum duration has passed *and* the being is no longer
    // in low mood, and only then on a roll — a long illness is not a death sentence, but it is
    // not a formality either.
    let mut healed = 0usize;
    for being in &beings {
        if healed >= life::MAX_RECOVERY_PER_TICK {
            break;
        }
        let Some(record) = cx.state.society.beings.get(being) else {
            continue;
        };
        if !record.alive {
            continue;
        }
        let open = ledger.open_illnesses(*being, day);
        if open.is_empty() {
            continue;
        }
        let open_traumas = ledger.open_traumas(*being, day).len();
        if life::in_low_mood(record.energy, open_traumas) {
            continue;
        }
        let available: Vec<&Illness> = open
            .iter()
            .filter(|illness| {
                day.saturating_sub(illness.onset_day) >= life::ILLNESS_MIN_DURATION_DAYS
            })
            .collect();
        if available.is_empty() {
            continue;
        }
        let mut stream = cx.rng.stream(*being, Purpose::Event);
        let chance = draw(&mut stream)?;
        if !life::triggers(i64::from(chance), life::ILLNESS_SELF_HEAL_BP) {
            continue;
        }
        let mut seen: Vec<u8> = Vec::new();
        for illness in available {
            if healed >= life::MAX_RECOVERY_PER_TICK {
                break;
            }
            let code = illness.kind.code();
            if seen.contains(&code) {
                continue;
            }
            seen.push(code);
            let recovery = Recovery {
                being: *being,
                family: RecoveryFamily::Illness,
                kind: code,
                day,
            };
            push(out, illness_kind, *being, recovery.to_payload());
            healed += 1;
        }
    }
    Ok(())
}

/// Let the beings that have not been to school this window roll for a rung.
fn write_education(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    window: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for record in cx.state.society.beings.values() {
        if written >= life::MAX_EDUCATION_PER_TICK {
            break;
        }
        if !life::education_eligible(record, life::EDUCATION_MIN_ENERGY_BP) {
            continue;
        }
        if ledger.attended_in(record.id, window) {
            continue;
        }
        let current = ledger.ladder(record.id);
        if current >= life::EDUCATION_LADDER_MAX {
            continue;
        }
        let mut stream = cx.rng.stream(record.id, Purpose::BeingTraits);
        let chance = draw(&mut stream)?;
        if !life::triggers(i64::from(chance), life::EDUCATION_PROBABILITY_BP) {
            continue;
        }
        let dropout = draw(&mut stream)?;
        let rung = draw(&mut stream)?;
        let subject_draw = draw(&mut stream)?;

        // A dropout still spends the window — that is what makes it a failure rather than a
        // postponement — but it records the rung the being already held. Recording zero would
        // make the ladder fall, which is the one thing CAP-053 forbids.
        let dropped_out = life::triggers(i64::from(dropout), life::EDUCATION_DROP_OUT_BP);
        let ladder = if dropped_out {
            current
        } else {
            life::promote_ladder(current, rung)
        };
        let payload = life::EducationRecord {
            being: record.id,
            window,
            ladder,
            promoted: !dropped_out && ladder > current,
            subject: life::subject_of(subject_draw),
        };
        push(out, kind, record.id, payload.to_payload());
        written += 1;
    }
    Ok(())
}

/// Give an illness to the beings that are in low mood and not already ill.
fn write_illnesses(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for record in cx.state.society.beings.values() {
        if written >= life::MAX_ILLNESS_PER_TICK {
            break;
        }
        if !record.alive {
            continue;
        }
        if !ledger.open_illnesses(record.id, day).is_empty() {
            continue;
        }
        let open_traumas = ledger.open_traumas(record.id, day).len();
        if !life::in_low_mood(record.energy, open_traumas) {
            continue;
        }
        let mut stream = cx.rng.stream(record.id, Purpose::BeingCognition);
        let chance = draw(&mut stream)?;
        if !life::triggers(i64::from(chance), life::ILLNESS_PROBABILITY_BP) {
            continue;
        }
        let kind_draw = stream
            .next_u32_below(ILLNESS_KIND_COUNT)
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?;
        let severity_draw = draw(&mut stream)?;
        let Some(illness_kind) = IllnessKind::from_code(u8::try_from(kind_draw).unwrap_or(0))
        else {
            continue;
        };
        let illness = Illness {
            being: record.id,
            kind: illness_kind,
            severity: life::roll_illness_severity(severity_draw),
            onset_day: day,
        };
        push(out, kind, record.id, illness.to_payload());
        written += 1;
    }
    Ok(())
}

/// Send the beings that are still ill to the physician.
fn write_visits(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for record in cx.state.society.beings.values() {
        if written >= life::MAX_MEDICAL_PER_TICK {
            break;
        }
        if !record.alive {
            continue;
        }
        let open = ledger.open_illnesses(record.id, day);
        let Some(illness) = open.first().copied() else {
            continue;
        };
        if ledger
            .last_visit(record.id)
            .is_some_and(|last| day.saturating_sub(last.day) < life::MEDICAL_COOLDOWN_DAYS)
        {
            continue;
        }
        let capacity = cx
            .state
            .physical
            .locations
            .get(&record.location)
            .map_or(Grams::new(0), |location| location.food_capacity);
        let level = life::medical_level(capacity);
        let fail_bp = life::medical_fail_bp(level);
        let mut stream = cx.rng.stream(record.id, Purpose::Fate);
        let chance = draw(&mut stream)?;
        let outcome = if life::triggers(i64::from(chance), fail_bp) {
            VisitOutcome::Failed
        } else {
            VisitOutcome::Cured
        };
        let visit = MedicalVisit {
            // The identifier is seeded from the local day and the patient. The cooldown above
            // forbids two visits by one patient on one day, so that pair is unique without the
            // system having to know the sequence the applier will hand out.
            visit_id: life::visit_id_for(EventSequence::new(day), record.id),
            patient: record.id,
            level,
            outcome,
            severity: illness.severity,
            day,
            prev_visit: ledger.last_visit(record.id).map_or(0, |last| last.visit_id),
        };
        push(out, kind, record.id, visit.to_payload());
        written += 1;
    }
    Ok(())
}
