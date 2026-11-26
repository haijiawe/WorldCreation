//! 年龄与寿命（JOB-0101）。
//!
//! 世界里的人一直只有生死两态，没有「几岁」。这一层补上年龄，规则简单到能一句话说完：
//! 一天长一天，活到自己的寿命那天自然死亡；十六岁以前算孩子，十六岁到五十岁之间是育龄
//! 与劳力，五十岁以后不再生育。
//!
//! # 为什么年龄放在同位表
//!
//! [crate::state::Being] 是全仓被构造最多的结构体（测试夹具里就有一百多处字面量），加必填
//! 字段等于把每一处都翻一遍。JOB-0097 给职业、住所与技能用的是同一招：Society 里放一张以
//! EntityId 为键的表，缺席就是默认值。年龄与寿命也走这张表。
//!
//! # 寿命从哪来
//!
//! 不从常量来，从世界种子与该人的身份来：initial_life 按 (world_seed, being) 取一条独立的
//! 随机流，抽出起始年龄与寿命。同一个种子永远得到同一批年龄，重放稳定。新生儿的年龄是零，
//! 寿命同样抽。
//!
//! # 生成期的人为什么不是零岁
//!
//! 一个种子世界里一千个人如果全是零岁，前十六年谁都不能生育、不能干活，整个世界会在头几天
//! 停摆。所以生成器不写年龄，由 [crate::systems::aging_system] 在第一次看到某人时按种子
//! 给他一个起始年龄（零到六十岁）。

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, Tick};
use world_rng::{Purpose, RngStream};

use crate::state::WorldState;
use crate::system::RngScope;

/// 一年的天数。日历系统一年十二个月、每月三十天，所以是 360。
pub const DAYS_PER_YEAR: u32 = 360;

/// 十六岁：从这一天起可以生育、可以上工。
pub const WORKING_FROM_YEARS: u32 = 16;

/// 育龄下限（岁）。
pub const FERTILE_FROM_YEARS: u32 = 16;

/// 育龄上限（岁）。
pub const FERTILE_TO_YEARS: u32 = 50;

/// 寿命下限（岁）。
pub const MIN_LIFESPAN_YEARS: u32 = 50;

/// 寿命上限（岁）。
pub const MAX_LIFESPAN_YEARS: u32 = 90;

/// 成年起始年龄的上限（岁）：生成期的人在这一段里均匀分布。
pub const STARTING_AGE_YEARS: u32 = 60;

/// 一天长一天，换成秒在这里没有意义，所以年龄与寿命都以「天」计。
pub const WORKING_FROM_DAYS: u32 = WORKING_FROM_YEARS * DAYS_PER_YEAR;

/// 育龄下限（天）。
pub const FERTILE_FROM_DAYS: u32 = FERTILE_FROM_YEARS * DAYS_PER_YEAR;

/// 育龄上限（天）。
pub const FERTILE_TO_DAYS: u32 = FERTILE_TO_YEARS * DAYS_PER_YEAR;

/// 一个人的年岁与寿数。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Life {
    /// 活了多少天。
    pub age_days: u32,
    /// 这个人的寿数，到了就自然死亡。
    pub lifespan_days: u32,
}

impl Life {
    /// 一条命：给定年龄与寿数。
    #[must_use]
    pub const fn new(age_days: u32, lifespan_days: u32) -> Self {
        Self {
            age_days,
            lifespan_days,
        }
    }

    /// 整岁数，向下取整。
    ///
    /// 一年有几天由这一世界的规则给（JOB-0114 起是 [`crate::state::WorldState::rules`] 的
    /// `days_per_year`）。传零按一天算，免得除零——内容包校验本来就会拒掉零。
    #[must_use]
    pub const fn years(&self, days_per_year: u32) -> u32 {
        self.age_days / if days_per_year == 0 { 1 } else { days_per_year }
    }

    /// 是否到了寿数。
    #[must_use]
    pub const fn is_spent(&self) -> bool {
        self.age_days >= self.lifespan_days
    }

