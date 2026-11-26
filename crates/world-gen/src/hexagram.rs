//! 卦象 → 世界配方：把纯数据 [`HexagramFacts`] 映射成 [`WorldRecipe`]。
//!
//! 这是旧工程 `packages/fate-core/src/world/yijing/trigramWorldTable.ts`
//! `hexagramToWorldConfig`（`:78-136`）的确定性移植。三条纪律：
//!
//! 1. **不依赖 `fate-engine`。** 卦象由调用方以纯数据喂进来，「掷卦」与「解卦」
//!    因此可以各自独立演进、各自被单测覆盖（契约 §9.1）。
//! 2. **无 IO、无时钟、无全局可变状态。** 同样的 [`HexagramFacts`] 恒得同样的
//!    [`WorldRecipe`]；本模块没有任何随机源，也不需要时钟。
//! 3. **映射是旧表的逐项直译。** 不新造算法，不新增 [`Archetype`] 变体：
//!    64 卦多对一落到既有 11 个原型上（契约 §9.3）。
//!
//! # 已知语义差异（与旧工程对比，契约已确认）
//!
//! * 旧 `hexagramToWorldConfig` 用 `DEFAULT_META_PHYSICS` 把 L0 的
//!   dimensions / light_speed / element_count / 三个常数**整体覆盖**成全局默认值；
//!   本实现只覆写契约 §9.3 列出的 6 个字段，其余回落到 archetype preset
//!   （[`MetaPhysicsOverrides`] 的设计意图就是回落）。
//! * `randomness_seed` 在旧工程里是 `u32`（`mulberry32` 会截断），本实现原样透传
//!   [`HexagramFacts::seed`] 这个 `u64`：**u32 域内的取值与旧工程逐位相同**，
//!   超出 u32 的部分是新域。
//! * 旧接口还接收一个世界名；[`HexagramFacts`] 没有名字字段，因此 `name` 留空，
//!   由 archetype preset 决定（契约 §9.2 的冻结接缝）。
//! * `resource_abundance` 保留旧工程的 `f64` 加法（含 1 ulp 噪声），以便与旧实现
//!   逐位对齐；这个 `f64` 只存在于 `WorldRecipe`/`ResolvedRecipe`（输入侧），
//!   一旦进入 `WorldOutput`/`WorldState` 已是 Q20 定点。
//!
//! # 之卦（变卦）参与推导（`verification.md` §11 第三批切片，**新增行为**）
//!
//! 旧 `hexagramToWorldConfig` **完全不看之卦**：它只吃本卦的上下卦、卦序与六爻阴阳。
//! 本切片让之卦也参与推导，规则如下：
//!
//! * 设 `n` = 动爻数，`w = n / 6`；
//! * `n == 0`：配方与本卦单卦推导**逐位相同**——旧行为原样保留，既有测试零 churn；
//! * `1 <= n <= 3`：**离散字段**（`archetype` / `has_magic_essence` / `determinism` /
//!   `narrative_zoom`）取本卦；**连续字段**（`resource_abundance` /
//!   `mana_conductivity`）按 `w` 在「本卦值」与「之卦值」之间线性插值；
//! * `4 <= n <= 6`：离散字段改取之卦，连续字段继续按 `w` 插值
//!   （`n == 6` 时**精确**等于之卦值，不留 1 ulp 误差）。
//!
//! 依据是旧工程 `yijingJudgment.ts` 的朱熹《易学启蒙·考变占》变占法：
//! **0-3 动以本卦为主，4-6 动以之卦为主**。本实现把「主」落成离散字段的来源、
//! 把「辅」落成连续字段的权重，于是「动爻越多，世界越像之卦」单调且可解释。
//!
//! 之卦**不会**让 `low_fantasy` / `custom` 变成可达：之卦的 `archetype` 仍只来自
//! [`HEXAGRAM_ARCHETYPE_OVERRIDE`] 与 [`TRIGRAM_PROFILES`]（同一张 64 卦全覆盖的表），
//! 可达集合因此不变——`tests/hexagram_change.rs` 用 64 卦 × 64 种动爻掩码全枚举钉死。

