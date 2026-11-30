//! 舆论与信息失真（R52）：每个区域的信任、传言与失真三个刻度。
//!
//! # 为什么另立一段状态
//!
//! `information.rs` 的消息账本回答「谁在第几跳知道了哪条消息」，它是从事件折叠出来的
//! 事实，不可变、也没有「大家信不信」这一层；`customs.rs` 的习俗是区域纯函数；
//! `religion.rs` / `culture.rs` 都是折叠账本。本模块补的是 `docs/15` 在
//! `S6-E11` / `S7-E11` 写下的缺口：**传播网络、舆论、审查、信息失真**。
//!
//! # 刻度与口径
//!
//! * 信任 [`NEUTRAL_TRUST_BP`] = 5,000（中性）；传言与失真开局都是 0。
//! * 传言每天：加上饥饿、近期死亡与危机带来的压力，加上区域间扩散，减去自然衰减
//!   （1/20）与审查压制（审查级别 / 8）。
//! * 失真每天：审查级别 / 50 抬升，1/20 自然回落；满格审查的均衡约 4,000。
//! * 信任每天：向合法性靠拢 2%，传言扣 `rumor/200`、失真扣 `distortion/100`。
//!
//! 全部整数、无浮点、无 `pow`；这些数字每天都会被几十个世界重复算，不能有平台差异。
//! 系数是作者规则（SEEDED），不是民调、传播学实验或任何现实审查数据。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, SchemaVersion};

/// 所有基点字段的上限。
pub const MAX_BP: u32 = 10_000;

/// 中性信任：一个既不饥饿、没有传言、没有失真的区域停在这里。
pub const NEUTRAL_TRUST_BP: u32 = 5_000;

/// 传言超过它就算一次「传言四起」（同一区域一个世界年至多一条事实）。
pub const RUMOR_SURGE_BP: u32 = 7_000;

/// 饥饿到多少算「饥饿人口」，与 `politics::legitimacy` 同一口径。
pub const STARVING_HUNGER_BP: u32 = 8_000;

/// 传言的日自然衰减：每天丢掉当前值的 1/20。
pub const RUMOR_DECAY_DIVISOR: u32 = 20;

/// 失真的日自然回落：每天丢掉当前值的 1/20。
pub const DISTORTION_DECAY_DIVISOR: u32 = 20;

/// 审查每天压掉多少传言：`level / 8`（满格 1,250/日）。
pub const CENSORSHIP_SUPPRESSION_DIVISOR: u32 = 8;

/// 审查每天抬多少失真：`level / 50`（满格 200/日）。
pub const CENSORSHIP_DISTORTION_DIVISOR: u32 = 50;

/// 区域间扩散率：每区把传言的 3‰ 摊给其它区。
pub const SPREAD_RATE_BP: u32 = 30;

/// 信任向合法性靠拢的速度：2%/日。
pub const TRUST_REGRESSION_DIVISOR: u32 = 50;

/// 传言对信任的日扣减：`rumor / 200`。
pub const TRUST_RUMOR_DIVISOR: u32 = 200;

/// 失真对信任的日扣减：`distortion / 100`。
pub const TRUST_DISTORTION_DIVISOR: u32 = 100;

/// 饥饿压力：饥饿率（基点）× 4/10，单日封顶 [`STARVING_PRESSURE_CAP_BP`]。
pub const STARVING_PRESSURE_NUMERATOR: u32 = 4;
/// 饥饿压力的单日封顶。
pub const STARVING_PRESSURE_CAP_BP: u32 = 2_000;

/// 一条近期死亡带来的压力。
pub const DEATH_PRESSURE_BP: u32 = 200;

/// 死亡压力的单日封顶。
pub const DEATH_PRESSURE_CAP_BP: u32 = 1_000;

/// 一条危机事实带来的当日压力。
pub const CRISIS_PRESSURE_BP: u32 = 500;

/// 一个区域的舆论刻度。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opinion {
    /// 对公共信息的信任，`0..=10_000`。
    pub trust_bp: u32,
    /// 传言强度，`0..=10_000`。
    pub rumor_bp: u32,
    /// 信息失真度，`0..=10_000`。
    pub distortion_bp: u32,
}

impl Opinion {
    /// 中性刻度：信任 5,000、传言 0、失真 0。
    pub const NEUTRAL: Self = Self {
        trust_bp: NEUTRAL_TRUST_BP,
        rumor_bp: 0,
        distortion_bp: 0,
    };
}

