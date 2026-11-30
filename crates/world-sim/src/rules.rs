//! 世界规则：一局世界自己的那些数字（JOB-0114）。
//!
//! 在这一步之前，ticks_per_day、饥饿速率、进食阈值、税率、一年几天、地块面积、每日采出量、
//! 沙漠降雨、修缮阈值与修缮用料，全都是写死在 Rust 里的常量；内容包里的 rules/material.json
//! 至今没有任何系统读过它。规则搬进 [`WorldRules`] 之后，它们跟着世界状态走：快照自包含、
//! 重放不受用户改内容包影响，而内容包可以在生成世界时给出一套自己的数字——这才是「世界规则是数据」。
//!
//! # 默认值就是旧常量
//!
//! [`WorldRules::default`] 的每个字段都**逐位**等于它取代的那条常量（实现里直接引用那些常量，
//! 不重写字面量）。于是「用默认规则跑出来的世界」与 JOB-0114 之前是同一个世界，行为零变化。
//! 那些常量仍然留在原处，作用只剩一个：作为默认值的来源与文档。
//!
//! # 谁是权威
//!
//! 运行期一律读 state.rules；常量只在造默认值时被读一次。所以内容包覆盖了哪一项，哪个系统就
//! 跟着变，而不是「一半读常量、一半读规则」。

use serde::{Deserialize, Serialize};
use world_domain::{BasisPoints, Grams};

use crate::state::GoodId;

/// 一局世界的数字规则。
///
/// 这不是「调参表」：每一条都被某个系统读，改一条就改那个系统的行为。字段类型跟着语义走
/// ——份额是基点、份量是克、天数是天数，不把单位塞进注释里。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldRules {
    /// 一个本地日有多少 tick（日历时钟的 day_length_ticks 取这个数）。
    pub ticks_per_day: u32,
    /// 每 tick 基础饥饿涨幅，基点。
    pub hunger_per_tick_bp: BasisPoints,
    /// 饿到多少就开始找饭吃，基点。
    pub eat_threshold_bp: BasisPoints,
    /// 吃到多少算饱、停下来，基点。
    pub satiation_bp: BasisPoints,
    /// 一个 tick 最多吃多少克（安全阀，不是饭量）。
    pub max_eat_grams: Grams,
    /// 饿到多少就去觅食或找有粮的地方，基点。
    pub forage_hunger_bp: BasisPoints,
    /// 饿到多少才肯为吃饭挪窝，基点。
    pub move_hunger_bp: BasisPoints,
    /// 市场默认税率，基点。
    pub default_tax_bp: BasisPoints,
    /// 一个本地年有多少天。
    pub days_per_year: u32,
    /// 一块乡野地块的面积份额，基点。
    pub countryside_parcel_bp: u32,
    /// 各货种一个工人一天的采出量（库存单位）。
    pub extraction_daily_yield: ExtractionYields,
    /// 一块地最多同时容纳多少工人。
    pub extraction_max_workers: u32,
    /// 沙漠气候的降雨供给，基点。
    pub desert_rain_bp: BasisPoints,
    /// 完好度低于这个值就该修了，基点。
    pub repair_threshold_bp: BasisPoints,
    /// 把一栋建筑从零修回完好要花掉造价的多少，基点。
    pub repair_share_bp: BasisPoints,
    /// 一个地点至少要有几个育龄居民才可能生育（JOB-0120）。
    pub breeding_residents: u32,
    /// 育龄下限，岁（JOB-0120）。
    ///
    /// 存年不存天：天数由 `days_per_year` 现算，于是「一年几天」改了，育龄窗口跟着走，
    /// 不会出现「育龄是四十年前那套日历的天数」这种错位。
    pub fertile_from_years: u32,
    /// 育龄上限，岁（JOB-0120）。育龄是 [下限, 上限) 这个左闭右开区间。
    pub fertile_to_years: u32,
    /// 分工时的职业权重（JOB-0120）。
    pub occupation: OccupationRules,
    /// 分工资的底薪权重（JOB-0120）：手艺为零的人拿这一份。
    pub wage_base_weight: i64,
    /// 干一天活涨多少手艺，基点（JOB-0120）。
    pub skill_gain_per_day_bp: BasisPoints,
    /// 贸易每过一跳损耗的份额，基点（JOB-0120）。
    pub trade_loss_per_hop_bp: BasisPoints,
    /// 贸易每过一跳抽成的份额，基点（JOB-0120）。
    pub trade_levy_per_hop_bp: BasisPoints,
    /// 跨区域路线额外加的最多跳数（JOB-0120）。
    ///
    /// 一条路线最多 `1 + trade_max_extra_hops` 跳：同区域算一跳，跨区域再按两地网格距离加。
    /// 所以「最多几跳」不是独立的一只旋钮，它是这个数的派生量。
    pub trade_max_extra_hops: u32,
    /// 人口压力到这一步就开始迁徙，基点（JOB-0120）。
    pub migration_pressure_bp: BasisPoints,
    /// 目的地要比原地富多少倍才值得搬（JOB-0120）。
    ///
    /// 整数倍数，最小 1：为 1 时「一样富」也算值得，正是这套规则原本要避免的来回搬家。
    pub migration_min_gain: i64,
    /// 一个区域送走一批人之后，多少天内不许原路送回，天（JOB-0120）。
    pub migration_return_cooldown_days: u64,
    /// 一次迁徙最少走几个人（JOB-0120）。
    pub migration_min_beings: u32,
    /// 一次迁徙最多走几个人（JOB-0120）。
    pub migration_max_beings: u32,
    /// 官员一年起意贪污的概率，基点（JOB-0120）。
    pub corruption_probability_bp: BasisPoints,
    /// 一次贪污被查获的概率，基点（JOB-0120）。
    pub corruption_caught_bp: BasisPoints,
    /// 一次贪污最少拿多少文（JOB-0120）。
    pub corruption_min_amount: i64,
    /// 一次贪污最多拿多少文（JOB-0120）。
    pub corruption_max_amount: i64,
    /// 每 tick 最多写几笔贪污（JOB-0120）。
    pub max_corruption_per_tick: u32,
    /// 饿到这一步才赈济，基点（JOB-0120）。
    pub relief_hunger_bp: BasisPoints,
    /// 钱包低于这个数才算「买不起饭」，文（JOB-0120）。
    pub relief_purse_floor: i64,
    /// 一次赈济发多少文（JOB-0120）。
    pub relief_grant: i64,
    /// 一天最多拿出国库的多少来赈济，基点（JOB-0120）。
    pub relief_budget_bp: BasisPoints,
    /// 牧场载畜量的分母：每这么多份额养一头（JOB-0120）。
    pub herd_capacity_divisor: u32,
    /// 开一群时先放几头（JOB-0120）。
    pub herd_start_head: u32,
    /// 开群时每头扣多少克口粮垫底（JOB-0120）。
    pub herd_found_feed_grams: i64,
    /// 开群时的体况，基点（JOB-0120）。
    pub herd_start_condition_bp: BasisPoints,
    /// 文明法：婚姻与继承的可配参数（R47）。
    ///
    /// 追加在末尾，和前面那些字段一样跟着世界状态走；`Default` 逐位等于 R27 的常量，
    /// 所以默认世界的行为与 R47 之前完全一致。
    pub civil: CivilLaw,
}

