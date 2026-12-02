//! `worldctl hydro` 口径的可运行入口：打印一场设计暴雨的全部读数。
//!
//! 这是一个**独立**的 bin，没有并进 `worldctl` 主命令面：R3 不改 `tools/dev/worldctl`
//! 下的任何文件（那不在本批边界内），而验收要求「有一个可运行入口」。
//! 它只依赖 `world-hydro`，不碰世界状态、不写文件、不读时钟。
//!
//! R82 增加 `sensitivity` 子命令：对土壤侵蚀链做 one-at-a-time 敏感度扫描。
//! 无参调用仍打印 R3 的设计暴雨与 R48 的土壤表，逐行不变。
//!
//! 返回 `Result` 而不是自己调 `std::process`：失败时标准库会打印错误并以非 0 退出，
//! 这样这个 bin 仍然不碰进程控制，`world-hydro` 的 `io_free: true` 才站得住。

use std::fmt;

use world_hydro::HydroError;
use world_hydro::basin::Grid;
use world_hydro::calibration::{self, Origin};
use world_hydro::sensitivity::{
    ErosionSensitivityInput, ErosionSensitivityReport, ErosionSensitivityRow,
    HydrologySensitivityInput, HydrologySensitivityReport, HydrologySensitivityRow,
    erosion_sensitivity, hydrology_sensitivity,
};
use world_hydro::soil;
use world_hydro::storm::run_design_storm;

fn main() -> Result<(), CliError> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = arguments.first() else {
        return run_default();
    };
    match command.as_str() {
        "sensitivity" => run_sensitivity(&arguments[1..]),
        "hydrology-sensitivity" => run_hydrology_sensitivity(&arguments[1..]),
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => Err(CliError::Usage(format!(
            "未知子命令 `{other}`；可用：sensitivity、hydrology-sensitivity、help"
        ))),
    }
}

