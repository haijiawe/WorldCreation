//! `bureaucracy` (id 28): offices, the examination, annual reviews, embezzlement and party strife
//! (CAP-065).
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::politics::bureaucracy`]. The module owns the record model, the
//! nine grades and the probability curves; this system decides *which* record gets written on a
//! tick.
//!
//! It does not give a being a rank field or a settlement a court. [`crate::state::Being`] has
//! hunger, energy, a place and a life flag, so the port derives its inputs from what the state
//! carries: vigour stands in for scholarship ([`bureaucracy::candidate_is_scholar`]), and the
//! world's treasury is the court's purse ([`crate::state::Polity::treasury`]).
//!
//! # The two properties the capability is judged on
//!
//! **任免可追溯** — who holds which grade today is
//! [`bureaucracy::BureaucracyLedger::office_of`], a fold over the appointment and removal facts.
//! Nothing is written back, so a replay seats the same court.
//!
//! **贪腐有账** — every embezzlement is its own fact carrying the amount and whether it was
//! discovered, and the money leaves the world treasury in the same change set. The fold
//! reproduces the yearly total ([`bureaucracy::BureaucracyLedger::embezzled_in`]).
//!
//! # Order of business in one tick
//!
//! 1. **Removals** — an official who died or is imprisoned loses the office first, so the count
//!    the later steps see is the court that actually serves.
//! 2. **Examinations** — in an examination year, at most [`bureaucracy::MAX_EXAMS_PER_TICK`] of
//!    the best candidates are examined and seated.
//! 3. **Reviews** — once a year, the top and the bottom of the court move one grade.
//! 4. **Embezzlement** — at most [`bureaucracy::MAX_CORRUPTION_PER_TICK`], each draining the
//!    treasury; at most one court-wide embezzlement a year, as the old engine had it.
//! 5. **Party strife** — at most [`bureaucracy::MAX_FACTIONALISM_PER_TICK`], once per faction a
//!    year.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Beings and factions are visited in ascending identifier order,
//! every loop is capped, and the only randomness is the system's own [`world_rng`] stream keyed per
//! being or per faction.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Money, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::politics::bureaucracy::{
    self, Appointment, BureaucracyLedger, Corruption, Factionalism, Removal, RemovalCause, Review,
};
use crate::politics::{EXAM_ENTRY_GRADE, OfficePath};
use crate::system::{System, SystemContext};

/// The registry id of the bureaucracy system.
pub const SYSTEM_ID: SystemId = SystemId::new(28);

/// How often the court is reviewed: every tick, so a death is seen the day it happens and the
/// yearly steps are reachable through the day gate.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The declared metadata, kept in step with `docs/05-domain-runtime-contracts.md`.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Polity,
        StateLens::Narrative,
    ],
    // JOB-0108：写的不再只有史册——赃款落进贪官的钱包（Economy），国库里那一头要减
    // （Polity）。这两个镜头以前没声明，因为那时「偷」只是从国库扣掉一个数。
    &[StateLens::Narrative, StateLens::Economy, StateLens::Polity],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// One full basis-point scale, for rolls compared against a `*_BP` probability.
const BP_SCALE: u32 = 10_000;

/// The bureaucracy system.
#[derive(Debug, Default, Clone, Copy)]
pub struct BureaucracySystem;

impl BureaucracySystem {
    /// A new bureaucracy system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for BureaucracySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let day = crate::culture::day_of(cx.state, now);
        let year = crate::culture::year_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // Without a calendar nothing here can be quoted per year, so nothing here is true.
            return Ok(());
        }

        // Every rule in this module is quoted per local year or per examination cycle, so the
        // whole system works on the first tick of a local day and leaves the other ticks alone.
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let mut ledger = bureaucracy::ledger(cx.state, now);
        let year_start_day = day.saturating_sub(crate::culture::day_of_year(cx.state, now));

        // 1. An office does not outlive its holder, and a prisoner vacates the seat.
        let vacancies = write_removals(cx, &ledger, day, &kinds, out);
        for being in &vacancies {
            ledger.offices.remove(being);
        }

        // 2. The examination: in an examination year the best candidates are seated.
        let seated = if bureaucracy::is_exam_year(year) {
            write_examinations(cx, &ledger, day, year_start_day, days_per_year, &kinds, out)?
        } else {
            Vec::new()
        };
        for (being, grade) in &seated {
            let appointment = Appointment {
                being: *being,
                grade: *grade,
                path: OfficePath::Court,
                day,
            };
            push(out, &kinds.appointment, *being, appointment.to_payload());
            ledger.offices.insert(*being, appointment);
        }

        // 3. The annual review moves the top and the bottom of the court one grade.
        if day == year_start_day {
            write_reviews(cx, &ledger, day, year_start_day, days_per_year, &kinds, out)?;
        }

        // 4. Embezzlement: the purse is the world's, so the money leaves it in this change set.
        let embezzled =
            write_corruption(cx, &ledger, day, year_start_day, days_per_year, &kinds, out)?;

        // 5. Party strife inside a large enough faction.
        write_factionalism(cx, &ledger, day, year_start_day, days_per_year, &kinds, out)?;

        // 6. One treasury write for every coin this tick removed. Two writes in one change set
        //    would make the ledger depend on application order rather than on the facts.
        if embezzled > 0 {
            out.push(Mutation::AddPolityTreasury {
                delta: Money::new(-embezzled),
            });
        }

        Ok(())
    }
}

/// The fact kinds this system writes, resolved once.
fn kinds() -> Result<BureaucracyKinds, SystemError> {
    Ok(BureaucracyKinds {
        appointment: resolve(bureaucracy::appointment_kind())?,
        removal: resolve(bureaucracy::removal_kind())?,
        exam: resolve(bureaucracy::exam_kind())?,
        review: resolve(bureaucracy::review_kind())?,
        corruption: resolve(bureaucracy::corruption_kind())?,
        factionalism: resolve(bureaucracy::factionalism_kind())?,
    })
}

/// The resolved fact kinds.
struct BureaucracyKinds {
    /// A being took an office.
    appointment: KindId,
    /// A being lost an office.
    removal: KindId,
    /// An examination was sat.
    exam: KindId,
    /// An official was reviewed.
    review: KindId,
    /// An official embezzled.
    corruption: KindId,
    /// A faction suffered party strife.
    factionalism: KindId,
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

/// Vacate every office whose holder died or is imprisoned, and report the vacated seats.
fn write_removals(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Vec<EntityId> {
    let mut written = Vec::new();
    if bureaucracy::MAX_REMOVALS_PER_TICK == 0 {
        return written;
    }
    for being in ledger.officials() {
        if written.len() >= bureaucracy::MAX_REMOVALS_PER_TICK {
            break;
        }
        let cause = match cx.state.society.beings.get(&being) {
            None => Some(RemovalCause::Died),
            Some(entry) if !entry.alive => Some(RemovalCause::Died),
            Some(_) if crate::law::is_imprisoned(cx.state, cx.tick, being) => {
                Some(RemovalCause::Convicted)
            }
            Some(_) => None,
        };
        let Some(cause) = cause else {
            continue;
        };
        let removal = Removal { being, cause, day };
        push(out, &kinds.removal, being, removal.to_payload());
        written.push(being);
    }
    written
}

/// Hold the examination: seat the best candidates up to the quota, and report the seats taken.
fn write_examinations(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    year_start_day: u32,
    days_per_year: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Result<Vec<(EntityId, u8)>, SystemError> {
    if bureaucracy::MAX_EXAMS_PER_TICK == 0 {
        return Ok(Vec::new());
    }
    let mut candidates: Vec<(u16, EntityId)> = cx
        .state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .filter(|being| !ledger.is_official(being.id))
        .filter(|being| bureaucracy::candidate_is_scholar(cx.state, being.id))
        .filter(|being| !ledger.examined_this_year(being.id, year_start_day, days_per_year))
        .filter_map(|being| {
            bureaucracy::exam_score(cx.state, being.id).map(|score| (score, being.id))
        })
        .collect();
    // Highest score first, ties broken by the lower identifier, so the exam cannot depend on
    // iteration order.
    candidates
        .sort_unstable_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));

    let seats = bureaucracy::seats_for(candidates.len());
    let mut seated: Vec<(EntityId, u8)> = Vec::new();
    for (score, being) in candidates {
        if seated.len() >= bureaucracy::MAX_EXAMS_PER_TICK || seated.len() >= seats {
            break;
        }
        let exam = bureaucracy::Exam {
            being,
            grade: EXAM_ENTRY_GRADE,
            score,
            day,
        };
        push(out, &kinds.exam, being, exam.to_payload());
        seated.push((being, EXAM_ENTRY_GRADE));
    }
    Ok(seated)
}

/// Review the court once a year: the top move up one grade, the bottom move down one, the middle
/// stays where it is but is still recorded as reviewed.
fn write_reviews(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    year_start_day: u32,
    days_per_year: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if bureaucracy::MAX_REVIEWS_PER_TICK == 0 {
        return Ok(());
    }
    let mut ranked: Vec<(u16, u8, EntityId)> = ledger
        .officials()
        .into_iter()
        .filter(|being| !ledger.reviewed_this_year(*being, year_start_day, days_per_year))
        .filter_map(|being| {
            let grade = ledger.grade_of(being)?;
            bureaucracy::exam_score(cx.state, being).map(|score| (score, grade, being))
        })
        .collect();
    ranked.sort_unstable_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| left.2.cmp(&right.2))
    });

    let officials = ranked.len();
    let promotions = bureaucracy::promotions_for(officials);
    let demotions = bureaucracy::demotions_for(officials);
    let demotion_start = officials.saturating_sub(demotions);
    for (index, (_score, grade, being)) in ranked
        .into_iter()
        .enumerate()
        .take(bureaucracy::MAX_REVIEWS_PER_TICK)
    {
        let after = if index < promotions {
            bureaucracy::promote(grade).unwrap_or(grade)
        } else if index >= demotion_start {
            bureaucracy::demote(grade).unwrap_or(grade)
        } else {
            grade
        };
        let review = Review {
            being,
            before: grade,
            after,
            day,
        };
        push(out, &kinds.review, being, review.to_payload());
    }
    Ok(())
}

/// Let an official embezzle, and report how much left the treasury.
///
/// JOB-0108：未查获的赃款进贪官自己的钱包（见 `write_corruption` 尾部的说明），查获的留在
/// 国库里。返回值只算「真的离开国库」的那部分，调用处据此写一次国库变动。
///
/// The old engine allowed one embezzlement a year per court, so the rule is read off the fold —
/// "has anything been embezzled in this local year" — rather than remembered in a field.
fn write_corruption(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    year_start_day: u32,
    days_per_year: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Result<i64, SystemError> {
    let rules = &cx.state.rules;
    // 规则里存 u32，循环里数的是 usize：换算一次，越界当「不限」。
    let max_per_tick = usize::try_from(rules.max_corruption_per_tick).unwrap_or(usize::MAX);
    if max_per_tick == 0 {
        return Ok(0);
    }
    if ledger.embezzled_in(year_start_day, days_per_year) > 0 {
        return Ok(0);
    }
    // 能偷的只有国库里真的有的钱。国库空着时这笔钱从未存在过，记成负数等于凭空**销毁**
    // 货币（JOB-0080 的守恒断言在默认注册表上抓到的就是这一条：tick 1 国库 0 → −42）。
    let mut budget = cx.state.polity.treasury.get().max(0);
    let mut total: i64 = 0;
    let mut written = 0usize;
    for being in ledger.officials() {
        if written >= max_per_tick {
            break;
        }
        let mut stream = cx.rng.stream(being, Purpose::Event);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > i64::from(rules.corruption_probability_bp.get()) {
            continue;
        }
        if budget <= 0 {
            break;
        }
        let amount_roll = draw(&mut stream)?;
        let span = rules
            .corruption_max_amount
            .saturating_sub(rules.corruption_min_amount);
        let offset = i64::from(amount_roll).rem_euclid(span + 1);
        let amount = (rules.corruption_min_amount + offset).min(budget);
        budget -= amount;
        let caught_roll = draw(&mut stream)?;
        let caught = i64::from(caught_roll) <= i64::from(rules.corruption_caught_bp.get());
        let fact = Corruption {
            being,
            amount,
            caught,
            day,
        };
        push(out, &kinds.corruption, being, fact.to_payload());
        // JOB-0108：偷到手又没被抓住的钱要落进贪官自己的钱包，不能从国库扣掉就没了。
        // 抓到的那些当作没偷成——钱留在国库里，所以只有未查获的部分才从国库减。
        if !caught {
            total = total.saturating_add(amount);
            let current = cx
                .state
                .economy
                .purses
                .get(&being)
                .copied()
                .unwrap_or(Money::ZERO);
            out.push(Mutation::SetBeingPurse {
                id: being,
                value: Money::new(current.get().saturating_add(amount)),
            });
        }
        written += 1;
    }
    Ok(total)
}

/// Let a large faction suffer party strife.
fn write_factionalism(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    year_start_day: u32,
    days_per_year: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if bureaucracy::MAX_FACTIONALISM_PER_TICK == 0 {
        return Ok(());
    }
    let factions = crate::politics::factions(cx.state);
    if factions.len() < bureaucracy::FACTIONALISM_MIN_FACTIONS {
        return Ok(());
    }
    let Some(subject) = crate::politics::world_subject(cx.state) else {
        // A faction-level fact needs a world region to hang off.
        return Ok(());
    };
    let mut written = 0usize;
    for faction in factions {
        if written >= bureaucracy::MAX_FACTIONALISM_PER_TICK {
            break;
        }
        if ledger.factionalism_in_year(faction, year_start_day, days_per_year) {
            continue;
        }
        let members = crate::society::faction_members(cx.state, faction);
        if members == 0 {
            continue;
        }
        let mut stream = cx.rng.stream(faction, Purpose::Faction);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > bureaucracy::FACTIONALISM_PROBABILITY_BP {
            continue;
        }
        let casualties_roll = draw(&mut stream)?;
        let casualties =
            u16::try_from(i64::from(casualties_roll).rem_euclid(i64::from(members))).unwrap_or(0);
        let fact = Factionalism {
            faction,
            casualties,
            day,
        };
        push(out, &kinds.factionalism, subject, fact.to_payload());
        written += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(SYSTEM_ID.get(), 28);
        assert_eq!(META.id.get(), 28);
    }

    #[test]
    fn the_corruption_rules_decide_who_steals_and_how_much() {
        use world_domain::{EntityKind, Tick};

        use crate::state::WorldState;
        use crate::system::RngScope;

        // 三个官员，一份有钱的国库。
        let mut ledger = BureaucracyLedger::default();
        for counter in 1..=3u128 {
            let being = EntityId::from_parts(EntityKind::Being, counter).expect("test id");
            ledger.offices.insert(
                being,
                Appointment {
                    being,
                    grade: 3,
                    path: OfficePath::Court,
                    day: 0,
                },
            );
        }
        let mut base = WorldState::default();
        base.polity.treasury = Money::new(10_000);
        let kinds = kinds().expect("kinds resolve");

        // 一次运行：返回写了几个贪腐事实，以及每个未被查获的官员钱包记了多少。
        let steal = |rules: crate::rules::WorldRules| -> (usize, Vec<i64>) {
            let mut state = base.clone();
            state.rules = rules;
            let tick = Tick::new(1);
            let cx = SystemContext {
                state: &state,
                tick,
                rng: RngScope::new(9, SYSTEM_ID, tick),
                events: &[],
            };
            let mut out = ChangeSet::new();
            write_corruption(&cx, &ledger, 0, 0, 360, &kinds, &mut out).expect("no error");
            let facts = out
                .as_slice()
                .iter()
                .filter(|mutation| matches!(mutation, Mutation::AppendEvent { .. }))
                .count();
            let purses = out
                .as_slice()
                .iter()
                .filter_map(|mutation| match mutation {
                    Mutation::SetBeingPurse { value, .. } => Some(value.get()),
                    _ => None,
                })
                .collect();
            (facts, purses)
        };

        // 默认规则：一 tick 最多两桩，且金额落在十到五十之间。
        let (facts, purses) = steal(crate::rules::WorldRules::default());
        assert!(facts <= 2, "一 tick 最多两桩，实际 {facts}");
        assert!(
            purses.iter().all(|value| (10..=50).contains(value)),
            "金额必须在十到五十之间：{purses:?}"
        );

        // 概率调到零：一个都不偷。
        let never = crate::rules::WorldRules {
            corruption_probability_bp: world_domain::BasisPoints::new(0),
            ..crate::rules::WorldRules::default()
        };
        assert_eq!(steal(never).0, 0, "概率为零就不该有贪腐");

        // 概率拉满、金额钉死：三个人都偷，每笔都是四十二。
        let always = crate::rules::WorldRules {
            corruption_probability_bp: world_domain::BasisPoints::new(10_000),
            corruption_min_amount: 42,
            corruption_max_amount: 42,
            max_corruption_per_tick: 3,
            ..crate::rules::WorldRules::default()
        };
        let (facts, purses) = steal(always);
        assert_eq!(facts, 3, "概率拉满时三个人都要伸手");
        assert!(
            purses.iter().all(|value| *value == 42),
            "金额规则钉死四十二：{purses:?}"
        );

        // 一 tick 只能偷一次：概率再高也只写一桩。
        let mut one = always;
        one.max_corruption_per_tick = 1;
        assert_eq!(steal(one).0, 1, "一 tick 的上限压到一，就只能偷一次");

        // 上限压到零：整块关掉。
        let mut never_again = always;
        never_again.max_corruption_per_tick = 0;
        assert_eq!(steal(never_again).0, 0, "上限定为零就整块关掉");
    }

    #[test]
    fn the_system_writes_the_chronicle_the_purse_and_the_treasury() {
        // Read through locals so the assertions guard the constant instead of restating it.
        let writes = META.writes;
        let parallel_safe = META.parallel_safe;
        let cadence = META.cadence;
        // JOB-0108 起「偷」不再是只能从国库扣掉一个数的记账：赃款要落进贪官的钱包，
        // 所以写面多出 Economy 与 Polity 两个镜头。
        assert_eq!(
            writes,
            &[StateLens::Narrative, StateLens::Economy, StateLens::Polity]
        );
        assert!(!parallel_safe);
        assert_eq!(cadence, Cadence::EVERY_TICK);
    }
}
