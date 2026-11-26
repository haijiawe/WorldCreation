//! 梅花易数（梅花心易）起卦：时间起卦与数字起卦。
//!
//! 旧 `packages/fate-core/src/world/YijingSystem.ts:298-328` 的 `castHexagramByTime`
//! 与 `trigramByOrdinal` 的确定性移植；数字起卦是同一套先天数的另一条入口
//! （旧工程没有单独实现，见下文「与旧实现的差异」）。
//!
//! # 起卦法（时间起卦，逐条照抄旧实现）
//!
//! ```text
//! 上卦数 = 年 + 月 + 日              上卦 = 先天数(上卦数)
//! 下卦数 = 年 + 月 + 日 + 时          下卦 = 先天数(下卦数)
//! 动爻   = 下卦数 mod 6（0 记作 6）
//! ```
//!
//! 先天数：`1` 乾、`2` 兑、`3` 离、`4` 震、`5` 巽、`6` 坎、`7` 艮、`8` 坤，
//! 取模后 `0` 记作 `8`（旧 `trigramByOrdinal`：`k = ((n % 8) + 8) % 8; k === 0 ? 8 : k`）。
//! 本模块把先天数翻成八卦二进制序（[`TRIGRAM_ORDINALS`]），所以「上卦 = 坎」是
//! `upper_trigram == 2`（二进制序），不是先天数 `6`。
//!
//! # 动爻与四态
//!
//! 梅花只出**一个**动爻：第 `moving` 爻按阳/阴取老阳/老阴（`changing = true`），
//! 其余五爻取少阳/少阴（`changing = false`）。因此梅花卦的 `changing_count` 恒为 1、
//! [`HexagramReading::transformed_index`](super::HexagramReading::transformed_index) 恒为 `Some`。
//!
//! # 确定性
//!
//! * **时间起卦不使用 `seed`**：卦由时刻定，不由掷骰定（这正是梅花「同一时刻同一卦」
//!   的机制，旧实现同样只吃四个历数）。`seed` 只被原样记进
//!   [`HexagramReading::seed`](super::HexagramReading::seed) 以便回放时对照。
//! * **数字起卦的两个数由调用方给**；[`cast_meihua_from_seed`] 是「seed → 两个数」的
//!   唯一映射（取 `mulberry32` 的前两个输出），因此它随 `seed` 变。
//! * 全部整数运算；同一输入恒得同一卦。
//!
//! # 与旧实现的差异（`verification.md` §11 记录）
//!
//! * 旧 `castHexagram(rng, q, "meihua", undefined)` 在**没有时刻**时静默回退揲蓍
//!   （旧源码自带注释说这是权宜）。本实现改成「无时刻 → 数字起卦」，因为
//!   「凡数皆可起卦」本身就是梅花法，比回退成另一套掷卦更诚实。
//! * 旧 `castHexagramByTime` 的 `year/month/day/hour` 是 TS `number`（`f64`）；
//!   本实现收 `i32`，求和在 `i64` 上做，避免大数丢精度。

use super::rng::Mulberry32;
use super::{CastingMethod, HexagramLine, HexagramReading, build_reading};

/// 先天八卦数 `1..=8` → 八卦二进制序（乾 `7`、坤 `0`）。
///
/// 下标 `0` 是先天数 `1`（乾）。二进制序的约定与 `tables` 一致：
/// `index = 初 | 二 << 1 | 三 << 2`。
pub const TRIGRAM_ORDINALS: [u8; 8] = [7, 3, 5, 1, 6, 2, 4, 0];

/// 动爻的取值上界（六爻）。
pub const MOVING_LINE_MAX: u8 = 6;

/// 时间起卦的四个历数（旧 `castHexagramByTime(year, month, day, hour)` 的入参）。
///
/// **只认数字、不绑历法**（旧实现同样如此）：年月日时可以是公历、农历、或某个世界自己的
/// 历法计数，引擎只做加法与取模。调用方负责把真实时钟折成这四个数——
/// 本 crate 不读时钟（契约 §9.1 的零 IO/零时钟边界）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CastMoment {
    /// 年（或年支序）。
    pub year: i32,
    /// 月。
    pub month: i32,
    /// 日。
    pub day: i32,
    /// 时（或时辰序）。
    pub hour: i32,
}

impl CastMoment {
    /// 组一份起卦时刻。
    #[must_use]
    pub const fn new(year: i32, month: i32, day: i32, hour: i32) -> Self {
        Self {
            year,
            month,
            day,
            hour,
        }
    }

    /// 上卦所用的数：`年 + 月 + 日`。
    #[must_use]
    pub const fn upper_sum(self) -> i64 {
        // `i32 as i64` 是加宽转换，不丢位；`i64::from` 在 const fn 里尚不可用。
        self.year as i64 + self.month as i64 + self.day as i64
    }

    /// 下卦与动爻所用的数：`年 + 月 + 日 + 时`。
    #[must_use]
    pub const fn lower_sum(self) -> i64 {
        self.upper_sum() + self.hour as i64
    }
}

