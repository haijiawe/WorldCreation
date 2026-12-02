//! 紫微斗数：十二宫结构、十四主星唯一性、命身宫与安紫微星诀（公开口诀判据）。

mod common;

use common::chart_at;
use fate_engine::PALACE_COUNT;
use fate_engine::constants::{PALACE_NAMES, WUXING_JU, WUXING_JU_NAMES};
use fate_engine::ziwei::{
    ZIWEI_PALACE_COUNT, body_palace, destiny_palace, five_element_bureau, main_star_names,
    tianfu_star_position, ziwei_from_lunar, ziwei_star_position,
};

/// 代理农历的「日」由太阳黄经相对本节气起算点的进度决定，因此直接钉住
/// `TERM_LAMBDAS`（节气常数表）：
///
/// 立春 = 315°，之后每 0.9856° 为一日（整数截断）。
/// 2024-02-04 17:00（立春 16:27 已过，λ ≈ 315.014°）→ 正月初一；
/// 2024-02-10 17:00（λ ≈ 320.93°）→ 正月初七。
///
/// 若把 `TERM_LAMBDAS[0]` 从 315 改掉，这里的「日」会跳到别的值，命盘随之不等。
#[test]
fn ziwei_proxy_lunar_day_follows_solar_term_table() {
    let cases = [(2024u32, 2u32, 4u32, 1u8), (2024, 2, 10, 7)];
    for (year, month, day, expected_lunar_day) in cases {
        let chart = chart_at(year, month, day, 17, 0);
        let bazi = &chart.bazi;
        // 立春已过 → 节令月为寅 → 代理农历月 1。
        assert_eq!(bazi.month_pillar.branch, 2, "寅月");
        let expected = ziwei_from_lunar(
            bazi.year_pillar.stem,
            1,
            expected_lunar_day,
            bazi.hour_pillar.branch,
            bazi.year_pillar.stem.is_multiple_of(2),
        );
        assert_eq!(
            chart.ziwei.as_ref().expect("earth projection"),
            &expected,
            "{year}-{month:02}-{day:02}: 代理农历应为正月初{expected_lunar_day}"
        );
    }
}

/// 一组覆盖不同年代/时支/年份的输入，用于结构性断言。
fn sample_inputs() -> Vec<(u32, u32, u32, u8, u8)> {
    vec![
        (1893, 12, 26, 8, 0),
        (1887, 10, 31, 12, 0),
        (1711, 9, 25, 0, 30),
        (1949, 10, 1, 15, 0),
        (2000, 1, 1, 0, 0),
        (2020, 6, 1, 20, 0),
        (2024, 2, 4, 17, 0),
        (2024, 3, 15, 23, 30),
        (1976, 9, 9, 16, 0),
        (2023, 12, 31, 23, 59),
    ]
}

/// 局号 2..=6 在局名里写作汉字数字（「水二局」「木三局」…），不是阿拉伯数字。
const BUREAU_NUMERALS: [&str; 5] = ["二", "三", "四", "五", "六"];

/// 十二宫恒为 12 个，索引 0..=11 连续，宫名与常量表逐位相等。
#[test]
fn palaces_are_always_twelve_with_canonical_names() {
    assert_eq!(ZIWEI_PALACE_COUNT, 12);
    assert_eq!(PALACE_COUNT, 12);
    for (year, month, day, hour, minute) in sample_inputs() {
        let chart = chart_at(year, month, day, hour, minute);
        let ziwei = chart.ziwei.as_ref().expect("earth projection yields ziwei");
        assert_eq!(
            ziwei.palaces.len(),
            12,
            "twelve palaces for {year}-{month:02}-{day:02} {hour:02}:{minute:02}"
        );
        for (expected_index, palace) in ziwei.palaces.iter().enumerate() {
            assert_eq!(usize::from(palace.index), expected_index);
            assert_eq!(palace.name, PALACE_NAMES[expected_index]);
        }
        // 索引 0 必是命宫。
        assert_eq!(ziwei.palaces[0].name, "命宫");
        assert!(usize::from(ziwei.body_palace) < 12);
        assert_eq!(
            usize::from(ziwei.palaces[usize::from(ziwei.body_palace)].index),
            usize::from(ziwei.body_palace)
        );
    }
}