/// 旧常量里有几个是 `i64`，而基点只收 `i32`；这里收窄一次。
///
/// 默认值全在几百几千的量级，越界不可能发生；真越界就按满值处理，绝不静默回绕。
fn narrow(value: i64) -> BasisPoints {
    BasisPoints::new(i32::try_from(value).unwrap_or(i32::MAX))
}

impl Default for WorldRules {
    /// 全部取 JOB-0114 之前的常量值：默认规则的世界与旧世界逐位相同。
    fn default() -> Self {
        Self {
            ticks_per_day: crate::state::DEFAULT_DAY_LENGTH_TICKS,
            hunger_per_tick_bp: crate::systems::needs_system::HUNGER_PER_TICK,
            eat_threshold_bp: crate::economy::EAT_THRESHOLD,
            satiation_bp: crate::economy::SATIATED,
            max_eat_grams: crate::economy::MAX_EAT_GRAMS,
            forage_hunger_bp: crate::cognition::HUNGER_FORAGE_THRESHOLD,
            move_hunger_bp: crate::systems::movement_system::HUNGER_MOVE_THRESHOLD,
            default_tax_bp: crate::economy::DEFAULT_TAX_BP,
            days_per_year: crate::aging::DAYS_PER_YEAR,
            countryside_parcel_bp: crate::systems::land_system::COUNTRYSIDE_PARCEL_BP,
            extraction_daily_yield: ExtractionYields::default(),
            extraction_max_workers: crate::systems::extraction_system::MAX_WORKERS,
            desert_rain_bp: crate::systems::farming_system::DESERT_RAIN_BP,
            repair_threshold_bp: BasisPoints::new(crate::material::REPAIR_THRESHOLD_BP),
            repair_share_bp: crate::material::REPAIR_SHARE_BP,
            breeding_residents: crate::systems::population_system::BREEDING_RESIDENTS,
            fertile_from_years: crate::aging::FERTILE_FROM_YEARS,
            fertile_to_years: crate::aging::FERTILE_TO_YEARS,
            occupation: OccupationRules::default(),
            wage_base_weight: crate::labour::WAGE_BASE_WEIGHT,
            skill_gain_per_day_bp: BasisPoints::new(crate::labour::SKILL_GAIN_PER_DAY),
            trade_loss_per_hop_bp: narrow(crate::systems::trade_system::LOSS_PER_HOP_BP),
            trade_levy_per_hop_bp: narrow(crate::systems::trade_system::LEVY_PER_HOP_BP),
            trade_max_extra_hops: crate::systems::trade_system::MAX_EXTRA_HOPS,
            migration_pressure_bp: BasisPoints::new(crate::nature::race::MIGRATION_PRESSURE_BP),
            migration_min_gain: crate::nature::race::MIGRATION_MIN_GAIN,
            migration_return_cooldown_days: crate::nature::race::MIGRATION_RETURN_COOLDOWN_DAYS,
            migration_min_beings: crate::nature::race::MIGRATION_MIN_BEINGS,
            migration_max_beings: crate::nature::race::MIGRATION_MAX_BEINGS,
            corruption_probability_bp: narrow(
                crate::politics::bureaucracy::CORRUPTION_PROBABILITY_BP,
            ),
            corruption_caught_bp: narrow(crate::politics::bureaucracy::CORRUPTION_CAUGHT_BP),
            corruption_min_amount: crate::politics::bureaucracy::CORRUPTION_MIN_AMOUNT,
            corruption_max_amount: crate::politics::bureaucracy::CORRUPTION_MAX_AMOUNT,
            max_corruption_per_tick: crate::politics::bureaucracy::MAX_CORRUPTION_PER_TICK as u32,
            relief_hunger_bp: crate::systems::relief_system::RELIEF_HUNGER_BP,
            relief_purse_floor: crate::systems::relief_system::RELIEF_PURSE_FLOOR,
            relief_grant: crate::systems::relief_system::RELIEF_GRANT,
            relief_budget_bp: narrow(crate::systems::relief_system::RELIEF_BUDGET_BP),
            herd_capacity_divisor: crate::material::HERD_CAPACITY_DIVISOR,
            herd_start_head: crate::material::HERD_START_HEAD,
            herd_found_feed_grams: crate::material::HERD_FOUND_FEED_GRAMS,
            herd_start_condition_bp: BasisPoints::new(crate::material::HERD_START_CONDITION_BP),
            civil: CivilLaw::default(),
        }
    }
}

