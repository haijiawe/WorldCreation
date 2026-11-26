//! 冻结 API 的形状与五行计数口径（契约 §5 + 旧工程 `countWuXingSimple`）。

mod common;

use common::{chart_at, cycle_name, gz, input_at};
use fate_engine::constants::{
    BRANCH_COUNT, CYCLE_COUNT, EARTHLY_BRANCHES, ELEMENT_COUNT, ELEMENT_NAMES, HEAVENLY_STEMS,
    MAIN_STAR_COUNT, NAYIN_ELEMENT, PALACE_NAMES, STEM_COUNT, TERM_LAMBDAS, WUXING_JU,
};
use fate_engine::{FateChart, PALACE_COUNT, Pillar, compute_chart};

/// 常量表的形状：天干 10、地支 12、六十甲子 60、五行 5、宫 12、主星 14。
#[test]
fn constant_tables_have_the_contract_shape() {
    assert_eq!(STEM_COUNT, 10);
    assert_eq!(BRANCH_COUNT, 12);
    assert_eq!(CYCLE_COUNT, 60);
    assert_eq!(ELEMENT_COUNT, 5);
    assert_eq!(PALACE_COUNT, 12);
    assert_eq!(MAIN_STAR_COUNT, 14);
    assert_eq!(HEAVENLY_STEMS.len(), 10);
    assert_eq!(EARTHLY_BRANCHES.len(), 12);
    assert_eq!(ELEMENT_NAMES, ["木", "火", "土", "金", "水"]);
    assert_eq!(NAYIN_ELEMENT.len(), 60);
    assert_eq!(PALACE_NAMES.len(), 12);
    assert_eq!(TERM_LAMBDAS.len(), 12);
    // 五行局只取 2..=6 且五局齐全。
    let mut bureaus = WUXING_JU.to_vec();
    bureaus.sort_unstable();
    assert_eq!(bureaus, vec![2, 3, 4, 5, 6]);
}

/// 天干/地支名表与编码一一对应，且 `Pillar` 的展示与 `as_str` 自洽。
#[test]
fn pillar_accessors_agree_with_constant_tables() {
    for stem in 0..10u8 {
        for branch in 0..12u8 {
            let pillar = Pillar::new(stem, branch).expect("in-range codes");
            let (stem_name, branch_name) = pillar.as_str();
            assert_eq!(stem_name, HEAVENLY_STEMS[usize::from(stem)]);
            assert_eq!(branch_name, EARTHLY_BRANCHES[usize::from(branch)]);
            assert_eq!(pillar.to_gz(), format!("{stem_name}{branch_name}"));
            assert_eq!(pillar.to_string(), pillar.to_gz());
        }
    }
    assert!(Pillar::new(10, 0).is_none());
    assert!(Pillar::new(0, 12).is_none());
}

/// 五行计数口径：四柱天干 + 地支本气各计 1，总和恒为 8（`countWuXingSimple`）。
#[test]
fn element_counts_always_sum_to_eight() {
    let mut dates = Vec::new();
    for offset in 0..60u32 {
        let (year, month, day) = expand(2024, 1, 1, offset);
        dates.push((year, month, day, 12u8, 0u8));
    }
    dates.extend([
        (1893, 12, 26, 8, 0),
        (2020, 6, 1, 20, 0),
        (2024, 2, 4, 16, 0),
        (2024, 2, 4, 17, 0),
    ]);
    for (year, month, day, hour, minute) in dates {
        let chart = chart_at(year, month, day, hour, minute);
        let total: u16 = chart.bazi.element_counts.iter().sum();
        assert_eq!(
            total, 8,
            "four pillars contribute 8 element units for {year}-{month:02}-{day:02}"
        );
    }
}

/// 具体判例的五行计数：己卯 丙子 戊午 壬子 → 木 1、火 2、土 2、金 0、水 3。
#[test]
fn element_counts_match_hand_counted_case() {
    let chart = chart_at(2000, 1, 1, 0, 0);
    assert_eq!(gz(&chart), "己卯 丙子 戊午 壬子");
    assert_eq!(chart.bazi.element_counts, [1, 2, 2, 0, 3]);
    assert_eq!(chart.bazi.element_count(0), Some(1));
    assert_eq!(chart.bazi.element_count(4), Some(3));
    assert_eq!(chart.bazi.element_count(5), None);
    assert_eq!(chart.bazi.dominant_element(), Some("水"));
}

/// 判例 2 的五行：丁亥 庚戌 己巳 庚午 → 木 0、火 3、土 2、金 2、水 1。
///
/// 手工核对：干 丁火 庚金 己土 庚金；支 亥水 戌土 巳火 午火
/// ⇒ 火 1+2 = 3、金 2、土 2、水 1、木 0。
#[test]
fn element_counts_match_second_hand_counted_case() {
    let chart = chart_at(1887, 10, 31, 12, 0);
    assert_eq!(chart.bazi.element_counts, [0, 3, 2, 2, 1]);
    assert_eq!(chart.bazi.dominant_element(), Some("火"));
}

/// 日柱索引与「60 甲子名表」自洽：任意日柱都能在 0..60 里找到同名项。
#[test]
fn day_pillar_names_are_in_the_sixty_cycle() {
    for offset in 0..60u32 {
        let (year, month, day) = expand(2024, 1, 1, offset);
        let chart = chart_at(year, month, day, 12, 0);
        let target = (
            chart.bazi.day_pillar.stem_name(),
            chart.bazi.day_pillar.branch_name(),
        );
        let found = (0..60).any(|index| cycle_name(index) == target);
        assert!(found, "day pillar {target:?} must exist in the 60 cycle");
    }
}

/// 四柱都落在合法编码域内。
#[test]
fn all_pillars_use_valid_codes() {
    for (year, month, day, hour, minute) in [
        (1893u32, 12u32, 26u32, 8u8, 0u8),
        (1711, 1, 1, 0, 0),
        (2024, 12, 31, 23, 59),
    ] {
        let chart = chart_at(year, month, day, hour, minute);
        for pillar in chart.bazi.pillars() {
            assert!(usize::from(pillar.stem) < STEM_COUNT);
            assert!(usize::from(pillar.branch) < BRANCH_COUNT);
        }
    }
}

/// `FateChart` 的克隆与相等语义（契约要求的可比较/可序列化形状）。
#[test]
fn fate_chart_is_comparable_and_clonable() {
    let chart: FateChart = chart_at(2024, 2, 4, 17, 0);
    let clone = chart.clone();
    assert_eq!(chart, clone);
    assert_ne!(chart.bazi.year_pillar, chart.bazi.day_pillar);
}

/// 输入未通过校验时不得返回命盘（错误路径不产生半成品）。
#[test]
fn invalid_input_never_yields_a_chart() {
    let mut input = input_at(2024, 1, 1, 0, 0);
    input.clock.days_per_year = 0;
    assert!(compute_chart(&input).is_err());
}

/// 把「某年内第 offset 天」折回 `(year, month, day)`；仅用于测试夹具。
fn expand(year: u32, month: u32, day: u32, offset: u32) -> (u32, u32, u32) {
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
