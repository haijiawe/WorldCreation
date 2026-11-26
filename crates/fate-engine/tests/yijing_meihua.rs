//! 梅花易数起卦的合同测试（`verification.md` §11.3 / §11.5 的证明）。
//!
//! 三条链路各钉一组样例：
//!
//! * 时间起卦 [`cast_by_time`]：卦只由四个历数定，`seed` 不参与取卦；
//! * 数字起卦 [`cast_by_numbers`]：两个数定上下卦，两数之和定动爻；
//! * `seed → 卦` [`cast_meihua_from_seed`]：`cast_hexagram(seed, Meihua)` 的唯一映射。
//!
//! 期望值全部由**手算**给出（先天数 1 乾 2 兑 3 离 4 震 5 巽 6 坎 7 艮 8 坤），
//! 不是从实现里抄的；每条的算式写在注释里，可逐条复核。

use fate_engine::yijing::{
    CastMoment, CastingMethod, HexagramReading, cast_by_numbers, cast_by_time, cast_hexagram,
    cast_meihua_from_seed, hexagram_name, normalize_moving_line, normalize_ordinal,
    trigram_by_ordinal,
};

/// 手写规范编码：把一次梅花起卦压成可逐字节比较的 ASCII。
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
    out.push_str(&format!(
        "transformed={};",
        match reading.transformed_index {
            Some(index) => format!("{index}"),
            None => "none".to_owned(),
        }
    ));
    out
}

/// 六条数字起卦样例：`(上数, 下数, 上卦序, 下卦序, 动爻, 本卦, 之卦)`。
///
/// 算式逐条见注释；`上数 % 8 = 0` 记作先天数 8（坤），`两数之和 % 6 = 0` 记作第 6 爻。
const NUMBER_SAMPLES: [(u64, u64, u8, u8, u8, u8, u8); 6] = [
    // 1+1=2 动；先天 1 乾 / 1 乾 → 乾为天(1)；翻第 2 爻 → 天火同人(13)
    (1, 1, 7, 7, 2, 1, 13),
    // 8+8=16 ≡ 4 动；先天 8 坤 / 8 坤 → 坤为地(2)；翻第 4 爻（上卦初位）→ 雷地豫(16)
    (8, 8, 0, 0, 4, 2, 16),
    // 6+3=9 ≡ 3 动；先天 6 坎 / 3 离 → 水火既济(63)；翻第 3 爻 → 水雷屯(3)
    (6, 3, 2, 5, 3, 63, 3),
    // 8+1=9 ≡ 3 动；先天 8 坤 / 1 乾 → 地天泰(11)；翻第 3 爻 → 地泽临(19)
    (8, 1, 0, 7, 3, 11, 19),
    // 1+5=6 动；先天 1 乾 / 5 巽 → 天风姤(44)；翻第 6 爻 → 泽风大过(28)
    (1, 5, 7, 6, 6, 44, 28),
    // 4+5=9 ≡ 3 动；先天 4 震 / 5 巽 → 雷风恒(32)；翻第 3 爻 → 雷水解(40)
    (4, 5, 1, 6, 3, 32, 40),
];

#[test]
fn pinned_number_casts() {
    for (upper_number, lower_number, upper, lower, moving, primary, transformed) in NUMBER_SAMPLES {
        let reading = cast_by_numbers(7, upper_number, lower_number);
        assert_eq!(
            reading.upper_trigram, upper,
            "{upper_number}/{lower_number} 上卦"
        );
        assert_eq!(
            reading.lower_trigram, lower,
            "{upper_number}/{lower_number} 下卦"
        );
        assert_eq!(reading.changing_count, 1, "梅花恒出一个动爻");
        assert_eq!(
            &reading.changing_lines[..1],
            &[moving],
            "{upper_number}/{lower_number} 动爻"
        );
        assert_eq!(
            reading.primary_index, primary,
            "{upper_number}/{lower_number} 本卦"
        );
        assert_eq!(
            reading.transformed_index,
            Some(transformed),
            "{upper_number}/{lower_number} 之卦"
        );
        // 名字与卦序同源（非空且可查）。
        assert!(!hexagram_name(primary).is_empty());
        assert!(!hexagram_name(transformed).is_empty());
    }
}

#[test]
fn pinned_time_cast() {
    // 2024 + 2 + 4 = 2030，2030 % 8 = 6 → 先天数 6 坎（二进制序 2）作上卦；
    // 2030 + 17 = 2047，2047 % 8 = 7 → 先天数 7 艮（二进制序 4）作下卦；
    // 2047 % 6 = 1 → 第 1 爻动。上坎下艮 = 水山蹇(39)；翻初爻 → 水火既济(63)。
    let reading = cast_by_time(7, CastMoment::new(2024, 2, 4, 17));
    assert_eq!(reading.upper_trigram, 2);
    assert_eq!(reading.lower_trigram, 4);
    assert_eq!(reading.changing_count, 1);
    assert_eq!(&reading.changing_lines[..1], &[1]);
    assert_eq!(reading.primary_index, 39);
    assert_eq!(reading.transformed_index, Some(63));
    assert_eq!(hexagram_name(reading.primary_index), "水山蹇");
    assert_eq!(hexagram_name(63), "水火既济");

    // 换一个时刻必须换卦（避免「时间起卦其实不吃时刻」这类退化）。
    let other = cast_by_time(7, CastMoment::new(1991, 12, 31, 23));
    assert_ne!(
        canonical(&reading),
        canonical(&other),
        "不同时刻必须给出不同读数"
    );
}

