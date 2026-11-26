//! Sieges: an assault on a defended place, folded from a battle fact (CAP-068).
//!
//! # The old engine, ported
//!
//! `military/MilitaryDetailEngine.ts` had `SIEGE_ATTACKER_RATIO = 1.5` (an attacker needs half
//! again the defender's strength to take a place), `MAX_SIEGE_HISTORY = 100`, and a
//! `siegeResult: "attacker_win" | "defender_win"` per record.
//!
//! # What this port keeps, and what it had to drop
//!
//! Kept: the ratio rule, the two outcomes, and the history bound.
//!
//! Dropped: **`controlledByFaction`**. [`crate::state::Location`] has no owner, so a siege cannot
//! hand a place to anyone. What it can do — and does — is record that a place was assaulted, by
//! whom, with what odds, and who held it; a reader who needs "who owns this place" has to ask the
//! war log about the factions, not the place.
//!
//! This module deliberately does not duplicate [`crate::military::war::Battle`]: a siege **is** a
//! battle with `siege: true`. The siege view is a filtered projection of the battle fold, so there
//! is one record of what happened and not two that can drift.
//!
//! # Determinism
//!
//! Pure functions over a [`crate::military::war::Battle`]; no clock, no randomness.

use world_domain::EntityId;

use crate::military::SIEGE_ATTACKER_RATIO_BP;
use crate::military::war::{Battle, WarLedger};

/// Who held the place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SiegeOutcome {
    /// The attacker took it.
    #[default]
    AttackerWon = 0,
    /// The defender held it.
    DefenderWon = 1,
}

impl SiegeOutcome {
    /// Every outcome, in code order.
    pub const ALL: [Self; 2] = [Self::AttackerWon, Self::DefenderWon];

    /// The stable numeric code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The outcome for a code, or `None` when the code is not one of the two.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::AttackerWon),
            1 => Some(Self::DefenderWon),
            _ => None,
        }
    }

    /// The stable text name — the old engine's `siegeResult` strings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AttackerWon => "attacker_win",
            Self::DefenderWon => "defender_win",
        }
    }
}

/// Whether an assault succeeds at the given rolled strengths.
///
/// The old rule, in integers: the attacker needs
/// [`SIEGE_ATTACKER_RATIO_BP`] / `BP_SCALE` times the defender's field. The comparison is on the
/// rolled strengths, not on the census, because that is what a battle is decided on.
#[must_use]
pub fn succeeds(attacker: u32, defender: u32) -> bool {
    let lhs = u64::from(attacker)
        .saturating_mul(u64::try_from(crate::military::BP_SCALE).unwrap_or(10_000));
    let rhs = u64::from(defender)
        .saturating_mul(u64::try_from(SIEGE_ATTACKER_RATIO_BP).unwrap_or(15_000));
    lhs > rhs
}

/// The attacker's requirement for a siege, as a strength figure.
#[must_use]
pub fn requirement(defender: u32) -> u64 {
    u64::from(defender).saturating_mul(u64::try_from(SIEGE_ATTACKER_RATIO_BP).unwrap_or(15_000))
        / u64::try_from(crate::military::BP_SCALE).unwrap_or(10_000)
}

/// One siege, as a view over the battle that decided it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Siege {
    /// The pair, in identifier order.
    pub pair: (EntityId, EntityId),
    /// The local day.
    pub day: u32,
    /// Who won.
    pub outcome: SiegeOutcome,
    /// The attacker's rolled strength.
    pub attacker: u32,
    /// The defender's rolled strength.
    pub defender: u32,
    /// How many beings died.
    pub casualties: u8,
}

impl Siege {
    /// The siege a battle amounts to, or `None` when the battle was a field engagement.
    #[must_use]
    pub fn of(battle: &Battle) -> Option<Self> {
        if !battle.siege {
            return None;
        }
        let outcome = if battle.low_won {
            SiegeOutcome::AttackerWon
        } else {
            SiegeOutcome::DefenderWon
        };
        Some(Self {
            pair: battle.pair,
            day: battle.day,
            outcome,
            attacker: battle.attacker,
            defender: battle.defender,
            casualties: battle.casualties,
        })
    }

    /// Whether the assault reached the requirement.
    ///
    /// A siege record whose own columns do not re-derive is refused by
    /// [`Siege::of`] callers in tests; this is the check.
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        let expected = succeeds(self.attacker, self.defender);
        (self.outcome == SiegeOutcome::AttackerWon) == expected
    }
}

/// A projection of every siege in the battle log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiegeLedger {
    sieges: Vec<Siege>,
}

impl SiegeLedger {
    /// Every siege the log still carries, oldest first.
    #[must_use]
    pub fn sieges(&self) -> &[Siege] {
        &self.sieges
    }

    /// How many sieges there are.
    #[must_use]
    pub fn count(&self) -> usize {
        self.sieges.len()
    }

    /// How many an attacker took.
    #[must_use]
    pub fn taken(&self) -> usize {
        self.sieges
            .iter()
            .filter(|siege| siege.outcome == SiegeOutcome::AttackerWon)
            .count()
    }

    /// How many a defender held.
    #[must_use]
    pub fn held(&self) -> usize {
        self.sieges
            .iter()
            .filter(|siege| siege.outcome == SiegeOutcome::DefenderWon)
            .count()
    }

