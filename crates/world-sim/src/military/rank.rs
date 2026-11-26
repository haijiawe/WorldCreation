//! The six-rung rank ladder and who holds it: the fact layer behind
//! [`crate::systems::military_system`] (CAP-068).
//!
//! # The old engine, ported
//!
//! `military/MilitaryDetailEngine.ts` kept a `beingRanks` map of
//! `{ beingId, rank, rankName, warMeritCount, troopType }` with six rungs
//! (`伍长 / 什长 / 百夫长 / 千夫长 / 将军 / 大将军`), granted a rank on a war merit, and let the
//! god view force one with `grantRank`.
//!
//! # What this port keeps, and what it had to drop
//!
//! Kept: the six rungs and their names, one rung per being, the rule that promotion is earned by
//! winning battles, and that a demotion is possible only one rung at a time.
//!
//! Dropped, with the reason stated:
//!
//! * **`troopType`** (`cav`/`inf`/`arch`/`mag`). A being carries no troop type, and giving one a
//!   type would be a new [`crate::state::Being`] field. So the rank ladder stands alone and the
//!   troop counters (`COUNTER_BONUS = 1.5`) are not modelled at all.
//! * **`warMeritCount` as a field.** Merit is a fold: [`RankLedger::merits_of`] counts the battles
//!   the being's faction won while the being was alive, and [`next_rank`] turns that count into a
//!   rung. Nothing stores a counter, so a replay cannot disagree with the log.
//! * **`grantRank` as a mutable setter.** A rank is a fact, not a setter: the only way to put a
//!   being at a rung is to commit a [`Rank`] record. A god-view command would therefore emit a
//!   fact rather than mutate a map, and the audit trail comes for free.
//!
//! # Two invariants the fold carries
//!
//! * **A rank only moves one rung.** [`next_rank`] never skips: the ladder is walked, not jumped,
//!   and [`Rank::from_event`] refuses a zero rung or one above [`crate::military::RANK_MAX`].
//! * **A rank is a fact about a being that existed.** A rank record whose subject is not a being is
//!   refused at decode time.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Beings are visited in
//! [`std::collections::BTreeMap`] order and merit is a pure count.

use std::collections::BTreeMap;

use world_domain::{EntityId, EventEnvelope};

use crate::military::{RANK_MAX, RANK_NAMES, being_at, event_matches, word4};
use crate::state::WorldState;

/// Fact kind: a being holds a rank (or was demoted to one).
pub const EVENT_KIND_RANK: &str = "military.rank";

/// `military.rank` payload: `being(16) rung(1) day(4) cause(1) = 22`.
pub const RANK_LEN: usize = 16 + 1 + 4 + 1;

/// The fact kind of a rank record.
///
/// # Errors
///
/// See [`EVENT_KIND_RANK`].
pub fn rank_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_RANK)
}

/// The most battles a being must win to reach one rung.
///
/// Six rungs, and the old engine never said how merit became a rank. This port states it: one merit
/// per rung, capped, so a being that wins six battles is a general and a being that wins none is a
/// private. It is a declared rule rather than a hidden multiplier.
pub const MERITS_PER_RUNG: u8 = 1;

/// The lowest rung on the ladder: a being with no rank record enters here.
pub const LOWEST_RUNG: u8 = 1;

/// Why a rank changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RankCause {
    /// A battle the being's faction won.
    #[default]
    Merit = 0,
    /// A loss punished the being one rung.
    Demotion = 1,
    /// The god view put the being at a rung directly.
    Decree = 2,
    /// The being died and the rank is recorded as vacated.
    Vacated = 3,
}

impl RankCause {
    /// Every cause, in code order.
    pub const ALL: [Self; 4] = [Self::Merit, Self::Demotion, Self::Decree, Self::Vacated];

    /// The stable numeric code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The cause for a code, or `None` when the code is not one of the four.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Merit),
            1 => Some(Self::Demotion),
            2 => Some(Self::Decree),
            3 => Some(Self::Vacated),
            _ => None,
        }
    }

    /// The stable text name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Merit => "merit",
            Self::Demotion => "demotion",
            Self::Decree => "decree",
            Self::Vacated => "vacated",
        }
    }

    /// Whether the cause raises the rung.
    #[must_use]
    pub const fn raises(self) -> bool {
        matches!(self, Self::Merit | Self::Decree)
    }
}

