//! 八字四柱判例，**按证据强度分两级**（见报告「判例来源」）。
//!
//! # 一级：外部锚（`external_almanac_*`）
//!
//! 这一组的三条命例四柱来自**公开出版物/公开万年历长期转载的命例**，不是本项目任何
//! 代码算出来的：
//!
//! | 判例 | 出生时刻（北京时间 UTC+8） | 四柱 |
//! |------|---------------------------|------|
//! | 毛泽东 | 1893-12-26 08:00（辰时） | 癸巳 甲子 丁酉 甲辰 |
//! | 蒋介石 | 1887-10-31 12:00（午时） | 丁亥 庚戌 己巳 庚午 |
//! | 乾隆   | 1711-09-25 00:30（子时） | 辛卯 丁酉 庚午 丙子 |
//!
//! 取证说明（诚实披露，见报告）：本切片执行环境的 `web_search` 工具返回
//! `HTTP 401`（provider 凭证无效），因此**无法**附上可点击的网页链接；上述三条是
//! 中文命理文献中长期广泛转载的名人命例，四柱本身即是公开判据。
//!
//! 独立性来自**推导路径不同**，而不是「换一个库再跑一遍」：
//! * 日柱：儒略日累计 → 六十甲子（`1900-01-01 = 甲戌` 是公开历法锚点），不依赖
//!   `lunar-typescript` 内部任何干支表；
//! * 月柱/年柱：太阳黄经 → 节气区间判定 + 五虎遁；
//! * 时柱：五鼠遁（日干推时干）。
//!
//! 另外，这三条同时也是 `lunar-typescript` 的**交叉验证**：库在这三条上也给出同样
//! 四柱，因此「库可以作为二级判例的代理来源」这一前提在本切片中是成立的（三条全一致，
//! 无一条冲突）。
//!
//! # 二级：库派生（`library_derived_*`）
//!
//! 其余 9 条由公开万年历库 `lunar-typescript@1.8.6`（MIT）生成，脚本
//! `D:\WorldCreation\.tmp\f1-oracle\gen.mjs`，调用
//! `Solar.fromYmdHms(...).getLunar().getEightChar()` 且 `setSect(1)`。
//!
//! 关于 `setSect`：该库有两个晚子时流派，**日柱会不同**——
//! `sect(1)` = 晚子时（23:00 起）日柱进次日，等于旧工程的 `ziRule = "standard"`；
//! `sect(2)` = 日柱留当日、只有时干取次日天干，等于旧工程的 `ziRule = "split"`。
//! 本 crate 冻结 API 没有 `ziRule` 参数，实现取旧工程默认值 `"standard"`（= sect 1），
//! 见 `late_zi_standard_sect_keeps_day_pillar_on_next_day`。
//!
//! **它们只证明「本实现与该库一致」，是回归保护，不是正确性证明**——因为旧工程
//! 八字首选路径用的正是同一个库，同族算法在边界上的共同偏差不会被这组测试发现。

mod common;

use common::{chart_at, gz, input_at};
use fate_engine::compute_chart;

// ---------------------------------------------------------------------------
// 一级：外部锚
// ---------------------------------------------------------------------------

/// 一级判例 1/3：毛泽东，1893-12-26 08:00（辰时），湖南韶山。
///
/// 期望四柱（公开出版物命例）：癸巳年 甲子月 丁酉日 甲辰时。
#[test]
fn external_almanac_mao_1893() {
    let chart = chart_at(1893, 12, 26, 8, 0);
    assert_eq!(
        gz(&chart),
        "癸巳 甲子 丁酉 甲辰",
        "published 毛泽东 chart must be reproduced exactly"
    );
    // 交叉断言：判例给的是「辰时」，时支必须是辰（编码 4）。
    assert_eq!(chart.bazi.hour_pillar.branch, 4, "辰时");
}

/// 一级判例 2/3：蒋介石，1887-10-31 12:00（午时），浙江奉化。
///
/// 期望四柱（公开出版物命例）：丁亥年 庚戌月 己巳日 庚午时。
#[test]
fn external_almanac_chiang_1887() {
    let chart = chart_at(1887, 10, 31, 12, 0);
    assert_eq!(
        gz(&chart),
        "丁亥 庚戌 己巳 庚午",
        "published 蒋介石 chart must be reproduced exactly"
    );
    assert_eq!(chart.bazi.hour_pillar.branch, 6, "午时");
}

