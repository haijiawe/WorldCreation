//! 真实公历投影（`CAP-017`）：把连续日号展开成 Gregorian 年月日。
//!
//! [`crate::calendar::WorldClock`] 的年长是固定的（`days_per_year`，默认 365、无闰年），
//! 它给出的是**世界内**的年编号与日内时间；本模块给的是**现实参照**坐标：按 Gregorian
//! 规则（4 年一闰、100 年不闰、400 年再闰）把「纪元起第 N 天」展开成 `年-月-日` 与星期。
//! 两者都从 [`Tick`] 派生、都不写回状态，tick 仍是唯一权威。
//!
//! 纪元固定为 **1978-01-01**：这是仓库里 Alptal 校准数据（EnviDat `10.16904/envidat.380`）
//! 的起点，见 `docs/design/world-engine-20261124/data/real/README.md`。本批把它做成常量，
//! 因此不改 [`WorldClock`]、不升 schema、不改任何 `state_hash`；将来要多世界各自配纪元，
//! 再走 `WorldMeta` 的「只增不改」加字段并升 schema。
//!
//! 算法是 Howard Hinnant 的 `days_from_civil` / `civil_from_days` 整数版本，不用浮点、
//! 不查表、不依赖平台 `libm`，因此每个平台逐位相同。

use crate::Tick;
use crate::calendar::{CalendarError, WorldClock};

/// 公历纪元年份：1978（Alptal 数据起点）。
pub const EPOCH_YEAR: i32 = 1978;

/// 公历纪元月份。
pub const EPOCH_MONTH: u8 = 1;

/// 公历纪元日。
pub const EPOCH_DAY: u8 = 1;

/// 1970-01-01 到 1978-01-01 的天数：8 年含 1972、1976 两个闰日。
const UNIX_TO_CIVIL_EPOCH_DAYS: i64 = 2_922;

/// 一个 Gregorian 日历日期。
///
/// 字段是公有的，因为这是一份展示与校准用的记录，而不是承载不变量的类型：
/// 合法性由 [`days_from_civil`] 与 [`days_in_month`] 回答，本结构不缓存派生值。
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct CivilDate {
    /// 公历年（Gregorian，可为负）。
    pub year: i32,
    /// 公历月，`1..=12`。
    pub month: u8,
    /// 公历日，`1..=31`，上限由年月决定。
    pub day: u8,
}

impl CivilDate {
    /// 该日期所在年是否闰年。
    #[must_use]
    pub fn is_leap_year(self) -> bool {
        is_leap_year(self.year)
    }

    /// 该日期所在月的天数；月份非法时返回 `None`。
    #[must_use]
    pub fn days_in_month(self) -> Option<u8> {
        days_in_month(self.year, self.month)
    }

    /// 该日期是当年第几天（从 1 开始）；日期非法时返回 `None`。
    #[must_use]
    pub fn day_of_year(self) -> Option<u16> {
        let start = days_from_civil(self.year, 1, 1)?;
        let today = days_from_civil(self.year, self.month, self.day)?;
        u16::try_from(today - start + 1).ok()
    }

    /// ISO 8601 星期：`1` = 周一 … `7` = 周日；日期非法时返回 `None`。
    #[must_use]
    pub fn weekday_iso(self) -> Option<u8> {
        days_from_civil(self.year, self.month, self.day).map(weekday_from_days)
    }

    /// `YYYY-MM-DD` 文本（年份按四位补零，负年保留符号）。
    #[must_use]
    pub fn iso_string(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// 公历投影为何失败。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CivilError {
    /// 日号超出 `i32` 年可表示的范围。
    #[error("day {days} is outside the representable civil calendar range")]
    OutOfRange {
        /// 被拒绝的纪元起天数。
        days: i64,
    },
}

/// 判断一个公历年是否闰年（Gregorian 规则）。
///
/// 4 年一闰、100 年不闰、400 年再闰：2000 闰，2100 不闰。
#[must_use]
pub fn is_leap_year(year: i32) -> bool {
    (year.rem_euclid(4) == 0 && year.rem_euclid(100) != 0) || year.rem_euclid(400) == 0
}

/// 某年某月的天数；月份不在 `1..=12` 时返回 `None`。
#[must_use]
pub fn days_in_month(year: i32, month: u8) -> Option<u8> {
    Some(match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => return None,
    })
}

/// 把公历日期换成「1978-01-01 起第几天」；月/日越界时返回 `None`。
///
/// 1978-01-01 返回 `0`，1979-01-01 返回 `365`，1980-02-29 返回 `789`。
#[must_use]
pub fn days_from_civil(year: i32, month: u8, day: u8) -> Option<i64> {
    if day == 0 || day > days_in_month(year, month)? {
        return None;
    }
    Some(days_from_civil_unix(year, month, day) - UNIX_TO_CIVIL_EPOCH_DAYS)
}

