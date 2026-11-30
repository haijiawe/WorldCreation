//! L3 —— 气候：气候区、温度、降水。
//!
//! ### 接口契约（不要重命名）
//!
//! 集成接口面：
//!
//! - [`Climate::zones`] —— 主行星上的每个气候区。当某个气候区为
//!   [`ClimateKind::TropicalRainforest`] 且 `avg_precipitation_mm > 2000` 时，
//!   触发 L3→L4 反馈。
//! - [`Climate::is_tropical_rainforest`] —— 反馈所用的判定谓词，因此规则与数据
//!   放在一起，而不在流水线里。
//!
//! 可以自由新增字段（追加到末尾，保留 derive 派生）。
//!
//! ### 模型
//!
//! 气候区表是一个**带大陆度与海拔子单元的纬度带模型**，风格沿用已退役的
//! `ClimateLayer.ts`，但改用量化、可复现的算术重新推导，取代原先的 `0..1` 浮点大杂烩。
//! 每个气候区都是原型 [`ClimateBias`](world_content::ClimateBias)（全部六个字段）、
//! 主行星 L1 状态以及 L2 火山活动的真实函数。
//!
//! ```text
//! bands: |lat| centres 7.5, 22.5, 37.5, 52.5, 67.5, 82.5
//!        area weight = sin(hi) - sin(lo)     # sphere: dA ~ cos(lat) dlat
//! ```
//!
//! #### 1. 行星平均值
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
//! * `0.5 / 0.5` 的划分是刻意的双权威平均：通量由 L1 掌管
//!   （`planet.mean_temperature_c` 是 L1 的 `T_bb * greenhouse`，半长轴即在此进入），
//!   而世界身份由原型掌管。若按 `1.0 / 0.0` 划分，原型的 `base_temp_centi_c` 就成了
//!   死数据；若按 `0.0 / 1.0` 划分，生成的行星则沦为装饰。等权重还意味着，当 L1
//!   落到一颗不寻常的行星时，bias 不构成隐性覆盖（一个原行星为寒冷世界的
//!   `jungle_world` 就是寒冷的丛林，而非谎言）。
//! * `± 60 °C` 的钳制是**建模域**边界，而非物理边界：气候区表是针对生物圈可栖居
//!   的世界标定的。当原型不要求宜居性时，L1 可能把熔岩世界或冰冻卫星作为主行星
//!   返回；没有该钳制，气候区表会退化成输出上下限处单一的饱和 `desert_hot` 或
//!   `ice_cap`。
//! * 火山度每高于中性值 `0.3` 一个单位加 `8.0 °C`：脱气抬升 CO₂，地表随之变暖。
//!   `0.3` 是中性机械基线——低于它时 L2 自身的 `0.6` 反馈阈值根本不参与，平静的
//!   世界得到的是不加成而非惩罚（负脱气并无机制）。
//! * 冰盖每单位 `6.0 °C` 是反照率项：全白要付出六度，与经典的 `~7 °C` 雪球强迫
//!   同一量级。
//! * `0.5` 冰盖以上的天花板是反照率失控分支：一旦超过半数的地表变白，冰会反射
//!   本可融化它的日照，因此平均值被封顶并压到冰点以下，而不是放任其变热。没有
//!   它，一个继承炎热 L1 行星的高冰原型就会生成热带冰世界。
//!
//! #### 2. 纬度差异
//!
//! ```text
//! tilt_gain   = 0.10 * clamp(planet.axial_tilt_deg / 23.44, 0, 2.2)
//! insolation  = 0.3 + 0.7 * cos(lat) + tilt_gain * sin^2(lat)
//! mean_insol  = 0.3 + 0.7 * (pi/4) + tilt_gain / 3      # exact sphere mean
//! T(lat)      = (mean_c + 273.15) * (insolation / mean_insol)^0.25 - 273.15
//! ```
//!
//! `1/4` 来自 Stefan-Boltzmann：通量按 `T^4` 缩放。`0.3 + 0.7 cos(lat)` 这一形状是
//! 退役层的年均日照（`ClimateLayer.ts:71`）：两极保留赤道通量的 30%，而非朴素的
//! `cos`，正是这一点阻止 `T^4` 反演把它们推向绝对零度。倾角项补上了倾斜行星获得的
//! 极地半年白昼；`23.44°` 是地球，`0.10` 是地球倾角下该效应的幅度，并封顶，使 `90°`
//! 倾角不会失控。用精确球面均值归一化，可让 `T(lat)` 的面积加权均值吻合 `mean_c`
//! （在 `1/4` 次幂凸性意义上）。
//!
//! 轨道半径进入两次：一次经由 L1 的 `mean_temperature_c`，一次温和地经由下述的
//! 季节振幅（更长的年份给地表更多时间偏离年均值）。
//!
//! #### 3. 季节性
//!
//! ```text
//! amplitude_c = 24.0 * bias.seasonality_bp/10000 * clamp(au / 1.0, 0.5, 2.0)^0.25
//! winter_c    = annual_c - 0.5 * amplitude_c * (|lat|/90)^1.5   (interior: x1.4)
//! summer_c    = annual_c + 0.5 * amplitude_c * (|lat|/90)^1.5   (interior: x1.4)
//! ```
//!
//! 气候区的*类型*由极端值决定（冰盖即“夏天从不融化”），而报告的
//! `avg_temperature_c` 保持年均值。`24 °C` 是 `seasonality = 1` 时的完整大陆性
//! 摆动；`(|lat|/90)^1.5` 剖面让热带无季节性，同时极夜显著，内陆的摆动比海岸
//! 大 `1.4x`。
//!
//! #### 4. 降水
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
//! `4800 mm` 是假想 `wetness = 1` 世界的 ITCZ 峰值，即饱和天花板：地球最湿的
//! 地带约 3000-4000 mm，而没有任何真实原型能到 `wetness = 1`（`jungle_world` 为
//! `0.85^1.4 = 0.80`）。它被设定为：一个*类地*世界——`aridity 0.30`、均值 `15 °C`、
//! `forest 0.31`——在赤道带落在 `4800 * 0.70^1.4 * 0.943 * exp(-56.25/600) ~= 2450 mm`：
//! 明显高于 `2000 mm` 雨林阈值，并为 `±6 %` 抖动留有余量。`3.5 %/°C` 是饱和
//! 水汽压的 Clausius-Clapeyron 缩放，覆盖 `0..30 °C` 区间（7 %/°C 是真实指数，但
//! 变干的副热带意味着*该地带*的响应约为其一半）。`1 - aridity` 上的 `1.4` 指数
//! 让从干旱到湿润的过渡呈非线性，正如现实中那样（60% 干旱的世界并非 40% 的湿润度，
//! 而是约 30%）。
//!
//! #### 5. 气候区阶梯
//!
//! 每个带的单元：**海岸**（无大陆度惩罚）、**内陆**（低 `1.5 * (|lat|/90)^2`，
//! 最多 `30%` 少雨），以及 `planet.max_elevation_km >= 2.0` 且 `|lat| <= 60`
//! 时的**高地**（极地带内无高地单元），位于 `0.6 * max_elevation_km` 处，直减率为
//! `6.5 °C/km * gravity`（标准对流层直减率，按 L1 给出的行星重力乘以 L0 给出的
//! 宇宙重力缩放；封顶 `2x`，避免超级地球产生荒唐的 `-40 °C` 海岸）。
//!
//! 有序阶梯，先匹配者胜：
//!
//! 1. `summer <= ice_line`        → `IceCap`   (`ice_line = 0 + 6 * ice_cover`)
//! 2. `summer <= tundra_line`     → `Tundra`   (`tundra_line = 10 + 6 * ice_cover`)
//! 3. `lat >= 55 && annual <= 6 + 8*ice && summer <= 15` → `Subarctic`
//! 4. `highland && annual <= 10`  → `Highland`
//! 5. `P < 250`                   → `annual >= 18` 时 `DesertHot`，否则 `DesertCold`
//! 6. `P < 500`                   → 温暖时 `Steppe`，内陆时 `ContinentalDry`，否则 `Steppe`
//! 7. `annual >= 18`              → `P >= 1500` 时 `TropicalRainforest`，`>= 800` 时
//!    `TropicalMonsoon`，否则 `TropicalSavanna`
//! 8. 温带：`Mediterranean`（`30..45`，海岸，`P < 900`）→ `HumidSubtropical`
//!    （`20..40`，`P >= 600`）→ `Oceanic`（`35..62`，`P >= 600`）→ 内陆：
//!    `ContinentalHumid`（`P >= 400`）否则 `ContinentalDry` → `Oceanic`
//!    （`P >= 600`）→ `ContinentalHumid`（`P >= 400`）→ `Steppe`
//!
//! 阈值取自退役层（`ClimateLayer.ts:110-160`），但把温度判据从年均值移到夏季/冬季
//! 极端值，而 `18 °C` 的热带界线是 Köppen 的 `A` 边界。
//!
//! 气候区按类型去重，保留降水最多的单元（最能代表该气候的单元），按首次出现顺序
//! ——使用 `Vec` 扫描而非 `HashMap`，因此顺序是输出的一部分。
//!
//! #### 6. RNG
//!
//! 两条流都挂在主行星与 [`Layer::Climate`] 上：六次 [`Purpose::Climate`] 抽取
//! （每个带一个 `+-1 °C` 抖动，按带顺序）与六次 [`Purpose::Hydrology`] 抽取
//! （每个带一个 `+-6 %` 抖动，按带顺序）。这一拆分让温度与水预算彼此独立，正是
//! 反馈阈值（`2000 mm`）所需。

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

