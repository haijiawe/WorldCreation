//! 太阳时间投影（R34，`CAP-017` 的天文时间部分）。
//!
//! 给定公历日期、经纬度与 UTC 偏移，算出当地日出、日落、太阳正午、昼长，以及指定时刻的
//! 太阳高度。算法是 NOAA Solar Calculator 的简化版（Meeus 低阶项 + 均时差），只用于展示
//! 与后续的天气/日照联动，**不写状态、不参与裁决**。
//!
//! 精度：中低纬 ±2 分钟量级；极区误差增大，但极昼/极夜用 [`PolarState`] 显式返回，不编
//! 一个假日出。参照实现是 Python `astral` 3.x，锚点在
//! `crates/world-sim/tests/data/solar_anchors.json`，由
//! `jobs/r34-solar-time/compare_with_astral.py` 生成。
//!
//! 三角函数走 [`world_math`]（内部 `libm` crate），不碰平台 `libm`。

use world_domain::calendar::CalendarError;
use world_domain::civil::{CivilDate, civil_date_at, days_from_civil};
use world_domain::{Tick, WorldClock};
use world_math::{acos, asin, cos, sin, tan};

use crate::state::City;

/// 1978-01-01 00:00 UT 的儒略日（与 `world_domain::civil` 的纪元一致）。
const JD_1978_01_01: f64 = 2_443_509.5;

/// J2000.0 的儒略日。
const JD_J2000: f64 = 2_451_545.0;

/// 一个儒略世纪的天数。
const DAYS_PER_JULIAN_CENTURY: f64 = 36_525.0;

/// 日出日落的天顶角：90° + 0.833°（34′ 大气折射 + 16′ 日面半径）。
pub const SUNRISE_ZENITH_DEG: f64 = 90.833;

/// 一个地理点，单位度（北纬/东经为正）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoPoint {
    /// 纬度，`(-90, 90)`；正负 90 的极点在 `cos φ = 0` 处退化，显式拒绝。
    pub latitude_deg: f64,
    /// 经度，`[-180, 180]`；东经为正。
    pub longitude_deg: f64,
}

/// 极昼/极夜状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolarState {
    /// 当天有正常日出与日落。
    Normal,
    /// 太阳全天不落。
    PolarDay,
    /// 太阳全天不升。
    PolarNight,
}

/// 某地某天的日照窗口。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Daylight {
    /// 太阳正午的当地分钟（可跨日，所以是 `i32`）。
    pub solar_noon_minute: i32,
    /// 日出当地分钟；极昼/极夜为 `None`。
    pub sunrise_minute: Option<i32>,
    /// 日落当地分钟；极昼/极夜为 `None`。
    pub sunset_minute: Option<i32>,
    /// 昼长分钟；极昼/极夜为 `None`。
    pub day_length_minutes: Option<u16>,
    /// 当天是否极昼/极夜。
    pub polar: PolarState,
}

/// 太阳投影为何失败。
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum AstroError {
    /// 纬度不在 `(-90, 90)` 内，或不是有限数。
    #[error("latitude {latitude_deg} is outside (-90, 90)")]
    LatitudeOutOfRange {
        /// 被拒绝的纬度。
        latitude_deg: f64,
    },
    /// 经度不在 `[-180, 180]` 内，或不是有限数。
    #[error("longitude {longitude_deg} is outside [-180, 180]")]
    LongitudeOutOfRange {
        /// 被拒绝的经度。
        longitude_deg: f64,
    },
    /// 公历日期非法（例如平年 2 月 29 日）。
    #[error("civil date is not a valid Gregorian date")]
    InvalidDate,
}

/// 太阳赤纬与均时差：同一天内视为常数，够 v1 的分钟级精度。
struct SolarTerms {
    declination_deg: f64,
    equation_of_time_minutes: f64,
}