/// 第 `days` 天（1978-01-01 为第 0 天）对应的公历日期。
///
/// # Errors
///
/// 年份超出 `i32` 时返回 [`CivilError::OutOfRange`]，不回绕、不截断。
pub fn civil_from_days(days: i64) -> Result<CivilDate, CivilError> {
    let unix = i128::from(days) + i128::from(UNIX_TO_CIVIL_EPOCH_DAYS);
    let (year, month, day) = civil_from_days_unix(unix);
    let year = i32::try_from(year).map_err(|_| CivilError::OutOfRange { days })?;
    Ok(CivilDate { year, month, day })
}

/// 从世界时钟与 tick 投影出公历日期。
///
/// 投影顺序与 [`WorldClock::tick_to_local_datetime`] 一致：先加时区偏移，再减纪元，
/// 再按日长取整日。tick 早于纪元时返回 [`CalendarError::TickOutOfRange`]，不回绕。
///
/// # Errors
///
/// - 时钟未通过 [`WorldClock::validate`] 时返回 [`CalendarError::InvalidClock`]；
/// - 本地 tick 早于纪元、或日号放不进 `i64` 时返回 [`CalendarError::TickOutOfRange`]。
pub fn civil_date_at(clock: &WorldClock, tick: Tick) -> Result<CivilDate, CalendarError> {
    clock.validate()?;
    let local_tick = i128::from(tick.get()) + i128::from(clock.time_zone_offset_ticks);
    let elapsed = local_tick - i128::from(clock.epoch_start_tick.get());
    let elapsed =
        u64::try_from(elapsed).map_err(|_| CalendarError::TickOutOfRange { local_tick })?;
    let day_index = elapsed / u64::from(clock.day_length_ticks);
    let days =
        i64::try_from(day_index).map_err(|_| CalendarError::TickOutOfRange { local_tick })?;
    civil_from_days(days).map_err(|_| CalendarError::TickOutOfRange { local_tick })
}

/// 本地墙钟时刻（R36）：公历日期 + 时:分:秒。
///
/// 与 [`crate::calendar::LocalDateTime`] 的区别：`LocalDateTime` 是**世界历**坐标
/// （纪元第 N 年、当年第几天），本结构是**公历**投影（Gregorian 年月日）。两者都从
/// 同一个 tick 推导，但世界历不闰、公历闰，所以「第 N 年 + 第 D 天」不能直接换成公历。
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct CivilTime {
    /// 公历日期。
    pub date: CivilDate,
    /// 本地小时。
    pub hour: u8,
    /// 本地分钟。
    pub minute: u8,
    /// 本地秒（亚分钟分辨率的时钟按 tick 截断，见 [`WorldClock::tick_to_local_datetime`]）。
    pub second: u16,
}

impl CivilTime {
    /// `YYYY-MM-DD HH:MM:SS` 文本（年份按四位补零，负年保留符号）。
    #[must_use]
    pub fn iso_string(self) -> String {
        format!(
            "{} {:02}:{:02}:{:02}",
            self.date.iso_string(),
            self.hour,
            self.minute,
            self.second
        )
    }
}

/// 从世界时钟与 tick 投影出**公历日期 + 本地时分秒**。
///
/// # Errors
///
/// 与 [`civil_date_at`] 相同：时钟非法、tick 早于纪元或超出可表示范围。
pub fn civil_time_at(clock: &WorldClock, tick: Tick) -> Result<CivilTime, CalendarError> {
    let date = civil_date_at(clock, tick)?;
    let local = clock.tick_to_local_datetime(tick)?;
    Ok(CivilTime {
        date,
        hour: local.hour,
        minute: local.minute,
        second: local.second,
    })
}

/// ISO 星期：`1` = 周一 … `7` = 周日；1978-01-01（第 0 天）是周日。
#[must_use]
pub fn weekday_from_days(days: i64) -> u8 {
    let weekday = (days + 6).rem_euclid(7) + 1;
    u8::try_from(weekday).unwrap_or(1)
}

