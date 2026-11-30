//! 两个块函数的 Random123 公布已知答案测试。
//!
//! # 来源
//!
//! 下面的每个向量都是从上游 Random123 仓库
//! （DEShawResearch/random123）机械复制而来 —— 既不是本 crate 生成的，也不是
//! 手工录入的。`tests/data/kat_vectors_data.rs` 由解析那两个公布文件
//! 生成：
//!
//! * `https://raw.githubusercontent.com/DEShawResearch/random123/main/tests/kat_vectors`
//!   —— 当前较小、也「更好」的那一套：8 885 字节，每个生成器 3 个向量，
//!   最后被提交 `d8a0c25e49992685c0b9d91b553c1d04f81b6b4b` 修改（2021-01-17）。
//! * `https://raw.githubusercontent.com/DEShawResearch/random123/main/tests/old_kat_vectors`
//!   —— 历史那一套：658 565 字节、5 339 行，其中 52 行是
//!   `philox4x32 10`，130 行是 `threefry4x32 20`。
//!
//! 每条公布行的形式是
//!
//! ```text
//! <generator> <rounds> <counter words...> <key words...> <expected words...>
//! ```
//!
//! 解析器剥掉前两个字段，把剩余各字重新分组为
//! `(counter, key, expected)`。下面的计数是被断言的，因此一个被截断或
//! 解析错的数据文件会让测试失败，而不是悄悄什么也没测。
//!
//! 如实记录的注意点：`old_kat_vectors` 文件本身警告说它的向量
//! “don't exercise the key bits as well as they might”，这正是
//! 上游补充那套较小的 `kat_vectors` 的原因。这里两套都用；
//! 三个经典向量与历史向量分开断言。
//!
//! # 为什么这测的是正确的那一层
//!
//! 块函数被直接调用，不涉及 `RngKey`、不涉及派生、也不涉及
//! 浮点。键派生层的 bug 在这里无法掩盖块函数的 bug，
//! 自造 golden 也无法让一个错误的块函数通过。

use world_rng::philox;
use world_rng::threefry;

include!("data/kat_vectors_data.rs");

#[test]
fn vector_tables_are_complete() {
    // 防止数据文件被截断或解析错：这些计数就是公布文件中
    // 匹配行的数量。
    assert_eq!(PHILOX_KAT_VECTORS.len(), 3);
    assert_eq!(PHILOX_OLD_KAT_VECTORS.len(), 52);
    assert_eq!(THREEFRY_KAT_VECTORS.len(), 3);
    assert_eq!(THREEFRY_OLD_KAT_VECTORS.len(), 130);
}

/// 六个经典向量，从公布的 `tests/kat_vectors` 文件手工抄录
/// （URL 见模块文档），并刻意与生成表保持独立。
///
/// `generated_tables_agree_with_the_canonical_literals` 断言生成表恰好携带
/// 这些值，因此表生成器里的 bug 无法悄悄削弱经典集合：
/// 块函数必须同时复现字面量与生成表。
const CANONICAL_PHILOX: [([u32; 4], [u32; 2], [u32; 4]); 3] = [
    (
        [0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000],
        [0x0000_0000, 0x0000_0000],
        [0x6627_e8d5, 0xe169_c58d, 0xbc57_ac4c, 0x9b00_dbd8],
    ),
    (
        [0xffff_ffff, 0xffff_ffff, 0xffff_ffff, 0xffff_ffff],
        [0xffff_ffff, 0xffff_ffff],
        [0x408f_276d, 0x41c8_3b0e, 0xa20b_c7c6, 0x6d54_51fd],
    ),
    (
        [0x243f_6a88, 0x85a3_08d3, 0x1319_8a2e, 0x0370_7344],
        [0xa409_3822, 0x299f_31d0],
        [0xd16c_fe09, 0x94fd_cceb, 0x5001_e420, 0x2412_6ea1],
    ),
];

const CANONICAL_THREEFRY: [([u32; 4], [u32; 4], [u32; 4]); 3] = [
    (
        [0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000],
        [0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000],
        [0x9c6c_a96a, 0xe17e_ae66, 0xfc10_ecd4, 0x5256_a7d8],
    ),
    (
        [0xffff_ffff, 0xffff_ffff, 0xffff_ffff, 0xffff_ffff],
        [0xffff_ffff, 0xffff_ffff, 0xffff_ffff, 0xffff_ffff],
        [0x2a88_1696, 0x5701_2287, 0xf6c7_446e, 0xa16a_6732],
    ),
    (
        [0x243f_6a88, 0x85a3_08d3, 0x1319_8a2e, 0x0370_7344],
        [0xa409_3822, 0x299f_31d0, 0x082e_fa98, 0xec4e_6c89],
        [0x59cd_1dbb, 0xb887_9579, 0x86b5_d00c, 0xac8b_6d84],
    ),
];

