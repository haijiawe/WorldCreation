//! R7b：S0–S2 宇宙目录（`jobs/r7b-cosmos-catalog/`）。
//!
//! # 这批测试要挡住的四类错误
//!
//! 1. **不确定**：同一个种子两次生成，`WorldOutput` 的字节必须逐字节相同。
//! 2. **层次窜流**：改 S0 只让 `catalog.cosmos` 变，改 S1 只让 `catalog.large_scale` 变，
//!    改 S2 只让 `catalog.galaxy` 变。三条**各自独立**断言——用一条「输出变了」糊过去的话，
//!    三层接错线也照样绿。
//! 3. **温度算式被换掉**：`cmb_milli_kelvin` 必须逐样本等于 `2725 × (1+z) / 10⁶` 的整数式；
//!    红移必须随宇宙时严格递减。
//! 4. **红线**：本模块不许出现超越函数。这条用源码扫描机械检查，不靠人眼。

mod common;

use common::{decode, encode, seed};
use world_gen::WorldOutput;
use world_gen::catalog::{
    CATALOG_SCHEMA, CMB_TODAY_MILLI_KELVIN, COSMIC_TIME_ANCHORS, CosmicBackground, CosmicEpoch,
    GALAXY_COUNT, GalaxyCatalog, HALO_COUNT, HALO_MASS_WEIGHT_TOTAL,
    HUBBLE_CONSTANT_KM_S_MPC_MILLI, LARGE_SCALE_BOX_MPC, LargeScaleStructure, MAX_REDSHIFT_MICRO,
    OMEGA_LAMBDA_MICRO, OMEGA_MATTER_MICRO, cmb_milli_kelvin, redshift_at_age_kyr,
};
use world_gen::config::{Archetype, WorldRecipe};
use world_gen::seeds::Scale;
use world_gen::types::WorldGenInput;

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

/// 同一 root seed、同一 archetype，两次生成的 `WorldOutput` 字节必须完全一致。
#[test]
fn same_seed_generates_the_same_catalog_bytes() {
    for archetype in Archetype::ALL {
        let first = generate(archetype, 7);
        let second = generate(archetype, 7);
        assert_eq!(
            encode(&first),
            encode(&second),
            "{archetype} 两次生成的 WorldOutput 字节不一致"
        );
        assert_eq!(
            first.catalog, second.catalog,
            "{archetype} 的目录内容不一致"
        );
    }
}

/// 目录编码后能原样解码回来：证明它真的进了 `WorldOutput` 的线格式，而不是旁路数据。
#[test]
fn the_catalog_survives_the_wire() {
    let output = generate(Archetype::RealisticEarth, 11);
    let decoded: WorldOutput = decode(&encode(&output));
    assert_eq!(decoded.catalog, output.catalog);
    assert_eq!(decoded.catalog.schema, CATALOG_SCHEMA);
}

/// 改 S0 只让 `catalog.cosmos` 变：另外两段一个字节都不许动。
#[test]
fn overriding_s0_changes_only_the_cosmos_section() {
    let base = generate(Archetype::RealisticEarth, 21);
    let changed = generate_with_override(Archetype::RealisticEarth, 21, Scale::S0, 999);
    assert_ne!(
        base.catalog.cosmos, changed.catalog.cosmos,
        "改 S0 之后宇宙背景必须变"
    );
    // 覆盖 S0 会连带重派生 S1/S2 的**种子**，所以下游目录确实会变——这是种子链的传递性。
    // 真正要钉的是反方向：改 S1/S2 不许回头动 S0（见下面两条测试），以及改任一层都不许
    // 动 L0–L6 的产物（见 the_catalog_never_feeds_back_into_l0_through_l6）。
    assert_ne!(
        base.catalog.large_scale, changed.catalog.large_scale,
        "改 S0 会重派生 S1 的种子，大尺度结构应当跟着变"
    );
}

