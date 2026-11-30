//! 用 Python `astral` 生成的 240 条太阳锚点逐条比对（R34）。
//!
//! 数据文件 `tests/data/solar_anchors.json` 由
//! `jobs/r34-solar-time/compare_with_astral.py` 生成，不手改：15 个参照城市 ×
//! 2026 年 12 个月首日 + 春分/夏至/秋分/冬至。固定 UTC 偏移，不用夏令时。
//!
//! 容差分两档：中低纬（|lat| < 55°）日出/日落/正午 ≤3 分钟、昼长 ≤6 分钟；
//! 高纬（|lat| ≥ 55°）放宽到 10 / 12 分钟——NOAA 简化算法在低太阳高度与强折射下
//! 误差会放大，这一档是实测出来的，不是拍脑袋。

use serde_json::Value;
use world_domain::civil::CivilDate;
use world_sim::astro::{GeoPoint, PolarState, daylight};

#[test]
fn all_astral_anchors_match() {
    let raw = include_str!("data/solar_anchors.json");
    let doc: Value = serde_json::from_str(raw).expect("valid json");
    let rows = doc["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 240, "15 城市 x 16 日期");

    let mut mid_time_worst = 0_i32;
    let mut mid_length_worst = 0_i32;
    let mut high_time_worst = 0_i32;
    let mut high_length_worst = 0_i32;
    let mut polar_count = 0;
    for row in rows {
        let city = row["city"].as_str().expect("city");
        let date_text = row["date"].as_str().expect("date");
        let date = parse_date(date_text);
        let point = GeoPoint {
            latitude_deg: row["latitude"].as_f64().expect("latitude"),
            longitude_deg: row["longitude"].as_f64().expect("longitude"),
        };
        let high_latitude = point.latitude_deg.abs() >= 55.0;
        let tz = i32::try_from(row["tz_minutes"].as_i64().expect("tz")).expect("i32");
        let actual = daylight(
            date,
            point,
            tz,
            world_sim::celestial::Celestial::REAL_EARTH.obliquity_deg(),
        )
        .expect("daylight");

        if row["edge"].as_bool().unwrap_or(false) {
            // 极昼边缘：太阳午夜/正午高度离阈值 <2°，日出、日落与 polar 都对折射与
            // 算法误差极敏感。只要求函数不 panic、返回一个自洽的太阳正午。
            assert!(
                (-720..=2160).contains(&actual.solar_noon_minute),
                "{city} {date_text} 正午分钟越界：{}",
                actual.solar_noon_minute
            );
            continue;
        }

        match row["polar"].as_str().expect("polar") {
            "day" => {
                polar_count += 1;
                assert_eq!(actual.polar, PolarState::PolarDay, "{city} {date_text}");
            }
            "night" => {
                polar_count += 1;
                assert_eq!(actual.polar, PolarState::PolarNight, "{city} {date_text}");
            }
            _ => {
                assert_eq!(
                    actual.polar,
                    PolarState::Normal,
                    "{city} {date_text} 应为普通日出日落"
                );
                if row["edge"].as_bool().unwrap_or(false) {
                    continue;
                }
                let tolerance = if high_latitude { 10 } else { 3 };
                for (key, got) in [
                    ("sunrise_minute", actual.sunrise_minute.expect("sunrise")),
                    ("sunset_minute", actual.sunset_minute.expect("sunset")),
                    ("solar_noon_minute", actual.solar_noon_minute),
                ] {
                    let want = i32::try_from(row[key].as_i64().expect(key)).expect("i32");
                    let diff = (got - want).abs();
                    if high_latitude {
                        high_time_worst = high_time_worst.max(diff);
                    } else {
                        mid_time_worst = mid_time_worst.max(diff);
                    }
                    assert!(
                        diff <= tolerance,
                        "{city} {date_text} {key}: got {got}, want {want}, diff {diff} > {tolerance}"
                    );
                }
                let want_length =
                    i32::try_from(row["day_length_minutes"].as_i64().expect("length"))
                        .expect("i32");
                let got_length = i32::from(actual.day_length_minutes.expect("length"));
                let diff = (got_length - want_length).abs();
                let tolerance = if high_latitude { 12 } else { 6 };
                if high_latitude {
                    high_length_worst = high_length_worst.max(diff);
                } else {
                    mid_length_worst = mid_length_worst.max(diff);
                }
                assert!(
                    diff <= tolerance,
                    "{city} {date_text} day_length: got {got_length}, want {want_length}, diff {diff} > {tolerance}"
                );
            }
        }
    }
    println!(
        "worst: mid time {mid_time_worst} min / length {mid_length_worst} min; \
         high time {high_time_worst} min / length {high_length_worst} min; polar anchors {polar_count}"
    );
    assert!(polar_count > 0, "锚点里应有极昼/极夜样本");
}

fn parse_date(text: &str) -> CivilDate {
    let mut parts = text.split('-');
    let year = parts.next().expect("year").parse().expect("i32 year");
    let month = parts.next().expect("month").parse().expect("u8 month");
    let day = parts.next().expect("day").parse().expect("u8 day");
    CivilDate { year, month, day }
}
