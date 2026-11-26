//! L3 — climate: zones, temperature, precipitation.
//!
//! ### Interface contract (do not rename)
//!
//! The integration surface:
//!
//! - [`Climate::zones`] — every zone on the primary planet. The L3→L4 feedback
//!   fires when a zone is [`ClimateKind::TropicalRainforest`] with
//!   `avg_precipitation_mm > 2000`.
//! - [`Climate::is_tropical_rainforest`] — the predicate the feedback uses, so the
//!   rule lives with the data rather than in the pipeline.
//!
//! New fields may be added freely (append them at the end, keep the derives).
//!
//! ### Model
//!
//! The zone table is a **latitude-band model with continentality and altitude
//! sub-cells**, in the style of the retired `ClimateLayer.ts`, but re-derived on
//! quantised, reproducible arithmetic instead of a `0..1` float soup. Each zone is a
//! real function of the archetype's [`ClimateBias`](world_content::ClimateBias) (all
//! six fields), of the primary planet's L1 state, and of L2's volcanism.
//!
//! ```text
//! bands: |lat| centres 7.5, 22.5, 37.5, 52.5, 67.5, 82.5
//!        area weight = sin(hi) - sin(lo)     # sphere: dA ~ cos(lat) dlat
//! ```
//!
//! #### 1. The planetary mean
//!
//! ```text
//! ice_cover   = clamp(0.75 * bias.ice_cover_bp/10000 + 0.25 * planet.ice_coverage, 0, 1)
//! bias_mean_c = bias.base_temp_centi_c / 100
//! mean_c      = 0.5  * planet.mean_temperature_c + 0.5 * bias_mean_c
//!             + 8.0  * max(0, volcanism - 0.3)            # L2 warms
//!             - 6.0  * ice_cover                          # ice albedo
//! ice-albedo runaway (snowball): if ice_cover > 0.5
//!             mean_c = min(mean_c, 2.0 - 14.0 * (ice_cover - 0.5) / 0.5)
//! mean_c      = clamp(mean_c, -60, 60)                    # modelling domain
//! ```
//!
//! * The `0.5 / 0.5` split is a deliberate two-authority average: L1 owns the flux
//!   (`planet.mean_temperature_c` is L1's `T_bb * greenhouse`, which is where the
//!   semi-major axis enters), while the archetype owns the world's identity. A
//!   `1.0 / 0.0` split would make the archetype's `base_temp_centi_c` dead data; a
//!   `0.0 / 1.0` split would make the generated planet decorative. Equal weights also
//!   mean the bias is not a hidden override when L1 lands on an unusual planet (a
//!   `jungle_world` whose primary is a cold world is a cold jungle, not a lie).
//! * The `± 60 °C` clamp is a **modelling-domain** bound, not a physical one: the zone
//!   table is calibrated for worlds a biosphere can inhabit. When an archetype does
//!   not require habitability, L1 may return a lava world or a frozen moon as the
//!   primary planet; without the clamp the zone table degenerates to a single
//!   saturated `desert_hot` or `ice_cap` at the output limits.
//! * `8.0 °C` per unit of volcanism above the neutral `0.3`: outgassing raises CO₂
//!   and the surface warms. `0.3` is the neutral mechanical baseline — below it L2's
//!   own `0.6` feedback threshold is simply not in play, and a calm world gets no
//!   bonus rather than a penalty (there is no mechanism for negative outgassing).
//! * `6.0 °C` per unit of ice cover is the albedo term: fully white costs six
//!   degrees, the same order as the classic `~7 °C` snowball forcing.
//! * The ceiling above `0.5` ice is the runaway-albedo branch: once more than half
//!   the surface is white, the ice reflects the insolation that would have melted
//!   it, so the mean is capped and pushed below freezing rather than allowed to be
//!   hot. Without it a high-ice archetype inheriting a hot L1 planet would produce a
//!   tropical ice world.
//!
//! #### 2. Latitude contrast
//!
//! ```text
//! tilt_gain   = 0.10 * clamp(planet.axial_tilt_deg / 23.44, 0, 2.2)
//! insolation  = 0.3 + 0.7 * cos(lat) + tilt_gain * sin^2(lat)
//! mean_insol  = 0.3 + 0.7 * (pi/4) + tilt_gain / 3      # exact sphere mean
//! T(lat)      = (mean_c + 273.15) * (insolation / mean_insol)^0.25 - 273.15
//! ```
//!
//! `1/4` is Stefan-Boltzmann: flux scales as `T^4`. The `0.3 + 0.7 cos(lat)` shape is
//! the retired layer's annual-mean insolation (`ClimateLayer.ts:71`): the poles keep
//! 30% of the equatorial flux instead of the naive `cos`, which is what stops the
//! `T^4` inversion from driving them to absolute zero. The tilt term adds the polar
//! half-year of daylight a tilted planet gets; `23.44°` is Earth, `0.10` is the size
//! of the effect at Earth's tilt, capped so a `90°` tilt cannot run away. Normalising
//! by the exact sphere mean makes the area-weighted mean of `T(lat)` match `mean_c`
//! up to the `1/4`-power convexity.
//!
//! The orbit radius enters twice: once through L1's `mean_temperature_c`, and once
//! mildly through the seasonal amplitude below (a longer year gives the surface more
//! time to leave the annual mean).
//!
//! #### 3. Seasonality
//!
//! ```text
//! amplitude_c = 24.0 * bias.seasonality_bp/10000 * clamp(au / 1.0, 0.5, 2.0)^0.25
//! winter_c    = annual_c - 0.5 * amplitude_c * (|lat|/90)^1.5   (interior: x1.4)
//! summer_c    = annual_c + 0.5 * amplitude_c * (|lat|/90)^1.5   (interior: x1.4)
//! ```
//!
//! The zone *type* is decided by the extremes (an ice cap is "summer never melts"),
//! the reported `avg_temperature_c` stays the annual mean. `24 °C` is a full
//! continental swing at `seasonality = 1`; the `(|lat|/90)^1.5` profile keeps the
//! tropics seasonal-free while the polar night bites, and interiors swing `1.4x`
//! more than coasts.
//!
//! #### 4. Precipitation
//!
//! ```text
//! vapour      = clamp(exp(0.035 * (mean_c - 15)), 0.15, 2.5)   # Clausius-Clapeyron-ish
//! wetness     = (1 - bias.aridity_bp/10000)^1.4
//! forest      = 0.85 + 0.30 * bias.forest_cover_bp/10000        # rain recycling
//! hydro       = Balanced 1.0 | LandDominated 0.78 | OceanDominated 1.22
//! volcanic_dry= 1 - 0.20 * max(0, volcanism - 0.3) / 0.7
//! itcz_peak   = 4800 * wetness * hydro * vapour * forest * volcanic_dry
//!
//! P(lat) = itcz_peak * ( exp(-lat^2 / 600)                        # ITCZ, sqrt(600)=24.5 deg
//!          + 0.35 * sin(pi*(|lat|-30)/30)   for 30 <= |lat| <= 60 # westerlies
//!          + 0.12 * exp(-(|lat|-60)/10)     for |lat| > 60         # polar air, dry
//!          - 0.30 * continental_strength    for interior cells )
//! continental_strength = clamp(0.35 + 0.5 * land_coverage, 0.2, 0.9)
//! highland cells: P *= 1 + 0.06 * elevation_km                    # windward lift
//! jitter: P *= 1 + 0.12 * (u - 0.5)                               # +-6 %
//! ```
//!
//! `4800 mm` is the ITCZ peak for a hypothetical `wetness = 1` world, i.e. the
//! saturation ceiling: Earth's wettest belt is ~3000-4000 mm and no real archetype
//! reaches `wetness = 1` (`jungle_world` is `0.85^1.4 = 0.80`). It is set so that an
//! *Earth-like* world — `aridity 0.30`, mean `15 °C`, `forest 0.31` — lands at
//! `4800 * 0.70^1.4 * 0.943 * exp(-56.25/600) ~= 2450 mm` on the equatorial band:
//! clear of the `2000 mm` rainforest threshold with room for the `±6 %` jitter.
//! `3.5 %/°C` is the Clausius-Clapeyron scaling of saturation
//! vapour pressure over the `0..30 °C` range (7 %/°C is the true exponential, but the
//! drying subtropics mean the *belt* responds at about half that). The `1.4`
//! exponent on `1 - aridity` makes the transition from arid to wet non-linear, as it
//! is in reality (a 60% aridity world is not 40% as wet, it is ~30%).
//!
//! #### 5. The zone ladder
//!
//! Cells per band: **coast** (no continentality penalty), **interior** (cooler by
//! `1.5 * (|lat|/90)^2`, up to `30%` less rain), and **highland** when
//! `planet.max_elevation_km >= 2.0` and `|lat| <= 60` (no highland cell in the polar
//! belt), at `0.6 * max_elevation_km` with a lapse rate of
//! `6.5 °C/km * gravity` (the standard tropospheric lapse, scaled by the planet's
//! gravity from L1 times the universe's gravity from L0; capped at `2x` so a
//! super-Earth does not produce a nonsense `-40 °C` coast).
//!
//! Ordered ladder, first match wins:
//!
//! 1. `summer <= ice_line`        → `IceCap`   (`ice_line = 0 + 6 * ice_cover`)
//! 2. `summer <= tundra_line`     → `Tundra`   (`tundra_line = 10 + 6 * ice_cover`)
//! 3. `lat >= 55 && annual <= 6 + 8*ice && summer <= 15` → `Subarctic`
//! 4. `highland && annual <= 10`  → `Highland`
//! 5. `P < 250`                   → `DesertHot` if `annual >= 18` else `DesertCold`
//! 6. `P < 500`                   → `Steppe` if warm, `ContinentalDry` if interior, else `Steppe`
//! 7. `annual >= 18`              → `P >= 1500` `TropicalRainforest`, `>= 800`
//!    `TropicalMonsoon`, else `TropicalSavanna`
//! 8. temperate: `Mediterranean` (`30..45`, coastal, `P < 900`) → `HumidSubtropical`
//!    (`20..40`, `P >= 600`) → `Oceanic` (`35..62`, `P >= 600`) → interior:
//!    `ContinentalHumid` (`P >= 400`) else `ContinentalDry` → `Oceanic`
//!    (`P >= 600`) → `ContinentalHumid` (`P >= 400`) → `Steppe`
//!
//! The thresholds are the retired layer's (`ClimateLayer.ts:110-160`) with the
//! temperature tests moved from the annual mean to the summer/winter extremes, and
//! the `18 °C` tropical limit is Köppen's `A` boundary.
//!
//! Zones are de-duplicated by kind, keeping the cell with the most precipitation (the
//! cell that best represents that climate), in first-seen order — a `Vec` scan, never
//! a `HashMap`, so the order is part of the output.
//!
//! #### 6. RNG
//!
//! Two streams, both on the primary planet and [`Layer::Climate`]: six
//! [`Purpose::Climate`] draws (one `+-1 °C` jitter per band, in band order) and six
//! [`Purpose::Hydrology`] draws (one `+-6 %` jitter, in band order). The split keeps
//! the temperature and the water budget independent, which is what the feedback
//! threshold (`2000 mm`) needs.

