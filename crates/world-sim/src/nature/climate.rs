//! Climate and weather: season-driven temperature, a weighted weather draw, and the extreme
//! days that degrade an environment.
//!
//! Weather is not stored: it is re-derived for a region and a day from the deterministic RNG
//! stream the system owns. Only the *consequences* of an extreme day (a degradation step) are
//! recorded, as an event. That keeps `WorldState` free of a weather field while still making
//! the sequence of extreme days replayable: same seed, same stream, same weather.

use world_domain::CentiCelsius;

use crate::economy::SEASON_COUNT;

/// One kind of weather a region can have on one day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weather {
    /// Clear sky.
    Clear,
    /// Overcast.
    Cloudy,
    /// Ordinary rain.
    Rain,
    /// Thunderstorm.
    Storm,
    /// Snowfall.
    Snow,
    /// Drought.
    Drought,
    /// Flood.
    Flood,
    /// High wind.
    Wind,
    /// Hail.
    Hail,
    /// Dust storm.
    Sandstorm,
}

impl Weather {
    /// Every weather kind, in code order.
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

    /// How many weather kinds there are.
    pub const COUNT: usize = Self::ALL.len();

    /// The stable code of the kind.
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

    /// The stable spelling of the kind.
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

    /// Looks a kind up by code.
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

    /// Returns `true` for weather that damages the region it lands on.
    ///
    /// The set is the old engine's extreme list (storm, snow, drought, flood, wind, hail, dust
    /// storm): every one of them is a day a harvest can be lost on. Snow counts even though it
    /// is not violent, because in a temperate world it is the extreme that kills crops.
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

/// Weather weights in basis points per season, summing to `10_000` per row.
///
/// Rows are spring, summer, autumn, winter. Snow only falls in winter and drought only bites in
/// summer, which is what makes a season a real constraint rather than a label: a snow event in
/// spring is not "unlikely", it is impossible.
pub const WEATHER_WEIGHTS_BP: [[u16; Weather::COUNT]; SEASON_COUNT] = [
    // spring: clear cloudy rain storm snow drought flood wind hail sandstorm
    [3_500, 2_500, 2_000, 500, 0, 0, 800, 500, 200, 0],
    // summer
    [5_000, 1_500, 800, 600, 0, 700, 200, 300, 400, 500],
    // autumn
    [3_000, 2_500, 1_800, 700, 200, 0, 700, 800, 300, 0],
    // winter
    [2_000, 2_500, 800, 500, 2_500, 0, 300, 1_200, 200, 0],
];

/// The sum the weight rows must have: one hundred percent in basis points.
pub const WEATHER_WEIGHT_TOTAL_BP: u16 = 10_000;

/// The extreme weather kinds a season can produce, in draw order.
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

/// The chance of an extreme day, in basis points, per season.
///
/// Winter is the harshest and summer the mildest. The probability is applied to the same draw
/// that picks the weather, so an extreme day and its weather are one decision.
pub const EXTREME_WEATHER_PROBABILITY_BP: [i32; SEASON_COUNT] = [300, 200, 200, 350];

/// The temperature a season sits at before the climate is applied, in hundredths of a degree.
pub const SEASON_BASE_TEMPERATURE: [CentiCelsius; SEASON_COUNT] = [
    CentiCelsius::new(1_500),
    CentiCelsius::new(2_500),
    CentiCelsius::new(1_200),
    CentiCelsius::new(-500),
];

/// The temperature offset of each climate code, in hundredths of a degree.
///
/// Indexed by [`crate::state::Region::climate_code`] (`0..=14`), matching the yield table in
/// [`crate::economy::CLIMATE_YIELD_BP`]: warm codes yield more and sit hotter, the ice cap
/// yields nothing and sits coldest. Code `14` is the mild "other" bucket.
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

/// The offset used for a climate code outside `0..=14`.
pub const UNKNOWN_CLIMATE_TEMPERATURE_OFFSET: CentiCelsius = CentiCelsius::new(0);

/// Wraps a season index into `0..SEASON_COUNT`.
#[must_use]
pub const fn season_index(season: usize) -> usize {
    season % SEASON_COUNT
}

/// Picks the weather of one day from a basis-point draw.
///
/// `roll_bp` is taken modulo one hundred percent, so any `u32` is a legal draw. The rows are
/// walked in weather-code order, which makes the choice a pure function of the roll and keeps
/// the mapping stable if a weight is later tuned.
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
    // Unreachable while the row sums to one hundred percent; the fallback keeps the function
    // total instead of panicking on a future weight edit.
    Weather::Cloudy
}

/// The temperature of a season in a climate, in hundredths of a degree Celsius.
///
/// A pure function of the two inputs: the season sets the baseline and the climate code shifts
/// it. Two worlds with the same clock, same tick and same climate read the same temperature
/// forever, which is what lets a test assert "summer is warmer than winter" without a clock.
#[must_use]
pub fn temperature(season: usize, climate_code: u8) -> CentiCelsius {
    let base = SEASON_BASE_TEMPERATURE[season_index(season)];
    let offset = CLIMATE_TEMPERATURE_OFFSET
        .get(usize::from(climate_code))
        .copied()
        .unwrap_or(UNKNOWN_CLIMATE_TEMPERATURE_OFFSET);
    CentiCelsius::new(base.get().saturating_add(offset.get()))
}

/// Returns the extreme weather of the day, if the day is extreme.
///
/// One draw decides both questions: the low four digits are the probability roll, the digits
/// above them pick among the season's extreme kinds. So a caller needs one `u32` per region and
/// day, not two.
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
        // The weight table is the contract, so it must be falsifiable: over the whole 0..10_000
        // roll space a season has to draw each weather exactly as often as its weight says, and
        // never draw a weather it weighs at zero. A hand-written "spring cannot snow" list would
        // pass even if the table silently drifted; the exact counts cannot.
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
        // The prohibitions the old engine spelled out by hand still hold, now as a consequence.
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
        // The lowest non-extreme roll for winter is exactly the probability.
        let probability = u32::try_from(EXTREME_WEATHER_PROBABILITY_BP[3]).unwrap_or(0);
        assert_eq!(extreme_weather(3, probability), None);
        assert!(extreme_weather(3, probability - 1).is_some());
    }

    #[test]
    fn temperatures_are_ordered_by_season_and_climate() {
        // Summer, spring, autumn, winter, in that order, for a temperate climate.
        let summer = temperature(1, 8);
        let spring = temperature(0, 8);
        let autumn = temperature(2, 8);
        let winter = temperature(3, 8);
        assert!(summer > spring, "{summer:?} should beat {spring:?}");
        assert!(spring > autumn, "{spring:?} should beat {autumn:?}");
        assert!(autumn > winter, "{autumn:?} should beat {winter:?}");

        // The ice cap is genuinely cold and the desert genuinely hot.
        assert!(temperature(3, 13).get() < 0, "an ice-cap winter freezes");
        assert!(temperature(1, 3).get() > 3_000, "a desert summer bakes");

        // An unknown climate code falls back instead of panicking.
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
        // One draw in `0..4 * 10 000` decides both "is it extreme" and "which extreme", so the
        // table can be checked exactly rather than statistically.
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
