//! R2：`WorldOutput` 的溯源段，以及「改任一层 seed，下游必变」的判别力测试。
//!
//! # 为什么需要「种子链真接线」的判别测试
//!
//! 设计文档 §5.2 点明的第二个「只做一半」是：只加 `derive_*_seed` 函数、不改编排。那种形态
//! 「有 S0–S7 目录、下游完全不变」，公然违反 R2 出口。这里用三条互补的断言把它挡住：
//!
//! 1. **什么都不改 → 字节相同。** 同一份输入重复生成，`postcard` 编码逐字节相等。
//! 2. **只改某一层的派生结果 → 该层及其下游必变。** 同根种子、只把某一层换成新种子，
//!    `WorldOutput` 的字节必须变。
//! 3. **改下游层 → 上游层一个字节都不动。** 只改 S7 时 L0–L4 的编码必须与基准逐字节相等。
//!
//! 第 2、3 条只有在七层真的读 `ResolvedRecipe::layer_seeds` 时才成立：若某层仍拿根种子开流，
//! 改它自己那一层的派生结果对它毫无影响，断言立刻红。

mod common;

use common::{decode, encode, seed};
use world_domain::{
    Authority, DataClass, DatasetVersion, Provenance, ProvenanceError, Resolution, SeedFingerprint,
    SourceRef,
};
use world_gen::WorldOutput;
use world_gen::config::{Archetype, WorldRecipe};
use world_gen::provenance_section::{self, WorldProvenance};
use world_gen::seeds::{LayerSeeds, Scale};
use world_gen::types::{Layer, WorldGenInput};

fn input(archetype: Archetype, raw_seed: u64) -> WorldGenInput {
    let mut recipe = WorldRecipe::new(seed(raw_seed));
    recipe.archetype = archetype;
    WorldGenInput::new(recipe)
}

fn generate(archetype: Archetype, raw_seed: u64) -> WorldOutput {
    world_gen::generate(&input(archetype, raw_seed)).expect("默认配方总能生成世界")
}

fn generate_with_override(
    archetype: Archetype,
    raw_seed: u64,
    scale: Scale,
    override_seed: u64,
) -> WorldOutput {
    let request = input(archetype, raw_seed).with_seed_override(scale, seed(override_seed));
    world_gen::generate(&request).expect("换一层种子之后仍然能生成世界")
}

#[test]
fn every_layer_has_a_provenance_entry_in_pipeline_order() {
    let output = generate(Archetype::RealisticEarth, 7);
    let provenance = &output.provenance;
    assert!(provenance.is_complete(), "L0..L6 七条出处必须齐全且按顺序");
    assert_eq!(provenance.layers.len(), Layer::COUNT);
    for (entry, expected) in provenance.layers.iter().zip(Layer::ALL) {
        assert_eq!(entry.layer, expected);
        assert_eq!(
            entry.provenance.version(),
            provenance_section::PROVENANCE_SCHEMA,
            "层出处的版本号跟着 PROVENANCE_SCHEMA 走"
        );
        assert!(!entry.resolution.is_empty());
    }
    provenance.validate().expect("生成的溯源段必须自洽");
}

#[test]
fn classes_and_authorities_match_the_contract() {
    let output = generate(Archetype::HighFantasy, 5);
    let provenance = &output.provenance;

    for layer in [
        Layer::MetaPhysics,
        Layer::Celestial,
        Layer::Geology,
        Layer::Climate,
        Layer::Biosphere,
        Layer::Narrative,
    ] {
        let entry = provenance.layer(layer).expect("层出处齐全");
        assert_eq!(
            entry.provenance.class(),
            DataClass::Seeded,
            "{layer} 必须是 SEEDED"
        );
        assert_eq!(entry.provenance.authority(), Authority::Simulated);
        assert!(entry.provenance.seed().is_some(), "SEEDED 必须带种子指纹");
        assert!(entry.provenance.source().is_none(), "SEEDED 不带来源");
        assert!(
            entry.provenance.observed_on().is_none(),
            "SEEDED 不带观测日期"
        );
    }

    let civilization = provenance.layer(Layer::Civilization).expect("L5 出处");
    assert_eq!(civilization.provenance.class(), DataClass::Hybrid);
    assert_eq!(civilization.provenance.authority(), Authority::AuthorSet);
    assert!(
        civilization.provenance.source().is_some(),
        "HYBRID 必须有来源"
    );
    assert!(
        civilization.provenance.seed().is_some(),
        "HYBRID 必须有种子"
    );
}

