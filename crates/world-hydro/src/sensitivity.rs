//! 敏感度与不确定度：一阶 one-at-a-time（OAT）扫描（R82；设计格 `S6-E15` / `S7-E15`）。
//!
//! # 这一段做什么
//!
//! 给一个标量模型与一组命名参数，逐个把参数抬高/压低 `delta_bp`，其余参数保持基准，
//! 输出低/高读数与**归一化弹性系数**：
//!
//! ```text
//! E = (Δ输出 / 基准输出) / (Δ参数 / 基准参数)
//! ```
//!
//! 这是局部敏感度，不是全局方差分解，也不是置信区间。它回答“在基准点附近，哪个参数
//! 最咬结果”，不回答“真实世界的参数误差有多大”。
//!
//! # 土壤链预设
//!
//! [`erosion_sensitivity`] 把 R48/R77/R78/R79/R81 的 USLE 链包成五个参数
//! `R`、`K`、`LS`、`C`、`P` 的 OAT 扫描，并给出表土从当前厚度降到 200 mm / 50 mm 的
//! 静态外推年数。所有计算都是整数，基准输出与旧路径逐位一致。
//!
//! # 这不是 D2/D3
//!
//! R82 只交付一个链条的工具，没有跨尺度误差传播、参数先验或置信区间；`S6-E15` /
//! `S7-E15` 仍是 D1。别把弹性系数读成误差，也别把阈值年数读成世界预测。

use crate::basin::Grid;
use crate::soil::{
    ARABLE_COVER_BP, INITIAL_TOPSOIL_MM_X100, MAX_TOPSOIL_MM_X100, PRACTICE_GENERIC_CODE,
    SHALLOW_TOPSOIL_MM_X100, annual_topsoil_loss_mm_x100, fertility_after_loss_bp,
    profile_for_climate, rain_erosivity, slope_length_factor_bp,
    support_practice_factor_bp_with_practice, topsoil_depth_factor_bp,
};
use crate::soil::{MIN_TOPSOIL_MM_X100, annual_loss_from_factors};
use crate::storm::storm_evapotranspiration;
use world_domain::units::{Micrometres, Millilitres};

/// 一个命名标量参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parameter {
    /// 稳定名字；CLI 与 CSV 原样使用。
    pub name: &'static str,
    /// 基准值；负值在扫描时按 0 处理。
    pub value: i64,
}

/// 一个参数的 OAT 扫描结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SensitivityRow {
    /// 参数名。
    pub name: &'static str,
    /// 基准值（已夹到非负）。
    pub base_value: i64,
    /// 低扰动值。
    pub low_value: i64,
    /// 高扰动值。
    pub high_value: i64,
    /// 低扰动下的模型输出。
    pub low_output: i64,
    /// 高扰动下的模型输出。
    pub high_output: i64,
    /// 归一化弹性系数，基点（`10_000` = 1.0）；无法定义时为 `None`。
    pub elasticity_bp: Option<i32>,
}

/// 一次 OAT 扫描的汇总。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensitivityReport {
    /// 基准参数下的模型输出。
    pub base_output: i64,
    /// 对称扰动幅度，基点（`1_000` = ±10%）。
    pub delta_bp: i32,
    /// 按输入顺序排列的逐参数结果。
    pub rows: Vec<SensitivityRow>,
}

/// 对一组命名参数做对称 OAT 扫描；参数只有下界 0，没有上界。
///
/// 等价于 [`one_at_a_time_bounded`]，每个参数的界都是 `(0, i64::MAX)`。
///
/// `model` 接收与 `parameters` 等长的参数向量；每个参数只在自己那一轮被扰动，
/// 其余参数保持基准。参数值在扰动前夹到 `>= 0`，扰动因子夹到 `0…20_000` bp。
///
/// 基准输出为 0、参数基准值为 0、`delta_bp == 0` 或低/高输出相等时，
/// `elasticity_bp` 写 `None`；不制造 `0/0`。
#[must_use]
pub fn one_at_a_time<F>(parameters: &[Parameter], delta_bp: i32, model: F) -> SensitivityReport
where
    F: Fn(&[i64]) -> i64,
{
    let bounds = vec![(0, i64::MAX); parameters.len()];
    one_at_a_time_bounded(parameters, &bounds, delta_bp, model)
}

/// 带参数上下界的对称 OAT 扫描。
///
/// `bounds[i]` 是第 `i` 个参数的 `(min, max)`：基准值与低/高扰动值都会夹进这个区间。
/// 参数在边界上被夹住时（例如 `P=10,000` 再往上扰动），用未夹住的一侧做**单边弹性**；
/// 否则对称差分只反映能动的一侧，会把弹性系数减半。
///
/// `bounds` 比 `parameters` 短时，缺的项按 `(0, i64::MAX)`；`min > max` 时两者交换。
#[must_use]
pub fn one_at_a_time_bounded<F>(
    parameters: &[Parameter],
    bounds: &[(i64, i64)],
    delta_bp: i32,
    model: F,
) -> SensitivityReport
where
    F: Fn(&[i64]) -> i64,
{
    let delta = delta_bp.clamp(0, 10_000);
    let base_values: Vec<i64> = parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| clamp_to_bounds(parameter.value, bound_at(bounds, index)))
        .collect();
    let base_output = model(&base_values);

    let mut rows = Vec::with_capacity(parameters.len());
    for (index, parameter) in parameters.iter().enumerate() {
        let bound = bound_at(bounds, index);
        let low_value = perturb(parameter.value, 10_000 - delta, bound);
        let high_value = perturb(parameter.value, 10_000 + delta, bound);

        let mut values = base_values.clone();
        values[index] = low_value;
        let low_output = model(&values);
        values[index] = high_value;
        let high_output = model(&values);

        rows.push(SensitivityRow {
            name: parameter.name,
            base_value: base_values[index],
            low_value,
            high_value,
            low_output,
            high_output,
            elasticity_bp: elasticity_bp(
                base_values[index],
                low_value,
                high_value,
                base_output,
                low_output,
                high_output,
                delta,
            ),
        });
    }

    SensitivityReport {
        base_output,
        delta_bp: delta,
        rows,
    }
}

