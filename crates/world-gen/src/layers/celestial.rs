//! L1 — 天体系统：一颗恒星、它的行星与卫星，
//! 以及流水线其余部分关心的宜居带。
//!
//! # 来源
//!
//! 移植自 `packages/fate-core/src/world/virtual/CelestialLayer.ts`（`<legacy-repo>`，
//! 只读）：`STAR_TABLE`、三条幂律
//! （`luminosity = mass^3.5`、`radius = mass^0.8`、`temperature = 5800·√mass`）、
//! 宜居带边界、按原型选择恒星、`generatePlanet` 的
//! 类型/质量/温度链，以及 `generateCelestialSystem` 的行星布局、
//! 主行星评分与强制宜居回退。
//!
//! # 与源实现的有意偏离
//!
//! 1. **随机数按 key 划分，而非顺序流。** 源实现对整个系统只跑一条 LCG，
//!    而这里系统级抽取使用 `Star#1` 流，*每颗行星* 使用自己的 `Planet#(i+1)` 流，
//!    因此重新生成某颗行星不会打乱其它行星的抽取编号。相同种子仍得到相同系统，
//!    逐字节一致；
//!    这些数值只是与旧 LCG 的不同。
//! 2. **每个分支的抽取次数恒定。** 源实现会视抛硬币结果抽取一次或
//!    两次（`rng() < 0.4 ? a : (rng() < 0.7 ? b : c)`），
//!    本移植总是抽取相同数量的值，只在需要的分支上使用第二个值。
//!    因此流位置永不取决于某个取值：
//!    改动一个阈值只移动一颗行星，而非整个系统。
//! 3. **`water + land + ice <= 1`** 由构造保证（陆地是余量），
//!    而源实现可能让冰和陆地同时侵占水。
//! 4. **这里的 `life_exists` 始终为 `false`。** 其真值来源是 L4；
//!    流水线在 L4 之后回填（见 [`crate::pipeline::generate`]）。
//!
//! # 有意保留的两处源实现怪癖
//!
//! - `luminosity` 会乘以 L0 的 `dark_matter_density`（默认 `0.27`），
//!   与源实现一致。这会压暗每颗恒星并缩小宜居带；
//!   需要宜居行星的原型通过把首批
//!   行星放进宜居带来补偿。
//! - 黑体温度采用 `16π` 形式（把反照率折入其中），与源实现一致。
//!
//! # 命名
//!
//! 恒星名从一张小的双音节表抽取（`Purpose::Name`）；行星
//! 与卫星名由恒星名和轨道序号推导而来，因此命名
//! 不再消耗额外抽取。

use serde::{Deserialize, Serialize};
use world_math::{ln, powf, sqrt};
use world_rng::Purpose;

use crate::config::{Archetype, ResolvedRecipe};
use crate::error::GenError;
use crate::layers::meta::MetaPhysics;
use crate::layers::{Draws, Layer, planet_entity, star_entity};
use crate::types::Fixed;

/// 黑体公式中的因子，与源实现一致（`16π`）。
const STEFAN_BOLTZMANN: f64 = 5.67e-8;

/// 太阳光度，单位为瓦特，与源实现一致。
const SOLAR_LUMINOSITY_W: f64 = 3.828e26;

/// 天文单位，单位为米，与源实现一致。
const AU_IN_METRES: f64 = 1.496e11;

/// 地球表面重力，单位为 m/s²，与源实现一致。
const EARTH_GRAVITY_MS2: f64 = 9.8;

/// 地球平均半径，单位为米，与源实现一致。
const EARTH_RADIUS_M: f64 = 6371e3;

/// 月球平均半径，单位为千米，与源实现一致。
const MOON_RADIUS_KM: f64 = 1737.0;

/// 一个太阳质量恒星的表面温度，单位为开尔文，与源实现一致。
const STAR_TEMPERATURE_SCALE_K: f64 = 5800.0;

/// 一个星系中最少的行星数。
pub const PLANET_COUNT_MIN: u32 = 3;

/// 在 [`PLANET_COUNT_MIN`] 之上额外抽取的行星数（因此为 `3..=9`）。
pub const PLANET_COUNT_SPREAD: u32 = 7;

/// 当原型要求存在宜居行星时，
/// 前若干颗行星会被放入宜居带。
pub const HABITABLE_FIRST_PLANETS: usize = 3;

/// 恒星及其行星。
///
/// 字段顺序即编码顺序：只能追加，绝不重排。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialSystem {
    /// 该星系唯一的恒星。
    pub star: Star,
    /// 按轨道顺序排列的行星，至少 [`PLANET_COUNT_MIN`] 颗。
    pub planets: Vec<Planet>,
    /// 下层运行所在世界在 [`Self::planets`] 中的索引。
    pub primary_planet_index: u8,
    /// 该星系的宜居带。
    pub habitable_zone: HabitableZone,
    /// 小行星带，若该星系存在。
    pub asteroid_belt: Option<AsteroidBelt>,
}

