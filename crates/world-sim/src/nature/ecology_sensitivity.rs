//! 生态生产者链的敏感度扫描（R84；设计格 `S6-E15` / `S7-E15`）。
//!
//! 这条链只覆盖 R48/R49 的**生产者**日账：
//!
//! ```text
//! food_capacity -> base_capacity -> 退化修正 -> 演替系数 -> capacity
//! capacity, standing_crop, growth_bp -> growth
//! ```
//!
//! 它不是完整生态链：消费者、捕食、繁殖、三龄级老化、灾害与物种分化都不在这里。
//! 所有计算都是整数，基准输出与 [`super::ecology`] 的真实函数逐位一致；OAT 引擎
//! 复用 [`world_hydro::sensitivity`]，不另写一份扰动/弹性公式。
//!
//! # 这不是 D2/D3
//!
//! OAT 是基准点附近的局部弹性，不是全局方差分解、参数先验或置信区间。
//! `S6-E15` / `S7-E15` 仍是 D1；`S6-E5` / `S7-E5` 的 D2 状态也不因本模块改变。

use world_domain::Grams;
use world_hydro::sensitivity::{Parameter, SensitivityRow, one_at_a_time_bounded};

use super::FULL_SCALE_BP;
use super::ecology::{
    CARRYING_CAPACITY_PER_CAPACITY_GRAM, GROWTH_PER_DAY_BP, growth_grams, succession_coefficient_bp,
};
use super::geography::scale_grams;

/// 食物承载力/现有生物量的最大可扫描值（克）。十亿克 = 一千吨，远大于默认区域；
/// 上界只用于防止 CLI 输入把扰动推到 `i64` 饱和区。
pub const ECOLOGY_MAX_CAPACITY_G: i64 = 1_000_000_000;

/// 生态生产者链的五个参数名，顺序固定。
pub const ECOLOGY_PARAMETERS: [&str; 5] = [
    "food_capacity",
    "output",
    "maturity",
    "growth",
    "standing_crop",
];

/// 生产者链的敏感度输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EcologySensitivityInput {
    /// 区域食物承载力，克。
    pub food_capacity_g: i64,
    /// 环境退化修正，基点（`10,000` = 未退化）。
    pub output_bp: i32,
    /// 演替成熟度，基点（`10,000` = 顶极）。
    pub maturity_bp: i32,
    /// 生产者日增长率，基点。
    pub growth_bp: i32,
    /// 现有生产者生物量，克。
    pub standing_crop_g: i64,
    /// 扰动幅度，基点（`1,000` = ±10%）。
    pub delta_bp: i32,
}

impl EcologySensitivityInput {
    /// R48/R49 默认生产者点：500 克食物承载力、未退化、顶极、2,000 bp/日、500 克现存量。
    #[must_use]
    pub fn new() -> Self {
        Self {
            food_capacity_g: 500,
            output_bp: FULL_SCALE_BP,
            maturity_bp: FULL_SCALE_BP,
            growth_bp: GROWTH_PER_DAY_BP,
            standing_crop_g: 500,
            delta_bp: 1_000,
        }
    }
}

impl Default for EcologySensitivityInput {
    fn default() -> Self {
        Self::new()
    }
}

/// 一个参数的扫描结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EcologySensitivityRow {
    /// 参数名，见 [`ECOLOGY_PARAMETERS`]。
    pub parameter: &'static str,
    /// 基准值（已夹到安全范围）。
    pub base_value: i64,
    /// 低扰动值。
    pub low_value: i64,
    /// 高扰动值。
    pub high_value: i64,
    /// 低扰动下的区域生产者承载能力，克。
    pub low_capacity_g: i64,
    /// 高扰动下的区域生产者承载能力，克。
    pub high_capacity_g: i64,
    /// 承载能力的弹性系数，基点；无法定义时 `None`。
    pub capacity_elasticity_bp: Option<i32>,
    /// 低扰动下的当日生产者增长量，克。
    pub low_growth_g: i64,
    /// 高扰动下的当日生产者增长量，克。
    pub high_growth_g: i64,
    /// 当日增长量的弹性系数，基点；无法定义时 `None`。
    pub growth_elasticity_bp: Option<i32>,
}