fn run_default() -> Result<(), CliError> {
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

fn print_help() {
    println!("hydroctl — 10 km² 水文核心的独立入口");
    println!();
    println!("用法：");
    println!("  hydroctl                         打印设计暴雨与 15 档土壤表");
    println!("  hydroctl sensitivity [选项]      土壤侵蚀链 OAT 敏感度");
    println!("  hydroctl hydrology-sensitivity [选项]  水文链 OAT 敏感度");
    println!("  hydroctl help                    本帮助");
    println!();
    println!("sensitivity 选项：");
    println!("  --climate CODE          气候码 0…14；省略时汇总 15 档");
    println!("  --slope-bp BP           坡度，默认 300（3.00%）");
    println!("  --cover-bp BP           覆盖度，默认 8000（耕地）");
    println!("  --practice generic|contour  措施，默认 generic");
    println!("  --improved-bp BP        改良强度，默认 0，仅 contour 有意义");
    println!("  --topsoil-mm-x100 N     表土厚度，默认 30000（300.00 mm）");
    println!("  --delta-bp BP           扰动幅度，默认 1000（±10%）");
    println!("  --format table|csv      输出格式，默认 table");
    println!();
    println!("hydrology-sensitivity 选项：");
    println!("  --rain-um N             日降雨，默认 80000（80 mm）");
    println!("  --coefficient-ppm N     产流系数，默认 735000（0.735）");
    println!("  --capacity-um N         土壤容量，默认 150000（150 mm）");
    println!("  --initial-um N          前期含水量，默认 60000（60 mm）");
    println!("  --et-um N               蒸散目标，默认 5000（5 mm）");
    println!("  --delta-bp BP           扰动幅度，默认 1000（±10%）");
    println!("  --format table|csv      输出格式，默认 table");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Table,
    Csv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SensitivityArgs {
    climate_code: Option<u8>,
    slope_bp: i32,
    cover_bp: i32,
    practice_code: u8,
    improved_bp: i32,
    topsoil_mm_x100: i32,
    delta_bp: i32,
    format: OutputFormat,
}

impl Default for SensitivityArgs {
    fn default() -> Self {
        Self {
            climate_code: None,
            slope_bp: 300,
            cover_bp: soil::ARABLE_COVER_BP,
            practice_code: soil::PRACTICE_GENERIC_CODE,
            improved_bp: 0,
            topsoil_mm_x100: soil::INITIAL_TOPSOIL_MM_X100,
            delta_bp: 1_000,
            format: OutputFormat::Table,
        }
    }
}

fn run_sensitivity(arguments: &[String]) -> Result<(), CliError> {
    if arguments
        .iter()
        .any(|argument| matches!(argument.as_str(), "--help" | "-h" | "help"))
    {
        print_help();
        return Ok(());
    }
    let args = parse_sensitivity_args(arguments)?;
    match args.format {
        OutputFormat::Table => print_sensitivity_table(&args),
        OutputFormat::Csv => print_sensitivity_csv(&args),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HydrologyArgs {
    rain_um: i64,
    coefficient_ppm: i64,
    capacity_um: i64,
    initial_um: i64,
    et_um: i64,
    delta_bp: i32,
    format: OutputFormat,
}

impl Default for HydrologyArgs {
    fn default() -> Self {
        let input = HydrologySensitivityInput::new();
        Self {
            rain_um: input.rain_um,
            coefficient_ppm: input.coefficient_ppm,
            capacity_um: input.capacity_um,
            initial_um: input.initial_um,
            et_um: input.et_um,
            delta_bp: input.delta_bp,
            format: OutputFormat::Table,
        }
    }
}

fn run_hydrology_sensitivity(arguments: &[String]) -> Result<(), CliError> {
    if arguments
        .iter()
        .any(|argument| matches!(argument.as_str(), "--help" | "-h" | "help"))
    {
        print_help();
        return Ok(());
    }
    let args = parse_hydrology_args(arguments)?;
    let report = hydrology_sensitivity(HydrologySensitivityInput {
        rain_um: args.rain_um,
        coefficient_ppm: args.coefficient_ppm,
        capacity_um: args.capacity_um,
        initial_um: args.initial_um,
        et_um: args.et_um,
        delta_bp: args.delta_bp,
    })
    .ok_or_else(|| {
        CliError::Usage(format!(
            "--initial-um 与 --capacity-um 的组合过湿：要求 initial × 11 ≤ capacity × 9，收到 initial={} / capacity={}",
            args.initial_um, args.capacity_um
        ))
    })?;
    match args.format {
        OutputFormat::Table => print_hydrology_table(&report),
        OutputFormat::Csv => print_hydrology_csv(&report),
    }
    Ok(())
}

fn parse_hydrology_args(arguments: &[String]) -> Result<HydrologyArgs, CliError> {
    let mut parsed = HydrologyArgs::default();
    let mut index = 0;
    while index < arguments.len() {
        let option = arguments[index].as_str();
        match option {
            "--rain-um" => {
                let value = next_value(arguments, index, option)?;
                parsed.rain_um = parse_range_i64(&value, option, 0, 1_000_000)?;
                index += 2;
            }
            "--coefficient-ppm" => {
                let value = next_value(arguments, index, option)?;
                parsed.coefficient_ppm = parse_range_i64(&value, option, 0, 1_000_000)?;
                index += 2;
            }
            "--capacity-um" => {
                let value = next_value(arguments, index, option)?;
                parsed.capacity_um = parse_range_i64(&value, option, 1, 1_000_000)?;
                index += 2;
            }
            "--initial-um" => {
                let value = next_value(arguments, index, option)?;
                parsed.initial_um = parse_range_i64(&value, option, 0, 1_000_000)?;
                index += 2;
            }
            "--et-um" => {
                let value = next_value(arguments, index, option)?;
                parsed.et_um = parse_range_i64(&value, option, 0, 1_000_000)?;
                index += 2;
            }
            "--delta-bp" => {
                let value = next_value(arguments, index, option)?;
                parsed.delta_bp = parse_range_i32(&value, option, 0, 10_000)?;
                index += 2;
            }
            "--format" => {
                let value = next_value(arguments, index, option)?;
                parsed.format = match value.as_str() {
                    "table" => OutputFormat::Table,
                    "csv" => OutputFormat::Csv,
                    other => {
                        return Err(CliError::Usage(format!(
                            "--format 只接受 table/csv，收到 `{other}`"
                        )));
                    }
                };
                index += 2;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "未知 hydrology-sensitivity 选项 `{other}`；用 `hydroctl help` 看用法"
                )));
            }
        }
    }
    Ok(parsed)
}

fn parse_range_i64(value: &str, option: &str, low: i64, high: i64) -> Result<i64, CliError> {
    let parsed = parse_integer::<i64>(value, option)?;
    if !(low..=high).contains(&parsed) {
        return Err(CliError::Usage(format!(
            "{option} 必须在 {low}…{high}，收到 {parsed}"
        )));
    }
    Ok(parsed)
}

fn print_hydrology_table(report: &HydrologySensitivityReport) {
    println!(
        "水文链敏感度（R83；OAT ±{} bp，1,000 格均匀日账）：",
        report.delta_bp
    );
    println!(
        "  基准：rain={} µm（{} mm），coefficient={} ppm，capacity={} µm，initial={} µm，et={} µm",
        report.rain_um,
        report.rain_um / 1_000,
        report.coefficient_ppm,
        report.capacity_um,
        report.initial_um,
        report.et_um,
    );
    println!(
        "  基准读数：runoff={} µm = {} mL = {} m³，soil_end={} µm，deep={} µm",
        report.base_runoff_um,
        report.base_runoff_ml,
        report.base_runoff_ml / 1_000_000,
        report.base_soil_end_um,
        report.base_deep_percolation_um,
    );
    println!(
        "  parameter  base      low       high      low_runoff_ml high_runoff_ml E_runoff_bp low_soil_end high_soil_end E_soil_bp"
    );
    for row in sorted_hydrology_rows(report) {
        println!(
            "  {:<10} {:>9} {:>9} {:>9} {:>13} {:>13} {:>11} {:>11} {:>12} {:>9}",
            row.parameter,
            row.base_value,
            row.low_value,
            row.high_value,
            row.low_runoff_ml,
            row.high_runoff_ml,
            format_i32_option(row.runoff_elasticity_bp),
            row.low_soil_end_um,
            row.high_soil_end_um,
            format_i32_option(row.soil_end_elasticity_bp),
        );
    }
}

fn print_hydrology_csv(report: &HydrologySensitivityReport) {
    println!(
        "rain_um,coefficient_ppm,capacity_um,initial_um,et_um,delta_bp,base_runoff_um,base_runoff_ml,base_soil_end_um,base_deep_percolation_um,parameter,base_value,low_value,high_value,low_runoff_ml,high_runoff_ml,runoff_elasticity_bp,low_soil_end_um,high_soil_end_um,soil_end_elasticity_bp"
    );
    for row in &report.rows {
        println!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            report.rain_um,
            report.coefficient_ppm,
            report.capacity_um,
            report.initial_um,
            report.et_um,
            report.delta_bp,
            report.base_runoff_um,
            report.base_runoff_ml,
            report.base_soil_end_um,
            report.base_deep_percolation_um,
            row.parameter,
            row.base_value,
            row.low_value,
            row.high_value,
            row.low_runoff_ml,
            row.high_runoff_ml,
            format_i32_csv(row.runoff_elasticity_bp),
            row.low_soil_end_um,
            row.high_soil_end_um,
            format_i32_csv(row.soil_end_elasticity_bp),
        );
    }
}