/// Hinnant 算法：公历日期 → Unix 日号（1970-01-01 为 0）。
fn days_from_civil_unix(year: i32, month: u8, day: u8) -> i64 {
    let y = i64::from(year) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let year_of_era = y - era * 400;
    let month_prime = (i64::from(month) + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Hinnant 算法：Unix 日号 → 公历日期；用 `i128` 防止 `i64` 极值溢出。
fn civil_from_days_unix(days: i128) -> (i128, u8, u8) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (
        year,
        u8::try_from(month).unwrap_or(1),
        u8::try_from(day).unwrap_or(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u8, day: u8) -> CivilDate {
        CivilDate { year, month, day }
    }

    #[test]
    fn epoch_is_1978_01_01_sunday() {
        let epoch = date(1978, 1, 1);
        assert_eq!(days_from_civil(1978, 1, 1), Some(0));
        assert_eq!(civil_from_days(0).expect("epoch"), epoch);
        assert_eq!(epoch.weekday_iso(), Some(7));
        assert_eq!(epoch.day_of_year(), Some(1));
    }

    #[test]
    fn known_anchors_match_python_datetime() {
        let anchors = [
            (date(1978, 12, 31), 364, 7),
            (date(1979, 1, 1), 365, 1),
            (date(1980, 2, 29), 789, 5),
            (date(2000, 2, 29), 8_094, 2),
            (date(2026, 11, 29), 17_864, 7),
            (date(2100, 2, 28), 44_618, 7),
            (date(2100, 3, 1), 44_619, 1),
        ];
        for (expected, days, weekday) in anchors {
            assert_eq!(
                days_from_civil(expected.year, expected.month, expected.day),
                Some(days)
            );
            assert_eq!(civil_from_days(days).expect("anchor"), expected);
            assert_eq!(expected.weekday_iso(), Some(weekday));
        }
    }

    #[test]
    fn leap_years_follow_gregorian_rule() {
        assert!(!is_leap_year(1978));
        assert!(is_leap_year(1980));
        assert!(is_leap_year(2000));
        assert!(!is_leap_year(1900));
        assert!(!is_leap_year(2100));
        assert_eq!(days_in_month(2023, 2), Some(28));
        assert_eq!(days_in_month(2024, 2), Some(29));
        assert_eq!(days_in_month(2000, 2), Some(29));
        assert_eq!(days_in_month(2100, 2), Some(28));
    }

    #[test]
    fn invalid_dates_are_rejected() {
        assert_eq!(days_from_civil(2023, 2, 29), None);
        assert_eq!(days_from_civil(2023, 13, 1), None);
        assert_eq!(days_from_civil(2023, 0, 1), None);
        assert_eq!(days_from_civil(2023, 4, 31), None);
        assert_eq!(days_from_civil(2023, 1, 0), None);
        assert_eq!(days_from_civil(2023, 1, 32), None);
        assert_eq!(days_in_month(2023, 13), None);
    }

    #[test]
    fn every_day_of_48_years_round_trips() {
        let start = days_from_civil(1978, 1, 1).expect("epoch");
        let end = days_from_civil(2026, 12, 31).expect("last day");
        assert_eq!(end - start + 1, 17_897);
        for days in start..=end {
            let civil = civil_from_days(days).expect("in range");
            let back = days_from_civil(civil.year, civil.month, civil.day).expect("valid");
            assert_eq!(back, days, "{civil:?}");
            assert!(civil.day_of_year().expect("day of year") >= 1);
        }
        let mut total = 0_i32;
        for month in 1..=12_u8 {
            total += i32::from(days_in_month(2026, month).expect("month"));
        }
        assert_eq!(total, 365);
        assert_eq!(days_from_civil(2027, 1, 1), Some(end + 1));
    }

    #[test]
    fn clock_projection_matches_epoch_and_year_boundaries() {
        let clock = WorldClock {
            day_length_ticks: 24,
            ticks_per_hour: 1,
            days_per_year: 365,
            epoch_name: "earth".to_owned(),
            epoch_start_tick: Tick::ZERO,
            time_zone_offset_ticks: 0,
        };
        assert_eq!(
            civil_date_at(&clock, Tick::ZERO).expect("tick zero"),
            date(1978, 1, 1)
        );
        assert_eq!(
            civil_date_at(&clock, Tick::new(8_760)).expect("one year"),
            date(1979, 1, 1)
        );
        assert_eq!(
            civil_date_at(&clock, Tick::new(17_864 * 24)).expect("2026-11-29"),
            date(2026, 11, 29)
        );
    }

    #[test]
    fn tick_before_epoch_is_rejected() {
        let clock = WorldClock {
            day_length_ticks: 24,
            ticks_per_hour: 1,
            days_per_year: 365,
            epoch_name: String::new(),
            epoch_start_tick: Tick::new(24),
            time_zone_offset_ticks: 0,
        };
        assert!(matches!(
            civil_date_at(&clock, Tick::ZERO),
            Err(CalendarError::TickOutOfRange { .. })
        ));
    }

    #[test]
    fn civil_time_projects_the_wall_clock() {
        let clock = WorldClock {
            day_length_ticks: 86_400,
            ticks_per_hour: 3_600,
            days_per_year: 365,
            epoch_name: String::new(),
            epoch_start_tick: Tick::ZERO,
            time_zone_offset_ticks: 8 * 3_600,
        };
        let time = civil_time_at(&clock, Tick::new(3_600 + 60 + 1)).expect("projectable");
        assert_eq!(time.date, date(1978, 1, 1));
        assert_eq!((time.hour, time.minute, time.second), (9, 1, 1));
        assert_eq!(time.iso_string(), "1978-01-01 09:01:01");
    }

    #[test]
    fn civil_time_rejects_before_epoch() {
        let clock = WorldClock {
            day_length_ticks: 24,
            ticks_per_hour: 1,
            days_per_year: 365,
            epoch_name: String::new(),
            epoch_start_tick: Tick::new(24),
            time_zone_offset_ticks: 0,
        };
        assert!(civil_time_at(&clock, Tick::ZERO).is_err());
    }
}
