//! 掷卦契约测试（契约 §9.5.1-§9.5.6 的证明）。
//!
//! 与 `ported_vectors.rs` 的分工：那边比对的是**旧工程逐位抽样得到的 80 条向量**，
//! 这边证明的是**结构性不变式**（幂等编码、64 卦双射、线与卦同源、分布、边界、表覆盖）。

use fate_engine::yijing::{
    CastingMethod, HexagramReading, Mulberry32, cast_hexagram, hexagram_name, hexagram_of_lines,
    hexagram_short_name, trigram_name,
};

/// 手写规范编码：只用于测试，把一次掷卦压成可逐字节比较的 ASCII。
///
/// 不用 `serde`/`Debug`：契约 §9.5.1 要的是「规范字节」，必须由测试自己定义，
/// 免得序列化器的字段顺序/空白变化把「幂等」测成假绿。
fn canonical(reading: &HexagramReading) -> String {
    let mut out = String::with_capacity(96);
    out.push_str(&format!("seed={:016x};", reading.seed));
    out.push_str(match reading.method {
        CastingMethod::Yarrow => "method=yarrow;",
        CastingMethod::Coins => "method=coins;",
        // §11 第三批切片的加法式扩展：梅花易数也是合法起卦法。
        CastingMethod::Meihua => "method=meihua;",
    });
    out.push_str(&format!("index={};", reading.primary_index));
    out.push_str(&format!(
        "upper={};lower={};element={};",
        reading.upper_trigram, reading.lower_trigram, reading.primary_element
    ));
    for line in &reading.lines {
        out.push_str(&format!(
            "{}:{}{};",
            line.position,
            u8::from(line.yang),
            u8::from(line.changing)
        ));
    }
    out
}

/// 三爻 → 八卦二进制序（测试侧的独立实现，用于交叉检查，不复用被测代码）。
fn trigram_bits(bits: [bool; 3]) -> u8 {
    u8::from(bits[0]) | (u8::from(bits[1]) << 1) | (u8::from(bits[2]) << 2)
}

/// 六爻 → 上下卦（测试侧独立实现）。
fn trigrams_of(line_yang: [bool; 6]) -> (u8, u8) {
    (
        trigram_bits([line_yang[3], line_yang[4], line_yang[5]]),
        trigram_bits([line_yang[0], line_yang[1], line_yang[2]]),
    )
}

/// 全部 64 种六爻组合（用位掩码枚举，索引 0 = 初爻）。
fn all_line_patterns() -> impl Iterator<Item = [bool; 6]> {
    (0u8..64).map(|mask| std::array::from_fn(|i| mask & (1 << i) != 0))
}

#[test]
fn same_seed_and_method_are_byte_identical_over_100_calls() {
    for seed in [1u64, 2, 7, 41, 20_241_116, u64::MAX] {
        for method in [CastingMethod::Yarrow, CastingMethod::Coins] {
            let first = canonical(&cast_hexagram(seed, method));
            for _ in 0..100 {
                assert_eq!(
                    canonical(&cast_hexagram(seed, method)),
                    first,
                    "seed={seed} method={method:?} 不是幂等的"
                );
            }
        }
    }
}

#[test]
fn reading_echoes_its_input() {
    for seed in [1u64, 999, 1 << 32] {
        for method in [CastingMethod::Yarrow, CastingMethod::Coins] {
            let reading = cast_hexagram(seed, method);
            assert_eq!(reading.seed, seed);
            assert_eq!(reading.method, method);
        }
    }
}

#[test]
fn six_lines_are_numbered_one_to_six() {
    for seed in 1..=200u64 {
        let reading = cast_hexagram(seed, CastingMethod::Yarrow);
        for (offset, line) in reading.lines.iter().enumerate() {
            assert_eq!(line.position, offset as u8 + 1, "seed={seed} 爻位错位");
        }
    }
}

#[test]
fn hexagram_index_is_a_bijection_over_six_lines() {
    let mut seen = [false; 65];
    for pattern in all_line_patterns() {
        let index = hexagram_of_lines(pattern);
        assert!(
            (1..=64).contains(&index),
            "六爻 {pattern:?} 反查到越界卦序 {index}"
        );
        assert!(!seen[index as usize], "卦序 {index} 被两个六爻组合共用");
        seen[index as usize] = true;
    }
    assert!(seen[1..].iter().all(|&hit| hit), "64 卦没有全部被覆盖");
}

