//! 边界与错误路径：闰月、月末、子时跨日、立春交界、经纬度越界、非地球日历。

mod common;

use common::{chart_at, gz, input_at};
use fate_engine::{
    FateError, LATITUDE_NORTH_MAX_MILLI, LATITUDE_NORTH_MIN_MILLI, LONGITUDE_EAST_MAX_MILLI,
    LONGITUDE_EAST_MIN_MILLI, compute_chart,
};

// ---------------------------------------------------------------------------
// 月份边界
// ---------------------------------------------------------------------------

/// 月末：2024-02-28 → 02-29（闰日）→ 03-01，日柱必须逐日推进一位。
#[test]
fn month_end_in_leap_year_advances_day_pillar() {
    let first = chart_at(2024, 2, 28, 12, 0).bazi.day_pillar;
    let second = chart_at(2024, 2, 29, 12, 0).bazi.day_pillar;
    let third = chart_at(2024, 3, 1, 12, 0).bazi.day_pillar;
    assert_eq!(
        (usize::from(second.stem), usize::from(second.branch)),
        (
            (usize::from(first.stem) + 1) % 10,
            (usize::from(first.branch) + 1) % 12
        ),
        "02-29 must be the day after 02-28"
    );
    assert_eq!(
        (usize::from(third.stem), usize::from(third.branch)),
        (
            (usize::from(second.stem) + 1) % 10,
            (usize::from(second.branch) + 1) % 12
        ),
        "03-01 must be the day after 02-29"
    );
}

/// 平年年末：2023-12-31 与 2024-01-01 相邻，日柱推进一位（跨年不断链）。
#[test]
fn year_end_2023_to_2024_advances_day_pillar() {
    let last = chart_at(2023, 12, 31, 12, 0).bazi.day_pillar;
    let first = chart_at(2024, 1, 1, 12, 0).bazi.day_pillar;
    assert_eq!(
        (usize::from(first.stem), usize::from(first.branch)),
        (
            (usize::from(last.stem) + 1) % 10,
            (usize::from(last.branch) + 1) % 12
        )
    );
}

/// 闰月（农历闰四月，2020-06-01）：节令月仍是巳月，四柱与库一致；
/// 农历闰月本身在本切片无法表达（代理农历归入基月，见报告「未验证清单」）。
#[test]
fn leap_lunar_month_falls_back_to_base_month() {
    let chart = chart_at(2020, 6, 1, 20, 0);
    assert_eq!(gz(&chart), "庚子 辛巳 乙亥 丙戌");
    // 节令月 = 巳（编码 5），对应代理农历月 4（闰四月的基月）。
    assert_eq!(chart.bazi.month_pillar.branch, 5, "巳月");
    // 同一节令月内、农历五月的时刻（2020-06-21 芒种后）必须换到午月。
    let next_month = chart_at(2020, 6, 21, 20, 0);
    assert_eq!(next_month.bazi.month_pillar.branch, 6, "午月");
    assert_ne!(
        chart.bazi.month_pillar, next_month.bazi.month_pillar,
        "节令月切换必须改变月柱"
    );
}

// ---------------------------------------------------------------------------
// 子时跨日
// ---------------------------------------------------------------------------

/// 子时跨日：22:59 属当日，23:00 起日柱进一位（`ziRule = standard`）。
#[test]
fn late_zi_hour_rolls_the_day_pillar() {
    let before = chart_at(2024, 3, 15, 22, 59).bazi.day_pillar;
    let after = chart_at(2024, 3, 15, 23, 0).bazi.day_pillar;
    assert_eq!(gz(&chart_at(2024, 3, 15, 23, 30)), "甲辰 丁卯 己卯 甲子");
    assert_eq!(
        (usize::from(after.stem), usize::from(after.branch)),
        (
            (usize::from(before.stem) + 1) % 10,
            (usize::from(before.branch) + 1) % 12
        ),
        "23:00 must roll the day pillar forward"
    );
    // 时支恒为子。
    assert_eq!(chart_at(2024, 3, 15, 23, 0).bazi.hour_pillar.branch, 0);
}

