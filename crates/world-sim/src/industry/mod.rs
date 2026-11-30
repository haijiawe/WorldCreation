//! 工业层：作坊、发明，以及它们解锁的 power 级（CAP-046）。
//!
//! 本模块是 [`crate::systems::industry_system`]（id 37）背后的事实层，
//! 替代旧的 `SteamMachineryEngine`。
//!
//! # 旧引擎做了什么
//!
//! 它在 `engineStateStore` 里保留三个可变数组 —— `steamWorkshops`、`steamInventions`
//! 和一个单独的 `steamPowerLevel` —— 按**游戏年**节奏推进：发明掷骰 8%，
//! 作坊扩张 10%，power 升级 4%，*且仅当*
//! `inventions.length >= powerLevel * 3`。两个 event handler 喂给它：一个训练里程碑和
//! 一次建城。
//!
//! # 它没做什么，尽管其文件头怎么写的
//!
//! 该文件的文档注释承诺在世界 event bus 上发 `steam.invention`、`steam.workshop_expanded` 和
//! `steam.power_upgrade`。**其中任何地方都没有 `emit` 调用。**
//! 每个结果都走 `recordNarrative` 去了，所以下游根本不可能
//! 订阅那三个名字 —— 同样的死订阅形状已经咬过这次移植两次
//! （`construction.city_built`、`tech.breakthrough`）。这就是这里的事实 kind 是
//! 新名字而不是被承诺的那些的原因：`industry.workshop_founded`、
//! `industry.workshop_expanded`、`industry.invention` 和 `industry.power_upgrade`。
//!
//! # 这里怎么运作
//!
//! 旧引擎当作状态保存的三样东西，都是*某一天发生的事*，
//! 所以各自变成一个定长事实，对它的每个问题都变成一个 fold：
//!
//! * 一个作坊存在，是因为登记了 `industry.workshop_founded`（[`workshop`]）；
//! * 它更大，是因为登记了 `industry.workshop_expanded`；
//! * 一项发明存在，是因为登记了 `industry.invention`（[`invention`]）；
//! * 世界处于某个 power 级，是因为登记了 `industry.power_upgrade`（[`power`]）。
//!
//! 后果被明说而不是隐藏：
//!
//! * **作坊不是实体。** 什么都送不到它那里，`WorldState::has_entity`
//!   对它一无所知，所以作坊不能是 event 主语 —— 它的事实登记在
//!   它所立的地点上，地点是存在的。
//! * **发明不改变产出。** 旧的 `efficiency` 字段是装饰：没有任何
//!   消费者读过它。它作为事实存活（[`Invention::efficiency_bp`]）以便投影
//!   画出来，而这一层不假装它移动过一克。
//! * **没有名字。** 旧引擎用 `INVENTION_NAME_PARTS_A`/`_B` 拼出中文名。
//!   命名属于内容包和叙事旁路（D-NARR-1）；一个自行发明命名方案的
//!   fold 层会把没有版本的文本写进 event 日志。
//! * **封闭整数集，而不是自由数值。** 旧的 `scale 1..5`、`powerLevel 1..5`、
//!   `powerReq 1..5` 和 `efficiency 20..100` 变成 [`workshop::WorkshopScale`]、
//!   [`power::PowerLevel`] 和一个基点的 efficiency，因为接受任意数字的
//!   解码器无法校验回放。
//!
//! # 闸门，这才是全部要点
//!
//! CAP-046 的验收是"技术阈值、资源约束"，两者都不在这里
//! 发明：
//!
//! * **技术**闸门是 [`crate::society::TechNode::SteamPower`] —— 这条阶梯
//!   kernel already runs (`technology_system`, id 13) has to have discovered it first;
//! * **资源**闸门是地点自己的食物库存和市场：作坊需要一个
//!   有东西可加工的定居点，这由
//!   [`workshop::has_materials`] 决定。
//!
//! 一个从未发现蒸汽的世界因此永远不会建作坊，无论里面站着多少
//! 个 being。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 [`std::collections::HashMap`]。标识符是
//! 由当天和主语得到的 [`crate::exploration::artifact_id`] 输出，所以同一世界的两次回放
//! 到达同一个作坊；每个集合都是 `BTreeMap` 或显式排序的
//! `Vec`；每个循环都被 `MAX_*` 常量限定；唯一的随机性是所属
//! system 的 `world_rng` 流，按地点或按 being 作键。

pub mod invention;
pub mod power;
pub mod workshop;

pub use invention::{Invention, InventionLedger, InventionType};
pub use power::{
    MAX_POWER_LEVEL, MIN_POWER_LEVEL, PowerLedger, PowerLevel, PowerRung, level_of, rung_from_bytes,
};
pub use workshop::{Expansion, Specialty, Workshop, WorkshopLedger, WorkshopScale, has_materials};

use world_domain::EntityId;

/// 尺度基点计入：10,000 就是一整份。
pub const BP_SCALE: i32 = 10_000;

/// 旧世界上限 `MAX_WORKSHOPS = 30`。
pub const MAX_WORKSHOPS: usize = 30;

/// 旧世界上限 `MAX_INVENTIONS = 50`。
pub const MAX_INVENTIONS: usize = 50;

/// 旧的 `INVENTION_PROBABILITY = 0.08`，每年掷一次。
pub const INVENTION_PROBABILITY_BP: i32 = 800;

/// 旧的 `WORKSHOP_EXPAND_PROBABILITY = 0.1`，每年掷一次。
pub const WORKSHOP_EXPAND_PROBABILITY_BP: i32 = 1_000;