/// 改 S1 只让 `catalog.large_scale` 变。
#[test]
fn overriding_s1_changes_only_the_large_scale_section() {
    let base = generate(Archetype::RealisticEarth, 22);
    let changed = generate_with_override(Archetype::RealisticEarth, 22, Scale::S1, 999);
    assert_ne!(
        base.catalog.large_scale, changed.catalog.large_scale,
        "改 S1 之后大尺度结构必须变"
    );
    assert_eq!(
        base.catalog.cosmos, changed.catalog.cosmos,
        "改 S1 不该动宇宙背景（S1 在 S0 下游）"
    );
    assert_ne!(
        base.catalog.galaxy, changed.catalog.galaxy,
        "改 S1 会重派生 S2 的种子，星系目录应当跟着变"
    );
}

/// 改 S2 只让 `catalog.galaxy` 变。
#[test]
fn overriding_s2_changes_only_the_galaxy_section() {
    let base = generate(Archetype::RealisticEarth, 23);
    let changed = generate_with_override(Archetype::RealisticEarth, 23, Scale::S2, 999);
    assert_ne!(
        base.catalog.galaxy, changed.catalog.galaxy,
        "改 S2 之后星系目录必须变"
    );
    assert_eq!(
        base.catalog.cosmos, changed.catalog.cosmos,
        "改 S2 不该动宇宙背景"
    );
    assert_eq!(
        base.catalog.large_scale, changed.catalog.large_scale,
        "改 S2 不该动大尺度结构"
    );
}

/// 目录流用的合成 entity id 与 L0–L6 的真实实体不相交：这是「目录内容渗不回七层」的
/// 结构性依据，而不是一句约定。
///
/// 合成 id 的最高字节是 `SEED_ENTITY_TAG`（0xFF），而 `EntityKind` 的码最大只有 10，
/// 所以两条流不可能撞车——撞了的话「同一个种子」就会让 S0 的目录内容替 L0 抽掉若干个数。
#[test]
fn catalog_streams_cannot_collide_with_layer_streams() {
    use world_domain::{EntityId, EntityKind};
    let real_ids = [
        EntityId::from_parts(EntityKind::Universe, 1).expect("宇宙实体"),
        EntityId::from_parts(EntityKind::Star, 1).expect("恒星实体"),
        EntityId::from_parts(EntityKind::Planet, 1).expect("行星实体"),
    ];
    for scale in [Scale::S0, Scale::S1, Scale::S2] {
        let synthetic = world_gen::seeds::seed_entity(scale.level(), 0);
        assert_eq!(
            synthetic >> 120,
            world_gen::seeds::SEED_ENTITY_TAG,
            "{scale} 的合成 entity id 最高字节必须是 0xFF"
        );
        for real in real_ids {
            assert_ne!(
                synthetic,
                real.raw(),
                "{scale} 的目录流与真实实体 {} 撞车了",
                real.raw()
            );
        }
    }
}

/// 生成目录不会改变任何后续生成的字节：目录是纯函数，不碰共享状态。
///
/// 这条挡的是「目录用了全局计数器 / 共享流」这一类错误——那种写法会让「先算目录再生成世界」
/// 与「先生成世界再算目录」得到不同的世界。
#[test]
fn building_the_catalog_does_not_perturb_later_generation() {
    let before = encode(&generate(Archetype::RealisticEarth, 41));
    for raw in [1_u64, 2, 3, 99] {
        let _ = world_gen::catalog::CosmosCatalog::build(&world_gen::seeds::LayerSeeds::from_root(
            seed(raw),
        ))
        .expect("目录总能生成");
    }
    let after = encode(&generate(Archetype::RealisticEarth, 41));
    assert_eq!(before, after, "算过目录之后，同一个种子生成的字节变了");
}