/// 写入输出的下界：不会输出比这更冷的值。
const MIN_TEMPERATURE_C: f64 = -100.0;
/// 写入输出的上界。
const MAX_TEMPERATURE_C: f64 = 100.0;
/// 输出降水的上界。
const MAX_PRECIPITATION_MM: f64 = 20_000.0;

/// L1 由轨道推导的平均温度在行星平均值中的权重。
const PLANET_MEAN_WEIGHT: f64 = 0.5;
/// 原型所设定基准温度在行星平均值中的权重。
const BIAS_MEAN_WEIGHT: f64 = 0.5;
/// 该气候区模型描述的是生物圈可栖居的世界，因此在纬度再分配之前，行星平均值会被
/// 钳制在这个带内。当原型不要求宜居性时，L1 可能把熔岩世界或冰冻卫星作为主行星
/// 返回；没有该钳制，气候区表会退化成输出上下限处恒定的 `ice_cap` 或饱和的
/// `desert_hot`。
const MEAN_TEMPERATURE_FLOOR_C: f64 = -60.0;
const MEAN_TEMPERATURE_CEILING_C: f64 = 60.0;

/// L2 的增温/干燥项起始的火山度索引。
const VOLCANIC_NEUTRAL_INDEX: f64 = 0.3;
/// 每单位高于 [`VOLCANIC_NEUTRAL_INDEX`] 的火山度带来的升温度数。
const VOLCANIC_WARMING_C: f64 = 8.0;
/// 高于中性索引时全量程的火山干燥（ITCZ 峰值的 20%）。
const VOLCANIC_DRYING_SHARE: f64 = 0.20;