use serde::{Deserialize, Serialize};
use world_math::{cos, exp, powf, sin};
use world_rng::Purpose;

use crate::config::ResolvedRecipe;
use crate::content::ResolvedContent;
use crate::error::GenError;
use crate::layers::celestial::CelestialSystem;
use crate::layers::geology::Geology;
use crate::layers::meta::MetaPhysics;
use crate::layers::{Draws, planet_entity};
use crate::types::{Fixed, Layer};

/// Lower bound written to the output: nothing colder than this is emitted.
const MIN_TEMPERATURE_C: f64 = -100.0;
/// Upper bound written to the output.
const MAX_TEMPERATURE_C: f64 = 100.0;
/// Upper bound on emitted precipitation.
const MAX_PRECIPITATION_MM: f64 = 20_000.0;

/// Weight of L1's orbit-derived mean temperature in the planetary mean.
const PLANET_MEAN_WEIGHT: f64 = 0.5;
/// Weight of the archetype's authored baseline temperature.
const BIAS_MEAN_WEIGHT: f64 = 0.5;
/// The zone model describes worlds a biosphere can inhabit, so the planetary mean is
/// clamped into this band before the latitude redistribution. L1 may hand back a
/// lava world or a frozen moon as the primary planet when the archetype does not
/// require habitability; without the clamp the zone table degenerates to a constant
/// `ice_cap` or a saturated `desert_hot` at the output limits.
const MEAN_TEMPERATURE_FLOOR_C: f64 = -60.0;
const MEAN_TEMPERATURE_CEILING_C: f64 = 60.0;