use crate::config::{
    Archetype, Determinism, MetaPhysicsOverrides, WorldRecipe, WorldSeed, ZoomLevel,
};
use crate::error::ConfigError;

/// 一卦的爻数。
pub const LINE_COUNT: usize = 6;

/// 一段（三爻）的爻数。
pub const TRIGRAM_LINE_COUNT: usize = 3;

/// 六十四卦。
pub const HEXAGRAM_COUNT: u8 = 64;

/// 二爻加成的量（旧 `trigramWorldTable.ts:91-93` 的 `+ 0.2`）。
pub const SECOND_LINE_ABUNDANCE_BONUS: f64 = 0.2;

/// 资源丰裕度的下限（旧 `:91-93` 的 `clamp(…, 0.2, 2.0)`）。
pub const MIN_RESOURCE_ABUNDANCE: f64 = 0.2;

/// 资源丰裕度的上限。
pub const MAX_RESOURCE_ABUNDANCE: f64 = 2.0;

/// 三爻起出的灵气导率下限（旧 `:96-101` 的 `Math.max(mana, 0.35)`）。
pub const THIRD_LINE_MIN_MANA_CONDUCTIVITY: f64 = 0.35;

/// 有命运锚点时的最大悖论深度（旧 `:107-122` 的 `fateAnchored ? 2 : 0`）。
pub const FATE_ANCHORED_MAX_PARADOX_DEPTH: u8 = 2;

/// 无命运锚点时的最大悖论深度。
pub const STATISTICAL_MAX_PARADOX_DEPTH: u8 = 0;

/// 一行三爻的八卦二进制序：`index = line[0] | line[1] << 1 | line[2] << 2`。
///
/// 与 `fate-engine` 侧同一约定（索引 0 = 初爻）：乾 = 7、坤 = 0。
pub const fn trigram_index(lines: [bool; 3]) -> u8 {
    (lines[0] as u8) | ((lines[1] as u8) << 1) | ((lines[2] as u8) << 2)
}

/// 八卦在世界配方上的投影（旧 `UPPER_TRIGRAM_PROFILE`，`trigramWorldTable.ts:34-43`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrigramProfile {
    /// 该卦作上卦时给世界的原型。
    pub archetype: Archetype,
    /// 该卦作上卦时是否存在灵气。
    pub has_magic_essence: bool,
    /// 该卦作上卦时的灵气导率。
    pub mana_conductivity: f64,
    /// 该卦作上卦时的天道秩序。
    pub determinism: Determinism,
    /// 该卦作上卦时的资源丰裕度基数。
    pub base_resource_abundance: f64,
}

/// 八卦投影表，下标 = 八卦二进制序（乾 = 7、坤 = 0）。
pub const TRIGRAM_PROFILES: [TrigramProfile; 8] = [
    TrigramProfile {
        archetype: Archetype::RealisticEarth,
        has_magic_essence: false,
        mana_conductivity: 0.00,
        determinism: Determinism::Statistical,
        base_resource_abundance: 1.40,
    }, // 坤
    TrigramProfile {
        archetype: Archetype::JungleWorld,
        has_magic_essence: false,
        mana_conductivity: 0.00,
        determinism: Determinism::Statistical,
        base_resource_abundance: 1.20,
    }, // 震
    TrigramProfile {
        archetype: Archetype::OceanWorld,
        has_magic_essence: false,
        mana_conductivity: 0.00,
        determinism: Determinism::Statistical,
        base_resource_abundance: 1.00,
    }, // 坎
    TrigramProfile {
        archetype: Archetype::HighFantasy,
        has_magic_essence: true,
        mana_conductivity: 0.60,
        determinism: Determinism::FateAnchored,
        base_resource_abundance: 1.30,
    }, // 兑
    TrigramProfile {
        archetype: Archetype::IceWorld,
        has_magic_essence: false,
        mana_conductivity: 0.00,
        determinism: Determinism::FateAnchored,
        base_resource_abundance: 0.60,
    }, // 艮
    TrigramProfile {
        archetype: Archetype::BinaryStar,
        has_magic_essence: false,
        mana_conductivity: 0.00,
        determinism: Determinism::Statistical,
        base_resource_abundance: 0.80,
    }, // 离
    TrigramProfile {
        archetype: Archetype::DesertWorld,
        has_magic_essence: false,
        mana_conductivity: 0.00,
        determinism: Determinism::Statistical,
        base_resource_abundance: 0.50,
    }, // 巽
    TrigramProfile {
        archetype: Archetype::ScienceFiction,
        has_magic_essence: false,
        mana_conductivity: 0.00,
        determinism: Determinism::Statistical,
        base_resource_abundance: 1.00,
    }, // 乾
];

