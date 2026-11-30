//! 疾病与医疗的可持久化状态与参数（R29）。
//!
//! # 这里存什么，不存什么
//!
//! 只存**跨日、无法从最近日志重建**的免疫到期日。医疗床位由「地点医疗档位 + 当天
//! 活跃病例」派生，不复制一份会漂移的占用表；年龄从 `Society.births` 的出生日与世界
//! 日推导，不新增 `Being` 字段。
//!
//! # 免疫语义
//!
//! `immunity_until` 的值是本地日；`day < until` 时免疫，`day >= until` 起可再次感染。
//! 到期条目不清扫：清理需要每日写状态，而读取时的比较已经足够；长跑裁剪留给 R30。
//!
//! # 参数来源
//!
//! 分年龄 CFR 的五个档来自 CDC 2016–2017 流感季「有症状病例 / 死亡」表
//! （`tests/data/influenza_cfr_cdc_2016_2017.json`），四舍五入到整基点，最低 1 bp：
//! 0–4 `1`、5–17 `1`、18–49 `1`、50–64 `5`、65+ `90`。CDC 表的总 CFR 是
//! 13.08 bp（0.13%），不是五个档的算术平均；模拟把一次感染当作有症状病例，
//! 因此这是上界口径。治疗折减、孕产妇年龄倍数与婴儿日风险折算仍是作者规则。
//! 孕产妇死亡比 5/100,000 与婴儿死亡率 2.4/1,000 是公开参照量级，用来锚定
//! 概率，不声称 D3。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, Grams};

use crate::life;

/// 一次感染后的免疫期，单位本地日。
///
/// 设计默认：一个流感季约六个月；没有同株血清学数据，不能当实测。
pub const IMMUNITY_DAYS: u32 = 180;

/// 在治病例的 CFR 折减系数，基点；`4000` 表示按基线 CFR 的 40% 计。
///
/// 作者规则：治疗能降低死亡，但不是全愈；没有临床 RCT 校准。
pub const TREATED_CFR_FACTOR_BP: i64 = 4_000;

/// 暴露时立刻损失的精力，基点。
///
/// 一次流感样疾病让人掉 15% 的精力；恢复靠既有进食/休息，不额外补。
pub const DISEASE_ENERGY_COST_BP: i32 = 1_500;

/// 孕产妇死亡比，每十万活产。
///
/// 公开参照量级：WHO 2020 瑞士估计附近；不是逐例临床风险。
pub const MATERNAL_MORTALITY_PER_100_000: u32 = 5;

/// 婴儿死亡率，每万活产（`24` 即 2.4‰）。
///
/// 公开参照量级：UN IGME 2023 瑞士附近；折成每日风险后是作者规则。
pub const INFANT_MORTALITY_PER_10_000: u32 = 24;

/// 分年龄 CFR，基点。顺序：0–4、5–17、18–49、50–64、65+。
///
/// 真实参照：CDC 2016–2017 流感季有症状病例死亡率
/// （`tests/data/influenza_cfr_cdc_2016_2017.json`），逐档四舍五入到整基点。
/// 0–4 的 0.529 bp 与 5–17 的 0.194 bp 都进到最低 1 bp；18–49 的 1.469 bp
/// 四舍五入到 1 bp；50–64 的 5.075 bp 进到 5 bp；65+ 的 90.047 bp 进到 90 bp。
pub const CASE_FATALITY_BP_BY_AGE: [i64; 5] = [1, 1, 1, 5, 90];

/// 按年龄取基线 CFR；未知年龄按 18–49 档处理。
#[must_use]
pub const fn case_fatality_bp_for_age(age_years: Option<u32>) -> i64 {
    match age_years {
        Some(age) if age < 5 => CASE_FATALITY_BP_BY_AGE[0],
        Some(age) if age < 18 => CASE_FATALITY_BP_BY_AGE[1],
        Some(age) if age < 50 => CASE_FATALITY_BP_BY_AGE[2],
        Some(age) if age < 65 => CASE_FATALITY_BP_BY_AGE[3],
        Some(_) => CASE_FATALITY_BP_BY_AGE[4],
        None => CASE_FATALITY_BP_BY_AGE[2],
    }
}

/// 有治疗位时把基线 CFR 折到 40%；结果仍以基点为单位的整数。
#[must_use]
pub const fn case_fatality_bp_with_treatment(base_bp: i64, treated: bool) -> i64 {
    if treated {
        base_bp.saturating_mul(TREATED_CFR_FACTOR_BP) / 10_000
    } else {
        base_bp
    }
}

/// 一个地点的治疗位数：既有医疗档位 1–5 直接当 1–5 个位置。
#[must_use]
pub fn treatment_slots(food_capacity: Grams) -> u8 {
    life::medical_level(food_capacity)
}

/// 孕产妇死亡的单次概率，百万分。年龄倍数：`<18` 2×、`35..40` 2×、`40+` 5×。
#[must_use]
pub fn maternal_death_chance_per_million(age_years: Option<u32>) -> u32 {
    let base = MATERNAL_MORTALITY_PER_100_000.saturating_mul(10);
    let multiplier = match age_years {
        Some(age) if age < 18 => 2,
        Some(age) if age >= 40 => 5,
        Some(age) if age >= 35 => 2,
        _ => 1,
    };
    base.saturating_mul(multiplier).min(1_000_000)
}

