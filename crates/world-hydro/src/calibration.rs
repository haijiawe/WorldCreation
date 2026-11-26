//! 校准常数，以及每个常数的来源分类。
//!
//! 本文件回答一个问题：**这个数是从哪来的**。
//!
//! 三类，互不混用（`docs/13` §4 与 `docs/14` §5 的硬要求）：
//!
//! * [`Origin::Measured`] —— 有实测出处，能指出数据集与统计量。全 crate 只有一个。
//! * [`Origin::DesignDefault`] —— 没有该流域的实测依据，只是一个合理取值。
//! * [`Origin::RepositoryChoice`] —— 本仓库自己的工程选择，不是物理事实。
//!
//! 只有 [`ALPTAL_RUNOFF_PPM`] 是实测值，而且是**年尺度**的实测值。把它外推到
//! 一场 80 mm 暴雨属于外推，不是实测；本 crate 的 `CALIBRATION.md` 写明了这件事。

use core::fmt;

use world_domain::units::Millilitres;

/// 一个常数的来源分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// 有实测出处：能指出数据集、时间跨度与统计量。
    Measured,
    /// 设计默认值：没有该流域的实测依据，只是一个合理取值。
    DesignDefault,
    /// 本仓库自己的选择：网格形状、编码方式之类的工程决定。
    RepositoryChoice,
}

impl Origin {
    /// 分类的稳定中文名，用于报告与文档对齐。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Measured => "实测",
            Self::DesignDefault => "设计默认",
            Self::RepositoryChoice => "本仓选择",
        }
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一条常数登记项：名字、取值、单位、来源分类、出处说明。
#[derive(Debug, Clone, Copy)]
pub struct ConstantNote {
    /// 常数在代码里的名字。
    pub name: &'static str,
    /// 常数的整数取值（与代码中同名常数逐位相同）。
    pub value: i64,
    /// 取值的单位。
    pub unit: &'static str,
    /// 来源分类。
    pub origin: Origin,
    /// 出处或理由；实测项必须能追到数据集。
    pub source: &'static str,
}

// ---------------------------------------------------------------------------
// 网格与几何（本仓选择）
// ---------------------------------------------------------------------------

/// 网格列数。**本仓选择**：设计包 P0.4 用的是 20 × 50，这里照抄形状，不是测量。
pub const GRID_COLUMNS: usize = 20;

/// 网格行数。**本仓选择**。
pub const GRID_ROWS: usize = 50;

/// 单元格总数：1,000。
pub const CELL_COUNT: usize = GRID_COLUMNS * GRID_ROWS;

/// 单元格边长，米。**本仓选择**：100 m 是 P0 抽象，不是某个真实流域的分辨率。
pub const CELL_SIDE_M: i64 = 100;

/// 单元格面积，平方米：100 m × 100 m = 10,000 m²。
pub const CELL_AREA_M2: i64 = CELL_SIDE_M * CELL_SIDE_M;

/// 全流域面积，平方米：1,000 × 10,000 = 10,000,000 m² = 10 km²。
pub const BASIN_AREA_M2: i64 = CELL_COUNT as i64 * CELL_AREA_M2;

/// 子流域块数。**本仓选择**：只要求「把 1,000 格聚成 25 块」，块形状由本仓定。
pub const SUBCATCHMENTS: usize = 25;

// ---------------------------------------------------------------------------
// 土壤与暴雨（设计默认）
// ---------------------------------------------------------------------------

/// 土壤桶容量，微米：150 mm = 150,000 µm。**设计默认**，不是本流域的实测田间持水量。
pub const SOIL_CAPACITY_UM: i64 = 150_000;

/// 初始土壤含水量，微米：60 mm = 60,000 µm。**设计默认**。
pub const INITIAL_SOIL_UM: i64 = 60_000;

/// 设计暴雨总量，微米：80 mm = 80,000 µm。**设计默认**情景，不是该流域的重现期暴雨。
pub const DESIGN_STORM_UM: i64 = 80_000;

/// 暴雨历时，小时。**设计默认**：6 小时。
pub const STORM_DURATION_HOURS: i64 = 6;

/// 峰值系数（十分之一）：2.5。**设计默认**：把「6 小时平均流量」放大成峰值。
pub const STORM_PEAK_FACTOR_TENTHS: i64 = 25;