/// 土壤侵蚀链的敏感度输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErosionSensitivityInput {
    /// 气候码；表外返回 `None`。
    pub climate_code: u8,
    /// 坡度，基点（`300` = 3.00%）。
    pub slope_bp: i32,
    /// 地面覆盖度，基点（`8_000` = 耕地 `C=0.20`）。
    pub cover_bp: i32,
    /// 措施代码：`0` = `generic`，`1` = `contour`。
    pub practice_code: u8,
    /// 改良强度，0…10,000；只对 `contour` 有意义。
    pub improved_bp: i32,
    /// 当前表土厚度，0.01 mm。
    pub topsoil_mm_x100: i32,
    /// 扰动幅度，基点。
    pub delta_bp: i32,
}

impl ErosionSensitivityInput {
    /// 按气候码给出一组默认输入：3% 坡、耕地覆盖、`generic`、300 mm 表土、±10%。
    #[must_use]
    pub const fn new(climate_code: u8) -> Self {
        Self {
            climate_code,
            slope_bp: 300,
            cover_bp: ARABLE_COVER_BP,
            practice_code: PRACTICE_GENERIC_CODE,
            improved_bp: 0,
            topsoil_mm_x100: INITIAL_TOPSOIL_MM_X100,
            delta_bp: 1_000,
        }
    }
}

/// 土壤链里一个参数的扫描结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErosionSensitivityRow {
    /// 参数名：`R` / `K` / `LS` / `C` / `P`。
    pub parameter: &'static str,
    /// 基准值。
    pub base_value: i64,
    /// 低扰动值。
    pub low_value: i64,
    /// 高扰动值。
    pub high_value: i64,
    /// 低扰动下的年侵蚀，0.01 t/(ha·yr)。
    pub low_loss_x100: i64,
    /// 高扰动下的年侵蚀，0.01 t/(ha·yr)。
    pub high_loss_x100: i64,
    /// 年侵蚀的弹性系数，基点；无法定义时 `None`。
    pub loss_elasticity_bp: Option<i32>,
    /// 低扰动下的侵蚀后地力，基点。
    pub low_fertility_bp: i32,
    /// 高扰动下的侵蚀后地力，基点。
    pub high_fertility_bp: i32,
    /// 侵蚀后地力的弹性系数，基点；基准地力为 0 时 `None`。
    pub fertility_elasticity_bp: Option<i32>,
}

/// 土壤链的敏感度报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErosionSensitivityReport {
    /// 气候码。
    pub climate_code: u8,
    /// 坡度，基点。
    pub slope_bp: i32,
    /// 地面覆盖度，基点。
    pub cover_bp: i32,
    /// 措施代码。
    pub practice_code: u8,
    /// 改良强度。
    pub improved_bp: i32,
    /// 措施换算出的 `P` 因子，基点。
    pub practice_bp: i32,
    /// 当前表土厚度，0.01 mm。
    pub topsoil_mm_x100: i32,
    /// 扰动幅度，基点。
    pub delta_bp: i32,
    /// 基准年侵蚀，0.01 t/(ha·yr)。
    pub base_loss_x100: i64,
    /// 基准侵蚀后地力，基点。
    pub base_fertility_bp: i32,
    /// 基准耕地地力（含表土厚度折减），基点。
    pub base_farming_soil_bp: i32,
    /// 基准年表土损失，0.01 mm。
    pub annual_topsoil_loss_mm_x100: i64,
    /// 从当前厚度降到 200 mm 的静态外推年数；无法定义时 `None`。
    pub years_to_shallow: Option<i64>,
    /// 从当前厚度降到 50 mm 的静态外推年数；无法定义时 `None`。
    pub years_to_minimum: Option<i64>,
    /// 五个参数的扫描结果，顺序固定 `R, K, LS, C, P`。
    pub rows: Vec<ErosionSensitivityRow>,
}

