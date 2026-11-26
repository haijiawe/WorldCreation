//! 紫微斗数：十二宫 + 十四主星布星。
//!
//! 算法唯一来源是旧工程
//! `packages/fate-legacy/src/core/ziwei/ZiweiEngine/{utils,constants,core}.ts`
//! （契约 §2 引用的 `destinyScore/{core,judgments,constants,types}.ts` 只是**评分**代码，
//! 不含布星算法；以真实布星源码为准，见报告）。
//!
//! 全部为整数运算：宫位编号编 1..=12（1 = 子、3 = 寅），对外暴露时换算成
//! [`ZiweiChart::palaces`] 的 0 基索引（0 = 命宫）。
//!
//! ## 农历 vs 公历（本切片的已知缺口，必须明示）
//!
//! 紫微布星的传统输入是**农历月 + 农历日 + 时支**，而本 crate 的输入只有公历投影。
//! 旧工程靠 npm 包 `lunar-typescript` 做公历→农历换算，本 crate 依赖冻结、无法引入，
//! 仓库内也没有可移植的农历表（已核查）。因此：
//!
//! * [`ziwei_from_lunar`] 是**完全忠实**的旧算法移植（农历月日直接给），供将来的农历
//!   切片或调用方自备农历数据时使用；
//! * [`crate::compute_chart`] 只能喂**代理农历**：月 = 节令月（寅月 = 正月），
//!   日 = 距该节令月起点节气的天数 + 1。闰月无法表达，一律归入本月（基月）。
//!
//! 该代理与真实农历的差异统计见测试 `tests/ziwei.rs` 与报告「未验证清单」。

use crate::astro;
use crate::chart::{Palace, ZiweiChart};
use crate::constants::{
    BRANCH_COUNT, HEAVENLY_STEMS, MAIN_STAR_COUNT, NAYIN_ELEMENT, PALACE_NAMES, TIANFU_SERIES,
    WUXING_JU, ZIWEI_SERIES,
};

/// 紫微宫位个数。
pub const ZIWEI_PALACE_COUNT: usize = BRANCH_COUNT;

/// 农历月上限。
pub const LUNAR_MONTH_MAX: u8 = 12;

/// 农历日上限。
pub const LUNAR_DAY_MAX: u8 = 30;

/// 把「宫位编号」(1..=12) 规整回 1..=12。
fn wrap_palace(position: i64) -> u8 {
    // (position - 1) mod 12 + 1，结果必在 1..=12。
    let wrapped = (position - 1).rem_euclid(BRANCH_COUNT as i64) + 1;
    u8::try_from(wrapped).unwrap_or(1)
}

/// 命宫宫位编号（1 = 子）：寅起正月顺数月，再从该宫起子时逆数时。
///
/// 对应 `ZiweiEngine/utils.ts:56-58` 的 `computeDestinyPalace`。
pub fn destiny_palace(lunar_month: u8, hour_branch: u8) -> u8 {
    let month = i64::from(lunar_month.clamp(1, LUNAR_MONTH_MAX));
    let hour = i64::from(hour_branch % BRANCH_COUNT as u8);
    wrap_palace((month + 1 - hour).rem_euclid(12) + 1)
}

/// 身宫宫位编号（1 = 子）：寅起正月顺数月，再从该宫起子时顺数时。
///
/// 对应 `ZiweiEngine/utils.ts:65-67` 的 `computeBodyPalace`。
pub fn body_palace(lunar_month: u8, hour_branch: u8) -> u8 {
    let month = i64::from(lunar_month.clamp(1, LUNAR_MONTH_MAX));
    let hour = i64::from(hour_branch % BRANCH_COUNT as u8);
    wrap_palace((month + 1 + hour).rem_euclid(12) + 1)
}

/// 六十甲子索引：给定天干、地支编码。
fn cycle_index(stem: u8, branch: u8) -> Option<usize> {
    let stem = i64::from(stem % 10);
    let branch = i64::from(branch % 12);
    (0..60i64)
        .find(|k| k % 10 == stem && k % 12 == branch)
        .map(|k| k as usize)
}