impl Default for Opinion {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

/// 舆论与审查的可持久化状态。
///
/// 两个映射都按 region id 排序；没有登记过的区域读作中性（[`PublicOpinion::opinion_of`]）
/// 与不审查（[`PublicOpinion::censorship_of`]），所以空状态与「全部中性」是同一个世界。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PublicOpinion {
    /// 本段的布局版本。
    pub schema_version: SchemaVersion,
    /// 每个区域的审查级别，`0..=10_000`。
    pub censorship: BTreeMap<EntityId, u32>,
    /// 每个区域的舆论刻度。
    pub regions: BTreeMap<EntityId, Opinion>,
}

impl Default for PublicOpinion {
    fn default() -> Self {
        Self {
            schema_version: SchemaVersion::CURRENT,
            censorship: BTreeMap::new(),
            regions: BTreeMap::new(),
        }
    }
}

impl PublicOpinion {
    /// 读一个区域的舆论；没登记过就是中性。
    #[must_use]
    pub fn opinion_of(&self, region: EntityId) -> Opinion {
        self.regions.get(&region).copied().unwrap_or_default()
    }

    /// 读一个区域的审查级别；没登记过就是不审查。
    #[must_use]
    pub fn censorship_of(&self, region: EntityId) -> u32 {
        self.censorship.get(&region).copied().unwrap_or(0)
    }
}

/// 算下一天的传言（clamp 到 `0..=MAX_BP`）。
#[must_use]
pub fn next_rumor_bp(input: &RumorInput) -> u32 {
    let current = i64::from(input.current_bp.min(MAX_BP));
    let mut value = current;

    if input.population > 0 && input.starving > 0 {
        let share_bp = i64::from(input.starving) * i64::from(MAX_BP) / i64::from(input.population);
        let pressure = share_bp * i64::from(STARVING_PRESSURE_NUMERATOR) / 10;
        value += pressure.min(i64::from(STARVING_PRESSURE_CAP_BP));
    }
    value += (i64::from(input.recent_deaths) * i64::from(DEATH_PRESSURE_BP))
        .min(i64::from(DEATH_PRESSURE_CAP_BP));
    if input.crisis {
        value += i64::from(CRISIS_PRESSURE_BP);
    }
    value += i64::from(input.inflow_bp.min(MAX_BP));

    value -= current / i64::from(RUMOR_DECAY_DIVISOR);
    value -= i64::from(input.censorship_bp.min(MAX_BP)) / i64::from(CENSORSHIP_SUPPRESSION_DIVISOR);

    value.clamp(0, i64::from(MAX_BP)) as u32
}

/// 一天传言更新的输入。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RumorInput {
    /// 当前传言。
    pub current_bp: u32,
    /// 该区域的饥饿人口。
    pub starving: u32,
    /// 该区域的活人总数。
    pub population: u32,
    /// 近期死亡人数（只看实时事件窗口）。
    pub recent_deaths: u32,
    /// 近期是否有危机事实。
    pub crisis: bool,
    /// 该区域的审查级别。
    pub censorship_bp: u32,
    /// 其它区域扩散进来的传言。
    pub inflow_bp: u32,
}

/// 算下一天的失真（clamp 到 `0..=MAX_BP`）。
#[must_use]
pub fn next_distortion_bp(current_bp: u32, censorship_bp: u32) -> u32 {
    let mut value = i64::from(current_bp.min(MAX_BP));
    value += i64::from(censorship_bp.min(MAX_BP)) / i64::from(CENSORSHIP_DISTORTION_DIVISOR);
    value -= i64::from(current_bp.min(MAX_BP)) / i64::from(DISTORTION_DECAY_DIVISOR);
    value.clamp(0, i64::from(MAX_BP)) as u32
}

/// 算下一天的信任（clamp 到 `0..=MAX_BP`）。
#[must_use]
pub fn next_trust_bp(
    current_bp: u32,
    legitimacy_bp: u32,
    rumor_bp: u32,
    distortion_bp: u32,
) -> u32 {
    let current = i64::from(current_bp.min(MAX_BP));
    let target = i64::from(legitimacy_bp.min(MAX_BP));
    let mut value = current + (target - current) / i64::from(TRUST_REGRESSION_DIVISOR);
    value -= i64::from(rumor_bp.min(MAX_BP)) / i64::from(TRUST_RUMOR_DIVISOR);
    value -= i64::from(distortion_bp.min(MAX_BP)) / i64::from(TRUST_DISTORTION_DIVISOR);
    value.clamp(0, i64::from(MAX_BP)) as u32
}

