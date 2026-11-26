//! 世界层面的验收测试：80 mm 暴雨、水账闭合、确定性、校准复算、Manning 与边界。
//!
//! 这些测试直接用**设计默认值**跑完整流域，而不是构造小样本：
//! 验收要求的是「80 mm × 10 km² 的产流能复算」，小样本证明不了这件事。

use world_domain::units::{Micrometres, Millilitres};
use world_hydro::basin::{Basin, Grid, RunoffCoefficient};
use world_hydro::calibration::{
    self, ALPTAL_RUNOFF_PPM, CELL_COUNT, DESIGN_STORM_UM, INITIAL_SOIL_UM, Origin, SOIL_CAPACITY_UM,
};
use world_hydro::storm::{Channel, flow_ml_per_s, run_design_storm, run_storm, state_hash};
use world_hydro::{HydroError, design_channel};

/// 10 km² 的精确体积：80 mm 落满 1,000 格。
fn rainfall_volume() -> Millilitres {
    Millilitres::from_depth_and_area(Micrometres::new(DESIGN_STORM_UM), Grid::area())
        .expect("10 km² × 80 mm 换算不溢出")
}

/// 手算的期望值，测试里现算一遍，不写死魔数。
struct DesignRunoff {
    um: i64,
    ml: i64,
    m3: i64,
}

impl DesignRunoff {
    fn compute() -> Self {
        let um = DESIGN_STORM_UM * ALPTAL_RUNOFF_PPM / calibration::COEFFICIENT_DENOMINATOR;
        let ml = um * Grid::area().get();
        Self {
            um,
            ml,
            m3: ml / Millilitres::PER_CUBIC_METRE,
        }
    }
}

#[test]
fn 八十毫米暴雨落满十平方公里正好是八十万立方米() {
    assert_eq!(rainfall_volume().get(), 800_000_000_000);
    assert_eq!(
        rainfall_volume().get() / Millilitres::PER_CUBIC_METRE,
        800_000
    );
}

#[test]
fn 产流是降雨乘零点七三五并可复算() {
    let report = run_design_storm().expect("设计默认值必然自洽");
    // 0.735 × 80 mm = 58.8 mm = 58,800 µm，整数乘除没有余数。
    let expected = DesignRunoff::compute();
    assert_eq!(report.runoff_um, expected.um);
    assert_eq!(report.runoff_ml, expected.ml);
    assert_eq!(report.runoff_m3, expected.m3);
    assert_eq!(report.runoff_ppm, ALPTAL_RUNOFF_PPM);
    // 整数内精确：舍入量必须是 0，而不是「小到可以忽略」。
    assert_eq!(report.rounding_ml, 0);
}

#[test]
fn 水账逐格与全局误差都是零() {
    let report = run_design_storm().expect("设计默认值必然自洽");
    assert_eq!(report.balance_error_um, 0, "{report:?}");
    let mut basin = Basin::new(
        Micrometres::new(SOIL_CAPACITY_UM),
        Micrometres::new(INITIAL_SOIL_UM),
    )
    .expect("容量与初值合法");
    let coefficient = RunoffCoefficient::from_ppm(ALPTAL_RUNOFF_PPM).expect("0.735 合法");
    let fluxes = basin
        .apply_day(
            Micrometres::new(DESIGN_STORM_UM),
            world_hydro::storm::storm_evapotranspiration(Micrometres::new(DESIGN_STORM_UM)),
            coefficient,
        )
        .expect("合法输入");
    let per_cell: i64 = fluxes.iter().map(|flux| flux.imbalance()).sum();
    assert_eq!(per_cell, 0);
    let total = Basin::total_flux(&fluxes);
    assert_eq!(total.imbalance(), 0);
    assert_eq!(
        total.soil_delta.get(),
        basin.total_soil().get() - INITIAL_SOIL_UM * CELL_COUNT as i64
    );
}

#[test]
fn 同输入两次跑出同一个哈希() {
    let first = run_design_storm().expect("设计默认值必然自洽");
    let second = run_design_storm().expect("设计默认值必然自洽");
    assert_eq!(first.state_hash, second.state_hash);
    assert_eq!(first, second);
    let other = run_storm(
        Micrometres::new(SOIL_CAPACITY_UM),
        Micrometres::new(INITIAL_SOIL_UM),
        Micrometres::new(DESIGN_STORM_UM),
        world_hydro::storm::storm_evapotranspiration(Micrometres::new(DESIGN_STORM_UM)),
        RunoffCoefficient::from_ppm(calibration::DESIGN_RUNOFF_PPM).expect("0.53 合法"),
        design_channel(),
    )
    .expect("合法输入");
    assert_ne!(other.state_hash, first.state_hash);
}

