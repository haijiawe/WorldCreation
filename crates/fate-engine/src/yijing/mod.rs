//! 世界本原之卦：掷卦出卦象（**只掷卦，不解读世界**）。
//!
//! 契约 `jobs/JOB-0010-fate-engine/contract.md` §9.1-§9.2 的冻结接缝：
//! 本模块吃 `(seed, method)`，吐 [`HexagramReading`]；它**不知道**
//! `world-gen` 的存在，也不把卦象翻译成世界配方 —— 那是 `world-gen::hexagram`
//! 的事，两者只凭纯数据（六爻阴阳 + 卦序）握手。
//!
//! # 三段链路的责任边界
//!
//! ```text
//! seed + method  --cast_hexagram-->  HexagramReading  --调用方转换-->  HexagramFacts  --from_hexagram-->  WorldRecipe
//!                （本模块）                                              （纯数据）                        （world-gen）
//! ```
//!
//! 中间那一步由调用方做（`facts.seed = reading.seed`、
//! `facts.primary_index = reading.primary_index`、
//! `facts.line_yang[i] = reading.lines[i].yang`），两个 crate 因此没有依赖边。
//!
//! # 确定性
//!
//! * 全部算术为 `u32` 整数（`mulberry32` 的 32 位截断语义），没有 `f64` 参与取样：
//!   蓍草与铜钱的落桶都用整数阈值判，与旧 TS 的 `x < cumulative` 数学等价
//!   （见 `rng` 子模块与 `tests/yijing_contract.rs` 的说明）。
//! * 同 `(seed, method)` 任意次调用逐字节等价；`seed` 只用低 32 位
//!   （旧 `mulberry32` 的 `seed >>> 0`），因此 `seed` 与 `seed + 2^32` 同卦。
//! * 无 IO、无时钟、无全局状态。
//!
//! # 与本模块的外部衔接
//!
//! 掷卦之外的解卦能力已经补齐（§11 第三批切片）：
//!
//! * [`change`] —— 之卦（本卦 + 动爻 → 变卦）、变易链、时局判定；
//! * [`meihua`] —— 梅花易数（时间起卦 / 数字起卦）。
//!
//! 两者都只吃 [`HexagramReading`] 或纯整数，不碰 `world-gen`。
//!
//! # 与旧工程的对应关系
//!
//! | 本模块 | 旧工程 |
//! |---|---|
//! | [`CastingMethod`] | `YijingSystem.ts:23` 的 `CastingMethod`（`yarrow`/`coins`/`meihua` 三条都在） |
//! | [`cast_hexagram`] | `worldHexagram.ts:31-39` `derivePrimalHexagram` → `YijingSystem.ts:257-264` `castWorldSituationHexagram` |
//! | 蓍草四态与落桶 | `YijingSystem.ts:110-121`（`YARROW_BUCKETS` + `yarrowLine`） |
//! | 铜钱三掷 | `YijingSystem.ts:133-146`（`tossCoin` + `castHexagramByCoins`） |
//! | [`Mulberry32`] | `YijingSystem.ts:213-221` |
//! | 六爻 → 上下卦 → 卦序 | `worldHexagram.ts:54-58` `hexagramIndexFromLines` |
//! | 之卦 / 变易链 / 时局判定 | `YijingSystem.ts:60-101` `buildReading`、`worldHexagram.ts:78-133` |
//! | 梅花易数 | `YijingSystem.ts:298-328` `castHexagramByTime` / `trigramByOrdinal` |
//!
//! # 仍然不做的事（契约 §9.8，另见 `verification.md` §11）
//!
//! * 不做朱熹《易学启蒙·考变占》的**变占法断辞选取**（旧 `yijingJudgment.ts` 的
//!   `judgeReading`）：那一步要引用六十四卦与三百八十四爻的**爻辞文本**，属于
//!   内容库而非纯函数内核，不在本切片范围。本模块只到「之卦 + 变易链 + 时局判定」。
//! * 不导出 `chart/*.json`，不碰 `app-api`。

pub mod change;
pub mod meihua;
mod rng;
mod tables;

pub use change::{
    ERA_CHAIN_MAX, EraHexagram, SituationKind, SituationVerdict, era_hexagram_at,
    primal_hex_evolution, situation_verdict,
};
pub use meihua::{
    CastMoment, MOVING_LINE_MAX, TRIGRAM_ORDINALS, cast_by_numbers, cast_by_time,
    cast_meihua_from_seed, normalize_moving_line, normalize_ordinal, trigram_by_ordinal,
};
pub use rng::Mulberry32;

