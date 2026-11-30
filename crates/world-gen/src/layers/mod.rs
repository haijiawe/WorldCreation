//! 七个生成层，L0 到 L6，按流水线顺序排列。
//!
//! 每一层拥有自己的输出类型。这正是每层一个模块的全部意义：
//! L2..L6 的实现者向*自己的*结构体添加字段，而
//! [`crate::output::WorldOutput`] 通过复用该 `pub struct` 把它们纳入，
//! 无需改动。本模块不点名任何层的字段。
//!
//! # 确定性：RNG 键是分配出来的，绝不临时分配
//!
//! 每次抽取都来自带冻结六元组的 [`world_rng::RngKey`]
//! `(world_seed, system_id, entity_id, tick, purpose, draw_index)` 六元组。
//! 本 crate 所做的分配钉在下方，未经 [`crate::version`] 提升不得更改，
//! 因为它们*就是* 世界：
//!
//! | 层 | 实体（`EntityKind`，计数器） | purpose |
//! |-------|-------------------------------|------------|
//! | L0 [`Layer::MetaPhysics`] | `Universe`, `1` | [`Purpose::Fate`] |
//! | L1 [`Layer::Celestial`] | `Star`、`1` 与 `Planet`、`i+1` | [`Purpose::Terrain`]、[`Purpose::Name`] |
//! | L2 [`Layer::Geology`] | `Planet`，主行星 | [`Purpose::Terrain`] |
//! | L3 [`Layer::Climate`] | `Planet`，主行星 | [`Purpose::Climate`] |
//! | L4 [`Layer::Biosphere`] | `Planet`，主行星 | [`Purpose::Species`]、[`Purpose::Biome`] |
//! | L5 [`Layer::Civilization`] | `Settlement`, `1` | [`Purpose::Settlement`], [`Purpose::Culture`], [`Purpose::Technology`] |
//! | L6 [`Layer::Narrative`] | `Universe`, `1` | [`Purpose::Narrative`], [`Purpose::Event`] |
//!
//! `tick` 恒为 `0`：世界生成发生在任何 tick 流逝之前。
//!
//! # 内核中的两处缺口，在此记录
//!
//! 1. `world_rng::Purpose` 是含二十个值的冻结封闭集合，没有
//!    形而上学或天体的变体，新增一个需要领域所有者
//!    签字批准。因此 L0 用 [`Purpose::Fate`] 抽取，L1 用
//!    [`Purpose::Terrain`] / [`Purpose::Name`]。上方的映射就是
//!    替代登记表；它稳定，但仍是一种近似。
//! 2. `world_domain` 没有 `system_id` 值登记表。本 crate 为自己
//!    占用 `SYSTEM_WORLD_GENERATION` 与 `SYSTEM_WORLD_SEEDS`；
//!    第二个 crate 不得复用这些数字。

use world_domain::{EntityId, EntityKind};
use world_rng::{Purpose, RngError, RngKey, RngStream};

use crate::config::WorldSeed;
use crate::error::GenError;
use crate::types::Layer;

pub mod biosphere;
pub mod celestial;
pub mod civilization;
pub mod climate;
pub mod geology;
pub mod meta;
pub mod narrative;
pub mod planet;

pub use biosphere::Biosphere;
pub use celestial::CelestialSystem;
pub use civilization::Civilization;
pub use climate::Climate;
pub use geology::Geology;
pub use meta::MetaPhysics;
pub use narrative::Narrative;
pub use planet::{PlanetClass, PlanetLod, PlanetRecord, PlanetSummary};

/// 本 crate 为世界生成抽取使用的 `system_id`。
///
/// 由 `world-gen` 占用；见模块文档。
pub(crate) const SYSTEM_WORLD_GENERATION: u16 = 1;

/// 本 crate 为 seed 推导抽取使用的 `system_id`。
///
/// 由 `world-gen` 占用；见模块文档。
pub(crate) const SYSTEM_WORLD_SEEDS: u16 = 2;

/// 每次世界生成抽取的 `tick`：生成发生在 tick 0 之前。
pub(crate) const GENERATION_TICK: u64 = 0;

/// L0 与 L6 使用的唯一 `Universe` 实体的计数器。
const UNIVERSE_COUNTER: u128 = 1;