/// 一颗恒星及其推导出的物理属性。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Star {
    /// 生成的名称。
    pub name: String,
    /// 光谱型。
    pub class: StarClass,
    /// 质量，单位为太阳质量。
    pub mass: Fixed,
    /// 半径，单位为太阳半径。
    pub radius: Fixed,
    /// 表面温度，单位为开尔文。
    pub temperature_k: Fixed,
    /// 辐射光度，单位为太阳光度，已计入 L0 的暗物质因子。
    pub luminosity: Fixed,
    /// 主序寿命，单位为十亿年，取自光谱型表。
    pub lifespan_gyr: Fixed,
    /// 当前年龄，单位为十亿年。
    pub age_gyr: Fixed,
    /// 该恒星是否会产生强烈耀斑。
    pub flares: bool,
    /// 光谱型字符串（`G5V`）。
    pub spectral_type: String,
}

/// 光谱型，取值来自源实现的 `STAR_TABLE`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StarClass {
    /// 蓝色，极高温，寿命短。
    O,
    /// 蓝白色。
    B,
    /// 白色。
    A,
    /// 黄白色。
    F,
    /// 黄色（太阳）。
    G,
    /// 橙色。
    K,
    /// 红矮星。
    M,
}

impl StarClass {
    /// 光谱型字母（`"G"`）。
    #[must_use]
    pub const fn letter(self) -> &'static str {
        match self {
            Self::O => "O",
            Self::B => "B",
            Self::A => "A",
            Self::F => "F",
            Self::G => "G",
            Self::K => "K",
            Self::M => "M",
        }
    }

    /// 主序寿命，单位为十亿年（`STAR_TABLE.lifespan`）。
    #[must_use]
    pub const fn lifespan_gyr(self) -> f64 {
        match self {
            Self::O => 0.04,
            Self::B => 0.4,
            Self::A => 1.2,
            Self::F => 3.5,
            Self::G => 10.0,
            Self::K => 35.0,
            Self::M => 100.0,
        }
    }

    /// 该光谱型是否产生耀斑（`STAR_TABLE.flares`）。
    #[must_use]
    pub const fn flares(self) -> bool {
        matches!(self, Self::O | Self::K | Self::M)
    }

    /// 该原型可抽取的光谱型，按源实现的顺序排列。
    ///
    /// `realistic_earth` 固定为 `G`，因为该原型意为“类地”。
    #[must_use]
    pub const fn candidates(archetype: Archetype) -> &'static [Self] {
        match archetype {
            Archetype::RealisticEarth => &[Self::G],
            Archetype::HighFantasy | Archetype::LowFantasy => &[Self::F, Self::G, Self::K],
            Archetype::DyingEarth => &[Self::K, Self::M],
            Archetype::BinaryStar => &[Self::F, Self::G, Self::K],
            Archetype::ScienceFiction
            | Archetype::OceanWorld
            | Archetype::DesertWorld
            | Archetype::IceWorld
            | Archetype::JungleWorld
            | Archetype::Custom => &[Self::F, Self::G, Self::K, Self::M],
        }
    }

    /// 该 `(archetype, class)` 对的质量范围，单位为太阳质量。
    ///
    /// 当该组合不可能出现时返回 `None`，即 `class` 不在 `archetype` 的
    /// [`Self::candidates`] 之中。
    #[must_use]
    pub const fn mass_range(archetype: Archetype, class: Self) -> Option<(f64, f64)> {
        match (archetype, class) {
            (Archetype::RealisticEarth, Self::G) => Some((0.9, 1.1)),
            (Archetype::HighFantasy | Archetype::LowFantasy, Self::F) => Some((1.2, 1.7)),
            (Archetype::HighFantasy | Archetype::LowFantasy, Self::G) => Some((0.8, 1.2)),
            (Archetype::HighFantasy | Archetype::LowFantasy, Self::K) => Some((0.5, 0.8)),
            (Archetype::DyingEarth, Self::K) => Some((0.5, 0.8)),
            (Archetype::DyingEarth, Self::M) => Some((0.2, 0.4)),
            (Archetype::BinaryStar, Self::F) => Some((1.1, 1.5)),
            (Archetype::BinaryStar, Self::G) => Some((0.9, 1.2)),
            (Archetype::BinaryStar, Self::K) => Some((0.6, 0.8)),
            (_, Self::F) => Some((1.0, 1.7)),
            (_, Self::G) => Some((0.8, 1.2)),
            (_, Self::K) => Some((0.5, 0.8)),
            (_, Self::M) => Some((0.2, 0.4)),
            (_, Self::O | Self::B | Self::A) => None,
        }
    }
}

/// 恒星的宜居带，单位为天文单位。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HabitableZone {
    /// 内部边界，单位为 AU。
    pub inner_au: Fixed,
    /// 外部边界，单位为 AU。
    pub outer_au: Fixed,
}

/// 该星系的小行星带。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsteroidBelt {
    /// 内部边界，单位为 AU。
    pub inner_au: Fixed,
    /// 外部边界，单位为 AU。
    pub outer_au: Fixed,
    /// 相对密度，取值 `0..=1`。
    pub density: Fixed,
}

