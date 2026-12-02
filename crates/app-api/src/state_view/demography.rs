//! 人口年龄结构与死因全账本的只读投影（R69）。
//!
//! 这是 [`crate::state_view`] 里的诊断视图，不是 `StateLayerKind` 的第六层：
//! 它不改变任何状态，也不进入产品契约生成物。它回答两个 R66 没答的问题：
//!
//! * 活着的人分布在哪些年龄带，死者在死亡时落在哪些年龄带；
//! * 16 个多 seed 世界的死亡到底由哪些原因通道贡献，而不是只有一个粗死亡率。
//!
//! 年龄来自 [`WorldState::society.lives`] 的 `Life.age_days`。死者不再老化，所以死者的
//! `age_days` 就是死亡时的年龄。死因来自 `being.death_cause` 的 1 字节事件，按 `subject`
//! 关联到死者；没有登记、坏 payload 或未知码都进 `unknown_death_cause`，不猜原因。
//!
//! 这个视图不伪造缺失：没有 `Life` 的人计入 `age_missing`，不按 0 岁处理。
//!
//! R70 在同一视图上追加 `period`：从 `being.born` / `being.died` 事件取出生与死亡 tick，
//! 按每个人的出生—死亡区间累计暴露人年，再按年龄带切分。这样 CBR/CDR 的分母
//! 不再是“初始人口 × 年数”，而是真正活在窗口里的时间；死者与新生儿都按自己的区间计。
//!
//! R72 在 `period` 上追加“死因 × 年龄带”的交叉账本，并把非战争、非探险死亡单列为
//! `natural` 口径。它只做读数，不改变任何死亡概率；`natural` 只是与瑞士 CDR 对照时的
//! 口径标签，不是医学上的自然死亡分类。
//!
//! R74 把 18 个 5 岁带（最后一档 `85+`）拆成与 UN WPP 2024 原始表一致的 22 段：
//! `0`、`1-4`、`5-9`、…、`80-84`、`85-89`、`90-94`、`95-99`、`100+`。拆分只发生在
//! 只读投影里，不改世界状态、快照或死亡概率；这样 85 岁以上不再是单一合并带，
//! 可以单独看 85–89 与 90+ 的样本量与率。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use world_domain::EntityId;
use world_sim::death::{DeathCause, EVENT_KIND_DEATH_CAUSE};
use world_sim::event::BIRTH_EVENT_KIND;
use world_sim::state::WorldState;
use world_sim::systems::chronicle_system::EVENT_KIND_BEING_DIED;

/// 年龄带标签，与 UN WPP 2024 的 22 段一致：
/// `0`、`1-4`、`5-9`、…、`80-84`、`85-89`、`90-94`、`95-99`、`100+`。
pub const AGE_BAND_LABELS: [&str; 22] = [
    "0", "1-4", "5-9", "10-14", "15-19", "20-24", "25-29", "30-34", "35-39", "40-44", "45-49",
    "50-54", "55-59", "60-64", "65-69", "70-74", "75-79", "80-84", "85-89", "90-94", "95-99",
    "100+",
];

/// 一个年龄带的存活与死亡人数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeBandRow {
    /// 年龄带标签；顺序固定，见 [`AGE_BAND_LABELS`]。
    pub band: String,
    /// 当前仍活着、年龄落在本带的人数。
    pub alive: u32,
    /// 已死亡、死亡时年龄落在本带的人数。
    pub dead: u32,
}

/// 一种死亡原因的计数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeathCauseRow {
    /// 稳定短名，例如 `fate`、`disease`。
    pub cause: String,
    /// 1 字节原因码。
    pub code: u8,
    /// 死者数。
    pub count: u32,
}

/// 一个年龄带在期间窗口里的暴露与死亡。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeriodAgeBandRow {
    /// 年龄带标签；顺序固定，见 [`AGE_BAND_LABELS`]。
    pub band: String,
    /// 本带暴露人年 ×100。
    pub exposure_years_x100: u64,
    /// 本带期间死亡事件数，包含所有死因。
    pub deaths: u32,
    /// 本带每千人年全因死亡率 ×100；暴露为零时为 0。
    pub mortality_per_1000_x100: u32,
    /// 本带非战争、非探险死亡数。
    pub natural_deaths: u32,
    /// 本带每千人年自然口径死亡率 ×100；暴露为零时为 0。
    pub natural_mortality_per_1000_x100: u32,
}

/// 一种死因在期间窗口里的 22 个年龄带计数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeriodCauseRow {
    /// 稳定短名，例如 `fate`、`war`。
    pub cause: String,
    /// 1 字节原因码。
    pub code: u8,
    /// 本原因在窗口内的死亡总数。
    pub deaths: u32,
    /// 本原因在 22 个年龄带里的死亡数，顺序与 [`AGE_BAND_LABELS`] 一致。
    pub age_bands: Vec<u32>,
}

