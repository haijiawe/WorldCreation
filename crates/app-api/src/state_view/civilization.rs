//! 文明层：阶段、已解锁科技、下一项科技以及它卡在哪里。
//!
//! 「下一项科技」这一项值得解释：模拟侧真正决定发现能否发生的判据有两条，人口够不够
//! （[`tech_population_requirement`]）和有没有接触（同址活人 ≥ [`TECH_CONTACT_POPULATION`]）。
//! 只把「下一项是谁」画在面板上没法回答「为什么还没解锁」，所以这里把两条判据各自的结果
//! 和最终的 `blocked_by` 一起交出去。
//!
//! 接触判据是**复刻**而不是调用：`world_sim::systems::technology_system::has_contact` 是私有
//! 函数，读模型只能照同一套规则再算一次（跳过死者、跳过位置不存在的人、按 location 计数、
//! 任一 location 达标即算有接触）。两边若有一天改动，`app-api` 的测试会先炸，不会静默漂移。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EntityId;
use world_sim::society;
use world_sim::society::TECH_CONTACT_POPULATION;
use world_sim::state::WorldState;

/// `blocked_by` 的三种取值。
const BLOCKED_BY_POPULATION: &str = "population";
const BLOCKED_BY_CONTACT: &str = "contact";
const BLOCKED_BY_NONE: &str = "none";

/// 一项已解锁的科技。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TechRow {
    /// 科技的稳定 wire 名（`"fire"`、`"steam_power"`…）。
    pub tech: String,
    /// 在梯子上的位置，等于科技自己的 code。
    pub ordinal: u8,
}

/// 下一项科技，以及它为什么还没解锁。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NextTechRow {
    /// 科技的稳定 wire 名。
    pub tech: String,
    /// 在梯子上的位置。
    pub ordinal: u8,
    /// 发现它需要的人口门槛。
    pub population_requirement: u32,
    /// 当前世界总人口（活着的人，不论在哪）。
    pub population_now: u32,
    /// 是否已有某个 location 满足接触门槛（判据同
    /// `world_sim::systems::technology_system` 的私有 `has_contact`）。
    pub contact_ok: bool,
    /// 卡在哪一条：`"population"`、`"contact"` 或 `"none"`。
    ///
    /// 两条都不满足时报告 `"population"`：模拟侧也是先看人口再看接触，读模型不另立优先级。
    pub blocked_by: String,
}

/// 文明层的完整视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CivilizationView {
    /// 当前阶段的稳定 wire 名（`"band"`…`"empire"`）。
    pub stage: String,
    /// 进入当前阶段时的 tick，十进制字符串。
    pub stage_since_tick: String,
    /// 当前阶段的序号（`0` 起）。
    pub stage_ordinal: u8,
    /// 已解锁科技，按梯子顺序（即 ordinal 升序）。
    pub discovered: Vec<TechRow>,
    /// 下一项待解锁科技；整条梯子都解锁完时为 `null`。
    pub next_tech: Option<NextTechRow>,
    /// 世界总人口（活着的 being）。
    pub population: u32,
}

/// 构造文明层视图。
pub(super) fn build(state: &WorldState) -> CivilizationView {
    let civilization = &state.civilization;
    let population = society::population_total(state);

    // `discovered` 是 `BTreeSet<TechNode>`，其 `Ord` 就是声明序，也就是 ordinal 序。
    let discovered: Vec<TechRow> = civilization
        .discovered
        .iter()
        .map(|tech| TechRow {
            tech: tech.as_str().to_string(),
            ordinal: tech.code(),
        })
        .collect();

    let next_tech = society::next_undiscovered(state).map(|tech| {
        let population_requirement = society::tech_population_requirement(tech);
        let contact_ok = has_contact(state);
        let blocked_by = if population < population_requirement {
            BLOCKED_BY_POPULATION
        } else if contact_ok {
            BLOCKED_BY_NONE
        } else {
            BLOCKED_BY_CONTACT
        };
        NextTechRow {
            tech: tech.as_str().to_string(),
            ordinal: tech.code(),
            population_requirement,
            population_now: population,
            contact_ok,
            blocked_by: blocked_by.to_string(),
        }
    });

    CivilizationView {
        stage: civilization.stage.as_str().to_string(),
        stage_since_tick: civilization.stage_since.to_string(),
        stage_ordinal: civilization.stage.ordinal(),
        discovered,
        next_tech,
        population,
    }
}

/// 是否有某个 location 住着至少 [`TECH_CONTACT_POPULATION`] 个活人。
///
/// 与 `world_sim::systems::technology_system` 的私有 `has_contact` 同一判据：死人不算，
/// 位置已不存在的记录不算（它们不属于任何真实地点），按 location 分开计数。
fn has_contact(state: &WorldState) -> bool {
    let mut crowd: BTreeMap<EntityId, u32> = BTreeMap::new();
    for being in state.society.beings.values() {
        if !being.alive || !state.physical.locations.contains_key(&being.location) {
            continue;
        }
        let count = crowd.entry(being.location).or_insert(0);
        *count = count.saturating_add(1);
    }
    crowd
        .values()
        .any(|count| *count >= TECH_CONTACT_POPULATION)
}
