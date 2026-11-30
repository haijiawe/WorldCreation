//! 二十四节气与月相（R36）。
//!
//! 节气定义：太阳**视黄经**跨越 15° 的整数倍。黄经复用 [`crate::astro`] 的定点式
//! （与八字月柱同源），所以「节气分界」在命理与历法投影里永远是同一套数，不会出现
//! 两处各算一份、交节日附近互相矛盾。交节时刻用整数二分求到**分钟**。
//!
//! 月相是**平均朔望周期**近似：朔望周期与参考朔时刻由调用方的 [`MoonOrbit`] 给出
//! （R38 起从世界状态读，不再写死常数），线性外推。真实月球轨道摄动会让朔望时刻偏离
//! 均值达 ±0.6 天，所以本模块只声称「历法投影」，不声称观测星历；月龄与照亮比例都
//! 不是天文年历级精度。
//!
//! 时间口径与 [`crate::astro`] 相同：输入是**本地墙钟** + `tz_minutes`，内部先回推 UTC
//! 再算黄经。`second` 不参与计算。

use serde::{Deserialize, Serialize};

use crate::astro::{
    UDEG_PER_DEG, US_PER_DAY, days_in_month, normalize_udeg, sin_micro, solar_longitude_from_us,
    us_since_j2000,
};

/// 一整个圆周，单位微度。
const FULL_CIRCLE_UDEG: i128 = UDEG_PER_DEG * 360;

/// 相邻节气相差 15°。
const TERM_SPAN_UDEG: i128 = UDEG_PER_DEG * 15;

/// 半圈：把「自边界逆时针走过的角度」折成「是否已过界」。
const HALF_CIRCLE_UDEG: i128 = UDEG_PER_DEG * 180;

/// 一微秒。
const US_PER_MINUTE: i128 = 60_000_000;

/// 交节搜索窗口：15° 约 15.2 天，留 20 天余量。
const SEARCH_US: i128 = 20 * US_PER_DAY;

/// 一颗卫星（月球）的轨道参数：v1 只有朔望周期与参考朔（R38）。
///
/// 这是**世界自己的**月球，不是代码里的常数：`Celestial.moon` 为空表示这个世界没有月亮。
/// 默认值 [`Self::REAL_MOON`] 是现实地球的月球（平均朔望月 29.530588861 天、J2000 后首朔
/// JD 2451550.26），换一个世界可以给出 20 天的月亮或干脆没有。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoonOrbit {
    /// 朔望月长度，微秒；必须 `> 0`（0 按 1 微秒处理，不 panic）。
    pub synodic_us: u64,
    /// 参考朔时刻，J2000 起算的微秒数（可为负）；相位从这里起算。
    pub reference_new_moon_us: i64,
}

impl MoonOrbit {
    /// 现实地球的月球：29.530588861 天，J2000 后首朔 JD 2451550.26。
    pub const REAL_MOON: Self = Self {
        synodic_us: 2_551_442_877_184,
        reference_new_moon_us: 454_464_000_000,
    };
}

impl Default for MoonOrbit {
    fn default() -> Self {
        Self::REAL_MOON
    }
}

/// 二十四节气名，**春分起序**（黄经 0°、15°、…、345°）。
///
/// 与 [`crate::constants::TERM_LAMBDAS`] 是同一套黄经口径：`TERM_LAMBDAS` 按立春起序
/// 只列十二「节」，本表列全部二十四「节 + 气」。
pub const SOLAR_TERM_NAMES: [&str; 24] = [
    "春分", "清明", "谷雨", "立夏", "小满", "芒种", "夏至", "小暑", "大暑", "立秋", "处暑", "白露",
    "秋分", "寒露", "霜降", "立冬", "小雪", "大雪", "冬至", "小寒", "大寒", "立春", "雨水", "惊蛰",
];

/// 一个节气时刻。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolarTerm {
    /// 节气序号，`0..24`，`0` = 春分。
    pub index: u8,
    /// 节气名。
    pub name: &'static str,
    /// 该节气对应太阳黄经，度（`0`、`15`、…、`345`）。
    pub lambda_deg: u16,
    /// 距上次交节过去了多少分钟（向下取整）。
    pub entered_minutes_ago: i32,
    /// 距下次交节还有多少分钟（向上取整到分钟边界）。
    pub minutes_to_next: i32,
    /// 下次交节对应的太阳黄经，度。
    pub next_lambda_deg: u16,
}

/// 一个月相时刻。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoonPhase {
    /// 月龄，千分之一日（`0..=29531`）。
    pub age_days_milli: u32,
    /// 相位，千分比：`0` 朔、`500` 望、`1000` 回到朔。
    pub fraction_permille: u16,
    /// 照亮比例，千分比。
    pub illumination_permille: u16,
    /// 八分法月相名。
    pub name: &'static str,
}