/// 继承顺序的第一层：谁先拿遗产（R47）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InheritanceRule {
    /// 有效配偶独占；没有配偶才给子女。这是 R27 的默认顺序。
    #[default]
    SpouseFirst = 0,
    /// 子女优先；没有子女才给配偶。
    ChildrenFirst = 1,
    /// 配偶与子女同层，一起平分。
    EqualSplit = 2,
}

impl InheritanceRule {
    /// 线编码，写进命令载荷与快照。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 从线编码还原；未知编码返回 `None`，绝不猜成默认值。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::SpouseFirst),
            1 => Some(Self::ChildrenFirst),
            2 => Some(Self::EqualSplit),
            _ => None,
        }
    }

    /// 可读名，只用于 CLI 与 UI 投影；不参与哈希，也不进命令载荷。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::SpouseFirst => "spouse_first",
            Self::ChildrenFirst => "children_first",
            Self::EqualSplit => "equal_split",
        }
    }
}

/// 文明法：一局世界的婚姻与继承制度（R47）。
///
/// 这七个数原来全是 `world-sim/src/family.rs` 里的常量与分支。搬进规则之后，
/// 同一份代码可以跑「早婚社会」也可以跑「征遗产税、子女优先」的社会，
/// 而每一次改动都留一条 `civil_law.changed` 事实。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CivilLaw {
    /// 成年年龄：婚姻与监护的门槛，岁。
    pub adult_from_years: u32,
    /// 婚配允许的最大年龄差，岁。
    pub spouse_max_age_gap: u32,
    /// 每个日界最多新结的婚姻数。
    pub max_marriages_per_day: u32,
    /// 男性可婚年龄上限，岁（含）。
    pub marry_to_years_male: u32,
    /// 女性可婚年龄上限，岁（含）。
    pub marry_to_years_female: u32,
    /// 遗产税率，基点；零表示不征。
    pub inheritance_tax_bp: BasisPoints,
    /// 继承顺序的第一层。
    pub inheritance_rule: InheritanceRule,
}

