//! 年龄与寿命（JOB-0101）。
//!
//! 世界里的人一直只有生死两态，没有「几岁」。这一层补上年龄，规则简单到能一句话说完：
//! 一天长一天，活到自己的寿命那天自然死亡；十六岁以前算孩子，十六岁到五十岁之间是育龄
//! 与劳力，五十岁以后不再生育。
//!
//! # 为什么年龄放在同位表
//!
//! [crate::state::Being] 是全仓被构造最多的结构体（测试夹具里就有一百多处字面量），加必填
//! 字段等于把每一处都翻一遍。JOB-0097 给职业、住所与技能用的是同一招：Society 里放一张以
//! EntityId 为键的表，缺席就是默认值。年龄与寿命也走这张表。
//!
//! # 寿命从哪来
//!
//! 不从常量来，从世界种子与该人的身份来：initial_life 按 (world_seed, being) 取一条独立的
//! 随机流，抽出起始年龄与寿命。同一个种子永远得到同一批年龄，重放稳定。新生儿的年龄是零，
//! 寿命同样抽。
//!
//! # 生成期的人为什么不是零岁
//!
//! 一个种子世界里一千个人如果全是零岁，前十六年谁都不能生育、不能干活，整个世界会在头几天
//! 停摆。所以生成器不写年龄，由 [crate::systems::aging_system] 在第一次看到某人时按种子
//! 给他一个起始年龄（零到八十五岁）。

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, Tick};
use world_rng::{Purpose, RngStream};

use crate::state::WorldState;
use crate::system::RngScope;

/// 一年的天数。日历系统一年十二个月、每月三十天，所以是 360。
pub const DAYS_PER_YEAR: u32 = 365;

/// 十六岁：从这一天起可以生育、可以上工。
pub const WORKING_FROM_YEARS: u32 = 16;

/// 育龄下限（岁）。
pub const FERTILE_FROM_YEARS: u32 = 16;

/// 育龄上限（岁）。
pub const FERTILE_TO_YEARS: u32 = 50;

/// 分年龄的生育年率形状，单位「每百万名该年龄段女性每年活产」。
///
/// 分段是 `15–19`、`20–24`、…、`45–49`，共 7 段。来源与逐段值见
/// `crates/world-sim/tests/data/demography_switzerland_2024.json`：
/// UN World Population Prospects 2024（medium variant），经 PopulationPyramid.net
/// 2024 年瑞士生育页读出；15–19 段 1.5‰、30–34 段 111.0‰、45–49 段 1.4‰。
///
/// **这不是总出生率**。本表只提供“谁更可能生孩子”的相对形状；一个地点的总出生概率仍由
/// [`crate::systems::population_system::birth_chance_per_million`] 用全体居民 × 9‰/年决定，
/// 所以本批不会把瑞士 2024 的 TFR 1.44 或 FSO 的 1.29 当成世界总生育率。
pub const FERTILITY_RATE_PER_MILLION_PER_YEAR: [u32; 7] = [
    1_500,   // 15–19
    19_700,  // 20–24
    72_100,  // 25–29
    111_000, // 30–34
    68_000,  // 35–39
    15_300,  // 40–44
    1_400,   // 45–49
];

/// 没有年龄台账时的回退生育权重（每百万名女性每年）。
///
/// 生产世界的 each being 都有年龄台账；旧测试、诊断状态或尚未登记的人可能没有。
/// 回退值取 30–34 段的一半左右，只用于保持“有这个人可选”，不冒充真实年龄。
pub const DEFAULT_FERTILITY_WEIGHT_PER_MILLION: u32 = 50_000;

