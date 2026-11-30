//! 命理寿元：把四柱、大运、流年与已兑现的锚点事件折算成一个人的 `lifespan_days`。
//!
//! # 这不是现实人口模型
//!
//! R17 的 UN WPP 年龄别表在 R18 被**有意替换**。本模块的命基公式、起运年龄、
//! 喜忌与事件权重都是作者设定（SEEDED），不是命理典籍校准，也没有真实寿命
//! 数据可以支撑 D3。它能证明的是：同一张命盘、同一年、同一组锚点事件重算结果
//! 逐位相同；不能证明“八字预测了现实寿命”。
//!
//! # 出生投影
//!
//! 世界没有出生登记表，`Life` 只有 `age_days`。因此出生日由
//! `birth_day = current_day - age_days` 反推；这个差在任何 tick 都不变，所以
//! 同一 being 的命盘不会因为重算时机不同而漂移。初始人口可能出生在世界纪元
//! 之前，投影公历年因此允许落在 2000 年之前；`fate-engine` 仍要求 `year > 0`。
//!
//! 出生时、分由 `(world_id, world_seed, being_id, birth_day)` 的 BLAKE3 摘要
//! 派生；经度/纬度固定 `(0, 0)`。这是**世界历投影**，不是真实天文或真太阳时。
//!
//! # 寿元
//!
//! `base_years` 由日主与资源五行的支持度、八字五行离散度决定；大运每十年
//! 一换，流年每年一换，锚点事件按原因加减。最终夹在 `1..=98`。98 仍是生理
//! 硬上限，但不再是所有人的固定寿数。

use blake3::Hasher;
use fate_engine::constants::STEM_ELEMENT;
use fate_engine::{
    AnnualPillar, BirthInput, FateChart, FateError, LuckCycle, LuckTimeline, compute_chart,
    compute_luck,
};
use world_domain::{EntityId, LocalDateTime, Tick, WorldClock};

use crate::aging::Life;
use crate::stage::anchor::{AnchorCause, AnchorLedger};
use crate::state::WorldState;

/// 出生投影的基准公历年。初始人口可能倒推到 20 世纪，仍保证 `year > 0`。
pub const FATE_PROXY_YEAR_BASE: u32 = 2_000;

/// 出生投影的时钟名；与 `app-api` 的 `fate-proxy-solar` 区分，表示这是世界历投影。
pub const FATE_PROXY_EPOCH: &str = "fate-world-projection";

/// 命理寿元的生理硬上限；与 R17 的 `MAX_LIFESPAN_YEARS` 同值。
pub const MAX_FATE_LIFESPAN_YEARS: u16 = 98;

/// 命理寿元的下限；任何命盘至少给一年，避免 `0` 造成当天死亡。
pub const MIN_FATE_LIFESPAN_YEARS: u16 = 1;

/// 命基的锚点年数。
///
/// R18 首测发现：按 `65 + 3*support - 2*drain - balance` 得到的命基均值约 62 岁，
/// 与 R17 年龄别表算出的出生时预期寿命 84.07 岁相差二十多年；六臂 census（每臂
/// 1,000 人、1,000 tick）出现 161 条 `Fate`，五个贸易臂都是 839 alive / 161 deaths。
/// 这不是命理该有的死亡节奏，而是把「命基」错误地锚在了远低于现实寿命的位置。
/// 锚点改为 84，保留支持度/耗泄/均衡的相对修正，使命基均值回到 R17 的 84 岁附近；
/// 仍是作者设定（SEEDED），不是命理典籍或现实生命表校准。
pub const BASE_LIFESPAN_ANCHOR_YEARS: i16 = 84;

/// 命基的允许区间。
pub const MIN_BASE_LIFESPAN_YEARS: u16 = 40;
/// 命基的允许上限；留出大运/流年/事件向上修正到 98 的空间。
pub const MAX_BASE_LIFESPAN_YEARS: u16 = 95;

const BIRTH_TIME_DOMAIN: &[u8] = b"fate-birth-time/1";
const ANCHOR_MODIFIER_CAP: i16 = 8;

