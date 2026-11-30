//! 军事层的读模型 —— 系统 31/32。
//!
//! [`WarLedger`] 折叠宣战、战斗与和约；[`RankLedger`] 折叠晋升；而
//! [`SiegeLedger`] 是从战争账本*派生*出来的，而非由它自己的种类折叠 —— 当守方据守
//! 城墙之内时，战斗呈现出的样子就是围城。[`MilitaryView`] 组合这三者，并加入本层的
//! 存量数字（装备、兵力），这些数字由各 crate 从当前状态
//! 算出，而非来自日志。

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

/// 一场宣战，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WarRow {
    /// 第一方，按本层的规范配对顺序。
    pub first: String,
    /// 该方的名称，世界知晓时给出。
    pub first_name: Option<String>,
    /// 第二方。
    pub second: String,
    /// 该方的名称，世界知晓时给出。
    pub second_name: Option<String>,
    /// 起因的 wire 名称。
    pub cause: String,
    /// 宣战当日。
    pub day: u32,
}

/// 一场战斗，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BattleRow {
    /// 第一方，按本层的规范配对顺序。
    pub first: String,
    /// 第二方。
    pub second: String,
    /// 交战当日。
    pub day: u32,
    /// 烈度的 wire 名称。
    pub intensity: String,
    /// 规范顺序中的第一方是否获胜。
    pub low_won: bool,
    /// 是否在城墙下交战。
    pub siege: bool,
    /// 攻方兵力。
    pub attacker: u32,
    /// 守方兵力。
    pub defender: u32,
    /// 伤亡数，`0..=8`。
    pub casualties: u8,
    /// 胜者，由本层裁决。
    pub winner: String,
    /// 败者，由本层裁决。
    pub loser: String,
}

/// 一份和约，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PeaceRow {
    /// 第一方。
    pub first: String,
    /// 第二方。
    pub second: String,
    /// 议和当日。
    pub day: u32,
    /// 持续了多少天。
    pub days: u16,
}

/// 一次晋升，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RankRow {
    /// 被晋升的 being。
    pub being: String,
    /// 该 being 的名称，世界知晓时给出。
    pub being_name: Option<String>,
    /// 达到的品级，`1..=6`。
    pub rung: u8,
    /// 该品级的名称，例如 `百夫长`。
    pub rung_name: String,
    /// 晋升当日。
    pub day: u32,
    /// 起因的 wire 名称。
    pub cause: String,
}

/// 一场围城，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SiegeRow {
    /// 第一方，按本层的规范配对顺序。
    pub first: String,
    /// 第二方。
    pub second: String,
    /// 交战当日。
    pub day: u32,
    /// 结果的 wire 名称。
    pub outcome: String,
    /// 攻方兵力。
    pub attacker: u32,
    /// 守方兵力。
    pub defender: u32,
    /// 伤亡数，`0..=8`。
    pub casualties: u8,
}

/// 一个派系的常备军，按 UI 展示的样子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmyRow {
    /// 该派系。
    pub faction: String,
    /// 该派系的名称，世界知晓时给出。
    pub faction_name: Option<String>,
    /// 本层此刻为它算出的兵力。
    pub strength: u32,
}

/// 军事层做过的一切，从事实日志中折叠而来。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MilitaryView {
    /// 日志里存了什么，以及能从中读出什么。
    pub coverage: Coverage,
    /// 已宣战的战争，最早的在前。
    pub wars: Vec<WarRow>,
    /// 已发生的战斗，最早的在前。
    pub battles: Vec<BattleRow>,
    /// 已缔结的和约，最早的在前。
    pub peaces: Vec<PeaceRow>,
    /// 晋升记录，最早的在前。
    pub ranks: Vec<RankRow>,
    /// 折叠出的晋升记录条数。
    pub promotions: u32,
    /// 当前持有品级的不同 being 数量。
    ///
    /// 由 [`RankLedger::count`] 给出，而不是 `ranks` 中的行数：一个 being 被
    /// 晋升两次，算一个带品级的 being、两条晋升记录。
    pub ranked_beings: u32,
    /// 由上方的战斗派生出的围城。
    pub sieges: Vec<SiegeRow>,
    /// 记录的围城数。
    pub siege_count: u32,
    /// 攻方攻下的围城数。
    pub sieges_taken: u32,
    /// 守方守住的围城数。
    pub sieges_held: u32,
    /// 当前装备等级，`0..=5`。
    pub equipment_level: u8,
    /// 装备等级提供的加成，单位为基点。
    pub equipment_bonus_bp: i32,
    /// 每个派系的兵力，按派系 id 顺序。
    pub armies: Vec<ArmyRow>,
}

/// 本视图折叠的事件种类，每种都用 crate 自带的解码器。
///
/// 这里故意不含围城：围城不是一种事实种类，而是对战争账本执行 [`SiegeLedger::fold`]
/// 的结果，因此没有什么可解码的。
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

/// 从 `state` 的事实日志中折叠出军事层。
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

/// 本层使用的规范配对顺序，对外暴露，便于调用方按与事实一致的
/// 方式为自己的缓存建键。
#[must_use]
pub fn pair_of(left: EntityId, right: EntityId) -> (EntityId, EntityId) {
    world_sim::military::pair_key(left, right)
}

/// 由 crate 本身担保的围城，供调用方需要围城值而非一行记录时使用。
#[must_use]
pub fn siege_of(battle: &Battle) -> Option<Siege> {
    Siege::of(battle)
}