/// 子时跨月：1 月 31 日 23:30 的日柱必须等于 2 月 1 日（而不是 1 月 31 日）的日柱。
#[test]
fn late_zi_hour_crosses_month_boundary() {
    let late = chart_at(2024, 1, 31, 23, 30).bazi.day_pillar;
    let next_day_noon = chart_at(2024, 2, 1, 12, 0).bazi.day_pillar;
    assert_eq!(late, next_day_noon);
}

// ---------------------------------------------------------------------------
// 立春交界
// ---------------------------------------------------------------------------

/// 立春 2024-02-04 16:27:07（北京时间，公开历表）：16:00 仍在癸卯年乙丑月，
/// 17:00 已进甲辰年丙寅月。年柱与月柱必须同步切换。
#[test]
fn lichun_boundary_switches_year_and_month() {
    let before = chart_at(2024, 2, 4, 16, 0);
    let after = chart_at(2024, 2, 4, 17, 0);
    assert_eq!(gz(&before), "癸卯 乙丑 戊戌 庚申");
    assert_eq!(gz(&after), "甲辰 丙寅 戊戌 辛酉");
    assert_ne!(before.bazi.year_pillar, after.bazi.year_pillar);
    assert_ne!(before.bazi.month_pillar, after.bazi.month_pillar);
    // 日柱与时柱同一天内只随时辰变化：日柱不变。
    assert_eq!(before.bazi.day_pillar, after.bazi.day_pillar);
}

/// 立春之前的 1 月必须用上一干支年（2024-01-15 属癸卯年）。
#[test]
fn january_before_lichun_uses_previous_year_pillar() {
    let chart = chart_at(2024, 1, 15, 12, 0);
    assert_eq!(chart.bazi.year_pillar.to_gz(), "癸卯");
}

// ---------------------------------------------------------------------------
// 经纬度越界：一律 Err，绝不夹取
// ---------------------------------------------------------------------------

/// 经度越界（±180.001°）必须报 `InvalidLongitude`，且保留原始值。
#[test]
fn longitude_out_of_range_is_rejected() {
    for value in [
        LONGITUDE_EAST_MAX_MILLI + 1,
        LONGITUDE_EAST_MIN_MILLI - 1,
        i32::MAX,
        i32::MIN,
    ] {
        let mut input = input_at(2000, 1, 1, 0, 0);
        input.longitude_east_milli = value;
        match compute_chart(&input) {
            Err(FateError::InvalidLongitude { value: reported }) => assert_eq!(reported, value),
            other => panic!("longitude {value} must be InvalidLongitude, got {other:?}"),
        }
    }
}

/// 纬度越界（±90.001°）必须报 `InvalidLatitude`，且保留原始值。
#[test]
fn latitude_out_of_range_is_rejected() {
    for value in [
        LATITUDE_NORTH_MAX_MILLI + 1,
        LATITUDE_NORTH_MIN_MILLI - 1,
        i32::MAX,
        i32::MIN,
    ] {
        let mut input = input_at(2000, 1, 1, 0, 0);
        input.latitude_north_milli = value;
        match compute_chart(&input) {
            Err(FateError::InvalidLatitude { value: reported }) => assert_eq!(reported, value),
            other => panic!("latitude {value} must be InvalidLatitude, got {other:?}"),
        }
    }
}

/// 边界值本身是合法的（闭区间）：±180° / ±90° 都必须成功。
#[test]
fn range_boundaries_are_inclusive() {
    for value in [LONGITUDE_EAST_MAX_MILLI, LONGITUDE_EAST_MIN_MILLI] {
        let mut input = input_at(2000, 1, 1, 0, 0);
        input.longitude_east_milli = value;
        assert!(
            compute_chart(&input).is_ok(),
            "longitude {value} must be accepted"
        );
    }
    for value in [LATITUDE_NORTH_MAX_MILLI, LATITUDE_NORTH_MIN_MILLI] {
        let mut input = input_at(2000, 1, 1, 0, 0);
        input.latitude_north_milli = value;
        assert!(
            compute_chart(&input).is_ok(),
            "latitude {value} must be accepted"
        );
    }
}