fn sorted_hydrology_rows(report: &HydrologySensitivityReport) -> Vec<&HydrologySensitivityRow> {
    let mut rows: Vec<&HydrologySensitivityRow> = report.rows.iter().collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.runoff_elasticity_bp.map_or(0, i32::abs)));
    rows
}

fn parse_sensitivity_args(arguments: &[String]) -> Result<SensitivityArgs, CliError> {
    let mut parsed = SensitivityArgs::default();
    let mut index = 0;
    while index < arguments.len() {
        let option = arguments[index].as_str();
        match option {
            "--climate" => {
                let value = next_value(arguments, index, option)?;
                let code = parse_integer::<u8>(&value, option)?;
                if code > 14 {
                    return Err(CliError::Usage(format!(
                        "--climate 必须在 0…14，收到 {code}"
                    )));
                }
                parsed.climate_code = Some(code);
                index += 2;
            }
            "--slope-bp" => {
                let value = next_value(arguments, index, option)?;
                parsed.slope_bp = parse_range_i32(&value, option, 0, 10_000)?;
                index += 2;
            }
            "--cover-bp" => {
                let value = next_value(arguments, index, option)?;
                parsed.cover_bp = parse_range_i32(&value, option, 0, 10_000)?;
                index += 2;
            }
            "--practice" => {
                let value = next_value(arguments, index, option)?;
                parsed.practice_code = match value.as_str() {
                    "generic" => soil::PRACTICE_GENERIC_CODE,
                    "contour" => soil::PRACTICE_CONTOUR_CODE,
                    other => {
                        return Err(CliError::Usage(format!(
                            "--practice 只接受 generic/contour，收到 `{other}`"
                        )));
                    }
                };
                index += 2;
            }
            "--improved-bp" => {
                let value = next_value(arguments, index, option)?;
                parsed.improved_bp = parse_range_i32(&value, option, 0, 10_000)?;
                index += 2;
            }
            "--topsoil-mm-x100" => {
                let value = next_value(arguments, index, option)?;
                parsed.topsoil_mm_x100 =
                    parse_range_i32(&value, option, 0, soil::MAX_TOPSOIL_MM_X100)?;
                index += 2;
            }
            "--delta-bp" => {
                let value = next_value(arguments, index, option)?;
                parsed.delta_bp = parse_range_i32(&value, option, 0, 10_000)?;
                index += 2;
            }
            "--format" => {
                let value = next_value(arguments, index, option)?;
                parsed.format = match value.as_str() {
                    "table" => OutputFormat::Table,
                    "csv" => OutputFormat::Csv,
                    other => {
                        return Err(CliError::Usage(format!(
                            "--format 只接受 table/csv，收到 `{other}`"
                        )));
                    }
                };
                index += 2;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "未知 sensitivity 选项 `{other}`；用 `hydroctl help` 看用法"
                )));
            }
        }
    }
    Ok(parsed)
}

