//! L2 —— 地质：板块、地形、火山活动、地震活动。
//!
//! ### 接口契约（不要改名）
//!
//! 下面的结构体与访问器是流水线其余部分以及跨层反馈所依赖的
//! 集成面，所以它们保留名字
//! 与含义：
//!
//! - [`Geology::volcanism_index`] —— 归一化 `0..=1`；L2→L3 反馈在高于
//!   `0.6` 时触发。
//! - [`Geology::seismicity_index`] —— 归一化 `0..=1`。
//! - [`Geology::tectonic_activity`] —— 归一化 `0..=1`；配方里的
//!   `tectonic_activity` 旋钮是请求值，这里是实现值。
//!
//! 新字段可以自由添加（追加在末尾，保留 derive）；这正是
//! 该结构体放在本模块而不是 `output.rs` 的原因。
//!
//! ### Model
//!
//! 地质由单个请求旋钮（`recipe.tectonic_activity`，`0..=1`）
//! 和三个行星属性驱动，然后拆成生成器其余部分消费的两个指数。
//! 一切都在 `f64` 中计算，并在最后**一次性**量化，所以 Q20 结果正好是
//! 最接近的可表示值。
//!
//! ```text
//! mass_factor  = clamp(planet.mass_earth / 1.5, 0.3, 3.0)      # TS GeologyLayer.ts:41
//! mass_heat    = 0.94 + 0.10 * (mass_factor / 3.0)             # 0.95 .. 1.04
//! youth        = clamp(1 - star.age_gyr / star.lifespan_gyr, 0, 1)
//! age_heat     = 0.97 + 0.05 * youth                           # 0.97 .. 1.02
//! isotope_heat = 1.02 - 0.04 * meta.matter.stable_isotope_ratio # 0.98 .. 1.02
//! tidal_heat   = 0.02 if planet.tidal_locked else 0.0
//! scale        = mass_heat * age_heat * isotope_heat + tidal_heat   # 0.90 .. 1.10
//!
//! jitter      = (u0 - 0.5) * 0.02                              # +-0.01
//! tectonic    = clamp((requested + jitter) * scale, 0, 1)
//! volcanism   = clamp(tectonic * (0.82 + 0.18 * u1), 0, 1)
//! seismicity  = clamp(tectonic * min((0.78 + 0.22 * u2)
//!                     * (0.95 + 0.10 * mass_factor / 3.0), 1.0), 0, 1)
//! ```
//!
//! `u0`、`u1`、`u2` 是从 L2 RNG 流取出的三个连续 `Draws::unit` 样本
//! （见 `layers/mod.rs` 的分配表：主行星、
//! [`Purpose::Terrain`]），顺序正好如此。
//!
//! **为什么是这些数字。**
//!
//! - *请求的*活动度是作者的意图，因此占主导：它最多
//!   被缩放 `+-10%`，抖动是 `+-0.01`。设定为平静的世界
//!   不会变得火山化，设定为暴烈的世界也不会休眠；行星只会
//!   轻微推动实现值。
//! - `mass_factor` 沿用已退役的 TS 层（`planet.mass / 1.5`，钳在
//!   `0.3..3`）：更大的天体每单位表面保留更多吸积热与放射热，
//!   所以它是最强的行星修正项。它只把 `mass_heat` 移动 `+-5%`，
//!   因为质量已经是描述同一吸积过程的*结果*，而吸积正是
//!   请求活动度所描述的。
//! - `age_heat` 用*恒星*年龄占其寿命之比作为系统
//!   年龄的代理（L1 不暴露行星年龄）。更年轻的系统更热：从青年到老年
//!   有 `5%` 的摆动。
//! - `isotope_heat` 是唯一真正属于 L0（元物理）的输入：稳定同位素比例更高的
//!   宇宙放射性核素更少，因此放射加热更少（`4%` 摆动）。
//!   `meta.matter.stable_isotope_ratio` 默认为 `0.3`，所以
//!   默认世界落在 `1.008`。
//! - `tidal_heat` 为潮汐锁定的行星加 `0.02`：永久的白昼面
//!   驱动持续的潮汐弯折。有意做得小——潮汐加热对
//!   卫星重要，对类地行星的构造风格并不重要。
//! - 火山/地震*分数*来自 TS 层
//!   （`0.5 + 0.5u` / `0.6 + 0.4u`），收窄到 `0.82..1.0` / `0.78..1.0`。
//!   火山活动是构造的地表表现，总是比板块运动本身稍弱；
//!   地震活动更接近它，并随质量弱缩放（`0.95..1.05`），
//!   因为更重的行星储存更多弹性应变。
//!
//! **`0.6` 反馈阈值**（`pipeline::derive_cross_layer_feedback`）。以
//! 上述边界，`requested = 0.95` 绝不可能产出低于
//! `(0.95 - 0.01) * 0.90 * 0.82 = 0.69` 的火山活动指数，而 `requested = 0.05` 绝不可能超过
//! `(0.05 + 0.01) * 1.10 * 1.0 = 0.066`。因此阈值两侧都是
//! 结构性的，而不依赖种子，`tests/layers_l2_l3.rs` 钉住了它们。

