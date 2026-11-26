//! 之卦参与世界推导的合同测试（`verification.md` §11.3 / §11.4 / §11.5 的证明）。
//!
//! 三条硬要求，逐条有测试：
//!
//! 1. **六爻全静 ⇒ 逐位同旧**：`HexagramFacts::new(..)` 与「全静掩码」的
//!    [`with_changing`](HexagramFacts::with_changing) 必须给出同一份配方（64 卦穷举）。
//! 2. **动爻影响推导**：1-3 动离散字段取本卦、4-6 动取之卦，连续字段按 `n/6` 插值；
//!    6 动精确等于之卦。用「单独对本卦/之卦推导」的配方作对照，不复制实现。
//! 3. **原型可达性不变**：64 卦 × 64 种动爻掩码全枚举，可达原型仍只有 9 个，
//!    `low_fantasy` / `custom` 仍不可达（旧算法形态）。

use world_gen::WorldRecipe;
use world_gen::config::{Archetype, Determinism, ZoomLevel};
use world_gen::hexagram::{
    DOMINANT_CHANGING_LINES, HEXAGRAM_ARCHETYPE_OVERRIDE, HEXAGRAM_COUNT, HEXAGRAM_TRIGRAMS,
    HexagramFacts, TRIGRAM_PROFILES, from_hexagram, hexagram_index_of,
};

