//! 军事层：战争、战斗、围城与军阶（CAP-068）。
//!
//! 本模块是 [`crate::systems`] 中两个系统背后的事实层：
//!
//! * [`war`] —— 宣战、战斗、伤亡与和平
//!   ([`crate::systems::war_system`], id 31);
//! * [`rank`] —— 六级军阶阶梯与装备等级
//!   ([`crate::systems::military_system`], id 32);
//! * [`siege`] —— 攻打设防之地，从同一份战斗记录中 fold 出来。
//!
//! # 为什么用事实而不是字段
//!
//! [`crate::state::Society`] 携带 being、intents、派系与意图时钟。一个派系有
//! 标识符、名字、创立 tick，以及由成员数推导出的强度——没有
//! `power`、没有 `military`、没有 `equipmentLevel`，也没有战争列表。[`crate::state::Polity`] 携带一个
//! schema 版本和一个国库，仅此而已。
//!
//! 于是旧引擎的可变状态（`activeWars`、`beingRanks`、`factionEquipment`、
//! `siegeHistory`）变成事件日志上的 fold，正如社会、宗教与政治
//! 层所做的那样。不新增任何 `WorldState` 字段，[`world_domain::SchemaVersion`] 保持 5，也不重新生成
//! 任何 golden 文件。
//!
//! # 移植后幸存与不幸存的东西
//!
//! 作为推导幸存下来的：
//!
//! * **`faction.power`** 曾是一个人人都调整的数字。这里地位是
//!   [`crate::politics::power_score`]，成员普查的纯函数。
//! * **`military.totalStrength`** 曾是第二个更详细的强度。这里
//!   [`army_strength`] 是同一份普查乘以世界的装备等级。
//! * **`militaryFactionEquipment.equipmentLevel`** 曾由一个 store 写入。这里
//!   [`equipment_level`] 是世界已发现的技术数量（封顶），所以
//!   “武装更好”只意味着“在技术阶梯上走得更远”，别无其他。
//! * **`beingRanks[beingId].warMeritCount`** 背后没有任何规则。这里军阶是某个 being 的最近一条
//!   [`rank::Rank`] 事实，而战功是其派系在该 being 在世期间赢下的战斗数，
//!   生前赢下的战役数。
//!
//! 未保留的部分，写下来而非凭空编造：
//!
//! * **兵种构成与克制**（`cav`/`inf`/`arch`/`mag`，`COUNTER_BONUS = 1.5`）。
//!   世界不携带任何 being 的兵种数据，为每个 being 编造一个兵种会是新的
//!   `WorldState` 字段。所以一场战斗只由两个推导强度决定，别无其他。
//! * **地点的 `controlledByFaction`。** [`crate::state::Location`] 没有所有者，所以
//!   `TERRITORY_CHANGE_PROB`——败者地点易手 30% 概率——无处
//!   可写。[`siege`] 改为记录这次进攻及其结果。
//! * **`loc.population`** 及其 -10..40% 的战争损失。人口存在于
//!   [`crate::state::Society::beings`] 中，因此战役杀死 being，而不是按比例缩减一个数字。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 [`std::collections::HashMap`]。派系与 being 按
//! [`std::collections::BTreeMap`] 顺序遍历，每个循环都有上限，每次掷骰都来自所属
//! 系统以派系或成对为键的 `world_rng` 流。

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

/// 一个完整的基点尺度，用于掷骰与比率。
pub const BP_SCALE: i32 = 10_000;

/// 一场战斗最多可杀死多少 being。
///
/// 旧引擎按士兵 NPC 掷死亡概率。这里同一概率应用到
/// 败者人口上再封顶，因为一场战斗从只有四十人的村庄里拿走一百个 being，
/// 是把 bug 装扮成规则。
pub const MAX_CASUALTIES_PER_BATTLE: usize = 8;

/// 一场战斗最多可授予多少次晋升。
pub const MAX_PROMOTIONS_PER_BATTLE: usize = 2;

/// 最高的军阶等级。
pub const RANK_MAX: u8 = 6;

/// 军阶名，从低到高——旧引擎的 `RANK_NAMES`。
pub const RANK_NAMES: [&str; 6] = ["伍长", "什长", "百夫长", "千夫长", "将军", "大将军"];

/// 世界能达到的最高装备等级。
pub const EQUIPMENT_LEVEL_MAX: u8 = 5;

/// 一个装备等级给予的强度加成，以基点计（`400` = 4%）。
pub const EQUIPMENT_BONUS_PER_LEVEL_BP: i32 = 400;

/// 从 payload 中读出一个 4 字节小端字。
///
/// # Panics
///
/// 当 payload 短于 `offset + 4` 时会 panic；见 [`word4`]。
pub(crate) fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// 从 payload 中读出一个 2 字节小端半字。
///
/// # Panics
///
/// 当 payload 短于 `offset + 2` 时会 panic；见 [`half`]。
pub(crate) fn half(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
    out
}

