//! 气候与天气：季节驱动的温度、加权天气抽取，以及使环境退化的极端
//! 日子。
//!
//! 天气不被存储：它按确定性 RNG 流为某个区域和某一天重新推导，
//! 该流由系统拥有。只有极端日的*后果*（一次退化步进）被
//! 记录为事件。这既让 `WorldState` 不含天气字段，又让
//! 极端日的序列可回放：同一种子、同一流、同一天气。

use world_domain::CentiCelsius;

use crate::economy::SEASON_COUNT;

/// 一个区域某天可能拥有的一种天气。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weather {
    /// 晴空。
    Clear,
    /// Overcast.
    Cloudy,
    /// 寻常降雨。
    Rain,
    /// Thunderstorm.
    Storm,
    /// Snowfall.
    Snow,
    /// Drought.
    Drought,
    /// Flood.
    Flood,
    /// 大风。
    Wind,
    /// Hail.
    Hail,
    /// 沙尘暴。
    Sandstorm,
}

impl Weather {
    /// 每种天气类型，按码序。
    pub const ALL: [Self; 10] = [
        Self::Clear,
        Self::Cloudy,
        Self::Rain,
        Self::Storm,
        Self::Snow,
        Self::Drought,
        Self::Flood,
        Self::Wind,
        Self::Hail,
        Self::Sandstorm,
    ];

    /// 有多少种天气类型。
    pub const COUNT: usize = Self::ALL.len();

    /// 该类型的稳定码。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Clear => 0,
            Self::Cloudy => 1,
            Self::Rain => 2,
            Self::Storm => 3,
            Self::Snow => 4,
            Self::Drought => 5,
            Self::Flood => 6,
            Self::Wind => 7,
            Self::Hail => 8,
            Self::Sandstorm => 9,
        }
    }

    /// 该类型的稳定拼写。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Cloudy => "cloudy",
            Self::Rain => "rain",
            Self::Storm => "storm",
            Self::Snow => "snow",
            Self::Drought => "drought",
            Self::Flood => "flood",
            Self::Wind => "wind",
            Self::Hail => "hail",
            Self::Sandstorm => "sandstorm",
        }
    }

    /// 按码查找一种类型。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Clear),
            1 => Some(Self::Cloudy),
            2 => Some(Self::Rain),
            3 => Some(Self::Storm),
            4 => Some(Self::Snow),
            5 => Some(Self::Drought),
            6 => Some(Self::Flood),
            7 => Some(Self::Wind),
            8 => Some(Self::Hail),
            9 => Some(Self::Sandstorm),
            _ => None,
        }
    }

    /// 对会给所落区域造成损害的天气返回 `true`。
    ///
    /// 这个集合是旧引擎的极端清单（暴风雨、雪、旱、洪、风、冰雹、沙尘
    /// 暴）：其中每一个都是可能失收的一天。雪也算，尽管它
    /// 并不暴烈，因为在温带世界里它正是杀死庄稼的极端天气。
    #[must_use]
    pub const fn is_extreme(self) -> bool {
        matches!(
            self,
            Self::Storm
                | Self::Snow
                | Self::Drought
                | Self::Flood
                | Self::Wind
                | Self::Hail
                | Self::Sandstorm
        )
    }
}

/// 按季节的天气权重（以基点计），每行之和为 `10_000`。
///
/// 各行依次是春、夏、秋、冬。雪只在冬季落，旱只在
/// 夏季发作，这就是让季节成为真实约束而不是标签的原因：春季的
/// 雪事件不是“不太可能”，而是不可能。
pub const WEATHER_WEIGHTS_BP: [[u16; Weather::COUNT]; SEASON_COUNT] = [
    // 春：晴 多云 雨 暴风雨 雪 旱 洪水 风 冰雹 沙暴
    [3_500, 2_500, 2_000, 500, 0, 0, 800, 500, 200, 0],
    // summer
    [5_000, 1_500, 800, 600, 0, 700, 200, 300, 400, 500],
    // autumn
    [3_000, 2_500, 1_800, 700, 200, 0, 700, 800, 300, 0],
    // winter
    [2_000, 2_500, 800, 500, 2_500, 0, 300, 1_200, 200, 0],
];