/// 每单位有效冰盖的降温度数。
const ICE_ALBEDO_COOLING_C: f64 = 6.0;
/// 超过此冰盖后，反照率失控会对行星平均值封顶。
const ICE_RUNAWAY_THRESHOLD: f64 = 0.5;
/// 失控阈值处的封顶值，以及全冰盖时再下降的幅度。
const ICE_CEILING_C: f64 = 2.0;
const ICE_CEILING_SPAN_C: f64 = 14.0;

/// 设定的冰盖在有效冰盖中所占份额；其余为 L1 自身的冰。
const BIAS_ICE_WEIGHT: f64 = 0.75;
const PLANET_ICE_WEIGHT: f64 = 0.25;

/// 赤道与两极的年均日照（`0.3 + 0.7 cos`）。
const INSOLATION_BASE: f64 = 0.3;
const INSOLATION_SWING: f64 = 0.7;

/// 地球轴倾角，作为极地日照项的参照。
const EARTH_AXIAL_TILT_DEG: f64 = 23.44;
/// 每单位地球倾角所增益的极地日照（以 `gain * sin^2(lat)` 加入）。
const TILT_INSOLATION_GAIN: f64 = 0.10;
/// 倾角项的封顶，在 `2.2 * 23.44 = ~51.6°` 倾角及更高处。
const TILT_GAIN_CAP: f64 = 2.2;

/// `seasonality = 1` 时的季节振幅，单位摄氏度。
const SEASONALITY_AMPLITUDE_C: f64 = 24.0;
/// 季节振幅纬度剖面的指数。
const SEASONALITY_LAT_EXPONENT: f64 = 1.5;
/// 内陆的摆动比海岸大这么多。
const INTERIOR_SEASONALITY_SCALE: f64 = 1.4;
/// 内陆单元的年均值在极地处比海岸低多少。
const INTERIOR_COOLING_C: f64 = 1.5;

