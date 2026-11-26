//! Wars, battles, casualties and peace: the fact layer behind [`crate::systems::war_system`]
//! (CAP-068).
//!
//! # The old engine, ported
//!
//! `military/WarEngine.ts` kept an `activeWars` array, rolled a battle per war per game day
//! (`BATTLE_TRIGGER_PROB = 0.3`), graded the war by the sum of both powers
//! (`>= 140` total, `>= 80` limited, else a border clash), rolled two strengths at
//! `0.7..=1.3`, moved `power` by `+2..5` / `-5..15`, killed 10–20% of both sides' soldier NPCs,
//! gave the loser's places a 30% chance to change hands, sent long wars toward a negotiated peace
//! (`WAR_FATIGUE_MIN_DAYS = 30`, `WAR_FATIGUE_PEACE_PROB = 0.08`), and wrote every step through
//! `recordNarrative`.
//!
//! # What this port keeps, and what it had to drop
//!
//! Kept: the per-day trigger, the three intensity grades, the rolled strengths, the casualty
//! probability, the war-fatigue peace, and the two records (a war and a battle) with fixed-width
//! payloads.
//!
//! Dropped, with the reason stated rather than invented:
//!
//! * **`power` as a field.** There is no `faction.power`. Standing is
//!   [`crate::politics::power_score`], so a war's intensity is the sum of two derived standings
//!   ([`crate::military::combined_power`]) and a battle's strengths are
//!   [`crate::military::army_strength`]. Nothing adjusts `power` after a battle — that would need a
//!   field.
//! * **`controlledByFaction`.** [`crate::state::Location`] has no owner, so `TERRITORY_CHANGE_PROB`
//!   has nowhere to write. A siege is recorded as a battle at a place with `siege: true` and its
//!   outcome, which is what a reader can act on.
//! * **`loc.population` war losses.** Population is [`crate::state::Society::beings`], so a battle
//!   kills named beings (the lowest identifiers of the loser's faction, up to
//!   [`crate::military::MAX_CASUALTIES_PER_BATTLE`]) instead of scaling a number. The dead are killed
//!   with [`crate::change::Mutation::SetBeingAlive`] and get their own `being.died` fact, so the
//!   death count in the tick digest still agrees with the alive count.
//! * **`military.totalStrength`.** [`crate::military::army_strength`] is the census multiplied by
//!   the world's equipment level.
//!
//! # Two invariants the fold carries
//!
//! * **A war's pair is ordered.** [`crate::military::pair_key`] puts the lower identifier first, so
//!   "is there a war between these two" is one lookup and a declaration cannot be made twice under
//!   two spellings.
//! * **A battle needs a war.** [`WarLedger::is_at_war`] gates every battle write, so a battle fact
//!   without a live war cannot be folded into history — [`Battle::from_event`] cannot prove it,
//!   but the system cannot produce it.
//!
//! # Determinism
//!
//! No clock, no float, no [`std::collections::HashMap`]. Pairs are visited in `(low, high)` order,
//! every loop is capped, and every roll comes from the owning system's stream keyed on the pair's
//! lower identifier.

use std::collections::BTreeMap;

use world_domain::{EntityId, EventEnvelope};

use crate::military::{half, pairing_at, word4};
use crate::state::WorldState;

/// Fact kind: two factions are at war.
pub const EVENT_KIND_WAR: &str = "military.war";
/// Fact kind: a battle was fought.
pub const EVENT_KIND_BATTLE: &str = "military.battle";
/// Fact kind: a war ended.
pub const EVENT_KIND_PEACE: &str = "military.peace";

/// `military.war` payload: `pair.low(16) pair.high(16) day(4) cause(1) = 37`.
pub const WAR_LEN: usize = 16 + 16 + 4 + 1;

