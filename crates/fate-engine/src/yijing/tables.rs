//! 只读卦象表：八卦 8 条、六十四卦 64 条（文王序）。
//!
//! 全部逐项直译自旧工程，未做任何再编码：
//!
//! * 八卦名与三爻 ← `packages/fate-core/src/world/yijingData.ts:16-25`（`TRIGRAMS`）；
//! * 64 卦名、全名、五行、上下卦 ← 同文件 `:43-878`（`HEXAGRAMS`）；
//! * 上下卦 → 文王序 ← 同文件 `:881-885`（`findHexagram(upper, lower)`）。
//!
//! # 八卦的二进制序
//!
//! 与旧工程 `lines` 数组同一口径（索引 0 = 初爻）：
//!
//! ```text
//! index = lines[0] | lines[1] << 1 | lines[2] << 2
//! ```
//!
//! 因此乾（☰ 三阳）= 7、坤（☷ 三阴）= 0，本文件的所有表都按这个序排列。
//! 该约定是契约 §9.2 里 `upper_trigram`/`lower_trigram` 的 `0..=7` 定义。

/// 八卦条数。
pub(crate) const TRIGRAM_COUNT: u8 = 8;

/// 六十四卦条数。
pub(crate) const HEXAGRAM_COUNT: u8 = 64;

/// 按二进制序排列的八卦名。
pub(crate) const TRIGRAM_NAMES: [&str; 8] = [
    "坤", // false, false, false 地（土）
    "震", // true, false, false 雷（木）
    "坎", // false, true, false 水（水）
    "兑", // true, true, false 泽（金）
    "艮", // false, false, true 山（土）
    "离", // true, false, true 火（火）
    "巽", // false, true, true 风（木）
    "乾", // true, true, true 天（金）
];

/// 六十四卦的一条记录（文王序，1..=64）。
pub(crate) struct HexagramEntry {
    /// 卦的短名，如「乾」。
    pub(crate) name: &'static str,
    /// 卦的全名，如「乾为天」。
    pub(crate) full_name: &'static str,
    /// 五行编号：0 木、1 火、2 土、3 金、4 水（契约 §9.2）。
    pub(crate) element: u8,
}