fn next_value(arguments: &[String], index: usize, option: &str) -> Result<String, CliError> {
    arguments
        .get(index + 1)
        .cloned()
        .ok_or_else(|| CliError::Usage(format!("{option} 缺少取值")))
}

fn parse_integer<T>(value: &str, option: &str) -> Result<T, CliError>
where
    T: std::str::FromStr,
{
    value
        .parse::<T>()
        .map_err(|_| CliError::Usage(format!("{option} 需要一个整数，收到 `{value}`")))
}

fn parse_range_i32(value: &str, option: &str, low: i32, high: i32) -> Result<i32, CliError> {
    let parsed = parse_integer::<i32>(value, option)?;
    if !(low..=high).contains(&parsed) {
        return Err(CliError::Usage(format!(
            "{option} 必须在 {low}…{high}，收到 {parsed}"
        )));
    }
    Ok(parsed)
}

fn print_sensitivity_table(args: &SensitivityArgs) -> Result<(), CliError> {
    match args.climate_code {
        Some(code) => {
            let report = report_for(code, args)?;
            print_detail_table(&report);
        }
        None => {
            print_summary_header(args);
            for code in 0..=14_u8 {
                let report = report_for(code, args)?;
                print_summary_row(&report);
            }
        }
    }
    Ok(())
}

