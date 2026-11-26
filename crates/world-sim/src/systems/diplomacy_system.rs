//! `diplomacy` (id 29): envoys, marriages and treaties between factions (CAP-066).
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::politics::diplomacy`]. The module owns the record model and
//! the relation curve; this system decides which mission gets attempted on a tick.
//!
//! It does not give a faction a relation field. [`crate::state::Society::factions`] carries an
//! identifier, a name, a founding tick and a strength, so the relation between two factions is a
//! fold over the envoy and agreement facts — that is also why a replay reproduces it exactly.
//!
//! # The property the capability is judged on
//!
//! **关系可推导** — [`diplomacy::DiplomacyLedger::relation_between`] recomputes a pair's standing
//! from the facts (landed missions warm it, silence drifts it back to neutral), and
//! [`diplomacy::DiplomacyLedger::allied`] / [`diplomacy::DiplomacyLedger::at_peace`] answer
//! questions about treaties without any second store.
//!
//! # Order of business in one tick
//!
//! 1. Only the first tick of a season does anything: envoys travel a season at a time, exactly as
//!    the old engine had it.
//! 2. An envoy is sent, then its result is written — the outcome is its own fact, so a mission
//!    that was refused still leaves a trace in the relation.
//! 3. Marriages and treaties are written only when the pair's relation is warm enough for them.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Pairs are visited in ascending `(from, to)` order, every loop
//! is capped, and every roll comes from the system's own [`world_rng`] stream keyed on the pair's
//! lower member.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::politics::diplomacy::{
    self, DiplomacyAction, DiplomacyLedger, Envoy, EnvoyOutcome, EnvoyResult, Marriage, Treaty,
};
use crate::system::{System, SystemContext};

/// The registry id of the diplomacy system.
pub const SYSTEM_ID: SystemId = SystemId::new(29);

/// How often diplomacy is looked at: every tick, so the seasonal gate decides when a mission is
/// actually attempted.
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

/// The diplomacy system.
#[derive(Debug, Default, Clone, Copy)]
pub struct DiplomacySystem;

impl DiplomacySystem {
    /// A new diplomacy system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for DiplomacySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let day = crate::culture::day_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 || diplomacy::SEASON_DAYS == 0 {
            // Without a calendar there are no seasons, and every rule here is quoted per season.
            return Ok(());
        }
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }
        if !diplomacy::is_season_start(day, days_per_year) {
            return Ok(());
        }

        let year_start_day = day.saturating_sub(crate::culture::day_of_year(cx.state, now));
        let ledger = diplomacy::ledger(cx.state, now);
        let factions = crate::politics::factions(cx.state);
        if factions.len() < diplomacy::MIN_FACTIONS_FOR_DIPLOMACY {
            return Ok(());
        }

        // The decision happens on a season boundary, but the "one mission a year per pair" dial is
        // measured from the local year's first day. Passing the season's own day here would make
        // the window slide with the season and the same pair would be contacted four times a year.
        let window = YearWindow {
            day,
            start: year_start_day,
            days: days_per_year,
        };
        write_missions(cx, &ledger, &factions, window, &kinds, out)?;
        write_agreements(cx, &ledger, &factions, day, &kinds, out)?;

        Ok(())
    }
}

/// The fact kinds this system writes, resolved once.
fn kinds() -> Result<DiplomacyKinds, SystemError> {
    Ok(DiplomacyKinds {
        sent: resolve(diplomacy::envoy_sent_kind())?,
        result: resolve(diplomacy::envoy_result_kind())?,
        marriage: resolve(diplomacy::marriage_kind())?,
        treaty: resolve(diplomacy::treaty_kind())?,
    })
}

/// The resolved fact kinds.
struct DiplomacyKinds {
    /// An envoy left.
    sent: KindId,
    /// An envoy came back with an answer.
    result: KindId,
    /// Two factions were joined by marriage.
    marriage: KindId,
    /// Two factions signed an agreement.
    treaty: KindId,
}

/// The subject a world-level political fact hangs off: the lowest region, so the kernel can
/// resolve it. A world with no region yet cannot carry such a fact.
/// The subject diplomatic facts hang off: the lowest region, so the kernel accepts them.
///
/// `None` means the world has no region. A world without regions has no factions to send envoys
/// between, so it is inert, not broken.
fn world_subject(cx: &SystemContext<'_>) -> Option<EntityId> {
    crate::politics::world_subject(cx.state)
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

/// The span the annual dial is measured over: the tick's own day, the local year's first day and
/// the length of that year.
#[derive(Clone, Copy, Debug)]
struct YearWindow {
    /// The local day the system is deciding on.
    day: u32,
    /// The local day the current year began.
    start: u32,
    /// How many local days a year holds.
    days: u32,
}

/// Send envoys, at most [`diplomacy::MAX_ENVOYS_PER_TICK`] of them, and record each answer.
fn write_missions(
    cx: &SystemContext<'_>,
    ledger: &DiplomacyLedger,
    factions: &[EntityId],
    window: YearWindow,
    kinds: &DiplomacyKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if diplomacy::MAX_ENVOYS_PER_TICK == 0 {
        return Ok(());
    }
    let Some(subject) = world_subject(cx) else {
        return Ok(());
    };
    let mut written = 0usize;
    for (index, from) in factions.iter().enumerate() {
        if written >= diplomacy::MAX_ENVOYS_PER_TICK {
            return Ok(());
        }
        for to in factions.iter().skip(index + 1) {
            if written >= diplomacy::MAX_ENVOYS_PER_TICK {
                return Ok(());
            }
            let (low, high) = ordered(*from, *to);
            if ledger.envoy_this_year(low, high, window.start, window.days) {
                continue;
            }
            let mut stream = cx.rng.stream(low, Purpose::Faction);
            let action_roll = draw(&mut stream)?;
            let action = pick_action(action_roll);
            let outcome_roll = draw(&mut stream)?;
            let result = pick_result(outcome_roll);
            let envoy = Envoy {
                from: low,
                to: high,
                action,
                day: window.day,
            };
            push(out, &kinds.sent, subject, envoy.to_payload());
            let outcome = EnvoyOutcome {
                pair: (low, high),
                result,
                day: window.day,
            };
            push(out, &kinds.result, subject, outcome.to_payload());
            written += 1;
        }
    }
    Ok(())
}

/// Sign marriages and treaties where the relation has warmed enough for them.
fn write_agreements(
    cx: &SystemContext<'_>,
    ledger: &DiplomacyLedger,
    factions: &[EntityId],
    day: u32,
    kinds: &DiplomacyKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if diplomacy::MAX_AGREEMENTS_PER_TICK == 0 {
        return Ok(());
    }
    let Some(subject) = world_subject(cx) else {
        return Ok(());
    };
    let mut written = 0usize;
    let mut used: Vec<EntityId> = Vec::new();
    for (index, first) in factions.iter().enumerate() {
        if written >= diplomacy::MAX_AGREEMENTS_PER_TICK {
            return Ok(());
        }
        for second in factions.iter().skip(index + 1) {
            if written >= diplomacy::MAX_AGREEMENTS_PER_TICK {
                return Ok(());
            }
            let (low, high) = ordered(*first, *second);
            if used.contains(&low) || used.contains(&high) {
                continue;
            }
            let relation = ledger.relation_between(low, high, day);
            if relation.alliance_ready() {
                let treaty = Treaty {
                    pair: (low, high),
                    action: DiplomacyAction::Alliance,
                    day,
                };
                push(out, &kinds.treaty, subject, treaty.to_payload());
                written += 1;
                used.push(low);
                used.push(high);
                continue;
            }
            if !relation.friendly() {
                continue;
            }
            // A warm pair marries its two lowest living members when it can, and signs peace
            // otherwise. A marriage is the stronger bond, so it is tried first.
            let wedded = match (
                diplomacy::lowest_living_member(cx.state, low),
                diplomacy::lowest_living_member(cx.state, high),
            ) {
                (Some(first_being), Some(second_being)) if first_being != second_being => {
                    let marriage = Marriage {
                        pair: (low, high),
                        first: first_being,
                        second: second_being,
                        day,
                    };
                    push(out, &kinds.marriage, subject, marriage.to_payload());
                    true
                }
                _ => false,
            };
            if !wedded {
                let treaty = Treaty {
                    pair: (low, high),
                    action: DiplomacyAction::Peace,
                    day,
                };
                push(out, &kinds.treaty, subject, treaty.to_payload());
            }
            written += 1;
            used.push(low);
            used.push(high);
        }
    }
    Ok(())
}

/// Put a pair in ascending identifier order, the order every record insists on.
fn ordered(first: EntityId, second: EntityId) -> (EntityId, EntityId) {
    if first <= second {
        (first, second)
    } else {
        (second, first)
    }
}

/// Map a roll onto one of the six diplomatic postures, spreading the scale evenly.
fn pick_action(roll: i32) -> DiplomacyAction {
    let all = DiplomacyAction::ALL;
    let width = i64::from(BP_SCALE) / all.len() as i64;
    let index = i64::from(roll).rem_euclid(i64::from(BP_SCALE)) / width.max(1);
    let index = usize::try_from(index).unwrap_or(0);
    all[index.min(all.len() - 1)]
}

/// Map a roll onto an envoy result: most missions land, a few are refused, some are lost.
fn pick_result(roll: i32) -> EnvoyResult {
    let value = i64::from(roll).rem_euclid(i64::from(BP_SCALE));
    if value < 6_000 {
        EnvoyResult::Accepted
    } else if value < 9_000 {
        EnvoyResult::Refused
    } else {
        EnvoyResult::Lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(SYSTEM_ID.get(), 29);
        assert_eq!(META.id.get(), 29);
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
    fn every_action_is_reachable_from_a_roll() {
        let mut seen: Vec<DiplomacyAction> = Vec::new();
        for step in 0..60 {
            let roll = step * (BP_SCALE as i32 / 60);
            let action = pick_action(roll);
            if !seen.contains(&action) {
                seen.push(action);
            }
        }
        assert_eq!(seen.len(), DiplomacyAction::ALL.len());
    }
}