    /// Every siege one faction attacked.
    #[must_use]
    pub fn assaults_by(&self, faction: EntityId) -> Vec<&Siege> {
        let pair = faction;
        self.sieges
            .iter()
            .filter(|siege| siege.pair.0 == pair || siege.pair.1 == pair)
            .filter(|siege| siege.outcome == SiegeOutcome::AttackerWon)
            .collect()
    }

    /// The newest sieges, newest last, bounded by [`crate::military::war::MAX_BATTLES`].
    #[must_use]
    pub fn fold(wars: &WarLedger) -> Self {
        let sieges = wars
            .battles()
            .iter()
            .filter_map(Siege::of)
            .collect::<Vec<_>>();
        Self { sieges }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::military::pair_key;
    use crate::military::war::{Battle, WarIntensity};
    use crate::state::WorldState;

    fn faction(counter: u128) -> world_domain::EntityId {
        world_domain::EntityId::from_parts(world_domain::EntityKind::Faction, counter)
            .expect("test faction")
    }

    fn battle(attacker: u32, defender: u32, siege: bool, low_won: bool) -> Battle {
        Battle {
            pair: pair_key(faction(1), faction(2)),
            day: 40,
            intensity: WarIntensity::Limited,
            low_won,
            siege,
            attacker,
            defender,
            casualties: 3,
        }
    }

    #[test]
    fn both_outcomes_round_trip_and_use_the_old_engine_names() {
        for outcome in SiegeOutcome::ALL {
            assert_eq!(SiegeOutcome::from_code(outcome.code()), Some(outcome));
        }
        assert_eq!(SiegeOutcome::from_code(2), None);
        assert_eq!(SiegeOutcome::AttackerWon.as_str(), "attacker_win");
        assert_eq!(SiegeOutcome::DefenderWon.as_str(), "defender_win");
    }

    #[test]
    fn the_attacker_needs_half_again_the_defenders_field() {
        // Exactly 1.5x is not enough: the rule is "strictly more than the ratio".
        assert!(!succeeds(1_500, 1_000));
        assert!(succeeds(1_501, 1_000));
        assert!(!succeeds(900, 1_000));
        assert_eq!(requirement(1_000), 1_500);
        assert_eq!(requirement(0), 0);
        assert!(succeeds(1, 0), "an undefended place always falls");
    }

    #[test]
    fn only_a_siege_battle_becomes_a_siege() {
        assert_eq!(
            Siege::of(&battle(700, 300, false, true)),
            None,
            "a field battle is not a siege"
        );
        let siege = Siege::of(&battle(1_600, 1_000, true, true)).expect("siege");
        assert_eq!(siege.outcome, SiegeOutcome::AttackerWon);
        assert!(siege.is_consistent());

        let siege = Siege::of(&battle(1_400, 1_000, true, false)).expect("siege");
        assert_eq!(siege.outcome, SiegeOutcome::DefenderWon);
        assert!(siege.is_consistent());
    }

    #[test]
    fn a_siege_whose_columns_do_not_re_derive_is_inconsistent() {
        // Claiming a win with less than the required ratio is an inconsistent record.
        let bogus = Siege {
            pair: pair_key(faction(1), faction(2)),
            day: 40,
            outcome: SiegeOutcome::AttackerWon,
            attacker: 1_000,
            defender: 1_000,
            casualties: 0,
        };
        assert!(
            !bogus.is_consistent(),
            "a win below the ratio cannot be consistent"
        );
    }

    #[test]
    fn a_ledger_projects_only_the_sieges_and_counts_both_outcomes() {
        let mut state = WorldState::default();
        let pair = pair_key(faction(1), faction(2));
        for (day, siege, attacker, defender, low_won) in [
            (10u32, true, 1_600u32, 1_000u32, true),
            (11, false, 500, 500, true),
            (12, true, 1_400, 1_000, false),
        ] {
            state.narrative.events.push(envelope_for(
                crate::military::war::EVENT_KIND_BATTLE,
                day + 1,
                Battle {
                    pair,
                    day,
                    intensity: WarIntensity::Border,
                    low_won,
                    siege,
                    attacker,
                    defender,
                    casualties: 1,
                }
                .to_payload(),
            ));
        }
        let wars = WarLedger::fold(&state);
        assert_eq!(wars.battles().len(), 3);
        assert_eq!(wars.sieges(), 2);
        let ledger = SiegeLedger::fold(&wars);
        assert_eq!(ledger.count(), 2, "the field battle must not be projected");
        assert_eq!(ledger.taken(), 1);
        assert_eq!(ledger.held(), 1);
        assert_eq!(ledger.assaults_by(pair.0).len(), 1);
        assert_eq!(ledger.sieges()[0].day, 10, "order is the log's order");
    }

    fn envelope_for(kind: &str, sequence: u32, payload: Vec<u8>) -> world_domain::EventEnvelope {
        use world_domain::{
            EventActor, EventEnvelope, EventId, EventSequence, KindId, Payload, SystemId, Tick,
            WorldId,
        };

        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(31)),
            world_domain::EntityId::from_parts(world_domain::EntityKind::Region, 1)
                .expect("test region"),
            Payload::new(payload),
            None,
        )
    }
}
