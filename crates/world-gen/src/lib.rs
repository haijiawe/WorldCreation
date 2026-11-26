//! `world-gen` —— 确定性的分层世界生成。
//!
//! 本 crate 实现 JOB-0003（`jobs/JOB-0003-world-generation/contract.md`）：一个纯函数
//! [`generate`]，通过**按固定顺序执行 L0 → L6** 各层，把 [`WorldRecipe`] 变成
//! [`WorldOutput`]。
//!
//! ```text
//! L0 meta-physics   -> L1 celestial -> L2 geology -> L3 climate
//!    -> L4 biosphere -> (backfill life_exists on L1) -> L5 civilization
//!    -> L6 narrative -> cross-layer feedback
//! ```
//!
//! # 契约性质（全部有测试覆盖）
//!
//! 1. **要么全有，要么全无。** 任何一层返回 [`GenError`]，[`generate`] 就返回该错误，而不是
//!    一个半成品世界：不存在任何交回缺层世界的 API。另一种结局只有一份完整的
//!    [`WorldOutput`]。
//! 2. **同样输入，同样字节。** 结果是 `(world_seed, recipe)` 与本 crate 版本的纯函数：两次
//!    运行编码出相同的 `postcard` 字节。所有随机性都来自 [`world_rng`]，其 key 由世界种子与
//!    每层固定的 `(system_id, entity_id, purpose)` 三元组派生，从不来自依赖调用顺序的全局
//!    流。
//! 3. **没有静默重生成。** [`GeneratorVersion`] 会盖进每一份输出。若调用方交来一个我们并未
//!    实现的期望版本，它会得到 [`GenError::GeneratorVersionMismatch`]，而不是一个重新计算
//!    出来的世界（`docs/05-domain-runtime-contracts.md` §2.2）。
//! 4. **在边界处量化一次。** 各层用 `f64` 计算，并通过 [`world_math::quantise`] 一次性量化
//!    进 [`Fixed`]（Q20）字段。因此权威状态里永远不会出现 `NaN`、`±∞` 或 epsilon 比较
//!    （`docs/05` §2.3）。
//! 5. **L1/L4 回填是推导出来的，不是断言出来的。** 主行星上的 `life_exists` 由流水线在 L4
//!    成功之后依据 L4 的物种表写入（记录的缺陷见
//!    `packages/fate-core/src/world/virtual/VirtualWorldEngine.ts:288-293`）。
//!
//! # 层的归属与扩展点
//!
//! 每一层的数据类型住在 [`layers`] 下它自己的模块里，而 [`WorldOutput`] 只是*引用*它们。
//! 因此 L2..L6 的实现者可以在自己的结构体里加字段，而不必碰 `output.rs`、`pipeline.rs` 或
//! 别人的模块。
//!
//! 七个层模块分别是：
//!
//! | layer | module | 本 crate 中的状态 |
//! |---|---|---|
//! | L0 meta-physics | [`layers::meta`] | 已实现（JOB-0003） |
//! | L1 celestial | [`layers::celestial`] | 已实现（JOB-0003） |
//! | L2 geology | [`layers::geology`] | 已实现（JOB-0003） |
//! | L3 climate | [`layers::climate`] | 已实现（JOB-0003） |
//! | L4 biosphere | [`layers::biosphere`] | 已实现（JOB-0003） |
//! | L5 civilization | [`layers::civilization`] | 已实现（JOB-0003） |
//! | L6 narrative | [`layers::narrative`] | 已实现（JOB-0003） |
//!
//! 名字不是作者撰写的内文：[`naming::NameResolver`] 依据内容包的音节清单与每种原型的模式表
//! 推导它们，用的是与各层相同的带 key 随机数（`docs/05-domain-runtime-contracts.md` §5.3）。
//!
//! # 依赖
//!
//! 只有 `world-domain`、`world-rng`、`world-math` 与 `world-content`（依
//! `docs/dependency-rules.json` 中的 `world-gen` 规则），外加 `serde` 与 `thiserror`。
//! 这里没有任何东西读时钟、环境、文件或网络，因此结果不可能取决于机器。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod catalog;
pub mod config;
pub mod content;
pub mod error;
pub mod hexagram;
pub mod layers;
pub mod naming;
pub mod output;
pub mod pipeline;
pub mod provenance_section;
pub mod seeds;
pub mod types;
pub mod universe;
pub mod version;

pub use catalog::{
    CATALOG_SCHEMA, CMB_TODAY_MILLI_KELVIN, CMB_TODAY_TOLERANCE_MILLI_KELVIN, COSMIC_TIME_ANCHORS,
    CosmicBackground, CosmicEpoch, CosmicTimeAnchor, CosmosCatalog, GALAXY_COUNT, GalaxyCatalog,
    GalaxyEntry, GalaxyMorphology, HALO_COUNT, HALO_MASS_QUANTILES, HALO_MASS_WEIGHT_TOTAL,
    HUBBLE_CONSTANT_KM_S_MPC_MILLI, HUBBLE_CONSTANT_TOLERANCE_MILLI, HaloGroup, HaloProxy,
    LARGE_SCALE_BOX_MPC, LargeScaleStructure, MAX_REDSHIFT_MICRO, MassQuantile, OMEGA_LAMBDA_MICRO,
    OMEGA_MATTER_MICRO, OMEGA_MATTER_TOLERANCE_MICRO, StarFormationRate, cmb_milli_kelvin,
    redshift_at_age_kyr,
};
pub use config::{Archetype, ArchetypePreset, ResolvedRecipe, WorldRecipe, WorldSeed};
pub use content::ResolvedContent;
pub use error::{ConfigError, GenError};
pub use layers::planet;
pub use layers::planet::{PlanetClass, PlanetLod, PlanetRecord, PlanetSummary};
pub use naming::{CHANNELS, NameResolver, NamingError, SyllableShape};
pub use output::WorldOutput;
pub use pipeline::{backfill_life_exists, derive_cross_layer_feedback, generate};
pub use provenance_section::{
    CONTENT_PACK_DATASET_ID, DatasetProvenance, LayerProvenance, LevelSeed, PROVENANCE_SCHEMA,
    SeedChain, WorldProvenance,
};
pub use seeds::{
    LayerSeeds, Scale, derive_child_seed, derive_civilization_seed, derive_cosmos_seed,
    derive_galaxy_seed, derive_large_scale_seed, derive_planet_seed, derive_planet_seed_at,
    derive_planet_seed_from_world, derive_planet_seeds, derive_region_seed, derive_star_seed,
    derive_star_seeds, derive_universe_seed, derive_universe_seeds, seed_entity,
};
pub use types::{CrossLayerFeedback, FeedbackEdge, FeedbackKind, Fixed, Layer, WorldGenInput};
pub use universe::{
    DEFAULT_PLANETS_PER_SYSTEM, DEFAULT_UNIVERSE_SYSTEMS, FOCUS_ORBIT_INDEX, FOCUS_SYSTEM_INDEX,
    MAX_PLANETS_PER_SYSTEM, MAX_UNIVERSE_SYSTEMS, REDUCED_REACH_SYSTEMS, SpectralClass, StarRecord,
    StarSystem, Universe, UniverseSeed, UniverseShape, lod_for, world_seed_of_single_star,
};
pub use version::{CURRENT_GENERATOR_VERSION, GeneratorVersion};
