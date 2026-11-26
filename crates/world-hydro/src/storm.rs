//! 暴雨事件：把一天走成一场雨，把雨走成一张可复算的报告。
//!
//! 一场设计暴雨的账是这样走的（全部整数，无浮点进裁决）：
//!
//! 1. 80 mm 落在 1,000 格上，每格独立走一遍 [`Basin::apply_day`]；
//! 2. 逐格产流按 25 块子流域汇总成毫升，再折成整立方米；
//! 3. 6 小时峰值 = (总产流 / 6 h 秒数) × 峰值系数 2.5；
//! 4. 峰值流量经 Manning 反算出正常水深；
//! 5. 全程记一行水账，误差必须是 0。
//!
//! 第 2 步的「折成整立方米」是唯一的显式舍入：底层毫升一直精确，
//! 只有报表要整立方米时才去掉小数部分，舍掉的量写在 [`StormReport::rounding_ml`] 里，
//! 不让它变成来历不明的差额。
//!
//! 同一份文件里还有河道那一段：Manning 正常水深的**全整数**反算。
//! 宽矩形断面的 Manning 式为 Q = (1/n) · W · d^(5/3) · √S，这里不调 powf/cbrt，也不用平台 libm：
//!
//! * √S 只在 SQRT_CHANNEL_SLOPE_PPB 这一个常数里出现一次，量化成整数；
//! * d^(5/3) 写成 d² / ∛d，其中 d 取微米整数，∛d 用整数二分求（确定性，无平台差异）；
//! * 已知流量反算水深用**单调二分**：正向式对水深严格单增，二分收敛到 1 µm。

use world_domain::units::{Micrometres, Millilitres, Millimetres};

use crate::HydroError;
use crate::basin::{Basin, CellFlux, Grid, RunoffCoefficient};
use crate::calibration::{
    ALPTAL_RUNOFF_PPM, DESIGN_STORM_UM, ET_BASE_UM, ET_STORM_EXTRA_UM, INITIAL_SOIL_UM,
    MAX_CHANNEL_DEPTH_UM, SOIL_CAPACITY_UM, STORM_DURATION_HOURS, STORM_PEAK_FACTOR_TENTHS,
};

// ---------------------------------------------------------------------------
// 一、暴雨事件：把一天走成一场雨，把雨走成一张可复算的报告。
// ---------------------------------------------------------------------------

/// 一场暴雨的全部读数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StormReport {
    /// 降雨深度（微米）。
    pub rain_um: i64,
    /// 蒸散深度（微米，全流域平均）。
    pub et_um: i64,
    /// 深层下渗深度（微米，全流域平均）。
    pub deep_percolation_um: i64,
    /// 产流深度（微米，全流域平均）。
    pub runoff_um: i64,
    /// 初始平均土壤含水量（微米）。
    pub soil_start_um: i64,
    /// 暴雨后平均土壤含水量（微米）。
    pub soil_end_um: i64,
    /// 产流总体积（毫升，精确）。
    pub runoff_ml: i64,
    /// 产流总体积（整立方米，向下取整）。
    pub runoff_m3: i64,
    /// 折成整立方米时舍掉的毫升，恒小于 1,000,000。
    pub rounding_ml: i64,
    /// 水账误差（微米，全部逐格折算之和）。
    pub balance_error_um: i64,
    /// 6 小时峰值流量（毫升/秒）。
    pub peak_flow_ml_s: i64,
    /// 峰值对应的正常水深（微米）。
    pub river_depth_um: i64,
    /// 产流系数（ppm）。
    pub runoff_ppm: i64,
    /// 状态哈希：同一输入必须得到同一串。
    pub state_hash: u64,
}

impl StormReport {
    /// 6 小时峰值流量（立方米/秒，仅报表用）。
    #[must_use]
    pub const fn peak_flow_m3_s_times_million(&self) -> i64 {
        self.peak_flow_ml_s / 1_000_000
    }