/// `age_years` 的全因生育年率（每百万名该年龄段女性每年）。
///
/// 育龄窗口是左闭右开 `[16, 50)`；窗口外为 0。16–19 岁落在 15–19 段，
/// 45–49 岁落在最后一段。
#[must_use]
pub const fn annual_fertility_rate_per_million(age_years: u32) -> u32 {
    if age_years < FERTILE_FROM_YEARS || age_years >= FERTILE_TO_YEARS {
        return 0;
    }
    let band = ((age_years - 15) / 5) as usize;
    FERTILITY_RATE_PER_MILLION_PER_YEAR[if band >= 7 { 6 } else { band }]
}

/// 某个 being 的生育权重；没有年龄台账时用显式回退值。
#[must_use]
pub fn fertility_weight(state: &WorldState, being: EntityId) -> u32 {
    match state.society.lives.get(&being) {
        Some(life) => annual_fertility_rate_per_million(life.years(state.rules.days_per_year)),
        None => DEFAULT_FERTILITY_WEIGHT_PER_MILLION,
    }
}

/// 寿数的历史参照下限（岁）。
///
/// R12 曾把 70–98 均匀抽签的均值对齐 84.2；R17 起这个下限只用于保留
/// `BeingTraits` 随机流的抽签位置，**不再是死亡时点**。真实寿数由
/// [`AGE_DEATH_RATE_PER_MILLION_PER_YEAR`] 的年龄别死亡率决定，98 岁只是硬上限。
pub const MIN_LIFESPAN_YEARS: u32 = 70;

/// 生理硬上限（岁）。
///
/// 98 岁是 `Life.lifespan_days` 的唯一取值来源：到了才写 `OldAge`，98 岁前绝大多数人
/// 已被年龄别表抽走。它不是“人均寿命 98”；由年龄别表算出的出生时预期寿命仍是 84.07 岁。
pub const MAX_LIFESPAN_YEARS: u32 = 98;

/// 分年龄的全因死亡年率，单位是「每百万人每年」，按 UN WPP 2024 瑞士男女合计取整。
///
/// 分段是 `0`、`1–4`、`5–9`、…、`95–99`、`100+`，共 22 段。来源与逐段男女值见
/// `crates/world-sim/tests/data/demography_switzerland_2024.json`：
/// UN World Population Prospects 2024（medium variant），经 PopulationPyramid.net
/// 2024 年瑞士死亡页读出；`0` 段男女合计 3.175‰，`100+` 段 517.385‰。
///
/// 这不是「所有人同一个 8‰」：R12 的粗死亡 8‰ 是全国年龄结构的合计，不能直接套到
/// 一个 28 人的年轻聚落。年龄别表让 5 岁与 85 岁按各自的年率抽签；R73 起
/// `AgingSystem::new()` 默认用它，`with_fate_lifespan` 才回到 R18 的命理模式，
/// `with_mortality_rate_per_mille` 保留固定率只给测试与诊断。
pub const AGE_DEATH_RATE_PER_MILLION_PER_YEAR: [u32; 22] = [
    3_175,   // 0
    110,     // 1–4
    50,      // 5–9
    65,      // 10–14
    175,     // 15–19
    265,     // 20–24
    275,     // 25–29
    330,     // 30–34
    455,     // 35–39
    710,     // 40–44
    1_185,   // 45–49
    2_005,   // 50–54
    3_290,   // 55–59
    5_450,   // 60–64
    8_765,   // 65–69
    14_135,  // 70–74
    24_035,  // 75–79
    47_205,  // 80–84
    97_225,  // 85–89
    188_985, // 90–94
    328_825, // 95–99
    517_385, // 100+
];

/// `age_years` 落在哪个年龄段；越界按最后一段。
#[must_use]
pub const fn age_band_index(age_years: u32) -> usize {
    if age_years == 0 {
        0
    } else if age_years < 5 {
        1
    } else if age_years >= 100 {
        21
    } else {
        // 5–9 → 2，10–14 → 3，…，95–99 → 20。
        ((age_years / 5) as usize) + 1
    }
}

/// `age_years` 的全因死亡年率（每百万人每年）。
#[must_use]
pub const fn annual_death_rate_per_million(age_years: u32) -> u32 {
    AGE_DEATH_RATE_PER_MILLION_PER_YEAR[age_band_index(age_years)]
}