#[test]
fn seed_chain_lists_all_eight_scales_with_their_paths() {
    let output = generate(Archetype::RealisticEarth, 1);
    let chain = &output.provenance.seed_chain;
    assert_eq!(chain.levels.len(), 8, "S0..S7 共八条");
    assert_eq!(chain.root, SeedFingerprint::from_u64(1));

    for (entry, scale) in chain.levels.iter().zip(Scale::ALL) {
        assert_eq!(entry.scale, scale);
        assert_eq!(
            entry.path,
            scale.level(),
            "{scale} 的派生路径必须是它自己的 level"
        );
    }

    // S4 与 S5 落在同一条链节点上：指纹相同是事实，不是笔误。
    let s4 = chain.level(Scale::S4).expect("S4");
    let s5 = chain.level(Scale::S5).expect("S5");
    assert_eq!(s4.seed, s5.seed);

    // 其余相邻层不得共用指纹（共享指纹意味着两条流实际是同一条）。
    for pair in chain.levels.windows(2) {
        let same_scale_node = matches!((pair[0].scale, pair[1].scale), (Scale::S4, Scale::S5));
        assert!(
            pair[0].seed != pair[1].seed || same_scale_node,
            "{} 与 {} 共用了种子指纹",
            pair[0].scale,
            pair[1].scale
        );
    }
}

#[test]
fn the_dataset_entry_names_the_content_pack() {
    let output = generate(Archetype::Custom, 3);
    let datasets = &output.provenance.datasets;
    let pack = &datasets[0];
    assert_eq!(
        pack.id,
        provenance_section::CONTENT_PACK_DATASET_ID,
        "数据集 id 必须能对回内容包"
    );
    assert_eq!(pack.version, output.dataset_version.get());
    assert_eq!(pack.provenance.class(), DataClass::Real);
    assert_eq!(pack.provenance.authority(), Authority::AuthorSet);
    assert!(pack.provenance.source().is_some());
}

/// R7b：S0–S2 的三条数据集出处，类别与权威逐条不同，且各自带的种子来自自己那一层。
#[test]
fn the_cosmos_datasets_carry_the_right_class_and_seed() {
    let output = generate(Archetype::RealisticEarth, 3);
    let datasets = &output.provenance.datasets;
    assert_eq!(
        datasets.len(),
        4,
        "内容包 + S0/S1/S2 三条，共四条非层数据源"
    );

    let find = |id: &str| {
        datasets
            .iter()
            .find(|entry| entry.id == id)
            .unwrap_or_else(|| panic!("数据集 {id} 缺失"))
    };

    let cosmology = find(provenance_section::COSMOLOGY_DATASET_ID);
    assert_eq!(
        cosmology.provenance.class(),
        DataClass::Hybrid,
        "常数是实测、\\(t, z, T)\\ 是程序化补值，整段只能算 HYBRID"
    );
    assert_eq!(cosmology.provenance.authority(), Authority::Measured);
    assert!(cosmology.provenance.source().is_some());

    for id in [
        provenance_section::LARGE_SCALE_DATASET_ID,
        provenance_section::GALAXY_CATALOG_DATASET_ID,
    ] {
        let entry = find(id);
        assert_eq!(entry.provenance.class(), DataClass::Seeded);
        assert_eq!(entry.provenance.authority(), Authority::Simulated);
        assert!(
            entry.provenance.source().is_none(),
            "S1/S2 找不到可对标的真实参照，所以没有 source"
        );
    }

    // 三条各自带的指纹必须等于种子链上自己那一层的指纹。
    let chain = &output.provenance.seed_chain;
    for (id, scale) in [
        (provenance_section::COSMOLOGY_DATASET_ID, Scale::S0),
        (provenance_section::LARGE_SCALE_DATASET_ID, Scale::S1),
        (provenance_section::GALAXY_CATALOG_DATASET_ID, Scale::S2),
    ] {
        let entry = find(id);
        let level = chain
            .level(scale)
            .unwrap_or_else(|| panic!("种子链缺少 {scale}"));
        assert_eq!(
            entry.provenance.seed().expect("每条都带种子"),
            level.seed,
            "{id} 记的种子必须等于种子链上 {scale} 的指纹"
        );
    }
    output
        .provenance
        .validate()
        .expect("四条数据集出处都必须自洽");
}