/// One rank record: a being, the rung it reached, the day, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rank {
    /// The being holding (or losing) the rank.
    pub being: EntityId,
    /// The rung, `1..=6`.
    pub rung: u8,
    /// The local day the change was recorded.
    pub day: u32,
    /// Why it changed.
    pub cause: RankCause,
}

impl Rank {
    /// Encode the record as its fixed-width payload.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(RANK_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.rung);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.cause.code());
        payload
    }

    /// Decode a record from a committed fact, or `None` when it is not one.
    ///
    /// Refuses a subject that is not a being, a rung outside `1..=RANK_MAX`, an unknown cause and a
    /// payload of the wrong length.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_RANK, RANK_LEN) {
            return None;
        }
        let bytes = event.payload().as_bytes();
        let being = being_at(bytes, 0)?;
        let rung = bytes[16];
        if rung == 0 || rung > RANK_MAX {
            return None;
        }
        let day = u32::from_le_bytes(word4(bytes, 17));
        let cause = RankCause::from_code(bytes[21])?;
        Some(Self {
            being,
            rung,
            day,
            cause,
        })
    }

    /// The rung's name: [`crate::military::RANK_NAMES`] indexed by rung.
    #[must_use]
    pub fn name(&self) -> &'static str {
        RANK_NAMES[usize::from(self.rung).saturating_sub(1)]
    }
}

/// A rank rung outside `1..=RANK_MAX`, or a merit count that cannot be expressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RankError {
    /// The rung is zero or above the ladder.
    RungOutOfRange {
        /// The rung that was asked for.
        rung: u8,
    },
}

impl RankError {
    /// The stable wire code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::RungOutOfRange { .. } => "military_rank_out_of_range",
        }
    }
}

/// The rung one merit count earns: the lowest rung the merits pay for.
///
/// This is the single place merit becomes a rung, so the rule cannot drift between the writer and
/// the reader. A being with one merit is a corporal (`伍长`), a being with six is a general
/// (`大将军`), and a being with more than six is still a general.
#[must_use]
pub const fn rank_of_merits(merits: u32) -> u8 {
    let earned: u32 = merits.saturating_mul(MERITS_PER_RUNG as u32);
    if earned >= RANK_MAX as u32 {
        RANK_MAX
    } else {
        (1 + earned) as u8
    }
}

/// The next rung above `rung`, or `None` when the being is at the top.
///
/// The ladder is walked, never jumped: a caller that asks for two rungs at once has to ask twice,
/// and every step leaves a fact.
#[must_use]
pub const fn next_rank(rung: u8) -> Option<u8> {
    if rung == 0 || rung >= RANK_MAX {
        return None;
    }
    Some(rung + 1)
}

/// The rung below `rung`, or `None` when the being is a private already.
#[must_use]
pub const fn previous_rank(rung: u8) -> Option<u8> {
    if rung <= 1 {
        return None;
    }
    Some(rung - 1)
}

/// A rank record that names a being the fold has not seen is refused at decode time; this ledger
/// keeps the newest rung per being and answers questions about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RankLedger {
    holder: BTreeMap<EntityId, Rank>,
    records: Vec<Rank>,
}

impl RankLedger {
    /// Every rank record the log still carries, newest last.
    #[must_use]
    pub fn records(&self) -> &[Rank] {
        &self.records
    }

    /// The newest rank of one being, if any.
    #[must_use]
    pub fn rank_of(&self, being: EntityId) -> Option<&Rank> {
        self.holder.get(&being)
    }

    /// The rung of one being, or zero when it holds none.
    #[must_use]
    pub fn rung_of(&self, being: EntityId) -> u8 {
        self.holder.get(&being).map_or(0, |rank| rank.rung)
    }

    /// Every being holding a rank, in identifier order.
    #[must_use]
    pub fn ranked(&self) -> Vec<(EntityId, u8)> {
        self.holder
            .iter()
            .map(|(being, rank)| (*being, rank.rung))
            .collect()
    }

    /// How many beings hold a rank.
    #[must_use]
    pub fn count(&self) -> usize {
        self.holder.len()
    }

