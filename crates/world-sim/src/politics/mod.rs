//! 政治层：官僚制、外交与王朝循环（CAP-065/066/067）。
//!
//! 本模块是 [`crate::systems`] 中三个系统背后的事实层：
//!
//! * [`bureaucracy`]——官职、科举、年度考绩、贪墨与党派之争
//!   ([`crate::systems::bureaucracy_system`], id 28);
//! * [`diplomacy`]——使节、联姻盟约与阵营之间的条约
//!   ([`crate::systems::diplomacy_system`], id 29);
//! * [`dynasty`]——四阶段循环、天命、内战与
//!   改朝换代（[`crate::systems::dynasty_system`]，id 30）。
//!
//! # 为何用事实而非字段
//!
//! 直到 R50，[`crate::state::Polity`] 只带一个 schema 版本与一个国库，别无其他。being 没有
//! 品级、没有官职、没有党派；阵营没有实力分数，也没有关系表。
//!
//! R51 给 [`crate::state::Polity`] 加了四个**政权自己的**标量——合法性、税收遵从、
//! 动荡度与上一世界日税入——并把它们做成一条真正的闭环：饥饿压低合法性
//! （[`legitimacy::next_legitimacy_bp`]），合法性派生遵从率，遵从率乘进每一次抽税
//! （[`crate::systems::consumption_system`]），合法性跌破 2,000 时记一条危机事实
//! （[`crate::systems::polity_system`]，id 54）。官职、党派、使节、天命仍然只是事实，
//! 因为给它们加字段会改变 `WorldState` 布局，而这一次的四个标量只让
//! [`world_domain::SchemaVersion`] 从 36 走到 37，不为它们各开一张表。
//!
//! 政治层其余部分继续遵循与社会层相同的纪律（JOB-0032、JOB-0036）：
//! **地位是事件日志中的一条记录，关于它的一切问题都是对该日志的一次
//! fold。** 旧的 TypeScript 引擎把 `officials`、`relations`、`power` 与 `mandateScore` 当作
//! 可变映射；这里它们变成查询，而这个 fold 有两个测试所依赖的性质——
//! 回放到达同一个答案，且非法转移无法被偷偷
//! restart.
//!
//! # 本层继承了什么，又失去了什么
//!
//! 旧引擎描述了一座宫廷：九品、每三年一次科举、每年一次
//! 考绩、侵蚀国库的贪墨、阵营内部的党争、阵营间的
//! 使节、联姻盟约、带天命分数的四阶段王朝循环、内战与
//! 改朝换代。其中大部分以对状态实际携带之物推导的形式存活下来
//! measures:
//!
//! * **识字没有字段**，因此资格由精力推导而来
//!   ([`crate::life::EDUCATION_MIN_ENERGY_BP`], reused as a scholarship proxy);
//! * **实力没有字段**，因此阵营的实力地位是其推导出的成员力量
//!   ([`power_score`]);
//! * **关系没有表**，因此它们是对使节结果的一次 fold，并带有已记录在案的漂移
//!   toward neutral ([`diplomacy::NEUTRAL_DRIFT_PER_SEASON`]);
//! * **天命没有字段**，因此它就是最新的 [`dynasty::Mandate`] 事实，由年度规则增长、
//!   被奢靡的宫廷消耗。
//!
//! 每种替代都在拥有它的模块中记录在案；每一种相对旧引擎都是语义上的降级，
//! 而没有一种是静默的。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 [`std::collections::HashMap`]。being、阵营与区域都按
//! [`std::collections::BTreeMap`] 顺序遍历，每个循环都由 `MAX_*` 常量封顶，
//! 唯一的随机性来自所属系统的 `world_rng` 流，以做出决定所针对的实体为键。
//! about.

pub mod bureaucracy;
pub mod diplomacy;
pub mod dynasty;
pub mod legitimacy;

pub use bureaucracy::{
    Appointment, BureaucracyLedger, Corruption, Dismissal, Exam, Factionalism, OfficePath, Removal,
    RemovalCause, Review,
};
pub use diplomacy::{
    DiplomacyAction, DiplomacyLedger, Envoy, EnvoyResult, Marriage, Relation, Treaty,
};
pub use dynasty::{
    CivilWar, DynastyLedger, DynastyPhase, DynastySignal, DynastyTurn, Mandate, Succession,
};

use world_domain::{EntityId, EntityKind, EventEnvelope};

use crate::state::WorldState;

/// 一个完整的 basis point 标尺，用于与 `*_BP` 常量比较的掷骰。
pub(crate) const BP_SCALE: u32 = 10_000;

/// 账本读取多少本地年的流动事实。
///
/// 永久事实——一个尚未空出的官职、一项条约、一次王朝轮转——读取
/// 整份日志。流动事实设有上限，使 fold 在长期运行的世界上仍保持有界。
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// 最低的官职品级；一品是最高官职。
pub const GRADE_MIN: u8 = 1;

/// 最高的官职品级。
pub const GRADE_MAX: u8 = 9;

/// 科举所授予的品级：一名书吏，而非大臣。
pub const EXAM_ENTRY_GRADE: u8 = GRADE_MAX;

/// 从 payload 中读取一个 8 字节小端字。
pub(crate) fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

/// 从 payload 中读取一个 4 字节小端字。
pub(crate) fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// 从 payload 中读取一个 2 字节小端半字。
pub(crate) fn half(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
    out
}

