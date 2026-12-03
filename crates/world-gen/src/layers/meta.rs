//! L0 —— 元物理：世界其余部分在其下被模拟的基础规则。
//!
//! # 来源
//!
//! 移植自 `packages/fate-core/src/world/virtual/MetaPhysicsLayer.ts`
//! （`<legacy-repo>`，只读）：`DEFAULT_META_PHYSICS` / `FANTASY_META_PHYSICS`、
//! `getArchetypeMetaPhysics` 中按原型做的调整，以及
//! `buildMetaPhysics` 中逐字段的覆盖。TypeScript 的结构（一个 `Record<string, ...>`
//! 覆盖层用 spread 合并）*没有*被照抄：这里的覆盖层是带类型的
//! [`MetaPhysicsOverrides`]，合并是逐字段显式的。
//!
//! # 有意的偏离
//!
//! 旧代码把奇幻原型的 `randomnessSeed` 重置为常量 `42`。
//! 这里 [`Causality::randomness_seed`] 始终是世界种子，除非
//! recipe 覆盖它：跨世界使用同一常量会让可观测的
//! 随机性在世界之间相关，而这正是该字段所要避免的。
//! 除此之外 L0 的输出是忠实的移植。
//!
//! # Draws
//!
//! L0 的全部随机性使用一条流，`(seed, system 1, Universe#1, tick 0,
//! Purpose::Fate)`，且每个原型按固定顺序消耗固定数量的抽取，
//! 因此即使 recipe 改动某个非 RNG 字段，该流仍可复现。

use serde::{Deserialize, Serialize};
use world_rng::Purpose;

use crate::config::{Archetype, Determinism, MetaPhysicsOverrides, ResolvedRecipe, TimeDirection};
use crate::error::GenError;
use crate::layers::{Draws, universe_entity};
use crate::types::{Fixed, Layer};

/// 被模拟 universe 的空间维数。取 `3`、`4`、`5` 之一
/// （旧类型中的 `DimensionCount`）。
pub type DimensionCount = u8;

/// L0 输出：宇宙的基础规则。
///
/// 字段顺序即编码顺序：只追加，绝不重排。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaPhysics {
    /// 时空几何与两个首要常量。
    pub spacetime: Spacetime,
    /// 物质内容与可选的魔力本质。
    pub matter: Matter,
    /// 因果如何约束，以及随机性如何播种。
    pub causality: Causality,
    /// 三个无量纲物理常量。
    pub constants: PhysicalConstants,
}

/// 时空几何。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spacetime {
    /// 空间维数：`3`、`4` 或 `5`。
    pub dimensions: DimensionCount,
    /// 时间的方向。
    pub time_direction: TimeDirection,
    /// 以世界单位表示的光速（`1.0` = 地球）。
    pub light_speed: Fixed,
    /// 以 g 表示的地表重力（`1.0` = 地球）。L1 不使用它（行星重力
    /// 由质量与半径推导），但更后面的层可能使用。
    pub gravity_strength: Fixed,
}

/// 物质内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matter {
    /// 稳定元素的数量。
    pub element_count: u16,
    /// 具有稳定同位素的元素所占比例。
    pub stable_isotope_ratio: Fixed,
    /// 暗物质密度乘数。在 L1 中缩放恒星光度。
    pub dark_matter_density: Fixed,
    /// 是否存在魔力本质。
    pub has_magic_essence: bool,
    /// 魔力本质的传导性如何。
    pub mana_conductivity: Fixed,
    /// 魔力本质每 tick 衰减多快。
    pub mana_decay_rate: Fixed,
}

/// 因果与可观测随机性。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Causality {
    /// 因果约束的严格程度。
    pub determinism: Determinism,
    /// 用于*可观测*随机性的种子（世界内部类似天气的变化）。
    /// 它与驱动生成本身的世界种子不同。
    pub randomness_seed: u64,
    /// 是否存在命运锚点（由 L6 消费）。
    pub fate_anchors: bool,
    /// 因果可容忍的最深悖论。
    pub max_paradox_depth: u8,
}

/// 无量纲物理常量，全部以世界单位表示（`1.0` = 地球）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalConstants {
    /// 普朗克常量。
    pub planck_constant: Fixed,
    /// 精细结构常量。
    pub fine_structure: Fixed,
    /// 强相互作用耦合。
    pub strong_force: Fixed,
}