/// 十四主星在每张盘里**各出现且仅出现一次**（不重不漏），且集合等于常量表。
#[test]
fn main_stars_are_unique_and_complete() {
    let expected = main_star_names();
    assert_eq!(expected.len(), 14, "紫微星系 6 + 天府星系 8");
    for (year, month, day, hour, minute) in sample_inputs() {
        let chart = chart_at(year, month, day, hour, minute);
        let ziwei = chart.ziwei.as_ref().expect("earth projection yields ziwei");
        let mut placed: Vec<&'static str> = Vec::new();
        for palace in &ziwei.palaces {
            for star in &palace.stars {
                assert!(
                    !placed.contains(star),
                    "star {star} placed twice for {year}-{month:02}-{day:02}"
                );
                placed.push(star);
            }
        }
        placed.sort_unstable();
        let mut wanted = expected.clone();
        wanted.sort_unstable();
        assert_eq!(placed, wanted, "all fourteen main stars, each exactly once");
    }
}

/// 命宫诀：寅起正月，顺数至生月；再从生月起子时，**逆**数至生时。
#[test]
fn destiny_palace_follows_published_rule() {
    // (生月, 生时支) → 命宫宫位（1 = 子、3 = 寅）
    let cases = [
        (1u8, 0u8, 3u8), // 正月子时 → 寅
        (1, 1, 2),       // 正月丑时 → 丑
        (1, 11, 4),      // 正月亥时 → 卯
        (2, 0, 4),       // 二月子时 → 卯
        (12, 0, 2),      // 十二月子时 → 丑
        (6, 6, 2),       // 六月午时 → 丑（未宫起子时逆数至午）
    ];
    for (month, hour_branch, expected) in cases {
        assert_eq!(
            destiny_palace(month, hour_branch),
            expected,
            "命宫 for month {month}, hour branch {hour_branch}"
        );
    }
}

/// 身宫诀：寅起正月，顺数至生月；再从生月起子时，**顺**数至生时。
#[test]
fn body_palace_follows_published_rule() {
    let cases = [
        (1u8, 0u8, 3u8), // 正月子时 → 寅
        (1, 1, 4),       // 正月丑时 → 卯
        (1, 11, 2),      // 正月亥时 → 丑
        (2, 0, 4),       // 二月子时 → 卯
        (12, 0, 2),      // 十二月子时 → 丑
    ];
    for (month, hour_branch, expected) in cases {
        assert_eq!(
            body_palace(month, hour_branch),
            expected,
            "身宫 for month {month}, hour branch {hour_branch}"
        );
    }
    // 身宫与命宫在子/午时重合，其余时支分离。
    assert_eq!(destiny_palace(1, 0), body_palace(1, 0));
    assert_ne!(destiny_palace(1, 3), body_palace(1, 3));
}

/// 安紫微星诀：五局「初一」的落宫锚点（公开口诀）。
///
/// 水二局初一在丑、木三局初一在辰、金四局初一在亥、土五局初一在午、火六局初一在酉。
#[test]
fn ziwei_star_first_day_anchors_per_bureau() {
    let cases = [(2u8, 2u8), (3, 5), (4, 12), (5, 7), (6, 10)];
    for (bureau, expected_position) in cases {
        assert_eq!(
            ziwei_star_position(1, bureau),
            expected_position,
            "bureau {bureau} day 1 must place 紫微 at palace {expected_position}"
        );
    }
    // 日数递增时落宫必须始终落在 1..=12。
    for bureau in 2..=6u8 {
        for day in 1..=30u8 {
            let position = ziwei_star_position(day, bureau);
            assert!((1..=12).contains(&position), "position out of range");
        }
    }
}

/// 安紫微星诀的「整除日」分支：农历日恰为局数整数倍时，
/// 从寅宫（宫位 3）起顺数 `日/局` 个宫位——即 `((1 + 商) % 12) + 1`。
///
/// 这条规则独立于实现书写（旧工程 `utils.ts:123-145` 的 `remainder === 0` 分支），
/// 用它对「布星起点」做回归保护：起点从寅改成卯，此测试立刻红。
#[test]
fn ziwei_division_days_count_from_yin() {
    for bureau in 2..=6u8 {
        let ju = i64::from(bureau);
        for quotient in 1..=(30 / ju) {
            let day = u8::try_from(quotient * ju).unwrap();
            let expected = u8::try_from((1 + quotient).rem_euclid(12) + 1).unwrap();
            assert_eq!(
                ziwei_star_position(day, bureau),
                expected,
                "局 {bureau} 的第 {day} 日应从寅起顺数 {quotient} 宫"
            );
        }
    }
}