/// 下卦对资源丰裕度的修正（旧 `LOWER_TRIGRAM_RESOURCE_ADJUST`，`:46-49`）。
pub const LOWER_TRIGRAM_RESOURCE_ADJUST: [f64; 8] = [
    0.20,  // 坤
    0.10,  // 震
    0.10,  // 坎
    0.15,  // 兑
    0.05,  // 艮
    -0.10, // 离
    -0.10, // 巽
    -0.10, // 乾
];

/// 64 卦的 `(上卦, 下卦)`，下标 = 文王序 - 1（旧 `HEXAGRAMS`，`yijingData.ts:43-878`）。
pub const HEXAGRAM_TRIGRAMS: [(u8, u8); 64] = [
    (7, 7), // 1 乾为天
    (0, 0), // 2 坤为地
    (2, 1), // 3 水雷屯
    (4, 2), // 4 山水蒙
    (2, 7), // 5 水天需
    (7, 2), // 6 天水讼
    (0, 2), // 7 地水师
    (2, 0), // 8 水地比
    (6, 7), // 9 风天小畜
    (7, 3), // 10 天泽履
    (0, 7), // 11 地天泰
    (7, 0), // 12 天地否
    (7, 5), // 13 天火同人
    (5, 7), // 14 火天大有
    (0, 4), // 15 地山谦
    (1, 0), // 16 雷地豫
    (3, 1), // 17 泽雷随
    (4, 6), // 18 山风蛊
    (0, 3), // 19 地泽临
    (6, 0), // 20 风地观
    (5, 1), // 21 火雷噬嗑
    (4, 5), // 22 山火贲
    (4, 0), // 23 山地剥
    (0, 1), // 24 地雷复
    (7, 1), // 25 天雷无妄
    (4, 7), // 26 山天大畜
    (4, 1), // 27 山雷颐
    (3, 6), // 28 泽风大过
    (2, 2), // 29 坎为水
    (5, 5), // 30 离为火
    (3, 4), // 31 泽山咸
    (1, 6), // 32 雷风恒
    (7, 4), // 33 天山遁
    (1, 7), // 34 雷天大壮
    (5, 0), // 35 火地晋
    (0, 5), // 36 地火明夷
    (6, 5), // 37 风火家人
    (5, 3), // 38 火泽睽
    (2, 4), // 39 水山蹇
    (1, 2), // 40 雷水解
    (4, 3), // 41 山泽损
    (6, 1), // 42 风雷益
    (3, 7), // 43 泽天夬
    (7, 6), // 44 天风姤
    (3, 0), // 45 泽地萃
    (0, 6), // 46 地风升
    (3, 2), // 47 泽水困
    (2, 6), // 48 水风井
    (3, 5), // 49 泽火革
    (5, 6), // 50 火风鼎
    (1, 1), // 51 震为雷
    (4, 4), // 52 艮为山
    (6, 4), // 53 风山渐
    (1, 3), // 54 雷泽归妹
    (1, 5), // 55 雷火丰
    (5, 4), // 56 火山旅
    (6, 6), // 57 巽为风
    (3, 3), // 58 兑为泽
    (6, 2), // 59 风水涣
    (2, 3), // 60 水泽节
    (6, 3), // 61 风泽中孚
    (1, 4), // 62 雷山小过
    (2, 5), // 63 水火既济
    (5, 2), // 64 火水未济
];