/// 一条文明法被拒绝的理由：哪个字段、写进来的是多少。
///
/// 只带 `&'static str` 与 `i64`，不进快照、不进事件载荷——拒绝事件里用的是
/// 模拟侧的固定文案 + 字段名。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilLawDefect {
    /// 字段名，与 [`CivilLaw`] 的字段拼写一致。
    pub field: &'static str,
    /// 被拒绝的值。
    pub value: i64,
}

impl CivilLaw {
    /// 成年年龄下限，岁。
    pub const MIN_ADULT_YEARS: u32 = 14;
    /// 成年年龄上限，岁。
    pub const MAX_ADULT_YEARS: u32 = 30;
    /// 婚配年龄差上限，岁。
    pub const MAX_AGE_GAP_YEARS: u32 = 40;
    /// 每日婚配数下限。
    pub const MIN_MARRIAGES_PER_DAY: u32 = 1;
    /// 每日婚配数上限。
    pub const MAX_MARRIAGES_PER_DAY: u32 = 256;
    /// 男女可婚年龄上限的最大值，岁。
    pub const MAX_MARRIAGE_CEILING_YEARS: u32 = 99;

    /// 整套法律是否自洽；不自洽时返回第一个越界字段。
    ///
    /// 顺序固定：先逐字段的绝对范围，再跨字段的自洽（可婚上限不得低于成年年龄）。
    /// 顺序固定是为了让「同一个非法输入永远报同一个字段」。
    pub fn validate(self) -> Result<(), CivilLawDefect> {
        if !(Self::MIN_ADULT_YEARS..=Self::MAX_ADULT_YEARS).contains(&self.adult_from_years) {
            return Err(CivilLawDefect {
                field: "adult_from_years",
                value: i64::from(self.adult_from_years),
            });
        }
        if self.spouse_max_age_gap > Self::MAX_AGE_GAP_YEARS {
            return Err(CivilLawDefect {
                field: "spouse_max_age_gap",
                value: i64::from(self.spouse_max_age_gap),
            });
        }
        if !(Self::MIN_MARRIAGES_PER_DAY..=Self::MAX_MARRIAGES_PER_DAY)
            .contains(&self.max_marriages_per_day)
        {
            return Err(CivilLawDefect {
                field: "max_marriages_per_day",
                value: i64::from(self.max_marriages_per_day),
            });
        }
        for (field, value) in [
            ("marry_to_years_male", self.marry_to_years_male),
            ("marry_to_years_female", self.marry_to_years_female),
        ] {
            if value > Self::MAX_MARRIAGE_CEILING_YEARS {
                return Err(CivilLawDefect {
                    field,
                    value: i64::from(value),
                });
            }
            if value < self.adult_from_years {
                return Err(CivilLawDefect {
                    field,
                    value: i64::from(value),
                });
            }
        }
        let tax = self.inheritance_tax_bp.get();
        if !(0..=10_000).contains(&tax) {
            return Err(CivilLawDefect {
                field: "inheritance_tax_bp",
                value: i64::from(tax),
            });
        }
        Ok(())
    }
}

impl Default for CivilLaw {
    /// 逐位等于 R27 的常量：默认法律跑出来的世界与 R46 相同。
    fn default() -> Self {
        Self {
            adult_from_years: crate::family::ADULT_FROM_YEARS,
            spouse_max_age_gap: crate::family::MAX_SPOUSE_AGE_GAP,
            max_marriages_per_day: crate::family::MAX_MARRIAGES_PER_DAY as u32,
            marry_to_years_male: crate::family::MARRY_TO_YEARS_MALE,
            marry_to_years_female: crate::family::MARRY_TO_YEARS_FEMALE,
            inheritance_tax_bp: BasisPoints::ZERO,
            inheritance_rule: InheritanceRule::SpouseFirst,
        }
    }
}

/// 各货种一个工人一天的采出量，库存单位。
///
/// 表本身仍由 [`crate::systems::extraction_system::daily_yield`] 给出（那里记着每一个数字是
/// 怎么从真实体力劳动折算出来的），这里只是把它摊成字段，好让内容包逐项覆盖。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractionYields {
    /// 木材，料。
    pub timber: i64,
    /// 石料，料。
    pub stone: i64,
    /// 矿石，料。
    pub ore: i64,
    /// 黏土，料。
    pub clay: i64,
    /// 秆草，料。
    pub thatch: i64,
    /// 鱼，份。
    pub fish: i64,
}