/// 一个人的命理寿元剖面。
#[derive(Debug, Clone, PartialEq)]
pub struct FateProfile {
    /// 排好的命盘。
    pub chart: FateChart,
    /// 实际用于排盘的出生投影。
    pub birth_input: BirthInput,
    /// 出生投影公历年。
    pub birth_civil_year: u32,
    /// 当前公历投影年。
    pub current_civil_year: u32,
    /// 命基年数。
    pub base_lifespan_years: u16,
    /// 最终寿元年数。
    pub lifespan_years: u16,
    /// 大运/流年时间线。
    pub luck: LuckTimeline,
    /// 当前大运；未起运为 `None`。
    pub current_cycle: Option<LuckCycle>,
    /// 当前流年；早于出生年或超出生成范围为 `None`。
    pub current_annual: Option<AnnualPillar>,
    /// 大运修正年数。
    pub luck_modifier_years: i16,
    /// 流年修正年数。
    pub annual_modifier_years: i16,
    /// 锚点事件修正年数。
    pub event_modifier_years: i16,
}

/// 由 `being` 的年龄与当前 tick 反推出生投影。
///
/// # Errors
///
/// 当投影年落在 `u32` 之外、或 `fate-engine` 判定出生时刻不可表示时返回
/// [`FateError`]。默认 365 天、24 小时、`(0, 0)` 的输入不会失败。
pub fn birth_input(
    state: &WorldState,
    being: EntityId,
    life: Life,
    tick: Tick,
) -> Result<BirthInput, FateError> {
    // R19：出生台账是先天事实。只要它在，出生日、时、分都从台账读，不再按年龄反推。
    if let Some(record) = state.society.births.get(&being) {
        return Ok(crate::birth::chart_input_for_day(
            state,
            record.birth_day,
            record.birth_hour,
            record.birth_minute,
        ));
    }

    // 旧路径（旧测试/没有出生台账的调用方）：保留 R18 的年龄反推投影。
    let days_per_year = world_days_per_year(state);
    let current_day = crate::culture::day_of(state, tick);
    let birth_day = i64::from(current_day).saturating_sub(i64::from(life.age_days));
    let birth_year_index = birth_day.div_euclid(i64::from(days_per_year));
    let civil_year = i64::from(FATE_PROXY_YEAR_BASE).saturating_add(birth_year_index);
    let civil_year = u32::try_from(civil_year).unwrap_or(1);
    let day_of_year =
        u16::try_from(birth_day.rem_euclid(i64::from(chart_days_per_year(state)))).unwrap_or(0);
    let (hour, minute) = birth_time(state, being, birth_day);
    Ok(BirthInput {
        world_id: state.meta.world_id,
        local: LocalDateTime {
            year: civil_year,
            day_of_year,
            hour,
            minute,
            second: 0,
            is_epoch_boundary: false,
        },
        clock: WorldClock {
            day_length_ticks: state.meta.clock.day_length_ticks,
            ticks_per_hour: state.meta.clock.ticks_per_hour,
            days_per_year: chart_days_per_year(state),
            epoch_name: FATE_PROXY_EPOCH.to_owned(),
            epoch_start_tick: Tick::ZERO,
            time_zone_offset_ticks: 0,
        },
        longitude_east_milli: 0,
        latitude_north_milli: 0,
    })
}