/// 一颗行星。
///
/// 字段顺序即编码顺序：只能追加，绝不重排。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planet {
    /// 生成的名称（`星名-III`）。
    pub name: String,
    /// 从零开始的轨道位置。
    pub orbit_index: u16,
    /// 半长轴，单位为 AU。
    pub semi_major_axis_au: Fixed,
    /// 行星类别。
    pub kind: PlanetKind,
    /// 质量，单位为地球质量。
    pub mass_earth: Fixed,
    /// 平均密度，单位为 g/cm³。
    pub density: Fixed,
    /// 半径，单位为地球半径。
    pub radius_earth: Fixed,
    /// 表面重力，单位为 g。
    pub gravity_g: Fixed,
    /// 逃逸速度，单位为 km/s。
    pub escape_velocity_kms: Fixed,
    /// 大气成分（按体积分数）。
    pub atmosphere: Atmosphere,
    /// 表面气压，单位为大气压；行星无法维持大气时为 `0`。
    pub surface_pressure_atm: Fixed,
    /// 表面被液态水覆盖的比例。
    pub water_coverage: Fixed,
    /// 表面为陆地的比例。
    pub land_coverage: Fixed,
    /// 表面被冰覆盖的比例。
    pub ice_coverage: Fixed,
    /// 平均表面温度，单位为摄氏度。
    pub mean_temperature_c: Fixed,
    /// 季节温度波动的半幅值，单位为开尔文。
    pub temperature_range_c: Fixed,
    /// 施加于黑体温度的温室倍率。
    pub greenhouse_factor: Fixed,
    /// 行星是否被潮汐锁定于其恒星。
    pub tidal_locked: bool,
    /// 自转周期，单位为小时。
    pub rotation_period_hours: Fixed,
    /// 轨道周期，单位为天。
    pub orbital_period_days: Fixed,
    /// 轨道偏心率，取值 `0..=1`。
    pub eccentricity: Fixed,
    /// 轨道倾角，单位为度。
    pub inclination_deg: Fixed,
    /// 自转轴倾角，单位为度。
    pub axial_tilt_deg: Fixed,
    /// 磁场强度，单位为任意单位；没有磁场时为 `0`。
    pub magnetic_field: Fixed,
    /// 最高海拔，单位为千米。
    pub max_elevation_km: Fixed,
    /// 行星是否有行星环系统。
    pub ring_system: bool,
    /// 行星是否位于宜居带内，
    /// 且拥有可维持生存的大气与温度。
    pub habitable: bool,
    /// 是否存在生命。**由流水线在 L4 之后写入**，绝不由 L1 写入。
    pub life_exists: bool,
    /// 按轨道顺序排列的卫星。
    pub moons: Vec<Moon>,
}

/// 行星类别（旧类型中的 `PlanetType`，去掉 `binary`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanetKind {
    /// 岩石质，拥有大气与海洋。
    Terrestrial,
    /// 氢/氦巨行星。
    GasGiant,
    /// 冰巨行星。
    IceGiant,
    /// 以海洋为主。
    Ocean,
    /// 干燥。
    Desert,
    /// 熔融。
    Lava,
    /// 冰冻。
    Ice,
    /// 理想型：温和、湿润、可呼吸。
    Gaia,
}

impl PlanetKind {
    /// 稳定的机器可读 id。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Terrestrial => "terrestrial",
            Self::GasGiant => "gas_giant",
            Self::IceGiant => "ice_giant",
            Self::Ocean => "ocean",
            Self::Desert => "desert",
            Self::Lava => "lava",
            Self::Ice => "ice",
            Self::Gaia => "gaia",
        }
    }

    /// 该类别是否为巨行星（无固体表面，本模型中没有卫星）。
    #[must_use]
    pub const fn is_giant(self) -> bool {
        matches!(self, Self::GasGiant | Self::IceGiant)
    }
}

/// 一颗卫星。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moon {
    /// 生成的名称（`行星名a`）。
    pub name: String,
    /// 半径，单位为千米。
    pub radius_km: Fixed,
    /// 质量，单位为月球质量。
    pub mass_lunar: Fixed,
    /// 轨道半径，单位为行星半径。
    pub orbital_radius_planetary: Fixed,
    /// 轨道周期，单位为天。
    pub orbital_period_days: Fixed,
    /// 卫星是否被潮汐锁定于其行星。
    pub tidal_locked: bool,
    /// 卫星类别。
    pub kind: MoonKind,
}

/// 卫星类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoonKind {
    /// 水冰。
    Icy,
    /// 硅酸盐岩石。
    Rocky,
    /// 被捕获的小行星。
    CapturedAsteroid,
}

impl MoonKind {
    /// 稳定的机器可读 id。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Icy => "icy",
            Self::Rocky => "rocky",
            Self::CapturedAsteroid => "captured_asteroid",
        }
    }
}

/// 大气：按体积计的气体占比，顺序固定。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Atmosphere {
    /// 气体占比。无大气天体为空；否则先在 `f64` 中归一化到总和为 1，
    /// 再对每个占比做量化，因此量化后的总和可能偏离 1 几个
    /// Q20 步长。
    pub composition: Vec<GasShare>,
}

