//! Read model for the military layer — systems 31/32.
//!
//! [`WarLedger`] folds declarations, battles and peaces; [`RankLedger`] folds promotions; and
//! [`SiegeLedger`] is *derived* from the war ledger rather than folded from its own kind — a
//! siege is what a battle looks like when the defender stayed inside walls. [`MilitaryView`]
//! composes all three and adds the layer's standing numbers (equipment, army strength) that
//! the crates compute from current state rather than from the log.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::{EntityId, EventEnvelope};
use world_sim::military::rank::EVENT_KIND_RANK;
use world_sim::military::war::{EVENT_KIND_BATTLE, EVENT_KIND_PEACE, EVENT_KIND_WAR};
use world_sim::military::{
    Battle, Peace, Rank, RankLedger, Siege, SiegeLedger, War, WarLedger, army_strength,
    equipment_bonus_bp, equipment_level,
};
use world_sim::state::WorldState;

use super::coverage::{Coverage, FactDecoder, coverage_of};
use super::display_name;

/// One declared war, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WarRow {
    /// First side, in the layer's canonical pair order.
    pub first: String,
    /// That side's name, when the world knows it.
    pub first_name: Option<String>,
    /// Second side.
    pub second: String,
    /// That side's name, when the world knows it.
    pub second_name: Option<String>,
    /// Cause wire name.
    pub cause: String,
    /// Day war was declared.
    pub day: u32,
}

/// One battle, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BattleRow {
    /// First side, in the layer's canonical pair order.
    pub first: String,
    /// Second side.
    pub second: String,
    /// Day it was fought.
    pub day: u32,
    /// Intensity wire name.
    pub intensity: String,
    /// Whether the canonical first side won.
    pub low_won: bool,
    /// Whether it was fought at a wall.
    pub siege: bool,
    /// Attacker strength.
    pub attacker: u32,
    /// Defender strength.
    pub defender: u32,
    /// Casualties, `0..=8`.
    pub casualties: u8,
    /// The winner, resolved by the layer.
    pub winner: String,
    /// The loser, resolved by the layer.
    pub loser: String,
}

/// One peace, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PeaceRow {
    /// First side.
    pub first: String,
    /// Second side.
    pub second: String,
    /// Day peace was made.
    pub day: u32,
    /// How many days it lasted.
    pub days: u16,
}

/// One promotion, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RankRow {
    /// The promoted being.
    pub being: String,
    /// That being's name, when the world knows it.
    pub being_name: Option<String>,
    /// Rung reached, `1..=6`.
    pub rung: u8,
    /// That rung's name, e.g. `百夫长`.
    pub rung_name: String,
    /// Day of promotion.
    pub day: u32,
    /// Cause wire name.
    pub cause: String,
}

/// One siege, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SiegeRow {
    /// First side, in the layer's canonical pair order.
    pub first: String,
    /// Second side.
    pub second: String,
    /// Day it was fought.
    pub day: u32,
    /// Outcome wire name.
    pub outcome: String,
    /// Attacker strength.
    pub attacker: u32,
    /// Defender strength.
    pub defender: u32,
    /// Casualties, `0..=8`.
    pub casualties: u8,
}

/// One faction's standing army, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmyRow {
    /// The faction.
    pub faction: String,
    /// That faction's name, when the world knows it.
    pub faction_name: Option<String>,
    /// Strength the layer computes for it right now.
    pub strength: u32,
}

/// Everything the military layer has done, folded out of the fact log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MilitaryView {
    /// What the log held and what could be read of it.
    pub coverage: Coverage,
    /// Declared wars, oldest first.
    pub wars: Vec<WarRow>,
    /// Fought battles, oldest first.
    pub battles: Vec<BattleRow>,
    /// Made peaces, oldest first.
    pub peaces: Vec<PeaceRow>,
    /// Promotions, oldest first.
    pub ranks: Vec<RankRow>,
    /// Promotion records folded.
    pub promotions: u32,
    /// Distinct beings that currently hold a rank.
    ///
    /// [`RankLedger::count`] answers this, not the number of rows in `ranks`: a being promoted
    /// twice is one ranked being and two promotions.
    pub ranked_beings: u32,
    /// Sieges derived from the battles above.
    pub sieges: Vec<SiegeRow>,
    /// Sieges recorded.
    pub siege_count: u32,
    /// Sieges the attacker took.
    pub sieges_taken: u32,
    /// Sieges the defender held.
    pub sieges_held: u32,
    /// Current equipment level, `0..=5`.
    pub equipment_level: u8,
    /// Bonus the equipment level grants, in basis points.
    pub equipment_bonus_bp: i32,
    /// Each faction's army strength, in faction id order.
    pub armies: Vec<ArmyRow>,
}