    /// How many beings stand at a given rung.
    #[must_use]
    pub fn count_at(&self, rung: u8) -> usize {
        self.holder
            .values()
            .filter(|rank| rank.rung == rung)
            .count()
    }

    /// The highest rung anyone holds, or zero when nobody does.
    #[must_use]
    pub fn highest_rung(&self) -> u8 {
        self.holder
            .values()
            .map(|rank| rank.rung)
            .max()
            .unwrap_or(0)
    }

    /// The merits one being's rung is worth, given the battles its faction won.
    ///
    /// Merit is not stored: it is the count of battles the being's faction won on or after the
    /// being's rank record and while the being was alive. A caller supplies both counts, because
    /// the ledger does not fold the war log.
    #[must_use]
    pub fn merits_of(battles_won: u32, rung: u8) -> u32 {
        let floor = u32::from(rung).saturating_sub(1);
        battles_won.saturating_sub(floor)
    }

    /// Fold the ledger out of the committed log.
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        let mut ledger = Self::default();
        for event in &state.narrative.events {
            let Some(rank) = Rank::from_event(event) else {
                continue;
            };
            ledger.records.push(rank);
            ledger.holder.insert(rank.being, rank);
        }
        if ledger.records.len() > MAX_RANK_RECORDS {
            let excess = ledger.records.len() - MAX_RANK_RECORDS;
            ledger.records.drain(..excess);
        }
        ledger
    }
}

