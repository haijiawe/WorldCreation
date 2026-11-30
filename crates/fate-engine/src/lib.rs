//! # fate-engine —— 纯函数命理内核（八字 + 紫微）
//!
//! 本 crate 是 `jobs/JOB-0010-fate-engine/contract.md` 的实现：
//! **无 IO、无时钟、无随机、无 `f64` 进入命盘**，同一 [`BirthInput`] 任意次调用结果逐字节相同。
//!
//! ## 冻结 API（契约 §5）
//!
//! * [`BirthInput`] / [`FateChart`] / [`BaziChart`] / [`Pillar`] / [`ZiweiChart`] / [`Palace`]
//! * [`compute_chart`] —— 唯一入口
//! * [`FateError`]
//!
//! 字段名与顺序严格照抄契约，未做任何 `Option` → 默认值的降级。
//!
//! ## 世界历 → 公历投影（契约缺口，显式声明）
//!
//! 八字与紫微都建立在**地球**天文量（太阳黄经、24 小时时辰）之上，而 `WorldClock` 只有
//! 「一天多少 tick / 一年多少天 / 时区偏移」，没有月份概念。因此 [`compute_chart`] 的投影
//! 规则是：
//!
//! 1. `hours_per_day()` 必须为 24，`days_per_year` 必须为 365 或 366，否则
//!    [`FateError::NotImplemented`]；理由：节气与时辰是地球轨道/自转现象，对任意日长的
//!    外星世界没有定义（契约 §3 的非目标）。
//! 2. `local.day_of_year`（0 基）按**该公历年的真实月长**映射到 `(month, day)`，闰年含 2 月 29 日。
//!    若 `day_of_year` 超出该公历年长度（例如时钟声明 366 天但年份是平年，取 365），
//!    返回 [`FateError::Calendar`] 的 `NotRepresentable`，不做猜测。
//! 3. `local.second` 不参与计算（旧工程同样只有分钟精度），见报告「契约歧义」。
//!
//! ## 确定性
//!
//! 全部算术为 `i64`/`i128` 定点（角度单位微度），不产生任何浮点中间量；
//! 容器只用 `Vec`/定长数组，无 `HashMap` 迭代序。`cargo test` 中的
//! `determinism_100_calls_byte_identical` 用序列化字节做 100 次比较。
//!
//! ## 已知缺口（详见报告）
//!
//! * 真太阳时只用「整小时经度时差」，没有均时差修正（与旧工程一致）；
//! * 紫微的农历月日是**代理值**，闰月无法表达，见 [`ziwei`] 模块文档；
//! * `FateChart::ziwei` 目前恒为 `Some`，`None` 留给将来接入真实农历的切片。

#![forbid(unsafe_code)]

mod astro;
mod bazi;
mod chart;
mod error;
mod luck;

pub mod almanac;
pub mod constants;
pub mod mystic;
pub mod yijing;
pub mod ziwei;

pub use chart::{BaziChart, BirthInput, FateChart, PALACE_COUNT, Palace, Pillar, ZiweiChart};
pub use error::FateError;
pub use luck::{
    AnnualPillar, LUCK_CYCLE_YEARS, LUCK_START_AGE, LuckCycle, LuckDirection, LuckTimeline,
    MAX_ANNUAL_YEARS, MAX_LUCK_CYCLES, advance_pillar, compute_luck, cycle_index,
};
pub use yijing::{
    CastMoment, CastingMethod, ERA_CHAIN_MAX, EraHexagram, HexagramLine, HexagramReading,
    Mulberry32, SituationKind, SituationVerdict, cast_by_numbers, cast_by_time, cast_hexagram,
    cast_meihua_from_seed, era_hexagram_at, hexagram_name, hexagram_of_lines, hexagram_short_name,
    primal_hex_evolution, situation_verdict, trigram_name,
};

use world_domain::{CalendarError, WorldClock};

/// 东经下界（毫度）：-180°。
pub const LONGITUDE_EAST_MIN_MILLI: i32 = -180_000;
/// 东经上界（毫度）：+180°。
pub const LONGITUDE_EAST_MAX_MILLI: i32 = 180_000;
/// 北纬下界（毫度）：-90°。
pub const LATITUDE_NORTH_MIN_MILLI: i32 = -90_000;
/// 北纬上界（毫度）：+90°。
pub const LATITUDE_NORTH_MAX_MILLI: i32 = 90_000;

