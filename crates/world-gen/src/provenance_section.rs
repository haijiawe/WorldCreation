//! 生成物的溯源段：把「这个世界的每个数从哪来」写进产物本身
//! （`docs/13` §5.2、`docs/14` §R2、`jobs/r2-seed-chain/design.md` §3）。
//!
//! # 粒度：逐层、逐数据集，不逐值
//!
//! `docs/09` OPEN-36 定为逐层/逐数据集：一份世界只记七条层出处与若干条数据集出处，不为每个
//! Q20 数记一条。逐值出处留给 REAL 校准表，那是 R5 参数包冻结之后的事。
//!
//! # 为什么这一段必须和种子链一起上线
//!
//! 只加本段而不把七层的随机流挂到各自的层种子上，会得到一份**假审计**：段里写着「L0 用的种子是
//! X」，而 L0 实际拿的是根种子。`Provenance::validate` 只检查「有没有种子」，查不出「这个种子
//! 有没有真的被用」。所以本段直接由 [`crate::seeds::LayerSeeds`] 填充，而七层读的是同一份
//! `LayerSeeds`，两者不可能各说各话。
//!
//! # 这一段不进快照
//!
//! `WorldProvenance` 只挂在 [`crate::WorldOutput`] 上，不进 `WorldState`，因此 `SchemaVersion`
//! 不变（`docs/14:192`）。代价是快照里查不到出处，要等 R5 的参数包冻结。连带后果是
//! `WorldOutput` 的字节变了、`world_id` 跟着变、`state_hash` 也变；那是内容摘要派生的必然结果，
//! 不是布局变化。

use serde::{Deserialize, Serialize};
use world_domain::{
    Authority, DataClass, DatasetVersion, Provenance, ProvenanceError, Resolution, SeedFingerprint,
    SourceRef,
};

use crate::seeds::{LayerSeeds, Scale};
use crate::types::Layer;

/// 本结构自身的版本，从 1 起；改结构时 +1。
///
/// * `1` — R2：七条层出处 + 内容包一条数据集出处。
/// * `2` — R7b：追加 S0–S2 的三条数据集出处（`cosmology` / `large_scale` /
///   `galaxy_catalog`）。只影响 `WorldOutput` 的字节，不影响 `SchemaVersion`（同本文件顶部
///   「这一段不进快照」的理由）。
pub const PROVENANCE_SCHEMA: u16 = 2;

/// 内容包在数据集清单里的稳定 id。
pub const CONTENT_PACK_DATASET_ID: &str = "content_pack";

/// S0 宇宙背景在数据集清单里的稳定 id。
pub const COSMOLOGY_DATASET_ID: &str = "cosmology";

/// S1 大尺度结构在数据集清单里的稳定 id。
pub const LARGE_SCALE_DATASET_ID: &str = "large_scale";

/// S2 星系目录在数据集清单里的稳定 id。
pub const GALAXY_CATALOG_DATASET_ID: &str = "galaxy_catalog";

/// S0 的三个实测常数登记在案的那份来源（Planck 2018 VI + NASA FIRAS）。
///
/// 写成一条可追溯的引用而不是三条：三个常数出自同一份摘要（T₀ 出自 NASA FIRAS 页面），
/// 拆成三条只会让「它们是不是同一批实测」变得不可读。
pub const COSMOLOGY_SOURCE: &str =
    "Planck 2018 VI (arXiv:1807.06209) + NASA FIRAS (2.725 +/- 0.002 K)";

/// 一条层出处：哪一层、按什么出处产出、落在什么分辨率上。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerProvenance {
    /// 这一条属于哪一层（L0..L6，[`Layer`] 的顺序）。
    pub layer: Layer,
    /// 该层的出处：类别、权威、来源、种子、分辨率、版本。
    pub provenance: Provenance,
    /// 该层产物在语义上的粒度（`planet` / `climate_zone` / `species` 等）。
    ///
    /// 存字符串而不是枚举：粒度是给人看的审计信息，不同层天然不同，强塞一个闭集会在新增层时
    /// 逼着改 schema。
    ///
    /// 用 `String` 而不是 `&'static str`：后者无法实现 `Deserialize`（解码出的 borrow 活不过
    /// 输入缓冲），而本类型必须能从存储的 `WorldOutput` 读回来。
    pub resolution: String,
}

/// 一条非层数据源的出处（内容包、规则集、校准表）。
///
/// [`crate::WorldOutput::dataset_version`] 只记了版本号没记它是谁；这一段让「这一版世界出自哪份
/// 包」在生成物里自洽，不必再让 materialise 补。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetProvenance {
    /// 数据集稳定 id（见 [`CONTENT_PACK_DATASET_ID`]）。
    pub id: String,
    /// 该数据集的出处。
    pub provenance: Provenance,
    /// 数据集自身的版本（内容包 `dataset_version`）。
    pub version: u32,
}

