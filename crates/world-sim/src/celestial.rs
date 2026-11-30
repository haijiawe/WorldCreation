//! 天体 v1（R38）：这个世界自己的太阳与月球。
//!
//! 在此之前，黄赤交角（23.439291°）与朔望月（29.530588861 天）是 `astro.rs` /
//! `fate-engine::almanac` 里的常数：数值对得上现实地球，但不属于任何世界，也没有
//! 「这个世界的月亮」这个概念。本模块把这两样搬进 `Physical.celestial`：
//!
//! - 世界是**现实地球**时，参数就是现实值（[`Celestial::REAL_EARTH`]），投影结果与
//!   R34–R36 逐位一致；
//! - 换一个世界，可以给一颗 20 天的月亮、把倾角拧到 0°，或者干脆没有月亮
//!   （`moon: None` → 天空条显示「这个世界没有月亮」）。
//!
//! 边界：v1 只有「一颗恒星 + 至多一颗卫星」的**参数**，不做轨道、摄动、行星、潮汐、
//! 双星。月相仍是平均朔望周期外推，不声称观测星历。

use serde::{Deserialize, Serialize};

pub use fate_engine::almanac::MoonOrbit;

/// 一个世界的天体参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Celestial {
    /// 自转轴相对公转面的倾角，微度。它决定太阳赤纬的振幅，从而决定四季与昼长变化；
    /// 0 表示没有季节（每天 12 小时昼，赤道以外也一样）。
    pub obliquity_micro_deg: i32,
    /// 这个世界唯一的卫星；`None` 表示没有月亮，天空条不会编一个月相出来。
    pub moon: Option<MoonOrbit>,
}

impl Celestial {
    /// 现实地球：23.439291° 的轴倾角 + 现实月球（平均朔望月 29.530588861 天）。
    ///
    /// 来源：IAU 2006 平黄赤交角；Meeus《Astronomical Algorithms》朔望月与 J2000 后首朔
    /// JD 2451550.26。都是 REAL，不是作者设定的整数。
    pub const REAL_EARTH: Self = Self {
        obliquity_micro_deg: 23_439_291,
        moon: Some(MoonOrbit::REAL_MOON),
    };

    /// 轴倾角的度数（`f64`，只给天文公式用，不参与任何裁决）。
    #[must_use]
    pub fn obliquity_deg(self) -> f64 {
        f64::from(self.obliquity_micro_deg) / 1_000_000.0
    }
}

impl Default for Celestial {
    fn default() -> Self {
        Self::REAL_EARTH
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_world_is_the_real_earth() {
        let celestial = Celestial::default();
        assert_eq!(celestial, Celestial::REAL_EARTH);
        assert!((celestial.obliquity_deg() - 23.439_291).abs() < 1e-9);
        let moon = celestial.moon.expect("real earth has a moon");
        assert_eq!(moon.synodic_us, 2_551_442_877_184);
        assert_eq!(moon.reference_new_moon_us, 454_464_000_000);
    }

    #[test]
    fn a_world_without_a_moon_says_so() {
        let barren = Celestial {
            moon: None,
            ..Celestial::REAL_EARTH
        };
        assert!(barren.moon.is_none());
        // 没有月亮不影响太阳：倾角还在，四季照旧。
        assert_eq!(barren.obliquity_micro_deg, 23_439_291);
    }

    #[test]
    fn a_tiltless_world_has_no_seasons() {
        let upright = Celestial {
            obliquity_micro_deg: 0,
            ..Celestial::REAL_EARTH
        };
        assert_eq!(upright.obliquity_deg(), 0.0);
    }

    #[test]
    fn serde_round_trip_keeps_both_bodies() {
        let json = serde_json::to_string(&Celestial::REAL_EARTH).expect("serializes");
        let back: Celestial = serde_json::from_str(&json).expect("deserializes");
        assert_eq!(back, Celestial::REAL_EARTH);
    }
}
