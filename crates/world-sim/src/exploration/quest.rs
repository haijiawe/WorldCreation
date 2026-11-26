//! The quest board: missions posted, aimed at a being, and closed (CAP-069).
//!
//! The old `QuestMissionEngine` kept a `quests: QuestRecord[]` with a generated string id, a title
//! drawn from one of three literal pools, a free-form `reward`, a free-form `difficulty` and a
//! `"open" | "completed"` status. Here a quest is two facts — it was posted, and it was closed —
//! and the fold answers the questions the old array answered.
//!
//! # What is deliberately missing
//!
//! **Titles.** The old engine picked from `GENERIC_QUEST_TITLES`, `ALLIANCE_QUEST_TITLES` and
//! `DESTINY_QUEST_TITLES`, all Chinese string literals. Prose belongs to the narrative bypass
//! (D-NARR-1) and a second naming scheme inside a fold layer would put unversioned text into the
//! event log. A quest carries a [`QuestKind`] instead, which is what a fold can validate.
//!
//! **The poster's choice of target.** The old engine filtered candidates by life-sim state that
//! this crate does not model; here a quest either has a target being or does not, and the system
//! decides whether to aim one.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. A quest's identifier is a fold of its posting day, its poster
//! and its kind, so the same world replayed twice reaches the same quest.

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, KindId, Tick};

use crate::state::WorldState;

/// Fact kind: a mission was posted.
pub const EVENT_KIND_POSTED: &str = "exploration.quest_posted";
/// Fact kind: a mission was closed.
pub const EVENT_KIND_CLOSED: &str = "exploration.quest_closed";

/// Payload length of a posting: id(8) + poster(16) + target(16) + reward(4) + kind(1) + day(4).
pub const QUEST_LEN: usize = 8 + 16 + 16 + 4 + 1 + 4;
/// Payload length of a closing: id(8) + closer(16) + outcome(1) + day(4).
pub const CLOSE_LEN: usize = 8 + 16 + 1 + 4;

/// Alias kept for symmetry with the other fact modules.
pub const MAX_QUEST_PAYLOAD_LEN: usize = QUEST_LEN;
/// Alias kept for symmetry with the other fact modules.
pub const MAX_QUEST_CLOSE_PAYLOAD_LEN: usize = CLOSE_LEN;

/// The fact kind of a posting.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid
/// [`world_domain::KindId`].
pub fn posted_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_POSTED)
}

/// The fact kind of a closing.
///
/// # Errors
///
/// See [`posted_kind`].
pub fn closed_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_CLOSED)
}

/// Which pool the old engine would have drawn the title from.
///
/// This is the only thing that survives of the three title pools: the *kind* of mission, not the
/// words. `Generic` is the everyday board, `Alliance` is posted after two factions agree, and
/// `Destiny` is the once-in-a-world errand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuestKind {
    /// The everyday board: put down bandits, gather herbs, escort a caravan.
    Generic = 0,
    /// A joint errand between two factions.
    Alliance = 1,
    /// A once-in-a-world errand.
    Destiny = 2,
}

impl QuestKind {
    /// Every kind.
    pub const ALL: [Self; 3] = [Self::Generic, Self::Alliance, Self::Destiny];

    /// The wire code, `0..=2`.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code, or `None` outside `0..=2`.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Generic),
            1 => Some(Self::Alliance),
            2 => Some(Self::Destiny),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Generic => "generic",
            Self::Alliance => "alliance",
            Self::Destiny => "destiny",
        }
    }

    /// The reward a mission of this kind pays, in grams of grain.
    #[must_use]
    pub const fn reward(self) -> u32 {
        match self {
            Self::Generic => 20,
            Self::Alliance => 45,
            Self::Destiny => 120,
        }
    }

    /// The chance (basis points) that an aimed mission is closed by the target's breakthrough.
    #[must_use]
    pub const fn close_bp(self) -> i32 {
        match self {
            Self::Generic => 1_000,
            Self::Alliance => 2_000,
            Self::Destiny => 3_500,
        }
    }
}

/// How a mission ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuestOutcome {
    /// Somebody finished it.
    Completed = 0,
    /// Nobody finished it and the board gave up.
    Abandoned = 1,
    /// The target died before the mission could be finished.
    Mourned = 2,
}

impl QuestOutcome {
    /// Every outcome.
    pub const ALL: [Self; 3] = [Self::Completed, Self::Abandoned, Self::Mourned];

