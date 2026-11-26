//! Dungeons in the wild: the discovery, the rating and the delve (CAP-069).
//!
//! The old `AdventureExplorationEngine` kept a `dungeons: DungeonRecord[]` with a generated string
//! id, a free-form `difficulty`, an `explored` flag and an optional explorer. Here a dungeon is
//! two facts — it was found, and somebody went into it — and every question about it is a fold.
//!
//! The practical consequence: **a dungeon is not an entity.** Nothing can walk into it, because
//! `WorldState::has_entity` knows nothing about it. What a delve records is that a being went
//! somewhere dangerous and came back (or did not); the effects of that are the delving being's
//! energy and, at the worst rating, their life.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Identifiers are [`crate::exploration::artifact_id`] outputs,
//! so two replays of one world reach the same dungeon, and records are capped by
//! [`MAX_DUNGEONS`].

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, KindId, Tick};

use crate::state::WorldState;

/// Fact kind: a dungeon was discovered in a region.
pub const EVENT_KIND_DISCOVERED: &str = "exploration.dungeon_discovered";
/// Fact kind: a dungeon was delved.
pub const EVENT_KIND_DELVED: &str = "exploration.dungeon_delved";

/// Payload length of a discovery: id(8) + region(16) + tier(1) + day(4).
pub const DUNGEON_LEN: usize = 8 + 16 + 1 + 4;
/// Payload length of a delve: id(8) + delver(16) + outcome(1) + day(4).
pub const DELVE_LEN: usize = 8 + 16 + 1 + 4;

/// Alias kept for symmetry with the other fact modules.
pub const MAX_DISCOVERY_PAYLOAD_LEN: usize = DUNGEON_LEN;
/// Alias kept for symmetry with the other fact modules.
pub const MAX_DELVE_PAYLOAD_LEN: usize = DELVE_LEN;

/// The fact kind of a discovery.
///
/// # Errors
///
/// Returns a [`world_domain::DomainError`] when the kind string is not a valid
/// [`world_domain::KindId`].
pub fn discovered_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_DISCOVERED)
}

/// The fact kind of a delve.
///
/// # Errors
///
/// See [`discovered_kind`].
pub fn delved_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_DELVED)
}

/// How dangerous the old engine's free-form `difficulty` is allowed to read here.
///
/// The tier is a closed set so that a fold can validate a replay: a record outside it is refused
/// by the decoder rather than clamped, because a decoder that clamps hides a corrupt log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DungeonTier {
    /// Tier 1 — a shallow hollow.
    Shallow = 1,
    /// Tier 2 — a modest cave system.
    Modest = 2,
    /// Tier 3 — a deep ruin.
    Deep = 3,
    /// Tier 4 — a vast complex.
    Vast = 4,
    /// Tier 5 — an abyssal place.
    Abyssal = 5,
}

impl DungeonTier {
    /// Every tier, shallowest first.
    pub const ALL: [Self; 5] = [
        Self::Shallow,
        Self::Modest,
        Self::Deep,
        Self::Vast,
        Self::Abyssal,
    ];

    /// The wire code, `1..=5`.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code, or `None` outside `1..=5`.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Shallow),
            2 => Some(Self::Modest),
            3 => Some(Self::Deep),
            4 => Some(Self::Vast),
            5 => Some(Self::Abyssal),
            _ => None,
        }
    }

    /// The stable English name used in projections and tests.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Shallow => "shallow",
            Self::Modest => "modest",
            Self::Deep => "deep",
            Self::Vast => "vast",
            Self::Abyssal => "abyssal",
        }
    }

    /// The energy a delver spends getting in, in basis points of the whole pool.
    #[must_use]
    pub const fn cost_bp(self) -> i32 {
        match self {
            Self::Shallow => 500,
            Self::Modest => 1_500,
            Self::Deep => 2_500,
            Self::Vast => 3_500,
            Self::Abyssal => 5_000,
        }
    }

    /// The chance (basis points) that the delve kills the delver.
    #[must_use]
    pub const fn lethal_bp(self) -> i32 {
        match self {
            Self::Shallow => 0,
            Self::Modest => 200,
            Self::Deep => 800,
            Self::Vast => 1_800,
            Self::Abyssal => 3_500,
        }
    }
}