/// Volcanism index at which the L2 warming/drying terms start.
const VOLCANIC_NEUTRAL_INDEX: f64 = 0.3;
/// Degrees of warming per unit of volcanism above [`VOLCANIC_NEUTRAL_INDEX`].
const VOLCANIC_WARMING_C: f64 = 8.0;
/// Full-scale volcanic drying (20% of the ITCZ peak) above the neutral index.
const VOLCANIC_DRYING_SHARE: f64 = 0.20;

/// Degrees of cooling per unit of effective ice cover.
const ICE_ALBEDO_COOLING_C: f64 = 6.0;
/// Ice cover above which the albedo runaway caps the planetary mean.
const ICE_RUNAWAY_THRESHOLD: f64 = 0.5;
/// The cap at the runaway threshold, and how much more it falls at full ice cover.
const ICE_CEILING_C: f64 = 2.0;
const ICE_CEILING_SPAN_C: f64 = 14.0;

/// Share of the authored ice cover in the effective cover; L1's own ice is the rest.
const BIAS_ICE_WEIGHT: f64 = 0.75;
const PLANET_ICE_WEIGHT: f64 = 0.25;

/// Annual-mean insolation at the equator and at the poles (`0.3 + 0.7 cos`).
const INSOLATION_BASE: f64 = 0.3;
const INSOLATION_SWING: f64 = 0.7;

/// Earth's axial tilt, the reference for the polar-insolation term.
const EARTH_AXIAL_TILT_DEG: f64 = 23.44;
/// Polar insolation gained per Earth tilt (added as `gain * sin^2(lat)`).
const TILT_INSOLATION_GAIN: f64 = 0.10;
/// Cap on the tilt term, at `2.2 * 23.44 = ~51.6°` of tilt and beyond.
const TILT_GAIN_CAP: f64 = 2.2;

/// Seasonal amplitude at `seasonality = 1`, in degrees Celsius.
const SEASONALITY_AMPLITUDE_C: f64 = 24.0;
/// Exponent of the latitude profile of the seasonal amplitude.
const SEASONALITY_LAT_EXPONENT: f64 = 1.5;
/// Interiors swing this much more than coasts.
const INTERIOR_SEASONALITY_SCALE: f64 = 1.4;
/// How much cooler an interior cell's annual mean is, at the pole.
const INTERIOR_COOLING_C: f64 = 1.5;

/// Standard tropospheric lapse rate, before the gravity scaling.
const LAPSE_RATE_C_PER_KM: f64 = 6.5;
/// Bounds on the gravity multiplier of the lapse rate.
const LAPSE_GRAVITY_MIN: f64 = 0.3;
const LAPSE_GRAVITY_MAX: f64 = 2.0;

/// A highland sub-cell exists only when the planet has relief this tall.
const HIGHLAND_MIN_ELEVATION_KM: f64 = 2.0;
/// The representative highland altitude, as a share of the maximum elevation.
const HIGHLAND_ELEVATION_FRACTION: f64 = 0.6;
/// Highlands read as `Highland` below this annual mean.
const HIGHLAND_LINE_C: f64 = 10.0;

/// Ice cap: summer mean at or below `0 + 6 * ice_cover`.
const ICE_LINE_C: f64 = 0.0;
const ICE_LINE_SPAN_C: f64 = 6.0;
/// Tundra: summer mean at or below `10 + 6 * ice_cover` (Köppen `ET`).
const TUNDRA_LINE_C: f64 = 10.0;
const TUNDRA_LINE_SPAN_C: f64 = 6.0;
/// Subarctic: a polar-latitude cell whose annual mean stays below `6 + 8 * ice`.
const SUBARCTIC_LINE_C: f64 = 6.0;
const SUBARCTIC_LINE_SPAN_C: f64 = 8.0;
const SUBARCTIC_MIN_LAT_DEG: f64 = 55.0;
/// ... but only while the summer stays short.
const SUBARCTIC_MAX_SUMMER_C: f64 = 15.0;