    /// 是否可以生育：育龄是 [下限, 上限) 这个左闭右开区间，岁数按 `days_per_year` 折算。
    ///
    /// 两个年龄界限是规则（JOB-0120）：存的是**年**，天数在这里用 `days_per_year` 现算，
    /// 所以改了「一年几天」不会把育龄窗口错位成另一套日历的天数。
    #[must_use]
    pub const fn is_fertile(&self, rules: &crate::rules::WorldRules) -> bool {
        let days_per_year = rules.days_per_year;
        let days = if days_per_year == 0 { 1 } else { days_per_year };
        let from = rules.fertile_from_years.saturating_mul(days);
        let to = rules.fertile_to_years.saturating_mul(days);
        self.age_days >= from && self.age_days < to
    }

    /// 是否可以上工：十六岁以下算孩子，岁数按 `days_per_year` 折算。
    #[must_use]
    pub const fn can_work(&self, days_per_year: u32) -> bool {
        let days = if days_per_year == 0 { 1 } else { days_per_year };
        self.age_days >= WORKING_FROM_YEARS.saturating_mul(days) && !self.is_spent()
    }

    /// 老了一岁之后的样子。
    #[must_use]
    pub const fn aged(&self) -> Self {
        Self {
            age_days: self.age_days.saturating_add(1),
            lifespan_days: self.lifespan_days,
        }
    }
}

impl Default for Life {
    /// 缺省是一条「刚出生、寿数取上限」的命：不认识的人不会被当成死人。
    ///
    /// 表里没有记录时没有 state 可读，所以这里用**默认规则**的一年天数（JOB-0114）。
    fn default() -> Self {
        Self {
            age_days: 0,
            lifespan_days: MAX_LIFESPAN_YEARS
                .saturating_mul(crate::rules::WorldRules::default().days_per_year),
        }
    }
}

/// 从一条流里抽寿数，按 `days_per_year` 折成天数。
fn draw_lifespan(stream: &mut RngStream, days_per_year: u32) -> u32 {
    let span = MAX_LIFESPAN_YEARS - MIN_LIFESPAN_YEARS + 1;
    let years = stream.next_u32_below(span).unwrap_or(0) + MIN_LIFESPAN_YEARS;
    years.saturating_mul(if days_per_year == 0 { 1 } else { days_per_year })
}

/// 第一次见到某人时给他的年岁与寿数。
///
/// 起始年龄按金字塔分布（见 draw_starting_age），最老不超过寿数前一年；寿数在
/// MIN_LIFESPAN_YEARS..=MAX_LIFESPAN_YEARS 岁之间。抽签只依赖 (world_seed, being, 第几个
/// 抽签位)，不依赖当前 tick，所以同一个人在任何时刻被第一次看到都得到同一条命。
#[must_use]
pub fn initial_life(
    scope: RngScope<'_>,
    being: EntityId,
    rules: &crate::rules::WorldRules,
) -> Life {
    let mut stream = scope.stream(being, Purpose::BeingTraits);
    let age_years = draw_starting_age(&mut stream, rules);
    let lifespan_days = draw_lifespan(&mut stream, rules.days_per_year);
    let days_per_year = rules.days_per_year;
    let days = if days_per_year == 0 { 1 } else { days_per_year };
    // 起始年龄可能比寿数还大（六十岁的人抽到五十岁的寿数）：那不是「一出生就死」，
    // 而是一个已经到寿的人，让他至少还剩最后一年，免得生成期凭抽签凭空收尸。
    let age_days = age_years
        .saturating_mul(days)
        .min(lifespan_days.saturating_sub(days));
    Life::new(age_days, lifespan_days)
}