/// 某地某天的日出、日落、太阳正午与昼长。
///
/// # Errors
///
/// 坐标越界返回 [`AstroError::LatitudeOutOfRange`] / [`AstroError::LongitudeOutOfRange`]，
/// 日期非法返回 [`AstroError::InvalidDate`]。
pub fn daylight(
    date: CivilDate,
    point: GeoPoint,
    utc_offset_minutes: i32,
    obliquity_deg: f64,
) -> Result<Daylight, AstroError> {
    validate(point)?;
    let terms = solar_terms(date, obliquity_deg)?;
    let solar_noon = solar_noon_minute(point, &terms, utc_offset_minutes);

    let latitude = point.latitude_deg.to_radians();
    let declination = terms.declination_deg.to_radians();
    let numerator = cos(SUNRISE_ZENITH_DEG.to_radians()) - sin(latitude) * sin(declination);
    let denominator = cos(latitude) * cos(declination);
    let cos_hour_angle = numerator / denominator;

    if cos_hour_angle <= -1.0 {
        return Ok(Daylight {
            solar_noon_minute: round_minute(solar_noon),
            sunrise_minute: None,
            sunset_minute: None,
            day_length_minutes: None,
            polar: PolarState::PolarDay,
        });
    }
    if cos_hour_angle >= 1.0 {
        return Ok(Daylight {
            solar_noon_minute: round_minute(solar_noon),
            sunrise_minute: None,
            sunset_minute: None,
            day_length_minutes: None,
            polar: PolarState::PolarNight,
        });
    }

    let hour_angle_deg = acos(cos_hour_angle).to_degrees();
    let sunrise = solar_noon - 4.0 * hour_angle_deg;
    let sunset = solar_noon + 4.0 * hour_angle_deg;
    let day_length = u16::try_from(round_minute(8.0 * hour_angle_deg)).unwrap_or(0);

    Ok(Daylight {
        solar_noon_minute: round_minute(solar_noon),
        sunrise_minute: Some(round_minute(sunrise)),
        sunset_minute: Some(round_minute(sunset)),
        day_length_minutes: Some(day_length),
        polar: PolarState::Normal,
    })
}

/// 某地某天指定当地分钟（0 = 当地零点）的太阳高度角，单位度。
///
/// 负值表示太阳在地平线下。极昼/极夜也照常返回高度，不报错。
///
/// # Errors
///
/// 同 [`daylight`]。
pub fn sun_altitude_deg(
    date: CivilDate,
    point: GeoPoint,
    utc_offset_minutes: i32,
    minute_of_day: i32,
    obliquity_deg: f64,
) -> Result<f64, AstroError> {
    validate(point)?;
    let terms = solar_terms(date, obliquity_deg)?;
    let solar_noon = solar_noon_minute(point, &terms, utc_offset_minutes);

    let hour_angle = (f64::from(minute_of_day) - solar_noon) / 4.0;
    let latitude = point.latitude_deg.to_radians();
    let declination = terms.declination_deg.to_radians();
    let sin_altitude = sin(latitude) * sin(declination)
        + cos(latitude) * cos(declination) * cos(hour_angle.to_radians());
    Ok(asin(sin_altitude.clamp(-1.0, 1.0)).to_degrees())
}

fn validate(point: GeoPoint) -> Result<(), AstroError> {
    if !point.latitude_deg.is_finite() || point.latitude_deg <= -90.0 || point.latitude_deg >= 90.0
    {
        return Err(AstroError::LatitudeOutOfRange {
            latitude_deg: point.latitude_deg,
        });
    }
    if !point.longitude_deg.is_finite() || !(-180.0..=180.0).contains(&point.longitude_deg) {
        return Err(AstroError::LongitudeOutOfRange {
            longitude_deg: point.longitude_deg,
        });
    }
    Ok(())
}

fn solar_noon_minute(point: GeoPoint, terms: &SolarTerms, utc_offset_minutes: i32) -> f64 {
    720.0 - 4.0 * point.longitude_deg - terms.equation_of_time_minutes
        + f64::from(utc_offset_minutes)
}

fn round_minute(value: f64) -> i32 {
    value.round() as i32
}