/// `military.battle` payload:
/// `pair.low(16) pair.high(16) day(4) intensity(1) winner(1) siege(1) attacker(4) defender(4) casualties(1) = 48`.
pub const BATTLE_LEN: usize = 16 + 16 + 4 + 1 + 1 + 1 + 4 + 4 + 1;

/// `military.peace` payload: `pair.low(16) pair.high(16) day(4) days(2) = 38`.
pub const PEACE_LEN: usize = 16 + 16 + 4 + 2;

/// The chance one active war fights a battle on a game day, in basis points (`3_000` = 30%).
pub const BATTLE_TRIGGER_PROBABILITY_BP: i32 = 3_000;

/// The combined standing at or above which a war is total (`140` in the old engine).
pub const TOTAL_WAR_THRESHOLD: u16 = 140;

/// The combined standing at or above which a war is limited (`80` in the old engine).
pub const LIMITED_WAR_THRESHOLD: u16 = 80;

/// A war older than this many local days may end in a negotiated peace.
pub const WAR_FATIGUE_MIN_DAYS: u32 = 30;

/// The daily chance a fatigued war ends in peace, in basis points (`800` = 8%).
pub const WAR_FATIGUE_PEACE_PROBABILITY_BP: i32 = 800;

/// The soldier death probability band, in basis points (`1_000..=2_000` = 10–20%).
pub const SOLDIER_DEATH_PROBABILITY_MIN_BP: i32 = 1_000;

/// The top of the soldier death probability band.
pub const SOLDIER_DEATH_PROBABILITY_MAX_BP: i32 = 2_000;

/// The attacker-to-defender strength ratio a siege requires (`1.5` in the old engine).
pub const SIEGE_ATTACKER_RATIO_BP: i32 = 15_000;

/// The fact kind of a war declaration.
///
/// # Errors
///
/// See [`EVENT_KIND_WAR`].
pub fn war_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_WAR)
}

/// The fact kind of a battle.
///
/// # Errors
///
/// See [`EVENT_KIND_BATTLE`].
pub fn battle_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_BATTLE)
}

/// The fact kind of a peace.
///
/// # Errors
///
/// See [`EVENT_KIND_PEACE`].
pub fn peace_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_PEACE)
}

/// The share of a faction that actually fields, in basis points: a tenth.
///
/// The old engine kept `soldier` NPCs apart from the population and killed 10–20% of the
/// *soldiers*. This world has no soldiers, so the same intent is expressed as a share of the
/// faction's members: a tenth fights, and a fraction of that tenth dies. Without this share a
/// battle between two hundred-member factions would kill near a hundred beings, which is not what
/// "10–20% of the soldier NPCs" ever meant.
pub const FIELDED_SHARE_BP: i32 = 1_000;

/// The fewest living members a faction needs to keep fighting.
///
/// A house with one member left cannot field an army, so a war it is in ends in a peace. This is
/// the port's only war ending that does not need a `power` field: the census is the army, and a
/// census of one is not an army.
pub const WAR_MIN_MEMBERS: u32 = 2;

/// How many beings one battle kills, from the loser's census, its intensity and a rolled share.
///
/// Three factors, exactly like the old engine: the fielded tenth
/// ([`FIELDED_SHARE_BP`]), the intensity multiplier ([`WarIntensity::casualty_scale_bp`]), and the
/// rolled 10–20% death rate. A battle that rounds to nothing still kills one being — a battle with
/// no casualty is not a battle, it is a parade — and no battle kills more than
/// [`crate::military::MAX_CASUALTIES_PER_BATTLE`], which is what keeps one afternoon from emptying a
/// world.
#[must_use]
pub fn casualties_for(members: u32, scale_bp: i32, share_bp: i32) -> u8 {
    if members == 0 {
        return 0;
    }
    let fielded =
        u64::from(members).saturating_mul(u64::try_from(FIELDED_SHARE_BP).unwrap_or(1_000));
    let scale = u64::try_from(scale_bp.max(0)).unwrap_or(0);
    let share = u64::try_from(share_bp.max(0)).unwrap_or(0);
    let raw = fielded.saturating_mul(scale).saturating_mul(share) / 1_000_000_000_000u64;
    let killed = raw
        .max(1)
        .min(crate::military::MAX_CASUALTIES_PER_BATTLE as u64);
    u8::try_from(killed).unwrap_or(1)
}