/// 生成期的年龄金字塔：六分之一是孩子，六分之四是育龄成人，六分之一是五十岁以上的老人。
///
/// 均匀分布（零到六十岁）会让一个村子有近一半人不能生育，开局的生育率凭空腰斩；金字塔
/// 才像一个真实的人口结构，也让「育龄」这条规则在开局就站得住。
fn draw_starting_age(stream: &mut RngStream, rules: &crate::rules::WorldRules) -> u32 {
    const BUCKETS: u32 = 12;
    let bucket = stream.next_u32_below(BUCKETS).unwrap_or(0);
    // 三段区间的宽度都由规则给（JOB-0120）。内容包把育龄配反了会让减法下溢，所以这里用
    // 饱和减；抽签宽度为零时直接取 0，不再去抽一个空区间。
    let from = rules.fertile_from_years;
    let to = rules.fertile_to_years;
    let draw = |stream: &mut RngStream, span: u32| -> u32 {
        if span == 0 {
            0
        } else {
            stream.next_u32_below(span).unwrap_or(0)
        }
    };
    if bucket < 2 {
        draw(stream, from)
    } else if bucket < 10 {
        from + draw(stream, to.saturating_sub(from))
    } else {
        to + draw(stream, STARTING_AGE_YEARS.saturating_sub(to))
    }
}

/// 新生儿的命：年龄零，寿数照抽。
#[must_use]
pub fn newborn_life(
    scope: RngScope<'_>,
    being: EntityId,
    rules: &crate::rules::WorldRules,
) -> Life {
    let mut stream = scope.stream(being, Purpose::BeingTraits);
    // 与 initial_life 用同一条流、同样三次抽签，只取寿数：年龄对新生儿没有意义。
    let _ = draw_starting_age(&mut stream, rules);
    let lifespan_days = draw_lifespan(&mut stream, rules.days_per_year);
    Life::new(0, lifespan_days)
}

/// 某人的年岁与寿数；表里没有就是缺省值。
#[must_use]
pub fn life_of(state: &WorldState, being: EntityId) -> Life {
    state.society.lives.get(&being).copied().unwrap_or_default()
}

/// 某人是否可以生育。表里没有的人按成年人算，免得一开局谁都不能生育。
#[must_use]
pub fn is_fertile(state: &WorldState, being: EntityId) -> bool {
    match state.society.lives.get(&being) {
        Some(life) => life.is_fertile(&state.rules),
        None => true,
    }
}

/// 某人是否可以上工。表里没有的人按成年人算。
#[must_use]
pub fn can_work(state: &WorldState, being: EntityId) -> bool {
    match state.society.lives.get(&being) {
        Some(life) => life.can_work(state.rules.days_per_year),
        None => true,
    }
}

/// 某个地点里活着且能生育的人数。
#[must_use]
pub fn fertile_at(state: &WorldState, location: EntityId) -> usize {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == location && is_fertile(state, being.id))
        .count()
}