/// NOAA 简化算法：太阳赤纬与均时差。
///
/// `obliquity_deg` 是这个世界的轴倾角（R38 起从 `Physical.celestial` 读，不再是常数）。
fn solar_terms(date: CivilDate, obliquity_deg: f64) -> Result<SolarTerms, AstroError> {
    let days = days_from_civil(date.year, date.month, date.day).ok_or(AstroError::InvalidDate)?;
    let julian_day = JD_1978_01_01 + days as f64 + 0.5;
    let century = (julian_day - JD_J2000) / DAYS_PER_JULIAN_CENTURY;

    let mean_longitude =
        (280.46646 + century * (36_000.769_83 + century * 0.000_303_2)).rem_euclid(360.0);
    let mean_anomaly = 357.52911 + century * (35_999.050_29 - 0.000_153_7 * century);
    let eccentricity = 0.016_708_634 - century * (0.000_042_037 + 0.000_000_126_7 * century);

    let mean_anomaly_rad = mean_anomaly.to_radians();
    let center = sin(mean_anomaly_rad) * (1.914_602 - century * (0.004_817 + 0.000_014 * century))
        + sin(2.0 * mean_anomaly_rad) * (0.019_993 - 0.000_101 * century)
        + sin(3.0 * mean_anomaly_rad) * 0.000_289;

    let true_longitude = mean_longitude + center;
    let omega = 125.04 - 1_934.136 * century;
    let apparent_longitude = true_longitude - 0.005_69 - 0.004_78 * sin(omega.to_radians());

    // 轴倾角由世界给出（R38）；时间项仍是同一套多项式。
    let mean_obliquity = obliquity_deg
        + (0.0 - century * (46.815 + century * (0.000_59 - century * 0.001_813))) / 3600.0;
    let obliquity = mean_obliquity + 0.002_56 * cos(omega.to_radians());

    let declination_deg =
        asin(sin(obliquity.to_radians()) * sin(apparent_longitude.to_radians())).to_degrees();

    let y = tan(obliquity.to_radians() / 2.0);
    let y = y * y;
    let mean_longitude_rad = mean_longitude.to_radians();
    let equation_of_time_minutes = 4.0
        * (y * sin(2.0 * mean_longitude_rad) - 2.0 * eccentricity * sin(mean_anomaly_rad)
            + 4.0 * eccentricity * y * sin(mean_anomaly_rad) * cos(2.0 * mean_longitude_rad)
            - 0.5 * y * y * sin(4.0 * mean_longitude_rad)
            - 1.25 * eccentricity * eccentricity * sin(2.0 * mean_anomaly_rad))
        .to_degrees();

    Ok(SolarTerms {
        declination_deg,
        equation_of_time_minutes,
    })
}

/// 一个城市在给定 tick 的当地太阳时间。
#[derive(Debug, Clone, PartialEq)]
pub struct CitySolar {
    /// 当地公历日期。
    pub civil_date: CivilDate,
    /// 城市使用的标准时 UTC 偏移，分钟。
    pub utc_offset_minutes: i16,
    /// 日照窗口。
    pub daylight: Daylight,
}