fn print_summary_header(args: &SensitivityArgs) {
    println!(
        "土壤侵蚀敏感度（R82；OAT ±{} bp，坡度 {} bp，覆盖 {} bp，措施 {}，改良 {} bp，表土 {}）：",
        args.delta_bp,
        args.slope_bp,
        args.cover_bp,
        practice_name(args.practice_code),
        args.improved_bp,
        args.topsoil_mm_x100
    );
    println!(
        "  code 质地          P_bp  loss_0.01t/ha  fertile_bp farming_bp  年损失0.01mm 到200mm 到50mm 最敏感 弹性bp"
    );
}

fn print_summary_row(report: &ErosionSensitivityReport) {
    let texture = soil::profile_for_climate(report.climate_code)
        .map(|profile| profile.texture.name())
        .unwrap_or("unknown");
    let (top_name, top_elasticity) = top_elasticity(report);
    println!(
        "  {:>4} {:<12} {:>5} {:>13} {:>10} {:>10} {:>12} {:>6} {:>6} {:<7} {:>7}",
        report.climate_code,
        texture,
        report.practice_bp,
        report.base_loss_x100,
        report.base_fertility_bp,
        report.base_farming_soil_bp,
        report.annual_topsoil_loss_mm_x100,
        format_i64_option(report.years_to_shallow),
        format_i64_option(report.years_to_minimum),
        top_name,
        format_i32_option(top_elasticity),
    );
}

fn print_detail_table(report: &ErosionSensitivityReport) {
    let texture = soil::profile_for_climate(report.climate_code)
        .map(|profile| profile.texture.name())
        .unwrap_or("unknown");
    println!(
        "土壤侵蚀敏感度明细（climate {} / {}，坡度 {} bp，覆盖 {} bp，措施 {}，改良 {} bp，P {} bp，表土 {}，±{} bp）：",
        report.climate_code,
        texture,
        report.slope_bp,
        report.cover_bp,
        practice_name(report.practice_code),
        report.improved_bp,
        report.practice_bp,
        report.topsoil_mm_x100,
        report.delta_bp
    );
    println!(
        "  基准：loss={} (0.01 t/ha·yr)，fertility={} bp，farming={} bp，年损失={} (0.01 mm)，到200mm={}，到50mm={}",
        report.base_loss_x100,
        report.base_fertility_bp,
        report.base_farming_soil_bp,
        report.annual_topsoil_loss_mm_x100,
        format_i64_option(report.years_to_shallow),
        format_i64_option(report.years_to_minimum),
    );
    println!(
        "  parameter  base      low       high      low_loss high_loss E_bp   low_fert high_fert FertE_bp"
    );
    for row in sorted_rows(report) {
        println!(
            "  {:<9} {:>9} {:>9} {:>9} {:>8} {:>9} {:>6} {:>8} {:>9} {:>8}",
            row.parameter,
            row.base_value,
            row.low_value,
            row.high_value,
            row.low_loss_x100,
            row.high_loss_x100,
            format_i32_option(row.loss_elasticity_bp),
            row.low_fertility_bp,
            row.high_fertility_bp,
            format_i32_option(row.fertility_elasticity_bp),
        );
    }
}