/// 生产者链的敏感度报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EcologySensitivityReport {
    /// 基准食物承载力，克。
    pub base_food_capacity_g: i64,
    /// 基准退化修正，基点。
    pub base_output_bp: i32,
    /// 基准演替成熟度，基点。
    pub base_maturity_bp: i32,
    /// 基准日增长率，基点。
    pub base_growth_bp: i32,
    /// 基准现有生产者生物量，克。
    pub base_standing_crop_g: i64,
    /// 基准区域生产者承载能力，克。
    pub base_capacity_g: i64,
    /// 基准当日生产者增长量，克。
    pub base_growth_g: i64,
    /// 扰动幅度，基点。
    pub delta_bp: i32,
    /// 按 [`ECOLOGY_PARAMETERS`] 顺序排列的五行。
    pub rows: Vec<EcologySensitivityRow>,
}

/// 对生产者链做对称 OAT 扫描。
///
/// 输入先夹到安全范围；`food_capacity_g` 或 `capacity_g` 为 0 是合法边界，报告给出
/// 全 0 输出与全 `None` 弹性。`maturity=10,000` / `output=10,000` 的高扰动会被上界
/// 夹住，由 [`one_at_a_time_bounded`] 用单边弹性处理。
#[must_use]
pub fn ecology_sensitivity(input: EcologySensitivityInput) -> EcologySensitivityReport {
    let food_capacity_g = input.food_capacity_g.clamp(0, ECOLOGY_MAX_CAPACITY_G);
    let output_bp = input.output_bp.clamp(0, FULL_SCALE_BP);
    let maturity_bp = input.maturity_bp.clamp(0, FULL_SCALE_BP);
    let growth_bp = input.growth_bp.clamp(0, FULL_SCALE_BP);
    let standing_crop_g = input.standing_crop_g.clamp(0, ECOLOGY_MAX_CAPACITY_G);
    let delta_bp = input.delta_bp.clamp(0, FULL_SCALE_BP);

    let parameters = [
        Parameter {
            name: ECOLOGY_PARAMETERS[0],
            value: food_capacity_g,
        },
        Parameter {
            name: ECOLOGY_PARAMETERS[1],
            value: i64::from(output_bp),
        },
        Parameter {
            name: ECOLOGY_PARAMETERS[2],
            value: i64::from(maturity_bp),
        },
        Parameter {
            name: ECOLOGY_PARAMETERS[3],
            value: i64::from(growth_bp),
        },
        Parameter {
            name: ECOLOGY_PARAMETERS[4],
            value: standing_crop_g,
        },
    ];
    let bounds = [
        (0, ECOLOGY_MAX_CAPACITY_G),
        (0, i64::from(FULL_SCALE_BP)),
        (0, i64::from(FULL_SCALE_BP)),
        (0, i64::from(FULL_SCALE_BP)),
        (0, ECOLOGY_MAX_CAPACITY_G),
    ];

    let capacity_report = one_at_a_time_bounded(&parameters, &bounds, delta_bp, capacity_of);
    let growth_report = one_at_a_time_bounded(&parameters, &bounds, delta_bp, growth_of);

    let rows = capacity_report
        .rows
        .iter()
        .zip(growth_report.rows.iter())
        .map(|(capacity, growth)| join_rows(capacity, growth))
        .collect();

    EcologySensitivityReport {
        base_food_capacity_g: food_capacity_g,
        base_output_bp: output_bp,
        base_maturity_bp: maturity_bp,
        base_growth_bp: growth_bp,
        base_standing_crop_g: standing_crop_g,
        base_capacity_g: capacity_report.base_output,
        base_growth_g: growth_report.base_output,
        delta_bp,
        rows,
    }
}

fn capacity_of(values: &[i64]) -> i64 {
    let base_capacity = values[0].saturating_mul(CARRYING_CAPACITY_PER_CAPACITY_GRAM);
    let after_output = scale_grams(
        Grams::new(base_capacity),
        values[1],
        i64::from(FULL_SCALE_BP),
    );
    scale_grams(
        after_output,
        i64::from(succession_coefficient_bp(values[2] as i32)),
        i64::from(FULL_SCALE_BP),
    )
    .get()
}

fn growth_of(values: &[i64]) -> i64 {
    let capacity = Grams::new(capacity_of(values));
    growth_grams(Grams::new(values[4]), capacity, values[3] as i32).get()
}

