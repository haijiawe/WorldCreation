//! 旧引擎逐位对照：期望值来自**执行旧 TypeScript 引擎**的输出，而不是抄自本实现。
//!
//! 旧实现（只读证据，位于 `<legacy-repo>`）：
//!
//! * `packages\fate-core\src\world\YijingSystem.ts` —— 蓍草/铜钱起卦、`mulberry32`、
//!   时间起卦（即梅花易数 `castHexagramByTime`）；
//! * `packages\fate-core\src\world\yijing\worldHexagram.ts` —— 变卦链、纪元夹取、时局判定；
//! * `packages\fate-core\src\world\yijingData.ts` —— 八卦与六十四卦表（文王序）。
//!
//! # 这些向量是怎么来的
//!
//! 把上面三个 `.ts` 原样复制到同一相对布局下（`world\`、`world\yijing\`），**只**把相对
//! import 的说明符补上 `.ts` 扩展名（`Compare-Object` 验证过：除此之外逐字节相同），
//! 再用 node v24 内置的类型擦除直接执行——旧模块因此跑在它自己写的代码上，而不是我
//! 转述的「等价实现」：
//!
//! ```text
//! node gen.mjs        # 生成 out/old_engine_vectors.rs，即下面这些常量表
//! ```
//!
//! `gen.mjs` 只调用旧模块的公开入口（`castWorldSituationHexagram`、`castHexagramByTime`、
//! `primalHexEvolution`、`eraHexagramAt`、`situationVerdict`、`HEXAGRAMS`），不参与任何
//! 卦理运算。因此本文件的断言是「本实现 vs 旧实现」的对照，而不是「本实现 vs 本实现」。
//!
//! # 覆盖
//!
//! | 组 | 规模 | 对应能力 |
//! | --- | --- | --- |
//! | `MULBERRY32_STREAM` | 7 个种子 × 前 6 个输出 | 随机源逐位一致 |
//! | `CASTS` | 15 个种子 × 2 种起卦法 | 蓍草/铜钱起卦 |
//! | `SEED_DIGEST` | 1000 个种子 × 2 种起卦法 = 2000 条读数 | 起卦全域漂移检测 |
//! | `MEIHUA` | 14 个时刻（含 0、负数、`i32` 两极） | 梅花易数·时间起卦 |
//! | `MEIHUA_DIGEST` | 8 年 × 12 月 × 5 日 × 5 时 = 2400 条读数 | 梅花全域漂移检测 |
//! | `HEXAGRAM_TABLE` | 全部 64 卦 | 卦表（卦序/卦名/五行/上下卦） |
//! | `EVOLUTION` | 6 个种子的完整变易链 | 变卦（CAP-011） |
//! | `ERA_CLAMP` | 9 个纪元实参（含负数与越界） | 纪元夹取 |
//! | `VERDICTS` | 6 个本卦 × 64 个时局卦 = 384 条判定 | 时局判定 |
//!
//! 规范的 ASCII 形态（两侧同构，`-1` 表示无之卦）：
//! `<key>|<index>|<upper>|<lower>|<element>|<6 位阴阳>|<6 位动爻>|<transformed>;`
//!
//! 文件末尾另有一组**性质测试**，钉的是规则本身（链尾 = 之卦、翻回去 = 本卦、时局夹取等）；
//! 它们不是旧引擎向量，标注清楚以免混淆两类证据。

use fate_engine::yijing::{
    CastMoment, CastingMethod, HexagramLine, HexagramReading, Mulberry32, SituationKind,
    TRIGRAM_ORDINALS, cast_by_numbers, cast_by_time, cast_hexagram, era_hexagram_at, hexagram_name,
    hexagram_of_lines, hexagram_short_name, primal_hex_evolution, situation_verdict,
};

// @generated 由**执行**旧 TypeScript 引擎（<legacy-repo>\packages\fate-core）产生，
// 不是转抄。重新生成时把 gen.mjs 放在逐字节补丁后的源码旁边再跑。

/// `mulberry32` 的原始 u32 序列：`(种子, 前 6 个输出)`。
pub const MULBERRY32_STREAM: [(u64, [u32; 6]); 7] = [
    (
        0,
        [
            1144304738u32,
            1416247u32,
            958946056u32,
            627933444u32,
            2007157716u32,
            2340967985u32,
        ],
    ),
    (
        1,
        [
            2693262067u32,
            11749833u32,
            2265367787u32,
            4213581821u32,
            4159151403u32,
            1207330352u32,
        ],
    ),
    (
        7,
        [
            50271532u32,
            266108690u32,
            4195786334u32,
            3002305430u32,
            2239590375u32,
            1741702388u32,
        ],
    ),
    (
        42,
        [
            2581720956u32,
            1925393290u32,
            3661312704u32,
            2876485805u32,
            750819978u32,
            2261697747u32,
        ],
    ),
    (
        12345,
        [
            4207900869u32,
            1317490944u32,
            2079646450u32,
            3513001552u32,
            2187978186u32,
            1492380277u32,
        ],
    ),
    (
        4294967295,
        [
            3850105811u32,
            813802916u32,
            3073704848u32,
            4054706436u32,
            3630262831u32,
            2315588663u32,
        ],
    ),
    (
        4294967303,
        [
            50271532u32,
            266108690u32,
            4195786334u32,
            3002305430u32,
            2239590375u32,
            1741702388u32,
        ],
    ),
];