/// Why a war started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WarCause {
    /// Neither side had a reason beyond proximity — the old engine's default.
    #[default]
    Border = 0,
    /// One side's standing had grown past the other's patience.
    Ambition = 1,
    /// The two sides were already hostile on the relation curve.
    Grievance = 2,
    /// A dynasty that fell left a successor with a war to finish.
    Succession = 3,
}

impl WarCause {
    /// Every cause, in code order.
    pub const ALL: [Self; 4] = [
        Self::Border,
        Self::Ambition,
        Self::Grievance,
        Self::Succession,
    ];

    /// The stable numeric code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The cause for a code, or `None` when the code is not one of the four.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Border),
            1 => Some(Self::Ambition),
            2 => Some(Self::Grievance),
            3 => Some(Self::Succession),
            _ => None,
        }
    }

    /// The stable text name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Border => "border",
            Self::Ambition => "ambition",
            Self::Grievance => "grievance",
            Self::Succession => "succession",
        }
    }
}

/// How hard a war is fought: the old engine's three grades by combined power.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WarIntensity {
    /// Under eighty combined points: a clash at the border.
    #[default]
    Border = 0,
    /// Eighty or more: a regional war.
    Limited = 1,
    /// A hundred and forty or more: everything both sides have.
    Total = 2,
}

impl WarIntensity {
    /// Every intensity, in code order.
    pub const ALL: [Self; 3] = [Self::Border, Self::Limited, Self::Total];

    /// The stable numeric code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The intensity for a code, or `None` when the code is not one of the three.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Border),
            1 => Some(Self::Limited),
            2 => Some(Self::Total),
            _ => None,
        }
    }

    /// The stable text name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Border => "border",
            Self::Limited => "limited",
            Self::Total => "total",
        }
    }

    /// The grade of a combined standing: the old `classifyWarIntensity` rule, unchanged.
    #[must_use]
    pub const fn of(combined: u16) -> Self {
        if combined >= TOTAL_WAR_THRESHOLD {
            Self::Total
        } else if combined >= LIMITED_WAR_THRESHOLD {
            Self::Limited
        } else {
            Self::Border
        }
    }

    /// The casualty multiplier as a fraction of `BP_SCALE`: 0.6 / 1.0 / 1.5, in integers.
    #[must_use]
    pub const fn casualty_scale_bp(self) -> i32 {
        match self {
            Self::Border => 6_000,
            Self::Limited => 10_000,
            Self::Total => 15_000,
        }
    }
}

/// The two factions of a war, in `(lower, higher)` identifier order.
pub type WarPair = (EntityId, EntityId);

/// The declaration of a war that has not ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct War {
    /// The pair, in identifier order.
    pub pair: WarPair,
    /// The local day the war started.
    pub day: u32,
    /// Why it started.
    pub cause: WarCause,
}

impl War {
    /// Encode the declaration as its fixed-width payload.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(WAR_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.cause.code());
        payload
    }

    /// Decode a declaration from a committed fact, or `None` when it is not one.
    ///
    /// Refuses a self-pair, a non-faction identifier, an unknown cause and a payload of the wrong
    /// length: a war between a faction and itself is not a war, and a fact that cannot be folded
    /// must not enter the fold.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !crate::military::event_matches(event, EVENT_KIND_WAR, WAR_LEN) {
            return None;
        }
        let pair = pairing_at(event.payload().as_bytes(), 0)?;
        let day = u32::from_le_bytes(word4(event.payload().as_bytes(), 32));
        let cause = WarCause::from_code(event.payload().as_bytes()[36])?;
        Some(Self { pair, day, cause })
    }

    /// Whether the war involves `faction`.
    #[must_use]
    pub fn involves(&self, faction: EntityId) -> bool {
        self.pair.0 == faction || self.pair.1 == faction
    }
}

