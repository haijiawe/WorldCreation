//! 10 km² 水文物理核心（docs/13 §7 R3）。
//!
//! 这是一个**纯** crate：没有文件、网络、时钟、数据库、异步运行时，
//! 唯一依赖是 [`world_domain`] 的单位层。把它写成纯 crate，是为了让「水账」这件事
//! 可以被单独重放与单独审计，而不用把整个世界跑起来。
//!
//! # 六件事
//!
//! | 要求 | 落在哪 |
//! |---|---|
//! | 20×50 格、每格 100 m、10 km² | [`grid`] |
//! | 土壤桶 150 mm、初始 60 mm | [`budget::Basin`] |
//! | 80 mm 暴雨、6 小时峰值 | [`event`] |
//! | Manning 正常水深 | [`channel`] |
//! | 1,000 格聚成 25 块子流域 | [`grid::CellIndex::subcatchment`] |
//! | Alptal 0.735 产流校准 | [`calibration`] |
//!
//! # 确定性
//!
//! 水账与裁决路径全整数：
//!
//! * 深度用 [`world_domain::units::Micrometres`]，体积用 [`world_domain::units::Millilitres`]，
//!   两者之间的换算只走 `Millilitres::from_depth_and_area`，本 crate 不写第二份；
//! * 整场暴雨唯一的浮点是常数表里 `√0.002` 那一个量化值（见 [`calibration::SQRT_CHANNEL_SLOPE_PPB`]），
//!   算一次就变成整数，之后不再出现；
//! * 不调平台 libm：Manning 的 `d^(5/3)` 用整数除法与整数立方根实现；
//! * 状态哈希是手写的 FNV-1a，不用 `std` 的 `Hasher`。
//!
//! # 水账闭合
//!
//! `降雨 = 土壤增量 + 产流 + 蒸散 + 深层下渗 + 截留`，逐格与全局误差都是 **0**（整数内）。
//! 这不是「误差足够小」，是每一格都用精确整数加减走完，除法余数被显式写回土壤。
//!
//! # 这批只到 D2
//!
//! 有代码、有参数、有失败路径、有测试，是 D2。
//! **不是 D3**：真实只到产流系数 0.735 这一个数，而且它是 48 年的**年尺度**系数，
//! 把它外推到一场 80 mm 暴雨是外推，不是实测。细则见 crate 目录下的 `CALIBRATION.md`。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod basin;
pub mod calibration;
pub mod sensitivity;
pub mod soil;
pub mod storm;

pub use basin::{Basin, CellFlux, Grid, RunoffCoefficient};
pub use calibration::{ALPTAL_RUNOFF_PPM, Origin};
pub use sensitivity::{
    ErosionSensitivityInput, ErosionSensitivityReport, ErosionSensitivityRow,
    HydrologySensitivityInput, HydrologySensitivityReport, HydrologySensitivityRow, Parameter,
    SensitivityReport, SensitivityRow, erosion_sensitivity, hydrology_sensitivity, one_at_a_time,
    one_at_a_time_bounded, years_to_depth,
};
pub use soil::{SoilProfile, SoilTexture};
pub use storm::{Channel, StormReport, run_design_storm, run_storm, state_hash};

/// 设计默认河道：宽 8.5 m、比降 0.002、Manning n = 0.030。
///
/// 三个数都是设计默认值（见 `CALIBRATION.md`），不是这个流域的测量结果。
/// 返回 `Channel` 而不是 `Result`：这组常数在编译期就自洽，非法几何由测试钉住。
#[must_use]
pub fn design_channel() -> Channel {
    // 走常数专用构造而不是 `Channel::new`：设计常数在编译期就合法，
    // 而「它们确实能过 `Channel::new`」由集成测试 `design_defaults_are_self_consistent` 钉住，
    // 所以这里不需要 Result，也就没有 panic 路径。
    Channel::from_constants(
        calibration::CHANNEL_WIDTH_MM,
        calibration::SQRT_CHANNEL_SLOPE_PPB,
        calibration::MANNING_N_PPB,
    )
}
// ---- 错误类型（原来是 src/error.rs，并入 crate 根以减少同义文件）----
use core::fmt;