/// 显式读数：`(起卦法 0=蓍草 1=铜钱, 种子, 打包值)`。
pub const CASTS: [(u8, u64, Packed); 30] = [
    (
        0,
        0,
        (43, 3, 7, 3, [1, 1, 1, 1, 1, 0], [0, 1, 0, 1, 0, 0], 63),
    ),
    (
        0,
        1,
        (4, 4, 2, 2, [0, 1, 0, 0, 0, 1], [0, 1, 0, 1, 1, 0], 12),
    ),
    (
        0,
        2,
        (46, 0, 6, 2, [0, 1, 1, 0, 0, 0], [0, 0, 0, 0, 0, 0], -1),
    ),
    (
        0,
        3,
        (50, 5, 6, 1, [0, 1, 1, 1, 0, 1], [0, 1, 0, 1, 0, 0], 52),
    ),
    (
        0,
        7,
        (41, 4, 3, 2, [1, 1, 0, 0, 0, 1], [1, 1, 1, 0, 0, 0], 52),
    ),
    (
        0,
        42,
        (29, 2, 2, 4, [0, 1, 0, 0, 1, 0], [0, 0, 0, 0, 1, 0], 7),
    ),
    (
        0,
        100,
        (19, 0, 3, 2, [1, 1, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0], -1),
    ),
    (
        0,
        255,
        (49, 3, 5, 3, [1, 0, 1, 1, 1, 0], [0, 1, 0, 1, 0, 0], 5),
    ),
    (
        0,
        1000,
        (20, 6, 0, 0, [0, 0, 0, 0, 1, 1], [0, 0, 0, 0, 1, 0], 23),
    ),
    (
        0,
        12345,
        (18, 4, 6, 2, [0, 1, 1, 0, 0, 1], [1, 0, 0, 0, 0, 0], 26),
    ),
    (
        0,
        65535,
        (61, 6, 3, 0, [1, 1, 0, 0, 1, 1], [0, 0, 0, 0, 0, 0], -1),
    ),
    (
        0,
        123456789,
        (17, 3, 1, 3, [1, 0, 0, 1, 1, 0], [0, 1, 0, 0, 0, 0], 58),
    ),
    (
        0,
        4294967295,
        (7, 0, 2, 2, [0, 1, 0, 0, 0, 0], [0, 0, 0, 1, 0, 0], 40),
    ),
    (
        0,
        4294967303,
        (41, 4, 3, 2, [1, 1, 0, 0, 0, 1], [1, 1, 1, 0, 0, 0], 52),
    ),
    (
        0,
        9007199254740991,
        (7, 0, 2, 2, [0, 1, 0, 0, 0, 0], [0, 0, 0, 1, 0, 0], 40),
    ),
    (
        1,
        0,
        (64, 5, 2, 1, [0, 1, 0, 1, 0, 1], [1, 0, 0, 0, 0, 1], 54),
    ),
    (
        1,
        1,
        (16, 1, 0, 0, [0, 0, 0, 1, 0, 0], [0, 0, 0, 0, 1, 1], 12),
    ),
    (
        1,
        2,
        (14, 5, 7, 1, [1, 1, 1, 1, 0, 1], [0, 1, 0, 0, 0, 0], 30),
    ),
    (
        1,
        3,
        (54, 1, 3, 0, [1, 1, 0, 1, 0, 0], [0, 0, 1, 0, 0, 0], 34),
    ),
    (
        1,
        7,
        (30, 5, 5, 1, [1, 0, 1, 1, 0, 1], [0, 0, 0, 0, 0, 0], -1),
    ),
    (
        1,
        42,
        (12, 7, 0, 3, [0, 0, 0, 1, 1, 1], [0, 0, 0, 0, 0, 1], 45),
    ),
    (
        1,
        100,
        (11, 0, 7, 2, [1, 1, 1, 0, 0, 0], [0, 1, 0, 0, 1, 0], 63),
    ),
    (
        1,
        255,
        (11, 0, 7, 2, [1, 1, 1, 0, 0, 0], [0, 0, 0, 1, 0, 1], 14),
    ),
    (
        1,
        1000,
        (5, 2, 7, 4, [1, 1, 1, 0, 1, 0], [1, 0, 0, 0, 1, 1], 18),
    ),
    (
        1,
        12345,
        (3, 2, 1, 4, [1, 0, 0, 0, 1, 0], [0, 0, 0, 0, 1, 1], 27),
    ),
    (
        1,
        65535,
        (58, 3, 3, 3, [1, 1, 0, 1, 1, 0], [0, 0, 0, 0, 0, 0], -1),
    ),
    (
        1,
        123456789,
        (48, 2, 6, 4, [0, 1, 1, 0, 1, 0], [0, 0, 0, 1, 0, 0], 28),
    ),
    (
        1,
        4294967295,
        (48, 2, 6, 4, [0, 1, 1, 0, 1, 0], [0, 1, 0, 0, 0, 0], 39),
    ),
    (
        1,
        4294967303,
        (30, 5, 5, 1, [1, 0, 1, 1, 0, 1], [0, 0, 0, 0, 0, 0], -1),
    ),
    (
        1,
        9007199254740991,
        (48, 2, 6, 4, [0, 1, 1, 0, 1, 0], [0, 1, 0, 0, 0, 0], 39),
    ),
];

/// 2000 条规范串的 FNV-1a 64 摘要：1000 个种子 × 2 种起卦法。
pub const SEED_DIGEST: &str = "3574f425286da08c";
/// 种子扫掠的第一条规范串（格式检查用）。
pub const SEED_FIRST_CANON: &str = "0000000000000000|43|3|7|3|111110|010100|63;";

/// 梅花时间起卦：`((年, 月, 日, 时), 打包值)`。
pub const MEIHUA: [(Moment, Packed); 14] = [
    (
        (2024, 2, 4, 17),
        (39, 2, 4, 4, [0, 0, 1, 0, 1, 0], [1, 0, 0, 0, 0, 0], 63),
    ),
    (
        (1991, 12, 31, 23),
        (43, 3, 7, 3, [1, 1, 1, 1, 1, 0], [0, 0, 0, 0, 1, 0], 34),
    ),
    (
        (2000, 1, 1, 0),
        (58, 3, 3, 3, [1, 1, 0, 1, 1, 0], [0, 0, 0, 1, 0, 0], 60),
    ),
    (
        (2025, 6, 15, 12),
        (60, 2, 3, 4, [1, 1, 0, 0, 1, 0], [0, 0, 0, 0, 0, 1], 61),
    ),
    (
        (1970, 1, 1, 1),
        (32, 1, 6, 0, [0, 1, 1, 1, 0, 0], [0, 0, 0, 0, 1, 0], 28),
    ),
    (
        (1984, 2, 2, 2),
        (40, 1, 2, 0, [0, 1, 0, 1, 0, 0], [0, 0, 0, 1, 0, 0], 7),
    ),
    (
        (2023, 11, 7, 9),
        (10, 7, 3, 3, [1, 1, 0, 1, 1, 1], [0, 0, 0, 1, 0, 0], 61),
    ),
    (
        (2026, 11, 20, 8),
        (1, 7, 7, 3, [1, 1, 1, 1, 1, 1], [1, 0, 0, 0, 0, 0], 44),
    ),
    (
        (1, 1, 1, 1),
        (21, 5, 1, 1, [1, 0, 0, 1, 0, 1], [0, 0, 0, 1, 0, 0], 27),
    ),
    (
        (0, 0, 0, 0),
        (2, 0, 0, 2, [0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 1], 23),
    ),
    (
        (-5, 3, 8, -7),
        (39, 2, 4, 4, [0, 0, 1, 0, 1, 0], [0, 0, 0, 0, 1, 0], 15),
    ),
    (
        (-1, -1, -1, -1),
        (42, 6, 1, 0, [1, 0, 0, 0, 1, 1], [0, 1, 0, 0, 0, 0], 61),
    ),
    (
        (2147483647, 2147483647, 2147483647, 2147483647),
        (42, 6, 1, 0, [1, 0, 0, 0, 1, 1], [0, 0, 0, 1, 0, 0], 25),
    ),
    (
        (-2147483648, -2147483648, -2147483648, -2147483648),
        (2, 0, 0, 2, [0, 0, 0, 0, 0, 0], [0, 0, 0, 1, 0, 0], 16),
    ),
];

