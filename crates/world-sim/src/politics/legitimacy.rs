//! 政治 v1 的合法性：把「政权还有没有正当性」做成一个每日更新的整数刻度。
//!
//! R51 追加。这个模块只放纯函数，**不读状态、不写状态**：`PolitySystem` 负责采集输入并
//! 把结果写成 change，`ConsumptionSystem` 只取 [`tax_with_compliance`] 这一个派生系数。
//!
//! 刻度与阈值都是作者设定（SEEDED），不是民调、选举或任何现实政权数据：
//!
//! * 中性合法性 [`NEUTRAL_LEGITIMACY_BP`] = 5,000；每天向它回归 [`DAILY_REGRESSION_BP`]。
//! * 饥饿率每 1% 扣 40bp，单日封顶 1,500bp；税负偏离 500bp 的部分每 100bp 扣 30bp，
//!   单日封顶 ±300bp；国库撑不到一天扣 200bp，撑得过 30 天加 50bp。
//! * 合法性 0 时税收遵从只剩一半（[`compliance_for`] 给 5,000），动荡度 6,000。
//! * 合法性跌破 [`CRISIS_THRESHOLD_BP`] = 2,000 记一次危机事实。
//!
//! 全部整数、无浮点、无 `pow`：这些数字每天都会被几十个世界重复算，不能有平台差异。

use world_domain::units::Money;

/// 合法性刻度的上限（也是所有基点字段的上限）。
pub const MAX_BP: u32 = 10_000;

/// 中性合法性：一个既不饥饿、税负中性、国库健康的政权停在这里。
pub const NEUTRAL_LEGITIMACY_BP: u32 = 5_000;

/// 每天朝中性回归的步长。
pub const DAILY_REGRESSION_BP: u32 = 20;

/// 合法性跌破它就算危机（一次）。
pub const CRISIS_THRESHOLD_BP: u32 = 2_000;

/// 中性税率：与 [`crate::economy::DEFAULT_TAX_BP`] 一致。
pub const NEUTRAL_TAX_BP: i32 = 500;

/// 饥饿到多少算「饥饿人口」。
pub const STARVING_HUNGER_BP: u32 = 8_000;

/// 一次国库拨款（`treasury_grant` 命令）换来的合法性加分。
pub const GRANT_BONUS_BP: u32 = 100;

/// 舆论信任对合法性的日修正除数：`(信任 − 5,000) / 100`（R52）。
pub const TRUST_TERM_DIVISOR: i64 = 100;

/// 舆论信任对合法性的日修正上限：±50bp（R52）。
pub const TRUST_TERM_CAP_BP: i64 = 50;

/// 一天合法性更新所需的输入。
///
/// 金额用 `i64`（文）而不是 [`Money`]，这样纯函数不依赖领域类型，测试可以直接写数字。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegitimacyInput {
    /// 当前合法性。
    pub current_bp: u32,
    /// 饥饿人口（`hunger >= STARVING_HUNGER_BP` 的活人）。
    pub starving: u32,
    /// 活人总数。
    pub population: u32,
    /// 各市场税率的算术平均；没有市场时由调用方传中性值。
    pub average_tax_bp: i32,
    /// 国库余额（文）。
    pub treasury: i64,
    /// 昨天国库净变化（文）：昨天日界到今天的余额差；`<= 0` 表示没有净收入，不判财政余力。
    pub net_income_last_day: i64,
}

/// 算下一天的合法性（clamp 到 `0..=MAX_BP`）。
#[must_use]
pub fn next_legitimacy_bp(input: &LegitimacyInput) -> u32 {
    let neutral = i64::from(NEUTRAL_LEGITIMACY_BP);
    let mut value = i64::from(input.current_bp.min(MAX_BP));

    // 1. 向中性回归：高于中性就掉、低于中性就涨，正好中性不动。
    if value > neutral {
        value -= i64::from(DAILY_REGRESSION_BP);
    } else if value < neutral {
        value += i64::from(DAILY_REGRESSION_BP);
    }

    // 2. 饥饿率：每 1% 饥饿率扣 40bp，单日封顶 1,500bp。
    if input.population > 0 && input.starving > 0 {
        let percent_bp =
            i64::from(input.starving) * i64::from(MAX_BP) / i64::from(input.population);
        value -= (percent_bp * 40 / 100).min(1_500);
    }

    // 3. 税负：高于中性扣、低于中性加，单日封顶 ±300bp。
    let deviation = i64::from(input.average_tax_bp) - i64::from(NEUTRAL_TAX_BP);
    value -= (deviation * 30 / 100).clamp(-300, 300);

    // 4. 财政余力：国库撑不到一天扣，撑得过 30 天加；没有税收就不判。
    if input.net_income_last_day > 0 {
        let days = input.treasury / input.net_income_last_day;
        if days < 1 {
            value -= 200;
        } else if days > 30 {
            value += 50;
        }
    }

    value.clamp(0, i64::from(MAX_BP)) as u32
}