/// 把每万活产的婴儿死亡率折成“这一天的百万分风险”。
///
/// `days_per_year` 为 0 时按 365 兜底；用整数近似 `annual / days`，与既有年龄别
/// 死亡概率同一种折算口径。
#[must_use]
pub fn infant_death_chance_per_million(
    infant_mortality_per_10_000: u32,
    days_per_year: u32,
) -> u32 {
    let days = u64::from(if days_per_year == 0 {
        365
    } else {
        days_per_year
    });
    let raw = u64::from(infant_mortality_per_10_000).saturating_mul(1_000_000)
        / (10_000_u64.saturating_mul(days));
    u32::try_from(raw.min(1_000_000)).unwrap_or(1_000_000)
}

/// 疾病与医疗的可持久化状态。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// 免疫到期日：`day < until` 时免疫。按 being id 排序。
    pub immunity_until: BTreeMap<EntityId, u32>,
}

impl Health {
    /// 这个人在 `day` 是否仍免疫。
    #[must_use]
    pub fn is_immune(&self, id: EntityId, day: u32) -> bool {
        self.immunity_until
            .get(&id)
            .is_some_and(|until| day < *until)
    }

    /// 写入免疫到期日；`saturating_add` 避免溢出。
    pub fn grant_immunity(&mut self, id: EntityId, from_day: u32) {
        self.immunity_until
            .insert(id, from_day.saturating_add(IMMUNITY_DAYS));
    }

    /// 清除免疫；用于诊断或未来疫苗撤销。
    pub fn clear_immunity(&mut self, id: EntityId) {
        self.immunity_until.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use world_domain::EntityKind;

    use super::*;

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("being id")
    }

    #[test]
    fn immunity_is_exclusive_at_the_expiry_day() {
        let mut health = Health::default();
        let id = being(1);
        health.grant_immunity(id, 10);
        assert!(health.is_immune(id, 10));
        assert!(health.is_immune(id, 189));
        assert!(!health.is_immune(id, 190));
        health.clear_immunity(id);
        assert!(!health.is_immune(id, 10));
    }

    #[test]
    fn cfr_constants_are_the_rounded_cdc_2016_2017_bands() {
        let data: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/data/influenza_cfr_cdc_2016_2017.json"
        ))
        .expect("参照表可解析");
        let bands = data["bands"].as_array().expect("bands");
        assert_eq!(bands.len(), CASE_FATALITY_BP_BY_AGE.len());
        for (band, expected) in bands.iter().zip(CASE_FATALITY_BP_BY_AGE) {
            let raw = band["cfr_bp"].as_f64().expect("cfr_bp");
            assert_eq!((raw.round() as i64).max(1), expected, "{}", band["label"]);
        }
        let total = data["totals"]["cfr_bp"].as_f64().expect("total");
        assert!((total - 13.083).abs() < 0.001);
    }

    #[test]
    fn age_cfr_has_five_ordered_bands_and_unknown_defaults_to_adult() {
        assert_eq!(case_fatality_bp_for_age(Some(0)), 1);
        assert_eq!(case_fatality_bp_for_age(Some(5)), 1);
        assert_eq!(case_fatality_bp_for_age(Some(18)), 1);
        assert_eq!(case_fatality_bp_for_age(Some(50)), 5);
        assert_eq!(case_fatality_bp_for_age(Some(65)), 90);
        assert_eq!(case_fatality_bp_for_age(None), 1);
        assert_eq!(case_fatality_bp_with_treatment(60, true), 24);
        assert_eq!(case_fatality_bp_with_treatment(60, false), 60);
    }

    #[test]
    fn maternal_and_infant_constants_match_the_reference_file() {
        let data: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/data/maternal_infant_mortality_switzerland.json"
        ))
        .expect("参照表可解析");
        assert_eq!(
            data["maternal"]["value_per_100000_live_births"]
                .as_u64()
                .expect("mmr"),
            u64::from(MATERNAL_MORTALITY_PER_100_000)
        );
        let nmr = data["infant"]["value_per_1000_live_births"]
            .as_f64()
            .expect("nmr");
        assert!((nmr - f64::from(INFANT_MORTALITY_PER_10_000) / 10.0).abs() < 1e-9);
    }

    #[test]
    fn maternal_and_infant_chances_are_finite_and_small() {
        assert_eq!(maternal_death_chance_per_million(Some(25)), 50);
        assert_eq!(maternal_death_chance_per_million(Some(16)), 100);
        assert_eq!(maternal_death_chance_per_million(Some(42)), 250);
        assert_eq!(
            infant_death_chance_per_million(INFANT_MORTALITY_PER_10_000, 365),
            6
        );
        assert_eq!(
            infant_death_chance_per_million(INFANT_MORTALITY_PER_10_000, 0),
            6
        );
    }

    #[test]
    fn treatment_slots_follow_the_existing_medical_level() {
        assert_eq!(treatment_slots(Grams::new(0)), 1);
        assert_eq!(
            treatment_slots(Grams::new(life::MEDICAL_LEVEL_GRAIN_STEP)),
            2
        );
    }
}
