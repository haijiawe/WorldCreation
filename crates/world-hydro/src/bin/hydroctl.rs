//! `worldctl hydro` 口径的可运行入口：打印一场设计暴雨的全部读数。
//!
//! 这是一个**独立**的 bin，没有并进 `worldctl` 主命令面：R3 不改 `tools/dev/worldctl`
//! 下的任何文件（那不在本批边界内），而验收要求「有一个可运行入口」。
//! 它只依赖 `world-hydro`，不碰世界状态、不写文件、不读时钟。
//!
//! 返回 `Result` 而不是自己调 `std::process`：失败时标准库会打印错误并以非 0 退出，
//! 这样这个 bin 仍然不碰进程控制，`world-hydro` 的 `io_free: true` 才站得住。

use world_hydro::HydroError;
use world_hydro::basin::Grid;
use world_hydro::calibration::{self, Origin};
use world_hydro::soil;
use world_hydro::storm::run_design_storm;

fn main() -> Result<(), HydroError> {
    let report = run_design_storm()?;

    println!(
        "流域：{} × {} 格、每格 {} m、合计 {} 格 / {} km²",
        Grid::COLUMNS,
        Grid::ROWS,
        calibration::CELL_SIDE_M,
        Grid::CELLS,
        Grid::area().get() / 1_000_000,
    );
    println!(
        "土壤桶：容量 {} mm、初始 {} mm",
        calibration::SOIL_CAPACITY_UM / 1_000,
        calibration::INITIAL_SOIL_UM / 1_000,
    );
    println!(
        "降雨：{} mm（{} 小时）",
        report.rain_um / 1_000,
        calibration::STORM_DURATION_HOURS
    );
    println!(
        "产流：{} µm = {} mm",
        report.runoff_um,
        report.runoff_um / 1_000
    );
    println!(
        "产流体积：{} mL = {} m³（报表舍入 {} mL）",
        report.runoff_ml, report.runoff_m3, report.rounding_ml
    );
    println!(
        "蒸散：{} µm；深层下渗：{} µm",
        report.et_um, report.deep_percolation_um
    );
    println!(
        "土壤：{} µm → {} µm",
        report.soil_start_um, report.soil_end_um
    );
    println!(
        "6 小时峰值：{} mL/s = {} m³/s",
        report.peak_flow_ml_s,
        report.peak_flow_m3_s_times_million()
    );
    println!(
        "正常水深：{} mm（1500 mm 以上为洪水）",
        report.river_depth_mm()
    );
    println!("水账误差：{} µm（必须为 0）", report.balance_error_um);
    println!(
        "产流系数：{} ppm，来源：{}",
        report.runoff_ppm,
        Origin::Measured
    );
    println!("状态哈希：{:016x}", report.state_hash);
    println!(
        "校准账：实测 {} 条、设计默认 {} 条、本仓选择 {} 条",
        count(Origin::Measured),
        count(Origin::DesignDefault),
        count(Origin::RepositoryChoice),
    );

    // R48：15 档气候的土壤剖面与耕地侵蚀率。这里是「纯函数可复算」的入口——
    // 不读文件、不读参数，同一份代码永远打印同一张表。
    println!();
    println!(
        "土壤与侵蚀（R48；S6-E4 / S7-E4），耕地覆盖度 {} bp：",
        soil::ARABLE_COVER_BP
    );
    println!("  code 质地         年降水mm  K×1e4  肥力bp  侵蚀 0.01t/(ha·yr)  耕地地力bp");
    for code in 0..=14_u8 {
        if let Some(profile) = soil::profile_for_climate(code) {
            println!(
                "  {code:>4} {:<12} {:>8} {:>6} {:>7} {:>18} {:>11}",
                profile.texture.name(),
                profile.annual_precip_mm,
                profile.erodibility_k_x1e4,
                profile.fertility_bp,
                soil::annual_loss_t_per_ha_x100(profile, soil::ARABLE_COVER_BP),
                soil::farming_soil_bp(code),
            );
        }
    }
    Ok(())
}

fn count(origin: Origin) -> usize {
    calibration::CATALOG
        .iter()
        .filter(|note| note.origin == origin)
        .count()
}