/// 计算一个人的命理寿元剖面。
///
/// # Errors
///
/// 出生投影或排盘失败时返回 [`FateError`]；调用方应把它当成 tick 失败，
/// 不要静默退回到固定 98 岁。
pub fn fate_profile(
    state: &WorldState,
    being: EntityId,
    life: Life,
    anchors: &AnchorLedger,
    tick: Tick,
) -> Result<FateProfile, FateError> {
    let birth_input = birth_input(state, being, life, tick)?;
    let mut chart = compute_chart(&birth_input)?;
    // R19：出生时固化的四柱是唯一来源；排盘只补紫微与输入，不覆盖已存八字。
    if let Some(record) = state.society.births.get(&being) {
        chart.bazi = record.bazi.to_chart();
    }
    let current_civil_year = current_civil_year(state, tick);
    let luck = compute_luck(&chart, current_civil_year);
    let age_years = u16::try_from(life.years(world_days_per_year(state))).unwrap_or(u16::MAX);
    let current_cycle = luck.cycle_at(age_years).copied();
    let current_annual = luck.annual_at(current_civil_year).copied();

    let base_lifespan_years = base_lifespan_years(&chart);
    let day_element = day_element(&chart);
    let favorable = favorable_element(&chart, day_element);
    let unfavorable = unfavorable_element(&chart, day_element, favorable);
    let luck_modifier_years = luck_modifier(&chart, current_cycle, favorable, unfavorable);
    let annual_modifier_years = annual_modifier(&chart, current_annual, favorable, unfavorable);
    let event_modifier_years = event_modifier(being, anchors);
    let raw = i32::from(base_lifespan_years)
        .saturating_add(i32::from(luck_modifier_years))
        .saturating_add(i32::from(annual_modifier_years))
        .saturating_add(i32::from(event_modifier_years));
    let lifespan_years = u16::try_from(raw.clamp(
        i32::from(MIN_FATE_LIFESPAN_YEARS),
        i32::from(MAX_FATE_LIFESPAN_YEARS),
    ))
    .unwrap_or(MIN_FATE_LIFESPAN_YEARS);

    Ok(FateProfile {
        chart,
        birth_input,
        birth_civil_year: birth_input_year(being, &life, state, tick),
        current_civil_year,
        base_lifespan_years,
        lifespan_years,
        luck,
        current_cycle,
        current_annual,
        luck_modifier_years,
        annual_modifier_years,
        event_modifier_years,
    })
}

/// 只取寿元天数，供 `AgingSystem` 在生日结算时使用。
///
/// 若命理寿元已经低于当前年龄，返回当前年龄天数；下一日变老后就会触发
/// `Fate` 死亡，而不是让 `lifespan_days < age_days` 留下一个不可能的区间。
///
/// # Errors
///
/// 与 [`fate_profile`] 相同。
pub fn fate_lifespan_days(
    state: &WorldState,
    being: EntityId,
    life: Life,
    anchors: &AnchorLedger,
    tick: Tick,
) -> Result<u32, FateError> {
    let profile = fate_profile(state, being, life, anchors, tick)?;
    let days_per_year = world_days_per_year(state);
    let days = u32::from(profile.lifespan_years).saturating_mul(days_per_year);
    Ok(days.max(life.age_days))
}

/// 当前公历投影年。
#[must_use]
pub fn current_civil_year(state: &WorldState, tick: Tick) -> u32 {
    let days_per_year = world_days_per_year(state);
    let day = crate::culture::day_of(state, tick);
    FATE_PROXY_YEAR_BASE.saturating_add(day / days_per_year)
}

/// 命基年数：日主与资源五行的支持度越高、五行越均衡，命基越长。
///
/// 公式是 R18 V1 的作者设定：
/// `84 + 2 * support - drain - balance`，夹在
/// [`MIN_BASE_LIFESPAN_YEARS`]..=[`MAX_BASE_LIFESPAN_YEARS`]。
///
/// 锚点 84 不是“八字算出来的人均寿命”，而是把 R17 的出生时预期寿命 84.07 岁
/// 当作本模型的参照中心；改动理由与首版六臂 census 的 161 条 `Fate` 见
/// `jobs/r18-fate-lifespan/verification.md`。
#[must_use]
pub fn base_lifespan_years(chart: &FateChart) -> u16 {
    let day = day_element(chart);
    let resource = resource_element(day);
    let counts = chart.bazi.element_counts;
    let support = i32::from(counts[usize::from(day)]) + i32::from(counts[usize::from(resource)]);
    let drain = 8_i32.saturating_sub(support);
    let max = counts.iter().copied().max().unwrap_or(0);
    let min = counts.iter().copied().min().unwrap_or(0);
    let balance = i32::from(max).saturating_sub(i32::from(min));
    let raw = i32::from(BASE_LIFESPAN_ANCHOR_YEARS)
        .saturating_add(2_i32.saturating_mul(support))
        .saturating_sub(drain)
        .saturating_sub(balance);
    u16::try_from(raw.clamp(
        i32::from(MIN_BASE_LIFESPAN_YEARS),
        i32::from(MAX_BASE_LIFESPAN_YEARS),
    ))
    .unwrap_or(MIN_BASE_LIFESPAN_YEARS)
}