/// 起卦法（契约 §9.2；`meihua` 为 §11 第三批切片的加法式扩展）。
///
/// 旧工程 §9.2 冻结的 `yarrow`/`coins` 在此逐位不变；`Meihua` 是新增分支，
/// 语义见 [`meihua`]：不掷骰，由时刻或数字起卦。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CastingMethod {
    /// 大衍筮法（揲蓍），分布 老阳 3/16、少阳 5/16、少阴 7/16、老阴 1/16。默认。
    #[default]
    Yarrow,
    /// 三枚铜钱法，每爻按阳面数 0/1/2/3 定四态，分布 1/8、3/8、3/8、1/8。
    Coins,
    /// 梅花易数（梅花心易）：由时刻或数字起卦，不掷不揲。见 [`meihua`]。
    Meihua,
}

/// 一爻（契约 §9.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HexagramLine {
    /// 爻位，`1..=6`（1 = 初爻，6 = 上爻）。
    pub position: u8,
    /// 是否阳爻。`true` 为阳（—），`false` 为阴（--）。
    pub yang: bool,
    /// 是否变爻（老阳/老阴）。之卦与变易链由 [`change`] 按此位推出。
    pub changing: bool,
}

/// 一次掷卦的完整结果（契约 §9.2 的冻结字段，顺序与命名照抄契约）。
///
/// §11 第三批切片**只在末尾追加**三个字段（`changing_lines`/`changing_count`/
/// `transformed_index`），前七个字段的名字、类型、顺序一字未动——这是加法式扩展，
/// 既有调用方与冻结向量不受影响（`tests/ported_vectors.rs` 的 80 条向量仍全绿）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HexagramReading {
    /// 起卦用的种子（原样回传，便于调用方复现）。
    pub seed: u64,
    /// 起卦用的方法。
    pub method: CastingMethod,
    /// 六爻，下标 0 = 初爻（position 1）。
    pub lines: [HexagramLine; 6],
    /// 本卦卦序，文王序 `1..=64`。
    pub primary_index: u8,
    /// 上卦（四、五、上爻）的八卦二进制序，`0..=7`。
    pub upper_trigram: u8,
    /// 下卦（初、二、三爻）的八卦二进制序，`0..=7`。
    pub lower_trigram: u8,
    /// 本卦的五行编号：`0` 木、`1` 火、`2` 土、`3` 金、`4` 水（契约 §9.2）。
    pub primary_element: u8,
    /// 动爻位，**升序**；只有前 [`changing_count`](Self::changing_count) 个槽位有效，
    /// 其余补 `0`（旧 `buildReading` 的 `changingLines: number[]`）。
    pub changing_lines: [u8; 6],
    /// 动爻个数，`0..=6`（旧 `changingLines.length`）。
    pub changing_count: u8,
    /// 之卦（变卦）文王序；六爻全静时为 [`None`]（旧 `transformedIndex: null`）。
    ///
    /// 之卦 = 一次性翻转**全部**动爻得到的卦，见 [`change`]。
    pub transformed_index: Option<u8>,
}

impl HexagramReading {
    /// 之卦的六爻阴阳；无动爻时为 [`None`]。
    ///
    /// 供调用方把之卦转成自己的纯数据结构（例如 `world-gen::hexagram::HexagramFacts`），
    /// 而无需在本 crate 暴露 `world-gen` 的类型。
    #[must_use]
    pub fn transformed_line_yang(&self) -> Option<[bool; 6]> {
        if self.changing_count == 0 {
            return None;
        }
        Some(std::array::from_fn(|offset| {
            self.lines[offset].yang ^ self.lines[offset].changing
        }))
    }

    /// 是否已有动爻（即是否存在之卦）。
    #[must_use]
    pub const fn has_changing_lines(&self) -> bool {
        self.changing_count > 0
    }
}

/// 四态：老阳、少阳、少阴、老阴（旧 `YijingSystem.ts:37-40` 的 `LineState`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineState {
    /// 老阳（9）：阳且变。
    OldYang,
    /// 少阳（7）：阳而不变。
    YoungYang,
    /// 少阴（8）：阴而不变。
    YoungYin,
    /// 老阴（6）：阴且变。
    OldYin,
}

