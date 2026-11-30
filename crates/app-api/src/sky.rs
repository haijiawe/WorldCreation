//! 天空投影（R37）：一屏公历时刻、节气、月相与各城日照。
//!
//! 只读：把权威 tick 投影成 [`SkyWatch`]（R36 的节气/月相）与每城的
//! [`world_sim::astro::CitySolar`]（R35 的当地日照），不写 `WorldState`、不改 schema、
//! 不参与任何裁决，所以不产生新的 `state_hash`。
//!
//! 与 `state_view` 的分工是刻意的：那一族读的是模拟此刻持有的**世界状态**，这一条读的是
//! **同一个 tick 的两套现实投影**（公历 + 天文）。两者都不进 `StateLayerKind` 那五层，
//! 因为它们不是世界事实，而是同一份事实的两种参照系读法。
//!
//! 边界：与 [`world_sim::almanac::sky_watch`] 相同，只支持 24 小时的本地日。世界历若把一天
//! 定义成 48 小时，这里返回 [`SkyWatchError::NonStandardDay`]，让上层显式降级，不静默
//! 截断成 24 小时。城市缺参照坐标（[`CitySolarError::NoReference`]）时那一行降级为
//! `polar: "unknown"` 并在 `note` 里写明原因，不拖垮整屏。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use world_sim::almanac::{SkyWatch, SkyWatchError, sky_watch};
use world_sim::astro::{CitySolarError, PolarState, city_solar};
use world_sim::state::WorldState;

/// 一座城市的天空行。
///
/// 坐标与偏移取自城市的现实参照（`CityReference`，SEEDED 作者参照）；没有参照的城市仍然
/// 出行，只是日照四项为 `null`、`polar` 为 `"unknown"`，`note` 写明原因。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CitySkyRow {
    /// 城市的 base32 id。
    pub id: String,
    /// 城市名，来自状态本身；不是现实地名。
    pub name: String,
    /// 所属 region 的 base32 id。
    pub region: String,
    /// 现实参照城市名；没有参照时为 `null`。
    pub reference_city: Option<String>,
    /// 参照城市的 ISO 3166-1 alpha-2 国家/地区码；没有参照时为 `null`。
    pub country_code: Option<String>,
    /// 该城市使用的标准时 UTC 偏移，分钟（东正西负）。没有参照时为 `0`。
    pub tz_minutes: i16,
    /// 参照城市中心纬度，十进制度；没有参照时为 `null`。
    pub latitude_deg: Option<f64>,
    /// 参照城市中心经度，十进制度；没有参照时为 `null`。
    pub longitude_deg: Option<f64>,
    /// 当天的极昼/极夜状态：`normal` / `polar_day` / `polar_night` / `unknown`。
    pub polar: String,
    /// 日出当地分钟（可跨日，所以是有符号数）；极昼/极夜或无参照时为 `null`。
    pub sunrise_minute: Option<i32>,
    /// 日落当地分钟；极昼/极夜或无参照时为 `null`。
    pub sunset_minute: Option<i32>,
    /// 太阳正午当地分钟；无参照时为 `null`。
    pub solar_noon_minute: Option<i32>,
    /// 昼长分钟；极昼/极夜或无参照时为 `null`。
    pub day_length_minutes: Option<i32>,
    /// 这一行为何没有日照数据；有数据时为 `null`。
    pub note: Option<String>,
}

/// 此刻所处节气，以及两侧交节的距离。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SkyTermRow {
    /// 节气序号，`0..24`，`0` = 春分。
    pub index: u8,
    /// 节气名。
    pub name: String,
    /// 该节气对应太阳黄经，度（`0`、`15`、…、`345`）。
    pub lambda_deg: u16,
    /// 距上次交节过去了多少分钟（向下取整）。
    pub entered_minutes_ago: i32,
    /// 距下次交节还有多少分钟（向上取整到分钟边界）。
    pub minutes_to_next: i32,
    /// 下次交节对应的太阳黄经，度。
    pub next_lambda_deg: u16,
}

/// 此刻的月相。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SkyMoonRow {
    /// 月龄，千分之一日（`0..=29531`）。
    pub age_days_milli: u32,
    /// 相位，千分比：`0` 朔、`500` 望、`1000` 回到朔。
    pub fraction_permille: u16,
    /// 照亮比例，千分比。
    pub illumination_permille: u16,
    /// 八分法月相名。
    pub name: String,
}

