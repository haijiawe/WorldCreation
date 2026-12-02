//! 默认人口率的现实参照（R12）。
//!
//! 数据：`tests/data/demography_switzerland_2024.json`。来源是 BFS 2024 年临时
//! 人口结果（78,000 出生 / 71,800 死亡 / 9,048,900 常住人口）与 World Bank
//! WDI / FRED 的瑞士粗出生率 8.7‰、出生时预期寿命 84 岁。
//!
//! R73 起默认自然死亡回到年龄别表，命理寿元只在显式 `with_fate_lifespan` 下使用；
//! 本文件保留它作为参照数据回归与固定率诊断的证据，避免把“参照表还在”误读成
//! “默认还在用”或反过来把“命理代码还在”误读成“默认仍是命理”。
//! R25 起生育有了年龄形状：`FERTILITY_RATE_PER_MILLION_PER_YEAR` 与同一份 JSON
//! 的 `age_specific_fertility_rates` 对齐，但总出生率仍由 9‰/年锚定，且没有
//! 婴儿/孕产妇死亡、家庭户与迁移。这个测试只证明“代码里的整数与参照数据的
//! 四舍五入一致”，不证明世界已经复现瑞士人口；CAP-050 / S6-E7 仍只能判 D2。

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use world_sim::aging::{
    AGE_DEATH_RATE_PER_MILLION_PER_YEAR, DAYS_PER_YEAR, FERTILITY_RATE_PER_MILLION_PER_YEAR,
    MAX_LIFESPAN_YEARS, age_band_index, annual_death_rate_per_million,
    annual_fertility_rate_per_million, daily_death_chance_per_billion,
};
use world_sim::systems::aging_system::{
    AgingSystem, DEATHS_PER_MILLE_PER_YEAR, mortality_chance_per_million,
    mortality_chance_with_fate,
};
use world_sim::systems::population_system::{
    BIRTHS_PER_MILLE_PER_YEAR, PopulationSystem, birth_chance_per_million, birth_chance_with_fate,
};

fn reference() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/demography_switzerland_2024.json");
    let text = fs::read_to_string(&path).expect("读得到瑞士 2024 人口参照");
    serde_json::from_str(&text).expect("人口参照是合法 JSON")
}

fn number(reference: &Value, key: &str) -> f64 {
    reference[key].as_f64().expect("字段是数字")
}

fn rounded(value: f64) -> u32 {
    u32::try_from(value.round() as i64).expect("非负整数")
}

/// 从代码里的 22 段全因年率算 period life expectancy（出生时预期寿命）。
///
/// 这是 R17 的口径：寿数曾只剩 98 岁硬上限，人均寿命由年龄别表本身决定。
/// R18 曾把默认路径换成命理寿元，R73 又切回年龄别表；本函数继续守住那张参照表
/// 没有被改坏，并且现在**重新代表默认自然死亡的年率形状**（不是默认世界的实际
/// 人均寿命，后者还受出生、战争、疾病与年龄结构影响）。0 段宽 1 年、1–4 段宽 4 年、
/// 其余每段宽 5 年。
fn period_life_expectancy() -> f64 {
    let mut survival = 1.0_f64;
    let mut years = 0.0_f64;
    for (index, &rate) in AGE_DEATH_RATE_PER_MILLION_PER_YEAR.iter().enumerate() {
        let width = match index {
            0 => 1,
            1 => 4,
            _ => 5,
        };
        let annual = f64::from(rate) / 1_000_000.0;
        for _ in 0..width {
            years += survival;
            survival *= 1.0 - annual;
        }
    }
    years
}

#[test]
fn the_integer_rates_are_the_rounded_swiss_2024_reference() {
    let reference = reference();
    assert_eq!(reference["country"].as_str(), Some("CHE"));
    assert_eq!(reference["year"].as_u64(), Some(2024));
    assert_eq!(reference["population"].as_u64(), Some(9_048_900));
    assert_eq!(reference["births"].as_u64(), Some(78_000));
    assert_eq!(reference["deaths"].as_u64(), Some(71_800));

    assert_eq!(
        BIRTHS_PER_MILLE_PER_YEAR,
        rounded(number(&reference, "crude_birth_rate_per_1000")),
        "代码常量必须等于参照粗出生率的四舍五入"
    );
    assert_eq!(
        DEATHS_PER_MILLE_PER_YEAR,
        rounded(number(&reference, "crude_death_rate_per_1000")),
        "代码常量必须等于参照粗死亡率的四舍五入"
    );

    let e0 = period_life_expectancy();
    assert!(
        (e0 - number(&reference, "life_expectancy_at_birth_years")).abs() < 0.5,
        "年龄别表算出的出生时预期寿命应在 84.2 附近，实际 {e0:.2}"
    );
    assert_eq!(MAX_LIFESPAN_YEARS, 98, "98 只是生理硬上限，不是人均寿命");
}