/// 标准对流层直减率，重力缩放前的值。
const LAPSE_RATE_C_PER_KM: f64 = 6.5;
/// 直减率重力乘子的上下界。
const LAPSE_GRAVITY_MIN: f64 = 0.3;
const LAPSE_GRAVITY_MAX: f64 = 2.0;

/// 只有当行星有如此高的地形时，才存在高地子单元。
const HIGHLAND_MIN_ELEVATION_KM: f64 = 2.0;
/// 代表性高地海拔，作为最大海拔的份额。
const HIGHLAND_ELEVATION_FRACTION: f64 = 0.6;
/// 低于该年均值时，高地被判定为 `Highland`。
const HIGHLAND_LINE_C: f64 = 10.0;

/// 冰盖：夏季均值不高于 `0 + 6 * ice_cover`。
const ICE_LINE_C: f64 = 0.0;
const ICE_LINE_SPAN_C: f64 = 6.0;
/// 苔原：夏季均值不高于 `10 + 6 * ice_cover`（Köppen `ET`）。
const TUNDRA_LINE_C: f64 = 10.0;
const TUNDRA_LINE_SPAN_C: f64 = 6.0;
/// 亚寒带：年均值保持在 `6 + 8 * ice` 以下的极地纬度单元。
const SUBARCTIC_LINE_C: f64 = 6.0;
const SUBARCTIC_LINE_SPAN_C: f64 = 8.0;
const SUBARCTIC_MIN_LAT_DEG: f64 = 55.0;
/// ……但仅当夏季保持短暂。
const SUBARCTIC_MAX_SUMMER_C: f64 = 15.0;

/// Köppen `A`：热带带从 18 °C 年均值起始。
const TROPICAL_MIN_TEMPERATURE_C: f64 = 18.0;

/// 干旱度阶梯，单位毫米/年。
const DESERT_MAX_MM: f64 = 250.0;
const STEPPE_MAX_MM: f64 = 500.0;
const SAVANNA_MAX_MM: f64 = 800.0;
const MONSOON_MAX_MM: f64 = 1500.0;

/// 地中海气候：夏干型温带，`30..45` 且低于 900 mm。
const MEDITERRANEAN_LAT: (f64, f64) = (30.0, 45.0);
const MEDITERRANEAN_MAX_MM: f64 = 900.0;
/// 湿润副热带：温暖湿润，`20..40`。
const HUMID_SUBTROPICAL_LAT: (f64, f64) = (20.0, 40.0);
const HUMID_SUBTROPICAL_MIN_MM: f64 = 600.0;
/// 海洋性：凉爽湿润，`35..62`。
const OCEANIC_LAT: (f64, f64) = (35.0, 62.0);
const OCEANIC_MIN_MM: f64 = 600.0;
/// 大陆湿润是内陆在降雨高于此值时的回退项。
const CONTINENTAL_HUMID_MIN_MM: f64 = 400.0;

/// `wetness = hydro = vapour = forest = 1` 时的 ITCZ 降水峰值。
///
/// 标定为：一个类地世界（干旱度 `0.30`、均值 `15 °C`、`vapour = 1`、
/// `forest = 0.31`）在赤道带落在 `4800 * (0.70)^1.4 * 0.943 * exp(-56.25/600)
/// ~= 2450 mm`：高于 [`Climate::is_tropical_rainforest`] 所要求的 `2000 mm`
/// （这是热带雨林的真实世界阈值），并留有足够余量，使 `±6 %` 的带抖动无法把雨林
/// 世界压到阈值以下。
const ITCZ_PEAK_MM: f64 = 4800.0;
/// ITCZ 按 `exp(-lat^2 / this)` 衰减；`sqrt(600) = 24.5°`。
const ITCZ_DECAY_DEG2: f64 = 600.0;
/// ITCZ 峰值带入西风带的比例。
const WESTERLY_SHARE: f64 = 0.35;
const WESTERLY_FROM_DEG: f64 = 30.0;
const WESTERLY_TO_DEG: f64 = 60.0;
/// 极地空气干燥：占峰值的这一比例，在 60° 之后衰减。
const POLAR_SHARE: f64 = 0.12;
const POLAR_FROM_DEG: f64 = 60.0;
const POLAR_DECAY_DEG: f64 = 10.0;
/// 内陆在其纬度项之外再损失峰值的这一比例。
const CONTINENTAL_DRY_SHARE: f64 = 0.30;
/// 大陆度：`0.35 + 0.5 * land_coverage`，并钳制。
const CONTINENTAL_FLOOR: f64 = 0.35;
const CONTINENTAL_SPAN: f64 = 0.5;
const CONTINENTAL_MIN: f64 = 0.2;
const CONTINENTAL_MAX: f64 = 0.9;