/// 一屏天空的读模型。
///
/// 信封与其他单对象读模型一样带 `world_id` / `tick` / `revision` 三件套，让面板能判断
/// 手上这份数据是不是同一 tick、同一次提交。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SkyViewDto {
    /// 世界 id 的 base32。
    pub world_id: String,
    /// 当前 tick，十进制字符串（u64 会越过 2^53，不解析成 number）。
    pub tick: String,
    /// 当前的 `meta.revision`，十进制字符串。
    pub revision: String,
    /// 当地公历时刻 `YYYY-MM-DD HH:MM:SS`。
    pub civil_time: String,
    /// 当地公历日期 `YYYY-MM-DD`。
    pub civil_date: String,
    /// ISO 星期（`1` = 周一 … `7` = 周日）；日期非法时为 `null`。
    pub civil_weekday: Option<u8>,
    /// 当地时区偏移，分钟（东正西负）。
    pub tz_minutes: i32,
    /// 此刻所处的节气。
    pub solar_term: SkyTermRow,
    /// 此刻的月相。
    pub moon: Option<SkyMoonRow>,
    /// 全部城市的日照行，按 id 升序。
    pub cities: Vec<CitySkyRow>,
}

/// 把世界当前状态投影成一屏天空。
///
/// # Errors
///
/// 见 [`SkyWatchError`]：世界历投影失败或本地日不是 24 小时。城市的日照失败不在此列——
/// 那一行会降级为 `unknown` 并把原因写进 `note`。
pub fn sky_view_dto(world_id: &str, state: &WorldState) -> Result<SkyViewDto, SkyWatchError> {
    let watch = sky_watch(
        &state.meta.clock,
        &state.physical.celestial,
        state.meta.tick,
    )?;
    let cities = state
        .physical
        .cities
        .values()
        .map(|city| {
            city_sky_row(
                &state.meta.clock,
                &state.physical.celestial,
                state.meta.tick,
                city,
            )
        })
        .collect();

    Ok(SkyViewDto {
        world_id: world_id.to_string(),
        tick: state.meta.tick.get().to_string(),
        revision: state.meta.revision.get().to_string(),
        civil_time: watch.civil_time.iso_string(),
        civil_date: watch.civil_time.date.iso_string(),
        civil_weekday: watch.civil_time.date.weekday_iso(),
        tz_minutes: watch.tz_minutes,
        solar_term: term_row(&watch),
        moon: moon_row(&watch),
        cities,
    })
}

fn term_row(watch: &SkyWatch) -> SkyTermRow {
    let term = &watch.solar_term;
    SkyTermRow {
        index: term.index,
        name: term.name.to_string(),
        lambda_deg: term.lambda_deg,
        entered_minutes_ago: term.entered_minutes_ago,
        minutes_to_next: term.minutes_to_next,
        next_lambda_deg: term.next_lambda_deg,
    }
}

fn moon_row(watch: &SkyWatch) -> Option<SkyMoonRow> {
    let moon = watch.moon.as_ref()?;
    Some(SkyMoonRow {
        age_days_milli: moon.age_days_milli,
        fraction_permille: moon.fraction_permille,
        illumination_permille: moon.illumination_permille,
        name: moon.name.to_string(),
    })
}

/// 一座城市的日照行；任何失败都降级为 `unknown`，原因留在 `note`。
fn city_sky_row(
    clock: &world_domain::WorldClock,
    celestial: &world_sim::celestial::Celestial,
    tick: world_domain::Tick,
    city: &world_sim::state::City,
) -> CitySkyRow {
    let reference = city.reference.as_ref();
    let mut row = CitySkyRow {
        id: city.id.to_base32(),
        name: city.name.clone(),
        region: city.region.to_base32(),
        reference_city: reference.map(|r| r.name.clone()),
        country_code: reference.map(|r| r.country_code.clone()),
        tz_minutes: reference.map_or(0, |r| r.utc_offset_minutes),
        latitude_deg: reference.map(|r| f64::from(r.latitude_micro_deg) / 1e6),
        longitude_deg: reference.map(|r| f64::from(r.longitude_micro_deg) / 1e6),
        polar: "unknown".to_string(),
        sunrise_minute: None,
        sunset_minute: None,
        solar_noon_minute: None,
        day_length_minutes: None,
        note: None,
    };

    match city_solar(clock, celestial, tick, city) {
        Ok(solar) => {
            row.tz_minutes = solar.utc_offset_minutes;
            row.polar = polar_name(solar.daylight.polar).to_string();
            row.sunrise_minute = solar.daylight.sunrise_minute;
            row.sunset_minute = solar.daylight.sunset_minute;
            row.solar_noon_minute = Some(solar.daylight.solar_noon_minute);
            row.day_length_minutes = solar.daylight.day_length_minutes.map(i32::from);
        }
        Err(error) => {
            row.note = Some(note_for(&error));
        }
    }
    row
}

const fn polar_name(polar: PolarState) -> &'static str {
    match polar {
        PolarState::Normal => "normal",
        PolarState::PolarDay => "polar_day",
        PolarState::PolarNight => "polar_night",
    }
}