/// 权重行必须达到的总和：一百分的基点表示。
pub const WEATHER_WEIGHT_TOTAL_BP: u16 = 10_000;

/// 一个季节可产出的极端天气类型，按抽取顺序。
pub const EXTREME_BY_SEASON: [[Weather; 5]; SEASON_COUNT] = [
    [
        Weather::Storm,
        Weather::Flood,
        Weather::Hail,
        Weather::Wind,
        Weather::Storm,
    ],
    [
        Weather::Drought,
        Weather::Storm,
        Weather::Hail,
        Weather::Sandstorm,
        Weather::Flood,
    ],
    [
        Weather::Storm,
        Weather::Flood,
        Weather::Wind,
        Weather::Hail,
        Weather::Storm,
    ],
    [
        Weather::Snow,
        Weather::Storm,
        Weather::Wind,
        Weather::Flood,
        Weather::Snow,
    ],
];

/// 每个季节极端日的概率，以基点计。
///
/// 冬季最严酷、夏季最温和。该概率应用到抽取天气的
/// 同一次掷骰上，所以极端日与其天气是一次决策。
pub const EXTREME_WEATHER_PROBABILITY_BP: [i32; SEASON_COUNT] = [300, 200, 200, 350];

/// 气候应用之前一个季节所处的温度，以百分之一度计。
pub const SEASON_BASE_TEMPERATURE: [CentiCelsius; SEASON_COUNT] = [
    CentiCelsius::new(1_500),
    CentiCelsius::new(2_500),
    CentiCelsius::new(1_200),
    CentiCelsius::new(-500),
];

/// 每个气候码的温度偏移，以百分之一度计。
///
/// 按 [`crate::state::Region::climate_code`]（`0..=14`）索引，与
/// [`crate::economy::CLIMATE_YIELD_BP`] 中的产量表对应：暖码产量更高且更热，冰盖
/// 不产任何东西且最冷。码 `14` 是温和的“其他”桶。
pub const CLIMATE_TEMPERATURE_OFFSET: [CentiCelsius; 15] = [
    CentiCelsius::new(1_000),
    CentiCelsius::new(900),
    CentiCelsius::new(700),
    CentiCelsius::new(1_500),
    CentiCelsius::new(1_400),
    CentiCelsius::new(600),
    CentiCelsius::new(400),
    CentiCelsius::new(300),
    CentiCelsius::new(0),
    CentiCelsius::new(-100),
    CentiCelsius::new(-600),
    CentiCelsius::new(-900),
    CentiCelsius::new(-1_500),
    CentiCelsius::new(-2_500),
    CentiCelsius::new(500),
];

/// `0..=14` 之外的气候码所用的偏移。
pub const UNKNOWN_CLIMATE_TEMPERATURE_OFFSET: CentiCelsius = CentiCelsius::new(0);

/// 把季节索引折回 `0..SEASON_COUNT`。
#[must_use]
pub const fn season_index(season: usize) -> usize {
    season % SEASON_COUNT
}

/// 从一次基点掷骰中挑选某一天的天气。
///
/// `roll_bp` 对一百分取模，所以任何 `u32` 都是合法掷骰。各行按
/// 天气码顺序遍历，这让选择成为掷骰的纯函数，并在
/// 之后调整权重时保持映射稳定。
#[must_use]
pub fn pick_weather(season: usize, roll_bp: u32) -> Weather {
    let row = WEATHER_WEIGHTS_BP[season_index(season)];
    let mut roll = (roll_bp % u32::from(WEATHER_WEIGHT_TOTAL_BP)) as u16;
    for (index, weight) in row.iter().enumerate() {
        if roll < *weight {
            return Weather::ALL[index];
        }
        roll -= *weight;
    }
    // 在该行之和为一百分时不可达；回退让函数保持
    // 全函数，而不是在未来某次权重编辑时 panic。
    Weather::Cloudy
}

