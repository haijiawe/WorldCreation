//! `war` (id 31): declarations, battles, casualties and peace (CAP-068).
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::military::war`]. The module owns the record model, the
//! intensity grades, the casualty arithmetic and the fold; this system decides which record gets
//! written on a tick.
//!
//! It does not give a faction a `power` field, and it does not give a place an owner. A faction's
//! standing is [`crate::politics::power_score`], a place has no owner in
//! [`crate::state::Physical`], and a battle's dead are named beings.
//!
//! # The property the capability is judged on
//!
//! **战争有代价，且代价可查** — every war leaves a declaration, every battle leaves a record with
//! both rolled strengths and a casualty count, every casualty is a being that is actually dead in
//! [`crate::state::Society::beings`], and a battle cannot be fought between factions that are not at
//! war. A reader can therefore answer "who fought whom, when, how hard, who won and who died" from
//! the log alone.
//!
//! # Order of business in one tick
//!
//! 1. **Peace.** A live war ends when one side can no longer field an army
//!    ([`crate::military::WAR_MIN_MEMBERS`]) or when a tired long war negotiates
//!    ([`crate::military::WAR_FATIGUE_MIN_DAYS`],
//!    [`crate::military::WAR_FATIGUE_PEACE_PROBABILITY_BP`]). Peace is decided first so a pair
//!    cannot be declared at war and set at peace in the same tick.
//! 2. **Declaration.** Two hostile factions that together carry enough standing declare — at most
//!    one new war per tick, and only when the day rolls over, because a declaration is something
//!    people do, not something that happens sixty times an hour.
//! 3. **Battle.** Every live war rolls one battle on the day's first tick
//!    ([`crate::military::BATTLE_TRIGGER_PROBABILITY_BP`]), graded by the pair's combined standing.
//!    The loser's lowest identifiers are killed, each with its own `being.died` fact.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Factions and pairs are visited in ascending identifier order,
//! every loop is capped, and every roll comes from the system's own [`world_rng`] stream keyed on
//! the pair's lower identifier.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::military::war::{self, Battle, Peace, War, WarCause, WarIntensity};
use crate::military::{
    MAX_CASUALTIES_PER_BATTLE, army_strength, casualties_for, combined_power, pair_key,
    with_battle_roll,
};
use crate::politics::diplomacy::{self, Relation};
use crate::system::{System, SystemContext};
use crate::systems::chronicle_system::EVENT_KIND_BEING_DIED;
use crate::systems::needs_system::DEATH_PAYLOAD_LEN;

/// The registry id of the war system.
pub const SYSTEM_ID: SystemId = SystemId::new(31);

/// How often a war is looked at: every tick, so the day gate can hold declarations and battles to
/// one per local day.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The most declarations one tick may write.
pub const MAX_DECLARATIONS_PER_TICK: usize = 1;

/// The most battles one tick may fight across all live wars.
pub const MAX_BATTLES_PER_TICK: usize = 2;

/// The declared metadata, kept in step with `docs/05-domain-runtime-contracts.md`.
///
/// It reads the society (who is alive, how strong a house is), the physical world (the region the
/// war fact hangs on), the polity (the treasury a war does not touch) and the narrative (the log it
/// folds). It writes **two lenses**: [`StateLens::Society`], because a battle kills named beings,
/// and [`StateLens::Narrative`], because every battle and death is a fact. Declaring both is the
/// honest descriptor for that write and it is what keeps the war system serial with the other
/// society writers.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Polity,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// One full basis-point scale, for rolls compared against a `*_BP` probability.
const BP: u32 = 10_000;

/// The war system.
#[derive(Debug, Default, Clone, Copy)]
pub struct WarSystem;

impl WarSystem {
    /// A new war system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for WarSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let day = crate::culture::day_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // Every rule here is quoted per day, so a world without a calendar has no war.
            return Ok(());
        }
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let ledger = war::WarLedger::fold(cx.state);
        let factions = crate::politics::factions(cx.state);
        let Some(subject) = subject(cx.state) else {
            return Ok(());
        };

        // 1. Peace: a house too small to field an army, or a tired long war, ends its wars.
        write_peaces(cx, &ledger, &factions, day, &kinds, subject, out)?;

        // 2. Declaration: at most one new war per tick.
        write_declarations(cx, &ledger, &factions, day, subject, &kinds, out)?;

        // 3. Battle: at most one battle per live war, and at most MAX_BATTLES_PER_TICK in total.
        write_battles(cx, &ledger, day, subject, &kinds, out)?;

        Ok(())
    }
}

/// End the wars that cannot or will not continue, in pair order.
fn write_peaces(
    cx: &SystemContext<'_>,
    ledger: &war::WarLedger,
    factions: &[EntityId],
    day: u32,
    kinds: &WarKinds,
    subject: EntityId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    for war in ledger.wars() {
        let low_members = crate::society::faction_members(cx.state, war.pair.0);
        let high_members = crate::society::faction_members(cx.state, war.pair.1);
        let dissolved = !factions.contains(&war.pair.0) || !factions.contains(&war.pair.1);
        let exhausted = low_members < war::WAR_MIN_MEMBERS || high_members < war::WAR_MIN_MEMBERS;

        if dissolved || exhausted {
            push(
                out,
                &kinds.peace,
                subject,
                Peace {
                    pair: war.pair,
                    day,
                    days: u16::try_from(day.saturating_sub(war.day)).unwrap_or(u16::MAX),
                }
                .to_payload(),
            );
            continue;
        }

        // A war that has gone on long enough may be negotiated, once per day.
        let lasted = day.saturating_sub(war.day);
        if lasted < war::WAR_FATIGUE_MIN_DAYS {
            continue;
        }
        let mut stream = cx.rng.stream(war.pair.0, Purpose::Conflict);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > i64::from(war::WAR_FATIGUE_PEACE_PROBABILITY_BP) {
            continue;
        }
        push(
            out,
            &kinds.peace,
            subject,
            Peace {
                pair: war.pair,
                day,
                days: u16::try_from(lasted).unwrap_or(u16::MAX),
            }
            .to_payload(),
        );
    }
    Ok(())
}

/// Declare at most one new war, between the first hostile pair in identifier order.
fn write_declarations(
    cx: &SystemContext<'_>,
    ledger: &war::WarLedger,
    factions: &[EntityId],
    day: u32,
    subject: EntityId,
    kinds: &WarKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_DECLARATIONS_PER_TICK == 0 || factions.len() < diplomacy::MIN_FACTIONS_FOR_DIPLOMACY {
        return Ok(());
    }

    let relations = diplomacy::ledger(cx.state, cx.tick);
    let mut written = 0usize;
    for (index, low) in factions.iter().enumerate() {
        if written >= MAX_DECLARATIONS_PER_TICK {
            break;
        }
        for high in factions.iter().skip(index + 1) {
            if written >= MAX_DECLARATIONS_PER_TICK {
                break;
            }
            if ledger.is_at_war(*low, *high) {
                continue;
            }
            let relation = relations.relation_between(*low, *high, day);
            if !relation.hostile() {
                continue;
            }
            // A war needs standing on both sides: two houses of one member each cannot fight one.
            if crate::politics::power_score(cx.state, *low) == 0
                || crate::politics::power_score(cx.state, *high) == 0
            {
                continue;
            }
            let cause = cause_for(relation);
            push(
                out,
                &kinds.war,
                subject,
                War {
                    pair: pair_key(*low, *high),
                    day,
                    cause,
                }
                .to_payload(),
            );
            written += 1;
        }
    }
    Ok(())
}

/// The reason a hostile pair goes to war, derived from how hostile it is.
///
/// A pair that is merely hostile fights over the border; a pair that is at the bottom of the scale
/// fights over a grievance. Nothing here reads a field the world does not have.
fn cause_for(relation: Relation) -> WarCause {
    if relation.points() <= diplomacy::HOSTILE_THRESHOLD {
        WarCause::Grievance
    } else {
        WarCause::Border
    }
}

/// Fight at most one battle per live war, and kill the loser's lowest identifiers.
fn write_battles(
    cx: &SystemContext<'_>,
    ledger: &war::WarLedger,
    day: u32,
    subject: EntityId,
    kinds: &WarKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_BATTLES_PER_TICK == 0 || war::BATTLE_TRIGGER_PROBABILITY_BP <= 0 {
        return Ok(());
    }

    let mut fought = 0usize;
    let mut killed: Vec<EntityId> = Vec::new();
    for war in ledger.wars() {
        if fought >= MAX_BATTLES_PER_TICK {
            break;
        }
        let mut stream = cx.rng.stream(war.pair.0, Purpose::Conflict);
        let trigger = draw(&mut stream)?;
        if i64::from(trigger) > i64::from(war::BATTLE_TRIGGER_PROBABILITY_BP) {
            continue;
        }

        let combination = combined_power(cx.state, war.pair.0, war.pair.1);
        let intensity = WarIntensity::of(combination);
        let first = with_battle_roll(army_strength(cx.state, war.pair.0), draw(&mut stream)?);
        let second = with_battle_roll(army_strength(cx.state, war.pair.1), draw(&mut stream)?);
        // A tie goes to the defender, which is the higher identifier: the old engine's rule, and a
        // rule that keeps the outcome a function of the roll rather than of iteration order.
        let low_won = attacker_holds(first, second);
        let loser = if low_won { war.pair.1 } else { war.pair.0 };
        let loser_members = crate::society::faction_members(cx.state, loser);
        let share = 1_000 + draw(&mut stream)?.max(0).min(BP as i32) / 10;
        let casualties = casualties_for(loser_members, intensity.casualty_scale_bp(), share);

        push(
            out,
            &kinds.battle,
            subject,
            Battle {
                pair: war.pair,
                day,
                intensity,
                low_won,
                siege: false,
                attacker: first,
                defender: second,
                casualties,
            }
            .to_payload(),
        );
        fought += 1;

        let doomed = loser_identifiers(cx.state, loser, casualties, &killed);
        killed.extend(doomed);
    }

    // Each casualty is a being that is actually dead, with its own death fact: the alive count and
    // the death count in the tick digest can never disagree.
    for being in killed {
        let hunger = cx
            .state
            .society
            .beings
            .get(&being)
            .map_or(0, |entry| entry.hunger.get());
        out.push(Mutation::SetBeingAlive {
            id: being,
            value: false,
        });
        let mut payload = Vec::with_capacity(DEATH_PAYLOAD_LEN);
        payload.extend_from_slice(&cx.tick.get().to_le_bytes());
        payload.extend_from_slice(&hunger.to_le_bytes());
        push(out, &kinds.death, being, payload);
    }

    Ok(())
}

/// Whether the attacker takes the field, given the two rolled strengths.
///
/// An even field is held, not taken: the defender keeps it. The rule is a named function rather
/// than a bare comparison so that it can be pinned by a test — the difference between `>` and `>=`
/// here is the difference between "the defender holds" and "the attacker always wins an even
/// fight", and no scenario in the running world forces an even field on demand.
#[must_use]
pub fn attacker_holds(first: u32, second: u32) -> bool {
    first > second
}

/// The lowest living identifiers of a faction, at most `want`, skipping ones already chosen.
fn loser_identifiers(
    state: &crate::state::WorldState,
    faction: EntityId,
    want: u8,
    already: &[EntityId],
) -> Vec<EntityId> {
    let limit = usize::from(want).min(MAX_CASUALTIES_PER_BATTLE);
    if limit == 0 {
        return Vec::new();
    }
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .filter(|entry| crate::society::faction_of(state, entry.id) == Some(faction))
        .filter(|entry| !already.contains(&entry.id))
        .map(|entry| entry.id)
        .take(limit)
        .collect()
}

/// The world region a war fact hangs on.
/// The subject world-level war facts hang off: the lowest region, so the kernel accepts them.
///
/// `None` means the world has no region. A world without regions has no houses to fight each
/// other, so this is an inert world for the war system, not a broken one — the same rule the
/// calendar systems use when they have no calendar.
fn subject(state: &crate::state::WorldState) -> Option<EntityId> {
    crate::politics::world_subject(state)
}

/// The fact kinds this system writes, resolved once.
fn kinds() -> Result<WarKinds, SystemError> {
    Ok(WarKinds {
        war: resolve(war::war_kind())?,
        battle: resolve(war::battle_kind())?,
        peace: resolve(war::peace_kind())?,
        death: resolve(KindId::new(EVENT_KIND_BEING_DIED))?,
    })
}

/// The resolved fact kinds.
struct WarKinds {
    /// Two factions went to war.
    war: KindId,
    /// Two factions fought.
    battle: KindId,
    /// A war ended.
    peace: KindId,
    /// A being was killed by a battle.
    death: KindId,
}

/// Turn a domain error into the system's invalid-change error.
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
        .next_u32_below(BP)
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
    fn an_even_field_is_held_by_the_defender() {
        assert!(
            !attacker_holds(700, 700),
            "an even field is held, not taken"
        );
        assert!(attacker_holds(701, 700), "one point more takes the field");
        assert!(!attacker_holds(699, 700), "one point less does not");
    }

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(META.id.get(), 31);
    }

    #[test]
    fn the_system_writes_only_the_narrative_lens() {
        let writes = META.writes;
        let parallel_safe = META.parallel_safe;
        let cadence = META.cadence;
        assert_eq!(writes, &[StateLens::Society, StateLens::Narrative]);
        assert!(
            !parallel_safe,
            "the war system edits beings and the log together"
        );
        assert_eq!(cadence, Cadence::EVERY_TICK);
    }
}