/// 节气/月相投影为何失败。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AlmanacError {
    /// 输入日期不是合法的公历日期。
    #[error("date {year:04}-{month:02}-{day:02} is not a valid civil date")]
    InvalidDate {
        /// 公历年。
        year: u32,
        /// 公历月。
        month: u8,
        /// 公历日。
        day: u8,
    },
}

/// 给定本地日期时间与 UTC 偏移，求此刻所处的节气与两侧交节距离。
///
/// # Errors
///
/// 日期非法时返回 [`AlmanacError::InvalidDate`]。
pub fn solar_term_at(
    year: u32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    tz_minutes: i32,
) -> Result<SolarTerm, AlmanacError> {
    validate_date(year, month, day)?;

    let us = us_since_j2000(year, month, day, hour, minute, tz_minutes);
    let lambda = i128::from(solar_longitude_from_us(us));
    let index = u8::try_from(lambda / TERM_SPAN_UDEG).unwrap_or(0);
    let boundary = i128::from(index) * TERM_SPAN_UDEG;

    // 上一次交节：窗口左端一定在界前，右端（此刻）一定在界后。
    let mut low = us - SEARCH_US;
    let mut high = us;
    while high - low > US_PER_MINUTE {
        let mid = low + (high - low) / 2;
        if is_past(mid, boundary) {
            high = mid;
        } else {
            low = mid;
        }
    }
    // `high` 是第一个「已过界」的分钟采样；向上取整到分钟，免得报 0 分钟却仍算上一节。
    let entered_minutes_ago = i32::try_from((us - high).div_euclid(US_PER_MINUTE)).unwrap_or(0);

    // 下一次交节：窗口左端（此刻）在界前，右端一定在界后。
    let next_boundary = boundary + TERM_SPAN_UDEG;
    let mut low = us;
    let mut high = us + SEARCH_US;
    while high - low > US_PER_MINUTE {
        let mid = low + (high - low) / 2;
        if is_past(mid, next_boundary) {
            high = mid;
        } else {
            low = mid;
        }
    }
    let minutes_to_next = i32::try_from((high - us).div_euclid(US_PER_MINUTE)).unwrap_or(0);

    let next_index = u8::try_from(next_boundary / TERM_SPAN_UDEG).unwrap_or(0) % 24;
    Ok(SolarTerm {
        index,
        name: SOLAR_TERM_NAMES[usize::from(index)],
        lambda_deg: u16::from(index) * 15,
        entered_minutes_ago,
        minutes_to_next,
        next_lambda_deg: u16::from(next_index) * 15,
    })
}

/// 给定世界自己的卫星轨道、本地日期时间与 UTC 偏移，求月相。
///
/// # Errors
///
/// 日期非法时返回 [`AlmanacError::InvalidDate`]。
pub fn moon_phase_at(
    orbit: &MoonOrbit,
    year: u32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    tz_minutes: i32,
) -> Result<MoonPhase, AlmanacError> {
    validate_date(year, month, day)?;

    let us = us_since_j2000(year, month, day, hour, minute, tz_minutes);
    let synodic = i128::from(orbit.synodic_us.max(1));
    let reference = i128::from(orbit.reference_new_moon_us);
    let age = (us - reference).rem_euclid(synodic);
    let fraction_permille = u16::try_from(age * 1000 / synodic).unwrap_or(0);
    let age_days_milli = u32::try_from(age * 1000 / US_PER_DAY).unwrap_or(0);

    // 照亮比例 = (1 - cos(2πf)) / 2；cos(x) = sin(x + 90°)。
    let angle_udeg = i128::from(fraction_permille) * (FULL_CIRCLE_UDEG / 1000);
    let cos_micro = sin_micro(angle_udeg + FULL_CIRCLE_UDEG / 4);
    let illumination_permille = u16::try_from((1_000_000 - cos_micro).max(0) / 2000).unwrap_or(0);

    Ok(MoonPhase {
        age_days_milli,
        fraction_permille,
        illumination_permille,
        name: phase_name(fraction_permille),
    })
}

/// 该时刻是否已越过 `boundary`（自边界逆时针走过的角度小于半圈）。
fn is_past(us: i128, boundary: i128) -> bool {
    let lambda = i128::from(solar_longitude_from_us(us));
    normalize_udeg(lambda - boundary) < HALF_CIRCLE_UDEG
}

/// 八分法月相名：每 1/8 周期一格，边界按千分比上取整。
fn phase_name(fraction_permille: u16) -> &'static str {
    match fraction_permille {
        0..=62 => "新月",
        63..=187 => "蛾眉月",
        188..=312 => "上弦月",
        313..=437 => "盈凸月",
        438..=562 => "满月",
        563..=687 => "亏凸月",
        688..=812 => "下弦月",
        813..=937 => "残月",
        _ => "新月",
    }
}