/// 旧的 `POWER_UPGRADE_PROBABILITY = 0.04`，每年掷一次。
pub const POWER_UPGRADE_PROBABILITY_BP: i32 = 400;

/// 旧的 `TRAIN_MILESTONE_INVENTION_PROBABILITY = 0.3`。
pub const TRAIN_MILESTONE_INVENTION_PROBABILITY_BP: i32 = 3_000;

/// 旧的 `CITY_BUILT_WORKSHOP_PROBABILITY = 0.5`。
pub const CITY_FOUNDED_WORKSHOP_PROBABILITY_BP: i32 = 5_000;

/// 一级需要多少项发明才能尝试下一级。
///
/// 旧规则是 `inventions.length >= powerLevel * 3`；它作为一次乘法保留，
/// 而不是查表，使两者不会漂移。
#[must_use]
pub const fn inventions_required_for(level: PowerLevel) -> usize {
    (level.code() as usize) * 3
}

/// 一个地点值得建作坊所需的最少活着的 being。
pub const MIN_BEINGS_FOR_WORKSHOP: u32 = 3;

/// 一个地点要建作坊所需至少持有的食物克数。
///
/// 旧引擎完全没有资源闸门 —— 它纯粹凭抛硬币建作坊。
/// 这就是 CAP-046 要求的约束：食物储备空的定居点没有剩余
/// 劳力投进作坊，无论掷骰结果如何。
pub const MIN_FOOD_FOR_WORKSHOP: i64 = 20;

/// 一 tick 内最多可建这么多作坊。
pub const MAX_FOUNDINGS_PER_TICK: usize = 1;

/// 一 tick 内最多可扩张这么多作坊。
pub const MAX_EXPANSIONS_PER_TICK: usize = 1;

/// 一 tick 内最多可登记这么多发明。
pub const MAX_INVENTIONS_PER_TICK: usize = 1;

/// 一 tick 内最多可提升这么多 power 级。
pub const MAX_UPGRADES_PER_TICK: usize = 1;

/// 作坊的标识符类别。
pub const ARTIFACT_WORKSHOP: u8 = 1;

/// 发明的标识符类别。
pub const ARTIFACT_INVENTION: u8 = 2;

/// `day` 在 `location` 上建成的作坊的稳定标识符。
///
/// 旧引擎用 `` `steam_workshop_${generateId()}` `` —— 不透明，因而每次回放
/// 都不同。这是当天和地点的 fold，所以同一世界回放两次
/// 到达同一个作坊，两个不同的日子也永不碰撞。
#[must_use]
pub fn workshop_id(day: u32, location: EntityId) -> u64 {
    crate::exploration::artifact_id(ARTIFACT_WORKSHOP, day, location)
}

/// `inventor` 在 `day` 登记的发明的稳定标识符。
#[must_use]
pub fn invention_id(day: u32, inventor: EntityId) -> u64 {
    crate::exploration::artifact_id(ARTIFACT_INVENTION, day, inventor)
}

/// 从 payload 读一个 2 字节小端半字，过短时返回 `None`。
#[must_use]
pub(crate) fn half_at(payload: &[u8], offset: usize) -> Option<[u8; 2]> {
    let end = offset.checked_add(2)?;
    let slice = payload.get(offset..end)?;
    let mut out = [0u8; 2];
    out.copy_from_slice(slice);
    Some(out)
}

/// 从 payload 读一个 4 字节小端字，过短时返回 `None`。
#[must_use]
pub(crate) fn word4_at(payload: &[u8], offset: usize) -> Option<[u8; 4]> {
    let end = offset.checked_add(4)?;
    let slice = payload.get(offset..end)?;
    let mut out = [0u8; 4];
    out.copy_from_slice(slice);
    Some(out)
}

/// 从 payload 读一个 8 字节小端字，过短时返回 `None`。
#[must_use]
pub(crate) fn word_at(payload: &[u8], offset: usize) -> Option<[u8; 8]> {
    let end = offset.checked_add(8)?;
    let slice = payload.get(offset..end)?;
    let mut out = [0u8; 8];
    out.copy_from_slice(slice);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EntityKind;

    fn location(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("valid identifier")
    }

    #[test]
    fn identifiers_are_a_pure_function_of_the_day_and_the_subject() {
        assert_eq!(workshop_id(40, location(3)), workshop_id(40, location(3)));
        assert_ne!(workshop_id(40, location(3)), workshop_id(41, location(3)));
        assert_ne!(workshop_id(40, location(3)), workshop_id(40, location(4)));
        // 两个类别即使同一天、同一主语也永不碰撞。
        assert_ne!(workshop_id(40, location(3)), invention_id(40, location(3)));
    }

    #[test]
    fn a_rung_needs_three_inventions_per_level() {
        assert_eq!(inventions_required_for(PowerLevel::FIRST), 3);
        assert_eq!(inventions_required_for(PowerLevel::LAST), 15);
    }

    #[test]
    fn short_payloads_are_refused_rather_than_panicking() {
        let empty: &[u8] = &[];
        assert_eq!(half_at(empty, 0), None);
        assert_eq!(word4_at(empty, 0), None);
        assert_eq!(word_at(empty, 0), None);
        // 从长 payload 内部开始读却越过其末尾的读取，同样被拒绝。
        let four = [0u8, 1, 2, 3];
        assert_eq!(half_at(&four, 3), None);
        assert_eq!(word4_at(&four, 1), None);
        assert_eq!(word_at(&four, 0), None);
        assert_eq!(half_at(&four, 0), Some([0, 1]));
        assert_eq!(word4_at(&four, 0), Some([0, 1, 2, 3]));
    }
}
