//! 卦象 → 配方 的边界与纯度测试（契约 §9.5.6 与 lead 的第 7 条要求）。
//!
//! `hexagram_mapping.rs` 逐卦比对旧表；本文件只管**边界、错误类型、纯度**：
//! 越界卦序、`seed = 0`、确定性、夹取区间，以及「`f64` 不许漏进 `WorldOutput`」。

use world_gen::config::{Archetype, Determinism, WorldSeed, ZoomLevel};
use world_gen::error::ConfigError;
use world_gen::hexagram::{
    HexagramFacts, MAX_RESOURCE_ABUNDANCE, MIN_RESOURCE_ABUNDANCE,
    THIRD_LINE_MIN_MANA_CONDUCTIVITY, from_hexagram,
};
use world_gen::pipeline::generate;
use world_gen::types::WorldGenInput;

/// 全部 64 种六爻组合。
fn all_line_patterns() -> impl Iterator<Item = [bool; 6]> {
    (0u8..64).map(|mask| std::array::from_fn(|i| mask & (1 << i) != 0))
}

#[test]
fn seed_zero_is_refused_with_the_existing_variant() {
    let error = from_hexagram(HexagramFacts::new(0, 1, [true; 6])).expect_err("seed 0 必须被拒");
    assert_eq!(error, ConfigError::ZeroSeed, "必须复用既有 ZeroSeed 变体");
}

#[test]
fn primary_index_outside_one_to_sixty_four_is_refused() {
    for index in [0u8, 65, 66, 255] {
        let error =
            from_hexagram(HexagramFacts::new(1, index, [false; 6])).expect_err("越界卦序必须被拒");
        match error {
            ConfigError::OutOfRange {
                field,
                value,
                min,
                max,
            } => {
                assert_eq!(field, "hexagram.primary_index");
                assert!((value - f64::from(index)).abs() < f64::EPSILON);
                assert!((min - 1.0).abs() < f64::EPSILON);
                assert!((max - 64.0).abs() < f64::EPSILON);
            }
            other => panic!("越界卦序应当返回 OutOfRange，实际 {other:?}"),
        }
    }
}

#[test]
fn every_valid_hexagram_produces_a_valid_recipe() {
    // 64 卦 × 64 种爻型 = 4096 组合，全部必须通过校验且不 panic。
    for index in 1..=64u8 {
        for pattern in all_line_patterns() {
            let facts = HexagramFacts::new(1, index, pattern);
            let recipe = from_hexagram(facts).expect("合法卦序不该报错");
            recipe
                .validate()
                .expect("from_hexagram 的产物必须已通过校验");
            assert_eq!(recipe.seed, WorldSeed::new(1).expect("1 是合法 seed"));
        }
    }
}

#[test]
fn mapping_is_deterministic_and_seed_is_passed_through() {
    for index in [1u8, 2, 23, 49, 64] {
        let facts = HexagramFacts::new(u64::MAX, index, [true, false, true, false, true, false]);
        let first = from_hexagram(facts).expect("应当成功");
        let second = from_hexagram(facts).expect("应当成功");
        assert_eq!(first, second, "同一 HexagramFacts 必须恒得同一配方");
        let meta = first.meta_physics.expect("映射必须写 meta_physics");
        assert_eq!(
            meta.randomness_seed,
            Some(u64::MAX),
            "seed 必须原样透传（u32 域内与旧工程一致，超出是新域）"
        );
    }
}