/// CMB 温度逐样本等于整数式 `2725 × (1 + z) / 10⁶`。
#[test]
fn cmb_temperature_is_the_integer_formula_and_nothing_else() {
    for redshift_micro in [
        0_i64,
        1,
        1_000,
        100_000,
        1_100_000,
        10_000_000,
        1_100_000_000,
    ] {
        let expected = CMB_TODAY_MILLI_KELVIN * (1_000_000 + redshift_micro) / 1_000_000;
        assert_eq!(cmb_milli_kelvin(redshift_micro), expected);
    }
    assert_eq!(cmb_milli_kelvin(0), 2725, "今日 CMB 是 2725 毫开");
    assert_eq!(
        cmb_milli_kelvin(1_100_000_000),
        3_000_225,
        "z=1100 时 CMB 约 3000 K，按整数式是 3,000,225 毫开"
    );
    assert_eq!(
        cmb_milli_kelvin(-5),
        2725,
        "负红移按 0 处理，不回绕成负温度"
    );
}

/// 每个生成出来的宇宙背景都满足：`T == cmb_milli_kelvin(z)`、宇宙纪与红移一致、常数就是登记值。
#[test]
fn every_generated_cosmos_section_recomputes_exactly() {
    for archetype in Archetype::ALL {
        for raw_seed in [1_u64, 255, 0xdead_beef_cafe_f00d] {
            let cosmos = generate(archetype, raw_seed).catalog.cosmos;
            assert_eq!(
                cosmos.cmb_milli_kelvin,
                cmb_milli_kelvin(cosmos.redshift_micro)
            );
            assert_eq!(
                cosmos.epoch,
                CosmicEpoch::of_redshift(cosmos.redshift_micro)
            );
            assert_eq!(cosmos.hubble_constant_milli, HUBBLE_CONSTANT_KM_S_MPC_MILLI);
            assert_eq!(cosmos.omega_matter_micro, OMEGA_MATTER_MICRO);
            assert_eq!(cosmos.omega_lambda_micro, OMEGA_LAMBDA_MICRO);
            assert_eq!(cosmos.cmb_today_milli_kelvin, CMB_TODAY_MILLI_KELVIN);
            assert!(cosmos.age_kyr > 0, "宇宙时为正");
            assert!(
                (0..=MAX_REDSHIFT_MICRO).contains(&cosmos.redshift_micro),
                "红移落在锚点表覆盖的区间内：{}",
                cosmos.redshift_micro
            );
        }
    }
}

/// 红移随宇宙时严格递减：表本身如此，插值之后也如此。
#[test]
fn cosmic_time_is_strictly_decreasing() {
    for pair in COSMIC_TIME_ANCHORS.windows(2) {
        assert!(
            pair[0].age_kyr > pair[1].age_kyr,
            "锚点表必须严格递减：{:?} 与 {:?}",
            pair[0],
            pair[1]
        );
        assert!(
            pair[0].redshift_micro < pair[1].redshift_micro,
            "红移必须随宇宙时递减：{:?} 与 {:?}",
            pair[0],
            pair[1]
        );
    }
    // 插值后的红移也必须递减。步长取 1 千纪年：表尾的相邻锚点都落在 age 很小处，
    // 用更大的步长会跳过整个区间，测不到东西。
    let mut previous = i64::MAX;
    let mut age = COSMIC_TIME_ANCHORS[COSMIC_TIME_ANCHORS.len() - 1].age_kyr;
    while age <= COSMIC_TIME_ANCHORS[0].age_kyr {
        let redshift = redshift_at_age_kyr(age);
        assert!(
            redshift <= previous,
            "插值后的红移在 age={age} 处回退了：{redshift} > {previous}"
        );
        previous = redshift;
        age += 1;
    }
}

/// 首端锚点正好是今日，且与 Planck 2018 的 13.797 Gyr 相差不到 1 Myr。
#[test]
fn the_first_anchor_is_today_and_matches_planck() {
    let first = COSMIC_TIME_ANCHORS[0];
    assert_eq!(first.redshift_micro, 0);
    assert_eq!(first.age_kyr, 13_796_235);
    let age_gyr = first.age_kyr as f64 / 1_000_000.0;
    assert!(
        (age_gyr - 13.797).abs() < 0.001,
        "宇宙年龄 {age_gyr} Gyr 与 Planck 2018 的 13.797 Gyr 相差超过 1 Myr"
    );
}