/// One battle fought between two factions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battle {
    /// The pair, in identifier order.
    pub pair: WarPair,
    /// The local day the battle was fought.
    pub day: u32,
    /// How hard it was fought.
    pub intensity: WarIntensity,
    /// Whether the lower-identifier faction won.
    pub low_won: bool,
    /// Whether the fight was an assault on a defended place.
    pub siege: bool,
    /// The attacker's rolled strength.
    pub attacker: u32,
    /// The defender's rolled strength.
    pub defender: u32,
    /// How many beings the battle killed.
    pub casualties: u8,
}

impl Battle {
    /// Encode the battle as its fixed-width payload.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(BATTLE_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.intensity.code());
        payload.push(u8::from(self.low_won));
        payload.push(u8::from(self.siege));
        payload.extend_from_slice(&self.attacker.to_le_bytes());
        payload.extend_from_slice(&self.defender.to_le_bytes());
        payload.push(self.casualties);
        payload
    }

    /// Decode a battle from a committed fact, or `None` when it is not one.
    ///
    /// Refuses a self-pair, an unknown intensity, a flag that is neither `0` nor `1`, a casualty
    /// count outside `0..=255` — which the byte cannot express — and a payload of the wrong length.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !crate::military::event_matches(event, EVENT_KIND_BATTLE, BATTLE_LEN) {
            return None;
        }
        let bytes = event.payload().as_bytes();
        let pair = pairing_at(bytes, 0)?;
        let day = u32::from_le_bytes(word4(bytes, 32));
        let intensity = WarIntensity::from_code(bytes[36])?;
        let low_won = flag(bytes[37])?;
        let siege = flag(bytes[38])?;
        let attacker = u32::from_le_bytes(word4(bytes, 39));
        let defender = u32::from_le_bytes(word4(bytes, 43));
        let casualties = bytes[47];
        Some(Self {
            pair,
            day,
            intensity,
            low_won,
            siege,
            attacker,
            defender,
            casualties,
        })
    }

    /// The faction that won.
    #[must_use]
    pub fn winner(&self) -> EntityId {
        if self.low_won {
            self.pair.0
        } else {
            self.pair.1
        }
    }

    /// The faction that lost.
    #[must_use]
    pub fn loser(&self) -> EntityId {
        if self.low_won {
            self.pair.1
        } else {
            self.pair.0
        }
    }

    /// Whether the defeat was overwhelming: the loser fielded less than half the winner.
    ///
    /// This is the old engine's `isCataclysmic`, restated because the original compared the loser's
    /// *remaining* strength against its losses and so could never cross a half. There are no soldier
    /// counts here, so the ratio is taken between the two rolled strengths: a battle where the loser
    /// brought less than half of what the winner brought is a rout, and one where both sides were
    /// evenly matched is not, whatever the final casualty count.
    #[must_use]
    pub fn is_cataclysmic(&self) -> bool {
        let (winner, loser) = if self.low_won {
            (self.attacker, self.defender)
        } else {
            (self.defender, self.attacker)
        };
        if loser == 0 {
            return false;
        }
        u64::from(loser).saturating_mul(2) < u64::from(winner)
    }
}

/// The end of a war.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peace {
    /// The pair, in identifier order.
    pub pair: WarPair,
    /// The local day the war ended.
    pub day: u32,
    /// How many local days the war lasted.
    pub days: u16,
}