/// 日主五行编码。
#[must_use]
pub fn day_element(chart: &FateChart) -> u8 {
    STEM_ELEMENT[usize::from(chart.bazi.day_pillar.stem)]
}

/// 资源五行：生我者。木←水、火←木、土←火、金←土、水←金。
#[must_use]
pub fn resource_element(day: u8) -> u8 {
    (day + 4) % 5
}

/// 喜神：强命取泄秀，弱命取印比，中和取最少五行。
#[must_use]
pub fn favorable_element(chart: &FateChart, day: u8) -> u8 {
    let resource = resource_element(day);
    let counts = chart.bazi.element_counts;
    let support = i32::from(counts[usize::from(day)]) + i32::from(counts[usize::from(resource)]);
    if support >= 5 {
        (day + 1) % 5
    } else if support <= 3 {
        resource
    } else {
        least_element(&counts)
    }
}

/// 忌神：强命取印比，弱命取泄秀，中和取最多五行；保证与喜神不同。
#[must_use]
pub fn unfavorable_element(chart: &FateChart, day: u8, favorable: u8) -> u8 {
    let resource = resource_element(day);
    let counts = chart.bazi.element_counts;
    let support = i32::from(counts[usize::from(day)]) + i32::from(counts[usize::from(resource)]);
    let candidate = if support >= 5 {
        resource
    } else if support <= 3 {
        (day + 1) % 5
    } else {
        most_element(&counts)
    };
    if candidate == favorable {
        (favorable + 2) % 5
    } else {
        candidate
    }
}

fn luck_modifier(
    chart: &FateChart,
    cycle: Option<LuckCycle>,
    favorable: u8,
    unfavorable: u8,
) -> i16 {
    let Some(cycle) = cycle else {
        return 0;
    };
    let mut modifier = 0_i16;
    let stem_element = STEM_ELEMENT[usize::from(cycle.pillar.stem)];
    if stem_element == favorable {
        modifier = modifier.saturating_add(3);
    } else if stem_element == unfavorable {
        modifier = modifier.saturating_sub(3);
    }
    let branch = cycle.pillar.branch;
    let day_branch = chart.bazi.day_pillar.branch;
    if branch == day_branch {
        modifier = modifier.saturating_sub(1);
    }
    if clashes(branch, day_branch) {
        modifier = modifier.saturating_sub(2);
    }
    modifier
}

fn annual_modifier(
    chart: &FateChart,
    annual: Option<AnnualPillar>,
    favorable: u8,
    unfavorable: u8,
) -> i16 {
    let Some(annual) = annual else {
        return 0;
    };
    let mut modifier = 0_i16;
    let stem_element = STEM_ELEMENT[usize::from(annual.pillar.stem)];
    if stem_element == favorable {
        modifier = modifier.saturating_add(1);
    } else if stem_element == unfavorable {
        modifier = modifier.saturating_sub(1);
    }
    let branch = annual.pillar.branch;
    let day_branch = chart.bazi.day_pillar.branch;
    if branch == day_branch {
        modifier = modifier.saturating_sub(1);
    }
    if clashes(branch, day_branch) {
        modifier = modifier.saturating_sub(1);
    }
    modifier
}

fn event_modifier(being: EntityId, anchors: &AnchorLedger) -> i16 {
    let mut modifier = 0_i16;
    for record in anchors.records() {
        if record.subject != being || !record.resolved {
            continue;
        }
        let delta = match record.cause {
            AnchorCause::Disaster | AnchorCause::Plague | AnchorCause::Conflict => -2,
            AnchorCause::Migration => -1,
            AnchorCause::Turning => 2,
        };
        modifier = modifier.saturating_add(delta);
    }
    modifier.clamp(-ANCHOR_MODIFIER_CAP, ANCHOR_MODIFIER_CAP)
}

fn least_element(counts: &[u16; 5]) -> u8 {
    let mut best = 0_u8;
    for index in 1..5_u8 {
        if counts[usize::from(index)] < counts[usize::from(best)] {
            best = index;
        }
    }
    best
}

fn most_element(counts: &[u16; 5]) -> u8 {
    let mut best = 0_u8;
    for index in 1..5_u8 {
        if counts[usize::from(index)] > counts[usize::from(best)] {
            best = index;
        }
    }
    best
}