use serde::{Deserialize, Serialize};

use world_rng::Purpose;

use crate::config::ResolvedRecipe;
use crate::error::GenError;
use crate::layers::celestial::CelestialSystem;
use crate::layers::meta::MetaPhysics;
use crate::layers::{Draws, planet_entity};
use crate::types::{Fixed, Layer};

/// TS 层用来求“行星质量因子”的除数
/// （`GeologyLayer.ts:41`）。地球是 `1.0`，所以 `1.5` 个地球的行星是中性值。
/// case.
const PLATE_MASS_REFERENCE_EARTH: f64 = 1.5;

/// 从 `GeologyLayer.ts:41` 来的推导质量因子边界。
const MASS_FACTOR_MIN: f64 = 0.3;
const MASS_FACTOR_MAX: f64 = 3.0;

/// 来自质量的热保留：`0.94 + 0.10 * (mass_factor / max)`。
const MASS_HEAT_FLOOR: f64 = 0.94;
const MASS_HEAT_SPAN: f64 = 0.10;

/// 来自系统年轻的热保留：`0.97 + 0.05 * youth`。
const AGE_HEAT_FLOOR: f64 = 0.97;
const AGE_HEAT_SPAN: f64 = 0.05;

/// 来自元物理同位素比例的放射热：`1.02 - 0.04 * ratio`。
const ISOTOPE_HEAT_PEAK: f64 = 1.02;
const ISOTOPE_HEAT_SPAN: f64 = 0.04;

/// 潮汐锁定行星的额外内部热。
const TIDAL_HEAT_BONUS: f64 = 0.02;

/// 构造抖动的全宽：请求值周围 `+-0.01`。
const TECTONIC_JITTER_WIDTH: f64 = 0.02;

/// 火山活动占实现构造的比例：`0.82 + 0.18 * u1`。
const VOLCANISM_FRACTION_FLOOR: f64 = 0.82;
const VOLCANISM_FRACTION_SPAN: f64 = 0.18;

/// 地震活动占实现构造的比例：`0.78 + 0.22 * u2`。
const SEISMICITY_FRACTION_FLOOR: f64 = 0.78;
const SEISMICITY_FRACTION_SPAN: f64 = 0.22;

/// 弹性应变与质量的耦合：`0.95 + 0.10 * (mass_factor / max)`。
const SEISMICITY_MASS_FLOOR: f64 = 0.95;
const SEISMICITY_MASS_SPAN: f64 = 0.10;

/// L2 输出：行星的地质。
///
/// 字段顺序就是编码顺序：追加，永不重排。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Geology {
    /// 实现出的构造活动度，`0..=1`。
    pub tectonic_activity: Fixed,
    /// 火山活动指数，`0..=1`。
    pub volcanism_index: Fixed,
    /// 地震活动指数，`0..=1`。
    pub seismicity_index: Fixed,
}

impl Geology {
    /// 火山活动指数，`0..=1`。
    #[must_use]
    pub fn volcanism_index(&self) -> Fixed {
        self.volcanism_index
    }

    /// 地震活动指数，`0..=1`。
    #[must_use]
    pub fn seismicity_index(&self) -> Fixed {
        self.seismicity_index
    }
}