/// The kinds this view folds, each with the crate's own decoder.
///
/// Sieges are absent on purpose: a siege is not a fact kind, it is [`SiegeLedger::fold`] over
/// the war ledger, so there is nothing to decode.
const MILITARY_KINDS: &[(&str, FactDecoder)] = &[
    (EVENT_KIND_WAR, decodes_war),
    (EVENT_KIND_BATTLE, decodes_battle),
    (EVENT_KIND_PEACE, decodes_peace),
    (EVENT_KIND_RANK, decodes_rank),
];

fn decodes_war(event: &EventEnvelope) -> bool {
    War::from_event(event).is_some()
}

fn decodes_battle(event: &EventEnvelope) -> bool {
    Battle::from_event(event).is_some()
}

fn decodes_peace(event: &EventEnvelope) -> bool {
    Peace::from_event(event).is_some()
}

fn decodes_rank(event: &EventEnvelope) -> bool {
    Rank::from_event(event).is_some()
}

/// Folds the military layer out of `state`'s fact log.
#[must_use]
pub fn military_view(state: &WorldState) -> MilitaryView {
    let wars = WarLedger::fold(state);
    let ranks = RankLedger::fold(state);
    let sieges = SiegeLedger::fold(&wars);

    MilitaryView {
        coverage: coverage_of(state, MILITARY_KINDS),
        wars: wars
            .wars()
            .iter()
            .map(|war| WarRow {
                first: war.pair.0.to_base32(),
                first_name: display_name(state, war.pair.0),
                second: war.pair.1.to_base32(),
                second_name: display_name(state, war.pair.1),
                cause: war.cause.as_str().to_owned(),
                day: war.day,
            })
            .collect(),
        battles: wars
            .battles()
            .iter()
            .map(|battle| BattleRow {
                first: battle.pair.0.to_base32(),
                second: battle.pair.1.to_base32(),
                day: battle.day,
                intensity: battle.intensity.as_str().to_owned(),
                low_won: battle.low_won,
                siege: battle.siege,
                attacker: battle.attacker,
                defender: battle.defender,
                casualties: battle.casualties,
                winner: battle.winner().to_base32(),
                loser: battle.loser().to_base32(),
            })
            .collect(),
        peaces: wars
            .peaces()
            .iter()
            .map(|peace| PeaceRow {
                first: peace.pair.0.to_base32(),
                second: peace.pair.1.to_base32(),
                day: peace.day,
                days: peace.days,
            })
            .collect(),
        ranks: ranks
            .records()
            .iter()
            .map(|rank| RankRow {
                being: rank.being.to_base32(),
                being_name: display_name(state, rank.being),
                rung: rank.rung,
                rung_name: rank.name().to_owned(),
                day: rank.day,
                cause: rank.cause.as_str().to_owned(),
            })
            .collect(),
        promotions: u32::try_from(ranks.records().len()).unwrap_or(u32::MAX),
        ranked_beings: u32::try_from(ranks.count()).unwrap_or(u32::MAX),
        sieges: sieges
            .sieges()
            .iter()
            .map(|siege| SiegeRow {
                first: siege.pair.0.to_base32(),
                second: siege.pair.1.to_base32(),
                day: siege.day,
                outcome: siege.outcome.as_str().to_owned(),
                attacker: siege.attacker,
                defender: siege.defender,
                casualties: siege.casualties,
            })
            .collect(),
        siege_count: u32::try_from(sieges.count()).unwrap_or(u32::MAX),
        sieges_taken: u32::try_from(sieges.taken()).unwrap_or(u32::MAX),
        sieges_held: u32::try_from(sieges.held()).unwrap_or(u32::MAX),
        equipment_level: equipment_level(state),
        equipment_bonus_bp: equipment_bonus_bp(state),
        armies: state
            .society
            .factions
            .keys()
            .map(|faction| ArmyRow {
                faction: faction.to_base32(),
                faction_name: display_name(state, *faction),
                strength: army_strength(state, *faction),
            })
            .collect(),
    }
}

/// The canonical pair order this layer uses, exposed so a caller can key its own cache the
/// same way the facts do.
#[must_use]
pub fn pair_of(left: EntityId, right: EntityId) -> (EntityId, EntityId) {
    world_sim::military::pair_key(left, right)
}

/// A siege that the crate itself vouches for, when a caller needs one rather than a row.
#[must_use]
pub fn siege_of(battle: &Battle) -> Option<Siege> {
    Siege::of(battle)
}