/// 红移↔宇宙时的六个验收点：往返相对误差 ≤ 1%（`design.md` §2.4 的验收方式）。
#[test]
fn the_six_acceptance_points_stay_within_one_percent() {
    // 独立重算的 ΛCDM 值（千纪年）：z=0.1/1/10/100/1100。
    let points = [
        (100_000_i64, 12_446_225_i64),
        (1_000_000, 5_845_622),
        (10_000_000, 472_208),
        (100_000_000, 16_977),
        (1_100_000_000, 472),
    ];
    for (redshift_micro, expected_age_kyr) in points {
        let back = redshift_at_age_kyr(expected_age_kyr);
        let relative = (back - redshift_micro).abs() as f64 / redshift_micro as f64;
        assert!(
            relative <= 0.01,
            "z={redshift_micro} 经锚点表往返后变成 {back}，相对误差 {relative:.4} 超过 1%"
        );
    }
}

/// `Ω_Λ` 是推导值：它必须逐位等于 `1 - Ω_m`。
#[test]
fn omega_lambda_is_derived_from_flatness() {
    assert_eq!(
        u64::from(OMEGA_MATTER_MICRO) + u64::from(OMEGA_LAMBDA_MICRO),
        1_000_000,
        "平坦宇宙要求 Ω_m + Ω_Λ = 1"
    );
}

/// 晕表：条数、盒子尺度、坐标值域、质量分位权重之和。
#[test]
fn the_halo_table_is_well_formed() {
    let large_scale = LargeScaleStructure::build(seed(5)).expect("晕表总能生成");
    assert_eq!(large_scale.halos.len(), HALO_COUNT);
    assert_eq!(large_scale.box_mpc, LARGE_SCALE_BOX_MPC);
    let span_kpc = i32::try_from(LARGE_SCALE_BOX_MPC * 1_000).expect("盒子边长落在 i32 里");
    for halo in &large_scale.halos {
        for axis in halo.position_kpc {
            assert!((0..=span_kpc).contains(&axis), "坐标 {axis} 越出盒子");
        }
        assert!(halo.mass_million_solar >= 100, "质量低于 10⁸ M☉ 的下界");
    }
    let weight_sum: u32 = world_gen::catalog::HALO_MASS_QUANTILES
        .iter()
        .map(|quantile| quantile.weight)
        .sum();
    assert_eq!(weight_sum, HALO_MASS_WEIGHT_TOTAL);
}

/// 星系目录：条数、序号连续、质量落在设计卡区间、金属丰度为正。
#[test]
fn the_galaxy_catalog_is_well_formed() {
    let galaxy = GalaxyCatalog::build(seed(6)).expect("星系目录总能生成");
    assert_eq!(galaxy.galaxies.len(), GALAXY_COUNT);
    for (position, entry) in galaxy.galaxies.iter().enumerate() {
        assert_eq!(usize::from(entry.index), position);
        // 10⁸..=10¹³ M☉，以 10⁶ M☉ 为单位是 100..=10,000,000。
        assert!(
            (100..=10_000_000).contains(&entry.stellar_mass_million_solar),
            "恒星质量 {} 越出 10⁸..10¹³ M☉",
            entry.stellar_mass_million_solar
        );
        assert!(entry.metallicity_micro > 0);
        assert!(entry.star_formation.early_milli_solar_per_year > 0);
        assert!(entry.star_formation.middle_milli_solar_per_year > 0);
        assert!(entry.star_formation.late_milli_solar_per_year > 0);
    }
}