/// 抽签作用域的 tick 固定为零：一个人的起始年龄不该随他何时被看见而变。
#[must_use]
pub fn inception_scope(world_seed: u64, system_id: world_domain::SystemId) -> RngScope<'static> {
    RngScope::new(world_seed, system_id, Tick::ZERO)
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind, Grams, SystemId};

    use super::*;
    use crate::aging;
    use crate::rules::WorldRules;
    use crate::state::{Being, Location, Physical, Region};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn scope() -> RngScope<'static> {
        inception_scope(7, SystemId::new(46))
    }

    #[test]
    fn a_life_grows_a_day_and_keeps_its_lifespan() {
        let before = Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR);
        let after = before.aged();
        assert_eq!(after.age_days, before.age_days + 1);
        assert_eq!(after.lifespan_days, before.lifespan_days);
        assert_eq!(after.years(DAYS_PER_YEAR), 30, "一天不改变整岁数");
    }

    #[test]
    fn the_fertile_window_is_sixteen_to_fifty() {
        let rules = WorldRules::default();
        let days = DAYS_PER_YEAR;
        assert!(!Life::new(FERTILE_FROM_DAYS - 1, days * 70).is_fertile(&rules));
        assert!(Life::new(FERTILE_FROM_DAYS, days * 70).is_fertile(&rules));
        assert!(Life::new(FERTILE_TO_DAYS - 1, days * 70).is_fertile(&rules));
        assert!(!Life::new(FERTILE_TO_DAYS, days * 70).is_fertile(&rules));
        assert_eq!(FERTILE_FROM_DAYS, 16 * 360);
        assert_eq!(FERTILE_TO_DAYS, 50 * 360);
    }

    #[test]
    fn moving_the_fertile_window_moves_who_can_bear_children() {
        let mut rules = WorldRules::default();
        // 三十岁的人：默认育龄里算能生。
        let thirty = Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR);
        assert!(thirty.is_fertile(&rules));
        // 把下限抬到三十五岁，同一个人就不再育龄了。
        rules.fertile_from_years = 35;
        assert!(!thirty.is_fertile(&rules), "改了下限，三十岁不再育龄");
        // 把上限压到二十五岁，也一样。
        let rules = WorldRules {
            fertile_to_years: 25,
            ..WorldRules::default()
        };
        assert!(!thirty.is_fertile(&rules), "改了上限，三十岁不再育龄");
        // 下限抬高后，正好卡在边界上的人算育龄（左闭）。
        let thirty_five = Life::new(35 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR);
        let rules = WorldRules {
            fertile_from_years: 35,
            ..WorldRules::default()
        };
        assert!(thirty_five.is_fertile(&rules));
    }

    #[test]
    fn the_fertile_window_follows_days_per_year_not_a_frozen_day_count() {
        // 育龄存的是年，天数要按 rules.days_per_year 现算：一年 100 天时，
        // 十六岁就是第 1_600 天，而不是 360 天制下的 5_760 天。
        let rules = WorldRules {
            days_per_year: 100,
            ..WorldRules::default()
        };
        let at_sixteen = Life::new(16 * 100, 70 * 100);
        assert!(at_sixteen.is_fertile(&rules));
        assert!(!Life::new(16 * 100 - 1, 70 * 100).is_fertile(&rules));
        assert!(!Life::new(50 * 100, 70 * 100).is_fertile(&rules));
    }

    #[test]
    fn children_do_not_work_and_the_dead_do_not_work() {
        let child = Life::new(WORKING_FROM_DAYS - 1, DAYS_PER_YEAR * 70);
        let adult = Life::new(WORKING_FROM_DAYS, DAYS_PER_YEAR * 70);
        let corpse = Life::new(DAYS_PER_YEAR * 71, DAYS_PER_YEAR * 70);
        assert!(!child.can_work(DAYS_PER_YEAR), "十五岁不算劳力");
        assert!(adult.can_work(DAYS_PER_YEAR));
        assert!(!corpse.can_work(DAYS_PER_YEAR), "过了寿数的人不上工");
    }

    #[test]
    fn reaching_the_lifespan_spends_the_life() {
        let life = Life::new(DAYS_PER_YEAR * 70 - 1, DAYS_PER_YEAR * 70);
        assert!(!life.is_spent());
        assert!(life.aged().is_spent(), "寿数那天自然死亡");
    }

    #[test]
    fn starting_ages_look_like_a_pyramid_not_a_uniform_band() {
        let scope = scope();
        let mut children = 0_usize;
        let mut fertile = 0_usize;
        let mut elders = 0_usize;
        const SAMPLE: u128 = 1_000;
        for counter in 0..SAMPLE {
            let being = id(EntityKind::Being, counter + 1_000);
            let life = aging::initial_life(scope, being, &WorldRules::default());
            assert!(
                life.lifespan_days >= MIN_LIFESPAN_YEARS * DAYS_PER_YEAR
                    && life.lifespan_days <= MAX_LIFESPAN_YEARS * DAYS_PER_YEAR,
                "寿数落在五十到九十岁之间",
            );
            assert!(
                life.age_days < life.lifespan_days,
                "生成期的人不会一出生就到寿数",
            );
            if life.is_fertile(&WorldRules::default()) {
                fertile += 1;
            } else if life.age_days < FERTILE_FROM_DAYS {
                children += 1;
            } else {
                elders += 1;
            }
        }
        // 金字塔：六分之四育龄、六分之一孩子、六分之一老人。抽签有抖动，用宽松的界。
        assert!(
            fertile * 100 / (SAMPLE as usize) > 55 && fertile * 100 / (SAMPLE as usize) < 78,
            "育龄应当占多数，实际 {fertile} / {SAMPLE}",
        );
        assert!(children > 50, "孩子不能缺席，实际 {children}");
        assert!(elders > 50, "老人不能缺席，实际 {elders}");
    }

    #[test]
    fn the_same_being_gets_the_same_life_every_time() {
        let being = id(EntityKind::Being, 42);
        let first = aging::initial_life(scope(), being, &WorldRules::default());
        let second = aging::initial_life(scope(), being, &WorldRules::default());
        assert_eq!(first, second, "同一条流、同一个身份必定同一命运");
        let other = aging::initial_life(
            inception_scope(8, SystemId::new(46)),
            being,
            &WorldRules::default(),
        );
        assert_ne!(first, other, "换一个世界种子就该换一条命运");
    }

    #[test]
    fn a_newborn_starts_at_zero_years_with_a_drawable_lifespan() {
        let life = aging::newborn_life(scope(), id(EntityKind::Being, 7), &WorldRules::default());
        assert_eq!(life.age_days, 0);
        assert!(!life.is_fertile(&WorldRules::default()), "零岁不生");
        assert!(!life.can_work(DAYS_PER_YEAR), "零岁不上工");
        assert!(!life.is_spent());
        assert!(life.lifespan_days >= MIN_LIFESPAN_YEARS * DAYS_PER_YEAR);
    }

    #[test]
    fn an_unknown_being_counts_as_a_working_adult() {
        let state = WorldState::default();
        let stranger = id(EntityKind::Being, 3);
        assert_eq!(life_of(&state, stranger), Life::default());
        assert!(
            aging::is_fertile(&state, stranger),
            "表里没有的人不该一开局就不育"
        );
        assert!(aging::can_work(&state, stranger));
    }

    #[test]
    fn fertile_at_counts_only_the_living_fertile_on_that_land() {
        let here = id(EntityKind::Location, 1);
        let elsewhere = id(EntityKind::Location, 2);
        let region = id(EntityKind::Region, 1);
        let mut state = WorldState::default();
        let physical = Physical {
            primary_planet: None,
            regions: [(
                region,
                Region {
                    id: region,
                    name: "north".to_owned(),
                    climate_code: 0,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            )]
            .into_iter()
            .collect(),
            locations: [
                (
                    here,
                    Location {
                        id: here,
                        region,
                        name: "kaifeng".to_owned(),
                        food_stock: Grams::ZERO,
                        food_capacity: Grams::new(1_000),
                        regen_per_tick: Grams::ZERO,
                    },
                ),
                (
                    elsewhere,
                    Location {
                        id: elsewhere,
                        region,
                        name: "luoyang".to_owned(),
                        food_stock: Grams::ZERO,
                        food_capacity: Grams::new(1_000),
                        regen_per_tick: Grams::ZERO,
                    },
                ),
            ]
            .into_iter()
            .collect(),
        };
        state.physical = physical;
        let mut put = |counter: u128, location: EntityId, age_days: u32, alive: bool| {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("resident {counter}"),
                    location,
                    hunger: world_domain::BasisPoints::ZERO,
                    energy: world_domain::BasisPoints::HUNDRED_PERCENT,
                    alive,
                },
            );
            state
                .society
                .lives
                .insert(being, Life::new(age_days, DAYS_PER_YEAR * 70));
        };
        put(1, here, 30 * DAYS_PER_YEAR, true);
        put(2, here, 8 * DAYS_PER_YEAR, true);
        put(3, here, 30 * DAYS_PER_YEAR, false);
        put(4, elsewhere, 30 * DAYS_PER_YEAR, true);
        assert_eq!(aging::fertile_at(&state, here), 1, "孩子与死人不算育龄");
        assert_eq!(aging::fertile_at(&state, elsewhere), 1);
    }
}
