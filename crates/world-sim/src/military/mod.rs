//! The military layer: wars, battles, siege and ranks (CAP-068).
//!
//! This module is the fact layer behind two systems in [`crate::systems`]:
//!
//! * [`war`] — declarations, battles, casualties and peace
//!   ([`crate::systems::war_system`], id 31);
//! * [`rank`] — the six-rung rank ladder and equipment level
//!   ([`crate::systems::military_system`], id 32);
//! * [`siege`] — assaulting a defended place, folded from the same battle record.
//!
//! # Why facts, not fields
//!
//! [`crate::state::Society`] carries beings, intents, factions and the intent clock. A faction has
//! an identifier, a name, a founding tick and a strength derived from its member count — no
//! `power`, no `military`, no `equipmentLevel` and no war list. [`crate::state::Polity`] carries a
//! schema version and a treasury, nothing else.
//!
//! So the old engines' mutable state (`activeWars`, `beingRanks`, `factionEquipment`,
//! `siegeHistory`) becomes folds over the event log, exactly as the social, religious and political
//! layers did. No `WorldState` field is added, [`world_domain::SchemaVersion`] stays at 5, and no
//! golden file is regenerated.
//!
//! # What survives the port, and what does not
//!
//! Survives as a derivation:
//!
//! * **`faction.power`** was a number everything adjusted. Here standing is
//!   [`crate::politics::power_score`], a pure function of the membership census.
//! * **`military.totalStrength`** was a second, more detailed strength. Here
//!   [`army_strength`] is the same census multiplied by the world's equipment level.
//! * **`militaryFactionEquipment.equipmentLevel`** was written by a store. Here
//!   [`equipment_level`] is the number of technologies the world has discovered, capped, so
//!   "better armed" means "further along the technology ladder" and nothing else.
//! * **`beingRanks[beingId].warMeritCount`** had no rules behind it. Here a rank is the last
//!   [`rank::Rank`] fact for a being, and merit is the count of battles its faction won while the
//!   being was alive.
//!
//! Does not survive, and is written down rather than invented:
//!
//! * **Troop composition and counters** (`cav`/`inf`/`arch`/`mag`, `COUNTER_BONUS = 1.5`). The
//!   world carries no troop data for a being, and inventing a type per being would be a new
//!   `WorldState` field. So a battle is decided by the two derived strengths and nothing else.
//! * **`controlledByFaction` on a place.** A [`crate::state::Location`] has no owner, so
//!   `TERRITORY_CHANGE_PROB` — a 30% chance that a loser's place changes hands — has nothing to
//!   write to. [`siege`] records the assault and its outcome instead.
//! * **`loc.population`** and its -10..40% war losses. Population lives in
//!   [`crate::state::Society::beings`], so a battle kills beings rather than scaling a number.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Factions and beings are visited in
//! [`std::collections::BTreeMap`] order, every loop is capped, and every roll comes from the owning
//! system's `world_rng` stream keyed on the faction or the pair.

pub mod rank;
pub mod siege;
pub mod war;

pub use rank::{Rank, RankError, RankLedger, next_rank};
pub use siege::{Siege, SiegeLedger, SiegeOutcome};
pub use war::{
    BATTLE_LEN, BATTLE_TRIGGER_PROBABILITY_BP, Battle, FIELDED_SHARE_BP, LIMITED_WAR_THRESHOLD,
    PEACE_LEN, Peace, SIEGE_ATTACKER_RATIO_BP, TOTAL_WAR_THRESHOLD, WAR_FATIGUE_MIN_DAYS,
    WAR_FATIGUE_PEACE_PROBABILITY_BP, WAR_LEN, WAR_MIN_MEMBERS, War, WarCause, WarIntensity,
    WarLedger, WarPair, casualties_for,
};

use world_domain::{EntityId, EntityKind};

use crate::state::WorldState;

/// One full basis-point scale, for rolls and ratios.
pub const BP_SCALE: i32 = 10_000;

/// The most beings one battle may kill.
///
/// The old engine rolled a death probability per soldier NPC. Here the same probability is applied
/// to the loser's population and then capped, because a single battle taking a hundred beings out
/// of a village of forty would be a bug dressed as a rule.
pub const MAX_CASUALTIES_PER_BATTLE: usize = 8;