/// 一级判例 3/3：乾隆（清高宗弘历），1711-09-25 00:30（子时）。
///
/// 期望四柱（公开出版物命例）：辛卯年 丁酉月 庚午日 丙子时。
#[test]
fn external_almanac_qianlong_1711() {
    let chart = chart_at(1711, 9, 25, 0, 30);
    assert_eq!(
        gz(&chart),
        "辛卯 丁酉 庚午 丙子",
        "published 乾隆 chart must be reproduced exactly"
    );
    assert_eq!(chart.bazi.hour_pillar.branch, 0, "子时");
}

// ---------------------------------------------------------------------------
// 二级：库派生（只证明与库一致）
// ---------------------------------------------------------------------------

/// `(年, 月, 日, 时, 分, 期望四柱, 说明)`；指数全部为北京时间 UTC+8、未做真太阳时。
const LIBRARY_DERIVED: &[(u32, u32, u32, u8, u8, &str, &str)] = &[
    (1949, 10, 1, 15, 0, "己丑 癸酉 甲子 壬申", "开国大典日下午"),
    (
        1984,
        2,
        2,
        12,
        30,
        "癸亥 乙丑 丙寅 甲午",
        "立春（02-04 23:18）之前，年柱仍癸亥",
    ),
    (
        2020,
        6,
        1,
        20,
        0,
        "庚子 辛巳 乙亥 丙戌",
        "闰四月（农历 -4），节令月仍是巳月",
    ),
    (2013, 3, 10, 5, 30, "癸巳 乙卯 乙亥 己卯", "普通春月"),
    (
        2000,
        1,
        1,
        0,
        0,
        "己卯 丙子 戊午 壬子",
        "千禧零点，立春前为上一干支年",
    ),
    (
        2024,
        3,
        15,
        23,
        30,
        "甲辰 丁卯 己卯 甲子",
        "晚子时（流派1）：日柱进一位，时干取次日干",
    ),
    (1976, 9, 9, 16, 0, "丙辰 丁酉 甲子 壬申", "申时"),
    (
        2024,
        2,
        4,
        16,
        0,
        "癸卯 乙丑 戊戌 庚申",
        "立春 16:27:07 之前",
    ),
    (
        2024,
        2,
        4,
        17,
        0,
        "甲辰 丙寅 戊戌 辛酉",
        "立春 16:27:07 之后",
    ),
];

/// 二级：九条库派生判例逐条比对（来源库与版本见本文件模块文档）。
#[test]
fn library_derived_cases_are_stable() {
    for (year, month, day, hour, minute, expected, label) in LIBRARY_DERIVED {
        let chart = chart_at(*year, *month, *day, *hour, *minute);
        assert_eq!(
            gz(&chart),
            *expected,
            "{label}: {year}-{month:02}-{day:02} {hour:02}:{minute:02}"
        );
    }
}

// ---------------------------------------------------------------------------
// 规则级独立判据（公开历法/口诀，不依赖任何库）
// ---------------------------------------------------------------------------

/// 1900-01-01 是甲戌日（公开历法锚点），且此后逐日推进一位。
#[test]
fn day_pillar_anchor_1900_01_01_is_jia_xu() {
    let chart = chart_at(1900, 1, 1, 12, 0);
    assert_eq!(
        (
            chart.bazi.day_pillar.stem_name(),
            chart.bazi.day_pillar.branch_name()
        ),
        common::cycle_name(10),
        "1900-01-01 must be 甲戌 (cycle index 10)"
    );
}

/// 日柱六十一循环：连续 120 天必须不重不漏地走完两轮。
#[test]
fn day_pillar_advances_one_step_per_day() {
    let mut previous = None;
    for offset in 0..120u32 {
        // 2024-01-01 起连续 120 天（2024 是闰年，2 月 29 日在区间内）。
        let (year, month, day) = civil_from_ordinal(2024, 1, 1, offset);
        let chart = chart_at(year, month, day, 12, 0);
        let current = (
            usize::from(chart.bazi.day_pillar.stem),
            usize::from(chart.bazi.day_pillar.branch),
        );
        if let Some((previous_stem, previous_branch)) = previous {
            assert_eq!(
                (current.0, current.1),
                ((previous_stem + 1) % 10, (previous_branch + 1) % 12),
                "day pillar must advance one step per civil day at offset {offset}"
            );
        }
        previous = Some(current);
    }
}