#[test]
fn time_cast_is_set_by_the_moment_not_by_the_seed() {
    let moment = CastMoment::new(2024, 2, 4, 17);
    let base = cast_by_time(0, moment);
    for seed in [0u64, 1, 2, 7, 12345, u64::MAX] {
        let reading = cast_by_time(seed, moment);
        // 除了 seed 字段（原样回传以便回放），其余必须逐位相同。
        assert_eq!(reading.seed, seed, "seed 必须原样记进读数");
        let normalised = HexagramReading { seed: 0, ..reading };
        assert_eq!(normalised, base, "seed={seed}：时间起卦的卦只能由时刻决定");
    }
}

#[test]
fn meihua_readings_always_have_exactly_one_changing_line() {
    for upper_number in 1u64..=16 {
        for lower_number in 1u64..=16 {
            let reading = cast_by_numbers(3, upper_number, lower_number);
            assert_eq!(reading.changing_count, 1, "{upper_number}/{lower_number}");
            let moving = reading.changing_lines[0];
            assert!((1..=6).contains(&moving));
            // 恰好一爻 changing，且就是 moving。
            for line in &reading.lines {
                assert_eq!(line.changing, line.position == moving);
            }
            assert!(reading.transformed_index.is_some());
        }
    }
}

#[test]
fn meihua_lines_are_the_two_trigrams_stacked() {
    for (upper_number, lower_number, upper, lower, _, _, _) in NUMBER_SAMPLES {
        let reading = cast_by_numbers(7, upper_number, lower_number);
        // 初、二、三爻 = 下卦的 bit 0/1/2；四、五、上爻 = 上卦的 bit 0/1/2。
        for line in &reading.lines {
            let (trigram, bit) = if line.position <= 3 {
                (lower, line.position - 1)
            } else {
                (upper, line.position - 4)
            };
            assert_eq!(
                line.yang,
                (trigram >> bit) & 1 == 1,
                "{upper_number}/{lower_number}"
            );
        }
    }
}

#[test]
fn seed_drives_the_from_seed_form() {
    // cast_hexagram(seed, Meihua) 必须就是 cast_meihua_from_seed(seed)。
    for seed in [0u64, 1, 42, 12345, u64::MAX] {
        assert_eq!(
            cast_hexagram(seed, CastingMethod::Meihua),
            cast_meihua_from_seed(seed)
        );
    }

    // 它必须真的随 seed 变：取 300 个 seed，同卦不能只有一种。
    let mut distinct = std::collections::BTreeSet::new();
    for seed in 1u64..=300 {
        let reading = cast_meihua_from_seed(seed);
        assert_eq!(reading.changing_count, 1);
        distinct.insert((reading.primary_index, reading.changing_lines[0]));
    }
    assert!(
        distinct.len() > 100,
        "seed 必须真的参与定卦，实测只有 {} 种结果",
        distinct.len()
    );

    // 且同一 seed 恒得同一卦（纯函数）。
    for seed in 1u64..=50 {
        assert_eq!(cast_meihua_from_seed(seed), cast_meihua_from_seed(seed));
    }
}

#[test]
fn same_input_yields_the_same_bytes() {
    // 钉死一条数字起卦的规范字节。
    assert_eq!(
        canonical(&cast_by_numbers(7, 1, 1)),
        concat!(
            "seed=0000000000000007;",
            "index=1;",
            "upper=7;lower=7;",
            "1:10;2:11;3:10;4:10;5:10;6:10;",
            "transformed=13;",
        )
    );
}

#[test]
fn ordinals_follow_the_xiantian_table() {
    // 先天数 1 乾(7)、2 兑(3)、3 离(5)、4 震(1)、5 巽(6)、6 坎(2)、7 艮(4)、8 坤(0)。
    let expected = [7u8, 3, 5, 1, 6, 2, 4, 0];
    for (offset, want) in expected.into_iter().enumerate() {
        let ordinal = offset as i64 + 1;
        assert_eq!(trigram_by_ordinal(ordinal), want, "先天数 {ordinal}");
        assert_eq!(normalize_ordinal(ordinal), ordinal as u8);
    }

    // 取模：0 与 8 都是坤；负数走 rem_euclid（-1 ≡ 7 艮）。
    assert_eq!(normalize_ordinal(0), 8);
    assert_eq!(normalize_ordinal(8), 8);
    assert_eq!(normalize_ordinal(9), 1);
    assert_eq!(normalize_ordinal(-1), 7);
    assert_eq!(trigram_by_ordinal(0), 0);
    assert_eq!(trigram_by_ordinal(-1), 4);

    // 动爻：0 与 6 都是第 6 爻；负数同理。
    assert_eq!(normalize_moving_line(0), 6);
    assert_eq!(normalize_moving_line(6), 6);
    assert_eq!(normalize_moving_line(7), 1);
    assert_eq!(normalize_moving_line(-1), 5);
}

#[test]
fn integer_sums_do_not_overflow_on_extreme_moments() {
    // 旧 TS 用 f64 求和；本实现用 i64，极端历数也不丢精度、不 panic。
    let moment = CastMoment::new(i32::MAX, i32::MAX, i32::MAX, i32::MAX);
    let reading = cast_by_time(1, moment);
    assert_eq!(reading.changing_count, 1);
    assert!((1..=6).contains(&reading.changing_lines[0]));

    let moment = CastMoment::new(i32::MIN, i32::MIN, i32::MIN, i32::MIN);
    let reading = cast_by_time(1, moment);
    assert_eq!(reading.changing_count, 1);
    assert!((1..=6).contains(&reading.changing_lines[0]));
}