/// 大气中的一种气体。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GasShare {
    /// 哪一种气体。
    pub gas: Gas,
    /// 体积分数。
    pub fraction: Fixed,
}

/// 一种大气气体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gas {
    /// 分子氢。
    H2,
    /// 氦。
    He,
    /// 甲烷。
    Ch4,
    /// 氮。
    N2,
    /// 氧。
    O2,
    /// 氩。
    Ar,
    /// 二氧化碳。
    Co2,
    /// 水蒸气。
    H2o,
}

impl Gas {
    /// 稳定的机器可读 id（`h2`、`ch4` 等）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::H2 => "h2",
            Self::He => "he",
            Self::Ch4 => "ch4",
            Self::N2 => "n2",
            Self::O2 => "o2",
            Self::Ar => "ar",
            Self::Co2 => "co2",
            Self::H2o => "h2o",
        }
    }
}

impl CelestialSystem {
    /// 为 `recipe` 在基本规则 `meta` 下构建 L1。
    ///
    /// # 抽取顺序
    ///
    /// 系统流（`Star#1`、`Purpose::Terrain`），始终按此顺序：
    /// 1. 一次 `below(candidates.len())` 决定光谱型，
    ///    即使该原型只有一个候选；
    /// 2. 一次 `unit` 决定恒星质量；
    /// 3. 一次 `unit` 决定恒星年龄；
    /// 4. 一次 `below(PLANET_COUNT_SPREAD)` 决定行星数量；
    /// 5. 一次 `chance(0.7)` 决定是否有人小行星带，若存在则再加三次 `unit`；
    /// 6. 每颗行星一次 `unit` 决定其轨道半径；
    /// 7. 当该原型必须强制生成宜居行星时，再加三次 `unit`。
    ///
    /// 名称流（`Star#1`、`Purpose::Name`）：恒星名使用两次 `below(12)`。
    ///
    /// 行星流（`Planet#(i+1)`、`Purpose::Terrain`），每颗行星始终
    /// 严格按此顺序：先两次用于类别，然后依次为质量、密度、气压、水、
    /// 冰、温度范围、潮汐锁定抛硬币、自转、偏心率、倾角、
    /// 自转轴倾角、磁场、最大海拔、行星环抛硬币、一次
    /// `below(3)` 式的卫星数，然后每颗卫星五次（半径、轨道半径、
    /// 周期、潮汐抛硬币、类别抛硬币），最后岩石质行星四种气体分数、
    /// 巨行星三种。
    ///
    /// # 错误
    ///
    /// [`GenError::Rng`] 当某个流无法提供抽取时；[`GenError::Invariant`]
    /// 当推导出的数量超出其字段范围时；[`GenError::Quantise`] 当计算
    /// 值超出 Q20 范围。
    pub fn build(recipe: &ResolvedRecipe, meta: &MetaPhysics) -> Result<Self, GenError> {
        // 系统级流用 S3 恒星种子。
        let seed = recipe.layer_seeds.star;
        let mut system = Draws::open(seed, star_entity(), Purpose::Terrain, Layer::Celestial);

        // 1. 光谱型。
        let candidates = StarClass::candidates(recipe.archetype);
        let candidate_count = u32::try_from(candidates.len()).map_err(|_| GenError::Invariant {
            layer: Layer::Celestial,
            rule: "the star-class candidate list fits in u32",
        })?;
        let class = candidates[system.below(candidate_count)? as usize];

        // 2. 质量。
        let (mass_lo, mass_hi) =
            StarClass::mass_range(recipe.archetype, class).ok_or(GenError::Invariant {
                layer: Layer::Celestial,
                rule: "every candidate class has a mass range",
            })?;
        let mass = mass_lo + system.unit()? * (mass_hi - mass_lo);

        // 3. 年龄。
        let lifespan_gyr = class.lifespan_gyr();
        let age_gyr = system.unit()? * lifespan_gyr * 0.8;

        // 推导恒星属性（不消耗抽取）。
        let dark_matter = meta.matter.dark_matter_density.to_f64();
        let luminosity = powf(mass, 3.5) * dark_matter;
        let radius = powf(mass, 0.8);
        let temperature_k = STAR_TEMPERATURE_SCALE_K * sqrt(mass);
        let hz_inner_au = sqrt(luminosity / 1.1);
        let hz_outer_au = sqrt(luminosity / 0.53);

        // 恒星名（独立流，两次抽取）。
        let mut names = Draws::open(seed, star_entity(), Purpose::Name, Layer::Celestial);
        let star_name = star_name(&mut names)?;

        let spectral_type = format!("{}{}V", class.letter(), temperature_k as u32 / 1000);

        let star = Star {
            name: star_name.clone(),
            class,
            mass: Fixed::from_f64(mass)?,
            radius: Fixed::from_f64(radius)?,
            temperature_k: Fixed::from_f64(temperature_k)?,
            luminosity: Fixed::from_f64(luminosity)?,
            lifespan_gyr: Fixed::from_f64(lifespan_gyr)?,
            age_gyr: Fixed::from_f64(age_gyr)?,
            flares: class.flares(),
            spectral_type,
        };

        // 4. 行星数量。
        let planet_count = PLANET_COUNT_MIN + system.below(PLANET_COUNT_SPREAD)?;

        // 5. 小行星带。
        let asteroid_belt = if system.chance(0.7)? {
            let inner = 1.8 + system.unit()? * 0.5;
            let outer = 2.5 + system.unit()? * 0.8;
            let density = 0.1 + system.unit()? * 0.5;
            Some(AsteroidBelt {
                inner_au: Fixed::from_f64(inner)?,
                outer_au: Fixed::from_f64(outer)?,
                density: Fixed::from_f64(density)?,
            })
        } else {
            None
        };

        // 6. 轨道半径与行星。
        let habitable_zone = HabitableZone {
            inner_au: Fixed::from_f64(hz_inner_au)?,
            outer_au: Fixed::from_f64(hz_outer_au)?,
        };
        let mut planets = Vec::with_capacity(planet_count as usize);
        for index in 0..planet_count {
            let au = next_orbit_au(
                &mut system,
                recipe.archetype,
                index,
                planet_count,
                hz_inner_au,
                hz_outer_au,
            )?;
            let in_hz = au >= hz_inner_au && au <= hz_outer_au;
            let planet = build_planet(
                recipe,
                luminosity,
                &star_name,
                index,
                au,
                in_hz,
                hz_inner_au,
            )?;
            planets.push(planet);
        }

        let mut primary_index = choose_primary(&planets);

        // 7. 原型要求时，强制主行星宜居。
        if recipe.requires_habitable_planet && !planets[primary_index].habitable {
            let water = 0.45 + system.unit()? * 0.25;
            let mean_temperature_c = 12.0 + system.unit()? * 8.0;
            let pressure = 0.9 + system.unit()? * 0.4;
            let planet = &mut planets[primary_index];
            force_habitable(planet, water, mean_temperature_c, pressure)?;
        }
        // 强制宜居修改后重新评分，使上报的主行星正是
        // 流水线实际构建所用的那颗。
        primary_index = choose_primary(&planets);

        let primary_planet_index =
            u8::try_from(primary_index).map_err(|_| GenError::Invariant {
                layer: Layer::Celestial,
                rule: "the primary planet index fits in u8",
            })?;

        Ok(Self {
            star,
            planets,
            primary_planet_index,
            habitable_zone,
            asteroid_belt,
        })
    }