/// 城市太阳投影为何失败。
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CitySolarError {
    /// 城市没有任何参照坐标，无法投影。
    #[error("city has no reference coordinates")]
    NoReference,
    /// 世界历投影失败（tick 早于纪元或超出可表示范围）。
    #[error("calendar projection failed: {0}")]
    Calendar(#[from] CalendarError),
    /// 天文投影失败。
    #[error("solar projection failed: {0}")]
    Astro(#[from] AstroError),
}

/// 世界当前 tick 在某城市的当地太阳时间（R35）。
///
/// # Errors
///
/// 城市没有 `reference` 返回 [`CitySolarError::NoReference`]；tick 无法投影成公历日期
/// 返回 [`CitySolarError::Calendar`]；坐标越界返回 [`CitySolarError::Astro`]。
pub fn city_solar(
    clock: &WorldClock,
    celestial: &crate::celestial::Celestial,
    tick: Tick,
    city: &City,
) -> Result<CitySolar, CitySolarError> {
    let reference = city.reference.as_ref().ok_or(CitySolarError::NoReference)?;
    let civil_date = civil_date_at(clock, tick)?;
    let point = GeoPoint {
        latitude_deg: f64::from(reference.latitude_micro_deg) / 1_000_000.0,
        longitude_deg: f64::from(reference.longitude_micro_deg) / 1_000_000.0,
    };
    let shadow = daylight(
        civil_date,
        point,
        i32::from(reference.utc_offset_minutes),
        celestial.obliquity_deg(),
    )?;
    Ok(CitySolar {
        civil_date,
        utc_offset_minutes: reference.utc_offset_minutes,
        daylight: shadow,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EntityId, EntityKind};

    use crate::celestial::Celestial;
    use crate::state::{City, WorldState};

    /// 测试里的「现实地球」便捷包装：R38 起轴倾角由世界给出，测试默认用现实值。
    fn daylight_earth(
        date: CivilDate,
        point: GeoPoint,
        utc_offset_minutes: i32,
    ) -> Result<Daylight, AstroError> {
        daylight(
            date,
            point,
            utc_offset_minutes,
            Celestial::REAL_EARTH.obliquity_deg(),
        )
    }

    fn sun_altitude_earth(
        date: CivilDate,
        point: GeoPoint,
        utc_offset_minutes: i32,
        minute_of_day: i32,
    ) -> Result<f64, AstroError> {
        sun_altitude_deg(
            date,
            point,
            utc_offset_minutes,
            minute_of_day,
            Celestial::REAL_EARTH.obliquity_deg(),
        )
    }

    fn city_solar_earth(
        clock: &WorldClock,
        tick: Tick,
        city: &City,
    ) -> Result<CitySolar, CitySolarError> {
        city_solar(clock, &Celestial::REAL_EARTH, tick, city)
    }

    fn suzhou() -> GeoPoint {
        GeoPoint {
            latitude_deg: 33.63,
            longitude_deg: 116.98,
        }
    }

    #[test]
    fn suzhou_november_matches_astral() {
        let day = daylight_earth(
            CivilDate {
                year: 2026,
                month: 11,
                day: 1,
            },
            suzhou(),
            480,
        )
        .expect("suzhou");
        assert_eq!(day.polar, PolarState::Normal);
        // astral：日出 391、日落 1040、正午 716、昼长 649。
        assert!((day.sunrise_minute.expect("sunrise") - 391).abs() <= 3);
        assert!((day.sunset_minute.expect("sunset") - 1040).abs() <= 3);
        assert!((day.solar_noon_minute - 716).abs() <= 3);
        assert!((i32::from(day.day_length_minutes.expect("length")) - 649).abs() <= 6);
    }

    /// R38：倾角为 0 的世界没有四季——任何纬度、任何日期昼长都不随季节摆动。
    ///
    /// 容差 2 分钟：`solar_terms` 里还有一项随世纪变化的黄赤交角长期漂移（1979 年约 0.003°）。
    /// 绝对长度约 727 分钟而不是 720，是因为 `daylight` 含 -0.833° 大气折射；
    /// 0° 倾角指的是世界参数，不是把公式里的所有项都钉成 0。
    #[test]
    fn a_tiltless_world_has_no_seasons() {
        for latitude_deg in [0.0, 45.0, 60.0, 69.22] {
            let mut lengths = Vec::new();
            for (month, day_of_month) in [(1u8, 1u8), (3, 20), (6, 21), (11, 1)] {
                let day = daylight(
                    CivilDate {
                        year: 2026,
                        month,
                        day: day_of_month,
                    },
                    GeoPoint {
                        latitude_deg,
                        longitude_deg: 0.0,
                    },
                    0,
                    0.0,
                )
                .expect("0° tilt is valid");
                assert_eq!(
                    day.polar,
                    PolarState::Normal,
                    "{latitude_deg}° {month}-{day_of_month}"
                );
                lengths.push(i32::from(day.day_length_minutes.expect("length")));
            }
            let min = *lengths.iter().min().expect("four dates");
            let max = *lengths.iter().max().expect("four dates");
            assert!(
                max - min <= 2,
                "0° 倾角在 {latitude_deg}° 全年昼长应几乎不变，实得 {lengths:?}"
            );
            assert!(
                (min - 720).abs() <= 20,
                "0° 倾角在 {latitude_deg}° 应接近 12 小时昼（含折射），实得 {lengths:?}"
            );
        }
    }

    #[test]
    fn equatorial_equinox_has_twelve_hour_day() {
        let day = daylight_earth(
            CivilDate {
                year: 2026,
                month: 3,
                day: 20,
            },
            GeoPoint {
                latitude_deg: -3.1,
                longitude_deg: -60.02,
            },
            -240,
        )
        .expect("manaus");
        assert_eq!(day.polar, PolarState::Normal);
        // astral：日出 364、日落 1091、昼长 727。
        assert!((day.sunrise_minute.expect("sunrise") - 364).abs() <= 5);
        assert!((day.sunset_minute.expect("sunset") - 1091).abs() <= 5);
        assert!((i32::from(day.day_length_minutes.expect("length")) - 727).abs() <= 10);
    }

    #[test]
    fn polar_day_and_night_are_explicit() {
        let ilulissat = GeoPoint {
            latitude_deg: 69.22,
            longitude_deg: -51.10,
        };
        let summer = daylight_earth(
            CivilDate {
                year: 2026,
                month: 6,
                day: 21,
            },
            ilulissat,
            -180,
        )
        .expect("summer");
        assert_eq!(summer.polar, PolarState::PolarDay);
        assert!(summer.sunrise_minute.is_none());
        assert!(summer.sunset_minute.is_none());

        let winter = daylight_earth(
            CivilDate {
                year: 2026,
                month: 12,
                day: 21,
            },
            ilulissat,
            -180,
        )
        .expect("winter");
        assert_eq!(winter.polar, PolarState::PolarNight);
        assert!(winter.sunrise_minute.is_none());
    }

    #[test]
    fn invalid_points_are_rejected() {
        let date = CivilDate {
            year: 2026,
            month: 11,
            day: 1,
        };
        for latitude_deg in [90.0, -90.0, 91.0, f64::NAN] {
            assert!(matches!(
                daylight_earth(
                    date,
                    GeoPoint {
                        latitude_deg,
                        longitude_deg: 0.0
                    },
                    0
                ),
                Err(AstroError::LatitudeOutOfRange { .. })
            ));
        }
        for longitude_deg in [181.0, -181.0, f64::NAN] {
            assert!(matches!(
                daylight_earth(
                    date,
                    GeoPoint {
                        latitude_deg: 0.0,
                        longitude_deg
                    },
                    0
                ),
                Err(AstroError::LongitudeOutOfRange { .. })
            ));
        }
        assert!(matches!(
            daylight_earth(
                CivilDate {
                    year: 2026,
                    month: 2,
                    day: 29
                },
                suzhou(),
                480
            ),
            Err(AstroError::InvalidDate)
        ));
    }

    #[test]
    fn sun_is_highest_at_solar_noon() {
        let date = CivilDate {
            year: 2026,
            month: 11,
            day: 1,
        };
        let noon = daylight_earth(date, suzhou(), 480)
            .expect("daylight")
            .solar_noon_minute;
        let at_noon = sun_altitude_earth(date, suzhou(), 480, noon).expect("noon altitude");
        let after_sunset =
            sun_altitude_earth(date, suzhou(), 480, noon + 480).expect("night altitude");
        assert!(at_noon > 30.0 && at_noon < 50.0, "noon altitude {at_noon}");
        assert!(after_sunset < 0.0, "night altitude {after_sunset}");
    }

    #[test]
    fn repeated_calls_are_bit_identical() {
        let date = CivilDate {
            year: 2026,
            month: 11,
            day: 1,
        };
        let first = sunlight_bits(date);
        let second = sunlight_bits(date);
        assert_eq!(first, second);
    }

    fn sunlight_bits(date: CivilDate) -> (u64, u64, u64) {
        let day = daylight_earth(date, suzhou(), 480).expect("daylight");
        let altitude = sun_altitude_earth(date, suzhou(), 480, 720).expect("altitude");
        (
            day.sunrise_minute.expect("sunrise") as u64,
            day.sunset_minute.expect("sunset") as u64,
            altitude.to_bits(),
        )
    }

    fn city_with_reference(climate_code: u8) -> City {
        City {
            id: EntityId::from_parts(EntityKind::Settlement, 1).expect("id"),
            region: EntityId::from_parts(EntityKind::Settlement, 2).expect("region"),
            name: "测试城".to_string(),
            founded_tick: Tick::default(),
            locations: std::collections::BTreeSet::new(),
            reference: crate::geo::reference_city_for_climate(climate_code),
        }
    }

    #[test]
    fn city_solar_projects_the_reference_city() {
        let state = WorldState::default();
        let city = city_with_reference(7);
        let solar =
            city_solar_earth(&state.meta.clock, state.meta.tick, &city).expect("city solar");

        assert_eq!(solar.civil_date.iso_string(), "1978-01-01");
        assert_eq!(solar.utc_offset_minutes, 480);
        assert_eq!(solar.daylight.polar, PolarState::Normal);
        let noon = solar.daylight.solar_noon_minute;
        assert!(
            (690..=750).contains(&noon),
            "宿州 1 月正午应接近 12:00，实际 {noon}"
        );
        let rise = solar.daylight.sunrise_minute.expect("sunrise");
        let set = solar.daylight.sunset_minute.expect("sunset");
        assert!(
            rise < noon && noon < set,
            "日出 {rise} < 正午 {noon} < 日落 {set}"
        );
    }

    #[test]
    fn city_without_reference_is_refused() {
        let state = WorldState::default();
        let mut city = city_with_reference(7);
        city.reference = None;
        assert_eq!(
            city_solar_earth(&state.meta.clock, state.meta.tick, &city),
            Err(CitySolarError::NoReference)
        );
    }
}