/// 由卦序取六爻阴阳（索引 0 = 初爻）。
fn lines_of(index: u8) -> [bool; 6] {
    let (upper, lower) = HEXAGRAM_TRIGRAMS[(index - 1) as usize];
    let trigram_lines =
        |trigram: u8| -> [bool; 3] { [trigram & 1 != 0, trigram & 2 != 0, trigram & 4 != 0] };
    let lo = trigram_lines(lower);
    let hi = trigram_lines(upper);
    [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
}

/// 由六爻阴阳反查卦序（用被测的公开查表函数，但双向性由 [`bijection`] 测试证明）。
fn index_of(lines: [bool; 6]) -> u8 {
    let bits = |slice: &[bool]| -> u8 {
        u8::from(slice[0]) | u8::from(slice[1]) << 1 | u8::from(slice[2]) << 2
    };
    let lower = bits(&lines[0..3]);
    let upper = bits(&lines[3..6]);
    hexagram_index_of(upper, lower).expect("八卦组合恒有卦")
}

/// 把 6 位掩码铺成动爻数组（`bit i` 置位表示第 `i + 1` 爻动）。
fn mask_of(bits: u8) -> [bool; 6] {
    std::array::from_fn(|offset| bits >> offset & 1 == 1)
}

/// 动爻掩码 → 该掩码带来的动爻个数。
fn popcount(bits: u8) -> u8 {
    mask_of(bits).iter().filter(|changing| **changing).count() as u8
}

/// 翻转全部动爻后的六爻。
fn flipped(lines: [bool; 6], bits: u8) -> [bool; 6] {
    let mask = mask_of(bits);
    std::array::from_fn(|offset| lines[offset] ^ mask[offset])
}

/// 一份配方的**离散**字段（只能取「某一边」的字段）。
fn discrete(recipe: &WorldRecipe) -> (Archetype, bool, Determinism, bool, Option<u8>, ZoomLevel) {
    let meta = recipe.meta_physics.as_ref().expect("元物理必须被覆写");
    (
        recipe.archetype,
        meta.has_magic_essence.expect("灵气必须被设置"),
        meta.determinism.expect("天道秩序必须被设置"),
        meta.fate_anchors.expect("命运锚点必须被设置"),
        meta.max_paradox_depth,
        recipe.narrative_zoom.expect("叙事规模必须被设置"),
    )
}

fn abundance(recipe: &WorldRecipe) -> f64 {
    recipe.resource_abundance.expect("丰裕度必须被设置")
}

fn mana(recipe: &WorldRecipe) -> f64 {
    recipe
        .meta_physics
        .as_ref()
        .expect("元物理必须被覆写")
        .mana_conductivity
        .expect("导率必须被设置")
}

#[test]
fn bijection_between_lines_and_indices() {
    // index_of(lines_of(i)) == i 对 64 卦全部成立；反过来也成立。
    for index in 1u8..=HEXAGRAM_COUNT {
        assert_eq!(index_of(lines_of(index)), index, "卦 {index} 的六爻反查");
    }
    let mut seen = [false; 65];
    for index in 1u8..=HEXAGRAM_COUNT {
        let round_trip = index_of(lines_of(index));
        assert!(!seen[usize::from(round_trip)], "卦序不可重复");
        seen[usize::from(round_trip)] = true;
    }
}

#[test]
fn quiet_facts_are_bit_identical_to_the_static_mapping() {
    for index in 1u8..=HEXAGRAM_COUNT {
        let lines = lines_of(index);
        let quiet = from_hexagram(HexagramFacts::new(7, index, lines)).expect("必须成功");
        let masked = from_hexagram(HexagramFacts::with_changing(7, index, lines, [false; 6]))
            .expect("必须成功");
        assert_eq!(quiet, masked, "卦 {index}：全静掩码必须与 new() 逐位相同");
        // 且全静时没有之卦、动爻数为 0。
        assert_eq!(
            HexagramFacts::new(7, index, lines).transformed_index(),
            None
        );
        assert_eq!(HexagramFacts::new(7, index, lines).changing_count(), 0);
    }
}

#[test]
fn transformed_index_is_the_flip_of_the_mask() {
    for index in 1u8..=HEXAGRAM_COUNT {
        let lines = lines_of(index);
        for bits in 0u8..64 {
            let facts = HexagramFacts::with_changing(7, index, lines, mask_of(bits));
            assert_eq!(
                facts.changing_count(),
                popcount(bits),
                "卦 {index} 掩码 {bits:06b}"
            );
            if bits == 0 {
                assert_eq!(facts.transformed_index(), None, "全静时无之卦");
            } else {
                assert_eq!(
                    facts.transformed_index(),
                    Some(index_of(flipped(lines, bits))),
                    "卦 {index} 掩码 {bits:06b}"
                );
            }
        }
    }
}

#[test]
fn discrete_fields_follow_the_dominant_side() {
    for index in 1u8..=HEXAGRAM_COUNT {
        let lines = lines_of(index);
        for bits in 0u8..64 {
            let changing = popcount(bits);
            let facts = HexagramFacts::with_changing(7, index, lines, mask_of(bits));
            let recipe = from_hexagram(facts).expect("必须成功");

            // 对照：单独对「主卦」推导出来的配方。
            let dominant_index = if changing >= DOMINANT_CHANGING_LINES {
                index_of(flipped(lines, bits))
            } else {
                index
            };
            let dominant = from_hexagram(HexagramFacts::new(
                7,
                dominant_index,
                lines_of(dominant_index),
            ))
            .expect("必须成功");

            assert_eq!(
                discrete(&recipe),
                discrete(&dominant),
                "卦 {index} 掩码 {bits:06b}（{changing} 动）：离散字段必须取自{}({})",
                if changing >= DOMINANT_CHANGING_LINES {
                    "之卦"
                } else {
                    "本卦"
                },
                dominant_index
            );
        }
    }
}

#[test]
fn continuous_fields_are_blended_between_the_two_hexagrams() {
    for index in 1u8..=HEXAGRAM_COUNT {
        let lines = lines_of(index);
        let primary = from_hexagram(HexagramFacts::new(7, index, lines)).expect("必须成功");
        for bits in 0u8..64 {
            let changing = popcount(bits);
            let recipe =
                from_hexagram(HexagramFacts::with_changing(7, index, lines, mask_of(bits)))
                    .expect("必须成功");
            let transformed_index = index_of(flipped(lines, bits));
            let transformed = from_hexagram(HexagramFacts::new(
                7,
                transformed_index,
                lines_of(transformed_index),
            ))
            .expect("必须成功");

            if changing == 0 {
                // 两端点：0 动精确等于本卦。
                assert_eq!(
                    abundance(&recipe),
                    abundance(&primary),
                    "卦 {index} 0 动丰裕度"
                );
                assert_eq!(mana(&recipe), mana(&primary), "卦 {index} 0 动导率");
                continue;
            }
            if changing == 6 {
                // 六爻全动：精确等于之卦（不做插值，避免 1 ulp 漂移）。
                assert_eq!(
                    abundance(&recipe),
                    abundance(&transformed),
                    "卦 {index} 6 动丰裕度必须精确等于之卦"
                );
                assert_eq!(mana(&recipe), mana(&transformed), "卦 {index} 6 动导率");
                continue;
            }

            // 中间四档：落在两端之间（含端点，端点相等时取等）。
            let (a, b) = (abundance(&primary), abundance(&transformed));
            let value = abundance(&recipe);
            assert!(
                value >= a.min(b) - f64::EPSILON && value <= a.max(b) + f64::EPSILON,
                "卦 {index} 掩码 {bits:06b}（{changing} 动）丰裕度 {value} 必须落在 {a}..{b} 之间"
            );
            let (a, b) = (mana(&primary), mana(&transformed));
            let value = mana(&recipe);
            assert!(
                value >= a.min(b) - f64::EPSILON && value <= a.max(b) + f64::EPSILON,
                "卦 {index} 掩码 {bits:06b}（{changing} 动）导率 {value} 必须落在 {a}..{b} 之间"
            );
        }
    }
}

#[test]
fn one_to_three_changes_still_move_the_continuous_fields() {
    // 「动爻没被用上」这类退化会表现为：只要动爻数 < 4，输出就和全静一模一样。
    // 这里逐卦证明：至少有一个 1-3 动的掩码会让丰裕度或导率**改变**。
    let mut changed_hexagrams = 0_u32;
    for index in 1u8..=HEXAGRAM_COUNT {
        let lines = lines_of(index);
        let quiet = from_hexagram(HexagramFacts::new(7, index, lines)).expect("必须成功");
        let mut moved = false;
        for bits in 1u8..64 {
            let changing = popcount(bits);
            if changing > 3 {
                continue;
            }
            let recipe =
                from_hexagram(HexagramFacts::with_changing(7, index, lines, mask_of(bits)))
                    .expect("必须成功");
            if abundance(&recipe) != abundance(&quiet) || mana(&recipe) != mana(&quiet) {
                moved = true;
                break;
            }
        }
        if moved {
            changed_hexagrams += 1;
        }
    }
    assert_eq!(
        changed_hexagrams, 64,
        "每一卦都必须存在一个 1-3 动的掩码会改变连续字段"
    );
}

#[test]
fn reachable_archetypes_stay_at_nine_with_changing() {
    // 静态映射的可达集（移植前的形态）。
    let mut statically_reachable = Vec::new();
    for index in 1u8..=HEXAGRAM_COUNT {
        let archetype = from_hexagram(HexagramFacts::new(7, index, lines_of(index)))
            .expect("必须成功")
            .archetype;
        if !statically_reachable.contains(&archetype) {
            statically_reachable.push(archetype);
        }
    }
    statically_reachable.sort();

    // 加入变卦之后的可达集：64 卦 × 64 掩码全枚举。
    let mut reachable = Vec::new();
    for index in 1u8..=HEXAGRAM_COUNT {
        let lines = lines_of(index);
        for bits in 0u8..64 {
            let archetype =
                from_hexagram(HexagramFacts::with_changing(7, index, lines, mask_of(bits)))
                    .expect("必须成功")
                    .archetype;
            if !reachable.contains(&archetype) {
                reachable.push(archetype);
            }
        }
    }
    reachable.sort();

    assert_eq!(
        reachable, statically_reachable,
        "变卦不得引入新的可达原型（离散字段只取自本卦或之卦，二者都已在静态可达集内）"
    );
    assert_eq!(reachable.len(), 9, "可达原型仍为 9 个");
}

#[test]
fn low_fantasy_and_custom_stay_unreachable_through_changing() {
    for index in 1u8..=HEXAGRAM_COUNT {
        let lines = lines_of(index);
        for bits in 0u8..64 {
            let recipe =
                from_hexagram(HexagramFacts::with_changing(7, index, lines, mask_of(bits)))
                    .expect("必须成功");
            assert!(
                !matches!(recipe.archetype, Archetype::LowFantasy | Archetype::Custom),
                "卦 {index} 掩码 {bits:06b} 落到了 {}",
                recipe.archetype.as_str()
            );
        }
    }
    // 表本身也不含这两个原型（旧算法的形态，不是被变卦「修好」）。
    assert!(
        !HEXAGRAM_ARCHETYPE_OVERRIDE
            .iter()
            .flatten()
            .any(|a| matches!(a, Archetype::LowFantasy | Archetype::Custom))
    );
    assert!(
        !TRIGRAM_PROFILES
            .iter()
            .any(|p| matches!(p.archetype, Archetype::LowFantasy | Archetype::Custom))
    );
}

/// 一条钉死的样例：输入（种子 + 六爻 + 动爻掩码）与期望配方。
struct Pinned {
    seed: u64,
    index: u8,
    yang: &'static str,
    changing: &'static str,
    archetype: Archetype,
    abundance: f64,
    magic: bool,
    mana: f64,
    determinism: Determinism,
    zoom: ZoomLevel,
}

#[test]
fn pinned_samples_match_the_legacy_derivation() {
    let cases: [Pinned; 6] = [
        // 泽风大过(28)，第 4 爻动 → 水风井(48)：1 动，离散字段仍是本卦。
        Pinned {
            seed: 4,
            index: 28,
            yang: "011110",
            changing: "000100",
            archetype: Archetype::HighFantasy,
            abundance: 1.35,
            magic: true,
            mana: 0.558_333_333_333_333_3,
            determinism: Determinism::Strict,
            zoom: ZoomLevel::Regional,
        },
        // 火风鼎(50)，第 2、4 爻动 → 艮为山(52)：2 动。
        Pinned {
            seed: 3,
            index: 50,
            yang: "011101",
            changing: "010100",
            archetype: Archetype::HighFantasy,
            abundance: 0.816_666_666_666_666_7,
            magic: true,
            mana: 0.35,
            determinism: Determinism::Statistical,
            zoom: ZoomLevel::Global,
        },
        // 山水蒙(4)，第 2、4、5 爻动 → 天地否(12)：3 动，离散字段仍是本卦。
        Pinned {
            seed: 1,
            index: 4,
            yang: "010001",
            changing: "010110",
            archetype: Archetype::JungleWorld,
            abundance: 1.05,
            magic: false,
            mana: 0.0,
            determinism: Determinism::FateAnchored,
            zoom: ZoomLevel::Global,
        },
        // 风泽中孚(61)，第 2、4、5、6 爻动 → 震为雷(51)：4 动，离散字段改取之卦。
        Pinned {
            seed: 12,
            index: 61,
            yang: "110011",
            changing: "010111",
            archetype: Archetype::JungleWorld,
            abundance: 1.15,
            magic: false,
            mana: 0.0,
            determinism: Determinism::Statistical,
            zoom: ZoomLevel::Regional,
        },
        // 地天泰(11)，第 1-5 爻动 → 泽地萃(45)：5 动。
        Pinned {
            seed: 146,
            index: 11,
            yang: "111000",
            changing: "111110",
            archetype: Archetype::HighFantasy,
            abundance: 1.5,
            magic: true,
            mana: 0.558_333_333_333_333_3,
            determinism: Determinism::Strict,
            zoom: ZoomLevel::Regional,
        },
        // 风天小畜(9)，六爻全动 → 雷地豫(16)：6 动，精确等于之卦。
        Pinned {
            seed: 910,
            index: 9,
            yang: "111011",
            changing: "111111",
            archetype: Archetype::JungleWorld,
            abundance: 1.4,
            magic: false,
            mana: 0.0,
            determinism: Determinism::Statistical,
            zoom: ZoomLevel::Regional,
        },
    ];

    let parse = |six: &str| -> [bool; 6] {
        let mut out = [false; 6];
        for (offset, ch) in six.chars().enumerate() {
            out[offset] = ch == '1';
        }
        out
    };

    for Pinned {
        seed,
        index,
        yang,
        changing,
        archetype,
        abundance: want_abundance,
        magic,
        mana: want_mana,
        determinism: det,
        zoom,
    } in cases
    {
        let recipe = from_hexagram(HexagramFacts::with_changing(
            seed,
            index,
            parse(yang),
            parse(changing),
        ))
        .expect("必须成功");
        let meta = recipe.meta_physics.as_ref().expect("元物理必须被覆写");
        assert_eq!(recipe.archetype, archetype, "seed={seed}");
        assert!(
            (abundance(&recipe) - want_abundance).abs() < 1e-12,
            "seed={seed} 丰裕度 {} vs {want_abundance}",
            abundance(&recipe)
        );
        assert_eq!(meta.has_magic_essence, Some(magic), "seed={seed} 灵气");
        assert!(
            (mana(&recipe) - want_mana).abs() < 1e-12,
            "seed={seed} 导率 {} vs {want_mana}",
            mana(&recipe)
        );
        assert_eq!(meta.determinism, Some(det), "seed={seed} 天道秩序");
        assert_eq!(meta.fate_anchors, Some(det != Determinism::Statistical));
        assert_eq!(recipe.narrative_zoom, Some(zoom), "seed={seed} 叙事规模");
        assert_eq!(
            meta.max_paradox_depth,
            Some(if det == Determinism::Statistical {
                0
            } else {
                2
            })
        );
        // 种子必须原样进配方（回放锚点）。
        assert_eq!(meta.randomness_seed, Some(seed));
    }
}

#[test]
fn same_facts_yield_the_same_recipe() {
    for index in [1u8, 9, 11, 28, 39, 46, 50, 61, 63, 64] {
        let lines = lines_of(index);
        for bits in [0u8, 1, 2, 8, 16, 32, 48, 63] {
            let facts = HexagramFacts::with_changing(7, index, lines, mask_of(bits));
            let first = from_hexagram(facts).expect("必须成功");
            let second = from_hexagram(facts).expect("必须成功");
            assert_eq!(first, second, "卦 {index} 掩码 {bits:06b} 必须可复现");
        }
    }
}