    /// 下层构建所依据的行星。
    #[must_use]
    pub fn primary_planet(&self) -> Option<&Planet> {
        self.planets.get(usize::from(self.primary_planet_index))
    }

    /// 供 L4 回填 [`Planet::life_exists`] 的可变访问。
    #[must_use]
    pub fn primary_planet_mut(&mut self) -> Option<&mut Planet> {
        self.planets.get_mut(usize::from(self.primary_planet_index))
    }

    /// 行星数量。
    #[must_use]
    pub fn planet_count(&self) -> usize {
        self.planets.len()
    }

    /// 是否有任意一颗行星宜居。
    #[must_use]
    pub fn has_habitable_planet(&self) -> bool {
        self.planets.iter().any(|planet| planet.habitable)
    }
}

/// 一次轨道半径抽取。抽取顺序见 [`CelestialSystem::build`]。
fn next_orbit_au(
    system: &mut Draws,
    archetype: Archetype,
    index: u32,
    planet_count: u32,
    hz_inner_au: f64,
    hz_outer_au: f64,
) -> Result<f64, GenError> {
    let requires_habitable = archetype_requires_habitable(archetype);
    let au = if requires_habitable && (index as usize) < HABITABLE_FIRST_PLANETS {
        let mid = f64::midpoint(hz_inner_au, hz_outer_au);
        let spread = hz_outer_au - hz_inner_au;
        let offset = system.unit()? * spread;
        (mid - spread / 2.0 + offset).max(0.1)
    } else {
        let fraction = f64::from(index + 1) / f64::from(planet_count);
        0.2 + system.unit()? * 8.0 * fraction
    };
    Ok(au)
}

/// 该原型是否必须以一颗宜居行星作为主行星。
///
/// 对应源实现的 `needsHabitable` 列表；权威副本位于
/// [`crate::config::ArchetypePreset::requires_habitable_planet`]，并经
/// [`ResolvedRecipe`] 传入，因此本辅助函数只为抽取顺序函数而存在，
/// 后者拿不到 recipe。
const fn archetype_requires_habitable(archetype: Archetype) -> bool {
    matches!(
        archetype,
        Archetype::RealisticEarth
            | Archetype::HighFantasy
            | Archetype::LowFantasy
            | Archetype::JungleWorld
            | Archetype::ScienceFiction
            | Archetype::OceanWorld
    )
}