/// 把年龄别年率折成「这个人今天死」的百万分概率。
///
/// `days_per_year` 为 0 时按 365 兜底；结果夹在百万分分母内。
///
/// **百万分粒度对低年龄不够用**：5–9 岁 50/百万/年折到一天是 0.137/百万，
/// 整数除法会变成 0。生产路径改用 [`daily_death_chance_per_billion`]；本函数保留
/// 给旧调用方与粗粒度诊断，不用于默认年龄别死亡。
#[must_use]
pub fn daily_death_chance_per_million(age_years: u32, days_per_year: u32) -> u32 {
    let days = u64::from(if days_per_year == 0 {
        365
    } else {
        days_per_year
    });
    let raw = u64::from(annual_death_rate_per_million(age_years)) / days;
    u32::try_from(raw.min(1_000_000)).unwrap_or(1_000_000)
}

/// 把年龄别年率折成「这个人今天死」的十亿分概率。
///
/// 年率是「每百万人每年」，所以 `rate_per_million * 1_000 / days` 就是每日十亿分概率；
/// 四舍五入后夹在十亿分分母内。5–9 岁 50/百万/年 → 137/十亿/日，不会像百万分版本
/// 那样被整数截断成 0。生产年龄别路径用这个粒度抽签。
#[must_use]
pub fn daily_death_chance_per_billion(age_years: u32, days_per_year: u32) -> u32 {
    const DENOMINATOR: u64 = 1_000_000_000;
    let days = u64::from(if days_per_year == 0 {
        365
    } else {
        days_per_year
    });
    let numerator = u64::from(annual_death_rate_per_million(age_years)).saturating_mul(1_000);
    let raw = numerator.saturating_add(days / 2) / days;
    u32::try_from(raw.min(DENOMINATOR)).unwrap_or(1_000_000_000)
}

/// 生成期年龄的上限（岁）。
///
/// R15 起从 60 提到 85：一个只有 0–60 岁的聚落没有老年段，年龄别死亡率再真实也永远
/// 看不到老年死亡。R17 起寿数固定为 [`MAX_LIFESPAN_YEARS`] 98 的硬上限，85 < 98，
/// 所以初始年龄不再需要夹到寿数前一年。
pub const STARTING_AGE_YEARS: u32 = 85;

/// 一天长一天，换成秒在这里没有意义，所以年龄与寿命都以「天」计。
pub const WORKING_FROM_DAYS: u32 = WORKING_FROM_YEARS * DAYS_PER_YEAR;

/// 育龄下限（天）。
pub const FERTILE_FROM_DAYS: u32 = FERTILE_FROM_YEARS * DAYS_PER_YEAR;

/// 育龄上限（天）。
pub const FERTILE_TO_DAYS: u32 = FERTILE_TO_YEARS * DAYS_PER_YEAR;

/// 一个人的年岁与寿数。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Life {
    /// 活了多少天。
    pub age_days: u32,
    /// 这个人的寿数，到了就自然死亡。
    pub lifespan_days: u32,
}

impl Life {
    /// 一条命：给定年龄与寿数。
    #[must_use]
    pub const fn new(age_days: u32, lifespan_days: u32) -> Self {
        Self {
            age_days,
            lifespan_days,
        }
    }

    /// 整岁数，向下取整。
    ///
    /// 一年有几天由这一世界的规则给（JOB-0114 起是 [`crate::state::WorldState::rules`] 的
    /// `days_per_year`）。传零按一天算，免得除零——内容包校验本来就会拒掉零。
    #[must_use]
    pub const fn years(&self, days_per_year: u32) -> u32 {
        self.age_days / if days_per_year == 0 { 1 } else { days_per_year }
    }

    /// 是否到了寿数。
    #[must_use]
    pub const fn is_spent(&self) -> bool {
        self.age_days >= self.lifespan_days
    }