#[test]
fn the_age_specific_table_is_the_unisex_rounding_of_the_reference() {
    let reference = reference();
    let table = &reference["age_specific_death_rates"];
    let bands = table["age_bands"].as_array().expect("年龄段是数组");
    let female = table["female"].as_array().expect("女性列是数组");
    let male = table["male"].as_array().expect("男性列是数组");
    assert_eq!(bands.len(), 22, "0 到 100+ 共 22 段");
    assert_eq!(female.len(), 22);
    assert_eq!(male.len(), 22);
    assert_eq!(AGE_DEATH_RATE_PER_MILLION_PER_YEAR.len(), 22);

    for index in 0..22 {
        let average = (female[index].as_f64().expect("女性值是数字")
            + male[index].as_f64().expect("男性值是数字"))
            / 2.0;
        // 参照以千分率为单位，代码表以百万分率为单位：×1,000 后取整。
        let expected = u32::try_from((average * 1_000.0).round() as i64).expect("非负");
        assert_eq!(
            AGE_DEATH_RATE_PER_MILLION_PER_YEAR[index],
            expected,
            "第 {index} 段（{}）与参照男女合计不一致",
            bands[index].as_str().unwrap_or("?")
        );
    }

    // 分段边界：0、1–4、5–9、…、95–99、100+。
    assert_eq!(age_band_index(0), 0);
    assert_eq!(age_band_index(1), 1);
    assert_eq!(age_band_index(4), 1);
    assert_eq!(age_band_index(5), 2);
    assert_eq!(age_band_index(99), 20);
    assert_eq!(age_band_index(100), 21);
    assert_eq!(age_band_index(120), 21);

    // 年龄越大，年率必须越高；这张表不是一条平线。
    let young = annual_death_rate_per_million(5);
    let old = annual_death_rate_per_million(85);
    assert!(old > young, "85 岁的年率必须高于 5 岁");
    assert!(daily_death_chance_per_billion(85, DAYS_PER_YEAR) > 0);
    assert_eq!(
        daily_death_chance_per_billion(5, DAYS_PER_YEAR),
        137,
        "5–9 岁 50/百万/年折日必须保留 137/十亿，不能被整数截断成 0"
    );
}

#[test]
fn the_fertility_shape_is_the_rounded_swiss_2024_reference() {
    let reference = reference();
    let table = &reference["age_specific_fertility_rates"];
    let bands = table["age_bands"].as_array().expect("生育年龄段是数组");
    let rates = table["rates_per_1000_women"]
        .as_array()
        .expect("年龄别生育率是数组");
    assert_eq!(bands.len(), 7, "15–19 到 45–49 共 7 段");
    assert_eq!(rates.len(), 7);
    assert_eq!(FERTILITY_RATE_PER_MILLION_PER_YEAR.len(), 7);

    for index in 0..7 {
        // 参照是每千名女性每年，代码表是每百万名：×1,000 后取整。
        let expected =
            u32::try_from((rates[index].as_f64().expect("生育率是数字") * 1_000.0).round() as i64)
                .expect("非负");
        assert_eq!(
            FERTILITY_RATE_PER_MILLION_PER_YEAR[index],
            expected,
            "第 {index} 段（{}）与参照不一致",
            bands[index].as_str().unwrap_or("?")
        );
    }

    assert_eq!(annual_fertility_rate_per_million(16), 1_500);
    assert_eq!(annual_fertility_rate_per_million(30), 111_000);
    assert_eq!(annual_fertility_rate_per_million(49), 1_400);
    assert_eq!(annual_fertility_rate_per_million(50), 0);
    assert_eq!(
        FERTILITY_RATE_PER_MILLION_PER_YEAR.iter().copied().max(),
        Some(111_000),
        "30–34 段必须是最高段"
    );
}

#[test]
fn the_default_system_uses_the_real_age_table_and_tests_can_pin_a_flat_rate() {
    let default = AgingSystem::new();
    assert!(!default.uses_fate_lifespan(), "R73 起默认不再是命理寿元");
    assert!(
        default.uses_age_specific_mortality(),
        "R73 起年龄别表是默认自然死亡路径"
    );
    assert_eq!(
        default.mortality_rate_per_mille_per_year(),
        DEATHS_PER_MILLE_PER_YEAR,
        "年龄别模式仍报告参照粗死亡率，便于台账对照"
    );
    let fate = AgingSystem::with_fate_lifespan();
    assert!(fate.uses_fate_lifespan());
    assert!(!fate.uses_age_specific_mortality());
    assert!(!AgingSystem::with_mortality_rate_per_mille(0).uses_fate_lifespan());
    assert!(
        !AgingSystem::with_mortality_rate_per_mille(0).uses_age_specific_mortality(),
        "固定率不是年龄别表"
    );
    assert_eq!(
        AgingSystem::with_mortality_rate_per_mille(0).mortality_rate_per_mille_per_year(),
        0
    );
}