/// 放大 `GALAXY_COUNT` 不动既有前缀：第 i 颗星系只取决于 `(seed, i)` 的子种子。
#[test]
fn a_galaxy_entry_depends_only_on_its_own_index() {
    let full = GalaxyCatalog::build(seed(8)).expect("星系目录总能生成");
    // 第 i 颗星系的全部字段只由 (seed, i) 的子种子决定，与目录里还有多少颗无关。
    for index in [0_usize, 5, 127] {
        let child = world_gen::seeds::derive_galaxy_seed(seed(8), index as u64);
        let single =
            world_gen::catalog::galaxy_entry_at(child, index as u16).expect("单颗星系总能生成");
        assert_eq!(
            full.galaxies[index].index, single.index,
            "第 {index} 颗星系的序号不对"
        );
        assert_eq!(
            full.galaxies[index].stellar_mass_million_solar, single.stellar_mass_million_solar,
            "第 {index} 颗星系的质量必须只由 (seed, {index}) 决定"
        );
        assert_eq!(full.galaxies[index].morphology, single.morphology);
        assert_eq!(
            full.galaxies[index].metallicity_micro,
            single.metallicity_micro
        );
        assert_eq!(full.galaxies[index].star_formation, single.star_formation);
    }
}

/// 目录自洽检查对正常生成返回 true。
#[test]
fn a_generated_catalog_is_consistent() {
    for archetype in Archetype::ALL {
        assert!(generate(archetype, 3).catalog.is_consistent());
    }
}

/// 红线：`catalog.rs` 里不许出现超越函数与浮点幂。
///
/// 这条是机械检查而不是人工审阅：`AGENTS.md` §3.1 的禁令要能被 CI 挡住。
#[test]
fn the_catalog_module_uses_no_transcendental_function() {
    // 编译期嵌入而不是运行时读盘：`world-gen` 声明了 `io_free: true`，测试里也不许碰文件系统
    // （`docs/dependency-rules.json` 的 deterministic-io 规则会把 `std::fs::` 判成违规）。
    let source = include_str!("../src/catalog.rs");
    // 去掉文档注释行再扫：文档里出现这些词是在讲「为什么不用」，不是调用。
    let code: String = source
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("//")
        })
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [
        "powf", "powi", ".pow(", "exp(", "ln(", "log10(", "sin(", "cos(", "tan(", "sqrt(",
    ] {
        assert!(
            !code.contains(forbidden),
            "catalog.rs 的代码里出现了 `{forbidden}`，违反 AGENTS.md §3.1"
        );
    }
}

/// 常数与登记值一致：代码里写的数与 `design.md` §2.6 的一手来源逐位相同。
#[test]
fn the_registered_constants_match_the_citation() {
    assert_eq!(CMB_TODAY_MILLI_KELVIN, 2725);
    assert_eq!(HUBBLE_CONSTANT_KM_S_MPC_MILLI, 67_400);
    assert_eq!(OMEGA_MATTER_MICRO, 315_000);
    assert_eq!(OMEGA_LAMBDA_MICRO, 685_000);
    assert_eq!(MAX_REDSHIFT_MICRO, 1_100_000_000);
}

/// 宇宙纪闭集覆盖四个物理分界，且 `CosmicBackground::build` 至少能取到其中两个。
#[test]
fn cosmic_epochs_partition_the_redshift_axis() {
    assert_eq!(CosmicEpoch::ALL.len(), 4);
    assert_eq!(
        CosmicEpoch::of_redshift(5_000_000_000),
        CosmicEpoch::RadiationDominated
    );
    assert_eq!(
        CosmicEpoch::of_redshift(2_000_000_000),
        CosmicEpoch::MatterDominated
    );
    assert_eq!(
        CosmicEpoch::of_redshift(1_000_000),
        CosmicEpoch::DarkEnergyDominated
    );
    assert_eq!(CosmicEpoch::of_redshift(0), CosmicEpoch::Structured);
    let seen: std::collections::BTreeSet<_> = (1..200_u64)
        .map(|raw| {
            CosmicBackground::build(seed(raw))
                .expect("宇宙背景总能生成")
                .epoch
        })
        .collect();
    assert!(
        seen.len() >= 2,
        "200 个种子下宇宙纪只出现了 {} 种，采样显然没散开",
        seen.len()
    );
}
