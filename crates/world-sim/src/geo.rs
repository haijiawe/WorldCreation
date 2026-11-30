//! 城市层的最小地理参照（R28；R35 起可参与太阳投影）。
//!
//! 世界网格仍是 5×5 抽象格，`Region.x/y` 不是经纬度；这里给每个气候码配一个
//! **现实参照城市**。R28 时它只是「这个气候带的城市像哪座真实城市」的标签；
//! R35 起城市坐标与时区也用于当地太阳时间投影（`astro::city_solar`），但仍然是
//! **作者选取的 15 个气候代表城市**，不是全球城市抽样，也不参与任何裁决。
//!
//! 坐标是公开城市中心点的近似值，精确到 0.01°；时区是标准时固定偏移，不含夏令时。

use serde::{Deserialize, Serialize};

/// 一个现实参照城市：既是展示标签，也是城市太阳投影的坐标来源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CityReference {
    /// 现实城市名（中文）。
    pub name: String,
    /// ISO 3166-1 alpha-2 国家/地区码；格陵兰用 `GL`。
    pub country_code: String,
    /// 城市中心纬度，单位百万分之一度（北正南负）。
    pub latitude_micro_deg: i32,
    /// 城市中心经度，单位百万分之一度（东正西负）。
    pub longitude_micro_deg: i32,
    /// 标准时（不含夏令时）的 UTC 偏移，单位分钟；东正西负。
    pub utc_offset_minutes: i16,
}

/// 现实参照数据的一句话出处；不随世界快照序列化。
pub const CITY_REFERENCE_NOTE: &str = "作者选取的 15 个气候代表城市，坐标为公开城市中心近似值（±0.01°），时区为标准时固定偏移（不含夏令时），不是全球城市抽样";

/// 按气候码取一个现实参照城市；未知码返回 `None`。
///
/// 气候码顺序见 `world_sim::state` 模块文档与 `biosphere.json` 的 `climate_codes`。
#[must_use]
pub fn reference_city_for_climate(climate_code: u8) -> Option<CityReference> {
    let (name, country_code, latitude_micro_deg, longitude_micro_deg, utc_offset_minutes) =
        match climate_code {
            0 => ("马瑙斯", "BR", -3_100_000, -60_020_000, -240),
            1 => ("孟买", "IN", 19_080_000, 72_880_000, 330),
            2 => ("达累斯萨拉姆", "TZ", -6_790_000, 39_280_000, 180),
            3 => ("利雅得", "SA", 24_710_000, 46_680_000, 180),
            4 => ("乌鲁木齐", "CN", 43_830_000, 87_620_000, 480),
            5 => ("乌兰巴托", "MN", 47_890_000, 106_910_000, 480),
            6 => ("巴塞罗那", "ES", 41_390_000, 2_170_000, 60),
            7 => ("宿州", "CN", 33_630_000, 116_980_000, 480),
            8 => ("伦敦", "GB", 51_510_000, -130_000, 0),
            9 => ("芝加哥", "US", 41_880_000, -87_630_000, -360),
            10 => ("丹佛", "US", 39_740_000, -104_990_000, -420),
            11 => ("雅库茨克", "RU", 62_030_000, 129_680_000, 540),
            12 => ("诺里尔斯克", "RU", 69_350_000, 88_200_000, 420),
            13 => ("伊卢利萨特", "GL", 69_220_000, -51_100_000, -180),
            14 => ("拉萨", "CN", 29_650_000, 91_140_000, 480),
            _ => return None,
        };
    Some(CityReference {
        name: name.to_string(),
        country_code: country_code.to_string(),
        latitude_micro_deg,
        longitude_micro_deg,
        utc_offset_minutes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_climate_code_has_a_reference_city() {
        for code in 0..=14 {
            let city = reference_city_for_climate(code).expect("15 个气候码都应有参照城市");
            assert!(!city.name.is_empty(), "气候码 {code} 的城市名不能为空");
            assert_eq!(city.country_code.len(), 2, "国家码必须是两位");
            assert!(
                (-90_000_000..=90_000_000).contains(&city.latitude_micro_deg),
                "纬度超出范围：{code}"
            );
            assert!(
                (-180_000_000..=180_000_000).contains(&city.longitude_micro_deg),
                "经度超出范围：{code}"
            );
            assert!(
                (-720..=840).contains(&city.utc_offset_minutes),
                "时区偏移超出范围：{code}"
            );
        }
        assert!(reference_city_for_climate(15).is_none(), "未知气候码不猜");
    }

    #[test]
    fn humid_subtropical_reference_is_the_expected_city() {
        let city = reference_city_for_climate(7).expect("湿润副热带");
        assert_eq!(city.name, "宿州");
        assert_eq!(city.country_code, "CN");
        assert_eq!(city.latitude_micro_deg, 33_630_000);
        assert_eq!(city.longitude_micro_deg, 116_980_000);
        assert_eq!(city.utc_offset_minutes, 480);
    }
}