fn note_for(error: &CitySolarError) -> String {
    match error {
        CitySolarError::NoReference => "城市没有现实参照坐标".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    use world_domain::{EntityId, EntityKind, Tick};
    use world_sim::state::City;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("id")
    }

    fn city(state: &mut WorldState, counter: u128, name: &str, climate: u8) {
        let city_id = id(EntityKind::Settlement, counter);
        state.physical.cities.insert(
            city_id,
            City {
                id: city_id,
                region: id(EntityKind::Region, 1),
                name: name.to_string(),
                founded_tick: Tick::ZERO,
                locations: BTreeSet::new(),
                reference: world_sim::geo::reference_city_for_climate(climate),
            },
        );
    }

    /// 一个带两座城市的世界：马瑙斯（赤道，正常日照）与诺里尔斯克（69°N，1 月极夜）。
    fn two_city_state() -> WorldState {
        let mut state = WorldState::default();
        city(&mut state, 1, "马瑙斯参照城", 0);
        city(&mut state, 2, "诺里尔斯克参照城", 12);
        state
    }

    #[test]
    fn default_world_projects_a_full_sky() {
        let state = WorldState::default();
        let dto = sky_view_dto("world", &state).expect("default clock is a 24 hour day");

        assert_eq!(dto.world_id, "world");
        assert_eq!(dto.tick, "0");
        assert_eq!(dto.civil_date, "1978-01-01");
        assert_eq!(dto.civil_time, "1978-01-01 00:00:00");
        assert!(dto.civil_weekday.is_some());
        assert!(dto.solar_term.index < 24);
        let moon = dto.moon.as_ref().expect("现实地球有月亮");
        assert!(moon.fraction_permille <= 1000);
        assert!(moon.illumination_permille <= 1000);
    }

    /// R38：把月亮拿掉，投影必须说「没有月亮」，而不是编一个月相。
    #[test]
    fn a_world_without_a_moon_projects_no_moon_row() {
        let mut state = WorldState::default();
        state.physical.celestial.moon = None;
        let dto = sky_view_dto("world", &state).expect("24 hour day");
        assert!(dto.moon.is_none());
    }

    #[test]
    fn cities_project_daylight_including_polar_night() {
        let state = two_city_state();
        let dto = sky_view_dto("world", &state).expect("24 hour day");
        assert_eq!(dto.cities.len(), 2);

        let equator = &dto.cities[0];
        assert_eq!(equator.reference_city.as_deref(), Some("马瑙斯"));
        assert_eq!(equator.polar, "normal");
        assert!(equator.day_length_minutes.is_some());
        assert!(equator.sunrise_minute.is_some());
        assert!(equator.note.is_none());

        let arctic = &dto.cities[1];
        assert_eq!(arctic.reference_city.as_deref(), Some("诺里尔斯克"));
        assert_eq!(arctic.polar, "polar_night");
        assert!(arctic.day_length_minutes.is_none());
        assert!(arctic.solar_noon_minute.is_some(), "极夜仍有太阳正午");
    }

    #[test]
    fn a_city_without_reference_degrades_to_unknown() {
        let mut state = WorldState::default();
        city(&mut state, 1, "无参照城", 15);
        let dto = sky_view_dto("world", &state).expect("24 hour day");

        let row = &dto.cities[0];
        assert_eq!(row.polar, "unknown");
        assert!(row.sunrise_minute.is_none());
        assert!(row.reference_city.is_none());
        assert_eq!(row.note.as_deref(), Some("城市没有现实参照坐标"));
    }

    #[test]
    fn city_rows_follow_the_clock_tick() {
        let mut state = two_city_state();
        state.meta.tick = Tick::new(12);
        let noon = sky_view_dto("world", &state).expect("24 hour day");
        state.meta.tick = Tick::new(0);
        let midnight = sky_view_dto("world", &state).expect("24 hour day");

        assert_ne!(noon.civil_time, midnight.civil_time);
        // 同一地点在同一日的日出/正午/日落窗口不随观测时刻变化。
        assert_eq!(
            noon.cities[0].solar_noon_minute,
            midnight.cities[0].solar_noon_minute
        );
        assert_eq!(
            noon.cities[0].day_length_minutes,
            midnight.cities[0].day_length_minutes
        );
    }

    #[test]
    fn a_48_hour_day_is_refused_instead_of_truncated() {
        let mut state = WorldState::default();
        state.meta.clock.day_length_ticks = 48;
        let error = sky_view_dto("world", &state).expect_err("48 hour days have no almanac");
        assert_eq!(error, SkyWatchError::NonStandardDay { hours: 48 });
    }

    #[test]
    fn polar_name_covers_all_polar_states() {
        assert_eq!(polar_name(PolarState::Normal), "normal");
        assert_eq!(polar_name(PolarState::PolarDay), "polar_day");
        assert_eq!(polar_name(PolarState::PolarNight), "polar_night");
    }
}