/// 晴天蒸散目标，微米：2 mm。**设计默认**。
pub const ET_BASE_UM: i64 = 2_000;

/// 暴雨日额外蒸散上限，微米：3 mm。**设计默认**：湿日蒸散更高，线性随雨量增加。
pub const ET_STORM_EXTRA_UM: i64 = 3_000;

// ---------------------------------------------------------------------------
// 河道与 Manning（设计默认）
// ---------------------------------------------------------------------------

/// 河道宽度，毫米：8.5 m = 8,500 mm。**设计默认**。
pub const CHANNEL_WIDTH_MM: i64 = 8_500;

/// 河道比降，十亿分之一：0.002 × 1e9。**设计默认**。
pub const CHANNEL_SLOPE_PPB: i64 = 2_000_000;

/// Manning 糙率 n，十亿分之一：0.030 × 1e9。**设计默认**：天然小河常见值，非实测。
pub const MANNING_N_PPB: i64 = 30_000_000;

/// √(比降) 的整数定标值：`sqrt(0.002) × 1e9` 四舍五入到 `44_721_360`。
///
/// 这是本 crate 唯一一处浮点：算一次、立刻量化成整数，之后全是整数运算。
/// 相对误差约 `5e-10`，比 1 µm 的深度分辨率低十多个数量级。
pub const SQRT_CHANNEL_SLOPE_PPB: i64 = 44_721_360;

/// 反算正常水深时搜索的上界，微米：20 m。**本仓选择**：超过它的流量按 20 m 截断。
pub const MAX_CHANNEL_DEPTH_UM: i64 = 20_000_000;

// ---------------------------------------------------------------------------
// 产流系数（唯一一处实测 + 一处对照）
// ---------------------------------------------------------------------------

/// Alptal/Erlenbach 年径流系数中位数，百万分之一：0.735 = 735,000 ppm。
///
/// **实测**：EnviDat `10.16904/envidat.380`，Swiss Federal Research Institute WSL，
/// Alptal/Erlenbach 小流域（约 0.73 km²），1978–2025 共 48 个完整水文年，
/// 年降水对年径流得到年径流系数：中位数 0.735，均值 0.732，P10–P90 0.643–0.815。
///
/// **它不能证明的事**：这是年尺度的系数，把它当成一场 80 mm 暴雨的产流系数是
/// **外推**。真实暴雨的产流系数随雨强、前期土壤含水量变化，不是常数。
pub const ALPTAL_RUNOFF_PPM: i64 = 735_000;

/// 设计包里的原始占位系数，百万分之一：0.53。**没有实测依据**，只作对照，绝不作为默认。
pub const DESIGN_RUNOFF_PPM: i64 = 530_000;

/// 系数用的定标分母：1,000,000 ppm = 1.0。
pub const COEFFICIENT_DENOMINATOR: i64 = 1_000_000;