/// 2400 个梅花时刻（8 年 × 12 月 × 5 日 × 5 时）的 FNV-1a 64 摘要。
pub const MEIHUA_DIGEST: &str = "4a2cf1c48d1f9ec1";

/// 全部 64 卦的 `(卦序, 简称, 全名, 五行, 上卦二进制, 下卦二进制)`。
pub const HEXAGRAM_TABLE: [(u8, &str, &str, u8, u8, u8); 64] = [
    (1, "乾", "乾为天", 3, 7, 7),
    (2, "坤", "坤为地", 2, 0, 0),
    (3, "屯", "水雷屯", 4, 2, 1),
    (4, "蒙", "山水蒙", 2, 4, 2),
    (5, "需", "水天需", 4, 2, 7),
    (6, "讼", "天水讼", 3, 7, 2),
    (7, "师", "地水师", 2, 0, 2),
    (8, "比", "水地比", 4, 2, 0),
    (9, "小畜", "风天小畜", 0, 6, 7),
    (10, "履", "天泽履", 3, 7, 3),
    (11, "泰", "地天泰", 2, 0, 7),
    (12, "否", "天地否", 3, 7, 0),
    (13, "同人", "天火同人", 3, 7, 5),
    (14, "大有", "火天大有", 1, 5, 7),
    (15, "谦", "地山谦", 2, 0, 4),
    (16, "豫", "雷地豫", 0, 1, 0),
    (17, "随", "泽雷随", 3, 3, 1),
    (18, "蛊", "山风蛊", 2, 4, 6),
    (19, "临", "地泽临", 2, 0, 3),
    (20, "观", "风地观", 0, 6, 0),
    (21, "噬嗑", "火雷噬嗑", 1, 5, 1),
    (22, "贲", "山火贲", 2, 4, 5),
    (23, "剥", "山地剥", 2, 4, 0),
    (24, "复", "地雷复", 2, 0, 1),
    (25, "无妄", "天雷无妄", 3, 7, 1),
    (26, "大畜", "山天大畜", 2, 4, 7),
    (27, "颐", "山雷颐", 2, 4, 1),
    (28, "大过", "泽风大过", 3, 3, 6),
    (29, "坎", "坎为水", 4, 2, 2),
    (30, "离", "离为火", 1, 5, 5),
    (31, "咸", "泽山咸", 3, 3, 4),
    (32, "恒", "雷风恒", 0, 1, 6),
    (33, "遁", "天山遁", 3, 7, 4),
    (34, "大壮", "雷天大壮", 0, 1, 7),
    (35, "晋", "火地晋", 1, 5, 0),
    (36, "明夷", "地火明夷", 2, 0, 5),
    (37, "家人", "风火家人", 0, 6, 5),
    (38, "睽", "火泽睽", 1, 5, 3),
    (39, "蹇", "水山蹇", 4, 2, 4),
    (40, "解", "雷水解", 0, 1, 2),
    (41, "损", "山泽损", 2, 4, 3),
    (42, "益", "风雷益", 0, 6, 1),
    (43, "夬", "泽天夬", 3, 3, 7),
    (44, "姤", "天风姤", 3, 7, 6),
    (45, "萃", "泽地萃", 3, 3, 0),
    (46, "升", "地风升", 2, 0, 6),
    (47, "困", "泽水困", 3, 3, 2),
    (48, "井", "水风井", 4, 2, 6),
    (49, "革", "泽火革", 3, 3, 5),
    (50, "鼎", "火风鼎", 1, 5, 6),
    (51, "震", "震为雷", 0, 1, 1),
    (52, "艮", "艮为山", 2, 4, 4),
    (53, "渐", "风山渐", 0, 6, 4),
    (54, "归妹", "雷泽归妹", 0, 1, 3),
    (55, "丰", "雷火丰", 0, 1, 5),
    (56, "旅", "火山旅", 1, 5, 4),
    (57, "巽", "巽为风", 0, 6, 6),
    (58, "兑", "兑为泽", 3, 3, 3),
    (59, "涣", "风水涣", 0, 6, 2),
    (60, "节", "水泽节", 4, 2, 3),
    (61, "中孚", "风泽中孚", 0, 6, 3),
    (62, "小过", "雷山小过", 0, 1, 4),
    (63, "既济", "水火既济", 4, 2, 5),
    (64, "未济", "火水未济", 1, 5, 2),
];

/// `(种子, 本卦打包值, 变易链 [(纪元, 卦序, 动爻; 255 = 无)])`。
pub const EVOLUTION: [(u64, Packed, &Chain); 6] = [
    (
        3,
        (50, 5, 6, 1, [0, 1, 1, 1, 0, 1], [0, 1, 0, 1, 0, 0], 52),
        &[(0, 50, 255), (1, 56, 2), (2, 52, 4)],
    ),
    (
        5,
        (39, 2, 4, 4, [0, 0, 1, 0, 1, 0], [0, 0, 0, 0, 1, 0], 15),
        &[(0, 39, 255), (1, 15, 5)],
    ),
    (
        7,
        (41, 4, 3, 2, [1, 1, 0, 0, 0, 1], [1, 1, 1, 0, 0, 0], 52),
        &[(0, 41, 255), (1, 4, 1), (2, 23, 2), (3, 52, 3)],
    ),
    (
        11,
        (2, 0, 0, 2, [0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0], -1),
        &[(0, 2, 255)],
    ),
    (
        13,
        (44, 7, 6, 3, [0, 1, 1, 1, 1, 1], [0, 0, 1, 1, 1, 1], 7),
        &[(0, 44, 255), (1, 6, 3), (2, 59, 4), (3, 4, 5), (4, 7, 6)],
    ),
    (
        12345,
        (18, 4, 6, 2, [0, 1, 1, 0, 0, 1], [1, 0, 0, 0, 0, 0], 26),
        &[(0, 18, 255), (1, 26, 1)],
    ),
];