/// 某个气候下某个季节的温度，以摄氏度百分之一计。
///
/// 两个输入的纯函数：季节设定基线，气候码
/// 平移它。具有相同时钟、相同 tick 和相同气候的两个世界永远读出
/// 相同温度，这正是让测试能在没有时钟的情况下断言“夏天比冬天暖”的原因。
#[must_use]
pub fn temperature(season: usize, climate_code: u8) -> CentiCelsius {
    let base = SEASON_BASE_TEMPERATURE[season_index(season)];
    let offset = CLIMATE_TEMPERATURE_OFFSET
        .get(usize::from(climate_code))
        .copied()
        .unwrap_or(UNKNOWN_CLIMATE_TEMPERATURE_OFFSET);
    CentiCelsius::new(base.get().saturating_add(offset.get()))
}

/// 若这一天是极端日，返回该日的极端天气。
///
/// 一次掷骰同时决定两个问题：低四位是概率掷骰，
/// 其上的位在该季节的极端类型中选择。所以调用方每个区域每天只需要一个
/// `u32`，而不是两个。
#[must_use]
pub fn extreme_weather(season: usize, roll_bp: u32) -> Option<Weather> {
    let probability = EXTREME_WEATHER_PROBABILITY_BP[season_index(season)];
    let roll = (roll_bp % u32::from(WEATHER_WEIGHT_TOTAL_BP)) as i32;
    if roll >= probability {
        return None;
    }
    let kinds = EXTREME_BY_SEASON[season_index(season)];
    let index = ((roll_bp / u32::from(WEATHER_WEIGHT_TOTAL_BP)) as usize) % kinds.len();
    Some(kinds[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_weight_row_sums_to_one_hundred_percent() {
        for (season, row) in WEATHER_WEIGHTS_BP.iter().enumerate() {
            let total: u16 = row.iter().copied().sum();
            assert_eq!(
                total, WEATHER_WEIGHT_TOTAL_BP,
                "season {season} weighs {total} instead of {WEATHER_WEIGHT_TOTAL_BP}"
            );
        }
    }

    #[test]
    fn every_season_draws_exactly_the_weather_its_table_weighs() {
        // 权重表就是契约，所以它必须可证伪：在整个 0..10_000
        // 掷骰空间中，一个季节抽出每种天气的次数必须恰好等于其权重所述，
        // 且永不抽出权重为零的天气。手写的“春不能下雪”清单即使
        // 表悄悄漂移也会通过；精确计数不会。
        for (season, row) in WEATHER_WEIGHTS_BP.iter().enumerate() {
            for weather in Weather::ALL {
                let drawn = (0..10_000u32)
                    .filter(|roll| pick_weather(season, *roll) == weather)
                    .count();
                let expected = usize::from(row[usize::from(weather.code())]);
                assert_eq!(
                    drawn, expected,
                    "season {season} drew {weather:?} {drawn} times, its weight says {expected}"
                );
            }
        }
        // 旧引擎手工写明的禁令仍然成立，如今作为推论。
        for roll in 0..10_000u32 {
            assert_ne!(pick_weather(0, roll), Weather::Snow, "spring cannot snow");
            assert_ne!(pick_weather(1, roll), Weather::Snow, "summer cannot snow");
            assert_ne!(
                pick_weather(3, roll),
                Weather::Drought,
                "winter cannot drought"
            );
            assert_ne!(
                pick_weather(0, roll),
                Weather::Sandstorm,
                "spring cannot sandstorm"
            );
        }
    }

    #[test]
    fn every_roll_lands_inside_the_row() {
        for season in 0..SEASON_COUNT {
            let mut counts = [0u32; Weather::COUNT];
            for roll in 0..10_000u32 {
                counts[usize::from(pick_weather(season, roll).code())] += 1;
            }
            assert_eq!(counts.iter().sum::<u32>(), 10_000);
        }
    }

    #[test]
    fn extreme_days_are_rare_and_only_from_the_season_list() {
        for season in 0..SEASON_COUNT {
            let allowed = EXTREME_BY_SEASON[season];
            let mut extreme = 0u32;
            for roll in 0..100_000u32 {
                if let Some(weather) = extreme_weather(season, roll) {
                    extreme += 1;
                    assert!(
                        allowed.contains(&weather),
                        "season {season} produced {weather:?} outside {allowed:?}"
                    );
                    assert!(weather.is_extreme());
                }
            }
            let per_ten_thousand = extreme / 10;
            let expected = u32::try_from(EXTREME_WEATHER_PROBABILITY_BP[season]).unwrap_or(0);
            assert_eq!(
                per_ten_thousand, expected,
                "season {season} extreme rate drifted"
            );
        }
    }

    #[test]
    fn a_normal_roll_is_not_extreme() {
        // 冬季最低的非极端掷骰恰好等于该概率。
        let probability = u32::try_from(EXTREME_WEATHER_PROBABILITY_BP[3]).unwrap_or(0);
        assert_eq!(extreme_weather(3, probability), None);
        assert!(extreme_weather(3, probability - 1).is_some());
    }

    #[test]
    fn temperatures_are_ordered_by_season_and_climate() {
        // 温带气候下依次为夏、春、秋、冬。
        let summer = temperature(1, 8);
        let spring = temperature(0, 8);
        let autumn = temperature(2, 8);
        let winter = temperature(3, 8);
        assert!(summer > spring, "{summer:?} should beat {spring:?}");
        assert!(spring > autumn, "{spring:?} should beat {autumn:?}");
        assert!(autumn > winter, "{autumn:?} should beat {winter:?}");

        // 冰盖确实冷，沙漠确实热。
        assert!(temperature(3, 13).get() < 0, "an ice-cap winter freezes");
        assert!(temperature(1, 3).get() > 3_000, "a desert summer bakes");

        // 未知气候码回退而不是 panic。
        assert_eq!(
            temperature(0, 99),
            CentiCelsius::new(
                SEASON_BASE_TEMPERATURE[0].get() + UNKNOWN_CLIMATE_TEMPERATURE_OFFSET.get()
            )
        );
    }

    #[test]
    fn weather_codes_round_trip() {
        for weather in Weather::ALL {
            assert_eq!(Weather::from_code(weather.code()), Some(weather));
            assert!(!weather.as_str().is_empty());
        }
        assert_eq!(Weather::COUNT, 10);
        assert_eq!(Weather::from_code(10), None);
        assert!(Weather::Storm.is_extreme());
        assert!(!Weather::Clear.is_extreme());
        assert!(!Weather::Rain.is_extreme());
        assert!(Weather::Snow.is_extreme());
    }

    #[test]
    fn extreme_days_match_the_probability_table_exactly() {
        // `0..4 * 10 000` 中的一次掷骰同时决定“是否极端”和“哪种极端”，所以
        // 该表可以精确检查而不是统计检查。
        for season in 0..SEASON_COUNT {
            let span = u32::from(WEATHER_WEIGHT_TOTAL_BP) * 4;
            let mut extremes = 0u32;
            for roll in 0..span {
                if let Some(weather) = extreme_weather(season, roll) {
                    extremes += 1;
                    assert!(
                        EXTREME_BY_SEASON[season].contains(&weather),
                        "{weather:?} is not a {season} extreme"
                    );
                }
            }
            let expected = u32::try_from(
                i64::from(span) * i64::from(EXTREME_WEATHER_PROBABILITY_BP[season])
                    / i64::from(WEATHER_WEIGHT_TOTAL_BP),
            )
            .expect("a positive count");
            assert_eq!(
                extremes, expected,
                "season {season} must be extreme on exactly its own share of rolls"
            );
        }
    }

    #[test]
    fn winter_never_droughts_and_summer_never_haars() {
        let span = u32::from(WEATHER_WEIGHT_TOTAL_BP) * 4;
        for roll in 0..span {
            let weather = pick_weather(3, roll % u32::from(WEATHER_WEIGHT_TOTAL_BP));
            assert_ne!(weather, Weather::Drought);
            assert_ne!(weather, Weather::Sandstorm);
            let summer = pick_weather(1, roll % u32::from(WEATHER_WEIGHT_TOTAL_BP));
            assert_ne!(summer, Weather::Snow);
        }
    }
}