/// Builds L2.
///
/// 抽取顺序固定：`u0` 构造抖动、`u1` 火山分数、`u2`
/// 地震分数。在更早处添加任何抽取都会改变每个世界。
///
/// # Errors
///
/// [`GenError::Invariant`] 当 L1 未产出主行星时（L1 保证有一个，
/// 所以这是损坏输入的信号，不是调用方能触发的），
/// [`GenError::Quantise`] 当实现值无法在 Q20 中表示或
/// 非有限时（这不可能：每一项都先被钳进 `0..=1`）。
pub fn build(
    recipe: &ResolvedRecipe,
    meta: &MetaPhysics,
    celestial: &CelestialSystem,
) -> Result<Geology, GenError> {
    let planet = celestial.primary_planet().ok_or(GenError::Invariant {
        layer: Layer::Geology,
        rule: "L1 always produces a primary planet",
    })?;

    let requested = recipe.tectonic_activity.clamp(0.0, 1.0);

    // 行星热量预算。每个因子都是围绕 1.0 的有界乘数；它们
    // 的乘积只能把请求活动度推动约 +-10%。
    let mass_factor = (planet.mass_earth.to_f64() / PLATE_MASS_REFERENCE_EARTH)
        .clamp(MASS_FACTOR_MIN, MASS_FACTOR_MAX);
    let mass_heat = MASS_HEAT_FLOOR + MASS_HEAT_SPAN * (mass_factor / MASS_FACTOR_MAX);

    let star_age_gyr = celestial.star.age_gyr.to_f64().max(0.0);
    let star_lifespan_gyr = celestial.star.lifespan_gyr.to_f64();
    let youth = if star_lifespan_gyr > 0.0 {
        (1.0 - star_age_gyr / star_lifespan_gyr).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let age_heat = AGE_HEAT_FLOOR + AGE_HEAT_SPAN * youth;

    let isotope_ratio = meta.matter.stable_isotope_ratio.to_f64().clamp(0.0, 1.0);
    let isotope_heat = ISOTOPE_HEAT_PEAK - ISOTOPE_HEAT_SPAN * isotope_ratio;

    let tidal_heat = if planet.tidal_locked {
        TIDAL_HEAT_BONUS
    } else {
        0.0
    };

    let scale = mass_heat * age_heat * isotope_heat + tidal_heat;

    // 三次抽样，顺序固定。这条流是主行星的 `Terrain` key（`layers/mod.rs` 的分配表）——与 L1
    // 造行星时用的是**同一个元组**，所以本流的前缀重复 L1 的抽样；它仍然是确定的，而 L2 需要的
    // 只有确定性。R2 把种子换成 S4 行星种子时 deliberately 保持了这条共享前缀关系：断开它会让
    // L2 的抽样顺序变成另一个独立设计问题。
    let mut draws = Draws::open(
        recipe.layer_seeds.planet,
        planet_entity(usize::from(celestial.primary_planet_index)),
        Purpose::Terrain,
        Layer::Geology,
    );
    let jitter = (draws.unit()? - 0.5) * TECTONIC_JITTER_WIDTH;
    let volcanism_fraction = VOLCANISM_FRACTION_FLOOR + VOLCANISM_FRACTION_SPAN * draws.unit()?;
    let seismicity_fraction =
        SEISMICITY_FRACTION_FLOOR + SEISMICITY_FRACTION_SPAN * draws.unit()?;

    let tectonic = ((requested + jitter) * scale).clamp(0.0, 1.0);
    let volcanism = (tectonic * volcanism_fraction).clamp(0.0, 1.0);
    let seismicity_mass =
        SEISMICITY_MASS_FLOOR + SEISMICITY_MASS_SPAN * (mass_factor / MASS_FACTOR_MAX);
    // 封顶在 1.0，好让地震保持为构造预算的*份额*：质量
    // 项不得让它超过 `tectonic_activity`，否则就等于声称一个世界
    // 释放的地震能量超过其构造预算总量。
    let seismicity_share = (seismicity_fraction * seismicity_mass).min(1.0);
    let seismicity = (tectonic * seismicity_share).clamp(0.0, 1.0);

    // 只量化一次：上面全是 `f64`，下面全是 Q20。
    Ok(Geology {
        tectonic_activity: Fixed::from_f64(tectonic)?.clamp(Fixed::ZERO, Fixed::ONE),
        volcanism_index: Fixed::from_f64(volcanism)?.clamp(Fixed::ZERO, Fixed::ONE),
        seismicity_index: Fixed::from_f64(seismicity)?.clamp(Fixed::ZERO, Fixed::ONE),
    })
}