/// `eraHexagramAt` 的纪元夹取，本卦种子 5：`(纪元实参, 期望纪元, 期望卦序)`。
pub const ERA_CLAMP: [(i64, u8, u8); 9] = [
    (-5, 0, 39),
    (-1, 0, 39),
    (0, 0, 39),
    (1, 1, 15),
    (2, 1, 15),
    (3, 1, 15),
    (5, 1, 15),
    (6, 1, 15),
    (9, 1, 15),
];
/// 夹取用例取自哪个本卦种子。
pub const ERA_SOURCE_SEED: u64 = 5;

/// `situationVerdict`: `(primal seed, situation index, 6 yang bits low=初, kind 0=合道 1=变易已至 2=乖离 3=无卦)`.
pub const VERDICTS: [(u64, u8, &str, u8); 384] = [
    (1, 2, "000000", 2),
    (1, 24, "100000", 2),
    (1, 7, "010000", 2),
    (1, 19, "110000", 2),
    (1, 15, "001000", 2),
    (1, 36, "101000", 2),
    (1, 46, "011000", 2),
    (1, 11, "111000", 2),
    (1, 16, "000100", 2),
    (1, 51, "100100", 2),
    (1, 40, "010100", 2),
    (1, 54, "110100", 2),
    (1, 62, "001100", 2),
    (1, 55, "101100", 2),
    (1, 32, "011100", 2),
    (1, 34, "111100", 2),
    (1, 8, "000010", 2),
    (1, 3, "100010", 2),
    (1, 29, "010010", 2),
    (1, 60, "110010", 2),
    (1, 39, "001010", 2),
    (1, 63, "101010", 2),
    (1, 48, "011010", 2),
    (1, 5, "111010", 2),
    (1, 45, "000110", 2),
    (1, 17, "100110", 2),
    (1, 47, "010110", 2),
    (1, 58, "110110", 2),
    (1, 31, "001110", 2),
    (1, 49, "101110", 2),
    (1, 28, "011110", 2),
    (1, 43, "111110", 2),
    (1, 23, "000001", 1),
    (1, 27, "100001", 2),
    (1, 4, "010001", 0),
    (1, 41, "110001", 2),
    (1, 52, "001001", 2),
    (1, 22, "101001", 2),
    (1, 18, "011001", 2),
    (1, 26, "111001", 2),
    (1, 35, "000101", 1),
    (1, 21, "100101", 2),
    (1, 64, "010101", 2),
    (1, 38, "110101", 2),
    (1, 56, "001101", 2),
    (1, 30, "101101", 2),
    (1, 50, "011101", 2),
    (1, 14, "111101", 2),
    (1, 20, "000011", 2),
    (1, 42, "100011", 2),
    (1, 59, "010011", 2),
    (1, 61, "110011", 2),
    (1, 53, "001011", 2),
    (1, 37, "101011", 2),
    (1, 57, "011011", 2),
    (1, 9, "111011", 2),
    (1, 12, "000111", 1),
    (1, 25, "100111", 2),
    (1, 6, "010111", 2),
    (1, 10, "110111", 2),
    (1, 33, "001111", 2),
    (1, 13, "101111", 2),
    (1, 44, "011111", 2),
    (1, 1, "111111", 2),
    (2, 2, "000000", 2),
    (2, 24, "100000", 2),
    (2, 7, "010000", 2),
    (2, 19, "110000", 2),
    (2, 15, "001000", 2),
    (2, 36, "101000", 2),
    (2, 46, "011000", 0),
    (2, 11, "111000", 2),
    (2, 16, "000100", 2),
    (2, 51, "100100", 2),
    (2, 40, "010100", 2),
    (2, 54, "110100", 2),
    (2, 62, "001100", 2),
    (2, 55, "101100", 2),
    (2, 32, "011100", 2),
    (2, 34, "111100", 2),
    (2, 8, "000010", 2),
    (2, 3, "100010", 2),
    (2, 29, "010010", 2),
    (2, 60, "110010", 2),
    (2, 39, "001010", 2),
    (2, 63, "101010", 2),
    (2, 48, "011010", 2),
    (2, 5, "111010", 2),
    (2, 45, "000110", 2),
    (2, 17, "100110", 2),
    (2, 47, "010110", 2),
    (2, 58, "110110", 2),
    (2, 31, "001110", 2),
    (2, 49, "101110", 2),
    (2, 28, "011110", 2),
    (2, 43, "111110", 2),
    (2, 23, "000001", 2),
    (2, 27, "100001", 2),
    (2, 4, "010001", 2),
    (2, 41, "110001", 2),
    (2, 52, "001001", 2),
    (2, 22, "101001", 2),
    (2, 18, "011001", 2),
    (2, 26, "111001", 2),
    (2, 35, "000101", 2),
    (2, 21, "100101", 2),
    (2, 64, "010101", 2),
    (2, 38, "110101", 2),
    (2, 56, "001101", 2),
    (2, 30, "101101", 2),
    (2, 50, "011101", 2),
    (2, 14, "111101", 2),
    (2, 20, "000011", 2),
    (2, 42, "100011", 2),
    (2, 59, "010011", 2),
    (2, 61, "110011", 2),
    (2, 53, "001011", 2),
    (2, 37, "101011", 2),
    (2, 57, "011011", 2),
    (2, 9, "111011", 2),
    (2, 12, "000111", 2),
    (2, 25, "100111", 2),
    (2, 6, "010111", 2),
    (2, 10, "110111", 2),
    (2, 33, "001111", 2),
    (2, 13, "101111", 2),
    (2, 44, "011111", 2),
    (2, 1, "111111", 2),
    (5, 2, "000000", 2),
    (5, 24, "100000", 2),
    (5, 7, "010000", 2),
    (5, 19, "110000", 2),
    (5, 15, "001000", 1),
    (5, 36, "101000", 2),
    (5, 46, "011000", 2),
    (5, 11, "111000", 2),
    (5, 16, "000100", 2),
    (5, 51, "100100", 2),
    (5, 40, "010100", 2),
    (5, 54, "110100", 2),
    (5, 62, "001100", 2),
    (5, 55, "101100", 2),
    (5, 32, "011100", 2),
    (5, 34, "111100", 2),
    (5, 8, "000010", 2),
    (5, 3, "100010", 2),
    (5, 29, "010010", 2),
    (5, 60, "110010", 2),
    (5, 39, "001010", 0),
    (5, 63, "101010", 2),
    (5, 48, "011010", 2),
    (5, 5, "111010", 2),
    (5, 45, "000110", 2),
    (5, 17, "100110", 2),
    (5, 47, "010110", 2),
    (5, 58, "110110", 2),
    (5, 31, "001110", 2),
    (5, 49, "101110", 2),
    (5, 28, "011110", 2),
    (5, 43, "111110", 2),
    (5, 23, "000001", 2),
    (5, 27, "100001", 2),
    (5, 4, "010001", 2),
    (5, 41, "110001", 2),
    (5, 52, "001001", 2),
    (5, 22, "101001", 2),
    (5, 18, "011001", 2),
    (5, 26, "111001", 2),
    (5, 35, "000101", 2),
    (5, 21, "100101", 2),
    (5, 64, "010101", 2),
    (5, 38, "110101", 2),
    (5, 56, "001101", 2),
    (5, 30, "101101", 2),
    (5, 50, "011101", 2),
    (5, 14, "111101", 2),
    (5, 20, "000011", 2),
    (5, 42, "100011", 2),
    (5, 59, "010011", 2),
    (5, 61, "110011", 2),
    (5, 53, "001011", 2),
    (5, 37, "101011", 2),
    (5, 57, "011011", 2),
    (5, 9, "111011", 2),
    (5, 12, "000111", 2),
    (5, 25, "100111", 2),
    (5, 6, "010111", 2),
    (5, 10, "110111", 2),
    (5, 33, "001111", 2),
    (5, 13, "101111", 2),
    (5, 44, "011111", 2),
    (5, 1, "111111", 2),
    (7, 2, "000000", 2),
    (7, 24, "100000", 2),
    (7, 7, "010000", 2),
    (7, 19, "110000", 2),
    (7, 15, "001000", 2),
    (7, 36, "101000", 2),
    (7, 46, "011000", 2),
    (7, 11, "111000", 2),
    (7, 16, "000100", 2),
    (7, 51, "100100", 2),
    (7, 40, "010100", 2),
    (7, 54, "110100", 2),
    (7, 62, "001100", 2),
    (7, 55, "101100", 2),
    (7, 32, "011100", 2),
    (7, 34, "111100", 2),
    (7, 8, "000010", 2),
    (7, 3, "100010", 2),
    (7, 29, "010010", 2),
    (7, 60, "110010", 2),
    (7, 39, "001010", 2),
    (7, 63, "101010", 2),
    (7, 48, "011010", 2),
    (7, 5, "111010", 2),
    (7, 45, "000110", 2),
    (7, 17, "100110", 2),
    (7, 47, "010110", 2),
    (7, 58, "110110", 2),
    (7, 31, "001110", 2),
    (7, 49, "101110", 2),
    (7, 28, "011110", 2),
    (7, 43, "111110", 2),
    (7, 23, "000001", 1),
    (7, 27, "100001", 2),
    (7, 4, "010001", 1),
    (7, 41, "110001", 0),
    (7, 52, "001001", 1),
    (7, 22, "101001", 2),
    (7, 18, "011001", 2),
    (7, 26, "111001", 2),
    (7, 35, "000101", 2),
    (7, 21, "100101", 2),
    (7, 64, "010101", 2),
    (7, 38, "110101", 2),
    (7, 56, "001101", 2),
    (7, 30, "101101", 2),
    (7, 50, "011101", 2),
    (7, 14, "111101", 2),
    (7, 20, "000011", 2),
    (7, 42, "100011", 2),
    (7, 59, "010011", 2),
    (7, 61, "110011", 2),
    (7, 53, "001011", 2),
    (7, 37, "101011", 2),
    (7, 57, "011011", 2),
    (7, 9, "111011", 2),
    (7, 12, "000111", 2),
    (7, 25, "100111", 2),
    (7, 6, "010111", 2),
    (7, 10, "110111", 2),
    (7, 33, "001111", 2),
    (7, 13, "101111", 2),
    (7, 44, "011111", 2),
    (7, 1, "111111", 2),
    (11, 2, "000000", 0),
    (11, 24, "100000", 2),
    (11, 7, "010000", 2),
    (11, 19, "110000", 2),
    (11, 15, "001000", 2),
    (11, 36, "101000", 2),
    (11, 46, "011000", 2),
    (11, 11, "111000", 2),
    (11, 16, "000100", 2),
    (11, 51, "100100", 2),
    (11, 40, "010100", 2),
    (11, 54, "110100", 2),
    (11, 62, "001100", 2),
    (11, 55, "101100", 2),
    (11, 32, "011100", 2),
    (11, 34, "111100", 2),
    (11, 8, "000010", 2),
    (11, 3, "100010", 2),
    (11, 29, "010010", 2),
    (11, 60, "110010", 2),
    (11, 39, "001010", 2),
    (11, 63, "101010", 2),
    (11, 48, "011010", 2),
    (11, 5, "111010", 2),
    (11, 45, "000110", 2),
    (11, 17, "100110", 2),
    (11, 47, "010110", 2),
    (11, 58, "110110", 2),
    (11, 31, "001110", 2),
    (11, 49, "101110", 2),
    (11, 28, "011110", 2),
    (11, 43, "111110", 2),
    (11, 23, "000001", 2),
    (11, 27, "100001", 2),
    (11, 4, "010001", 2),
    (11, 41, "110001", 2),
    (11, 52, "001001", 2),
    (11, 22, "101001", 2),
    (11, 18, "011001", 2),
    (11, 26, "111001", 2),
    (11, 35, "000101", 2),
    (11, 21, "100101", 2),
    (11, 64, "010101", 2),
    (11, 38, "110101", 2),
    (11, 56, "001101", 2),
    (11, 30, "101101", 2),
    (11, 50, "011101", 2),
    (11, 14, "111101", 2),
    (11, 20, "000011", 2),
    (11, 42, "100011", 2),
    (11, 59, "010011", 2),
    (11, 61, "110011", 2),
    (11, 53, "001011", 2),
    (11, 37, "101011", 2),
    (11, 57, "011011", 2),
    (11, 9, "111011", 2),
    (11, 12, "000111", 2),
    (11, 25, "100111", 2),
    (11, 6, "010111", 2),
    (11, 10, "110111", 2),
    (11, 33, "001111", 2),
    (11, 13, "101111", 2),
    (11, 44, "011111", 2),
    (11, 1, "111111", 2),
    (42, 2, "000000", 2),
    (42, 24, "100000", 2),
    (42, 7, "010000", 1),
    (42, 19, "110000", 2),
    (42, 15, "001000", 2),
    (42, 36, "101000", 2),
    (42, 46, "011000", 2),
    (42, 11, "111000", 2),
    (42, 16, "000100", 2),
    (42, 51, "100100", 2),
    (42, 40, "010100", 2),
    (42, 54, "110100", 2),
    (42, 62, "001100", 2),
    (42, 55, "101100", 2),
    (42, 32, "011100", 2),
    (42, 34, "111100", 2),
    (42, 8, "000010", 2),
    (42, 3, "100010", 2),
    (42, 29, "010010", 0),
    (42, 60, "110010", 2),
    (42, 39, "001010", 2),
    (42, 63, "101010", 2),
    (42, 48, "011010", 2),
    (42, 5, "111010", 2),
    (42, 45, "000110", 2),
    (42, 17, "100110", 2),
    (42, 47, "010110", 2),
    (42, 58, "110110", 2),
    (42, 31, "001110", 2),
    (42, 49, "101110", 2),
    (42, 28, "011110", 2),
    (42, 43, "111110", 2),
    (42, 23, "000001", 2),
    (42, 27, "100001", 2),
    (42, 4, "010001", 2),
    (42, 41, "110001", 2),
    (42, 52, "001001", 2),
    (42, 22, "101001", 2),
    (42, 18, "011001", 2),
    (42, 26, "111001", 2),
    (42, 35, "000101", 2),
    (42, 21, "100101", 2),
    (42, 64, "010101", 2),
    (42, 38, "110101", 2),
    (42, 56, "001101", 2),
    (42, 30, "101101", 2),
    (42, 50, "011101", 2),
    (42, 14, "111101", 2),
    (42, 20, "000011", 2),
    (42, 42, "100011", 2),
    (42, 59, "010011", 2),
    (42, 61, "110011", 2),
    (42, 53, "001011", 2),
    (42, 37, "101011", 2),
    (42, 57, "011011", 2),
    (42, 9, "111011", 2),
    (42, 12, "000111", 2),
    (42, 25, "100111", 2),
    (42, 6, "010111", 2),
    (42, 10, "110111", 2),
    (42, 33, "001111", 2),
    (42, 13, "101111", 2),
    (42, 44, "011111", 2),
    (42, 1, "111111", 2),
];

