//! `ecoctl`：生态生产者链的独立只读诊断入口（R84）。
//!
//! 这是 `world-sim` 包内的一个 bin，不并进 `worldctl` 的 JSON 命令面：它只调用
//! [`world_sim::ecology_sensitivity`]，不读世界目录、不写文件、不读时钟、不推进 tick。
//! 返回 `Result` 而不是 `std::process::exit`，失败时由标准库打印错误并以非 0 退出；
//! 这样 `world-sim` 的 `io_free` 声明仍站得住（bin 只做 stdout 打印与参数解析）。

use std::error::Error;
use std::fmt;

use world_sim::{
    ECOLOGY_MAX_CAPACITY_G, ECOLOGY_PARAMETERS, EcologySensitivityInput, EcologySensitivityReport,
    EcologySensitivityRow, ecology_sensitivity,
};

fn main() -> Result<(), CliError> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = arguments.first() else {
        print_table(&ecology_sensitivity(EcologySensitivityInput::new()));
        return Ok(());
    };
    match command.as_str() {
        "ecology-sensitivity" => run_ecology_sensitivity(&arguments[1..]),
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => Err(CliError::Usage(format!(
            "未知子命令 `{other}`；可用：ecology-sensitivity、help"
        ))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Table,
    Csv,
}

fn run_ecology_sensitivity(arguments: &[String]) -> Result<(), CliError> {
    let mut input = EcologySensitivityInput::new();
    let mut format = Format::Table;

    let mut index = 0;
    while index < arguments.len() {
        let flag = arguments[index].clone();
        match flag.as_str() {
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            "--food-capacity-g" => {
                input.food_capacity_g = parse_i64(arguments, index + 1, &flag)?;
                index += 2;
            }
            "--output-bp" => {
                input.output_bp = parse_i32(arguments, index + 1, &flag)?;
                index += 2;
            }
            "--maturity-bp" => {
                input.maturity_bp = parse_i32(arguments, index + 1, &flag)?;
                index += 2;
            }
            "--growth-bp" => {
                input.growth_bp = parse_i32(arguments, index + 1, &flag)?;
                index += 2;
            }
            "--standing-crop-g" => {
                input.standing_crop_g = parse_i64(arguments, index + 1, &flag)?;
                index += 2;
            }
            "--delta-bp" => {
                input.delta_bp = parse_i32(arguments, index + 1, &flag)?;
                index += 2;
            }
            "--format" => {
                let value = arguments
                    .get(index + 1)
                    .ok_or_else(|| CliError::Usage(format!("{flag} 需要一个值：table 或 csv")))?;
                format = match value.as_str() {
                    "table" => Format::Table,
                    "csv" => Format::Csv,
                    other => {
                        return Err(CliError::Usage(format!(
                            "未知格式 `{other}`；可用：table、csv"
                        )));
                    }
                };
                index += 2;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "未知选项 `{other}`；用 `ecoctl help` 查看用法"
                )));
            }
        }
    }

    validate(&input)?;
    let report = ecology_sensitivity(input);
    match format {
        Format::Table => print_table(&report),
        Format::Csv => print_csv(&report),
    }
    Ok(())
}

fn validate(input: &EcologySensitivityInput) -> Result<(), CliError> {
    if !(0..=ECOLOGY_MAX_CAPACITY_G).contains(&input.food_capacity_g) {
        return Err(CliError::Usage(format!(
            "--food-capacity-g 必须在 0..={ECOLOGY_MAX_CAPACITY_G} 克内，收到 {}",
            input.food_capacity_g
        )));
    }
    if !(0..=10_000).contains(&input.output_bp) {
        return Err(CliError::Usage(format!(
            "--output-bp 必须在 0..=10000 内，收到 {}",
            input.output_bp
        )));
    }
    if !(0..=10_000).contains(&input.maturity_bp) {
        return Err(CliError::Usage(format!(
            "--maturity-bp 必须在 0..=10000 内，收到 {}",
            input.maturity_bp
        )));
    }
    if !(0..=10_000).contains(&input.growth_bp) {
        return Err(CliError::Usage(format!(
            "--growth-bp 必须在 0..=10000 内，收到 {}",
            input.growth_bp
        )));
    }
    if !(0..=ECOLOGY_MAX_CAPACITY_G).contains(&input.standing_crop_g) {
        return Err(CliError::Usage(format!(
            "--standing-crop-g 必须在 0..={ECOLOGY_MAX_CAPACITY_G} 克内，收到 {}",
            input.standing_crop_g
        )));
    }
    if !(0..=10_000).contains(&input.delta_bp) {
        return Err(CliError::Usage(format!(
            "--delta-bp 必须在 0..=10000 内，收到 {}",
            input.delta_bp
        )));
    }
    Ok(())
}