impl ExtractionYields {
    /// 某种货一个工人一天的采出量；不在采掘表里的货是零。
    #[must_use]
    pub const fn for_good(&self, good: GoodId) -> i64 {
        match good {
            GoodId::TIMBER => self.timber,
            GoodId::STONE => self.stone,
            GoodId::ORE => self.ore,
            GoodId::CLAY => self.clay,
            GoodId::THATCH => self.thatch,
            GoodId::FISH => self.fish,
            _ => 0,
        }
    }
}

impl Default for ExtractionYields {
    /// 逐项取 [`crate::systems::extraction_system::daily_yield`] 的默认表。
    fn default() -> Self {
        use crate::systems::extraction_system::daily_yield;
        Self {
            timber: daily_yield(GoodId::TIMBER),
            stone: daily_yield(GoodId::STONE),
            ore: daily_yield(GoodId::ORE),
            clay: daily_yield(GoodId::CLAY),
            thatch: daily_yield(GoodId::THATCH),
            fish: daily_yield(GoodId::FISH),
        }
    }
}

/// 分工时的职业权重表（JOB-0120）。
///
/// 前五项是「本地有这类地，就多给几个名额」的基数与增量：农夫的基数是保底的（采集也算
/// 农活），其余四种要有对应的地块才给名额。后五项是手艺人：名额跟着**摊子有多大**走，
/// 见 [`HandsRule`]。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OccupationRules {
    /// 农夫的保底权重（不计耕地）。
    pub farmer_base: u32,
    /// 有牧场时牧民的保底权重。
    pub herder_base: u32,
    /// 有林地时林夫的保底权重。
    pub forester_base: u32,
    /// 有矿地时矿工的保底权重。
    pub miner_base: u32,
    /// 有没完工的工地时泥瓦匠的权重。
    pub builder_base: u32,
    /// 磨坊工。
    pub miller: HandsRule,
    /// 厨工。
    pub baker: HandsRule,
    /// 织工。
    pub weaver: HandsRule,
    /// 铁匠。
    pub smith: HandsRule,
    /// 木匠。
    pub carpenter: HandsRule,
}

impl Default for OccupationRules {
    /// 逐项取 [`crate::systems::occupation_system`] 里的权重常量：默认规则分出的工牌
    /// 与 JOB-0120 之前一模一样。
    fn default() -> Self {
        use crate::systems::occupation_system as occ;
        Self {
            farmer_base: occ::FARMER_BASE,
            herder_base: occ::HERDER_BASE,
            forester_base: occ::FORESTER_BASE,
            miner_base: occ::MINER_BASE,
            builder_base: occ::BUILDER_BASE,
            miller: HandsRule {
                lot_grams: occ::MILLER_LOT_GRAMS,
                most: occ::MILLER_MOST,
            },
            baker: HandsRule {
                lot_grams: occ::BAKER_LOT_GRAMS,
                most: occ::BAKER_MOST,
            },
            weaver: HandsRule {
                lot_grams: occ::WEAVER_LOT_GRAMS,
                most: occ::WEAVER_MOST,
            },
            smith: HandsRule {
                lot_grams: occ::SMITH_LOT_GRAMS,
                most: occ::SMITH_MOST,
            },
            carpenter: HandsRule {
                lot_grams: occ::CARPENTER_LOT_GRAMS,
                most: occ::CARPENTER_MOST,
            },
        }
    }
}

