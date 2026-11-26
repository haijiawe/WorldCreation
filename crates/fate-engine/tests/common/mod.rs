//! 测试共用夹具：把「公历年月日时分」换算成 `BirthInput`，并提供规范字节编码。
//!
//! 投影约定（与 `src/lib.rs` 的模块文档一致）：
//! * `day_of_year` 为 0 基，按该公历年的真实月长折算；
//! * `days_per_year` 取该年真实年长（365 / 366）；
//! * `ticks_per_hour = 3600`、`day_length_ticks = 86_400`（24 小时地球日）；
//! * `time_zone_offset_ticks = 28_800`（UTC+8）；
//! * 经度固定 120°E，因此「真太阳时」修正恰好为 0 分钟，与旧工程
//!   `round(longitude / 15) = 8` 的时区假设逐位一致。
//!
//! 规范字节编码不引入额外依赖（`postcard` 不在允许的依赖白名单内，
//! 见报告「契约歧义」），但覆盖 `FateChart` 的全部字段，足以做 100 次逐字节比较。

#![allow(dead_code)]

use fate_engine::{BirthInput, FateChart, compute_chart};
use world_domain::{LocalDateTime, Tick, WorldClock, WorldId};

/// 测试基准经度：东经 120°（860 毫度精度下的 120_000）。
pub const REFERENCE_LONGITUDE_MILLI: i32 = 120_000;

/// 测试基准纬度：北纬 39.9°（北京附近，只用于满足合法性，不参与计算）。
pub const REFERENCE_LATITUDE_MILLI: i32 = 39_900;

/// 测试基准世界 id。
pub const REFERENCE_WORLD: [u8; 16] = [0x11; 16];

/// 公历闰年判定。
pub const fn is_leap_year(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

/// 公历某月天数。
pub const fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => panic!("month out of 1..=12"),
    }
}

/// `(year, month, day)` → 0 基年内序号。
pub fn day_of_year(year: u32, month: u32, day: u32) -> u16 {
    let mut total = day - 1;
    let mut current = 1;
    while current < month {
        total += days_in_month(year, current);
        current += 1;
    }
    u16::try_from(total).expect("day_of_year fits in u16")
}

/// 地球时钟（24 小时日、真实年长、UTC+8）。
pub fn earth_clock(year: u32) -> WorldClock {
    WorldClock {
        day_length_ticks: 86_400,
        ticks_per_hour: 3_600,
        days_per_year: if is_leap_year(year) { 366 } else { 365 },
        epoch_name: "earth".to_string(),
        epoch_start_tick: Tick::ZERO,
        time_zone_offset_ticks: 28_800,
    }
}

/// 构造一个 120°E / UTC+8 / 地球时钟的 `BirthInput`。
pub fn input_at(year: u32, month: u32, day: u32, hour: u8, minute: u8) -> BirthInput {
    BirthInput {
        world_id: WorldId::from_bytes(REFERENCE_WORLD),
        local: LocalDateTime {
            year,
            day_of_year: day_of_year(year, month, day),
            hour,
            minute,
            second: 0,
            is_epoch_boundary: false,
        },
        clock: earth_clock(year),
        longitude_east_milli: REFERENCE_LONGITUDE_MILLI,
        latitude_north_milli: REFERENCE_LATITUDE_MILLI,
    }
}

/// 计算命盘，失败即 panic（地球投影在合法输入上必须成功）。
pub fn chart_at(year: u32, month: u32, day: u32, hour: u8, minute: u8) -> FateChart {
    compute_chart(&input_at(year, month, day, hour, minute))
        .expect("earth projection must succeed for a valid input")
}

/// 四柱干支连写，例如 `"癸巳 甲子 丁酉 甲辰"`。
pub fn gz(chart: &FateChart) -> String {
    chart.bazi.to_gz_string()
}

/// 60 甲子序号 → 该柱的干支名对（测试辅助，独立于实现内部的索引）。
pub fn cycle_name(index: usize) -> (&'static str, &'static str) {
    const STEMS: [&str; 10] = ["甲", "乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸"];
    const BRANCHES: [&str; 12] = [
        "子", "丑", "寅", "卯", "辰", "巳", "午", "未", "申", "酉", "戌", "亥",
    ];
    (STEMS[index % 10], BRANCHES[index % 12])
}

/// 把命盘编码成规范字节序列（字段顺序固定、小端、无浮点）。
///
/// 只要两个命盘语义相同，编码必然逐字节相同；反之任何字段差异都会体现在字节里，
/// 因此可用于「同输入 100 次结果字节全等」的强断言。
pub fn encode(chart: &FateChart) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);

    // input
    out.extend_from_slice(format!("{:?}", chart.input.world_id).as_bytes());
    let local = &chart.input.local;
    out.extend_from_slice(&local.year.to_le_bytes());
    out.extend_from_slice(&local.day_of_year.to_le_bytes());
    out.push(local.hour);
    out.push(local.minute);
    out.extend_from_slice(&local.second.to_le_bytes());
    out.push(u8::from(local.is_epoch_boundary));

    let clock = &chart.input.clock;
    out.extend_from_slice(&clock.day_length_ticks.to_le_bytes());
    out.extend_from_slice(&clock.ticks_per_hour.to_le_bytes());
    out.extend_from_slice(&clock.days_per_year.to_le_bytes());
    out.push(0xff);
    out.extend_from_slice(clock.epoch_name.as_bytes());
    out.push(0xff);
    out.extend_from_slice(&clock.epoch_start_tick.get().to_le_bytes());
    out.extend_from_slice(&clock.time_zone_offset_ticks.to_le_bytes());

    out.extend_from_slice(&chart.input.longitude_east_milli.to_le_bytes());
    out.extend_from_slice(&chart.input.latitude_north_milli.to_le_bytes());

    // bazi
    for pillar in chart.bazi.pillars() {
        out.push(pillar.stem);
        out.push(pillar.branch);
    }
    for count in chart.bazi.element_counts {
        out.extend_from_slice(&count.to_le_bytes());
    }

    // ziwei
    match &chart.ziwei {
        None => out.push(0x00),
        Some(ziwei) => {
            out.push(0x01);
            out.push(ziwei.body_palace);
            out.push(u8::try_from(ziwei.palaces.len()).unwrap_or(0));
            for palace in &ziwei.palaces {
                out.push(palace.index);
                out.push(0xfe);
                out.extend_from_slice(palace.name.as_bytes());
                out.push(0xfd);
                out.push(u8::try_from(palace.stars.len()).unwrap_or(0));
                for star in &palace.stars {
                    out.extend_from_slice(star.as_bytes());
                    out.push(0xfc);
                }
            }
        }
    }

    out
}
