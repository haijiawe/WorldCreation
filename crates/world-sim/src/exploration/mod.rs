//! 探索层：地下城、任务、海上航线、殖民地与首次接触（CAP-069）。
//!
//! 本模块是 [`crate::systems`] 中两个系统背后的事实层：
//!
//! * [`crate::systems::exploration_system`]（id 33）——野外的地下城，以及派 being 前往的
//!   任务：[`dungeon`] 与 [`quest`]；
//! * [`crate::systems::frontier_system`]（id 34）——遥远边疆：海上航线、外星
//!   殖民地、与另一物种的首次接触，以及寻找它们的远征：
//!   [`frontier`].
//!
//! # 为什么用事实而不是字段
//!
//! [`crate::state::WorldState`] 有带气候的区域和有食物存量的地点。它
//! 没有地方安放地下城、任务板、海图、殖民地和外星种族。那些
//! 全都是*某一天开始存在的东西*，那正是事件日志的用途，因此
//! 它们每一个都变成定长事实，而关于它们的每个问题都变成一次 fold。
//!
//! 后果说得直白：地下城不是你能走进的地点。它是一条记录，
//! 说明某处被发现、被谁发现、看起来多危险。上层可以把它投影
//! 出来；模拟则无法把 being 瞬移进去，因为没有创建任何实体。
//!
//! # 本层继承了哪些，又失去了哪些
//!
//! 旧引擎把 `dungeons[]`、`quests[]`、`routes[]`、`colonies[]`、`alienRaces[]` 与
//! `expeditions[]` 当作可变的、带生成字符串 id 的数组，而它们每一个都以
//! `recordNarrative` 收尾，而不是走事件总线。此处留存下来的是：
//!
//! * **概率与上限**沿用旧数字，以 basis points 计，并以旧名命名
//!   constants ([`DUNGEON_DISCOVER_PROBABILITY_BP`], [`MAX_DUNGEONS`], …);
//! * **每条记录的形状**逐字段留存为 payload 布局，只是
//!   那些不透明的字符串 id 变成由发现之日与主体派生的 `u64`；
//! * **配对关系**：开启事实与其结单事实成对保留（地下城被发现后
//!   被深入；任务被发布后被结单），因此 fold 能区分“被发现后遗忘”
//!   与“被发现并完成”。
//!
//! 没有留存下来的、且不作伪装的：
//!
//! * **名称不在此生成。** 旧引擎从字面量数组里挑中文前缀与后缀。
//!   命名对 beings 是 [`crate::society::compose_name`] 的职责，对其余一切
//!   是内容包的职责；在一个 fold 层里发明第二套命名方案会把
//!   未版本化的文本塞进事件日志。
//! * **难度、安全性、科技等级与态度都是带封闭编码集的小整数**，
//!   而不是旧的自由形式数字，因为读取任意 `number` 的 fold 无法
//!   校验重放。
//! * **没有叙事散文。** 旧引擎为每个事件输出一个标题与一段描述；
//!   这里散文属于叙事旁路（D-NARR-1），只有事实落进
//!   [`crate::state::Narrative`].
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 [`std::collections::HashMap`]。每个集合都是 `BTreeMap`，或是
//! 顺序由显式排序键决定的 `Vec`，每个循环都受 `MAX_*` 常量约束，
//! 唯一的随机性来自所属系统的 `world_rng` 流，按该决策所涉的实体
//! 取键。

pub mod dungeon;
pub mod frontier;
pub mod quest;

pub use dungeon::{Delve, Dungeon, DungeonLedger, DungeonTier};
pub use frontier::{Colony, Contact, Expedition, FrontierLedger, Route, RouteKind, Stance};
pub use quest::{Quest, QuestClose, QuestLedger, QuestOutcome};

/// scale 计数的单位：10,000 为一整个。
pub const BP_SCALE: i32 = 10_000;

/// 出厂历法中一年有多少天，用于给预期分桶。
pub const DEFAULT_DAYS_PER_YEAR: u32 = 90;