/// How a delve ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DelveOutcome {
    /// The delver reached the bottom and came back.
    Claimed = 0,
    /// The delver turned back, alive.
    Repelled = 1,
    /// The delver did not come back.
    Perished = 2,
}

impl DelveOutcome {
    /// Every outcome.
    pub const ALL: [Self; 3] = [Self::Claimed, Self::Repelled, Self::Perished];

    /// The wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code, or `None` outside `0..=2`.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Claimed),
            1 => Some(Self::Repelled),
            2 => Some(Self::Perished),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claimed => "claimed",
            Self::Repelled => "repelled",
            Self::Perished => "perished",
        }
    }

    /// Whether the delver is still alive afterwards.
    #[must_use]
    pub const fn survives(self) -> bool {
        !matches!(self, Self::Perished)
    }
}

/// A dungeon that was found in `region` on `day`, rated `tier` and identified by `dungeon_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dungeon {
    /// The stable identifier ([`crate::exploration::artifact_id`] of the day and the region).
    pub dungeon_id: u64,
    /// The region it was found in.
    pub region: EntityId,
    /// How dangerous it is rated.
    pub tier: DungeonTier,
    /// The local day it was found.
    pub day: u32,
}

impl Dungeon {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DUNGEON_LEN);
        payload.extend_from_slice(&self.dungeon_id.to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.tier.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a discovery fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DISCOVERED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DUNGEON_LEN {
            return None;
        }
        let region = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if region.kind() != EntityKind::Region {
            return None;
        }
        Some(Self {
            dungeon_id: u64::from_le_bytes(word(payload, 0)),
            region,
            tier: DungeonTier::from_code(payload[24])?,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// A delve into `dungeon_id` by `delver` on `day`, with `outcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Delve {
    /// The dungeon that was entered.
    pub dungeon_id: u64,
    /// The being that went in.
    pub delver: EntityId,
    /// How it ended.
    pub outcome: DelveOutcome,
    /// The local day it happened.
    pub day: u32,
}

impl Delve {
    /// Encode this fact as payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DELVE_LEN);
        payload.extend_from_slice(&self.dungeon_id.to_le_bytes());
        payload.extend_from_slice(&self.delver.raw().to_le_bytes());
        payload.push(self.outcome.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// Decode a delve fact, or `None` when the kind, length or a value is wrong.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DELVED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DELVE_LEN {
            return None;
        }
        let delver = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if delver.kind() != EntityKind::Being {
            return None;
        }
        Some(Self {
            dungeon_id: u64::from_le_bytes(word(payload, 0)),
            delver,
            outcome: DelveOutcome::from_code(payload[24])?,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// Every dungeon a world has found, and every delve into them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DungeonLedger {
    dungeons: BTreeMap<u64, Dungeon>,
    delves: Vec<Delve>,
}

impl DungeonLedger {
    /// Fold the ledger from a committed log.
    ///
    /// Both fact kinds are permanent: a dungeon does not stop having been found, so the fold reads
    /// the whole log. Records beyond [`MAX_DUNGEONS`] are not re-folded — the system refuses to
    /// write them, so a log that holds more came from outside this crate and is reported as full
    /// rather than silently merged.
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        let mut ledger = Self::default();
        for event in &state.narrative.events {
            if let Some(dungeon) = Dungeon::from_event(event) {
                ledger.discover(dungeon);
            } else if let Some(delve) = Delve::from_event(event) {
                ledger.delves.push(delve);
            }
        }
        ledger
    }

    /// Fold the ledger from an explicit event slice.
    #[must_use]
    pub fn from_events(events: &[EventEnvelope]) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(dungeon) = Dungeon::from_event(event) {
                ledger.discover(dungeon);
            } else if let Some(delve) = Delve::from_event(event) {
                ledger.delves.push(delve);
            }
        }
        ledger
    }

    fn discover(&mut self, dungeon: Dungeon) {
        if self.dungeons.len() < crate::exploration::MAX_DUNGEONS
            || self.dungeons.contains_key(&dungeon.dungeon_id)
        {
            self.dungeons.insert(dungeon.dungeon_id, dungeon);
        }
    }

    /// Record a delve. Returns `false` when the dungeon was never discovered here.
    pub fn delve(&mut self, delve: Delve) -> bool {
        if !self.dungeons.contains_key(&delve.dungeon_id) {
            return false;
        }
        self.delves.push(delve);
        true
    }

    /// The dungeons, in identifier order.
    #[must_use]
    pub fn dungeons(&self) -> Vec<Dungeon> {
        self.dungeons.values().copied().collect()
    }

    /// How many dungeons were found.
    #[must_use]
    pub fn count(&self) -> usize {
        self.dungeons.len()
    }

    /// Whether the world is at its dungeon ceiling.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.dungeons.len() >= crate::exploration::MAX_DUNGEONS
    }

    /// The dungeon with that identifier, if it was found.
    #[must_use]
    pub fn dungeon(&self, dungeon_id: u64) -> Option<Dungeon> {
        self.dungeons.get(&dungeon_id).copied()
    }

    /// The dungeons of one tier, in identifier order.
    #[must_use]
    pub fn by_tier(&self, tier: DungeonTier) -> Vec<Dungeon> {
        self.dungeons
            .values()
            .filter(|dungeon| dungeon.tier == tier)
            .copied()
            .collect()
    }

    /// The delver that first entered a dungeon, if anybody did.
    #[must_use]
    pub fn first_delver(&self, dungeon_id: u64) -> Option<EntityId> {
        self.delves
            .iter()
            .find(|delve| delve.dungeon_id == dungeon_id)
            .map(|delve| delve.delver)
    }

    /// The dungeon that ended a being's life, if one did.
    #[must_use]
    pub fn death(&self, being: EntityId) -> Option<Delve> {
        self.delves
            .iter()
            .find(|delve| delve.delver == being && !delve.outcome.survives())
            .copied()
    }

    /// The identifiers a being has delved, in log order.
    #[must_use]
    pub fn delved_by(&self, being: EntityId) -> Vec<u64> {
        self.delves
            .iter()
            .filter(|delve| delve.delver == being)
            .map(|delve| delve.dungeon_id)
            .collect()
    }

    /// The dungeons still untouched.
    #[must_use]
    pub fn untried(&self) -> Vec<Dungeon> {
        self.dungeons
            .values()
            .filter(|dungeon| {
                !self
                    .delves
                    .iter()
                    .any(|delve| delve.dungeon_id == dungeon.dungeon_id)
            })
            .copied()
            .collect()
    }

    /// The dungeons somebody reached the bottom of.
    #[must_use]
    pub fn claimed(&self) -> Vec<Dungeon> {
        self.dungeons
            .values()
            .filter(|dungeon| {
                self.delves.iter().any(|delve| {
                    delve.dungeon_id == dungeon.dungeon_id && delve.outcome == DelveOutcome::Claimed
                })
            })
            .copied()
            .collect()
    }

    /// How many delves have been recorded.
    #[must_use]
    pub fn delve_count(&self) -> usize {
        self.delves.len()
    }

    /// The most dangerous tier still untouched, if any.
    #[must_use]
    pub fn hardest_untried(&self) -> Option<Dungeon> {
        self.untried()
            .into_iter()
            .max_by_key(|dungeon| (dungeon.tier, std::cmp::Reverse(dungeon.dungeon_id)))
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
    use world_domain::{EventActor, EventId, EventSequence, Payload, WorldId};

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("valid identifier")
    }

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
            EventActor::System(world_domain::SystemId::new(33)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn discovery(day: u32, region: EntityId, tier: DungeonTier) -> Dungeon {
        Dungeon {
            dungeon_id: crate::exploration::artifact_id(1, day, region),
            region,
            tier,
            day,
        }
    }

    #[test]
    fn tiers_and_outcomes_round_trip_and_refuse_the_outside() {
        for tier in DungeonTier::ALL {
            assert_eq!(DungeonTier::from_code(tier.code()), Some(tier));
            assert!(!tier.as_str().is_empty());
            assert!(tier.cost_bp() > 0);
        }
        assert_eq!(DungeonTier::from_code(0), None);
        assert_eq!(DungeonTier::from_code(6), None);
        for outcome in DelveOutcome::ALL {
            assert_eq!(DelveOutcome::from_code(outcome.code()), Some(outcome));
            assert!(!outcome.as_str().is_empty());
        }
        assert_eq!(DelveOutcome::from_code(3), None);
        assert!(DelveOutcome::Claimed.survives());
        assert!(DelveOutcome::Repelled.survives());
        assert!(!DelveOutcome::Perished.survives());
    }

    #[test]
    fn deeper_places_cost_more_and_kill_more_often() {
        let mut previous_cost = 0;
        let mut previous_risk = 0;
        for tier in DungeonTier::ALL {
            assert!(tier.cost_bp() > previous_cost);
            assert!(tier.lethal_bp() >= previous_risk);
            previous_cost = tier.cost_bp();
            previous_risk = tier.lethal_bp();
        }
        assert_eq!(DungeonTier::Shallow.lethal_bp(), 0);
    }

    #[test]
    fn a_discovery_round_trips_and_refuses_a_wrong_shape() {
        let dungeon = discovery(40, region(3), DungeonTier::Deep);
        let decoded = Dungeon::from_event(&envelope(
            EVENT_KIND_DISCOVERED,
            1,
            dungeon.region,
            dungeon.to_payload(),
        ));
        assert_eq!(decoded, Some(dungeon));

        assert_eq!(
            Dungeon::from_event(&envelope(
                EVENT_KIND_DELVED,
                1,
                dungeon.region,
                dungeon.to_payload()
            )),
            None
        );
        let mut short = dungeon.to_payload();
        short.pop();
        assert_eq!(
            Dungeon::from_event(&envelope(EVENT_KIND_DISCOVERED, 1, dungeon.region, short)),
            None
        );
        let mut bad_tier = dungeon.to_payload();
        bad_tier[24] = 9;
        assert_eq!(
            Dungeon::from_event(&envelope(
                EVENT_KIND_DISCOVERED,
                1,
                dungeon.region,
                bad_tier
            )),
            None
        );
        let mut bad_subject = dungeon.to_payload();
        bad_subject[8..24].copy_from_slice(&being(3).raw().to_le_bytes());
        assert_eq!(
            Dungeon::from_event(&envelope(
                EVENT_KIND_DISCOVERED,
                1,
                dungeon.region,
                bad_subject
            )),
            None
        );
    }

    #[test]
    fn a_delve_round_trips_and_refuses_a_wrong_shape() {
        let delve = Delve {
            dungeon_id: 7,
            delver: being(2),
            outcome: DelveOutcome::Claimed,
            day: 41,
        };
        let decoded = Delve::from_event(&envelope(
            EVENT_KIND_DELVED,
            1,
            being(2),
            delve.to_payload(),
        ));
        assert_eq!(decoded, Some(delve));

        let mut bad_kind = delve.to_payload();
        bad_kind[0] = 0;
        let mut bad_subject = delve.to_payload();
        bad_subject[8..24].copy_from_slice(&region(2).raw().to_le_bytes());
        assert_eq!(
            Delve::from_event(&envelope(EVENT_KIND_DELVED, 1, being(2), bad_subject)),
            None
        );
        assert_eq!(
            Delve::from_event(&envelope(
                EVENT_KIND_DISCOVERED,
                1,
                being(2),
                delve.to_payload()
            )),
            None
        );
        let mut bad_outcome = delve.to_payload();
        bad_outcome[24] = 7;
        assert_eq!(
            Delve::from_event(&envelope(EVENT_KIND_DELVED, 1, being(2), bad_outcome)),
            None
        );
    }

    #[test]
    fn the_fold_orders_records_and_tracks_delves() {
        let first = discovery(10, region(1), DungeonTier::Shallow);
        let second = discovery(12, region(2), DungeonTier::Abyssal);
        let delve = Delve {
            dungeon_id: second.dungeon_id,
            delver: being(5),
            outcome: DelveOutcome::Claimed,
            day: 13,
        };
        let events = vec![
            envelope(EVENT_KIND_DISCOVERED, 1, first.region, first.to_payload()),
            envelope(EVENT_KIND_DISCOVERED, 2, second.region, second.to_payload()),
            envelope(EVENT_KIND_DELVED, 3, being(5), delve.to_payload()),
        ];
        let ledger = DungeonLedger::from_events(&events);
        assert_eq!(ledger.count(), 2);
        assert_eq!(ledger.delve_count(), 1);
        assert_eq!(ledger.dungeon(second.dungeon_id), Some(second));
        assert_eq!(ledger.first_delver(second.dungeon_id), Some(being(5)));
        assert_eq!(ledger.first_delver(first.dungeon_id), None);
        assert_eq!(ledger.claimed(), vec![second]);
        assert_eq!(ledger.untried(), vec![first]);
        assert_eq!(ledger.delved_by(being(5)), vec![second.dungeon_id]);
        assert_eq!(ledger.death(being(5)), None);
        assert_eq!(ledger.by_tier(DungeonTier::Shallow), vec![first]);
        assert_eq!(ledger.hardest_untried(), Some(first));
    }

    #[test]
    fn a_delve_into_an_unfound_place_is_not_recorded() {
        let mut ledger = DungeonLedger::default();
        assert!(!ledger.delve(Delve {
            dungeon_id: 11,
            delver: being(1),
            outcome: DelveOutcome::Repelled,
            day: 1,
        }));
        assert_eq!(ledger.delve_count(), 0);
        let dungeon = discovery(1, region(1), DungeonTier::Modest);
        ledger.discover(dungeon);
        assert!(ledger.delve(Delve {
            dungeon_id: dungeon.dungeon_id,
            delver: being(1),
            outcome: DelveOutcome::Repelled,
            day: 2,
        }));
        assert_eq!(ledger.delve_count(), 1);
        assert_eq!(ledger.death(being(1)), None);
    }

    #[test]
    fn a_perished_delver_is_a_death() {
        let dungeon = discovery(1, region(1), DungeonTier::Abyssal);
        let delve = Delve {
            dungeon_id: dungeon.dungeon_id,
            delver: being(9),
            outcome: DelveOutcome::Perished,
            day: 3,
        };
        let ledger = DungeonLedger::from_events(&[
            envelope(
                EVENT_KIND_DISCOVERED,
                1,
                dungeon.region,
                dungeon.to_payload(),
            ),
            envelope(EVENT_KIND_DELVED, 2, being(9), delve.to_payload()),
        ]);
        assert_eq!(ledger.death(being(9)), Some(delve));
    }

    #[test]
    fn the_ceiling_stops_new_discoveries_but_keeps_known_ones() {
        let mut ledger = DungeonLedger::default();
        for counter in 1..=crate::exploration::MAX_DUNGEONS as u128 {
            ledger.discover(discovery(
                counter as u32,
                region(counter),
                DungeonTier::Shallow,
            ));
        }
        assert!(ledger.is_full());
        assert_eq!(ledger.count(), crate::exploration::MAX_DUNGEONS);
        // Re-folding a record that is already known is idempotent even at the ceiling.
        let known = discovery(1, region(1), DungeonTier::Shallow);
        ledger.discover(known);
        assert_eq!(ledger.count(), crate::exploration::MAX_DUNGEONS);
        // A new one is refused.
        ledger.discover(discovery(999, region(999), DungeonTier::Shallow));
        assert_eq!(ledger.count(), crate::exploration::MAX_DUNGEONS);
    }

    #[test]
    fn today_is_read_from_the_calendar_not_the_host() {
        let mut state = WorldState::default();
        assert_eq!(day_of(&state, Tick::ZERO), 0);
        state.meta.clock.day_length_ticks = 4;
        assert_eq!(day_of(&state, Tick::new(4)), 1);
    }
}