/// 时区偏移的合理上界（分钟），超出视为时钟参数不可表示。
const MAX_TIME_ZONE_MINUTES: i64 = 24 * 60;

/// 生成命盘的引擎版本（crate 版本）。
///
/// 由导出清单记录：同一份 `(world, being)` 在不同引擎版本下可能给出不同命盘，
/// 而磁盘上的 `chart.json` 只说明"算出了什么"，不说明"谁算的"。把版本钉在清单里，
/// 审计者才知道该用哪一版引擎复算。这里用 `CARGO_PKG_VERSION` 而非另立常量，
/// 是为了让"引擎版本"在全仓只有一处定义。
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 命盘 JSON 的结构版本。
///
/// 只随 [`FateChart`] 的**可观察形状**变化（增删字段、改字段含义）而升；
/// 纯算法修正（同样的输入给出不同数值）升 [`ENGINE_VERSION`]，不动它。
/// `chart.json` 是导出物的一部分，读者据此判断能否解析。
pub const CHART_SCHEMA_VERSION: u32 = 1;

/// 某一公历年的天数（365 或 366）。
///
/// 导出层要从稳定的世界事实推出一个"代理生日"，其中年份必须与世界的
/// `days_per_year` 相符（否则 [`compute_chart`] 会以
/// [`FateError::Calendar`] 拒绝）；把闰年规则以纯函数暴露在这里，
/// 调用方就不必在别的 crate 里再实现一份公历。
#[must_use]
pub fn civil_year_days(year: u32) -> u32 {
    astro::days_in_year(year)
}

/// 某一公历年的年柱。
///
/// 这是 [`crate::compute_luck`] 用来生成逐流年的纯函数，也是命理层唯一
/// 从年份直接取干支的入口；年柱以 1864 年甲子为基准，按六十甲子循环。
pub fn annual_pillar(year: i64) -> Pillar {
    bazi::year_pillar(year)
}