/// 高地单元每公里多拦截一点降雨（迎风抬升）。
const OROGRAPHIC_GAIN_PER_KM: f64 = 0.06;

/// `3.5 %/°C` 的饱和水汽缩放，及其边界。
const VAPOUR_PER_DEG_C: f64 = 0.035;
const VAPOUR_REFERENCE_C: f64 = 15.0;
const VAPOUR_MIN: f64 = 0.15;
const VAPOUR_MAX: f64 = 2.5;
/// `1 - aridity` 的非线性。
const WETNESS_EXPONENT: f64 = 1.4;

/// 森林覆盖的降雨再循环因子：`0.85 + 0.30 * forest`。
const FOREST_FLOOR: f64 = 0.85;
const FOREST_SPAN: f64 = 0.30;

/// 水圈乘子。
const HYDRO_BALANCED: f64 = 1.0;
const HYDRO_LAND_DOMINATED: f64 = 0.78;
const HYDRO_OCEAN_DOMINATED: f64 = 1.22;

/// 每带温度抖动：`+-0.5 * this` 度。
const TEMPERATURE_JITTER_C: f64 = 2.0;
/// 每带降水抖动：`+-0.5 * this` 相对值。
const PRECIPITATION_JITTER: f64 = 0.12;

/// 纬度带边界，单位度；最后一个带终止于极点。
const BAND_EDGES_DEG: [f64; 6] = [15.0, 30.0, 45.0, 60.0, 75.0, 90.0];

/// 距海距离，作为世界网格上的一列：海岸。
const VARIANT_COAST: u16 = 0;
/// 距海距离，作为世界网格上的一列：大陆内陆。
const VARIANT_INTERIOR: u16 = 1;
/// 距海距离，作为世界网格上的一列：高地子单元。
const VARIANT_HIGHLAND: u16 = 2;

/// L3 输出：主行星的气候。
///
/// 字段顺序即编码顺序：只追加，绝不重排。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Climate {
    /// 气候区，无特定顺序。
    pub zones: Vec<ClimateZone>,
    /// 行星平均温度，单位摄氏度。
    pub mean_temperature_c: Fixed,
    /// 行星平均降水，单位毫米/年。
    pub mean_precipitation_mm: Fixed,
}

impl Climate {
    /// 是否存在降水超过 2000 mm 的热带雨林气候区——
    /// 即 L3→L4 耦合条件（`VirtualWorldEngine.ts:98-141`）。
    #[must_use]
    pub fn is_tropical_rainforest(&self) -> Option<&ClimateZone> {
        self.zones.iter().find(|zone| {
            zone.kind == ClimateKind::TropicalRainforest
                && zone.avg_precipitation_mm > Fixed::from_whole(2000)
        })
    }
}

/// 一个气候区。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClimateZone {
    /// 气候区类型。
    pub kind: ClimateKind,
    /// 平均温度，单位摄氏度。
    pub avg_temperature_c: Fixed,
    /// 平均降水，单位毫米/年。
    pub avg_precipitation_mm: Fixed,
    /// 该气候区在世界网格上的位置：`x` 是纬度带索引
    /// （`0` 为赤道带，向极点计数），`y` 是代表单元距内陆的距离
    /// （`0` 海岸，`1` 内陆，`2` 高地）。
    ///
    /// 这是世界对“气候区在哪里”的唯一概念，运输网络就是其上的曼哈顿距离。两个气候区
    /// 从不共享同一点：每个气候区都从各自不同的 `(band, variant)` 单元去重而来，因此
    /// 存活下来的代表单元自带一个互不相同的坐标对。
    pub x: u16,
    /// 代表单元距内陆的距离（`0` 海岸，`1` 内陆，`2` 高地）。见 [`ClimateZone::x`]。
    pub y: u16,
}

