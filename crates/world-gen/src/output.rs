//! 世界：`crate::pipeline::generate` 返回的单个值。
//!
//! # 为什么本文件只*引用*层结构体
//!
//! 每个层拥有自己的 payload 类型（[`crate::layers::meta::MetaPhysics`]、
//! [`crate::layers::celestial::CelestialSystem`], ...）。`WorldOutput` 按
//! 字段存储它们，因此 L2..L6 的实现者给*自己的*结构体加字段时不必
//! 改动本文件。这里只放不属于任何层的字段：
//! 生成器版本、种子、世界名称以及
//! 跨层反馈。
//!
//! # 编码顺序
//!
//! 下面的字段顺序就是 `postcard` 布局，而 `postcard` 并非
//! 自描述格式：重排字段会静默改变每一个已存储
//! 世界的字节。新字段追加在末尾，并在世界内容变化时
//! 提升 [`crate::version::CURRENT_GENERATOR_VERSION`]。

use serde::{Deserialize, Serialize};
use world_domain::DatasetVersion;

use crate::config::WorldSeed;
use crate::error::GenError;
use crate::layers::biosphere::Biosphere;
use crate::layers::celestial::CelestialSystem;
use crate::layers::civilization::Civilization;
use crate::layers::climate::Climate;
use crate::layers::geology::Geology;
use crate::layers::meta::MetaPhysics;
use crate::layers::narrative::Narrative;
use crate::types::CrossLayerFeedback;
use crate::version::{self, GeneratorVersion};

/// 一个完整生成的世界。
///
/// 字段顺序即编码顺序：只追加，绝不重排。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldOutput {
    /// 生成本世界的生成器版本。与
    /// [`crate::version::CURRENT_GENERATOR_VERSION`] 比较；参见 [`Self::verify_version`]。
    pub generator_version: GeneratorVersion,
    /// 生成该世界所用的种子。
    pub seed: WorldSeed,
    /// 世界的名称。
    pub name: String,
    /// 生成该世界时所用内容数据包（`assets/content`）的版本，
    /// from.
    ///
    /// 世界只有与其生成时所用的数据集一起才可复现：
    /// 同一 seed 作用于数据集 2 会得到不同的世界。此版本与
    /// [`Self::generator_version`] 故意保持独立
    /// （`docs/02-directory-rules.md` §8），记录在此是为了让已存储的世界
    /// 能够拒绝对照由其他内容构建的世界进行比较。
    pub dataset_version: DatasetVersion,
    /// L0.
    pub meta_physics: MetaPhysics,
    /// L1.
    pub celestial: CelestialSystem,
    /// L2.
    pub geology: Geology,
    /// L3.
    pub climate: Climate,
    /// L4。同时也是以下内容的权威来源
    /// [`crate::layers::celestial::Planet::life_exists`].
    pub biosphere: Biosphere,
    /// L5.
    pub civilization: Civilization,
    /// L6.
    pub narrative: Narrative,
    /// 生成过程中观测到的跨层耦合。
    pub feedback: CrossLayerFeedback,
    /// 这份生成物的溯源段：七层各自的出处与整条种子链。
    ///
    /// 追加在最后一个字段之后。`postcard` 不是自描述的，放错位置会让所有既有世界的每个字段
    /// 错位，所以它只能长在末尾（`jobs/r2-seed-chain/design.md` §5 步骤 2）。
    pub provenance: crate::provenance_section::WorldProvenance,
    /// S0–S2 的三段目录：宇宙背景、大尺度结构、星系目录。
    ///
    /// 追加在**最后一个字段之后**：`postcard` 不是自描述的，放错位置会让所有既有世界的每个
    /// 字段错位，所以它只能长在末尾（与 `provenance` 同一条理由）。
    ///
    /// 这一段不进 `WorldState`，因此 `SchemaVersion` 不变；但它进 `WorldOutput` 的字节，
    /// 所以 `world_id`、`state_hash`、金样 digest 全部随之改变（`docs/13:266`）。
    pub catalog: crate::catalog::CosmosCatalog,
}

impl WorldOutput {
    /// 检查该世界是否由当前构建所预期的生成器版本
    /// implements.
    ///
    /// # Errors
    ///
    /// 产生（[`GenError::GeneratorVersionMismatch`]）。来自其他版本的已存储世界
    /// 必须显式迁移，绝不能静默重新生成 —— 参见
    /// [`crate::version`].
    pub fn verify_version(&self) -> Result<GeneratorVersion, GenError> {
        version::require_current(self.generator_version)
    }

    /// 主行星（如果存在）。
    #[must_use]
    pub fn primary_planet(&self) -> Option<&crate::layers::celestial::Planet> {
        self.celestial.primary_planet()
    }
}
