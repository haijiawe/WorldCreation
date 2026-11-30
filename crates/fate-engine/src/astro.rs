//! 公历 ↔ 儒略日 ↔ 太阳黄经的**纯整数**算术。
//!
//! 本模块是旧工程 `packages/fate-core/src/bazi/baziCalculators/astronomy.ts` 的
//! 定点移植：那边用 `f64` + `Math.sin`，这里全部换成 `i64`/`i128` 定点，
//! 以保证跨平台（含 wasm）逐位一致，且 `f64` 不会进入 [`crate::FateChart`]。
//!
//! 约定：
//! * 角度单位为**微度**（µ°，1° = 1_000_000 µ°），与旧工程的 `f64` 度等价到 1e-6°；
//! * 「儒略日」沿用旧工程的内部约定：整数部分 `.0` 表示当日 00:00（**不是**标准
//!   儒略日的 `.0` = 正午），见 `astronomy.ts:74-101` 的注释；
//! * 时间只用 `i128` 微秒累加到 J2000 历元，避免任何浮点。

/// 一微度。
pub(crate) const UDEG_PER_DEG: i128 = 1_000_000;

/// 一日的微秒数。
pub(crate) const US_PER_DAY: i128 = 86_400_000_000;

/// 一日的微秒数 × 1000（用于「°/日 × 微秒」的定点分数）。
pub(crate) const US_PER_DAY_Q: i128 = US_PER_DAY * 1000;

/// J2000.0 对应的儒略日整数（旧工程 `J2000_EPOCH = 2451545.0`，`astronomy.ts:21`）。
pub(crate) const J2000_EPOCH: i64 = 2_451_545;

/// 太阳平近点角常数项 357.5291°（`astronomy.ts:27`）。
const MEAN_ANOMALY_OFFSET_UDEG: i128 = 357_529_100;

/// 太阳平黄经常数项 280.46646°（`astronomy.ts:28`）。
const MEAN_LONGITUDE_OFFSET_UDEG: i128 = 280_466_460;

/// 平近点角日速 0.98560028 °/日，放大 1000 倍（`astronomy.ts:22`）。
const SOLAR_TERM_SPEED_Q: i128 = 985_600_280;

/// 平黄经日速 0.98564736 °/日，放大 1000 倍（`astronomy.ts:23`）。
const PRECESSION_SPEED_Q: i128 = 985_647_360;

/// 中心差一阶项 1.9148°（`astronomy.ts:24`）。
const EQUATION_OF_CENTER_A: i128 = 1_914_800;

/// 中心差二阶项 0.02°（`astronomy.ts:25`）。
const EQUATION_OF_CENTER_B: i128 = 20_000;

/// 中心差三阶项 0.0003°（`astronomy.ts:26`）。
const EQUATION_OF_CENTER_C: i128 = 300;

/// 一整圈，单位微度。
pub(crate) const FULL_CIRCLE_UDEG: i128 = 360_000_000;