/// L1 使用的唯一 `Star` 实体的计数器。
const STAR_COUNTER: u128 = 1;

/// L0（以及 L6）从中抽取的 `Universe` 实体。
pub(crate) fn universe_entity() -> EntityId {
    // `1` 在构造上位于计数器范围内，因此这不会失败。
    EntityId::from_parts(EntityKind::Universe, UNIVERSE_COUNTER)
        .expect("counter 1 is a valid EntityId counter")
}

/// L1 从中抽取系统级取值的 `Star` 实体。
pub(crate) fn star_entity() -> EntityId {
    EntityId::from_parts(EntityKind::Star, STAR_COUNTER)
        .expect("counter 1 is a valid EntityId counter")
}

/// 轨道位置为 `index`（从 0 起）的行星所对应的 `Planet` 实体。
pub(crate) fn planet_entity(index: usize) -> EntityId {
    let counter = index as u128 + 1;
    EntityId::from_parts(EntityKind::Planet, counter)
        .expect("counter index+1 is a valid EntityId counter for any reachable index")
}

/// 为一条抽取流构建 RNG 键。
///
/// 不会失败：[`world_rng::RngKey::from_parts`] 接收完整六元组，
/// 不拒绝任何东西（`0` 的 seed 由上游 [`WorldSeed`] 阻止）。
pub(crate) fn layer_key(seed: u64, entity: EntityId, purpose: Purpose, draw_index: u32) -> RngKey {
    RngKey::from_parts(
        seed,
        SYSTEM_WORLD_GENERATION,
        entity.raw(),
        GENERATION_TICK,
        purpose,
        draw_index,
    )
}

/// 某一层在其自身 RNG 流上的游标。
///
/// 包裹 [`RngStream`]，让层代码读起来像物理式（`gravity = 1.0 + draws.unit()? * 0.5`），
/// 而不是错误处理管道。生成器内部所有算术都是 `f64`；数值只在
/// 该层存储时被量化到 [`crate::types::Fixed`] 一次。
/// them.
pub(crate) struct Draws {
    stream: RngStream,
    layer: Layer,
}

impl Draws {
    /// 为 `layer` 中的 `(seed, entity, purpose)` 打开流。
    ///
    /// 不会失败；该层只有真正抽取时才开始失败（见
    /// [`Self::unit`]).
    pub(crate) fn open(seed: WorldSeed, entity: EntityId, purpose: Purpose, layer: Layer) -> Self {
        let key = layer_key(seed.get(), entity, purpose, 0);
        Self {
            stream: RngStream::new(key),
            layer,
        }
    }

    /// 把一次 RNG 失败归因到本流所属的层。
    fn fail(&self, source: RngError) -> GenError {
        GenError::Rng { source }.in_layer(self.layer)
    }

    /// `[0, 1)` 内的均匀值。
    ///
    /// # Errors
    ///
    /// 流耗尽（2^32 次抽取；到达此处的层是在循环，而不是在生成）时返回
    /// 此时返回 [`GenError::Rng`]。
    pub(crate) fn unit(&mut self) -> Result<f64, GenError> {
        let draw = self
            .stream
            .next_f32_unit()
            .map_err(|error| self.fail(error))?;
        Ok(f64::from(draw))
    }

    /// 以 `probability` 的概率返回 `true`（`<= 0` 永不，`>= 1` 总是）。
    ///
    /// 恰好消耗一次抽取，因此流位置不依赖所走
    /// 的分支。
    ///
    /// # Errors
    ///
    /// 流耗尽时返回 [`GenError::Rng`]。
    pub(crate) fn chance(&mut self, probability: f64) -> Result<bool, GenError> {
        let draw = self.unit()?;
        Ok(draw < probability)
    }

    /// `0..bound` 内的均匀整数。
    ///
    /// # Errors
    ///
    /// `bound == 0` 或流耗尽时返回 [`GenError::Rng`]。
    pub(crate) fn below(&mut self, bound: u32) -> Result<u32, GenError> {
        let draw = self
            .stream
            .next_u32_below(bound)
            .map_err(|error| self.fail(error))?;
        Ok(draw)
    }
}