#[test]
fn the_reference_rates_are_internally_consistent() {
    let reference = reference();
    let population = number(&reference, "population");
    let births = number(&reference, "births");
    let deaths = number(&reference, "deaths");
    let cbr = births / population * 1_000.0;
    let cdr = deaths / population * 1_000.0;
    assert!(
        (cbr - number(&reference, "crude_birth_rate_per_1000")).abs() < 0.1,
        "78,000 / 9,048,900 = {cbr:.2}‰，应与 8.7 一致"
    );
    assert!(
        (cdr - number(&reference, "crude_death_rate_per_1000")).abs() < 0.1,
        "71,800 / 9,048,900 = {cdr:.2}‰，应与 7.93 一致"
    );
    assert!(
        (cbr - cdr - number(&reference, "natural_increase_per_1000")).abs() < 0.1,
        "自然增长应等于出生率减死亡率"
    );
}

#[test]
fn twenty_eight_people_have_a_quarter_of_a_birth_a_year() {
    // 28 × 9‰ = 0.252/年；不是“一个村子一年生一个”，更不是旧模型的 1,271 个。
    let per_day = birth_chance_per_million(28, BIRTHS_PER_MILLE_PER_YEAR, DAYS_PER_YEAR);
    assert_eq!(per_day, 690, "28 人每天 690/1,000,000 的出生概率");
    let per_year = f64::from(per_day) * f64::from(DAYS_PER_YEAR) / 1_000_000.0;
    assert!(
        (0.20..=0.30).contains(&per_year),
        "28 人一年出生期望应在 0.20–0.30，实际 {per_year}"
    );
}

#[test]
fn the_flat_reference_rate_is_a_quarter_of_a_person_for_twenty_eight_people() {
    // 8‰/年 → 每人每天 22/1,000,000；28 人一年 0.22176。这是全年龄固定率的参照，
    // 不是默认系统的年龄别路径；默认 28 人年轻聚落的期望要按年龄表另算。
    let per_person_day = mortality_chance_per_million(DEATHS_PER_MILLE_PER_YEAR, DAYS_PER_YEAR);
    assert_eq!(per_person_day, 21);
    let per_year = f64::from(per_person_day) * f64::from(DAYS_PER_YEAR) * 28.0 / 1_000_000.0;
    assert!(
        (0.18..=0.26).contains(&per_year),
        "28 人一年粗死亡期望应在 0.18–0.26，实际 {per_year}"
    );
}

#[test]
fn the_chance_functions_are_bounded_at_every_edge() {
    assert_eq!(birth_chance_per_million(0, 9, 360), 0);
    assert_eq!(birth_chance_per_million(1, 9, 360), 25);
    assert_eq!(birth_chance_per_million(28, 9, 100), 2_520);
    assert_eq!(birth_chance_per_million(28, 0, 360), 0);
    assert_eq!(
        birth_chance_per_million(28, u32::MAX, 360),
        1_000_000,
        "极端率必须夹在百万分分母内"
    );
    assert_eq!(mortality_chance_per_million(0, 360), 0);
    assert_eq!(mortality_chance_per_million(8, 360), 22);
    assert_eq!(
        mortality_chance_per_million(u32::MAX, 360),
        1_000_000,
        "极端率必须夹在百万分分母内"
    );
}

#[test]
fn the_default_systems_carry_the_reference_rates() {
    assert_eq!(
        PopulationSystem::new().birth_rate_per_mille_per_year(),
        BIRTHS_PER_MILLE_PER_YEAR
    );
    assert_eq!(
        AgingSystem::new().mortality_rate_per_mille_per_year(),
        DEATHS_PER_MILLE_PER_YEAR
    );
    // 测试用的显式率只改实例，不该污染默认构造。
    assert_eq!(
        PopulationSystem::with_birth_rate_per_mille(1_000_000).birth_rate_per_mille_per_year(),
        1_000_000
    );
    assert_eq!(
        AgingSystem::with_mortality_rate_per_mille(0).mortality_rate_per_mille_per_year(),
        0
    );
}

#[test]
fn fate_blocks_the_crude_death_roll_and_doubles_the_turning_birth_chance() {
    let base_birth = birth_chance_per_million(28, BIRTHS_PER_MILLE_PER_YEAR, DAYS_PER_YEAR);
    assert_eq!(base_birth, 690);
    assert_eq!(birth_chance_with_fate(base_birth, false), 690);
    assert_eq!(birth_chance_with_fate(base_birth, true), 1_380);
    assert_eq!(
        birth_chance_with_fate(600_000, true),
        1_000_000,
        "翻倍仍要夹在百万分分母内"
    );

    let base_death = mortality_chance_per_million(DEATHS_PER_MILLE_PER_YEAR, DAYS_PER_YEAR);
    assert_eq!(base_death, 21);
    assert_eq!(mortality_chance_with_fate(base_death, false), 21);
    assert_eq!(
        mortality_chance_with_fate(base_death, true),
        0,
        "开放命运锚点只挡无名随机死"
    );
}
