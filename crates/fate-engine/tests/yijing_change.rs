//! 变卦（之卦）与变易链的合同测试（`verification.md` §11.3 / §11.5 的证明）。
//!
//! 分工：
//!
//! * 本文件证明**结构**（之卦 = 翻转全部动爻、变易链逐爻累积、纪元夹取、四种时局判定）；
//! * `verify` 样例同时**钉死** 6 条 `(seed → 本卦 / 动爻 / 之卦)` 的逐位输出，
//!   以及同一输入的字节级可复现（`canonical`）。
//!
//! 样例的六爻阴阳与动爻掩码由**独立的 Python 复刻**（`mulberry32` + 蓍草阈值）算出，
//! 不是从被测实现里抄来的：`scripts` 不落盘，但种子/爻型在下面的表里可逐条复核。

use fate_engine::yijing::{
    CastingMethod, HexagramReading, SituationKind, cast_hexagram, change, era_hexagram_at,
    hexagram_name, hexagram_of_lines, primal_hex_evolution, situation_verdict,
};

/// 手写规范编码：把一次读数压成可逐字节比较的 ASCII（含动爻与之卦）。
fn canonical(reading: &HexagramReading) -> String {
    let mut out = String::with_capacity(128);
    out.push_str(&format!("seed={:016x};", reading.seed));
    out.push_str(&format!("index={};", reading.primary_index));
    out.push_str(&format!(
        "upper={};lower={};",
        reading.upper_trigram, reading.lower_trigram
    ));
    for line in &reading.lines {
        out.push_str(&format!(
            "{}:{}{};",
            line.position,
            u8::from(line.yang),
            u8::from(line.changing)
        ));
    }
    let used = usize::from(reading.changing_count);
    out.push_str(&format!(
        "changing={:?};count={};",
        &reading.changing_lines[..used],
        reading.changing_count
    ));
    out.push_str(&format!(
        "transformed={};",
        match reading.transformed_index {
            Some(index) => format!("{index}"),
            None => "none".to_owned(),
        }
    ));
    out
}

/// 六条取样：`(seed, 本卦序, 动爻位, 之卦序)`。
///
/// 六爻阴阳与动爻掩码由独立复刻算出：`seed=2` 六爻全静、`seed=4` 一动、
/// `seed=3` 二动、`seed=1` 三动、`seed=12` 四动、`seed=146` 五动、`seed=910` 六动。
/// 覆盖 0..=6 全部动爻数。
const SAMPLES: [(u64, u8, &[u8], Option<u8>); 7] = [
    (2, 46, &[], None),
    (4, 28, &[4], Some(48)),
    (3, 50, &[2, 4], Some(52)),
    (1, 4, &[2, 4, 5], Some(12)),
    (12, 61, &[2, 4, 5, 6], Some(51)),
    (146, 11, &[1, 2, 3, 4, 5], Some(45)),
    (910, 9, &[1, 2, 3, 4, 5, 6], Some(16)),
];

#[test]
fn pinned_samples_cover_every_changing_count() {
    for (seed, primary, changing, transformed) in SAMPLES {
        let reading = cast_hexagram(seed, CastingMethod::Yarrow);
        assert_eq!(reading.primary_index, primary, "seed={seed} 本卦");
        assert_eq!(
            reading.changing_count as usize,
            changing.len(),
            "seed={seed} 动爻数"
        );
        assert_eq!(
            &reading.changing_lines[..changing.len()],
            changing,
            "seed={seed} 动爻位（必须升序）"
        );
        assert_eq!(
            &reading.changing_lines[changing.len()..],
            &[0u8; 6][..6 - changing.len()],
            "seed={seed} 未用槽位必须补 0"
        );
        assert_eq!(reading.transformed_index, transformed, "seed={seed} 之卦");
        assert_eq!(reading.transformed_index.is_some(), !changing.is_empty());
        assert_eq!(reading.has_changing_lines(), !changing.is_empty());
        // 名字表与卦序同源：名字不是空串，且之卦名字可查。
        assert!(!hexagram_name(reading.primary_index).is_empty());
        if let Some(index) = reading.transformed_index {
            assert!(!hexagram_name(index).is_empty());
        }
    }
}