/// 计算命盘（契约 §5 的唯一入口）。
///
/// 纯函数：不读环境、不取时钟、不写任何状态；`input` 只被读取。
///
/// # 错误
///
/// * 经度/纬度越界 → [`FateError::InvalidLongitude`] / [`FateError::InvalidLatitude`]
///   （**绝不夹取**）；
/// * `WorldClock` 或 `LocalDateTime` 不合法 → [`FateError::Calendar`]；
/// * 非地球日历（非 24 小时日 / 年长不是 365 或 366）→ [`FateError::NotImplemented`]。
///
/// # 示例
///
/// ```
/// use fate_engine::{compute_chart, BirthInput, FateError};
/// use world_domain::{LocalDateTime, WorldClock, WorldId};
///
/// let input = BirthInput {
///     world_id: WorldId::from_bytes([7; 16]),
///     local: LocalDateTime {
///         year: 2024,
///         day_of_year: 34, // 2024-02-04，立春当日
///         hour: 17,
///         minute: 0,
///         second: 0,
///         is_epoch_boundary: false,
///     },
///     clock: WorldClock {
///         day_length_ticks: 86_400,
///         ticks_per_hour: 3_600,
///         days_per_year: 366,
///         epoch_name: "earth".to_string(),
///         epoch_start_tick: world_domain::Tick::ZERO,
///         time_zone_offset_ticks: 28_800, // UTC+8
///     },
///     longitude_east_milli: 120_000,
///     latitude_north_milli: 39_900,
/// };
/// let chart = compute_chart(&input).expect("valid input");
/// assert_eq!(chart.bazi.year_pillar.to_gz(), "甲辰");
/// assert_eq!(chart.bazi.month_pillar.to_gz(), "丙寅");
/// assert_eq!(chart.ziwei.as_ref().map(|z| z.palaces.len()), Some(12));
/// assert_eq!(compute_chart(&input).unwrap(), chart); // 重复调用逐位相同
/// # let _ = FateError::NotImplemented { feature: "demo" };
/// ```
pub fn compute_chart(input: &BirthInput) -> Result<FateChart, FateError> {
    if !(LONGITUDE_EAST_MIN_MILLI..=LONGITUDE_EAST_MAX_MILLI).contains(&input.longitude_east_milli)
    {
        return Err(FateError::InvalidLongitude {
            value: input.longitude_east_milli,
        });
    }
    if !(LATITUDE_NORTH_MIN_MILLI..=LATITUDE_NORTH_MAX_MILLI).contains(&input.latitude_north_milli)
    {
        return Err(FateError::InvalidLatitude {
            value: input.latitude_north_milli,
        });
    }

    let clock = &input.clock;
    clock.validate()?;
    let hours_per_day = clock.hours_per_day()?;

    let local = &input.local;
    if local.year == 0 {
        return Err(CalendarError::NotRepresentable {
            field: "year",
            value: 0,
        }
        .into());
    }
    if u32::from(local.hour) >= hours_per_day {
        return Err(CalendarError::NotRepresentable {
            field: "hour",
            value: i128::from(local.hour),
        }
        .into());
    }
    if local.minute >= 60 {
        return Err(CalendarError::NotRepresentable {
            field: "minute",
            value: i128::from(local.minute),
        }
        .into());
    }
    if local.second >= 60 {
        return Err(CalendarError::NotRepresentable {
            field: "second",
            value: i128::from(local.second),
        }
        .into());
    }
    if local.day_of_year >= clock.days_per_year {
        return Err(CalendarError::NotRepresentable {
            field: "day_of_year",
            value: i128::from(local.day_of_year),
        }
        .into());
    }

    // 地球投影：节气与时辰只对 24 小时日、365/366 日年成立。
    if hours_per_day != 24 {
        return Err(FateError::NotImplemented {
            feature: "bazi: non-24-hour world clock",
        });
    }
    if !matches!(clock.days_per_year, 365 | 366) {
        return Err(FateError::NotImplemented {
            feature: "bazi: year length other than 365/366 days",
        });
    }

    let (month, day) = astro::month_day_from_day_of_year(local.year, u32::from(local.day_of_year))
        .ok_or(CalendarError::NotRepresentable {
            field: "day_of_year",
            value: i128::from(local.day_of_year),
        })?;

    let tz_minutes = time_zone_minutes(clock)?;
    let civil = bazi::CivilDateTime {
        year: local.year,
        month,
        day,
        hour: local.hour,
        minute: local.minute,
    };
    let analysis = bazi::analyze(civil, input.longitude_east_milli, tz_minutes);

    // 紫微：本切片用代理农历（节令月 + 距节气的日数），见 `ziwei` 模块文档。
    // `None` 保留给「日历无法安置出生时辰」的情形；当前 24h 时钟恒可安置，故恒为 Some。
    let forward = ziwei::is_yang_stem(analysis.chart.year_pillar.stem);
    let ziwei_chart = ziwei::ziwei_from_solar_proxy(
        analysis.chart.year_pillar.stem,
        analysis.month_branch,
        analysis.solar_longitude_udeg,
        analysis.chart.hour_pillar.branch,
        forward,
    );

    Ok(FateChart {
        input: input.clone(),
        bazi: analysis.chart,
        ziwei: Some(ziwei_chart),
    })
}

/// `WorldClock` 的时区偏移折算成分钟（四舍五入，东正西负）。
fn time_zone_minutes(clock: &WorldClock) -> Result<i32, FateError> {
    let ticks_per_hour = i64::from(clock.ticks_per_hour);
    let offset_ticks = i64::from(clock.time_zone_offset_ticks);
    let minutes = astro::div_round_half_up(offset_ticks * 60, ticks_per_hour);
    if minutes.abs() > MAX_TIME_ZONE_MINUTES {
        return Err(CalendarError::NotRepresentable {
            field: "time_zone_offset_ticks",
            value: i128::from(clock.time_zone_offset_ticks),
        }
        .into());
    }
    i32::try_from(minutes).map_err(|_| {
        CalendarError::NotRepresentable {
            field: "time_zone_offset_ticks",
            value: i128::from(clock.time_zone_offset_ticks),
        }
        .into()
    })
}
