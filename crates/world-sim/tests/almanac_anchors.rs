//! 用 Python `ephem`（VSOP87 截断，视黄经 of-date）生成的 24 节气 + 8 月相锚点逐条比对（R36）。
//!
//! 数据文件 `tests/data/almanac_anchors.json` 由 `.tmp/gen_almanac_anchors.py` 生成，
//! 不手改：2026 年全部 24 个节气 + 2026 年前四个朔/望。
//!
//! 节气容差按**分钟**：仓内定点式不含章动（最大 17″ ≈ 7 分钟）且黄经只保留三项中心差，
//! 所以允许 ±30 分钟——这一档能抓住漏项（漏中心差约 2 天）、时区错（8 小时）、
//! 节气表错位（15 天），但抓不住秒级差异，verification 里如实写。
//!
//! 月相是平均朔望周期：朔/望时刻本身可偏 ±14 小时，所以只断言「锚点时刻的照亮比例在
//! 对应一侧」，不比较月龄分钟。

use serde_json::Value;
use world_domain::civil::days_from_civil;
use world_domain::{Tick, WorldClock};
use world_sim::almanac::{SkyWatch, sky_watch};

/// 北京时间固定偏移，tick（1 tick = 1 秒）。
const TZ_TICKS: i32 = 8 * 3_600;

fn parse_iso(text: &str) -> (u32, u8, u8, u8, u8) {
    // `YYYY-MM-DDTHH:MM:SSZ`，秒不参与投影。
    let year = text[0..4].parse().expect("year");
    let month = text[5..7].parse().expect("month");
    let day = text[8..10].parse().expect("day");
    let hour = text[11..13].parse().expect("hour");
    let minute = text[14..16].parse().expect("minute");
    (year, month, day, hour, minute)
}

/// 由 UTC 公历日期时间构造 tick（1978-01-01 纪元、24h、1 tick = 1 秒）。
fn tick_for(year: u32, month: u8, day: u8, hour: u8, minute: u8) -> Tick {
    let days = days_from_civil(i32::try_from(year).expect("year fits i32"), month, day)
        .expect("valid date");
    let day_ticks = u64::try_from(days).expect("after epoch") * 86_400;
    Tick::new(day_ticks + u64::from(hour) * 3_600 + u64::from(minute) * 60)
}

fn clock() -> WorldClock {
    WorldClock {
        day_length_ticks: 86_400,
        ticks_per_hour: 3_600,
        days_per_year: 365,
        epoch_name: "anchor".to_string(),
        epoch_start_tick: Tick::ZERO,
        time_zone_offset_ticks: TZ_TICKS,
    }
}

fn watch_at(year: u32, month: u8, day: u8, hour: u8, minute: u8) -> SkyWatch {
    sky_watch(
        &clock(),
        &world_sim::celestial::Celestial::REAL_EARTH,
        tick_for(year, month, day, hour, minute),
    )
    .expect("projectable")
}

#[test]
fn all_2026_solar_terms_match() {
    let raw = include_str!("data/almanac_anchors.json");
    let doc: Value = serde_json::from_str(raw).expect("valid json");
    let terms = doc["terms"].as_array().expect("terms");
    assert_eq!(terms.len(), 24, "2026 年应有 24 个节气");

    let mut worst = 0_i32;
    for term in terms {
        let expected = u8::try_from(term["index"].as_i64().expect("index")).expect("u8");
        let name = term["name"].as_str().expect("name");
        let utc = term["utc"].as_str().expect("utc");
        let (year, month, day, hour, minute) = parse_iso(utc);
        let watch = watch_at(year, month, day, hour, minute);
        let actual = watch.solar_term.index;

        // 正值 = 仓内交节时刻晚于 ephem 锚点，负值 = 更早。
        let signed = if actual == expected {
            watch.solar_term.entered_minutes_ago
        } else if (actual + 1) % 24 == expected {
            // 还在上一节：离下一节还差多少分钟。
            watch.solar_term.minutes_to_next
        } else if (expected + 1) % 24 == actual {
            // 已提前进入下一节。
            -watch.solar_term.entered_minutes_ago
        } else {
            panic!(
                "{name} {utc}: 期望 index {expected}，实际 {}（{}），相差超过一个节气",
                actual, watch.solar_term.name
            );
        };

        worst = worst.max(signed.abs());
        assert!(
            signed.abs() <= 30,
            "{name} {utc} 偏差 {signed} 分钟超过 30 分钟容差（实际 {actual}）"
        );
    }
    println!("24 节气最大偏差 {worst} 分钟");
    assert!(worst <= 30);
}

#[test]
fn new_and_full_moons_of_2026_are_on_the_right_side() {
    let raw = include_str!("data/almanac_anchors.json");
    let doc: Value = serde_json::from_str(raw).expect("valid json");
    let moons = doc["moons"].as_array().expect("moons");
    assert_eq!(moons.len(), 8, "2026 年前四个朔望周期");

    let mut new_count = 0;
    let mut full_count = 0;
    for moon in moons {
        let kind = moon["kind"].as_str().expect("kind");
        let utc = moon["utc"].as_str().expect("utc");
        let (year, month, day, hour, minute) = parse_iso(utc);
        let watch = watch_at(year, month, day, hour, minute);
        let moon_phase = watch.moon.expect("现实地球有月亮");
        match kind {
            "new" => {
                new_count += 1;
                assert!(
                    moon_phase.illumination_permille <= 40,
                    "{utc} 朔 照亮 {}‰ 过高（{}）",
                    moon_phase.illumination_permille,
                    moon_phase.name
                );
            }
            "full" => {
                full_count += 1;
                assert!(
                    moon_phase.illumination_permille >= 960,
                    "{utc} 望 照亮 {}‰ 过低（{}）",
                    moon_phase.illumination_permille,
                    moon_phase.name
                );
            }
            other => panic!("unknown moon kind {other}"),
        }
    }
    assert_eq!((new_count, full_count), (4, 4));
}