#[test]
fn primary_index_always_agrees_with_the_lines() {
    // 契约 §9.5.3：卦序必须由六爻的上下卦反查得到，不许另一套表回填。
    for seed in 1..=400u64 {
        for method in [CastingMethod::Yarrow, CastingMethod::Coins] {
            let reading = cast_hexagram(seed, method);
            let line_yang: [bool; 6] = std::array::from_fn(|i| reading.lines[i].yang);
            let (upper, lower) = trigrams_of(line_yang);
            assert_eq!(reading.upper_trigram, upper, "seed={seed} 上卦不符");
            assert_eq!(reading.lower_trigram, lower, "seed={seed} 下卦不符");
            assert_eq!(
                reading.primary_index,
                hexagram_of_lines(line_yang),
                "seed={seed} 卦序不是由六爻反查出来的"
            );
        }
    }
}

#[test]
fn cast_can_reach_all_sixty_four_hexagrams() {
    // 契约 §9.5.2：64 卦全覆盖，且不 panic。
    for method in [CastingMethod::Yarrow, CastingMethod::Coins] {
        let mut seen = [false; 65];
        let mut reached = 0usize;
        for seed in 1..=20_000u64 {
            let reading = cast_hexagram(seed, method);
            let slot = &mut seen[reading.primary_index as usize];
            if !*slot {
                *slot = true;
                reached += 1;
            }
            if reached == 64 {
                break;
            }
        }
        assert_eq!(reached, 64, "method={method:?} 只覆盖到 {reached} 卦");
    }
}

#[test]
fn primary_element_is_in_the_documented_five_element_order() {
    // 契约 §9.2：0 木、1 火、2 土、3 金、4 水。越界即错，且五档都该真的出现。
    let mut seen = [false; 5];
    for seed in 1..=500u64 {
        let element = cast_hexagram(seed, CastingMethod::Yarrow).primary_element;
        assert!(
            element <= 4,
            "seed={seed} 五行编号 {element} 越界（契约 §9.2：0 木 1 火 2 土 3 金 4 水）"
        );
        seen[element as usize] = true;
    }
    assert!(
        seen.iter().all(|&hit| hit),
        "五行 0..=4 没有全部出现：{seen:?}"
    );
}

#[test]
fn every_hexagram_has_a_stable_element() {
    // 五行是卦的属性，不随掷卦的 seed 变：同一卦序恒得同一元素。
    let mut element_of = [u8::MAX; 65];
    for seed in 1..=2_000u64 {
        let reading = cast_hexagram(seed, CastingMethod::Yarrow);
        let slot = &mut element_of[reading.primary_index as usize];
        if *slot == u8::MAX {
            *slot = reading.primary_element;
        } else {
            assert_eq!(
                *slot, reading.primary_element,
                "卦序 {} 的五行随 seed 变了",
                reading.primary_index
            );
        }
    }
    let covered = element_of[1..].iter().filter(|&&e| e != u8::MAX).count();
    assert!(covered >= 40, "只覆盖到 {covered} 卦，五行稳定性样本不足");
}

#[test]
fn yarrow_distribution_is_three_five_seven_one_sixteenths() {
    // 旧 `YARROW_BUCKETS`（`YijingSystem.ts:110-115`）用累积阈值
    // 3/16、8/16、15/16、1 切四档，逐档比例因此是
    // 老阳 3/16、少阳 5/16、少阴 7/16、老阴 1/16。
    // 契约 §9.5.4 的容差：前三档 ±2%，老阴 ±1%。
    let casts = 20_000u64;
    let (mut old_yang, mut young_yang, mut young_yin, mut old_yin) = (0u64, 0u64, 0u64, 0u64);
    for seed in 1..=casts {
        for line in cast_hexagram(seed, CastingMethod::Yarrow).lines {
            match (line.yang, line.changing) {
                (true, true) => old_yang += 1,
                (true, false) => young_yang += 1,
                (false, false) => young_yin += 1,
                (false, true) => old_yin += 1,
            }
        }
    }
    let total = f64::from(u32::try_from(casts * 6).expect("样本数在 u32 内"));
    let share = |count: u64| count as f64 / total;
    for (name, share, expected, tolerance) in [
        ("老阳", share(old_yang), 3.0 / 16.0, 0.02),
        ("少阳", share(young_yang), 5.0 / 16.0, 0.02),
        ("少阴", share(young_yin), 7.0 / 16.0, 0.02),
        ("老阴", share(old_yin), 1.0 / 16.0, 0.01),
    ] {
        assert!(
            (share - expected).abs() <= tolerance,
            "{name} 实测 {share:.5}（{} / {total}）偏离期望 {expected:.5} 超过 {tolerance}",
            match name {
                "老阳" => old_yang,
                "少阳" => young_yang,
                "少阴" => young_yin,
                _ => old_yin,
            }
        );
    }
    // 累积阈值口径（旧表名就叫 `cumulative`）也必须同时成立。
    let cumulative = [
        (share(old_yang), 3.0 / 16.0),
        (share(old_yang + young_yang), 8.0 / 16.0),
        (share(old_yang + young_yang + young_yin), 15.0 / 16.0),
    ];
    for (actual, expected) in cumulative {
        assert!(
            (actual - expected).abs() <= 0.02,
            "累积阈值实测 {actual:.5} 偏离 {expected:.5} 超过 2%"
        );
    }
}