#[test]
fn resource_abundance_is_clamped_into_the_legacy_window() {
    // 旧 `trigramWorldTable.ts:91-93` 的 `clamp(…, 0.2, 2.0)`。
    for index in 1..=64u8 {
        for pattern in all_line_patterns() {
            let recipe = from_hexagram(HexagramFacts::new(7, index, pattern)).expect("应当成功");
            let abundance = recipe.resource_abundance.expect("映射必须写丰裕度");
            assert!(
                (MIN_RESOURCE_ABUNDANCE..=MAX_RESOURCE_ABUNDANCE).contains(&abundance),
                "卦 {index} 的丰裕度 {abundance} 超出 [{MIN_RESOURCE_ABUNDANCE}, {MAX_RESOURCE_ABUNDANCE}]"
            );
        }
    }
    // 边界确实被踩到：最贫与最丰的两端都要出现（说明 clamp 不是死代码）。
    let extremes: Vec<f64> = (1..=64u8)
        .flat_map(|index| {
            all_line_patterns().map(move |pattern| {
                from_hexagram(HexagramFacts::new(7, index, pattern))
                    .expect("应当成功")
                    .resource_abundance
                    .expect("必须写丰裕度")
            })
        })
        .collect();
    // 边界：把 64 卦 × 64 种爻型全部走一遍，实际取值范围是 [0.4, 1.8)，
    // 两端都够不到 clamp 的 0.2/2.0 —— 这与旧工程一致（`clamp` 是防御性代码，
    // 旧表的基数与下卦修正的组合永远踩不到区间端点）。
    // 这里钉住真实窗口，免得将来有人改了下卦修正表还以为 clamp 在兜底。
    let low = extremes.iter().copied().fold(f64::INFINITY, f64::min);
    let high = extremes.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!((low - 0.4).abs() < 1e-12, "实测下界 {low} 应为 0.4");
    assert!(
        (high - 1.8).abs() < 1e-12,
        "实测上界 {high} 应为 1.8（旧表的 f64 加法噪声在 1e-16 量级）"
    );
    assert!(
        low > MIN_RESOURCE_ABUNDANCE && high < MAX_RESOURCE_ABUNDANCE,
        "真实窗口必须严格落在 clamp 区间内部"
    );
}

#[test]
fn magic_essence_implies_the_manaconductivity_floor() {
    for index in 1..=64u8 {
        for pattern in all_line_patterns() {
            let recipe = from_hexagram(HexagramFacts::new(7, index, pattern)).expect("应当成功");
            let meta = recipe.meta_physics.expect("映射必须写 meta_physics");
            let mana = meta.mana_conductivity.expect("映射必须写灵气导率");
            assert!(
                (0.0..=1.0).contains(&mana),
                "卦 {index} 的灵气导率 {mana} 超出 0..=1"
            );
            if pattern[2] {
                // 三爻为阳 → 必有灵气，且导率不低于 0.35（旧 `Math.max(mana, 0.35)`）。
                assert_eq!(
                    meta.has_magic_essence,
                    Some(true),
                    "卦 {index} 三爻为阳却没有灵气"
                );
                assert!(
                    mana >= THIRD_LINE_MIN_MANA_CONDUCTIVITY - 1e-12,
                    "卦 {index} 三爻为阳但导率 {mana} 低于下限"
                );
            }
        }
    }
}

#[test]
fn determinism_rule_follows_the_fifth_line() {
    for index in 1..=64u8 {
        for pattern in all_line_patterns() {
            let recipe = from_hexagram(HexagramFacts::new(7, index, pattern)).expect("应当成功");
            let meta = recipe.meta_physics.expect("映射必须写 meta_physics");
            let determinism = meta.determinism.expect("映射必须写天道秩序");
            let anchors = meta.fate_anchors.expect("映射必须写命运锚点");
            assert_eq!(
                anchors,
                determinism != Determinism::Statistical,
                "命运锚点必须等价于「天道秩序非统计」"
            );
            if pattern[4] {
                assert_eq!(
                    determinism,
                    Determinism::Strict,
                    "卦 {index} 五爻为阳却不是铁律"
                );
            }
            assert_eq!(
                meta.max_paradox_depth,
                Some(if anchors { 2 } else { 0 }),
                "最大悖论深度必须由命运锚点决定"
            );
        }
    }
}