impl LineState {
    /// 旧 `STATE_YANG`（`YijingSystem.ts:37-40`）：老阳/少阳为阳，少阴/老阴为阴。
    const fn yang(self) -> bool {
        matches!(self, Self::OldYang | Self::YoungYang)
    }

    /// 旧 `STATE_CHANGING`：只有老阳、老阴是变爻。
    const fn changing(self) -> bool {
        matches!(self, Self::OldYang | Self::OldYin)
    }
}

/// 蓍草四档阈值，`x < cumulative` 落桶（旧 `YijingSystem.ts:110-115`）。
///
/// 旧表的字段名是 `cumulative`，即**累积**阈值 `3/16, 8/16, 15/16, 1`；
/// 逐档比例是它与前一档之差：老阳 `3/16`、少阳 `5/16`、少阴 `7/16`、老阴 `1/16`。
/// 这里把阈值换成整数上界，避免浮点比较（`x = raw / 2^32`，故
/// `x < n/16` 等价于 `raw < n * 2^28`，两边都是精确值）。
const YARROW_THRESHOLDS: [(LineState, u32); 3] = [
    (LineState::OldYang, 3 * (1 << 28)),   // 3/16
    (LineState::YoungYang, 8 * (1 << 28)), // 8/16 = 1/2
    (LineState::YoungYin, 15 * (1 << 28)), // 15/16
];

/// 掷一爻（蓍草）：旧 `yarrowLine`，`x < cumulative` 依次判，末档落老阴。
fn cast_yarrow_line(rng: &mut Mulberry32) -> LineState {
    let sample = rng.next_u32();
    for (state, threshold) in YARROW_THRESHOLDS {
        if sample < threshold {
            return state;
        }
    }
    LineState::OldYin
}

/// 掷一爻（铜钱）：三枚铜钱，阳面数 0→老阴、1→少阳、2→少阴、3→老阳。
///
/// 单枚铜钱阳面 = `rng() < 0.5` ⟺ `raw < 2^31`（旧 `YijingSystem.ts:133-135`）。
fn cast_coin_line(rng: &mut Mulberry32) -> LineState {
    let heads = u8::from(rng.next_u32() >= 1 << 31)
        + u8::from(rng.next_u32() >= 1 << 31)
        + u8::from(rng.next_u32() >= 1 << 31);
    match heads {
        0 => LineState::OldYin,
        1 => LineState::YoungYang,
        2 => LineState::YoungYin,
        _ => LineState::OldYang,
    }
}

/// 掷一卦（契约 §9.2 的唯一入口）。
///
/// 同 `(seed, method)` 恒得同一个 [`HexagramReading`]；`seed` 只取低 32 位
/// （旧 `mulberry32` 的 `seed >>> 0` 语义）。
///
/// `method == CastingMethod::Meihua` 时不分流到掷骰，而是走
/// [`meihua::cast_meihua_from_seed`]（数字起卦：`seed` 洗出两个数）；
/// 要按时刻起卦请直接调用 [`meihua::cast_by_time`]——本函数只吃 `(seed, method)`，
/// 没有时刻参数，而本 crate 不许读时钟。
///
/// # 例子
///
/// ```text
/// let reading = cast_hexagram(12345, CastingMethod::Yarrow);
/// assert_eq!(reading.lines[0].position, 1);
/// ```
#[must_use]
pub fn cast_hexagram(seed: u64, method: CastingMethod) -> HexagramReading {
    if method == CastingMethod::Meihua {
        return meihua::cast_meihua_from_seed(seed);
    }

    let mut rng = Mulberry32::new(seed);
    let lines = std::array::from_fn(|offset| {
        let state = if method == CastingMethod::Yarrow {
            cast_yarrow_line(&mut rng)
        } else {
            cast_coin_line(&mut rng)
        };
        HexagramLine {
            position: offset as u8 + 1,
            yang: state.yang(),
            changing: state.changing(),
        }
    });
    build_reading(seed, method, lines)
}