/// `situationVerdict(null, primal)` -> kind (无卦).
pub const VERDICT_NONE: u8 = 3;
/// `VERDICTS` 的判定类别直方图（自查用：用例集不能全是同一类）。
pub const VERDICT_HISTOGRAM: [usize; 4] = [6, 8, 370, 0];

/// 一次读数压平成可比较的元组：`(卦序, 上卦, 下卦, 五行, 阴阳[6], 动爻[6], 之卦)`。
///
/// 上下卦是八卦**二进制序**（0 坤 … 7 乾），五行是 `0 木 1 火 2 土 3 金 4 水`——
/// 两者与旧引擎的 `TRIGRAMS.lines` / `FiveElement` 一一对应，由生成器换算。
type Packed = (u8, u8, u8, u8, [u8; 6], [u8; 6], i16);

/// 一个历数时刻 `(年, 月, 日, 时)`。
type Moment = (i64, i64, i64, i64);

/// 变易链：`(纪元, 卦序, 动爻位；255 = 本卦无动爻)`。
type Chain = [(u8, u8, u8)];

fn packed(reading: &HexagramReading) -> Packed {
    let mut yang = [0u8; 6];
    let mut changing = [0u8; 6];
    for (slot, line) in reading.lines.iter().enumerate() {
        yang[slot] = u8::from(line.yang);
        changing[slot] = u8::from(line.changing);
    }
    (
        reading.primary_index,
        reading.upper_trigram,
        reading.lower_trigram,
        reading.primary_element,
        yang,
        changing,
        reading.transformed_index.map_or(-1, i16::from),
    )
}