/// Köppen `A`: the tropical belt starts at an 18 °C annual mean.
const TROPICAL_MIN_TEMPERATURE_C: f64 = 18.0;

/// Aridity ladder, millimetres per year.
const DESERT_MAX_MM: f64 = 250.0;
const STEPPE_MAX_MM: f64 = 500.0;
const SAVANNA_MAX_MM: f64 = 800.0;
const MONSOON_MAX_MM: f64 = 1500.0;

/// Mediterranean: dry-summer temperate, `30..45` and under 900 mm.
const MEDITERRANEAN_LAT: (f64, f64) = (30.0, 45.0);
const MEDITERRANEAN_MAX_MM: f64 = 900.0;
/// Humid subtropical: warm and wet, `20..40`.
const HUMID_SUBTROPICAL_LAT: (f64, f64) = (20.0, 40.0);
const HUMID_SUBTROPICAL_MIN_MM: f64 = 600.0;
/// Oceanic: cool and wet, `35..62`.
const OCEANIC_LAT: (f64, f64) = (35.0, 62.0);
const OCEANIC_MIN_MM: f64 = 600.0;
/// Continental humid is the interior's fallback above this much rain.
const CONTINENTAL_HUMID_MIN_MM: f64 = 400.0;

/// ITCZ precipitation peak at `wetness = hydro = vapour = forest = 1`.
///
/// Calibrated so that an Earth-like world (aridity `0.30`, mean `15 °C`,
/// `vapour = 1`, `forest = 0.31`) lands at `4800 * (0.70)^1.4 * 0.943 * exp(-56.25/600)
/// ~= 2450 mm` on the equatorial band: above the `2000 mm` that
/// [`Climate::is_tropical_rainforest`] demands, which is the real-world threshold for
/// a tropical rainforest, with enough headroom that the `±6 %` band jitter cannot
/// push a rainforest world below it.
const ITCZ_PEAK_MM: f64 = 4800.0;
/// The ITCZ decays as `exp(-lat^2 / this)`; `sqrt(600) = 24.5°`.
const ITCZ_DECAY_DEG2: f64 = 600.0;
/// Share of the ITCZ peak carried into the westerly belt.
const WESTERLY_SHARE: f64 = 0.35;
const WESTERLY_FROM_DEG: f64 = 30.0;
const WESTERLY_TO_DEG: f64 = 60.0;
/// Polar air is dry: this share of the peak, decaying past 60°.
const POLAR_SHARE: f64 = 0.12;
const POLAR_FROM_DEG: f64 = 60.0;
const POLAR_DECAY_DEG: f64 = 10.0;
/// The interior loses this share of the peak on top of its latitude term.
const CONTINENTAL_DRY_SHARE: f64 = 0.30;
/// Continentality: `0.35 + 0.5 * land_coverage`, clamped.
const CONTINENTAL_FLOOR: f64 = 0.35;
const CONTINENTAL_SPAN: f64 = 0.5;
const CONTINENTAL_MIN: f64 = 0.2;
const CONTINENTAL_MAX: f64 = 0.9;

/// Highland cells catch a little more rain per kilometre (windward lift).
const OROGRAPHIC_GAIN_PER_KM: f64 = 0.06;

/// `3.5 %/°C` saturation-vapour scaling, and its bounds.
const VAPOUR_PER_DEG_C: f64 = 0.035;
const VAPOUR_REFERENCE_C: f64 = 15.0;
const VAPOUR_MIN: f64 = 0.15;
const VAPOUR_MAX: f64 = 2.5;
/// The non-linearity of `1 - aridity`.
const WETNESS_EXPONENT: f64 = 1.4;

/// Forest cover's rain-recycling factor: `0.85 + 0.30 * forest`.
const FOREST_FLOOR: f64 = 0.85;
const FOREST_SPAN: f64 = 0.30;

/// Hydrosphere multipliers.
const HYDRO_BALANCED: f64 = 1.0;
const HYDRO_LAND_DOMINATED: f64 = 0.78;
const HYDRO_OCEAN_DOMINATED: f64 = 1.22;

/// Per-band temperature jitter: `+-0.5 * this` degrees.
const TEMPERATURE_JITTER_C: f64 = 2.0;
/// Per-band precipitation jitter: `+-0.5 * this` relative.
const PRECIPITATION_JITTER: f64 = 0.12;

/// Latitude band edges in degrees; the last band ends at the pole.
const BAND_EDGES_DEG: [f64; 6] = [15.0, 30.0, 45.0, 60.0, 75.0, 90.0];

/// Distance from the sea, as a column on the world grid: the coast.
const VARIANT_COAST: u16 = 0;
/// Distance from the sea, as a column on the world grid: the continental interior.
const VARIANT_INTERIOR: u16 = 1;
/// Distance from the sea, as a column on the world grid: the highland sub-cell.
const VARIANT_HIGHLAND: u16 = 2;

/// L3 output: the primary planet's climate.
///
/// Field order is the encoding order: append, never reorder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Climate {
    /// Climate zones, in no particular order.
    pub zones: Vec<ClimateZone>,
    /// Mean planetary temperature in degrees Celsius.
    pub mean_temperature_c: Fixed,
    /// Mean planetary precipitation in millimetres per year.
    pub mean_precipitation_mm: Fixed,
}