/// 六爻 → 完整读数（本卦、上下卦、五行、动爻、之卦）。
///
/// **唯一**把六爻折成 [`HexagramReading`] 的地方：掷卦与梅花起卦都走这里，
/// 因此「之卦 = 翻转全部动爻」只有一份实现，不会两条入口各自漂移。
///
/// `lines` 必须按爻位升序（`lines[i].position == i + 1`），否则动爻列表不升序。
pub(crate) fn build_reading(
    seed: u64,
    method: CastingMethod,
    lines: [HexagramLine; 6],
) -> HexagramReading {
    debug_assert!(
        lines
            .iter()
            .enumerate()
            .all(|(offset, line)| usize::from(line.position) == offset + 1),
        "六爻必须按爻位升序传入"
    );

    let line_yang: [bool; 6] = std::array::from_fn(|offset| lines[offset].yang);
    let lower_trigram = tables::trigram_index([line_yang[0], line_yang[1], line_yang[2]]);
    let upper_trigram = tables::trigram_index([line_yang[3], line_yang[4], line_yang[5]]);
    // 卦序只能由六爻反查得到（旧 `hexagramIndexFromLines`），不存在第二条写死卦序的通路。
    let primary_index = hexagram_of_lines(line_yang);
    debug_assert_eq!(
        primary_index,
        tables::HEXAGRAM_INDEX_BY_PAIR[upper_trigram as usize][lower_trigram as usize],
        "上下卦反查与六爻反查必须同源"
    );

    let mut changing_lines = [0u8; 6];
    let mut changing_count = 0u8;
    for line in &lines {
        if line.changing {
            changing_lines[usize::from(changing_count)] = line.position;
            changing_count += 1;
        }
    }

    // 之卦：一次性翻转全部动爻（旧 `buildReading` 的 `transformed`），全静则无。
    let transformed_index = if changing_count == 0 {
        None
    } else {
        let flipped: [bool; 6] =
            std::array::from_fn(|offset| line_yang[offset] ^ lines[offset].changing);
        Some(hexagram_of_lines(flipped))
    };

    HexagramReading {
        seed,
        method,
        lines,
        primary_index,
        upper_trigram,
        lower_trigram,
        primary_element: tables::HEXAGRAMS[primary_index as usize - 1].element,
        changing_lines,
        changing_count,
        transformed_index,
    }
}

/// `(上卦, 下卦)` → 文王序（旧 `findHexagram(upper, lower).index`）。
fn hexagram_index(upper_trigram: u8, lower_trigram: u8) -> u8 {
    tables::HEXAGRAM_INDEX_BY_PAIR[upper_trigram as usize][lower_trigram as usize]
}

/// 六爻 → 文王序（旧 `hexagramIndexFromLines`，`worldHexagram.ts:54-58`）。
///
/// 这是 [`cast_hexagram`] 内部用来保证「线与卦一致」的同一个函数：
/// 卦序**只能**由上下卦反查得到，不存在第二条写死卦序的通路。
#[must_use]
pub fn hexagram_of_lines(line_yang: [bool; 6]) -> u8 {
    let lower = tables::trigram_index([line_yang[0], line_yang[1], line_yang[2]]);
    let upper = tables::trigram_index([line_yang[3], line_yang[4], line_yang[5]]);
    hexagram_index(upper, lower)
}

/// 八卦名（契约 §9.2 的只读表）。
///
/// `trigram` 为二进制序（乾 = 7、坤 = 0）。越界回落到「坤」——旧
/// `trigramWorldTable.ts:86` 对未知上卦就是回落到坤的 profile，这里保持同一口径，
/// 不 panic（`&'static str` 的只读查询不该把调用方炸掉）。
#[must_use]
pub fn trigram_name(trigram: u8) -> &'static str {
    if trigram < tables::TRIGRAM_COUNT {
        tables::TRIGRAM_NAMES[trigram as usize]
    } else {
        tables::TRIGRAM_NAMES[0]
    }
}

/// 卦名（契约 §9.2 的只读表）：返回**全名**，如 `1` → 「乾为天」。
///
/// 越界返回空串（旧 `primaryFullName` 在无名卦时也是空），不 panic。
#[must_use]
pub fn hexagram_name(primary_index: u8) -> &'static str {
    if primary_index == 0 || primary_index > tables::HEXAGRAM_COUNT {
        ""
    } else {
        tables::HEXAGRAMS[primary_index as usize - 1].full_name
    }
}

/// 卦的单字名，如 `1` → 「乾」（旧 `primaryName`）。越界返回空串。
#[must_use]
pub fn hexagram_short_name(primary_index: u8) -> &'static str {
    if primary_index == 0 || primary_index > tables::HEXAGRAM_COUNT {
        ""
    } else {
        tables::HEXAGRAMS[primary_index as usize - 1].name
    }
}