/// 一种手艺人的名额怎么算（JOB-0120）。
///
/// 库存为零就没有名额；每 `lot_grams` 克原料加一个名额，最多 `most` 个。两个数都是规则，
/// 所以「粮仓堆到多少才值得再添一个磨坊工」是可配的。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandsRule {
    /// 一份活要多少克原料。
    pub lot_grams: i64,
    /// 最多几个名额（不含那一个「有一份活就算一个人」的底数，见
    /// [`crate::systems::occupation_system::plan_trades`] 的换算）。
    pub most: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 默认值必须逐位等于它取代的那些常量：这是「行为零变化」的凭据。
    #[test]
    fn defaults_are_bit_for_bit_the_old_constants() {
        let rules = WorldRules::default();
        assert_eq!(rules.ticks_per_day, 24);
        assert_eq!(
            rules.hunger_per_tick_bp,
            crate::systems::needs_system::HUNGER_PER_TICK
        );
        assert_eq!(rules.eat_threshold_bp, crate::economy::EAT_THRESHOLD);
        assert_eq!(rules.satiation_bp, crate::economy::SATIATED);
        assert_eq!(rules.max_eat_grams, crate::economy::MAX_EAT_GRAMS);
        assert_eq!(
            rules.forage_hunger_bp,
            crate::cognition::HUNGER_FORAGE_THRESHOLD
        );
        assert_eq!(
            rules.move_hunger_bp,
            crate::systems::movement_system::HUNGER_MOVE_THRESHOLD
        );
        assert_eq!(rules.default_tax_bp, crate::economy::DEFAULT_TAX_BP);
        assert_eq!(rules.days_per_year, crate::aging::DAYS_PER_YEAR);
        assert_eq!(
            rules.countryside_parcel_bp,
            crate::systems::land_system::COUNTRYSIDE_PARCEL_BP
        );
        assert_eq!(rules.extraction_max_workers, 20);
        assert_eq!(
            rules.desert_rain_bp,
            crate::systems::farming_system::DESERT_RAIN_BP
        );
        assert_eq!(
            rules.repair_threshold_bp.get(),
            crate::material::REPAIR_THRESHOLD_BP
        );
        assert_eq!(rules.repair_share_bp, crate::material::REPAIR_SHARE_BP);
        assert_eq!(
            rules.breeding_residents,
            crate::systems::population_system::BREEDING_RESIDENTS
        );
        assert_eq!(rules.fertile_from_years, crate::aging::FERTILE_FROM_YEARS);
        assert_eq!(rules.fertile_to_years, crate::aging::FERTILE_TO_YEARS);
        assert_eq!(rules.wage_base_weight, crate::labour::WAGE_BASE_WEIGHT);
        assert_eq!(
            rules.skill_gain_per_day_bp.get(),
            crate::labour::SKILL_GAIN_PER_DAY
        );
        assert_eq!(
            i64::from(rules.trade_loss_per_hop_bp.get()),
            crate::systems::trade_system::LOSS_PER_HOP_BP
        );
        assert_eq!(
            i64::from(rules.trade_levy_per_hop_bp.get()),
            crate::systems::trade_system::LEVY_PER_HOP_BP
        );
        assert_eq!(
            rules.trade_max_extra_hops,
            crate::systems::trade_system::MAX_EXTRA_HOPS
        );
        assert_eq!(
            rules.migration_pressure_bp.get(),
            crate::nature::race::MIGRATION_PRESSURE_BP
        );
        assert_eq!(
            rules.migration_min_gain,
            crate::nature::race::MIGRATION_MIN_GAIN
        );
        assert_eq!(
            rules.migration_return_cooldown_days,
            crate::nature::race::MIGRATION_RETURN_COOLDOWN_DAYS
        );
        assert_eq!(
            rules.migration_min_beings,
            crate::nature::race::MIGRATION_MIN_BEINGS
        );
        assert_eq!(
            rules.migration_max_beings,
            crate::nature::race::MIGRATION_MAX_BEINGS
        );
        assert_eq!(
            i64::from(rules.corruption_probability_bp.get()),
            crate::politics::bureaucracy::CORRUPTION_PROBABILITY_BP
        );
        assert_eq!(
            i64::from(rules.corruption_caught_bp.get()),
            crate::politics::bureaucracy::CORRUPTION_CAUGHT_BP
        );
        assert_eq!(
            rules.corruption_min_amount,
            crate::politics::bureaucracy::CORRUPTION_MIN_AMOUNT
        );
        assert_eq!(
            rules.corruption_max_amount,
            crate::politics::bureaucracy::CORRUPTION_MAX_AMOUNT
        );
        assert_eq!(
            rules.max_corruption_per_tick,
            crate::politics::bureaucracy::MAX_CORRUPTION_PER_TICK as u32
        );
        assert_eq!(
            rules.relief_hunger_bp,
            crate::systems::relief_system::RELIEF_HUNGER_BP
        );
        assert_eq!(
            rules.relief_purse_floor,
            crate::systems::relief_system::RELIEF_PURSE_FLOOR
        );
        assert_eq!(
            rules.relief_grant,
            crate::systems::relief_system::RELIEF_GRANT
        );
        assert_eq!(
            i64::from(rules.relief_budget_bp.get()),
            crate::systems::relief_system::RELIEF_BUDGET_BP
        );
        assert_eq!(
            rules.herd_capacity_divisor,
            crate::material::HERD_CAPACITY_DIVISOR
        );
        assert_eq!(rules.herd_start_head, crate::material::HERD_START_HEAD);
        assert_eq!(
            rules.herd_found_feed_grams,
            crate::material::HERD_FOUND_FEED_GRAMS
        );
        assert_eq!(
            rules.herd_start_condition_bp.get(),
            crate::material::HERD_START_CONDITION_BP
        );
        let occ = rules.occupation;
        use crate::systems::occupation_system as occ_consts;
        assert_eq!(occ.farmer_base, occ_consts::FARMER_BASE);
        assert_eq!(occ.herder_base, occ_consts::HERDER_BASE);
        assert_eq!(occ.forester_base, occ_consts::FORESTER_BASE);
        assert_eq!(occ.miner_base, occ_consts::MINER_BASE);
        assert_eq!(occ.builder_base, occ_consts::BUILDER_BASE);
        assert_eq!(occ.miller.lot_grams, occ_consts::MILLER_LOT_GRAMS);
        assert_eq!(occ.miller.most, occ_consts::MILLER_MOST);
        assert_eq!(occ.baker.lot_grams, occ_consts::BAKER_LOT_GRAMS);
        assert_eq!(occ.baker.most, occ_consts::BAKER_MOST);
        assert_eq!(occ.weaver.lot_grams, occ_consts::WEAVER_LOT_GRAMS);
        assert_eq!(occ.weaver.most, occ_consts::WEAVER_MOST);
        assert_eq!(occ.smith.lot_grams, occ_consts::SMITH_LOT_GRAMS);
        assert_eq!(occ.smith.most, occ_consts::SMITH_MOST);
        assert_eq!(occ.carpenter.lot_grams, occ_consts::CARPENTER_LOT_GRAMS);
        assert_eq!(occ.carpenter.most, occ_consts::CARPENTER_MOST);

        let civil = rules.civil;
        assert_eq!(civil.adult_from_years, crate::family::ADULT_FROM_YEARS);
        assert_eq!(civil.spouse_max_age_gap, crate::family::MAX_SPOUSE_AGE_GAP);
        assert_eq!(
            civil.max_marriages_per_day,
            crate::family::MAX_MARRIAGES_PER_DAY as u32
        );
        assert_eq!(
            civil.marry_to_years_male,
            crate::family::MARRY_TO_YEARS_MALE
        );
        assert_eq!(
            civil.marry_to_years_female,
            crate::family::MARRY_TO_YEARS_FEMALE
        );
        assert_eq!(civil.inheritance_tax_bp, BasisPoints::ZERO);
        assert_eq!(civil.inheritance_rule, InheritanceRule::SpouseFirst);
    }

    /// 七条边界各拒绝一次，合法值放行：拒绝顺序固定，所以字段名可断言。
    #[test]
    fn the_civil_law_validates_every_field() {
        let law = CivilLaw::default();
        assert_eq!(law.validate(), Ok(()));

        let too_young = CivilLaw {
            adult_from_years: 13,
            ..law
        };
        assert_eq!(too_young.validate().unwrap_err().field, "adult_from_years");

        let too_old = CivilLaw {
            adult_from_years: 31,
            ..law
        };
        assert_eq!(too_old.validate().unwrap_err().field, "adult_from_years");

        let wide_gap = CivilLaw {
            spouse_max_age_gap: 41,
            ..law
        };
        assert_eq!(wide_gap.validate().unwrap_err().field, "spouse_max_age_gap");

        let no_marriage = CivilLaw {
            max_marriages_per_day: 0,
            ..law
        };
        assert_eq!(
            no_marriage.validate().unwrap_err().field,
            "max_marriages_per_day"
        );

        let old_men = CivilLaw {
            marry_to_years_male: 100,
            ..law
        };
        assert_eq!(old_men.validate().unwrap_err().field, "marry_to_years_male");

        let early_women = CivilLaw {
            marry_to_years_female: 17,
            ..law
        };
        assert_eq!(
            early_women.validate().unwrap_err().field,
            "marry_to_years_female"
        );

        let heavy_tax = CivilLaw {
            inheritance_tax_bp: BasisPoints::new(10_001),
            ..law
        };
        assert_eq!(
            heavy_tax.validate().unwrap_err().field,
            "inheritance_tax_bp"
        );
    }

    /// 规则编号封闭：0/1/2 可往返，别的编号一律拒绝而不是退化成默认值。
    #[test]
    fn inheritance_rules_round_trip_by_code() {
        for rule in [
            InheritanceRule::SpouseFirst,
            InheritanceRule::ChildrenFirst,
            InheritanceRule::EqualSplit,
        ] {
            assert_eq!(InheritanceRule::from_code(rule.code()), Some(rule));
        }
        assert_eq!(InheritanceRule::from_code(3), None);
        assert_eq!(InheritanceRule::from_code(255), None);
    }

    /// 字面量也必须对得上：常量被改掉时这条会先红，而不是等世界跑歪。
    #[test]
    fn defaults_match_the_documented_numbers() {
        let rules = WorldRules::default();
        assert_eq!(rules.hunger_per_tick_bp.get(), 5);
        assert_eq!(rules.eat_threshold_bp.get(), 2_000);
        assert_eq!(rules.satiation_bp.get(), 500);
        assert_eq!(rules.max_eat_grams.get(), 1);
        assert_eq!(rules.forage_hunger_bp.get(), 8_000);
        assert_eq!(rules.move_hunger_bp.get(), 2_000);
        assert_eq!(rules.default_tax_bp.get(), 500);
        assert_eq!(rules.days_per_year, 365);
        assert_eq!(rules.countryside_parcel_bp, 2_000);
        assert_eq!(rules.desert_rain_bp.get(), 3_000);
        assert_eq!(rules.repair_threshold_bp.get(), 7_000);
        assert_eq!(rules.repair_share_bp.get(), 3_000);
        let yields = rules.extraction_daily_yield;
        assert_eq!((yields.timber, yields.stone, yields.ore), (7, 10, 5));
        assert_eq!((yields.clay, yields.thatch, yields.fish), (8, 6, 3));
        // JOB-0120 的八族，字面量同样钉住。
        assert_eq!(
            (rules.breeding_residents, rules.fertile_from_years),
            (2, 16)
        );
        assert_eq!(rules.fertile_to_years, 50);
        let occ = rules.occupation;
        assert_eq!(
            (
                occ.farmer_base,
                occ.herder_base,
                occ.forester_base,
                occ.miner_base,
                occ.builder_base
            ),
            (3, 2, 2, 2, 2)
        );
        assert_eq!((occ.miller.lot_grams, occ.miller.most), (500, 5));
        assert_eq!((occ.baker.lot_grams, occ.baker.most), (500, 4));
        assert_eq!((occ.weaver.lot_grams, occ.weaver.most), (300, 3));
        assert_eq!((occ.smith.lot_grams, occ.smith.most), (300, 3));
        assert_eq!((occ.carpenter.lot_grams, occ.carpenter.most), (500, 3));
        assert_eq!(rules.wage_base_weight, 1_000);
        assert_eq!(rules.skill_gain_per_day_bp.get(), 200);
        assert_eq!(rules.trade_loss_per_hop_bp.get(), 400);
        assert_eq!(rules.trade_levy_per_hop_bp.get(), 200);
        assert_eq!(rules.trade_max_extra_hops, 3);
        assert_eq!(rules.migration_pressure_bp.get(), 4_000);
        assert_eq!(rules.migration_min_gain, 2);
        assert_eq!(rules.migration_return_cooldown_days, 4);
        assert_eq!(
            (rules.migration_min_beings, rules.migration_max_beings),
            (10, 100)
        );
        assert_eq!(rules.corruption_probability_bp.get(), 3_000);
        assert_eq!(rules.corruption_caught_bp.get(), 1_000);
        assert_eq!(
            (rules.corruption_min_amount, rules.corruption_max_amount),
            (10, 50)
        );
        assert_eq!(rules.max_corruption_per_tick, 2);
        assert_eq!(rules.relief_hunger_bp.get(), 6_000);
        assert_eq!(rules.relief_purse_floor, 30);
        assert_eq!(rules.relief_grant, 20);
        assert_eq!(rules.relief_budget_bp.get(), 2_000);
        assert_eq!(rules.herd_capacity_divisor, 500);
        assert_eq!(rules.herd_start_head, 3);
        assert_eq!(rules.herd_found_feed_grams, 25);
        assert_eq!(rules.herd_start_condition_bp.get(), 8_000);
    }

    /// 采掘表按货种取，不在表里的货是零。
    #[test]
    fn extraction_yields_answer_per_good() {
        let yields = ExtractionYields::default();
        assert_eq!(yields.for_good(GoodId::TIMBER), 7);
        assert_eq!(yields.for_good(GoodId::STONE), 10);
        assert_eq!(yields.for_good(GoodId::FISH), 3);
        assert_eq!(yields.for_good(GoodId::MEAL), 0);
    }
}