/// 气候区类型：即旧 `ClimateType` 的十五种封闭集合。
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ClimateKind {
    /// 全年炎热湿润。
    TropicalRainforest,
    /// 炎热，有强烈雨季。
    TropicalMonsoon,
    /// 炎热，有旱季。
    TropicalSavanna,
    /// 热带沙漠。
    DesertHot,
    /// 冷沙漠。
    DesertCold,
    /// 半干旱草原。
    Steppe,
    /// 夏干，冬温和。
    Mediterranean,
    /// 温暖湿润。
    HumidSubtropical,
    /// 温和湿润，温差窄。
    #[default]
    Oceanic,
    /// 大陆性，湿润。
    ContinentalHumid,
    /// 大陆性，干燥。
    ContinentalDry,
    /// 寒冷且夏季短暂。
    Subarctic,
    /// 寒冷无树平原。
    Tundra,
    /// 永久冰盖。
    IceCap,
    /// 高地：由海拔驱动。
    Highland,
}

impl ClimateKind {
    /// 所有变体，顺序与 [`world_content::BiosphereRules::climate_codes`] 一致。
    ///
    /// `assets/content/rules/biosphere.json` 以相同顺序列出这同样的十五个编码；
    /// L4 依此索引其按气候分类的矩阵。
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

    /// 稳定的机器可读 id（`tropical_rainforest`，……）。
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

/// 去重前的一个候选单元。
struct Cell {
    /// 带中心的 `|latitude|`，单位度。
    lat_abs: f64,
    /// 该单元的年均温度。
    annual_c: f64,
    /// 暖季均值，决定冰盖与短暂夏季。
    summer_c: f64,
    /// 年降水量。
    precip_mm: f64,
    /// 该单元是否大陆内陆。
    interior: bool,
    /// 该单元是否为海拔子单元。
    highland: bool,
    /// 该世界的冰盖夏季阈值。
    ice_line: f64,
    /// 该世界的苔原夏季阈值。
    tundra_line: f64,
    /// 该世界的亚寒带年均值阈值。
    subarctic_line: f64,
    /// 生成该单元所用的纬度带索引。
    x: u16,
    /// 生成该单元所用的内陆列。
    y: u16,
}

impl Cell {
    /// 模块头部所记载的气候区阶梯。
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

        // 温带：纬度与大陆度决定属于哪个地带，降雨做最终门控。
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

/// 上边界为半开区间：`30..45` 表示 `30 <= lat < 45`。
fn in_range(value: f64, (low, high): (f64, f64)) -> bool {
    value >= low && value < high
}

/// 构建 L3。
///
/// 抽取顺序固定：六次 [`Purpose::Climate`] 温度抖动（每带一次，由低纬到高纬），
/// 然后按同样顺序六次 [`Purpose::Hydrology`] 降水抖动。若在更早处插入任何一次
/// 抽取，都会改变每一个世界。
///
/// # 错误
///
/// 当 L1 未产出主行星时返回 [`GenError::Invariant`]，抽取流返回 [`GenError::Rng`]，
/// 而当某个值非有限或无法在 Q20 中表示时返回 [`GenError::Quantise`]（每个输出值
/// 都会先钳入范围，因此这只是坏输入信号）。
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

    // --- 行星平均值 ------------------------------------------------------------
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
    // 让 Stefan-Boltzmann 反演远离绝对零度，并把气候区表保持在类地区划仍有意义的
    // 带内（见 MEAN_TEMPERATURE_FLOOR_C / MEAN_TEMPERATURE_CEILING_C）。
    mean_c = mean_c.clamp(MEAN_TEMPERATURE_FLOOR_C, MEAN_TEMPERATURE_CEILING_C);

    // --- 纬度差异 --------------------------------------------------------------
    let axial_tilt_deg = planet.axial_tilt_deg.to_f64().clamp(0.0, 90.0);
    let tilt_gain =
        TILT_INSOLATION_GAIN * (axial_tilt_deg / EARTH_AXIAL_TILT_DEG).clamp(0.0, TILT_GAIN_CAP);
    let mean_insolation =
        INSOLATION_BASE + INSOLATION_SWING * (std::f64::consts::PI / 4.0) + tilt_gain / 3.0;
    let kelvin_mean = mean_c + 273.15;

    // --- 季节性 ----------------------------------------------------------------
    let orbit_au = planet.semi_major_axis_au.to_f64().clamp(0.05, 100.0);
    let amplitude_c = SEASONALITY_AMPLITUDE_C * seasonality * powf(orbit_au, 0.25).clamp(0.5, 2.0);

    // --- 水量收支 --------------------------------------------------------------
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