    /// 是否可以生育：育龄是 [下限, 上限) 这个左闭右开区间，岁数按 `days_per_year` 折算。
    ///
    /// 两个年龄界限是规则（JOB-0120）：存的是**年**，天数在这里用 `days_per_year` 现算，
    /// 所以改了「一年几天」不会把育龄窗口错位成另一套日历的天数。
    #[must_use]
    pub const fn is_fertile(&self, rules: &crate::rules::WorldRules) -> bool {
        let days_per_year = rules.days_per_year;
        let days = if days_per_year == 0 { 1 } else { days_per_year };
        let from = rules.fertile_from_years.saturating_mul(days);
        let to = rules.fertile_to_years.saturating_mul(days);
        self.age_days >= from && self.age_days < to
    }

    /// 是否可以上工：十六岁以下算孩子，岁数按 `days_per_year` 折算。
    #[must_use]
    pub const fn can_work(&self, days_per_year: u32) -> bool {
        let days = if days_per_year == 0 { 1 } else { days_per_year };
        self.age_days >= WORKING_FROM_YEARS.saturating_mul(days) && !self.is_spent()
    }

    /// 老了一岁之后的样子。
    #[must_use]
    pub const fn aged(&self) -> Self {
        Self {
            age_days: self.age_days.saturating_add(1),
            lifespan_days: self.lifespan_days,
        }
    }
}

impl Default for Life {
    /// 缺省是一条「刚出生、寿数取上限」的命：不认识的人不会被当成死人。
    ///
    /// 表里没有记录时没有 state 可读，所以这里用**默认规则**的一年天数（JOB-0114）。
    fn default() -> Self {
        Self {
            age_days: 0,
            lifespan_days: MAX_LIFESPAN_YEARS
                .saturating_mul(crate::rules::WorldRules::default().days_per_year),
        }
    }
}

/// 保留一次寿数抽签的随机流位置，但不再使用抽到的年龄。
///
/// R17 前这里抽出 70–98 的寿数，形成“年龄别表之外的第二死亡过程”。现在只把同一次
/// `next_u32_below` 消耗掉，确保 `BeingTraits` 流后续抽签（姓名、性状等）不因本批移动。
fn consume_lifespan_draw(stream: &mut RngStream) {
    let span = MAX_LIFESPAN_YEARS - MIN_LIFESPAN_YEARS + 1;
    let _ = stream.next_u32_below(span);
}

/// 98 岁硬上限折成天数。
fn hard_lifespan_days(days_per_year: u32) -> u32 {
    MAX_LIFESPAN_YEARS.saturating_mul(if days_per_year == 0 { 1 } else { days_per_year })
}

/// 第一次见到某人时给他的年岁与寿数。
///
/// 起始年龄按金字塔分布（见 `draw_starting_age`），最老不超过 85；寿数固定为
/// [`MAX_LIFESPAN_YEARS`] 98 的硬上限。抽签只依赖 (world_seed, being, 第几个抽签位)，
/// 不依赖当前 tick，所以同一个人在任何时刻被第一次看到都得到同一条命。
#[must_use]
pub fn initial_life(
    scope: RngScope<'_>,
    being: EntityId,
    rules: &crate::rules::WorldRules,
) -> Life {
    let mut stream = scope.stream(being, Purpose::BeingTraits);
    let age_years = draw_starting_age(&mut stream, rules);
    // 保留旧抽签位置，但不让寿数成为第二个死亡时点。
    consume_lifespan_draw(&mut stream);
    let days = if rules.days_per_year == 0 {
        1
    } else {
        rules.days_per_year
    };
    Life::new(
        age_years.saturating_mul(days),
        hard_lifespan_days(rules.days_per_year),
    )
}