#[test]
fn 零降雨不产流() {
    let report = run_storm(
        Micrometres::new(SOIL_CAPACITY_UM),
        Micrometres::new(INITIAL_SOIL_UM),
        Micrometres::ZERO,
        Micrometres::ZERO,
        RunoffCoefficient::from_ppm(ALPTAL_RUNOFF_PPM).expect("0.735 合法"),
        design_channel(),
    )
    .expect("合法输入");
    assert_eq!(report.runoff_um, 0);
    assert_eq!(report.runoff_ml, 0);
    assert_eq!(report.runoff_m3, 0);
    assert_eq!(report.peak_flow_ml_s, 0);
    assert_eq!(report.river_depth_um, 0);
    assert_eq!(report.balance_error_um, 0);
}

#[test]
fn 超过土壤容量的水全部记成深层下渗() {
    let report = run_storm(
        Micrometres::new(SOIL_CAPACITY_UM),
        Micrometres::new(SOIL_CAPACITY_UM),
        Micrometres::new(DESIGN_STORM_UM),
        Micrometres::ZERO,
        RunoffCoefficient::ZERO,
        design_channel(),
    )
    .expect("合法输入");
    assert_eq!(report.deep_percolation_um, DESIGN_STORM_UM);
    assert_eq!(report.soil_start_um, SOIL_CAPACITY_UM);
    assert_eq!(report.soil_end_um, SOIL_CAPACITY_UM);
    assert_eq!(report.balance_error_um, 0);
}

#[test]
fn 负值与非法几何被拒绝() {
    let negative = Micrometres::new(-1);
    assert_eq!(
        Basin::new(Micrometres::new(SOIL_CAPACITY_UM), negative),
        Err(HydroError::InitialSoilAboveCapacity {
            initial_um: -1,
            capacity_um: SOIL_CAPACITY_UM,
        })
    );
    assert!(matches!(
        RunoffCoefficient::from_ppm(-1),
        Err(HydroError::CoefficientOutOfRange { ppm: -1 })
    ));
    assert!(matches!(
        Channel::new(
            0,
            calibration::SQRT_CHANNEL_SLOPE_PPB,
            calibration::MANNING_N_PPB
        ),
        Err(HydroError::InvalidChannelGeometry { .. })
    ));
    let mut basin = Basin::new(
        Micrometres::new(SOIL_CAPACITY_UM),
        Micrometres::new(INITIAL_SOIL_UM),
    )
    .expect("合法");
    assert!(matches!(
        basin.apply_day(negative, Micrometres::ZERO, RunoffCoefficient::UNITY),
        Err(HydroError::NegativeRainfall { depth_um: -1 })
    ));
}

#[test]
fn 校准系数零点七三五是可复算的() {
    // 手算：735,000 / 1,000,000 × 80,000 µm = 58,800 µm。
    let coefficient = RunoffCoefficient::from_ppm(ALPTAL_RUNOFF_PPM).expect("0.735 合法");
    let (runoff, infiltration) = coefficient.split(Micrometres::new(DESIGN_STORM_UM));
    assert_eq!(runoff.get(), 58_800);
    assert_eq!(infiltration.get(), 80_000 - 58_800);
    // 换成旧占位值 0.53 就是 42.4 mm，两者差 16.4 mm —— 正是校准改动的量。
    let placeholder =
        RunoffCoefficient::from_ppm(calibration::DESIGN_RUNOFF_PPM).expect("0.53 合法");
    let (placeholder_runoff, _) = placeholder.split(Micrometres::new(DESIGN_STORM_UM));
    assert_eq!(placeholder_runoff.get(), 42_400);
    assert_eq!(runoff.get() - placeholder_runoff.get(), 16_400);
}

#[test]
fn 刻度表里只有产流系数是实测() {
    let measured: Vec<_> = calibration::CATALOG
        .iter()
        .filter(|note| note.origin == Origin::Measured)
        .collect();
    assert_eq!(measured.len(), 1, "实测常数只能有一个：{measured:?}");
    assert_eq!(measured[0].name, "ALPTAL_RUNOFF_PPM");
    assert_eq!(measured[0].value, ALPTAL_RUNOFF_PPM);
    for note in calibration::CATALOG {
        assert!(!note.source.is_empty(), "{} 缺出处", note.name);
        assert!(!note.unit.is_empty(), "{} 缺单位", note.name);
    }
}

#[test]
fn 设计默认值彼此自洽() {
    assert_eq!(Grid::CELLS, CELL_COUNT);
    assert_eq!(Grid::area().get(), 10_000_000);
    assert_eq!(
        Grid::subcatchment_area().get() * Grid::SUBCATCHMENTS as i64,
        Grid::area().get()
    );
    assert!(
        Channel::new(
            calibration::CHANNEL_WIDTH_MM,
            calibration::SQRT_CHANNEL_SLOPE_PPB,
            calibration::MANNING_N_PPB,
        )
        .is_ok()
    );
    // 用 const 断言钉住关系，而不是运行期恒真的 assert!。
    const _: () = assert!(SOIL_CAPACITY_UM > INITIAL_SOIL_UM);
    const _: () = assert!(INITIAL_SOIL_UM > 0);
}