/// 一个区域摊给其它区域的传言量（3‰，向下取整）。
#[must_use]
pub fn spread_out_bp(rumor_bp: u32) -> u32 {
    (rumor_bp.min(MAX_BP) as u64 * u64::from(SPREAD_RATE_BP) / u64::from(MAX_BP)) as u32
}

/// 是否已经「传言四起」。
#[must_use]
pub fn is_rumor_surge(rumor_bp: u32) -> bool {
    rumor_bp > RUMOR_SURGE_BP
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet(rumor: u32) -> RumorInput {
        RumorInput {
            current_bp: rumor,
            starving: 0,
            population: 28,
            recent_deaths: 0,
            crisis: false,
            censorship_bp: 0,
            inflow_bp: 0,
        }
    }

    #[test]
    fn a_quiet_region_keeps_zero_rumor() {
        assert_eq!(next_rumor_bp(&quiet(0)), 0);
        assert_eq!(next_distortion_bp(0, 0), 0);
        assert_eq!(next_trust_bp(5_000, 5_000, 0, 0), 5_000);
    }

    #[test]
    fn starvation_raises_rumor_by_the_hungry_share() {
        let mut input = quiet(0);
        input.starving = 7; // 28 人里 25% 饥饿 → 2,500 × 4/10 = 1,000
        assert_eq!(next_rumor_bp(&input), 1_000);
    }

    #[test]
    fn the_starvation_pressure_is_capped() {
        let mut input = quiet(0);
        input.starving = 28;
        assert_eq!(next_rumor_bp(&input), STARVING_PRESSURE_CAP_BP);
    }

    #[test]
    fn deaths_and_a_crisis_add_pressure() {
        let mut input = quiet(0);
        input.recent_deaths = 2;
        input.crisis = true;
        assert_eq!(next_rumor_bp(&input), 900);
    }

    #[test]
    fn censorship_suppresses_rumor_and_raises_distortion() {
        let mut input = quiet(4_000);
        input.censorship_bp = 10_000;
        // 4,000 − 200（衰减）− 1,250（审查）= 2,550
        assert_eq!(next_rumor_bp(&input), 2_550);
        assert_eq!(next_distortion_bp(0, 10_000), 200);
        // 200 的失真均衡：v = v + 200 − v/20 → 4,000
        let mut value = 0;
        for _ in 0..200 {
            value = next_distortion_bp(value, 10_000);
        }
        assert_eq!(value, 4_000);
    }

    #[test]
    fn trust_falls_below_legitimacy_when_rumor_and_distortion_are_high() {
        // 向 5,000 靠拢 0，再扣 4,000/200 = 20 与 4,000/100 = 40。
        assert_eq!(next_trust_bp(5_000, 5_000, 4_000, 4_000), 4_940);
        // 信任低于合法性时会被拉回去。
        assert_eq!(next_trust_bp(2_000, 5_000, 0, 0), 2_060);
    }

    #[test]
    fn spread_is_three_per_mille_rounded_down() {
        assert_eq!(spread_out_bp(10_000), 30);
        assert_eq!(spread_out_bp(999), 2);
        assert_eq!(spread_out_bp(0), 0);
    }

    #[test]
    fn a_surge_needs_to_cross_the_threshold() {
        assert!(!is_rumor_surge(RUMOR_SURGE_BP));
        assert!(is_rumor_surge(RUMOR_SURGE_BP + 1));
    }

    #[test]
    fn clamping_holds_at_both_ends() {
        let mut extreme = quiet(10_000);
        extreme.starving = 100;
        extreme.recent_deaths = 100;
        extreme.crisis = true;
        extreme.inflow_bp = 10_000;
        assert_eq!(next_rumor_bp(&extreme), MAX_BP);
        assert_eq!(next_trust_bp(0, 0, 10_000, 10_000), 0);
        assert_eq!(next_distortion_bp(10_000, 10_000), 9_700);
    }

    #[test]
    fn unregistered_regions_read_as_neutral() {
        let state = PublicOpinion::default();
        let region = EntityId::from_parts(world_domain::EntityKind::Region, 1).expect("region");
        assert_eq!(state.opinion_of(region), Opinion::NEUTRAL);
        assert_eq!(state.censorship_of(region), 0);
    }
}