/// 经纬度同时越界时，先报经度（校验顺序稳定，便于排查）。
#[test]
fn longitude_is_checked_before_latitude() {
    let mut input = input_at(2000, 1, 1, 0, 0);
    input.longitude_east_milli = 200_000;
    input.latitude_north_milli = 200_000;
    assert!(matches!(
        compute_chart(&input),
        Err(FateError::InvalidLongitude { .. })
    ));
}

// ---------------------------------------------------------------------------
// 非地球日历 / 不可表示输入
// ---------------------------------------------------------------------------

/// 非 24 小时日 → `NotImplemented`（节气与时辰对任意日长没有定义）。
#[test]
fn non_24_hour_clock_is_not_implemented() {
    let mut input = input_at(2024, 1, 1, 0, 0);
    input.clock.day_length_ticks = 40 * 3_600;
    match compute_chart(&input) {
        Err(FateError::NotImplemented { feature }) => {
            assert!(feature.contains("non-24-hour"), "feature: {feature}");
        }
        other => panic!("40-hour day must be NotImplemented, got {other:?}"),
    }
}

/// 年长不是 365/366 → `NotImplemented`。
#[test]
fn non_earth_year_length_is_not_implemented() {
    let mut input = input_at(2024, 1, 1, 0, 0);
    input.clock.days_per_year = 400;
    match compute_chart(&input) {
        Err(FateError::NotImplemented { feature }) => {
            assert!(feature.contains("365"), "feature: {feature}");
        }
        other => panic!("400-day year must be NotImplemented, got {other:?}"),
    }
}

/// `day_of_year` 超出该公历年长度 → `Calendar(NotRepresentable)`，不猜测。
#[test]
fn day_of_year_beyond_calendar_is_not_representable() {
    let mut input = input_at(2023, 12, 31, 12, 0);
    input.clock.days_per_year = 366; // 时钟声明 366 天，但 2023 年只有 365 天
    input.local.day_of_year = 365;
    match compute_chart(&input) {
        Err(FateError::Calendar(world_domain::CalendarError::NotRepresentable {
            field, ..
        })) => {
            assert_eq!(field, "day_of_year");
        }
        other => panic!("day_of_year 365 in 2023 must be NotRepresentable, got {other:?}"),
    }
}

/// 时钟不合法（`ticks_per_hour` 不整除 3600）→ `Calendar(InvalidClock)`。
#[test]
fn invalid_clock_is_reported() {
    let mut input = input_at(2024, 1, 1, 0, 0);
    input.clock.ticks_per_hour = 7;
    assert!(matches!(
        compute_chart(&input),
        Err(FateError::Calendar(
            world_domain::CalendarError::InvalidClock { .. }
        ))
    ));
}

/// 年份 0 / 分钟 60 / 小时 24 都属于不可表示输入。
#[test]
fn unrepresentable_local_fields_are_reported() {
    let mut zero_year = input_at(2024, 1, 1, 0, 0);
    zero_year.local.year = 0;
    assert!(matches!(
        compute_chart(&zero_year),
        Err(FateError::Calendar(
            world_domain::CalendarError::NotRepresentable { field: "year", .. }
        ))
    ));

    let mut bad_minute = input_at(2024, 1, 1, 0, 0);
    bad_minute.local.minute = 60;
    assert!(matches!(
        compute_chart(&bad_minute),
        Err(FateError::Calendar(
            world_domain::CalendarError::NotRepresentable {
                field: "minute",
                ..
            }
        ))
    ));

    let mut bad_hour = input_at(2024, 1, 1, 0, 0);
    bad_hour.local.hour = 24;
    assert!(matches!(
        compute_chart(&bad_hour),
        Err(FateError::Calendar(
            world_domain::CalendarError::NotRepresentable { field: "hour", .. }
        ))
    ));
}

/// 时区偏移超出 ±24 小时 → `Calendar(NotRepresentable)`。
#[test]
fn oversized_time_zone_is_rejected() {
    let mut input = input_at(2024, 1, 1, 0, 0);
    input.clock.time_zone_offset_ticks = 100_000; // ≈ 27.8 小时
    assert!(matches!(
        compute_chart(&input),
        Err(FateError::Calendar(
            world_domain::CalendarError::NotRepresentable {
                field: "time_zone_offset_ticks",
                ..
            }
        ))
    ));
}