/// 从行星自己的流构建一颗行星。
#[allow(clippy::too_many_arguments)]
fn build_planet(
    recipe: &ResolvedRecipe,
    star_luminosity: f64,
    star_name: &str,
    index: u32,
    au: f64,
    in_hz: bool,
    hz_inner_au: f64,
) -> Result<Planet, GenError> {
    // 每颗行星的流用 S4 行星种子，**不是** S3：L2 地质在 `geology.rs` 里要用与这里完全相同的
    // `(种子, Planet#n, Terrain, tick 0)` 元组，两层的共享流前缀是记录在案的设计，不能断开。
    let seed = recipe.layer_seeds.planet;
    let mut draws = Draws::open(
        seed,
        planet_entity(index as usize),
        Purpose::Terrain,
        Layer::Celestial,
    );

    // 类别：始终两次抽取，第二次只在宜居带内使用。
    let class_coin = draws.unit()?;
    let subtype_coin = draws.unit()?;
    let kind = classify(au, in_hz, hz_inner_au, class_coin, subtype_coin);

    // 质量与密度。
    let mass = match kind {
        PlanetKind::GasGiant => 50.0 + draws.unit()? * 300.0,
        PlanetKind::IceGiant => 10.0 + draws.unit()? * 40.0,
        _ if in_hz => 0.4 + draws.unit()? * 1.6,
        _ => 0.1 + draws.unit()? * 3.0,
    };
    let density = match kind {
        PlanetKind::GasGiant => 0.7 + draws.unit()? * 0.6,
        PlanetKind::IceGiant => 1.0 + draws.unit()? * 0.5,
        _ => 4.5 + draws.unit()? * 2.0,
    };

    // 推导几何量（不消耗抽取）。
    let radius = powf(mass / density * 5.5, 1.0 / 3.0);
    let gravity = mass / (radius * radius);
    let escape_velocity_kms =
        sqrt(2.0 * EARTH_GRAVITY_MS2 * gravity * radius * EARTH_RADIUS_M) / 1000.0;
    let can_hold_atmosphere = gravity >= 0.3 && mass >= 0.3;

    // 气压：始终抽取，无大气时置零。
    let pressure_draw = draws.unit()?;
    let surface_pressure_atm = if can_hold_atmosphere {
        (0.1 + pressure_draw * 4.0 * (mass / 1.5)).clamp(0.0, 10.0)
    } else {
        0.0
    };

    // 水与冰。
    let water_draw = draws.unit()?;
    let water_coverage = match kind {
        PlanetKind::Ocean => 0.85 + water_draw * 0.14,
        PlanetKind::Gaia => 0.6 + water_draw * 0.2,
        PlanetKind::Terrestrial => water_draw * 0.5,
        _ => water_draw * 0.1,
    };
    let ice_draw = draws.unit()?;

    // 温度。
    let temperature_range_c = 30.0 + draws.unit()? * 40.0;
    let blackbody_k = blackbody_temperature(star_luminosity, au)?;
    let greenhouse_factor = if surface_pressure_atm > 0.0 {
        1.0 + ln(surface_pressure_atm + 1.0) * 0.15
    } else {
        1.0
    };
    let mean_temperature_c = blackbody_k * greenhouse_factor - 273.15;

    // 冰盖从表面 *未冻结* 的部分中划分，因此水 + 冰永远不会
    // 超过整个表面。旧代码把两者独立掷出，可能
    // 报出一颗 110% 被海洋和冰覆盖的行星。
    let ice_coverage = if kind == PlanetKind::Ice {
        (0.5 + ice_draw * 0.5).min(1.0 - water_coverage)
    } else if mean_temperature_c < 0.0 {
        (ice_draw * 0.3).min(1.0 - water_coverage)
    } else {
        0.0
    };
    let land_coverage = (1.0 - water_coverage - ice_coverage).max(0.0);

    // 自转、轨道形状、磁场、地形起伏、行星环。
    let tidal_locked = au < 0.1 || (draws.chance(0.3)? && in_hz);
    let rotation_draw = draws.unit()?;
    let rotation_period_hours = if kind.is_giant() {
        8.0 + rotation_draw * 12.0
    } else if tidal_locked {
        au * 365.25 * 24.0
    } else {
        10.0 + rotation_draw * 50.0
    };
    let eccentricity = draws.unit()? * 0.15;
    let inclination_deg = draws.unit()? * 10.0;
    let axial_tilt_draw = draws.unit()?;
    let axial_tilt_deg = if tidal_locked {
        0.0
    } else {
        axial_tilt_draw * 50.0
    };
    let magnetic_draw = draws.unit()?;
    let magnetic_field = if can_hold_atmosphere {
        (0.2 + magnetic_draw * 2.0).clamp(0.0, 5.0)
    } else {
        0.0
    };
    let elevation_draw = draws.unit()?;
    let max_elevation_km = if gravity < 0.5 {
        elevation_draw * 5.0
    } else {
        elevation_draw * 9.0
    };
    let ring_system = draws.chance(0.1)? && kind == PlanetKind::GasGiant;

    // 卫星。
    let planet_name = format!("{star_name}-{}", roman(index + 1));
    let moon_count = if kind.is_giant() { 0 } else { draws.below(3)? };
    let mut moons = Vec::with_capacity(moon_count as usize);
    for moon_index in 0..moon_count {
        moons.push(build_moon(&mut draws, &planet_name, moon_index)?);
    }

    // 大气：岩石质天体四种分数，巨行星三种。
    let atmosphere = build_atmosphere(&mut draws, kind, surface_pressure_atm)?;

    let habitable = in_hz
        && (0.3..=5.0).contains(&surface_pressure_atm)
        && (-20.0..=50.0).contains(&mean_temperature_c);

    let name = planet_name;
    let orbit_index = u16::try_from(index).map_err(|_| GenError::Invariant {
        layer: Layer::Celestial,
        rule: "the orbit index fits in u16",
    })?;

    Ok(Planet {
        name,
        orbit_index,
        semi_major_axis_au: Fixed::from_f64(au)?,
        kind,
        mass_earth: Fixed::from_f64(mass)?,
        density: Fixed::from_f64(density)?,
        radius_earth: Fixed::from_f64(radius)?,
        gravity_g: Fixed::from_f64(gravity)?,
        escape_velocity_kms: Fixed::from_f64(escape_velocity_kms)?,
        atmosphere,
        surface_pressure_atm: Fixed::from_f64(surface_pressure_atm)?,
        water_coverage: Fixed::from_f64(water_coverage)?,
        land_coverage: Fixed::from_f64(land_coverage)?,
        ice_coverage: Fixed::from_f64(ice_coverage)?,
        mean_temperature_c: Fixed::from_f64(mean_temperature_c)?,
        temperature_range_c: Fixed::from_f64(temperature_range_c)?,
        greenhouse_factor: Fixed::from_f64(greenhouse_factor)?,
        tidal_locked,
        rotation_period_hours: Fixed::from_f64(rotation_period_hours)?,
        orbital_period_days: Fixed::from_f64(powf(au, 1.5) * 365.25)?,
        eccentricity: Fixed::from_f64(eccentricity)?,
        inclination_deg: Fixed::from_f64(inclination_deg)?,
        axial_tilt_deg: Fixed::from_f64(axial_tilt_deg)?,
        magnetic_field: Fixed::from_f64(magnetic_field)?,
        max_elevation_km: Fixed::from_f64(max_elevation_km)?,
        ring_system,
        habitable,
        life_exists: false,
        moons,
    })
}