/// 五行局：命宫干支的纳音五行 → 局数与局名。
///
/// 对应 `ZiweiEngine/utils.ts:84-99` 的 `getWuxingJu`（五虎遁推命宫天干）。
///
/// 返回 `(五行编码, 局数)`；五行编码顺序同 [`crate::constants::ELEMENT_NAMES`]。
pub fn five_element_bureau(year_stem: u8, destiny_num: u8) -> (u8, u8) {
    // 五虎遁：正月（寅月）天干起点。
    let year_stem = usize::from(year_stem % 10) % 10;
    let start_stem = ((year_stem % 5) as i64 * 2 + 2) % 10;
    let destiny_branch = (i64::from(destiny_num.clamp(1, 12)) - 1).rem_euclid(12);
    let destiny_stem = (start_stem + (destiny_branch - 2).rem_euclid(12)) % 10;
    let index = cycle_index(
        u8::try_from(destiny_stem).unwrap_or(0),
        u8::try_from(destiny_branch).unwrap_or(0),
    )
    .unwrap_or(0);
    let element = NAYIN_ELEMENT.get(index).copied().unwrap_or(0);
    let ju = WUXING_JU.get(usize::from(element)).copied().unwrap_or(2);
    (element, ju)
}

/// 紫微星宫位编号（1..=12）：安紫微星诀「局数除日数」。
///
/// 对应 `ZiweiEngine/utils.ts:123-145` 的 `getZiweiPosition`。
pub fn ziwei_star_position(lunar_day: u8, bureau: u8) -> u8 {
    let day = i64::from(lunar_day.clamp(1, LUNAR_DAY_MAX));
    let ju = i64::from(bureau.max(1));
    let quotient = day.div_euclid(ju);
    let remainder = day.rem_euclid(ju);
    if remainder == 0 {
        // 整除：从寅顺数商数。
        return wrap_palace((1 + quotient).rem_euclid(12) + 1);
    }
    let x = ju - remainder;
    let new_quotient = quotient + 1;
    let base = (1 + new_quotient).rem_euclid(12) + 1;
    if x % 2 == 1 {
        wrap_palace((base - 1 - x).rem_euclid(12) + 1)
    } else {
        wrap_palace((base - 1 + x).rem_euclid(12) + 1)
    }
}

/// 天府星宫位编号（1..=12）：寅申同宫起，紫微天府相对。
///
/// 对应 `ZiweiEngine/utils.ts:147-149` 的 `getTianfuPosition`。
pub fn tianfu_star_position(ziwei_position: u8) -> u8 {
    let ziwei = i64::from(ziwei_position.clamp(1, 12));
    let raw = (5 - ziwei + 12).rem_euclid(12) + 1;
    u8::try_from(raw).unwrap_or(1)
}

/// 十四主星落宫：返回 `(宫位编号 1..=12, 星名)`，顺序为先紫微星系后天府星系。
///
/// 对应 `ZiweiEngine/utils.ts:151-174` 的 `getZiweiStarPositions`。
pub fn star_positions(ziwei_position: u8) -> Vec<(u8, &'static str)> {
    let mut placed = Vec::with_capacity(MAIN_STAR_COUNT);
    for (name, offset) in ZIWEI_SERIES {
        placed.push((
            wrap_palace(i64::from(ziwei_position) + i64::from(offset)),
            name,
        ));
    }
    let tianfu = i64::from(tianfu_star_position(ziwei_position));
    for (name, offset) in TIANFU_SERIES {
        placed.push((wrap_palace(tianfu + i64::from(offset)), name));
    }
    placed
}