/// 生成期的年龄金字塔：六分之一是孩子，十二分之七是育龄成人，其余是 50 岁以上的成熟与老年段。
///
/// 均匀分布（零到八十五岁）会让一个村子有近一半人不能生育，开局的生育率凭空腰斩；金字塔
/// 才像一个真实的人口结构，也让「育龄」这条规则在开局就站得住。R15 起把最后 2 个桶
/// 从「50–60」扩成「50–65 + 65–85」，让默认世界至少有老年段可死；这不是完整生命表，
/// 只是让年龄别死亡率有对象可作用。
fn draw_starting_age(stream: &mut RngStream, rules: &crate::rules::WorldRules) -> u32 {
    const BUCKETS: u32 = 12;
    let bucket = stream.next_u32_below(BUCKETS).unwrap_or(0);
    // 各段区间的宽度都由规则给（JOB-0120）。内容包把育龄配反了会让减法下溢，所以这里用
    // 饱和减；抽签宽度为零时直接取 0，不再去抽一个空区间。
    let from = rules.fertile_from_years;
    let to = rules.fertile_to_years;
    let draw = |stream: &mut RngStream, span: u32| -> u32 {
        if span == 0 {
            0
        } else {
            stream.next_u32_below(span).unwrap_or(0)
        }
    };
    if bucket < 2 {
        // 0–15：孩子。
        draw(stream, from)
    } else if bucket < 9 {
        // 16–49：育龄成人（七桶，保住 R12 的开局生育率）。
        from + draw(stream, to.saturating_sub(from))
    } else if bucket < 10 {
        // 50–64：成熟段，仍可能工作，但不再生育。
        to + draw(stream, 15)
    } else {
        // 65–84：老年段。
        to.saturating_add(15)
            + draw(
                stream,
                STARTING_AGE_YEARS.saturating_sub(to.saturating_add(15)),
            )
    }
}

/// 新生儿的命：年龄零，寿数固定 98 岁硬上限。
#[must_use]
pub fn newborn_life(
    scope: RngScope<'_>,
    being: EntityId,
    rules: &crate::rules::WorldRules,
) -> Life {
    let mut stream = scope.stream(being, Purpose::BeingTraits);
    // 与 initial_life 用同一条流、同样两次抽签：起始年龄仍消耗一次，寿数抽签只保留流位置。
    let _ = draw_starting_age(&mut stream, rules);
    consume_lifespan_draw(&mut stream);
    Life::new(0, hard_lifespan_days(rules.days_per_year))
}

/// 某人的年岁与寿数；表里没有就是缺省值。
#[must_use]
pub fn life_of(state: &WorldState, being: EntityId) -> Life {
    state.society.lives.get(&being).copied().unwrap_or_default()
}

/// 某人是否可以生育。表里没有的人按成年人算，免得一开局谁都不能生育。
#[must_use]
pub fn is_fertile(state: &WorldState, being: EntityId) -> bool {
    match state.society.lives.get(&being) {
        Some(life) => life.is_fertile(&state.rules),
        None => true,
    }
}

/// 某人是否可以上工。表里没有的人按成年人算。
#[must_use]
pub fn can_work(state: &WorldState, being: EntityId) -> bool {
    match state.society.lives.get(&being) {
        Some(life) => life.can_work(state.rules.days_per_year),
        None => true,
    }
}

/// 某个地点里活着且能生育的人数。
#[must_use]
pub fn fertile_at(state: &WorldState, location: EntityId) -> usize {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == location && is_fertile(state, being.id))
        .count()
}