fn join_rows(capacity: &SensitivityRow, growth: &SensitivityRow) -> EcologySensitivityRow {
    debug_assert_eq!(capacity.name, growth.name);
    EcologySensitivityRow {
        parameter: capacity.name,
        base_value: capacity.base_value,
        low_value: capacity.low_value,
        high_value: capacity.high_value,
        low_capacity_g: capacity.low_output,
        high_capacity_g: capacity.high_output,
        capacity_elasticity_bp: capacity.elasticity_bp,
        low_growth_g: growth.low_output,
        high_growth_g: growth.high_output,
        growth_elasticity_bp: growth.elasticity_bp,
    }
}

/// 便于 CLI/测试按名字取行。
#[must_use]
pub fn row_named<'a>(
    report: &'a EcologySensitivityReport,
    parameter: &str,
) -> Option<&'a EcologySensitivityRow> {
    report.rows.iter().find(|row| row.parameter == parameter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nature::ecology;
    use crate::state::{Region, Succession, WorldState};
    use world_domain::{EntityId, EntityKind};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state_with_region(food_capacity_g: i64, maturity_bp: i32) -> (WorldState, EntityId) {
        let mut state = WorldState::default();
        let region = id(EntityKind::Region, 1);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "region-1".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(food_capacity_g),
                x: 0,
                y: 0,
            },
        );
        state
            .ecology
            .succession
            .insert(region, Succession { maturity_bp });
        (state, region)
    }

    fn report_at(
        food_capacity_g: i64,
        output_bp: i32,
        maturity_bp: i32,
        growth_bp: i32,
        standing_crop_g: i64,
    ) -> EcologySensitivityReport {
        ecology_sensitivity(EcologySensitivityInput {
            food_capacity_g,
            output_bp,
            maturity_bp,
            growth_bp,
            standing_crop_g,
            delta_bp: 1_000,
        })
    }

    fn row<'a>(report: &'a EcologySensitivityReport, name: &str) -> &'a EcologySensitivityRow {
        row_named(report, name).expect("row")
    }

    #[test]
    fn the_default_point_matches_the_real_ecology_functions() {
        let report = ecology_sensitivity(EcologySensitivityInput::new());
        let (state, region) = state_with_region(500, 10_000);
        let capacity = ecology::producer_capacity(&state, region, FULL_SCALE_BP);
        let growth = ecology::growth_grams(Grams::new(500), capacity, GROWTH_PER_DAY_BP);

        assert_eq!(report.base_capacity_g, capacity.get());
        assert_eq!(report.base_growth_g, growth.get());
        assert_eq!(report.base_capacity_g, 1_000);
        assert_eq!(report.base_growth_g, 100);
    }

    #[test]
    fn food_and_output_have_unit_capacity_elasticity_and_double_growth_elasticity() {
        let report = ecology_sensitivity(EcologySensitivityInput::new());
        for name in ["food_capacity", "output"] {
            let row = row(&report, name);
            assert_eq!(row.capacity_elasticity_bp, Some(10_000), "{name}");
            assert_eq!(row.growth_elasticity_bp, Some(20_000), "{name}");
        }
    }

    #[test]
    fn maturity_at_the_climax_uses_a_one_sided_elasticity() {
        let report = ecology_sensitivity(EcologySensitivityInput::new());
        let row = row(&report, "maturity");
        assert_eq!(row.low_value, 9_000);
        assert_eq!(row.high_value, 10_000);
        assert_eq!(row.low_capacity_g, 920);
        assert_eq!(row.high_capacity_g, 1_000);
        assert_eq!(row.capacity_elasticity_bp, Some(8_000));
        assert_eq!(row.low_growth_g, 84);
        assert_eq!(row.high_growth_g, 100);
        assert_eq!(row.growth_elasticity_bp, Some(16_000));
    }

    #[test]
    fn growth_rate_only_moves_growth_and_standing_only_moves_growth_backwards() {
        let report = ecology_sensitivity(EcologySensitivityInput::new());
        let growth = row(&report, "growth");
        assert_eq!(growth.capacity_elasticity_bp, None);
        assert_eq!(growth.growth_elasticity_bp, Some(10_000));

        let standing = row(&report, "standing_crop");
        assert_eq!(standing.capacity_elasticity_bp, None);
        assert_eq!(standing.growth_elasticity_bp, Some(-10_000));
        assert_eq!(standing.low_growth_g, 110);
        assert_eq!(standing.high_growth_g, 90);
    }

    #[test]
    fn a_degraded_point_matches_the_real_ecology_functions() {
        let report = report_at(500, 6_000, 7_000, 2_000, 300);
        let (state, region) = state_with_region(500, 7_000);
        let capacity = ecology::producer_capacity(&state, region, 6_000);
        let growth = ecology::growth_grams(Grams::new(300), capacity, 2_000);

        assert_eq!(report.base_capacity_g, capacity.get());
        assert_eq!(report.base_growth_g, growth.get());
        assert_eq!(report.base_capacity_g, 456);
        assert_eq!(report.base_growth_g, 31);
    }

    #[test]
    fn a_saturated_point_has_zero_growth_and_no_growth_elasticity() {
        let report = report_at(500, 10_000, 10_000, 2_000, 1_000);
        assert_eq!(report.base_capacity_g, 1_000);
        assert_eq!(report.base_growth_g, 0);
        for row in &report.rows {
            assert_eq!(row.growth_elasticity_bp, None, "{}", row.parameter);
        }
        assert_eq!(
            row(&report, "food_capacity").capacity_elasticity_bp,
            Some(10_000)
        );
    }

    #[test]
    fn zero_food_capacity_is_a_boundary_not_an_error() {
        let report = report_at(0, 10_000, 10_000, 2_000, 500);
        assert_eq!(report.base_capacity_g, 0);
        assert_eq!(report.base_growth_g, 0);
        for row in &report.rows {
            assert_eq!(row.capacity_elasticity_bp, None, "{}", row.parameter);
            assert_eq!(row.growth_elasticity_bp, None, "{}", row.parameter);
        }
    }

    #[test]
    fn zero_delta_defines_no_elasticity() {
        let mut input = EcologySensitivityInput::new();
        input.delta_bp = 0;
        let report = ecology_sensitivity(input);
        assert_eq!(report.delta_bp, 0);
        for row in &report.rows {
            assert_eq!(row.low_value, row.base_value, "{}", row.parameter);
            assert_eq!(row.high_value, row.base_value, "{}", row.parameter);
            assert_eq!(row.capacity_elasticity_bp, None, "{}", row.parameter);
            assert_eq!(row.growth_elasticity_bp, None, "{}", row.parameter);
        }
    }

    #[test]
    fn the_full_matrix_matches_the_real_ecology_functions() {
        for (food, output, maturity, growth_bp, standing) in [
            (500_i64, 10_000_i32, 10_000_i32, 2_000_i32, 500_i64),
            (500, 6_000, 7_000, 2_000, 300),
            (800, 9_000, 4_000, 1_500, 700),
            (0, 10_000, 10_000, 2_000, 0),
        ] {
            let report = report_at(food, output, maturity, growth_bp, standing);
            let (state, region) = state_with_region(food, maturity);
            let capacity = ecology::producer_capacity(&state, region, output);
            let growth = ecology::growth_grams(Grams::new(standing), capacity, growth_bp);
            assert_eq!(report.base_capacity_g, capacity.get(), "{food}/{output}");
            assert_eq!(report.base_growth_g, growth.get(), "{food}/{output}");
        }
    }

    #[test]
    fn rows_keep_the_declared_order_and_values_are_non_negative() {
        let report = ecology_sensitivity(EcologySensitivityInput::new());
        assert_eq!(report.rows.len(), ECOLOGY_PARAMETERS.len());
        for (row, name) in report.rows.iter().zip(ECOLOGY_PARAMETERS.iter()) {
            assert_eq!(row.parameter, *name);
            assert!(row.base_value >= 0);
            assert!(row.low_value >= 0);
            assert!(row.high_value >= 0);
            assert!(row.low_capacity_g >= 0);
            assert!(row.high_capacity_g >= 0);
            assert!(row.low_growth_g >= 0);
            assert!(row.high_growth_g >= 0);
        }
    }

    #[test]
    fn out_of_range_inputs_are_clamped_before_the_scan() {
        let report = report_at(-5, 20_000, -1, 20_000, -7);
        assert_eq!(report.base_food_capacity_g, 0);
        assert_eq!(report.base_output_bp, 10_000);
        assert_eq!(report.base_maturity_bp, 0);
        assert_eq!(report.base_growth_bp, 10_000);
        assert_eq!(report.base_standing_crop_g, 0);
    }
}