/// 对土壤侵蚀链做 OAT 敏感度扫描。
///
/// 参数固定为 `R`、`K`、`LS`、`C`（未覆盖度）、`P`。`P` 由
/// [`support_practice_factor_bp_with_practice`] 从措施代码、改良强度与坡度算出，
/// 所以同一份输入在 `generic` 与 `contour` 下会得到不同的 `P` 基准。
///
/// 气候码表外返回 `None`；不猜默认土壤。表土厚度夹到 `0…300 mm`，与
/// [`topsoil_depth_factor_bp`] 的夹取口径一致。
#[must_use]
pub fn erosion_sensitivity(input: ErosionSensitivityInput) -> Option<ErosionSensitivityReport> {
    let profile = profile_for_climate(input.climate_code)?;
    let cover_bp = input.cover_bp.clamp(0, 10_000);
    let topsoil_mm_x100 = input.topsoil_mm_x100.clamp(0, MAX_TOPSOIL_MM_X100);
    let practice_bp = support_practice_factor_bp_with_practice(
        input.improved_bp,
        input.practice_code,
        input.slope_bp,
    );

    let erosivity = rain_erosivity(profile.annual_precip_mm);
    let k_x1e4 = profile.erodibility_k_x1e4;
    let ls_bp = i64::from(slope_length_factor_bp(input.slope_bp));
    let uncovered_bp = 10_000 - cover_bp;
    let practice_bp_i64 = i64::from(practice_bp);

    let parameters = [
        Parameter {
            name: "R",
            value: erosivity,
        },
        Parameter {
            name: "K",
            value: k_x1e4,
        },
        Parameter {
            name: "LS",
            value: ls_bp,
        },
        Parameter {
            name: "C",
            value: i64::from(uncovered_bp),
        },
        Parameter {
            name: "P",
            value: practice_bp_i64,
        },
    ];

    let bounds = [
        (0, i64::MAX),
        (0, i64::MAX),
        (0, i64::MAX),
        (0, 10_000),
        (0, 10_000),
    ];
    let report = one_at_a_time_bounded(&parameters, &bounds, input.delta_bp, |values| {
        annual_loss_from_factors(
            values[0],
            values[1],
            values[2],
            i32::try_from(values[3]).unwrap_or(0),
            i32::try_from(values[4]).unwrap_or(0),
        )
    });

    let base_loss_x100 = report.base_output;
    let base_fertility_bp = fertility_after_loss_bp(profile, base_loss_x100);
    let base_farming_soil_bp = apply_depth_factor(base_fertility_bp, topsoil_mm_x100);
    let annual_topsoil_loss_mm_x100 = annual_topsoil_loss_mm_x100(base_loss_x100);
    let years_to_shallow = years_to_depth(
        topsoil_mm_x100,
        SHALLOW_TOPSOIL_MM_X100,
        annual_topsoil_loss_mm_x100,
    );
    let years_to_minimum = years_to_depth(
        topsoil_mm_x100,
        MIN_TOPSOIL_MM_X100,
        annual_topsoil_loss_mm_x100,
    );

    let rows = report
        .rows
        .iter()
        .map(|row| {
            let low_fertility_bp = fertility_after_loss_bp(profile, row.low_output);
            let high_fertility_bp = fertility_after_loss_bp(profile, row.high_output);
            ErosionSensitivityRow {
                parameter: row.name,
                base_value: row.base_value,
                low_value: row.low_value,
                high_value: row.high_value,
                low_loss_x100: row.low_output,
                high_loss_x100: row.high_output,
                loss_elasticity_bp: row.elasticity_bp,
                low_fertility_bp,
                high_fertility_bp,
                fertility_elasticity_bp: elasticity_bp(
                    row.base_value,
                    row.low_value,
                    row.high_value,
                    i64::from(base_fertility_bp),
                    i64::from(low_fertility_bp),
                    i64::from(high_fertility_bp),
                    report.delta_bp,
                ),
            }
        })
        .collect();

    Some(ErosionSensitivityReport {
        climate_code: input.climate_code,
        slope_bp: input.slope_bp,
        cover_bp,
        practice_code: input.practice_code,
        improved_bp: input.improved_bp.clamp(0, 10_000),
        practice_bp,
        topsoil_mm_x100,
        delta_bp: report.delta_bp,
        base_loss_x100,
        base_fertility_bp,
        base_farming_soil_bp,
        annual_topsoil_loss_mm_x100,
        years_to_shallow,
        years_to_minimum,
        rows,
    })
}

/// 水文链敏感度的安全上限：1,000 mm / 1,000,000 ppm。
const HYDROLOGY_MAX_UM: i64 = 1_000_000;
/// 产流系数的上限：1,000,000 ppm = 1.0。
const HYDROLOGY_MAX_PPM: i64 = 1_000_000;

/// 水文链（暴雨—产流—土壤日账）的敏感度输入。
///
/// 五个参数都是均匀 1,000 格日账的标量；不做子流域汇流或水库调度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HydrologySensitivityInput {
    /// 日降雨，微米。
    pub rain_um: i64,
    /// 产流系数，ppm（735,000 = 0.735）。
    pub coefficient_ppm: i64,
    /// 土壤桶容量，微米。
    pub capacity_um: i64,
    /// 前期土壤含水量，微米。
    pub initial_um: i64,
    /// 蒸散目标，微米。
    pub et_um: i64,
    /// 扰动幅度，基点（1,000 = ±10%）。
    pub delta_bp: i32,
}