/// 由农历月日直接排紫微盘（忠实移植）。
///
/// * `year_stem`：年干编码（0 = 甲）。越界按 `% 10` 归约。
/// * `lunar_month`：农历月 1..=12；越界夹取。闰月请传**基月**（本函数无法表达闰月）。
/// * `lunar_day`：农历日 1..=30；越界夹取。
/// * `hour_branch`：时支编码（0 = 子）。
/// * `forward`：十二宫顺行（`true`）或逆行（`false`），对应旧工程
///   `isDaxianForward(yearStem, gender)` 的方向；本切片没有性别字段，由调用方决定
///   （见 [`crate::compute_chart`] 的「阳顺阴逆」约定）。
pub fn ziwei_from_lunar(
    year_stem: u8,
    lunar_month: u8,
    lunar_day: u8,
    hour_branch: u8,
    forward: bool,
) -> ZiweiChart {
    let destiny_num = destiny_palace(lunar_month, hour_branch);
    let body_num = body_palace(lunar_month, hour_branch);
    let (_, bureau) = five_element_bureau(year_stem, destiny_num);
    let ziwei_position = ziwei_star_position(lunar_day, bureau);
    let stars = star_positions(ziwei_position);

    let direction: i64 = if forward { 1 } else { -1 };
    let destiny = i64::from(destiny_num);
    let mut palaces = Vec::with_capacity(ZIWEI_PALACE_COUNT);
    for index in 0..ZIWEI_PALACE_COUNT {
        let step = i64::try_from(index).unwrap_or(0);
        let palace_num = (destiny - 1 + step * direction).rem_euclid(12) + 1;
        let mut star_names: Vec<&'static str> = Vec::new();
        for (position, name) in &stars {
            if i64::from(*position) == palace_num {
                star_names.push(*name);
            }
        }
        let name = PALACE_NAMES.get(index).copied().unwrap_or("?");
        palaces.push(Palace {
            index: u8::try_from(index).unwrap_or(0),
            name,
            stars: star_names,
        });
    }

    // 身宫所在宫位在 palaces 中的 0 基索引。
    let diff = (i64::from(body_num) - destiny).rem_euclid(12);
    let body_index = if forward {
        diff
    } else {
        (12 - diff).rem_euclid(12)
    };
    ZiweiChart {
        palaces,
        body_palace: u8::try_from(body_index).unwrap_or(0),
    }
}

/// 由公历「节令月 + 太阳黄经」构造代理农历后布星。
///
/// 代理口径（契约缺口下的显式近似，不是自创命理规则）：
/// * 农历月 := 节令月序号，寅月（立春起）= 正月；
/// * 农历日 := `floor((λ − 该节令月起算节气黄经) / 0.9856°/日) + 1`，夹取到 1..=30。
///
/// 该日子只用于「安紫微星」的天数分档，因此代理误差最多影响紫微星落宫。
pub(crate) fn ziwei_from_solar_proxy(
    year_stem: u8,
    month_branch: u8,
    solar_longitude_udeg: i64,
    hour_branch: u8,
    forward: bool,
) -> ZiweiChart {
    let lunar_month =
        u8::try_from((i64::from(month_branch).rem_euclid(12) + 10).rem_euclid(12) + 1).unwrap_or(1);
    let term = astro::month_term_udeg(month_branch);
    let delta =
        (i128::from(solar_longitude_udeg) - i128::from(term)).rem_euclid(astro::FULL_CIRCLE_UDEG);
    // 平均日行 0.9856° = 985_600 微度/日；delta ∈ [0, 30°) ⇒ 商 ∈ [0, 30]。
    let day_offset = delta / 985_600;
    let lunar_day = u8::try_from((day_offset + 1).min(i128::from(LUNAR_DAY_MAX))).unwrap_or(1);
    ziwei_from_lunar(year_stem, lunar_month, lunar_day, hour_branch, forward)
}

/// 天干是否「阳」（甲丙戊庚壬 = 偶数编码）。
pub(crate) fn is_yang_stem(stem: u8) -> bool {
    (stem % 10).is_multiple_of(2)
}

/// 主星名列表（按布星顺序），供测试与报告引用。
pub fn main_star_names() -> Vec<&'static str> {
    let mut names = Vec::with_capacity(MAIN_STAR_COUNT);
    for (name, _) in ZIWEI_SERIES {
        names.push(name);
    }
    for (name, _) in TIANFU_SERIES {
        names.push(name);
    }
    names
}

/// 天干名（供测试断言）。
pub fn stem_name(stem: u8) -> &'static str {
    HEAVENLY_STEMS
        .get(usize::from(stem % 10))
        .copied()
        .unwrap_or("?")
}