/// 从世界开始到当前 tick 的期间人口账本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeriodView {
    /// 窗口起点；本批固定为 0。
    pub from_tick: u64,
    /// 窗口终点，即世界当前 tick。
    pub to_tick: u64,
    /// 暴露人年 ×100。分母是每个人真正落在窗口里的 tick 区间，不是初始人口 × 年数。
    pub person_years_x100: u64,
    /// 窗口内 `being.born` 事件数；开局既有居民没有出生事件，不计入。
    pub births: u32,
    /// 窗口内 `being.died` 事件数。
    pub deaths: u32,
    /// 粗出生率，每千人年 ×100。
    pub cbr_per_1000_x100: u32,
    /// 粗死亡率，每千人年 ×100，包含所有死因。
    pub cdr_per_1000_x100: u32,
    /// 非战争、非探险死亡数。`natural` 只是与瑞士 CDR 对照时的口径标签。
    pub natural_deaths: u32,
    /// 自然口径粗死亡率，每千人年 ×100。
    pub natural_cdr_per_1000_x100: u32,
    /// 窗口内有 `being.died`、但没有可用 `being.death_cause` 的死亡数。
    pub unknown_death_causes: u32,
    /// 有可用死因、但没有 `Life` 因而无法归入年龄带的死亡数。
    pub death_age_missing: u32,
    /// 出生 tick 由年龄或出生日回推、不是直接来自 `being.born` 的人数。
    pub birth_tick_inferred: u32,
    /// 已死但没有 `being.died` 事件、因而无法确定暴露终点的人数。
    pub death_tick_missing: u32,
    /// 22 个年龄带的期间暴露与死亡，顺序固定。
    pub age_bands: Vec<PeriodAgeBandRow>,
    /// 非零死因的 22 带交叉计数，按原因码升序。
    pub deaths_by_cause: Vec<PeriodCauseRow>,
}

/// 人口年龄结构与死因账本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemographyView {
    /// 当前存活人数。
    pub alive_count: u32,
    /// 已经死亡、但仍保留在 `Society.beings` 的人数。
    pub dead_count: u32,
    /// 出生台账条数，包含开局既有居民与新生儿。
    pub birth_records: u32,
    /// 存活者的平均年龄 ×100（整岁的小数点后两位）；没有存活者时为 0。
    pub mean_age_years_x100: u32,
    /// 存活者的中位年龄 ×100；没有存活者时为 0。
    pub median_age_years_x100: u32,
    /// 没有 `Life` 登记、无法归入年龄带的人数（活人与死者合计）。
    pub age_missing: u32,
    /// 已死但没有可识别死因的人数。
    pub unknown_death_cause: u32,
    /// 22 个年龄带，顺序固定。
    pub age_bands: Vec<AgeBandRow>,
    /// 非零死因，按原因码升序。
    pub deaths_by_cause: Vec<DeathCauseRow>,
    /// 从世界开始到当前 tick 的期间账本。
    pub period: PeriodView,
}

/// 构造人口诊断视图。
#[must_use]
pub fn build(state: &WorldState) -> DemographyView {
    let days = state.rules.days_per_year.max(1);
    let mut alive_ages = Vec::new();
    let mut age_bands = AGE_BAND_LABELS
        .iter()
        .map(|band| AgeBandRow {
            band: (*band).to_owned(),
            alive: 0,
            dead: 0,
        })
        .collect::<Vec<_>>();
    let mut alive_count = 0u32;
    let mut dead_count = 0u32;
    let mut age_missing = 0u32;

    for being in state.society.beings.values() {
        let Some(life) = state.society.lives.get(&being.id) else {
            age_missing = age_missing.saturating_add(1);
            continue;
        };
        let age_years = life.years(days);
        let band = band_index(age_years);
        if being.alive {
            alive_count = alive_count.saturating_add(1);
            alive_ages.push(life.age_days);
            age_bands[band].alive = age_bands[band].alive.saturating_add(1);
        } else {
            dead_count = dead_count.saturating_add(1);
            age_bands[band].dead = age_bands[band].dead.saturating_add(1);
        }
    }

    let cause_by_being = death_causes(state);
    let mut counts: BTreeMap<u8, u32> = BTreeMap::new();
    let mut unknown_death_cause = 0u32;
    for being in state.society.beings.values() {
        if being.alive {
            continue;
        }
        match cause_by_being.get(&being.id) {
            Some(cause) if *cause != DeathCause::Unknown => {
                counts
                    .entry(cause.code())
                    .and_modify(|count| *count = count.saturating_add(1))
                    .or_insert(1);
            }
            _ => unknown_death_cause = unknown_death_cause.saturating_add(1),
        }
    }
    let deaths_by_cause = counts
        .into_iter()
        .map(|(code, count)| DeathCauseRow {
            cause: DeathCause::from_code(code).as_str().to_owned(),
            code,
            count,
        })
        .collect();

    let (mean_age_years_x100, median_age_years_x100) = age_summary(&mut alive_ages, days);
    DemographyView {
        alive_count,
        dead_count,
        birth_records: u32::try_from(state.society.births.len()).unwrap_or(u32::MAX),
        mean_age_years_x100,
        median_age_years_x100,
        age_missing,
        unknown_death_cause,
        age_bands,
        deaths_by_cause,
        period: period_view(state, days, &cause_by_being),
    }
}