/// 水文核心的错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HydroError {
    /// 降雨深度为负；负雨量没有物理意义，拒绝而不是取绝对值。
    NegativeRainfall {
        /// 被拒绝的深度（微米）。
        depth_um: i64,
    },
    /// 蒸散目标为负。
    NegativeEvapotranspiration {
        /// 被拒绝的深度（微米）。
        depth_um: i64,
    },
    /// 单元格坐标越界。
    CellOutOfGrid {
        /// 行号。
        row: usize,
        /// 列号。
        column: usize,
    },
    /// 子流域编号越界（合法范围 0 … 24）。
    UnknownSubcatchment {
        /// 被拒绝的编号。
        index: usize,
    },
    /// 土壤桶容量不是正数。
    NonPositiveCapacity {
        /// 被拒绝的容量（微米）。
        capacity_um: i64,
    },
    /// 初始土壤含水量超过土壤桶容量。
    InitialSoilAboveCapacity {
        /// 初始含水量（微米）。
        initial_um: i64,
        /// 容量（微米）。
        capacity_um: i64,
    },
    /// 产流系数不在 0 … 1,000,000 ppm 之内。
    CoefficientOutOfRange {
        /// 被拒绝的系数（ppm）。
        ppm: i64,
    },
    /// 河道几何非法：宽、比降、糙率都必须为正。
    InvalidChannelGeometry {
        /// 河宽（毫米）。
        width_mm: i64,
        /// 比降（十亿分之一）。
        slope_ppb: i64,
        /// Manning 糙率（十亿分之一）。
        roughness_ppb: i64,
    },
    /// 整数运算溢出；参数会带上是哪一段账。
    Overflow {
        /// 溢出发生的环节。
        context: &'static str,
    },
    /// 事件跨度为 0 天或 0 步。
    EmptySpan,
    /// 逐格含水量的个数不等于网格格数（1,000）。
    ///
    /// 只在把一份已经存在的逐格读数装回 [`basin::Basin`] 时出现：快照里的长度与代码里的
    /// 网格对不上，说明这份字节不是这个网格写的，必须拒绝而不是截断或补零。
    SoilCountMismatch {
        /// 实际拿到的格数。
        cells: usize,
    },
}

impl fmt::Display for HydroError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeRainfall { depth_um } => {
                write!(formatter, "降雨深度不能为负：{depth_um} µm")
            }
            Self::NegativeEvapotranspiration { depth_um } => {
                write!(formatter, "蒸散目标不能为负：{depth_um} µm")
            }
            Self::CellOutOfGrid { row, column } => {
                write!(formatter, "单元格越界：第 {row} 行第 {column} 列")
            }
            Self::UnknownSubcatchment { index } => {
                write!(formatter, "子流域编号越界：{index}")
            }
            Self::NonPositiveCapacity { capacity_um } => {
                write!(formatter, "土壤桶容量必须为正：{capacity_um} µm")
            }
            Self::InitialSoilAboveCapacity {
                initial_um,
                capacity_um,
            } => write!(
                formatter,
                "初始土壤含水量 {initial_um} µm 超过容量 {capacity_um} µm"
            ),
            Self::CoefficientOutOfRange { ppm } => {
                write!(formatter, "产流系数越界：{ppm} ppm 不在 0 … 1,000,000 之内")
            }
            Self::InvalidChannelGeometry {
                width_mm,
                slope_ppb,
                roughness_ppb,
            } => write!(
                formatter,
                "河道几何非法：宽 {width_mm} mm、比降 {slope_ppb}e-9、糙率 {roughness_ppb}e-9 必须全为正"
            ),
            Self::Overflow { context } => write!(formatter, "整数运算溢出：{context}"),
            Self::EmptySpan => formatter.write_str("事件跨度不能为 0"),
            Self::SoilCountMismatch { cells } => write!(
                formatter,
                "逐格含水量有 {cells} 格，与网格的 {} 格对不上",
                crate::calibration::CELL_COUNT
            ),
        }
    }
}

impl std::error::Error for HydroError {}