/// 全部常数的登记表，按「网格 → 土壤 → 暴雨 → 河道 → 系数」排列。
///
/// 这张表与 `CALIBRATION.md` 是同一份账的两种写法：表能被测试检查，
/// Markdown 能被读者检查。测试会断言「实测项恰好一条且就是 0.735」。
pub const CATALOG: &[ConstantNote] = &[
    ConstantNote {
        name: "GRID_COLUMNS",
        value: GRID_COLUMNS as i64,
        unit: "列",
        origin: Origin::RepositoryChoice,
        source: "设计包 P0.4 用 20 × 50，照抄形状；不是测量",
    },
    ConstantNote {
        name: "GRID_ROWS",
        value: GRID_ROWS as i64,
        unit: "行",
        origin: Origin::RepositoryChoice,
        source: "同上",
    },
    ConstantNote {
        name: "CELL_SIDE_M",
        value: CELL_SIDE_M,
        unit: "m",
        origin: Origin::RepositoryChoice,
        source: "100 m 是 P0 抽象，不是真实流域分辨率",
    },
    ConstantNote {
        name: "SUBCATCHMENTS",
        value: SUBCATCHMENTS as i64,
        unit: "块",
        origin: Origin::RepositoryChoice,
        source: "只要求聚成 25 块，5 × 5 的切法由本仓定",
    },
    ConstantNote {
        name: "SOIL_CAPACITY_UM",
        value: SOIL_CAPACITY_UM,
        unit: "µm",
        origin: Origin::DesignDefault,
        source: "150 mm 是合理量级，没有该流域的田间持水量实测",
    },
    ConstantNote {
        name: "INITIAL_SOIL_UM",
        value: INITIAL_SOIL_UM,
        unit: "µm",
        origin: Origin::DesignDefault,
        source: "60 mm 是设想的暴雨前期含水量",
    },
    ConstantNote {
        name: "DESIGN_STORM_UM",
        value: DESIGN_STORM_UM,
        unit: "µm",
        origin: Origin::DesignDefault,
        source: "80 mm 是设计情景，不是该流域某一重现期的实测暴雨",
    },
    ConstantNote {
        name: "STORM_DURATION_HOURS",
        value: STORM_DURATION_HOURS,
        unit: "h",
        origin: Origin::DesignDefault,
        source: "6 小时是设计情景",
    },
    ConstantNote {
        name: "STORM_PEAK_FACTOR_TENTHS",
        value: STORM_PEAK_FACTOR_TENTHS,
        unit: "×0.1",
        origin: Origin::DesignDefault,
        source: "2.5 倍峰值系数是设计默认，没有洪水过程线拟合",
    },
    ConstantNote {
        name: "ET_BASE_UM",
        value: ET_BASE_UM,
        unit: "µm",
        origin: Origin::DesignDefault,
        source: "2 mm/d 晴天蒸散是量级估计",
    },
    ConstantNote {
        name: "ET_STORM_EXTRA_UM",
        value: ET_STORM_EXTRA_UM,
        unit: "µm",
        origin: Origin::DesignDefault,
        source: "湿日额外 3 mm 是量级估计",
    },
    ConstantNote {
        name: "CHANNEL_WIDTH_MM",
        value: CHANNEL_WIDTH_MM,
        unit: "mm",
        origin: Origin::DesignDefault,
        source: "8.5 m 河宽是设计默认",
    },
    ConstantNote {
        name: "CHANNEL_SLOPE_PPB",
        value: CHANNEL_SLOPE_PPB,
        unit: "1e-9",
        origin: Origin::DesignDefault,
        source: "0.002 比降是设计默认",
    },
    ConstantNote {
        name: "MANNING_N_PPB",
        value: MANNING_N_PPB,
        unit: "1e-9",
        origin: Origin::DesignDefault,
        source: "0.030 是天然小河常见糙率，未对本流域率定",
    },
    ConstantNote {
        name: "ALPTAL_RUNOFF_PPM",
        value: ALPTAL_RUNOFF_PPM,
        unit: "ppm",
        origin: Origin::Measured,
        source: "EnviDat 10.16904/envidat.380，Alptal/Erlenbach 1978–2025 共 48 年，年径流系数中位数",
    },
    ConstantNote {
        name: "DESIGN_RUNOFF_PPM",
        value: DESIGN_RUNOFF_PPM,
        unit: "ppm",
        origin: Origin::DesignDefault,
        source: "旧占位值，只作对照，不作默认",
    },
];

///　`CATALOG` 的规范化字节串（参数包的可复算形式，R5）。
///
/// 为什么不直接返回摘要：本 crate 的 `allowed_dependencies` 只有 `world-domain`
/// （`docs/dependency-rules.json`），引不进 `blake3`。所以这里只做「把参数包写成唯一一个字节串」，
/// 摘要由已有 `blake3` 的 `world-sim` 取。两半合起来才是 `docs/14:237` 要的
/// 「参数包变更会让回放拒绝」。
///
/// 字节布局（一律小端），按表内顺序逐条写入：
///
/// ```text
///   name    u32 长度前缀 + UTF-8
///   value   i64
///   unit    u32 长度前缀 + UTF-8
///   origin  1 字节（Measured=0, DesignDefault=1, RepositoryChoice=2）
///   source  u32 长度前缀 + UTF-8
/// ```
///
/// 没有分隔符、没有版本头：字段长度已经把每一条切开，而分隔符在「值里碰巧出现同样字节」这件事上
/// 一定会出错。版本头不加是因为这份字节不对外当文件格式，只对摘要负责；
/// 要改它就是改摘要，而改摘要恰恰就是这件事要发现的东西。
#[must_use]
pub fn catalog_encoding() -> Vec<u8> {
    encode_catalog(CATALOG)
}