/// 从 payload 中读出一个 16 字节标识符块。
///
/// # Panics
///
/// 当 payload 短于 `offset + 16` 时会 panic；见 [`block`]。
pub(crate) fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

/// 从 16 字节块中解码一个实体标识符，非法 id 时返回 `None`。
pub(crate) fn id_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    EntityId::from_raw(u128::from_le_bytes(block(payload, offset))).ok()
}

/// 从 16 字节块中解码一个派系标识符，不是派系时返回 `None`。
pub(crate) fn faction_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    let id = id_at(payload, offset)?;
    if id.kind() != EntityKind::Faction {
        return None;
    }
    Some(id)
}

/// 从 16 字节块中解码一个 being 标识符，不是 being 时返回 `None`。
pub(crate) fn being_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    let id = id_at(payload, offset)?;
    if id.kind() != EntityKind::Being {
        return None;
    }
    Some(id)
}

/// 从相邻的 16 字节块中解码两个派系标识符，按 `(lower, higher)` 顺序。
///
/// 拒绝任一半不是派系的组合，也拒绝两半是同一
/// 派系的组合：一个派系与自己的战争不是战争，允许它的 fold 会
/// 报告一场没有军队打过的战斗。
pub(crate) fn pairing_at(payload: &[u8], offset: usize) -> Option<(EntityId, EntityId)> {
    let first = faction_at(payload, offset)?;
    let second = faction_at(payload, offset + 16)?;
    if first == second {
        return None;
    }
    Some(pair_key(first, second))
}

/// `event` 是否携带 `kind` 且 payload 恰好 `len` 字节。
pub(crate) fn event_matches(event: &world_domain::EventEnvelope, kind: &str, len: usize) -> bool {
    event.kind().as_str() == kind && event.payload().as_bytes().len() == len
}

/// 一个派系能投入的军队，与 [`crate::politics::power_score`] 在同样的百分制空间中，
/// 按世界的装备等级缩放。
///
/// 旧引擎读取 `military.totalStrength`，回退到 `power * 10`。这里没有这样的
/// 字段：成员普查*就是*军队，而 `army_strength` 就是那份普查乘以世界的装备等级。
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

/// 世界的装备等级：已发现的技术数量，封顶。
///
/// 旧引擎在可变 map 中按派系存储 `equipmentLevel`。没有写入者的装备等级
/// 是谎言，所以这里它是对 [`crate::state::Civilization::discovered`] 的读取——一个
/// 发现五项技术的世界，其军队作战强度高 20%，一项都没发现的世界则以
/// 一项科技都未发现的，则以纯普查强度作战。
#[must_use]
pub fn equipment_level(state: &WorldState) -> u8 {
    let discovered = state.civilization.discovered.len();
    u8::try_from(discovered.min(usize::from(EQUIPMENT_LEVEL_MAX))).unwrap_or(EQUIPMENT_LEVEL_MAX)
}

/// 世界装备等级给予的强度加成，以基点计。
#[must_use]
pub fn equipment_bonus_bp(state: &WorldState) -> i32 {
    i32::from(equipment_level(state)).saturating_mul(EQUIPMENT_BONUS_PER_LEVEL_BP)
}

/// 两个派系的合计百分制地位，用于强度阈值。
///
/// 旧引擎把 `power + power` 与 `140` 和 `80` 比较。[`crate::politics::power_score`]
/// 返回单个派系在 `0..=100` 中的地位，所以一对派系的合计地位是两个
/// 在 `u16` 上饱和，而不钳到 `100`：一场世界大战允许值超过
/// 一百点。
#[must_use]
pub fn combined_power(state: &WorldState, left: EntityId, right: EntityId) -> u16 {
    let first = u16::from(crate::politics::power_score(state, left));
    let second = u16::from(crate::politics::power_score(state, right));
    first.saturating_add(second)
}

/// 把一次 `0..BP_SCALE` 掷骰作为 `0.7..=1.3` 乘数应用到强度数值上。
///
/// 旧引擎写的是 `strength * (0.7 + random * 0.6)`。规则就是这样，用整数表达：掷出
/// 零是糟糕的一天（70%），掷出 `BP_SCALE` 是好的一天（130%）。
#[must_use]
pub fn with_battle_roll(strength: u32, roll: i32) -> u32 {
    let roll = roll.clamp(0, BP_SCALE);
    let factor = 7_000 + roll.saturating_mul(6_000) / BP_SCALE;
    strength.saturating_mul(u32::try_from(factor).unwrap_or(10_000)) / 10_000
}

/// 一场进行中战争的两个派系，按 `(lower, higher)` 标识符顺序。
///
/// 战争是对称的；按成对顺序存储它，正是让“他们是否已经打过”成为单次
/// 查找而不是两次的原因。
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
        // 即使阶梯长于上限，等级也会被封顶。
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
        // 超出范围的掷骰被钳制，而不是外推。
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