#[test]
fn transformed_equals_flip_of_all_changing_lines() {
    for (seed, _, _, _) in SAMPLES {
        let reading = cast_hexagram(seed, CastingMethod::Yarrow);
        let Some(flipped) = reading.transformed_line_yang() else {
            assert_eq!(reading.changing_count, 0, "seed={seed} 无动爻必无之卦");
            continue;
        };
        // 逐爻：阳爻翻成阴、阴爻翻成阳，且只有动爻被翻。
        for (offset, line) in reading.lines.iter().enumerate() {
            let expected = line.yang ^ line.changing;
            assert_eq!(
                flipped[offset],
                expected,
                "seed={seed} 第 {} 爻",
                offset + 1
            );
        }
        // 之卦卦序必须由翻转后的六爻反查得到（不存在写死卦序的通路）。
        assert_eq!(Some(hexagram_of_lines(flipped)), reading.transformed_index);
    }
}

#[test]
fn change_chain_flips_one_line_per_link() {
    for (seed, primary, changing, transformed) in SAMPLES {
        let reading = cast_hexagram(seed, CastingMethod::Yarrow);
        let chain = primal_hex_evolution(&reading);

        assert_eq!(
            chain.len(),
            changing.len() + 1,
            "seed={seed} 链长 = 动爻数 + 1"
        );
        assert_eq!(chain[0].era, 0);
        assert_eq!(chain[0].index, primary, "seed={seed} 链首 = 本卦");
        assert_eq!(
            chain[0].changed_line, None,
            "seed={seed} 链首没有「刚变的爻」"
        );

        // 每一环都在上一环基础上再翻一爻，且翻的正是该环记录的爻位。
        for (offset, link) in chain.iter().skip(1).enumerate() {
            assert_eq!(link.era, offset as u8 + 1);
            assert_eq!(link.changed_line, Some(changing[offset]));
        }
        // 链尾 = 之卦（无动爻时链短到只有本卦一环）。
        let last = chain.last().expect("链恒非空");
        assert_eq!(last.changed_line, changing.last().copied());
        assert_eq!(
            last.index,
            transformed.unwrap_or(primary),
            "seed={seed} 链尾 = 之卦"
        );
    }
}

#[test]
fn quiet_reading_has_a_single_link() {
    let reading = cast_hexagram(2, CastingMethod::Yarrow);
    assert_eq!(reading.changing_count, 0);
    let chain = primal_hex_evolution(&reading);
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].index, reading.primary_index);
    // 无论纪元多大，全静的卦永远停在链首。
    for era in [-100, -1, 0, 1, 6, 10_000] {
        assert_eq!(era_hexagram_at(&reading, era).index, reading.primary_index);
    }
}

#[test]
fn era_hexagram_at_clamps_both_ends() {
    let reading = cast_hexagram(1, CastingMethod::Yarrow); // 3 动，链长 4
    let chain = primal_hex_evolution(&reading);
    assert_eq!(chain.len(), 4);
    assert_eq!(era_hexagram_at(&reading, -7).era, 0);
    assert_eq!(era_hexagram_at(&reading, -7).index, chain[0].index);
    assert_eq!(era_hexagram_at(&reading, 0).era, 0);
    assert_eq!(era_hexagram_at(&reading, 2).index, chain[2].index);
    assert_eq!(era_hexagram_at(&reading, 3).index, chain[3].index);
    assert_eq!(era_hexagram_at(&reading, 999).era, 3);
    assert_eq!(era_hexagram_at(&reading, 999).index, chain[3].index);
}