/// 六十四卦，下标 = 文王序 - 1。
pub(crate) const HEXAGRAMS: [HexagramEntry; 64] = [
    //  1 乾为天：上乾 下乾，金
    HexagramEntry {
        name: "乾",
        full_name: "乾为天",
        element: 3,
    },
    //  2 坤为地：上坤 下坤，土
    HexagramEntry {
        name: "坤",
        full_name: "坤为地",
        element: 2,
    },
    //  3 水雷屯：上坎 下震，水
    HexagramEntry {
        name: "屯",
        full_name: "水雷屯",
        element: 4,
    },
    //  4 山水蒙：上艮 下坎，土
    HexagramEntry {
        name: "蒙",
        full_name: "山水蒙",
        element: 2,
    },
    //  5 水天需：上坎 下乾，水
    HexagramEntry {
        name: "需",
        full_name: "水天需",
        element: 4,
    },
    //  6 天水讼：上乾 下坎，金
    HexagramEntry {
        name: "讼",
        full_name: "天水讼",
        element: 3,
    },
    //  7 地水师：上坤 下坎，土
    HexagramEntry {
        name: "师",
        full_name: "地水师",
        element: 2,
    },
    //  8 水地比：上坎 下坤，水
    HexagramEntry {
        name: "比",
        full_name: "水地比",
        element: 4,
    },
    //  9 风天小畜：上巽 下乾，木
    HexagramEntry {
        name: "小畜",
        full_name: "风天小畜",
        element: 0,
    },
    // 10 天泽履：上乾 下兑，金
    HexagramEntry {
        name: "履",
        full_name: "天泽履",
        element: 3,
    },
    // 11 地天泰：上坤 下乾，土
    HexagramEntry {
        name: "泰",
        full_name: "地天泰",
        element: 2,
    },
    // 12 天地否：上乾 下坤，金
    HexagramEntry {
        name: "否",
        full_name: "天地否",
        element: 3,
    },
    // 13 天火同人：上乾 下离，金
    HexagramEntry {
        name: "同人",
        full_name: "天火同人",
        element: 3,
    },
    // 14 火天大有：上离 下乾，火
    HexagramEntry {
        name: "大有",
        full_name: "火天大有",
        element: 1,
    },
    // 15 地山谦：上坤 下艮，土
    HexagramEntry {
        name: "谦",
        full_name: "地山谦",
        element: 2,
    },
    // 16 雷地豫：上震 下坤，木
    HexagramEntry {
        name: "豫",
        full_name: "雷地豫",
        element: 0,
    },
    // 17 泽雷随：上兑 下震，金
    HexagramEntry {
        name: "随",
        full_name: "泽雷随",
        element: 3,
    },
    // 18 山风蛊：上艮 下巽，土
    HexagramEntry {
        name: "蛊",
        full_name: "山风蛊",
        element: 2,
    },
    // 19 地泽临：上坤 下兑，土
    HexagramEntry {
        name: "临",
        full_name: "地泽临",
        element: 2,
    },
    // 20 风地观：上巽 下坤，木
    HexagramEntry {
        name: "观",
        full_name: "风地观",
        element: 0,
    },
    // 21 火雷噬嗑：上离 下震，火
    HexagramEntry {
        name: "噬嗑",
        full_name: "火雷噬嗑",
        element: 1,
    },
    // 22 山火贲：上艮 下离，土
    HexagramEntry {
        name: "贲",
        full_name: "山火贲",
        element: 2,
    },
    // 23 山地剥：上艮 下坤，土
    HexagramEntry {
        name: "剥",
        full_name: "山地剥",
        element: 2,
    },
    // 24 地雷复：上坤 下震，土
    HexagramEntry {
        name: "复",
        full_name: "地雷复",
        element: 2,
    },
    // 25 天雷无妄：上乾 下震，金
    HexagramEntry {
        name: "无妄",
        full_name: "天雷无妄",
        element: 3,
    },
    // 26 山天大畜：上艮 下乾，土
    HexagramEntry {
        name: "大畜",
        full_name: "山天大畜",
        element: 2,
    },
    // 27 山雷颐：上艮 下震，土
    HexagramEntry {
        name: "颐",
        full_name: "山雷颐",
        element: 2,
    },
    // 28 泽风大过：上兑 下巽，金
    HexagramEntry {
        name: "大过",
        full_name: "泽风大过",
        element: 3,
    },
    // 29 坎为水：上坎 下坎，水
    HexagramEntry {
        name: "坎",
        full_name: "坎为水",
        element: 4,
    },
    // 30 离为火：上离 下离，火
    HexagramEntry {
        name: "离",
        full_name: "离为火",
        element: 1,
    },
    // 31 泽山咸：上兑 下艮，金
    HexagramEntry {
        name: "咸",
        full_name: "泽山咸",
        element: 3,
    },
    // 32 雷风恒：上震 下巽，木
    HexagramEntry {
        name: "恒",
        full_name: "雷风恒",
        element: 0,
    },
    // 33 天山遁：上乾 下艮，金
    HexagramEntry {
        name: "遁",
        full_name: "天山遁",
        element: 3,
    },
    // 34 雷天大壮：上震 下乾，木
    HexagramEntry {
        name: "大壮",
        full_name: "雷天大壮",
        element: 0,
    },
    // 35 火地晋：上离 下坤，火
    HexagramEntry {
        name: "晋",
        full_name: "火地晋",
        element: 1,
    },
    // 36 地火明夷：上坤 下离，土
    HexagramEntry {
        name: "明夷",
        full_name: "地火明夷",
        element: 2,
    },
    // 37 风火家人：上巽 下离，木
    HexagramEntry {
        name: "家人",
        full_name: "风火家人",
        element: 0,
    },
    // 38 火泽睽：上离 下兑，火
    HexagramEntry {
        name: "睽",
        full_name: "火泽睽",
        element: 1,
    },
    // 39 水山蹇：上坎 下艮，水
    HexagramEntry {
        name: "蹇",
        full_name: "水山蹇",
        element: 4,
    },
    // 40 雷水解：上震 下坎，木
    HexagramEntry {
        name: "解",
        full_name: "雷水解",
        element: 0,
    },
    // 41 山泽损：上艮 下兑，土
    HexagramEntry {
        name: "损",
        full_name: "山泽损",
        element: 2,
    },
    // 42 风雷益：上巽 下震，木
    HexagramEntry {
        name: "益",
        full_name: "风雷益",
        element: 0,
    },
    // 43 泽天夬：上兑 下乾，金
    HexagramEntry {
        name: "夬",
        full_name: "泽天夬",
        element: 3,
    },
    // 44 天风姤：上乾 下巽，金
    HexagramEntry {
        name: "姤",
        full_name: "天风姤",
        element: 3,
    },
    // 45 泽地萃：上兑 下坤，金
    HexagramEntry {
        name: "萃",
        full_name: "泽地萃",
        element: 3,
    },
    // 46 地风升：上坤 下巽，土
    HexagramEntry {
        name: "升",
        full_name: "地风升",
        element: 2,
    },
    // 47 泽水困：上兑 下坎，金
    HexagramEntry {
        name: "困",
        full_name: "泽水困",
        element: 3,
    },
    // 48 水风井：上坎 下巽，水
    HexagramEntry {
        name: "井",
        full_name: "水风井",
        element: 4,
    },
    // 49 泽火革：上兑 下离，金
    HexagramEntry {
        name: "革",
        full_name: "泽火革",
        element: 3,
    },
    // 50 火风鼎：上离 下巽，火
    HexagramEntry {
        name: "鼎",
        full_name: "火风鼎",
        element: 1,
    },
    // 51 震为雷：上震 下震，木
    HexagramEntry {
        name: "震",
        full_name: "震为雷",
        element: 0,
    },
    // 52 艮为山：上艮 下艮，土
    HexagramEntry {
        name: "艮",
        full_name: "艮为山",
        element: 2,
    },
    // 53 风山渐：上巽 下艮，木
    HexagramEntry {
        name: "渐",
        full_name: "风山渐",
        element: 0,
    },
    // 54 雷泽归妹：上震 下兑，木
    HexagramEntry {
        name: "归妹",
        full_name: "雷泽归妹",
        element: 0,
    },
    // 55 雷火丰：上震 下离，木
    HexagramEntry {
        name: "丰",
        full_name: "雷火丰",
        element: 0,
    },
    // 56 火山旅：上离 下艮，火
    HexagramEntry {
        name: "旅",
        full_name: "火山旅",
        element: 1,
    },
    // 57 巽为风：上巽 下巽，木
    HexagramEntry {
        name: "巽",
        full_name: "巽为风",
        element: 0,
    },
    // 58 兑为泽：上兑 下兑，金
    HexagramEntry {
        name: "兑",
        full_name: "兑为泽",
        element: 3,
    },
    // 59 风水涣：上巽 下坎，木
    HexagramEntry {
        name: "涣",
        full_name: "风水涣",
        element: 0,
    },
    // 60 水泽节：上坎 下兑，水
    HexagramEntry {
        name: "节",
        full_name: "水泽节",
        element: 4,
    },
    // 61 风泽中孚：上巽 下兑，木
    HexagramEntry {
        name: "中孚",
        full_name: "风泽中孚",
        element: 0,
    },
    // 62 雷山小过：上震 下艮，木
    HexagramEntry {
        name: "小过",
        full_name: "雷山小过",
        element: 0,
    },
    // 63 水火既济：上坎 下离，水
    HexagramEntry {
        name: "既济",
        full_name: "水火既济",
        element: 4,
    },
    // 64 火水未济：上离 下坎，火
    HexagramEntry {
        name: "未济",
        full_name: "火水未济",
        element: 1,
    },
];