#[test]
fn coins_distribution_is_one_two_two_one_eighths() {
    // 旧 `castHexagramByCoins`（`YijingSystem.ts:138-146`）：三枚铜钱阳面数
    // 0→老阴、1→少阳、2→少阴、3→老阳，即 1/8、3/8、3/8、1/8。
    let casts = 20_000u64;
    let (mut old_yang, mut young_yang, mut young_yin, mut old_yin) = (0u64, 0u64, 0u64, 0u64);
    for seed in 1..=casts {
        for line in cast_hexagram(seed, CastingMethod::Coins).lines {
            match (line.yang, line.changing) {
                (true, true) => old_yang += 1,
                (true, false) => young_yang += 1,
                (false, false) => young_yin += 1,
                (false, true) => old_yin += 1,
            }
        }
    }
    let total = f64::from(u32::try_from(casts * 6).expect("样本数在 u32 内"));
    for (name, count, expected) in [
        ("老阳", old_yang, 1.0 / 8.0),
        ("少阳", young_yang, 3.0 / 8.0),
        ("少阴", young_yin, 3.0 / 8.0),
        ("老阴", old_yin, 1.0 / 8.0),
    ] {
        let share = count as f64 / total;
        assert!(
            (share - expected).abs() <= 0.02,
            "铜钱 {name} 实测 {share:.5}（{count} / {total}）偏离 {expected:.5} 超过 2%"
        );
    }
}

#[test]
fn changing_lines_are_a_quarter_of_yarrow_lines() {
    // 老阳/老阴是变爻（旧 `STATE_CHANGING`，`YijingSystem.ts:37-40`）：
    // 蓍草的变爻率 = 老阳 3/16 + 老阴 1/16 = 1/4。
    // 「变爻只出现在老阳/老阴」由四态 match 的结构保证（少阳/少阴不置 changing），
    // 这里钉住的是那个结构的**可观测后果**：变爻率。
    let casts = 10_000u64;
    let changing: u64 = (1..=casts)
        .map(|seed| {
            cast_hexagram(seed, CastingMethod::Yarrow)
                .lines
                .iter()
                .filter(|line| line.changing)
                .count() as u64
        })
        .sum();
    let share = changing as f64 / (casts * 6) as f64;
    assert!(
        (share - 0.25).abs() <= 0.02,
        "蓍草变爻率实测 {share:.5} 偏离 1/4 超过 2%"
    );

    // 铜钱的变爻率 = 老阳 1/8 + 老阴 1/8 = 1/4，与蓍草相同但四档比例不同。
    let coins_changing: u64 = (1..=casts)
        .map(|seed| {
            cast_hexagram(seed, CastingMethod::Coins)
                .lines
                .iter()
                .filter(|line| line.changing)
                .count() as u64
        })
        .sum();
    let coins_share = coins_changing as f64 / (casts * 6) as f64;
    assert!(
        (coins_share - 0.25).abs() <= 0.02,
        "铜钱变爻率实测 {coins_share:.5} 偏离 1/4 超过 2%"
    );
}

/// 去掉 `seed` 字段之后的规范编码。
///
/// `HexagramReading::seed` 是**原样回传**的输入（契约 §9.2 + lead 的「u64 原样透传」决定），
/// 所以比较「截断后是否同卦」必须把这一位排除掉：卦体与种子回显是两件事。
fn canonical_body(reading: &HexagramReading) -> String {
    let text = canonical(reading);
    let (_, body) = text.split_once(';').expect("编码里一定有 seed 段");
    body.to_owned()
}