impl HydrologySensitivityInput {
    /// R3 设计暴雨默认点：80 mm 雨、0.735 产流系数、150 mm 容量、60 mm 前期含水量、5 mm 蒸散。
    #[must_use]
    pub fn new() -> Self {
        let rain_um = crate::calibration::DESIGN_STORM_UM;
        let et_um = storm_evapotranspiration(Micrometres::new(rain_um)).get();
        Self {
            rain_um,
            coefficient_ppm: crate::calibration::ALPTAL_RUNOFF_PPM,
            capacity_um: crate::calibration::SOIL_CAPACITY_UM,
            initial_um: crate::calibration::INITIAL_SOIL_UM,
            et_um,
            delta_bp: 1_000,
        }
    }
}

impl Default for HydrologySensitivityInput {
    fn default() -> Self {
        Self::new()
    }
}

/// 水文链里一个参数的扫描结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HydrologySensitivityRow {
    /// 参数名：`rain` / `coefficient` / `capacity` / `initial` / `et`。
    pub parameter: &'static str,
    /// 基准值（已夹到安全范围）。
    pub base_value: i64,
    /// 低扰动值。
    pub low_value: i64,
    /// 高扰动值。
    pub high_value: i64,
    /// 低扰动下的全流域产流体积，毫升。
    pub low_runoff_ml: i64,
    /// 高扰动下的全流域产流体积，毫升。
    pub high_runoff_ml: i64,
    /// 产流体积的弹性系数，基点；无法定义时 `None`。
    pub runoff_elasticity_bp: Option<i32>,
    /// 低扰动下的日末平均土壤含水量，微米。
    pub low_soil_end_um: i64,
    /// 高扰动下的日末平均土壤含水量，微米。
    pub high_soil_end_um: i64,
    /// 日末土壤含水量的弹性系数，基点；无法定义时 `None`。
    pub soil_end_elasticity_bp: Option<i32>,
}

/// 水文链的敏感度报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HydrologySensitivityReport {
    /// 基准降雨，微米。
    pub rain_um: i64,
    /// 基准产流系数，ppm。
    pub coefficient_ppm: i64,
    /// 基准土壤容量，微米。
    pub capacity_um: i64,
    /// 基准前期含水量，微米。
    pub initial_um: i64,
    /// 基准蒸散目标，微米。
    pub et_um: i64,
    /// 基准扰动幅度，基点。
    pub delta_bp: i32,
    /// 基准平均产流深度，微米。
    pub base_runoff_um: i64,
    /// 基准全流域产流体积，毫升。
    pub base_runoff_ml: i64,
    /// 基准日末平均土壤含水量，微米。
    pub base_soil_end_um: i64,
    /// 基准平均深层下渗，微米。
    pub base_deep_percolation_um: i64,
    /// 五个参数的扫描结果，顺序固定 `rain, coefficient, capacity, initial, et`。
    pub rows: Vec<HydrologySensitivityRow>,
}

/// 对水文链做 OAT 敏感度扫描。
///
/// 模型就是 R3/R4 的均匀格日账：先按 `coefficient` 切降雨，入渗进土壤桶，
/// 再蒸散、超过容量部分深层下渗。输出平均产流深度、全流域产流体积、日末平均
/// 土壤含水量与平均深层下渗。
///
/// `initial × 11 > capacity × 9` 时返回 `None`：这组基准无法保证容量下扰 10%
/// 后仍包住前期含水量上扰 10%，不做静默夹取。
#[must_use]
pub fn hydrology_sensitivity(
    input: HydrologySensitivityInput,
) -> Option<HydrologySensitivityReport> {
    let rain_um = input.rain_um.clamp(0, HYDROLOGY_MAX_UM);
    let coefficient_ppm = input.coefficient_ppm.clamp(0, HYDROLOGY_MAX_PPM);
    let capacity_um = input.capacity_um.clamp(1, HYDROLOGY_MAX_UM);
    let initial_um = input.initial_um.clamp(0, capacity_um);
    let et_um = input.et_um.clamp(0, HYDROLOGY_MAX_UM);

    if initial_um.saturating_mul(11) > capacity_um.saturating_mul(9) {
        return None;
    }

    let parameters = [
        Parameter {
            name: "rain",
            value: rain_um,
        },
        Parameter {
            name: "coefficient",
            value: coefficient_ppm,
        },
        Parameter {
            name: "capacity",
            value: capacity_um,
        },
        Parameter {
            name: "initial",
            value: initial_um,
        },
        Parameter {
            name: "et",
            value: et_um,
        },
    ];

    let capacity_min = 1;
    let initial_max = capacity_um;
    let bounds = [
        (0, HYDROLOGY_MAX_UM),
        (0, HYDROLOGY_MAX_PPM),
        (capacity_min, HYDROLOGY_MAX_UM),
        (0, initial_max),
        (0, HYDROLOGY_MAX_UM),
    ];

    let runoff_report = one_at_a_time_bounded(&parameters, &bounds, input.delta_bp, |values| {
        hydrology_outputs(values).1
    });
    let soil_report = one_at_a_time_bounded(&parameters, &bounds, input.delta_bp, |values| {
        hydrology_outputs(values).2
    });
    let base_values = [rain_um, coefficient_ppm, capacity_um, initial_um, et_um];
    let (base_runoff_um, base_runoff_ml, base_soil_end_um, base_deep_percolation_um) =
        hydrology_outputs(&base_values);

    let mut rows = Vec::with_capacity(parameters.len());
    for (index, runoff_row) in runoff_report.rows.iter().enumerate() {
        let soil_row = soil_report.rows.get(index)?;
        rows.push(HydrologySensitivityRow {
            parameter: runoff_row.name,
            base_value: runoff_row.base_value,
            low_value: runoff_row.low_value,
            high_value: runoff_row.high_value,
            low_runoff_ml: runoff_row.low_output,
            high_runoff_ml: runoff_row.high_output,
            runoff_elasticity_bp: runoff_row.elasticity_bp,
            low_soil_end_um: soil_row.low_output,
            high_soil_end_um: soil_row.high_output,
            soil_end_elasticity_bp: elasticity_bp(
                soil_row.base_value,
                soil_row.low_value,
                soil_row.high_value,
                base_soil_end_um,
                soil_row.low_output,
                soil_row.high_output,
                soil_report.delta_bp,
            ),
        });
    }

    Some(HydrologySensitivityReport {
        rain_um,
        coefficient_ppm,
        capacity_um,
        initial_um,
        et_um,
        delta_bp: runoff_report.delta_bp,
        base_runoff_um,
        base_runoff_ml,
        base_soil_end_um,
        base_deep_percolation_um,
        rows,
    })
}