/// 抽签作用域的 tick 固定为零：一个人的起始年龄不该随他何时被看见而变。
#[must_use]
pub fn inception_scope(world_seed: u64, system_id: world_domain::SystemId) -> RngScope<'static> {
    RngScope::new(world_seed, system_id, Tick::ZERO)
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind, Grams, SystemId};

    use super::*;
    use crate::aging;
    use crate::rules::WorldRules;
    use crate::state::{Being, Location, Physical, Region};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn scope() -> RngScope<'static> {
        inception_scope(7, SystemId::new(46))
    }

    #[test]
    fn a_life_grows_a_day_and_keeps_its_lifespan() {
        let before = Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR);
        let after = before.aged();
        assert_eq!(after.age_days, before.age_days + 1);
        assert_eq!(after.lifespan_days, before.lifespan_days);
        assert_eq!(after.years(DAYS_PER_YEAR), 30, "一天不改变整岁数");
    }

    #[test]
    fn low_age_daily_rates_are_not_truncated_to_zero() {
        // 5–9 岁 50/百万/年折日 = 0.137/百万，百万分整数除法会变成 0；
        // 十亿分粒度必须保留它，否则 5–34 岁永远不自然死亡。
        assert_eq!(daily_death_chance_per_million(5, DAYS_PER_YEAR), 0);
        assert_eq!(daily_death_chance_per_billion(5, DAYS_PER_YEAR), 137);
        assert_eq!(daily_death_chance_per_billion(10, DAYS_PER_YEAR), 178);
        assert_eq!(daily_death_chance_per_billion(20, DAYS_PER_YEAR), 726);
        assert!(daily_death_chance_per_billion(80, DAYS_PER_YEAR) > 60_000);
    }

    #[test]
    fn the_fertile_window_is_sixteen_to_fifty() {
        let rules = WorldRules::default();
        let days = DAYS_PER_YEAR;
        assert!(!Life::new(FERTILE_FROM_DAYS - 1, days * 70).is_fertile(&rules));
        assert!(Life::new(FERTILE_FROM_DAYS, days * 70).is_fertile(&rules));
        assert!(Life::new(FERTILE_TO_DAYS - 1, days * 70).is_fertile(&rules));
        assert!(!Life::new(FERTILE_TO_DAYS, days * 70).is_fertile(&rules));
        assert_eq!(FERTILE_FROM_DAYS, 16 * 365);
        assert_eq!(FERTILE_TO_DAYS, 50 * 365);
    }

    #[test]
    fn fertility_rate_is_age_specific_and_peaks_at_thirty_to_thirty_four() {
        assert_eq!(annual_fertility_rate_per_million(15), 0);
        assert_eq!(annual_fertility_rate_per_million(16), 1_500);
        assert_eq!(annual_fertility_rate_per_million(19), 1_500);
        assert_eq!(annual_fertility_rate_per_million(20), 19_700);
        assert_eq!(annual_fertility_rate_per_million(30), 111_000);
        assert_eq!(annual_fertility_rate_per_million(34), 111_000);
        assert_eq!(annual_fertility_rate_per_million(35), 68_000);
        assert_eq!(annual_fertility_rate_per_million(49), 1_400);
        assert_eq!(annual_fertility_rate_per_million(50), 0);
        assert!(
            FERTILITY_RATE_PER_MILLION_PER_YEAR
                .iter()
                .copied()
                .max()
                .is_some_and(|peak| peak == 111_000),
            "30–34 段必须是最高段"
        );
    }

    #[test]
    fn fertility_weight_uses_the_ledger_and_has_an_explicit_fallback() {
        let mut state = WorldState::default();
        let thirty = id(EntityKind::Being, 1);
        let unknown = id(EntityKind::Being, 2);
        state
            .society
            .lives
            .insert(thirty, Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR));
        assert_eq!(fertility_weight(&state, thirty), 111_000);
        assert_eq!(
            fertility_weight(&state, unknown),
            DEFAULT_FERTILITY_WEIGHT_PER_MILLION,
            "没有年龄台账时用显式回退值，不伪造年龄"
        );
    }

    #[test]
    fn moving_the_fertile_window_moves_who_can_bear_children() {
        let mut rules = WorldRules::default();
        // 三十岁的人：默认育龄里算能生。
        let thirty = Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR);
        assert!(thirty.is_fertile(&rules));
        // 把下限抬到三十五岁，同一个人就不再育龄了。
        rules.fertile_from_years = 35;
        assert!(!thirty.is_fertile(&rules), "改了下限，三十岁不再育龄");
        // 把上限压到二十五岁，也一样。
        let rules = WorldRules {
            fertile_to_years: 25,
            ..WorldRules::default()
        };
        assert!(!thirty.is_fertile(&rules), "改了上限，三十岁不再育龄");
        // 下限抬高后，正好卡在边界上的人算育龄（左闭）。
        let thirty_five = Life::new(35 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR);
        let rules = WorldRules {
            fertile_from_years: 35,
            ..WorldRules::default()
        };
        assert!(thirty_five.is_fertile(&rules));
    }

    #[test]
    fn the_fertile_window_follows_days_per_year_not_a_frozen_day_count() {
        // 育龄存的是年，天数要按 rules.days_per_year 现算：一年 100 天时，
        // 十六岁就是第 1_600 天，而不是 360 天制下的 5_760 天。
        let rules = WorldRules {
            days_per_year: 100,
            ..WorldRules::default()
        };
        let at_sixteen = Life::new(16 * 100, 70 * 100);
        assert!(at_sixteen.is_fertile(&rules));
        assert!(!Life::new(16 * 100 - 1, 70 * 100).is_fertile(&rules));
        assert!(!Life::new(50 * 100, 70 * 100).is_fertile(&rules));
    }

    #[test]
    fn children_do_not_work_and_the_dead_do_not_work() {
        let child = Life::new(WORKING_FROM_DAYS - 1, DAYS_PER_YEAR * 70);
        let adult = Life::new(WORKING_FROM_DAYS, DAYS_PER_YEAR * 70);
        let corpse = Life::new(DAYS_PER_YEAR * 71, DAYS_PER_YEAR * 70);
        assert!(!child.can_work(DAYS_PER_YEAR), "十五岁不算劳力");
        assert!(adult.can_work(DAYS_PER_YEAR));
        assert!(!corpse.can_work(DAYS_PER_YEAR), "过了寿数的人不上工");
    }

    #[test]
    fn reaching_the_lifespan_spends_the_life() {
        let life = Life::new(DAYS_PER_YEAR * 70 - 1, DAYS_PER_YEAR * 70);
        assert!(!life.is_spent());
        assert!(life.aged().is_spent(), "寿数那天自然死亡");
    }

    #[test]
    fn starting_ages_look_like_a_pyramid_not_a_uniform_band() {
        let scope = scope();
        let mut children = 0_usize;
        let mut fertile = 0_usize;
        let mut elders = 0_usize;
        let mut seniors = 0_usize;
        const SAMPLE: u128 = 1_000;
        for counter in 0..SAMPLE {
            let being = id(EntityKind::Being, counter + 1_000);
            let life = aging::initial_life(scope, being, &WorldRules::default());
            assert_eq!(
                life.lifespan_days,
                MAX_LIFESPAN_YEARS * DAYS_PER_YEAR,
                "寿数只是 98 岁硬上限，不再是 70–98 随机值",
            );
            assert!(
                life.age_days < life.lifespan_days,
                "生成期的人不会一出生就到寿数",
            );
            if life.years(DAYS_PER_YEAR) >= 65 {
                seniors += 1;
            }
            if life.is_fertile(&WorldRules::default()) {
                fertile += 1;
            } else if life.age_days < FERTILE_FROM_DAYS {
                children += 1;
            } else {
                elders += 1;
            }
        }
        // 金字塔：十二分之七育龄、六分之一孩子、四分之一五十岁以上。抽签有抖动，用宽松的界。
        assert!(
            fertile * 100 / (SAMPLE as usize) > 52 && fertile * 100 / (SAMPLE as usize) < 64,
            "育龄应占一半多一点，实际 {fertile} / {SAMPLE}",
        );
        assert!(children > 50, "孩子不能缺席，实际 {children}");
        assert!(elders > 250, "五十岁以上不能缺席，实际 {elders}");
        // R15 起老年段要真的延伸到 65+，不是只到 60。
        assert!(seniors > 100, "65 岁以上必须存在，实际 {seniors}");
    }

    #[test]
    fn the_same_being_gets_the_same_life_every_time() {
        let being = id(EntityKind::Being, 42);
        let first = aging::initial_life(scope(), being, &WorldRules::default());
        let second = aging::initial_life(scope(), being, &WorldRules::default());
        assert_eq!(first, second, "同一条流、同一个身份必定同一命运");
        let other = aging::initial_life(
            inception_scope(8, SystemId::new(46)),
            being,
            &WorldRules::default(),
        );
        assert_ne!(first, other, "换一个世界种子就该换一条命运");
    }

    #[test]
    fn a_newborn_starts_at_zero_years_with_a_drawable_lifespan() {
        let life = aging::newborn_life(scope(), id(EntityKind::Being, 7), &WorldRules::default());
        assert_eq!(life.age_days, 0);
        assert!(!life.is_fertile(&WorldRules::default()), "零岁不生");
        assert!(!life.can_work(DAYS_PER_YEAR), "零岁不上工");
        assert!(!life.is_spent());
        assert_eq!(
            life.lifespan_days,
            MAX_LIFESPAN_YEARS * DAYS_PER_YEAR,
            "新生儿的寿数也是 98 岁硬上限"
        );
    }

    #[test]
    fn an_unknown_being_counts_as_a_working_adult() {
        let state = WorldState::default();
        let stranger = id(EntityKind::Being, 3);
        assert_eq!(life_of(&state, stranger), Life::default());
        assert!(
            aging::is_fertile(&state, stranger),
            "表里没有的人不该一开局就不育"
        );
        assert!(aging::can_work(&state, stranger));
    }

    #[test]
    fn fertile_at_counts_only_the_living_fertile_on_that_land() {
        let here = id(EntityKind::Location, 1);
        let elsewhere = id(EntityKind::Location, 2);
        let region = id(EntityKind::Region, 1);
        let mut state = WorldState::default();
        let physical = Physical {
            celestial: Default::default(),
            primary_planet: None,
            regions: [(
                region,
                Region {
                    id: region,
                    name: "north".to_owned(),
                    climate_code: 0,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            )]
            .into_iter()
            .collect(),
            locations: [
                (
                    here,
                    Location {
                        id: here,
                        region,
                        name: "kaifeng".to_owned(),
                        food_stock: Grams::ZERO,
                        food_capacity: Grams::new(1_000),
                        regen_per_tick: Grams::ZERO,
                    },
                ),
                (
                    elsewhere,
                    Location {
                        id: elsewhere,
                        region,
                        name: "luoyang".to_owned(),
                        food_stock: Grams::ZERO,
                        food_capacity: Grams::new(1_000),
                        regen_per_tick: Grams::ZERO,
                    },
                ),
            ]
            .into_iter()
            .collect(),
            cities: std::collections::BTreeMap::new(),
        };
        state.physical = physical;
        let mut put = |counter: u128, location: EntityId, age_days: u32, alive: bool| {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("resident {counter}"),
                    location,
                    hunger: world_domain::BasisPoints::ZERO,
                    energy: world_domain::BasisPoints::HUNDRED_PERCENT,
                    alive,
                },
            );
            state
                .society
                .lives
                .insert(being, Life::new(age_days, DAYS_PER_YEAR * 70));
        };
        put(1, here, 30 * DAYS_PER_YEAR, true);
        put(2, here, 8 * DAYS_PER_YEAR, true);
        put(3, here, 30 * DAYS_PER_YEAR, false);
        put(4, elsewhere, 30 * DAYS_PER_YEAR, true);
        assert_eq!(aging::fertile_at(&state, here), 1, "孩子与死人不算育龄");
        assert_eq!(aging::fertile_at(&state, elsewhere), 1);
    }
}