/// 64 卦名对原型的精调覆盖（旧 `HEXAGRAM_ARCHETYPE_OVERRIDE`，`:53-66`）。
///
/// 12 条显式覆盖 + 52 个 `None`（回落到上卦家族）。只用到既有 [`Archetype`] 变体，
/// 其中 `dying_earth` 是覆盖表唯一新增的可达原型。
pub const HEXAGRAM_ARCHETYPE_OVERRIDE: [Option<Archetype>; 64] = [
    Some(Archetype::ScienceFiction), // 1 乾为天
    Some(Archetype::RealisticEarth), // 2 坤为地
    Some(Archetype::DyingEarth),     // 3 水雷屯
    Some(Archetype::JungleWorld),    // 4 山水蒙
    None,                            // 5 水天需
    None,                            // 6 天水讼
    None,                            // 7 地水师
    None,                            // 8 水地比
    None,                            // 9 风天小畜
    None,                            // 10 天泽履
    Some(Archetype::RealisticEarth), // 11 地天泰
    Some(Archetype::DyingEarth),     // 12 天地否
    None,                            // 13 天火同人
    None,                            // 14 火天大有
    None,                            // 15 地山谦
    None,                            // 16 雷地豫
    None,                            // 17 泽雷随
    None,                            // 18 山风蛊
    None,                            // 19 地泽临
    None,                            // 20 风地观
    None,                            // 21 火雷噬嗑
    None,                            // 22 山火贲
    Some(Archetype::DesertWorld),    // 23 山地剥
    Some(Archetype::JungleWorld),    // 24 地雷复
    None,                            // 25 天雷无妄
    None,                            // 26 山天大畜
    None,                            // 27 山雷颐
    None,                            // 28 泽风大过
    None,                            // 29 坎为水
    None,                            // 30 离为火
    None,                            // 31 泽山咸
    None,                            // 32 雷风恒
    None,                            // 33 天山遁
    None,                            // 34 雷天大壮
    None,                            // 35 火地晋
    None,                            // 36 地火明夷
    None,                            // 37 风火家人
    None,                            // 38 火泽睽
    None,                            // 39 水山蹇
    None,                            // 40 雷水解
    None,                            // 41 山泽损
    None,                            // 42 风雷益
    None,                            // 43 泽天夬
    None,                            // 44 天风姤
    None,                            // 45 泽地萃
    None,                            // 46 地风升
    None,                            // 47 泽水困
    None,                            // 48 水风井
    Some(Archetype::DyingEarth),     // 49 泽火革
    Some(Archetype::HighFantasy),    // 50 火风鼎
    None,                            // 51 震为雷
    None,                            // 52 艮为山
    None,                            // 53 风山渐
    None,                            // 54 雷泽归妹
    None,                            // 55 雷火丰
    None,                            // 56 火山旅
    None,                            // 57 巽为风
    None,                            // 58 兑为泽
    None,                            // 59 风水涣
    None,                            // 60 水泽节
    None,                            // 61 风泽中孚
    None,                            // 62 雷山小过
    Some(Archetype::RealisticEarth), // 63 水火既济
    Some(Archetype::ScienceFiction), // 64 火水未济
];

/// 之卦在离散字段上「接主」所需的动爻数（变占法 4-6 动以之卦为主）。
pub const DOMINANT_CHANGING_LINES: u8 = 4;

/// 纯数据卦象：`fate-engine` 掷出的卦，转成这个世界配方模块能吃的形状。
///
/// 只含数据、不含方法，因此两个 crate 之间没有依赖边（契约 §9.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HexagramFacts {
    /// 世界种子。原样进 [`MetaPhysicsOverrides::randomness_seed`]。
    pub seed: u64,
    /// 本卦文王序，`1..=64`。
    pub primary_index: u8,
    /// 六爻阴阳，索引 0 = 初爻（position 1）。`true` 为阳。
    pub line_yang: [bool; 6],
    /// 哪几爻动（老阳/老阴），索引 0 = 初爻。§11 第三批切片的**加法式新增字段**。
    pub line_changing: [bool; 6],
}

