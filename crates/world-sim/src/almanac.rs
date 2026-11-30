//! 世界时间的历法投影：节气与月相（R36）。
//!
//! 只读：把权威 tick 投影成本地公历时刻，再交给 [`fate_engine::almanac`] 求节气与月相。
//! 不写 `WorldState`、不改 schema、不参与任何裁决，所以不产生新的 `state_hash`。
//!
//! 边界：只支持 24 小时的本地日。世界历若把一天定义成 48 小时，「当地 14 点」与
//! 太阳时不再一一对应，本投影返回 [`SkyWatchError::NonStandardDay`]，不静默截断。

use world_domain::calendar::CalendarError;
use world_domain::civil::{CivilTime, civil_time_at};
use world_domain::{Tick, WorldClock};

pub use fate_engine::almanac::{MoonPhase, SolarTerm};

/// 一个 tick 的天空投影：当地公历时刻 + 节气 + 月相。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkyWatch {
    /// 当地公历时刻。
    pub civil_time: CivilTime,
    /// 当地 UTC 偏移，分钟（由 [`WorldClock::time_zone_offset_ticks`] 折算）。
    pub tz_minutes: i32,
    /// 此刻所处节气。
    pub solar_term: SolarTerm,
    /// 此刻月相；`None` 表示这个世界没有卫星（`Celestial.moon = None`）。
    pub moon: Option<MoonPhase>,
}

/// 天空投影为何失败。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkyWatchError {
    /// 世界历投影失败。
    #[error("calendar projection failed: {0}")]
    Calendar(#[from] CalendarError),
    /// 本地日不是 24 小时，节气/月相没有意义。
    #[error("local day is {hours} hours, almanac projection needs 24")]
    NonStandardDay {
        /// 该时钟的本地小时数。
        hours: u32,
    },
    /// 时区偏移折算成分钟后超出 `i32`。
    #[error("time zone offset {ticks} ticks is not representable in minutes")]
    OffsetOutOfRange {
        /// 原始 tick 偏移。
        ticks: i32,
    },
    /// 节气/月相投影失败。
    #[error(transparent)]
    Almanac(#[from] fate_engine::almanac::AlmanacError),
}

/// 把世界 tick 投影成当地公历时刻、节气与月相。
///
/// # Errors
///
/// 见 [`SkyWatchError`]：日历投影失败、本地日非 24 小时、偏移溢出、日期非法。
pub fn sky_watch(
    clock: &WorldClock,
    celestial: &crate::celestial::Celestial,
    tick: Tick,
) -> Result<SkyWatch, SkyWatchError> {
    let hours = clock.hours_per_day()?;
    if hours != 24 {
        return Err(SkyWatchError::NonStandardDay { hours });
    }

    let civil_time = civil_time_at(clock, tick)?;
    let offset_minutes =
        i64::from(clock.time_zone_offset_ticks) * 60 / i64::from(clock.ticks_per_hour);
    let tz_minutes =
        i32::try_from(offset_minutes).map_err(|_| SkyWatchError::OffsetOutOfRange {
            ticks: clock.time_zone_offset_ticks,
        })?;

    let date = civil_time.date;
    let solar_term = fate_engine::almanac::solar_term_at(
        u32::try_from(date.year).unwrap_or(0),
        date.month,
        date.day,
        civil_time.hour,
        civil_time.minute,
        tz_minutes,
    )?;
    let moon = match celestial.moon {
        Some(orbit) => Some(fate_engine::almanac::moon_phase_at(
            &orbit,
            u32::try_from(date.year).unwrap_or(0),
            date.month,
            date.day,
            civil_time.hour,
            civil_time.minute,
            tz_minutes,
        )?),
        None => None,
    };

    Ok(SkyWatch {
        civil_time,
        tz_minutes,
        solar_term,
        moon,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::Tick;

    use crate::celestial::Celestial;

    fn default_clock() -> WorldClock {
        WorldClock {
            day_length_ticks: 86_400,
            ticks_per_hour: 3_600,
            days_per_year: 365,
            epoch_name: "test".to_string(),
            epoch_start_tick: Tick::ZERO,
            time_zone_offset_ticks: 0,
        }
    }

    #[test]
    fn tick_zero_projects_to_the_epoch_sky() {
        let watch = sky_watch(&default_clock(), &Celestial::REAL_EARTH, Tick::ZERO)
            .expect("tick 0 is projectable");
        assert_eq!(watch.civil_time.date.iso_string(), "1978-01-01");
        assert_eq!(watch.civil_time.hour, 0);
        assert_eq!(watch.tz_minutes, 0);
        assert_eq!(watch.solar_term.name, "冬至");
        assert!(watch.moon.expect("现实地球有月亮").fraction_permille < 1000);
    }

    #[test]
    fn one_year_later_returns_to_the_same_term() {
        let clock = default_clock();
        let start = sky_watch(&clock, &Celestial::REAL_EARTH, Tick::ZERO).expect("projectable");
        let year = sky_watch(&clock, &Celestial::REAL_EARTH, Tick::new(8_760 * 3_600))
            .expect("projectable");
        assert_eq!(year.civil_time.date.iso_string(), "1979-01-01");
        assert_eq!(year.solar_term.index, start.solar_term.index);
    }

    #[test]
    fn every_quarter_of_the_year_is_a_different_term() {
        let clock = default_clock();
        let mut names = Vec::new();
        for day in [0u64, 91, 182, 274] {
            let tick = Tick::new(day * 86_400);
            names.push(
                sky_watch(&clock, &Celestial::REAL_EARTH, tick)
                    .expect("projectable")
                    .solar_term
                    .name,
            );
        }
        assert_eq!(names.len(), 4);
        assert!(names.iter().all(|name| !name.is_empty()));
        names.dedup();
        assert_eq!(names.len(), 4, "quarters must not collapse to one term");
    }

    #[test]
    fn non_standard_day_is_refused() {
        let mut clock = default_clock();
        clock.day_length_ticks = 48 * 3_600;
        let error = sky_watch(&clock, &Celestial::REAL_EARTH, Tick::ZERO)
            .expect_err("48h day must be refused");
        assert_eq!(error, SkyWatchError::NonStandardDay { hours: 48 });
    }
}