/// 从 `being.death_cause` 事件建立“死者 → 原因”的最后一条事实。
///
/// 同一 subject 理论上只有一条；若旧世界或坏数据给了多条，保留最后一条，顺序与
/// `folded_events()` 的稳定顺序一致。坏 payload 与未知码不写入，留给
/// `unknown_death_cause` 计数。
fn death_causes(state: &WorldState) -> BTreeMap<EntityId, DeathCause> {
    let mut causes = BTreeMap::new();
    for event in state.narrative.folded_events() {
        if event.kind().as_str() != EVENT_KIND_DEATH_CAUSE {
            continue;
        }
        let bytes = event.payload().as_bytes();
        if bytes.len() != 1 {
            continue;
        }
        let cause = DeathCause::from_code(bytes[0]);
        if cause == DeathCause::Unknown {
            continue;
        }
        causes.insert(event.subject(), cause);
    }
    causes
}

/// 22 个年龄带的索引：`0` 单独一档、`1-4` 一档、`5-99` 每 5 岁一档、`100+` 固定最后。
fn band_index(age_years: u32) -> usize {
    if age_years == 0 {
        0
    } else if age_years < 5 {
        1
    } else if age_years >= 100 {
        21
    } else {
        ((age_years / 5) as usize) + 1
    }
}

/// 年龄带的下界（岁）。`0` 档是 `[0,1)`，`1-4` 档是 `[1,5)`，其余按 5 岁递进。
fn band_lower_years(index: usize) -> u32 {
    match index {
        0 => 0,
        1 => 1,
        21 => 100,
        _ => 5 + u32::try_from(index - 2).unwrap_or(0) * 5,
    }
}

/// 年龄带的上界（岁），`100+` 没有上界。
fn band_upper_years(index: usize) -> Option<u32> {
    match index {
        0 => Some(1),
        1 => Some(5),
        21 => None,
        _ => band_lower_years(index).checked_add(5),
    }
}

/// `being.born` / `being.died` 事件里的 tick，按 being id 索引。
///
/// `being.born` 的 `subject` 是出生地点，不是新生儿，所以新生儿 id 必须从 payload
/// `tick(8) ‖ id(16)` 的第二个字段读。payload 长度不对或 id 非法时跳过，不猜。
fn life_event_ticks(state: &WorldState) -> (BTreeMap<EntityId, u64>, BTreeMap<EntityId, u64>) {
    let mut born = BTreeMap::new();
    let mut died = BTreeMap::new();
    for event in state.narrative.folded_events() {
        let kind = event.kind().as_str();
        if kind == BIRTH_EVENT_KIND {
            let bytes = event.payload().as_bytes();
            if bytes.len() != 24 {
                continue;
            }
            let raw = u128::from_le_bytes(bytes[8..24].try_into().expect("16 bytes"));
            if let Ok(being) = EntityId::from_raw(raw) {
                born.insert(being, event.tick().get());
            }
        } else if kind == EVENT_KIND_BEING_DIED {
            died.insert(event.subject(), event.tick().get());
        }
    }
    (born, died)
}