impl HexagramFacts {
    /// 由六爻阴阳与文王序组一份数据：**六爻全静**（没有动爻、没有之卦）。
    ///
    /// 这个签名与 §10 第二批冻结的接缝一字未改；`from_hexagram(Self::new(..))`
    /// 的输出因此与旧实现逐位相同（`tests/hexagram_change.rs` 用 64 卦全枚举钉死）。
    #[must_use]
    pub const fn new(seed: u64, primary_index: u8, line_yang: [bool; 6]) -> Self {
        Self {
            seed,
            primary_index,
            line_yang,
            line_changing: [false; 6],
        }
    }

    /// 由六爻阴阳、**动爻掩码**与文王序组一份数据。
    ///
    /// `line_changing[i] == true` 表示第 `i + 1` 爻动（老阳/老阴）。之卦由
    /// [`Self::transformed_index`] 推出，不需要调用方再给卦序。
    #[must_use]
    pub const fn with_changing(
        seed: u64,
        primary_index: u8,
        line_yang: [bool; 6],
        line_changing: [bool; 6],
    ) -> Self {
        Self {
            seed,
            primary_index,
            line_yang,
            line_changing,
        }
    }

    /// 第 `position`（1..=6，1 = 初爻）爻是否为阳。
    ///
    /// 越界返回 `None`，对应旧 `lineYang` 的 `?.yang === 1`（找不到即 `false`）；
    /// 本模块的映射只在 `1..=6` 上取值。
    #[must_use]
    pub fn line(&self, position: u8) -> Option<bool> {
        if position == 0 || position as usize > LINE_COUNT {
            None
        } else {
            Some(self.line_yang[position as usize - 1])
        }
    }

    /// 第 `position`（1..=6）爻是否动。越界返回 `None`。
    #[must_use]
    pub fn is_changing(&self, position: u8) -> Option<bool> {
        if position == 0 || position as usize > LINE_COUNT {
            None
        } else {
            Some(self.line_changing[position as usize - 1])
        }
    }

    /// 动爻个数，`0..=6`。
    #[must_use]
    pub fn changing_count(&self) -> u8 {
        self.line_changing
            .iter()
            .filter(|changing| **changing)
            .count() as u8
    }

    /// 下卦（初、二、三爻）的八卦二进制序。
    #[must_use]
    pub fn lower_trigram(&self) -> u8 {
        trigram_index([self.line_yang[0], self.line_yang[1], self.line_yang[2]])
    }

    /// 上卦（四、五、上爻）的八卦二进制序。
    #[must_use]
    pub fn upper_trigram(&self) -> u8 {
        trigram_index([self.line_yang[3], self.line_yang[4], self.line_yang[5]])
    }

    /// 之卦的六爻阴阳：**一次性翻转全部动爻**（与 `fate-engine` 的定义同源）。
    ///
    /// 无动爻时返回本卦自身（此时 [`Self::transformed_index`] 是 [`None`]）。
    #[must_use]
    pub fn transformed_line_yang(&self) -> [bool; 6] {
        std::array::from_fn(|offset| self.line_yang[offset] ^ self.line_changing[offset])
    }

    /// 之卦文王序；六爻全静时为 [`None`]。
    #[must_use]
    pub fn transformed_index(&self) -> Option<u8> {
        if self.changing_count() == 0 {
            return None;
        }
        let lines = self.transformed_line_yang();
        let lower = trigram_index([lines[0], lines[1], lines[2]]);
        let upper = trigram_index([lines[3], lines[4], lines[5]]);
        hexagram_index_of(upper, lower)
    }
}