fn parse_i64(arguments: &[String], index: usize, flag: &str) -> Result<i64, CliError> {
    let raw = arguments
        .get(index)
        .ok_or_else(|| CliError::Usage(format!("{flag} 需要一个整数")))?;
    raw.parse::<i64>()
        .map_err(|_| CliError::Usage(format!("{flag} 需要整数，收到 `{raw}`")))
}

fn parse_i32(arguments: &[String], index: usize, flag: &str) -> Result<i32, CliError> {
    let raw = arguments
        .get(index)
        .ok_or_else(|| CliError::Usage(format!("{flag} 需要一个整数")))?;
    raw.parse::<i32>()
        .map_err(|_| CliError::Usage(format!("{flag} 需要整数，收到 `{raw}`")))
}

fn print_table(report: &EcologySensitivityReport) {
    println!(
        "生态生产者链敏感度（R84；OAT ±{} bp；E15 仍 D1）：",
        report.delta_bp
    );
    println!(
        "  基准：food_capacity={} g，output={} bp，maturity={} bp，growth={} bp，standing_crop={} g",
        report.base_food_capacity_g,
        report.base_output_bp,
        report.base_maturity_bp,
        report.base_growth_bp,
        report.base_standing_crop_g
    );
    println!(
        "  基准读数：capacity={} g，growth={} g/日",
        report.base_capacity_g, report.base_growth_g
    );
    println!(
        "  {:<16} {:>10} {:>10} {:>10} {:>10} {:>10} {:>12} {:>10} {:>10} {:>11}",
        "parameter",
        "base",
        "low",
        "high",
        "low_cap",
        "high_cap",
        "E_capacity",
        "low_grow",
        "high_grow",
        "E_growth"
    );

    let mut rows: Vec<&EcologySensitivityRow> = report.rows.iter().collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.growth_elasticity_bp.unwrap_or(i32::MIN)));
    for row in rows {
        println!(
            "  {:<16} {:>10} {:>10} {:>10} {:>10} {:>10} {:>12} {:>10} {:>10} {:>11}",
            row.parameter,
            row.base_value,
            row.low_value,
            row.high_value,
            row.low_capacity_g,
            row.high_capacity_g,
            format_elasticity(row.capacity_elasticity_bp),
            row.low_growth_g,
            row.high_growth_g,
            format_elasticity(row.growth_elasticity_bp)
        );
    }
    println!();
    println!("  参数顺序固定：{}", ECOLOGY_PARAMETERS.join("、"));
    println!("  弹性是局部 OAT 系数，不是误差、置信区间或完整生态链。");
}

fn print_csv(report: &EcologySensitivityReport) {
    println!(
        "food_capacity_g,output_bp,maturity_bp,growth_bp,standing_crop_g,delta_bp,base_capacity_g,base_growth_g,parameter,base_value,low_value,high_value,low_capacity_g,high_capacity_g,capacity_elasticity_bp,low_growth_g,high_growth_g,growth_elasticity_bp"
    );
    for row in &report.rows {
        println!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            report.base_food_capacity_g,
            report.base_output_bp,
            report.base_maturity_bp,
            report.base_growth_bp,
            report.base_standing_crop_g,
            report.delta_bp,
            report.base_capacity_g,
            report.base_growth_g,
            row.parameter,
            row.base_value,
            row.low_value,
            row.high_value,
            row.low_capacity_g,
            row.high_capacity_g,
            format_csv_elasticity(row.capacity_elasticity_bp),
            row.low_growth_g,
            row.high_growth_g,
            format_csv_elasticity(row.growth_elasticity_bp)
        );
    }
}

fn format_elasticity(value: Option<i32>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

fn format_csv_elasticity(value: Option<i32>) -> String {
    value.map_or_else(String::new, |value| value.to_string())
}

fn print_help() {
    println!("ecoctl — 生态生产者链的独立只读诊断入口（R84）");
    println!();
    println!("用法：");
    println!("  ecoctl                                         打印默认生态生产者表");
    println!("  ecoctl ecology-sensitivity [选项]              对生产者链做 OAT 扫描");
    println!("  ecoctl help | --help | -h                      打印本页");
    println!();
    println!("ecology-sensitivity 选项：");
    println!("  --food-capacity-g N      区域食物承载力，默认 500");
    println!("  --output-bp BP          退化修正，默认 10000");
    println!("  --maturity-bp BP        演替成熟度，默认 10000");
    println!("  --growth-bp BP          生产者日增长率，默认 2000");
    println!("  --standing-crop-g N     现有生产者生物量，默认 500");
    println!("  --delta-bp BP           扰动幅度，默认 1000");
    println!("  --format table|csv      默认 table");
    println!();
    println!("只读分析：不读世界目录、不写文件、不推进 tick；E15 仍 D1。");
}

/// CLI 错误：用法错误与可打印消息。
#[derive(Debug)]
enum CliError {
    Usage(String),
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) => write!(formatter, "{message}"),
        }
    }
}

impl Error for CliError {}