impl Climate {
    /// Whether any zone is a tropical rainforest with more than 2000 mm of rain —
    /// the L3→L4 coupling condition (`VirtualWorldEngine.ts:98-141`).
    #[must_use]
    pub fn is_tropical_rainforest(&self) -> Option<&ClimateZone> {
        self.zones.iter().find(|zone| {
            zone.kind == ClimateKind::TropicalRainforest
                && zone.avg_precipitation_mm > Fixed::from_whole(2000)
        })
    }
}

/// One climate zone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClimateZone {
    /// Zone type.
    pub kind: ClimateKind,
    /// Mean temperature in degrees Celsius.
    pub avg_temperature_c: Fixed,
    /// Mean precipitation in millimetres per year.
    pub avg_precipitation_mm: Fixed,
    /// Position of this zone on the world grid: `x` is the latitude band index
    /// (`0` is the equatorial band, counting poleward) and `y` is how far inland
    /// the representative cell sits (`0` coast, `1` interior, `2` highland).
    ///
    /// This is the world's only notion of where a zone is, and the transport
    /// network is a Manhattan distance over it. Two zones never share a point:
    /// every zone is de-duplicated from a distinct `(band, variant)` cell, so the
    /// surviving representative brings a distinct pair with it.
    pub x: u16,
    /// How far inland the representative cell sits (`0` coast, `1` interior,
    /// `2` highland). See [`ClimateZone::x`].
    pub y: u16,
}

/// Climate zone type: the old `ClimateType` closed set of fifteen.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ClimateKind {
    /// Hot and wet all year.
    TropicalRainforest,
    /// Hot with a strong wet season.
    TropicalMonsoon,
    /// Hot with a dry season.
    TropicalSavanna,
    /// Hot desert.
    DesertHot,
    /// Cold desert.
    DesertCold,
    /// Semi-arid grassland.
    Steppe,
    /// Dry summer, mild winter.
    Mediterranean,
    /// Warm and wet.
    HumidSubtropical,
    /// Mild, wet, narrow temperature range.
    #[default]
    Oceanic,
    /// Continental, humid.
    ContinentalHumid,
    /// Continental, dry.
    ContinentalDry,
    /// Cold and short summers.
    Subarctic,
    /// Cold treeless plain.
    Tundra,
    /// Permanent ice.
    IceCap,
    /// Highland: altitude-driven.
    Highland,
}

impl ClimateKind {
    /// Every variant, in the order of [`world_content::BiosphereRules::climate_codes`].
    ///
    /// `assets/content/rules/biosphere.json` lists the same fifteen codes in this
    /// order; L4 indexes its per-climate matrices by it.
    pub const ALL: [Self; 15] = [
        Self::TropicalRainforest,
        Self::TropicalMonsoon,
        Self::TropicalSavanna,
        Self::DesertHot,
        Self::DesertCold,
        Self::Steppe,
        Self::Mediterranean,
        Self::HumidSubtropical,
        Self::Oceanic,
        Self::ContinentalHumid,
        Self::ContinentalDry,
        Self::Subarctic,
        Self::Tundra,
        Self::IceCap,
        Self::Highland,
    ];

    /// Stable machine-readable id (`tropical_rainforest`, ...).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TropicalRainforest => "tropical_rainforest",
            Self::TropicalMonsoon => "tropical_monsoon",
            Self::TropicalSavanna => "tropical_savanna",
            Self::DesertHot => "desert_hot",
            Self::DesertCold => "desert_cold",
            Self::Steppe => "steppe",
            Self::Mediterranean => "mediterranean",
            Self::HumidSubtropical => "humid_subtropical",
            Self::Oceanic => "oceanic",
            Self::ContinentalHumid => "continental_humid",
            Self::ContinentalDry => "continental_dry",
            Self::Subarctic => "subarctic",
            Self::Tundra => "tundra",
            Self::IceCap => "ice_cap",
            Self::Highland => "highland",
        }
    }
}

/// One candidate cell before de-duplication.
struct Cell {
    /// `|latitude|` of the band centre, degrees.
    lat_abs: f64,
    /// Annual mean temperature of this cell.
    annual_c: f64,
    /// Warm-season mean, which decides ice caps and short summers.
    summer_c: f64,
    /// Annual precipitation.
    precip_mm: f64,
    /// Whether the cell is a continental interior.
    interior: bool,
    /// Whether the cell is an altitude sub-cell.
    highland: bool,
    /// Ice-cap summer threshold for this world.
    ice_line: f64,
    /// Tundra summer threshold for this world.
    tundra_line: f64,
    /// Subarctic annual-mean threshold for this world.
    subarctic_line: f64,
    /// Latitude band index this cell was generated in.
    x: u16,
    /// Inland column this cell was generated at.
    y: u16,
}

