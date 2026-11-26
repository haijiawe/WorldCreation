//! `dynasty` (id 30): the four-phase cycle, the mandate of heaven, squandered splendour and the
//! transfer of power (CAP-067).
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::politics::dynasty`]. The module owns the record model, the
//! phase rules and the mandate curve; this system decides which record gets written on a tick.
//!
//! It does not give a faction a phase field or a mandate counter. [`crate::state::Society::factions`]
//! carries an identifier, a name, a founding tick and a strength, and the world's treasury is the
//! only money in the state, so both the phase and the mandate are folds over the facts:
//! [`dynasty::DynastyLedger::phase_of`] and [`dynasty::DynastyLedger::mandate_of`].
//!
//! # The property the capability is judged on
//!
//! **周期不可逆** — a turn may only move forward along the four phases
//! ([`dynasty::DynastyTurn::from_event`] refuses a backwards or repeated turn), and a fallen house
//! never rules again ([`dynasty::DynastyLedger::current`] skips every extinct faction). The
//! mandate is a fold that both grows month by month and is spent by a collapse or a squander, so
//! the same log always yields the same house and the same standing.
//!
//! # Order of business in one tick
//!
//! 1. A house that lost its last member falls for that reason first — the world should not spend
//!    the rest of the year governing a faction that no longer exists.
//! 2. Monthly mandate growth, at most one record a month.
//! 3. The yearly squander: a year of splendour spends part of the mandate.
//! 4. The phase decision: prime, decline, or the fall that hands the throne to the strongest
//!    surviving house. At most [`dynasty::MAX_TURNS_PER_TICK`] turn per tick.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Factions are visited in ascending identifier order, every
//! loop is capped, and the only randomness is the system's own [`world_rng`] stream keyed on the
//! ruling faction.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::politics::dynasty::{
    self, CivilWar, Dynastic, DynastyCause, DynastyLedger, DynastyPhase, DynastyTurn, Fall,
    Mandate, MandateCause, Succession,
};
use crate::system::{System, SystemContext};

/// The registry id of the dynasty system.
pub const SYSTEM_ID: SystemId = SystemId::new(30);

/// How often the cycle is looked at: every tick, so the day gate can hold the monthly and yearly
/// steps apart.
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
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// One full basis-point scale, for rolls compared against a `*_BP` probability.
const BP_SCALE: u32 = 10_000;

/// The dynasty system.
#[derive(Debug, Default, Clone, Copy)]
pub struct DynastySystem;

impl DynastySystem {
    /// A new dynasty system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for DynastySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let day = crate::culture::day_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 || dynasty::DAYS_PER_MONTH == 0 {
            // Every rule here is quoted per month or per year, so a world without a calendar has
            // no dynasty cycle.
            return Ok(());
        }
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        // No region means no place to record a dynasty, and no dynasty to record.
        let Some(world) = subject(cx.state) else {
            return Ok(());
        };

        let ledger = dynasty::ledger(cx.state, now);
        let factions = crate::politics::factions(cx.state);
        let treasury = cx.state.polity.treasury.get();
        let year_start_day = day.saturating_sub(crate::culture::day_of_year(cx.state, now));

        // 1. A ruling house whose faction no longer exists has fallen.
        if let Some(ruling) = ledger.current()
            && !factions.contains(&ruling)
        {
            push(
                out,
                &kinds.fall,
                world,
                Fall {
                    faction: ruling,
                    cause: DynastyCause::FactionDissolved,
                    day,
                }
                .to_payload(),
            );
            return Ok(());
        }

        // 2. Monthly mandate growth, recorded only when it actually grew.
        if day.is_multiple_of(dynasty::DAYS_PER_MONTH)
            && let Some(ruling) = ledger.current()
        {
            let mandate = ledger.mandate_of(ruling, day);
            let grew = ledger
                .last_mandate_of(ruling)
                .is_none_or(|last| mandate > last.points);
            if grew && mandate > dynasty::MANDATE_MIN {
                push(
                    out,
                    &kinds.mandate,
                    world,
                    Mandate {
                        faction: ruling,
                        points: mandate,
                        cause: MandateCause::Growth,
                        day,
                    }
                    .to_payload(),
                );
            }
        }

        // 3. The yearly squander: one roll, drawn once a year.
        if day == year_start_day
            && let Some(ruling) = ledger.current()
        {
            let power = crate::politics::power_score(cx.state, ruling);
            if power >= dynasty::FLOURISHING_POWER {
                let mut stream = cx.rng.stream(ruling, Purpose::Faction);
                let roll = draw(&mut stream)?;
                if i64::from(roll) <= dynasty::LAVISHNESS_PROBABILITY_BP {
                    let mandate = ledger
                        .mandate_of(ruling, day)
                        .saturating_sub(dynasty::LAVISHNESS_COST);
                    push(
                        out,
                        &kinds.mandate,
                        world,
                        Mandate {
                            faction: ruling,
                            points: mandate,
                            cause: MandateCause::Lavishness,
                            day,
                        }
                        .to_payload(),
                    );
                }
            }
        }

        // 4. The phase decision.
        write_phase(
            cx,
            &ledger,
            PhaseFacts {
                factions: &factions,
                day,
                treasury,
                subject: world,
                kinds: &kinds,
            },
            out,
        )?;

        Ok(())
    }
}

/// Everything the phase decision reads that is not the ledger or the state itself.
struct PhaseFacts<'a> {
    factions: &'a [EntityId],
    day: u32,
    treasury: i64,
    subject: EntityId,
    kinds: &'a DynastyKinds,
}

/// Take power, flourish, decline, or fall — at most [`dynasty::MAX_TURNS_PER_TICK`] turn a tick.
fn write_phase(
    cx: &SystemContext<'_>,
    ledger: &DynastyLedger,
    facts: PhaseFacts<'_>,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let PhaseFacts {
        factions,
        day,
        treasury,
        subject,
        kinds,
    } = facts;
    // Nobody rules yet: the strongest house that can afford a court takes the throne.
    let Some(ruling) = ledger.current() else {
        let Some(strongest) = crate::politics::strongest_faction(cx.state) else {
            return Ok(());
        };
        let power = crate::politics::power_score(cx.state, strongest);
        if !dynasty::can_found(power, treasury) {
            return Ok(());
        }
        let ascension = Dynastic {
            faction: strongest,
            era: dynasty::era_for(day, strongest),
            day,
            power,
        };
        push(out, &kinds.ascension, subject, ascension.to_payload());
        // The founding bank. Without it a house reads `MANDATE_MIN` — the extinction threshold —
        // until its first monthly growth lands, so every dynasty would die on the second day.
        let bank = Mandate {
            faction: strongest,
            points: dynasty::MANDATE_FOUNDING,
            cause: MandateCause::Growth,
            day,
        };
        push(out, &kinds.mandate, subject, bank.to_payload());
        return Ok(());
    };

    let power = crate::politics::power_score(cx.state, ruling);
    let mandate = ledger.mandate_of(ruling, day);
    let Some(phase) = ledger.phase_of(ruling) else {
        return Ok(());
    };
    let founded_power = ledger
        .signal(ruling, power, day)
        .map_or(power, |signal| signal.founded_power);

    // A fallen house is final; nothing below reopens it.
    if !phase.is_living() {
        return Ok(());
    }

    // Before anything else: has the mandate, the standing or the purse run out?
    if let Some(cause) = dynasty::should_fall(power, treasury, mandate) {
        // A rich mandate may be spent to survive one collapse, and that spend is its own fact.
        if cause != DynastyCause::MandateExhausted && dynasty::can_pay_relief(mandate) {
            let points = mandate.saturating_sub(dynasty::MANDATE_RELIEF_COST);
            push(
                out,
                &kinds.mandate,
                subject,
                Mandate {
                    faction: ruling,
                    points,
                    cause: MandateCause::Relief,
                    day,
                }
                .to_payload(),
            );
            return Ok(());
        }
        push(
            out,
            &kinds.fall,
            subject,
            Fall {
                faction: ruling,
                cause,
                day,
            }
            .to_payload(),
        );
        write_succession(cx, factions, ruling, day, subject, kinds, out);
        return Ok(());
    }

    // A house in its prime.
    if phase == DynastyPhase::Founding && dynasty::can_flourish(power, mandate) {
        let turn = DynastyTurn {
            faction: ruling,
            from: DynastyPhase::Founding,
            to: DynastyPhase::Flourishing,
            day,
            power,
        };
        push(out, &kinds.turn, subject, turn.to_payload());
        return Ok(());
    }

    // Slipping into decline.
    if phase != DynastyPhase::Declining
        && dynasty::should_decline(founded_power, power, treasury).is_some()
    {
        let turn = DynastyTurn {
            faction: ruling,
            from: phase,
            to: DynastyPhase::Declining,
            day,
            power,
        };
        push(out, &kinds.turn, subject, turn.to_payload());
    }

    Ok(())
}

/// Hand the throne to the strongest surviving house, and record the war that decided it.
fn write_succession(
    cx: &SystemContext<'_>,
    factions: &[EntityId],
    ruling: EntityId,
    day: u32,
    subject: EntityId,
    kinds: &DynastyKinds,
    out: &mut ChangeSet,
) {
    let best = factions
        .iter()
        .copied()
        .filter(|faction| *faction != ruling)
        .max_by_key(|faction| (crate::politics::power_score(cx.state, *faction), *faction));
    let Some(heir) = best else {
        return;
    };
    push(
        out,
        &kinds.succession,
        subject,
        Succession {
            from: ruling,
            to: heir,
            day,
        }
        .to_payload(),
    );
    push(
        out,
        &kinds.civil_war,
        subject,
        CivilWar {
            winner: heir,
            loser: ruling,
            day,
        }
        .to_payload(),
    );
}

/// The subject world-level political facts hang off: the lowest region, so the kernel accepts them.
///
/// `None` means the world has no region to hang a fact on. That is not an error: a world without
/// regions has no court, no dynasty and no politics of any kind, exactly like a world without a
/// calendar has no yearly rule. Returning an error here made a bare `WorldState::default()` fail to
/// tick at all, which is how the fault-injection harness found it — the writer died before the
/// window it was supposed to be killed in could even open.
fn subject(state: &crate::state::WorldState) -> Option<EntityId> {
    dynasty::world_subject(state)
}

/// The fact kinds this system writes, resolved once.
fn kinds() -> Result<DynastyKinds, SystemError> {
    Ok(DynastyKinds {
        ascension: resolve(dynasty::ascension_kind())?,
        turn: resolve(dynasty::turn_kind())?,
        mandate: resolve(dynasty::mandate_kind())?,
        fall: resolve(dynasty::fall_kind())?,
        succession: resolve(dynasty::succession_kind())?,
        civil_war: resolve(dynasty::civil_war_kind())?,
    })
}

/// The resolved fact kinds.
struct DynastyKinds {
    /// A house took power.
    ascension: KindId,
    /// A house changed phase.
    turn: KindId,
    /// The mandate moved.
    mandate: KindId,
    /// A house fell.
    fall: KindId,
    /// The throne changed hands.
    succession: KindId,
    /// The war that decided it.
    civil_war: KindId,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(SYSTEM_ID.get(), 30);
        assert_eq!(META.id.get(), 30);
    }

    #[test]
    fn the_system_writes_only_the_narrative_lens() {
        // Read through locals so the assertions guard the constant instead of restating it.
        let writes = META.writes;
        let parallel_safe = META.parallel_safe;
        let cadence = META.cadence;
        assert_eq!(writes, &[StateLens::Narrative]);
        assert!(!parallel_safe);
        assert_eq!(cadence, Cadence::EVERY_TICK);
    }

    #[test]
    fn the_three_systems_share_one_stage_and_one_write() {
        // The three political systems are serialised against each other by the scheduler, so they
        // must agree on the stage and write the same lens.
        assert_eq!(META.stage, Stage::ResolveDomains);
        let previous = crate::systems::diplomacy_system::META;
        assert_eq!(previous.stage, META.stage);
        assert_eq!(previous.writes, META.writes);
        assert!(!previous.parallel_safe);
    }
}