/// 税收遵从率：合法性 0 → 5,000，10,000 → 10,000。
#[must_use]
pub fn compliance_for(legitimacy_bp: u32) -> u32 {
    (NEUTRAL_LEGITIMACY_BP + legitimacy_bp.min(MAX_BP) / 2).min(MAX_BP)
}

/// 按各区域平均信任修正合法性：`(信任 − 5,000) / 100`，单日封顶 ±50bp（R52）。
///
/// 中性信任（5,000）修正为 0，所以没写任何舆论的世界与 R51 逐位相同。这条修正只影响
/// 舆论系统之外的那份合法性；它不读状态，纯函数。
#[must_use]
pub fn apply_trust(legitimacy_bp: u32, trust_bp: u32) -> u32 {
    let neutral = i64::from(crate::opinion::NEUTRAL_TRUST_BP);
    let delta = (i64::from(trust_bp.min(MAX_BP)) - neutral) / TRUST_TERM_DIVISOR;
    let clamped = delta.clamp(-TRUST_TERM_CAP_BP, TRUST_TERM_CAP_BP);
    (i64::from(legitimacy_bp.min(MAX_BP)) + clamped).clamp(0, i64::from(MAX_BP)) as u32
}

/// 动荡度：合法性的补（0 → 6,000，10,000 → 0）。
#[must_use]
pub fn unrest_for(legitimacy_bp: u32) -> u32 {
    let missing = MAX_BP - legitimacy_bp.min(MAX_BP);
    (missing * 3 / 5).min(MAX_BP)
}

/// 是否已跌破危机阈值。
#[must_use]
pub fn is_crisis(legitimacy_bp: u32) -> bool {
    legitimacy_bp < CRISIS_THRESHOLD_BP
}