    /// The wire code, `0..=2`.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code, or `None` outside `0..=2`.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Completed),
            1 => Some(Self::Abandoned),
            2 => Some(Self::Mourned),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Abandoned => "abandoned",
            Self::Mourned => "mourned",
        }
    }

    /// Whether the mission paid out.
    #[must_use]
    pub const fn pays(self) -> bool {
        matches!(self, Self::Completed)
    }
}

/// A mission posted by `poster` on `day`, optionally aimed at `target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Quest {
    /// The stable identifier ([`crate::exploration::artifact_id`] of the day, poster and kind).
    pub quest_id: u64,
    /// The being that posted it.
    pub poster: EntityId,
    /// The being it is aimed at, if any.
    pub target: Option<EntityId>,
    /// What it pays, in grams of grain.
    pub reward: u32,
    /// Which pool the old engine would have named it from.
    pub kind: QuestKind,
    /// The local day it was posted.
    pub day: u32,
}

impl Quest {
    /// Encode this fact as payload bytes. A missing target is written as sixteen zero bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(QUEST_LEN);
        payload.extend_from_slice(&self.quest_id.to_le_bytes());
        payload.extend_from_slice(&self.poster.raw().to_le_bytes());
        payload.extend_from_slice(
            &self
                .target
                .map_or(0u128, |target| target.raw())
                .to_le_bytes(),
        );
        payload.extend_from_slice(&self.reward.to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a posting fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_POSTED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != QUEST_LEN {
            return None;
        }
        let poster = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if poster.kind() != EntityKind::Being {
            return None;
        }
        let target_raw = u128::from_le_bytes(block(payload, 24));
        let target = if target_raw == 0 {
            None
        } else {
            let target = EntityId::from_raw(target_raw).ok()?;
            if target.kind() != EntityKind::Being {
                return None;
            }
            Some(target)
        };
        Some(Self {
            quest_id: u64::from_le_bytes(word(payload, 0)),
            poster,
            target,
            reward: u32::from_le_bytes(word4(payload, 40)),
            kind: QuestKind::from_code(payload[44])?,
            day: u32::from_le_bytes(word4(payload, 45)),
        })
    }

    /// Whether this mission is aimed at `being`.
    #[must_use]
    pub fn aims_at(&self, being: EntityId) -> bool {
        self.target == Some(being)
    }
}

/// A mission closed by `closer` on `day`, with `outcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QuestClose {
    /// The mission that was closed.
    pub quest_id: u64,
    /// The being that closed it.
    pub closer: EntityId,
    /// How it ended.
    pub outcome: QuestOutcome,
    /// The local day it was closed.
    pub day: u32,
}