    // 直减率的重力缩放：行星表面重力（L1，单位 g）乘以宇宙的重力乘子（L0）。
    let gravity = (planet.gravity_g.to_f64() * meta.spacetime.gravity_strength.to_f64())
        .clamp(LAPSE_GRAVITY_MIN, LAPSE_GRAVITY_MAX);
    let lapse_rate_c_per_km = LAPSE_RATE_C_PER_KM * gravity;

    let max_elevation_km = planet.max_elevation_km.to_f64().max(0.0);
    let highland_altitude_km = HIGHLAND_ELEVATION_FRACTION * max_elevation_km;
    let has_highland = max_elevation_km >= HIGHLAND_MIN_ELEVATION_KM;

    // --- RNG ----------------------------------------------------------------
    // 同一实体上的两条独立流：温度与水。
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

    // 由设定冰盖推动的阈值。
    let ice_line = ICE_LINE_C + ICE_LINE_SPAN_C * ice_cover;
    let tundra_line = TUNDRA_LINE_C + TUNDRA_LINE_SPAN_C * ice_cover;
    let subarctic_line = SUBARCTIC_LINE_C + SUBARCTIC_LINE_SPAN_C * ice_cover;

    let mut cells: Vec<Cell> = Vec::with_capacity(18);
    let mut weighted_temperature_sum = 0.0;
    let mut weighted_precipitation_sum = 0.0;
    let mut weight_sum = 0.0;
    let mut lower_deg: f64 = 0.0;

    for (band_index, upper_deg) in BAND_EDGES_DEG.iter().copied().enumerate() {
        // 固定表只有六项，因此该转换不可能截断；这里显式写出而非强转，以让这种
        // 不可能性保持可见。
        let band = u16::try_from(band_index).unwrap_or(u16::MAX);
        let weight = sin(upper_deg.to_radians()) - sin(lower_deg.to_radians());
        let lat_abs = (lower_deg + upper_deg) / 2.0;
        lower_deg = upper_deg;

        // 该带的温度，由日照比例得出。
        let insolation = INSOLATION_BASE
            + INSOLATION_SWING * cos(lat_abs.to_radians())
            + tilt_gain * sin(lat_abs.to_radians()) * sin(lat_abs.to_radians());
        let ratio = (insolation / mean_insolation).max(0.0);
        let band_c = kelvin_mean * powf(ratio, 0.25) - 273.15;
        let jitter_c = (temperature_draws.unit()? - 0.5) * TEMPERATURE_JITTER_C;
        let annual_c = band_c + jitter_c;

        // 该带的降水：ITCZ + 西风带 + 极地空气。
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

        // 季节极端值。报告的温度仍取年均值。
        let seasonal_profile = powf(lat_abs / 90.0, SEASONALITY_LAT_EXPONENT);
        let coast_amplitude = 0.5 * amplitude_c * seasonal_profile;

        // 海岸单元：无大陆度惩罚。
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

        // 内陆单元：更干、略冷，摆动更大。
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

        // 高地单元：海拔使其降温，并从中再挤出一点降雨。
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

        // 面积加权的行星均值，取自海岸（未受惩罚的）单元。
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

/// 把基点字段解析为 `0..1`，容忍内容超出范围。
fn basis_points(value: i32) -> f64 {
    (f64::from(value) / 10_000.0).clamp(0.0, 1.0)
}

/// 按水圈类型给出可用于降水的水量。
fn hydrosphere_scale(hydrosphere: world_content::Hydrosphere) -> f64 {
    match hydrosphere {
        world_content::Hydrosphere::Balanced => HYDRO_BALANCED,
        world_content::Hydrosphere::LandDominated => HYDRO_LAND_DOMINATED,
        world_content::Hydrosphere::OceanDominated => HYDRO_OCEAN_DOMINATED,
    }
}

/// 按类型对候选单元去重，保留最湿润的代表。
///
/// 保留首次出现的顺序，且扫描使用的是 `Vec`，因此输出顺序是确定性结果的一部分。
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

/// 钳入范围并一次性量化，确保 `NaN` 或 `±∞` 不会进入输出。
fn quantise(value: f64, low: f64, high: f64) -> Result<Fixed, GenError> {
    if !value.is_finite() {
        return Err(GenError::Invariant {
            layer: Layer::Climate,
            rule: "climate quantities are finite before quantisation",
        });
    }
    Fixed::from_f64(value.clamp(low, high))
}