#[test]
fn seed_is_truncated_to_32_bits_like_the_legacy_mulberry32() {
    // 旧 `mulberry32` 第一行是 `let a = seed >>> 0`，所以 seed 与 seed+2^32 同卦。
    for seed in [1u64, 2, 3, 41, 123_456] {
        for method in [CastingMethod::Yarrow, CastingMethod::Coins] {
            let low = cast_hexagram(seed, method);
            let high = cast_hexagram(seed + (1 << 32), method);
            assert_eq!(
                canonical_body(&low),
                canonical_body(&high),
                "seed {seed} 与 seed+2^32 应当同卦（只有回显的 seed 字段不同）"
            );
            assert_eq!(low.seed, seed, "回显的 seed 必须原样是输入");
            assert_eq!(high.seed, seed + (1 << 32), "回显的 seed 必须原样是输入");
        }
    }
    // 高位不同的种子必须真的产生不同的卦体（截断不是把所有种子压成同一个）。
    assert_ne!(
        canonical_body(&cast_hexagram(1, CastingMethod::Yarrow)),
        canonical_body(&cast_hexagram(1 << 31, CastingMethod::Yarrow)),
        "截断不应把不同种子压成同一卦"
    );
}

#[test]
fn boundary_seeds_do_not_panic() {
    for seed in [0u64, 1, u64::MAX, u64::MAX - 1, 1 << 32, (1 << 32) - 1] {
        for method in [CastingMethod::Yarrow, CastingMethod::Coins] {
            let reading = cast_hexagram(seed, method);
            assert!((1..=64).contains(&reading.primary_index));
            assert!(reading.upper_trigram <= 7 && reading.lower_trigram <= 7);
        }
    }
}

#[test]
fn mulberry32_repeats_the_legacy_sequence_shape() {
    // 逐位一致性由 `ported_vectors.rs` 用 oracle 原始 u32 证明；这里只钉住
    // 「同种子同序列、不同种子不同序列」与「内部状态是 32 位」这两件事。
    let mut a = Mulberry32::new(20_241_116);
    let mut b = Mulberry32::new(20_241_116);
    let mut c = Mulberry32::new(20_241_117);
    let mut differs = false;
    for _ in 0..32 {
        let (x, y, z) = (a.next_u32(), b.next_u32(), c.next_u32());
        assert_eq!(x, y);
        if x != z {
            differs = true;
        }
    }
    assert!(differs, "相邻种子不应产生完全相同的序列");
    // 32 位截断：高 32 位不参与。
    let mut wide = Mulberry32::new(20_241_116 + (7 << 32));
    let mut narrow = Mulberry32::new(20_241_116);
    for _ in 0..8 {
        assert_eq!(wide.next_u32(), narrow.next_u32());
    }
}

#[test]
fn name_tables_cover_the_whole_domain_and_fall_back_quietly() {
    // 契约 §9.2 的只读表：八卦 0..=7、六十四卦 1..=64。
    let trigrams: Vec<&str> = (0..=7).map(trigram_name).collect();
    assert_eq!(
        trigrams,
        vec!["坤", "震", "坎", "兑", "艮", "离", "巽", "乾"],
        "八卦名必须按二进制序排列（乾 = 7、坤 = 0）"
    );
    assert_eq!(trigram_name(8), "坤", "越界上卦回落到坤，与旧 profile 一致");
    assert_eq!(trigram_name(u8::MAX), "坤");

    let mut names = Vec::new();
    for index in 1..=64u8 {
        let full = hexagram_name(index);
        let short = hexagram_short_name(index);
        assert!(!full.is_empty(), "卦序 {index} 没有全名");
        assert!(!short.is_empty(), "卦序 {index} 没有短名");
        names.push(full);
    }
    assert_eq!(names.len(), 64);
    assert_eq!(hexagram_name(1), "乾为天");
    assert_eq!(hexagram_short_name(1), "乾");
    assert_eq!(hexagram_name(64), "火水未济");
    // 越界：空串而不是 panic（契约 §9.5.6 的「不 panic」）。
    for index in [0u8, 65, 100, u8::MAX] {
        assert_eq!(hexagram_name(index), "");
        assert_eq!(hexagram_short_name(index), "");
    }
}