impl Cell {
    /// The zone ladder documented in the module header.
    fn classify(&self) -> ClimateKind {
        if self.summer_c <= self.ice_line {
            return ClimateKind::IceCap;
        }
        if self.summer_c <= self.tundra_line {
            return ClimateKind::Tundra;
        }
        if self.lat_abs >= SUBARCTIC_MIN_LAT_DEG
            && self.annual_c <= self.subarctic_line
            && self.summer_c <= SUBARCTIC_MAX_SUMMER_C
        {
            return ClimateKind::Subarctic;
        }
        if self.highland && self.annual_c <= HIGHLAND_LINE_C {
            return ClimateKind::Highland;
        }
        if self.precip_mm < DESERT_MAX_MM {
            return if self.annual_c >= TROPICAL_MIN_TEMPERATURE_C {
                ClimateKind::DesertHot
            } else {
                ClimateKind::DesertCold
            };
        }
        if self.precip_mm < STEPPE_MAX_MM {
            return if self.annual_c >= TROPICAL_MIN_TEMPERATURE_C || !self.interior {
                ClimateKind::Steppe
            } else {
                ClimateKind::ContinentalDry
            };
        }
        if self.annual_c >= TROPICAL_MIN_TEMPERATURE_C {
            return if self.precip_mm >= MONSOON_MAX_MM {
                ClimateKind::TropicalRainforest
            } else if self.precip_mm >= SAVANNA_MAX_MM {
                ClimateKind::TropicalMonsoon
            } else {
                ClimateKind::TropicalSavanna
            };
        }

        // Temperate: latitude and continentality decide which belt, rain gates it.
        let lat = self.lat_abs;
        if in_range(lat, MEDITERRANEAN_LAT)
            && !self.interior
            && self.precip_mm < MEDITERRANEAN_MAX_MM
        {
            return ClimateKind::Mediterranean;
        }
        if in_range(lat, HUMID_SUBTROPICAL_LAT) && self.precip_mm >= HUMID_SUBTROPICAL_MIN_MM {
            return ClimateKind::HumidSubtropical;
        }
        if in_range(lat, OCEANIC_LAT) && self.precip_mm >= OCEANIC_MIN_MM {
            return ClimateKind::Oceanic;
        }
        if self.interior {
            return if self.precip_mm >= CONTINENTAL_HUMID_MIN_MM {
                ClimateKind::ContinentalHumid
            } else {
                ClimateKind::ContinentalDry
            };
        }
        if self.precip_mm >= OCEANIC_MIN_MM {
            ClimateKind::Oceanic
        } else if self.precip_mm >= CONTINENTAL_HUMID_MIN_MM {
            ClimateKind::ContinentalHumid
        } else {
            ClimateKind::Steppe
        }
    }
}

/// Half-open on the upper edge: `30..45` means `30 <= lat < 45`.
fn in_range(value: f64, (low, high): (f64, f64)) -> bool {
    value >= low && value < high
}