#[test]
fn situation_verdict_covers_all_four_kinds() {
    let primal = cast_hexagram(1, CastingMethod::Yarrow); // 4 山水蒙，链 [4, 23, 35, 12]
    let chain = primal_hex_evolution(&primal);
    assert_eq!(chain.len(), 4);

    // 1. 无卦：任一侧缺。
    for verdict in [
        situation_verdict(None, Some(&primal)),
        situation_verdict(Some(&primal), None),
        situation_verdict(None, None),
    ] {
        assert_eq!(verdict.kind, SituationKind::NoHexagram);
        assert_eq!(verdict.era, None);
    }
    assert_eq!(
        situation_verdict(None, Some(&primal)).situation_index,
        None,
        "时局缺卦时 situation_index 为 None"
    );
    assert_eq!(
        situation_verdict(Some(&primal), None).situation_index,
        Some(4),
        "缺本卦时仍能报出时局的卦序"
    );

    // 2. 合道：时局就是本卦。
    let verdict = situation_verdict(Some(&primal), Some(&primal));
    assert_eq!(verdict.kind, SituationKind::Harmonious);
    assert_eq!(verdict.era, Some(0));
    assert_eq!(verdict.situation_index, Some(4));

    // 3. 变易已至：时局落在链上第 2 环（卦序 35）。
    let arriving = HexagramReading {
        primary_index: chain[2].index,
        ..primal
    };
    let verdict = situation_verdict(Some(&arriving), Some(&primal));
    assert_eq!(verdict.kind, SituationKind::ChangingArrived);
    assert_eq!(verdict.era, Some(2));
    assert_eq!(verdict.situation_index, Some(35));

    // 4. 乖离：时局不在这条链上（拿链尾 + 1 找一个必然不在 [4,23,35,12] 里的卦）。
    let divergent = HexagramReading {
        primary_index: 1,
        ..primal
    };
    let verdict = situation_verdict(Some(&divergent), Some(&primal));
    assert_eq!(verdict.kind, SituationKind::Divergent);
    assert_eq!(verdict.era, None);
    assert_eq!(verdict.situation_index, Some(1));
}

#[test]
fn same_input_yields_the_same_bytes() {
    for (seed, _, _, _) in SAMPLES {
        let first = cast_hexagram(seed, CastingMethod::Yarrow);
        let second = cast_hexagram(seed, CastingMethod::Yarrow);
        assert_eq!(first, second, "seed={seed} 两次掷卦必须逐位相同");
        assert_eq!(
            canonical(&first),
            canonical(&second),
            "seed={seed} 规范字节"
        );
        // 链也必须是纯函数。
        assert_eq!(primal_hex_evolution(&first), primal_hex_evolution(&second));
    }

    // 钉死一条：跨进程、跨平台都应得到这一串字节。
    assert_eq!(
        canonical(&cast_hexagram(1, CastingMethod::Yarrow)),
        concat!(
            "seed=0000000000000001;",
            "index=4;",
            "upper=4;lower=2;",
            "1:00;2:11;3:00;4:01;5:01;6:10;",
            "changing=[2, 4, 5];count=3;",
            "transformed=12;",
        )
    );
}

#[test]
fn chain_max_is_reachable_and_bounded() {
    // 六爻全动：链长 7 = ERA_CHAIN_MAX。
    let reading = cast_hexagram(910, CastingMethod::Yarrow);
    assert_eq!(reading.changing_count, 6);
    assert_eq!(primal_hex_evolution(&reading).len(), change::ERA_CHAIN_MAX);

    // 全枚举：任何读数的链长都不超过上界，且恰好等于动爻数 + 1。
    for method in [CastingMethod::Yarrow, CastingMethod::Coins] {
        for seed in 1u64..=2000 {
            let reading = cast_hexagram(seed, method);
            let chain = primal_hex_evolution(&reading);
            assert!(chain.len() <= change::ERA_CHAIN_MAX);
            assert_eq!(chain.len(), usize::from(reading.changing_count) + 1);
        }
    }
}