/// 五鼠遁：甲己日起甲子时、乙庚日起丙子时、丙辛日起戊子时、丁壬日起庚子时、戊癸日起壬子时。
#[test]
fn hour_pillar_follows_five_rat_rule() {
    let expected_by_day_stem = [0u8, 2, 4, 6, 8, 0, 2, 4, 6, 8];
    for offset in 0..60u32 {
        let (year, month, day) = civil_from_ordinal(2024, 1, 1, offset);
        let chart = chart_at(year, month, day, 0, 0);
        let expected_stem = expected_by_day_stem[usize::from(chart.bazi.day_pillar.stem)];
        assert_eq!(
            chart.bazi.hour_pillar.stem, expected_stem,
            "子时天干 must follow 五鼠遁 for day stem {}",
            chart.bazi.day_pillar.stem
        );
        assert_eq!(chart.bazi.hour_pillar.branch, 0, "00:00 is 子时");
    }
}

/// 时支映射：23:00–00:59 子、01:00–02:59 丑 …… 21:00–22:59 亥。
#[test]
fn hour_branch_boundaries() {
    let cases = [(0u8, 0u8), (1, 1), (2, 1), (3, 2), (22, 11), (23, 0)];
    for (hour, expected_branch) in cases {
        let chart = chart_at(2024, 6, 1, hour, 0);
        assert_eq!(
            chart.bazi.hour_pillar.branch, expected_branch,
            "hour {hour} must map to branch {expected_branch}"
        );
    }
}

/// 把「2024 年内的第 offset 天」折回 `(year, month, day)`；仅用于测试夹具。
fn civil_from_ordinal(year: u32, month: u32, day: u32, offset: u32) -> (u32, u32, u32) {
    let mut remaining = common::day_of_year(year, month, day) + u16::try_from(offset).unwrap();
    let mut current_month = 1;
    loop {
        let days = common::days_in_month(year, current_month);
        if u32::from(remaining) < days {
            return (year, current_month, u32::from(remaining) + 1);
        }
        remaining -= u16::try_from(days).unwrap();
        current_month += 1;
        assert!(current_month <= 12, "offset must stay inside the same year");
    }
}

/// 晚子时流派：本实现取旧工程默认的 `ziRule = "standard"`（= `lunar-typescript` 的
/// `sect(1)`），即 23:00 起日柱**进次日**；另一流派 `sect(2)` / `"split"` 会把日柱留在
/// 当日、只把时干换成次日天干，两者日柱相差一位。
///
/// 该测试把差异钉住，避免将来误把流派当 bug 改回去。
#[test]
fn late_zi_standard_sect_keeps_day_pillar_on_next_day() {
    let chart = chart_at(2024, 3, 15, 23, 30);
    // 流派1（本实现 / 旧工程 standard / 库 sect1）：日柱 = 次日 = 己卯。
    assert_eq!(chart.bazi.day_pillar.to_gz(), "己卯");
    // 同日的 22:30 尚未晚子，日柱 = 当日 = 戊寅。
    assert_eq!(
        chart_at(2024, 3, 15, 22, 30).bazi.day_pillar.to_gz(),
        "戊寅"
    );
    // 时干两派一致（都取次日日干己 → 甲子），因此时柱相同。
    assert_eq!(chart.bazi.hour_pillar.to_gz(), "甲子");
}

/// 越界输入必须 `Err`，且不是「夹取后照样返回」（见 `tests/boundaries.rs` 的完整覆盖）。
#[test]
fn invalid_longitude_is_an_error_not_a_clamp() {
    let mut input = input_at(2000, 1, 1, 0, 0);
    input.longitude_east_milli = 180_001;
    assert!(
        matches!(
            compute_chart(&input),
            Err(fate_engine::FateError::InvalidLongitude { value: 180_001 })
        ),
        "180.001°E must be rejected"
    );
}
