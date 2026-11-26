//! 职业与劳动：谁在干什么活。
//!
//! 这个模块**不给 Being 加字段**。JOB-0002 加 `Society.intents` 时已经定过这个做法：
//! 与其改一条被上百处字面量构造的记录，不如把新事实放成一张同位表，缺项即默认值。
//! 于是「人有没有职业」这件事记在 [`Society::roles`] 里，`being` 的记录原样不动，
//! 快照向后兼容的负担也就小一档。
//!
//! 职业不是装饰：
//!
//! - [`crate::systems::production_system`] 只数**有对应手艺**的人当工人，所以「谁都是万用工」
//!   这个旧假设被拿掉了。一条配方要 [`crate::state::Recipe::labour`] 个对行的人，缺一个就少跑一批。
//! - [`crate::systems::occupation_system`] 按本地实况分配职业：有工地就出泥瓦匠，有耕地就出农夫，
//!   有矿脉就出矿工。分配是确定性的：同一份状态永远分出同一张工牌。
//! - [`crate::systems::market_system`] 只给有职业的人发工资。没职业的人不是「失业补贴」的对象，
//!   他们在世界里靠采集与乞讨活着，这一点由 [`crate::systems::consumption_system`] 的旧路径承接。
//!
//! 技能（[`Role::skill_bp`]）只影响分工资时的权重，不影响产量。理由：产量已经有了配方、人力、
//! 库存三道闸，再把技能乘进去会让「为什么这一批少了两成」变成三个变量联立的谜。

use serde::{Deserialize, Serialize};
use world_domain::{BasisPoints, EntityId};

use crate::state::RecipeId;

/// 职业码。
///
/// 编码是状态布局的一部分：已经发出去的号不改，新增职业按下一个未用号追加。
/// `0` 是「没职业」，其余按经济链条从土地排到工地。
#[derive(
    Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct Trade(u8);

impl Trade {
    /// 没职业：不参与生产，也不分工资。
    pub const IDLE: Self = Self(0);
    /// 农夫：种地、收割。
    pub const FARMER: Self = Self(1);
    /// 林工：伐木、烧炭。
    pub const FORESTER: Self = Self(2);
    /// 矿工：挖石料与矿石。
    pub const MINER: Self = Self(3);
    /// 磨坊工：谷物磨成口粮。
    pub const MILLER: Self = Self(4);
    /// 厨工：口粮做成馒头与面条。
    pub const BAKER: Self = Self(5);
    /// 织工：羊毛织成布，布裁成衣。
    pub const WEAVER: Self = Self(6);
    /// 铁匠：炼铁、打工具。
    pub const SMITH: Self = Self(7);
    /// 木匠：木材作家具。
    pub const CARPENTER: Self = Self(8);
    /// 泥瓦匠：盖房子。
    pub const BUILDER: Self = Self(9);
    /// 牧民：放牧、挤奶、剪毛、宰牲（JOB-0103）。
    pub const HERDER: Self = Self(10);
    /// 已用职业号的数量，也是第一个未用号。
    pub const COUNT: u8 = 11;
    /// 全部职业，按码升序。
    pub const ALL: [Self; 11] = [
        Self::IDLE,
        Self::FARMER,
        Self::FORESTER,
        Self::MINER,
        Self::MILLER,
        Self::BAKER,
        Self::WEAVER,
        Self::SMITH,
        Self::CARPENTER,
        Self::BUILDER,
        Self::HERDER,
    ];

    /// 从码构造；不校验范围，越界码由 [`Trade::is_known`] 识别。
    #[must_use]
    pub const fn new(code: u8) -> Self {
        Self(code)
    }

    /// 码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }

    /// 这个码是不是已定义的职业。
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 < Self::COUNT
    }

    /// 是不是有工作的人。
    #[must_use]
    pub const fn is_employed(self) -> bool {
        self.0 != Self::IDLE.0
    }

    /// 稳定的英文标签，用于事件文本与投影。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IDLE => "idle",
            Self::FARMER => "farmer",
            Self::FORESTER => "forester",
            Self::MINER => "miner",
            Self::MILLER => "miller",
            Self::BAKER => "baker",
            Self::WEAVER => "weaver",
            Self::SMITH => "smith",
            Self::CARPENTER => "carpenter",
            Self::BUILDER => "builder",
            Self::HERDER => "herder",
            _ => "unknown",
        }
    }
}