#[test]
fn 峰值与河深可复算() {
    let report = run_design_storm().expect("设计默认值必然自洽");
    // 58,800 µm × 10 km² = 588,000 m³；6 小时 21,600 s；平均 27.2 m³/s；×2.5 = 68.1 m³/s。
    assert_eq!(report.runoff_m3, 588_000);
    let average_ml_s = report.runoff_ml / 21_600;
    assert_eq!(report.peak_flow_ml_s, average_ml_s * 25 / 10);
    let recomputed = design_channel().flow_ml_per_s(Micrometres::new(report.river_depth_um));
    assert!(recomputed <= report.peak_flow_ml_s);
    assert!(recomputed * 10 >= report.peak_flow_ml_s * 9);
    assert!(report.river_depth_mm() > 1_500, "应超过 1.5 m 洪水线");
}

#[test]
fn 哈希对输入敏感且可复现() {
    assert_eq!(state_hash(&[1, 2, 3]), state_hash(&[1, 2, 3]));
    assert_ne!(state_hash(&[1, 2, 3]), state_hash(&[1, 2, 4]));
    assert_ne!(state_hash(&[]), state_hash(&[0]));
}
// ---------------------------------------------------------------------------
// 河道：Manning 正常水深的整数实现（单调性、可复算与边界）。
// ---------------------------------------------------------------------------

#[test]
fn 正向式与浮点参考一致() {
    let channel = design_channel();
    // 用 f64 现写一份参考式（只在测试里用），逐点对比整数实现。
    //
    // 误差上限写成「1 mL/s 的取整分辨率 + 2e-4 的相对误差」：整数实现的最后一步除法
    // 会截掉不足 1 mL/s 的部分，小流量下这一个单位就是千分之几，这是**分辨率**，
    // 不是模型误差；∛d 的放大误差贡献的是那 2e-4。
    for depth_mm in [1_i64, 100, 1_000, 2_740, 5_000] {
        let depth_um = depth_mm * 1_000;
        let integer = channel.flow_ml_per_s(Micrometres::new(depth_um));
        let reference = reference_flow_ml_s(depth_um as f64, 8_500.0, 0.002_f64.sqrt(), 0.030);
        let tolerance = 1.0_f64.max(reference * 2e-4);
        assert!(
            (integer as f64 - reference).abs() <= tolerance,
            "{depth_mm} mm：整数 {integer} vs 参考 {reference}"
        );
    }
}

#[test]
fn 水深为零时流量为零() {
    let channel = design_channel();
    assert_eq!(channel.flow_ml_per_s(Micrometres::ZERO), 0);
    assert_eq!(channel.normal_depth(0), Micrometres::ZERO);
    assert_eq!(channel.normal_depth(-5), Micrometres::ZERO);
}

#[test]
fn 流量对水深严格单增() {
    let channel = design_channel();
    let mut previous = 0;
    for depth_mm in 1_i64..=5_000 {
        let flow = channel.flow_ml_per_s(Micrometres::new(depth_mm * 1_000));
        assert!(flow >= previous, "{depth_mm} mm 处不再单增");
        previous = flow;
    }
}

#[test]
fn 反算出的水深正算回去不会超过原流量() {
    let channel = design_channel();
    for peak in [1_000_000_i64, 68_061_000, 250_000_000] {
        let depth = channel.normal_depth(peak);
        let back = channel.flow_ml_per_s(depth);
        assert!(back <= peak, "反算水深 {depth:?} 正算 {back} 超过了 {peak}");
        // 再高 1 µm 就应当超过去，说明二分落到了紧界。
        let one_more = channel.flow_ml_per_s(Micrometres::new(depth.get() + 1));
        assert!(one_more > peak || depth.get() == calibration::MAX_CHANNEL_DEPTH_UM);
    }
}

#[test]
fn 超过上界的流量被显式截断() {
    let channel = design_channel();
    let depth = channel.normal_depth(i64::MAX);
    assert_eq!(depth.get(), calibration::MAX_CHANNEL_DEPTH_UM);
}

#[test]
fn 非法几何被拒绝() {
    assert!(matches!(
        Channel::new(0, 44_721_360, 30_000_000),
        Err(HydroError::InvalidChannelGeometry { width_mm: 0, .. })
    ));
    assert!(matches!(
        Channel::new(8_500, 0, 30_000_000),
        Err(HydroError::InvalidChannelGeometry { .. })
    ));
    assert!(matches!(
        Channel::new(8_500, 44_721_360, 0),
        Err(HydroError::InvalidChannelGeometry { .. })
    ));
}

#[test]
fn 自由函数与结构体方法结果一致() {
    let depth = Micrometres::new(2_740_000);
    assert_eq!(
        flow_ml_per_s(depth, 8_500, 44_721_360, 30_000_000),
        design_channel().flow_ml_per_s(depth)
    );
}

/// f64 参考式：只用于测试对照，不进入裁决路径。
fn reference_flow_ml_s(depth_um: f64, width_mm: f64, slope_sqrt: f64, roughness: f64) -> f64 {
    let depth_m = depth_um / 1_000_000.0;
    let width_m = width_mm / 1_000.0;
    let cubic_metres_per_second = width_m * depth_m.powf(5.0 / 3.0) * slope_sqrt / roughness;
    cubic_metres_per_second * 1_000_000.0
}