/// 种子链上的一层：哪个尺度、实际用的种子指纹、派生路径上的 level 常量。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelSeed {
    /// 尺度 S0..S7。
    pub scale: Scale,
    /// 本层实际使用的种子指纹。
    pub seed: SeedFingerprint,
    /// 本层在派生路径上用的 level 常量（见 [`crate::seeds`] 的 `*_LEVEL` 常量）。
    pub path: u8,
}

/// 从根种子到 S7 的整条种子链。
///
/// 这是「改任一层 seed，下游必变」的可审计形态：审计者拿 `root` 与每条 `path` 就能用
/// [`crate::seeds`] 的派生函数重算出每一层，与 `levels` 里记的指纹逐条比对。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedChain {
    /// 根世界种子的 256 位指纹（当前由 64 位种子的兼容路径得到）。
    pub root: SeedFingerprint,
    /// 按 S0 → S7 顺序的八条记录。
    pub levels: Vec<LevelSeed>,
}

impl SeedChain {
    /// 从本次生成实际使用的层种子构造。
    #[must_use]
    pub fn from_layer_seeds(seeds: &LayerSeeds) -> Self {
        Self {
            root: SeedFingerprint::from_u64(seeds.root.get()),
            levels: seeds
                .levels()
                .into_iter()
                .map(|(scale, seed)| LevelSeed {
                    scale,
                    seed: SeedFingerprint::from_u64(seed.get()),
                    path: scale.level(),
                })
                .collect(),
        }
    }

    /// 取某个尺度的记录。
    #[must_use]
    pub fn level(&self, scale: Scale) -> Option<&LevelSeed> {
        self.levels.iter().find(|entry| entry.scale == scale)
    }
}

/// 一整份生成物的溯源段。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldProvenance {
    /// 本段自身的结构版本（[`PROVENANCE_SCHEMA`]）。
    pub schema: u16,
    /// 七条层出处，按 [`Layer::ALL`] 顺序，长度固定为 7。
    pub layers: Vec<LayerProvenance>,
    /// 非层数据源的出处。
    pub datasets: Vec<DatasetProvenance>,
    /// 本次生成实际使用的种子链。
    pub seed_chain: SeedChain,
}