/// `(上卦, 下卦)` → 文王序；组合不存在时返回 [`None`]。
///
/// [`HEXAGRAM_TRIGRAMS`] 是 8×8 = 64 的双射，因此合法入参恒有解；返回 [`Option`]
/// 只是为了让「表被改坏」变成可测的失败，而不是 `panic` 或错卦。
#[must_use]
pub fn hexagram_index_of(upper: u8, lower: u8) -> Option<u8> {
    HEXAGRAM_TRIGRAMS
        .iter()
        .position(|&(candidate_upper, candidate_lower)| {
            candidate_upper == upper && candidate_lower == lower
        })
        .map(|offset| u8::try_from(offset + 1).expect("64 卦下标必可放进 u8"))
}

/// 把卦象映射成世界配方。
///
/// 规则逐条照抄旧 `hexagramToWorldConfig`（`trigramWorldTable.ts:78-136`）：
///
/// | 世界字段 | 规则 | 旧行号 |
/// |---|---|---|
/// | `archetype` | 卦名精调优先，否则上卦家族 | `:88` |
/// | `resource_abundance` | 上卦基数 + 下卦修正 + 二爻 0.2，夹到 `0.2..=2.0` | `:91-93` |
/// | `has_magic_essence` / `mana_conductivity` | 三爻为阳则开灵气、导率取 `max(…, 0.35)` | `:96-101` |
/// | `determinism` / `fate_anchors` | 五爻为阳则 `Strict`，否则上卦家族；锚点 = 非 `Statistical` | `:104-106` |
/// | `narrative_zoom` | 上爻为阳则 `Global`，否则 `Regional` | `:125` |
/// | `allow_sapient` | 恒 `true` | `:107-135` |
///
/// 动爻非空时，之卦按模块文档的「主从 + 插值」规则参与推导；六爻全静时
/// 结果与本卦单卦推导**逐位相同**。
///
/// # Errors
///
/// * [`ConfigError::ZeroSeed`] —— `seed == 0`（`WorldSeed` 不接受 0）。
/// * [`ConfigError::OutOfRange`] —— `primary_index` 不在 `1..=64`。
/// * [`WorldRecipe::validate`] 的任何错误：本函数返回的配方一定已通过校验。
pub fn from_hexagram(facts: HexagramFacts) -> Result<WorldRecipe, ConfigError> {
    let seed = WorldSeed::new(facts.seed)?;
    let index = facts.primary_index;
    if index == 0 || index > HEXAGRAM_COUNT {
        return Err(ConfigError::OutOfRange {
            field: "hexagram.primary_index",
            value: f64::from(index),
            min: 1.0,
            max: f64::from(HEXAGRAM_COUNT),
        });
    }

    let primary = derive(index, facts.line_yang);
    let changing = facts.changing_count();
    let transformed = facts
        .transformed_index()
        .map(|transformed_index| derive(transformed_index, facts.transformed_line_yang()));

    // 主从：4 爻及以上动，以之卦为主（变占法 4-6 动以之卦断）；否则以本卦为主。
    let dominant = if changing >= DOMINANT_CHANGING_LINES {
        transformed
    } else {
        None
    };
    let leading = dominant.unwrap_or(primary);
    // 连续字段的插值终点：无论主从，都是之卦的推导值（无动爻时退化成本卦）。
    let trailing = transformed.unwrap_or(primary);

    let abundance = blend_changing(
        primary.resource_abundance,
        trailing.resource_abundance,
        changing,
    )
    .clamp(MIN_RESOURCE_ABUNDANCE, MAX_RESOURCE_ABUNDANCE);
    let mana_conductivity = blend_changing(
        primary.mana_conductivity,
        trailing.mana_conductivity,
        changing,
    );

    // 天道秩序：离散字段随主卦；命运锚点 = 非统计。
    let determinism = leading.determinism;
    let fate_anchors = determinism != Determinism::Statistical;
    let max_paradox_depth = if fate_anchors {
        FATE_ANCHORED_MAX_PARADOX_DEPTH
    } else {
        STATISTICAL_MAX_PARADOX_DEPTH
    };

    let mut recipe = WorldRecipe::new(seed);
    recipe.archetype = leading.archetype;
    recipe.resource_abundance = Some(abundance);
    recipe.allow_sapient = Some(true);
    recipe.narrative_zoom = Some(leading.narrative_zoom);
    recipe.meta_physics = Some(MetaPhysicsOverrides {
        has_magic_essence: Some(leading.has_magic_essence),
        mana_conductivity: Some(mana_conductivity),
        determinism: Some(determinism),
        randomness_seed: Some(facts.seed),
        fate_anchors: Some(fate_anchors),
        max_paradox_depth: Some(max_paradox_depth),
        ..MetaPhysicsOverrides::default()
    });
    recipe.validate()?;
    Ok(recipe)
}