fn clashes(left: u8, right: u8) -> bool {
    left.abs_diff(right) == 6
}

pub(crate) fn birth_time(state: &WorldState, being: EntityId, birth_day: i64) -> (u8, u8) {
    let mut hasher = Hasher::new();
    hasher.update(BIRTH_TIME_DOMAIN);
    hasher.update(state.meta.world_id.to_hex().as_bytes());
    hasher.update(&state.meta.world_seed.to_le_bytes());
    hasher.update(&being.raw().to_be_bytes());
    hasher.update(&birth_day.to_le_bytes());
    let digest = hasher.finalize();
    let bytes = digest.as_bytes();
    (bytes[0] % 24, bytes[1] % 60)
}

fn world_days_per_year(state: &WorldState) -> u32 {
    state.rules.days_per_year.max(1)
}

fn chart_days_per_year(state: &WorldState) -> u16 {
    match state.meta.clock.days_per_year {
        365 | 366 => state.meta.clock.days_per_year,
        _ => 365,
    }
}

fn birth_input_year(being: EntityId, life: &Life, state: &WorldState, tick: Tick) -> u32 {
    // R19：有出生台账时，民用年直接读台账；旧路径才按年龄反推。
    if let Some(record) = state.society.births.get(&being) {
        return record.civil_year(state);
    }
    let current_day = crate::culture::day_of(state, tick);
    let birth_day = i64::from(current_day).saturating_sub(i64::from(life.age_days));
    let index = birth_day.div_euclid(i64::from(world_days_per_year(state)));
    u32::try_from(i64::from(FATE_PROXY_YEAR_BASE).saturating_add(index)).unwrap_or(1)
}

