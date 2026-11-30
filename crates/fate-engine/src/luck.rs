//! 大运与流年：从已排好的四柱推十年一运与逐年流年。
//!
//! # 边界
//!
//! 本模块是**纯函数**：不读时钟、不取随机、不写状态。输入是一张已经由
//! [`crate::compute_chart`] 算好的 [`FateChart`]，输出是同一次排盘下的
//! 大运/流年时间线。所有排序与容器都是 `Vec`/定长数组，不含 `HashMap`
//! 迭代序，因此同一输入重复调用逐位相同。
//!
//! # V1 的两个显式简化
//!
//! 1. **起运年龄固定 10 岁**，不按“出生到最近节气三日折一年”计算起运岁。
//! 2. **顺逆只看年干阴阳**：阳干顺行、阴干逆行。本仓 `Being` 没有性别字段，
//!    所以 V1 不做传统“阳男阴女顺、阴男阳女逆”的性别分叉；调用方若未来
//!    拿到性别，可把 [`LuckDirection`] 直接传进来覆盖。
//!
//! 这两个简化是 R18 契约的一部分，不能把本模块的结果说成完整子平大运。

use serde::Serialize;

use crate::chart::{FateChart, Pillar};
use crate::constants::{BRANCH_COUNT, CYCLE_COUNT, STEM_COUNT};

/// 起运年龄：V1 固定十岁。
pub const LUCK_START_AGE: u16 = 10;

/// 一步大运多少年。
pub const LUCK_CYCLE_YEARS: u16 = 10;

/// 最多描述多少步大运；10 岁起运、每步 10 年，九步覆盖到 100 岁。
pub const MAX_LUCK_CYCLES: u16 = 9;

/// 年柱 API 的最大回溯年数；防止调用方传入极端年份时分配无界向量。
pub const MAX_ANNUAL_YEARS: u16 = 120;

/// 大运顺逆。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LuckDirection {
    /// 顺行：月柱之后的下一个干支。
    Forward,
    /// 逆行：月柱之前的上一个干支。
    Backward,
}

impl LuckDirection {
    /// 由年干阴阳决定顺逆：阳干顺行、阴干逆行。
    #[must_use]
    pub const fn from_year_stem(stem: u8) -> Self {
        if stem.is_multiple_of(2) {
            Self::Forward
        } else {
            Self::Backward
        }
    }

    /// 方向对步数的符号：顺行为 `+1`，逆行为 `-1`。
    #[must_use]
    pub const fn sign(self) -> i32 {
        match self {
            Self::Forward => 1,
            Self::Backward => -1,
        }
    }
}

/// 一步十年大运。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LuckCycle {
    /// 第几步，0 基。
    pub index: u16,
    /// 起始年龄（含）。
    pub start_age: u16,
    /// 结束年龄（不含）。
    pub end_age: u16,
    /// 这一步的干支。
    pub pillar: Pillar,
}

/// 一年流年。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AnnualPillar {
    /// 公历投影年。
    pub year: u32,
    /// 命主在该年的年龄。
    pub age: u16,
    /// 该年的年柱。
    pub pillar: Pillar,
}

/// 大运/流年时间线。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LuckTimeline {
    /// 顺逆。
    pub direction: LuckDirection,
    /// 起运年龄。
    pub start_age: u16,
    /// 九步大运。
    pub cycles: Vec<LuckCycle>,
    /// 从出生年到 `through_year` 的逐年流年。
    pub annual: Vec<AnnualPillar>,
}

impl LuckTimeline {
    /// 年龄 `age` 落在哪一步大运；未起运返回 `None`。
    #[must_use]
    pub fn cycle_at(&self, age: u16) -> Option<&LuckCycle> {
        self.cycles
            .iter()
            .find(|cycle| age >= cycle.start_age && age < cycle.end_age)
    }

    /// 公历年 `year` 的流年；不在已生成范围内返回 `None`。
    #[must_use]
    pub fn annual_at(&self, year: u32) -> Option<&AnnualPillar> {
        self.annual.iter().find(|annual| annual.year == year)
    }
}

/// 干支在六十甲子中的序号；越界返回 `None`。
#[must_use]
pub fn cycle_index(pillar: Pillar) -> Option<usize> {
    if usize::from(pillar.stem) >= STEM_COUNT || usize::from(pillar.branch) >= BRANCH_COUNT {
        return None;
    }
    (0..CYCLE_COUNT).find(|index| {
        index % STEM_COUNT == usize::from(pillar.stem)
            && index % BRANCH_COUNT == usize::from(pillar.branch)
    })
}

/// 把一柱按顺/逆推进 `steps` 步。
#[must_use]
pub fn advance_pillar(pillar: Pillar, direction: LuckDirection, steps: i32) -> Pillar {
    let Some(index) = cycle_index(pillar) else {
        return pillar;
    };
    let delta = i64::from(direction.sign()) * i64::from(steps);
    let next = (i64::try_from(index).unwrap_or(0) + delta).rem_euclid(CYCLE_COUNT as i64);
    let next = usize::try_from(next).unwrap_or(0);
    Pillar {
        stem: u8::try_from(next % STEM_COUNT).unwrap_or(0),
        branch: u8::try_from(next % BRANCH_COUNT).unwrap_or(0),
    }
}