#[test]
fn missing_seed_or_missing_source_is_refused_at_construction() {
    let resolution = Resolution::new("planet").expect("合法分辨率");
    let fingerprint = SeedFingerprint::from_u64(7);
    let source = SourceRef::new("content_pack").expect("合法来源");

    // 空分辨率 → 拒绝。
    assert!(Resolution::new("   ").is_err());
    // 空来源 → 拒绝。
    assert!(SourceRef::new("").is_err());
    // 版本 0 → 拒绝。
    assert!(matches!(
        Provenance::seeded(fingerprint, resolution.clone(), 0),
        Err(ProvenanceError::ZeroVersion)
    ));
    // SEEDED 配 Measured 权威 → 拒绝（SEEDED 只能是 Simulated/Procedural）。
    assert!(matches!(
        Provenance::seeded_with(fingerprint, Authority::Measured, resolution.clone(), 1),
        Err(ProvenanceError::AuthorityClassMismatch { .. })
    ));
    // HYBRID 两样都要：给齐就通过。
    assert!(
        Provenance::hybrid(
            source,
            fingerprint,
            Authority::AuthorSet,
            resolution,
            1,
            None
        )
        .is_ok()
    );
}

#[test]
fn constructing_a_provenance_section_is_deterministic() {
    let seeds = LayerSeeds::from_root(seed(99));
    let first =
        WorldProvenance::build(&seeds, "content_pack", DatasetVersion::new(3)).expect("构造");
    let second =
        WorldProvenance::build(&seeds, "content_pack", DatasetVersion::new(3)).expect("构造");
    assert_eq!(first, second);
    assert!(first.is_complete());
    assert_eq!(first.schema, provenance_section::PROVENANCE_SCHEMA);
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let first = generate(Archetype::RealisticEarth, 7);
    let second = generate(Archetype::RealisticEarth, 7);
    assert_eq!(encode(&first), encode(&second), "同输入同字节");
    assert_eq!(first.provenance, second.provenance);
    let round: WorldOutput = decode(&encode(&first));
    assert_eq!(round, first, "编码是真的往返，不是空字节");
}

#[test]
fn changing_one_layers_seed_changes_the_output() {
    // 这是 R2 的出口判据：同根种子、只改某一层的派生结果，下游必变。
    let base = generate(Archetype::RealisticEarth, 7);
    let base_bytes = encode(&base);

    for scale in Scale::ALL {
        let changed = generate_with_override(Archetype::RealisticEarth, 7, scale, 424_242);
        assert_ne!(
            encode(&changed),
            base_bytes,
            "改 {scale} 的派生种子之后，WorldOutput 的字节必须变"
        );
        assert_ne!(
            changed.provenance, base.provenance,
            "改 {scale} 之后溯源段里的种子链必须跟着变"
        );
        assert_eq!(
            changed
                .provenance
                .seed_chain
                .level(scale)
                .map(|entry| entry.seed),
            Some(SeedFingerprint::from_u64(424_242)),
            "{scale} 的指纹必须就是被改写的那一个"
        );
    }
}

#[test]
fn changing_a_downstream_seed_leaves_the_upstream_layers_untouched() {
    // 反过来证明改写是「层内」的：改 S7 不该动 L0..L4 的任何一个字节。
    let base = generate(Archetype::HighFantasy, 11);
    let changed = generate_with_override(Archetype::HighFantasy, 11, Scale::S7, 909_090);

    assert_eq!(
        encode(&base.meta_physics),
        encode(&changed.meta_physics),
        "L0 不该变"
    );
    assert_eq!(
        encode(&base.celestial),
        encode(&changed.celestial),
        "L1 不该变"
    );
    assert_eq!(encode(&base.geology), encode(&changed.geology), "L2 不该变");
    assert_eq!(encode(&base.climate), encode(&changed.climate), "L3 不该变");
    assert_eq!(
        encode(&base.biosphere),
        encode(&changed.biosphere),
        "L4 不该变"
    );
    assert_ne!(
        encode(&base),
        encode(&changed),
        "但整份输出必须变（L5 读 S7）"
    );
}

#[test]
fn change_propagation_follows_the_chain_order() {
    // 改上游必须连带改下游：改 S0 时 S1..S7 的指纹全都要换。
    let base = LayerSeeds::from_root(seed(7));
    let changed = base
        .with_level_override(Scale::S0, seed(424_242))
        .expect("覆盖成功");
    assert_eq!(changed.cosmos, seed(424_242));
    assert_ne!(changed.large_scale, base.large_scale);
    assert_ne!(changed.galaxy, base.galaxy);
    assert_ne!(changed.star, base.star);
    assert_ne!(changed.planet, base.planet);
    assert_ne!(changed.region, base.region);
    assert_ne!(changed.civilization, base.civilization);
    assert_eq!(changed.root, base.root, "覆盖不改变根种子");

    // 改末端只影响它自己。
    let tail = base
        .with_level_override(Scale::S7, seed(909_090))
        .expect("覆盖成功");
    assert_eq!(tail.civilization, seed(909_090));
    assert_eq!(tail.region, base.region);
    assert_eq!(tail.planet, base.planet);
}
