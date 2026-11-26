//! 干支、五行、紫微布星所需的冻结常量表。
//!
//! 全部为编译期常量，不含任何运行时状态；表值来源见
//! `jobs/JOB-0010-fate-engine/contract.md` §2 与模块文档中的旧工程行号对照。

/// 天干数。
pub const STEM_COUNT: usize = 10;
/// 地支数。
pub const BRANCH_COUNT: usize = 12;
/// 六十甲子数。
pub const CYCLE_COUNT: usize = 60;
/// 五行数。
pub const ELEMENT_COUNT: usize = 5;

/// 天干名（索引即 [`crate::Pillar::stem`] 编码）。
pub const HEAVENLY_STEMS: [&str; STEM_COUNT] =
    ["甲", "乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸"];

/// 地支名（索引即 [`crate::Pillar::branch`] 编码）。
pub const EARTHLY_BRANCHES: [&str; BRANCH_COUNT] = [
    "子", "丑", "寅", "卯", "辰", "巳", "午", "未", "申", "酉", "戌", "亥",
];

/// 五行名，顺序与 [`crate::BaziChart::element_counts`] 一致：木火土金水。
pub const ELEMENT_NAMES: [&str; ELEMENT_COUNT] = ["木", "火", "土", "金", "水"];

/// 木的五行编码。
pub const ELEMENT_WOOD: u8 = 0;
/// 火的五行编码。
pub const ELEMENT_FIRE: u8 = 1;
/// 土的五行编码。
pub const ELEMENT_EARTH: u8 = 2;
/// 金的五行编码。
pub const ELEMENT_METAL: u8 = 3;
/// 水的五行编码。
pub const ELEMENT_WATER: u8 = 4;

/// 天干五行：甲乙木、丙丁火、戊己土、庚辛金、壬癸水。
pub const STEM_ELEMENT: [u8; STEM_COUNT] = [
    ELEMENT_WOOD,
    ELEMENT_WOOD,
    ELEMENT_FIRE,
    ELEMENT_FIRE,
    ELEMENT_EARTH,
    ELEMENT_EARTH,
    ELEMENT_METAL,
    ELEMENT_METAL,
    ELEMENT_WATER,
    ELEMENT_WATER,
];

/// 地支五行：子水、丑土、寅木、卯木、辰土、巳火、午火、未土、申金、酉金、戌土、亥水。
pub const BRANCH_ELEMENT: [u8; BRANCH_COUNT] = [
    ELEMENT_WATER,
    ELEMENT_EARTH,
    ELEMENT_WOOD,
    ELEMENT_WOOD,
    ELEMENT_EARTH,
    ELEMENT_FIRE,
    ELEMENT_FIRE,
    ELEMENT_EARTH,
    ELEMENT_METAL,
    ELEMENT_METAL,
    ELEMENT_EARTH,
    ELEMENT_WATER,
];

/// 地支藏干（本气、中气、余气顺序）。
pub const HIDDEN_STEMS: [&[u8]; BRANCH_COUNT] = [
    &[9],       // 子: 癸
    &[5, 9, 7], // 丑: 己 癸 辛
    &[0, 2, 4], // 寅: 甲 丙 戊
    &[1],       // 卯: 乙
    &[4, 1, 9], // 辰: 戊 乙 癸
    &[2, 6, 4], // 巳: 丙 庚 戊
    &[3, 5],    // 午: 丁 己
    &[5, 3, 1], // 未: 己 丁 乙
    &[6, 8, 4], // 申: 庚 壬 戊
    &[7],       // 酉: 辛
    &[4, 7, 3], // 戌: 戊 辛 丁
    &[8, 0],    // 亥: 壬 甲
];

/// 五虎遁：年干 → 寅月天干起点（甲己丙作首、乙庚戊为头、丙辛庚起、丁壬壬位、戊癸甲寅）。
pub const MONTH_STEM_BASE: [u8; STEM_COUNT] = [2, 4, 6, 8, 0, 2, 4, 6, 8, 0];