/// 依据轨道半径判定行星类别，与源实现的阈值链一致。
fn classify(au: f64, in_hz: bool, hz_inner_au: f64, coin: f64, subtype: f64) -> PlanetKind {
    if au < 0.3 {
        if coin < 0.7 {
            PlanetKind::Lava
        } else {
            PlanetKind::Desert
        }
    } else if au < hz_inner_au - 0.1 {
        if coin < 0.5 {
            PlanetKind::Desert
        } else {
            PlanetKind::Terrestrial
        }
    } else if in_hz {
        if coin < 0.4 {
            PlanetKind::Terrestrial
        } else if subtype < 0.7 {
            PlanetKind::Ocean
        } else {
            PlanetKind::Gaia
        }
    } else if au < 2.5 {
        if coin < 0.5 {
            PlanetKind::Desert
        } else {
            PlanetKind::Ice
        }
    } else if au < 5.0 {
        if coin < 0.6 {
            PlanetKind::GasGiant
        } else {
            PlanetKind::IceGiant
        }
    } else if coin < 0.5 {
        PlanetKind::IceGiant
    } else {
        PlanetKind::Ice
    }
}

/// 平衡温度，单位为开尔文，与源实现一致。
fn blackbody_temperature(star_luminosity: f64, au: f64) -> Result<f64, GenError> {
    let au_metres = au * AU_IN_METRES;
    let flux = star_luminosity * SOLAR_LUMINOSITY_W
        / (16.0 * core::f64::consts::PI * au_metres * au_metres * STEFAN_BOLTZMANN);
    Ok(powf(flux, 0.25))
}

/// 从行星的流构建一颗卫星。
fn build_moon(draws: &mut Draws, planet_name: &str, moon_index: u32) -> Result<Moon, GenError> {
    let radius_km = 500.0 + draws.unit()? * 2000.0;
    let mass_lunar = powf(radius_km / MOON_RADIUS_KM, 3.0);
    let orbital_radius_planetary = 3.0 + draws.unit()? * 15.0;
    let orbital_period_days = 5.0 + draws.unit()? * 30.0;
    let tidal_locked = draws.chance(0.5)?;
    let kind_coin = draws.unit()?;
    let kind = if kind_coin < 0.3 {
        MoonKind::Icy
    } else if kind_coin < 0.6 {
        MoonKind::Rocky
    } else {
        MoonKind::CapturedAsteroid
    };
    let letter = char::from(b'a' + u8::try_from(moon_index % 26).unwrap_or(0));
    let name = format!("{planet_name}{letter}");
    Ok(Moon {
        name,
        radius_km: Fixed::from_f64(radius_km)?,
        mass_lunar: Fixed::from_f64(mass_lunar)?,
        orbital_radius_planetary: Fixed::from_f64(orbital_radius_planetary)?,
        orbital_period_days: Fixed::from_f64(orbital_period_days)?,
        tidal_locked,
        kind,
    })
}