fn digits(bits: &[u8; 6]) -> String {
    bits.iter()
        .map(|bit| if *bit == 1 { '1' } else { '0' })
        .collect()
}

/// 与 `gen.mjs` 中的 `canon` 逐字节同构。
fn canonical(key: &str, packed: &Packed) -> String {
    format!(
        "{key}|{}|{}|{}|{}|{}|{}|{};",
        packed.0,
        packed.1,
        packed.2,
        packed.3,
        digits(&packed.4),
        digits(&packed.5),
        packed.6,
    )
}

/// FNV-1a 64，与 `gen.mjs` 的 `fnv1a64` 同构（用于全域漂移检测）。
fn fnv1a64(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// 八卦五行（二进制序 坤 震 坎 兑 艮 离 巽 乾 → `0 木 1 火 2 土 3 金 4 水`）。
///
/// 这是旧 `TRIGRAMS[*].element` 的取值，用来核对「卦的主五行取上卦」这条旧规则
/// 在卦表里没有被抄错一格。
const TRIGRAM_ELEMENTS: [u8; 8] = [2, 0, 4, 3, 2, 1, 0, 3];

/// 用六爻阴阳搭一条「无动爻」的时局读数（`situation_verdict` 只读它的卦序）。
fn reading_from_bits(index: u8, bits: &str) -> HexagramReading {
    let mut yang = [false; 6];
    for (slot, ch) in yang.iter_mut().zip(bits.chars()) {
        *slot = ch == '1';
    }
    assert_eq!(
        hexagram_of_lines(yang),
        index,
        "向量自相矛盾：{bits} 并不指向第 {index} 卦"
    );
    let lines = std::array::from_fn(|offset| HexagramLine {
        position: offset as u8 + 1,
        yang: yang[offset],
        changing: false,
    });
    let trigram =
        |slice: &[bool]| u8::from(slice[0]) | (u8::from(slice[1]) << 1) | (u8::from(slice[2]) << 2);
    HexagramReading {
        seed: 0,
        method: CastingMethod::Yarrow,
        lines,
        primary_index: index,
        upper_trigram: trigram(&yang[3..6]),
        lower_trigram: trigram(&yang[0..3]),
        primary_element: 0,
        changing_lines: [0; 6],
        changing_count: 0,
        transformed_index: None,
    }
}

#[test]
fn mulberry32_stream_matches_the_old_engine() {
    for (seed, want) in MULBERRY32_STREAM {
        let mut rng = Mulberry32::new(seed);
        let got: [u32; 6] = std::array::from_fn(|_| rng.next_u32());
        assert_eq!(got, want, "seed={seed}");
    }
    // 旧 `mulberry32` 只取低 32 位种子：2^32+7 必须与 7 完全同流。
    let mut low = Mulberry32::new(7);
    let mut high = Mulberry32::new(4_294_967_296 + 7);
    for step in 0..8 {
        assert_eq!(low.next_u32(), high.next_u32(), "第 {step} 步");
    }
}

#[test]
fn casts_match_the_old_engine() {
    for (method, seed, want) in CASTS {
        let reading = cast_hexagram(
            seed,
            if method == 0 {
                CastingMethod::Yarrow
            } else {
                CastingMethod::Coins
            },
        );
        assert_eq!(packed(&reading), want, "seed={seed} method={method}");

        // 动爻表必须与 changing 掩码同源（升序、0 填充）。
        let mut expected = [0u8; 6];
        let mut count = 0usize;
        for (slot, flag) in want.5.iter().enumerate() {
            if *flag == 1 {
                expected[count] = slot as u8 + 1;
                count += 1;
            }
        }
        assert_eq!(usize::from(reading.changing_count), count, "seed={seed}");
        assert_eq!(reading.changing_lines, expected, "seed={seed}");
    }
}

#[test]
fn seed_sweep_matches_the_old_engine() {
    let mut joined = String::new();
    for method in [CastingMethod::Yarrow, CastingMethod::Coins] {
        for seed in 0u64..1000 {
            let packed = packed(&cast_hexagram(seed, method));
            let canon = canonical(&format!("{seed:016x}"), &packed);
            if seed == 0 && method == CastingMethod::Yarrow {
                // 先校验规范形态本身与生成器一致，否则摘要对了也是巧合。
                assert_eq!(canon, SEED_FIRST_CANON, "规范编码形态不一致");
            }
            joined.push_str(&canon);
        }
    }
    assert_eq!(fnv1a64(&joined), SEED_DIGEST, "2000 条读数的摘要漂移");
}

#[test]
fn meihua_time_casts_match_the_old_engine() {
    for ((year, month, day, hour), want) in MEIHUA {
        let moment = CastMoment::new(year as i32, month as i32, day as i32, hour as i32);
        let reading = cast_by_time(0, moment);
        assert_eq!(
            packed(&reading),
            want,
            "时刻 {year}-{month}-{day} {hour} 时"
        );
        assert_eq!(reading.method, CastingMethod::Meihua);
        assert_eq!(reading.changing_count, 1, "梅花恒出一个动爻");
        assert_eq!(reading.seed, 0, "seed 原样回传（不参与取卦）");
    }
}

#[test]
fn meihua_sweep_matches_the_old_engine() {
    let mut joined = String::new();
    for year in [1970, 1984, 1991, 2000, 2012, 2023, 2024, 2025] {
        for month in 1..=12 {
            for day in [1, 7, 15, 23, 28] {
                for hour in [0, 5, 11, 17, 23] {
                    let reading = cast_by_time(0, CastMoment::new(year, month, day, hour));
                    joined.push_str(&canonical(
                        &format!("{year},{month},{day},{hour}"),
                        &packed(&reading),
                    ));
                }
            }
        }
    }
    assert_eq!(fnv1a64(&joined), MEIHUA_DIGEST, "2400 个时刻的摘要漂移");
}

#[test]
fn hexagram_table_matches_the_old_engine() {
    let mut seen = [false; 65];
    for (index, short, full, element, upper, lower) in HEXAGRAM_TABLE {
        assert_eq!(hexagram_name(index), full, "第 {index} 卦全名");
        assert_eq!(hexagram_short_name(index), short, "第 {index} 卦单字名");
        seen[usize::from(index)] = true;

        let mut yang = [false; 6];
        for bit in 0..3 {
            yang[bit] = (lower >> bit) & 1 == 1;
            yang[3 + bit] = (upper >> bit) & 1 == 1;
        }
        assert_eq!(hexagram_of_lines(yang), index, "第 {index} 卦的六爻反查");
        assert_eq!(
            element,
            TRIGRAM_ELEMENTS[usize::from(upper)],
            "第 {index} 卦：主五行取上卦"
        );
    }
    assert!(
        seen[1..=64].iter().all(|hit| *hit),
        "卦表必须恰好覆盖 1..=64"
    );
}

#[test]
fn every_hexagram_pair_reproduces_the_old_engine_table() {
    // 先天数 1..=8 遍历八卦，64 个 (上, 下) 组合因此覆盖全部六十四卦。
    let mut seen = [false; 65];
    for upper_ordinal in 1u64..=8 {
        for lower_ordinal in 1u64..=8 {
            let reading = cast_by_numbers(0, upper_ordinal, lower_ordinal);
            let upper = TRIGRAM_ORDINALS[(upper_ordinal - 1) as usize];
            let lower = TRIGRAM_ORDINALS[(lower_ordinal - 1) as usize];
            assert_eq!(
                (reading.upper_trigram, reading.lower_trigram),
                (upper, lower),
                "先天数 {upper_ordinal}/{lower_ordinal}"
            );
            let entry = HEXAGRAM_TABLE
                .iter()
                .find(|entry| entry.4 == upper && entry.5 == lower)
                .expect("64 卦表必含每一对上下卦");
            assert_eq!(reading.primary_index, entry.0, "上{upper} 下{lower}");
            assert_eq!(reading.primary_element, entry.3, "上{upper} 下{lower} 五行");
            seen[usize::from(entry.0)] = true;
        }
    }
    assert!(seen[1..=64].iter().all(|hit| *hit));
}

#[test]
fn evolution_chain_matches_the_old_engine() {
    for (seed, want_primal, chain) in EVOLUTION {
        let reading = cast_hexagram(seed, CastingMethod::Yarrow);
        assert_eq!(packed(&reading), want_primal, "seed={seed} 本卦");
        let got = primal_hex_evolution(&reading);
        assert_eq!(got.len(), chain.len(), "seed={seed} 链长");
        for (slot, (era, index, changed)) in chain.iter().enumerate() {
            let step = got[slot];
            assert_eq!(step.era, *era, "seed={seed} 第 {slot} 步纪元");
            assert_eq!(step.index, *index, "seed={seed} 第 {slot} 步卦序");
            assert_eq!(
                step.changed_line.unwrap_or(255),
                *changed,
                "seed={seed} 第 {slot} 步动爻"
            );
        }
        // 无动爻时旧引擎的 transformed 是 null，链只有本卦：链尾于是等于本卦。
        assert_eq!(
            got.last().map(|step| step.index),
            Some(reading.transformed_index.unwrap_or(reading.primary_index)),
            "seed={seed} 链尾必须等于之卦（无动爻时即本卦）"
        );
    }
}

#[test]
fn era_clamp_matches_the_old_engine() {
    let primal = cast_hexagram(ERA_SOURCE_SEED, CastingMethod::Yarrow);
    for (era, want_era, want_index) in ERA_CLAMP {
        let got = era_hexagram_at(&primal, era);
        assert_eq!(got.era, want_era, "era={era}");
        assert_eq!(got.index, want_index, "era={era}");
    }
}

#[test]
fn situation_verdicts_match_the_old_engine() {
    for (seed, index, bits, want_kind) in VERDICTS {
        let primal = cast_hexagram(seed, CastingMethod::Yarrow);
        let situation = reading_from_bits(index, bits);
        let verdict = situation_verdict(Some(&situation), Some(&primal));
        let want = match want_kind {
            0 => SituationKind::Harmonious,
            1 => SituationKind::ChangingArrived,
            2 => SituationKind::Divergent,
            3 => SituationKind::NoHexagram,
            other => panic!("未知判定码 {other}"),
        };
        assert_eq!(verdict.kind, want, "本卦 seed={seed} 时局 {index} 卦");
        assert_eq!(verdict.situation_index, Some(index), "时局卦序必须回传");
    }

    // 无本卦 → 无卦；有本卦、无时局 → 无卦。
    let primal = cast_hexagram(VERDICTS[0].0, CastingMethod::Yarrow);
    assert_eq!(
        situation_verdict(Some(&primal), None).kind,
        SituationKind::NoHexagram
    );
    assert_eq!(
        situation_verdict(Some(&primal), None).situation_index,
        Some(primal.primary_index)
    );
    let none = situation_verdict(None, Some(&primal));
    assert_eq!(none.kind, SituationKind::NoHexagram);
    assert_eq!(none.situation_index, None);
}

#[test]
fn the_verdict_fixtures_cover_every_kind() {
    let mut histogram = [0usize; 4];
    for (_, _, _, kind) in VERDICTS {
        histogram[kind as usize] += 1;
    }
    assert_eq!(histogram, VERDICT_HISTOGRAM, "样例分布");
    assert!(
        histogram[0] > 0 && histogram[1] > 0 && histogram[2] > 0,
        "样例必须覆盖合道/变易已至/乖离，实测 {histogram:?}"
    );
}

// ---------------------------------------------------------------------------
// 以下为性质测试：钉的是规则自洽，**不是**旧引擎向量（旧引擎只提供上面的定点数据）。
// ---------------------------------------------------------------------------

#[test]
fn variation_chain_tail_is_the_transformed_hexagram() {
    for method in [CastingMethod::Yarrow, CastingMethod::Coins] {
        for seed in 0u64..300 {
            let reading = cast_hexagram(seed, method);
            let chain = primal_hex_evolution(&reading);
            assert_eq!(chain.len(), usize::from(reading.changing_count) + 1);
            assert_eq!(chain[0].index, reading.primary_index);
            assert_eq!(chain[0].changed_line, None);
            assert_eq!(
                chain.last().map(|step| step.index),
                Some(reading.transformed_index.unwrap_or(reading.primary_index)),
                "seed={seed}: 链尾即之卦，无动爻时即本卦"
            );
            // 无动爻 → 链只有本卦、无之卦。
            if !reading.has_changing_lines() {
                assert_eq!(chain.len(), 1);
                assert_eq!(reading.transformed_index, None);
            }
            // 每一步恰好翻一爻，且翻的正是动爻。
            for step in &chain[1..] {
                assert!(reading.changing_lines.contains(&step.changed_line.unwrap()));
            }
        }
    }
}

#[test]
fn flipping_the_changed_lines_returns_the_primary() {
    for seed in 0u64..300 {
        let reading = cast_hexagram(seed, CastingMethod::Yarrow);
        let Some(flipped) = reading.transformed_line_yang() else {
            continue;
        };
        let mut back = flipped;
        for line in &reading.lines {
            if line.changing {
                let slot = usize::from(line.position - 1);
                back[slot] = !back[slot];
            }
        }
        let original: Vec<bool> = reading.lines.iter().map(|line| line.yang).collect();
        assert_eq!(back.to_vec(), original, "seed={seed}");
    }
}

#[test]
fn era_beyond_the_chain_clamps_to_its_tail() {
    for seed in 0u64..100 {
        let reading = cast_hexagram(seed, CastingMethod::Yarrow);
        let chain = primal_hex_evolution(&reading);
        let tail = *chain.last().expect("链非空");
        for era in [chain.len() as i64, 1_000, i64::MAX] {
            let got = era_hexagram_at(&reading, era);
            assert_eq!((got.era, got.index), (tail.era, tail.index), "seed={seed}");
        }
        let head = era_hexagram_at(&reading, i64::MIN);
        assert_eq!((head.era, head.index), (chain[0].era, chain[0].index));
    }
}

#[test]
fn the_primary_is_always_harmonious_with_itself() {
    for seed in 0u64..300 {
        let reading = cast_hexagram(seed, CastingMethod::Yarrow);
        let verdict = situation_verdict(Some(&reading), Some(&reading));
        assert_eq!(verdict.kind, SituationKind::Harmonious, "seed={seed}");
        assert_eq!(verdict.era, Some(0));

        // 之卦若真变过一次，就必须落在「变易已至」而不是「合道」。
        if let Some(transformed) = reading.transformed_index
            && transformed != reading.primary_index
        {
            let changed = reading_from_bits(transformed, &bits_of(transformed));
            let verdict = situation_verdict(Some(&changed), Some(&reading));
            assert_eq!(verdict.kind, SituationKind::ChangingArrived, "seed={seed}");
            assert!(
                verdict.era.is_some_and(|era| era > 0),
                "变易已至必须带非零纪元"
            );
        }
    }
}

/// 第 `index` 卦的六爻阴阳（低→高，`1` = 阳）。
fn bits_of(index: u8) -> String {
    for bits in 0u32..64 {
        let mut yang = [false; 6];
        for (slot, value) in yang.iter_mut().enumerate() {
            *value = (bits >> slot) & 1 == 1;
        }
        if hexagram_of_lines(yang) == index {
            return yang
                .iter()
                .map(|value| if *value { '1' } else { '0' })
                .collect();
        }
    }
    panic!("第 {index} 卦没有六爻形态");
}