    /// 河道水深（整毫米，仅报表用）。
    #[must_use]
    pub const fn river_depth_mm(&self) -> i64 {
        self.river_depth_um / Micrometres::PER_MILLIMETRE
    }
}

/// FNV-1a 64 位哈希：不引依赖、不用平台实现，同输入必然同输出。
#[must_use]
pub fn state_hash(seeds: &[i64]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for seed in seeds {
        for byte in seed.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// 暴雨日的蒸散目标：晴天 2 mm，湿日按雨量线性加到最多 3 mm。
#[must_use]
pub const fn storm_evapotranspiration(rain: Micrometres) -> Micrometres {
    let extra = ET_STORM_EXTRA_UM * rain.get() / DESIGN_STORM_UM;
    let extra = if extra > ET_STORM_EXTRA_UM {
        ET_STORM_EXTRA_UM
    } else {
        extra
    };
    Micrometres::new(ET_BASE_UM + extra)
}

/// 用全部设计默认值跑一场 80 mm 暴雨，返回完整读数。
///
/// # Errors
///
/// 任一换算溢出或几何非法时返回对应错误。设计默认值本身必然自洽（有测试钉住）。
pub fn run_design_storm() -> Result<StormReport, HydroError> {
    let capacity = Micrometres::new(SOIL_CAPACITY_UM);
    let initial = Micrometres::new(INITIAL_SOIL_UM);
    let rain = Micrometres::new(DESIGN_STORM_UM);
    let coefficient = RunoffCoefficient::from_ppm(ALPTAL_RUNOFF_PPM)?;
    run_storm(
        capacity,
        initial,
        rain,
        storm_evapotranspiration(rain),
        coefficient,
        crate::design_channel(),
    )
}

/// 跑一场暴雨：给定土壤、雨量、蒸散、系数与河道几何。
///
/// # Errors
///
/// 输入非法或整数换算溢出时返回对应错误。
pub fn run_storm(
    capacity: Micrometres,
    initial: Micrometres,
    rain: Micrometres,
    evapotranspiration: Micrometres,
    coefficient: RunoffCoefficient,
    channel: Channel,
) -> Result<StormReport, HydroError> {
    let mut basin = Basin::new(capacity, initial)?;
    let soil_start = basin.total_soil();
    let fluxes = basin.apply_day(rain, evapotranspiration, coefficient)?;
    let soil_end = basin.total_soil();
    let (total, balance_error_um) = report_totals(&fluxes);

    let cells = Grid::CELLS as i64;
    // 体积必须逐格换算再求和：产流深度是**逐格**的量，乘全流域面积会放大 1,000 倍。
    // 这里顺便把 25 块子流域的汇聚路径也走一遍。
    let blocks = Basin::route_subcatchments(&fluxes)?;
    let runoff_ml_exact = blocks.iter().try_fold(Millilitres::ZERO, |sum, volume| {
        sum.checked_add(*volume).ok_or(HydroError::Overflow {
            context: "全流域产流汇总",
        })
    })?;
    let per_m3 = Millilitres::PER_CUBIC_METRE;
    let runoff_m3 = runoff_ml_exact.get() / per_m3;
    let rounding_ml = runoff_ml_exact.get() - runoff_m3 * per_m3;

    // 峰值：总产流 / 6 小时秒数，再乘 2.5。整数分两步算，结果取整毫升/秒。
    let duration_s = STORM_DURATION_HOURS * 3_600;
    let peak_flow_ml_s = runoff_ml_exact.get() * STORM_PEAK_FACTOR_TENTHS / (duration_s * 10);
    let river_depth = channel.normal_depth(peak_flow_ml_s);

    let hash = state_hash(&[
        rain.get(),
        total.runoff.get(),
        total.evapotranspiration.get(),
        total.deep_percolation.get(),
        soil_start.get(),
        soil_end.get(),
        runoff_ml_exact.get(),
        peak_flow_ml_s,
        river_depth.get(),
    ]);

    Ok(StormReport {
        rain_um: rain.get(),
        et_um: total.evapotranspiration.get() / cells,
        deep_percolation_um: total.deep_percolation.get() / cells,
        runoff_um: total.runoff.get() / cells,
        soil_start_um: soil_start.get() / cells,
        soil_end_um: soil_end.get() / cells,
        runoff_ml: runoff_ml_exact.get(),
        runoff_m3,
        rounding_ml,
        balance_error_um,
        peak_flow_ml_s,
        river_depth_um: river_depth.get(),
        runoff_ppm: coefficient.ppm(),
        state_hash: hash,
    })
}

/// 一次「逐格之和 / 逐格误差之和」的打包，避免调用处重复两次遍历。
fn report_totals(fluxes: &[CellFlux]) -> (CellFlux, i64) {
    let total = Basin::total_flux(fluxes);
    let error: i64 = fluxes.iter().map(|flux| flux.imbalance()).sum();
    (total, error)
}

/// 把水深（微米）直接换成整毫米的报告助手。
#[must_use]
pub const fn millimetres(depth_um: i64) -> i64 {
    depth_in_millimetres(Micrometres::new(depth_um)).get()
}

// ---------------------------------------------------------------------------
// 二、河道：Manning 正常水深的整数反算。
//
// 误差：∛d 先放大 1e6 再开方，相对误差约 7e-5，传到水深上是 4e-5（d ∝ Q^(3/5)），
// 2.74 m 的水深对应约 0.1 mm 偏差。远小于 1 mm 的报告分辨率与河道本身的建模精度，
// 而且偏差是**确定的**：同一个输入在任何平台上都得到同一个整数。
// ---------------------------------------------------------------------------

/// 河道几何：宽、比降的平方根、Manning 糙率。三者都必须为正。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    width_mm: i64,
    slope_sqrt_ppb: i64,
    roughness_ppb: i64,
}

impl Channel {
    /// 由分量构造并校验。
    ///
    /// # Errors
    ///
    /// 任一参数不为正时返回 [`HydroError::InvalidChannelGeometry`]。
    pub const fn new(
        width_mm: i64,
        slope_sqrt_ppb: i64,
        roughness_ppb: i64,
    ) -> Result<Self, HydroError> {
        if width_mm <= 0 || slope_sqrt_ppb <= 0 || roughness_ppb <= 0 {
            return Err(HydroError::InvalidChannelGeometry {
                width_mm,
                slope_ppb: slope_sqrt_ppb,
                roughness_ppb,
            });
        }
        Ok(Self {
            width_mm,
            slope_sqrt_ppb,
            roughness_ppb,
        })
    }

    /// 由**已知合法**的常数分量构造，不做校验。
    ///
    /// 只给常数表用：`design_channel` 的三个数在编译期就自洽，
    /// 而「它们确实能过 `Channel::new`」由测试钉住，所以这里不需要再走一遍 Result。
    #[must_use]
    pub const fn from_constants(width_mm: i64, slope_sqrt_ppb: i64, roughness_ppb: i64) -> Self {
        Self {
            width_mm,
            slope_sqrt_ppb,
            roughness_ppb,
        }
    }

    /// 河宽（毫米）。
    #[must_use]
    pub const fn width_mm(self) -> i64 {
        self.width_mm
    }

    /// 已知水深，算流量（毫升/秒）。
    #[must_use]
    pub fn flow_ml_per_s(self, depth: Micrometres) -> i64 {
        flow_ml_per_s(
            depth,
            self.width_mm,
            self.slope_sqrt_ppb,
            self.roughness_ppb,
        )
    }

    /// 已知流量（毫升/秒），反算正常水深。
    ///
    /// 流量 ≤ 0 返回 0；超出 MAX_CHANNEL_DEPTH_UM 的流量按该上界截断（显式截断，不静默）。
    #[must_use]
    pub fn normal_depth(self, flow_ml_per_s: i64) -> Micrometres {
        if flow_ml_per_s <= 0 {
            return Micrometres::ZERO;
        }
        let target = i128::from(flow_ml_per_s);
        let at_cap = flow_at(
            i128::from(MAX_CHANNEL_DEPTH_UM),
            self.width_mm,
            self.slope_sqrt_ppb,
            self.roughness_ppb,
        );
        if target >= at_cap {
            return Micrometres::new(MAX_CHANNEL_DEPTH_UM);
        }
        // 单调二分：找最大的 d，使 flow(d) ≤ Q。
        let mut low = 0_i128;
        let mut high = i128::from(MAX_CHANNEL_DEPTH_UM);
        while high - low > 1 {
            let middle = (low + high) / 2;
            if flow_at(
                middle,
                self.width_mm,
                self.slope_sqrt_ppb,
                self.roughness_ppb,
            ) <= target
            {
                low = middle;
            } else {
                high = middle;
            }
        }
        Micrometres::new(i64::try_from(low).unwrap_or(MAX_CHANNEL_DEPTH_UM))
    }
}

/// 水深（微米）对应的流量（毫升/秒）：Channel::flow_ml_per_s 的自由函数版。
#[must_use]
pub fn flow_ml_per_s(
    depth: Micrometres,
    width_mm: i64,
    slope_sqrt_ppb: i64,
    roughness_ppb: i64,
) -> i64 {
    let flow = flow_at(
        i128::from(depth.get()),
        width_mm,
        slope_sqrt_ppb,
        roughness_ppb,
    );
    // 溢出按 i64::MAX 饱和：这是显式上界，不是静默回绕。
    i64::try_from(flow).unwrap_or(i64::MAX)
}

/// 整数正向式：输入水深（微米），输出流量（毫升/秒）。
///
/// 推导（长度单位约掉后只剩标定系数，全程整数）：
///
/// ```text
/// Q[m³/s] = W_mm/1000 · (d_um/1e6)^(5/3) · (√S_ppb/1e9) / (n_ppb/1e9)
/// Q[mL/s] = W_mm · d_um^(5/3) · √S_ppb / (n_ppb · 1e7)
/// ```
fn flow_at(depth_um: i128, width_mm: i64, slope_sqrt_ppb: i64, roughness_ppb: i64) -> i128 {
    if depth_um <= 0 {
        return 0;
    }
    // d^(5/3) = d² / ∛d。∛d 先放大 1e6 再开方，把根的三位有效数字买回来。
    let root_scaled = integer_cube_root(depth_um * 1_000_000);
    if root_scaled <= 0 {
        return 0;
    }
    // 四舍五入的 d²/∛d，减少取整偏差。
    let depth_to_5_3 = (depth_um * depth_um * 100 + root_scaled / 2) / root_scaled;
    width_mm as i128 * depth_to_5_3 * slope_sqrt_ppb as i128 / (roughness_ppb as i128 * 10_000_000)
}

/// 整数立方根：返回最大的 x，使 x³ ≤ n。
///
/// 先倍增定上界，再二分收敛；全程整数，结果与平台无关。
fn integer_cube_root(n: i128) -> i128 {
    if n <= 0 {
        return 0;
    }
    let mut high = 1_i128;
    while high * high * high <= n {
        high *= 2;
    }
    let mut low = high / 2;
    while high - low > 1 {
        let middle = (low + high) / 2;
        if middle * middle * middle <= n {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// 把水深换算成整数毫米（报告用，向下取整）。
///
/// 报告只写整毫米，不把整数微米的内部精度伪装成「实测到微米」。
#[must_use]
pub const fn depth_in_millimetres(depth: Micrometres) -> Millimetres {
    Millimetres::new(depth.get() / Micrometres::PER_MILLIMETRE)
}