/// 每个季节在野外发现一座地下城的几率（旧的
/// `DUNGEON_DISCOVER_PROBABILITY = 0.08`).
pub const DUNGEON_DISCOVER_PROBABILITY_BP: i32 = 800;

/// 旧的世界上限 `MAX_DUNGEONS = 30`。
pub const MAX_DUNGEONS: usize = 30;

/// 每个季节，完成一次深入的英雄还报告一处遗迹的几率
/// （旧的 `GEOGRAPHY_RUIN_PROBABILITY = 0.3`）。
pub const RUIN_REPORT_PROBABILITY_BP: i32 = 3_000;

/// 每月发布一个任务的几率（旧的 `QUEST_POST_PROBABILITY = 0.05`）。
pub const QUEST_POST_PROBABILITY_BP: i32 = 500;

/// 旧的世界上限 `MAX_QUESTS = 50`。
pub const MAX_QUESTS: usize = 50;

/// 一次突破结单一个已指派给该 being 的任务的几率
/// （旧的 `BREAKTHROUGH_COMPLETE_PROBABILITY = 0.2`）。
pub const QUEST_CLOSE_PROBABILITY_BP: i32 = 2_000;

/// 每次事件中，签署条约开辟一条海上航线的几率
/// （旧的 `TREATY_ROUTE_PROBABILITY = 0.4`）。
pub const ROUTE_DISCOVER_PROBABILITY_BP: i32 = 4_000;

/// 旧的世界上限 `MAX_ROUTES = 50`。
pub const MAX_ROUTES: usize = 50;

/// 每年建立一块殖民地的几率（旧的 `COLONY_FOUND_PROBABILITY = 0.04`）。
pub const COLONY_FOUND_PROBABILITY_BP: i32 = 400;

/// 旧的世界上限 `MAX_COLONIES = 20`。
pub const MAX_COLONIES: usize = 20;

/// 每年一支远征出发的几率（旧的 `EXPEDITION_PROBABILITY = 0.05`）。
pub const EXPEDITION_PROBABILITY_BP: i32 = 500;

/// 旧的世界上限 `MAX_EXPEDITIONS = 25`。
pub const MAX_EXPEDITIONS: usize = 25;

/// 每年发生首次接触的几率（旧的 `FIRST_CONTACT_PROBABILITY = 0.03`）。
pub const FIRST_CONTACT_PROBABILITY_BP: i32 = 300;

/// 旧的世界上限 `MAX_ALIEN_RACES = 15`。
pub const MAX_ALIEN_RACES: usize = 15;

/// 一个 tick 内至多可发现这么多座地下城。
pub const MAX_DISCOVERIES_PER_TICK: usize = 1;

/// 一个 tick 内至多可发布这么多任务。
pub const MAX_QUESTS_PER_TICK: usize = 1;

/// 一个 tick 内航线、殖民地、接触与远征各自至多落定这么多。
pub const MAX_FRONTIER_PER_TICK: usize = 1;

/// 地下城评级的最大深度。tier 0 最浅。
pub const MAX_DUNGEON_TIER: u8 = 5;

/// 海上航线评级的最大安全度。安全度 0 最危险。
pub const MAX_ROUTE_SAFETY: u8 = 5;

/// 外星物种科技等级的最高评级。
pub const MAX_TECH_LEVEL: u8 = 5;

/// 一个世界至少要有这么多活着的 being，才会有人去探索。
pub const MIN_BEINGS_TO_EXPLORE: u32 = 2;

/// 一个世界至少要有这么多地点，两地之间的海上航线才说得通。
pub const MIN_LOCATIONS_FOR_ROUTES: u32 = 2;

/// 为已发现之物生成稳定标识符。
///
/// 旧引擎用 `` `dungeon_${generateId()}` ``——不透明，跨重放无法匹配。
/// 这里标识符是发现之日与发现者主体的 fold，因此
/// 同一个世界重放两次会得到同一标识符，而两个不同的日期绝不碰撞。
#[must_use]
pub fn artifact_id(kind: u8, day: u32, subject: EntityId) -> u64 {
    let mut hash = u64::from(kind) << 56;
    hash |= u64::from(day) << 24;
    hash |= (subject.raw() as u64) & 0x00ff_ffff;
    hash
}