impl QuestClose {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CLOSE_LEN);
        payload.extend_from_slice(&self.quest_id.to_le_bytes());
        payload.extend_from_slice(&self.closer.raw().to_le_bytes());
        payload.push(self.outcome.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a closing fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CLOSED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CLOSE_LEN {
            return None;
        }
        let closer = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if closer.kind() != EntityKind::Being {
            return None;
        }
        Some(Self {
            quest_id: u64::from_le_bytes(word(payload, 0)),
            closer,
            outcome: QuestOutcome::from_code(payload[24])?,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// Every mission a world has posted, and how each one ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestLedger {
    quests: BTreeMap<u64, Quest>,
    closes: BTreeMap<u64, QuestClose>,
}

impl QuestLedger {
    /// Fold the ledger from a committed log.
    ///
    /// Both fact kinds are permanent, so the fold reads the whole log. A mission posted beyond the
    /// [`crate::exploration::MAX_QUESTS`] ceiling was never written by this crate, so a log that
    /// holds more is merged as-is rather than silently truncated — the ceiling is enforced at the
    /// write side.
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        Self::from_events(&state.narrative.events)
    }

    /// Fold the ledger from an explicit event slice.
    #[must_use]
    pub fn from_events(events: &[EventEnvelope]) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(quest) = Quest::from_event(event) {
                ledger.quests.insert(quest.quest_id, quest);
            } else if let Some(close) = QuestClose::from_event(event) {
                let known = ledger.quests.contains_key(&close.quest_id);
                if known {
                    ledger.closes.insert(close.quest_id, close);
                }
            }
        }
        ledger
    }

    /// Post a mission. Returns `false` when the world is already at its ceiling.
    pub fn post(&mut self, quest: Quest) -> bool {
        if self.quests.len() >= crate::exploration::MAX_QUESTS
            && !self.quests.contains_key(&quest.quest_id)
        {
            return false;
        }
        self.quests.insert(quest.quest_id, quest);
        true
    }

    /// Close a mission. Returns `false` when the mission was never posted, or was already closed.
    pub fn close(&mut self, close: QuestClose) -> bool {
        if !self.quests.contains_key(&close.quest_id) {
            return false;
        }
        if self.closes.contains_key(&close.quest_id) {
            return false;
        }
        self.closes.insert(close.quest_id, close);
        true
    }

    /// Every mission, in identifier order.
    #[must_use]
    pub fn quests(&self) -> Vec<Quest> {
        self.quests.values().copied().collect()
    }

    /// How many missions were posted.
    #[must_use]
    pub fn count(&self) -> usize {
        self.quests.len()
    }

    /// Whether the board is full.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.quests.len() >= crate::exploration::MAX_QUESTS
    }

    /// The mission with that identifier, if it was posted.
    #[must_use]
    pub fn quest(&self, quest_id: u64) -> Option<Quest> {
        self.quests.get(&quest_id).copied()
    }

    /// How a mission ended, or `None` while it is still open.
    #[must_use]
    pub fn close_of(&self, quest_id: u64) -> Option<QuestClose> {
        self.closes.get(&quest_id).copied()
    }

    /// Whether a mission is still open.
    #[must_use]
    pub fn is_open(&self, quest_id: u64) -> bool {
        self.quests.contains_key(&quest_id) && !self.closes.contains_key(&quest_id)
    }

    /// The missions still open, in identifier order.
    #[must_use]
    pub fn open(&self) -> Vec<Quest> {
        self.quests
            .values()
            .filter(|quest| !self.closes.contains_key(&quest.quest_id))
            .copied()
            .collect()
    }

    /// The missions aimed at one being that are still open.
    #[must_use]
    pub fn aimed_at(&self, being: EntityId) -> Vec<Quest> {
        self.open()
            .into_iter()
            .filter(|quest| quest.aims_at(being))
            .collect()
    }

    /// The missions one being posted, in identifier order.
    #[must_use]
    pub fn posted_by(&self, being: EntityId) -> Vec<Quest> {
        self.quests
            .values()
            .filter(|quest| quest.poster == being)
            .copied()
            .collect()
    }

    /// The missions one being closed, in identifier order.
    #[must_use]
    pub fn closed_by(&self, being: EntityId) -> Vec<QuestClose> {
        self.closes
            .values()
            .filter(|close| close.closer == being)
            .copied()
            .collect()
    }

    /// What one being has earned from missions, in grams of grain.
    ///
    /// Only a `Completed` close pays, and it pays the posted reward — so the number is a fold over
    /// two facts rather than a counter the old engine mutated.
    #[must_use]
    pub fn earned_by(&self, being: EntityId) -> u32 {
        self.closes
            .values()
            .filter(|close| close.closer == being && close.outcome.pays())
            .filter_map(|close| self.quests.get(&close.quest_id))
            .fold(0u32, |total, quest| total.saturating_add(quest.reward))
    }

    /// How many missions of each kind were posted, as `(kind, count)` pairs in kind order.
    #[must_use]
    pub fn by_kind(&self) -> Vec<(QuestKind, usize)> {
        QuestKind::ALL
            .into_iter()
            .map(|kind| {
                (
                    kind,
                    self.quests
                        .values()
                        .filter(|quest| quest.kind == kind)
                        .count(),
                )
            })
            .collect()
    }

    /// How many missions were posted in a given local year, given a year length in days.
    #[must_use]
    pub fn posted_in_year(&self, year: u32, days_per_year: u32) -> usize {
        self.quests
            .values()
            .filter(|quest| crate::exploration::year_of_day(quest.day, days_per_year) == year)
            .count()
    }
}

/// The tick a fact was committed at, for callers that need to bucket by day.
#[must_use]
pub fn day_of(state: &WorldState, now: Tick) -> u32 {
    crate::culture::day_of(state, now)
}

fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EventActor, EventId, EventSequence, Payload, SystemId, WorldId};

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("valid kind"),
            EventActor::System(SystemId::new(33)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn quest(day: u32, poster: EntityId, target: Option<EntityId>, kind: QuestKind) -> Quest {
        Quest {
            quest_id: crate::exploration::artifact_id(kind.code(), day, poster),
            poster,
            target,
            reward: kind.reward(),
            kind,
            day,
        }
    }

    #[test]
    fn kinds_and_outcomes_round_trip_and_refuse_the_outside() {
        for kind in QuestKind::ALL {
            assert_eq!(QuestKind::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
            assert!(kind.reward() > 0);
        }
        assert_eq!(QuestKind::from_code(3), None);
        for outcome in QuestOutcome::ALL {
            assert_eq!(QuestOutcome::from_code(outcome.code()), Some(outcome));
            assert!(!outcome.as_str().is_empty());
            assert_eq!(outcome.pays(), outcome == QuestOutcome::Completed);
        }
        assert_eq!(QuestOutcome::from_code(3), None);
    }

    #[test]
    fn a_posting_round_trips_with_and_without_a_target() {
        let plain = quest(5, being(1), None, QuestKind::Generic);
        let aimed = quest(5, being(1), Some(being(2)), QuestKind::Destiny);
        assert_eq!(
            Quest::from_event(&envelope(
                EVENT_KIND_POSTED,
                1,
                plain.poster,
                plain.to_payload()
            )),
            Some(plain)
        );
        assert_eq!(
            Quest::from_event(&envelope(
                EVENT_KIND_POSTED,
                1,
                aimed.poster,
                aimed.to_payload()
            )),
            Some(aimed)
        );
        assert!(aimed.aims_at(being(2)));
        assert!(!plain.aims_at(being(2)));
    }

    #[test]
    fn a_posting_refuses_a_wrong_shape() {
        let plain = quest(5, being(1), None, QuestKind::Generic);
        assert_eq!(
            Quest::from_event(&envelope(
                EVENT_KIND_CLOSED,
                1,
                plain.poster,
                plain.to_payload()
            )),
            None
        );
        let mut short = plain.to_payload();
        short.pop();
        assert_eq!(
            Quest::from_event(&envelope(EVENT_KIND_POSTED, 1, plain.poster, short)),
            None
        );
        let mut bad_kind = plain.to_payload();
        bad_kind[44] = 9;
        assert_eq!(
            Quest::from_event(&envelope(EVENT_KIND_POSTED, 1, plain.poster, bad_kind)),
            None
        );
        let mut bad_poster = plain.to_payload();
        bad_poster[8..24].copy_from_slice(
            &EntityId::from_parts(EntityKind::Region, 1)
                .expect("valid")
                .raw()
                .to_le_bytes(),
        );
        assert_eq!(
            Quest::from_event(&envelope(EVENT_KIND_POSTED, 1, plain.poster, bad_poster)),
            None
        );
        let mut bad_target = plain.to_payload();
        bad_target[24..40].copy_from_slice(
            &EntityId::from_parts(EntityKind::Region, 2)
                .expect("valid")
                .raw()
                .to_le_bytes(),
        );
        assert_eq!(
            Quest::from_event(&envelope(EVENT_KIND_POSTED, 1, plain.poster, bad_target)),
            None
        );
    }

    #[test]
    fn a_closing_round_trips_and_refuses_a_wrong_shape() {
        let close = QuestClose {
            quest_id: 7,
            closer: being(3),
            outcome: QuestOutcome::Completed,
            day: 30,
        };
        assert_eq!(
            QuestClose::from_event(&envelope(
                EVENT_KIND_CLOSED,
                1,
                being(3),
                close.to_payload()
            )),
            Some(close)
        );
        assert_eq!(
            QuestClose::from_event(&envelope(
                EVENT_KIND_POSTED,
                1,
                being(3),
                close.to_payload()
            )),
            None
        );
        let mut bad_outcome = close.to_payload();
        bad_outcome[24] = 5;
        assert_eq!(
            QuestClose::from_event(&envelope(EVENT_KIND_CLOSED, 1, being(3), bad_outcome)),
            None
        );
        let mut bad_closer = close.to_payload();
        bad_closer[8..24].copy_from_slice(
            &EntityId::from_parts(EntityKind::Faction, 4)
                .expect("valid")
                .raw()
                .to_le_bytes(),
        );
        assert_eq!(
            QuestClose::from_event(&envelope(EVENT_KIND_CLOSED, 1, being(3), bad_closer)),
            None
        );
    }

    #[test]
    fn the_fold_tracks_open_and_closed_missions() {
        let first = quest(5, being(1), Some(being(7)), QuestKind::Alliance);
        let second = quest(9, being(2), None, QuestKind::Generic);
        let close = QuestClose {
            quest_id: first.quest_id,
            closer: being(7),
            outcome: QuestOutcome::Completed,
            day: 12,
        };
        let events = vec![
            envelope(EVENT_KIND_POSTED, 1, first.poster, first.to_payload()),
            envelope(EVENT_KIND_POSTED, 2, second.poster, second.to_payload()),
            envelope(EVENT_KIND_CLOSED, 3, being(7), close.to_payload()),
        ];
        let ledger = QuestLedger::from_events(&events);
        assert_eq!(ledger.count(), 2);
        assert!(!ledger.is_open(first.quest_id));
        assert!(ledger.is_open(second.quest_id));
        assert_eq!(ledger.close_of(first.quest_id), Some(close));
        assert_eq!(ledger.open(), vec![second]);
        assert_eq!(ledger.aimed_at(being(7)), Vec::<Quest>::new());
        assert_eq!(ledger.posted_by(being(2)), vec![second]);
        assert_eq!(ledger.closed_by(being(7)), vec![close]);
        assert_eq!(ledger.earned_by(being(7)), QuestKind::Alliance.reward());
        assert_eq!(ledger.earned_by(being(5)), 0);
        assert_eq!(
            ledger.by_kind(),
            vec![
                (QuestKind::Generic, 1),
                (QuestKind::Alliance, 1),
                (QuestKind::Destiny, 0),
            ]
        );
        assert_eq!(
            ledger.posted_in_year(0, crate::exploration::DEFAULT_DAYS_PER_YEAR),
            2
        );
    }

    #[test]
    fn a_mission_cannot_be_closed_twice_or_closed_unposted() {
        let mut ledger = QuestLedger::default();
        let quest = quest(5, being(1), None, QuestKind::Generic);
        assert!(!ledger.close(QuestClose {
            quest_id: quest.quest_id,
            closer: being(1),
            outcome: QuestOutcome::Completed,
            day: 6,
        }));
        assert!(ledger.post(quest));
        let close = QuestClose {
            quest_id: quest.quest_id,
            closer: being(1),
            outcome: QuestOutcome::Completed,
            day: 6,
        };
        assert!(ledger.close(close));
        assert!(!ledger.close(QuestClose { day: 7, ..close }));
        assert_eq!(ledger.close_of(quest.quest_id), Some(close));
    }

    #[test]
    fn an_abandoned_mission_pays_nothing_but_the_targets_death_is_mourned() {
        let quest = quest(5, being(1), Some(being(2)), QuestKind::Destiny);
        let abandoned = QuestClose {
            quest_id: quest.quest_id,
            closer: being(1),
            outcome: QuestOutcome::Abandoned,
            day: 40,
        };
        let mourned = QuestClose {
            quest_id: quest.quest_id,
            closer: being(1),
            outcome: QuestOutcome::Mourned,
            day: 40,
        };
        for close in [abandoned, mourned] {
            let ledger = QuestLedger::from_events(&[
                envelope(EVENT_KIND_POSTED, 1, quest.poster, quest.to_payload()),
                envelope(EVENT_KIND_CLOSED, 2, being(1), close.to_payload()),
            ]);
            assert_eq!(ledger.earned_by(being(1)), 0);
            assert_eq!(ledger.close_of(quest.quest_id), Some(close));
        }
    }

    #[test]
    fn the_board_ceiling_stops_new_missions() {
        let mut ledger = QuestLedger::default();
        for counter in 1..=crate::exploration::MAX_QUESTS as u128 {
            let quest = quest(counter as u32, being(counter), None, QuestKind::Generic);
            assert!(ledger.post(quest));
        }
        assert!(ledger.is_full());
        assert_eq!(ledger.count(), crate::exploration::MAX_QUESTS);
        let extra = quest(999, being(999), None, QuestKind::Generic);
        assert!(!ledger.post(extra));
        assert_eq!(ledger.count(), crate::exploration::MAX_QUESTS);
    }

    #[test]
    fn today_is_read_from_the_calendar_not_the_host() {
        let state = WorldState::default();
        assert_eq!(day_of(&state, Tick::ZERO), 0);
    }
}