/// 期间人口账本：从世界开始到当前 tick，按出生/死亡 tick 累计暴露。
fn period_view(
    state: &WorldState,
    days_per_year: u32,
    cause_by_being: &BTreeMap<EntityId, DeathCause>,
) -> PeriodView {
    let end = state.meta.tick.get();
    let end_i64 = i64::try_from(end).unwrap_or(i64::MAX);
    let day_len = u64::from(state.meta.clock.day_length_ticks.max(1));
    let day_len_i64 = i64::try_from(day_len).unwrap_or(i64::MAX);
    let ticks_per_year = day_len.saturating_mul(u64::from(days_per_year.max(1)));
    let (born_at, died_at) = life_event_ticks(state);

    let mut exposure_ticks = 0u64;
    let mut band_exposure = vec![0u64; AGE_BAND_LABELS.len()];
    let mut band_deaths = vec![0u32; AGE_BAND_LABELS.len()];
    let mut band_natural_deaths = vec![0u32; AGE_BAND_LABELS.len()];
    let mut cause_bands: BTreeMap<u8, Vec<u32>> = BTreeMap::new();
    let mut natural_deaths = 0u32;
    let mut unknown_death_causes = 0u32;
    let mut death_age_missing = 0u32;
    let mut birth_tick_inferred = 0u32;
    let mut death_tick_missing = 0u32;

    for being in state.society.beings.values() {
        let Some(life) = state.society.lives.get(&being.id) else {
            continue;
        };
        let death_tick = if being.alive {
            end_i64
        } else {
            match died_at.get(&being.id) {
                Some(tick) => i64::try_from(*tick).unwrap_or(i64::MAX).min(end_i64),
                None => {
                    death_tick_missing = death_tick_missing.saturating_add(1);
                    continue;
                }
            }
        };
        let (birth_tick, inferred) = match born_at.get(&being.id) {
            Some(tick) => (i64::try_from(*tick).unwrap_or(i64::MAX), false),
            None => match state.society.births.get(&being.id) {
                // 出生台账优先；开局既有居民的出生日早于纪元，负 tick 必须保留，
                // 否则年龄带会从 0 岁重新切。窗口起点到 0 才截断。
                Some(record) => (birth_day_tick(record.birth_day, day_len_i64), false),
                None => (
                    death_tick.saturating_sub(i64::from(life.age_days).saturating_mul(day_len_i64)),
                    true,
                ),
            },
        };
        if inferred {
            birth_tick_inferred = birth_tick_inferred.saturating_add(1);
        }
        let window_start = birth_tick.max(0);
        let window_end = death_tick.min(end_i64);
        if window_end <= window_start {
            continue;
        }
        exposure_ticks = exposure_ticks
            .saturating_add(u64::try_from(window_end - window_start).unwrap_or(u64::MAX));

        for (index, slot) in band_exposure.iter_mut().enumerate() {
            let lower = band_lower_days(index, days_per_year);
            let upper = band_upper_days(index, days_per_year);
            let band_start = birth_tick.saturating_add(
                i64::try_from(lower)
                    .unwrap_or(i64::MAX)
                    .saturating_mul(day_len_i64),
            );
            let band_end = if upper == u64::MAX {
                window_end
            } else {
                birth_tick.saturating_add(
                    i64::try_from(upper)
                        .unwrap_or(i64::MAX)
                        .saturating_mul(day_len_i64),
                )
            };
            let start = window_start.max(band_start);
            let stop = window_end.min(band_end);
            if stop > start {
                *slot = slot.saturating_add(u64::try_from(stop - start).unwrap_or(u64::MAX));
            }
        }
    }

    // 死亡按“人”归带；原因按同一 subject 的 1 字节事实关联。没有 Life 的人不伪造年龄，
    // 没有原因的人不猜原因，两者各自计数并进入对账式，不能静默丢掉。
    for (being, tick) in &died_at {
        if *tick > end {
            continue;
        }
        let cause = cause_by_being
            .get(being)
            .copied()
            .filter(|cause| *cause != DeathCause::Unknown);
        let Some(life) = state.society.lives.get(being) else {
            if cause.is_some() {
                death_age_missing = death_age_missing.saturating_add(1);
            } else {
                unknown_death_causes = unknown_death_causes.saturating_add(1);
            }
            continue;
        };
        let index = band_index(life.years(days_per_year));
        band_deaths[index] = band_deaths[index].saturating_add(1);
        let Some(cause) = cause else {
            unknown_death_causes = unknown_death_causes.saturating_add(1);
            continue;
        };
        let bands = cause_bands
            .entry(cause.code())
            .or_insert_with(|| vec![0u32; AGE_BAND_LABELS.len()]);
        bands[index] = bands[index].saturating_add(1);
        if is_natural_cause(cause) {
            natural_deaths = natural_deaths.saturating_add(1);
            band_natural_deaths[index] = band_natural_deaths[index].saturating_add(1);
        }
    }

    let person_years_x100 = exposure_ticks
        .saturating_mul(100)
        .checked_div(ticks_per_year)
        .unwrap_or(0);
    let births =
        u32::try_from(born_at.values().filter(|tick| **tick <= end).count()).unwrap_or(u32::MAX);
    let deaths =
        u32::try_from(died_at.values().filter(|tick| **tick <= end).count()).unwrap_or(u32::MAX);
    let age_bands = AGE_BAND_LABELS
        .iter()
        .enumerate()
        .map(|(index, band)| {
            let exposure_years_x100 = band_exposure[index]
                .saturating_mul(100)
                .checked_div(ticks_per_year)
                .unwrap_or(0);
            PeriodAgeBandRow {
                band: (*band).to_owned(),
                exposure_years_x100,
                deaths: band_deaths[index],
                mortality_per_1000_x100: rate_per_1000_x100(
                    u64::from(band_deaths[index]),
                    exposure_years_x100,
                ),
                natural_deaths: band_natural_deaths[index],
                natural_mortality_per_1000_x100: rate_per_1000_x100(
                    u64::from(band_natural_deaths[index]),
                    exposure_years_x100,
                ),
            }
        })
        .collect();
    let deaths_by_cause = cause_bands
        .into_iter()
        .map(|(code, age_bands)| PeriodCauseRow {
            cause: DeathCause::from_code(code).as_str().to_owned(),
            code,
            deaths: age_bands.iter().copied().sum(),
            age_bands,
        })
        .collect();

    PeriodView {
        from_tick: 0,
        to_tick: end,
        person_years_x100,
        births,
        deaths,
        cbr_per_1000_x100: rate_per_1000_x100(u64::from(births), person_years_x100),
        cdr_per_1000_x100: rate_per_1000_x100(u64::from(deaths), person_years_x100),
        natural_deaths,
        natural_cdr_per_1000_x100: rate_per_1000_x100(u64::from(natural_deaths), person_years_x100),
        unknown_death_causes,
        death_age_missing,
        birth_tick_inferred,
        death_tick_missing,
        age_bands,
        deaths_by_cause,
    }
}