/// 给定一天的长度，日计数器累计了多少个整年。
#[must_use]
pub const fn year_of_day(day: u32, days_per_year: u32) -> u32 {
    if days_per_year == 0 {
        return 0;
    }
    day / days_per_year
}

/// 日计数器累计了多少个整季（每年四季）。
#[must_use]
pub const fn season_of_day(day: u32, days_per_year: u32) -> u32 {
    if days_per_year < 4 {
        return 0;
    }
    day / (days_per_year / 4)
}

/// 日计数器累计了多少个整月（每年十二月）。
#[must_use]
pub const fn month_of_day(day: u32, days_per_year: u32) -> u32 {
    if days_per_year < 12 {
        return 0;
    }
    day / (days_per_year / 12)
}

/// 把评级钳制到 `1..=`[`MAX_DUNGEON_TIER`]，并显式拒绝零。
#[must_use]
pub const fn tier_of(rating: u8) -> u8 {
    if rating == 0 {
        return 1;
    }
    if rating > MAX_DUNGEON_TIER {
        return MAX_DUNGEON_TIER;
    }
    rating
}

/// 把评级钳制到 `0..=`[`MAX_ROUTE_SAFETY`]。
#[must_use]
pub const fn safety_of(rating: u8) -> u8 {
    if rating > MAX_ROUTE_SAFETY {
        return MAX_ROUTE_SAFETY;
    }
    rating
}

/// 把评级钳制到 `0..=`[`MAX_TECH_LEVEL`]。
#[must_use]
pub const fn tech_of(rating: u8) -> u8 {
    if rating > MAX_TECH_LEVEL {
        return MAX_TECH_LEVEL;
    }
    rating
}

use world_domain::EntityId;

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EntityKind;

    fn subject() -> EntityId {
        EntityId::from_parts(EntityKind::Region, 3).expect("valid identifier")
    }

    #[test]
    fn identifiers_are_a_pure_function_of_kind_day_and_subject() {
        let id = artifact_id(1, 40, subject());
        assert_eq!(id, artifact_id(1, 40, subject()));
        assert_ne!(id, artifact_id(2, 40, subject()));
        assert_ne!(id, artifact_id(1, 41, subject()));
        assert_ne!(
            id,
            artifact_id(
                1,
                40,
                EntityId::from_parts(EntityKind::Region, 4).expect("valid")
            )
        );
    }

    #[test]
    fn buckets_divide_and_survive_a_zero_day_length() {
        assert_eq!(year_of_day(0, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(year_of_day(89, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(year_of_day(90, DEFAULT_DAYS_PER_YEAR), 1);
        // 每年 90 天即每季 22 天、每月 7 天。
        assert_eq!(season_of_day(0, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(season_of_day(21, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(season_of_day(22, DEFAULT_DAYS_PER_YEAR), 1);
        assert_eq!(season_of_day(67, DEFAULT_DAYS_PER_YEAR), 3);
        assert_eq!(month_of_day(0, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(month_of_day(6, DEFAULT_DAYS_PER_YEAR), 0);
        assert_eq!(month_of_day(7, DEFAULT_DAYS_PER_YEAR), 1);
        assert_eq!(month_of_day(83, DEFAULT_DAYS_PER_YEAR), 11);
        assert_eq!(season_of_day(7, 3), 0);
        assert_eq!(month_of_day(7, 11), 0);
        assert_eq!(year_of_day(7, 0), 0);
        assert_eq!(season_of_day(7, 0), 0);
        assert_eq!(month_of_day(7, 0), 0);
    }

    #[test]
    fn ratings_are_clamped_to_their_closed_ranges() {
        assert_eq!(tier_of(0), 1);
        assert_eq!(tier_of(3), 3);
        assert_eq!(tier_of(200), MAX_DUNGEON_TIER);
        assert_eq!(safety_of(0), 0);
        assert_eq!(safety_of(200), MAX_ROUTE_SAFETY);
        assert_eq!(tech_of(0), 0);
        assert_eq!(tech_of(200), MAX_TECH_LEVEL);
    }
}