impl MetaPhysics {
    /// 中性、类地球的基础规则（`DEFAULT_META_PHYSICS`）。
    #[must_use]
    pub const fn neutral() -> Self {
        Self {
            spacetime: Spacetime {
                dimensions: 3,
                time_direction: TimeDirection::Linear,
                light_speed: Fixed::from_whole(1),
                gravity_strength: Fixed::from_whole(1),
            },
            matter: Matter {
                element_count: 118,
                stable_isotope_ratio: Fixed::from_milli(300),
                dark_matter_density: Fixed::from_milli(270),
                has_magic_essence: false,
                mana_conductivity: Fixed::ZERO,
                mana_decay_rate: Fixed::ZERO,
            },
            causality: Causality {
                determinism: Determinism::Statistical,
                randomness_seed: 0,
                fate_anchors: false,
                max_paradox_depth: 0,
            },
            constants: PhysicalConstants {
                planck_constant: Fixed::from_whole(1),
                fine_structure: Fixed::from_whole(1),
                strong_force: Fixed::from_whole(1),
            },
        }
    }

    /// 高奇幻的基础规则（`FANTASY_META_PHYSICS`）：魔力存在、命运
    /// 锚点约束、悖论可容忍两层深。
    #[must_use]
    pub const fn fantasy() -> Self {
        let mut physics = Self::neutral();
        physics.matter.has_magic_essence = true;
        physics.matter.mana_conductivity = Fixed::from_milli(700);
        physics.matter.mana_decay_rate = Fixed::from_milli(10);
        physics.causality.determinism = Determinism::FateAnchored;
        physics.causality.fate_anchors = true;
        physics.causality.max_paradox_depth = 2;
        physics
    }

    /// 该原型的基础规则，在按原型抽取之前。
    ///
    /// 只有两个奇幻原型从 [`Self::fantasy`] 起步；其余每个
    /// 原型（包括 `custom`）都从 [`Self::neutral`] 起步 —— 旧的
    /// `getArchetypeMetaPhysics` switch 正是这么做的。
    #[must_use]
    pub const fn defaults(archetype: Archetype) -> Self {
        match archetype {
            Archetype::HighFantasy | Archetype::LowFantasy => Self::fantasy(),
            _ => Self::neutral(),
        }
    }

    /// 为 `recipe` 构建 L0。
    ///
    /// # 确定性
    ///
    /// 按原型的抽取顺序（一条流，`Purpose::Fate`）：
    ///
    /// | 原型 | 抽取次数与顺序 |
    /// |-----------|-----------------|
    /// | `high_fantasy` | 1：魔力传导性 `0.6 + u*0.35` |
    /// | `low_fantasy` | 1：魔力传导性 `0.05 + u*0.15` |
    /// | `science_fiction` | 1：元素数量的 `below(50)`，2：精细结构 `0.98 + u*0.04` |
    /// | `dying_earth` | 1：魔力传导性 `u*0.3`，2：魔力存在 p=0.5 |
    /// | `binary_star` | 1：重力 `1.0 + u*0.5` |
    /// | 其他一切 | 无 |
    ///
    /// # Errors
    ///
    /// 当流无法提供抽取时为 [`GenError::Rng`]，当计算出的值无法在 Q20
    /// 中表示时为 [`GenError::Quantise`]
    /// （只有病态的覆盖值才可能出现）。
    pub fn build(recipe: &ResolvedRecipe) -> Result<Self, GenError> {
        let mut physics = Self::defaults(recipe.archetype);
        // L0 开的是 S0 宇宙背景的流，不是根种子：这样改 S0 派生路径，L0 的输出必变。
        let mut draws = Draws::open(
            recipe.layer_seeds.cosmos,
            universe_entity(),
            Purpose::Fate,
            Layer::MetaPhysics,
        );

        match recipe.archetype {
            Archetype::HighFantasy => {
                let mana = 0.6 + draws.unit()? * 0.35;
                physics.matter.mana_conductivity = Fixed::from_f64(mana)?;
            }
            Archetype::LowFantasy => {
                let mana = 0.05 + draws.unit()? * 0.15;
                physics.matter.mana_conductivity = Fixed::from_f64(mana)?;
                physics.matter.has_magic_essence = true;
                physics.matter.mana_decay_rate = Fixed::from_milli(50);
                physics.causality.determinism = Determinism::FateAnchored;
                physics.causality.fate_anchors = true;
            }
            Archetype::ScienceFiction => {
                let extra = u16::try_from(draws.below(50)?).map_err(|_| GenError::Invariant {
                    layer: Layer::MetaPhysics,
                    rule: "the element-count draw is below 50, so it fits u16",
                })?;
                physics.matter.element_count = 150 + extra;
                let fine = 0.98 + draws.unit()? * 0.04;
                physics.constants.fine_structure = Fixed::from_f64(fine)?;
            }
            Archetype::DyingEarth => {
                let mana = draws.unit()? * 0.3;
                physics.matter.mana_conductivity = Fixed::from_f64(mana)?;
                physics.matter.has_magic_essence = draws.chance(0.5)?;
                physics.causality.determinism = Determinism::FateAnchored;
                physics.causality.fate_anchors = true;
            }
            Archetype::BinaryStar => {
                let gravity = 1.0 + draws.unit()? * 0.5;
                physics.spacetime.gravity_strength = Fixed::from_f64(gravity)?;
            }
            Archetype::RealisticEarth
            | Archetype::OceanWorld
            | Archetype::DesertWorld
            | Archetype::IceWorld
            | Archetype::JungleWorld
            | Archetype::Custom => {}
        }

        // 这一处**故意**保留根种子：它记录的是「这个世界从哪个种子长出来」，不是开随机流。
        // 改成层种子会让 `randomness_seed` 不再能对回调用方传入的根种子。
        physics.causality.randomness_seed = recipe.seed.get();

        physics.apply_overrides(&recipe.meta_physics)?;
        Ok(physics)
    }