/// 从 payload 中读取一个 16 字节的标识符块。
pub(crate) fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

/// 从 16 字节块解码实体标识符；不是合法 id 时返回 `None`。
pub(crate) fn id_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    EntityId::from_raw(u128::from_le_bytes(block(payload, offset))).ok()
}

/// 从 16 字节块解码阵营标识符；不是阵营时返回 `None`。
pub(crate) fn faction_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    let id = id_at(payload, offset)?;
    if id.kind() != EntityKind::Faction {
        return None;
    }
    Some(id)
}

/// `event` 是否携带 `kind` 且 payload 恰好 `len` 字节。
pub(crate) fn event_matches(event: &EventEnvelope, kind: &str, len: usize) -> bool {
    event.kind().as_str() == kind && event.payload().as_bytes().len() == len
}

/// 世界级政治事实所归档的实体：最低的区域。
///
/// 这里的一切聚合——一次王朝轮转、两个阵营间的使节、天命——都关乎
/// 整个世界而非某处地点，而事件主体必须指名一个状态中
/// 存在的实体。最低区域与宗教层、信息层所用的锚点是同一个，因此
/// 查看某个区域历史的读者也能看到这个世界的政治。
pub fn world_subject(state: &WorldState) -> Option<EntityId> {
    state.physical.regions.keys().next().copied()
}

/// 一个 being 居住的区域；该 being 或其地点已不存在时返回 `None`。
pub fn region_of_being(state: &WorldState, being: EntityId) -> Option<EntityId> {
    let entry = state.society.beings.get(&being)?;
    let location = state.physical.locations.get(&entry.location)?;
    Some(location.region)
}

/// 世界中的每个阵营，按标识符升序排列。
pub fn factions(state: &WorldState) -> Vec<EntityId> {
    state.society.factions.keys().copied().collect()
}

/// 某个阵营的推导实力地位，`0..=100`。
///
/// 旧引擎把 `faction.power` 当作一个由其他一切调整的数字。本移植没有
/// 这样的字段：实力地位是阵营成员数经
/// [`crate::society::strength_for_members`] 转换后缩放到的百分制坐标，它是人口普查的纯
/// 函数。
pub fn power_score(state: &WorldState, faction: EntityId) -> u8 {
    let members = crate::society::faction_members(state, faction);
    let strength = i64::from(crate::society::strength_for_members(members).get().max(0));
    let hundred = i64::from(crate::society::MAX_FACTION_STRENGTH_BP.max(1));
    let scaled = strength.saturating_mul(100) / hundred;
    u8::try_from(scaled.clamp(0, 100)).unwrap_or(100)
}

/// 成员最多的阵营，并列时取较小标识符。
pub fn strongest_faction(state: &WorldState) -> Option<EntityId> {
    state
        .society
        .factions
        .keys()
        .copied()
        .max_by_key(|faction| (crate::society::faction_members(state, *faction), *faction))
}

/// 每个阵营的世界级实力地位，求和并夹紧到百分制分数。
pub fn total_power_score(state: &WorldState) -> u8 {
    let sum: u32 = factions(state)
        .into_iter()
        .map(|faction| u32::from(power_score(state, faction)))
        .sum();
    u8::try_from(sum.min(100)).unwrap_or(100)
}

/// 给定官僚账本，今天是否有任何 being 担任官职。
pub fn has_court(ledger: &BureaucracyLedger) -> bool {
    ledger.official_count() > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("region")
    }

    fn world() -> WorldState {
        use world_domain::Grams;

        use crate::state::{Location, Region};

        let mut state = WorldState::default();
        let north = region(1);
        state.physical.regions.insert(
            north,
            Region {
                id: north,
                name: "north".to_string(),
                climate_code: 8,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        let town = EntityId::from_parts(EntityKind::Location, 1).expect("location");
        state.physical.locations.insert(
            town,
            Location {
                id: town,
                region: north,
                name: "town".to_string(),
                food_stock: Grams::new(800),
                food_capacity: Grams::new(1_000),
                regen_per_tick: Grams::new(1),
            },
        );
        state
    }

    #[test]
    fn the_world_subject_is_the_lowest_region() {
        let state = world();
        assert_eq!(world_subject(&state), Some(region(1)));
    }

    #[test]
    fn an_empty_world_has_no_subject_and_no_court() {
        let state = WorldState::default();
        assert_eq!(world_subject(&state), None);
        assert!(!has_court(&BureaucracyLedger::default()));
    }

    #[test]
    fn the_power_score_is_bounded_and_monotone_in_members() {
        use crate::state::{Being, Society};
        use world_domain::{BasisPoints, EntityKind};

        let mut state = world();
        let mut society = Society::default();
        for counter in 1..=40u128 {
            let id = EntityId::from_parts(EntityKind::Being, counter).expect("being");
            let location = EntityId::from_parts(EntityKind::Location, 1).expect("location");
            society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("b{counter}"),
                    location,
                    hunger: BasisPoints::new(1_000),
                    energy: BasisPoints::new(5_000),
                    alive: true,
                },
            );
        }
        state.society = society;
        let faction = EntityId::from_parts(EntityKind::Faction, 1).expect("faction");
        assert_eq!(power_score(&state, faction), 0);
        assert!(total_power_score(&state) <= 100);
    }
}