/// 均匀日账的四个输出：产流深度、全流域产流体积、日末土壤含水量、深层下渗。
fn hydrology_outputs(values: &[i64]) -> (i64, i64, i64, i64) {
    let rain_um = values[0].max(0);
    let coefficient_ppm = values[1].clamp(0, HYDROLOGY_MAX_PPM);
    let capacity_um = values[2].max(1);
    let initial_um = values[3].clamp(0, capacity_um);
    let et_um = values[4].max(0);

    let runoff_um = rain_um.saturating_mul(coefficient_ppm) / HYDROLOGY_MAX_PPM;
    let infiltration_um = rain_um - runoff_um;
    let after_infiltration_um = initial_um.saturating_add(infiltration_um);
    let et_actual_um = after_infiltration_um.min(et_um);
    let after_et_um = after_infiltration_um - et_actual_um;
    let deep_percolation_um = (after_et_um - capacity_um).max(0);
    let soil_end_um = after_et_um - deep_percolation_um;

    let per_cell_ml =
        Millilitres::from_depth_and_area(Micrometres::new(runoff_um), Grid::cell_area())
            .map_or(0, |volume| volume.get());
    let runoff_ml = per_cell_ml.saturating_mul(Grid::CELLS as i64);

    (runoff_um, runoff_ml, soil_end_um, deep_percolation_um)
}

/// 从当前厚度降到目标厚度的静态外推年数。
///
/// `ceil((当前 − 目标) / 年损失)`；当前已不高于目标返回 `Some(0)`；
/// 年损失为 0 或负返回 `None`。输入厚度是 0.01 mm，年损失也是 0.01 mm/年。
#[must_use]
pub fn years_to_depth(
    current_mm_x100: i32,
    target_mm_x100: i32,
    annual_loss_mm_x100: i64,
) -> Option<i64> {
    let current = i64::from(current_mm_x100.max(0));
    let target = i64::from(target_mm_x100.max(0));
    if current <= target {
        return Some(0);
    }
    if annual_loss_mm_x100 <= 0 {
        return None;
    }
    let delta = current - target;
    Some((delta + annual_loss_mm_x100 - 1) / annual_loss_mm_x100)
}

fn bound_at(bounds: &[(i64, i64)], index: usize) -> (i64, i64) {
    let (min, max) = bounds.get(index).copied().unwrap_or((0, i64::MAX));
    let min = min.max(0);
    let max = max.max(0);
    if min <= max { (min, max) } else { (max, min) }
}

fn clamp_to_bounds(value: i64, bound: (i64, i64)) -> i64 {
    value.clamp(bound.0, bound.1)
}

fn perturb(value: i64, factor_bp: i32, bound: (i64, i64)) -> i64 {
    let factor = i64::from(factor_bp.clamp(0, 20_000));
    let raw =
        i64::try_from(i128::from(value.max(0)) * i128::from(factor) / 10_000).unwrap_or(i64::MAX);
    clamp_to_bounds(raw, bound)
}

fn elasticity_bp(
    base_value: i64,
    low_value: i64,
    high_value: i64,
    base_output: i64,
    low_output: i64,
    high_output: i64,
    delta_bp: i32,
) -> Option<i32> {
    if base_output <= 0 || delta_bp <= 0 || low_value == high_value {
        return None;
    }

    // 参数被边界夹住时，对称差分只反映“能动的那一侧”，会把弹性系数减半。
    // 这里改用未夹住的一侧做单边弹性；公式仍是 (ΔO/O) / (ΔX/X)。
    if high_value == base_value && low_value < base_value {
        let span = i128::from(base_output) - i128::from(low_output);
        let denominator = i128::from(base_output) * i128::from(delta_bp);
        return i32::try_from(span * 100_000_000 / denominator).ok();
    }
    if low_value == base_value && high_value > base_value {
        let span = i128::from(high_output) - i128::from(base_output);
        let denominator = i128::from(base_output) * i128::from(delta_bp);
        return i32::try_from(span * 100_000_000 / denominator).ok();
    }

    let span = i128::from(high_output) - i128::from(low_output);
    if span == 0 {
        return None;
    }
    let denominator = i128::from(base_output) * i128::from(delta_bp);
    let value = span * 50_000_000 / denominator;
    i32::try_from(value).ok()
}