/// 校验公历日期；月/日越界返回 [`AlmanacError::InvalidDate`]。
fn validate_date(year: u32, month: u8, day: u8) -> Result<(), AlmanacError> {
    let valid = days_in_month(year, month).is_some_and(|days| day >= 1 && u32::from(day) <= days);
    if valid {
        Ok(())
    } else {
        Err(AlmanacError::InvalidDate { year, month, day })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026 年春分（ephem 锚点 2026-03-20T14:45:49Z，北京时间 22:45）。
    ///
    /// 容差与 `tests/almanac_anchors.rs` 一致：定点式不含章动、只保留三项中心差，
    /// 相对 VSOP87 视黄经实测偏差可达 18 分钟。
    #[test]
    fn equinox_2026_falls_on_the_expected_minute() {
        let term = solar_term_at(2026, 3, 20, 22, 46, 480).expect("valid date");
        assert_eq!(term.index, 0);
        assert_eq!(term.name, "春分");
        assert!(term.entered_minutes_ago.abs() <= 30, "{term:?}");
    }

    /// 夏至前后：交节前属于芒种，交节后属于夏至。
    #[test]
    fn solstice_2026_switches_at_the_boundary() {
        // 锚点 2026-06-21T08:24:31Z = 北京时间 16:24；两侧各留 30 分钟容差。
        let before = solar_term_at(2026, 6, 21, 15, 20, 480).expect("valid date");
        let after = solar_term_at(2026, 6, 21, 17, 10, 480).expect("valid date");
        assert_eq!(before.index, 5, "{before:?}");
        assert_eq!(before.name, "芒种");
        assert_eq!(after.index, 6, "{after:?}");
        assert_eq!(after.name, "夏至");
    }

    #[test]
    fn invalid_date_is_refused() {
        assert_eq!(
            solar_term_at(2026, 2, 30, 0, 0, 0),
            Err(AlmanacError::InvalidDate {
                year: 2026,
                month: 2,
                day: 30
            })
        );
    }

    /// 2026-01-18T19:51:54Z 是朔：北京时间 1 月 19 日 03:51。
    #[test]
    fn new_moon_2026_january_has_dark_moon() {
        let moon =
            moon_phase_at(&MoonOrbit::REAL_MOON, 2026, 1, 19, 3, 52, 480).expect("valid date");
        assert!(moon.illumination_permille < 20, "{moon:?}");
        assert_eq!(moon.name, "新月");
    }

    /// 2026-02-01T22:09:10Z 是望：北京时间 2 月 2 日 06:09。
    #[test]
    fn full_moon_2026_february_is_bright() {
        let moon = moon_phase_at(&MoonOrbit::REAL_MOON, 2026, 2, 2, 6, 9, 480).expect("valid date");
        assert!(moon.illumination_permille > 980, "{moon:?}");
        assert_eq!(moon.name, "满月");
    }

    /// R38：月亮的周期属于世界。把朔望月改成 20 天，10 天后必须是望（500‰），
    /// 而现实月球在同一日期还不到望——同一条公式、不同的世界参数。
    #[test]
    fn a_world_with_a_twenty_day_moon_has_its_own_phases() {
        let fast = MoonOrbit {
            synodic_us: 20 * 86_400 * 1_000_000,
            reference_new_moon_us: 0,
        };
        let half = moon_phase_at(&fast, 2000, 1, 11, 12, 0, 0).expect("valid date");
        assert_eq!(half.fraction_permille, 500, "{half:?}");
        assert!(half.illumination_permille > 980, "{half:?}");
        assert_eq!(half.name, "满月");

        // 同一天的现实月球不是望。
        let real = moon_phase_at(&MoonOrbit::REAL_MOON, 2000, 1, 11, 12, 0, 0).expect("valid");
        assert!(
            real.fraction_permille.abs_diff(500) > 100,
            "现实月球不该在 2000-01-11 是望：{real:?}"
        );
    }

    #[test]
    fn moon_phase_is_continuous_across_a_synodic_month() {
        let first = moon_phase_at(&MoonOrbit::REAL_MOON, 2026, 5, 1, 0, 0, 0).expect("valid date");
        let later = moon_phase_at(&MoonOrbit::REAL_MOON, 2026, 5, 20, 0, 0, 0).expect("valid date");
        // 19 天推进 19 / 29.530588861 ≈ 643 千分比，允许分钟口径带来的 ±5。
        let expected = (u32::from(first.fraction_permille) + 643) % 1000;
        let actual = u32::from(later.fraction_permille);
        assert!(
            actual.abs_diff(expected) <= 5,
            "first={first:?} later={later:?} expected={expected}"
        );
    }
}