/// 天府与紫微以寅申为轴对称：紫微在子→天府在辰，紫微在丑→天府在卯。
#[test]
fn tianfu_mirrors_ziwei() {
    assert_eq!(tianfu_star_position(1), 5, "紫微在子 → 天府在辰");
    assert_eq!(tianfu_star_position(2), 4, "紫微在丑 → 天府在卯");
    assert_eq!(tianfu_star_position(5), 1, "紫微在辰 → 天府在子");
    assert_eq!(tianfu_star_position(7), 11, "紫微在午 → 天府在戌");
}

/// 五行局只取 {2,3,4,5,6}，且与纳音五行表一致；同输入恒得同一局。
#[test]
fn five_element_bureau_matches_bureau_table() {
    let mut seen = [false; 7];
    for year_stem in 0..10u8 {
        for destiny in 1..=12u8 {
            let (element, bureau) = five_element_bureau(year_stem, destiny);
            assert!(usize::from(element) < 5);
            assert_eq!(bureau, WUXING_JU[usize::from(element)]);
            assert!((2..=6).contains(&bureau), "bureau must be 2..=6");
            assert!(
                WUXING_JU_NAMES[usize::from(element)]
                    .contains(BUREAU_NUMERALS[usize::from(bureau) - 2]),
                "局名 {:?} 应含汉字数字 {}",
                WUXING_JU_NAMES[usize::from(element)],
                BUREAU_NUMERALS[usize::from(bureau) - 2]
            );
            assert_eq!((element, bureau), five_element_bureau(year_stem, destiny));
            seen[usize::from(bureau)] = true;
        }
    }
    for (bureau, reachable) in seen.iter().enumerate().skip(2) {
        assert!(*reachable, "bureau {bureau} must be reachable");
    }
}

/// 顺行/逆行的宫位映射互为镜像：`forward[i]` 的星 == `backward[(12 - i) % 12]` 的星。
#[test]
fn forward_and_backward_palaces_are_mirrored() {
    for lunar_month in 1..=12u8 {
        for lunar_day in [1u8, 5, 15, 28, 30] {
            let forward = ziwei_from_lunar(0, lunar_month, lunar_day, 3, true);
            let backward = ziwei_from_lunar(0, lunar_month, lunar_day, 3, false);
            assert_eq!(forward.palaces.len(), 12);
            assert_eq!(backward.palaces.len(), 12);
            for (index, palace) in forward.palaces.iter().enumerate() {
                let mirror = (12 - index) % 12;
                let mut left = palace.stars.clone();
                let mut right = backward.palaces[mirror].stars.clone();
                left.sort_unstable();
                right.sort_unstable();
                assert_eq!(
                    left, right,
                    "palace {index} must mirror palace {mirror} for month {lunar_month}"
                );
            }
        }
    }
}

/// `ziwei_from_lunar` 是全整数纯函数：同参数多次调用逐位相等，且输入夹取不 panic。
#[test]
fn ziwei_from_lunar_is_pure_and_clamps() {
    let first = ziwei_from_lunar(6, 4, 10, 5, true);
    let second = ziwei_from_lunar(6, 4, 10, 5, true);
    assert_eq!(first, second);
    // 越界的月/日/时支按夹取处理，不 panic、仍是 12 宫。
    let extreme = ziwei_from_lunar(99, 0, 0, 200, true);
    assert_eq!(extreme.palaces.len(), 12);
    let extreme_high = ziwei_from_lunar(99, 250, 250, 200, false);
    assert_eq!(extreme_high.palaces.len(), 12);
}

/// 命盘里的身宫索引与「身宫诀」一致（用代理农历月核对）。
#[test]
fn body_palace_index_agrees_with_formula() {
    for (year, month, day, hour, minute) in sample_inputs() {
        let chart = chart_at(year, month, day, hour, minute);
        let ziwei = chart.ziwei.as_ref().expect("earth projection yields ziwei");
        // 代理农历月 = 节令月（寅月 = 1）；时支来自时柱。
        let proxy_month =
            u8::try_from((i64::from(chart.bazi.month_pillar.branch) + 10).rem_euclid(12) + 1)
                .unwrap();
        let hour_branch = chart.bazi.hour_pillar.branch;
        let destiny = destiny_palace(proxy_month, hour_branch);
        let body = body_palace(proxy_month, hour_branch);
        let forward = chart.bazi.year_pillar.stem.is_multiple_of(2);
        let diff = (i64::from(body) - i64::from(destiny)).rem_euclid(12);
        let expected_index = if forward {
            diff
        } else {
            (12 - diff).rem_euclid(12)
        };
        assert_eq!(
            i64::from(ziwei.body_palace),
            expected_index,
            "body palace index for {year}-{month:02}-{day:02} {hour:02}:{minute:02}"
        );
    }
}