/// 一条职业记录：职业、工作地点、住所、手艺。
///
/// 缺项等于「没职业、没有工作地点、没有住所、技能为零」，所以旧世界不需要补表。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Role {
    /// 职业。
    pub trade: Trade,
    /// 干活的地方（一座已落成的建筑），没上工就是 `None`。
    pub workplace: Option<EntityId>,
    /// 住的地方（一座已落成的建筑），露宿就是 `None`。
    pub home: Option<EntityId>,
    /// 手艺，0 到 10_000。只影响分工资的权重。
    pub skill_bp: BasisPoints,
}

impl Default for Role {
    fn default() -> Self {
        Self {
            trade: Trade::IDLE,
            workplace: None,
            home: None,
            skill_bp: BasisPoints::new(0),
        }
    }
}

/// 一条配方要什么手艺。
///
/// 按 [`RecipeId`] 的码查表，而不是给配方加字段：配方表是内容包编译进来的，
/// 让用户自定义的配方自带手艺要等 JOB-0101 把职业也搬进目录。
#[must_use]
pub fn trade_for_recipe(id: RecipeId) -> Option<Trade> {
    match id.code() {
        0 => Some(Trade::MILLER),
        1 | 2 => Some(Trade::BAKER),
        9 | 10 => Some(Trade::WEAVER),
        11 | 12 => Some(Trade::SMITH),
        13 => Some(Trade::CARPENTER),
        15 => Some(Trade::FORESTER),
        _ => None,
    }
}

/// 一天工作涨多少手艺（基点）。
pub const SKILL_GAIN_PER_DAY: i32 = 200;

/// 分工资时的底薪权重：手艺为零的人也拿这一份（JOB-0120）。
pub const WAGE_BASE_WEIGHT: i64 = 1_000;

/// 涨手艺，封顶满值。
///
/// 一天涨多少读 `rules.skill_gain_per_day_bp`（JOB-0120）：调成零，手艺就再也不涨。
#[must_use]
pub fn gain_skill(current: BasisPoints, rules: &crate::rules::WorldRules) -> BasisPoints {
    let next = i64::from(current.get()) + i64::from(rules.skill_gain_per_day_bp.get());
    let cap = i64::from(BasisPoints::HUNDRED_PERCENT.get());
    BasisPoints::new(i32::try_from(next.min(cap)).unwrap_or(cap as i32))
}

/// 分工资时的权重：人人有一份底薪，手艺再往上加。
///
/// 底薪读 `rules.wage_base_weight`（JOB-0120）：调成零，没手艺的人就分不到工资。
#[must_use]
pub fn wage_weight(skill: BasisPoints, rules: &crate::rules::WorldRules) -> i64 {
    rules.wage_base_weight + i64::from(skill.get().max(0))
}

#[cfg(test)]
mod tests {
    use super::{gain_skill, wage_weight};
    use crate::rules::WorldRules;
    use world_domain::BasisPoints;

    /// 默认规则下的手艺与工资就是旧行为。
    #[test]
    fn the_default_rules_keep_the_old_skill_and_wage_numbers() {
        let rules = WorldRules::default();
        assert_eq!(
            gain_skill(BasisPoints::new(0), &rules),
            BasisPoints::new(200),
            "默认一天涨两百个基点"
        );
        assert_eq!(wage_weight(BasisPoints::new(0), &rules), 1_000);
        assert_eq!(wage_weight(BasisPoints::new(500), &rules), 1_500);
    }

    /// 涨手艺与底薪都听规则：调零，两样都停。
    #[test]
    fn the_labour_rules_decide_whether_skill_and_wages_move() {
        let rules = WorldRules::default();

        let mut frozen = rules;
        frozen.skill_gain_per_day_bp = BasisPoints::new(0);
        assert_eq!(
            gain_skill(BasisPoints::new(300), &frozen),
            BasisPoints::new(300),
            "涨手艺调零，手艺原地不动"
        );
        assert_eq!(
            gain_skill(BasisPoints::new(10_000), &frozen),
            BasisPoints::new(10_000),
            "已经满值的人也不会溢出"
        );

        let mut faster = rules;
        faster.skill_gain_per_day_bp = BasisPoints::new(1_000);
        assert_eq!(
            gain_skill(BasisPoints::new(9_500), &faster),
            BasisPoints::new(10_000),
            "涨得快也要封顶满值"
        );

        let mut unpaid = rules;
        unpaid.wage_base_weight = 0;
        assert_eq!(
            wage_weight(BasisPoints::new(0), &unpaid),
            0,
            "底薪调零，没手艺就分不到"
        );
        assert_eq!(
            wage_weight(BasisPoints::new(500), &unpaid),
            500,
            "底薪调零后只剩手艺那一份"
        );
    }
}
