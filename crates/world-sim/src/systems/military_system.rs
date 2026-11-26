//! `rank` (id 32): the six-rung ladder, earned on the battlefield (CAP-068).
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::military::rank`]. The module owns the six rungs, the merit
//! rule and the fold; this system decides who is promoted on a tick.
//!
//! It does not give a being a `rank` or a `warMeritCount` field. [`crate::state::Being`] carries six
//! fields and none of them is a rank, so the rung is a fold over the rank facts and the merit is a
//! count of the battles the being's faction won while the being was alive.
//!
//! # The property the capability is judged on
//!
//! **军功可查，且只升一阶** — a being's rung is exactly what its faction's won battles pay for
//! ([`crate::military::rank::rank_of_merits`]), and a promotion record always sits exactly one rung
//! above the being's previous one. A reader can therefore recompute any being's rung from the battle
//! log without trusting a counter.
//!
//! # Order of business in one tick
//!
//! Promotion is considered when the day rolls over, because merit is counted in battles and battles
//! are fought at most once a day. At most [`crate::military::MAX_PROMOTIONS_PER_BATTLE`] beings are
//! promoted per tick, chosen by merit and then by identifier, so a big battle cannot rewrite a whole
//! army in one day.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`, and no randomness at all: the ladder is a pure function of the
//! battle log and the being census.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::military::MAX_PROMOTIONS_PER_BATTLE;
use crate::military::rank::{self, Rank, RankCause, RankLedger};
use crate::military::war::WarLedger;
use crate::system::{System, SystemContext};

/// The registry id of the rank system.
pub const SYSTEM_ID: SystemId = SystemId::new(32);

/// How often the ladder is looked at: every tick, so the day gate can hold a promotion to one per
/// local day.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The declared metadata, kept in step with `docs/05-domain-runtime-contracts.md`.
///
/// It reads the society (who is alive and which faction they belong to) and the narrative (the
/// battle log it counts merit from and the rank log it folds), and it writes the narrative only: a
/// rank is a fact, not a field.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society, StateLens::Narrative],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// The rank system.
#[derive(Debug, Default, Clone, Copy)]
pub struct MilitarySystem;

impl MilitarySystem {
    /// A new rank system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for MilitarySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kind = resolve(rank::rank_kind())?;

        let day = crate::culture::day_of(cx.state, now);
        if crate::culture::days_per_year(cx.state) == 0 {
            return Ok(());
        }
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let ranks = RankLedger::fold(cx.state);
        let wars = WarLedger::fold(cx.state);

        // A newly promoted being carries its faction's merit, so the fold and the writer agree on
        // what a rung means. Candidates are every living being whose earned rung is above the one it
        // holds, visited by (earned rung descending, identifier ascending).
        let mut candidates: Vec<(EntityId, u8, u8)> = Vec::new();
        for being in cx.state.society.beings.values() {
            if !being.alive {
                continue;
            }
            let Some(faction) = crate::society::faction_of(cx.state, being.id) else {
                continue;
            };
            let merits = u32::try_from(wars.victories_of(faction, 0)).unwrap_or(u32::MAX);
            let earned = rank::rank_of_merits(merits);
            let current = ranks.rung_of(being.id);
            if earned <= current {
                continue;
            }
            // One rung a day: the ladder is walked, never jumped.
            // An unranked being enters at the lowest rung; an officer climbs one rung a day.
            let next = if current < rank::LOWEST_RUNG {
                rank::LOWEST_RUNG
            } else {
                rank::next_rank(current).unwrap_or(earned).min(earned)
            };
            if next <= current {
                continue;
            }
            candidates.push((being.id, current, next));
        }
        candidates.sort_by(|left, right| right.2.cmp(&left.2).then_with(|| left.0.cmp(&right.0)));

        for (being, _rung, next) in candidates.into_iter().take(MAX_PROMOTIONS_PER_BATTLE) {
            let subject = being;
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
                    .with_payload(Payload::new(
                        Rank {
                            being,
                            rung: next,
                            day,
                            cause: RankCause::Merit,
                        }
                        .to_payload(),
                    )),
            });
        }

        Ok(())
    }
}

/// Turn a domain error into the system's invalid-change error.
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(META.id.get(), 32);
    }

    #[test]
    fn the_system_writes_only_the_narrative_lens() {
        let writes = META.writes;
        let parallel_safe = META.parallel_safe;
        let cadence = META.cadence;
        assert_eq!(writes, &[StateLens::Narrative]);
        assert!(
            !parallel_safe,
            "a rank depends on the battle log the war system writes"
        );
        assert_eq!(cadence, Cadence::EVERY_TICK);
    }

    #[test]
    fn a_promotion_is_always_exactly_one_rung() {
        for rung in 0..=crate::military::RANK_MAX {
            let current = rung.max(1);
            let next = rank::next_rank(current);
            if let Some(next) = next {
                assert_eq!(
                    next,
                    current + 1,
                    "the ladder must be walked one rung at a time"
                );
            }
        }
    }
}