/// Builds L3.
///
/// Draw order, fixed: six [`Purpose::Climate`] temperature jitters (one per band,
/// low to high latitude), then six [`Purpose::Hydrology`] precipitation jitters in
/// the same order. Adding a draw anywhere earlier would change every world.
///
/// # Errors
///
/// [`GenError::Invariant`] when L1 produced no primary planet, [`GenError::Rng`]
/// from the draw streams, and [`GenError::Quantise`] if a value is non-finite or not
/// representable in Q20 (every emitted value is clamped into range first, so this is
/// a broken-input signal).
pub fn build(
    recipe: &ResolvedRecipe,
    meta: &MetaPhysics,
    celestial: &CelestialSystem,
    geology: &Geology,
    content: &ResolvedContent<'_>,
) -> Result<Climate, GenError> {
    let planet = celestial.primary_planet().ok_or(GenError::Invariant {
        layer: Layer::Climate,
        rule: "L1 always produces a primary planet",
    })?;
    let bias = &content.archetype.climate_bias;

    let aridity = basis_points(bias.aridity_bp);
    let forest = basis_points(bias.forest_cover_bp);
    let authored_ice = basis_points(bias.ice_cover_bp);
    let seasonality = basis_points(bias.seasonality_bp);
    let bias_mean_c = f64::from(bias.base_temp_centi_c) / 100.0;

    // --- Planetary mean ------------------------------------------------------
    let ice_cover = (BIAS_ICE_WEIGHT * authored_ice
        + PLANET_ICE_WEIGHT * planet.ice_coverage.to_f64())
    .clamp(0.0, 1.0);
    let volcanism = geology.volcanism_index().to_f64().clamp(0.0, 1.0);
    let volcanic_excess = (volcanism - VOLCANIC_NEUTRAL_INDEX).max(0.0);

    let mut mean_c = PLANET_MEAN_WEIGHT * planet.mean_temperature_c.to_f64()
        + BIAS_MEAN_WEIGHT * bias_mean_c
        + VOLCANIC_WARMING_C * volcanic_excess
        - ICE_ALBEDO_COOLING_C * ice_cover;
    if ice_cover > ICE_RUNAWAY_THRESHOLD {
        let ceiling = ICE_CEILING_C
            - ICE_CEILING_SPAN_C * (ice_cover - ICE_RUNAWAY_THRESHOLD)
                / (1.0 - ICE_RUNAWAY_THRESHOLD);
        mean_c = mean_c.min(ceiling);
    }
    // Keep the Stefan-Boltzmann inversion away from absolute zero, and keep the
    // zone table inside the band where Earth-like zoning means anything (see
    // MEAN_TEMPERATURE_FLOOR_C / MEAN_TEMPERATURE_CEILING_C).
    mean_c = mean_c.clamp(MEAN_TEMPERATURE_FLOOR_C, MEAN_TEMPERATURE_CEILING_C);

    // --- Latitude contrast ---------------------------------------------------
    let axial_tilt_deg = planet.axial_tilt_deg.to_f64().clamp(0.0, 90.0);
    let tilt_gain =
        TILT_INSOLATION_GAIN * (axial_tilt_deg / EARTH_AXIAL_TILT_DEG).clamp(0.0, TILT_GAIN_CAP);
    let mean_insolation =
        INSOLATION_BASE + INSOLATION_SWING * (std::f64::consts::PI / 4.0) + tilt_gain / 3.0;
    let kelvin_mean = mean_c + 273.15;

    // --- Seasonality ---------------------------------------------------------
    let orbit_au = planet.semi_major_axis_au.to_f64().clamp(0.05, 100.0);
    let amplitude_c = SEASONALITY_AMPLITUDE_C * seasonality * powf(orbit_au, 0.25).clamp(0.5, 2.0);

    // --- Water budget --------------------------------------------------------
    let vapour =
        exp(VAPOUR_PER_DEG_C * (mean_c - VAPOUR_REFERENCE_C)).clamp(VAPOUR_MIN, VAPOUR_MAX);
    let wetness = powf((1.0 - aridity).clamp(0.0, 1.0), WETNESS_EXPONENT);
    let forest_factor = FOREST_FLOOR + FOREST_SPAN * forest;
    let hydro = hydrosphere_scale(content.archetype.climate_bias.hydrosphere);
    let volcanic_dry = 1.0 - VOLCANIC_DRYING_SHARE * (volcanic_excess / 0.7).min(1.0);
    let itcz_peak = ITCZ_PEAK_MM * wetness * hydro * vapour * forest_factor * volcanic_dry;

    let land_coverage = planet.land_coverage.to_f64().clamp(0.0, 1.0);
    let continental_strength = (CONTINENTAL_FLOOR + CONTINENTAL_SPAN * land_coverage)
        .clamp(CONTINENTAL_MIN, CONTINENTAL_MAX);

    // Gravity scaling of the lapse rate: the planet's surface gravity (L1, in g)
    // times the universe's gravity multiplier (L0).
    let gravity = (planet.gravity_g.to_f64() * meta.spacetime.gravity_strength.to_f64())
        .clamp(LAPSE_GRAVITY_MIN, LAPSE_GRAVITY_MAX);
    let lapse_rate_c_per_km = LAPSE_RATE_C_PER_KM * gravity;

    let max_elevation_km = planet.max_elevation_km.to_f64().max(0.0);
    let highland_altitude_km = HIGHLAND_ELEVATION_FRACTION * max_elevation_km;
    let has_highland = max_elevation_km >= HIGHLAND_MIN_ELEVATION_KM;

    // --- RNG ----------------------------------------------------------------
    // Two independent streams on the same entity: temperature and water.
    let entity = planet_entity(usize::from(celestial.primary_planet_index));
    // 两条流都挂在 S4 行星种子上，与 L2/L1 行星流同源。
    let mut temperature_draws = Draws::open(
        recipe.layer_seeds.planet,
        entity,
        Purpose::Climate,
        Layer::Climate,
    );
    let mut water_draws = Draws::open(
        recipe.layer_seeds.planet,
        entity,
        Purpose::Hydrology,
        Layer::Climate,
    );

    // Thresholds that the authored ice cover moves.
    let ice_line = ICE_LINE_C + ICE_LINE_SPAN_C * ice_cover;
    let tundra_line = TUNDRA_LINE_C + TUNDRA_LINE_SPAN_C * ice_cover;
    let subarctic_line = SUBARCTIC_LINE_C + SUBARCTIC_LINE_SPAN_C * ice_cover;

    let mut cells: Vec<Cell> = Vec::with_capacity(18);
    let mut weighted_temperature_sum = 0.0;
    let mut weighted_precipitation_sum = 0.0;
    let mut weight_sum = 0.0;
    let mut lower_deg: f64 = 0.0;

    for (band_index, upper_deg) in BAND_EDGES_DEG.iter().copied().enumerate() {
        // Six entries in a fixed table, so this conversion cannot truncate; it
        // is spelled out rather than cast so the impossibility stays visible.
        let band = u16::try_from(band_index).unwrap_or(u16::MAX);
        let weight = sin(upper_deg.to_radians()) - sin(lower_deg.to_radians());
        let lat_abs = (lower_deg + upper_deg) / 2.0;
        lower_deg = upper_deg;

        // Temperature of the band, from the insolation ratio.
        let insolation = INSOLATION_BASE
            + INSOLATION_SWING * cos(lat_abs.to_radians())
            + tilt_gain * sin(lat_abs.to_radians()) * sin(lat_abs.to_radians());
        let ratio = (insolation / mean_insolation).max(0.0);
        let band_c = kelvin_mean * powf(ratio, 0.25) - 273.15;
        let jitter_c = (temperature_draws.unit()? - 0.5) * TEMPERATURE_JITTER_C;
        let annual_c = band_c + jitter_c;

        // Precipitation of the band: ITCZ + westerlies + polar air.
        let itcz = exp(-(lat_abs * lat_abs) / ITCZ_DECAY_DEG2);
        let westerly = if (WESTERLY_FROM_DEG..=WESTERLY_TO_DEG).contains(&lat_abs) {
            WESTERLY_SHARE
                * sin(std::f64::consts::PI * (lat_abs - WESTERLY_FROM_DEG)
                    / (WESTERLY_TO_DEG - WESTERLY_FROM_DEG))
        } else {
            0.0
        };
        let polar = if lat_abs > POLAR_FROM_DEG {
            POLAR_SHARE * exp(-(lat_abs - POLAR_FROM_DEG) / POLAR_DECAY_DEG)
        } else {
            0.0
        };
        let belt_share = itcz + westerly + polar;
        let precipitation_jitter = 1.0 + (water_draws.unit()? - 0.5) * PRECIPITATION_JITTER;
        let base_precip_mm = (itcz_peak * belt_share * precipitation_jitter).max(0.0);

        // Seasonal extremes. The reported temperature stays the annual mean.
        let seasonal_profile = powf(lat_abs / 90.0, SEASONALITY_LAT_EXPONENT);
        let coast_amplitude = 0.5 * amplitude_c * seasonal_profile;

        // Coastal cell: no continentality penalty.
        cells.push(Cell {
            lat_abs,
            annual_c,
            summer_c: annual_c + coast_amplitude,
            precip_mm: base_precip_mm,
            interior: false,
            highland: false,
            x: band,
            y: VARIANT_COAST,
            ice_line,
            tundra_line,
            subarctic_line,
        });

        // Interior cell: drier and slightly cooler, with a wider swing.
        let interior_cooling = INTERIOR_COOLING_C * (lat_abs / 90.0) * (lat_abs / 90.0);
        let interior_annual_c = annual_c - interior_cooling;
        let interior_amplitude = INTERIOR_SEASONALITY_SCALE * coast_amplitude;
        let interior_precip_mm =
            (base_precip_mm - CONTINENTAL_DRY_SHARE * itcz_peak * continental_strength).max(0.0);
        cells.push(Cell {
            lat_abs,
            annual_c: interior_annual_c,
            summer_c: interior_annual_c + interior_amplitude,
            precip_mm: interior_precip_mm,
            interior: true,
            highland: false,
            x: band,
            y: VARIANT_INTERIOR,
            ice_line,
            tundra_line,
            subarctic_line,
        });

        // Highland cell: altitude cools it and wrings a little more rain out of it.
        if has_highland && lat_abs <= POLAR_FROM_DEG {
            let highland_annual_c = annual_c - lapse_rate_c_per_km * highland_altitude_km;
            let orographic = 1.0 + OROGRAPHIC_GAIN_PER_KM * highland_altitude_km;
            cells.push(Cell {
                lat_abs,
                annual_c: highland_annual_c,
                summer_c: highland_annual_c + coast_amplitude,
                precip_mm: (base_precip_mm * orographic).max(0.0),
                interior: false,
                highland: true,
                x: band,
                y: VARIANT_HIGHLAND,
                ice_line,
                tundra_line,
                subarctic_line,
            });
        }

        // Area-weighted planetary means, from the coastal (unpenalised) cells.
        weighted_temperature_sum += weight * annual_c;
        weighted_precipitation_sum += weight * base_precip_mm;
        weight_sum += weight;
    }

    let mean_temperature_c = if weight_sum > 0.0 {
        weighted_temperature_sum / weight_sum
    } else {
        mean_c
    };
    let mean_precipitation_mm = if weight_sum > 0.0 {
        weighted_precipitation_sum / weight_sum
    } else {
        0.0
    };

    Ok(Climate {
        zones: zones_from_cells(&cells)?,
        mean_temperature_c: quantise(mean_temperature_c, MIN_TEMPERATURE_C, MAX_TEMPERATURE_C)?,
        mean_precipitation_mm: quantise(mean_precipitation_mm, 0.0, MAX_PRECIPITATION_MM)?,
    })
}