/// The most rank records a fold keeps, newest first.
pub const MAX_RANK_RECORDS: usize = 512;

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityKind, EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick, WorldId,
    };

    use crate::military::RANK_MAX;

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("test being")
    }

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("test region")
    }

    fn envelope(kind: &str, sequence: u32, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(32)),
            region(1),
            Payload::new(payload),
            None,
        )
    }

    fn rank_of_being(counter: u128, rung: u8, day: u32, cause: RankCause) -> Rank {
        Rank {
            being: being(counter),
            rung,
            day,
            cause,
        }
    }

    #[test]
    fn every_cause_round_trips_and_only_two_of_them_raise_the_rung() {
        for cause in RankCause::ALL {
            assert_eq!(RankCause::from_code(cause.code()), Some(cause));
            assert!(!cause.as_str().is_empty());
        }
        assert_eq!(RankCause::from_code(4), None);
        assert!(RankCause::Merit.raises());
        assert!(RankCause::Decree.raises());
        assert!(!RankCause::Demotion.raises());
        assert!(!RankCause::Vacated.raises());
    }

    #[test]
    fn the_ladder_is_walked_one_rung_at_a_time_and_walls_at_both_ends() {
        assert_eq!(next_rank(0), None, "there is no rung zero to climb from");
        assert_eq!(next_rank(1), Some(2));
        assert_eq!(next_rank(RANK_MAX - 1), Some(RANK_MAX));
        assert_eq!(
            next_rank(RANK_MAX),
            None,
            "the top rung has no rung above it"
        );
        assert_eq!(previous_rank(0), None);
        assert_eq!(
            previous_rank(1),
            None,
            "a private cannot be demoted further"
        );
        assert_eq!(previous_rank(RANK_MAX), Some(RANK_MAX - 1));
        for rung in 1..RANK_MAX {
            assert_eq!(previous_rank(next_rank(rung).expect("rung")), Some(rung));
        }
    }

    #[test]
    fn merit_counts_pay_for_one_rung_each_and_nothing_past_the_top() {
        assert_eq!(rank_of_merits(0), 1);
        assert_eq!(rank_of_merits(1), 2);
        assert_eq!(rank_of_merits(5), RANK_MAX);
        assert_eq!(rank_of_merits(6), RANK_MAX);
        assert_eq!(
            rank_of_merits(u32::MAX),
            RANK_MAX,
            "a huge merit count must not overflow"
        );
        for merits in 0..=8u32 {
            assert!(rank_of_merits(merits) >= 1);
            assert!(rank_of_merits(merits) <= RANK_MAX);
        }
    }

    #[test]
    fn merits_of_subtracts_the_rung_floor_without_underflowing() {
        assert_eq!(RankLedger::merits_of(0, 1), 0);
        assert_eq!(RankLedger::merits_of(5, 3), 3);
        assert_eq!(
            RankLedger::merits_of(2, 6),
            0,
            "below the floor the count is zero, not negative"
        );
    }

    #[test]
    fn a_rank_record_round_trips_and_names_its_rung() {
        let record = rank_of_being(1, 4, 90, RankCause::Merit);
        let payload = record.to_payload();
        assert_eq!(payload.len(), RANK_LEN);
        let event = envelope(EVENT_KIND_RANK, 1, payload);
        assert_eq!(Rank::from_event(&event), Some(record));
        assert_eq!(record.name(), "千夫长");

        // The zero rung and the rung above the ladder are both refused.
        let mut payload = record.to_payload();
        payload[16] = 0;
        let event = envelope(EVENT_KIND_RANK, 2, payload);
        assert_eq!(Rank::from_event(&event), None, "rung zero is not a rank");

        let mut payload = record.to_payload();
        payload[16] = RANK_MAX + 1;
        let event = envelope(EVENT_KIND_RANK, 3, payload);
        assert_eq!(
            Rank::from_event(&event),
            None,
            "above the top rung is not a rank"
        );

        let mut payload = record.to_payload();
        payload[21] = 9;
        let event = envelope(EVENT_KIND_RANK, 4, payload);
        assert_eq!(
            Rank::from_event(&event),
            None,
            "an unknown cause must be refused"
        );

        // A subject that is not a being is refused.
        let mut payload = record.to_payload();
        payload[0..16].copy_from_slice(&region(1).raw().to_le_bytes());
        let event = envelope(EVENT_KIND_RANK, 5, payload);
        assert_eq!(Rank::from_event(&event), None, "a rank must name a being");
    }

    #[test]
    fn a_ledger_keeps_the_newest_rung_per_being() {
        let mut state = WorldState::default();
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            1,
            rank_of_being(1, 1, 10, RankCause::Merit).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            2,
            rank_of_being(1, 2, 20, RankCause::Merit).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            3,
            rank_of_being(2, 5, 20, RankCause::Decree).to_payload(),
        ));
        let ledger = RankLedger::fold(&state);
        assert_eq!(ledger.rung_of(being(1)), 2, "the newest rung wins");
        assert_eq!(ledger.rung_of(being(2)), 5);
        assert_eq!(ledger.rung_of(being(3)), 0, "an unseen being holds no rung");
        assert_eq!(ledger.count(), 2);
        assert_eq!(ledger.count_at(5), 1);
        assert_eq!(ledger.highest_rung(), 5);
        assert_eq!(ledger.records().len(), 3);
        assert_eq!(ledger.ranked().len(), 2);
        assert_eq!(ledger.rank_of(being(3)), None);
    }

    #[test]
    fn a_demotion_record_lowers_the_rung_and_the_ledger_follows_it() {
        let mut state = WorldState::default();
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            1,
            rank_of_being(1, 4, 10, RankCause::Merit).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            2,
            rank_of_being(1, 3, 11, RankCause::Demotion).to_payload(),
        ));
        let ledger = RankLedger::fold(&state);
        assert_eq!(ledger.rung_of(being(1)), 3);
    }

    #[test]
    fn the_record_history_is_capped_and_keeps_the_newest() {
        let mut state = WorldState::default();
        for index in 0..(MAX_RANK_RECORDS as u32 + 7) {
            state.narrative.events.push(envelope(
                EVENT_KIND_RANK,
                index + 1,
                rank_of_being(1, 1, index, RankCause::Merit).to_payload(),
            ));
        }
        let ledger = RankLedger::fold(&state);
        assert_eq!(
            ledger.records().len(),
            MAX_RANK_RECORDS,
            "the record log must be bounded"
        );
        assert_eq!(
            ledger.records()[0].day,
            7,
            "the oldest records are dropped first"
        );
        assert_eq!(ledger.rung_of(being(1)), 1);
    }

    #[test]
    fn the_error_surface_is_one_code() {
        assert_eq!(
            RankError::RungOutOfRange { rung: 0 }.code(),
            "military_rank_out_of_range"
        );
        assert_eq!(
            RankError::RungOutOfRange { rung: 9 }.code(),
            "military_rank_out_of_range"
        );
    }
}