/// 任意整数 → 先天数 `1..=8`（旧 `trigramByOrdinal` 的取模规则，负数也成立）。
#[must_use]
pub fn normalize_ordinal(number: i64) -> u8 {
    match number.rem_euclid(8) {
        0 => 8,
        k => u8::try_from(k).expect("rem_euclid(8) 的结果必在 1..=7"),
    }
}

/// 任意整数 → 爻位 `1..=6`（旧 `((n % 6) + 6) % 6 || 6` 的同一口径）。
#[must_use]
pub fn normalize_moving_line(number: i64) -> u8 {
    match number.rem_euclid(6) {
        0 => 6,
        k => u8::try_from(k).expect("rem_euclid(6) 的结果必在 1..=5"),
    }
}

/// 先天数 → 八卦二进制序（旧 `trigramByOrdinal`；越界先按 `mod 8` 归一）。
#[must_use]
pub fn trigram_by_ordinal(number: i64) -> u8 {
    TRIGRAM_ORDINALS[usize::from(normalize_ordinal(number) - 1)]
}

/// 时间起卦（旧 `castHexagramByTime`）。
///
/// 卦完全由 `moment` 决定；`seed` 只被记进结果的 `seed` 字段用于回放对照，
/// **不参与取卦**（旧实现同样不吃随机源）。
///
/// # 例子
///
/// ```text
/// // 2024-02-04 17 时：上卦数 2030 % 8 = 6（坎），下卦数 2047 % 8 = 7（艮），
/// // 动爻 2047 % 6 = 1（初爻）→ 本卦 水山蹇（39），之卦 水火既济（63）。
/// ```
#[must_use]
pub fn cast_by_time(seed: u64, moment: CastMoment) -> HexagramReading {
    let upper = trigram_by_ordinal(moment.upper_sum());
    let lower = trigram_by_ordinal(moment.lower_sum());
    let moving = normalize_moving_line(moment.lower_sum());
    meihua_reading(seed, upper, lower, moving)
}

/// 数字起卦：两个数定上下卦，两数之和定动爻。
///
/// 上卦 = 先天数(`upper_number`)、下卦 = 先天数(`lower_number`)、
/// 动爻 = (`upper_number` + `lower_number`) mod 6（0 记作 6）。
///
/// 取模在 `u64` 上做，故任意大数都不会溢出；`u64` 本身的符号问题不存在
/// （负数场景请走 [`cast_by_time`]，那里用 `i64` 的 `rem_euclid`）。
#[must_use]
pub fn cast_by_numbers(seed: u64, upper_number: u64, lower_number: u64) -> HexagramReading {
    let upper = TRIGRAM_ORDINALS[ordinal_slot(upper_number % 8)];
    let lower = TRIGRAM_ORDINALS[ordinal_slot(lower_number % 8)];
    let moving = match (upper_number % 6 + lower_number % 6) % 6 {
        0 => MOVING_LINE_MAX,
        k => u8::try_from(k).expect("mod 6 的结果必在 1..=5"),
    };
    meihua_reading(seed, upper, lower, moving)
}

/// 「没有提供时刻」时的梅花起卦：`seed` 洗出两个数，走数字起卦。
///
/// 两个数取 [`Mulberry32`] 的前两个输出（与揲蓍同一混合函数），因此 `seed` 的
/// 低位噪声也参与定卦；`seed` 只取低 32 位（旧 `mulberry32` 语义）。
#[must_use]
pub fn cast_meihua_from_seed(seed: u64) -> HexagramReading {
    let mut rng = Mulberry32::new(seed);
    let upper_number = u64::from(rng.next_u32());
    let lower_number = u64::from(rng.next_u32());
    cast_by_numbers(seed, upper_number, lower_number)
}

/// `n % 8`（`0..=7`）→ 先天数下标（`0..=7`，下标 `0` = 先天数 `1`）。
const fn ordinal_slot(remainder: u64) -> usize {
    if remainder == 0 {
        7
    } else {
        (remainder - 1) as usize
    }
}

/// 由上卦、下卦（二进制序）与动爻组装一次梅花起卦。
///
/// 六爻布局：初、二、三爻取下卦的 bit 0/1/2，四、五、上爻取上卦的 bit 0/1/2
/// （旧 `[...lower.lines, ...upper.lines]`，两段都按「初→上」存）。
fn meihua_reading(seed: u64, upper: u8, lower: u8, moving: u8) -> HexagramReading {
    let lines = std::array::from_fn(|offset| {
        let position = offset as u8 + 1;
        let (trigram, bit) = if position <= 3 {
            (lower, position - 1)
        } else {
            (upper, position - 4)
        };
        HexagramLine {
            position,
            yang: (trigram >> bit) & 1 == 1,
            changing: position == moving,
        }
    });
    build_reading(seed, CastingMethod::Meihua, lines)
}