/// 从行星的流构建大气（抽取顺序见文档）。
///
/// # 两处提前返回是有意给出空大气
///
/// `surface_pressure_atm <= 0` 的世界是无大气天体，因此空
/// 成分是 *正确* 的答案，而非降级结果——没有东西可
/// 抽取。但它确实意味着抽取次数取决于行星：无大气
/// 行星消耗零次大气抽取，而有压行星消耗三到
/// 五次。这仍然是确定的（相同输入、相同流位置），
/// `tests/celestial.rs` 中的黄金测试已将其固定，但任何在此处插入抽取的人
/// 都不得把它移到该分支之上。
///
/// 下方的 `total <= 0.0` 守卫在当前各分数下无法触达
/// （仅 `N2` 就是 `0.6 + unit * 0.2`），保留它是因为未来的气体组合
/// 可能加入一条基础占比为零的表项：除以零
/// 总和会得到 `NaN` 量化，而不是空大气。
fn build_atmosphere(
    draws: &mut Draws,
    kind: PlanetKind,
    surface_pressure_atm: f64,
) -> Result<Atmosphere, GenError> {
    if surface_pressure_atm <= 0.0 {
        return Ok(Atmosphere::default());
    }
    let mut shares: Vec<(Gas, f64)> = if kind.is_giant() {
        vec![
            (Gas::H2, 0.8 + draws.unit()? * 0.15),
            (Gas::He, 0.05 + draws.unit()? * 0.1),
            (Gas::Ch4, draws.unit()? * 0.05),
        ]
    } else {
        vec![
            (Gas::N2, 0.6 + draws.unit()? * 0.2),
            (Gas::O2, draws.unit()? * 0.25),
            (Gas::Ar, 0.01),
            (Gas::Co2, draws.unit()? * 0.1),
            (Gas::H2o, draws.unit()? * 0.03),
        ]
    };
    let total: f64 = shares.iter().map(|(_, fraction)| fraction).sum();
    if total <= 0.0 {
        return Ok(Atmosphere::default());
    }
    let mut composition = Vec::with_capacity(shares.len());
    for (gas, fraction) in shares.drain(..) {
        composition.push(GasShare {
            gas,
            fraction: Fixed::from_f64(fraction / total)?,
        });
    }
    Ok(Atmosphere { composition })
}

/// 下层应构建所在的行星索引。
///
/// 按源实现的方式对宜居、非巨行星评分，若没有
/// 宜居行星则回退到第二颗（或最后一颗）行星。
fn choose_primary(planets: &[Planet]) -> usize {
    let mut best: Option<(usize, f64)> = None;
    for (index, planet) in planets.iter().enumerate() {
        if !planet.habitable || planet.kind.is_giant() {
            continue;
        }
        let water = planet.water_coverage.to_f64();
        let mean = planet.mean_temperature_c.to_f64();
        let pressure = planet.surface_pressure_atm.to_f64();
        let mut score = water * 0.3 + (1.0 - (mean - 15.0).abs() / 50.0) * 0.4;
        score += if (-10.0..50.0).contains(&mean) {
            0.3
        } else {
            -0.5
        };
        score += if (0.5..=2.0).contains(&pressure) {
            0.3
        } else {
            0.0
        };
        if best.is_none_or(|(_, best_score)| score > best_score) {
            best = Some((index, score));
        }
    }
    best.map_or_else(
        || planets.len().saturating_sub(1).min(1),
        |(index, _)| index,
    )
}

/// 强制某颗行星宜居，用于有此要求的原型。
fn force_habitable(
    planet: &mut Planet,
    water: f64,
    mean_temperature_c: f64,
    pressure: f64,
) -> Result<(), GenError> {
    planet.kind = PlanetKind::Terrestrial;
    planet.habitable = true;
    planet.water_coverage = Fixed::from_f64(water)?;
    planet.mean_temperature_c = Fixed::from_f64(mean_temperature_c)?;
    planet.surface_pressure_atm = Fixed::from_f64(pressure)?;
    // 融化的行星会失去冰盖，剩余部分即为陆地。
    planet.ice_coverage = Fixed::ZERO;
    planet.land_coverage = Fixed::from_f64((1.0 - water).max(0.0))?;
    Ok(())
}

/// 从名称流中抽取一个双音节恒星名。
fn star_name(draws: &mut Draws) -> Result<String, GenError> {
    const FIRST: [&str; 12] = [
        "天", "辰", "曦", "曜", "苍", "玄", "赤", "白", "青", "紫", "琉", "景",
    ];
    const SECOND: [&str; 12] = [
        "枢", "玑", "璇", "权", "衡", "阳", "阴", "光", "华", "明", "渊", "极",
    ];
    let first = FIRST[draws.below(FIRST.len() as u32)? as usize];
    let second = SECOND[draws.below(SECOND.len() as u32)? as usize];
    Ok(format!("{first}{second}"))
}

/// `1..=3999` 的罗马数字表示，用于行星命名。
fn roman(mut value: u32) -> String {
    const TABLE: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (number, glyph) in TABLE {
        while value >= number {
            out.push_str(glyph);
            value -= number;
        }
    }
    out
}