/// 任意一张常数表的规范化字节串。
///
/// 与 [`catalog_encoding`] 逐位相同，只是表可以换一张：测试要证明「改一个数，编码就变」，
/// 而 `CATALOG` 是常量，改不动它。生产路径永远走 [`catalog_encoding`]。
#[must_use]
pub fn encode_catalog(notes: &[ConstantNote]) -> Vec<u8> {
    let mut out = Vec::with_capacity(notes.len() * 64);
    for note in notes {
        push_text(&mut out, note.name);
        out.extend_from_slice(&note.value.to_le_bytes());
        push_text(&mut out, note.unit);
        out.push(match note.origin {
            Origin::Measured => 0,
            Origin::DesignDefault => 1,
            Origin::RepositoryChoice => 2,
        });
        push_text(&mut out, note.source);
    }
    out
}

/// 往 `out` 追写一段文本：先 `u32` 小端长度，再是 UTF-8 字节。
fn push_text(out: &mut Vec<u8>, text: &str) {
    // 长度不可能超 `u32`：表里每条都是常量字面量，但用 `as` 截断会让两条
    // 不同的记录摘要相同，所以超限就直接报错而不是静默地截。
    let len = u32::try_from(text.len()).expect("常量文本长度必定小于 u32::MAX");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

/// 把一份体积换算成整立方米，溢出返回 `None`。
#[must_use]
pub fn to_cubic_metres(volume: Millilitres) -> Option<i64> {
    let millilitres = i128::from(volume.get());
    i64::try_from(millilitres / i128::from(Millilitres::PER_CUBIC_METRE)).ok()
}

#[cfg(test)]
mod encoding_tests {
    use super::*;

    /// 一条只用于测试的登记项，字段与生产表逐项对齐。
    fn note(
        name: &'static str,
        value: i64,
        unit: &'static str,
        source: &'static str,
    ) -> ConstantNote {
        ConstantNote {
            name,
            value,
            unit,
            origin: Origin::DesignDefault,
            source,
        }
    }

    /// 参数包的编码必须是「改哪一项都变」，否则它就是假门禁。
    ///
    /// 逐项钉：取值、名字、单位、来源分类、出处文字各改一处，编码都必须不同。
    /// 这条测试是本批 §6 第 1 条（改一个校准常数摘要就变）的另一半——编码变了，摘要
    /// 一定变（blake3 抗碰撞），所以不需要在这里真的算哈希，那一步在 `world-sim` 里测。
    #[test]
    fn 参数包编码对每一项改动都敏感() {
        let base = [note("A", 100, "µm", "设计默认")];
        let baseline = encode_catalog(&base);
        assert!(!baseline.is_empty());

        let variants = [
            [note("A", 101, "µm", "设计默认")],
            [note("B", 100, "µm", "设计默认")],
            [note("A", 100, "mm", "设计默认")],
            [note("A", 100, "µm", "设计默认，换了出处")],
        ];
        for variant in variants {
            assert_ne!(
                encode_catalog(&variant),
                baseline,
                "改一项必须换一套字节：{variant:?}"
            );
        }

        // 来源分类单独钉一次：它没有文本，只有一个字节。
        let mut measured = base;
        measured[0].origin = Origin::Measured;
        assert_ne!(encode_catalog(&measured), baseline, "换来源分类必须换字节");

        // 顺序也是编码的一部分：两条对调，字节不同。
        let two = [note("A", 1, "x", "s"), note("B", 2, "y", "t")];
        let flipped = [note("B", 2, "y", "t"), note("A", 1, "x", "s")];
        assert_ne!(
            encode_catalog(&two),
            encode_catalog(&flipped),
            "顺序必须进编码"
        );
    }

    /// 长度前缀是必需的：不去掉分隔歧义，"AB"+"C" 与 "A"+"BC" 会撞成同一串字节。
    #[test]
    fn 参数包编码不靠分隔符分词() {
        let a = [note("AB", 1, "C", "s")];
        let b = [note("A", 1, "BC", "s")];
        assert_ne!(encode_catalog(&a), encode_catalog(&b));
    }

    /// 生产表本身可复算：同一个构建调两次，字节完全一样（这份字节要进摘要）。
    #[test]
    fn 生产参数包的编码可复算() {
        assert_eq!(catalog_encoding(), catalog_encoding());
        assert_eq!(catalog_encoding(), encode_catalog(CATALOG));
        assert!(catalog_encoding().len() > CATALOG.len() * 16);
    }
}