/// 一方（本卦或之卦）单独推导出来的世界字段。
///
/// 单独拆出来是为了让「本卦值」与「之卦值」用**同一份**规则算，
/// 插值与主从因此不会各自漂移。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Derived {
    /// 原型。
    archetype: Archetype,
    /// 资源丰裕度（已夹到契约范围）。
    resource_abundance: f64,
    /// 是否有灵气。
    has_magic_essence: bool,
    /// 灵气导率。
    mana_conductivity: f64,
    /// 天道秩序。
    determinism: Determinism,
    /// 叙事规模。
    narrative_zoom: ZoomLevel,
}

/// 单卦推导：逐条照抄旧 `hexagramToWorldConfig`（见 [`from_hexagram`] 的表）。
fn derive(index: u8, line_yang: [bool; 6]) -> Derived {
    let (upper, lower) = HEXAGRAM_TRIGRAMS[(index - 1) as usize];
    let profile = TRIGRAM_PROFILES[upper as usize];

    // 资源丰裕度：上卦基数 + 下卦修正 + 二爻加成，然后夹到契约范围。
    let mut abundance =
        profile.base_resource_abundance + LOWER_TRIGRAM_RESOURCE_ADJUST[lower as usize];
    if line_yang[1] {
        abundance += SECOND_LINE_ABUNDANCE_BONUS;
    }

    // 灵气：三爻为阳则必定存在，且导率不低于 0.35。
    let mut has_magic_essence = profile.has_magic_essence;
    let mut mana_conductivity = profile.mana_conductivity;
    if line_yang[2] {
        has_magic_essence = true;
        if mana_conductivity < THIRD_LINE_MIN_MANA_CONDUCTIVITY {
            mana_conductivity = THIRD_LINE_MIN_MANA_CONDUCTIVITY;
        }
    }

    // 天道秩序：五爻为阳则铁律，否则随上卦家族。
    let determinism = if line_yang[4] {
        Determinism::Strict
    } else {
        profile.determinism
    };

    // 叙事规模：上爻为阳则全球，否则区域。
    let narrative_zoom = if line_yang[5] {
        ZoomLevel::Global
    } else {
        ZoomLevel::Regional
    };

    // 原型：卦名精调优先，否则上卦家族（64 卦多对一，不新增变体）。
    let archetype = HEXAGRAM_ARCHETYPE_OVERRIDE[(index - 1) as usize].unwrap_or(profile.archetype);

    Derived {
        archetype,
        resource_abundance: abundance.clamp(MIN_RESOURCE_ABUNDANCE, MAX_RESOURCE_ABUNDANCE),
        has_magic_essence,
        mana_conductivity,
        determinism,
        narrative_zoom,
    }
}

/// 本卦值 → 之卦值的插值（`changing` = 动爻数 `0..=6`）。
///
/// `0` 与 `6` 两端**精确**返回端点值（不走 `a + (b - a) * 1.0`，那会留 1 ulp 误差），
/// 中间四档按 `n / 6` 线性插值。
fn blend_changing(primary: f64, transformed: f64, changing: u8) -> f64 {
    match changing {
        0 => primary,
        6 => transformed,
        _ => {
            let weight = f64::from(changing) / f64::from(LINE_COUNT as u8);
            primary + (transformed - primary) * weight
        }
    }
}