/// 十二节气（月首）太阳黄经，立春起序（寅 first），单位为度。
///
/// 与 [`EARTHLY_BRANCHES`] 的子起序相差 2 位，索引换算为 `(branch + 10) % 12`。
pub const TERM_LAMBDAS: [u16; BRANCH_COUNT] =
    [315, 345, 15, 45, 75, 105, 135, 165, 195, 225, 255, 285];

/// 六十甲子纳音五行（0 木、1 火、2 土、3 金、4 水），甲子起序。
pub const NAYIN_ELEMENT: [u8; CYCLE_COUNT] = [
    ELEMENT_METAL,
    ELEMENT_METAL,
    ELEMENT_FIRE,
    ELEMENT_FIRE,
    ELEMENT_WOOD,
    ELEMENT_WOOD,
    ELEMENT_EARTH,
    ELEMENT_EARTH,
    ELEMENT_METAL,
    ELEMENT_METAL,
    ELEMENT_FIRE,
    ELEMENT_FIRE,
    ELEMENT_WATER,
    ELEMENT_WATER,
    ELEMENT_EARTH,
    ELEMENT_EARTH,
    ELEMENT_METAL,
    ELEMENT_METAL,
    ELEMENT_WOOD,
    ELEMENT_WOOD,
    ELEMENT_WATER,
    ELEMENT_WATER,
    ELEMENT_EARTH,
    ELEMENT_EARTH,
    ELEMENT_FIRE,
    ELEMENT_FIRE,
    ELEMENT_WOOD,
    ELEMENT_WOOD,
    ELEMENT_WATER,
    ELEMENT_WATER,
    ELEMENT_METAL,
    ELEMENT_METAL,
    ELEMENT_FIRE,
    ELEMENT_FIRE,
    ELEMENT_WOOD,
    ELEMENT_WOOD,
    ELEMENT_EARTH,
    ELEMENT_EARTH,
    ELEMENT_METAL,
    ELEMENT_METAL,
    ELEMENT_FIRE,
    ELEMENT_FIRE,
    ELEMENT_WATER,
    ELEMENT_WATER,
    ELEMENT_EARTH,
    ELEMENT_EARTH,
    ELEMENT_METAL,
    ELEMENT_METAL,
    ELEMENT_WOOD,
    ELEMENT_WOOD,
    ELEMENT_WATER,
    ELEMENT_WATER,
    ELEMENT_EARTH,
    ELEMENT_EARTH,
    ELEMENT_FIRE,
    ELEMENT_FIRE,
    ELEMENT_WOOD,
    ELEMENT_WOOD,
    ELEMENT_WATER,
    ELEMENT_WATER,
];

/// 纳音五行 → 紫微五行局数（水二、木三、金四、土五、火六），按五行编码索引。
pub const WUXING_JU: [u8; ELEMENT_COUNT] = [3, 6, 5, 4, 2];

/// 五行局名，按五行编码索引。
pub const WUXING_JU_NAMES: [&str; ELEMENT_COUNT] =
    ["木三局", "火六局", "土五局", "金四局", "水二局"];

/// 十二宫名，索引 0 为命宫（与 [`crate::ZiweiChart::palaces`] 顺序一致）。
pub const PALACE_NAMES: [&str; BRANCH_COUNT] = [
    "命宫", "兄弟", "夫妻", "子女", "财帛", "疾厄", "迁移", "交友", "官禄", "田宅", "福德", "父母",
];

/// 紫微星系主星及其相对紫微星宫的偏移（宫位编 1..=12，1=子）。
pub const ZIWEI_SERIES: [(&str, i8); 6] = [
    ("紫微", 0),
    ("天机", -1),
    ("太阳", -3),
    ("武曲", -4),
    ("天同", -5),
    ("廉贞", -8),
];

/// 天府星系主星及其相对天府星宫的偏移（宫位编 1..=12，1=子）。
pub const TIANFU_SERIES: [(&str, i8); 8] = [
    ("天府", 0),
    ("太阴", 1),
    ("贪狼", 2),
    ("巨门", 3),
    ("天相", 4),
    ("天梁", 5),
    ("七杀", 6),
    ("破军", 10),
];

/// 紫微主星总数（紫微星系 6 + 天府星系 8）。
pub const MAIN_STAR_COUNT: usize = ZIWEI_SERIES.len() + TIANFU_SERIES.len();