impl WorldProvenance {
    /// 为一次生成构造溯源段。
    ///
    /// # 逐层的类别与权威（这就是要填的那张表）
    ///
    /// | 层 | 类别 | 权威 | 来源 | 种子 | 分辨率 |
    /// |---|---|---|---|---|---|
    /// | L0 | SEEDED | Simulated | 无 | S0 | `universe` |
    /// | L1 | SEEDED | Simulated | 无 | S3 | `star_system` |
    /// | L2 | SEEDED | Simulated | 无 | S4 | `planet` |
    /// | L3 | SEEDED | Simulated | 无 | S4 | `climate_zone` |
    /// | L4 | SEEDED | Simulated | 无 | S4 | `species` |
    /// | L5 | HYBRID | AuthorSet | 内容包 | S7 | `settlement` |
    /// | L6 | SEEDED | Simulated | 无 | S7 | `event` |
    ///
    /// L5 判 HYBRID 而不是 SEEDED：文明名直接由内容包的 `FactionName` 音节拼出，落进输出的字符串
    /// 是作者数据，符合 `provenance.rs` 对 HYBRID「真实骨架 + 程序化补值」的定义。L4 的物种模板
    /// 虽然也来自内容包，但模板本身没有落进 `WorldOutput`（只有 id 与计数），所以仍是 SEEDED。
    ///
    /// # Errors
    ///
    /// [`ProvenanceError`]：某条出处不满足跨字段规则时返回。正常输入下不会发生——分辨率与版本
    /// 都是常量、内容包 id 非空，所以返回错误只可能是构造被改坏了。
    pub fn build(
        seeds: &LayerSeeds,
        pack_id: &str,
        pack_version: DatasetVersion,
    ) -> Result<Self, ProvenanceError> {
        let source = SourceRef::new(pack_id)?;
        let version = PROVENANCE_SCHEMA;

        let mut layers = Vec::with_capacity(Layer::COUNT);
        for layer in Layer::ALL {
            let (seed, resolution) = match layer {
                Layer::MetaPhysics => (seeds.cosmos, "universe"),
                Layer::Celestial => (seeds.star, "star_system"),
                Layer::Geology => (seeds.planet, "planet"),
                Layer::Climate => (seeds.planet, "climate_zone"),
                Layer::Biosphere => (seeds.planet, "species"),
                Layer::Civilization => (seeds.civilization, "settlement"),
                Layer::Narrative => (seeds.civilization, "event"),
            };
            let fingerprint = SeedFingerprint::from_u64(seed.get());
            let resolution_text = Resolution::new(resolution)?;
            let provenance = if layer == Layer::Civilization {
                Provenance::hybrid(
                    source.clone(),
                    fingerprint,
                    Authority::AuthorSet,
                    resolution_text,
                    version,
                    None,
                )?
            } else {
                Provenance::seeded(fingerprint, resolution_text, version)?
            };
            layers.push(LayerProvenance {
                layer,
                provenance,
                resolution: resolution.to_owned(),
            });
        }

        let mut datasets = vec![DatasetProvenance {
            id: CONTENT_PACK_DATASET_ID.to_owned(),
            provenance: Provenance::author_set(source, Resolution::new("dataset")?, version)?,
            version: pack_version.get(),
        }];

        // S0–S2 的三条出处（R7b）。三条都不是层：`Scale` 有八个值而 `Layer` 只有七个，
        // S0–S2 在层表里无处安放（见 `seeds.rs` 的 `Scale` 文档），所以它们落在数据集这一段。
        //
        // 类别与权威逐条不同，这是本批唯一能拿到 REAL 的地方，也正好是最容易写过头的两处：
        //
        // * `cosmology`：HYBRID。骨架是实测常数（H₀ / Ω_m / T₀，`Authority::Measured`），
        //   但落进目录的 `(t, z, T)` 是由种子在锚点表上取一格得来的**程序化补值**。常数是实测
        //   不等于整段是 REAL（`AGENTS.md` §3.1 的 HYBRID 定义就是为这种情形写的）。
        // * `large_scale`：SEEDED。**没有 source**，因为找不到可对标的真实参照——空间成团性
        //   来自引力演化，不做 N 体就没有参照。`Provenance::validate` 的 Seeded 分支不要求
        //   source，所以这条**能过校验**；但在 S1 上「能过校验」恰好什么都证明不了。
        // * `galaxy_catalog`：SEEDED。同上：质量函数形状有文献可引，本批没取到一手原文，
        //   数量 128 是本仓选择，`Authority::Simulated` + 无 source。
        let cosmology_seed = SeedFingerprint::from_u64(seeds.cosmos.get());
        let large_scale_seed = SeedFingerprint::from_u64(seeds.large_scale.get());
        let galaxy_seed = SeedFingerprint::from_u64(seeds.galaxy.get());
        let measured = SourceRef::new(COSMOLOGY_SOURCE)?;
        datasets.push(DatasetProvenance {
            id: COSMOLOGY_DATASET_ID.to_owned(),
            provenance: Provenance::hybrid(
                measured,
                cosmology_seed,
                Authority::Measured,
                Resolution::new("cosmic_time_anchor_1.15x")?,
                version,
                None,
            )?,
            version: u32::from(version),
        });
        datasets.push(DatasetProvenance {
            id: LARGE_SCALE_DATASET_ID.to_owned(),
            provenance: Provenance::seeded_with(
                large_scale_seed,
                Authority::Simulated,
                Resolution::new("100 Mpc box, 1 Mpc grid")?,
                version,
            )?,
            version: u32::from(version),
        });
        datasets.push(DatasetProvenance {
            id: GALAXY_CATALOG_DATASET_ID.to_owned(),
            provenance: Provenance::seeded_with(
                galaxy_seed,
                Authority::Simulated,
                Resolution::new("galaxy")?,
                version,
            )?,
            version: u32::from(version),
        });

        Ok(Self {
            schema: PROVENANCE_SCHEMA,
            layers,
            datasets,
            seed_chain: SeedChain::from_layer_seeds(seeds),
        })
    }

    /// 取某一层的出处。
    #[must_use]
    pub fn layer(&self, layer: Layer) -> Option<&LayerProvenance> {
        self.layers.iter().find(|entry| entry.layer == layer)
    }

    /// 七条层出处是否齐全且按 [`Layer::ALL`] 顺序排列。
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.layers.len() == Layer::COUNT
            && self
                .layers
                .iter()
                .zip(Layer::ALL)
                .all(|(entry, expected)| entry.layer == expected)
    }

    /// 某层出处记录的数据类别（便于测试与审计断言）。
    #[must_use]
    pub fn class_of(&self, layer: Layer) -> Option<DataClass> {
        self.layer(layer).map(|entry| entry.provenance.class())
    }

    /// 逐条校验层出处与数据集出处的跨字段规则。
    ///
    /// # Errors
    ///
    /// [`ProvenanceError`] 来自某一条出处的校验。
    pub fn validate(&self) -> Result<(), ProvenanceError> {
        for entry in &self.layers {
            entry.provenance.validate()?;
        }
        for entry in &self.datasets {
            entry.provenance.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WorldSeed;

    fn seeds() -> LayerSeeds {
        LayerSeeds::from_root(WorldSeed::new(7).expect("8 is non-zero"))
    }

    #[test]
    fn every_layer_has_one_entry_in_pipeline_order() {
        let provenance =
            WorldProvenance::build(&seeds(), CONTENT_PACK_DATASET_ID, DatasetVersion::new(3))
                .expect("常量输入总能构造溯源段");
        assert!(provenance.is_complete());
        assert_eq!(provenance.layers.len(), Layer::COUNT);
        assert_eq!(provenance.seed_chain.levels.len(), Scale::ALL.len());
    }
}