/// 本视图的“自然”口径：只排除战争与探险。
///
/// 这不是医学分类。`Fate`/`OldAge`/`Natural` 都是作者或诊断通道，`Hunger` 在人口学上
/// 属于饥荒死亡，仍计入；`Unknown` 不计入，由调用方放进未知道路。
fn is_natural_cause(cause: DeathCause) -> bool {
    matches!(
        cause,
        DeathCause::Hunger
            | DeathCause::OldAge
            | DeathCause::Natural
            | DeathCause::Disease
            | DeathCause::Fate
            | DeathCause::Maternal
            | DeathCause::Infant
    )
}

/// 出生日换算成 tick；允许负数（开局既有居民早于纪元）。
fn birth_day_tick(birth_day: i64, day_len: i64) -> i64 {
    birth_day.saturating_mul(day_len)
}

/// 年龄带下界，单位是“天”；`0` 档从 0 开始、`1-4` 从 1 年开始、`100+` 从 100 年开始。
fn band_lower_days(index: usize, days_per_year: u32) -> u64 {
    u64::from(band_lower_years(index)).saturating_mul(u64::from(days_per_year.max(1)))
}

/// 年龄带上界，单位是“天”；`100+` 没有上界。
fn band_upper_days(index: usize, days_per_year: u32) -> u64 {
    match band_upper_years(index) {
        Some(years) => u64::from(years).saturating_mul(u64::from(days_per_year.max(1))),
        None => u64::MAX,
    }
}

/// 每千人年率 ×100；分母为零时返回 0。
fn rate_per_1000_x100(events: u64, person_years_x100: u64) -> u32 {
    if person_years_x100 == 0 {
        return 0;
    }
    let rate = (u128::from(events))
        .saturating_mul(10_000_000)
        .checked_div(u128::from(person_years_x100))
        .unwrap_or(0);
    u32::try_from(rate).unwrap_or(u32::MAX)
}

/// 存活者的平均/中位年龄，单位都是“岁 ×100”。
fn age_summary(ages: &mut [u32], days_per_year: u32) -> (u32, u32) {
    if ages.is_empty() {
        return (0, 0);
    }
    let total = ages.iter().map(|age| u64::from(*age)).sum::<u64>();
    let mean = total
        .saturating_mul(100)
        .checked_div(u64::from(days_per_year).saturating_mul(ages.len() as u64))
        .unwrap_or(0);
    ages.sort_unstable();
    let mid = ages.len() / 2;
    let median_days = if ages.len().is_multiple_of(2) {
        (u64::from(ages[mid - 1]) + u64::from(ages[mid])) / 2
    } else {
        u64::from(ages[mid])
    };
    let median = median_days
        .saturating_mul(100)
        .checked_div(u64::from(days_per_year))
        .unwrap_or(0);
    (
        u32::try_from(mean).unwrap_or(u32::MAX),
        u32::try_from(median).unwrap_or(u32::MAX),
    )
}

#[cfg(test)]
mod tests {
    use world_domain::{
        BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence,
        KindId, Payload, SystemId, Tick,
    };
    use world_sim::aging::Life;
    use world_sim::birth::founder_record;
    use world_sim::state::{Being, WorldState};

    use super::*;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn band(label: &str) -> usize {
        AGE_BAND_LABELS
            .iter()
            .position(|candidate| *candidate == label)
            .unwrap_or_else(|| panic!("unknown age band {label}"))
    }

