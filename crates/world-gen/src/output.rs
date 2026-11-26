//! The world: the single value [`crate::pipeline::generate`] returns.
//!
//! # Why this file only *references* layer structs
//!
//! Every layer owns its payload type ([`crate::layers::meta::MetaPhysics`],
//! [`crate::layers::celestial::CelestialSystem`], ...). `WorldOutput` stores them by
//! field, so an L2..L6 implementer who adds a field to *their* struct does not
//! touch this file at all. The only things that live here are the fields that
//! belong to no layer: the generator version, the seed, the world name and the
//! cross-layer feedback.
//!
//! # Encoding order
//!
//! The field order below is the `postcard` layout, and `postcard` is not
//! self-describing: reordering fields silently changes the bytes of every stored
//! world. Append new fields at the end, and bump
//! [`crate::version::CURRENT_GENERATOR_VERSION`] when the world's content changes.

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

/// A fully generated world.
///
/// Field order is the encoding order: append, never reorder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldOutput {
    /// The generator version that produced this world. Compare with
    /// [`crate::version::CURRENT_GENERATOR_VERSION`]; see [`Self::verify_version`].
    pub generator_version: GeneratorVersion,
    /// The seed this world was generated from.
    pub seed: WorldSeed,
    /// The world's name.
    pub name: String,
    /// Version of the content data pack (`assets/content`) this world was generated
    /// from.
    ///
    /// A world is only reproducible together with the dataset it was generated
    /// from: the same seed against dataset 2 is a different world. This is a
    /// distinct version from [`Self::generator_version`] on purpose
    /// (`docs/02-directory-rules.md` §8), and it is recorded here so a stored world
    /// can refuse to be compared against one built from other content.
    pub dataset_version: DatasetVersion,
    /// L0.
    pub meta_physics: MetaPhysics,
    /// L1.
    pub celestial: CelestialSystem,
    /// L2.
    pub geology: Geology,
    /// L3.
    pub climate: Climate,
    /// L4. Also the source of truth for
    /// [`crate::layers::celestial::Planet::life_exists`].
    pub biosphere: Biosphere,
    /// L5.
    pub civilization: Civilization,
    /// L6.
    pub narrative: Narrative,
    /// The cross-layer couplings observed while generating.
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
    /// Checks that this world was produced by the generator version this build
    /// implements.
    ///
    /// # Errors
    ///
    /// [`GenError::GeneratorVersionMismatch`]. A stored world from another version
    /// must be migrated explicitly, never regenerated silently — see
    /// [`crate::version`].
    pub fn verify_version(&self) -> Result<GeneratorVersion, GenError> {
        version::require_current(self.generator_version)
    }

    /// The primary planet, if any.
    #[must_use]
    pub fn primary_planet(&self) -> Option<&crate::layers::celestial::Planet> {
        self.celestial.primary_planet()
    }
}