/// Parses a basis-point field into `0..1`, tolerating content that overshoots.
fn basis_points(value: i32) -> f64 {
    (f64::from(value) / 10_000.0).clamp(0.0, 1.0)
}

/// Water available for precipitation, by hydrosphere type.
fn hydrosphere_scale(hydrosphere: world_content::Hydrosphere) -> f64 {
    match hydrosphere {
        world_content::Hydrosphere::Balanced => HYDRO_BALANCED,
        world_content::Hydrosphere::LandDominated => HYDRO_LAND_DOMINATED,
        world_content::Hydrosphere::OceanDominated => HYDRO_OCEAN_DOMINATED,
    }
}

/// De-duplicates the candidate cells by kind, keeping the wettest representative.
///
/// First-seen order is preserved and the scan is a `Vec`, so the output order is part
/// of the deterministic result.
fn zones_from_cells(cells: &[Cell]) -> Result<Vec<ClimateZone>, GenError> {
    let mut zones: Vec<ClimateZone> = Vec::with_capacity(cells.len());
    let mut representatives: Vec<ClimateKind> = Vec::with_capacity(cells.len());

    for cell in cells {
        let kind = cell.classify();
        let zone = ClimateZone {
            kind,
            x: cell.x,
            y: cell.y,
            avg_temperature_c: quantise(cell.annual_c, MIN_TEMPERATURE_C, MAX_TEMPERATURE_C)?,
            avg_precipitation_mm: quantise(cell.precip_mm, 0.0, MAX_PRECIPITATION_MM)?,
        };
        match representatives.iter().position(|found| *found == kind) {
            Some(index) => {
                if zone.avg_precipitation_mm > zones[index].avg_precipitation_mm {
                    zones[index] = zone;
                }
            }
            None => {
                representatives.push(kind);
                zones.push(zone);
            }
        }
    }

    Ok(zones)
}

/// Clamps into range and quantises once, so no `NaN` or `±∞` can reach the output.
fn quantise(value: f64, low: f64, high: f64) -> Result<Fixed, GenError> {
    if !value.is_finite() {
        return Err(GenError::Invariant {
            layer: Layer::Climate,
            rule: "climate quantities are finite before quantisation",
        });
    }
    Fixed::from_f64(value.clamp(low, high))
}
