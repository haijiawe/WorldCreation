//! 八字：四柱（年月日时）+ 五行计数。
//!
//! 算法唯一来源是旧工程的**开普勒兜底路径**
//! `packages/fate-core/src/bazi/baziValidators.ts:108-154`
//! （`computeKeplerFourPillars`）及其依赖的
//! `baziCalculators/{astronomy,nayin}.ts`；旧工程首选路径依赖 npm 包
//! `lunar-typescript`，而本 crate 的依赖是冻结的（只准 `world-domain` / `serde` /
//! `thiserror`），故不可移植。两条路径在契约测试判例上结果一致（见 `tests/bazi_external.rs`）。
//!
//! 排盘流程（与旧工程逐步对应）：
//!
//! 1. 真太阳时：`solar = civil + (round(经度/15) − 时区小时)·60 分钟`
//!    （`baziValidators.ts:23-37` `toLocalSolarTime`，其中常数 `STANDARD_TIMEZONE = 8`
//!    换成 `WorldClock` 声明的时区）；
//! 2. 晚子时：`solarHour >= 23` 时日柱进一位、时支归子（`ziRule = "standard"`）；
//! 3. 太阳黄经 λ 由**原始**民用时刻算（`baziValidators.ts:127`）；
//! 4. 年柱：λ < 315°（立春）则年减一（`astronomy.ts:139-143`）；
//! 5. 月柱：节令月支 + 五虎遁（`astronomy.ts:397-423`）；
//! 6. 日柱：儒略日差 → 六十甲子（`astronomy.ts:362-365`）；
//! 7. 时柱：五鼠遁（`nayin.ts:124-135`）；
//! 8. 五行计数：四柱干支本气各计 1（`penalties.ts:138-147` `countWuXingSimple`）。

use crate::astro;
use crate::chart::{BaziChart, Pillar};
use crate::constants::{
    BRANCH_COUNT, BRANCH_ELEMENT, CYCLE_COUNT, ELEMENT_COUNT, MONTH_STEM_BASE, STEM_COUNT,
    STEM_ELEMENT,
};

/// 命盘计算所需的公历投影（由 `lib.rs` 从 `WorldClock` + `LocalDateTime` 得到）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CivilDateTime {
    /// 公历年。
    pub year: u32,
    /// 公历月，1..=12。
    pub month: u8,
    /// 公历日，1..=31。
    pub day: u8,
    /// 本地整点小时，0..=23（地球日）。
    pub hour: u8,
    /// 本地分钟，0..=59。
    pub minute: u8,
}

/// 八字中间量：命盘 + 紫微布星需要的节令月信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BaziAnalysis {
    /// 四柱与五行计数。
    pub chart: BaziChart,
    /// 节令月地支索引（子 = 0），即该时刻所处「节气月」。
    pub month_branch: u8,
    /// 该时刻的太阳视黄经，单位微度。
    pub solar_longitude_udeg: i64,
}

/// 六十甲子索引 → [`Pillar`]。
fn pillar_from_cycle_index(index: usize) -> Pillar {
    let index = index % CYCLE_COUNT;
    Pillar {
        // index < 60 ⇒ 下面两个取模结果 < 10 / < 12，收窄不会失败。
        stem: u8::try_from(index % STEM_COUNT).unwrap_or(0),
        branch: u8::try_from(index % BRANCH_COUNT).unwrap_or(0),
    }
}

/// 年柱：1864 年（甲子）为基准，按 60 循环（`astronomy.ts:425-435`）。
pub(crate) fn year_pillar(year: i64) -> Pillar {
    let index = (year - 1864).rem_euclid(CYCLE_COUNT as i64);
    pillar_from_cycle_index(usize::try_from(index).unwrap_or(0))
}

/// 日柱：以 1900-01-01（甲戌，index 10）为基准的六十循环（`astronomy.ts:362-365`）。
fn day_pillar(jd: i64) -> Pillar {
    let epoch = astro::jd_from_date(1900, 1, 1);
    let days = jd - epoch;
    let index = (days + 10).rem_euclid(CYCLE_COUNT as i64);
    pillar_from_cycle_index(usize::try_from(index).unwrap_or(0))
}

/// 月柱：节令月支 + 五虎遁（`astronomy.ts:411-423`）。
pub(crate) fn month_pillar(year_stem: u8, lambda_udeg: i64) -> Pillar {
    let branch = astro::month_branch_from_udeg(lambda_udeg);
    let stem_base = MONTH_STEM_BASE[usize::from(year_stem) % STEM_COUNT];
    let month_number = (u16::from(branch) + 10) % 12;
    let stem = (u16::from(stem_base) + month_number) % 10;
    // branch < 12、stem < 10，收窄不会失败。
    Pillar {
        stem: u8::try_from(stem).unwrap_or(0),
        branch,
    }
}