/// The most promotions one battle may hand out.
pub const MAX_PROMOTIONS_PER_BATTLE: usize = 2;

/// The highest rank rung.
pub const RANK_MAX: u8 = 6;

/// The rank names, lowest first — the old engine's `RANK_NAMES`.
pub const RANK_NAMES: [&str; 6] = ["伍长", "什长", "百夫长", "千夫长", "将军", "大将军"];

/// The most equipment levels the world can reach.
pub const EQUIPMENT_LEVEL_MAX: u8 = 5;

/// The strength bonus one equipment level grants, in basis points (`400` = 4%).
pub const EQUIPMENT_BONUS_PER_LEVEL_BP: i32 = 400;

/// Read one 4-byte little-endian word out of a payload.
///
/// # Panics
///
/// Panics when the payload is shorter than `offset + 4`; see [`word4`].
pub(crate) fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// Read one 2-byte little-endian half-word out of a payload.
///
/// # Panics
///
/// Panics when the payload is shorter than `offset + 2`; see [`half`].
pub(crate) fn half(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
    out
}

/// Read one 16-byte identifier block out of a payload.
///
/// # Panics
///
/// Panics when the payload is shorter than `offset + 16`; see [`block`].
pub(crate) fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

/// Decode an entity identifier from a 16-byte block, or `None` when it is not a legal id.
pub(crate) fn id_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    EntityId::from_raw(u128::from_le_bytes(block(payload, offset))).ok()
}

/// Decode a faction identifier from a 16-byte block, or `None` when it is not a faction.
pub(crate) fn faction_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    let id = id_at(payload, offset)?;
    if id.kind() != EntityKind::Faction {
        return None;
    }
    Some(id)
}

/// Decode a being identifier from a 16-byte block, or `None` when it is not a being.
pub(crate) fn being_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    let id = id_at(payload, offset)?;
    if id.kind() != EntityKind::Being {
        return None;
    }
    Some(id)
}

/// Decode two faction identifiers from adjacent 16-byte blocks, in `(lower, higher)` order.
///
/// Refuses a pair where either half is not a faction, and a pair where both halves are the same
/// faction: a war between a faction and itself is not a war, and a fold that admitted one would
/// report a battle no army fought.
pub(crate) fn pairing_at(payload: &[u8], offset: usize) -> Option<(EntityId, EntityId)> {
    let first = faction_at(payload, offset)?;
    let second = faction_at(payload, offset + 16)?;
    if first == second {
        return None;
    }
    Some(pair_key(first, second))
}

/// Whether `event` carries `kind` and exactly `len` payload bytes.
pub(crate) fn event_matches(event: &world_domain::EventEnvelope, kind: &str, len: usize) -> bool {
    event.kind().as_str() == kind && event.payload().as_bytes().len() == len
}

/// The army one faction can field, in the same hundred-point space as
/// [`crate::politics::power_score`], scaled by the world's equipment level.
///
/// The old engine read `military.totalStrength` and fell back to `power * 10`. There is no such
/// field here: the membership census *is* the army, and `army_strength` is that census multiplied
/// by [`equipment_bonus_bp`].
#[must_use]
pub fn army_strength(state: &WorldState, faction: EntityId) -> u32 {
    let members = crate::society::faction_members(state, faction);
    let base =
        u32::try_from(crate::society::strength_for_members(members).get().max(0)).unwrap_or(0);
    let scale = u32::try_from(BP_SCALE).unwrap_or(10_000);
    let bonus = u32::try_from(equipment_bonus_bp(state)).unwrap_or(0);
    base.saturating_mul(scale.saturating_add(bonus)) / scale
}

/// The world's equipment level: how many technologies have been discovered, capped.
///
/// The old engine stored `equipmentLevel` per faction in a mutable map. An equipment level with no
/// writer is a lie, so here it is a read of [`crate::state::Civilization::discovered`] — a world
/// that has discovered five technologies is a world whose armies fight 20% harder, and one that
/// has discovered none fights at its bare census strength.
#[must_use]
pub fn equipment_level(state: &WorldState) -> u8 {
    let discovered = state.civilization.discovered.len();
    u8::try_from(discovered.min(usize::from(EQUIPMENT_LEVEL_MAX))).unwrap_or(EQUIPMENT_LEVEL_MAX)
}