/// 按下式抽税：`tax * compliance_bp / 10_000`，向下取整，负数归零。
///
/// 遵从率是 10,000 时结果与 [`world_domain::units::Money`] 原值逐位相同，所以默认世界
/// 的抽税在合法性满格时与 R50 一致。
#[must_use]
pub fn tax_with_compliance(tax: Money, compliance_bp: u32) -> Money {
    let rate = i64::from(compliance_bp.min(MAX_BP));
    let scaled = tax.get().saturating_mul(rate) / i64::from(MAX_BP);
    Money::new(scaled.max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(current: u32) -> LegitimacyInput {
        LegitimacyInput {
            current_bp: current,
            starving: 0,
            population: 28,
            average_tax_bp: NEUTRAL_TAX_BP,
            treasury: 1_000,
            net_income_last_day: 0,
        }
    }

    #[test]
    fn a_neutral_day_does_not_move() {
        assert_eq!(next_legitimacy_bp(&input(NEUTRAL_LEGITIMACY_BP)), 5_000);
    }

    #[test]
    fn a_high_legitimacy_drifts_down_and_a_low_one_drifts_up() {
        assert_eq!(next_legitimacy_bp(&input(7_000)), 6_980);
        assert_eq!(next_legitimacy_bp(&input(3_000)), 3_020);
    }

    #[test]
    fn starvation_lowers_legitimacy_by_the_share_of_hungry_people() {
        // 28 人里 7 人饥饿 = 25% → 2,500bp × 40/100 = 1,000bp。
        let mut starving = input(NEUTRAL_LEGITIMACY_BP);
        starving.starving = 7;
        assert_eq!(next_legitimacy_bp(&starving), 4_000);
    }

    #[test]
    fn the_starvation_penalty_is_capped_at_1500() {
        let mut all = input(NEUTRAL_LEGITIMACY_BP);
        all.starving = 28;
        // 100% 饥饿 → 10,000 × 40/100 = 4,000，被 1,500 封顶。
        assert_eq!(next_legitimacy_bp(&all), 3_500);
    }

    #[test]
    fn a_heavy_tax_costs_and_a_light_one_pays() {
        let mut heavy = input(NEUTRAL_LEGITIMACY_BP);
        heavy.average_tax_bp = 1_500;
        // 偏离 1,000bp × 30/100 = 300bp，正好是上限。
        assert_eq!(next_legitimacy_bp(&heavy), 4_700);

        let mut light = input(NEUTRAL_LEGITIMACY_BP);
        light.average_tax_bp = 0;
        // 偏离 -500bp × 30/100 = -150bp → 加 150bp。
        assert_eq!(next_legitimacy_bp(&light), 5_150);
    }

    #[test]
    fn an_empty_treasury_costs_and_a_deep_one_pays() {
        let mut broke = input(NEUTRAL_LEGITIMACY_BP);
        broke.treasury = 0;
        broke.net_income_last_day = 10;
        assert_eq!(next_legitimacy_bp(&broke), 4_800);

        let mut rich = input(NEUTRAL_LEGITIMACY_BP);
        rich.treasury = 1_000;
        rich.net_income_last_day = 10;
        assert_eq!(next_legitimacy_bp(&rich), 5_050);
    }

    #[test]
    fn no_tax_income_skips_the_fiscal_check_instead_of_dividing_by_zero() {
        let mut quiet = input(NEUTRAL_LEGITIMACY_BP);
        quiet.treasury = 0;
        quiet.net_income_last_day = 0;
        assert_eq!(next_legitimacy_bp(&quiet), 5_000);
    }

    #[test]
    fn legitimacy_clamps_at_both_ends() {
        let mut doomed = input(0);
        doomed.starving = 28;
        doomed.average_tax_bp = 10_000;
        doomed.net_income_last_day = 10;
        assert_eq!(next_legitimacy_bp(&doomed), 0);

        let mut beloved = input(MAX_BP);
        beloved.average_tax_bp = 0;
        beloved.treasury = 10_000;
        beloved.net_income_last_day = 1;
        assert_eq!(next_legitimacy_bp(&beloved), MAX_BP);
    }

    #[test]
    fn compliance_and_unrest_follow_legitimacy() {
        assert_eq!(compliance_for(0), 5_000);
        assert_eq!(compliance_for(5_000), 7_500);
        assert_eq!(compliance_for(MAX_BP), MAX_BP);
        assert_eq!(unrest_for(0), 6_000);
        assert_eq!(unrest_for(MAX_BP), 0);
        assert!(!is_crisis(CRISIS_THRESHOLD_BP));
        assert!(is_crisis(CRISIS_THRESHOLD_BP - 1));
    }

    #[test]
    fn trust_moves_legitimacy_by_a_capped_hundredth() {
        // 中性信任不动，所以 R51 的世界逐位不变。
        assert_eq!(apply_trust(5_000, 5_000), 5_000);
        // 差 1,000bp → ±10bp。
        assert_eq!(apply_trust(5_000, 6_000), 5_010);
        assert_eq!(apply_trust(5_000, 4_000), 4_990);
        // 单日封顶 ±50bp。
        assert_eq!(apply_trust(5_000, 10_000), 5_050);
        assert_eq!(apply_trust(5_000, 0), 4_950);
        // 两端 clamp。
        assert_eq!(apply_trust(0, 0), 0);
        assert_eq!(apply_trust(MAX_BP, MAX_BP), MAX_BP);
    }

    #[test]
    fn taxing_at_full_compliance_keeps_the_old_number() {
        assert_eq!(
            tax_with_compliance(Money::new(1_000), MAX_BP),
            Money::new(1_000)
        );
        assert_eq!(
            tax_with_compliance(Money::new(1_000), 5_000),
            Money::new(500)
        );
        assert_eq!(tax_with_compliance(Money::new(1), 5_000), Money::ZERO);
        assert_eq!(tax_with_compliance(Money::new(-5), MAX_BP), Money::ZERO);
    }
}