impl Peace {
    /// Encode the end of a war as its fixed-width payload.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(PEACE_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.extend_from_slice(&self.days.to_le_bytes());
        payload
    }

    /// Decode the end of a war from a committed fact, or `None` when it is not one.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !crate::military::event_matches(event, EVENT_KIND_PEACE, PEACE_LEN) {
            return None;
        }
        let bytes = event.payload().as_bytes();
        let pair = pairing_at(bytes, 0)?;
        let day = u32::from_le_bytes(word4(bytes, 32));
        let days = u16::from_le_bytes(half(bytes, 36));
        Some(Self { pair, day, days })
    }
}

/// Decode a `0`/`1` byte as a flag, refusing anything else.
fn flag(byte: u8) -> Option<bool> {
    match byte {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// How many live-war facts a ledger keeps. Wars that ended keep their history for this long.
pub const MAX_WARS: usize = 64;

/// How many battle facts a ledger keeps, newest first.
pub const MAX_BATTLES: usize = 512;

/// How many peace facts a ledger keeps, newest first.
pub const MAX_PEACES: usize = 128;

/// Wars, battles and peaces folded out of the committed log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WarLedger {
    wars: Vec<War>,
    battles: Vec<Battle>,
    peaces: Vec<Peace>,
    /// Every pair that has declared a war, whether or not it has ended.
    declared: BTreeMap<WarPair, u32>,
}

impl WarLedger {
    /// Every live war, in declaration order.
    #[must_use]
    pub fn wars(&self) -> &[War] {
        &self.wars
    }

    /// Every battle the log still carries, newest last.
    #[must_use]
    pub fn battles(&self) -> &[Battle] {
        &self.battles
    }

    /// Every peace the log still carries, newest last.
    #[must_use]
    pub fn peaces(&self) -> &[Peace] {
        &self.peaces
    }

    /// Whether the pair is at war today.
    #[must_use]
    pub fn is_at_war(&self, low: EntityId, high: EntityId) -> bool {
        let pair = crate::military::pair_key(low, high);
        self.wars.iter().any(|war| war.pair == pair)
    }

    /// The live war between the pair, if any.
    #[must_use]
    pub fn war_between(&self, low: EntityId, high: EntityId) -> Option<&War> {
        let pair = crate::military::pair_key(low, high);
        self.wars.iter().find(|war| war.pair == pair)
    }

    /// Every live war one faction is fighting, in declaration order.
    #[must_use]
    pub fn wars_of(&self, faction: EntityId) -> Vec<&War> {
        self.wars
            .iter()
            .filter(|war| war.involves(faction))
            .collect()
    }

    /// Whether the pair has ever declared a war.
    #[must_use]
    pub fn ever_declared(&self, low: EntityId, high: EntityId) -> bool {
        self.declared
            .contains_key(&crate::military::pair_key(low, high))
    }

    /// The day the pair first declared war, if it ever did.
    #[must_use]
    pub fn first_declaration_day(&self, low: EntityId, high: EntityId) -> Option<u32> {
        self.declared
            .get(&crate::military::pair_key(low, high))
            .copied()
    }

    /// The battles one faction has won since `since_day` (inclusive).
    #[must_use]
    pub fn victories_of(&self, faction: EntityId, since_day: u32) -> usize {
        self.battles
            .iter()
            .filter(|battle| battle.day >= since_day && battle.winner() == faction)
            .count()
    }

    /// The battles one faction has lost since `since_day` (inclusive).
    #[must_use]
    pub fn defeats_of(&self, faction: EntityId, since_day: u32) -> usize {
        self.battles
            .iter()
            .filter(|battle| battle.day >= since_day && battle.loser() == faction)
            .count()
    }

    /// How many beings the faction has lost to battles since `since_day` (inclusive).
    #[must_use]
    pub fn casualties_of(&self, faction: EntityId, since_day: u32) -> u32 {
        self.battles
            .iter()
            .filter(|battle| battle.day >= since_day && battle.loser() == faction)
            .map(|battle| u32::from(battle.casualties))
            .sum()
    }

    /// How many sieges the faction has taken part in.
    #[must_use]
    pub fn sieges(&self) -> usize {
        self.battles.iter().filter(|battle| battle.siege).count()
    }

    /// Fold the ledger out of the committed log.
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        let mut ledger = Self::default();
        for event in &state.narrative.events {
            if let Some(war) = War::from_event(event) {
                ledger.declared.entry(war.pair).or_insert(war.day);
                ledger.push_war(war);
            } else if let Some(battle) = Battle::from_event(event) {
                ledger.push_battle(battle);
            } else if let Some(peace) = Peace::from_event(event) {
                ledger.push_peace(peace);
            }
        }
        ledger
    }

    fn push_war(&mut self, war: War) {
        self.wars.retain(|existing| existing.pair != war.pair);
        self.wars.push(war);
        if self.wars.len() > MAX_WARS {
            self.wars.remove(0);
        }
    }

    fn push_battle(&mut self, battle: Battle) {
        self.battles.push(battle);
        if self.battles.len() > MAX_BATTLES {
            self.battles.remove(0);
        }
    }

    fn push_peace(&mut self, peace: Peace) {
        self.wars.retain(|war| war.pair != peace.pair);
        self.peaces.push(peace);
        if self.peaces.len() > MAX_PEACES {
            self.peaces.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityKind, EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick, WorldId,
    };

    use crate::military::pair_key;

    fn faction(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Faction, counter).expect("test faction")
    }

    fn subject() -> EntityId {
        EntityId::from_parts(EntityKind::Region, 1).expect("test region")
    }

    fn envelope(kind: &str, sequence: u32, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(31)),
            subject(),
            Payload::new(payload),
            None,
        )
    }

    fn war_of(low: u128, high: u128, day: u32, cause: WarCause) -> War {
        War {
            pair: pair_key(faction(low), faction(high)),
            day,
            cause,
        }
    }

    #[test]
    fn every_cause_round_trips_through_its_code() {
        for cause in WarCause::ALL {
            assert_eq!(WarCause::from_code(cause.code()), Some(cause));
            assert!(!cause.as_str().is_empty());
        }
        assert_eq!(WarCause::from_code(4), None);
    }

    #[test]
    fn the_intensity_grades_are_the_old_thresholds() {
        assert_eq!(WarIntensity::of(0), WarIntensity::Border);
        assert_eq!(WarIntensity::of(79), WarIntensity::Border);
        assert_eq!(WarIntensity::of(80), WarIntensity::Limited);
        assert_eq!(WarIntensity::of(139), WarIntensity::Limited);
        assert_eq!(WarIntensity::of(140), WarIntensity::Total);
        assert_eq!(WarIntensity::Border.casualty_scale_bp(), 6_000);
        assert_eq!(WarIntensity::Limited.casualty_scale_bp(), 10_000);
        assert_eq!(WarIntensity::Total.casualty_scale_bp(), 15_000);
    }

    #[test]
    fn a_war_declaration_round_trips_and_refuses_a_self_pair() {
        let war = war_of(1, 2, 40, WarCause::Grievance);
        let payload = war.to_payload();
        assert_eq!(payload.len(), WAR_LEN);
        let event = envelope(EVENT_KIND_WAR, 1, payload);
        assert_eq!(War::from_event(&event), Some(war));
        assert!(war.involves(faction(1)));
        assert!(!war.involves(faction(3)));

        // A faction cannot declare war on itself.
        let mut same = war.to_payload();
        let low = same[0..16].to_vec();
        same[16..32].copy_from_slice(&low);
        let event = envelope(EVENT_KIND_WAR, 2, same);
        assert_eq!(War::from_event(&event), None);
    }

    #[test]
    fn a_battle_round_trips_and_names_its_winner_from_the_flag() {
        let pair = pair_key(faction(1), faction(2));
        let battle = Battle {
            pair,
            day: 41,
            intensity: WarIntensity::Total,
            low_won: true,
            siege: false,
            attacker: 700,
            defender: 300,
            casualties: 4,
        };
        let payload = battle.to_payload();
        assert_eq!(payload.len(), BATTLE_LEN);
        let event = envelope(EVENT_KIND_BATTLE, 3, payload);
        assert_eq!(Battle::from_event(&event), Some(battle));
        assert_eq!(battle.winner(), pair.0);
        assert_eq!(battle.loser(), pair.1);
        // The loser brought less than half: a rout.
        assert!(battle.is_cataclysmic());

        let even = Battle {
            attacker: 500,
            defender: 500,
            ..battle
        };
        assert!(!even.is_cataclysmic());
        let lopsided = Battle {
            low_won: false,
            attacker: 300,
            defender: 700,
            ..battle
        };
        assert!(lopsided.is_cataclysmic());
        assert_eq!(lopsided.winner(), pair.1);
    }

    #[test]
    fn a_battle_with_a_bad_flag_or_intensity_is_refused() {
        let pair = pair_key(faction(1), faction(2));
        let battle = Battle {
            pair,
            day: 41,
            intensity: WarIntensity::Limited,
            low_won: false,
            siege: true,
            attacker: 400,
            defender: 600,
            casualties: 2,
        };
        let mut payload = battle.to_payload();
        payload[36] = 3; // no such intensity
        let event = envelope(EVENT_KIND_BATTLE, 4, payload);
        assert_eq!(
            Battle::from_event(&event),
            None,
            "an unknown intensity must be refused"
        );

        let mut payload = battle.to_payload();
        payload[37] = 2; // not a flag
        let event = envelope(EVENT_KIND_BATTLE, 5, payload);
        assert_eq!(
            Battle::from_event(&event),
            None,
            "a flag that is not 0 or 1 must be refused"
        );

        let mut payload = battle.to_payload();
        payload.pop();
        let event = envelope(EVENT_KIND_BATTLE, 6, payload);
        assert_eq!(
            Battle::from_event(&event),
            None,
            "a short payload must be refused"
        );
    }

    #[test]
    fn a_peace_round_trips_and_ends_the_war_it_names() {
        let peace = Peace {
            pair: pair_key(faction(1), faction(2)),
            day: 70,
            days: 30,
        };
        let payload = peace.to_payload();
        assert_eq!(payload.len(), PEACE_LEN);
        let event = envelope(EVENT_KIND_PEACE, 7, payload);
        assert_eq!(Peace::from_event(&event), Some(peace));
    }

    #[test]
    fn a_ledger_folds_declarations_battles_and_peaces_in_order() {
        let mut state = WorldState::default();
        let low = faction(1);
        let high = faction(2);
        state.narrative.events.push(envelope(
            EVENT_KIND_WAR,
            1,
            war_of(1, 2, 40, WarCause::Border).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_BATTLE,
            2,
            Battle {
                pair: pair_key(low, high),
                day: 41,
                intensity: WarIntensity::Border,
                low_won: true,
                siege: true,
                attacker: 700,
                defender: 300,
                casualties: 3,
            }
            .to_payload(),
        ));
        let ledger = WarLedger::fold(&state);
        assert!(ledger.is_at_war(low, high));
        assert_eq!(ledger.war_between(high, low).map(|war| war.day), Some(40));
        assert_eq!(ledger.victories_of(low, 0), 1);
        assert_eq!(ledger.defeats_of(high, 0), 1);
        assert_eq!(ledger.casualties_of(high, 0), 3);
        assert_eq!(ledger.sieges(), 1);
        assert_eq!(ledger.first_declaration_day(low, high), Some(40));
        assert_eq!(ledger.wars_of(low).len(), 1);

        // A peace ends the war but leaves the history.
        state.narrative.events.push(envelope(
            EVENT_KIND_PEACE,
            3,
            Peace {
                pair: pair_key(low, high),
                day: 70,
                days: 30,
            }
            .to_payload(),
        ));
        let ledger = WarLedger::fold(&state);
        assert!(!ledger.is_at_war(low, high), "a peace must end the war");
        assert!(
            ledger.ever_declared(low, high),
            "history must outlive the war"
        );
        assert_eq!(ledger.peaces().len(), 1);
        assert_eq!(
            ledger.battles().len(),
            1,
            "a peace must not forget the battles"
        );
    }

    #[test]
    fn a_redeclaration_replaces_the_live_war_instead_of_stacking() {
        let mut state = WorldState::default();
        state.narrative.events.push(envelope(
            EVENT_KIND_WAR,
            1,
            war_of(1, 2, 40, WarCause::Border).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_WAR,
            2,
            war_of(1, 2, 41, WarCause::Ambition).to_payload(),
        ));
        let ledger = WarLedger::fold(&state);
        assert_eq!(ledger.wars().len(), 1, "one pair fights one war");
        assert_eq!(ledger.wars()[0].day, 41);
        assert_eq!(
            ledger.first_declaration_day(faction(1), faction(2)),
            Some(40)
        );
    }

    #[test]
    fn a_battle_kills_a_fraction_of_a_tenth_of_the_loser() {
        // Fifty beings field five, of whom a border battle kills one: the floor, not zero.
        assert_eq!(
            casualties_for(50, WarIntensity::Border.casualty_scale_bp(), 1_500),
            1
        );
        // A total war over five hundred beings kills the cap and no more.
        assert_eq!(
            usize::from(casualties_for(
                500,
                WarIntensity::Total.casualty_scale_bp(),
                2_000
            )),
            crate::military::MAX_CASUALTIES_PER_BATTLE
        );
        // No census, no casualties.
        assert_eq!(
            casualties_for(0, WarIntensity::Total.casualty_scale_bp(), 2_000),
            0
        );
        // The result is monotone in the census, so a bigger faction never loses fewer.
        let mut previous = 0;
        for members in [0u32, 1, 10, 50, 100, 200, 500] {
            let killed = casualties_for(members, WarIntensity::Limited.casualty_scale_bp(), 1_500);
            assert!(
                killed >= previous,
                "casualties must not fall as the census grows"
            );
            previous = killed;
        }
    }

    #[test]
    fn a_tie_goes_to_the_defender_because_low_won_is_strictly_greater() {
        // The system computes `low_won` as `attacker > defender`, so an even roll leaves the flag
        // false and the higher identifier — the defender — is the winner.
        let battle = Battle {
            pair: pair_key(faction(1), faction(2)),
            day: 3,
            intensity: WarIntensity::Limited,
            low_won: false,
            siege: false,
            attacker: 700,
            defender: 700,
            casualties: 1,
        };
        assert_eq!(
            battle.winner(),
            battle.pair.1,
            "an even field is held by the defender"
        );
        assert_eq!(battle.loser(), battle.pair.0);
        assert!(
            !battle.is_cataclysmic(),
            "an even exchange is not cataclysmic"
        );
    }

    #[test]
    fn the_battle_history_is_capped() {
        let mut state = WorldState::default();
        let pair = pair_key(faction(1), faction(2));
        for day in 0..(MAX_BATTLES as u32 + 5) {
            state.narrative.events.push(envelope(
                EVENT_KIND_BATTLE,
                day + 1,
                Battle {
                    pair,
                    day,
                    intensity: WarIntensity::Border,
                    low_won: true,
                    siege: false,
                    attacker: 500,
                    defender: 500,
                    casualties: 0,
                }
                .to_payload(),
            ));
        }
        let ledger = WarLedger::fold(&state);
        assert_eq!(
            ledger.battles().len(),
            MAX_BATTLES,
            "the battle log must be bounded"
        );
        assert_eq!(
            ledger.battles()[0].day,
            5,
            "the oldest battles are dropped first"
        );
    }
}