fn apply_depth_factor(fertility_bp: i32, topsoil_mm_x100: i32) -> i32 {
    let factor = i64::from(topsoil_depth_factor_bp(topsoil_mm_x100));
    i32::try_from(i64::from(fertility_bp) * factor / 10_000).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear(values: &[i64]) -> i64 {
        2 * values[0] + 3 * values[1]
    }

    fn product(values: &[i64]) -> i64 {
        values[0] * values[1]
    }

    fn saturated(values: &[i64]) -> i64 {
        values[0].min(100)
    }

    #[test]
    fn elasticity_of_a_linear_model_matches_the_share_of_each_term() {
        let parameters = [
            Parameter {
                name: "a",
                value: 10,
            },
            Parameter {
                name: "b",
                value: 20,
            },
        ];
        let report = one_at_a_time(&parameters, 1_000, linear);
        assert_eq!(report.base_output, 80);
        assert_eq!(report.rows[0].elasticity_bp, Some(2_500));
        assert_eq!(report.rows[1].elasticity_bp, Some(7_500));
    }

    #[test]
    fn a_multiplicative_model_has_unit_elasticity() {
        let parameters = [
            Parameter {
                name: "a",
                value: 10,
            },
            Parameter {
                name: "b",
                value: 20,
            },
        ];
        let report = one_at_a_time(&parameters, 1_000, product);
        assert_eq!(report.base_output, 200);
        for row in &report.rows {
            assert_eq!(row.elasticity_bp, Some(10_000));
        }
    }

    #[test]
    fn a_saturated_output_halves_the_upper_elasticity() {
        let parameters = [Parameter {
            name: "a",
            value: 100,
        }];
        let report = one_at_a_time(&parameters, 1_000, saturated);
        assert_eq!(report.base_output, 100);
        assert_eq!(report.rows[0].low_output, 90);
        assert_eq!(report.rows[0].high_output, 100);
        assert_eq!(report.rows[0].elasticity_bp, Some(5_000));
    }

    #[test]
    fn a_parameter_at_its_upper_bound_uses_the_lower_side() {
        let parameters = [Parameter {
            name: "a",
            value: 10,
        }];
        let report = one_at_a_time_bounded(&parameters, &[(0, 10)], 1_000, |values| values[0] * 2);
        assert_eq!(report.base_output, 20);
        assert_eq!(report.rows[0].low_value, 9);
        assert_eq!(report.rows[0].high_value, 10);
        assert_eq!(report.rows[0].low_output, 18);
        assert_eq!(report.rows[0].high_output, 20);
        // 上侧被参数界夹住，用下侧单边： (20−18)/20 / 0.1 = 1.0。
        assert_eq!(report.rows[0].elasticity_bp, Some(10_000));
    }

    #[test]
    fn undefined_ratios_are_none_instead_of_zero() {
        let zero_output = one_at_a_time(
            &[Parameter {
                name: "a",
                value: 10,
            }],
            1_000,
            |_| 0,
        );
        assert_eq!(zero_output.rows[0].elasticity_bp, None);

        let zero_parameter = one_at_a_time(
            &[Parameter {
                name: "a",
                value: 0,
            }],
            1_000,
            |values| values[0] + 1,
        );
        assert_eq!(zero_parameter.rows[0].elasticity_bp, None);

        let no_delta = one_at_a_time(
            &[Parameter {
                name: "a",
                value: 10,
            }],
            0,
            |values| values[0] * 2,
        );
        assert_eq!(no_delta.rows[0].elasticity_bp, None);
        assert_eq!(no_delta.rows[0].low_value, 10);
        assert_eq!(no_delta.rows[0].high_value, 10);
    }

    #[test]
    fn parameters_are_clamped_non_negative_and_keep_their_order() {
        let parameters = [
            Parameter {
                name: "a",
                value: -5,
            },
            Parameter {
                name: "b",
                value: 20,
            },
        ];
        let report = one_at_a_time(&parameters, 1_000, linear);
        assert_eq!(report.rows[0].base_value, 0);
        assert_eq!(report.rows[0].low_value, 0);
        assert_eq!(report.rows[0].high_value, 0);
        assert_eq!(report.rows[0].name, "a");
        assert_eq!(report.rows[1].name, "b");
    }

    fn rainforest() -> ErosionSensitivityInput {
        ErosionSensitivityInput {
            climate_code: 0,
            slope_bp: 300,
            cover_bp: ARABLE_COVER_BP,
            practice_code: PRACTICE_GENERIC_CODE,
            improved_bp: 0,
            topsoil_mm_x100: INITIAL_TOPSOIL_MM_X100,
            delta_bp: 1_000,
        }
    }

    #[test]
    fn the_factor_path_matches_the_legacy_path_across_the_table() {
        for code in 0..=14_u8 {
            let profile = profile_for_climate(code).expect("table climate");
            for slope_bp in [17, 300, 900, 1_700] {
                for practice_bp in [10_000, 5_000, 0] {
                    let legacy = crate::soil::annual_loss_t_per_ha_x100_with_slope_and_practice(
                        profile,
                        ARABLE_COVER_BP,
                        slope_bp,
                        practice_bp,
                    );
                    let computed = crate::soil::annual_loss_from_factors(
                        rain_erosivity(profile.annual_precip_mm),
                        profile.erodibility_k_x1e4,
                        i64::from(slope_length_factor_bp(slope_bp)),
                        10_000 - ARABLE_COVER_BP,
                        practice_bp,
                    );
                    assert_eq!(
                        legacy, computed,
                        "气候 {code} 坡度 {slope_bp} P {practice_bp} 的旧路径与新因子路径不一致"
                    );
                    assert_eq!(
                        crate::soil::fertility_after_erosion_bp_with_slope_and_practice(
                            profile,
                            ARABLE_COVER_BP,
                            slope_bp,
                            practice_bp,
                        ),
                        crate::soil::fertility_after_loss_bp(profile, computed),
                        "气候 {code} 坡度 {slope_bp} P {practice_bp} 的地力路径不一致"
                    );
                }
            }
        }
    }

    #[test]
    fn the_soil_preset_matches_the_existing_erosion_path_at_the_base_point() {
        let input = rainforest();
        let report = erosion_sensitivity(input).expect("rainforest has a profile");
        let profile = profile_for_climate(0).expect("rainforest");
        let expected = crate::soil::annual_loss_t_per_ha_x100_with_slope_and_practice(
            profile,
            ARABLE_COVER_BP,
            300,
            10_000,
        );
        assert_eq!(report.base_loss_x100, expected);
        assert_eq!(report.rows.len(), 5);
        assert_eq!(
            report
                .rows
                .iter()
                .map(|row| row.parameter)
                .collect::<Vec<_>>(),
            vec!["R", "K", "LS", "C", "P"]
        );
    }

    #[test]
    fn the_soil_preset_reports_unit_elasticity_for_the_multiplicative_factors() {
        let report = erosion_sensitivity(rainforest()).expect("rainforest");
        for name in ["R", "K", "LS", "C"] {
            let row = report
                .rows
                .iter()
                .find(|row| row.parameter == name)
                .expect("factor");
            let elasticity = row.loss_elasticity_bp.expect("elasticity");
            assert!(
                (9_950..=10_050).contains(&elasticity),
                "{name} 的侵蚀弹性 {elasticity} 应在 1.0 附近"
            );
        }
    }

    #[test]
    fn full_practice_halves_the_loss_and_keeps_the_p_elasticity_near_one() {
        let mut input = rainforest();
        input.practice_code = crate::soil::PRACTICE_CONTOUR_CODE;
        input.improved_bp = 10_000;
        let report = erosion_sensitivity(input).expect("rainforest");
        assert_eq!(report.practice_bp, 5_000);
        let generic = erosion_sensitivity(rainforest()).expect("rainforest");
        assert!(
            (report.base_loss_x100 * 2 - generic.base_loss_x100).abs() <= 1,
            "P=0.50 应把侵蚀减半（允许整数除法差 1）：{} vs {}",
            report.base_loss_x100,
            generic.base_loss_x100
        );
        let p = report
            .rows
            .iter()
            .find(|row| row.parameter == "P")
            .expect("P");
        let elasticity = p.loss_elasticity_bp.expect("elasticity");
        assert!(
            (9_950..=10_050).contains(&elasticity),
            "P 的侵蚀弹性 {elasticity} 应在 1.0 附近"
        );
    }

    #[test]
    fn the_ice_cap_has_no_fertility_elasticity() {
        let report = erosion_sensitivity(ErosionSensitivityInput::new(13)).expect("ice cap");
        assert_eq!(report.base_fertility_bp, 0);
        assert_eq!(report.rows[0].fertility_elasticity_bp, None);
        assert_eq!(report.base_farming_soil_bp, 0);
    }

    #[test]
    fn topsoil_threshold_years_are_ceilinged() {
        // R81 默认雨林地块的坡度是 17 bp（0.17%），年侵蚀 7,418、年表土损失 570。
        let mut input = rainforest();
        input.slope_bp = 17;
        let report = erosion_sensitivity(input).expect("rainforest");
        assert_eq!(report.base_loss_x100, 7_418);
        assert_eq!(report.annual_topsoil_loss_mm_x100, 570);
        assert_eq!(report.years_to_shallow, Some(18));
        assert_eq!(report.years_to_minimum, Some(44));
        assert_eq!(years_to_depth(20_000, 20_000, 570), Some(0));
        assert_eq!(years_to_depth(10_000, 20_000, 570), Some(0));
        assert_eq!(years_to_depth(30_000, 20_000, 0), None);
        assert_eq!(years_to_depth(30_000, 20_000, -1), None);
    }

    #[test]
    fn an_unknown_climate_is_none_not_a_default_soil() {
        assert_eq!(erosion_sensitivity(ErosionSensitivityInput::new(15)), None);
        assert_eq!(
            erosion_sensitivity(ErosionSensitivityInput::new(u8::MAX)),
            None
        );
    }

    #[test]
    fn the_hydrology_preset_matches_the_design_storm_at_the_base_point() {
        let report = hydrology_sensitivity(HydrologySensitivityInput::new()).expect("default");
        let storm = crate::storm::run_design_storm().expect("design storm");
        assert_eq!(report.base_runoff_um, storm.runoff_um);
        assert_eq!(report.base_runoff_ml, storm.runoff_ml);
        assert_eq!(report.base_soil_end_um, storm.soil_end_um);
        assert_eq!(report.base_deep_percolation_um, storm.deep_percolation_um);
        assert_eq!(report.rows.len(), 5);
        assert_eq!(
            report
                .rows
                .iter()
                .map(|row| row.parameter)
                .collect::<Vec<_>>(),
            vec!["rain", "coefficient", "capacity", "initial", "et"]
        );
    }

    #[test]
    fn hydrology_rain_and_coefficient_have_unit_elasticity() {
        let report = hydrology_sensitivity(HydrologySensitivityInput::new()).expect("default");
        for name in ["rain", "coefficient"] {
            let row = report
                .rows
                .iter()
                .find(|row| row.parameter == name)
                .expect("factor");
            let elasticity = row.runoff_elasticity_bp.expect("elasticity");
            assert!(
                (9_950..=10_050).contains(&elasticity),
                "{name} 的产流弹性 {elasticity} 应在 1.0 附近"
            );
        }
    }

    #[test]
    fn hydrology_initial_is_positive_and_et_is_negative_on_soil_end() {
        let report = hydrology_sensitivity(HydrologySensitivityInput::new()).expect("default");
        let initial = report
            .rows
            .iter()
            .find(|row| row.parameter == "initial")
            .expect("initial");
        assert!(initial.soil_end_elasticity_bp.expect("initial elasticity") > 0);
        let et = report
            .rows
            .iter()
            .find(|row| row.parameter == "et")
            .expect("et");
        assert!(et.soil_end_elasticity_bp.expect("et elasticity") < 0);
        let capacity = report
            .rows
            .iter()
            .find(|row| row.parameter == "capacity")
            .expect("capacity");
        assert_eq!(capacity.runoff_elasticity_bp, None);
        assert_eq!(capacity.soil_end_elasticity_bp, None);
    }

    #[test]
    fn hydrology_capacity_matters_when_the_bucket_overflows() {
        let input = HydrologySensitivityInput {
            rain_um: 200_000,
            coefficient_ppm: 735_000,
            capacity_um: 100_000,
            initial_um: 80_000,
            et_um: 3_000,
            delta_bp: 1_000,
        };
        let report = hydrology_sensitivity(input).expect("wet scenario");
        assert_eq!(report.base_soil_end_um, 100_000);
        assert_eq!(report.base_deep_percolation_um, 30_000);
        let capacity = report
            .rows
            .iter()
            .find(|row| row.parameter == "capacity")
            .expect("capacity");
        let elasticity = capacity
            .soil_end_elasticity_bp
            .expect("capacity elasticity");
        assert!(
            (9_900..=10_100).contains(&elasticity),
            "容量对日末土壤的弹性 {elasticity} 应接近 1.0"
        );
    }

    #[test]
    fn hydrology_rejects_a_baseline_too_close_to_capacity() {
        let input = HydrologySensitivityInput {
            rain_um: 80_000,
            coefficient_ppm: 735_000,
            capacity_um: 150_000,
            initial_um: 140_000,
            et_um: 5_000,
            delta_bp: 1_000,
        };
        assert_eq!(hydrology_sensitivity(input), None);
    }

    #[test]
    fn hydrology_matches_the_basin_across_a_small_matrix() {
        for (rain, coefficient, capacity, initial, et) in [
            (80_000, 735_000, 150_000, 60_000, 5_000),
            (200_000, 735_000, 100_000, 80_000, 3_000),
            (0, 735_000, 150_000, 60_000, 5_000),
        ] {
            let input = HydrologySensitivityInput {
                rain_um: rain,
                coefficient_ppm: coefficient,
                capacity_um: capacity,
                initial_um: initial,
                et_um: et,
                delta_bp: 1_000,
            };
            let report = hydrology_sensitivity(input).expect("valid baseline");
            let mut basin =
                crate::basin::Basin::new(Micrometres::new(capacity), Micrometres::new(initial))
                    .expect("valid basin");
            let coefficient =
                crate::basin::RunoffCoefficient::from_ppm(coefficient).expect("valid coefficient");
            let fluxes = basin
                .apply_day(Micrometres::new(rain), Micrometres::new(et), coefficient)
                .expect("valid day");
            let volumes = crate::basin::Basin::route_subcatchments(&fluxes).expect("valid routing");
            let runoff_ml: i64 = volumes.iter().map(|volume| volume.get()).sum();
            assert_eq!(report.base_runoff_ml, runoff_ml);
            assert_eq!(
                report.base_soil_end_um,
                basin.total_soil().get() / Grid::CELLS as i64
            );
            let total = crate::basin::Basin::total_flux(&fluxes);
            assert_eq!(
                report.base_deep_percolation_um,
                total.deep_percolation.get() / Grid::CELLS as i64
            );
        }
    }

    #[test]
    fn hydrology_zero_delta_has_no_elasticity() {
        let mut input = HydrologySensitivityInput::new();
        input.delta_bp = 0;
        let report = hydrology_sensitivity(input).expect("default");
        assert!(
            report
                .rows
                .iter()
                .all(|row| row.runoff_elasticity_bp.is_none())
        );
        assert!(
            report
                .rows
                .iter()
                .all(|row| row.soil_end_elasticity_bp.is_none())
        );
    }
}