    fn person(state: &mut WorldState, counter: u128, age_years: u32, alive: bool) -> EntityId {
        let being = id(EntityKind::Being, counter);
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: format!("B{counter}"),
                location: id(EntityKind::Location, 1),
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::HUNDRED_PERCENT,
                alive,
            },
        );
        state
            .society
            .lives
            .insert(being, Life::new(age_years * 365, 98 * 365));
        being
    }

    fn death_event(state: &mut WorldState, sequence: u32, subject: EntityId, payload: Vec<u8>) {
        let kind = KindId::new(EVENT_KIND_DEATH_CAUSE).expect("kind");
        state.narrative.events.push(EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("event id"),
            state.meta.world_id,
            state.meta.tick,
            EventSequence::new(sequence),
            kind,
            EventActor::System(SystemId::new(46)),
            subject,
            Payload::new(payload),
            None,
        ));
        state.narrative.next_sequence = EventSequence::new(sequence + 1);
    }

    fn life_event(
        state: &mut WorldState,
        sequence: u32,
        tick: u64,
        kind: &str,
        subject: EntityId,
        payload: Vec<u8>,
    ) {
        let kind = KindId::new(kind).expect("kind");
        state.narrative.events.push(EventEnvelope::new(
            EventId::new(format!("life_{sequence}")).expect("event id"),
            state.meta.world_id,
            Tick::new(tick),
            EventSequence::new(sequence),
            kind,
            EventActor::System(SystemId::new(11)),
            subject,
            Payload::new(payload),
            None,
        ));
        state.narrative.next_sequence = EventSequence::new(sequence + 1);
    }

    fn born_event(
        state: &mut WorldState,
        sequence: u32,
        tick: u64,
        newborn: EntityId,
        birthplace: EntityId,
    ) {
        let mut payload = Vec::with_capacity(24);
        payload.extend_from_slice(&tick.to_le_bytes());
        payload.extend_from_slice(&newborn.raw().to_le_bytes());
        life_event(state, sequence, tick, BIRTH_EVENT_KIND, birthplace, payload);
    }

    fn died_event(state: &mut WorldState, sequence: u32, tick: u64, subject: EntityId) {
        life_event(
            state,
            sequence,
            tick,
            EVENT_KIND_BEING_DIED,
            subject,
            Vec::new(),
        );
    }

    #[test]
    fn age_bands_split_living_and_dead_at_the_same_boundaries() {
        let mut state = WorldState::default();
        person(&mut state, 1, 0, true);
        person(&mut state, 2, 1, true);
        person(&mut state, 3, 4, true);
        person(&mut state, 4, 5, true);
        person(&mut state, 5, 84, false);
        person(&mut state, 6, 85, false);
        person(&mut state, 7, 90, false);
        person(&mut state, 8, 95, false);
        person(&mut state, 9, 100, false);

        let view = build(&state);
        assert_eq!(AGE_BAND_LABELS.len(), 22);
        assert_eq!(view.alive_count, 4);
        assert_eq!(view.dead_count, 5);
        assert_eq!(view.age_bands[band("0")].alive, 1, "0 岁单独一档");
        assert_eq!(view.age_bands[band("1-4")].alive, 2, "1 与 4 岁在 1-4");
        assert_eq!(view.age_bands[band("5-9")].alive, 1, "5 岁在 5-9");
        assert_eq!(view.age_bands[band("80-84")].dead, 1);
        assert_eq!(view.age_bands[band("85-89")].dead, 1);
        assert_eq!(view.age_bands[band("90-94")].dead, 1);
        assert_eq!(view.age_bands[band("95-99")].dead, 1);
        assert_eq!(view.age_bands[band("100+")].dead, 1);
        assert_eq!(view.age_bands.iter().map(|band| band.alive).sum::<u32>(), 4);
        assert_eq!(view.age_bands.iter().map(|band| band.dead).sum::<u32>(), 5);
    }

    #[test]
    fn age_band_labels_are_ordered_and_index_the_same_boundaries() {
        for (index, label) in AGE_BAND_LABELS.iter().enumerate() {
            assert_eq!(band(label), index, "{label}");
        }
        assert_eq!(band_index(0), band("0"));
        assert_eq!(band_index(1), band("1-4"));
        assert_eq!(band_index(4), band("1-4"));
        assert_eq!(band_index(5), band("5-9"));
        assert_eq!(band_index(99), band("95-99"));
        assert_eq!(band_index(100), band("100+"));
        assert_eq!(band_index(130), band("100+"));
        assert_eq!(band_lower_days(band("0"), 365), 0);
        assert_eq!(band_upper_days(band("0"), 365), 365);
        assert_eq!(band_lower_days(band("1-4"), 365), 365);
        assert_eq!(band_upper_days(band("1-4"), 365), 5 * 365);
        assert_eq!(band_lower_days(band("85-89"), 365), 85 * 365);
        assert_eq!(band_upper_days(band("100+"), 365), u64::MAX);
    }

    #[test]
    fn death_causes_are_read_from_the_one_byte_events() {
        let mut state = WorldState::default();
        let fate = person(&mut state, 1, 90, false);
        let disease = person(&mut state, 2, 70, false);
        let unknown = person(&mut state, 3, 60, false);
        death_event(&mut state, 1, fate, vec![DeathCause::Fate.code()]);
        death_event(&mut state, 2, disease, vec![DeathCause::Disease.code()]);
        death_event(&mut state, 3, unknown, vec![0, 1]);

        let view = build(&state);
        assert_eq!(view.dead_count, 3);
        assert_eq!(view.unknown_death_cause, 1);
        assert_eq!(
            view.deaths_by_cause,
            vec![
                DeathCauseRow {
                    cause: "disease".to_owned(),
                    code: 6,
                    count: 1,
                },
                DeathCauseRow {
                    cause: "fate".to_owned(),
                    code: 7,
                    count: 1,
                },
            ]
        );
        assert_eq!(view.age_bands[band("60-64")].dead, 1, "60 岁在 60-64");
        assert_eq!(view.age_bands[band("70-74")].dead, 1, "70 岁在 70-74");
        assert_eq!(view.age_bands[band("90-94")].dead, 1, "90 岁在 90-94");
    }

    #[test]
    fn missing_ages_are_counted_instead_of_becoming_zero() {
        let mut state = WorldState::default();
        let no_life = id(EntityKind::Being, 1);
        state.society.beings.insert(
            no_life,
            Being {
                id: no_life,
                name: "B1".to_owned(),
                location: id(EntityKind::Location, 1),
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
        let view = build(&state);
        assert_eq!(view.alive_count, 0);
        assert_eq!(view.age_missing, 1);
        assert_eq!(view.age_bands[0].alive, 0, "缺失年龄不伪造成 0 岁");
        assert_eq!(view.mean_age_years_x100, 0);
    }

    #[test]
    fn period_exposure_uses_death_ticks_and_reports_crude_rates() {
        let mut state = WorldState::default();
        state.meta.clock.day_length_ticks = 24;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(8_760);
        person(&mut state, 1, 10, true);
        let dead = person(&mut state, 2, 10, false);
        died_event(&mut state, 1, 4_380, dead);

        let view = build(&state);
        assert_eq!(view.period.from_tick, 0);
        assert_eq!(view.period.to_tick, 8_760);
        assert_eq!(
            view.period.person_years_x100, 150,
            "1.0 个活人年 + 0.5 个中途死亡的人年"
        );
        assert_eq!(view.period.births, 0);
        assert_eq!(view.period.deaths, 1);
        assert_eq!(view.period.cbr_per_1000_x100, 0);
        assert_eq!(
            view.period.cdr_per_1000_x100, 66_666,
            "1 死 / 1.5 人年 = 666.66‰，×100 取整"
        );
        assert_eq!(
            view.period.age_bands[band("5-9")].exposure_years_x100,
            150,
            "两个 10 岁的人在窗口起点是 9 岁，整个窗口都在 5-9 带里"
        );
        assert_eq!(view.period.age_bands[band("10-14")].exposure_years_x100, 0);
    }

    #[test]
    fn period_births_come_from_the_newborn_id_in_the_event_payload() {
        let mut state = WorldState::default();
        state.meta.clock.day_length_ticks = 1;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(365);
        let newborn = person(&mut state, 1, 0, true);
        born_event(&mut state, 1, 100, newborn, id(EntityKind::Location, 1));

        let view = build(&state);
        assert_eq!(view.period.births, 1);
        assert_eq!(view.period.birth_tick_inferred, 0);
        assert_eq!(view.period.person_years_x100, 72, "265/365 人年 ×100");
    }

    #[test]
    fn period_uses_negative_founder_birth_record_instead_of_inferring() {
        let mut state = WorldState::default();
        state.meta.clock.day_length_ticks = 1;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(7_300);
        let being = person(&mut state, 1, 10, true);
        // 故意让台账出生日比 Life.age_days 回推更早：台账优先时窗口是 20 年，
        // 若错误地走“末 tick − 年龄”回推则只有 10 年。
        let record = founder_record(&state, being, 20 * 365).expect("founder record");
        assert_eq!(record.birth_day, -7_300);
        state.society.births.insert(being, record);

        let view = build(&state);
        assert_eq!(view.period.birth_tick_inferred, 0);
        assert_eq!(view.period.person_years_x100, 2_000);
        assert_eq!(
            view.period.age_bands[band("20-24")].exposure_years_x100,
            500
        );
        assert_eq!(
            view.period.age_bands[band("35-39")].exposure_years_x100,
            500
        );
    }

    #[test]
    fn period_splits_exposure_when_a_person_crosses_a_band_boundary() {
        let mut state = WorldState::default();
        state.meta.clock.day_length_ticks = 1;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(6 * 365);
        person(&mut state, 1, 6, true);

        let view = build(&state);
        assert_eq!(view.period.age_bands[band("0")].exposure_years_x100, 100);
        assert_eq!(view.period.age_bands[band("1-4")].exposure_years_x100, 400);
        assert_eq!(view.period.age_bands[band("5-9")].exposure_years_x100, 100);
        assert_eq!(
            view.period
                .age_bands
                .iter()
                .map(|band| band.exposure_years_x100)
                .sum::<u64>(),
            view.period.person_years_x100
        );
    }

    #[test]
    fn dead_without_a_died_event_is_not_given_a_fake_exposure() {
        let mut state = WorldState::default();
        state.meta.clock.day_length_ticks = 24;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(1_000);
        person(&mut state, 1, 10, false);

        let view = build(&state);
        assert_eq!(view.period.death_tick_missing, 1);
        assert_eq!(view.period.deaths, 0);
        assert_eq!(view.period.person_years_x100, 0);
    }

    #[test]
    fn period_cross_tab_splits_causes_by_age_and_reports_natural_rate() {
        let mut state = WorldState::default();
        state.meta.clock.day_length_ticks = 24;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(8_760);
        person(&mut state, 1, 20, true);
        let war = person(&mut state, 2, 20, false);
        let fate = person(&mut state, 3, 80, false);
        let disease = person(&mut state, 4, 70, false);

        died_event(&mut state, 1, 4_380, war);
        death_event(&mut state, 2, war, vec![DeathCause::War.code()]);
        died_event(&mut state, 3, 4_380, fate);
        death_event(&mut state, 4, fate, vec![DeathCause::Fate.code()]);
        died_event(&mut state, 5, 4_380, disease);
        death_event(&mut state, 6, disease, vec![DeathCause::Disease.code()]);

        let view = build(&state);
        assert_eq!(view.period.person_years_x100, 250);
        assert_eq!(view.period.deaths, 3);
        assert_eq!(view.period.natural_deaths, 2);
        assert_eq!(
            view.period.natural_cdr_per_1000_x100, 80_000,
            "2 个自然死亡 / 2.5 人年 = 800‰，×100 取整"
        );
        assert_eq!(view.period.unknown_death_causes, 0);
        assert_eq!(view.period.death_age_missing, 0);

        let war_row = view
            .period
            .deaths_by_cause
            .iter()
            .find(|row| row.code == DeathCause::War.code())
            .expect("war row");
        assert_eq!(war_row.cause, "war");
        assert_eq!(war_row.deaths, 1);
        assert_eq!(war_row.age_bands[band("20-24")], 1, "20 岁在 20-24 带");
        let disease_row = view
            .period
            .deaths_by_cause
            .iter()
            .find(|row| row.code == DeathCause::Disease.code())
            .expect("disease row");
        assert_eq!(disease_row.age_bands[band("70-74")], 1, "70 岁在 70-74 带");
        let fate_row = view
            .period
            .deaths_by_cause
            .iter()
            .find(|row| row.code == DeathCause::Fate.code())
            .expect("fate row");
        assert_eq!(fate_row.age_bands[band("80-84")], 1, "80 岁在 80-84 带");

        assert_eq!(view.period.age_bands[band("20-24")].deaths, 1);
        assert_eq!(view.period.age_bands[band("20-24")].natural_deaths, 0);
        assert_eq!(view.period.age_bands[band("70-74")].natural_deaths, 1);
        assert_eq!(view.period.age_bands[band("80-84")].natural_deaths, 1);
        assert_eq!(
            view.period
                .age_bands
                .iter()
                .map(|band| band.natural_deaths)
                .sum::<u32>(),
            view.period.natural_deaths
        );
    }

    #[test]
    fn period_cross_tab_reconciles_unknown_cause_and_missing_age() {
        let mut state = WorldState::default();
        state.meta.clock.day_length_ticks = 24;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(1_000);

        let no_life = id(EntityKind::Being, 1);
        state.society.beings.insert(
            no_life,
            Being {
                id: no_life,
                name: "B1".to_owned(),
                location: id(EntityKind::Location, 1),
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: false,
            },
        );
        let unknown = person(&mut state, 2, 10, false);

        died_event(&mut state, 1, 500, no_life);
        death_event(&mut state, 2, no_life, vec![DeathCause::Fate.code()]);
        died_event(&mut state, 3, 500, unknown);

        let view = build(&state);
        assert_eq!(view.period.deaths, 2);
        assert_eq!(view.period.unknown_death_causes, 1);
        assert_eq!(view.period.death_age_missing, 1);
        assert_eq!(view.period.natural_deaths, 0);
        assert!(view.period.deaths_by_cause.is_empty());
        assert_eq!(
            view.period.deaths,
            view.period.unknown_death_causes + view.period.death_age_missing,
            "对账式必须覆盖没有原因和没有年龄的死亡"
        );
        assert_eq!(
            view.period.age_bands[band("10-14")].deaths,
            1,
            "10 岁在 10-14 带"
        );
        assert_eq!(view.period.age_bands[band("10-14")].natural_deaths, 0);
    }

    #[test]
    fn natural_cause_is_an_analysis_convention_not_a_medical_claim() {
        for cause in [
            DeathCause::Hunger,
            DeathCause::OldAge,
            DeathCause::Natural,
            DeathCause::Disease,
            DeathCause::Fate,
            DeathCause::Maternal,
            DeathCause::Infant,
        ] {
            assert!(is_natural_cause(cause), "{cause:?} 应计入自然口径");
        }
        for cause in [
            DeathCause::Unknown,
            DeathCause::War,
            DeathCause::Exploration,
        ] {
            assert!(!is_natural_cause(cause), "{cause:?} 不应计入自然口径");
        }
    }
}