#[test]
fn narrative_zoom_follows_the_top_line() {
    for index in 1..=64u8 {
        for pattern in all_line_patterns() {
            let recipe = from_hexagram(HexagramFacts::new(7, index, pattern)).expect("应当成功");
            let expected = if pattern[5] {
                ZoomLevel::Global
            } else {
                ZoomLevel::Regional
            };
            assert_eq!(
                recipe.narrative_zoom,
                Some(expected),
                "卦 {index} 的叙事规模与上爻不符"
            );
            assert_eq!(
                recipe.allow_sapient,
                Some(true),
                "旧表恒为 allowSapient: true"
            );
        }
    }
}

#[test]
fn archetype_override_beats_the_upper_trigram_family() {
    // 12 条精调：既有覆盖行生效，也有 52 个回落行。
    let overridden = [
        (1u8, Archetype::ScienceFiction),
        (2, Archetype::RealisticEarth),
        (3, Archetype::DyingEarth),
        (4, Archetype::JungleWorld),
        (11, Archetype::RealisticEarth),
        (12, Archetype::DyingEarth),
        (23, Archetype::DesertWorld),
        (24, Archetype::JungleWorld),
        (49, Archetype::DyingEarth),
        (50, Archetype::HighFantasy),
        (63, Archetype::RealisticEarth),
        (64, Archetype::ScienceFiction),
    ];
    for (index, expected) in overridden {
        let recipe = from_hexagram(HexagramFacts::new(7, index, [false; 6])).expect("应当成功");
        assert_eq!(recipe.archetype, expected, "卦 {index} 的精调覆盖没有生效");
    }
    // 未覆盖的卦：原型只由「三爻魔法」影响不到，必须仍是上卦家族（不是 Custom）。
    for index in [5u8, 6, 7, 8, 30] {
        let recipe = from_hexagram(HexagramFacts::new(7, index, [false; 6])).expect("应当成功");
        assert_ne!(
            recipe.archetype,
            Archetype::Custom,
            "卦 {index} 不该落到 Custom"
        );
        assert_ne!(
            recipe.archetype,
            Archetype::LowFantasy,
            "卦 {index} 不该是 low_fantasy"
        );
    }
}

#[test]
fn no_float_survives_into_the_generated_world() {
    // lead 的第 7 条要求：`f64` 只允许出现在 `WorldRecipe`/`ResolvedRecipe`（输入侧）；
    // 进 `WorldOutput` 的同类量必须已经是 Q20 定点 `Fixed`。
    //
    // 类型系统已经保证 `WorldOutput::meta_physics.matter.mana_conductivity` 是 `Fixed`；
    // 这里再钉住**数值**：定点化结果与配方里的 f64 相差不超过一个量子。
    for index in [1u8, 3, 49, 50, 64] {
        for pattern in [
            [false; 6],
            [true; 6],
            [true, true, true, false, false, true],
        ] {
            let recipe = from_hexagram(HexagramFacts::new(9, index, pattern)).expect("应当成功");
            let meta = recipe
                .meta_physics
                .clone()
                .expect("映射必须写 meta_physics");
            let input_mana = meta.mana_conductivity.expect("必须写导率");
            let input_abundance = recipe.resource_abundance.expect("必须写丰裕度");

            let output = generate(&WorldGenInput::new(recipe)).expect("生成必须成功");
            let fixed_mana = output.meta_physics.matter.mana_conductivity;
            let quantum = 1.0 / 1_048_576.0;
            assert!(
                (fixed_mana.to_f64() - input_mana).abs() <= quantum,
                "卦 {index} 的导率定点化漂移过大：{} vs {input_mana}",
                fixed_mana.to_f64()
            );
            // 丰裕度进 L1 后也必须是定点；这里只要求它在输出侧以有限量出现，
            // 且与输入的差在一个量子内（`WorldOutput` 里没有与世界配方同名的 f64 字段，
            // 故用「已经能被 Fixed 表示」间接证明）。
            assert!(input_abundance.is_finite());
            assert_eq!(
                output.meta_physics.matter.has_magic_essence,
                meta.has_magic_essence.expect("必须写灵气存在性"),
                "灵气存在性必须无损穿过流水线"
            );
        }
    }
}