/// 由命盘与截止公历年推大运/流年。
///
/// `through_year` 早于出生年时只给大运、不给流年；超过出生年 + 120 年时
/// 只生成 120 年，避免调用方用极端年份制造无界向量。
#[must_use]
pub fn compute_luck(chart: &FateChart, through_year: u32) -> LuckTimeline {
    let birth_year = chart.input.local.year;
    let direction = LuckDirection::from_year_stem(chart.bazi.year_pillar.stem);

    let mut cycles = Vec::with_capacity(usize::from(MAX_LUCK_CYCLES));
    for index in 0..MAX_LUCK_CYCLES {
        let start_age = LUCK_START_AGE.saturating_add(index.saturating_mul(LUCK_CYCLE_YEARS));
        let end_age = start_age.saturating_add(LUCK_CYCLE_YEARS);
        let pillar = advance_pillar(
            chart.bazi.month_pillar,
            direction,
            i32::from(index).saturating_add(1),
        );
        cycles.push(LuckCycle {
            index,
            start_age,
            end_age,
            pillar,
        });
    }

    let mut annual = Vec::new();
    if through_year >= birth_year {
        let span = through_year
            .saturating_sub(birth_year)
            .min(u32::from(MAX_ANNUAL_YEARS));
        let last = birth_year.saturating_add(span);
        annual.reserve(usize::try_from(span).unwrap_or(0).saturating_add(1));
        for year in birth_year..=last {
            annual.push(AnnualPillar {
                year,
                age: u16::try_from(year.saturating_sub(birth_year)).unwrap_or(u16::MAX),
                pillar: crate::annual_pillar(i64::from(year)),
            });
        }
    }

    LuckTimeline {
        direction,
        start_age: LUCK_START_AGE,
        cycles,
        annual,
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{LocalDateTime, Tick, WorldClock, WorldId};

    use super::*;
    use crate::{BirthInput, compute_chart};

    fn birth(year: u32, day_of_year: u16) -> BirthInput {
        BirthInput {
            world_id: WorldId::from_bytes([7; 16]),
            local: LocalDateTime {
                year,
                day_of_year,
                hour: 12,
                minute: 0,
                second: 0,
                is_epoch_boundary: false,
            },
            clock: WorldClock {
                day_length_ticks: 86_400,
                ticks_per_hour: 3_600,
                days_per_year: 365,
                epoch_name: "test".to_owned(),
                epoch_start_tick: Tick::ZERO,
                time_zone_offset_ticks: 0,
            },
            longitude_east_milli: 0,
            latitude_north_milli: 0,
        }
    }

    #[test]
    fn yang_year_goes_forward_and_yin_year_backward() {
        assert_eq!(LuckDirection::from_year_stem(0), LuckDirection::Forward);
        assert_eq!(LuckDirection::from_year_stem(1), LuckDirection::Backward);
        assert_eq!(LuckDirection::from_year_stem(8), LuckDirection::Forward);
        assert_eq!(LuckDirection::from_year_stem(9), LuckDirection::Backward);
    }

    #[test]
    fn cycles_start_at_ten_and_step_by_ten() {
        let chart = compute_chart(&birth(1990, 0)).expect("chart");
        let timeline = compute_luck(&chart, 1990);
        assert_eq!(timeline.start_age, 10);
        assert_eq!(timeline.cycles.len(), usize::from(MAX_LUCK_CYCLES));
        for (index, cycle) in timeline.cycles.iter().enumerate() {
            assert_eq!(cycle.index, u16::try_from(index).unwrap_or(0));
            assert_eq!(cycle.start_age, 10 + 10 * u16::try_from(index).unwrap_or(0));
            assert_eq!(cycle.end_age, cycle.start_age + 10);
        }
    }

    #[test]
    fn first_cycle_is_one_step_from_the_month_pillar() {
        let chart = compute_chart(&birth(1990, 0)).expect("chart");
        let timeline = compute_luck(&chart, 1990);
        let expected = advance_pillar(chart.bazi.month_pillar, timeline.direction, 1);
        assert_eq!(timeline.cycles[0].pillar, expected);
        let second = advance_pillar(chart.bazi.month_pillar, timeline.direction, 2);
        assert_eq!(timeline.cycles[1].pillar, second);
    }

    #[test]
    fn annual_pillars_are_consecutive_and_bounded() {
        let chart = compute_chart(&birth(1990, 0)).expect("chart");
        let timeline = compute_luck(&chart, 2000);
        assert_eq!(timeline.annual.len(), 11);
        assert_eq!(timeline.annual[0].year, 1990);
        assert_eq!(timeline.annual[0].age, 0);
        assert_eq!(timeline.annual[10].year, 2000);
        assert_eq!(timeline.annual[10].age, 10);
        for pair in timeline.annual.windows(2) {
            assert_eq!(pair[1].year, pair[0].year + 1);
            assert_eq!(pair[1].age, pair[0].age + 1);
        }

        let clamped = compute_luck(&chart, 9999);
        assert_eq!(clamped.annual.len(), usize::from(MAX_ANNUAL_YEARS) + 1);
    }

    #[test]
    fn a_cycle_and_a_year_can_be_looked_up() {
        let chart = compute_chart(&birth(1990, 0)).expect("chart");
        let timeline = compute_luck(&chart, 2000);
        assert_eq!(timeline.cycle_at(9), None);
        assert_eq!(timeline.cycle_at(10).map(|cycle| cycle.index), Some(0));
        assert_eq!(timeline.cycle_at(19).map(|cycle| cycle.index), Some(0));
        assert_eq!(timeline.cycle_at(20).map(|cycle| cycle.index), Some(1));
        assert_eq!(timeline.annual_at(1995).map(|annual| annual.age), Some(5));
        assert_eq!(timeline.annual_at(2001), None);
    }

    #[test]
    fn same_input_is_repeatable() {
        let chart = compute_chart(&birth(1990, 0)).expect("chart");
        let first = compute_luck(&chart, 2024);
        let second = compute_luck(&chart, 2024);
        assert_eq!(first, second);
    }
}