#[test]
fn canonical_vectors_match_hard_coded_literals() {
    assert_eq!(CANONICAL_PHILOX.len(), PHILOX_KAT_VECTORS.len());
    assert_eq!(CANONICAL_THREEFRY.len(), THREEFRY_KAT_VECTORS.len());

    for (index, (counter, key, expected)) in CANONICAL_PHILOX.iter().enumerate() {
        let actual = philox::philox4x32_10(*counter, *key);
        assert_eq!(
            actual, *expected,
            "philox4x32-10 canonical literal {index}: counter={counter:08x?} key={key:08x?}"
        );
    }

    for (index, (counter, key, expected)) in CANONICAL_THREEFRY.iter().enumerate() {
        let actual = threefry::threefry4x32_20(*counter, *key);
        assert_eq!(
            actual, *expected,
            "threefry4x32-20 canonical literal {index}: counter={counter:08x?} key={key:08x?}"
        );
    }
}

#[test]
fn generated_tables_agree_with_the_canonical_literals() {
    for (index, (counter, key, expected)) in CANONICAL_PHILOX.iter().enumerate() {
        let generated = &PHILOX_KAT_VECTORS[index];
        assert_eq!(
            (generated.0, generated.1, generated.2),
            (*counter, *key, *expected),
            "generated philox table entry {index} disagrees with the hand-written literal"
        );
    }

    for (index, (counter, key, expected)) in CANONICAL_THREEFRY.iter().enumerate() {
        let generated = &THREEFRY_KAT_VECTORS[index];
        assert_eq!(
            (generated.0, generated.1, generated.2),
            (*counter, *key, *expected),
            "generated threefry table entry {index} disagrees with the hand-written literal"
        );
    }
}

#[test]
fn philox4x32_10_matches_published_kat_vectors() {
    for (index, (counter, key, expected)) in PHILOX_KAT_VECTORS.iter().enumerate() {
        let actual = philox::philox4x32_10(*counter, *key);
        assert_eq!(
            actual, *expected,
            "philox4x32-10 canonical kat_vectors entry {index}: counter={counter:08x?} key={key:08x?}"
        );
    }
}

#[test]
fn threefry4x32_20_matches_published_kat_vectors() {
    for (index, (counter, key, expected)) in THREEFRY_KAT_VECTORS.iter().enumerate() {
        let actual = threefry::threefry4x32_20(*counter, *key);
        assert_eq!(
            actual, *expected,
            "threefry4x32-20 canonical kat_vectors entry {index}: counter={counter:08x?} key={key:08x?}"
        );
    }
}

#[test]
fn philox4x32_10_matches_published_old_kat_vectors() {
    for (index, (counter, key, expected)) in PHILOX_OLD_KAT_VECTORS.iter().enumerate() {
        let actual = philox::philox4x32_10(*counter, *key);
        assert_eq!(
            actual, *expected,
            "philox4x32-10 old_kat_vectors entry {index}: counter={counter:08x?} key={key:08x?}"
        );
    }
}

#[test]
fn threefry4x32_20_matches_published_old_kat_vectors() {
    for (index, (counter, key, expected)) in THREEFRY_OLD_KAT_VECTORS.iter().enumerate() {
        let actual = threefry::threefry4x32_20(*counter, *key);
        assert_eq!(
            actual, *expected,
            "threefry4x32-20 old_kat_vectors entry {index}: counter={counter:08x?} key={key:08x?}"
        );
    }
}

#[test]
fn with_rounds_ten_equals_the_frozen_default() {
    for (counter, key, _) in PHILOX_KAT_VECTORS.iter() {
        assert_eq!(
            philox::philox4x32_with_rounds(*counter, *key, 10),
            philox::philox4x32_10(*counter, *key),
            "philox4x32 R=10 must equal the frozen default"
        );
    }
    assert_eq!(philox::ROUNDS, 10);
    assert_eq!(threefry::ROUNDS, 20);
}

#[test]
fn a_different_round_count_produces_a_different_block() {
    // 不是正确性断言，而是记录轮数是承重的：
    // 这正是变异实验所利用的性质。
    let (counter, key, expected) = PHILOX_KAT_VECTORS[0];
    let nine = philox::philox4x32_with_rounds(counter, key, 9);
    assert_ne!(
        nine, expected,
        "nine rounds must not reproduce the ten-round vector"
    );
}

#[test]
fn block_functions_are_pure_across_call_order() {
    // 相同的输入以不同顺序给出必须得到相同的输出：块函数
    // 没有内部状态。
    let forward: Vec<[u32; 4]> = PHILOX_OLD_KAT_VECTORS
        .iter()
        .map(|(counter, key, _)| philox::philox4x32_10(*counter, *key))
        .collect();
    let mut backward = Vec::new();
    for (counter, key, _) in PHILOX_OLD_KAT_VECTORS.iter().rev() {
        backward.push(philox::philox4x32_10(*counter, *key));
    }
    backward.reverse();
    assert_eq!(forward, backward);
}