    /// 逐字段应用调用方的覆盖。`Some` 总是胜出；这就是
    /// 旧 `overlay?.x ?? base.x` 的带类型形式。
    ///
    /// # Errors
    ///
    /// 当某个覆盖值无法在 Q20 中表示时为 [`GenError::Quantise`]。配置
    /// 校验已经限定了每个覆盖值，因此实际上它不会触发。
    fn apply_overrides(&mut self, overrides: &MetaPhysicsOverrides) -> Result<(), GenError> {
        if let Some(value) = overrides.dimensions {
            self.spacetime.dimensions = value;
        }
        if let Some(value) = overrides.time_direction {
            self.spacetime.time_direction = value;
        }
        if let Some(value) = overrides.light_speed {
            self.spacetime.light_speed = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.gravity_strength {
            self.spacetime.gravity_strength = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.element_count {
            self.matter.element_count = value;
        }
        if let Some(value) = overrides.stable_isotope_ratio {
            self.matter.stable_isotope_ratio = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.dark_matter_density {
            self.matter.dark_matter_density = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.has_magic_essence {
            self.matter.has_magic_essence = value;
        }
        if let Some(value) = overrides.mana_conductivity {
            self.matter.mana_conductivity = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.mana_decay_rate {
            self.matter.mana_decay_rate = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.determinism {
            self.causality.determinism = value;
        }
        if let Some(value) = overrides.randomness_seed {
            self.causality.randomness_seed = value;
        }
        if let Some(value) = overrides.fate_anchors {
            self.causality.fate_anchors = value;
        }
        if let Some(value) = overrides.max_paradox_depth {
            self.causality.max_paradox_depth = value;
        }
        if let Some(value) = overrides.planck_constant {
            self.constants.planck_constant = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.fine_structure {
            self.constants.fine_structure = Fixed::from_f64(value)?;
        }
        if let Some(value) = overrides.strong_force {
            self.constants.strong_force = Fixed::from_f64(value)?;
        }
        Ok(())
    }

    /// 魔力是否**存在**且能传导，即魔力是否可能有任何
    /// 作用。
    #[must_use]
    pub fn magic_is_live(&self) -> bool {
        self.matter.has_magic_essence && self.matter.mana_conductivity > Fixed::ZERO
    }

    /// 一句话中文描述，供日志与 UI 使用。绝不进入状态。
    #[must_use]
    pub fn describe(&self) -> String {
        let magic = if self.magic_is_live() {
            format!(
                "存在灵气（传导率 {}，衰减 {}）",
                self.matter.mana_conductivity, self.matter.mana_decay_rate
            )
        } else {
            "无灵气".to_owned()
        };
        format!(
            "{}维时空，时间{}，光速 {}，重力 {}；{} 种元素，暗物质 {}，{}；因果{}，随机种子 {}",
            self.spacetime.dimensions,
            self.spacetime.time_direction.as_str(),
            self.spacetime.light_speed,
            self.spacetime.gravity_strength,
            self.matter.element_count,
            self.matter.dark_matter_density,
            magic,
            self.causality.determinism.as_str(),
            self.causality.randomness_seed,
        )
    }
}

impl Default for MetaPhysics {
    fn default() -> Self {
        Self::neutral()
    }
}