/// 返回 `year` 是否为公历闰年（旧工程 `astronomy.ts:41-43`）。
pub(crate) fn is_leap_year(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

/// 公历年天数。
pub(crate) fn days_in_year(year: u32) -> u32 {
    if is_leap_year(year) { 366 } else { 365 }
}

/// 公历 `year` 年 `month`（1..=12）月的天数；越界返回 `None`。
pub(crate) fn days_in_month(year: u32, month: u8) -> Option<u32> {
    let leap = is_leap_year(year);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    Some(days)
}

/// 0 基年内序号 → `(month, day)`；越界返回 `None`。
pub(crate) fn month_day_from_day_of_year(year: u32, index: u32) -> Option<(u8, u8)> {
    if index >= days_in_year(year) {
        return None;
    }
    let mut remaining = index;
    for month in 1..=12u8 {
        let days = days_in_month(year, month)?;
        if remaining < days {
            // remaining < days <= 31 必然可容于 u8
            return Some((month, u8::try_from(remaining + 1).ok()?));
        }
        remaining -= days;
    }
    None
}

/// 公历 → 儒略日（`astronomy.ts:103-108` 的定点版，整数部分表示当日 00:00）。
pub(crate) fn jd_from_date(year: u32, month: u8, day: u8) -> i64 {
    let a = i64::from(month <= 2);
    let y = i64::from(year) + 4800 - a;
    let m = i64::from(month) + 12 * a - 3;
    let d = i64::from(day);
    d + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32_045
}

/// 儒略日 → 公历 `(year, month, day)`（`astronomy.ts:82-95` 的定点版，丢弃时刻）。
pub(crate) fn civil_from_jd(jd: i64) -> (u32, u8, u8) {
    let z = jd;
    let a = (4 * z - 7_468_865).div_euclid(146_097);
    let big_a = z + 1 + a - a.div_euclid(4);
    let b = big_a + 1524;
    let c = (20 * b - 2442).div_euclid(7305);
    let d = (1461 * c).div_euclid(4);
    let e = ((b - d) * 10_000).div_euclid(306_001);
    let day = b - d - (306_001 * e).div_euclid(10_000);
    let month = if e < 14 { e - 1 } else { e - 13 };
    let year = if month > 2 { c - 4716 } else { c - 4715 };
    // 值域受调用方输入约束（公历年 1..=u32::MAX），下面的转换不会失败。
    let year_out = u32::try_from(year).unwrap_or(0);
    let month_out = u8::try_from(month).unwrap_or(1);
    let day_out = u8::try_from(day).unwrap_or(1);
    (year_out, month_out, day_out)
}

/// 把角度归一到 `[0, 360°)`，单位微度。
pub(crate) fn normalize_udeg(value: i128) -> i128 {
    value.rem_euclid(FULL_CIRCLE_UDEG)
}

/// 定点除法 `round(numerator / denominator)`，半值向 **+∞** 取整（对齐 JS `Math.round`）。
pub(crate) fn div_round_half_up(numerator: i64, denominator: i64) -> i64 {
    debug_assert!(denominator > 0);
    (2 * numerator + denominator).div_euclid(2 * denominator)
}

/// 定点正弦：入参为微度，返回 `sin` 的 1e6 倍（即 `[-1_000_000, 1_000_000]`）。
///
/// 象限归约后用 7 项 Taylor 展开；所有中间量以 1e15 定标并逐步降标，避免 `i128` 溢出。
/// 最大绝对误差 < 1 µ（1e-6），远小于旧工程 `f64` 的可观测差异。
pub(crate) fn sin_micro(angle_udeg: i128) -> i128 {
    const SCALE: i128 = 1_000_000_000_000_000; // 1e15
    const QUARTER: i128 = 90_000_000; // 90°

    let wrapped = angle_udeg.rem_euclid(FULL_CIRCLE_UDEG);
    let quadrant = wrapped / QUARTER;
    let offset = wrapped % QUARTER;
    let (x, negative) = match quadrant {
        0 => (offset, false),
        1 => (QUARTER - offset, false),
        2 => (offset, true),
        _ => (QUARTER - offset, true),
    };

    // r = x(°) · π/180，定标 1e15。
    let r = x * 3_141_592_653_589_793 / 180_000_000;
    let r_squared = r * r / SCALE;

    let mut sum = r;
    let mut term = r;
    let mut n: i128 = 1;
    while n <= 7 {
        let step = (2 * n) * (2 * n + 1);
        term = -(term * r_squared / SCALE) / step;
        sum += term;
        n += 1;
    }

    let micro = sum / 1_000_000_000; // 1e15 → 1e6
    if negative { -micro } else { micro }
}

/// 本地日期时间 → 自 J2000 起的微秒数（旧工程 `astronomy.ts:81-95` 的时间部分）。
///
/// `second` 不参与计算（旧工程同样只用分钟精度），见契约歧义报告。
pub(crate) fn us_since_j2000(
    year: u32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    tz_minutes: i32,
) -> i128 {
    let local_minutes = i64::from(hour) * 60 + i64::from(minute);
    let ut_total = local_minutes - i64::from(tz_minutes);
    let day_delta = ut_total.div_euclid(1440);
    let minute_of_day = ut_total.rem_euclid(1440);

    let jd = jd_from_date(year, month, day) + day_delta;
    // 旧工程：(utH - 12)/24 + minute/1440（天），换成微秒后与下面等价。
    i128::from(jd - J2000_EPOCH) * US_PER_DAY + i128::from(minute_of_day - 720) * 60_000_000
}

/// 自 J2000 起的微秒数 → 太阳视黄经，单位微度，`[0, 360°)`。
pub(crate) fn solar_longitude_from_us(us: i128) -> i64 {
    let mean_anomaly =
        normalize_udeg(MEAN_ANOMALY_OFFSET_UDEG + us * SOLAR_TERM_SPEED_Q / US_PER_DAY_Q);
    let mean_longitude =
        normalize_udeg(MEAN_LONGITUDE_OFFSET_UDEG + us * PRECESSION_SPEED_Q / US_PER_DAY_Q);

    let equation = (EQUATION_OF_CENTER_A * sin_micro(mean_anomaly)
        + EQUATION_OF_CENTER_B * sin_micro(2 * mean_anomaly)
        + EQUATION_OF_CENTER_C * sin_micro(3 * mean_anomaly))
        / UDEG_PER_DEG;

    let result = normalize_udeg(mean_longitude + equation);
    // 归一化后必在 [0, 3.6e8)，可安全收窄。
    i64::try_from(result).unwrap_or(0)
}

/// 太阳视黄经，单位微度，`[0, 360°)`。
///
/// 对应 `astronomy.ts:81-95` 的 `computeAstronomicalLambda`，唯一差异：时区偏移取自
/// `WorldClock`（`tz_minutes`）而不是 `round(longitude / 15)`——旧工程隐含「输入时间为
/// UTC+8」且用经度反推时区，两者在 tz=+8 且经度接近 120°E 时逐位一致。
///
/// `second` 不参与计算（旧工程同样只用分钟精度），见契约歧义报告。
pub(crate) fn solar_longitude_udeg(
    year: u32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    tz_minutes: i32,
) -> i64 {
    solar_longitude_from_us(us_since_j2000(year, month, day, hour, minute, tz_minutes))
}

/// 太阳视黄经（度）→ 该黄经所属**节令月**的地支索引（子 = 0）。
///
/// 对应 `astronomy.ts:124-137` 的 `getMonthBranchIndex`。
pub(crate) fn month_branch_from_udeg(lambda_udeg: i64) -> u8 {
    let lambda = i128::from(lambda_udeg).rem_euclid(FULL_CIRCLE_UDEG);
    let d = UDEG_PER_DEG;
    if lambda >= 345 * d || lambda < 15 * d {
        3 // 卯月起于惊蛰(345°)，跨年界至清明前
    } else if lambda < 45 * d {
        4
    } else if lambda < 75 * d {
        5
    } else if lambda < 105 * d {
        6
    } else if lambda < 135 * d {
        7
    } else if lambda < 165 * d {
        8
    } else if lambda < 195 * d {
        9
    } else if lambda < 225 * d {
        10
    } else if lambda < 255 * d {
        11
    } else if lambda < 285 * d {
        0
    } else if lambda < 315 * d {
        1
    } else {
        2
    }
}

/// 节令月的「起算节气」黄经（微度）：`TERM_LAMBDAS[(branch + 10) % 12]`，见 `astronomy.ts:388-390`。
pub(crate) fn month_term_udeg(branch: u8) -> i64 {
    let index = (usize::from(branch) + 10) % 12;
    i64::from(crate::constants::TERM_LAMBDAS[index]) * 1_000_000
}

/// 旧工程 `isBeforeLichun`（`astronomy.ts:139-143`）：月柱年界取立春。
pub(crate) fn is_before_lichun(month: u8, lambda_udeg: i64) -> bool {
    if month >= 3 {
        return false;
    }
    if month == 1 {
        return true;
    }
    i128::from(lambda_udeg) < 315 * UDEG_PER_DEG
}

/// 时支索引（子 = 0），对应 `astronomy.ts:367-370` 的 `getHourBranchIndex`。
pub(crate) fn hour_branch_from_hour(hour: u8) -> u8 {
    if !(1..23).contains(&hour) {
        return 0;
    }
    hour.div_ceil(2)
}