/// The strength bonus the world's equipment level grants, in basis points.
#[must_use]
pub fn equipment_bonus_bp(state: &WorldState) -> i32 {
    i32::from(equipment_level(state)).saturating_mul(EQUIPMENT_BONUS_PER_LEVEL_BP)
}

/// The combined hundred-point standing of two factions, for the intensity thresholds.
///
/// The old engine compared `power + power` against `140` and `80`. [`crate::politics::power_score`]
/// returns a single faction's standing in `0..=100`, so a pair's combined standing is the sum of
/// two of those. Saturating at `u16`, not clamped to `100`: a world war is allowed to be worth more
/// than one hundred points.
#[must_use]
pub fn combined_power(state: &WorldState, left: EntityId, right: EntityId) -> u16 {
    let first = u16::from(crate::politics::power_score(state, left));
    let second = u16::from(crate::politics::power_score(state, right));
    first.saturating_add(second)
}

/// Apply one `0..BP_SCALE` roll as a `0.7..=1.3` multiplier to a strength figure.
///
/// The old engine wrote `strength * (0.7 + random * 0.6)`. That is the rule, in integers: a roll of
/// zero is a bad day (70%), a roll of `BP_SCALE` is a good day (130%).
#[must_use]
pub fn with_battle_roll(strength: u32, roll: i32) -> u32 {
    let roll = roll.clamp(0, BP_SCALE);
    let factor = 7_000 + roll.saturating_mul(6_000) / BP_SCALE;
    strength.saturating_mul(u32::try_from(factor).unwrap_or(10_000)) / 10_000
}

/// The two factions of an active war, in `(lower, higher)` identifier order.
///
/// A war is symmetric; storing it by pair order is what keeps "did they fight already" a single
/// lookup instead of two.
#[must_use]
pub fn pair_key(left: EntityId, right: EntityId) -> (EntityId, EntityId) {
    if left <= right {
        (left, right)
    } else {
        (right, left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::society::TechNode;

    fn faction(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Faction, counter).expect("faction")
    }

    fn empty_world() -> WorldState {
        WorldState::default()
    }

    #[test]
    fn the_rank_ladder_names_its_six_rungs() {
        assert_eq!(RANK_NAMES.len(), usize::from(RANK_MAX));
        assert_eq!(RANK_NAMES[0], "伍长");
        assert_eq!(RANK_NAMES[5], "大将军");
    }

    #[test]
    fn equipment_is_a_read_of_discovered_technology() {
        let mut state = empty_world();
        assert_eq!(equipment_level(&state), 0);
        assert_eq!(equipment_bonus_bp(&state), 0);
        // The level is capped even when the ladder is longer than the cap.
        state
            .civilization
            .discovered
            .extend(TechNode::ALL.iter().copied());
        assert_eq!(equipment_level(&state), EQUIPMENT_LEVEL_MAX);
        assert_eq!(equipment_bonus_bp(&state), 2_000);
    }

    #[test]
    fn an_unknown_faction_fields_no_army() {
        let state = empty_world();
        assert_eq!(army_strength(&state, faction(1)), 0);
    }

    #[test]
    fn a_battle_roll_spans_seventy_to_one_hundred_and_thirty_percent() {
        assert_eq!(with_battle_roll(1_000, 0), 700);
        assert_eq!(with_battle_roll(1_000, BP_SCALE), 1_300);
        assert_eq!(with_battle_roll(1_000, BP_SCALE / 2), 1_000);
        // A roll outside the range is clamped, not extrapolated.
        assert_eq!(with_battle_roll(1_000, -5_000), 700);
        assert_eq!(with_battle_roll(1_000, 50_000), 1_300);
    }

    #[test]
    fn the_pair_key_orders_both_factions_the_same_way() {
        let low = faction(1);
        let high = faction(2);
        assert_eq!(pair_key(low, high), pair_key(high, low));
        assert_eq!(pair_key(low, high), (low, high));
    }

    #[test]
    fn the_combined_power_is_the_sum_of_two_standings() {
        let state = empty_world();
        let left = faction(1);
        let right = faction(2);
        assert_eq!(combined_power(&state, left, right), 0);
    }
}