/// 五行编码对应的名称，仅供测试与日志。
#[must_use]
pub fn element_name(element: u8) -> &'static str {
    fate_engine::constants::ELEMENT_NAMES
        .get(usize::from(element))
        .copied()
        .unwrap_or("?")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use fate_engine::constants::{BRANCH_COUNT, STEM_COUNT};
    use world_domain::{BasisPoints, EntityId, EntityKind, Tick};

    use super::*;
    use crate::aging::Life;
    use crate::state::{Being, WorldState};

    fn make_being(id: EntityId) -> Being {
        let place = EntityId::from_parts(EntityKind::Location, 1).expect("location");
        Being {
            id,
            name: "test".to_owned(),
            location: place,
            hunger: BasisPoints::new(0),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive: true,
        }
    }

    fn state_with(seed: u64, age_years: u32) -> (WorldState, EntityId, Life) {
        let mut state = WorldState::default();
        state.meta.world_seed = seed;
        state.rules.days_per_year = 365;
        state.meta.clock.days_per_year = 365;
        let being_id = EntityId::from_parts(EntityKind::Being, 1).expect("id");
        let life = Life::new(age_years * 365, 98 * 365);
        let mut beings = BTreeMap::new();
        beings.insert(being_id, make_being(being_id));
        state.society.beings = beings;
        let mut lives = BTreeMap::new();
        lives.insert(being_id, life);
        state.society.lives = lives;
        (state, being_id, life)
    }

    #[test]
    fn base_is_within_the_documented_band() {
        let (state, being, life) = state_with(1, 30);
        let profile = fate_profile(&state, being, life, &AnchorLedger::default(), Tick::ZERO)
            .expect("profile");
        assert!(
            (MIN_BASE_LIFESPAN_YEARS..=MAX_BASE_LIFESPAN_YEARS)
                .contains(&profile.base_lifespan_years)
        );
        assert!(
            (MIN_FATE_LIFESPAN_YEARS..=MAX_FATE_LIFESPAN_YEARS).contains(&profile.lifespan_years)
        );
    }

    #[test]
    fn chart_is_stable_when_age_and_tick_advance_together() {
        let (state, being, life) = state_with(7, 30);
        let first =
            fate_profile(&state, being, life, &AnchorLedger::default(), Tick::ZERO).expect("first");
        let mut later = state.clone();
        later.meta.tick = Tick::new(365 * 24);
        let later_life = Life::new(31 * 365, 98 * 365);
        later.society.lives.insert(being, later_life);
        let second = fate_profile(
            &later,
            being,
            later_life,
            &AnchorLedger::default(),
            later.meta.tick,
        )
        .expect("second");
        assert_eq!(first.chart, second.chart, "出生投影不能随重算漂移");
        assert_eq!(first.birth_input, second.birth_input);
    }

    #[test]
    fn a_birth_record_supplies_the_birth_time_and_bazi() {
        // R19：有出生台账时，命理输入必须直接读台账，而不是再用年龄反推。
        let (mut state, being, life) = state_with(17, 30);
        let birth_day = -25 * 365;
        let bazi = crate::birth::bazi_for_day(&state, birth_day, 5, 7).expect("chart");
        let record = crate::birth::BirthRecord {
            birth_day,
            birth_hour: 5,
            birth_minute: 7,
            sex: crate::birth::Sex::Female,
            father: None,
            mother: None,
            ancestral_virtue: 12,
            bazi,
            household_id: 0,
        };
        state.society.births.insert(being, record);
        let input = birth_input(&state, being, life, Tick::ZERO).expect("input");
        assert_eq!(input.local.hour, 5);
        assert_eq!(input.local.minute, 7);
        assert_eq!(input.local.day_of_year, 0);
        assert_eq!(input.local.year, FATE_PROXY_YEAR_BASE - 25);
        let profile = fate_profile(&state, being, life, &AnchorLedger::default(), Tick::ZERO)
            .expect("profile");
        assert_eq!(profile.chart.bazi, record.bazi.to_chart());
    }

    #[test]
    fn same_input_is_repeatable() {
        let (state, being, life) = state_with(9, 40);
        let first =
            fate_profile(&state, being, life, &AnchorLedger::default(), Tick::ZERO).expect("first");
        let second = fate_profile(&state, being, life, &AnchorLedger::default(), Tick::ZERO)
            .expect("second");
        assert_eq!(first, second);
    }

    #[test]
    fn lifespan_days_never_drop_below_current_age() {
        let (state, being, life) = state_with(11, 90);
        let days = fate_lifespan_days(&state, being, life, &AnchorLedger::default(), Tick::ZERO)
            .expect("days");
        assert!(days >= life.age_days);
        assert!(days <= u32::from(MAX_FATE_LIFESPAN_YEARS) * 365);
    }

    #[test]
    fn all_pillars_are_valid_codes() {
        let (state, being, life) = state_with(13, 20);
        let profile = fate_profile(&state, being, life, &AnchorLedger::default(), Tick::ZERO)
            .expect("profile");
        for pillar in [
            profile.chart.bazi.year_pillar,
            profile.chart.bazi.month_pillar,
            profile.chart.bazi.day_pillar,
            profile.chart.bazi.hour_pillar,
        ] {
            assert!(usize::from(pillar.stem) < STEM_COUNT);
            assert!(usize::from(pillar.branch) < BRANCH_COUNT);
        }
    }

    #[test]
    fn favorable_and_unfavorable_are_distinct() {
        let (state, being, life) = state_with(15, 20);
        let profile = fate_profile(&state, being, life, &AnchorLedger::default(), Tick::ZERO)
            .expect("profile");
        let day = day_element(&profile.chart);
        let favorable = favorable_element(&profile.chart, day);
        let unfavorable = unfavorable_element(&profile.chart, day, favorable);
        assert_ne!(favorable, unfavorable);
        assert!(usize::from(favorable) < 5);
        assert!(usize::from(unfavorable) < 5);
    }

    #[test]
    fn clash_table_is_symmetric() {
        for left in 0..12_u8 {
            for right in 0..12_u8 {
                assert_eq!(clashes(left, right), clashes(right, left));
            }
        }
    }

    #[test]
    fn birth_time_is_deterministic() {
        let (state, being, _) = state_with(17, 30);
        let first = birth_time(&state, being, -30);
        let second = birth_time(&state, being, -30);
        assert_eq!(first, second);
        assert!(first.0 < 24);
        assert!(first.1 < 60);
    }

    #[test]
    fn unknown_element_name_is_question_mark() {
        assert_eq!(element_name(9), "?");
        assert_eq!(element_name(0), "木");
    }
}