fn print_sensitivity_csv(args: &SensitivityArgs) -> Result<(), CliError> {
    println!(
        "climate_code,texture,slope_bp,cover_bp,practice_code,practice,improved_bp,practice_bp,topsoil_mm_x100,delta_bp,profile_fertility_bp,base_loss_x100,base_fertility_bp,base_farming_soil_bp,annual_topsoil_loss_mm_x100,years_to_shallow,years_to_minimum,parameter,base_value,low_value,high_value,low_loss_x100,high_loss_x100,loss_elasticity_bp,low_fertility_bp,high_fertility_bp,fertility_elasticity_bp"
    );
    let codes: Vec<u8> = match args.climate_code {
        Some(code) => vec![code],
        None => (0..=14_u8).collect(),
    };
    for code in codes {
        let report = report_for(code, args)?;
        let profile = soil::profile_for_climate(code)
            .ok_or_else(|| CliError::Usage(format!("气候码 {code} 没有土壤剖面")))?;
        for row in &report.rows {
            println!(
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                report.climate_code,
                profile.texture.name(),
                report.slope_bp,
                report.cover_bp,
                report.practice_code,
                practice_name(report.practice_code),
                report.improved_bp,
                report.practice_bp,
                report.topsoil_mm_x100,
                report.delta_bp,
                profile.fertility_bp,
                report.base_loss_x100,
                report.base_fertility_bp,
                report.base_farming_soil_bp,
                report.annual_topsoil_loss_mm_x100,
                format_i64_csv(report.years_to_shallow),
                format_i64_csv(report.years_to_minimum),
                row.parameter,
                row.base_value,
                row.low_value,
                row.high_value,
                row.low_loss_x100,
                row.high_loss_x100,
                format_i32_csv(row.loss_elasticity_bp),
                row.low_fertility_bp,
                row.high_fertility_bp,
                format_i32_csv(row.fertility_elasticity_bp),
            );
        }
    }
    Ok(())
}

fn report_for(code: u8, args: &SensitivityArgs) -> Result<ErosionSensitivityReport, CliError> {
    let input = ErosionSensitivityInput {
        climate_code: code,
        slope_bp: args.slope_bp,
        cover_bp: args.cover_bp,
        practice_code: args.practice_code,
        improved_bp: args.improved_bp,
        topsoil_mm_x100: args.topsoil_mm_x100,
        delta_bp: args.delta_bp,
    };
    erosion_sensitivity(input).ok_or_else(|| CliError::Usage(format!("气候码 {code} 没有土壤剖面")))
}

fn sorted_rows(report: &ErosionSensitivityReport) -> Vec<&ErosionSensitivityRow> {
    let mut rows: Vec<&ErosionSensitivityRow> = report.rows.iter().collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.loss_elasticity_bp.map_or(0, i32::abs)));
    rows
}

fn top_elasticity(report: &ErosionSensitivityReport) -> (&'static str, Option<i32>) {
    let mut best = ("-", 0_i32);
    for row in &report.rows {
        let value = row.loss_elasticity_bp.map_or(0, i32::abs);
        if value > best.1 {
            best = (row.parameter, value);
        }
    }
    if best.0 == "-" {
        ("-", None)
    } else {
        let signed = report
            .rows
            .iter()
            .find(|row| row.parameter == best.0)
            .and_then(|row| row.loss_elasticity_bp);
        (best.0, signed)
    }
}

fn practice_name(code: u8) -> &'static str {
    if code == soil::PRACTICE_CONTOUR_CODE {
        "contour"
    } else {
        "generic"
    }
}

fn format_i32_option(value: Option<i32>) -> String {
    value.map_or_else(|| String::from("-"), |value| value.to_string())
}

fn format_i64_option(value: Option<i64>) -> String {
    value.map_or_else(|| String::from("-"), |value| value.to_string())
}

fn format_i32_csv(value: Option<i32>) -> String {
    value.map_or_else(String::new, |value| value.to_string())
}

fn format_i64_csv(value: Option<i64>) -> String {
    value.map_or_else(String::new, |value| value.to_string())
}

enum CliError {
    Hydro(HydroError),
    Usage(String),
}

impl fmt::Debug for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hydro(error) => write!(formatter, "{error}"),
            Self::Usage(message) => write!(formatter, "{message}"),
        }
    }
}

impl std::error::Error for CliError {}

impl From<HydroError> for CliError {
    fn from(error: HydroError) -> Self {
        Self::Hydro(error)
    }
}