/// `(上卦, 下卦)` → 文王序，下标 = 八卦二进制序。
///
/// 64 个格恰好是 64 卦的一次双射：旧工程 `findHexagram` 的查表结果，
/// 使「由六爻反查卦序」不必再走一次线性搜索。
pub(crate) const HEXAGRAM_INDEX_BY_PAIR: [[u8; 8]; 8] = [
    // 上卦 坤
    [2, 24, 7, 19, 15, 36, 46, 11],
    // 上卦 震
    [16, 51, 40, 54, 62, 55, 32, 34],
    // 上卦 坎
    [8, 3, 29, 60, 39, 63, 48, 5],
    // 上卦 兑
    [45, 17, 47, 58, 31, 49, 28, 43],
    // 上卦 艮
    [23, 27, 4, 41, 52, 22, 18, 26],
    // 上卦 离
    [35, 21, 64, 38, 56, 30, 50, 14],
    // 上卦 巽
    [20, 42, 59, 61, 53, 37, 57, 9],
    // 上卦 乾
    [12, 25, 6, 10, 33, 13, 44, 1],
];

/// 三爻 → 八卦二进制序（恒为 0..=7，无分支、无查表）。
pub(crate) const fn trigram_index(lines: [bool; 3]) -> u8 {
    (lines[0] as u8) | ((lines[1] as u8) << 1) | ((lines[2] as u8) << 2)
}