/// 时柱：五鼠遁（`nayin.ts:124-135`）。
pub(crate) fn hour_pillar(day_stem: u8, hour: u8) -> Pillar {
    let branch = astro::hour_branch_from_hour(hour);
    let branch_group = (usize::from(day_stem) % 5) as u16;
    let stem = (branch_group * 2 + u16::from(branch)) % 10;
    Pillar {
        stem: u8::try_from(stem).unwrap_or(0),
        branch,
    }
}

/// 五行计数：四柱天干、地支本气各计 1（`penalties.ts:138-147`）。
fn element_counts(pillars: &[Pillar; 4]) -> [u16; ELEMENT_COUNT] {
    let mut counts = [0u16; ELEMENT_COUNT];
    for pillar in pillars {
        let stem_index = usize::from(pillar.stem) % STEM_COUNT;
        let branch_index = usize::from(pillar.branch) % BRANCH_COUNT;
        let stem_element = usize::from(STEM_ELEMENT[stem_index]);
        let branch_element = usize::from(BRANCH_ELEMENT[branch_index]);
        if let Some(slot) = counts.get_mut(stem_element) {
            *slot += 1;
        }
        if let Some(slot) = counts.get_mut(branch_element) {
            *slot += 1;
        }
    }
    counts
}

/// 计算八字命盘。
///
/// `tz_minutes` 为该世界的时区偏移（分钟，东正西负），由调用方从 [`WorldClock`] 折算；
/// `lib.rs` 已保证时钟是 24 小时制地球日、`civil` 已通过公历投影。
pub(crate) fn analyze(
    civil: CivilDateTime,
    longitude_east_milli: i32,
    tz_minutes: i32,
) -> BaziAnalysis {
    // 1. 真太阳时：经度每 15° 一小时，四舍五入到整小时（JS `Math.round` 语义）。
    let longitude_hours = astro::div_round_half_up(i64::from(longitude_east_milli), 15_000);
    let shift_minutes = longitude_hours * 60 - i64::from(tz_minutes);

    let jd_civil = astro::jd_from_date(civil.year, civil.month, civil.day);
    let local_minutes = i64::from(civil.hour) * 60 + i64::from(civil.minute);
    let solar_total = local_minutes + shift_minutes;
    let day_delta = solar_total.div_euclid(1440);
    let solar_minute_of_day = solar_total.rem_euclid(1440);
    let jd_solar = jd_civil + day_delta;
    let (solar_year, solar_month, _) = astro::civil_from_jd(jd_solar);
    // solar_minute_of_day ∈ [0, 1440) ⇒ hour ∈ [0, 24)，收窄不会失败。
    let solar_hour = u8::try_from(solar_minute_of_day / 60).unwrap_or(0);

    // 2. 太阳视黄经：仍用**原始**民用时刻（`baziValidators.ts:127`），时区取世界时钟。
    let lambda = astro::solar_longitude_udeg(
        civil.year,
        civil.month,
        civil.day,
        civil.hour,
        civil.minute,
        tz_minutes,
    );

    // 3. 年柱：立春换年（比较对象是**调整后**的公历月，与旧工程一致）。
    let year_for_pillar = if astro::is_before_lichun(solar_month, lambda) {
        i64::from(solar_year) - 1
    } else {
        i64::from(solar_year)
    };
    let year = year_pillar(year_for_pillar);

    // 4. 月柱：节令月支 + 五虎遁。
    let month = month_pillar(year.stem, lambda);

    // 5. 日柱：晚子时（23:00 起）进一日。
    let is_late_zi = solar_hour >= 23;
    let effective_jd = if is_late_zi { jd_solar + 1 } else { jd_solar };
    let day = day_pillar(effective_jd);

    // 6. 时柱：五鼠遁，日干取调整后的日柱。
    let hour = hour_pillar(day.stem, solar_hour);

    let pillars = [year, month, day, hour];
    BaziAnalysis {
        chart: BaziChart {
            year_pillar: year,
            month_pillar: month,
            day_pillar: day,
            hour_pillar: hour,
            element_counts: element_counts(&pillars),
        },
        month_branch: month.branch,
        solar_longitude_udeg: lambda,
    }
}
