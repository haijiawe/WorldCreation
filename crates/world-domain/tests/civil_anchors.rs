//! 用 Python `datetime` 生成的公历锚点逐条比对（R33）。
//!
//! 数据文件 `tests/data/civil_anchors.json` 由
//! `jobs/r33-real-calendar/compare_with_python.py` 生成，不手改。覆盖 1978–2026 每年
//! 首日/末日、每个闰年的 2 月 29 日，以及 2100 年百年不闰的边界。

use serde_json::Value;
use world_domain::civil::{CivilDate, civil_from_days, days_from_civil, is_leap_year};

#[test]
fn python_anchors_match_civil_projection() {
    let raw = include_str!("data/civil_anchors.json");
    let doc: Value = serde_json::from_str(raw).expect("valid json");
    let rows = doc["rows"].as_array().expect("rows");
    assert!(rows.len() >= 100, "anchors: {}", rows.len());

    for row in rows {
        let iso = row["date"].as_str().expect("date");
        let days = row["days"].as_i64().expect("days");
        let weekday = u8::try_from(row["weekday"].as_u64().expect("weekday")).expect("u8");
        let day_of_year = u16::try_from(row["day_of_year"].as_u64().expect("doy")).expect("u16");
        let leap = row["leap"].as_bool().expect("leap");

        let (year, month, day) = parse_iso(iso);
        let date = CivilDate { year, month, day };

        assert_eq!(days_from_civil(year, month, day), Some(days), "{iso} days");
        assert_eq!(civil_from_days(days), Ok(date), "{iso} date");
        assert_eq!(date.weekday_iso(), Some(weekday), "{iso} weekday");
        assert_eq!(date.day_of_year(), Some(day_of_year), "{iso} day_of_year");
        assert_eq!(is_leap_year(year), leap, "{iso} leap");
        assert_eq!(date.iso_string(), iso, "{iso} round-trip text");
    }
}

fn parse_iso(iso: &str) -> (i32, u8, u8) {
    let mut parts = iso.split('-');
    let year = parts.next().expect("year").parse().expect("i32 year");
    let month = parts.next().expect("month").parse().expect("u8 month");
    let day = parts.next().expect("day").parse().expect("u8 day");
    (year, month, day)
}
